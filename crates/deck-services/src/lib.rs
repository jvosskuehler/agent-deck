//! Die Hintergrunddienste des Agent Deck: alles, was neben der Oberfläche läuft und nach
//! außen wirkt (Netz, Prozesse, Dateien fremder Programme, Fenster).
//!
//! Portiert aus `deck/claude/usage*.py`, `deck/claude/summarize.py` (der Prozess-Teil)
//! und `deck/ops/*.py` der Python-Fassung. Die reine Rechnung
//! steht weiter in `deck-core` (Usage-Auswertung, Zusammenfassungs-Cache,
//! Hook-Einträge), das Win32-Handwerk in `deck-win`; hier ist die Verdrahtung.
//!
//! **Alles mit Wirkung nach außen steckt hinter einem Trait**, die App reicht die echte
//! Fassung herein, Tests eine Attrappe. Zusätzlich verweigern die echten Fassungen in
//! diesem Crate jeden Eingriff, solange [`guard::effects_forbidden`] gilt (in den
//! Unit-Tests immer, sonst nach `deck_win::forbid_effects`). Am 2026-11-06 hat die
//! Python-Suite zweimal das VS Code beendet, in dem sie lief.
//!
//! | Modul | Python | Die App implementiert |
//! |---|---|---|
//! | [`usage`] | `claude/usage.py`, `usage_token.py`, `claude-usage-shared/usage_poller.py` | nichts |
//! | [`summary`] | `claude/summarize.py` (`generate`, `_run_claude`), `ui/uithread.py` | nichts |
//! | [`install`], [`statusline_backup`] | `claude/hook_setup.py` (`main`) | nichts |
//! | [`shortcut`], [`wt_fragment`] | (neu) Startmenü-Verknüpfung, Windows-Terminal-Profil für deck-setup | nichts |
//! | [`look`], [`autostart`], [`apps_entry`], [`installed`], [`teardown`] | (neu) Papier-Look, Autostart, Eintrag unter „Apps“, `installed.json`, Deinstallation | nichts |
//! | [`user_system`] | (neu) Registratur des Benutzers und Schriften der Sitzung, hinter einem Trait | nichts |
//! | [`account_dirs`] | (neu) Konfigurationsordner weiterer Claude-Konten: verknüpfen, nachpflegen, entfernen | nichts |
//! | [`background`] | (neu) Hintergrund-Chats von Claude Code finden und beenden | nichts |
//! | [`git_fs`] | (neu) Branch aus `.git/HEAD` lesen | nichts |
//! | [`orphans`] | (neu) Prozesse geschlossener Chats beenden | den Scan-Thread |
//! | [`worktree_cleanup`] | (neu) Ticket-worktrees nach dem Merge abräumen | den Aufräum-Thread |
//! | [`sun_theme`], [`sun_switch`] | (neu) Windows hell/dunkel nach dem Sonnenstand | den Ort, Aufwachen |
//! | [`heartbeat`] | `ops/instance.py` (Herzschlag) | schreibt den Herzschlag |
//! | [`costs`] | (neu) Tokenkosten je Ticket aus den Transcripts aller Konten | Ordner, Projektkürzel, Aufwachen |

#![cfg(windows)]

pub mod account_dirs;
pub mod apps_entry;
pub mod autostart;
pub mod background;
pub mod chats;
pub mod connect;
pub mod costs;
pub mod git_fs;
pub mod guard;
pub mod heartbeat;
pub mod install;
pub mod install_wsl;
pub mod installed;
pub mod logfile;
pub mod look;
pub mod orphans;
pub mod remote;
pub mod report;
pub mod resume_title;
pub mod session_copy;
pub mod shortcut;
pub mod statusline_backup;
pub mod summary;
pub mod summary_run;
pub mod sun_switch;
pub mod sun_theme;
pub mod teardown;
pub mod usage;
pub mod user_system;
pub mod worktree_cleanup;
pub mod updater;
pub mod worker;
pub mod wsl_cli;
pub mod wt_fragment;
pub mod wt_sharp;
pub mod wt_theme;

/// Kleine Datei- und Pfadhelfer; öffentlich, weil Erweiterungen dieselben brauchen.
pub mod fsutil;
