//! The decisions behind self-updating, kept free of I/O so they can be tested:
//! how this copy was installed and which release file fits it.

/// The kind of package the running binary was built into (stamped by the
/// bundler at build time).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bundle {
    Deb,
    Rpm,
    /// Anything else: AppImage, NSIS, or no stamp (cargo build).
    Other,
}

/// What we found out about the running copy.
#[derive(Debug, Clone, Copy)]
pub struct Probe {
    pub linux: bool,
    /// Running from an AppImage (`$APPIMAGE` is set).
    pub appimage: bool,
    /// Inside Flatpak or Snap.
    pub sandboxed: bool,
    pub bundle: Bundle,
    /// `dpkg` / `rpm` say the running executable belongs to an installed
    /// package of that system.
    pub owned_by_dpkg: bool,
    pub owned_by_rpm: bool,
    pub has_pkexec: bool,
}

/// Why a copy can't replace itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unsupported {
    /// Flatpak or Snap: the store updates it.
    Sandboxed,
    /// Installed by something other than a .deb/.rpm/AppImage we ship (a
    /// build from source, a package whose files the system doesn't track).
    OtherPackageManager,
    /// A .deb/.rpm install, but there is no way to ask for the password.
    NoPasswordPrompt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallKind {
    /// Windows and AppImage: replaces itself, no password.
    InPlace,
    /// Installed from our .deb: updated with `dpkg -i` through pkexec.
    Deb,
    /// Installed from our .rpm: updated with `rpm -U` through pkexec.
    Rpm,
    Unsupported(Unsupported),
}

impl InstallKind {
    /// Installing shows a system password prompt.
    pub fn needs_password(self) -> bool {
        matches!(self, Self::Deb | Self::Rpm)
    }
}

pub fn classify(p: &Probe) -> InstallKind {
    if !p.linux || p.appimage {
        return InstallKind::InPlace;
    }
    if p.sandboxed {
        return InstallKind::Unsupported(Unsupported::Sandboxed);
    }
    let (kind, owned) = match p.bundle {
        Bundle::Deb => (InstallKind::Deb, p.owned_by_dpkg),
        Bundle::Rpm => (InstallKind::Rpm, p.owned_by_rpm),
        // A source build, or a package from a distro's own recipe.
        Bundle::Other => {
            return InstallKind::Unsupported(Unsupported::OtherPackageManager);
        }
    };
    // A repackaged copy of our .deb still says "deb", even on a system without
    // dpkg. Only trust it when dpkg/rpm really manage the file.
    if !owned {
        return InstallKind::Unsupported(Unsupported::OtherPackageManager);
    }
    if !p.has_pkexec {
        return InstallKind::Unsupported(Unsupported::NoPasswordPrompt);
    }
    kind
}

/// What the user is told when this copy can't update itself.
pub fn unsupported_message(why: Unsupported) -> &'static str {
    match why {
        Unsupported::Sandboxed => {
            "This copy of IronDrive runs in a Flatpak or Snap sandbox, which updates it. Update it from your app store, or download the new version."
        }
        Unsupported::OtherPackageManager => {
            "This copy of IronDrive wasn't installed from our .deb, .rpm or AppImage, so it can't update itself. Update it the way you installed it, or download the new version."
        }
        Unsupported::NoPasswordPrompt => {
            "Updating a package needs pkexec (polkit) to ask for your password, and it isn't installed. Install polkit, or download the new version."
        }
    }
}

/// Shown when a release has no file for this kind of install.
pub const NO_FILE_MESSAGE: &str =
    "This release has no download that IronDrive can install for this copy yet. Download the new version from the release page.";

/// Whether a release file is the kind this install can use. Guards against
/// installing the wrong format when a release lists no file for our kind (the
/// updater falls back to the generic entry).
pub fn artifact_fits(kind: InstallKind, url_path: &str) -> bool {
    let path = url_path.to_ascii_lowercase();
    match kind {
        InstallKind::Deb => path.ends_with(".deb"),
        InstallKind::Rpm => path.ends_with(".rpm"),
        InstallKind::InPlace => !path.ends_with(".deb") && !path.ends_with(".rpm"),
        InstallKind::Unsupported(_) => false,
    }
}

