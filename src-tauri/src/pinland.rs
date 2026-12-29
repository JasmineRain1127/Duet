//! The PINland reader has no provider/client handle. File authorization,
//! observation and status are independent of the manual quota channel.
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use duet_core::ToolKind;
use duet_core::agy_passive::{Import, sync_local_quota};
use duet_core::paths::{duet_dir, home_dir};
use duet_core::snapshot::LocalChanges;
use tauri::{AppHandle, Manager};
use tokio::sync::{Mutex, Notify};

use crate::state::{AppState, publish};

const FILE: &str =
    "Library/Containers/com.zeenzhao.pinland/Data/Library/Preferences/com.zeenzhao.pinland.plist";
fn bookmark() -> PathBuf {
    duet_dir().join("pinland.bookmark")
}

#[cfg(target_os = "macos")]
mod native {
    use std::ffi::{CStr, c_char, c_void};
    unsafe extern "C" {
        fn duet_choose_pinland(context: *mut c_void, finish: extern "C" fn(*mut c_void, i32));
        fn duet_read_pinland() -> *mut c_char;
        fn free(ptr: *mut c_void);
    }

    type Selection = tokio::sync::oneshot::Sender<Result<bool, String>>;

    extern "C" fn finish(context: *mut c_void, code: i32) {
        // SAFETY: AppKit calls the completion handler exactly once and passes
        // back the Box created by choose, even for cancellation.
        let tx = unsafe { Box::from_raw(context.cast::<Selection>()) };
        let _ = tx.send(match code {
            0 => Ok(false),
            1 => Ok(true),
            -1 => Err("请选中 PINland 的 com.zeenzhao.pinland.plist 文件。".into()),
            _ => Err("无法保存只读授权，请重新选择文件。".into()),
        });
    }

    pub fn choose(tx: Selection) {
        // SAFETY: invoked on the main thread. Only finish takes ownership.
        unsafe { duet_choose_pinland(Box::into_raw(Box::new(tx)).cast(), finish) };
    }

    pub fn read() -> Option<Vec<u8>> {
        // SAFETY: Swift returns a strdup buffer or null, with no borrowed data.
        let ptr = unsafe { duet_read_pinland() };
        if ptr.is_null() {
            return None;
        }
        let bytes = unsafe { CStr::from_ptr(ptr) }.to_bytes().to_vec();
        unsafe { free(ptr.cast()) };
        Some(bytes)
    }
}

#[cfg(not(target_os = "macos"))]
mod native {
    pub fn choose(tx: tokio::sync::oneshot::Sender<Result<bool, String>>) {
        let _ = tx.send(Err("PINland 本地同步仅支持 macOS。".into()));
    }
    pub fn read() -> Option<Vec<u8>> {
        None
    }
}

pub struct Pinland {
    status: RwLock<Import>,
    serial: Mutex<()>,
    wake: Notify,
}

impl Default for Pinland {
    fn default() -> Self {
        Self {
            status: RwLock::new(if cfg!(target_os = "macos") && bookmark().is_file() {
                Import::Waiting
            } else {
                Import::Disconnected
            }),
            serial: Mutex::new(()),
            wake: Notify::new(),
        }
    }
}

impl Pinland {
    pub fn configured(&self) -> bool {
        *self.status.read().unwrap() != Import::Disconnected
    }
    pub fn wake(&self) {
        self.wake.notify_one();
    }
}

#[tauri::command]
pub fn pinland_status(state: tauri::State<'_, AppState>) -> Import {
    let status = *state.pinland.status.read().unwrap();
    if status == Import::Connected
        && state
            .snapshot
            .read()
            .unwrap()
            .agy_accounts
            .iter()
            .find(|a| a.is_active)
            .and_then(|a| a.updated_at)
            .is_some_and(|t| chrono::Utc::now() - t >= chrono::Duration::minutes(3))
    {
        return Import::Stale;
    }
    status
}

#[tauri::command]
pub async fn configure_pinland(app: AppHandle, connect: bool) -> Result<Import, String> {
    let state = app.state::<AppState>();
    let pin = &state.pinland;
    let _lock = pin.serial.lock().await;
    let status = if connect {
        let (tx, rx) = tokio::sync::oneshot::channel();
        app.run_on_main_thread(move || native::choose(tx))
            .map_err(|e| e.to_string())?;
        if !rx.await.map_err(|e| e.to_string())?? {
            return Ok(*pin.status.read().unwrap());
        }
        Import::Waiting
    } else {
        if let Err(e) = std::fs::remove_file(bookmark())
            && e.kind() != std::io::ErrorKind::NotFound
        {
            return Err("无法移除 PINland 文件授权。".into());
        }
        Import::Disconnected
    };
    *pin.status.write().unwrap() = status;
    pin.wake();
    state.watcher_notify.notify_one();
    Ok(status)
}

pub fn start(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let pin = &state.pinland;
        let path = home_dir().join(FILE);
        let mut watcher = None;
        let mut last = None;
        let mut force = true;
        loop {
            if !pin.configured() {
                watcher = None;
                pin.wake.notified().await;
                force = true;
                continue;
            }
            let guard = pin.serial.lock().await;
            if !pin.configured() {
                continue;
            }
            let stamp = std::fs::symlink_metadata(&path)
                .ok()
                .and_then(|m| Some((m.modified().ok()?, m.len())));
            let mut updated = false;
            if force || stamp.is_none() || stamp != last {
                let account = state
                    .snapshot
                    .read()
                    .unwrap()
                    .agy_accounts
                    .iter()
                    .find(|a| a.is_active)
                    .cloned();
                let result = tokio::task::spawn_blocking(move || {
                    let Some(account) = account else {
                        return Import::IdentityPending;
                    };
                    sync_local_quota(&account, native::read).unwrap_or(Import::Waiting)
                })
                .await
                .unwrap_or(Import::Waiting);
                updated = result == Import::Updated;
                let status = if updated { Import::Connected } else { result };
                if *pin.status.read().unwrap() != status {
                    eprintln!("PINland sync: {status:?}");
                    *pin.status.write().unwrap() = status;
                }
                last = stamp;
            }
            drop(guard);
            if updated {
                let _ = publish(
                    &app,
                    LocalChanges::default(),
                    Some((ToolKind::Antigravity, None)),
                )
                .await;
            }

            // cfprefsd can replace the underlying file. Observe its path and
            // recheck metadata in case a coalesced event or wake was missed.
            if watcher.is_none() {
                watcher = crate::fs_watch::watch_paths(
                    "app.duetdesk.duet.pinland",
                    std::slice::from_ref(&path),
                    0.25,
                    |s| s.ends_with(FILE),
                );
            }
            let changed = watcher
                .as_ref()
                .map(|(_, n)| n.clone())
                .unwrap_or_else(|| Arc::new(Notify::new()));
            force = tokio::select! {
                _ = pin.wake.notified() => true,
                _ = changed.notified() => true,
                _ = tokio::time::sleep(Duration::from_secs(5)) => false,
            };
        }
    });
}
