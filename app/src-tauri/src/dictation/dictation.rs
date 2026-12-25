//! Diktieren mit ORPHEUS: Sprechtaste tippen, sprechen, nochmal tippen. Der Text landet am
//! Cursor des Agenten, der beim Start vorn war; abgeschickt wird von Hand. Mit Umschalt
//! dazu glättet Claude den Text vorher anhand des Chats, Esc verwirft die Aufnahme.
//!
//! Ablauf: die Taste (`deck_core::dictation::trigger`) öffnet das Mikro sofort, erst
//! danach wird nachgesehen, welcher Agent vorn ist, damit kein Wortanfang fehlt. Abschnitte
//! gehen schon während des Sprechens an ORPHEUS (`deck_services::connect`). Vor dem
//! Einfügen liest ein Wegwerfprozess das Eingabefeld (`deck_win::console_screen`).
//!
//! Mitgelesen werden Tasten erst, wenn ORPHEUS verbunden ist, und nach dem Trennen wirkt
//! die Sprechtaste nicht mehr.
//!
//! Ins Log kommen Dauern, Anzahlen und Codes, nie der Text.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use deck_core::i18n::Lang;
use deck_core::dictation::audio::{self, Splitter};
use deck_core::dictation::prompt_field::{self, CursorContext, Screen};
use deck_core::dictation::trigger::{Action, Trigger};
use deck_core::dictation::{paste, seam};
use deck_services::connect::{Config, Connect, ConnectError};
use deck_win::mic::Recording;
use deck_win::focus::terminal_in_front;
use deck_win::{clipboard, console_screen, key_watch};
use tauri::AppHandle;
use tauri_plugin_opener::OpenerExt;

use crate::applog::note;
use crate::dictation_key;
use crate::dictation_text::{polished, transcribe_all};
use crate::dictation_window::{self as pill, Phase};
use crate::state::{lock, shared};

/// Stücke zu 50 ms, also zweimal je Sekunde.
const FOLLOW_EVERY: usize = 10;

static CONNECT: OnceLock<Connect> = OnceLock::new();
static LOGIN_OPEN: AtomicBool = AtomicBool::new(false);
/// Der Nutzer will diktieren: verbunden und nicht wieder getrennt.
static WANTED: AtomicBool = AtomicBool::new(false);
static LISTENING: AtomicBool = AtomicBool::new(false);

/// Ende einer Aufnahme, gesetzt bevor das Mikro zugeht.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    Insert { polish: bool },
    Discard,
}

struct Session {
    recording: Recording,
    end: Arc<Mutex<End>>,
    polish: Arc<AtomicBool>,
}

pub fn start(app: &AppHandle) {
    let file = lock(&shared(app).deck).paths.app_dir.join("orpheus.dat");
    let _ = CONNECT.set(Connect::system(Config::default(), file));
    if connected() {
        want(app, true);
    }
}

/// Nach dem Verbinden bzw. Trennen. Der Tastatur-Hook startet beim ersten Mal und bleibt.
fn want(app: &AppHandle, on: bool) {
    WANTED.store(on, Ordering::Relaxed);
    dictation_key::apply(&lock(&shared(app).deck).store.settings, on);
    if !on || LISTENING.swap(true, Ordering::Relaxed) {
        return;
    }
    let keys = match key_watch::start() {
        Ok(k) => k,
        Err(e) => return note(format!("Diktieren: Sprechtaste nicht aktiv: {e}")),
    };
    let app = app.clone();
    std::thread::Builder::new().name("sprechtaste".into()).spawn(move || listen(&app, &keys)).ok();
}

pub fn wanted() -> bool {
    WANTED.load(Ordering::Relaxed)
}

fn lang(app: &AppHandle) -> Lang {
    lock(&shared(app).deck).lang
}

pub fn connected() -> bool {
    CONNECT.get().is_some_and(Connect::connected)
}

