//! The tray icon: About, check for updates, quit.
//!
//! On Linux the tray needs libayatana-appindicator (or libappindicator) at
//! runtime. Without it there's no tray and closing the window quits. The
//! library is checked before building the tray, because the tray crate panics
//! when it can't load it.

use std::sync::OnceLock;

use tauri::{
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, Wry,
};

const WINDOW: &str = "about";

const ABOUT: &str = "about";
const UPDATE: &str = "update";
const QUIT: &str = "quit";

/// Set once the tray icon is up: its update entry.
#[derive(Default)]
pub struct Tray {
    update: OnceLock<MenuItem<Wry>>,
}

/// Whether the tray icon is up.
pub fn available(app: &AppHandle) -> bool {
    app.state::<Tray>().update.get().is_some()
}

pub fn show_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(WINDOW) {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// Names the found version in the menu, or goes back to "Check for updates".
pub fn set_update(app: &AppHandle, version: Option<&str>) {
    if let Some(item) = app.state::<Tray>().update.get() {
        let text = match version {
            Some(version) => format!("Update to {version}…"),
            None => "Check for updates".to_string(),
        };
        if let Err(e) = item.set_text(text) {
            log::warn!("tray: {e}");
        }
    }
}

pub fn setup(app: &AppHandle) {
    if !runtime_available() {
        log::warn!(
            "no tray: libayatana-appindicator3 isn't installed; closing the window will quit"
        );
        return;
    }
    match build(app) {
        Ok(update) => {
            let _ = app.state::<Tray>().update.set(update);
        }
        Err(e) => log::warn!("no tray: {e}"),
    }
}

fn build(app: &AppHandle) -> tauri::Result<MenuItem<Wry>> {
    let about = MenuItem::with_id(app, ABOUT, "About IronDrive", true, None::<&str>)?;
    let update = MenuItem::with_id(app, UPDATE, "Check for updates", true, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let quit = MenuItem::with_id(app, QUIT, "Quit IronDrive", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&about, &update, &separator, &quit])?;

    let mut builder = TrayIconBuilder::with_id("main")
        .tooltip("IronDrive")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(on_menu)
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_window(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(update)
}

fn on_menu(app: &AppHandle, event: MenuEvent) {
    match event.id().as_ref() {
        ABOUT => show_window(app),
        UPDATE => {
            show_window(app);
            // The window runs the check, so it shows the result.
            let _ = app.emit("update:check", ());
        }
        QUIT => app.exit(0),
        _ => {}
    }
}

/// The tray crate loads the indicator library itself and panics if it can't
/// (and panics abort in release builds), so look for it first.
#[cfg(target_os = "linux")]
fn runtime_available() -> bool {
    const LIBS: [&str; 4] = [
        "libayatana-appindicator3.so.1\0",
        "libappindicator3.so.1\0",
        "libayatana-appindicator3.so\0",
        "libappindicator3.so\0",
    ];
    LIBS.iter().any(|name| {
        // SAFETY: a NUL-terminated name; the handle is closed right away.
        unsafe {
            let handle = libc::dlopen(name.as_ptr().cast(), libc::RTLD_LAZY);
            if !handle.is_null() {
                libc::dlclose(handle);
            }
            !handle.is_null()
        }
    })
}

#[cfg(not(target_os = "linux"))]
fn runtime_available() -> bool {
    true
}
