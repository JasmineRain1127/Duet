use std::sync::{Mutex, OnceLock};
#[cfg(not(target_os = "macos"))]
use std::time::{Duration, Instant};

use chrono::{Local, Utc};
use duet_core::recovery::pool_name;
use duet_core::{DashboardSnapshot, QuotaWindow, ToolKind};
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, Window};

use crate::tray_icon::{TraySeverity, render_tray_icon};

pub const TRAY_ID: &str = "duet-tray";
pub const POPOVER_LABEL: &str = "tray-popover";
pub const POPOVER_WIDTH: f64 = 320.0;
pub const POPOVER_INITIAL_HEIGHT: f64 = 308.0;
const POPOVER_MIN_HEIGHT: f64 = 200.0;
const POPOVER_MAX_HEIGHT: f64 = 520.0;
const POPOVER_GAP_Y: f64 = 6.0;
const POPOVER_EDGE_MARGIN: f64 = 8.0;
#[cfg(not(target_os = "macos"))]
const BLUR_DEBOUNCE: Duration = Duration::from_millis(220);

#[cfg(not(target_os = "macos"))]
static LAST_POPOVER_BLUR: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();
static FOCUSED_TOOL: OnceLock<Mutex<ToolKind>> = OnceLock::new();
static SYSTEM_DARK_APPEARANCE: OnceLock<Mutex<bool>> = OnceLock::new();

#[cfg(not(target_os = "macos"))]
fn last_blur_slot() -> &'static Mutex<Option<Instant>> {
    LAST_POPOVER_BLUR.get_or_init(|| Mutex::new(None))
}

fn focused_tool_slot() -> &'static Mutex<ToolKind> {
    FOCUSED_TOOL.get_or_init(|| Mutex::new(ToolKind::Antigravity))
}

fn system_dark_slot() -> &'static Mutex<bool> {
    SYSTEM_DARK_APPEARANCE.get_or_init(|| Mutex::new(false))
}

fn current_focused_tool() -> ToolKind {
    focused_tool_slot()
        .lock()
        .map(|g| *g)
        .unwrap_or(ToolKind::Antigravity)
}

fn set_focused_tool(tool: ToolKind) -> bool {
    if let Ok(mut guard) = focused_tool_slot().lock() {
        if *guard != tool {
            *guard = tool;
            return true;
        }
    }
    false
}

fn current_system_dark() -> bool {
    system_dark_slot().lock().map(|g| *g).unwrap_or(false)
}

fn set_system_dark(is_dark: bool) -> bool {
    if let Ok(mut guard) = system_dark_slot().lock() {
        if *guard != is_dark {
            *guard = is_dark;
            return true;
        }
    }
    false
}

pub fn classify_foreground_tool(
    bundle_id: Option<&str>,
    app_name: Option<&str>,
) -> Option<ToolKind> {
    let bid = bundle_id.unwrap_or("").trim().to_ascii_lowercase();
    let name = app_name.unwrap_or("").trim().to_ascii_lowercase();

    if matches!(
        bid.as_str(),
        "com.openai.codex" | "com.openai.chat" | "com.opencodex.desktop"
    ) || bid.contains("codex")
        || bid.contains("openai.chat")
        || name.contains("codex")
        || name == "chatgpt"
    {
        return Some(ToolKind::Codex);
    }

    if bid == "com.google.antigravity"
        || bid.contains("antigravity")
        || bid.contains("gemini")
        || name.contains("antigravity")
        || name.contains("gemini")
    {
        return Some(ToolKind::Antigravity);
    }

    None
}

#[cfg(target_os = "macos")]
fn probe_macos_frontmost_and_dark() -> (Option<ToolKind>, Option<bool>) {
    let Some(mtm) = objc2::MainThreadMarker::new() else {
        return (None, None);
    };
    let workspace = objc2_app_kit::NSWorkspace::sharedWorkspace();
    let tool = workspace.frontmostApplication().and_then(|front| {
        let bid = front.bundleIdentifier().map(|s| s.to_string());
        let name = front.localizedName().map(|s| s.to_string());
        classify_foreground_tool(bid.as_deref(), name.as_deref())
    });

    let appearance = objc2_app_kit::NSApplication::sharedApplication(mtm)
        .effectiveAppearance()
        .name()
        .to_string();
    let is_dark = Some(appearance.contains("Dark"));
    (tool, is_dark)
}

