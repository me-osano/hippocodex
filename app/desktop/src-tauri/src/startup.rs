//! Startup/tray: silent launch, tray icon, single-instance argv forwarding,
//! and window-show helpers.

use super::AppState;
use crate::reader::*;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use tauri::{Manager, State};

/// Startup phase marks (debug builds / HIPPO_DEBUG_LOG only, mirroring
/// the render-timing logs in the engine) so startup regressions are
/// attributable instead of anecdotal. See docs/PERFORMANCE.md.
pub(crate) fn startup_log(label: &str) {
    if std::env::var_os("HIPPO_DEBUG_LOG").is_some() {
        eprintln!("[startup] {label}");
    }
}

pub(crate) fn show_main_window(handle: &tauri::AppHandle) {
    if let Some(window) = handle.get_webview_window("main") {
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Open paths handed to us at launch (OS file associations, second
/// launches forwarded by single-instance, HIPPO_OPEN_ON_START) and
/// push results to the already-running frontend. Repeats tolerate
/// the listener not being registered yet on a cold start.
pub(crate) fn emit_open_paths(
    handle: &tauri::AppHandle,
    state: &Arc<AppState>,
    paths: Vec<String>,
    repeats: usize,
    delay_ms: u64,
) {
    use tauri::Emitter;
    for path in paths {
        match open_any_path_blocking(state, &path) {
            Ok(OpenAnyOutcome::Pdf(result)) => {
                for _ in 0..repeats {
                    let _ = handle.emit_to("main", "hippo:document-opened", &result);
                    if delay_ms > 0 {
                        std::thread::sleep(std::time::Duration::from_millis(delay_ms));
                    }
                }
            }
            Ok(OpenAnyOutcome::File(result)) => {
                for _ in 0..repeats {
                    let _ = handle.emit_to("main", "hippo:file-opened", &result);
                    if delay_ms > 0 {
                        std::thread::sleep(std::time::Duration::from_millis(delay_ms));
                    }
                }
            }
            Err(e) => eprintln!("[startup] open failed for {path}: {e}"),
        }
    }
}

pub(crate) const MAIN_TRAY_ID: &str = "main-tray";

/// Dedicated 64×64 tray rendering of `assets/brand/hippocodex-mono-icon.png`
/// (trimmed, lightly padded, and downsampled offscreen; the OS scales it
/// to the tray size). Embedded so it works without external resources.
const TRAY_ICON_BYTES: &[u8] = include_bytes!("../icons/tray-64.png");

pub(crate) fn ensure_tray(app: &tauri::AppHandle) -> Result<(), String> {
    use tauri::menu::{Menu, MenuItem};
    use tauri::tray::TrayIconBuilder;
    if app.tray_by_id(MAIN_TRAY_ID).is_some() {
        return Ok(());
    }
    let show = MenuItem::with_id(app, "show", "Show Hippocodex", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let quit = MenuItem::with_id(app, "quit", "Quit Hippocodex", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let menu = Menu::with_items(app, &[&show, &quit]).map_err(|e| e.to_string())?;
    let mut builder = TrayIconBuilder::with_id(MAIN_TRAY_ID)
        .menu(&menu)
        .tooltip("Hippocodex")
        .on_menu_event(|app, event| match event.id().as_ref() {
            "show" => show_main_window(app),
            "quit" => {
                use tauri::Emitter;
                let _ = app.emit_to("main", "hippo:quit-requested", ());
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let tauri::tray::TrayIconEvent::Click {
                button: tauri::tray::MouseButton::Left,
                button_state: tauri::tray::MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        });
    // Prefer the dedicated mono-mark tray icon; fall back to the
    // application/window icon if the embedded asset cannot decode.
    match tauri::image::Image::from_bytes(TRAY_ICON_BYTES) {
        Ok(icon) => builder = builder.icon(icon),
        Err(error) => {
            eprintln!("[startup] tray mono icon unavailable ({error}); using window icon");
            if let Some(icon) = app.default_window_icon() {
                builder = builder.icon(icon.clone());
            }
        }
    }
    builder.build(app).map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub fn get_started_silent(state: State<'_, Arc<AppState>>) -> bool {
    state.started_silent
}

/// Reset the main webview's native page zoom to 100%.
///
/// Linux/WebKitGTK applies trackpad pinch as widget-level page zoom
/// that DOM `preventDefault` cannot stop (wry's zoom-hotkeys flag is
/// a no-op there); the frontend calls this from its capture-phase
/// pinch listeners so the zoom snaps back immediately while the
/// in-app document pinch handler drives real document zoom. On
/// Windows/macOS the platform zoom controls are already disabled by
/// default (wry `zoom_hotkeys_enabled: false`) and DOM prevention
/// suffices, so this is a no-op there.
#[tauri::command]
pub fn reset_webview_zoom(app: tauri::AppHandle) {
    use tauri::Manager;
    if let Some(webview) = app.get_webview_window("main") {
        let _ = webview.with_webview(|inner| {
            #[cfg(target_os = "linux")]
            {
                use webkit2gtk::WebViewExt;
                inner.inner().set_zoom_level(1.0);
            }
            #[cfg(not(target_os = "linux"))]
            {
                let _ = &inner;
            }
        });
    }
}

#[tauri::command]
pub fn set_tray_enabled(
    app: tauri::AppHandle,
    enabled: bool,
    close_to_tray: bool,
) -> Result<(), String> {
    app.state::<Arc<AppState>>()
        .close_to_tray_enabled
        .store(close_to_tray, Ordering::Relaxed);
    if enabled {
        ensure_tray(&app)
    } else {
        let _ = app.remove_tray_by_id(MAIN_TRAY_ID);
        Ok(())
    }
}

#[tauri::command]
pub fn quit_app(app: tauri::AppHandle) {
    app.exit(0);
}
