use std::collections::BTreeMap;

use duet_core::backup::{
    BackupEntry, BackupPruneReport, clear_backups as clear_duet_backups,
    list_backups as list_duet_backups,
};
use duet_core::bridge::{
    BridgeStatus, get_bridge_status as core_get_bridge_status,
    install_codex_agy_bridge as core_install_bridge,
    uninstall_codex_agy_bridge as core_uninstall_bridge,
};
use duet_core::db::DuetDb;
use duet_core::mcp::{
    McpAgentRulesStatus, McpInventory, McpServerEntry, McpServerSpec,
    consolidate_local_mcp as core_consolidate_local_mcp, copy_mcp_server as core_copy_mcp,
    delete_mcp_from_ssot as core_delete_mcp_from_ssot, delete_mcp_server as core_delete_mcp,
    import_all_mcp_to_ssot as core_import_all_mcp, import_local_mcp_folder as core_import_local_mcp,
    import_mcp_json as core_import_mcp_json, import_mcp_to_ssot as core_import_mcp_to_ssot,
    list_mcp_servers as core_list_mcp, scan_mcp_inventory as core_scan_mcp_inventory,
    set_mcp_enabled as core_set_mcp_enabled, set_mcp_shared as core_set_mcp_shared,
    sync_mcp_agent_rules as core_sync_mcp_agent_rules, toggle_mcp_client as core_toggle_mcp_client,
    upsert_mcp_to_ssot as core_upsert_mcp_to_ssot,
};
use duet_core::paths::{duet_backups_dir, duet_db_path};
use duet_core::rules::{
    DiffLine, RulesPair, RulesPaths, compute_line_diff, load_rules as core_load_rules,
    save_rule as core_save_rule,
};
use duet_core::settings::{IDLE_REFRESH_INTERVAL_SECS, save_settings};
use duet_core::skills::{
    ImportAllReport, ShareReport, SkillsInventory,
    import_all_skills_to_ssot as core_import_all_skills, import_skill_to_ssot as core_import_skill,
    read_skill_markdown as core_read_skill_md, scan_skills, toggle_skill_for_tool,
};
use duet_core::{DashboardSnapshot, DuetSettings, ToolKind};
use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;

use crate::state::{AppState, RulesDraft, refresh_and_notify, reload_cached_and_notify};

