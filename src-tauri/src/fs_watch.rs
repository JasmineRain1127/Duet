use std::path::PathBuf;

#[cfg(target_os = "macos")]
mod macos {
    use std::ffi::{CStr, CString, c_char, c_void};
    use std::path::{Path, PathBuf};
    use std::ptr;
    use std::sync::Arc;

    use tokio::sync::Notify;

    type CFAllocatorRef = *const c_void;
    type CFArrayRef = *const c_void;
    type CFStringRef = *const c_void;
    type FSEventStreamRef = *mut c_void;
    type DispatchQueueRef = *mut c_void;

    const CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
    const FS_EVENT_STREAM_EVENT_ID_SINCE_NOW: u64 = u64::MAX;
    const FS_EVENT_STREAM_CREATE_FLAG_FILE_EVENTS: u32 = 0x0000_0010;

    #[repr(C)]
    struct FSEventStreamContext {
        version: isize,
        info: *mut c_void,
        retain: Option<unsafe extern "C" fn(*const c_void) -> *const c_void>,
        release: Option<unsafe extern "C" fn(*const c_void)>,
        copy_description: Option<unsafe extern "C" fn(*const c_void) -> CFStringRef>,
    }

    type FSEventStreamCallback = unsafe extern "C" fn(
        stream_ref: *const c_void,
        client_callback_info: *mut c_void,
        num_events: usize,
        event_paths: *mut c_void,
        event_flags: *const u32,
        event_ids: *const u64,
    );

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        static kCFTypeArrayCallBacks: c_void;
        fn CFStringCreateWithBytes(
            alloc: CFAllocatorRef,
            bytes: *const u8,
            num_bytes: isize,
            encoding: u32,
            is_external_representation: u8,
        ) -> CFStringRef;
        fn CFArrayCreate(
            allocator: CFAllocatorRef,
            values: *const *const c_void,
            num_values: isize,
            call_backs: *const c_void,
        ) -> CFArrayRef;
        fn CFRelease(cf: *const c_void);
    }

    #[link(name = "CoreServices", kind = "framework")]
    unsafe extern "C" {
        fn FSEventStreamCreate(
            allocator: CFAllocatorRef,
            callback: FSEventStreamCallback,
            context: *const FSEventStreamContext,
            paths_to_watch: CFArrayRef,
            since_when: u64,
            latency: f64,
            flags: u32,
        ) -> FSEventStreamRef;
        fn FSEventStreamSetDispatchQueue(stream_ref: FSEventStreamRef, q: DispatchQueueRef);
        fn FSEventStreamStart(stream_ref: FSEventStreamRef) -> u8;
        fn FSEventStreamStop(stream_ref: FSEventStreamRef);
        fn FSEventStreamInvalidate(stream_ref: FSEventStreamRef);
        fn FSEventStreamRelease(stream_ref: FSEventStreamRef);
    }

    unsafe extern "C" {
        fn dispatch_queue_create(label: *const c_char, attr: *const c_void) -> DispatchQueueRef;
        fn dispatch_release(object: *mut c_void);
    }

    struct CallbackCtx {
        notify: Arc<Notify>,
        filter: Box<dyn Fn(&str) -> bool + Send + Sync>,
    }

    unsafe extern "C" fn retain_ctx(info: *const c_void) -> *const c_void {
        if !info.is_null() {
            unsafe { Arc::increment_strong_count(info as *const CallbackCtx) };
        }
        info
    }

    unsafe extern "C" fn release_ctx(info: *const c_void) {
        if !info.is_null() {
            unsafe { Arc::decrement_strong_count(info as *const CallbackCtx) };
        }
    }

    unsafe extern "C" fn on_fs_events(
        _stream_ref: *const c_void,
        client_callback_info: *mut c_void,
        num_events: usize,
        event_paths: *mut c_void,
        _event_flags: *const u32,
        _event_ids: *const u64,
    ) {
        if client_callback_info.is_null() || event_paths.is_null() || num_events == 0 {
            return;
        }
        let ctx = unsafe { &*(client_callback_info as *const CallbackCtx) };
        let paths = unsafe { std::slice::from_raw_parts(event_paths as *const *const c_char, num_events) };
        let mut matched = false;
        for &raw in paths {
            if raw.is_null() {
                continue;
            }
            if let Ok(path) = unsafe { CStr::from_ptr(raw) }.to_str() {
                if (ctx.filter)(path) {
                    matched = true;
                }
            }
        }
        if matched {
            ctx.notify.notify_one();
        }
    }

    fn normalize_watch_path(path: &Path) -> String {
        if let Ok(canon) = std::fs::canonicalize(path) {
            return canon.to_string_lossy().into_owned();
        }
        let mut suffix = Vec::new();
        let mut cur = path;
        while let Some(parent) = cur.parent() {
            if let Some(name) = cur.file_name() {
                suffix.push(name.to_os_string());
            }
            if let Ok(mut canon) = std::fs::canonicalize(parent) {
                for part in suffix.into_iter().rev() {
                    canon.push(part);
                }
                return canon.to_string_lossy().into_owned();
            }
            cur = parent;
        }
        path.to_string_lossy().into_owned()
    }

    pub struct FsWatcher {
        stream: FSEventStreamRef,
        queue: DispatchQueueRef,
    }

    unsafe impl Send for FsWatcher {}
    unsafe impl Sync for FsWatcher {}

    impl Drop for FsWatcher {
        fn drop(&mut self) {
            unsafe {
                FSEventStreamStop(self.stream);
                FSEventStreamInvalidate(self.stream);
                FSEventStreamRelease(self.stream);
                dispatch_release(self.queue);
            }
        }
    }

    pub fn watch_paths(
        label: &str,
        paths: &[PathBuf],
        latency_secs: f64,
        filter: impl Fn(&str) -> bool + Send + Sync + 'static,
    ) -> Option<(FsWatcher, Arc<Notify>)> {
        if paths.is_empty() {
            return None;
        }

        let mut cf_strings: Vec<CFStringRef> = Vec::with_capacity(paths.len());
        for p in paths {
            let s = normalize_watch_path(p);
            let cf = unsafe {
                CFStringCreateWithBytes(
                    ptr::null(),
                    s.as_ptr(),
                    s.len() as isize,
                    CF_STRING_ENCODING_UTF8,
                    0,
                )
            };
            if !cf.is_null() {
                cf_strings.push(cf);
            }
        }
        if cf_strings.is_empty() {
            return None;
        }

        let cf_array = unsafe {
            CFArrayCreate(
                ptr::null(),
                cf_strings.as_ptr(),
                cf_strings.len() as isize,
                &raw const kCFTypeArrayCallBacks,
            )
        };
        for cf in cf_strings {
            unsafe { CFRelease(cf) };
        }
        if cf_array.is_null() {
            return None;
        }

        let notify = Arc::new(Notify::new());
        let ctx = Arc::new(CallbackCtx {
            notify: notify.clone(),
            filter: Box::new(filter),
        });
        let raw_ctx = FSEventStreamContext {
            version: 0,
            info: Arc::as_ptr(&ctx) as *mut c_void,
            retain: Some(retain_ctx),
            release: Some(release_ctx),
            copy_description: None,
        };

        let stream = unsafe {
            FSEventStreamCreate(
                ptr::null(),
                on_fs_events,
                &raw_ctx,
                cf_array,
                FS_EVENT_STREAM_EVENT_ID_SINCE_NOW,
                latency_secs,
                FS_EVENT_STREAM_CREATE_FLAG_FILE_EVENTS,
            )
        };
        unsafe { CFRelease(cf_array) };
        if stream.is_null() {
            return None;
        }

        let c_label = CString::new(label).unwrap_or_else(|_| CString::new("duet.fswatch").unwrap());
        let queue = unsafe { dispatch_queue_create(c_label.as_ptr(), ptr::null()) };
        if queue.is_null() {
            unsafe { FSEventStreamRelease(stream) };
            return None;
        }

        unsafe {
            FSEventStreamSetDispatchQueue(stream, queue);
            if FSEventStreamStart(stream) == 0 {
                FSEventStreamInvalidate(stream);
                FSEventStreamRelease(stream);
                dispatch_release(queue);
                return None;
            }
        }

        Some((FsWatcher { stream, queue }, notify))
    }
}