fn listen(app: &AppHandle, keys: &Receiver<key_watch::Key>) {
    let mut trigger = Trigger::default();
    let mut session: Option<Session> = None;
    let mut last: Option<JoinHandle<()>> = None;
    loop {
        let key = keys.recv_timeout(Duration::from_millis(100));
        let (talk, mods) = dictation_key::current();
        trigger.set_key(talk, mods);
        let action = match key {
            Ok(k) if dictation_key::choose(k) => None,
            Ok(k) => trigger.key(k.vk, k.down, k.mods, key_watch::now_ms(), terminal_in_front),
            Err(RecvTimeoutError::Timeout) => trigger.tick(key_watch::now_ms(), key_watch::is_down(talk)),
            Err(RecvTimeoutError::Disconnected) => return,
        };
        // Von selbst zu Ende (kein Agent vorn, Mikrofon weg): sonst liefe der nächste Druck ins Leere.
        if session.is_some() && last.as_ref().is_none_or(JoinHandle::is_finished) {
            session = None;
            trigger.reset();
        }
        match action {
            Some(Action::Start { polish }) => session = begin(app, &mut last, polish),
            Some(Action::Polish) => {
                if let Some(s) = &session {
                    s.polish.store(true, Ordering::Relaxed);
                }
            }
            // Erst hier anmelden: ein Tastenkürzel wie Strg+C soll keinen Browser öffnen.
            Some(Action::Confirm) if session.is_none() => {
                trigger.reset();
                if wanted() && !connected() {
                    sign_in_from_key(app);
                }
            }
            Some(Action::Confirm) => {}
            Some(Action::Finish { polish }) => finish(session.take(), End::Insert { polish }),
            Some(Action::Cancel) => finish(session.take(), End::Discard),
            None => {}
        }
        key_watch::set_recording(session.is_some());
    }
}

fn finish(session: Option<Session>, end: End) {
    if let Some(s) = session {
        *s.end.lock().unwrap_or_else(PoisonError::into_inner) = end;
        s.recording.stop();
    }
}

fn begin(app: &AppHandle, last: &mut Option<JoinHandle<()>>, polish: bool) -> Option<Session> {
    let connect = CONNECT.get()?;
    if !connect.connected() {
        return None;
    }
    let (recording, chunks) = match Recording::start() {
        Ok(r) => r,
        Err(e) => {
            note(format!("Diktieren: Mikrofon nicht verfügbar: {e}"));
            pill::flash(app, lang(app).l("Mikrofon nicht verfügbar", "Microphone not available"));
            return None;
        }
    };
    // Schon während des Sprechens erneuern, das spart nach dem Stopp einen Umlauf.
    std::thread::spawn(|| CONNECT.get().map(Connect::access_token));
    let end = Arc::new(Mutex::new(End::Discard));
    let polish = Arc::new(AtomicBool::new(polish));
    let job = Job { app: app.clone(), connect, end: Arc::clone(&end), polish: Arc::clone(&polish), before: last.take() };
    *last = std::thread::Builder::new().name("diktat".into()).spawn(move || job.run(&chunks)).ok();
    Some(Session { recording, end, polish })
}

struct Job {
    app: AppHandle,
    connect: &'static Connect,
    end: Arc<Mutex<End>>,
    polish: Arc<AtomicBool>,
    /// Das vorige Diktat: dessen Text kommt zuerst.
    before: Option<JoinHandle<()>>,
}

