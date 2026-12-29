use std::{fs, time::Duration};

use duet_core::mcp::{
    discovery::{self, McpDiscovery},
    McpPaths,
};
use duet_core::paths::{duet_dir, duet_mcp_discovery_path};
use tauri::{AppHandle, Emitter};
use tauri_plugin_notification::NotificationExt;

// Serialize MCP scans and edits across concurrent UI actions and background polling.
pub async fn run<T: Send + 'static>(
    work: impl FnOnce(&McpPaths) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(move || {
        let root = duet_dir();
        fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        let lock = fs::File::options()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(root.join("mcp.lock"))
            .map_err(|e| e.to_string())?;
        lock.lock().map_err(|e| e.to_string())?;
        work(&McpPaths::default())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn mcp_discovery(
    app: AppHandle,
    auto_share: Option<bool>,
    dismiss: Option<String>,
    muted: Option<bool>,
) -> Result<McpDiscovery, String> {
    run(move |paths| {
        let result = discovery::update(
            paths,
            &duet_mcp_discovery_path(),
            auto_share,
            dismiss.as_deref(),
            muted,
        )
        .map_err(|e| format!("{e:#}"))?;
        if result.changed {
            let _ = app.emit("duet://mcp-changed", &result.view);
        }
        if !result.view.muted {
            for (ids, title) in [
                (&result.found, "发现新 MCP，打开工具库核对"),
                (&result.shared, "新 MCP 已共享给两个 AI"),
            ] {
                if ids.is_empty() {
                    continue;
                }
                let body = if ids.len() == 1 {
                    ids[0].clone()
                } else {
                    format!("{} 等 {} 个 MCP", ids[0], ids.len())
                };
                if let Err(e) = app.notification().builder().title(title).body(body).show() {
                    tracing::warn!("MCP 提醒发送失败 {e}");
                }
            }
        }
        Ok(result.view)
    })
    .await
}

pub fn start(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let paths = McpPaths::default();
        let watch_dirs = crate::fs_watch::dedup_paths(
            [&paths.codex_config, &paths.agy_config, &paths.registry]
                .into_iter()
                .filter_map(|p| p.parent().map(std::path::Path::to_path_buf)),
        );
        let watcher = crate::fs_watch::watch_paths(
            "app.duetdesk.duet.mcp_watch",
            &watch_dirs,
            1.5,
            |path| {
                path.ends_with("/config.toml")
                    || path.ends_with("/mcp_config.json")
                    || path.ends_with("/registry.json")
            },
        );
        let mut last_error = None;
        loop {
            let error = mcp_discovery(app.clone(), None, None, None).await.err();
            if error != last_error {
                if let Some(e) = &error {
                    tracing::warn!("MCP 发现暂停 {e}");
                }
                let _ = app.emit("duet://mcp-discovery-error", &error);
                last_error = error;
            }
            if let Some((_, ref notify)) = watcher {
                notify.notified().await;
            } else {
                tokio::time::sleep(Duration::from_secs(15)).await;
            }
        }
    });
}
