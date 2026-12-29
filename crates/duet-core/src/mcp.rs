// Ported from farion1231/cc-switch src-tauri/src/mcp/agy.rs@92d69a079f263b57784614626186cc32ea881e9d (MIT)
// and farion1231/cc-switch src-tauri/src/mcp/codex.rs@92d69a079f263b57784614626186cc32ea881e9d (MIT)

pub mod discovery;
pub mod rules_sync;

pub use rules_sync::{check_mcp_agent_rules, sync_mcp_agent_rules, McpAgentRulesStatus};

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{ensure, Context};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use toml_edit::{Array, DocumentMut, Item, Table};

use crate::backup::{backup_path_into, copy_dir_recursive};
use crate::models::ToolKind;
use crate::paths::{
    agy_mcp_config_path, agy_plugins_dir, agy_rules_dir, codex_agents_md_path,
    codex_config_toml_path, codex_plugins_dir, codex_root_dir, duet_backups_dir, duet_mcp_dir,
    duet_mcp_registry_path, duet_mcp_servers_dir, gemini_root_dir, home_dir,
};
use crate::skills::{ImportAllReport, ShareReport};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum McpTransport {
    Stdio,
    Http,
    Sse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum McpCategory {
    User,
    HostBuiltin,
    SingleSideBridge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum McpSyncStatus {
    SyncedToSsot,
    LocalOnly,
    Differs,
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServerSpec {
    pub transport: McpTransport,
    pub command: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    pub cwd: Option<String>,
    pub url: Option<String>,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpCodexExtras {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_timeout_sec: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub startup_timeout_sec: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpRegistryRecord {
    pub spec: McpServerSpec,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub local_server_dir: Option<String>,
    #[serde(default)]
    pub codex_extras: McpCodexExtras,
    #[serde(default)]
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpRegistry {
    pub version: u32,
    #[serde(default)]
    pub servers: BTreeMap<String, McpRegistryRecord>,
}

impl Default for McpRegistry {
    fn default() -> Self {
        Self {
            version: 1,
            servers: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServerEntry {
    pub id: String,
    pub category: McpCategory,
    pub description: String,
    pub in_ssot: bool,
    pub ssot_spec: Option<McpServerSpec>,
    pub local_server_dir: Option<String>,
    pub consolidatable_local_dir: Option<String>,
    pub codex_status: McpSyncStatus,
    pub agy_status: McpSyncStatus,
    pub has_conflict: bool,
    pub codex_configured: bool,
    pub codex_enabled: bool,
    pub codex_spec: Option<McpServerSpec>,
    pub agy_configured: bool,
    pub agy_enabled: bool,
    pub agy_spec: Option<McpServerSpec>,
    pub spec_differs: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginMcpEntry {
    pub tool: ToolKind,
    pub plugin_name: String,
    pub id: String,
    pub transport: McpTransport,
    pub summary: String,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpInventory {
    pub user_servers: Vec<McpServerEntry>,
    pub system_servers: Vec<McpServerEntry>,
    pub plugin_servers: Vec<PluginMcpEntry>,
    pub ssot_dir: String,
    pub registry_path: String,
    pub servers_dir: String,
    pub agent_rules: McpAgentRulesStatus,
}

#[derive(Debug, Clone)]
pub struct McpPaths {
    pub ssot_dir: PathBuf,
    pub registry: PathBuf,
    pub servers_dir: PathBuf,
    pub codex_config: PathBuf,
    pub agy_config: PathBuf,
    pub codex_plugins: PathBuf,
    pub agy_plugins: PathBuf,
    pub codex_root: PathBuf,
    pub gemini_root: PathBuf,
    pub codex_agents_md: PathBuf,
    pub agy_rules_md: PathBuf,
    pub backups: PathBuf,
}

impl Default for McpPaths {
    fn default() -> Self {
        Self {
            ssot_dir: duet_mcp_dir(),
            registry: duet_mcp_registry_path(),
            servers_dir: duet_mcp_servers_dir(),
            codex_config: codex_config_toml_path(),
            agy_config: agy_mcp_config_path(),
            codex_plugins: codex_plugins_dir(),
            agy_plugins: agy_plugins_dir(),
            codex_root: codex_root_dir(),
            gemini_root: gemini_root_dir(),
            codex_agents_md: codex_agents_md_path(),
            agy_rules_md: agy_rules_dir().join("GEMINI.md"),
            backups: duet_backups_dir(),
        }
    }
}

impl McpPaths {
    pub fn for_test(root: &Path) -> Self {
        let ssot_dir = root.join("duet/mcp");
        let codex_root = root.join("codex");
        let gemini_root = root.join("gemini");
        Self {
            registry: ssot_dir.join("registry.json"),
            servers_dir: ssot_dir.join("servers"),
            ssot_dir,
            codex_config: codex_root.join("config.toml"),
            agy_config: gemini_root.join("config/mcp_config.json"),
            codex_plugins: codex_root.join("plugins"),
            agy_plugins: gemini_root.join("config/plugins"),
            codex_agents_md: codex_root.join("AGENTS.md"),
            agy_rules_md: gemini_root.join("config/rules/GEMINI.md"),
            codex_root,
            gemini_root,
            backups: root.join("duet/backups"),
        }
    }
}

pub fn scan_configured_mcp_servers(
    paths: &McpPaths,
) -> anyhow::Result<(Vec<McpServerEntry>, Vec<McpServerEntry>)> {
    let registry = read_registry(&paths.registry)?;
    let codex_map = read_codex_mcp_with_extras(&paths.codex_config)?;
    let agy_map = read_agy_mcp(&paths.agy_config)?;

    let mut all_ids = BTreeSet::new();
    all_ids.extend(registry.servers.keys().cloned());
    all_ids.extend(codex_map.keys().cloned());
    all_ids.extend(agy_map.keys().cloned());

    let mut user_servers = Vec::new();
    let mut system_servers = Vec::new();

    for id in all_ids {
        let reg = registry.servers.get(&id);
        let codex = codex_map.get(&id);
        let agy = agy_map.get(&id);

        let category = classify_mcp(
            &id,
            codex.map(|(_, s, _)| s).or_else(|| reg.map(|r| &r.spec)),
            agy.map(|(_, s)| s),
        );

        let ssot_spec = reg.map(|r| normalize_spec(&r.spec));
        let codex_spec = codex.map(|(_, s, _)| normalize_spec(s));
        let agy_spec = agy.map(|(_, s)| normalize_spec(s));

        let codex_status = resolve_client_status(codex_spec.as_ref(), ssot_spec.as_ref());
        let agy_status = resolve_client_status(agy_spec.as_ref(), ssot_spec.as_ref());

        let spec_differs = match (&codex_spec, &agy_spec) {
            (Some(cs), Some(aspec)) => cs != aspec,
            _ => false,
        };
        let has_conflict = category == McpCategory::User
            && (codex_status == McpSyncStatus::Differs
                || agy_status == McpSyncStatus::Differs
                || spec_differs);

        let primary_spec = ssot_spec
            .as_ref()
            .or(codex_spec.as_ref())
            .or(agy_spec.as_ref());

        let consolidatable_local_dir = if category == McpCategory::User {
            primary_spec
                .and_then(|s| detect_consolidatable_local_dir(paths, s))
                .map(|p| p.to_string_lossy().to_string())
        } else {
            None
        };

        let entry = McpServerEntry {
            id,
            category,
            description: reg.map(|r| r.description.clone()).unwrap_or_default(),
            in_ssot: reg.is_some(),
            ssot_spec,
            local_server_dir: reg.and_then(|r| r.local_server_dir.clone()),
            consolidatable_local_dir,
            codex_status,
            agy_status,
            has_conflict,
            codex_configured: codex.is_some(),
            codex_enabled: codex.is_some_and(|(en, _, _)| *en),
            codex_spec,
            agy_configured: agy.is_some(),
            agy_enabled: agy.is_some_and(|(en, _)| *en),
            agy_spec,
            spec_differs,
        };

        if category == McpCategory::User {
            user_servers.push(entry);
        } else {
            system_servers.push(entry);
        }
    }

    Ok((user_servers, system_servers))
}

pub fn scan_mcp_inventory(paths: &McpPaths) -> anyhow::Result<McpInventory> {
    let (user_servers, system_servers) = scan_configured_mcp_servers(paths)?;
    let plugin_servers = collect_plugin_mcps(paths);

    Ok(McpInventory {
        user_servers,
        system_servers,
        plugin_servers,
        ssot_dir: paths.ssot_dir.to_string_lossy().to_string(),
        registry_path: paths.registry.to_string_lossy().to_string(),
        servers_dir: paths.servers_dir.to_string_lossy().to_string(),
        agent_rules: check_mcp_agent_rules(paths),
    })
}

pub fn list_mcp_servers(paths: &McpPaths) -> anyhow::Result<Vec<McpServerEntry>> {
    let (mut out, system_servers) = scan_configured_mcp_servers(paths)?;
    out.extend(system_servers);
    Ok(out)
}

pub fn set_mcp_enabled(
    paths: &McpPaths,
    id: &str,
    tool: ToolKind,
    enabled: bool,
) -> anyhow::Result<()> {
    validate_mcp_id(id)?;
    match tool {
        ToolKind::Codex => {
            backup_path_into(&paths.backups, &paths.codex_config, "codex-mcp-toggle")?;
            let raw = fs::read_to_string(&paths.codex_config)?;
            let mut doc: DocumentMut = raw.parse()?;
            let servers = doc
                .get_mut("mcp_servers")
                .and_then(Item::as_table_mut)
                .ok_or_else(|| anyhow::anyhow!("Codex config.toml 中没有 [mcp_servers]"))?;
            let entry = servers
                .get_mut(id)
                .and_then(Item::as_table_mut)
                .ok_or_else(|| anyhow::anyhow!("Codex 中未找到 MCP `{id}`"))?;
            if enabled {
                entry.remove("enabled");
            } else {
                entry["enabled"] = toml_edit::value(false);
            }
            write_atomic(&paths.codex_config, &doc.to_string())?;
        }
        ToolKind::Antigravity => {
            backup_path_into(&paths.backups, &paths.agy_config, "agy-mcp-toggle")?;
            let mut doc = read_agy_raw_json(&paths.agy_config)?;
            let servers = doc["mcpServers"]
                .as_object_mut()
                .ok_or_else(|| anyhow::anyhow!("Invalid Antigravity mcpServers"))?;
            let entry = servers
                .get_mut(id)
                .and_then(Value::as_object_mut)
                .ok_or_else(|| anyhow::anyhow!("Antigravity 中未找到 MCP `{id}`"))?;
            if enabled {
                entry.remove("disabled");
            } else {
                entry.insert("disabled".into(), json!(true));
            }
            write_atomic(&paths.agy_config, &serde_json::to_string_pretty(&doc)?)?;
        }
    }
    Ok(())
}

pub fn toggle_mcp_client(
    paths: &McpPaths,
    id: &str,
    tool: ToolKind,
    active: bool,
) -> anyhow::Result<()> {
    validate_mcp_id(id)?;
    let entry = find_entry(paths, id)?;
    if entry.category != McpCategory::User || (!entry.in_ssot && !active) {
        return set_mcp_enabled(paths, id, tool, active);
    }

    if !active {
        ensure!(entry.in_ssot, "未加入统一库的 MCP 请先导入后再移出端配置");
        return delete_mcp_server(paths, id, tool);
    }

    let (configured, enabled) = match tool {
        ToolKind::Codex => (entry.codex_configured, entry.codex_enabled),
        ToolKind::Antigravity => (entry.agy_configured, entry.agy_enabled),
    };
    if configured {
        if !enabled {
            set_mcp_enabled(paths, id, tool, true)?;
        }
        return Ok(());
    }

    ensure!(
        !entry.has_conflict,
        "MCP `{id}` 两端配置不一致，请先核对并选定主版本"
    );

    let mut registry = read_registry(&paths.registry)?;
    let record = if let Some(existing) = registry.servers.get(id) {
        existing.clone()
    } else {
        let adopted = adopt_entry_record(paths, &entry)?;
        registry.servers.insert(id.to_string(), adopted.clone());
        save_registry(paths, &registry)?;
        adopted
    };

    match tool {
        ToolKind::Codex => upsert_codex_mcp(paths, id, &record.spec, true, Some(&record.codex_extras)),
        ToolKind::Antigravity => upsert_agy_mcp(paths, id, &record.spec, true),
    }
}

pub fn set_mcp_shared(paths: &McpPaths, ids: Vec<String>, enabled: bool) -> ShareReport {
    let mut report = ShareReport {
        completed: vec![],
        failed: BTreeMap::new(),
    };
    for id in ids.into_iter().collect::<BTreeSet<_>>() {
        match set_one_shared(paths, &id, enabled) {
            Ok(()) => report.completed.push(id),
            Err(e) => {
                report.failed.insert(id, format!("{e:#}"));
            }
        }
    }
    report
}

fn set_one_shared(paths: &McpPaths, id: &str, enabled: bool) -> anyhow::Result<()> {
    validate_mcp_id(id)?;
    let entry = find_entry(paths, id)?;
    ensure!(
        entry.category == McpCategory::User,
        "宿主内置与单向桥接 MCP 不参与双端自动共享"
    );

    let mut registry = read_registry(&paths.registry)?;
    if enabled {
        ensure!(!entry.has_conflict, "两端参数存在冲突，请先核对版本");
        let record = if let Some(existing) = registry.servers.get(id) {
            existing.clone()
        } else {
            let adopted = adopt_entry_record(paths, &entry)?;
            registry.servers.insert(id.to_string(), adopted.clone());
            adopted
        };
        validate_spec(&record.spec)?;
        ensure!(
            record.spec.transport != McpTransport::Sse,
            "Antigravity 仅支持 stdio 与 streamable HTTP 传输，不支持 SSE"
        );
        save_registry(paths, &registry)?;
        upsert_codex_mcp(paths, id, &record.spec, true, Some(&record.codex_extras))?;
        upsert_agy_mcp(paths, id, &record.spec, true)?;
    } else {
        if !registry.servers.contains_key(id) && !entry.has_conflict {
            let adopted = adopt_entry_record(paths, &entry)?;
            registry.servers.insert(id.to_string(), adopted);
            save_registry(paths, &registry)?;
        }
        delete_mcp_server(paths, id, ToolKind::Codex)?;
        delete_mcp_server(paths, id, ToolKind::Antigravity)?;
    }
    Ok(())
}

pub fn import_mcp_to_ssot(
    paths: &McpPaths,
    id: &str,
    preferred_source: ToolKind,
) -> anyhow::Result<()> {
    validate_mcp_id(id)?;
    let codex_map = read_codex_mcp_with_extras(&paths.codex_config)?;
    let agy_map = read_agy_mcp(&paths.agy_config)?;

    let (raw_spec, extras) = match preferred_source {
        ToolKind::Codex => {
            let (_, spec, extras) = codex_map
                .get(id)
                .with_context(|| format!("Codex 中未找到 MCP `{id}`"))?;
            (normalize_spec(spec), extras.clone())
        }
        ToolKind::Antigravity => {
            let (_, spec) = agy_map
                .get(id)
                .with_context(|| format!("Antigravity 中未找到 MCP `{id}`"))?;
            let existing_extras = codex_map
                .get(id)
                .map(|(_, _, ex)| ex.clone())
                .unwrap_or_default();
            (normalize_spec(spec), existing_extras)
        }
    };

    ensure!(
        classify_mcp(id, Some(&raw_spec), None) == McpCategory::User,
        "宿主内置与单向桥接 MCP 不移入统一用户库"
    );

    let mut registry = read_registry(&paths.registry)?;
    let existing = registry.servers.get(id).cloned();
    let merged_extras = McpCodexExtras {
        tool_timeout_sec: extras
            .tool_timeout_sec
            .or_else(|| existing.as_ref().and_then(|r| r.codex_extras.tool_timeout_sec)),
        startup_timeout_sec: extras
            .startup_timeout_sec
            .or_else(|| existing.as_ref().and_then(|r| r.codex_extras.startup_timeout_sec)),
    };
    let record = McpRegistryRecord {
        spec: raw_spec.clone(),
        description: existing
            .as_ref()
            .map(|r| r.description.clone())
            .unwrap_or_default(),
        local_server_dir: existing.and_then(|r| r.local_server_dir),
        codex_extras: merged_extras.clone(),
        updated_at: Utc::now().to_rfc3339(),
    };
    save_registry_record(paths, &mut registry, id, record)?;

    if let Some((codex_enabled, _, _)) = codex_map.get(id) {
        upsert_codex_mcp(paths, id, &raw_spec, *codex_enabled, Some(&merged_extras))?;
    }
    if let Some((agy_enabled, _)) = agy_map.get(id) {
        if raw_spec.transport != McpTransport::Sse {
            upsert_agy_mcp(paths, id, &raw_spec, *agy_enabled)?;
        }
    }
    Ok(())
}

pub fn import_all_mcp_to_ssot(paths: &McpPaths) -> anyhow::Result<ImportAllReport> {
    let inv = scan_mcp_inventory(paths)?;
    let mut registry = read_registry(&paths.registry)?;
    let codex_map = read_codex_mcp_with_extras(&paths.codex_config)?;

    let mut imported = Vec::new();
    let mut conflicts = Vec::new();

    for entry in inv.user_servers {
        if entry.has_conflict {
            conflicts.push(entry.id);
            continue;
        }
        if entry.in_ssot {
            continue;
        }
        let Some(spec) = entry.codex_spec.clone().or(entry.agy_spec.clone()) else {
            continue;
        };
        let codex_extras = codex_map
            .get(&entry.id)
            .map(|(_, _, ex)| ex.clone())
            .unwrap_or_default();
        registry.servers.insert(
            entry.id.clone(),
            McpRegistryRecord {
                spec,
                description: entry.description,
                local_server_dir: None,
                codex_extras,
                updated_at: Utc::now().to_rfc3339(),
            },
        );
        imported.push(entry.id);
    }

    if !imported.is_empty() {
        save_registry(paths, &registry)?;
    }

    Ok(ImportAllReport {
        imported,
        conflicts,
        backup_dir: paths.backups.to_string_lossy().to_string(),
    })
}

pub fn copy_mcp_server(
    paths: &McpPaths,
    id: &str,
    from: ToolKind,
    to: ToolKind,
) -> anyhow::Result<()> {
    if from == to {
        return Ok(());
    }
    validate_mcp_id(id)?;
    let entry = find_entry(paths, id)?;
    let spec = match from {
        ToolKind::Codex => entry.codex_spec,
        ToolKind::Antigravity => entry.agy_spec,
    }
    .ok_or_else(|| anyhow::anyhow!("{} 中未配置 MCP `{id}`", from.display_name()))?;

    if entry.category == McpCategory::User {
        import_mcp_to_ssot(paths, id, from)?;
        let registry = read_registry(&paths.registry)?;
        let extras = registry.servers.get(id).map(|r| &r.codex_extras);
        match to {
            ToolKind::Codex => upsert_codex_mcp(paths, id, &spec, true, extras),
            ToolKind::Antigravity => upsert_agy_mcp(paths, id, &spec, true),
        }
    } else {
        match to {
            ToolKind::Codex => upsert_codex_mcp(paths, id, &spec, true, None),
            ToolKind::Antigravity => upsert_agy_mcp(paths, id, &spec, true),
        }
    }
}

pub fn upsert_mcp_to_ssot(
    paths: &McpPaths,
    id: &str,
    spec: &McpServerSpec,
    description: Option<String>,
    enable_codex: bool,
    enable_agy: bool,
) -> anyhow::Result<()> {
    upsert_mcp_to_ssot_with_local_dir(paths, id, spec, description, None, enable_codex, enable_agy)
}

fn upsert_mcp_to_ssot_with_local_dir(
    paths: &McpPaths,
    id: &str,
    spec: &McpServerSpec,
    description: Option<String>,
    local_server_dir: Option<String>,
    enable_codex: bool,
    enable_agy: bool,
) -> anyhow::Result<()> {
    validate_mcp_id(id)?;
    let normalized = normalize_spec(spec);
    validate_spec(&normalized)?;
    if enable_agy && normalized.transport == McpTransport::Sse {
        anyhow::bail!("Antigravity 仅支持 stdio 与 streamable HTTP 传输，不支持 SSE");
    }

    let mut registry = read_registry(&paths.registry)?;
    let existing = registry.servers.get(id).cloned();
    let codex_map = read_codex_mcp_with_extras(&paths.codex_config)?;
    let live_extras = codex_map
        .get(id)
        .map(|(_, _, ex)| ex.clone())
        .unwrap_or_default();

    let codex_extras = McpCodexExtras {
        tool_timeout_sec: live_extras
            .tool_timeout_sec
            .or_else(|| existing.as_ref().and_then(|r| r.codex_extras.tool_timeout_sec)),
        startup_timeout_sec: live_extras
            .startup_timeout_sec
            .or_else(|| existing.as_ref().and_then(|r| r.codex_extras.startup_timeout_sec)),
    };

    let record = McpRegistryRecord {
        spec: normalized.clone(),
        description: description
            .unwrap_or_else(|| existing.as_ref().map(|r| r.description.clone()).unwrap_or_default()),
        local_server_dir: local_server_dir.or_else(|| existing.and_then(|r| r.local_server_dir)),
        codex_extras: codex_extras.clone(),
        updated_at: Utc::now().to_rfc3339(),
    };
    save_registry_record(paths, &mut registry, id, record)?;

    if enable_codex {
        upsert_codex_mcp(paths, id, &normalized, true, Some(&codex_extras))?;
    } else {
        delete_mcp_server(paths, id, ToolKind::Codex)?;
    }

    if enable_agy {
        upsert_agy_mcp(paths, id, &normalized, true)?;
    } else {
        delete_mcp_server(paths, id, ToolKind::Antigravity)?;
    }

    Ok(())
}

pub fn upsert_mcp_server(
    paths: &McpPaths,
    id: &str,
    spec: &McpServerSpec,
    enable_codex: bool,
    enable_agy: bool,
) -> anyhow::Result<()> {
    validate_mcp_id(id)?;
    let normalized = normalize_spec(spec);
    validate_spec(&normalized)?;
    if enable_agy && normalized.transport == McpTransport::Sse {
        anyhow::bail!("Antigravity 仅支持 stdio 与 streamable HTTP 传输，不支持 SSE");
    }

    if classify_mcp(id, Some(&normalized), None) == McpCategory::User {
        let mut registry = read_registry(&paths.registry)?;
        let existing = registry.servers.get(id).cloned();
        let codex_map = read_codex_mcp_with_extras(&paths.codex_config)?;
        let live_extras = codex_map
            .get(id)
            .map(|(_, _, ex)| ex.clone())
            .unwrap_or_default();
        let codex_extras = McpCodexExtras {
            tool_timeout_sec: live_extras
                .tool_timeout_sec
                .or_else(|| existing.as_ref().and_then(|r| r.codex_extras.tool_timeout_sec)),
            startup_timeout_sec: live_extras
                .startup_timeout_sec
                .or_else(|| existing.as_ref().and_then(|r| r.codex_extras.startup_timeout_sec)),
        };
        let record = McpRegistryRecord {
            spec: normalized.clone(),
            description: existing
                .as_ref()
                .map(|r| r.description.clone())
                .unwrap_or_default(),
            local_server_dir: existing.and_then(|r| r.local_server_dir),
            codex_extras: codex_extras.clone(),
            updated_at: Utc::now().to_rfc3339(),
        };
        save_registry_record(paths, &mut registry, id, record)?;
        if enable_codex {
            upsert_codex_mcp(paths, id, &normalized, true, Some(&codex_extras))?;
        }
        if enable_agy {
            upsert_agy_mcp(paths, id, &normalized, true)?;
        }
        return Ok(());
    }

    if enable_codex {
        upsert_codex_mcp(paths, id, &normalized, true, None)?;
    }
    if enable_agy {
        upsert_agy_mcp(paths, id, &normalized, true)?;
    }
    Ok(())
}

pub fn parse_mcp_json_snippet(raw: &str) -> anyhow::Result<Vec<(Option<String>, McpServerSpec)>> {
    let val: Value =
        serde_json::from_str(raw.trim()).context("JSON 格式无效，请检查括号与引号")?;
    let obj = val
        .as_object()
        .ok_or_else(|| anyhow::anyhow!("MCP JSON 根节点必须是 JSON 对象"))?;

    if let Some(servers_val) = obj.get("mcpServers") {
        let servers = servers_val
            .as_object()
            .ok_or_else(|| anyhow::anyhow!("mcpServers 必须是 JSON 对象"))?;
        ensure!(!servers.is_empty(), "mcpServers 中没有可导入的服务器");
        let mut out = Vec::new();
        for (id, item) in servers {
            validate_mcp_id(id)?;
            let item_obj = item
                .as_object()
                .with_context(|| format!("MCP `{id}` 配置必须是 JSON 对象"))?;
            let spec = parse_json_server_object(item_obj)?;
            validate_spec(&spec)?;
            out.push((Some(id.clone()), spec));
        }
        return Ok(out);
    }

    if is_single_server_object(obj) {
        let spec = parse_json_server_object(obj)?;
        validate_spec(&spec)?;
        return Ok(vec![(None, spec)]);
    }

    ensure!(!obj.is_empty(), "JSON 中没有可导入的 MCP 配置");
    let mut out = Vec::new();
    for (id, item) in obj {
        validate_mcp_id(id)?;
        let item_obj = item
            .as_object()
            .with_context(|| format!("MCP `{id}` 配置必须是 JSON 对象"))?;
        let spec = parse_json_server_object(item_obj)?;
        validate_spec(&spec)?;
        out.push((Some(id.clone()), spec));
    }
    Ok(out)
}

pub fn import_mcp_json(
    paths: &McpPaths,
    raw_json: &str,
    fallback_id: Option<&str>,
    enable_codex: bool,
    enable_agy: bool,
) -> anyhow::Result<Vec<String>> {
    let parsed = parse_mcp_json_snippet(raw_json)?;
    let mut resolved = Vec::with_capacity(parsed.len());
    for (maybe_id, spec) in parsed {
        let id = match maybe_id {
            Some(id) => id,
            None => {
                let fb = fallback_id
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| anyhow::anyhow!("单条服务器 JSON 缺少服务器 ID，请在上方填写 ID"))?;
                validate_mcp_id(fb)?;
                fb.to_string()
            }
        };
        ensure!(
            classify_mcp(&id, Some(&spec), None) == McpCategory::User,
            "宿主内置或单向桥接 ID `{id}` 不能从通用 JSON 覆写"
        );
        if enable_agy && spec.transport == McpTransport::Sse {
            anyhow::bail!("MCP `{id}` 为 SSE 传输，Antigravity 不支持 SSE");
        }
        resolved.push((id, spec));
    }

    let mut ids = Vec::with_capacity(resolved.len());
    for (id, spec) in resolved {
        upsert_mcp_to_ssot(paths, &id, &spec, None, enable_codex, enable_agy)?;
        ids.push(id);
    }
    Ok(ids)
}

pub fn consolidate_local_mcp(paths: &McpPaths, id: &str) -> anyhow::Result<String> {
    validate_mcp_id(id)?;
    let entry = find_entry(paths, id)?;
    ensure!(
        entry.category == McpCategory::User,
        "仅个人 MCP 支持收纳到统一目录"
    );
    let old_dir_str = entry
        .consolidatable_local_dir
        .clone()
        .ok_or_else(|| anyhow::anyhow!("MCP `{id}` 没有可收纳到统一目录的分散本地代码目录"))?;
    let old_dir = PathBuf::from(&old_dir_str);
    ensure!(
        old_dir.is_dir() && !old_dir.is_symlink(),
        "源目录不存在或为软链接: {}",
        old_dir.display()
    );
    ensure!(
        !old_dir.join(".git").exists(),
        "源目录包含独立 Git 仓库，为避免误删版本历史请手动管理"
    );

    let new_dir = paths.servers_dir.join(id);
    ensure!(
        !new_dir.exists(),
        "统一目录中已存在 `{}`，请先手动核对",
        new_dir.display()
    );

    backup_path_into(&paths.backups, &old_dir, &format!("mcp-local-{id}"))?;
    backup_path_into(&paths.backups, &paths.registry, "mcp-registry")?;
    backup_path_into(&paths.backups, &paths.codex_config, "codex-mcp-consolidate")?;
    backup_path_into(&paths.backups, &paths.agy_config, "agy-mcp-consolidate")?;

    fs::create_dir_all(&paths.servers_dir)?;
    copy_dir_recursive(&old_dir, &new_dir)?;

    let new_dir_str = new_dir.to_string_lossy().to_string();
    let result = (|| -> anyhow::Result<()> {
        let mut registry = read_registry(&paths.registry)?;
        let codex_map = read_codex_mcp_with_extras(&paths.codex_config)?;
        let agy_map = read_agy_mcp(&paths.agy_config)?;

        let base_spec = entry
            .ssot_spec
            .clone()
            .or_else(|| entry.codex_spec.clone())
            .or_else(|| entry.agy_spec.clone())
            .ok_or_else(|| anyhow::anyhow!("找不到 MCP `{id}` 的有效配置"))?;
        let rewritten_ssot_spec = rewrite_spec_prefix(&base_spec, &old_dir, &new_dir);

        let existing_reg = registry.servers.get(id).cloned();
        let live_extras = codex_map
            .get(id)
            .map(|(_, _, ex)| ex.clone())
            .unwrap_or_default();
        let merged_extras = McpCodexExtras {
            tool_timeout_sec: live_extras
                .tool_timeout_sec
                .or_else(|| existing_reg.as_ref().and_then(|r| r.codex_extras.tool_timeout_sec)),
            startup_timeout_sec: live_extras
                .startup_timeout_sec
                .or_else(|| existing_reg.as_ref().and_then(|r| r.codex_extras.startup_timeout_sec)),
        };

        let record = McpRegistryRecord {
            spec: rewritten_ssot_spec.clone(),
            description: existing_reg
                .as_ref()
                .map(|r| r.description.clone())
                .unwrap_or_default(),
            local_server_dir: Some(new_dir_str.clone()),
            codex_extras: merged_extras.clone(),
            updated_at: Utc::now().to_rfc3339(),
        };
        save_registry_record(paths, &mut registry, id, record)?;

        if let Some((codex_enabled, codex_spec, _)) = codex_map.get(id) {
            let rewritten = rewrite_spec_prefix(codex_spec, &old_dir, &new_dir);
            upsert_codex_mcp(paths, id, &rewritten, *codex_enabled, Some(&merged_extras))?;
        }
        if let Some((agy_enabled, agy_spec)) = agy_map.get(id) {
            let rewritten = rewrite_spec_prefix(agy_spec, &old_dir, &new_dir);
            if rewritten.transport != McpTransport::Sse {
                upsert_agy_mcp(paths, id, &rewritten, *agy_enabled)?;
            }
        }
        Ok(())
    })();

    if let Err(err) = result {
        let _ = fs::remove_dir_all(&new_dir);
        return Err(err);
    }

    fs::remove_dir_all(&old_dir).with_context(|| {
        format!(
            "新目录 {} 与配置已就绪，但未能删除旧目录 {}（已自动备份）",
            new_dir.display(),
            old_dir.display()
        )
    })?;

    Ok(new_dir_str)
}

#[allow(clippy::too_many_arguments)]
pub fn import_local_mcp_folder(
    paths: &McpPaths,
    id: &str,
    folder: &Path,
    command: &str,
    entry_args: Vec<String>,
    env: BTreeMap<String, String>,
    description: Option<String>,
    enable_codex: bool,
    enable_agy: bool,
) -> anyhow::Result<String> {
    validate_mcp_id(id)?;
    ensure!(
        classify_mcp(id, None, None) == McpCategory::User,
        "ID `{id}` 为保留名称"
    );
    let cmd = command.trim();
    ensure!(!cmd.is_empty(), "必须提供启动命令（例如 node 或 python3）");
    ensure!(enable_codex || enable_agy, "请至少选择一个启用的 AI 客户端");
    ensure!(
        folder.is_absolute() && folder.is_dir(),
        "请选择有效的本地 MCP 文件夹（需为绝对路径）"
    );

    let src = folder.canonicalize()?;
    let servers_canonical = if paths.servers_dir.exists() {
        paths.servers_dir.canonicalize().ok()
    } else {
        None
    };
    if let Some(ref sc) = servers_canonical {
        ensure!(
            !src.starts_with(sc) && !sc.starts_with(&src),
            "请从统一 MCP 目录外部导入文件夹"
        );
    }

    let dest = paths.servers_dir.join(id);
    ensure!(
        !dest.exists(),
        "统一目录 `{}` 中已存在同名文件夹，请更换 ID 或先删除旧目录",
        dest.display()
    );

    fs::create_dir_all(&paths.servers_dir)?;
    copy_dir_recursive(&src, &dest)?;

    let dest_str = dest.to_string_lossy().to_string();
    let resolved_args: Vec<String> = entry_args
        .into_iter()
        .map(|arg| {
            let trimmed = arg.trim();
            if trimmed.is_empty() {
                return arg;
            }
            let rel = trimmed.strip_prefix("./").unwrap_or(trimmed);
            let candidate = dest.join(rel);
            if !Path::new(trimmed).is_absolute() && candidate.exists() {
                candidate.to_string_lossy().to_string()
            } else {
                arg
            }
        })
        .collect();

    let spec = McpServerSpec {
        transport: McpTransport::Stdio,
        command: Some(cmd.to_string()),
        args: resolved_args,
        cwd: Some(dest_str.clone()),
        url: None,
        headers: BTreeMap::new(),
        env,
    };

    if let Err(err) = upsert_mcp_to_ssot_with_local_dir(
        paths,
        id,
        &spec,
        description,
        Some(dest_str.clone()),
        enable_codex,
        enable_agy,
    ) {
        let _ = fs::remove_dir_all(&dest);
        return Err(err);
    }

    Ok(dest_str)
}

pub fn delete_mcp_from_ssot(
    paths: &McpPaths,
    id: &str,
    remove_local_files: bool,
) -> anyhow::Result<()> {
    validate_mcp_id(id)?;
    delete_mcp_server(paths, id, ToolKind::Codex)?;
    delete_mcp_server(paths, id, ToolKind::Antigravity)?;

    let mut registry = read_registry(&paths.registry)?;
    if registry.servers.remove(id).is_some() {
        save_registry(paths, &registry)?;
    }

    if remove_local_files {
        let local_dir = paths.servers_dir.join(id);
        if fs::symlink_metadata(&local_dir).is_ok() {
            backup_path_into(&paths.backups, &local_dir, &format!("mcp-delete-dir-{id}"))?;
            if local_dir.is_dir() && !local_dir.is_symlink() {
                fs::remove_dir_all(&local_dir)?;
            } else {
                fs::remove_file(&local_dir)?;
            }
        }
    }
    Ok(())
}

pub fn delete_mcp_server(paths: &McpPaths, id: &str, tool: ToolKind) -> anyhow::Result<()> {
    validate_mcp_id(id)?;
    match tool {
        ToolKind::Codex => {
            if !paths.codex_config.is_file() {
                return Ok(());
            }
            backup_path_into(&paths.backups, &paths.codex_config, "codex-mcp-delete")?;
            let raw = fs::read_to_string(&paths.codex_config)?;
            let mut doc: DocumentMut = raw.parse()?;
            if let Some(servers) = doc.get_mut("mcp_servers").and_then(Item::as_table_mut) {
                servers.remove(id);
            }
            write_atomic(&paths.codex_config, &doc.to_string())?;
        }
        ToolKind::Antigravity => {
            if !paths.agy_config.is_file() {
                return Ok(());
            }
            backup_path_into(&paths.backups, &paths.agy_config, "agy-mcp-delete")?;
            let mut doc = read_agy_raw_json(&paths.agy_config)?;
            if let Some(servers) = doc["mcpServers"].as_object_mut() {
                servers.remove(id);
            }
            write_atomic(&paths.agy_config, &serde_json::to_string_pretty(&doc)?)?;
        }
    }
    Ok(())
}

fn find_entry(paths: &McpPaths, id: &str) -> anyhow::Result<McpServerEntry> {
    let inv = scan_mcp_inventory(paths)?;
    inv.user_servers
        .into_iter()
        .chain(inv.system_servers)
        .find(|e| e.id == id)
        .ok_or_else(|| anyhow::anyhow!("未找到 MCP `{id}`"))
}

fn adopt_entry_record(paths: &McpPaths, entry: &McpServerEntry) -> anyhow::Result<McpRegistryRecord> {
    let spec = entry
        .ssot_spec
        .clone()
        .or_else(|| entry.codex_spec.clone())
        .or_else(|| entry.agy_spec.clone())
        .ok_or_else(|| anyhow::anyhow!("未找到 MCP `{}` 的有效配置", entry.id))?;
    let codex_map = read_codex_mcp_with_extras(&paths.codex_config)?;
    let codex_extras = codex_map
        .get(&entry.id)
        .map(|(_, _, ex)| ex.clone())
        .unwrap_or_default();
    Ok(McpRegistryRecord {
        spec,
        description: entry.description.clone(),
        local_server_dir: entry.local_server_dir.clone(),
        codex_extras,
        updated_at: Utc::now().to_rfc3339(),
    })
}

fn classify_mcp(
    id: &str,
    codex_spec: Option<&McpServerSpec>,
    agy_spec: Option<&McpServerSpec>,
) -> McpCategory {
    if id == "agy-bridge" || id == "codex-agy-bridge" {
        return McpCategory::SingleSideBridge;
    }
    if id == "node_repl" || id == "computer-use" {
        return McpCategory::HostBuiltin;
    }
    let is_app_bundle_cmd = |spec: &McpServerSpec| {
        spec.transport == McpTransport::Stdio
            && spec.command.as_deref().is_some_and(|cmd| {
                cmd.contains("/Applications/ChatGPT.app/")
                    || cmd.contains("/Applications/Antigravity.app/")
                    || cmd.contains("Codex Computer Use.app")
            })
    };
    if codex_spec.is_some_and(is_app_bundle_cmd) || agy_spec.is_some_and(is_app_bundle_cmd) {
        return McpCategory::HostBuiltin;
    }
    McpCategory::User
}

fn resolve_client_status(
    client_spec: Option<&McpServerSpec>,
    ssot_spec: Option<&McpServerSpec>,
) -> McpSyncStatus {
    match (client_spec, ssot_spec) {
        (None, _) => McpSyncStatus::Missing,
        (Some(_), None) => McpSyncStatus::LocalOnly,
        (Some(cs), Some(ss)) if cs == ss => McpSyncStatus::SyncedToSsot,
        (Some(_), Some(_)) => McpSyncStatus::Differs,
    }
}

fn normalize_spec(spec: &McpServerSpec) -> McpServerSpec {
    McpServerSpec {
        transport: spec.transport,
        command: spec.command.clone().filter(|s| !s.trim().is_empty()),
        args: spec.args.clone(),
        cwd: spec.cwd.clone().filter(|s| !s.trim().is_empty()),
        url: spec.url.clone().filter(|s| !s.trim().is_empty()),
        headers: spec.headers.clone(),
        env: spec.env.clone(),
    }
}

fn detect_consolidatable_local_dir(paths: &McpPaths, spec: &McpServerSpec) -> Option<PathBuf> {
    if spec.transport != McpTransport::Stdio {
        return None;
    }
    let codex_root = canonical_or_raw(&paths.codex_root);
    let gemini_cfg_root = canonical_or_raw(&paths.gemini_root.join("config"));
    let servers_root = canonical_or_raw(&paths.servers_dir);

    let reserved = [
        "plugins",
        "skills",
        "sidecars",
        "rules",
        "projects",
        "computer-use",
        "agy-bridge-mcp",
        "node_modules",
        "antigravity",
        "cache",
    ];

    let candidates = spec
        .cwd
        .iter()
        .chain(spec.args.iter())
        .chain(spec.command.iter());

    for raw in candidates {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('-') {
            continue;
        }
        let expanded = expand_tilde_path(trimmed);
        if !expanded.is_absolute() {
            continue;
        }
        let resolved = canonical_or_raw(&expanded);
        if resolved.starts_with(&servers_root) {
            continue;
        }
        let root = if resolved.starts_with(&codex_root) {
            &codex_root
        } else if resolved.starts_with(&gemini_cfg_root) {
            &gemini_cfg_root
        } else {
            continue;
        };
        let Ok(rel) = resolved.strip_prefix(root) else {
            continue;
        };
        let Some(first) = rel.components().next() else {
            continue;
        };
        let leaf = first.as_os_str().to_string_lossy();
        if leaf.is_empty() || leaf.starts_with('.') || reserved.contains(&leaf.as_ref()) {
            continue;
        }
        let dir = root.join(first);
        let Ok(meta) = fs::symlink_metadata(&dir) else {
            continue;
        };
        if meta.is_dir() && !meta.file_type().is_symlink() && !dir.join(".git").exists() {
            return Some(dir);
        }
    }
    None
}

fn canonical_or_raw(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

fn expand_tilde_path(raw: &str) -> PathBuf {
    if let Some(rel) = raw.strip_prefix("~/") {
        home_dir().join(rel)
    } else {
        PathBuf::from(raw)
    }
}

fn rewrite_spec_prefix(spec: &McpServerSpec, old_dir: &Path, new_dir: &Path) -> McpServerSpec {
    let old_prefixes = prefix_variants(old_dir);
    let canon_old = canonical_or_raw(old_dir);
    let new_str = new_dir.to_string_lossy();
    let rewrite = |value: &str| -> String {
        for old in &old_prefixes {
            if value == old {
                return new_str.to_string();
            }
            if let Some(rest) = value.strip_prefix(old) {
                if rest.starts_with('/') || rest.starts_with('\\') {
                    return format!("{new_str}{rest}");
                }
            }
        }
        let expanded = expand_tilde_path(value.trim());
        if expanded.is_absolute() {
            let canon_val = canonical_or_raw(&expanded);
            if canon_val == canon_old {
                return new_str.to_string();
            }
            if let Ok(rel) = canon_val.strip_prefix(&canon_old) {
                return new_dir.join(rel).to_string_lossy().to_string();
            }
        }
        value.to_string()
    };

    McpServerSpec {
        transport: spec.transport,
        command: spec.command.as_deref().map(rewrite),
        args: spec.args.iter().map(|a| rewrite(a)).collect(),
        cwd: spec.cwd.as_deref().map(rewrite).filter(|s| !s.trim().is_empty()),
        url: spec.url.clone(),
        headers: spec.headers.clone(),
        env: spec.env.clone(),
    }
}

fn prefix_variants(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let raw = dir.to_string_lossy().trim_end_matches('/').to_string();
    if !raw.is_empty() {
        out.push(raw.clone());
    }
    if let Ok(canon) = dir.canonicalize() {
        let s = canon.to_string_lossy().trim_end_matches('/').to_string();
        if !s.is_empty() && !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

fn read_registry(path: &Path) -> anyhow::Result<McpRegistry> {
    let raw = match fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(McpRegistry::default()),
        Err(e) => return Err(e.into()),
    };
    if raw.trim().is_empty() {
        return Ok(McpRegistry::default());
    }
    serde_json::from_str(&raw).context("解析 ~/.duet/mcp/registry.json 失败")
}

fn save_registry_record(
    paths: &McpPaths,
    registry: &mut McpRegistry,
    id: &str,
    record: McpRegistryRecord,
) -> anyhow::Result<()> {
    registry.servers.insert(id.to_string(), record);
    save_registry(paths, registry)
}

fn save_registry(paths: &McpPaths, registry: &McpRegistry) -> anyhow::Result<()> {
    if paths.registry.is_file() {
        backup_path_into(&paths.backups, &paths.registry, "mcp-registry")?;
    }
    write_atomic(&paths.registry, &serde_json::to_string_pretty(registry)?)
}

fn upsert_codex_mcp(
    paths: &McpPaths,
    id: &str,
    spec: &McpServerSpec,
    enabled: bool,
    extras: Option<&McpCodexExtras>,
) -> anyhow::Result<()> {
    let normalized = normalize_spec(spec);
    validate_spec(&normalized)?;
    backup_path_into(&paths.backups, &paths.codex_config, "codex-mcp-upsert")?;
    let raw = match fs::read_to_string(&paths.codex_config) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.into()),
    };
    let mut doc: DocumentMut = if raw.trim().is_empty() {
        DocumentMut::new()
    } else {
        raw.parse()?
    };

    if !doc.contains_key("mcp_servers") {
        doc["mcp_servers"] = Item::Table(Table::new());
    }
    let servers = doc["mcp_servers"]
        .as_table_mut()
        .ok_or_else(|| anyhow::anyhow!("Codex [mcp_servers] 不是有效 TOML 表"))?;

    let is_new = servers.get(id).and_then(Item::as_table).is_none();
    if is_new {
        servers[id] = Item::Table(Table::new());
    }
    let tbl = servers
        .get_mut(id)
        .and_then(Item::as_table_mut)
        .ok_or_else(|| anyhow::anyhow!("Codex [mcp_servers.{id}] 不是有效 TOML 表"))?;

    match normalized.transport {
        McpTransport::Stdio => {
            tbl.remove("type");
            tbl.remove("url");
            tbl.remove("http_headers");
            tbl.remove("headers");

            if let Some(cmd) = &normalized.command {
                tbl["command"] = toml_edit::value(cmd.as_str());
            }
            let mut args = Array::new();
            for a in &normalized.args {
                args.push(a.as_str());
            }
            tbl["args"] = toml_edit::value(args);
            if let Some(cwd) = normalized.cwd.as_deref() {
                tbl["cwd"] = toml_edit::value(cwd);
            } else {
                tbl.remove("cwd");
            }
            if !normalized.env.is_empty() {
                let mut env_tbl = Table::new();
                for (k, v) in &normalized.env {
                    env_tbl[k.as_str()] = toml_edit::value(v.as_str());
                }
                tbl["env"] = Item::Table(env_tbl);
            } else {
                tbl.remove("env");
            }
        }
        McpTransport::Http | McpTransport::Sse => {
            tbl.remove("command");
            tbl.remove("args");
            tbl.remove("cwd");
            tbl.remove("env");
            tbl.remove("headers");

            if normalized.transport == McpTransport::Sse {
                tbl["type"] = toml_edit::value("sse");
            } else {
                tbl.remove("type");
            }
            if let Some(url) = &normalized.url {
                tbl["url"] = toml_edit::value(url.as_str());
            }
            if !normalized.headers.is_empty() {
                let mut hdr_tbl = Table::new();
                for (k, v) in &normalized.headers {
                    hdr_tbl[k.as_str()] = toml_edit::value(v.as_str());
                }
                tbl["http_headers"] = Item::Table(hdr_tbl);
            } else {
                tbl.remove("http_headers");
            }
        }
    }

    if is_new {
        if let Some(ex) = extras {
            if let Some(secs) = ex.tool_timeout_sec {
                tbl["tool_timeout_sec"] = toml_edit::value(secs);
            }
            if let Some(secs) = ex.startup_timeout_sec {
                tbl["startup_timeout_sec"] = toml_edit::value(secs);
            }
        }
    }

    if enabled {
        tbl.remove("enabled");
    } else {
        tbl["enabled"] = toml_edit::value(false);
    }
    write_atomic(&paths.codex_config, &doc.to_string())?;
    Ok(())
}

fn upsert_agy_mcp(
    paths: &McpPaths,
    id: &str,
    spec: &McpServerSpec,
    enabled: bool,
) -> anyhow::Result<()> {
    let normalized = normalize_spec(spec);
    validate_spec(&normalized)?;
    if normalized.transport == McpTransport::Sse {
        anyhow::bail!("Antigravity 仅支持 stdio 与 streamable HTTP 传输，不支持 SSE");
    }
    backup_path_into(&paths.backups, &paths.agy_config, "agy-mcp-upsert")?;
    let mut doc = read_agy_raw_json(&paths.agy_config)?;
    let servers = doc["mcpServers"]
        .as_object_mut()
        .ok_or_else(|| anyhow::anyhow!("Invalid Antigravity mcpServers"))?;

    let mut obj = servers
        .get(id)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();

    match normalized.transport {
        McpTransport::Stdio => {
            obj.remove("url");
            obj.remove("serverUrl");
            obj.remove("headers");
            obj.remove("type");

            if let Some(cmd) = &normalized.command {
                obj.insert("command".into(), json!(cmd));
            }
            if !normalized.args.is_empty() {
                obj.insert("args".into(), json!(normalized.args));
            } else {
                obj.remove("args");
            }
            if let Some(cwd) = normalized.cwd.as_deref() {
                obj.insert("cwd".into(), json!(cwd));
            } else {
                obj.remove("cwd");
            }
            if !normalized.env.is_empty() {
                obj.insert("env".into(), json!(normalized.env));
            } else {
                obj.remove("env");
            }
        }
        McpTransport::Http => {
            obj.remove("command");
            obj.remove("args");
            obj.remove("cwd");
            obj.remove("env");
            obj.remove("serverUrl");
            if obj.get("type").and_then(Value::as_str) == Some("sse") {
                obj.remove("type");
            }
            if let Some(url) = &normalized.url {
                obj.insert("url".into(), json!(url));
            }
            if !normalized.headers.is_empty() {
                obj.insert("headers".into(), json!(normalized.headers));
            } else {
                obj.remove("headers");
            }
        }
        McpTransport::Sse => unreachable!(),
    }

    if enabled {
        obj.remove("disabled");
    } else {
        obj.insert("disabled".into(), json!(true));
    }
    servers.insert(id.to_string(), Value::Object(obj));
    write_atomic(&paths.agy_config, &serde_json::to_string_pretty(&doc)?)?;
    Ok(())
}

type CodexMcpMap = BTreeMap<String, (bool, McpServerSpec, McpCodexExtras)>;

fn read_codex_mcp_with_extras(path: &Path) -> anyhow::Result<CodexMcpMap> {
    let mut map = BTreeMap::new();
    let raw = match fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(map),
        Err(e) => return Err(e.into()),
    };
    if raw.trim().is_empty() {
        return Ok(map);
    }
    let doc: DocumentMut = raw
        .parse()
        .map_err(|e| anyhow::anyhow!("解析 Codex config.toml 失败: {e}"))?;

    let Some(servers) = doc.get("mcp_servers").and_then(Item::as_table) else {
        return Ok(map);
    };
    for (id, item) in servers.iter() {
        let Some(tbl) = item.as_table() else {
            continue;
        };
        let enabled = tbl.get("enabled").and_then(Item::as_bool).unwrap_or(true);
        let transport = match tbl.get("type").and_then(Item::as_str) {
            Some("sse") => McpTransport::Sse,
            Some("http") => McpTransport::Http,
            Some("stdio") => McpTransport::Stdio,
            _ => {
                if tbl.contains_key("url") {
                    McpTransport::Http
                } else {
                    McpTransport::Stdio
                }
            }
        };

        let command = tbl
            .get("command")
            .and_then(Item::as_str)
            .map(str::to_string)
            .filter(|s| !s.trim().is_empty());
        let args = tbl
            .get("args")
            .and_then(Item::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let cwd = tbl
            .get("cwd")
            .and_then(Item::as_str)
            .map(str::to_string)
            .filter(|s| !s.trim().is_empty());
        let url = tbl
            .get("url")
            .and_then(Item::as_str)
            .map(str::to_string)
            .filter(|s| !s.trim().is_empty());
        let env = extract_toml_string_map(tbl.get("env").and_then(Item::as_table));
        let headers = extract_toml_string_map(
            tbl.get("http_headers")
                .or_else(|| tbl.get("headers"))
                .and_then(Item::as_table),
        );
        let extras = McpCodexExtras {
            tool_timeout_sec: tbl.get("tool_timeout_sec").and_then(Item::as_integer),
            startup_timeout_sec: tbl.get("startup_timeout_sec").and_then(Item::as_integer),
        };

        map.insert(
            id.to_string(),
            (
                enabled,
                McpServerSpec {
                    transport,
                    command,
                    args,
                    cwd,
                    url,
                    headers,
                    env,
                },
                extras,
            ),
        );
    }
    Ok(map)
}

fn extract_toml_string_map(tbl: Option<&Table>) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let Some(tbl) = tbl else {
        return out;
    };
    for (k, v) in tbl.iter() {
        if let Some(s) = v.as_str() {
            out.insert(k.to_string(), s.to_string());
        }
    }
    out
}

fn read_agy_raw_json(path: &Path) -> anyhow::Result<Value> {
    let text = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(json!({"mcpServers": {}})),
        Err(e) => return Err(e.into()),
    };
    if text.trim().is_empty() {
        return Ok(json!({"mcpServers": {}}));
    }
    let mut val: Value = serde_json::from_str(&text)
        .map_err(|e| anyhow::anyhow!("解析 Antigravity mcp_config.json 失败: {e}"))?;
    if !val.is_object() {
        anyhow::bail!("Antigravity mcp_config.json 根节点必须是 JSON 对象");
    }
    if val.get("mcpServers").is_none() {
        val["mcpServers"] = json!({});
    }
    Ok(val)
}

fn read_agy_mcp(path: &Path) -> anyhow::Result<BTreeMap<String, (bool, McpServerSpec)>> {
    let mut map = BTreeMap::new();
    let doc = read_agy_raw_json(path)?;
    let Some(servers) = doc["mcpServers"].as_object() else {
        return Ok(map);
    };
    for (id, val) in servers {
        let Some(obj) = val.as_object() else {
            continue;
        };
        let disabled = obj.get("disabled").and_then(Value::as_bool).unwrap_or(false);
        if let Ok(spec) = parse_json_server_object(obj) {
            map.insert(id.clone(), (!disabled, spec));
        }
    }
    Ok(map)
}

fn is_single_server_object(obj: &serde_json::Map<String, Value>) -> bool {
    obj.contains_key("command") || obj.contains_key("url") || obj.contains_key("serverUrl")
}

fn parse_json_server_object(obj: &serde_json::Map<String, Value>) -> anyhow::Result<McpServerSpec> {
    let url = obj
        .get("url")
        .or_else(|| obj.get("serverUrl"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .filter(|s| !s.trim().is_empty());
    let transport = match obj.get("type").and_then(Value::as_str) {
        Some("sse") => McpTransport::Sse,
        Some("http") | Some("streamableHttp") | Some("streamable-http") => McpTransport::Http,
        Some("stdio") => McpTransport::Stdio,
        _ if url.is_some() => McpTransport::Http,
        _ => McpTransport::Stdio,
    };
    let command = obj
        .get("command")
        .and_then(Value::as_str)
        .map(str::to_string)
        .filter(|s| !s.trim().is_empty());
    let args = obj
        .get("args")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let cwd = obj
        .get("cwd")
        .and_then(Value::as_str)
        .map(str::to_string)
        .filter(|s| !s.trim().is_empty());
    let env = extract_json_string_map(obj.get("env").and_then(Value::as_object));
    let headers = extract_json_string_map(
        obj.get("headers")
            .or_else(|| obj.get("http_headers"))
            .and_then(Value::as_object),
    );
    Ok(McpServerSpec {
        transport,
        command,
        args,
        cwd,
        url,
        headers,
        env,
    })
}

fn extract_json_string_map(
    obj: Option<&serde_json::Map<String, Value>>,
) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let Some(obj) = obj else {
        return out;
    };
    for (k, v) in obj {
        if let Some(s) = v.as_str() {
            out.insert(k.clone(), s.to_string());
        }
    }
    out
}

fn collect_plugin_mcps(paths: &McpPaths) -> Vec<PluginMcpEntry> {
    let mut out = Vec::new();

    if paths.agy_plugins.is_dir() {
        if let Ok(entries) = fs::read_dir(&paths.agy_plugins) {
            for entry in entries.flatten() {
                let p = entry.path();
                if !p.is_dir() {
                    continue;
                }
                let plugin_name = entry.file_name().to_string_lossy().to_string();
                let manifest = p.join("mcp_config.json");
                if manifest.is_file() {
                    if let Ok(map) = read_agy_mcp(&manifest) {
                        for (id, (_, spec)) in map {
                            out.push(PluginMcpEntry {
                                tool: ToolKind::Antigravity,
                                plugin_name: plugin_name.clone(),
                                id,
                                transport: spec.transport,
                                summary: summarize_spec(&spec),
                                path: manifest.to_string_lossy().to_string(),
                            });
                        }
                    }
                }
            }
        }
    }

    if paths.codex_plugins.is_dir() {
        let mut manifests = Vec::new();
        find_files_named(&paths.codex_plugins, ".mcp.json", 0, 5, &mut manifests);
        manifests.sort();
        let mut dedup: BTreeMap<(String, String), PluginMcpEntry> = BTreeMap::new();
        for manifest in manifests {
            let plugin_name = infer_codex_plugin_name(&paths.codex_plugins, &manifest);
            if let Ok(map) = read_agy_mcp(&manifest) {
                for (id, (_, spec)) in map {
                    dedup.insert(
                        (plugin_name.clone(), id.clone()),
                        PluginMcpEntry {
                            tool: ToolKind::Codex,
                            plugin_name: plugin_name.clone(),
                            id,
                            transport: spec.transport,
                            summary: summarize_spec(&spec),
                            path: manifest.to_string_lossy().to_string(),
                        },
                    );
                }
            }
        }
        out.extend(dedup.into_values());
    }

    out.sort_by(|a, b| {
        a.tool
            .as_str()
            .cmp(b.tool.as_str())
            .then_with(|| a.plugin_name.cmp(&b.plugin_name))
            .then_with(|| a.id.cmp(&b.id))
    });
    out
}

fn find_files_named(
    dir: &Path,
    target_name: &str,
    depth: usize,
    max_depth: usize,
    out: &mut Vec<PathBuf>,
) {
    if depth > max_depth {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        let path = entry.path();
        if name_str == target_name && path.is_file() {
            out.push(path);
            continue;
        }
        if name_str.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            find_files_named(&path, target_name, depth + 1, max_depth, out);
        }
    }
}

fn infer_codex_plugin_name(plugins_root: &Path, manifest: &Path) -> String {
    let dir = manifest.parent().unwrap_or(manifest);
    let rel = dir.strip_prefix(plugins_root).unwrap_or(dir);
    let parts: Vec<String> = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().to_string())
        .collect();
    if parts.first().map(String::as_str) == Some("cache") && parts.len() >= 3 {
        return parts[2].clone();
    }
    parts
        .first()
        .cloned()
        .unwrap_or_else(|| "plugin".to_string())
}

fn summarize_spec(spec: &McpServerSpec) -> String {
    match spec.transport {
        McpTransport::Stdio => {
            let mut parts = Vec::new();
            if let Some(cmd) = &spec.command {
                parts.push(cmd.clone());
            }
            parts.extend(spec.args.clone());
            parts.join(" ")
        }
        McpTransport::Http | McpTransport::Sse => spec.url.clone().unwrap_or_default(),
    }
}

fn validate_mcp_id(id: &str) -> anyhow::Result<()> {
    let trimmed = id.trim();
    if trimmed.is_empty()
        || trimmed != id
        || trimmed.contains(['/', '\\', '.'])
        || trimmed.contains("..")
    {
        anyhow::bail!("非法的 MCP ID: {id}");
    }
    Ok(())
}

fn validate_spec(spec: &McpServerSpec) -> anyhow::Result<()> {
    match spec.transport {
        McpTransport::Stdio => {
            if spec
                .command
                .as_deref()
                .map(str::trim)
                .unwrap_or("")
                .is_empty()
            {
                anyhow::bail!("stdio 类型 MCP 必须提供 command");
            }
        }
        McpTransport::Http | McpTransport::Sse => {
            if spec.url.as_deref().map(str::trim).unwrap_or("").is_empty() {
                anyhow::bail!("HTTP/SSE 类型 MCP 必须提供 url");
            }
        }
    }
    Ok(())
}

pub(crate) fn write_atomic(path: &Path, content: &str) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp.duet");
    fs::write(&tmp, content)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn preserves_codex_comments_and_extra_keys_on_ssot_roundtrip() {
        let tmp = tempdir().unwrap();
        let paths = McpPaths::for_test(tmp.path());
        fs::create_dir_all(paths.codex_config.parent().unwrap()).unwrap();
        fs::create_dir_all(paths.agy_config.parent().unwrap()).unwrap();

        fs::write(
            &paths.codex_config,
            "# keep top comment\nmodel = \"gpt-6.3\"\n\n[mcp_servers.qmd]\ncommand = \"node\"\nargs = [\"qmd.js\", \"mcp\"]\ntool_timeout_sec = 900\nstartup_timeout_sec = 45\nenv_vars = [\"CUSTOM_VAR\"]\n",
        )
        .unwrap();
        fs::write(&paths.agy_config, "").unwrap();

        let report = set_mcp_shared(&paths, vec!["qmd".into()], true);
        assert_eq!(report.completed, vec!["qmd"]);
        assert!(report.failed.is_empty());

        let toml_after = fs::read_to_string(&paths.codex_config).unwrap();
        assert!(toml_after.contains("# keep top comment"));
        assert!(toml_after.contains("tool_timeout_sec = 900"));
        assert!(toml_after.contains("startup_timeout_sec = 45"));
        assert!(toml_after.contains("CUSTOM_VAR"));

        // Toggle Codex off then back on -> extras should survive via registry
        toggle_mcp_client(&paths, "qmd", ToolKind::Codex, false).unwrap();
        assert!(!list_mcp_servers(&paths)
            .unwrap()
            .into_iter()
            .find(|e| e.id == "qmd")
            .unwrap()
            .codex_configured);

        toggle_mcp_client(&paths, "qmd", ToolKind::Codex, true).unwrap();
        let toml_readded = fs::read_to_string(&paths.codex_config).unwrap();
        assert!(toml_readded.contains("tool_timeout_sec = 900"));
        assert!(toml_readded.contains("startup_timeout_sec = 45"));
        assert!(paths.registry.is_file());
    }

    #[test]
    fn classifies_host_builtins_and_bridges_and_excludes_from_auto_share() {
        let tmp = tempdir().unwrap();
        let paths = McpPaths::for_test(tmp.path());
        fs::create_dir_all(paths.codex_config.parent().unwrap()).unwrap();
        fs::write(
            &paths.codex_config,
            r#"
[mcp_servers.node_repl]
command = "/Applications/ChatGPT.app/Contents/Resources/cua_node/bin/node_repl"
args = []

[mcp_servers.computer-use]
command = "./Codex Computer Use.app/Contents/MacOS/SkyComputerUseClient"
args = ["mcp"]
enabled = false

[mcp_servers.agy-bridge]
command = "/usr/bin/python3"
args = ["/Users/test/.codex/agy-bridge-mcp/server.py"]

[mcp_servers.codex-agy-bridge]
command = "uvx"
args = ["codex-agy-bridge@latest"]

[mcp_servers.rea]
command = "npx"
args = ["-y", "rea-agents@6.7.0", "mcp"]
"#,
        )
        .unwrap();

        let inv = scan_mcp_inventory(&paths).unwrap();
        assert_eq!(inv.user_servers.len(), 1);
        assert_eq!(inv.user_servers[0].id, "rea");
        assert_eq!(inv.system_servers.len(), 4);

        let report = set_mcp_shared(&paths, vec!["agy-bridge".into(), "node_repl".into()], true);
        assert!(report.completed.is_empty());
        assert_eq!(report.failed.len(), 2);

        let journal = tmp.path().join("duet/mcp-discovery.json");
        discovery::update(&paths, &journal, None, None, None).unwrap();
        let upd = discovery::update(&paths, &journal, None, None, None).unwrap();
        assert!(upd.view.pending.is_empty());
    }

    #[test]
    fn parses_mcp_json_snippets_all_formats() {
        let tmp = tempdir().unwrap();
        let paths = McpPaths::for_test(tmp.path());

        let ids1 = import_mcp_json(
            &paths,
            r#"{"mcpServers":{"context7":{"command":"npx","args":["-y","@upstash/context7-mcp"]}}}"#,
            None,
            true,
            true,
        )
        .unwrap();
        assert_eq!(ids1, vec!["context7"]);

        let ids2 = import_mcp_json(
            &paths,
            r#"{"fetch":{"url":"https://example.com/mcp"}}"#,
            None,
            true,
            true,
        )
        .unwrap();
        assert_eq!(ids2, vec!["fetch"]);

        let ids3 = import_mcp_json(
            &paths,
            r#"{"command":"uvx","args":["mcp-server-git"]}"#,
            Some("git-mcp"),
            true,
            true,
        )
        .unwrap();
        assert_eq!(ids3, vec!["git-mcp"]);

        let sse_err = import_mcp_json(
            &paths,
            r#"{"legacy-sse":{"type":"sse","url":"https://example.com/sse"}}"#,
            None,
            true,
            true,
        )
        .unwrap_err()
        .to_string();
        assert!(sse_err.contains("SSE"));
    }

    #[test]
    fn consolidates_local_mcp_dir_without_duplicate_and_rewrites_paths() {
        let tmp = tempdir().unwrap();
        let paths = McpPaths::for_test(tmp.path());
        let old_dir = paths.codex_root.join("workbuddy-mcp");
        fs::create_dir_all(&old_dir).unwrap();
        let old_script = old_dir.join("server.mjs");
        fs::write(&old_script, "console.log('ok');").unwrap();

        fs::create_dir_all(paths.agy_config.parent().unwrap()).unwrap();
        fs::write(
            &paths.codex_config,
            format!(
                "[mcp_servers.workbuddy]\ncommand = \"node\"\nargs = [\"{}\"]\ntool_timeout_sec = 900\n",
                old_script.display()
            ),
        )
        .unwrap();
        fs::write(&paths.agy_config, "{\"mcpServers\":{}}").unwrap();

        let inv0 = scan_mcp_inventory(&paths).unwrap();
        let wb0 = inv0
            .user_servers
            .iter()
            .find(|e| e.id == "workbuddy")
            .unwrap();
        assert!(wb0.consolidatable_local_dir.is_some());

        let unified = consolidate_local_mcp(&paths, "workbuddy").unwrap();
        let expected_dir = paths.servers_dir.join("workbuddy");
        assert_eq!(unified, expected_dir.to_string_lossy());
        assert!(expected_dir.join("server.mjs").is_file());
        assert!(!old_dir.exists());

        let toml_after = fs::read_to_string(&paths.codex_config).unwrap();
        assert!(toml_after.contains(&expected_dir.join("server.mjs").to_string_lossy().to_string()));
        assert!(toml_after.contains("tool_timeout_sec = 900"));
        assert!(!crate::backup::list_backups_in(&paths.backups).is_empty());

        let reg = read_registry(&paths.registry).unwrap();
        let rec = &reg.servers["workbuddy"];
        assert_eq!(rec.local_server_dir.as_deref(), Some(unified.as_str()));
        assert_eq!(
            rec.spec.args,
            vec![expected_dir.join("server.mjs").to_string_lossy().to_string()]
        );
    }

    #[test]
    fn imports_local_mcp_folder_resolves_relative_entry_and_syncs_both() {
        let tmp = tempdir().unwrap();
        let paths = McpPaths::for_test(tmp.path());
        let src_dir = tmp.path().join("downloads/my-local-mcp");
        fs::create_dir_all(&src_dir).unwrap();
        fs::write(src_dir.join("server.mjs"), "console.log('hi');").unwrap();

        let dest = import_local_mcp_folder(
            &paths,
            "my-local-mcp",
            &src_dir,
            "node",
            vec!["server.mjs".into(), "--flag".into()],
            BTreeMap::new(),
            Some("本地测试 MCP".into()),
            true,
            true,
        )
        .unwrap();

        let expected_script = paths
            .servers_dir
            .join("my-local-mcp/server.mjs")
            .to_string_lossy()
            .to_string();
        let inv = scan_mcp_inventory(&paths).unwrap();
        let item = inv
            .user_servers
            .iter()
            .find(|e| e.id == "my-local-mcp")
            .unwrap();
        assert!(item.in_ssot);
        assert_eq!(item.local_server_dir.as_deref(), Some(dest.as_str()));
        assert_eq!(
            item.codex_spec.as_ref().unwrap().args,
            vec![expected_script.clone(), "--flag".to_string()]
        );
        assert_eq!(
            item.agy_spec.as_ref().unwrap().args,
            vec![expected_script, "--flag".to_string()]
        );
        assert!(src_dir.join("server.mjs").is_file());
    }

    #[test]
    fn mcp_discovery_seeds_baseline_and_auto_shares_or_pends() {
        let tmp = tempdir().unwrap();
        let paths = McpPaths::for_test(tmp.path());
        let journal = tmp.path().join("duet/mcp-discovery.json");
        fs::create_dir_all(paths.codex_config.parent().unwrap()).unwrap();
        fs::create_dir_all(paths.agy_config.parent().unwrap()).unwrap();

        fs::write(
            &paths.codex_config,
            "[mcp_servers.initial]\ncommand = \"npx\"\nargs = [\"-y\", \"init\"]\n",
        )
        .unwrap();
        fs::write(&paths.agy_config, "{\"mcpServers\":{}}").unwrap();

        // First poll seeds baseline with no pending notifications
        let seed = discovery::update(&paths, &journal, None, None, None).unwrap();
        assert!(seed.view.pending.is_empty());

        // Add manual stdio MCP in Antigravity -> appears in pending when auto_share=false
        fs::write(
            &paths.agy_config,
            r#"{"mcpServers":{"manual-srv":{"command":"npx","args":["-y","manual-srv"]}}}"#,
        )
        .unwrap();
        let p1 = discovery::update(&paths, &journal, None, None, None).unwrap();
        assert!(p1.view.pending.contains_key("manual-srv"));
        assert_eq!(p1.found, vec!["manual-srv"]);

        // Enable auto_share and add another stdio MCP + an incompatible SSE MCP
        discovery::update(&paths, &journal, Some(true), Some("manual-srv"), None).unwrap();
        fs::write(
            &paths.codex_config,
            r#"
[mcp_servers.initial]
command = "npx"
args = ["-y", "init"]

[mcp_servers.auto-ok]
command = "uvx"
args = ["auto-ok"]

[mcp_servers.sse-only]
type = "sse"
url = "https://example.com/sse"
"#,
        )
        .unwrap();

        let p2 = discovery::update(&paths, &journal, None, None, None).unwrap();
        assert_eq!(p2.shared, vec!["auto-ok"]);
        assert!(!p2.view.pending.contains_key("auto-ok"));
        assert!(p2
            .view
            .pending
            .get("sse-only")
            .and_then(|i| i.error.as_deref())
            .is_some_and(|e| e.contains("SSE")));

        let inv = scan_mcp_inventory(&paths).unwrap();
        let ok = inv.user_servers.iter().find(|e| e.id == "auto-ok").unwrap();
        assert!(ok.in_ssot);
        assert!(ok.codex_configured && ok.agy_configured);
    }

    #[test]
    fn syncs_dual_ai_mcp_recognition_rules_idempotently() {
        let tmp = tempdir().unwrap();
        let paths = McpPaths::for_test(tmp.path());
        fs::create_dir_all(paths.codex_agents_md.parent().unwrap()).unwrap();
        fs::create_dir_all(paths.agy_rules_md.parent().unwrap()).unwrap();
        fs::write(&paths.codex_agents_md, "# Existing Codex Rules\n").unwrap();
        fs::write(&paths.agy_rules_md, "# Existing Gemini Rules\n").unwrap();

        let st0 = check_mcp_agent_rules(&paths);
        assert!(!st0.codex_configured);
        assert!(!st0.agy_configured);

        let st1 = sync_mcp_agent_rules(&paths).unwrap();
        assert!(st1.codex_configured);
        assert!(st1.agy_configured);

        let codex1 = fs::read_to_string(&paths.codex_agents_md).unwrap();
        let agy1 = fs::read_to_string(&paths.agy_rules_md).unwrap();
        assert!(codex1.contains("# Existing Codex Rules"));
        assert!(codex1.contains("~/.duet/mcp/registry.json"));
        assert!(agy1.contains("# Existing Gemini Rules"));
        assert!(agy1.contains("~/.duet/mcp/servers/<mcp-id>/"));
        assert!(!crate::backup::list_backups_in(&paths.backups).is_empty());

        // Second sync is idempotent (only 1 start marker)
        sync_mcp_agent_rules(&paths).unwrap();
        let codex2 = fs::read_to_string(&paths.codex_agents_md).unwrap();
        assert_eq!(codex2.matches(rules_sync::MCP_RULE_START).count(), 1);
        assert_eq!(codex2, codex1);
    }
}