impl Job {
    fn run(mut self, chunks: &Receiver<Vec<i16>>) {
        let Some(slot) = lock(&shared(&self.app).deck).wt.slot_in_front() else {
            return;
        };
        pill::show(&self.app, Phase::Listening, self.polish.load(Ordering::Relaxed));
        let (parts, parts_rx) = channel::<Vec<i16>>();
        let connect = self.connect;
        let language = lang(&self.app).l("de", "en");
        let upload = std::thread::spawn(move || transcribe_all(connect, &parts_rx, language));
        let mut splitter = Splitter::default();
        let mut samples = 0usize;
        for (i, chunk) in chunks.iter().enumerate() {
            samples += chunk.len();
            // Während der Aufnahme wird getippt, verschoben und das Fenster gewechselt.
            if i % FOLLOW_EVERY == FOLLOW_EVERY - 1 {
                pill::follow(&self.app);
            }
            pill::level(&self.app, audio::meter(&chunk), self.polish.load(Ordering::Relaxed));
            if let Some(part) = splitter.push(&chunk) {
                let _ = parts.send(part);
            }
        }
        let stopped = Instant::now();
        let end = *self.end.lock().unwrap_or_else(PoisonError::into_inner);
        let End::Insert { polish } = end else {
            return pill::hide(&self.app);
        };
        let _ = parts.send(splitter.finish());
        drop(parts);
        pill::show(&self.app, Phase::Writing, polish);
        let heard = upload.join().unwrap_or(Err(ConnectError::Local));
        if let Some(b) = self.before.take() {
            let _ = b.join();
        }
        let seconds = samples as f32 / audio::SAMPLE_RATE as f32;
        let text = match heard {
            Ok(t) if t.trim().is_empty() => return pill::flash(&self.app, message(ConnectError::TooShort, lang(&self.app))),
            Ok(t) => t,
            Err(e) => {
                note(format!("Diktieren: {seconds:.1} s Ton nicht erkannt, {} ({e:?})", e.code()));
                return pill::flash(&self.app, message(e, lang(&self.app)));
            }
        };
        let recognized = stopped.elapsed();
        let outcome = self.insert(&slot, &text, polish);
        note(format!(
            "Diktat in {slot}: {seconds:.1} s Ton, {} Zeichen, erkannt {} ms nach dem Stopp, {outcome} nach {} ms",
            text.chars().count(),
            recognized.as_millis(),
            stopped.elapsed().as_millis(),
        ));
    }

    /// Antwort fürs Log: was mit dem Text geschah.
    fn insert(&self, slot: &str, text: &str, polish: bool) -> &'static str {
        let mut field = read_field(&self.app, slot);
        let mut text = text.to_string();
        let mut polished_it = false;
        if polish {
            pill::show(&self.app, Phase::Polishing, true);
            let context = field.clone().flatten().unwrap_or_default();
            let better = polished(&self.app, slot, &text, &context);
            crate::dictation_samples::record(&self.app, &text, better.as_deref());
            if let Some(better) = better {
                text = better;
                polished_it = true;
            }
            // Während des Glättens kann weitergetippt worden sein.
            field = read_field(&self.app, slot);
        }
        // Nicht lesbar: ohne Kontext einfügen. Gelesen, aber kein Eingabefeld da
        // (Rückfrage, Menü): dort könnte der Text etwas auslösen.
        let context = match field {
            Some(None) => return self.to_clipboard(&text, lang(&self.app).l("Kein Eingabefeld, Text ist in der Zwischenablage", "No prompt field, the text is on the clipboard")),
            Some(Some(c)) => c,
            None => CursorContext::default(),
        };
        let joined = seam::join(&text, &context);
        let alive = {
            let shared = shared(&self.app);
            let mut deck = lock(&shared.deck);
            paste::sequences(&joined).iter().all(|s| deck.wt.key(slot, s, 1))
        };
        if !alive {
            return self.to_clipboard(&text, lang(&self.app).l("Agent ist zu, Text ist in der Zwischenablage", "The agent is closed, the text is on the clipboard"));
        }
        match (polish, polished_it) {
            (true, false) => {
                pill::flash(&self.app, lang(&self.app).l("Ohne Glätten eingefügt", "Inserted without tidying up"));
                "ungeglättet eingefügt"
            }
            (_, smooth) => {
                pill::hide(&self.app);
                if smooth { "geglättet eingefügt" } else { "eingefügt" }
            }
        }
    }

    fn to_clipboard(&self, text: &str, why: &str) -> &'static str {
        match clipboard::set_text(text) {
            Ok(()) => {
                pill::flash(&self.app, why);
                "in die Zwischenablage gelegt"
            }
            Err(e) => {
                note(format!("Diktieren: Zwischenablage nicht beschreibbar: {e}"));
                pill::flash(&self.app, lang(&self.app).l("Text konnte nicht eingefügt werden", "The text could not be inserted"));
                "verworfen"
            }
        }
    }
}

