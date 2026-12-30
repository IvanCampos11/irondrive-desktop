//! What the About window can ask for, besides updates.

use serde::Deserialize;
use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;

use crate::settings::{Settings, Store};

/// The pages the window links to. A fixed list, so the webview can't have an
/// arbitrary address opened.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Link {
    Source,
    License,
    Releases,
}

impl Link {
    fn url(self) -> &'static str {
        match self {
            Self::Source => "https://github.com/IvanCampos11/irondrive-desktop",
            Self::License => "https://github.com/IvanCampos11/irondrive-desktop/blob/main/LICENSE",
            Self::Releases => "https://github.com/IvanCampos11/irondrive-desktop/releases",
        }
    }
}

#[tauri::command]
pub fn app_version(app: AppHandle) -> String {
    app.package_info().version.to_string()
}

#[tauri::command]
pub fn settings_get(store: State<'_, Store>) -> Settings {
    store.get()
}

/// Switches the update channel. An update found on the old channel is
/// forgotten.
#[tauri::command]
pub async fn settings_set_prereleases(app: AppHandle, enabled: bool) -> Result<(), String> {
    crate::updates::set_prereleases(&app, enabled).await
}

#[tauri::command]
pub fn open_link(app: AppHandle, link: Link) -> Result<(), String> {
    app.opener()
        .open_url(link.url(), None::<&str>)
        .map_err(|e| e.to_string())
}
