//! The app's settings, in `settings.json` in the app's config folder.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};

const FILE: &str = "settings.json";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Take updates from the pre-release channel.
    pub prereleases: bool,
}

pub struct Store {
    path: PathBuf,
    current: Mutex<Settings>,
}

impl Store {
    /// A missing file means the defaults. So does one that can't be read,
    /// which is logged and left alone until a setting changes.
    pub fn load(dir: &Path) -> Self {
        let path = dir.join(FILE);
        let current = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|e| {
                log::warn!("settings: {} is not valid: {e}", path.display());
                Settings::default()
            }),
            Err(e) => {
                if e.kind() != io::ErrorKind::NotFound {
                    log::warn!("settings: can't read {}: {e}", path.display());
                }
                Settings::default()
            }
        };
        Self {
            path,
            current: Mutex::new(current),
        }
    }

    pub fn get(&self) -> Settings {
        self.current
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Saves first, so what the app uses and what is on disk don't differ.
    pub fn update(&self, change: impl FnOnce(&mut Settings)) -> io::Result<()> {
        let mut current = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        let mut next = current.clone();
        change(&mut next);
        write(&self.path, &next)?;
        *current = next;
        Ok(())
    }
}

/// Writes a new file and renames it over the old one.
fn write(path: &Path, settings: &Settings) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    let mut file = fs::File::create(&tmp)?;
    file.write_all(&serde_json::to_vec_pretty(settings)?)?;
    file.sync_all()?;
    fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh folder under the system's temporary one.
    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("irondrive-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_change_is_still_there_after_loading_again() {
        let dir = dir("settings-save");
        let store = Store::load(&dir);
        assert_eq!(store.get(), Settings::default());
        store.update(|s| s.prereleases = true).unwrap();
        assert!(Store::load(&dir).get().prereleases);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_broken_file_gives_the_defaults() {
        let dir = dir("settings-broken");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(FILE), "{not json").unwrap();
        assert_eq!(Store::load(&dir).get(), Settings::default());
        fs::remove_dir_all(dir).unwrap();
    }
}