#[cfg(not(target_os = "macos"))]
fn probe_macos_frontmost_and_dark() -> (Option<ToolKind>, Option<bool>) {
    (None, None)
}

pub fn build_tray(app: &AppHandle, snapshot: &DashboardSnapshot) -> tauri::Result<()> {
    let (probed_tool, probed_dark) = probe_macos_frontmost_and_dark();
    let initial_tool = probed_tool.unwrap_or_else(|| {
        if snapshot
            .quotas
            .iter()
            .any(|q| q.tool == ToolKind::Antigravity)
        {
            ToolKind::Antigravity
        } else if snapshot.quotas.iter().any(|q| q.tool == ToolKind::Codex) {
            ToolKind::Codex
        } else {
            ToolKind::Antigravity
        }
    });
    let _ = set_focused_tool(initial_tool);
    if let Some(dark) = probed_dark {
        let _ = set_system_dark(dark);
    }

    let menu = build_tray_menu(app, snapshot)?;
    let status = resolve_tool_tray_status(snapshot, initial_tool);
    let (rgba, w, h, is_template) =
        render_tray_icon(initial_tool, status.severity, current_system_dark());
    let title = format_tray_title_for_tool(snapshot, initial_tool);
    let tooltip = format_tray_tooltip(snapshot);

    let img = Image::new_owned(rgba, w, h);
    let builder = TrayIconBuilder::with_id(TRAY_ID);
    let builder = if is_template {
        builder.icon_templated(img)
    } else {
        builder.icon(img)
    }
    .title(&title)
    .tooltip(&tooltip)
    .menu(&menu)
    .show_menu_on_left_click(false);

    builder
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => show_main_window(app),
            "refresh" => {
                let app_handle = app.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = crate::state::refresh_and_notify(&app_handle).await;
                });
            }
            "quit" => {
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                rect,
                ..
            } = event
            {
                toggle_popover(tray.app_handle(), rect);
            }
        })
        .build(app)?;

    Ok(())
}

#[cfg(target_os = "macos")]
fn sync_macos_tray_from_system(app: &AppHandle) {
    let (detected_tool, detected_dark) = probe_macos_frontmost_and_dark();
    let tool_changed = detected_tool.is_some_and(set_focused_tool);
    let dark_changed = detected_dark.is_some_and(set_system_dark);
    if tool_changed || dark_changed {
        let snapshot = app
            .state::<crate::state::AppState>()
            .snapshot
            .read()
            .ok()
            .map(|s| s.clone());
        if let Some(snapshot) = snapshot {
            refresh_tray_visual(app, &snapshot, false);
        }
    }
}

