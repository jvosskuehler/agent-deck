# Dateiverträge Hooks ↔ Deck

Hooks (`deck-report`, `deck-statusline`) und App sind getrennte Prozesse und reden nur
über Dateien. Die Kurzfassung der Regeln steht in `CLAUDE.md` („Verträge“); hier die
Einzelheiten. Wer ein Feld ändert, ändert beide Seiten und diese Datei.

## Zustandsdateien

`%LOCALAPPDATA%\claude-agent-deck\state\<slot>.json`: Hooks schreiben, App liest.
Feldnamen snake_case, `ts` Unix-Sekunden als Float. Immer atomar schreiben (`.tmp` +
ersetzen, kompaktes UTF-8-JSON über serde), nie mit Sperre lesen. Gelesen wird tolerant:
ein Feld mit falschem Typ gilt als fehlend (`deck_core::field`), kein Hook scheitert
daran. Ebenso `<slot>.live.json`, `.ticket`, `.worktree`, `.wtpid`, `.restart`, `.exit`
(`{code, seconds}`: wie claude in diesem Fenster zuletzt endete, von `wt_agent.ps1`).

`transcript` ist der Pfad des Transcripts aus dem Hook-Eingang, als
Windows-Pfad. Das Deck braucht ihn für eine Rückfrage, die ohne Hook endet: lehnt man
den Berechtigungsdialog ab oder bricht ab, ruft Claude Code keinen Hook auf, die Datei
bleibt auf `waiting`. Das Deck liest dann das Ende des Transcripts
(`deck_core::query_end`) und zeigt den Agenten als `idle`, sobald dort nach dem `ts` der
Rückfrage eine Ablehnung, ein Abbruch oder ein Compact steht. Hat ein anderer
`PermissionRequest`-Hook die Frage mit Ja beantwortet (`hook_permission_decision`), gilt der
Agent als `running`: das Werkzeug läuft schon. Nur in der Anzeige: die
Datei bleibt, wie der Hook sie schrieb, bis zur nächsten Meldung.
`waiting` melden zwei Hooks: `PermissionRequest` sofort, wenn Claude Code fragen will,
`Notification` (`permission_prompt`) rund 6 s später; Rückfragen ohne Berechtigung
(MCP-Eingaben) kommen nur über `Notification`.

`subagents`: so viele Subagents liefen am Ende der letzten Antwort weiter (aus den
`background_tasks` des Stop-Hooks, Shells zählen nicht). Fehlt bei 0, bleibt bis zur nächsten
Antwort stehen und gilt höchstens eine Stunde (`deck_core::quiet_tile`).

`stop_error`: die Antwort scheiterte an der API (Limit erreicht, Anmeldung, Serverfehler).
Claude Code ruft dann nicht `Stop` auf, sondern `StopFailure`; `deck-report` schreibt
`done` und die Fehlerart aus dem Hook-Eingang (`rate_limit`, `server_error` …, sonst
`unknown`). Das Feld gilt nur für diese Meldung, die nächste trägt es nicht fort. Die
Kachel ist dann ungelesen wie nach jeder Antwort und nennt den Grund („Limit erreicht“
bzw. „API-Fehler“). Agenten, die den Hook noch nicht kennen (vor dem Update gestartet,
ältere Fassung von Claude Code), blieben auf `thinking`: für sie liest das Deck das Ende
des Transcripts (`deck_core::api_stop`, erst 24 KB, nur ohne klares Ergebnis 256 KB) und zeigt `done` mit
`stop_error`, wenn der letzte Eintrag des Gesprächs im Hauptverlauf eine Fehlermeldung
der API ist (`"type":"assistant"`, `"isApiErrorMessage":true`, `error`) und ihr
`timestamp` nicht vor dem `ts` der letzten Meldung liegt. Auch das nur in der Anzeige; ein
Blick auf den Agenten schreibt wie sonst `idle` in die Datei.

Zustandsdateien, die seit 7 Tagen niemand geschrieben hat und zu denen keine `.wtpid`
gehört, überliest das Deck (`deck_core::slot_state`).

