//! Tiny key=value settings file in %APPDATA%\ViperCompanion\settings.ini.

use std::collections::BTreeMap;
use std::path::PathBuf;

pub struct Config {
    map: BTreeMap<String, String>,
}

fn path() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA")?;
    Some(PathBuf::from(base).join("ViperCompanion").join("settings.ini"))
}

impl Config {
    pub fn load() -> Config {
        let mut map = BTreeMap::new();
        if let Some(text) = path().and_then(|p| std::fs::read_to_string(p).ok()) {
            for line in text.lines() {
                if let Some((k, v)) = line.split_once('=') {
                    map.insert(k.trim().to_string(), v.trim().to_string());
                }
            }
        }
        Config { map }
    }

    pub fn save(&self) {
        let Some(p) = path() else { return };
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let text: String = self.map.iter().map(|(k, v)| format!("{k}={v}\n")).collect();
        let _ = std::fs::write(p, text);
    }

    pub fn get<T: std::str::FromStr>(&self, key: &str, default: T) -> T {
        self.map.get(key).and_then(|v| v.parse().ok()).unwrap_or(default)
    }

    pub fn set<T: ToString>(&mut self, key: &str, value: T) {
        self.map.insert(key.to_string(), value.to_string());
    }
}