pub fn spawn_foreground_watcher(app: AppHandle) {
    #[cfg(target_os = "macos")]
    {
        use std::cell::RefCell;
        use std::ptr::NonNull;

        use block2::RcBlock;
        use objc2::rc::Retained;
        use objc2::runtime::ProtocolObject;
        use objc2_app_kit::{
            NSWorkspace, NSWorkspaceDidActivateApplicationNotification,
            NSWorkspaceDidWakeNotification, NSWorkspaceWillSleepNotification,
        };
        use objc2_foundation::{
            NSDistributedNotificationCenter, NSNotification, NSObjectProtocol, NSOperationQueue,
            NSString,
        };

        thread_local! {
            static OBSERVERS: RefCell<Vec<Retained<ProtocolObject<dyn NSObjectProtocol>>>> =
                const { RefCell::new(Vec::new()) };
        }

        let app_for_main = app.clone();
        let _ = app.run_on_main_thread(move || {
            let main_queue = NSOperationQueue::mainQueue();

            let app_ws = app_for_main.clone();
            let ws_block = RcBlock::new(move |_notif: NonNull<NSNotification>| {
                sync_macos_tray_from_system(&app_ws);
            });
            let ws_center = NSWorkspace::sharedWorkspace().notificationCenter();
            let ws_obs = unsafe {
                ws_center.addObserverForName_object_queue_usingBlock(
                    Some(NSWorkspaceDidActivateApplicationNotification),
                    None,
                    Some(&main_queue),
                    &ws_block,
                )
            };

            let app_theme = app_for_main.clone();
            let theme_block = RcBlock::new(move |_notif: NonNull<NSNotification>| {
                sync_macos_tray_from_system(&app_theme);
            });
            let theme_name = NSString::from_str("AppleInterfaceThemeChangedNotification");
            let dist_center = NSDistributedNotificationCenter::defaultCenter();
            let theme_obs = unsafe {
                dist_center.addObserverForName_object_queue_usingBlock(
                    Some(&theme_name),
                    None,
                    Some(&main_queue),
                    &theme_block,
                )
            };

            OBSERVERS.with(|cell| {
                let mut slot = cell.borrow_mut();
                slot.push(ws_obs);
                slot.push(theme_obs);
                // System power transitions only. A display going dark on an
                // otherwise active Mac must not pause an ongoing work session.
                for (name, sleeping) in unsafe {
                    [
                        (NSWorkspaceWillSleepNotification, true),
                        (NSWorkspaceDidWakeNotification, false),
                    ]
                } {
                    let handle = app_for_main.clone();
                    let callback = RcBlock::new(move |_notif: NonNull<NSNotification>| {
                        crate::sync::system_sleep_changed(&handle, sleeping);
                    });
                    slot.push(unsafe {
                        ws_center.addObserverForName_object_queue_usingBlock(
                            Some(name),
                            None,
                            Some(&main_queue),
                            &callback,
                        )
                    });
                }
            });
        });
    }
    #[cfg(not(target_os = "macos"))]
    let _ = app;
}

pub fn init_popover_window(app: &AppHandle) -> tauri::Result<()> {
    if app.get_webview_window(POPOVER_LABEL).is_some() {
        return Ok(());
    }

    let builder = WebviewWindowBuilder::new(
        app,
        POPOVER_LABEL,
        WebviewUrl::App("index.html?view=tray".into()),
    )
    .title("Duet")
    .inner_size(POPOVER_WIDTH, POPOVER_INITIAL_HEIGHT)
    .resizable(false)
    .decorations(false)
    .transparent(true)
    .shadow(true)
    .always_on_top(true)
    .skip_taskbar(true)
    .visible(false)
    .visible_on_all_workspaces(true);

    let window = builder.build()?;
    #[cfg(target_os = "macos")]
    {
        window.set_background_color(Some(tauri::window::Color(0, 0, 0, 0)))?;
        crate::tray_panel::attach_webview_to_panel(&window, POPOVER_WIDTH, POPOVER_INITIAL_HEIGHT)?;
    }
    #[cfg(not(target_os = "macos"))]
    let _ = window;

    Ok(())
}

pub fn compute_popover_origin(
    tray_x: f64,
    tray_y: f64,
    tray_w: f64,
    tray_h: f64,
    mon_x: f64,
    mon_w: f64,
    popover_w: f64,
) -> (f64, f64) {
    let raw_x = tray_x + (tray_w - popover_w) / 2.0;
    let min_x = mon_x + POPOVER_EDGE_MARGIN;
    let max_x = (mon_x + mon_w - popover_w - POPOVER_EDGE_MARGIN).max(min_x);
    let x = raw_x.clamp(min_x, max_x);
    let y = tray_y + tray_h + POPOVER_GAP_Y;
    (x, y)
}

