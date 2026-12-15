use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Default, Clone)]
pub struct Storage {
    #[serde(skip)]
    path: PathBuf,
    pub shortcuts: BTreeMap<String, String>,
}

impl Storage {
    const LOCAL_FILE: &'static str = ".shortcuts.toml";

    pub fn load() -> Self {
        // 1) Lokale Datei im aktuellen Verzeichnis hat Vorrang.
        let local = PathBuf::from(Self::LOCAL_FILE);
        if local.exists() {
            return Self::from_file(local);
        }
        // 2) Sonst globale Datei im User-Home-Verzeichnis.
        if let Some(home) = std::env::var_os("HOME") {
            let global = PathBuf::from(home).join(Self::LOCAL_FILE);
            if global.exists() {
                return Self::from_file(global);
            }
        }
        // 3) Nichts vorhanden: neue lokale Datei anlegen.
        let mut storage = Self::default();
        storage.path = local;
        storage
    }

    fn from_file(path: PathBuf) -> Self {
        let content = fs::read_to_string(&path).unwrap_or_default();
        let mut storage: Self = toml::from_str(&content).unwrap_or_default();
        storage.path = path;
        storage
    }

    pub fn save(&self) -> Result<(), std::io::Error> {
        let content = toml::to_string_pretty(self).unwrap();
        if let Some(parent) = self.path.parent() {
            if !parent.as_os_str().is_empty() && !parent.exists() {
                let _ = fs::create_dir_all(parent);
            }
        }
        fs::write(&self.path, content)
    }
}
