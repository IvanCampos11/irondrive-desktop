//! Updating the app from GitHub Releases.
//!
//! The release workflow signs the packages and publishes `latest.json` with
//! one entry per kind of install (`linux-x86_64-deb`, `-rpm`, `-appimage`,
//! `windows-x86_64-nsis`). The `releases/latest/download` URL in
//! `tauri.conf.json` always points at the newest stable release. With "Get
//! pre-release versions" on, the app reads the `update-channel-prerelease`
//! release instead, whose `latest.json` every release replaces. The public key
//! in `tauri.conf.json` rejects anything not signed with the release key, and
//! the updater only accepts newer versions.
//!
//! The app checks on its own but only installs when asked. A .deb or .rpm is
//! installed through `pkexec`, which shows the system password prompt. A copy
//! that wasn't installed from our files gets a link to the releases instead.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Duration;

use serde::Serialize;
use tauri::utils::config::BundleType;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::settings::Store;
use crate::updates_policy::{
    artifact_fits, classify, strip_deleted, unsupported_message, Bundle, InstallKind, Probe,
    NO_FILE_MESSAGE,
};

const PRERELEASE_ENDPOINT: &str =
    "https://github.com/IvanCampos11/irondrive-desktop/releases/download/update-channel-prerelease/latest.json";

/// First check shortly after start, then this often while the app runs.
const FIRST_CHECK: Duration = Duration::from_secs(15);
const CHECK_EVERY: Duration = Duration::from_secs(6 * 60 * 60);

#[derive(Default)]
pub struct Updates {
    /// The update found by the last check, so that installing takes exactly
    /// what the user was shown.
    pending: Mutex<Option<Update>>,
    /// Held while checking, installing or switching channel, so a slow check
    /// of the old channel can't come back after the switch.
    work: tokio::sync::Mutex<()>,
}

impl Updates {
    fn pending(&self) -> Option<Update> {
        self.pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn set_pending(&self, update: Option<Update>) {
        *self.pending.lock().unwrap_or_else(PoisonError::into_inner) = update;
    }
}

#[derive(Serialize, Clone)]
pub struct UpdateInfo {
    /// The newer version, if there is one.
    version: Option<String>,
    /// False when this copy can't replace itself; `blocked` says why.
    can_install: bool,
    /// Installing shows the system password prompt (`.deb` / `.rpm`).
    needs_password: bool,
    blocked: Option<String>,
}

#[derive(Serialize, Clone)]
struct Progress {
    done: u64,
    total: Option<u64>,
}

fn exe_path() -> &'static Path {
    static EXE: OnceLock<PathBuf> = OnceLock::new();
    EXE.get_or_init(|| {
        let exe = std::env::current_exe().unwrap_or_default();
        PathBuf::from(strip_deleted(&exe.to_string_lossy()))
    })
}

fn in_path(program: &str) -> bool {
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|dir| dir.join(program).is_file()))
        .unwrap_or(false)
}