fn resolve_popover_top_left(window: &WebviewWindow, rect: tauri::Rect) -> (f64, f64) {
    let rect_pos = rect.position.to_physical::<i32>(1.0);
    let target_monitor = window
        .available_monitors()
        .ok()
        .and_then(|monitors| {
            monitors.into_iter().find(|m| {
                let pos = m.position();
                let size = m.size();
                rect_pos.x >= pos.x
                    && rect_pos.x < pos.x + size.width as i32
                    && rect_pos.y >= pos.y
                    && rect_pos.y < pos.y + size.height as i32
            })
        })
        .or_else(|| window.current_monitor().ok().flatten())
        .or_else(|| window.primary_monitor().ok().flatten());

    let scale = target_monitor
        .as_ref()
        .map(|m| m.scale_factor())
        .unwrap_or(1.0);
    let tray_pos = rect.position.to_logical::<f64>(scale);
    let tray_size = rect.size.to_logical::<f64>(scale);

    let (mon_x, mon_y, mon_w) = target_monitor
        .as_ref()
        .map(|m| {
            let pos = m.position();
            let size = m.size();
            (
                pos.x as f64 / scale,
                pos.y as f64 / scale,
                size.width as f64 / scale,
            )
        })
        .unwrap_or((
            0.0,
            0.0,
            (tray_pos.x + tray_size.width + 64.0).max(POPOVER_WIDTH + 32.0),
        ));

    let (x, y) = compute_popover_origin(
        tray_pos.x,
        tray_pos.y,
        tray_size.width,
        tray_size.height,
        mon_x,
        mon_w,
        POPOVER_WIDTH,
    );
    (x, y.max(mon_y + 24.0))
}

#[cfg(not(target_os = "macos"))]
pub fn on_popover_blur(window: &Window) {
    if let Ok(mut slot) = last_blur_slot().lock() {
        *slot = Some(Instant::now());
    }
    let _ = window.hide();
}

#[cfg(target_os = "macos")]
pub fn on_popover_blur(_window: &Window) {}

pub fn hide_popover(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    {
        crate::tray_panel::hide_panel(app);
    }
    #[cfg(not(target_os = "macos"))]
    if let Some(win) = app.get_webview_window(POPOVER_LABEL) {
        let _ = win.hide();
    }
}

pub fn resize_popover(app: &AppHandle, height: f64) {
    if !height.is_finite() {
        return;
    }
    let clamped = height.ceil().clamp(POPOVER_MIN_HEIGHT, POPOVER_MAX_HEIGHT);
    #[cfg(target_os = "macos")]
    {
        crate::tray_panel::resize_panel(app, POPOVER_WIDTH, clamped);
    }
    #[cfg(not(target_os = "macos"))]
    if let Some(win) = app.get_webview_window(POPOVER_LABEL) {
        let _ = win.set_size(tauri::LogicalSize::new(POPOVER_WIDTH, clamped));
    }
}

pub fn set_popover_theme(app: &AppHandle, mode: Option<String>) {
    #[cfg(target_os = "macos")]
    {
        crate::tray_panel::set_panel_theme(app, mode);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (app, mode);
}

pub fn toggle_popover(app: &AppHandle, rect: tauri::Rect) {
    if app.get_webview_window(POPOVER_LABEL).is_none() {
        let _ = init_popover_window(app);
    }
    let Some(win) = app.get_webview_window(POPOVER_LABEL) else {
        return;
    };
    let (x, y) = resolve_popover_top_left(&win, rect);

    #[cfg(target_os = "macos")]
    {
        crate::tray_panel::toggle_panel(app, x, y, POPOVER_WIDTH);
    }

    #[cfg(not(target_os = "macos"))]
    {
        if win.is_visible().unwrap_or(false) {
            let _ = win.hide();
            return;
        }
        if let Ok(mut slot) = last_blur_slot().lock() {
            if let Some(blur_at) = *slot {
                if blur_at.elapsed() < BLUR_DEBOUNCE {
                    *slot = None;
                    return;
                }
            }
            *slot = None;
        }
        let _ = win.set_position(tauri::LogicalPosition::new(x, y));
        let _ = win.show();
        let _ = win.set_focus();
    }
}

fn refresh_tray_visual(app: &AppHandle, snapshot: &DashboardSnapshot, rebuild_menu: bool) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };
    let tool = current_focused_tool();
    let status = resolve_tool_tray_status(snapshot, tool);
    let (rgba, w, h, is_template) = render_tray_icon(tool, status.severity, current_system_dark());
    let img = Image::new_owned(rgba, w, h);
    if is_template {
        let _ = tray.set_icon_templated(Some(img));
    } else {
        let _ = tray.set_icon(Some(img));
    }
    let _ = tray.set_title(Some(&format_tray_title_for_tool(snapshot, tool)));
    let _ = tray.set_tooltip(Some(&format_tray_tooltip(snapshot)));
    if rebuild_menu {
        if let Ok(menu) = build_tray_menu(app, snapshot) {
            let _ = tray.set_menu(Some(menu));
        }
    }
}