#[tauri::command]
pub fn get_snapshot(state: State<'_, AppState>) -> Result<DashboardSnapshot, String> {
    state
        .snapshot
        .read()
        .map(|s| s.clone())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_usage_insights() -> Result<duet_core::insights::InsightsReport, String> {
    tauri::async_runtime::spawn_blocking(duet_core::insights::usage_insights)
        .await
        .map_err(|_| "本机活动读取失败".to_owned())
}

#[tauri::command]
pub async fn get_insight_cloud() -> Result<duet_core::insights::WordCloud, String> {
    tauri::async_runtime::spawn_blocking(duet_core::insights::insight_cloud)
        .await
        .map_err(|_| "本机词云生成失败".to_owned())
}

#[tauri::command]
pub fn get_refreshing(state: State<'_, AppState>) -> bool {
    state.remote.busy()
}

#[tauri::command]
pub async fn refresh_snapshot(
    app: AppHandle,
    _force: Option<bool>,
) -> Result<DashboardSnapshot, String> {
    refresh_and_notify(&app).await
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> Result<DuetSettings, String> {
    state
        .settings
        .read()
        .map(|s| s.clone())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn update_settings(
    state: State<'_, AppState>,
    settings: DuetSettings,
) -> Result<DuetSettings, String> {
    let mut cleaned_thresholds: Vec<f64> = settings
        .alert_thresholds
        .into_iter()
        .filter(|t| *t >= 1.0 && *t <= 99.0)
        .collect();
    cleaned_thresholds.sort_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
    cleaned_thresholds.dedup_by(|a, b| (*a - *b).abs() < 0.01);

    let normalized = DuetSettings {
        refresh_interval_secs: IDLE_REFRESH_INTERVAL_SECS,
        alert_thresholds: cleaned_thresholds,
        notifications_enabled: settings.notifications_enabled,
        recovery_since: settings.recovery_since,
        early_reminder: settings.early_reminder,
        agy_sidecar_fast_quota: settings.agy_sidecar_fast_quota,
        agy_auto_network: settings.agy_auto_network,
        local_only_auto_refresh: settings.local_only_auto_refresh,
    };

    save_settings(&normalized).map_err(|e| e.to_string())?;
    let mut lock = state.settings.write().map_err(|e| e.to_string())?;
    *lock = normalized.clone();
    drop(lock);
    state.watcher_notify.notify_one();
    Ok(normalized)
}

#[tauri::command]
pub async fn set_active_agy_account(
    app: AppHandle,
    account_id: String,
    refresh_now: Option<bool>,
) -> Result<DashboardSnapshot, String> {
    use duet_core::agy_identity::{AgyLocalIdentity, agy_identity_dir};

    if AgyLocalIdentity::read(&agy_identity_dir()).is_valid() {
        let snapshot = reload_cached_and_notify(&app).await?;
        if snapshot.active_agy_account_id != account_id {
            return Err("请先在官方 Antigravity 客户端切换登录账号，Duet 会自动同步额度。".into());
        }
        return if refresh_now.unwrap_or(false) {
            refresh_and_notify(&app).await
        } else {
            Ok(snapshot)
        };
    }
    {
        let mut db = DuetDb::open(&duet_db_path()).map_err(|e| e.to_string())?;
        db.set_active_agy_account(&account_id)
            .map_err(|e| e.to_string())?;
    }
    if refresh_now.unwrap_or(false) {
        refresh_and_notify(&app).await
    } else {
        reload_cached_and_notify(&app).await
    }
}

#[tauri::command]
pub async fn upsert_agy_account(
    app: AppHandle,
    id: Option<String>,
    label: String,
) -> Result<DashboardSnapshot, String> {
    {
        let db = DuetDb::open(&duet_db_path()).map_err(|e| e.to_string())?;
        db.upsert_agy_account(id.as_deref(), &label)
            .map_err(|e| e.to_string())?;
    }
    reload_cached_and_notify(&app).await
}

#[tauri::command]
pub async fn delete_agy_account(
    app: AppHandle,
    account_id: String,
) -> Result<DashboardSnapshot, String> {
    {
        let mut db = DuetDb::open(&duet_db_path()).map_err(|e| e.to_string())?;
        db.delete_agy_account(&account_id)
            .map_err(|e| e.to_string())?;
    }
    reload_cached_and_notify(&app).await
}

// --- Phase 3: Skills / MCP / Rules / Backups ---

#[tauri::command]
pub async fn set_skills_shared(ids: Vec<String>, enabled: bool) -> Result<ShareReport, String> {
    crate::skill_worker::run(move |dirs| Ok(duet_core::skills::set_shared(dirs, ids, enabled)))
        .await
}

#[tauri::command]
pub async fn install_local_skill(folder: String, targets: Vec<ToolKind>) -> Result<String, String> {
    crate::skill_worker::run(move |dirs| {
        let folder = folder.trim();
        let path = if let Some(relative) = folder.strip_prefix("~/") {
            duet_core::paths::home_dir().join(relative)
        } else {
            std::path::PathBuf::from(folder)
        };
        duet_core::skills::install_local_skill(dirs, &path, &targets).map_err(|e| e.to_string())
    })
    .await
}

#[tauri::command]
pub async fn detach_skill(id: String, tool: ToolKind) -> Result<(), String> {
    crate::skill_worker::run(move |dirs| {
        duet_core::skills::detach_skill(dirs, &id, tool).map_err(|e| e.to_string())
    })
    .await
}

#[tauri::command]
pub async fn list_skills() -> Result<SkillsInventory, String> {
    crate::skill_worker::run(move |dirs| scan_skills(dirs).map_err(|e| e.to_string())).await
}

#[tauri::command]
pub async fn import_skill_to_ssot(id: String, preferred_source: ToolKind) -> Result<(), String> {
    crate::skill_worker::run(move |dirs| {
        core_import_skill(dirs, &id, preferred_source).map_err(|e| e.to_string())
    })
    .await
}

#[tauri::command]
pub async fn import_all_skills_to_ssot() -> Result<ImportAllReport, String> {
    crate::skill_worker::run(move |dirs| core_import_all_skills(dirs).map_err(|e| e.to_string()))
        .await
}

#[tauri::command]
pub async fn toggle_skill(id: String, tool: ToolKind, enabled: bool) -> Result<(), String> {
    crate::skill_worker::run(move |dirs| {
        toggle_skill_for_tool(dirs, &id, tool, enabled).map_err(|e| e.to_string())
    })
    .await
}

#[tauri::command]
pub async fn read_skill_markdown(id: String, source: Option<ToolKind>) -> Result<String, String> {
    crate::skill_worker::run(move |dirs| {
        core_read_skill_md(dirs, &id, source).map_err(|e| e.to_string())
    })
    .await
}

#[tauri::command]
pub async fn list_mcp_inventory() -> Result<McpInventory, String> {
    crate::mcp_worker::run(move |paths| core_scan_mcp_inventory(paths).map_err(|e| format!("{e:#}")))
        .await
}

#[tauri::command]
pub async fn list_mcp_servers() -> Result<Vec<McpServerEntry>, String> {
    crate::mcp_worker::run(move |paths| core_list_mcp(paths).map_err(|e| format!("{e:#}"))).await
}

#[tauri::command]
pub async fn set_mcp_shared(ids: Vec<String>, enabled: bool) -> Result<ShareReport, String> {
    crate::mcp_worker::run(move |paths| Ok(core_set_mcp_shared(paths, ids, enabled))).await
}

#[tauri::command]
pub async fn toggle_mcp_client(id: String, tool: ToolKind, active: bool) -> Result<(), String> {
    crate::mcp_worker::run(move |paths| {
        core_toggle_mcp_client(paths, &id, tool, active).map_err(|e| format!("{e:#}"))
    })
    .await
}

#[tauri::command]
pub async fn set_mcp_enabled(id: String, tool: ToolKind, enabled: bool) -> Result<(), String> {
    crate::mcp_worker::run(move |paths| {
        core_set_mcp_enabled(paths, &id, tool, enabled).map_err(|e| format!("{e:#}"))
    })
    .await
}

#[tauri::command]
pub async fn copy_mcp_server(id: String, from: ToolKind, to: ToolKind) -> Result<(), String> {
    crate::mcp_worker::run(move |paths| {
        core_copy_mcp(paths, &id, from, to).map_err(|e| format!("{e:#}"))
    })
    .await
}

#[tauri::command]
pub async fn import_mcp_to_ssot(id: String, preferred_source: ToolKind) -> Result<(), String> {
    crate::mcp_worker::run(move |paths| {
        core_import_mcp_to_ssot(paths, &id, preferred_source).map_err(|e| format!("{e:#}"))
    })
    .await
}

#[tauri::command]
pub async fn import_all_mcp_to_ssot() -> Result<ImportAllReport, String> {
    crate::mcp_worker::run(move |paths| core_import_all_mcp(paths).map_err(|e| format!("{e:#}")))
        .await
}

#[tauri::command]
pub async fn consolidate_local_mcp(id: String) -> Result<String, String> {
    crate::mcp_worker::run(move |paths| {
        core_consolidate_local_mcp(paths, &id).map_err(|e| format!("{e:#}"))
    })
    .await
}

#[tauri::command]
pub async fn upsert_mcp_server(
    id: String,
    spec: McpServerSpec,
    description: Option<String>,
    enable_codex: bool,
    enable_agy: bool,
) -> Result<(), String> {
    crate::mcp_worker::run(move |paths| {
        core_upsert_mcp_to_ssot(paths, &id, &spec, description, enable_codex, enable_agy)
            .map_err(|e| format!("{e:#}"))
    })
    .await
}

#[tauri::command]
pub async fn import_mcp_json(
    raw_json: String,
    fallback_id: Option<String>,
    enable_codex: bool,
    enable_agy: bool,
) -> Result<Vec<String>, String> {
    crate::mcp_worker::run(move |paths| {
        core_import_mcp_json(
            paths,
            &raw_json,
            fallback_id.as_deref(),
            enable_codex,
            enable_agy,
        )
        .map_err(|e| format!("{e:#}"))
    })
    .await
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn import_local_mcp_folder(
    id: String,
    folder: String,
    command: String,
    entry_args: Vec<String>,
    env: BTreeMap<String, String>,
    description: Option<String>,
    enable_codex: bool,
    enable_agy: bool,
) -> Result<String, String> {
    crate::mcp_worker::run(move |paths| {
        let folder = folder.trim();
        let path = if let Some(relative) = folder.strip_prefix("~/") {
            duet_core::paths::home_dir().join(relative)
        } else {
            std::path::PathBuf::from(folder)
        };
        core_import_local_mcp(
            paths,
            &id,
            &path,
            &command,
            entry_args,
            env,
            description,
            enable_codex,
            enable_agy,
        )
        .map_err(|e| format!("{e:#}"))
    })
    .await
}

#[tauri::command]
pub async fn delete_mcp_server(id: String, tool: ToolKind) -> Result<(), String> {
    crate::mcp_worker::run(move |paths| {
        core_delete_mcp(paths, &id, tool).map_err(|e| format!("{e:#}"))
    })
    .await
}

#[tauri::command]
pub async fn delete_mcp_from_ssot(id: String, remove_local_files: bool) -> Result<(), String> {
    crate::mcp_worker::run(move |paths| {
        core_delete_mcp_from_ssot(paths, &id, remove_local_files).map_err(|e| format!("{e:#}"))
    })
    .await
}

#[tauri::command]
pub async fn sync_mcp_agent_rules() -> Result<McpAgentRulesStatus, String> {
    crate::mcp_worker::run(move |paths| {
        core_sync_mcp_agent_rules(paths).map_err(|e| format!("{e:#}"))
    })
    .await
}

#[tauri::command]
pub fn load_rules(agy_filename: Option<String>) -> Result<RulesPair, String> {
    core_load_rules(&RulesPaths::default(), agy_filename.as_deref()).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_rules_draft(state: State<'_, AppState>) -> RulesDraft {
    state
        .rules_draft
        .lock()
        .map(|guard| guard.clone())
        .unwrap_or_default()
}

#[tauri::command]
pub fn set_rules_draft(state: State<'_, AppState>, draft: RulesDraft) {
    if let Ok(mut guard) = state.rules_draft.lock() {
        *guard = draft.normalized();
    }
}

#[tauri::command]
pub fn save_rule(
    state: State<'_, AppState>,
    tool: ToolKind,
    filename: Option<String>,
    content: String,
) -> Result<(), String> {
    core_save_rule(&RulesPaths::default(), tool, filename.as_deref(), &content)
        .map_err(|e| e.to_string())?;
    if let Ok(mut guard) = state.rules_draft.lock() {
        guard.clear_saved(tool, filename.as_deref());
    }
    Ok(())
}

#[tauri::command]
pub fn diff_rules(left: String, right: String) -> Vec<DiffLine> {
    compute_line_diff(&left, &right)
}

#[tauri::command]
pub fn list_backups() -> Vec<BackupEntry> {
    list_duet_backups()
}

#[tauri::command]
pub async fn clear_backups() -> Result<BackupPruneReport, String> {
    tauri::async_runtime::spawn_blocking(|| clear_duet_backups())
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn open_backups_dir(app: AppHandle) -> Result<(), String> {
    let dir = duet_backups_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    app.opener()
        .open_path(dir.to_string_lossy().to_string(), None::<String>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_collaboration_progress() -> Result<duet_core::collaboration::Report, String> {
    tauri::async_runtime::spawn_blocking(duet_core::collaboration::read_progress)
        .await
        .map_err(|_| "暂时无法读取协作进度".to_owned())
}

#[tauri::command]
pub fn get_bridge_status() -> Result<BridgeStatus, String> {
    core_get_bridge_status().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn install_codex_agy_bridge() -> Result<BridgeStatus, String> {
    core_install_bridge().map_err(|e| e.to_string())?;
    core_get_bridge_status().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn uninstall_codex_agy_bridge() -> Result<BridgeStatus, String> {
    core_uninstall_bridge().map_err(|e| e.to_string())?;
    core_get_bridge_status().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn open_main_window(app: AppHandle) {
    crate::tray::show_main_window(&app);
}

#[tauri::command]
pub fn hide_tray_popover(app: AppHandle) {
    crate::tray::hide_popover(&app);
}

#[tauri::command]
pub fn resize_tray_popover(app: AppHandle, height: f64) {
    crate::tray::resize_popover(&app, height);
}

#[tauri::command]
pub fn set_tray_popover_theme(app: AppHandle, mode: Option<String>) {
    crate::tray::set_popover_theme(&app, mode);
}

#[tauri::command]
pub fn quit_app(app: AppHandle) {
    app.exit(0);
}
