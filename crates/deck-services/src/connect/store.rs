//! Das Refresh Token auf der Platte, mit DPAPI an das Windows-Konto gebunden.

use std::io;
use std::path::PathBuf;

use crate::guard;

pub trait TokenStore: Send + Sync {
    fn load(&self) -> Option<String>;
    fn save(&self, refresh: &str) -> io::Result<()>;
    fn clear(&self);
}

pub struct DpapiStore {
    file: PathBuf,
}

impl DpapiStore {
    pub fn new(file: PathBuf) -> DpapiStore {
        DpapiStore { file }
    }
}

impl TokenStore for DpapiStore {
    fn load(&self) -> Option<String> {
        let blob = std::fs::read(&self.file).ok()?;
        String::from_utf8(deck_win::dpapi::unprotect(&blob).ok()?).ok()
    }

    fn save(&self, refresh: &str) -> io::Result<()> {
        guard::check("Token speichern")?;
        let blob = deck_win::dpapi::protect(refresh.as_bytes()).map_err(|e| io::Error::other(e.to_string()))?;
        let tmp = self.file.with_extension("tmp");
        std::fs::write(&tmp, blob)?;
        std::fs::rename(&tmp, &self.file)
    }

    fn clear(&self) {
        if guard::check("Token löschen").is_ok() {
            let _ = std::fs::remove_file(&self.file);
        }
    }
}