pub fn update_tray(app: &AppHandle, snapshot: &DashboardSnapshot) {
    refresh_tray_visual(app, snapshot, true);
}

pub fn show_main_window(app: &AppHandle) {
    hide_popover(app);
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.show();
        let _ = win.unminimize();
        let _ = win.set_focus();
        return;
    }
    if let Some(cfg) = app.config().app.windows.first() {
        if let Ok(builder) = WebviewWindowBuilder::from_config(app, cfg) {
            if let Ok(win) = builder.build() {
                #[cfg(target_os = "macos")]
                {
                    let _ = win.set_background_color(Some(tauri::window::Color(0, 0, 0, 0)));
                }
                let _ = win.show();
                let _ = win.set_focus();
            }
        }
    }
}

fn build_tray_menu(
    app: &AppHandle,
    snapshot: &DashboardSnapshot,
) -> tauri::Result<Menu<tauri::Wry>> {
    let menu = Menu::new(app)?;
    let open_item = MenuItem::with_id(app, "open", "打开 Duet 窗口", true, None::<&str>)?;
    let refresh_item = MenuItem::with_id(app, "refresh", "立即刷新额度", true, None::<&str>)?;
    menu.append(&open_item)?;
    menu.append(&refresh_item)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;

    for (idx, label) in menu_lines(snapshot).iter().enumerate() {
        menu.append(&MenuItem::with_id(
            app,
            format!("quota-{idx}"),
            label,
            false,
            None::<&str>,
        )?)?;
    }
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    let quit_item = MenuItem::with_id(app, "quit", "退出 Duet", true, None::<&str>)?;
    menu.append(&quit_item)?;
    Ok(menu)
}

fn remaining(windows: &[QuotaWindow], key: &str) -> String {
    windows
        .iter()
        .find(|q| q.window == key)
        .map(|q| {
            if q.resets_at.is_some_and(|at| at <= Utc::now()) {
                "待确认".into()
            } else {
                format!("{:.0}%", q.remaining_percent)
            }
        })
        .unwrap_or_else(|| "—".into())
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrayToolStatus {
    pub percent: Option<f64>,
    pub severity: TraySeverity,
}

pub fn resolve_tool_tray_status(snapshot: &DashboardSnapshot, tool: ToolKind) -> TrayToolStatus {
    let mut matching: Vec<&QuotaWindow> = snapshot
        .quotas
        .iter()
        .filter(|q| q.tool == tool && (tool == ToolKind::Codex || pool_name(&q.group) == "Gemini"))
        .collect();
    if matching.is_empty() && tool == ToolKind::Antigravity {
        matching = snapshot.quotas.iter().filter(|q| q.tool == tool).collect();
    }
    let now = Utc::now();
    matching.retain(|q| q.resets_at.is_none_or(|at| at > now));
    if matching.is_empty() {
        return TrayToolStatus {
            percent: None,
            severity: TraySeverity::Healthy,
        };
    }

    let weekly_exhausted = matching
        .iter()
        .any(|q| q.window == "weekly" && q.remaining_percent <= 0.0);

    let primary_pct = if let Some(q) = matching.iter().find(|q| q.window == "5h") {
        if weekly_exhausted {
            0.0
        } else {
            q.remaining_percent
        }
    } else if let Some(q) = matching
        .iter()
        .find(|q| q.window == "weekly")
        .or_else(|| matching.iter().find(|q| q.window == "monthly"))
        .or_else(|| matching.first())
    {
        q.remaining_percent
    } else {
        0.0
    };

    let lowest_pct = if weekly_exhausted {
        0.0
    } else {
        matching
            .iter()
            .map(|q| q.remaining_percent)
            .fold(f64::INFINITY, f64::min)
    };

    let severity = if lowest_pct <= 10.0 {
        TraySeverity::Critical
    } else if lowest_pct <= 20.0 {
        TraySeverity::Warning
    } else {
        TraySeverity::Healthy
    };

    let shown_pct = if severity != TraySeverity::Healthy {
        lowest_pct
    } else {
        primary_pct
    };

    TrayToolStatus {
        percent: Some(shown_pct.clamp(0.0, 100.0)),
        severity,
    }
}

pub fn format_tray_title_for_tool(snapshot: &DashboardSnapshot, tool: ToolKind) -> String {
    resolve_tool_tray_status(snapshot, tool)
        .percent
        .map(|p| format!("{:.0}%", p))
        .unwrap_or_default()
}

pub fn format_tray_tooltip(snapshot: &DashboardSnapshot) -> String {
    let lines = menu_lines(snapshot);
    if lines.is_empty() {
        "Duet — Codex & Antigravity".to_string()
    } else {
        lines.join("  |  ")
    }
}

fn format_codex_plan_short(snapshot: &DashboardSnapshot) -> Option<&'static str> {
    let plan = snapshot
        .codex_account
        .as_ref()
        .and_then(|a| a.plan_type.as_deref())?;
    match plan.trim().to_ascii_lowercase().as_str() {
        "pro" => Some("Pro"),
        "plus" => Some("Plus"),
        "team" => Some("Team"),
        "business" => Some("Business"),
        "enterprise" => Some("Enterprise"),
        "edu" => Some("Edu"),
        "go" => Some("Go"),
        "free" => Some("Free"),
        "api" => Some("API"),
        _ => None,
    }
}

