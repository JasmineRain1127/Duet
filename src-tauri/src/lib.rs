mod commands;
mod fs_watch;
mod mcp_worker;
mod pinland;
mod prices;
mod skill_worker;
mod state;
mod sync;
mod translation;
mod tray;
mod tray_icon;
#[doc(hidden)]
pub mod tray_panel;

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use duet_core::snapshot::load_cached_snapshot_with_identity;
use tauri::{Emitter, Manager, WindowEvent};

use crate::state::AppState;
use crate::tray::build_tray;

static LAST_INTERNAL_CLOSE: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();

pub(crate) fn mark_internal_window_close() {
    if let Ok(mut slot) = LAST_INTERNAL_CLOSE.get_or_init(|| Mutex::new(None)).lock() {
        *slot = Some(Instant::now());
    }
}

fn take_recent_internal_window_close() -> bool {
    let Ok(mut slot) = LAST_INTERNAL_CLOSE.get_or_init(|| Mutex::new(None)).lock() else {
        return false;
    };
    slot.take()
        .is_some_and(|at| at.elapsed() < Duration::from_secs(2))
}

// Watch the parent, not an inode. The bridge atomically replaces progress.json.
// No reads or work are triggered when the progress page is not mounted.
fn watch_collaboration(app: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        let Some(root) = duet_core::collaboration::watch_root() else {
            return;
        };
        let Some((_watcher, notify)) = fs_watch::watch_paths(
            "app.duetdesk.duet.collaboration",
            &[root],
            0.4,
            |path| path.ends_with("/view/progress.json"),
        ) else {
            return;
        };
        loop {
            notify.notified().await;
            let _ = app.emit_to("main", "duet://collaboration-changed", ());
        }
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Keep OS thread footprint small for a background menu-bar app.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(4)
        .enable_all()
        .build()
        .expect("failed to build tokio runtime");
    tauri::async_runtime::set(runtime.handle().clone());

    prices::load_cache();
    let (initial_snapshot, switched_on_startup) =
        tauri::async_runtime::block_on(load_cached_snapshot_with_identity());

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .manage(AppState::new(initial_snapshot.clone()))
        .setup(move |app| {
            #[cfg(target_os = "macos")]
            if let Some(window) = app.get_webview_window("main") {
                // Wry also clears drawsBackground on the live WKWebView through this setter.
                window.set_background_color(Some(tauri::window::Color(0, 0, 0, 0)))?;
            }
            // Do not eagerly create the tray popover WKWebView at startup; create lazily on click.
            build_tray(app.handle(), &initial_snapshot)?;
            tray::spawn_foreground_watcher(app.handle().clone());
            watch_collaboration(app.handle().clone());
            skill_worker::start(app.handle().clone());
            mcp_worker::start(app.handle().clone());
            tauri::async_runtime::spawn_blocking(|| {
                let _ = duet_core::backup::prune_backups();
            });
            sync::start(app.handle().clone(), switched_on_startup);
            pinland::start(app.handle().clone());
            if std::env::args_os().any(|v| v == "--connect-pinland") {
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(message) = pinland::configure_pinland(handle, true).await {
                        eprintln!("{message}");
                    }
                });
            }
            Ok(())
        })
        .on_window_event(|window, event| match event {
            WindowEvent::CloseRequested { .. } if window.label() == "main" => {
                // Allow the main WKWebView to destroy cleanly instead of staying hidden with a 60Hz CVDisplayLink.
                mark_internal_window_close();
            }
            WindowEvent::CloseRequested { api, .. } if window.label() == tray::POPOVER_LABEL => {
                crate::tray::hide_popover(window.app_handle());
                api.prevent_close();
            }
            WindowEvent::Focused(true) if window.label() == "main" => {
                crate::tray::hide_popover(window.app_handle());
            }
            WindowEvent::Focused(false) if window.label() == tray::POPOVER_LABEL => {
                crate::tray::on_popover_blur(window);
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_snapshot,
            commands::get_usage_insights,
            commands::get_insight_cloud,
            prices::get_usage_report,
            prices::refresh_prices,
            commands::get_refreshing,
            commands::refresh_snapshot,
            pinland::pinland_status,
            pinland::configure_pinland,
            commands::get_settings,
            commands::update_settings,
            commands::set_active_agy_account,
            commands::upsert_agy_account,
            commands::delete_agy_account,
            skill_worker::skill_discovery,
            commands::set_skills_shared,
            translation::translate_skill_texts,
            commands::list_skills,
            commands::install_local_skill,
            commands::detach_skill,
            commands::import_skill_to_ssot,
            commands::import_all_skills_to_ssot,
            commands::toggle_skill,
            commands::read_skill_markdown,
            mcp_worker::mcp_discovery,
            commands::list_mcp_inventory,
            commands::list_mcp_servers,
            commands::set_mcp_shared,
            commands::toggle_mcp_client,
            commands::set_mcp_enabled,
            commands::copy_mcp_server,
            commands::import_mcp_to_ssot,
            commands::import_all_mcp_to_ssot,
            commands::consolidate_local_mcp,
            commands::upsert_mcp_server,
            commands::import_mcp_json,
            commands::import_local_mcp_folder,
            commands::delete_mcp_server,
            commands::delete_mcp_from_ssot,
            commands::sync_mcp_agent_rules,
            commands::load_rules,
            commands::get_rules_draft,
            commands::set_rules_draft,
            commands::save_rule,
            commands::diff_rules,
            commands::list_backups,
            commands::clear_backups,
            commands::open_backups_dir,
            commands::get_collaboration_progress,
            commands::get_bridge_status,
            commands::install_codex_agy_bridge,
            commands::uninstall_codex_agy_bridge,
            commands::open_main_window,
            commands::hide_tray_popover,
            commands::resize_tray_popover,
            commands::set_tray_popover_theme,
            commands::quit_app,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Duet application")
        .run(|app_handle, event| match event {
            tauri::RunEvent::ExitRequested { api, code, .. } => {
                if code.is_none() && take_recent_internal_window_close() {
                    api.prevent_exit();
                }
            }
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Reopen {
                has_visible_windows,
                ..
            } => {
                let main_missing_or_hidden = app_handle
                    .get_webview_window("main")
                    .and_then(|win| win.is_visible().ok())
                    .is_none_or(|visible| !visible);
                if !has_visible_windows || main_missing_or_hidden {
                    crate::tray::show_main_window(app_handle);
                }
            }
            _ => {}
        });
    drop(runtime);
}
