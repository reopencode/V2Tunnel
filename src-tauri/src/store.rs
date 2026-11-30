//! Profiles and settings persisted as JSON under `~/.config/v2tunnel/`.

use std::path::PathBuf;

use serde::de::DeserializeOwned;
use serde::Serialize;
use v2t_core::{Profile, Settings};

pub struct Store {
    dir: PathBuf,
    pub profiles: Vec<Profile>,
    pub settings: Settings,
}

fn load<T: DeserializeOwned + Default>(path: &PathBuf) -> T {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn save<T: Serialize>(path: &PathBuf, value: &T) -> Result<(), String> {
    use std::os::unix::fs::OpenOptionsExt;
    let tmp = path.with_extension("json.tmp");
    let data = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    // Profiles contain credentials, so keep them private to the user.
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)
        .map_err(|e| e.to_string())?;
    std::io::Write::write_all(&mut f, &data).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

impl Store {
    pub fn open() -> Self {
        let dir = dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("v2tunnel");
        let _ = std::fs::create_dir_all(&dir);
        Self {
            profiles: load(&dir.join("profiles.json")),
            settings: load(&dir.join("settings.json")),
            dir,
        }
    }

    pub fn save_profiles(&self) -> Result<(), String> {
        save(&self.dir.join("profiles.json"), &self.profiles)
    }

    pub fn save_settings(&self) -> Result<(), String> {
        save(&self.dir.join("settings.json"), &self.settings)
    }

    pub fn profile(&self, id: &str) -> Option<&Profile> {
        self.profiles.iter().find(|p| p.id == id)
    }
}

/// XDG autostart entry used for "Start on boot".
pub fn set_autostart(enabled: bool) -> Result<(), String> {
    let Some(dir) = dirs::config_dir().map(|d| d.join("autostart")) else {
        return Ok(());
    };
    let file = dir.join("v2tunnel.desktop");
    if !enabled {
        let _ = std::fs::remove_file(file);
        return Ok(());
    }
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let entry = format!(
        "[Desktop Entry]\nType=Application\nName=V2Tunnel\nExec=\"{}\" --minimized\nX-GNOME-Autostart-enabled=true\n",
        exe.display()
    );
    std::fs::write(file, entry).map_err(|e| e.to_string())
}