/// `None` = nicht lesbar, `Some(None)` = kein Eingabefeld zu sehen.
fn read_field(app: &AppHandle, slot: &str) -> Option<Option<CursorContext>> {
    let (pid, _) = lock(&shared(app).deck).wt.shell_of(slot)?;
    match console_screen::read_via_helper(pid) {
        Ok(t) => Some(prompt_field::read(&Screen { rows: t.rows, cursor_x: t.cursor.0, cursor_y: t.cursor.1 })),
        Err(e) => {
            note(format!("Diktieren: Eingabefeld von {slot} nicht lesbar, füge ohne Kontext ein: {e}"));
            None
        }
    }
}

fn message(e: ConnectError, lang: Lang) -> &'static str {
    match e {
        ConnectError::NotConnected => lang.l("Verbindung zu ORPHEUS beendet, bitte neu verbinden", "Connection to ORPHEUS ended, please connect again"),
        ConnectError::LoginFailed => lang.l("Nicht mit ORPHEUS verbunden", "Not connected to ORPHEUS"),
        ConnectError::Forbidden => lang.l("Dieses Konto darf nicht diktieren", "This account may not dictate"),
        ConnectError::TooShort => lang.l("Nichts gehört", "Nothing heard"),
        ConnectError::Busy => lang.l("ORPHEUS ist gerade ausgelastet", "ORPHEUS is busy right now"),
        ConnectError::Network => lang.l("ORPHEUS nicht erreichbar", "ORPHEUS cannot be reached"),
        ConnectError::Server(_) | ConnectError::Local => lang.l("ORPHEUS konnte den Text nicht erkennen", "ORPHEUS could not recognize the text"),
    }
}

fn sign_in_from_key(app: &AppHandle) {
    if lock(&shared(app).deck).wt.slot_in_front().is_none() || LOGIN_OPEN.load(Ordering::Relaxed) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        pill::show(&app, Phase::Connecting, false);
        match sign_in(&app) {
            Ok(()) => pill::flash(&app, lang(&app).l("Mit ORPHEUS verbunden", "Connected to ORPHEUS")),
            Err(e) => pill::flash(&app, message(e, lang(&app))),
        }
    });
}

fn sign_in(app: &AppHandle) -> Result<(), ConnectError> {
    if LOGIN_OPEN.swap(true, Ordering::Relaxed) {
        return Err(ConnectError::LoginFailed);
    }
    let lang = lang(app);
    let result = CONNECT.get().ok_or(ConnectError::Local).and_then(|c| {
        c.login(lang, |url| {
            let _ = app.opener().open_url(url, None::<&str>);
        })
    });
    LOGIN_OPEN.store(false, Ordering::Relaxed);
    match result {
        Ok(()) => {
            note("ORPHEUS verbunden");
            want(app, true);
        }
        Err(e) => note(format!("ORPHEUS nicht verbunden: {} ({e:?})", e.code())),
    }
    result
}

/// Knopf „Verbinden“ bzw. „Trennen“ im Einstellungsfenster; Antwort: jetzt verbunden?
#[tauri::command]
pub async fn orpheus_link(app: AppHandle, connect: bool) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || {
        if connect {
            sign_in(&app).map_err(|e| message(e, lang(&app)).to_string())?;
        } else {
            want(&app, false);
            let gone = CONNECT.get().map_or(Ok(()), Connect::disconnect);
            note(format!("ORPHEUS getrennt, Widerruf {}", if gone.is_ok() { "bestätigt" } else { "nicht bestätigt" }));
        }
        Ok(connected())
    })
    .await
    .map_err(|e| e.to_string())?
}
