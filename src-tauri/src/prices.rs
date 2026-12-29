use std::time::{Duration, Instant};

use chrono::{DateTime, Local, NaiveDate, Utc};
use duet_core::ToolKind;
use duet_core::paths::duet_dir;
use duet_core::pricing::{PriceCatalog, current_catalog, install_catalog};
use duet_core::usage_agg::{UsageReport, report_with_profile, reprice_snapshot};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::Mutex;

use crate::state::AppState;

const CACHE_FILE: &str = "model-prices.json";
static LAST_FAILURE: Mutex<Option<Instant>> = Mutex::const_new(None);

pub fn load_cache() {
    if let Some(catalog) = PriceCatalog::load(&duet_dir().join(CACHE_FILE)) {
        install_catalog(catalog);
    }
}

#[tauri::command]
pub async fn get_usage_report(
    state: State<'_, AppState>,
    tool: Option<ToolKind>,
    from: NaiveDate,
    to: NaiveDate,
    utc: Option<bool>,
) -> Result<UsageReport, String> {
    let (records, cache) = {
        let snapshot = state.snapshot.read().map_err(|e| e.to_string())?;
        let usage = &snapshot.combined_usage;
        (usage.history.clone(), usage.codex_profile.clone())
    };
    let profile = cache.as_ref().and_then(|c| c.profile.as_ref());
    let utc_today = utc.unwrap_or(false).then(|| Utc::now().date_naive());
    report_with_profile(&records, tool, from, to, utc_today, profile).map_err(|e| e.to_string())
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PriceStatus {
    updated_at: Option<DateTime<Utc>>,
    failed: bool,
}

// Download the same public catalog on every device. No local model IDs,
// usage, credentials or session contents are passed to the provider.
fn download() -> Result<PriceCatalog, String> {
    #[cfg(target_os = "macos")]
    let mut curl = std::process::Command::new("/usr/bin/curl");
    #[cfg(not(target_os = "macos"))]
    let mut curl = std::process::Command::new("curl");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        curl.creation_flags(0x08000000);
    }
    let response = curl
        .args([
            "-q",
            "--fail",
            "--silent",
            "--show-error",
            "--compressed",
            "--connect-timeout",
            "5",
            "--max-time",
            "18",
            "--max-filesize",
            "25165824",
            "https://models.dev/api.json",
        ])
        .output()
        .map_err(|e| e.to_string())?;
    if !response.status.success() || response.stdout.len() > 24 * 1024 * 1024 {
        return Err(format!("价表下载失败 ({})", response.status));
    }
    let catalog = PriceCatalog::from_models_dev(&response.stdout).map_err(|e| e.to_string())?;
    catalog
        .save(&duet_dir().join(CACHE_FILE))
        .map_err(|e| e.to_string())?;
    Ok(catalog)
}

#[tauri::command]
pub async fn refresh_prices(app: AppHandle, force: bool) -> Result<PriceStatus, String> {
    // Serialize automatic and manual updates. Reuse the last good catalog if offline.
    let mut failure = LAST_FAILURE.lock().await;
    let updated_at = current_catalog().updated_at;
    let fresh = updated_at
        .is_some_and(|at| at.with_timezone(&Local).date_naive() == Local::now().date_naive());
    if !force && (fresh || failure.is_some_and(|t| t.elapsed() < Duration::from_secs(900))) {
        return Ok(PriceStatus {
            updated_at,
            failed: failure.is_some(),
        });
    }
    let result = tauri::async_runtime::spawn_blocking(download)
        .await
        .map_err(|e| e.to_string())?;
    let catalog = match result {
        Ok(catalog) => catalog,
        Err(error) => {
            tracing::warn!("更新模型价表失败: {error}");
            *failure = Some(Instant::now());
            return Ok(PriceStatus {
                updated_at,
                failed: true,
            });
        }
    };
    *failure = None;
    let updated_at = catalog.updated_at;
    let state = app.state::<AppState>();
    // Only lock the snapshot after downloading, to keep startup and range
    // changes responsive even with a slow or unreachable catalog.
    let _guard = state.refresh_lock.lock().await;
    install_catalog(catalog);
    let snapshot = {
        let mut snapshot = state.snapshot.write().map_err(|e| e.to_string())?;
        reprice_snapshot(&mut snapshot);
        snapshot.clone()
    };
    let _ = app.emit("duet://snapshot-updated", &snapshot);
    Ok(PriceStatus {
        updated_at,
        failed: false,
    })
}