fn menu_lines(snapshot: &DashboardSnapshot) -> Vec<String> {
    let mut lines = vec![];
    let active = snapshot.agy_accounts.iter().find(|a| a.is_active);
    let mut pools = std::collections::BTreeMap::<String, Vec<_>>::new();
    for q in &snapshot.quotas {
        let label = if q.tool == ToolKind::Codex {
            match format_codex_plan_short(snapshot) {
                Some(plan) => format!("Codex ({plan})"),
                None => "Codex".to_string(),
            }
        } else {
            format!(
                "{} · {}",
                active.map(|a| a.label.as_str()).unwrap_or("Agy"),
                pool_name(&q.group)
            )
        };
        pools.entry(label).or_default().push(q.clone());
    }
    for (label, qs) in pools {
        let has_5h = qs.iter().any(|q| q.window == "5h");
        let has_weekly = qs.iter().any(|q| q.window == "weekly");
        let has_monthly = qs.iter().any(|q| q.window == "monthly");
        let weekly_exhausted = qs.iter().any(|q| {
            q.window == "weekly"
                && q.remaining_percent <= 0.0
                && q.resets_at.is_none_or(|at| at > Utc::now())
        });
        if has_5h && has_weekly {
            if weekly_exhausted {
                lines.push(format!(
                    "{label}   5h 已受周限   周 {}",
                    remaining(&qs, "weekly")
                ));
            } else {
                lines.push(format!(
                    "{label}   5h {}   周 {}",
                    remaining(&qs, "5h"),
                    remaining(&qs, "weekly")
                ));
            }
        } else if has_weekly {
            lines.push(format!("{label}   周 {}", remaining(&qs, "weekly")));
        } else if has_monthly {
            lines.push(format!("{label}   月 {}", remaining(&qs, "monthly")));
        } else if has_5h {
            lines.push(format!("{label}   5h {}", remaining(&qs, "5h")));
        } else if let Some(first) = qs.first() {
            lines.push(format!("{label}   {} {:.0}%", first.window, first.remaining_percent));
        }
    }
    let now = Utc::now();
    for a in snapshot.agy_accounts.iter().filter(|a| !a.is_active) {
        let mut forecasts = a
            .forecasts
            .iter()
            .filter(|f| f.blocked || f.at.is_some())
            .collect::<Vec<_>>();
        forecasts.sort_by_key(|f| (!f.blocked, f.pool != "Gemini"));
        if forecasts.is_empty() {
            lines.push(format!(
                "{} · {}",
                a.label,
                if a.quotas.is_empty() {
                    "暂无快照"
                } else {
                    "暂无重置时间"
                }
            ));
        }
        for f in forecasts {
            let info = match f.display_time(now) {
                Some(at) if at <= now => "已到预计时间，待确认".to_string(),
                Some(at) => format!(
                    "预计 {} {}",
                    at.with_timezone(&Local).format("%m-%d %H:%M"),
                    if f.blocked { "恢复" } else { "重置" }
                ),
                None => "恢复时间待确认".into(),
            };
            lines.push(format!("{} · {}  {info}", a.label, f.pool));
        }
    }
    if lines.is_empty() {
        lines.push("暂无额度记录".into());
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use duet_core::{AgyAccountSnapshot, recovery::Forecast};

    #[test]
    fn menu_follows_standby_in_both_directions() {
        let now = Utc::now();
        let account = |label: &str, active| AgyAccountSnapshot {
            id: label.into(),
            label: label.into(),
            is_active: active,
            quotas: vec![],
            forecasts: vec![Forecast {
                pool: "Gemini".into(),
                at: Some(now + chrono::Duration::hours(1)),
                later_at: None,
                blocked: true,
            }],
            bound_email: None,
            updated_at: Some(now),
            has_unrecorded_activity: false,
        };
        for (current, other) in [("主账号", "备用账号"), ("备用账号", "主账号")] {
            let s = DashboardSnapshot {
                quotas: vec![],
                agy_accounts: vec![account(current, true), account(other, false)],
                active_agy_account_id: current.into(),
                codex_account: None,
                codex_usage: Default::default(),
                agy_usage: Default::default(),
                combined_usage: Default::default(),
                warnings: vec![],
                refreshed_at: now,
                quota_updated_at: None,
            };
            let lines = menu_lines(&s);
            assert_eq!(lines.len(), 1);
            assert!(lines[0].contains(other) && lines[0].contains("恢复"));
        }
    }

    #[test]
    fn tray_dims_5h_when_weekly_is_exhausted() {
        let now = Utc::now();
        let qw = |tool, group: &str, window: &str, remaining_percent| QuotaWindow {
            tool,
            group: group.into(),
            window: window.into(),
            remaining_percent,
            used_percent: 100.0 - remaining_percent,
            resets_at: None,
            source: "test".into(),
            fetched_at: now,
        };
        let snapshot = DashboardSnapshot {
            quotas: vec![
                qw(ToolKind::Codex, "Codex", "5h", 80.0),
                qw(ToolKind::Codex, "Codex", "weekly", 40.0),
                qw(ToolKind::Antigravity, "Gemini Models", "5h", 90.0),
                qw(ToolKind::Antigravity, "Gemini Models", "weekly", 0.0),
            ],
            agy_accounts: vec![],
            active_agy_account_id: "primary".into(),
            codex_account: None,
            codex_usage: Default::default(),
            agy_usage: Default::default(),
            combined_usage: Default::default(),
            warnings: vec![],
            refreshed_at: now,
            quota_updated_at: None,
        };
        assert_eq!(format_tray_title_for_tool(&snapshot, ToolKind::Codex), "80%");
        assert_eq!(
            resolve_tool_tray_status(&snapshot, ToolKind::Codex).severity,
            TraySeverity::Healthy
        );
        assert_eq!(
            format_tray_title_for_tool(&snapshot, ToolKind::Antigravity),
            "0%"
        );
        assert_eq!(
            resolve_tool_tray_status(&snapshot, ToolKind::Antigravity).severity,
            TraySeverity::Critical
        );
        let lines = menu_lines(&snapshot);
        assert!(lines.iter().any(|l| l.contains("Codex") && l.contains("5h 80%")));
        assert!(lines.iter().any(|l| l.contains("Gemini") && l.contains("5h 已受周限") && l.contains("周 0%")));
    }

    #[test]
    fn tray_handles_codex_pro_single_weekly_window() {
        let now = Utc::now();
        let snapshot = DashboardSnapshot {
            quotas: vec![QuotaWindow {
                tool: ToolKind::Codex,
                group: "Codex".into(),
                window: "weekly".into(),
                remaining_percent: 78.0,
                used_percent: 22.0,
                resets_at: None,
                source: "app-server".into(),
                fetched_at: now,
            }],
            agy_accounts: vec![],
            active_agy_account_id: "primary".into(),
            codex_account: Some(duet_core::CodexAccountInfo {
                plan_type: Some("pro".into()),
                auth_type: Some("chatgpt".into()),
                email: None,
                source: Some("app-server".into()),
            }),
            codex_usage: Default::default(),
            agy_usage: Default::default(),
            combined_usage: Default::default(),
            warnings: vec![],
            refreshed_at: now,
            quota_updated_at: None,
        };
        assert_eq!(format_tray_title_for_tool(&snapshot, ToolKind::Codex), "78%");
        assert_eq!(
            resolve_tool_tray_status(&snapshot, ToolKind::Codex).severity,
            TraySeverity::Healthy
        );
        let lines = menu_lines(&snapshot);
        assert!(lines.iter().any(|l| l == "Codex (Pro)   周 78%"));
        let mut expired = snapshot;
        expired.quotas[0].resets_at = Some(now);
        assert_eq!(resolve_tool_tray_status(&expired, ToolKind::Codex).percent, None);
        assert!(menu_lines(&expired).iter().any(|l| l.contains("周 待确认")));
    }

    #[test]
    fn classifies_codex_antigravity_and_neutral_foreground_apps() {
        assert_eq!(
            classify_foreground_tool(Some("com.openai.codex"), Some("ChatGPT")),
            Some(ToolKind::Codex)
        );
        assert_eq!(
            classify_foreground_tool(Some("com.opencodex.desktop"), Some("OpenCodex")),
            Some(ToolKind::Codex)
        );
        assert_eq!(
            classify_foreground_tool(Some("com.google.antigravity"), Some("Antigravity")),
            Some(ToolKind::Antigravity)
        );
        assert_eq!(
            classify_foreground_tool(Some("com.apple.Safari"), Some("Safari")),
            None
        );
    }

    #[test]
    fn alerts_on_low_weekly_even_when_5h_is_full() {
        let now = Utc::now();
        let snapshot = DashboardSnapshot {
            quotas: vec![
                QuotaWindow {
                    tool: ToolKind::Codex,
                    group: "Codex".into(),
                    window: "5h".into(),
                    remaining_percent: 100.0,
                    used_percent: 0.0,
                    resets_at: None,
                    source: "app-server".into(),
                    fetched_at: now,
                },
                QuotaWindow {
                    tool: ToolKind::Codex,
                    group: "Codex".into(),
                    window: "weekly".into(),
                    remaining_percent: 8.0,
                    used_percent: 92.0,
                    resets_at: None,
                    source: "app-server".into(),
                    fetched_at: now,
                },
            ],
            agy_accounts: vec![],
            active_agy_account_id: "primary".into(),
            codex_account: None,
            codex_usage: Default::default(),
            agy_usage: Default::default(),
            combined_usage: Default::default(),
            warnings: vec![],
            refreshed_at: now,
            quota_updated_at: None,
        };
        let status = resolve_tool_tray_status(&snapshot, ToolKind::Codex);
        assert_eq!(status.severity, TraySeverity::Critical);
        assert_eq!(status.percent, Some(8.0));
        assert_eq!(format_tray_title_for_tool(&snapshot, ToolKind::Codex), "8%");
    }

    #[test]
    fn positions_popover_centered_below_tray_icon() {
        let (x, y) = compute_popover_origin(1000.0, 0.0, 120.0, 24.0, 0.0, 1728.0, 320.0);
        assert_eq!(x, 900.0);
        assert_eq!(y, 30.0);
    }

    #[test]
    fn clamps_popover_inside_right_screen_edge() {
        let (x, y) = compute_popover_origin(1620.0, 0.0, 100.0, 24.0, 0.0, 1728.0, 320.0);
        assert_eq!(x, 1400.0);
        assert_eq!(y, 30.0);
    }

    #[test]
    fn clamps_popover_on_offset_secondary_monitor() {
        let (x, y) = compute_popover_origin(-400.0, 0.0, 80.0, 24.0, -1920.0, 1920.0, 320.0);
        assert_eq!(x, -520.0);
        assert_eq!(y, 30.0);
        let (right_x, _) =
            compute_popover_origin(-90.0, 0.0, 80.0, 24.0, -1920.0, 1920.0, 320.0);
        assert_eq!(right_x, -328.0);
    }
}
