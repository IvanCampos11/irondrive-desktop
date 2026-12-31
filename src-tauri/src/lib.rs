//! IronDrive desktop client. The plan for the drive is in `docs/design.md`;
//! so far this is the app around it: tray, About window and self-updates.

mod commands;
mod settings;
mod tray;
mod updates;
mod updates_policy;

use tauri::Manager;

pub fn run() {
    tauri::Builder::default()
        // Must be first: a second launch just shows the running app's window.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            tray::show_window(app);
        }))
        .plugin(
            tauri_plugin_log::Builder::new()
                .level(log::LevelFilter::Info)
                .build(),
        )
        // Used from Rust only; the webview has no permission to call it.
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(updates::Updates::default())
        .manage(tray::Tray::default())
        .setup(|app| {
            let dir = app.path().app_config_dir()?;
            app.manage(settings::Store::load(&dir));
            tray::setup(app.handle());
            updates::start_checker(app.handle().clone());
            Ok(())
        })
        .on_window_event(|window, event| {
            // With a tray, closing the window leaves the app running. Without
            // one there would be no way back, so closing quits.
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if tray::available(window.app_handle()) {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_version,
            commands::settings_get,
            commands::settings_set_prereleases,
            commands::open_link,
            updates::update_status,
            updates::update_check,
            updates::update_install,
        ])
        .run(tauri::generate_context!())
        .expect("error while running IronDrive");
}
