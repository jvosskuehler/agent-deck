//! Die Einstellknöpfe des Decks mit den heutigen Werten der Python-Fassung
//! (`deck/domain/config.py`). Lange Texte (Ticket-Prompts) stehen in `prompts.rs`.
//!
//! Die Werte werden direkt gelesen (`config::POLL_MS`), nicht mit Ersatzwert kopiert:
//! ein Ersatzwert verbirgt einen Tippfehler im Namen und lässt das Deck still mit einer
//! anderen Zahl laufen als hier steht.

/// Branch-Name eines Ticket-worktree = dieses Präfix + kleingeschriebener Ticket-Slug.
pub const TICKET_BRANCH_PREFIX: &str = "ticket/";
/// Projektkürzel, das einer reinen Ticketnummer vorangestellt wird, solange keins bekannt
/// ist: keins. Aus „2701“ wird also kein ausgedachtes „PROJ-2701“. Ein Kürzel kann nur
/// eine Erweiterung vorgeben (`extension.rs` der App, `ticket_prefix`); ohne erkennt das
/// Deck Tickets allgemein an `ABC-123` (`ref_sources.rs`).
pub const JIRA_PROJECT_KEY: &str = "";

/// Permission-Modi in der Shift+Tab-Reihenfolge von Claude Code (Deck-Namen). Claude
/// Code hat keine Slash-Kommandos für die Modi, das Deck zählt also Shift+Tab. Bypass
/// fügt `status_model::mode_cycle` selbst hinter `plan` ein; hier nicht eintragen.
pub const MODE_CYCLE: [&str; 4] = ["manual", "accept", "plan", "auto"];
/// Modus, in dem ein frischer Chat startet.
pub const MODE_START: &str = "manual";

/// Abfrage-Takt der Nutzung in Sekunden (Untergrenze 30); schont das enge Rate-Limit.
pub const USAGE_POLL_SECONDS: u32 = 120;

/// KI-Kurzzusammenfassung im Hover statt der letzten Frage.
pub const HOVER_SUMMARY: bool = true;
/// Modell des Lagebilds. Sonnet: es muss aus einem langen Verlauf Stand und offene
/// Frage richtig herauslesen, ein Satz von Haiku traf das zu selten.
pub const HOVER_SUMMARY_MODEL: &str = "sonnet";
/// Zusammenfassungen offener Agenten vorab erzeugen, damit der Hover sofort steht.
pub const HOVER_SUMMARY_PREFETCH: bool = true;

/// Ticket- und PR-Nummer per Regex aus dem Transcript lesen (kein Modell, keine Kosten).
pub const TICKET_AUTODETECT: bool = true;
/// Das Erkannte auch auf der Karte zeigen (gedimmt), solange kein zugewiesenes Ticket
/// mit worktree die Zeile belegt.
pub const TICKET_AUTODETECT_ON_CARD: bool = true;

/// Sprung-Taste zum am längsten Wartenden (`attention.rs`). Strg+< liegt links
/// einhändig und nimmt keinem Programm ein Kürzel weg. Leer schaltet sie ab.
pub const JUMP_HOTKEY: &str = "ctrl+<";

/// Alle nach vorn (`front.rs`): Strg+Shift+< liegt auf denselben Tasten wie die
/// Sprung-Taste (ohne Shift einer, mit Shift alle). Nicht Strg+Alt+<: das ist auf der deutschen Tastatur AltGr+< und tippt den
/// senkrechten Strich. Überschreibbar per `front_hotkeys` (Text oder Liste), leer = aus.
pub const FRONT_HOTKEYS: [&str; 1] = ["ctrl+shift+<"];

/// Fenster-Buchstaben, bewusst mit Reserve: ist keiner mehr frei, erscheint ein neues
/// Fenster still nicht im Deck.
pub const WINDOWS: [&str; 15] = ["A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O"];

/// Takt, in dem Status und Verbindungen neu gelesen werden (ms).
pub const POLL_MS: u64 = 400;
/// So lange (s) ohne Meldung gilt „denkt“ als eingeschlafen (idle).
pub const STALE_S: f64 = 900.0;

/// Neuer Agent (`actions.rs`, `create_agent_here`): N wie neu, wie das ＋ im Deck.
/// AltGr+N tippt auf der deutschen Tastatur nichts. Überschreibbar per `new_agent_hotkey`,
/// leer = aus.
pub const NEW_AGENT_HOTKEY: &str = "ctrl+alt+n";

/// Vollbild (`actions.rs`, `toggle_fullscreen`): F wie Fullscreen. Der Agent vorn füllt
/// seinen Monitor, nochmal = zurück an seinen Platz. AltGr+F tippt auf der deutschen
/// Tastatur nichts. Überschreibbar per `fullscreen_hotkey`, leer = aus.
pub const FULLSCREEN_HOTKEY: &str = "ctrl+alt+f";

/// Kostenfenster (`cost_window.rs` in der App): klappt die Tokenkosten je Ticket mitten
/// auf dem Monitor unter dem Zeiger auf, auch ohne freie Kachel; nochmal = wieder weg.
/// AltGr+D tippt auf der deutschen Tastatur nichts. Überschreibbar per `costs_hotkey`,
/// leer = aus.
pub const COSTS_HOTKEY: &str = "ctrl+alt+d";

/// Zuletzt geschlossenen Chat wieder öffnen (`closed_chats.rs`), wie im Browser. Gilt nur,
/// solange ein Agentenfenster oder das Deck vorn ist; überall sonst bleibt die Taste beim
/// Programm vorn. Überschreibbar per `reopen_closed_hotkey`, leer = aus.
pub const REOPEN_CLOSED_HOTKEY: &str = "ctrl+shift+t";

/// Standby-Ablage (`standby.rs`): den Agenten vorn nach links (Langläufer) bzw. rechts
/// (Brachliegend) weglegen, und den zuletzt Weggelegten zurückholen. Überschreibbar per
/// `standby_left_hotkey`, `standby_right_hotkey`, `standby_back_hotkey`, leer = aus.
pub const STANDBY_LEFT_HOTKEY: &str = "ctrl+alt+left";
pub const STANDBY_RIGHT_HOTKEY: &str = "ctrl+alt+right";
pub const STANDBY_BACK_HOTKEY: &str = "ctrl+alt+up";