/// Whether `program args… exe` succeeds (the package database knows the file).
fn package_owns(program: &str, args: &[&str], exe: &Path) -> bool {
    Command::new(program)
        .args(args)
        .arg(exe)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

fn probe() -> Probe {
    let mut probe = Probe {
        linux: cfg!(target_os = "linux"),
        appimage: std::env::var_os("APPIMAGE").is_some(),
        sandboxed: std::env::var_os("FLATPAK_ID").is_some()
            || Path::new("/.flatpak-info").exists()
            || std::env::var_os("SNAP").is_some(),
        bundle: match tauri::utils::platform::bundle_type() {
            Some(BundleType::Deb) => Bundle::Deb,
            Some(BundleType::Rpm) => Bundle::Rpm,
            _ => Bundle::Other,
        },
        owned_by_dpkg: false,
        owned_by_rpm: false,
        has_pkexec: false,
    };
    if probe.linux && !probe.appimage && !probe.sandboxed {
        let exe = exe_path();
        match probe.bundle {
            Bundle::Deb => probe.owned_by_dpkg = package_owns("dpkg-query", &["-S"], exe),
            Bundle::Rpm => probe.owned_by_rpm = package_owns("rpm", &["-qf"], exe),
            Bundle::Other => {}
        }
        probe.has_pkexec = in_path("pkexec");
    }
    probe
}

/// How this copy can be updated. Looked up once; it can't change while running.
fn install_kind() -> InstallKind {
    static KIND: OnceLock<InstallKind> = OnceLock::new();
    *KIND.get_or_init(|| {
        let kind = classify(&probe());
        log::info!("updates: this copy is {kind:?}");
        kind
    })
}

fn describe(update: Option<&Update>) -> UpdateInfo {
    let kind = install_kind();
    let fits = update.is_none_or(|u| artifact_fits(kind, u.download_url.path()));
    let blocked = match kind {
        InstallKind::Unsupported(why) => Some(unsupported_message(why).to_string()),
        _ if !fits => Some(NO_FILE_MESSAGE.to_string()),
        _ => None,
    };
    UpdateInfo {
        version: update.map(|u| u.version.clone()),
        can_install: blocked.is_none(),
        needs_password: kind.needs_password(),
        blocked,
    }
}

async fn check_now(app: &AppHandle) -> Result<UpdateInfo, String> {
    let updates = app.state::<Updates>();
    let _work = updates.work.lock().await;
    let mut builder = app.updater_builder();
    if app.state::<Store>().get().prereleases {
        let url = url::Url::parse(PRERELEASE_ENDPOINT).expect("valid constant URL");
        builder = builder
            .endpoints(vec![url])
            .map_err(|e| format!("Updates aren't available: {e}"))?;
    }
    let update = builder
        .build()
        .map_err(|e| format!("Updates aren't available: {e}"))?
        .check()
        .await
        .map_err(|e| format!("Couldn't check for updates: {e}"))?;
    let info = describe(update.as_ref());
    crate::tray::set_update(app, info.version.as_deref());
    updates.set_pending(update);
    Ok(info)
}

/// Saves the channel choice and forgets what the other channel offered.
pub async fn set_prereleases(app: &AppHandle, enabled: bool) -> Result<(), String> {
    let updates = app.state::<Updates>();
    let _work = updates.work.lock().await;
    app.state::<Store>()
        .update(|s| s.prereleases = enabled)
        .map_err(|e| format!("Couldn't save the setting: {e}"))?;
    updates.set_pending(None);
    crate::tray::set_update(app, None);
    Ok(())
}

/// Checks in the background and tells the window when there's an update.
pub fn start_checker(app: AppHandle) {
    // Find out how this copy was installed now, while the executable is
    // certainly the one that was started.
    let _ = install_kind();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST_CHECK).await;
        loop {
            match check_now(&app).await {
                Ok(info) if info.version.is_some() => {
                    let _ = app.emit("update:found", info);
                }
                Ok(_) => {}
                // Offline or GitHub unreachable: try again later.
                Err(e) => log::info!("{e}"),
            }
            tokio::time::sleep(CHECK_EVERY).await;
        }
    });
}

/// Starts the new version. A package install replaced our executable while it
/// ran, so `restart()` would look for a file that's gone; start the path
/// instead, a moment later so the single-instance check sees us gone.
fn restart(app: &AppHandle) {
    if install_kind().needs_password() {
        let _ = Command::new("sh")
            .arg("-c")
            .arg("sleep 1; exec \"$0\" \"$@\"")
            .arg(exe_path())
            .args(std::env::args_os().skip(1))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        app.exit(0);
        return;
    }
    // On Windows the installer has already closed the app by now.
    app.restart();
}

fn install_error(e: &tauri_plugin_updater::Error) -> String {
    use tauri_plugin_updater::Error as E;
    match e {
        E::AuthenticationFailed => "The password prompt was closed or the password wasn't accepted, so nothing was installed.".to_string(),
        E::DebInstallFailed | E::PackageInstallFailed => "The package manager couldn't install the update (or the password prompt was closed).".to_string(),
        e => format!("The update failed: {e}"),
    }
}

/// What the last check found, for a window that opens or reloads later.
#[tauri::command]
pub fn update_status(app: AppHandle) -> Option<UpdateInfo> {
    let update = app.state::<Updates>().pending()?;
    Some(describe(Some(&update)))
}

#[tauri::command]
pub async fn update_check(app: AppHandle) -> Result<UpdateInfo, String> {
    check_now(&app).await
}

/// Downloads, verifies and installs the update from the last check, then
/// restarts.
#[tauri::command]
pub async fn update_install(app: AppHandle) -> Result<(), String> {
    let updates = app.state::<Updates>();
    let _work = updates.work.lock().await;
    let update = updates
        .pending()
        .ok_or("No update to install. Check for updates first.")?;
    let info = describe(Some(&update));
    if let Some(why) = info.blocked {
        return Err(why);
    }
    let mut done: u64 = 0;
    let progress = app.clone();
    let bytes = update
        .download(
            move |chunk, total| {
                done += chunk as u64;
                let _ = progress.emit("update:progress", Progress { done, total });
            },
            || {},
        )
        .await
        .map_err(|e| format!("Couldn't download the update: {e}"))?;
    // A package install waits for the password prompt and the package manager.
    tauri::async_runtime::spawn_blocking(move || update.install(bytes))
        .await
        .map_err(|e| format!("The update failed: {e}"))?
        .map_err(|e| install_error(&e))?;
    restart(&app);
    Ok(())
}