/// `/proc/self/exe` gains this suffix when the file was replaced while running.
pub fn strip_deleted(path: &str) -> &str {
    path.strip_suffix(" (deleted)").unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn linux() -> Probe {
        Probe {
            linux: true,
            appimage: false,
            sandboxed: false,
            bundle: Bundle::Deb,
            owned_by_dpkg: true,
            owned_by_rpm: false,
            has_pkexec: true,
        }
    }

    #[test]
    fn windows_updates_in_place() {
        let p = Probe {
            linux: false,
            bundle: Bundle::Other,
            ..linux()
        };
        assert_eq!(classify(&p), InstallKind::InPlace);
    }

    #[test]
    fn appimage_updates_in_place() {
        let p = Probe {
            appimage: true,
            bundle: Bundle::Other,
            ..linux()
        };
        assert_eq!(classify(&p), InstallKind::InPlace);
    }

    #[test]
    fn deb_install_updates_through_dpkg() {
        assert_eq!(classify(&linux()), InstallKind::Deb);
        assert!(InstallKind::Deb.needs_password());
    }

    #[test]
    fn rpm_install_updates_through_rpm() {
        let p = Probe {
            bundle: Bundle::Rpm,
            owned_by_dpkg: false,
            owned_by_rpm: true,
            ..linux()
        };
        assert_eq!(classify(&p), InstallKind::Rpm);
    }

    #[test]
    fn a_repackaged_deb_is_not_ours_to_update() {
        // Stamped "deb", but dpkg has no record of the file.
        let p = Probe {
            owned_by_dpkg: false,
            ..linux()
        };
        assert_eq!(
            classify(&p),
            InstallKind::Unsupported(Unsupported::OtherPackageManager)
        );
    }

    #[test]
    fn a_deb_does_not_count_as_an_rpm_install() {
        let p = Probe {
            bundle: Bundle::Rpm,
            ..linux()
        };
        assert_eq!(
            classify(&p),
            InstallKind::Unsupported(Unsupported::OtherPackageManager)
        );
    }

    #[test]
    fn source_builds_are_not_updated() {
        let p = Probe {
            bundle: Bundle::Other,
            owned_by_dpkg: false,
            ..linux()
        };
        assert_eq!(
            classify(&p),
            InstallKind::Unsupported(Unsupported::OtherPackageManager)
        );
    }

    #[test]
    fn sandboxes_are_not_updated() {
        let p = Probe {
            sandboxed: true,
            ..linux()
        };
        assert_eq!(
            classify(&p),
            InstallKind::Unsupported(Unsupported::Sandboxed)
        );
    }

    #[test]
    fn packages_need_a_way_to_ask_for_the_password() {
        let p = Probe {
            has_pkexec: false,
            ..linux()
        };
        assert_eq!(
            classify(&p),
            InstallKind::Unsupported(Unsupported::NoPasswordPrompt)
        );
    }

    #[test]
    fn release_file_must_match_the_install() {
        let deb = "/r/download/v1/IronDrive_1.0.0_amd64.deb";
        let rpm = "/r/download/v1/IronDrive-1.0.0-1.x86_64.rpm";
        let app = "/r/download/v1/IronDrive_1.0.0_amd64.AppImage";
        let exe = "/r/download/v1/IronDrive_1.0.0_x64-setup.exe";
        assert!(artifact_fits(InstallKind::Deb, deb));
        assert!(!artifact_fits(InstallKind::Deb, app));
        assert!(artifact_fits(InstallKind::Rpm, rpm));
        assert!(!artifact_fits(InstallKind::Rpm, deb));
        assert!(artifact_fits(InstallKind::InPlace, app));
        assert!(artifact_fits(InstallKind::InPlace, exe));
        assert!(!artifact_fits(InstallKind::InPlace, deb));
        assert!(!artifact_fits(
            InstallKind::Unsupported(Unsupported::Sandboxed),
            app
        ));
    }

    #[test]
    fn replaced_executables_lose_the_deleted_suffix() {
        assert_eq!(
            strip_deleted("/usr/bin/irondrive-desktop (deleted)"),
            "/usr/bin/irondrive-desktop"
        );
        assert_eq!(
            strip_deleted("/usr/bin/irondrive-desktop"),
            "/usr/bin/irondrive-desktop"
        );
    }
}