Laufzeitdateien der App (Bindungen, Reihenfolge, Einstellungen, Tickets, WT-Hosts,
`orphans.json`, `ui-alive.json`, `heartbeat.json` …) liegen in
`%LOCALAPPDATA%\claude-agent-deck\`, nicht neben dem Code. `heartbeat.json` liest nur
noch der nächste Start (`instance_guard`, Format in `deck_services::heartbeat`).
`costs-cache.json`: das Gedächtnis des Kostendienstes (gebuchte Antworten der letzten 31
Tage als Zahlen und Ticket-Ids, je Transcript die gelesene Länge), damit ein Start nicht
alle Transcripts neu liest. Gilt nur für dieselben Preise und dasselbe Ticket-Kürzel,
sonst liest er neu; löschen schadet nicht.
`remote\<Server>\costs\`: Verbrauch vom Server, je Transcript eine Datei mit gekürzten Zeilen
(31 Tage), dazu `seen.json` (Transcript → ausgewertete Bytes, wann gemeldet). Löschen schadet
nicht, der Server schickt dann alles neu.
`statusline.before.wsl.json`: wie `statusline.before.json` (unten), für die
Claude-Einstellungen in der WSL-Distro (`deck-setup install --wsl`); `deck-statusline`
führt sie in der Distro aus (`wsl.exe -d <Distro> -e sh -c`), wenn der Agent dort läuft.
Dort auch `statusline.before.json` (`{"statusLine": <alter Wert>}`): die fremde statusLine, die `deck-setup install` ersetzt hat. Solange sie liegt, führt
`deck-statusline` ihr `command` bei jedem Lauf mit demselben stdin aus (Git Bash wie
Claude Code, sonst `cmd`; höchstens 1 s; Exit ≠ 0, leere Ausgabe oder Zeitüberschreitung
= nichts) und hängt die Ausgabe ohne abschließenden Zeilenumbruch mit `  ·  ` an die
letzte eigene Zeile (`deck_hooks::chain`). Ein Kommando, das dem Deck selbst gehört, wird
nie aufgerufen. `deck-setup uninstall` legt sie zurück und löscht die Datei.

`wt_reserve.json` (`deck_core::reserve`): der versteckt wartende Reserve-Agent
(`slot`, `recipe` = Block, Ordner, claude-Argumente, Farbschema, bei Agenten in WSL
`wsl` = Distro; `since`, `ready`). Nur die App schreibt sie; sie überlebt einen Neustart
des Decks, damit die Reserve danach nicht als Agent ohne Fenster erscheint. Ihre `.wtpid`
liegt wie bei jedem Agenten im State-Ordner (die Herkunftsmarke gilt also auch für ihre
Kinder), aber die App zählt den Slot nicht als lebend, bis sie ihn übernimmt. Kaputt oder
fehlend = keine Reserve. Eine Reserve gibt es nur, wenn eine Erweiterung sie will; ohne
räumt die App eine gemerkte ab.

`installed.json` (`deck_services::installed`): was die Einrichtung hinzugefügt hat,
damit `deck-setup uninstall` genau das wieder herausnimmt. Nur `deck-setup` schreibt
sie (atomar, hübsch formatiert); fehlt sie oder ist sie kaputt, gilt sie als leer; ist
nichts mehr verzeichnet, verschwindet sie.

| Feld | Inhalt | Deinstallation |
|---|---|---|
| `claude_defaults` | `[{key, value}]`, z. B. `permissions.defaultMode` = `bypassPermissions`, `effortLevel` = `high`: nur Vorgaben, die vorher fehlten | nur, wenn der Wert noch gleich ist; ein dadurch leerer `permissions`-Block geht mit |
| `statusline_backup` | Pfad von `statusline.before.json`, wenn eine fremde Infozeile gesichert wurde | zurückgelegt (siehe oben) |
| `fonts` | `[{file, name, path}]`: Schriften, die das Deck pro Benutzer installiert hat | nur, wenn `HKCU\…\Fonts\<name>` noch auf `path` zeigt; eine geladene Datei löscht `RunOnce` beim nächsten Anmelden |
| `files` | `[{path, hash}]`: angelegte Dateien (Theme, Einstellungen der Deck-Agenten, Shader), `hash` = `fnv1a64:<hex>` des Inhalts | nur, wenn der Inhalt noch zum `hash` passt |
| `shortcut`, `wt_fragment` | Pfade | immer (gehören am Namen dem Deck) |
| `autostart` | geschriebener Wert unter `HKCU\…\Run\AgentDeck` | immer |
| `apps_entry` | `true`, wenn der Eintrag unter „Apps“ angelegt ist | immer |
| `wsl` | `{distro, settings, claude_defaults, statusline_backup, linux_bin}` (`linux_bin`: Ordner der Linux-Fassungen der Hooks in der Distro, bei der Deinstallation per `wsl.exe` gelöscht): Hooks und Infozeile in Claudes Einstellungen der WSL-Distro (`settings` als `\\wsl.localhost\…`) | wie `claude_defaults`/`statusline_backup`, in der Distro; ist sie nicht erreichbar, bleibt der Eintrag |

## `deck_settings.json`: Einstellungen und ihre Version

Liegt im App-Ordner, geschrieben von der App (Einstellungsfenster) und vom Installer.
Schlüssel, Vorgaben und Migration stehen in `deck_core::deck_settings`; gelesen wird
tolerant, ein Schalter mit falschem Typ gilt als fehlend.

**Version.** `settings_version` (heute `1`). Beim Laden (`BindStore::load`):

- Datei fehlt, ist leer oder `{}`: **neue Installation**. Es wird nur
  `settings_version: 1` geschrieben; jeder fehlende Schlüssel hat seine Vorgabe (unten).
- Datei mit Inhalt, aber ohne `settings_version` (auch unlesbar): **bestehende
  Installation** von vor dem 17.11.2026. Jeder fehlende Schalter wird ausdrücklich mit dem
  bisherigen Wert eingetragen, dazu `model`, `appearance` und `repos_root` wie bisher;
  vorhandene Werte bleiben. Dann `settings_version: 1`, sofort zurückgeschrieben.
- Mit `settings_version`: nichts wird ergänzt. So bleiben auch die Antworten des
  Installers, wie sie sind.

| Schlüssel | Art | neue Installation | Migration (alte Datei ohne Wert) | Wirkung |
|---|---|---|---|---|
| `repos_root` | Pfad | fehlt | `terminal_home`, sonst `~/Repos`, wenn es ihn gibt | Heimat-Block, Ticket-Prompt; ohne brauchbaren Ordner (fehlt, kein Unterordner mit `.git`) kein Heimat-Block, das Einstellungsfenster geht beim Start auf |
| `terminal_home` | Pfad | – | wird nach `repos_root` kopiert | alter Name, nur noch Rückfall; „Ändern…“ nimmt ihn heraus |
| `model` | Text | fehlt | `opus[1m]` | `--model` neuer Agenten; fehlt = Claude Codes eigene Wahl |
| `appearance` | Text | fehlt = `system` | `sun` | Hell/Dunkel (`deck_core::appearance`): `system` Deck und Agenten folgen Windows; `light`/`dark` nur Deck und Agenten fest (Webviews per `AppHandle::set_theme`, Fensterränder per `deck_win::theme::force`, neue Agenten mit `--colorScheme papier-ebenen` bzw. `papier-ebenen-nacht`; offene Agentenfenster wechseln erst beim nächsten Start); `sun` das Deck schaltet Windows selbst bei Sonnenauf- und -untergang (`deck_services::sun_switch`). Unbekannt = `system` |
| `agent_env` | Text | Installer: `wsl` | fehlt = `windows` | Wo neue Agenten laufen (`deck_core::wsl::AgentEnv`): `windows` (PowerShell, `wt_agent.ps1`) oder `wsl` (`deck-wsl.exe`, `wt_agent.sh`). `repos_root` ist dann ein Linux-Pfad. Ein Wechsel gilt ab dem nächsten Start des Decks |
| `wsl_distro` | Text | Installer | – | Distro der Agenten; ohne sie gilt `windows` |
| `wsl_home`, `wsl_mount_root` | Text | Installer | – | `$HOME` und Einhängepunkt der Laufwerke (`/mnt/`) in der Distro; fehlen sie, fragt das Deck beim Start die Distro (`agent_env.rs`) und trägt sie ein |
| `accounts` | Liste | fehlt | – | Weitere Claude-Konten, je `{id, label, dir}` (unten, „Konten“). Das Hauptkonto steht nicht darin; ein Eintrag mit der Id `main` trägt nur dessen Namen |
| `default_account` | Text | fehlt = `main` | – | Konto neuer Agenten und Ziel aller nicht festgelegten. Unbekannte Id = `main`. Ist es kurz vor voll (98 %), setzt das Deck selbst eines mit Luft (`deck_core::account_choice`) |
| `remote_servers` | Liste | fehlt | – | Server für den Remote-Modus, je `{host, home, repos_root, remote_control}`; heute gilt der erste. Eingetragen erst, wenn die Prüfung alles fand |
| `remote_mode` | Schalter | fehlt = aus | – | neue Agenten starten auf dem Server |
| `remote_deck_id` | Text | fehlt | – | Kennung dieses Rechners in den Sitzungsnamen; entsteht beim ersten Server |
| `remote_sync_folders` | Liste | fehlt | – | weitere Ordner ohne git unter dem Repos-Ordner, die der Laptop hinschickt (`["werkzeug"]`) |
| `server_accounts` | Schalter | fehlt | – | einmal gesetzt: die Festlegungen auf das Hauptkonto aus der Zeit, als es auf dem Server nur ein Konto gab, sind gelöst |
| `pinned_folders` | Liste von Pfaden | fehlt | – | Angeheftete Ordner im Menü der ＋-Karte (`deck_core::start_folders`), als Windows-Pfade wie in `wt_hosts.json` (in WSL `\\wsl.localhost\…`); die letzte Nadel nimmt den Schlüssel mit |

Dazu wie bisher ohne Version: `dock_edge`, `dock_along`, `panel_pos`, `panel_zoom`, die
Tastenkürzel (`jump_hotkey` …), `middle_scroll` (`false` = kein Scrollen mit der mittleren
Maustaste), `auto_compact` (`false` = kein automatisches
`/compact`), `auto_update` (`false` = kein Selbst-Update), `dictation_key` (Diktiertaste, fehlt =
`right_ctrl`; Kennungen in `deck_core::dictation::talk_key`). Frühere Schlüssel (`glow`, `border`, `group_shadow`, `frame_season`) liest
diese Fassung nicht mehr; sie bleiben unberührt in der Datei.

Ebenfalls ohne Version und ohne Migration, die Tasten der Standby-Ablage (Vorgaben in
`deck_core::config`). Das Deck liest sie nur beim Start:

| Schlüssel | Art | fehlt = | Wirkung |
|---|---|---|---|
| `standby_left_hotkey` | Text | `ctrl+alt+left` | Agent vorn nach links weglegen (Langläufer); leer = aus |
| `standby_right_hotkey` | Text | `ctrl+alt+right` | Agent vorn nach rechts weglegen (Brachliegend); leer = aus |
| `standby_back_hotkey` | Text | `ctrl+alt+up` | Den zuletzt Weggelegten zurückholen, als letzte Kachel seines Blocks; leer = aus |

Schlüssel, die diese Ausgabe nicht kennt (etwa die einer Erweiterung, `extension.rs`),
bleiben in der Datei stehen und werden nie angefasst; so verliert niemand Einstellungen,
der zwischen Ausgaben wechselt. Das gilt auch für die Schalter, die es bis 09.12.2026 gab
(`auto_permission_mode`, `restore_chats`, `standby_shelf`,
`account_limit_action`): sie bleiben stehen und werden nicht mehr gelesen. Der Ort für
den Sonnenstand ist keine Einstellung, er kommt aus der Zeitzone von Windows
(`docs/BETRIEB.md`, „Hell/Dunkel“).

`orpheus.dat` (App-Ordner): die Anmeldung bei ORPHEUS (Refresh Token), per DPAPI an das
Windows-Konto gebunden. Fehlt sie, ist das Deck nicht verbunden; „Trennen“ löscht sie.

`dictation-samples.jsonl` (App-Ordner): nur mit `dictation_samples: true` in
`deck_settings.json`, eine Zeile je geglättetem Diktat mit `at`, `raw` (Text von ORPHEUS) und
`polished` (`null` = nicht geglättet), höchstens 1000 Zeilen. Zum Auswerten des Glättens;
nie ins Log (`dictation_samples.rs`).

`slot_env.json` (App-Ordner, neben `wt_hosts.json`): `{"<slot>": "windows"|"wsl"|"remote"}`, wo der
Agent im Slot läuft. Nur die App schreibt sie, beim Öffnen des Fensters
(`app/src-tauri/src/terminal/wt_env.rs`); der nächste Agent im Slot überschreibt den Eintrag. Fehlt
einer zu einem laufenden Agenten (vor dieser Datei geöffnet), trägt die App ihn nach:
`deck-wsl.exe` hinter seiner PID heißt WSL, alles andere Windows. Sonst gilt `agent_env`.

`standby_stats.jsonl` (App-Ordner): eine Zeile je Rückkehr aus der Ablage mit `ts`, `slot`,
`side`, `lain_s` (Liegezeit in Sekunden) und `cache` (Cache-Stand der Kachel in dem
Moment). Nur zum Auswerten, das Deck liest sie nie.

`screen_places.json` (App-Ordner): `{"sets": [[<Monitorsatz>, {"places": {"<slot>": {"rect": [x, y, b, h],
"shown": "open"|"minimized"|"maximized", "flat": bool}}, "front": bool}], …]}`, wo die Agentenfenster je
Monitorsatz zuletzt lagen (`deck_core::screen_memory`). Der Satz heißt nach Arbeitsflächen und
Skalierung seiner Monitore, höchstens acht, der zuletzt benutzte hinten. Nur die App schreibt
sie; fehlt sie oder ist sie unlesbar, fängt das Merken neu an.

## `standby.json`: die Standby-Ablage

Liegt im App-Ordner neben `wt_hosts.json`. Nur die App schreibt sie (`deck_core::standby::Parked`,
`app/src-tauri/src/standby/standby.rs`), bei jedem Weglegen, Zurückholen und beim ersten Blick auf
eine Karte; die Hooks kennen sie nicht. Fehlt sie oder ist sie unlesbar, liegt nichts in
der Ablage.

| Feld | Inhalt |
|---|---|
| `left` | Slots am linken Rand (Langläufer), nach Nummer sortiert (`A3` vor `B7` vor `A10`) |
| `right` | Slots am rechten Rand (Brachliegende), ebenso sortiert. Steht ein Slot auf beiden Seiten, gilt links |
| `since` | je Slot die Unix-Sekunden des Weglegens; Umlegen auf die andere Seite ändert sie nicht |
| `seen` | Slots, deren „fertig“ oder „Rückfrage“ schon angesehen wurde (Zeiger auf der Marke): ihre Marke blinkt nicht mehr. Erneutes Weglegen nimmt den Slot heraus |

Wer in `left` oder `right` steht, dessen Fenster ist versteckt, und der Host kachelt ihn
nicht (`WtHost::set_parked`), auch nicht, solange das Fenster für Vorschau oder Ziehen
kurz gezeigt ist. Ein Slot ohne lebenden Agenten fliegt im Betrieb von selbst heraus.

## `restore.json`: Abbild der offenen Chats

Liegt im App-Ordner. Nur die App schreibt sie (`deck_core::restore`, `app/src-tauri/src/chats/restore.rs`),
atomar und nur, wenn sich etwas geändert hat; die Hooks kennen sie nicht. Unlesbar oder
andere `version`: leer, ein einzelner kaputter Chat fällt allein heraus.

| Feld | Inhalt |
|---|---|
| `version` | heute `1` |
| `session` | `{boot, logon}`: Start von Windows und Anmeldung der Sitzung (Unix-Sekunden, `deck_win::session`; `logon` 0 = nicht zu sagen) |
| `frozen_at` | Sitzungsende gemeldet (`WM_QUERYENDSESSION`): ab da wird nichts mehr ausgetragen. Fehlt = läuft |
| `chats` | je Chat: `slot`, `session_id` (leer = ohne Gespräch, geht frisch auf), `cwd` (der Ordner, in dem die Session startete, nicht der zuletzt gemeldete: `deck_core::start_dir`), `block`, `pos` (Platz im Block), `side` (`left`/`right` = in der Ablage), `account` (wie in `slot_account.json`), `effort`, `mode`, `env` (`windows`/`wsl`), `status` (nur `working` = lief oder wartete auf eine Freigabe, `idle` = ruhte; der genaue Status wechselt bei jedem Werkzeugaufruf und schriebe die Datei laufend neu. Ältere Abbilder mit genauem Status werden weiter gelesen), `shell` (`{pid, created}` wie in `.wtpid`), `closed_at` (per Fensterkreuz geschlossen), `restoring` (wird gerade wiederhergestellt), `kept` (starb ohne den Nutzer: bleibt bis zum nächsten Start, `deck_core::restore::after_end`) |

Beim Start entscheidet `deck_core::restore_plan::decide` je Chat:

1. Seine Shell lebt: nichts zu tun (nur das Deck wurde neu gestartet).
2. Wiederhergestellt wird nur nach einem Neustart von Windows: `session` weicht ab (Start
   um mehr als 120 s oder Anmeldung um mehr als 5 s), oder die Shell ging vor dieser
   Anmeldung auf, oder `restoring` (das Deck endete mitten im Wiederherstellen). Der
   Schnellstart von Windows behält die Startzeit, die Anmeldung nicht; darum beides.
   Starb die Shell in dieser Sitzung, bleibt der Chat zu (das regelt `crash_resume`).
3. `closed_at` mit `frozen_at`: zu, wenn er mehr als 15 s vor dem Sitzungsende geschlossen
   wurde (näher dran schloss ihn Windows). Ohne `frozen_at` gilt die Frist (unten).
4. Andere Umgebung (`agent_env`) oder Block nicht mehr da: zu.

Ausgetragen wird ein Chat, sobald er weder offen noch gehalten ist: über die Kachel
geschlossen sofort, einzeln über das Fensterkreuz erst nach 45 s (`closed_at`). Fährt
Windows in dieser Zeit herunter und kam die Meldung nicht an, steht er noch drin und kommt
zurück. Was zugleich mit anderen, während des Einfrierens oder ohne Nutzer starb, steht bis
zum nächsten Start drin (`kept`); der nächste Lauf entscheidet darüber und löscht die Marke.
Die Reserve (`wt_reserve.json`) hat keine Kachel und steht nie im Abbild.

## `closed_chats.json`: zuletzt geschlossene Chats

Liegt im App-Ordner. Nur die App schreibt sie (`deck_core::closed_chats`,
`app/src-tauri/src/chats/closed_reopen.rs`). Ein Chat mit Gespräch, den der Nutzer über die
Kachel oder einzeln per Fensterkreuz schließt, kommt mit seinem Eintrag aus dem Abbild
(`restore.json`, ohne `shell` und `side`, `closed_at` = Zeitpunkt des Schließens) ans Ende
von `chats`; dieselbe Session steht nur einmal drin, höchstens 20 Einträge. Die Taste
`reopen_closed_hotkey` (Vorgabe Strg+Shift+T, nur wenn ein Agentenfenster oder das Deck vorn ist) nimmt den letzten heraus und öffnet ihn mit
`--resume` im alten Block unter altem Namen und Konto; eine schon wieder offene Session
fällt dabei heraus. Unlesbar oder andere `version` (heute `1`): leer.

## `<slot>.progress`: angesagter Fortschritt

`state\<slot>.progress`, JSON. Der Agent selbst schreibt sie über
`deck-report progress …` (`deck_hooks::progress`), die App liest sie für Balken und
Restzeit der Standby-Ablage (`deck_core::standby_progress`: `parse`, `view`). Bewusst
nicht `.json`: `slot_state::read_all` hielte sie sonst für den Zustand eines Slots.
`slot_state::clear_state` löscht sie mit der Zustandsdatei.

| Feld | Inhalt |
|---|---|
| `started` | Unix-Sekunden, als der Plan angesagt wurde |
| `updated` | Unix-Sekunden der letzten Änderung |
| `steps` | höchstens 12 Schritte: `name` (höchstens 60 Zeichen), `weight` (erwarteter Zeitanteil, > 0), `done`, `done_at` (Unix-Sekunden oder `null`) |
| `current` | Index (ab 0) des Schritts, den der Agent als aktuell genannt hat, sonst `null`: dann gilt der erste offene |

| Aufruf | Wirkung |
|---|---|
| `deck-report progress plan "<Name>:<Gewicht>" …` | neuer Plan, alle Schritte offen; ohne Gewicht zählt ein Schritt 1 |
| `deck-report progress done <Nummer oder Name> …` | Schritte abhaken (Nummern ab 1, Name ohne Groß/klein); Unbekanntes wird übergangen |
| `deck-report progress now <Nummer oder Name>` | aktuellen Schritt nennen |
| `deck-report progress clear` | Datei löschen |

Jeder Aufruf endet mit Exit 0 und einer Zeile auf stdout; ohne `AGENT_SLOT` wird nichts
geschrieben, bei unverständlicher Eingabe bleibt die Datei, wie sie ist.

Die Regel dazu bekommt der Agent beim `SessionStart`: liegt die (leere) Datei
`%LOCALAPPDATA%\claude-agent-deck\standby_rule.on` im App-Ordner (die App legt sie an),
gibt `deck-report` für einen Deck-Agenten
`{"hookSpecificOutput": {"hookEventName": "SessionStart", "additionalContext": "…"}}`
aus (`deck_hooks::session_rule`), bei jedem anderen Event weiterhin nichts. Der Ordner
`bin` liegt nicht auf dem PATH der Agenten: die Regel nennt darum den ganzen Pfad des
Programms, das gerade läuft.
## Konten: `slot_account.json`, Konto-Ordner, Usage-Cache

Claude Code hält je Konfigurationsordner (`CLAUDE_CONFIG_DIR`, sonst `~/.claude`) genau
eine Anmeldung. Das Hauptkonto (Id `main`) ist dieser Ordner. Jedes weitere Konto bekommt
einen eigenen unter `%LOCALAPPDATA%\claude-agent-deck\accounts\<id>` (Ids `a2`, `a3` …,
nur Kleinbuchstaben und Ziffern), dessen Einträge auf die des Hauptkontos zeigen
(`deck_services::account_dirs`):

| Eintrag | Im Konto-Ordner |
|---|---|
| Ordner `projects hooks scripts skills plugins themes file-history sessions session-env shell-snapshots paste-cache ide jobs downloads backups agents commands rules todos output-styles` | Junction auf den des Hauptkontos |
| Dateien `settings.json keybindings.json history.jsonl agent-deck-wt.settings.json` | symbolischer Link, ohne Entwicklermodus harter Link, zuletzt Kopie (welche Art, steht im Log) |
| `CLAUDE.md` | eigen, nur die Zeile `@~/.claude/CLAUDE.md`: unter `CLAUDE_CONFIG_DIR` lädt Claude Code `~/.claude/CLAUDE.md` nicht mehr und warnt, solange nichts sie importiert. Ein Symlink aus älteren Fassungen wird ersetzt, eine Kopie bleibt |
| `.credentials.json` | eigen: die Anmeldung dieses Kontos |
| `.claude.json` | eigen: einmal aus der des Hauptkontos kopiert, ohne `oauthAccount` |
| `.agent-deck-account` | Marke: diesen Ordner hat das Deck angelegt; ohne sie löscht es nichts |
| alles andere (`policy-limits.json`, `statsig`, `cache`, `telemetry` …) | eigen, von Claude Code je Konto angelegt |

Verknüpft wird nach dieser festen Liste, nie „alles außer“, und nur, was es im Hauptkonto
gibt. Nachgepflegt wird beim Start des Decks und vor jedem Start eines Agenten unter dem
Konto (was später entstanden ist, kommt so nach; Vorhandenes bleibt, wie es ist).
**Entfernt wird nie durch eine Verknüpfung hindurch:** jede Junction und jeder Link wird
selbst weggenommen, gelöscht wird nur, was dem Konto gehört.

`slot_account.json` (App-Ordner, nur die App schreibt): `{"<slot>": {"account": "<id>",
"pinned": true|false, "pin_to": "<id>"}}`. `account` ist das Konto, unter dem der
claude-Prozess des Agenten gestartet wurde. `pinned` heißt festgelegt (folgt dem Standard
nicht); `pin_to` steht nur, solange der Umzug auf das festgelegte Konto noch aussteht.
Kein Eintrag = `main`, nicht festgelegt. Der Eintrag entsteht beim Anlegen des Agenten,
übersteht Absturz-Fortsetzen und Umzug und verschwindet beim Schließen. In der
Zustandsdatei des Hooks kann das nicht stehen: der Hook baut sie bei jeder Meldung neu.

`state\<slot>.restart` (nur die App, atomar): `{"launched": false|true, "old_pid": <pid>,
"old_account": "<id>"}`, solange ein Umzug läuft (`WtHost::restart_agent`); `launched`
wird wahr, sobald das neue Fenster gestartet ist. Weg, sobald die neue Shell lebt, der
Umzug scheitert oder der Agent geschlossen wird. Lebt beim Start des nächsten Decks noch
die alte Shell (`old_pid`), fand der Umzug nie statt: der Eintrag in `slot_account.json`
nennt dann wieder `old_account` (eine Festlegung bleibt), und der Umzug beginnt von vorn.
Findet ein frisch gestartetes Deck die Marke und keine lebende Shell,
war das alte Deck mitten im Umzug zu Ende: der Agent gilt dann nicht als „beim Start
tot“, `crash_resume` öffnet ihn nach der üblichen Wartezeit unter dem Konto aus
`slot_account.json` (dem Ziel) wieder, auch wenn gerade jemand am Rechner sitzt. War das
Fenster schon gestartet, wartet es erst auf dessen Shell (sonst stünde die Session
doppelt offen). Wird ein Agent mitten im Umzug geschlossen, startet kein neues Fenster
mehr, und eine schon gestartete Shell wird beendet, sobald sie sich meldet.

Das Startskript bekommt das Konto in der Spec (`deck_core::wt_spec`): `account_id` (wird
`AGENT_DECK_ACCOUNT_ID`; fehlt sie, meinen die Hooks `main`), `config_dir` (nur
für ein weiteres Konto, wird `CLAUDE_CONFIG_DIR`) und `account` (der Name, wird
`AGENT_DECK_ACCOUNT`, nur wenn es mehr als ein Konto gibt). `deck-statusline` hängt den
Namen an die zweite Zeile (`…  ·  Privat`). Das Rezept der Reserve (`wt_reserve.json`,
`recipe.account`) trägt dasselbe, damit eine Reserve eines anderen Kontos nie übergeben wird.

Usage je Konto: das Hauptkonto wie bisher (`%LOCALAPPDATA%\claude-usage\usage.json`,
Mutex `claude_usage_poller_v1`, geteilt mit dem Tray-Poller, Token von Claude Desktop
beigemischt). Jedes weitere angemeldete Konto hat `…\claude-usage\accounts\<id>\usage.json`
(samt eigenem `poller.log`) und den Mutex `claude_usage_poller_v1_<id>`, Tokens nur aus
seinem Ordner (`deck_services::usage::per_account`). Format und Backoff sind dieselben.

Das Access-Token eines Kontos gilt acht Stunden, und nur Claude Code erneuert es. Ist es
abgelaufen, die Anmeldung aber noch gültig (`refreshTokenExpiresAt`), ruft das Deck darum
einmal unsichtbar `claude -p` mit `/usage` unter diesem Konto (`usage::renew`; kein Modell,
kein Verbrauch). Die `.credentials.json` schreibt dabei nur Claude Code. Im `poller.log` steht
„Anmeldung erneuert“ oder `USAGE_RENEW_FAILED` mit Grund.

`state\usage-live\<konto-id>.json` (`deck_core::claude::usage_live`, atomar): die
Auslastung aus der letzten Antwort, `{"ts": <unix>, "session": {"percent", "resets_at"},
"week": {…}}` (`resets_at` in Unix-Sekunden). `deck-statusline` schreibt sie aus
`rate_limits` unter `AGENT_DECK_ACCOUNT_ID`, aber nur, wenn die Sitzung seit dem letzten
Lauf eine Antwort bekam (Tokens oder Kosten in `<slot>.live.json` haben sich geändert): eine
ruhende Sitzung meldet alle 15 s ihre alten Zahlen und überschriebe sonst die einer
arbeitenden. Agenten in WSL melden unter `main-wsl` statt einer Konto-Id, denn die Distro hat
ihre eigene Anmeldung; das Deck liest das nur, wenn WSL eingestellt ist. Ein älterer Stand überschreibt nie einen neueren. Für Wechsel und Anzeige zählt
je Konto der frischere Stand aus Poller und dieser Datei (`account_choice::Standing`,
`usage_live::freshen`): ab 98 % ist ein Konto
fällig, Ziel ist eines mit Luft (unter 80 % in 5 Stunden, unter 90 % in der Woche), dessen
Woche zuerst endet. Ohne Konto mit Luft wechselt nichts.

Dazu das Wochenlimit eines einzelnen Modells (`weekly_scoped` mit `scope.model`, nur aus
dem Poller; die Statuszeile kennt es nicht). Es zählt nur für Chats, deren Anzeigename
(`model` in `<slot>.live.json`) den Modellnamen enthält, bei Arbeitern für den
`--model`-Wert (in beide Richtungen enthalten). Fällig ab 98 %, Luft unter 90 % oder ohne
solches Limit. Endet der Hauptverlauf eines Chats mit `rate_limit` und dem Text „hit your
<Modell> limit“, gilt sein Konto für dieses Modell als voll, bis der Poller einen jüngeren
Stand hat (`api_stop::model_limit_hit`). Ist der Standard fällig für ein Modell, das ein
ihm folgender Chat haben will, wechselt der Standard nur auf ein Konto mit Luft dafür; ein
normaler Wechsel bevorzugt solche Konten. Ohne Konto mit Luft startet der Chat am selben
Konto mit `--model opus` (`opus[1m]`, wenn `model_id` `[1m]` trägt oder `ctx_tokens` über
200 000 liegt) neu und bleibt dabei. Eine `slot_model.json` im App-Ordner stammt von einer
älteren Fassung, niemand liest sie mehr.

Umzug eines Agenten mit Fenster (`account_moves.rs`): er wartet auf das Ende der Antwort,
auf einem fälligen Konto aber nicht auf Unteragenten und auf die Hauptantwort höchstens
60 s (`DUE_REPLY_WAIT_S`); dann zieht er um und bekommt einen Anstoß. Legt das Deck eine
Kopie der Session an (`deck_services::session_copy`), kopiert es den Begleitordner
`<projektordner>\<alte-id>\` (`subagents\`, `tool-results\`) unverändert nach
`<projektordner>\<neue-id>\`, ohne Verknüpfungen zu folgen: nur so lassen sich
unterbrochene Unteragenten danach per SendMessage fortsetzen.

## Arbeiter ohne Fenster: `slots\`, `workers\`

`deck-worker` (`deck_core::worker`, `deck_workers`, unter Windows `deck_services::worker`) legt unter
`%LOCALAPPDATA%\claude-agent-deck` ab, oder unter dem Ordner aus `AGENT_DECK_WORKER_HOME`
(Tests, Probeläufe):

| Datei | Inhalt |
|---|---|
| `slots\<name>` | Junction auf den Kontoordner (`~/.claude` oder `accounts\<id>`); claude läuft mit `CLAUDE_CONFIG_DIR` = dieser Pfad. Liegt bewusst nicht unter `accounts\`. Weggenommen nur mit `remove_dir` auf die Junction selbst, nie rekursiv, und nur wenn `junction::entry` sie als Verknüpfung zeigt. |
| `workers\<name>.json` | Zustand, atomar, nur der Aufseher schreibt (verwaist: `list`/`wait`, gestoppt: `stop`). Felder: `name`, `phase` (`queued`, `starting`, `running`, `waiting`, `done`, `failed`, `stopped`), `supervisor`/`claude` (`{pid, started}` mit Startzeit als FILETIME), `session_id`, `owner` (`{session, shell}`: Chat, der ihn gestartet oder fortgesetzt hat, und die Herkunftsmarke seines Fensters; leer = von Hand gestartet), `doing` (Tätigkeit in Worten, nie Verlaufstext), `account` (aktuelles Junction-Ziel), `slot`, `cwd`, `model`, `started_at`, `updated_at`, `ended_at`, `restarts`, `switches`, `last_switch_at`, `last_event`, `last_event_at`, `wait_until`, `after` (Vorgänger), `priority`, `queued_for` (auf wen ein `queued` wartet; leer = auf einen Platz), `lost` (Aufseher gestorben), `parked` (hält still, sein Chat zieht um), `result_file`, `error` (kurzer Grund, nie Verlaufstext), `exit_code`. Zeiten in Unix-Sekunden. |
| `workers\<name>.result.md` | Text des letzten `result`. |
| `workers\<name>.events.jsonl` | Ereignisprotokoll: je Zeile `t`, `type` und nur Zahlen oder Ids (`five_hour`, `five_hour_reset`, `week`, `week_reset`, `running`, `pid`, `from`/`to` beim Wechsel). `exit` nennt neben `code` einen Grund als festen Begriff (`session_not_found`, `not_signed_in`, `limit` …, `deck_core::claude::exit_reason`), `rate_limit` steht nur bei einem neuen Stand da, `record_saved` nur, wenn sich der Zustand nicht (oder wieder) speichern ließ. Nie Prompt-, Antwort- oder Fehlertext. Über 2 MB fängt es neu an. |
| `workers\<name>.spec.json` | Auftrag samt Argumenten für den Aufseher; weg, sobald der Arbeiter `done` ist (sonst braucht ihn `resume`). |
| `workers\.lock` | Leer; unter dieser Dateisperre vergeben die Aufseher Plätze und Konten. |
| `mod\arbeiter-zeile\` | Mod für Claude Code (Zeile unter der Eingabe), von der App bei jedem Start auf Stand gebracht; liest `workers\*.json`. |
| `worker_limits.json` | `max_workers`, `per_account`, `week` (Konto-Id → `{"percent", "until"}`, `until` in Unix-Sekunden oder weggelassen; fehlt `week`, gilt `worker_week_limit` aus `deck_settings.json`). Schreibt nur `deck-worker limit`; bewusst nicht in `deck_settings.json`, die das Deck ganz überschreibt. |
| `workers\<name>.inbox\*.json`, `workers\<name>.switch` | Aufträge von `send` und `switch`; der Aufseher nimmt sie binnen einer Sekunde und löscht sie. |
| `workers\<name>.park` | Auftrag des Decks, für einen Umzug stillzuhalten: `hard_at` (ab dann auch mitten in einem Schritt), `until` (danach gilt er nicht mehr; leer = wartet auf den Server), `gone` (der Server führt ihn weiter). |

Jede `rate_limit_event` schreibt der Aufseher nach `state\usage-live\<konto>.json` für
das Konto, auf das die Junction gerade zeigt (immer unter dem echten App-Ordner). Bis
5 Minuten nach einem Wechsel lässt er Ereignisse aus, die noch die Resets des verlassenen
Kontos tragen: die Anfrage lief dort (`worker::rules::from_left_account`).

## Chat-Titel: `summaries\<session>.json`, `areas.json`

Das Deck gibt jedem Chat einen Titel im Muster `Bereich: Thema` (`deck_core::claude::title`).
Das Lagebild-Modell schreibt bei jedem Lauf eine Zeile `Titel:` mit; die App schickt sie
durch die Bremse (bis zur 3. getippten Nachricht gilt jeder Vorschlag sofort, danach wird
alle 2 geprüft, und ein Wechsel gilt erst nach 2 gleichen Vorschlägen hintereinander) und legt
den Stand im Summary-Cache ab: `title`, `title_cand`, `title_hits`, `title_checked_at`, dazu
in `title_history` die letzten 20 Titel mit Nachrichtenzahl und Zeitpunkt. Anstöße, die das
Deck selbst eintippt (Kontowechsel), zählen nicht als Nachricht. Kein Ticket, kein PR im
Titel, die Kopfzeile zeigt beide schon.

Die Statuszeile (`deck-statusline`) liest `title` und trägt ihn als `session_name` in
`<slot>.live.json` ein. So kommt er in die Kopfzeile und auf die Kachel. Er geht Claude Codes
automatischem Titel vor, der dann als `claude_name` daneben steht: die Ticket-Erkennung liest
den, denn im Titel des Decks steht nie ein Ticket. Nur ein eigener Name (`/rename`) schlägt
beide; zu erkennen ist er am letzten `custom-title` im Transcript, „… (Branch)“ zählt nicht.

Den Cache gibt es nur auf dem Laptop. Für Agenten auf einem Server schickt das Deck die Titel
hin (`ToServer::Titles`: beim Verbinden, danach bei Änderung höchstens alle 20 s), der Server legt
sie unter `sessions/<name>/state/summaries/` ab.

Für `/resume` hängt das Deck ihn als `{"type":"ai-title","aiTitle":…,"sessionId":…}` an das
Transcript eines geschlossenen Chats (`deck_services::resume_title`, alle 30 s). Geschlossen
heißt: keine Datei in `~\.claude\sessions\` nennt die Session. Nicht als `sessionTitle` über
einen Hook, das wäre ein `custom-title` und stünde oben rechts im Eingabefeld. Ein laufendes
Claude Code schreibt seinen eigenen `ai-title` laufend neu ans Ende, beim Fortsetzen liest es
den letzten ein. Steht im Transcript ein `custom-title` (`/rename`, Abzweigung), schreibt das
Deck nichts.

Scheitert ein Lauf (kein `claude`, Limit erreicht, Zeitlimit, Antwort ohne Lagebild), zählt die
App das in `try_fails` und merkt den Zeitpunkt in `try_ts`. Bis zum nächsten Versuch ruht die
Session doppelt so lange wie zuvor, höchstens eine Stunde; ein gelungener Lauf setzt
`try_fails` auf 0, ebenso ein Wechsel des Kontos, unter dem das Deck fragt (die Pause galt
dem alten). Ohne diese Pause startete das Deck bei erreichtem Limit alle paar Sekunden
einen neuen `claude`-Prozess.

`summaries\areas.json`: Bereich → zuletzt benutzt (Unix-Sekunden). Das Modell bekommt die
Bereiche der letzten 30 Tage, damit derselbe Bereich gleich heißt; es darf neue bilden. Ein
Bereich, der wie ein Repo geschrieben ist (`my-service`), wird abgelehnt.

## Agenten in WSL: Pfade und Umgebung

Läuft ein Agent in WSL (`agent_env` = `wsl` oder einzeln, `slot_env.json`), meldet Claude Linux-Pfade. **In die
Zustandsdateien kommen trotzdem nur Windows-Pfade:** `deck-report` und `deck-statusline`
rechnen `cwd`, `transcript_path`, `agent_transcript_path` und `workspace.current_dir`/
`project_dir` des Hook-Eingangs um, bevor sie etwas lesen oder schreiben
(`deck_core::wsl::Wsl::localize_hook_input`): `/mnt/c/x` → `C:\x`, sonst
`\\wsl.localhost\<Distro>\…`. Woran sie den WSL-Agenten erkennen und wohin sie schreiben,
steht in der Umgebung, die `deck-wsl.exe` setzt und per `WSLENV` durch die Distro zurück
in die Windows-Programme reicht:

| Variable | Inhalt |
|---|---|
| `AGENT_SLOT` | Slot (Vertrag 4) |
| `AGENT_DECK_SHELL` | Herkunftsmarke `<pid>.<created>` von `deck-wsl.exe` |
| `AGENT_DECK_DISTRO`, `AGENT_DECK_MNT` | Distro und Einhängepunkt: daran rechnen die Hooks Pfade um |
| `AGENT_DECK_STATE` | Zustandsordner (Windows-Pfad); die Hooks nehmen ihn vor `LOCALAPPDATA` |
| `AGENT_DECK_CLAUDE_DIR` | setzt `wt_agent.sh` mit `/p` (WSL übersetzt ihn in `\\wsl.localhost\…`): Claudes Ordner in der Distro, für die Sprache der Statuszeile |

Nur unter Windows (`wt_agent.ps1`): `AGENT_DECK_ACCOUNT`, der Name des Kontos für die
Statuszeile, und `AGENT_DECK_ACCOUNT_ID`, unter der sie die Auslastung mitschreibt (oben,
„Konten“). In WSL gibt es nur das Hauptkonto.

Der worktree-Marker `<slot>.worktree` enthält bei WSL-Agenten einen Linux-Pfad; das Deck
rechnet ihn beim Lesen um (`Deck::read_files`). Der Ticket-Prompt nennt
dem Agenten den Marker unter `/mnt/c/…` und den Heimat-Block mit seinem Linux-Pfad.
Ein `gitdir:` mit Linux-Pfad (worktree von git in WSL) liest `git_head` über
`deck_core::wsl::beside`.

## Agenten auf einem Server: Spiegel und Sitzungen

Hooks und Transcripts entstehen auf dem Server. Das Deck legt an, was sich ändert, und liest
danach wie immer nur eigene Dateien:

- Zustand der Sitzung → `state\<slot>.json`, `<slot>.live.json` … Pfade darin sind schon
  umgerechnet.
- Transcripts, `.git/HEAD` und die Namen der Repos → Spiegel
  `<App-Ordner>\remote\<Server>\<Linux-Pfad>`; Zeichen, die Windows nicht erlaubt, stehen
  als `%XX`. `deck_core::remote::Remote::{to_windows, to_linux}` rechnen in beide
  Richtungen. Der Spiegel darf jederzeit weg, er füllt sich neu.
- `remote_slots.json` (App-Ordner): welche Sitzung zu welchem Slot gehört und welche noch zu
  beenden sind.

Auf dem Server unter `~/.local/share/agent-deck`: `sessions/<name>/spec.json` (womit sie
startete), `settings.json` (Hooks nur dieser Sitzung), `state/` (Ziel der Hooks) und
`ended`, wenn sie vorbei ist. `<name>` = `<remote_deck_id>-<slot>-<zeit>`. `AGENT_SLOT` ist
dort immer der Slot aus dem Namen, auch wenn der Chat auf dem Laptop später in einem
anderen liegt. `spec.json` nennt auch das Konto (`account`) und die Zahl des letzten
Neustarts (`renew`); ohne `account` stammt die Sitzung aus einer älteren Fassung und läuft
unter `~/.claude`. `stopping.json` nennt während eines Neustarts die Prozesse, die erst enden
müssen; reißt der Versuch ab, wartet der nächste auf sie.

Startet `claude` dort mit einem bestehenden Gespräch neu (Wechsel, Server-Neustart), stellt der
Serverteil den Stand in `state/` vorher auf `idle` und das neue Gespräch (`slot_state::resumed`,
lokal macht das `drop_inherited`): kein Hook meldet es, und „denkt“ hielte sonst jeden weiteren
Wechsel fest. `done` bleibt; hat der Nutzer die Antwort hier schon gelesen, macht dieselbe
Meldung sie nicht wieder ungelesen (`remote/mirror.rs`, `keep_read`).

Kam ein Chat vom Laptop, liegen unter `moved/<session>/` der Hinweis für `claude` (`note.md`, als
`moved.md` im Ordner der Sitzung, die ihn fortsetzt) und `seen.json`: je angelegtem Ordner der Stand
seiner Dateien. Nur was noch so aussieht, darf ein zweiter Umzug desselben Chats ersetzen.
`crew.json` nennt die Arbeiter, die mitkamen; beim Öffnen des Chats werden daraus Arbeiter unter
`workers/<remote_deck_id>/`, und die Datei verschwindet.

Arbeiter liegen je Laptop unter `workers/<remote_deck_id>/` (nennt den Chats
`AGENT_DECK_WORKER_HOME`): `slots/`, `workers/` und `worker_limits.json` wie auf dem Laptop
(oben), `usage-live/` aus ihren Antworten, `budget.json` (Verbrauch laut Laptop, Zeiten nach der
Uhr des Servers) und `logins.json` (letzter Anmeldestand). `started` ist dort die Startzeit aus
`/proc` samt Kennung des Hochfahrens.

Daneben die Konten (`docs/BETRIEB.md`, „Agenten auf einem Server“):

- `accounts/<accountUuid>_<organizationUuid>/`: Claudes Ordner je Konto, benannt nach dem
  Besitzer. So teilen sich zwei Laptops eine Anmeldung, und `a2` darf auf jedem etwas
  anderes heißen. Eigene Dateien sind `.credentials.json` und `.claude.json`, alles
  Gemeinsame sind Verknüpfungen auf `~/.claude`, dieselbe Liste wie auf dem Laptop
  (`deck_core::account_files`). `.agent-deck-account` markiert, was das Deck angelegt hat;
  nur das räumt es weg, ohne je einer Verknüpfung zu folgen.
- `accounts/decks/<remote_deck_id>.json`: die letzte Kontenliste jedes Laptops. Ist sie bei
  einem unlesbar, wird nichts weggeräumt. Verliert ein Konto auf dem Laptop seine Anmeldung,
  gilt der hier gemerkte Besitzer weiter.
- `login/<Durchgang>/pages`: Adressen der Anmeldeseiten, nur solange ein Anmeldefenster
  offen ist.
- `locks/<name>`: Sperre je Sitzung, damit zwei Fenster denselben Neustart nicht doppelt
  ausführen.

**Abgleich.** Auf dem Laptop liegt unter `<App-Ordner>\remote-sync\<Server>` der letzte
gemeinsame Stand: `index.json` (Pfad auf dem Server → Prüfsumme, dazu die zuletzt geschickten
Einstellungen), `base\<Prüfsumme des Pfads>` (sein Text, zum Zusammenführen) und
`replaced\<Tag>\` (was der Abgleich hier ersetzt oder entfernt hat, 60 Tage). Auf dem Server
unter `sync/`: `settings.json` (was vom Laptop kam; der Rest von `~/.claude/settings.json`
gehört dem Server), `saved/<zeit>/…` (was dort ersetzt wurde), `since` (ältere Arbeit geht den
Laptop nichts an), `seen.json` (Checkouts, die ein Chat holte). `asks/<remote_deck_id>/`:
`<id>.ask` und `<id>.answer` von `deck-laptop`, `up` (Lebenszeichen der Verbindung),
`ports.json`. In den Repos dort: `refs/agent-deck/in…` (kam vom Laptop) und
`refs/agent-deck/out/<branch>` (wartet auf ihn), hier `refs/remotes/server/<branch>`.

**Post zwischen den Chats** (`deck_core::chats::post`), auf dem Laptop in `<App-Ordner>\chats`, auf
dem Server in `chats/<remote_deck_id>/`: `out/<id>.json` wartet auf die Verbindung, `out/<id>.late`
heißt, dass der Absender nicht mehr wartet, `ask/<id>.json` ist ein Auftrag von `deck-chat worker`,
`done/<id>.json` das Ergebnis, `run/` hält Auftrag und Ausgabe fremder Aufträge, `there.json` die Chats
der anderen Seite, `got.json` die zuletzt angenommenen Ids (nichts kommt doppelt an) und `up` das
Lebenszeichen der Verbindung.

Was über die ständige Verbindung läuft, steht in `deck_core::remote::proto` (je Zeile ein
JSON-Objekt); ändert sich dort etwas unverträglich, steigt `VERSION`.

## `worktrees.json`: Ticket-worktrees freier Slots

Schreibt das Deck (atomar), wenn ein Slot mit `<slot>.worktree` frei wird (Agent zu,
neues Ticket): je worktree `{"path", "distro", "server", "git_path", "released_at", "next_look",
"looks", "kept_because"}`. `path` ist der Windows-Pfad, `git_path` bei Agenten in WSL
der Linux-Pfad für git in der Distro `distro`, bei Agenten auf dem Server der dort (`server`). Der Aufräum-Thread
(`deck_services::worktree_cleanup`) sieht jeden nach 20 s an, dann mit wachsender Pause
(5 Minuten bis 1 Stunde), und entfernt ihn erst, wenn die Regeln aus
`deck_core::worktree_cleanup` alle erfüllt sind (CLAUDE.md, Vertrag 5). Ein Eintrag fällt
weg, wenn der worktree entfernt ist, sein Ordner fehlt oder er 30 Tage nicht gemergt wurde.

## Selbst-Update: `update.json`, `update\<tag>\`, `update.log`

`deck_services::updater` lädt Paket und `install.ps1` des neuesten Releases nach
`update\<tag>\` (vorher wird `update\` geleert) und prüft die Größe gegen die Angabe von
GitHub. Vor dem Start des Installers schreibt es `update.json` (atomar):
`{"tag", "tries", "last_try"}`. Der Installer schreibt seine Ausgabe nach `update.log`.
Startet danach ein Deck mit genau dieser Version, löscht es `update.json` und `update\`;
sonst bleibt der Eintrag und bremst den nächsten Versuch (`deck_core::update::may_try`).

## `<slot>.wtpid` und die Herkunftsmarke

Bei Agenten in WSL schreibt `deck-wsl.exe` die Datei mit seiner eigenen PID und Startzeit
(gleiches Format, `deck_core::wsl_launch::plan`): Windows sieht den Linux-Prozess nicht,
`deck-wsl.exe` lebt aber genau so lange wie `wsl.exe` im Fenster. Beenden des
Prozessbaums nimmt `wsl.exe` mit.

`wt_agent.ps1` schreibt vor claude atomar `{"pid", "created", "slot"}` (die Shell im Pane;
`created` als FILETIME, über DateTime nur auf etwa eine Sekunde genau) und setzt neben
`AGENT_SLOT` die Umgebungsvariable `AGENT_DECK_SHELL=<pid>.<created>` mit denselben
Werten. Jeder Nachkomme erbt sie, auch wenn das Zwischenglied sofort endet (Claudes
Werkzeug-Shell mit `Start-Process npm run dev`).

Das Beenden der Prozesse geschlossener Chats (30 s nach dem Ende der Shell, wenn im selben
Slot keine neue Shell läuft) ordnet über die Eltern-Kette zu und, wo die gerissen ist, über
die Marke in der Umgebung des Prozesses (`deck_core::orphans::marker`, gelesen von
`deck_win::proc_env`, je Prozess einmal, nur für Prozesse jünger als die älteste bekannte
Shell). Das Deck nimmt die Marke beim Start aus seiner eigenen Umgebung, damit nichts,
was es selbst startet, einem Agenten zugerechnet wird.

Ein Job-Objekt je Fenster taugt dafür nicht: auf dem Zielrechner steckt jeder Prozess
schon in einem Job, und Kinder erben einen darunter angelegten Job nicht (gemessen
09.11.2026).

## `<slot>.refs.json`

Schreibt das Deck (atomar, nur bei Änderung, weg mit der Kachel): Ticket und PR genau so,
wie die Kachel sie zeigt (`deck_core::tile_refs`):
`{"ticket", "ticket_source", "ticket_detected", "pr", "pr_source", "pr_detected"}`, alle
dürfen `null` sein, Quellen wie `RefSource` (`assigned`, `branch` …).

`deck-statusline` liest nur diese Datei für das Ticket (kein `tickets.json`, kein
`.ticket` mehr, keine eigene Erkennung) und zeigt die Kopfzeile „B3 · ABC-4116 · PR #347
freigegeben · Titel“; nur Geratenes gedimmt, der PR aus dem stdin vor dem des Decks, der
Titel wird um Ticket und PR gekürzt (`TITLE_MAX`). Fehlt die Datei: kein Ticket.

Für Agenten auf einem Server schickt das Deck denselben Inhalt hin (`ToServer::Tiles`: beim
Verbinden, danach bei Änderung höchstens alle 20 s), dazu `slot`: der Name der Kachel, denn die
Dateien dort heißen weiter nach dem Slot aus dem Sitzungsnamen.

## Woher Ticket und PR einer Kachel kommen

Quellen mit fester Reihenfolge (`deck_core::ref_sources`): zugewiesen, Branch
(`.git/HEAD`, ohne `git`, gecacht in `git_head.rs`), worktree-Ordner des cwd, der worktree
aus den Werkzeugaufrufen im Transcript (`claude::worktree_use`: Edit/Write-Pfade,
`git -C wt/…`, `cd`; Schreiben zählt achtfach, Altes klingt ab), PR aus der Statuszeile,
Sessiontitel, zuletzt der Chat. Einen PR aus dem Chat zu raten ist verboten; nur Claude
Codes Meldung oder der Sessiontitel zählen.

Ein Ticket ist in dieser Ausgabe ein ausgeschriebener Key `ABC-123`: Kürzel groß
geschrieben, nicht in der Stoppliste (`KEY_STOP`: UTF, SHA, ISO …), mindestens zwei
Ziffern; in einem `ticket/`-Branch zählt er auch klein. Ein Projektkürzel, mit dem eine
reine Nummer (`4116-ui`) zum Ticket wird, gibt es nur über eine Erweiterung
(`ticket_prefix`); es steht in `DeckInput::ticket_prefix` (`Deck::ticket_prefix()`).
Ohne Kürzel bleibt eine Nummer eine Nummer, ein Key wird nie ausgedacht.

Probelauf gegen die echten Transcripts (nur lesend):
`cargo test -p deck-core --test worktree_use_real -- --ignored --nocapture`.
