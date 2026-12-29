pub fn top_down_to_cocoa_origin(
    x: f64,
    y_top: f64,
    panel_h: f64,
    primary_screen_h: f64,
) -> (f64, f64) {
    (x, primary_screen_h - y_top - panel_h)
}

pub fn point_in_rect(px: f64, py: f64, rx: f64, ry: f64, rw: f64, rh: f64) -> bool {
    px >= rx && px <= rx + rw && py >= ry && py <= ry + rh
}

#[cfg(target_os = "macos")]
mod macos {
    use std::cell::RefCell;
    use std::ptr::NonNull;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};

    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
    use objc2_app_kit::{
        NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
        NSAutoresizingMaskOptions, NSBackingStoreType, NSColor, NSEvent, NSEventMask, NSPanel,
        NSPopUpMenuWindowLevel, NSResponder, NSScreen, NSView, NSVisualEffectBlendingMode,
        NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView, NSWindow,
        NSWindowCollectionBehavior, NSWindowStyleMask,
    };
    use objc2_core_foundation::{CGPoint, CGRect, CGSize};
    use objc2_foundation::NSObject;
    use tauri::{AppHandle, Manager};

    use super::{point_in_rect, top_down_to_cocoa_origin};

    const BLUR_DEBOUNCE: Duration = Duration::from_millis(220);
    // Destroy the hidden popover WKWebView after 15s of inactivity to release its CVDisplayLink and WebContent process.
    const POPOVER_IDLE_DESTROY: Duration = Duration::from_secs(15);
    static POPOVER_GEN: AtomicU64 = AtomicU64::new(0);

    define_class!(
        #[unsafe(super(NSPanel, NSWindow, NSResponder, NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "DuetTrayPanel"]
        #[derive(Debug)]
        pub(super) struct DuetTrayPanel;

        impl DuetTrayPanel {
            #[unsafe(method(canBecomeKeyWindow))]
            fn can_become_key_window(&self) -> bool {
                true
            }

            #[unsafe(method(canBecomeMainWindow))]
            fn can_become_main_window(&self) -> bool {
                false
            }
        }
    );

    struct PanelState {
        panel: Retained<DuetTrayPanel>,
        effect_view: Retained<NSVisualEffectView>,
        donor_window: Option<Retained<NSWindow>>,
        content_view: Option<Retained<NSView>>,
        global_monitor: Option<Retained<AnyObject>>,
        last_dismiss_at: Option<Instant>,
        current_height: f64,
    }

    thread_local! {
        static PANEL_STATE: RefCell<Option<PanelState>> = const { RefCell::new(None) };
    }

    fn move_donor_content_view_to_effect(
        mtm: MainThreadMarker,
        donor: &NSWindow,
        effect_view: &NSVisualEffectView,
        placeholder_frame: CGRect,
    ) -> Option<Retained<NSView>> {
        let content_view = donor.contentView()?;
        // Keep a lightweight placeholder on the donor NSWindow so tao's
        // WindowDelegate (`self.window().contentView().unwrap()`) can never
        // panic while the real content view is hosted inside DuetTrayPanel.
        let placeholder = NSView::initWithFrame(NSView::alloc(mtm), placeholder_frame);
        donor.setContentView(Some(&placeholder));
        content_view.setFrame(effect_view.bounds());
        content_view.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        effect_view.addSubview(&content_view);
        Some(content_view)
    }

    fn teardown_panel_state(mut state: PanelState) {
        if let Some(monitor) = state.global_monitor.take() {
            unsafe {
                NSEvent::removeMonitor(&monitor);
            }
        }
        state.effect_view.setState(NSVisualEffectState::Inactive);
        if let Some(content_view) = state.content_view.take() {
            content_view.removeFromSuperview();
            if let Some(donor) = state.donor_window.take() {
                // Restore directly on the retained donor NSWindow instead of
                // calling `WebviewWindow::ns_window()`, which goes through
                // `tao::WindowDelegate::ns_view()` -> `contentView().unwrap()`.
                donor.setContentView(Some(&content_view));
            }
        }
        state.panel.orderOut(None);
        state.panel.close();
    }

    fn primary_screen_height(mtm: MainThreadMarker) -> f64 {
        let screens = NSScreen::screens(mtm);
        if let Some(first) = screens.firstObject() {
            return first.frame().size.height;
        }
        NSScreen::mainScreen(mtm)
            .map(|s| s.frame().size.height)
            .unwrap_or(1080.0)
    }

    fn schedule_idle_destroy(app: AppHandle, generation: u64) {
        schedule_idle_destroy_after(app, generation, POPOVER_IDLE_DESTROY);
    }

    fn schedule_idle_destroy_after(app: AppHandle, generation: u64, delay: Duration) {
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(delay).await;
            if POPOVER_GEN.load(Ordering::SeqCst) != generation {
                return;
            }
            let app_for_main = app.clone();
            let _ = app.run_on_main_thread(move || {
                if POPOVER_GEN.load(Ordering::SeqCst) != generation {
                    return;
                }
                let doomed = PANEL_STATE.with(|cell| {
                    let mut slot = cell.borrow_mut();
                    let state = slot.as_ref()?;
                    if state.panel.isVisible() {
                        return None;
                    }
                    slot.take()
                });
                if let Some(state) = doomed {
                    teardown_panel_state(state);
                    if let Some(win) = app_for_main.get_webview_window(crate::tray::POPOVER_LABEL) {
                        crate::mark_internal_window_close();
                        let _ = win.destroy();
                    }
                }
            });
        });
    }

    #[doc(hidden)]
    pub fn trigger_idle_destroy_after(app: &AppHandle, delay: Duration) {
        let generation = POPOVER_GEN.fetch_add(1, Ordering::SeqCst) + 1;
        schedule_idle_destroy_after(app.clone(), generation, delay);
    }

    fn hide_panel_on_main(app: &AppHandle, record_dismiss: bool) {
        let mut hid = false;
        PANEL_STATE.with(|cell| {
            let mut slot = cell.borrow_mut();
            let Some(state) = slot.as_mut() else {
                return;
            };
            state.effect_view.setState(NSVisualEffectState::Inactive);
            state.panel.orderOut(None);
            if let Some(monitor) = state.global_monitor.take() {
                unsafe {
                    NSEvent::removeMonitor(&monitor);
                }
            }
            if record_dismiss {
                state.last_dismiss_at = Some(Instant::now());
            }
            hid = true;
        });
        if hid {
            let generation = POPOVER_GEN.fetch_add(1, Ordering::SeqCst) + 1;
            schedule_idle_destroy(app.clone(), generation);
        }
    }

    fn install_outside_click_monitor(app: AppHandle) {
        PANEL_STATE.with(|cell| {
            let mut slot = cell.borrow_mut();
            let Some(state) = slot.as_mut() else {
                return;
            };
            if let Some(old) = state.global_monitor.take() {
                unsafe {
                    NSEvent::removeMonitor(&old);
                }
            }
            let mask = NSEventMask::LeftMouseDown
                | NSEventMask::RightMouseDown
                | NSEventMask::OtherMouseDown;
            let handler = RcBlock::new(move |_event: NonNull<NSEvent>| {
                let mouse = NSEvent::mouseLocation();
                let should_hide = PANEL_STATE.with(|inner| {
                    let borrow = inner.borrow();
                    let Some(panel_state) = borrow.as_ref() else {
                        return false;
                    };
                    if !panel_state.panel.isVisible() {
                        return false;
                    }
                    let frame = panel_state.panel.frame();
                    !point_in_rect(
                        mouse.x,
                        mouse.y,
                        frame.origin.x,
                        frame.origin.y,
                        frame.size.width,
                        frame.size.height,
                    )
                });
                if should_hide {
                    hide_panel_on_main(&app, true);
                }
            });
            state.global_monitor =
                NSEvent::addGlobalMonitorForEventsMatchingMask_handler(mask, &handler);
        });
    }

    pub fn attach_webview_to_panel(
        window: &tauri::WebviewWindow,
        width: f64,
        height: f64,
    ) -> tauri::Result<()> {
        let mtm = MainThreadMarker::new().ok_or_else(|| {
            tauri::Error::Io(std::io::Error::other(
                "attach_webview_to_panel must run on macOS main thread",
            ))
        })?;

        let rect = CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(width, height));
        let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;
        let panel: Retained<DuetTrayPanel> = unsafe {
            msg_send![
                DuetTrayPanel::alloc(mtm),
                initWithContentRect: rect,
                styleMask: style,
                backing: NSBackingStoreType::Buffered,
                defer: false
            ]
        };
        unsafe {
            panel.setReleasedWhenClosed(false);
        }

        panel.setFloatingPanel(true);
        panel.setWorksWhenModal(true);
        panel.setBecomesKeyOnlyIfNeeded(false);
        panel.setHidesOnDeactivate(false);
        panel.setOpaque(false);
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        panel.setHasShadow(true);
        panel.setLevel(NSPopUpMenuWindowLevel);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );

        let effect_view = NSVisualEffectView::initWithFrame(NSVisualEffectView::alloc(mtm), rect);
        effect_view.setMaterial(NSVisualEffectMaterial::Popover);
        effect_view.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
        effect_view.setState(NSVisualEffectState::Inactive);
        effect_view.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        effect_view.setWantsLayer(true);
        if let Some(layer) = effect_view.layer() {
            layer.setCornerRadius(14.0);
            layer.setMasksToBounds(true);
        }

        panel.setContentView(Some(&effect_view));

        let mut moved_content_view = None;
        let ns_win_ptr = window.ns_window()? as *mut NSWindow;
        let donor_window = unsafe { Retained::retain(ns_win_ptr) };
        if let Some(donor) = donor_window.as_deref() {
            moved_content_view =
                move_donor_content_view_to_effect(mtm, donor, &effect_view, rect);
            donor.orderOut(None);
        }

        POPOVER_GEN.fetch_add(1, Ordering::SeqCst);
        let previous = PANEL_STATE.with(|cell| {
            cell.borrow_mut().replace(PanelState {
                panel,
                effect_view,
                donor_window,
                content_view: moved_content_view,
                global_monitor: None,
                last_dismiss_at: None,
                current_height: height,
            })
        });
        if let Some(old_state) = previous {
            teardown_panel_state(old_state);
        }

        Ok(())
    }

    pub fn toggle_panel(app: &AppHandle, x_top: f64, y_top: f64, width: f64) {
        let app_handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            let Some(mtm) = MainThreadMarker::new() else {
                return;
            };
            let action = PANEL_STATE.with(|cell| {
                let mut slot = cell.borrow_mut();
                let Some(state) = slot.as_mut() else {
                    return None;
                };
                if state.panel.isVisible() {
                    return Some(false);
                }
                if let Some(dismissed) = state.last_dismiss_at.take() {
                    if dismissed.elapsed() < BLUR_DEBOUNCE {
                        return None;
                    }
                }
                POPOVER_GEN.fetch_add(1, Ordering::SeqCst);
                let primary_h = primary_screen_height(mtm);
                let (cx, cy) =
                    top_down_to_cocoa_origin(x_top, y_top, state.current_height, primary_h);
                let frame = CGRect::new(
                    CGPoint::new(cx, cy),
                    CGSize::new(width, state.current_height),
                );
                state.effect_view.setState(NSVisualEffectState::Active);
                state.panel.setFrame_display(frame, true);
                state.panel.orderFrontRegardless();
                state.panel.makeKeyAndOrderFront(None);
                Some(true)
            });

            match action {
                Some(true) => install_outside_click_monitor(app_handle),
                Some(false) => hide_panel_on_main(&app_handle, false),
                None => {}
            }
        });
    }

    pub fn hide_panel(app: &AppHandle) {
        let app_handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            hide_panel_on_main(&app_handle, false);
        });
    }

    pub fn resize_panel(app: &AppHandle, width: f64, height: f64) {
        let _ = app.run_on_main_thread(move || {
            PANEL_STATE.with(|cell| {
                let mut slot = cell.borrow_mut();
                let Some(state) = slot.as_mut() else {
                    return;
                };
                if (state.current_height - height).abs() < 0.5 {
                    return;
                }
                let frame = state.panel.frame();
                let top_y = frame.origin.y + frame.size.height;
                let next_y = top_y - height;
                state.current_height = height;
                let next_frame =
                    CGRect::new(CGPoint::new(frame.origin.x, next_y), CGSize::new(width, height));
                state.panel.setFrame_display(next_frame, true);
                state.panel.invalidateShadow();
            });
        });
    }

    pub fn set_panel_theme(app: &AppHandle, mode: Option<String>) {
        let _ = app.run_on_main_thread(move || {
            PANEL_STATE.with(|cell| {
                let slot = cell.borrow();
                let Some(state) = slot.as_ref() else {
                    return;
                };
                let appearance = match mode.as_deref() {
                    Some("light") => {
                        NSAppearance::appearanceNamed(unsafe { NSAppearanceNameAqua })
                    }
                    Some("dark") => {
                        NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua })
                    }
                    _ => None,
                };
                state.panel.setAppearance(appearance.as_deref());
            });
        });
    }
}

#[cfg(target_os = "macos")]
pub use macos::{
    attach_webview_to_panel, hide_panel, resize_panel, set_panel_theme, toggle_panel,
    trigger_idle_destroy_after,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_top_down_origin_to_cocoa_bottom_left() {
        let (cx, cy) = top_down_to_cocoa_origin(1200.0, 30.0, 308.0, 1117.0);
        assert_eq!(cx, 1200.0);
        assert_eq!(cy, 779.0);
    }

    #[test]
    fn checks_point_inside_cocoa_panel_rect() {
        assert!(point_in_rect(1250.0, 820.0, 1200.0, 779.0, 320.0, 308.0));
        assert!(!point_in_rect(1199.0, 820.0, 1200.0, 779.0, 320.0, 308.0));
        assert!(!point_in_rect(1250.0, 1088.0, 1200.0, 779.0, 320.0, 308.0));
    }
}
