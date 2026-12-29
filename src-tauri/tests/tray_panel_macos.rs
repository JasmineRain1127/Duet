#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use tauri::{ActivationPolicy, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder, WindowEvent};

    const POPOVER_LABEL: &str = "tray-popover";

    fn spawn_hidden_popover(app: &tauri::AppHandle) {
        let win = WebviewWindowBuilder::new(
            app,
            POPOVER_LABEL,
            WebviewUrl::External("about:blank".parse().expect("valid about:blank url")),
        )
        .title("Duet Test Popover")
        .inner_size(320.0, 308.0)
        .resizable(false)
        .decorations(false)
        .transparent(true)
        .visible(false)
        .build()
        .expect("failed to build test popover window");

        duet_lib::tray_panel::attach_webview_to_panel(&win, 320.0, 308.0)
            .expect("attach_webview_to_panel failed");

        // Directly exercise the exact tao WindowDelegate::ns_view() path
        // (`self.window().contentView().unwrap()` at tao window_delegate.rs:1438)
        // that panicked with SIGABRT when donor.contentView() became nil.
        let ns_window = win
            .ns_window()
            .expect("donor ns_window() must succeed while contentView is reparented");
        assert!(!ns_window.is_null(), "donor ns_window must be non-null");
        let ns_view = win
            .ns_view()
            .expect("donor ns_view() must succeed while contentView is reparented");
        assert!(!ns_view.is_null(), "donor ns_view must be non-null");

        // Trigger the exact delayed idle-destroy main-thread callback path.
        duet_lib::tray_panel::trigger_idle_destroy_after(app, Duration::from_millis(50));
    }

    let mut ctx = tauri::generate_context!();
    ctx.config_mut().app.windows.clear();

    let destroyed_cycles = Arc::new(AtomicUsize::new(0));
    let destroyed_for_events = Arc::clone(&destroyed_cycles);
    let destroyed_for_exit = Arc::clone(&destroyed_cycles);

    let mut app = tauri::Builder::default()
        .setup(|app| {
            spawn_hidden_popover(app.handle());
            let timeout_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_secs(10)).await;
                eprintln!("tray_panel_macos timed out waiting for idle-destroy cycles");
                timeout_handle.exit(1);
            });
            Ok(())
        })
        .on_window_event(move |window, event| {
            if window.label() == POPOVER_LABEL && matches!(event, WindowEvent::Destroyed) {
                let count = destroyed_for_events.fetch_add(1, Ordering::SeqCst) + 1;
                let handle = window.app_handle().clone();
                if count == 1 {
                    // Schedule a second lazy-create -> reparent -> idle-destroy cycle
                    // after Tauri finishes removing the destroyed window from its map.
                    tauri::async_runtime::spawn(async move {
                        tokio::time::sleep(Duration::from_millis(50)).await;
                        let h = handle.clone();
                        let _ = handle.run_on_main_thread(move || {
                            assert!(
                                h.get_webview_window(POPOVER_LABEL).is_none(),
                                "destroyed popover must be removed from Tauri window registry"
                            );
                            spawn_hidden_popover(&h);
                        });
                    });
                } else if count >= 2 {
                    tauri::async_runtime::spawn(async move {
                        tokio::time::sleep(Duration::from_millis(50)).await;
                        let h = handle.clone();
                        let _ = handle.run_on_main_thread(move || {
                            assert!(
                                h.get_webview_window(POPOVER_LABEL).is_none(),
                                "second destroyed popover must be removed from Tauri window registry"
                            );
                            h.exit(0);
                        });
                    });
                }
            }
        })
        .build(ctx)
        .expect("failed to build test Tauri app");

    app.set_activation_policy(ActivationPolicy::Accessory);

    app.run(move |_app_handle, event| {
        if let RunEvent::ExitRequested { api, code, .. } = event {
            if code.is_none() && destroyed_for_exit.load(Ordering::SeqCst) < 2 {
                api.prevent_exit();
            }
        }
    });
}