#[cfg(not(target_os = "macos"))]
mod fallback {
    use std::path::PathBuf;
    use std::sync::Arc;
    use tokio::sync::Notify;

    pub struct FsWatcher;

    pub fn watch_paths(
        _label: &str,
        _paths: &[PathBuf],
        _latency_secs: f64,
        _filter: impl Fn(&str) -> bool + Send + Sync + 'static,
    ) -> Option<(FsWatcher, Arc<Notify>)> {
        None
    }
}

#[cfg(target_os = "macos")]
pub use macos::watch_paths;

#[cfg(not(target_os = "macos"))]
pub use fallback::watch_paths;

/// Deduplicates paths while preserving order.
pub fn dedup_paths(paths: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for path in paths {
        if !out.contains(&path) {
            out.push(path);
        }
    }
    out
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn fsevents_notifies_only_for_matching_files() {
        let dir = tempfile::tempdir().unwrap();
        let (_watcher, notify) = watch_paths(
            "app.duetdesk.duet.test.fswatch",
            &[dir.path().to_path_buf()],
            0.05,
            |path| path.ends_with("target.json"),
        )
        .expect("FSEventStream should start");

        // Unrelated file should not trigger notify.
        std::fs::write(dir.path().join("ignored.txt"), "hi").unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(250), notify.notified())
                .await
                .is_err()
        );

        // Matching file should wake notify promptly.
        std::fs::write(dir.path().join("target.json"), "{}").unwrap();
        tokio::time::timeout(Duration::from_secs(3), notify.notified())
            .await
            .expect("expected FSEvent notification for target.json");
    }
}
