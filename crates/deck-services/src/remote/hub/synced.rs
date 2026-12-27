//! Der Abgleich (`super::super::sync`) über diese Verbindung.

use deck_core::remote::host::Host;
use deck_core::remote::sync::ask::{Refreshed, Repos};
use deck_core::remote::sync::{ANSWER, Done, Look, PUT, Plugins, Put, Seen};
use deck_core::remote::view::{SyncNoteKind, SyncView};

use super::*;
use crate::remote::bundle::{TarFile, tar};
use crate::remote::ssh::Output;
use crate::remote::sync::Far;

fn answered<T: serde::de::DeserializeOwned>(o: &Output) -> Result<T, String> {
    super::call::answered(o, ANSWER, "REMOTE_SYNC_FAILED")
}

fn json<T: serde::Serialize>(v: &T) -> Result<Vec<u8>, String> {
    serde_json::to_vec(v).map_err(|e| e.to_string())
}

impl Far for Hub {
    fn look(&self, ask: &Look) -> Result<Seen, String> {
        answered(&self.own_call("sync-look", &json(ask)?, Duration::from_secs(60))?)
    }

    fn put(&self, put: &Put, bytes: Vec<Vec<u8>>) -> Result<Done, String> {
        let head = TarFile { path: PUT.into(), bytes: json(put)?, executable: false };
        let files = bytes.into_iter().enumerate().map(|(i, bytes)| TarFile { path: i.to_string(), bytes, executable: false });
        let all: Vec<TarFile> = std::iter::once(head).chain(files).collect();
        answered(&self.own_call("sync-put", &tar(&all), Duration::from_secs(300))?)
    }
}

impl Hub {
    /// Den Abgleich ein-, um- oder (`None`) ausschalten.
    pub fn set_sync(&self, layout: Option<Layout>) {
        if self.shared.sync.configure(layout) {
            self.lock().send(ToServer::Sync { on: self.shared.sync.is_on() });
            self.shared.sync.tell(Event::Now(false));
        }
    }

    pub fn sync_view(&self) -> SyncView {
        self.shared.sync.view()
    }

    /// Der Code, wenn der Abgleich klemmt.
    pub fn sync_problem(&self) -> Option<String> {
        self.sync_view().notes.into_iter().find(|n| n.kind == SyncNoteKind::Failed).map(|n| n.what)
    }

    /// Sofort abgleichen, auch wenn dabei viele Erinnerungen verschwinden.
    pub fn sync_now(&self) {
        self.shared.sync.tell(Event::Now(true));
    }

    pub(crate) fn report(&self, text: String) {
        (self.shared.note)(text);
    }

    pub(crate) fn with_ssh<T>(&self, f: impl FnOnce(&dyn Ssh) -> T) -> T {
        f(&*self.shared.ssh)
    }

    /// Was der Abgleich sich zu diesem Server merkt.
    pub(crate) fn sync_dir(&self, host: &Host) -> PathBuf {
        self.shared.paths.app_dir.join("remote-sync").join(host.key())
    }

    pub(crate) fn bring(&self, files: &[TarFile]) -> Result<(), String> {
        let deck = self.lock().deck_id.clone();
        match self.own_call(&format!("bring {deck}"), &tar(files), Duration::from_secs(1800))? {
            o if o.code == 0 => Ok(()),
            o => Err(format!("Exit {}", o.code)),
        }
    }

    pub(crate) fn repos(&self, all: &Repos) -> Result<Refreshed, String> {
        answered(&self.own_call("repos", &json(all)?, Duration::from_secs(3600))?)
    }

    /// Nur einmal je Stand fragen: `claude` dort zu starten dauert Sekunden.
    pub(crate) fn plugins_changed(&self, p: &Plugins) -> bool {
        self.lock().plugins.replace(p.clone()).as_ref() != Some(p)
    }

    pub(crate) fn plugins(&self, p: &Plugins) -> Result<Vec<String>, String> {
        answered(&self.own_call("sync-plugins", &json(p)?, Duration::from_secs(600))?)
    }
}
