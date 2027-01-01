# Bauen, Installieren, Betrieb

## Bauen

Neben `agent-deck.exe` müssen `deck-console`, `deck-report`, `deck-statusline` und
`deck-wsl` liegen. Sie gehören zum selben Workspace, landen also im selben
`target/<profil>/`; `app/scripts/helpers.mjs` baut sie (`pnpm helpers` bzw.
`pnpm helpers:release`) und legt Kopien mit Zielsystem-Anhängsel nach
`app/src-tauri/binaries/` (nicht eingecheckt). `pnpm tauri dev` und `pnpm tauri build`
rufen das selbst auf (`beforeDevCommand`/`beforeBuildCommand`). `pnpm tauri build` baut nur
die Exe; das Installationspaket macht `pnpm bundle` (zusätzlich `tauri.bundle.conf.json`
mit `externalBin`). `wt_agent.ps1`, `wt_login.ps1`, `wt_agent.sh` (immer mit LF) und `agent-taskbar.ico` (in `resources/`)
sind in die Exe eingebaut und werden beim Start in den App-Ordner geschrieben.

## Paket

`tools\package.ps1` (`-SkipBuild` nimmt `target\release`) legt
`dist\agent-deck-<version>-win-x64.zip` an, flach: die sechs Programme (`agent-deck`,
`deck-report`, `deck-statusline`, `deck-console`, `deck-setup`, `deck-wsl`), unter
`linux\` `deck-report` und `deck-statusline` als statische
Linux-Programme (`x86_64-unknown-linux-musl`, gelinkt mit `rust-lld` laut
`.cargo\config.toml`, also ohne WSL, gcc oder zig; das Skript ruft
`rustup target add x86_64-unknown-linux-musl` selbst), `install.ps1`, `install-wsl.ps1`, `uninstall.ps1`, `LICENSE`, `version.txt`, dazu der Ordner
`resources\papier` (Schrift samt `OFL.txt`, Claude-Theme, Einstellungen der Deck-Agenten,
Shader). Dazu `dist\install.ps1` einzeln.
Ein Tag `v<version>` startet `.github/workflows/release.yml`: baut auf `windows-latest`,
prüft Tag gegen `tauri.conf.json` und hängt Zip und `install.ps1` an das Release, das
`install.ps1 -Download` über die GitHub-API (`/releases/latest`, ohne Anmeldung) findet.

## Installieren

`tools\install.ps1` läuft unter Windows PowerShell 5.1 und PowerShell 7 (UTF-8 mit BOM,
sonst zerlegt 5.1 die Umlaute), ohne Administratorrechte. Quelle: neben dem Skript
liegende Programme (entpacktes Paket), `-Package <zip>`, `-Download` oder
`-FromSource`/`-SkipBuild` (Vorgabe im Checkout). Den Papier-Look findet es in
`resources\papier` neben sich (Paket) bzw. im Checkout.

Die Texte sind für Menschen, die nichts über Claude Code wissen wollen: je Frage ein
Satz, keine Fachwörter (Infozeile statt statusLine, Claude-Einstellungen statt
settings.json), Fortschritt als ✓-Zeilen, am Ende höchstens fünf Zeilen. Was
`deck-setup` meldet, zeigt der Installer nur bei `warn`/`fail`; alles andere mit
`-Verbose`. Die Zusammenfassung baut er aus den Merkern (`## statusline`,
`## statusline-chained`, `## default <schlüssel>=<wert>`), nicht aus Meldungstexten.
Ablauf:

1. Voraussetzungen: Windows Terminal, WebView2-Laufzeit, `claude` (PATH oder
   `~\.local\bin\claude.exe`) sind Pflicht. Jeder `winget`-Hinweis trägt
   `--source winget`: auf einem frischen Server 2025 scheitert die msstore-Quelle am
   Zertifikat (0x8a15005e).
2. Nur wenn es `deck_settings.json` noch nicht gibt: Fragen nach Repos-Ordner und
   Autostart; daraus eine neue Datei mit `settings_version: 1` und `repos_root`. Jede
   Frage ist eine eigene
   Funktion (`Resolve-ReposRoot`, `Resolve-Autostart`), gesammelt in
   `Get-FirstRunAnswers`; eine neue Frage kommt dort dazu. Eine vorhandene Datei wird nie
   überschrieben, ein Update fragt nichts.
3. Deck beenden (ein alter, noch laufender `deck-watchdog` zuerst, sonst startet er es
   wieder), Programme nach `%LOCALAPPDATA%\claude-agent-deck\bin`, dazu `uninstall.ps1`
   und `version.txt`; eine alte `deck-watchdog.exe` aus `bin` löschen; Herkunftsmarke
   entfernen (`Unblock-File`), sonst fragt SmartScreen.
4. `deck-setup install` und `check`, `look --from <papier>`, `wt-profile` (nach `look`,
   weil das Profil den Shader nennt), `shortcut` (beim ersten Mal, danach nur, wenn die
   Verknüpfung noch da ist), `autostart` bzw. `autostart --remove`, `apps-entry`.
5. Deck starten und prüfen, dass es läuft.

`-StatusLine keep` (nicht in der Hilfe) lässt eine fremde Infozeile allein stehen.

### Selbst-Update

Das installierte Deck (nur aus `%LOCALAPPDATA%\claude-agent-deck\bin`, nie aus `target\`)
fragt 2 Minuten nach dem Start und dann alle 6 Stunden `api.github.com/repos/<repo>/releases/latest`
(`deck_core::update::RELEASE_REPO`; offline: nach 1 Stunde wieder). Ist das Release neuer
und bringt `agent-deck-<v>-win-x64.zip` und `install.ps1` mit, lädt es beide und startet,
sobald kein angezeigter Agent `thinking`/`running` meldet, unsichtbar
`powershell.exe -Command "& install.ps1 -Package <zip> -NonInteractive *> update.log"`.
Der Installer beendet das Deck, tauscht die Programme und startet es neu; die Agenten in
ihren Terminalfenstern laufen weiter. Klappt es nicht, höchstens drei Versuche, einen Tag
auseinander; danach steht im Log „aufgegeben, bitte install.ps1 von Hand ausführen“.
Zeilen im Log beginnen mit `Selbst-Update:`. Abschalten: Einstellungen > Updates
(`auto_update`). Eine Ausgabe mit eigener Binärdatei schaltet es über
`DeckExtension::self_update` ab, sonst ersetzte das Update sie durch die Team-Ausgabe.
Wer noch 0.3.1 oder älter hat, aktualisiert einmal von Hand; ab dann geht es von selbst.

`tools\uninstall.ps1` (liegt nach der Installation in `bin`, gestartet meist über
„Apps“): liegt es in `bin`, kopiert es sich nach `%TEMP%` und läuft dort weiter (mit
`-Relaunched`), damit `bin` gelöscht werden kann; hat es ein eigenes Konsolenfenster
(`GetConsoleProcessList` = 1, also aus „Apps“ gestartet), wartet es am Ende auf Enter.
Dann das Deck beenden (samt einem alten `deck-watchdog`), `deck-setup uninstall`, nach
Rückfrage (`-KeepData`, `-RemoveData`; `-Quiet` fragt nichts und behält die Daten) den
ganzen Ordner `%LOCALAPPDATA%\claude-agent-deck`, sonst nur `bin`.

### deck-setup

Jeder Befehl verzeichnet, was er angelegt hat, in
`%LOCALAPPDATA%\claude-agent-deck\installed.json` (`deck_services::installed`, Format in
`docs/DATEIEN.md`). Was Registratur und Schriften der Sitzung anfasst, steckt hinter
`deck_services::user_system::UserSystem`; Tests nehmen `MemSystem`, die echte Fassung
schreibt in Tests nur unter `HKCU\Software\AgentDeckTest`.

| Befehl | Wirkung |
|---|---|
| `install --bin <ordner> --wsl <distro>` | dasselbe in Claudes `settings.json` der WSL-Distro (`deck_services::install_wsl`), Programme über ihren Linux-Pfad, Sicherung einer fremden Infozeile in `statusline.before.wsl.json`, verzeichnet unter `wsl` in `installed.json` |
| `wsl-distros`, `wsl-probe --wsl <distro>` | für den Installer: Distros als JSON; Home, Einhängepunkt und Pfad von `claude` einer Distro |
| `install --bin <ordner> [--statusline replace\|keep]` | acht Hooks (`deck_core::claude::hook_setup::HOOKS`, mit `PermissionRequest` und `StopFailure`; ein Update trägt sie nach, `uninstall` nimmt sie mit heraus) und die Infozeile (`statusLine`) in Claudes `settings.json` (`CLAUDE_CONFIG_DIR`, sonst `~\.claude`). Eine fremde Infozeile kommt vorher nach `%LOCALAPPDATA%\claude-agent-deck\statusline.before.json`; `deck-statusline` ruft sie weiter auf und hängt ihre Ausgabe an (`deck_hooks::chain`: Git Bash wie Claude Code, sonst `cmd`, höchstens 1 s, Fehler fallen still weg). `keep` lässt sie allein stehen. Fehlen Modus oder Effort: Bypass und high, verzeichnet. Vor jeder Änderung `settings.json.bak-<zeit>` daneben. |
| `install … --no-defaults` | wie oben, aber ohne Vorgaben für Modus und Effort: für die zweite Umgebung neben der eingestellten |
| `check --bin <ordner>` | Befunde: fehlende Einträge, `cmd /c`, Pfade ins Leere |
| `look --from <ordner> [--remove]` | Papier-Look (`deck_services::look`): IBM Plex Mono und Agent Deck Symbols 3 (die Wolke der Statuszeile, gebaut von `tools/symbols_font.py`) nach `%LOCALAPPDATA%\Microsoft\Windows\Fonts`, angemeldet unter `HKCU\Software\Microsoft\Windows NT\CurrentVersion\Fonts` und in der Sitzung geladen (`AddFontResource`, `WM_FONTCHANGE`); übersprungen, wenn es die Datei oder den Namen beim Benutzer oder im System schon gibt. `themes\papier.json` und `agent-deck-wt.settings.json` in Claudes Ordner, `wt-faint-hell.hlsl` im App-Ordner. Eine vorhandene Datei, die nicht vom Deck stammt oder geändert wurde, bleibt. |
| `shortcut [--bin <ordner>] [--remove]` | `%APPDATA%\Microsoft\Windows\Start Menu\Programs\Agent Deck.lnk` auf `bin\agent-deck.exe`, Arbeitsordner `bin`, Symbol aus der Exe, `System.AppUserModel.ID` = `AgentDeck.Panel` |
| `wt-profile [--remove]` | Fragment `%LOCALAPPDATA%\Microsoft\Windows Terminal\Fragments\AgentDeck\agent-deck.json`: verstecktes Profil „Agent Deck“ genau wie das des Autors (`closeOnExit: always`, `pwsh.exe -NoLogo` bzw. `powershell.exe -NoLogo`, IBM Plex Mono 10.5 mit Agent Deck Symbols 3 und den Segoe-Symbolschriften als Ersatz für die Wolke der Statuszeile, Shader mit absolutem Pfad, wenn er da ist) und die Schemata `papier-ebenen`, `papier-ebenen-nacht`. Kein Fragment, wenn die `settings.json` des Terminals schon ein eigenes Profil „Agent Deck“ hat. |
| `autostart [--bin <ordner>] [--remove]` | Wert `AgentDeck` unter `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` |
| `apps-entry --bin <ordner> --version <v> [--remove]` | `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\AgentDeck`: Name, Version, Herausgeber „Agent Deck“, Symbol, `UninstallString` (`powershell.exe -NoProfile -ExecutionPolicy Bypass -File "<bin>\uninstall.ps1"`), `QuietUninstallString` (dasselbe mit `-Quiet -KeepData`), `NoModify`, `NoRepair`, `EstimatedSize` |
| `uninstall` | alles heraus (`deck_services::teardown`): Hooks und Infozeile, die gesicherte Infozeile zurück (nicht, wenn inzwischen eine andere eingetragen ist; dann bleibt die Sicherung liegen), Vorgaben nur mit unverändertem Wert, Schriften (eine geladene wird beim nächsten Anmelden über `RunOnce` gelöscht), Theme- und Einstellungsdateien nur mit unverändertem Inhalt, Verknüpfung, Fragment, Autostart, Eintrag unter „Apps“. Ohne `installed.json` nur, was am Namen dem Deck gehört. |

Das Deck läuft aus `bin`: eine Änderung ist erst nach Build und Installation sichtbar.

Eine neue Installation startet ohne Automatik mit Wirkung nach außen (kein Shift+Tab in
den Auto-Modus, kein erzwungenes Modell; nur Auto-Compact ist an, es schreibt allein in
den eigenen wartenden Agenten) und ohne Repos-Ordner: das Einstellungsfenster geht beim ersten Start auf. Eine
bestehende Installation behält beim ersten Start der neuen Fassung alles, wie es war
(Versionierung in `docs/DATEIEN.md`, „`deck_settings.json`“). Claude Codes Ordner kommt
überall aus `CLAUDE_CONFIG_DIR`, sonst `~/.claude` (`deck_core::paths::claude_dir`).

## Agenten in WSL

Die Team-Ausgabe: Claude Code und Repos in einer WSL-Distro, nur das Deck unter Windows.
Ein neuer `install.ps1`-Lauf richtet das ein (`-AgentEnv windows` für den bisherigen
Weg; ein Update behält, was in `deck_settings.json` steht). Die WSL-Teile des Installers
stehen in `tools/install-wsl.ps1`:

1. Distro wählen (`deck-setup wsl-distros`, Vorschlag: Standard-Distro; ohne Distro ein
   Hinweis auf `wsl --install -d Ubuntu`), Home und Einhängepunkt (`deck-setup wsl-probe`).
2. `claude` in der Distro? (`bash -lic 'command -v claude'`, also wie im Startskript.)
   Sonst die Installation mit dem offiziellen Skript anbieten
   (`curl -fsSL https://claude.ai/install.sh | bash`).
3. Repos-Ordner als Linux-Pfad (Vorschlag `~/repos`, `~/src` …).
4. `deck-setup install --wsl <Distro>`: kopiert die Linux-Fassungen der Hooks aus
   `bin\linux` nach `~/.local/share/agent-deck/bin` der Distro (`install -m 755`) und trägt
   Hooks und Infozeile in `~/.claude/settings.json` ein, zuerst das Linux-Programm, die
   `.exe` nur, wenn es fehlt:
   `"/home/<name>/.local/share/agent-deck/bin/deck-report" idle 2>/dev/null || "/mnt/c/…/bin/deck-report.exe" idle || exit 0`
   (`sh` startet die `.exe` nur bei Exit 127, stdin ist dann noch unberührt),
   Vorgaben (Bypass, Effort high) wie unter Windows. `look --wsl` legt Theme und
   Agenten-Einstellungen in Claudes Ordner der Distro, Schrift und Shader unter Windows.

**Start.** `wt.exe … new-tab -p "Agent Deck" … deck-wsl.exe <spec>`; `deck-wsl.exe`
schreibt `<slot>.wtpid` mit seiner PID, setzt die Umgebung (`docs/DATEIEN.md`) und startet
`wsl.exe -d <Distro> --cd <Linux-Ordner> -e bash -li <…>/wt_agent.sh <claude-Argumente>`.
`bash -li` lädt `.profile`/`.bashrc` (claude unter `~/.local/bin` oder über nvm). Modell,
Effort, Modus, `--resume` und der Anstoß beim Fortsetzen gehen als Argumente durch.
Endet claude, bleibt eine Login-Shell im Fenster (wie `-NoExit`).

**Was das Deck in der Distro liest:** Claudes Einstellungen (Modus, Effort, Sprache im
Einstellungsfenster), Transcripts (Zusammenfassung, Titel, worktree-Erkennung),
`.credentials.json` und `.claude.json` (Usage) über `\\wsl.localhost\<Distro>\<home>\…`.
Die Zusammenfassung läuft mit dem `claude` der Distro (`summary::WslClaude`). Wer als
Erweiterung git in den Repos eines WSL-Agenten aufruft, tut das in der Distro
(`wsl_cli::WslCli`), nicht mit Windows-git über die Freigabe: dort ist git langsam, sieht
andere Dateirechte und Zeilenenden, und ein worktree, den der Agent in Linux angelegt
hat, nennt Linux-Pfade.

### Einzelne Agenten in der anderen Umgebung

Rechtsklick auf ＋ › „Neue Windows-Session“ (bzw. „Neue WSL-Session“, wenn Windows
eingestellt ist). Anlass: Claude in Chrome geht unter Windows, aus WSL nicht. Den Eintrag
gibt es, wenn unter Windows ein `claude` liegt bzw. die Distro samt Home in den
Einstellungen steht; bestimmt wird das beim Start des Decks.

- Ihre Kachel trägt ein kleines Zeichen hinter dem Status; Agenten der eingestellten
  Umgebung haben keins.
- Neustart, Absturz, Neustart von Windows, „Letzte Sessions“: jede Session geht dort wieder
  auf, wo sie lief. Ein laufender Chat lässt sich nicht verschieben: Transcript, Pfade
  darin und Gedächtnis gehören zu Claudes Ordner der einen Seite.
- Ordner, die eine Umgebung nicht öffnen kann, stehen grau da (unter Windows alles in
  `\\wsl.localhost`, in WSL Netzfreigaben und andere Distros); der Ordner-Dialog fragt nach
  so einem noch einmal. Ist Windows eingestellt, startet es dort wie beim ＋ in jedem.
- Titel und Zusammenfassung schreibt das `claude` der Umgebung, die Kosten zählen beide.
  Usage bleibt die der eingestellten: Agenten in WSL melden ihre Auslastung getrennt
  (`state\usage-live\main-wsl.json`). Ein Reserve-Agent wartet nur dort.
- Hooks und Infozeile trägt der Installer auf beiden Seiten ein (`Install-OtherEnv`), ohne
  Vorgaben für Modus und Effort. Kam `claude` erst nach dem Deck auf den Rechner, zeigt die
  Kachel nichts, bis der Installer noch einmal lief.
- Eine Distro als zweite Umgebung liest das Deck im Hintergrund nur, solange sie läuft
  (`wsl.exe -l --running`, vor jedem Lesen gefragt): jeder Zugriff auf `\\wsl.localhost`
  startete sie sonst. Schon gezählte Kosten bleiben stehen, wenn sie endet.
- Grenze: ob „Bypass“ beim Durchschalten des Modus vorkommt, liest das Deck nur aus den
  Claude-Einstellungen der eingestellten Umgebung. Der Startmodus eines einzelnen WSL-Agenten
  bleibt bis zu seiner ersten Nachricht leer.

**Gemessen (24.11.2026, Test-VM, Server 2025, WSL 3.0.5, Ubuntu 24.04, je 20 Läufe):**

| Aufruf aus WSL | Mittel | Min |
|---|---|---|
| `deck-report.exe` über Interop | 110 ms | 90 |
| `deck-report` Linux, aus `~` | 73 ms | 51 |
| `deck-report` Linux, von `/mnt/c` gestartet | 116 ms | 89 |
| `deck-statusline.exe` über Interop | 121 ms | 101 |
| `deck-statusline` Linux, aus `~` | 88 ms | 65 |
| Linux-Programm ohne Slot (nur Start) | 17 ms | 9 |
| Linux-Programm, Zustand auf ext4 statt `/mnt/c` | 15 ms | 10 |

Der Rest sind die Dateizugriffe auf `/mnt/c` (drvfs über 9P, je Zugriff 10 bis 20 ms;
`deck-report` liest die alte Zustandsdatei, schreibt `.tmp` und benennt um). Schneller
ginge es nur mit dem Zustandsordner im Linux-Dateisystem; das hieße, Vertrag 1 zu ändern
(das Deck läse dann über `\\wsl.localhost`). Atomares Ersetzen per Umbenennen klappt auf
drvfs.
`\\wsl.localhost` ist nur in der angemeldeten Sitzung erreichbar, nicht aus einer
SSH-Sitzung („The network name cannot be found“): Proben über SSH lesen die Distro mit
`wsl -e cat`.

**Update bei laufenden WSL-Agenten:** `deck-wsl.exe` steht im Fenster jedes Agenten und
ist damit belegt. `install.ps1` benennt eine belegte Exe in `bin` um
(`deck-wsl.exe.old-<ticks>`) und legt die neue daneben; laufende Agenten behalten die alte,
neue nehmen die neue. Der nächste Lauf räumt Reste weg, die niemand mehr benutzt.

**Was nicht geht:** Das Beenden der Prozesse geschlossener Chats sieht nur
Windows-Prozesse; Dev-Server, die ein WSL-Agent startet, laufen weiter.

## Agenten auf einem Server (Remote-Modus)

Ein Schalter im Einstellungsfenster: an = jeder neue Agent startet auf dem eingerichteten
Linux-Server, aus = wieder auf dem Laptop. Laufende Agenten bleiben, wo sie sind, bis man sie umzieht. Ohne
eingerichteten Server ändert sich nichts. Rechnen und Formate: `deck_core::remote`,
Verbindung: `deck_services::remote`, Verdrahtung: `app/src-tauri/src/chats/remote.rs`.

**Was der Server braucht:** Linux (x86_64), ssh-Zugang mit Schlüssel, `bash`, `tmux`, `git`,
`curl`, `tar`, `claude`. Kein offener Port, kein root, kein Dienst außer
einer systemd-Unit des Nutzers. „Prüfen“ zeigt, was fehlt; Zugang, Claude und Anmeldungen
gehen über einen Knopf (`deck-remote key|install|login`, eigenes Fenster), für den Rest
steht der Befehl da. Seine Programme kopiert das Deck selbst nach
`~/.local/share/agent-deck/bin/<Fassung>` und nach jedem Update neu. Steht `claude` nicht im
PATH einer `bash`-Anmeldeshell, sucht der Server die üblichen Orte ab (`find_claude!` in
`remote::probe`); fehlt es ganz, sagen das die Prüfung, das Anmeldefenster
(`REMOTE_CLAUDE_MISSING`) und das Fenster des Agenten.

**Ablauf.** Im Fenster steht `deck-remote.exe <spec>`. Es hängt sich per `ssh -t` an
`deck-server attach`, das die Sitzung in einem eigenen `tmux` anlegt (`-L agent-deck`, eigene
Konfiguration). Daneben hält das Deck genau eine Verbindung `deck-server feed`: darüber
kommen Zustände, neue Transcript-Zeilen und Branches, in die andere Richtung Befehle.

| Fall | Was geschieht |
|---|---|
| Netz weg, Laptop zu | der Agent arbeitet weiter, die Kachel sagt „Server getrennt“, das Fenster verbindet sich von selbst wieder |
| Laptop neu gestartet | `restore.rs` öffnet die Fenster, jedes findet seine laufende Sitzung (`remote_slots.json`) |
| Server neu gestartet | `agent-deck-sessions.service` setzt offene Sessions mit fester Id fort (`--resume`); braucht `loginctl enable-linger`. Lässt sich der Dienst nicht eintragen, steht `REMOTE_BOOT_SERVICE_FAILED: <Schritt>` im Protokoll. Was schon über eine Stunde vor dem Neustart verschwunden war (Marke `gone`), geht nicht von selbst wieder auf |
| Arbeiter (`deck-worker`) | laufen dort weiter, auch ohne Chat und Laptop; nach einem Neustart des Servers werden sie fortgesetzt |
| Kachel geschlossen | die Sitzung endet auch dort; ist der Server weg, sobald er wieder da ist |
| Nur das Fenster geschlossen | die Sitzung endet nach 60 s, nicht aber beim Herunterfahren von Windows |
| Server nicht erreichbar beim ＋ | ein Menü fragt: auf dem Laptop starten oder warten. Nie still auf dem Laptop |
| Server entfernt | geht nur ohne offene Agenten dort; was ohne Fenster noch läuft, wird beendet (5 s Wartezeit). Antwortet der Server nicht mehr, geht es trotzdem |

Kennt das `claude` dort `--remote-control`, ist jede Sitzung auch auf claude.ai und am Handy
zu sehen („repos A2“).

**Laufenden Chat umziehen.** Rechtsklick auf die Kachel, „Auf den Server umziehen“; geht auch
bei ausgeschaltetem Remote-Modus (`to_server.rs`, `deck_core::remote::moving`,
`deck_services::remote::moving`, `deck-hooks/src/server/moving.rs`).

- **Sanft** wartet, bis Antwort und Unteragenten fertig sind, auf Arbeiter höchstens 30 Minuten.
  Sind bis dahin alle fertig, löst der Umzug drüben keine Antwort aus. **Sofort** bricht die
  Antwort mit Esc ab, nimmt laufende Arbeiter mit und stößt den Chat dort an.
- **Arbeiter, die noch laufen**, kommen mit (`crew.rs`, `deck_core::remote::crew`,
  `deck_workers::park`): Der Aufseher beendet claude, sobald das Ergebnis des laufenden
  Werkzeugs da ist und nichts im Hintergrund läuft, spätestens nach 5 Minuten (Sofort: 10 s),
  und hält still. Der Server startet sie in derselben Sitzung, wenn der Chat dort aufgeht.
  Erst wenn er sie meldet, stehen sie hier auf `stopped` („läuft auf dem Server weiter“).
  Scheitert der Umzug, arbeiten sie hier weiter; endet das Deck vorher, nach 5 Minuten auch.
  Jeder liest dort sein Gespräch einmal neu ein, das kostet Tokens.
- **Auf dem Laptop bleiben** Arbeiter, deren Ordner es dort nicht gibt, die mit einer Datei
  außerhalb gestartet wurden, deren Name dort schon läuft, die auf einen Bleibenden warten
  (`--after`), und solche, deren Aufseher älter ist als diese Fassung. Der Hinweis nennt sie.
- Mit gehen das Gespräch, seine Unteragenten und je git-Checkout, in dem er arbeitet, Branch,
  Commits und nicht Committetes (dort wieder nicht committet). Nicht mit gehen ignorierte
  Dateien (`.env`, `node_modules`) und Ordner ohne git. Das steht im Hinweis, den `claude` dort
  beim Start bekommt.
- Unter dem Repos-Ordner gilt derselbe Pfad wie hier. Ist der Ordner dort in Gebrauch, hat er
  eigene Änderungen oder ist er ein anderes Repo, bleibt er unberührt und der Stand kommt nach
  `wt/<name>-moved`.
- Auf dem Laptop bleibt alles liegen, auch das Gespräch. Kopiert wird, während der Chat hier noch
  offen ist; scheitert etwas, läuft er hier weiter.
- Einen Weg zurück gibt es nicht.

**Abgleich.** Chats auf dem Server sollen dasselbe wissen und können wie hier. Der Laptop führt;
der Abgleich läuft von selbst: beim Start des Decks und
nach jeder Änderung hier (alle 30 s nachgesehen) oder dort, die Repos stündlich. Ist der Laptop zu,
ruht er und holt es danach nach. Rechnen:
`deck_core::remote::sync`, Laptop: `deck_services::remote::sync`, Server:
`deck-hooks/src/server/{sync,repos,outbox,laptop,ports}.rs`.

| Was | Richtung | Regeln |
|---|---|---|
| `~/.claude`: `CLAUDE.md`, `rules`, `skills`, `commands`, `agents`, `output-styles`, Skripte aus `hooks` und `scripts`; im Repos-Ordner `CLAUDE.md` und `.claude/…` | hin | nur diese Namen, nie der ganze Ordner: daneben liegen Anmeldungen und Schlüssel |
| Einstellungen | hin | eine feste Liste (`sync::settings`); Hooks nur, wenn sie unter Linux laufen, Variablen nie, wenn sie nach Schlüssel klingen. Eigenes auf dem Server bleibt |
| Plugins | hin | eingeschaltete mit öffentlichem Marktplatz, einmal eingerichtet |
| Erinnerungen (`projects/*/memory`) | beide | Projektordner unter dem Repos-Ordner heißen dort nach dem Pfad dort. Zwei Änderungen am selben Text werden zusammengeführt (`git merge-file --union`), geändert gewinnt gegen gelöscht |
| Repos direkt unter dem Repos-Ordner | hin | fehlende klont der Server von origin, saubere auf dem Standardbranch rücken stündlich vor |
| Name und E-Mail für git | hin | nur wenn der Server keine hat: ohne sie scheitert dort jeder Commit |
| Arbeit nur auf dem Laptop | hin, auf Anfrage | `deck-laptop checkout wt/4500-api` im Chat dort bringt Branch, Commits und nicht Committetes |
| Arbeit nur auf dem Server | zurück | alle 2 Minuten als `server/<branch>`, nicht Committetes als `server/<branch>+open`; am Arbeitsstand hier ändert sich nichts. Dort erledigt = hier wieder weg |

- Claude erfährt das alles aus `~/.claude/rules/agent-deck-server.md`, die das Deck dort schreibt.
- Nichts geht verloren: was ein Abgleich ersetzt oder entfernt, bleibt liegen (hier `replaced`,
  dort `sync/saved`). Sollen auf einmal mehr als die Hälfte der Erinnerungen verschwinden, hält er
  an (`REMOTE_SYNC_TOO_MANY_DELETIONS`), bis jemand in den Einstellungen „Trotzdem“ drückt. Sonst zeigen sie den
  Abgleich nur, wenn er klemmt.
- **Webseiten:** Hört in einem Chat dort etwas auf einen Port von 1024 bis 32767, öffnet das Deck
  denselben Port auf dem Laptop (nur 127.0.0.1). Für Container: `deck-laptop port 5000`. Ist er hier
  belegt, bleibt er, wie er ist.
- Nicht dabei: Anmeldungen, MCP-Server, ignorierte Dateien, Programme.

**Chats schreiben einander (`deck-chat`).** Jeder laufende Chat erreicht jeden anderen, auf dem
Laptop und auf dem Server und unter jedem Konto. Claude Codes eigenes `SendMessage` kann das nur auf
demselben Rechner oder über Remote Control im selben Konto. Rechnen: `deck_core::chats`, Laptop:
`remote/hub/chats.rs` und `deck-chat.exe`, Server: `deck-hooks/src/server/chats.rs`.

```
deck-chat list                          # alle laufenden Chats: Adresse, Ort, Zustand, Titel
deck-chat send B4 "Ist der Branch fertig?"
deck-chat send B4 --file bericht.md     # oder - für stdin
```

- Man sagt dem Chat einfach „frag B4, ob …“. Jeder Chat erfährt den Befehl beim Start, sobald ein
  Server eingerichtet und einmal verbunden war (`session_rule.rs`).
- Adresse ist der Slot, ohne Slot der Anfang der Session-Id. Ein Stück des Titels reicht nie: es
  träfe leicht den falschen Chat.
- Zugestellt wird in Claudes eigenes Postfach (`~/.claude/sessions/<pid>.json`), die Antwort kommt
  auf demselben Weg zurück. Über die Rechnergrenze geht es durch die Verbindung `deck-server feed`,
  ein Anmeldedatum oder Schlüssel reist nie mit.
- Ohne Verbindung wartet eine Nachricht bis zu einem Tag. Scheitert sie danach, bekommt der Absender
  eine Nachricht. Die Verbindung steht, sobald ein Server eingerichtet ist, auch ohne Remote-Modus.
- Claude Codes Regeln gelten weiter: Die Nachricht nennt den echten Rechte-Modus des Absenders, und
  ein Chat im Bypass-Modus hält Nachrichten aus einem vorsichtigeren Modus zur Freigabe zurück. Mit
  `isolatePeerMachines` geht nichts über die Rechnergrenze (`CHAT_NEEDS_APPROVAL`).
- Kommt sie nicht an, sagt der Befehl es: `CHAT_GONE` (Chat beendet), `CHAT_INBOX_CLOSED` und
  `CHAT_INBOX_SILENT` (Postfach nimmt nichts an), `CHAT_LETTER_EXPIRED` (ein Tag ohne Verbindung),
  `CHAT_LETTER_UNSAVED`. Im Protokoll steht `CHAT_POST_FAILED`, wenn die Brücke selbst hakt.

**Arbeiter auf der anderen Seite (`deck-chat worker`).** Ein Chat startet auf dem jeweils anderen
Rechner einen Arbeiter ohne Fenster und bekommt sein Ergebnis zurück. Regeln: `deck_core::chats::task`,
Befehl: `chats/order.rs`, Ausführung: `deck_workers::guest`.

```
deck-chat worker start bau --cwd wt/4500-api --prompt "…"   # Ordner unter dem Repos-Ordner dort
deck-chat worker wait bau                                   # Ergebnis, sobald er fertig ist
deck-chat worker list | send bau "…" | stop bau
```

- Das geht in beide Richtungen immer, sobald ein Server eingerichtet ist. Jeder Chat erfährt es beim
  Start (`chats::command::rule`), die auf dem Server zusätzlich aus `agent-deck-server.md`.
- Was erlaubt ist, entscheidet der Rechner, auf dem gearbeitet wird: Ordner nur unter seinem
  Repos-Ordner (auch nicht über eine Verknüpfung hinaus), keine claude-Argumente von außen, Rechte
  nach seinen Einstellungen. Läuft der fragende Chat nicht im Bypass-Modus, arbeitet der Arbeiter
  mit `--permission-mode default`.
- Solche Arbeiter heißen dort `server-…` oder `laptop-…`. Nur diese erreicht die andere Seite, die
  übrigen Arbeiter und Chats sieht sie darüber nicht. Sie zählen auf der Kachel des Chats, der sie
  bestellt hat; auf dem Laptop nennt sie auch das Einstellungsfenster, solange sie arbeiten.
- Aufträge warten nicht: ohne Verbindung `WORKER_NOT_CONNECTED`, ohne Repos-Ordner auf dem
  Laptop `WORKERS_NO_FOLDER`, ein Ordner außerhalb `WORKER_FOLDER_REFUSED`, keine Antwort nach 40 s `WORKER_NO_ANSWER` (dann mit
  `list` nachsehen, der Auftrag kann angekommen sein). Reißt die Verbindung, arbeitet der Arbeiter weiter.

**Bilder.** Alt+V in einem Fenster des Servers holt das Bild aus der Zwischenablage des
Laptops, kopiert es in den Ordner der Sitzung (`pictures/`) und fügt Claude den Pfad ein
(`remote_picture.rs`, `deck-server paste`). Ohne Bild in der Zwischenablage geht die Taste
unberührt weiter. Klappt es nicht, kommt der Warnton, der Grund steht im Protokoll.
PowerToys („Grab and Move“) hält Alt zurück, bis die nächste Taste kommt; der Haken merkt sich
Alt darum selbst (`key_hook.rs`). Nachstellen nur mit echter Tastatur (`virsh send-key`), PowerToys
lässt simulierte Tasten durch, und nur, wenn das Deck nach PowerToys gestartet ist.

**Worktrees** aus „Ticket zuweisen“ räumt das Deck auch dort ab, nach denselben Regeln wie
auf dem Laptop; git läuft dafür auf dem Server (`deck-server git`). Zusätzlich verweigert der
Server das Entfernen, solange dort irgendein Prozess oder eine andere Sitzung darin steht.

**Im Fenster** läuft `tmux`: Ziehen mit der Maus kopiert auf den Laptop, das Mausrad blättert,
Tippen springt wieder nach unten. Rechtsklick fügt nur mit gedrückter Umschalttaste ein. Wer
hochgeblättert hat, muss vor dem Einfügen mit Strg+V erst wieder nach unten. Zwischen ssh und
`tmux` steht `deck-server attach` (`server/relay.rs`) und setzt zerteilt angekommene Tastenfolgen
zusammen: stockte die Leitung mitten in einer, stand sonst `200~…` oder `<35;47;12M` im Eingabefeld.

**Konten.** Die Konten des Laptops gelten auch dort, ohne dass jemand etwas anlegt: das Deck
schickt seine Liste (Id, Name, Besitzer) mit jeder Verbindung und nach jeder Änderung, der
Server legt je Konto einen Ordner mit Verknüpfungen auf `~/.claude` an und räumt ihn weg,
wenn kein Laptop das Konto mehr führt und keine Sitzung darin läuft
(`deck-hooks/src/server/accounts.rs`, Regeln `deck_core::remote::{accounts, choice}`,
`app/src-tauri/src/accounts/server_accounts.rs`).

- **Anmelden:** Anmeldedaten reisen nie, jeder Server hat eigene. „Anmelden“ in den
  Einstellungen führt in einem Fenster nacheinander durch alle Konten, denen dort etwas
  fehlt oder deren Anmeldung in den nächsten 7 Tagen endet. `claude auth login` läuft auf
  dem Server; die Anmeldeseite öffnet der Browser des Laptops, die Antwort kommt über einen
  ssh-Tunnel zurück. Danach prüft der Server, wer angemeldet ist: ein anderes Konto wird
  wieder abgemeldet und noch einmal gefragt. Galt die alte Anmeldung noch, kommt sie dabei
  zurück.
- **Vorhandene Anmeldung:** `~/.claude` gehört, wer dort angemeldet ist. Ist das eines der
  Konten des Laptops, gilt es ohne neue Anmeldung, auch wenn es hier nicht das Hauptkonto
  ist; ist es ein fremdes, bleibt es unberührt und das Hauptkonto bekommt einen eigenen
  Ordner. Mit nur einem Konto auf dem Laptop (`ServerAccount::only`) gilt, wer in
  `~/.claude` angemeldet ist, außer das Konto hat dort schon einen eigenen Ordner.
- **Wechsel:** Standard, Festlegung, Limit und Modell-Limit wirken wie lokal („Mehrere
  Konten“). Statt eines neuen Prozesses im Fenster verlangt das Deck einen Neustart
  derselben Sitzung (`ServerSpec::renew`): der Server beendet `claude`, wartet, bis es weg
  ist, legt bei Bedarf die Kopie der Session an und startet unter dem anderen Konto. Jeder
  weitere Versuch mit derselben Zahl hängt sich nur an, ein Netzausfall mittendrin startet
  also nichts doppelt.
- **Ziele:** Nur ein dort angemeldetes Konto ist eines. Ist der Standard dort nicht
  angemeldet, bleiben Server-Agenten auf ihrem Konto und verlassen es erst, wenn es fällig
  oder abgemeldet ist. Solange der Stand unbekannt oder die Verbindung getrennt ist, wechselt
  nichts: der Agent arbeitet dort vielleicht, ohne dass das Deck es sieht.
- **Wer gilt:** Unter welchem Konto ein Agent läuft, sagt der Server. Bis er einen Umzug
  bestätigt, höchstens 90 s bei stehender Verbindung, zählt der des Decks
  (`REMOTE_MOVE_UNCONFIRMED`).
- Verbrauch und Limits der Agenten dort zählen je Konto mit (`usage-live`).
- Die Tokenkosten im Kostenfenster zählen alles unter `~/.claude/projects` des Servers mit:
  `deck-hooks/src/server/costs.rs` sieht alle 30 s nach und schickt je Antwort Verbrauch,
  Ordner, Branch und Pfade (`deck_core::costs::slim`), keine Texte.

**Was nicht geht:** Endet das Deck innerhalb der 60 s nach dem Schließen eines Fensters,
läuft diese Sitzung weiter. Wird ein Server aus den Einstellungen entfernt, bleiben Kontenordner
und Anmeldungen dort liegen. Teilen sich zwei Laptops einen Server und einer hat noch 0.8.0 oder
älter, kann dieser nach einem Neustart des Servers Agenten unter `~/.claude` fortsetzen, bis das
neuere Deck sich verbindet.

**Diagnose.** Umzug eines Chats: „Agent B4: … Umzug auf den Server gescheitert … (Grund)“ mit
`REMOTE_MOVE_NO_ACCOUNT` (kein Konto dort angemeldet), `REMOTE_MOVE_NEVER_QUIET` (es wurde ständig
weitergeschrieben), `REMOTE_MOVE_TOO_BIG` (über 1 GB), `REMOTE_MOVE_LOG_UNREADABLE`,
`REMOTE_MOVE_UNREADABLE` oder `REMOTE_MOVE_FAILED`. Im Protokoll „Server: …“, je Wechsel eine Zeile, mit `REMOTE_UNREACHABLE`,
`REMOTE_ACCESS_DENIED` oder `REMOTE_BROKEN`. Zu Konten: „Agent B1: läuft auf dem Server unter
Konto a2“, `REMOTE_MOVE_UNCONFIRMED`, `REMOTE_USAGE_UNSAVED`; vom Server
kommen `REMOTE_ACCOUNT_DIR_FAILED`, `REMOTE_ACCOUNT_REMOVE_FAILED` und
`REMOTE_ACCOUNTS_NOTE_FAILED`. Nur im Fenster stehen `REMOTE_TRUST_NOT_CARRIED`
(claude fragt dann beim Start, ob es dem Ordner trauen darf), `REMOTE_SESSION_COPY_FAILED`,
`REMOTE_LOGIN_RESTORE_FAILED` und `REMOTE_STOP_FAILED` (die alte Sitzung ließ sich nicht
beenden, es startet keine zweite; was noch lief, steht in `sessions/<name>/stopping.json`). Auf dem Server: `tmux -L agent-deck ls`,
`~/.local/share/agent-deck/sessions/<name>/`.

## Mehrere Konten

Mehrere Claude-Konten sind zugleich angemeldet; eines ist der Standard. Neue Agenten
starten darunter, ein Klick wechselt ihn, und jeder Agent lässt sich auf ein Konto
festlegen. Alle Konten teilen dieselbe Umgebung (Einstellungen, Hooks, Skills, Plugins,
Memory, Transcripts), nur die Anmeldung ist je Konto eine andere. Regeln:
`deck_core::accounts`, `account_rules`, `account_limit`; App: `accounts.rs`,
`account_moves.rs`; Dateien: `docs/DATEIEN.md` („Konten“).

**Wie es geht.** Claude Code hält je Konfigurationsordner eine Anmeldung. Ein weiteres
Konto ist ein Ordner unter `%LOCALAPPDATA%\claude-agent-deck\accounts\<id>`, dessen
Einträge auf die von `~/.claude` zeigen (Junctions und Links nach fester Liste); eigen
sind nur `.credentials.json`, `.claude.json` und was Claude Code sonst je Konto schreibt.
Das Startskript setzt für einen Agenten unter diesem Konto `CLAUDE_CONFIG_DIR` auf den
Ordner. Weil `settings.json`, `agent-deck-wt.settings.json`, `themes` und `projects`
Verknüpfungen sind, gelten Hooks, Infozeile, Aussehen und die Suche nach Transcripts für
jedes Konto, ohne dass je Konto etwas installiert wird.

**Konto hinzufügen.** Einstellungen › Konten › „Konto hinzufügen“ (`add_account`): das
Deck legt den Ordner an, trägt das Konto ein und öffnet ein sichtbares Fenster von
Windows Terminal, in dem `claude auth login` für diesen Ordner läuft
(`resources/wt_login.ps1`, der Browser geht auf). Bis die Anmeldung durch ist, steht das
Konto als nicht angemeldet in der Liste und kann nicht Standard werden; das Deck sieht
alle 2 s nach (`.credentials.json` da und lesbar). „Anmelden“ öffnet das Fenster erneut.

**Umzug.** Soll ein Agent unter einem anderen Konto laufen (Standard gewechselt, neu
festgelegt), geht sein Fenster im selben Slot unter dem Zielkonto neu auf und setzt die
Session mit `claude --resume` fort (`projects` ist geteilt, das Gespräch ist also da).
Das geschieht erst, wenn seine Antwort zu Ende ist (Kachel idle oder ungelesen), nie von
selbst mitten in einer Antwort oder vor einer Rückfrage; bis dahin steht „nach Antwort →
<Konto>“ auf der Kachel. Zu Ende ist auch eine Antwort, die an der API scheiterte: ein
Chat, der in sein Limit lief, zieht um (Kachel ungelesen mit „Limit erreicht“;
`docs/DATEIEN.md`, `stop_error`). Ein Hintergrundbefehl des Agenten hält den Umzug nicht
auf, es zählt nur der Status. Wer nicht warten will, wählt in der Liste an der Pille oder
im Kontextmenü der Kachel „Jetzt wechseln“ (`move_agent_now`): der Agent zieht sofort um,
die laufende Antwort geht verloren, alles andere bleibt wie bei jedem Umzug. Geht das
Ziel vorher zurück, passiert nichts. Ein Agent ohne Gespräch startet schlicht neu.
Endete seine letzte Antwort am Limit (Fehler `rate_limit` oder Claudes Hinweis „Usage limit
reached · set to continue automatically …“), bekommt er beim Fortsetzen einen Anstoß und
arbeitet unter dem neuen Konto weiter (`api_stop::ended_at_limit`); das angekündigte
Weitermachen gehörte dem alten Prozess und fällt mit dem Umzug weg.
Arbeitet nur noch ein Unteragent (die Antwort im Hauptverlauf ist zu Ende,
`api_stop::main_turn_over`), wartet der Umzug wie bei jeder Arbeit, außer das Konto ist
fällig (kurz vor voll, unten „Limit“): dann zieht der Chat nach 2 s um, die Unteragenten
werden unterbrochen, und der Anstoß sagt ihm, sie per SendMessage fortzusetzen (Log: „nur
noch Unteragenten liefen, sie werden unterbrochen: mit Anstoß“). Läuft auf einem fälligen
Konto die Hauptantwort selbst, wartet der Umzug höchstens 60 s und unterbricht sie dann,
ebenfalls mit Anstoß (Log: „Konto fällig und die Antwort lief zu lange“). Damit die
Unteragenten fortsetzbar sind, nimmt die Sitzungskopie ihren Begleitordner mit
(`docs/DATEIEN.md`, „Konten“); Hintergrundbefehle überleben den Umzug nicht.
Sonst steht claude unter dem neuen Konto an der Eingabezeile, die Kachel ist darum idle (eine
ungelesene Antwort bleibt ungelesen). Endet claude dort sofort wieder (Konto nicht
zugelassen, Session nicht gefunden), bleibt die Shell unter dem Zielkonto am Prompt
stehen, mit dem Grund im Fenster und einer Zeile im Log. Slot, Ticket, Effort, Reihenfolge und Platz auf dem Bildschirm
bleiben, die Zustandsdatei auch (`account_moves.rs` sagt, warum jedes davon hält). Höchstens
ein Umzug beginnt je Takt, und erst, wenn das Ziel des Agenten 2 s lang dasselbe war:
wer den Standard schnell hin und her stellt, zieht ihn nur einmal um, auf den letzten
Stand (`deck_core::account_settle`; „Jetzt wechseln“ wartet nicht). Ein Fortsetzen nach einem Absturz (`crash_resume`) startet
unter dem Konto, unter dem der Agent lief. Wer einen Agenten mitten im Umzug schließt,
bekommt ihn nicht zurück; endet das Deck mitten im Umzug, öffnet das nächste ihn nach
20 s unter dem Zielkonto wieder (Log: „Neustart beim Ende des letzten Decks
unterbrochen“, Marke `<slot>.restart` in `docs/DATEIEN.md`).

**Limit.** Fällig ist ein Konto, wenn Session oder Woche bei 98 % steht (ein Limit hinter
seinem Reset zählt nicht); es zählt der frischere Wert aus Poller und letzter Antwort
(`state\usage-live`, die Statuszeile schreibt ihn mit). Ist das Standardkonto fällig, setzt
das Deck den Standard selbst auf ein Konto mit Luft (unter 80 % in 5 Stunden, unter 90 % in
der Woche; dessen Woche zuerst endet, `deck_core::account_choice`), einmal je fälligem
Konto: wer danach von Hand zurückstellt, bleibt dort. Hat kein Konto Luft, wechselt nichts.
Voll (100 %) zeigt die Kachel, und das Panel bringt einen Hinweis mit dem Konto mit Luft.

**Modell-Limit.** Jedes Konto hat je Modell ein eigenes Wochenlimit; es zählt nur für Chats,
die dieses Modell fahren (`deck_core::model_limit`). Ist es beim Standardkonto fällig
(98 %, oder ein Chat stand mit „You've hit your <Modell> limit“), setzt das Deck den
Standard auf ein Konto mit Luft dafür (unter 90 %). Gibt es keins, oder verlässt das Deck
das Konto nicht (schon einmal gewechselt, Chat festgelegt), startet jeder betroffene Chat
am selben Konto mit `--model opus` neu (großes Fenster: `opus[1m]`), mit denselben
Warteregeln wie auf einem fälligen Konto; die Kachel zeigt „wechselt zu Opus“. Dort bleibt er, auch
wenn das Modell wieder Luft hat: zurück stellt ihn nur der Nutzer (`/model` oder das Menü der
Kachel). Log: „Agent B3: Modell-Limit von <Modell> auf Arbeit erreicht, kein Konto mit Luft
dafür, weiter mit opus“, „Agent B3: startet unter Arbeit (main) neu, …“, „Konto: …
Modell-Limit von … kurz vor voll, Standard von selbst auf … gesetzt“. Arbeiter
(`deck-worker`) wählen nur ihr Konto danach, sie weichen nicht aus. Ein auf ein Konto
festgelegter Chat weicht an diesem Konto auf Opus aus, auch wenn ein anderes Konto Luft für
sein Modell hätte: die Festlegung gilt vor dem Modell. Meldet die Statuszeile nach dem
Ausweichen weiter das volle Modell, startet das Deck den Chat nicht noch einmal; erst wenn
sie einmal ein anderes gemeldet hat, darf er wieder ausweichen.

**Chat im Hintergrund.** Ein Chat, den Claude Code in den Hintergrund gelegt hat (`/bg`),
läuft im Dienst seines Kontos weiter, wenn sein Fenster endet, und `claude --resume` lehnt
ihn ab, solange er läuft. Vor Umzug und Modellwechsel beendet das Deck ihn darum mit `claude
stop <job>` (der Verlauf bleibt) und startet erst danach neu. Log: „Agent B3: Chat läuft im
Hintergrund (Job …), wird vor dem Neustart beendet“, „… Hintergrund-Chat ließ sich nicht
beenden (<Grund>), nächster Versuch in 60 s“.

**Abgemeldet.** Verliert das Standardkonto seine Anmeldung (`.credentials.json` weg),
zeigt das Panel denselben Hinweis („Privat ist nicht angemeldet.“, Knopf auf das freie
Konto der kleinsten Auslastung). Neue Agenten starten dann unter dem Hauptkonto statt in
die Anmeldung und ziehen zum Standard, sobald er wieder angemeldet ist
(`AccountsInput::start_account`); laufende warten so lange („das Konto ist nicht angemeldet“).

**Im Log** (Ids, Namen, Slots; nie E-Mail-Adressen): „Konten: main, a2 (Standard a2)“
beim Start, „Konto a2 (Privat) angelegt: verknüpft: projects (Junction), …“, „Konto a2
(Privat): angemeldet“, „Konto: Standard von main auf a2 (Privat) gesetzt“, „Konto: … (main)
kurz vor dem Limit, Standard von selbst auf … gesetzt“, „Agent B3: zieht von Arbeit (main)
auf Privat (a2) um, Session 1a2b3c4d wird fortgesetzt“ (hatte er gewartet, mit „, wartete
184 s“), und je Slot und Grund einmal, wenn ein Umzug wartet oder scheitert: „Agent B3:
Umzug auf Privat (a2) wartet, der Agent arbeitet noch“ (ebenso „vor dem Agenten steht eine
Rückfrage“, „sein Fenster ist getrennt“, „das Konto ist nicht angemeldet“), „… von Hand
sofort, die laufende Antwort geht verloren“, „… gescheitert, er ließ sich nicht beenden
…“, „… kein Fenster, zweiter Versuch“, „… läuft in seinem Fenster kein claude, das
Fortsetzen ist gescheitert“. Dazu „Agent B3: Antwort endete mit einem API-Fehler
(rate_limit), gilt als fertig (ohne Hook, aus dem Transcript)“.

**Bekannte Grenzen.**

- `.claude.json` wird beim Anlegen einmal kopiert. Was danach hineinkommt, gilt je Konto:
  MCP-Server mit Geltung „user“. Das Vertrauen in den Arbeitsordner trägt das Deck bei
  jedem Umzug nach, auf dem Server bei jedem Start, auch für das Hauptkonto.
- Connectors von claude.ai gehören zum Konto, nicht zum Rechner: ein Agent sieht nach dem
  Umzug die des Zielkontos.
- Schreibt ein Programm eine geteilte Datei neu, indem es sie ersetzt statt überschreibt,
  wird aus dem Link im Konto-Ordner eine eigene Datei; das Deck lässt Vorhandenes stehen.
  Ohne Entwicklermodus (harter Link oder Kopie statt Symlink) passiert das eher. Abhilfe:
  die Datei im Konto-Ordner löschen, der nächste Start verknüpft neu.
- Das Hauptkonto ist immer ein Ziel, auch wenn es als „nicht angemeldet“ erscheint (wer
  über einen API-Schlüssel arbeitet, hat keine `.credentials.json`).
- Nach dem Umzug gilt das Modell aus den Einstellungen des Decks, wie nach einem
  Fortsetzen nach Absturz; ein nur per `/model` gewähltes geht dabei verloren.
- Wird das Deck aus dem Fenster eines Agenten gestartet, erbt es dessen
  `CLAUDE_CONFIG_DIR`. Zeigt der in den Ordner eines weiteren Kontos, übernimmt das Deck
  ihn nicht (Zeile im Log), sonst hielte es dieses Konto für das Hauptkonto.
- **Agenten auf einem Server** nutzen dieselben Konten mit eigenen Anmeldungen, siehe
  „Agenten auf einem Server“.
- **Einzelne Agenten in WSL** bei Windows als Vorgabe sind auf das Hauptkonto festgelegt;
  sie ziehen nie um, und ihr Kontomenü fehlt.
- **Agenten in WSL:** nur das Hauptkonto. Junctions und das Setzen von
  `CLAUDE_CONFIG_DIR` im Startskript sind der Windows-Weg; mit `agent_env` = `wsl` lehnen
  die Konto-Befehle mit einem Satz ab, die Ansicht trägt keine Konten, und Einträge in
  `accounts` bleiben unbeachtet liegen.

## Arbeiter ohne Fenster (`deck-worker`)

Ein Arbeiter ist ein eigener `claude -p` für einen Arbeitsstrang, unabhängig vom Chat, der
ihn startet, und keine Kachel. Sein Konto wechselt er ohne Neustart: der Aufseher hängt
die Junction `slots\<name>` auf einen anderen Kontoordner um (ab 90 % in 5 Stunden oder
Woche, höchstens einmal in 10 Minuten, nur wenn ein Konto Luft hat).

Lange Arbeit gehört in einen Arbeiter, Unteragenten sind für kurze Aufgaben: sie hängen am
Chat, enden mit ihm und unterbrechen beim Umzug.

```
deck-worker start rust-a --cwd C:\Repos\wt\4500-deck --prompt-file auftrag.md --model sonnet -- --permission-mode acceptEdits
deck-worker wait rust-a --timeout 3600     # Ergebnistext; Exit 0 = fertig, 1 = gescheitert, 2 = gestoppt, 124 = Zeit um
deck-worker list --json                    # alle Arbeiter, räumt verwaiste auf
deck-worker status rust-a                  # eine Zeile: Zustand, Konto, Neustarts, Wechsel, letztes Ereignis
deck-worker switch rust-a --to a2          # von Hand umhängen (ohne --to: bestes Konto)
deck-worker send rust-a --prompt "Noch die Tests"   # weitere Nachricht, solange er läuft
deck-worker stop rust-a                    # Aufseher und sein claude über PID + Startzeit
deck-worker resume rust-a                  # gestoppt oder gescheitert: in derselben Sitzung weiter
deck-worker resume --lost                  # alle, deren Aufseher starb (Abmelden, Neustart)
deck-worker start rust-b … --after rust-a --priority 5   # erst nach rust-a, vor anderen Wartenden
deck-worker limit                          # Grenzen zeigen
deck-worker limit --account main --week 70 --until 2027-01-04T00:00+01:00
deck-worker limit --max 6 --per-account 3
```

**Schlange.** Höchstens 8 Arbeiter laufen zugleich (`--max`), der Rest steht auf `queued`;
`list` nennt, worauf er wartet. Zuerst kommt angefangene Arbeit, dann die höhere
`--priority`, dann wer länger wartet. Wer auf ein Konto wartet (`waiting`), belegt keinen
Platz. `--after a,b` wartet, bis diese Arbeiter `done` sind; ein gescheiterter oder
gestoppter Vorgänger hält auf, bis er fortgesetzt und fertig ist. Einen Verteiler gibt es
nicht: jeder Aufseher fragt selbst, alle unter derselben Sperre (`workers\.lock`), und wählt
sein Konto mit Blick auf die anderen: erst Konten mit weniger als 4 Arbeitern
(`--per-account`), darunter das, dessen Woche zuerst endet. `--account` gilt nur für den ersten
Start; fortgesetzt wählt auch dieser Arbeiter nach den Grenzen.

`start` kehrt sofort zurück. Der Aufseher läuft losgelöst (eigene Prozessgruppe, keine
Konsole, nach Möglichkeit außerhalb des Job-Objekts); `taskkill /F /T` auf den Aufrufer
trifft ihn nicht. Er startet claude mit `CLAUDE_CONFIG_DIR` = Slot, ohne `AGENT_SLOT`,
Herkunftsmarke und geerbte Claude-Variablen. Endet claude ohne sauberes Ergebnis (Absturz,
Limit, Fehler der API), setzt er mit `--resume <sitzung>` fort, höchstens dreimal in 10
Minuten. Hat kein Konto Luft, steht er auf `waiting` und schläft bis zum nächsten Reset
(höchstens 30 Minuten am Stück).

Am Limit läuft ein Arbeiter nicht bis 100 %: ist sein Konto ab 90 % fällig und hat kein
anderes Luft, lässt er die laufende Antwort zu Ende laufen, schickt aber nichts Neues
(Ereignis `hold`), beendet claude danach und wartet auf den Reset; dann setzt er dieselbe
Sitzung fort. Ein leeres `success`-Ergebnis zählt nicht als fertig, wenn der Prozess
vorher ein volles Fenster meldete (`rate_limit` mit 100 % oder mehr) oder das Konto fällig
ist: so endet claude, wenn am Limit seine Hintergrund-Unteragenten sterben.

`send` geht auch mitten in einer Antwort. Claude liest die Nachricht dann entweder noch in
dieser Runde oder beginnt danach eine eigene; der Aufseher wartet darum nach dem Ergebnis 5 s
auf deren `init`, bevor er stdin schließt. Kommt eine erst an, wenn claude schon endet, setzt
er die Sitzung mit ihr fort (Ereignis `late_message`).

Wochengrenze je Konto: `deck-worker limit --account <id> --week <prozent>`. Ab diesem
Wochenstand startet kein Arbeiter auf dem Konto und wechselt keiner dorthin; wer dort läuft,
wechselt weg oder wartet. `0` sperrt das Konto für Arbeiter, mit `--until` nur bis dahin;
danach und ohne Eintrag gilt 90 %. Wer schon auf `waiting` schläft, sieht eine Änderung erst
beim Aufwachen (höchstens 30 Minuten). Chats mit Fenster beachten die Grenze nicht. Die
Grenzen liegen in `worker_limits.json`; solange die Datei keine Wochengrenze nennt, gilt der
frühere Eintrag `worker_week_limit` aus `deck_settings.json`.

**Auf dem Server** (Remote-Modus) gibt es dasselbe `deck-worker`, im PATH jedes Chats dort
(`deck-server worker`, `deck-hooks/src/server/workers.rs`; der Ablauf ist derselbe Code,
`crates/deck-workers`). Der Arbeiter läuft auf dem Server weiter, wenn der Laptop aus ist oder
sein Chat endet. Unterschiede:

- Statt der Junction ist der Slot ein symbolischer Link, umgehängt mit `rename`. Claude Code
  liest die Anmeldung auch unter Linux bei jeder Anfrage neu (gemessen mit 2.1.358).
- Konten sind die des Laptops, soweit sie auf dem Server angemeldet sind. Verbrauch und Grenzen
  schickt der Laptop beim Verbinden und bei jeder Änderung; ist er aus, zählen die Antworten
  dort. `limit` zeigt die Grenzen nur, geändert werden sie auf dem Laptop. Plätze zählt jede
  Seite für sich.
- Nach einem Neustart des Servers setzt `deck-server boot` verlorene Arbeiter fort, ohne systemd
  die nächste Verbindung des Decks.
- Zu welchem Chat ein Arbeiter gehört, sagt neben der Sitzung ihr Name in `tmux`: auf dem Server
  steht er in `AGENT_DECK_SHELL`.
- Wird der Server aus den Einstellungen entfernt, laufen Arbeiter dort zu Ende.
- Codes: `WORKER_DECK_UNKNOWN` (Aufruf außerhalb eines Chats bei mehreren Decks),
  `WORKER_BUDGET_UNSAVED`, `WORKER_LOGINS_UNSAVED` (im Protokoll des Decks).

**Unter der Eingabe**, hinter dem Hinweis auf den Modus, zeigt jeder Chat, wie viele Arbeiter
und Subagents er hat. Bei leerer Eingabe klappt ↓ die Liste auf und geht durch die Subagents,
Enter öffnet einen, ↑ führt zurück und klappt zu. Ist ein Subagent offen, steht über der Eingabe
„Zurück zum Hauptchat“: Klick oder Strg+X B; Esc hielte ihn an. Eine eigene Taste dafür bindet
`~/.claude/keybindings.json` an `app:cycleDiffBase`. Das ist eine Mod von Claude Code (`resources/mod/arbeiter-zeile`),
in die App eingebaut, beim Start nach `mod\arbeiter-zeile` geschrieben und von `wt_agent.ps1`
über `CLAUDE_CODE_PLUGIN_DIRS` geladen; auf dem Server liegt sie neben den Programmen, und
`deck-server run` nennt sie. Offene Chats laden sie erst, wenn sie neu starten.
Sie zeigt nur Arbeiter, deren `owner` dieser Chat ist (wer sie gestartet oder fortgesetzt
hat), liest alle 3 Sekunden die Zustandsdateien und blendet Claudes eigene Subagent-Zeilen
aus. Bricht ein Arbeiter ab, schickt sie dem Chat eine Nachricht mit Grund und Befehl zum
Fortsetzen, einmal je Abbruch. Prüfen: `claude plugin validate` und `claude plugin test`
auf den Ordner. Tasten löst der Testlauf nicht aus, die prüft man in einem echten Chat.

Beobachten: `workers\<name>.json` und `workers\<name>.events.jsonl` (`docs/DATEIEN.md`).

- **Hauptkonto als Ziel:** Zeigt der Slot auf `~/.claude`, liest Claude Code
  `~/.claude/.claude.json` statt `~/.claude.json`. Das läuft (gemessen mit 2.1.353):
  Anmeldung und claude.ai-Konnektoren sind da, Claude Code trägt `oauthAccount` dort
  selbst ein. Es fehlen die MCP-Server aus `~/.claude.json` (`mcpServers`); ein Arbeiter,
  der einen braucht, bekommt ihn mit `-- --mcp-config <datei>`. `~/.claude.json` bleibt
  unberührt.
- **`failed`, „Aufseher lebt nicht mehr“:** der Aufseher wurde beendet (Abmelden, Neustart
  des Rechners). `list` beendet dann das claude des Arbeiters und nimmt den Slot weg;
  `deck-worker resume --lost` setzt alle so verlorenen fort, das Deck ruft es bei jedem Start
  selbst auf (`deck_services::worker::lost`).
- **`failed`, „Am Ort des Slots liegt ein echter Ordner“:** dort ist keine Junction, der
  Aufseher fasst ihn nicht an. Prüfen, dass es kein Kontoordner ist, dann von Hand weg.
- **Steht lange auf `waiting`:** alle Konten über 80 % (5 Stunden) bzw. 90 % (Woche);
  `wait_until` nennt das Aufwachen.
- Nach jedem Update von Claude Code einmal einen Wechsel probieren (`switch`): dass `-p`
  beim Kontotausch nicht nachfragt, ist gemessenes Verhalten, kein Vertrag.

## Diagnose

Protokoll: `%LOCALAPPDATA%\claude-agent-deck\agent-deck.log`, Zeiten in UTC, über 512 KB geht
es nach `agent-deck.log.1`, auch mitten im Lauf. Beim Start stehen dort Fassung und Bauzeit und
in der Zeile „Voriger Lauf“, wie der letzte endete. Tasten stehen nur da, wenn sie nicht gehen.
Erste Stellen je Fehlerbild:

| Fehlerbild | Im Log |
|---|---|
| Leiste weg, Neustart tut nichts | „Oberfläche hängt: …“ (sagt Hauptthread oder Webview), „Vorgänger-Deck … hing“ |
| Agentenfenster plötzlich zu | „… ohne das Deck beendet …“; schweigt das Log, im Ereignisprotokoll nachsehen (AppXDeploymentServer/Operational, „Application Hang pwsh.exe … was closed“) |
| Kachel steht auf „Rückfrage“, obwohl der Agent an der Eingabezeile steht | „Rückfrage A2 abgelehnt (ohne Hook, aus dem Transcript)“ fehlt: dann stand im Transcript nach der Rückfrage weder Ablehnung noch Abbruch noch Compact, oder die Meldung trug noch kein `transcript` (Hook einer älteren Fassung). Gemessen 24.11.2026 (2.1.331, WSL): Rückfrage 0,2 s nach dem Werkzeugaufruf (`PermissionRequest`, vorher 6,2 s über `Notification`), Ablehnung 0,2 s nach Esc im Transcript |
| Agent startet unter dem falschen Konto, zieht nicht um, ein Konto bleibt „nicht angemeldet“ | Zeilen mit „Konto“ bzw. „zieht von … um“ und „Umzug auf … wartet, <Grund>“ (oben, „Mehrere Konten“); welches Konto ein Slot hat, steht in `slot_account.json`. Fehlt die Zeile „wartet“, läuft schon ein Umzug oder der Slot pausiert nach einem gescheiterten Versuch (60 s) |
| Kachel bleibt blau, obwohl der Chat mit „You've hit your … limit“ steht | „Antwort endete mit einem API-Fehler …“ fehlt: dann trug die Meldung kein `transcript`, das Ende des Transcripts war keine Fehlermeldung der API, oder nach ihr kam noch eine Meldung (Unteragent, neue Frage) |
| Kacheln ohne Lagebild oder Titel, oder das Deck startet laufend `claude`-Prozesse | „Lagebild: claude-Aufruf gescheitert (<Grund>) …“ steht beim ersten Fehlschlag, „Lagebild: claude antwortet wieder (nach n Fehlschlägen)“ bei der Erholung. Dazwischen ruht jede betroffene Session mit wachsender Pause (`try_fails` in `summaries\<session>.json`). Der Aufruf läuft unter dem Standardkonto; ist das voll oder abgemeldet, unter dem ersten nutzbaren (`AccountsInput::service_account`) |
| Agent ging auf oder zu | „Agent A2: wird geöffnet“, „Agent A2 läuft (pid …, 1.8 s nach dem Öffnen)“, „Agent A2: wird geschlossen“, „Agent A2 beendet (vom Deck geschlossen)“, beim Start „Agenten beim Start: …“; ein Ende ohne das Deck steht in der Zeile von `crash_resume` |
| Nach dem Neustart des Rechners fehlen Chats oder kommen doppelt | „Neue Sitzung von Windows …“ bzw. „Keine neue Sitzung …“ mit den Gründen je Chat („nicht: …“); fehlt die Zeile „Sitzung von Windows“, war `restore.json` leer. „Sitzungsende gemeldet“ fehlt = Windows hat die Meldung nicht geschickt, dann zählt die Frist (oben, „Chats nach einem Neustart“) |
| Neuer Agent braucht wieder Sekunden, Fenster blitzt beim Nichtstun auf (nur mit einer Erweiterung, die den Reserve-Agenten will) | „Reserve-Agent …“: bereit nach / übernommen / beendet: Grund. Ausgetauscht wird eine alte nur, solange jemand am Rechner ist (letzte Eingabe vor weniger als 30 Minuten); „nicht angelegt, es war nicht mehr ruhig“ und „Eingabe während des Anlegens“ = der Schutz vor verlorenen Tasten hat gegriffen; „unfertig vom letzten Lauf“ = das vorige Deck endete mitten im Anlegen (Update, Absturz), seine halbe Reserve wird beendet; „zeigte sich n-mal wieder“ = Windows Terminal hat das versteckte Fenster mehrmals gezeigt (einmal ist normal und steht nicht da) (`app/src-tauri/src/terminal/wt_reserve.rs`) |

### Hängendes Deck (11.11.2026)

Ein Deck, das lebt, aber nichts zeigt, blockiert jeden Neustart: die
Einzelinstanz-Sperre reicht das Signal an die tote Instanz weiter. Der Herzschlag merkt
das nicht, ihn schreibt der Poll-Thread. Darum `ui_watch` (Hauptthread und Seite des
sichtbaren Fensters, `ui-alive.json`, Selbst-Neustart nach 60 s) und `instance_guard`
(ein neuer Start beendet eine hängende Instanz). Ein offenes Menü hält den Hauptthread
ebenfalls an, zählt aber als lebend, solange es auf Windows antwortet
(`deck_win::window::menu_answers`).

### Store-Update beendet alle Agenten (15.11.2026, 04:28)

Ein Store-Update von PowerShell beendet jede `pwsh.exe` und damit jeden Agenten. Abhilfe
am Rechner: automatische Store-Updates per Richtlinie aus
(`HKLM\SOFTWARE\Policies\Microsoft\WindowsStore`, `AutoDownload` = 2). Diese Ausgabe
zieht PowerShell und Windows Terminal nicht selbst nach; das liegt in einer eigenen
Ausgabe, angebunden über `extension.rs`.

Stirbt eine Pane-Shell, ohne dass das Deck sie schloss, steht das im Log, und war seit
15 s niemand an Maus oder Tastatur, setzt das Deck die Session mit `claude --resume` fort,
mit einem Anstoß, wenn sie gerade arbeitete (`deck_core::crash_resume`, App:
`crash_resume.rs`).

## Messstand für Fensterabläufe

`tools/probe/README.md`: Windows-Test-VM unter KVM, Attrappen-Agenten, Ereignisprotokoll
(WinEvent-Hook) und Video von außen (QEMU-VNC), Kennzahlen je Ablauf (neuer Agent,
schließen, Fokuswechsel, alle holen/verstecken, umordnen, neue Auflösung), auch unter
Last. Ergebnisse und Vorher/Nachher-Videos in `docs/messung/`. Für die Befehle der
Oberfläche öffnet das Deck mit `AGENT_DECK_DEVTOOLS_PORT=<port>` den DevTools-Port der
WebView2 (nur im Messstand gesetzt).

Ändert ein Monitor Auflösung oder Skalierung, kachelt das Deck die Blöcke neu (Log:
„Anzeige geändert …“).

Kommt ein Monitor dazu oder fällt einer weg (KVM, Dock, Aufwachen), wartet das Deck, bis die
Monitore 2 s lang gleich bleiben, und legt dann die Chats (`deck_core::screen_memory`,
`wt_screens.rs`; Log: „Monitore gewechselt …“): auf einem bekannten Monitorsatz jeden an
seinen Platz von damals, sonst als Raster auf das, was übrig ist. Weggelegte und vorher
minimierte bleiben weg; lag vor dem Wechsel ein anderes Fenster über den Chats, werden sie
nicht nach vorn geholt. Ein nie gesehener Satz mit mehr Monitoren bleibt unangetastet, bis
man die Fenster dort einmal selbst gelegt hat. Die Plätze stehen in `screen_places.json`.

## Hell/Dunkel

Einstellung `appearance` (`docs/DATEIEN.md`). Im Log steht jede Änderung der Einstellung
(`Hell/Dunkel: sun (Zeitzone Mitteleuropa)`) und bei Sonnenstand jedes Umschalten von
Windows mit Ziel und nächstem Wechsel in UTC (`Hell/Dunkel nach Sonnenstand (Zeitzone
Mitteleuropa): Windows auf dunkel,
nächster Wechsel 2026-11-18 06:50:12Z`), ein Fehler beim ersten Mal und bei der Erholung.

- **Sonnenstand:** NOAA-Näherung aus dem früheren Skript (`deck_core::sun`), genau auf
  2 min um die Sonnenwenden, bis 3 min dazwischen. Der Ort kommt grob aus der Zeitzone
  von Windows (`deck_win::time_zone::current`, Tabelle Zeitzonen-Schlüssel → Ort in
  `deck_core::sun_zone`; unbekannte Zone: Längengrad aus dem UTC-Abstand, Breite 45°).
  Innerhalb einer Zone verschiebt sich der Sonnenuntergang um höchstens eine halbe
  Stunde, eine Ortsfrage wäre das nicht wert. Geschaltet werden
  `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize`
  `AppsUseLightTheme` und `SystemUsesLightTheme` (nur wenn einer abweicht), dann
  `WM_SETTINGCHANGE` „ImmersiveColorSet“ an alle Fenster (5 s, hängende übersprungen).
  Nachgesehen wird beim Start, nach dem Aufwachen (`PowerRegisterSuspendResumeNotification`),
  bei einer Änderung der Einstellung und vom Takt kurz nach dem nächsten Wechsel
  (höchstens alle 10 min). Der Takt schaltet nur, wenn die Sonne seit dem letzten Blick
  auf- oder untergegangen ist: wer von Hand umstellt, behält das bis zum nächsten Wechsel.
- **Fest hell oder dunkel:** Windows bleibt unberührt. Neue Agentenfenster gehen mit
  `--colorScheme` auf. Offene behalten ihr Schema bis zum nächsten Start: Windows
  Terminal stellt das Schema eines laufenden Fensters von außen nicht um, und das Profil
  im Fragment (bzw. in der `settings.json` des Besitzers) für alle Fenster umzuschreiben
  hieße, fremde Dateien bei jedem Umschalten anzufassen. Das Schema muss so heißen wie im
  Profil (`papier-ebenen`, `papier-ebenen-nacht`); ein eigenes Profil mit anderen Namen
  bekommt dann das Paar des Profils.
- **Deinstallieren:** nichts zurückzustellen, Windows bleibt im letzten Stand.

## Neue Agenten öffnen

Jeder Klick auf ＋ (oder Strg+Alt+N) startet sofort; gelegt wird unter dem Vorhang
(`wt_open.rs`, `deck_core::open_batch`). Klickt jemand schnell hintereinander, nimmt ein
Vorhang alle Klicks an, die kommen, solange er steht (höchstens 4 s ab dem ersten), und
legt den Block einmal, wenn alle Fenster da sind: die schon offenen in ihrer Lage, die
neuen in Klickreihenfolge dahinter. Kommt ein Klick, während schon gelegt wird oder Ringe
nachziehen, bleibt der Vorhang für eine weitere Runde stehen, statt kurz zu lüften
(`under_curtain_rounds`). Ist alles gelegt, bleibt er bis 0,45 s nach dem letzten Klick
stehen (`open_batch::FOLLOW_S`): so kommt ein zweiter Klick nach einer schnell
übernommenen Reserve noch darunter. Ein Agent, dessen Fenster länger braucht, wartet auf
niemanden. Die Tastatur bekommt der zuletzt angeklickte. Im Log steht dann „Neue
Agenten A3, A4, A5 unter einem Vorhang geöffnet (2.4 s, 2 Runden)“; kam ein Fenster nicht
binnen 5 s, „Neue Agenten ohne Fenster nach … s“.

Schließen (`wt_close.rs`) versteckt das Fenster sofort und legt die übrigen unter dem
Vorhang zusammen; die Shell beendet danach ein eigener Arbeiter (`wt-close`), denn
`taskkill /T` braucht rund 750 ms. Geht das Beenden nicht, kommt das Fenster wieder. Wer
schließt, solange der Vorhang steht oder bis 0,45 s nach dem letzten Klick, kommt unter
denselben („Agenten … unter einem Vorhang geschlossen“).

Aufträge des Arbeiter-Threads (Nachkacheln, Umsortieren, Schließen) entscheiden erst,
wenn sie laufen, wen sie kacheln (`deck_core::arrange::tile_set`): alles, was dann im
Block offen steht, ohne die weggelegten. Gemessen mit `tools/probe`, Abläufe `burst*`
und `*-open` (`tools/probe/README.md`).

## Agent vorn geschlossen

Windows aktiviert nach dem Schließen das zuletzt benutzte Fenster, nicht das nächste in der
Z-Ordnung. „Alle nach vorn“ aktiviert keinen Agenten: danach kam beim Schließen ein
bildschirmfüllendes fremdes Fenster vor alle übrigen. `focus_heir` gibt die Tastatur darum dem
nächsten frei liegenden Agenten, beim Schließen über die Kachel vor dem Verstecken, sonst
(Strg+Shift+W, Fensterkreuz) gleich danach (in der VM meist 20 bis 30 ms). Log: „Agent vorn geschlossen: …“.
Das gilt auch, wenn der Agent erst Sekundenbruchteile vorn war (Klick hinein, gleich Alt+F4),
und wenn Windows zuerst kurz ein Fenster des Decks aktiviert (Fenster der freien Kachel). Nichts
erbt ein Fenster, das das Deck selbst versteckt hat (Reserve, Ablage, Umzug):
`deck_win::hidden::hidden_by_us`, dort gibt das Deck den Fokus selbst zurück.

## Reserve-Agent

Der Kern kann einen Agenten versteckt vorwärmen, damit ein neuer (＋, Strg+Alt+N) sofort
da ist (`deck_core::reserve`, `wt_reserve.rs`). Die Team-Ausgabe schaltet ihn nie ein und
zeigt keinen Schalter; eine Erweiterung bittet darum (`DeckExtension::reserve_agent`).

Windows Terminal öffnet jedes Fenster aktiv. Damit niemand in die Reserve tippt, legt das
Deck sie nur an, wenn seit 60 s weder Taste noch Maus kam und kein Terminal vorn ist
(Windows Terminal, Konsole, mintty, ConEmu), fragt das direkt vor dem Start noch einmal,
gibt den Fokus gleich nach dem Verstecken zurück und verwirft die Reserve, wenn während
des Anlegens doch eine Eingabe kam (24.11.2026; vorher reichten 5 s Ruhe, und Getipptes
landete im versteckten Agenten). Bei Agenten in WSL startet die Reserve wie jeder Agent
über `deck-wsl.exe` in der eingestellten Distro.

## Standby-Ablage

Immer an (seit 09.12.2026; der alte Schalter `standby_shelf` zählt nicht mehr). Ein
Agentenfenster lässt sich am Griff oben oder per
Taste an den linken Rand (Langläufer) oder den rechten (Brachliegende) weglegen
(`docs/DESIGN.md`, „Standby-Ablage“; Dateien und Tasten in `docs/DATEIEN.md`). Zurück
kommt es per Doppelklick auf Marke oder Karte und per Taste als letzte Kachel seines
Blocks, beim Ziehen an den Platz, an dem es losgelassen wird. Die Marken fahren erst aus,
wenn der Zeiger 0,4 s am Rand ruht (`deck_core::standby_hover::DWELL_S`), oder bei einem
Klick auf eine Marke.

Ein weggelegtes Fenster ist versteckt (`SW_HIDE`), der Agent läuft weiter. Es steht nicht
mehr als Kachel im Deck, sondern als Marke am Rand, und das Raster rückt ohne es zusammen:
der Host kachelt keinen Slot aus `standby.json`. Für die Vorschau neben der Karte und
beim Ziehen zeigt das Deck das Fenster kurz außerhalb aller Monitore, weil die DWM von
einem versteckten Fenster kein Live-Bild liefert.

**Fenster verschwunden?** Doppelklick auf seine Marke am Rand oder `ctrl+alt+up` holt den
zuletzt Weggelegten zurück. Stürzt das Deck mitten im Ziehen oder in der Vorschau ab, räumt der nächste
Start auf: ein geparktes Fenster wird wieder versteckt, ein nicht geparktes gekachelt.

Zieht ein weggelegter Chat gerade auf ein anderes Konto um (sein Fenster geht neu auf),
lehnt die Ablage Zurückholen und Ziehen ab („zieht gerade auf ein anderes Konto um“). Ob
das neue Fenster versteckt wird, entscheidet der Stand der Ablage im Moment, in dem es
aufgeht, nicht der beim Beginn des Umzugs (`wt_restart.rs`, `follow_parking`). Windows
Terminal zeigt ein neues Fenster beim Aufgehen mehr als einmal: das Deck sieht nach dem
Verstecken noch 1,5 s nach und versteckt es wieder (Log „zeigte das neue Fenster noch
n-mal“); so auch beim Wiederherstellen nach einem Neustart.

Im Log beginnen alle Zeilen dazu mit „Ablage“: der Bestand beim Start („Ablage aktiv:
links […], rechts […]“), jedes Weglegen und Zurückholen mit Slot und Seite bzw. Platz
(„zurück im Raster (hinten, Platz 4)“), ein Doppelklick, ein abgebrochenes Ziehen, ein
Fenster, das zum Zurückholen fehlt, ein Fehler beim Speichern.

Von Hand durchspielen im Messstand: `tools/probe/guest/standby.ps1` (Schritte und Fotos
stehen im Kopf des Skripts).

## Chats nach einem Neustart des Rechners

Immer an. Das Deck hält in `restore.json` fest, welche Chats offen sind (Block, Platz,
Seite der Ablage, Konto, Session; `docs/DATEIEN.md`). Startet es nach einem Neustart oder
nach Herunterfahren und Einschalten, öffnet es diese Chats wieder mit `claude --resume`:
im selben Block und in derselben Reihenfolge, möglichst unter dem alten Slot-Namen, unter
ihrem Konto, Weggelegte gleich wieder versteckt auf ihrer Seite. Wer mitten in der Arbeit
war (oder auf eine Rückfrage wartete), bekommt einen Anstoß, die übrigen nur das Fenster.
Auch nach Stromausfall oder Absturz von Windows (`deck_core::restore_plan`).

- **Nicht zurück** kommt, was über die Kachel geschlossen wurde, und was einzeln per
  Fensterkreuz zuging, während jemand am Rechner war, wenn das länger als 45 s vor dem
  Absturz bzw. 15 s vor dem Herunterfahren war. Gehen mehrere Fenster im selben Takt zu
  (so schließt Windows sie, nicht der Nutzer) oder stirbt eine Shell, ohne dass sie
  fortgesetzt wird (niemand am Rechner, aber kein Gespräch, Block weg, zu oft), bleibt der
  Chat bis zum nächsten Start im Abbild (`kept`); so kommen auch frische Chats nach einem
  nächtlichen Update zurück.
- **Herunterfahren:** Windows meldet das Sitzungsende (`WM_QUERYENDSESSION`, eigenes
  verstecktes Fenster, `deck_win::session`). Ab da friert das Abbild ein, und
  `crash_resume` setzt nichts fort: die Fenster schließt Windows, nicht der Nutzer.
  Windows Terminal geht dabei oft vor der Meldung ans Deck zu (in der VM in derselben
  Sekunde); schon eingeplante Fortsetzungen warten darum, bis die Sitzung doch
  weiterläuft. Hält ein anderes Programm das Herunterfahren auf, kann die Meldung Minuten
  später kommen: die zugleich geschlossenen Fenster stehen dann noch im Abbild (oben).
  Eingefroren taut das Abbild nach 120 s nur auf, wenn wieder ein Agent lebt, und wer
  während des Einfrierens starb, bleibt gemerkt, auch nach „Abbrechen“. Ein Umzug auf ein
  anderes Konto beginnt in dieser Zeit nicht, und ein laufender versucht es nicht noch einmal.
  In der VM gemessen (06.12.2026, `tools/probe/guest/blocker.ps1`): auch wenn ein Programm
  das Herunterfahren aufhält, sind Konsolen, Terminals und Deck nach gut einer Sekunde zu;
  Windows bricht nach 60 s ohne Klick auf „Trotzdem herunterfahren“ ab. Das Abbild bleibt
  dann eingefroren, und ein Deck, das in derselben Sitzung wieder startet, öffnet diese
  Chats wieder (Selbstgeschlossene nicht).
- **Ruhig:** ein Fenster nach dem anderen (erstes nach 4 s, dann je 1,5 s nach dem
  Aufgehen des vorigen), unter dem Vorhang. Kommt eines nicht, wartet die Reihe 60 s und
  versucht es später ein zweites Mal; kommt das erste Fenster in der Zwischenzeit doch
  noch, gilt es als wiederhergestellt, ein zweites geht nicht auf. Ein Start, den Windows
  Terminal gar nicht annahm, hält die Reihe nicht auf. Die Fristen hier und beim
  Fortsetzen nach Absturz laufen auf einer Uhr ohne Sprünge (`deck_core::steady`):
  stellt Windows nach der Anmeldung die Uhr vor, gilt kein Fenster vorzeitig als
  ausgeblieben.
- **Namen:** solange ein Chat wartet (Wiederherstellen oder Fortsetzen nach Absturz), ist
  sein Slot-Name vergeben (`WtHost::set_held`); ein neuer Agent (＋, Reserve) bekommt einen
  Namen dahinter. Geht ein Chat doch unter anderem Namen auf (Log „Name vergeben, geht als
  … auf“), ziehen Konto und Abbild-Eintrag mit, und eine Session steht im Abbild nie bei
  zwei Slots.
- **Schon offen:** hat Windows Terminal (oder Windows) ein Fenster selbst wiederhergestellt
  und meldet sich seine Shell unter dem Slot-Namen, bevor das Deck es öffnet, gilt der Chat
  als wiederhergestellt (Log „… war schon offen“); ein Weggelegter wird dann versteckt.
  Kommt das Fenster von Windows Terminal erst nach dem eigenen Start, stehen beide offen.
- **Gescheitertes Fortsetzen** (claude endet sofort, etwa weil die Session fehlt): die
  Kachel sagt „Fortsetzen gescheitert“, bis wieder etwas kommt; kein zweiter Versuch.
- **Nur das Deck neu gestartet:** lebende Fenster bleiben, wie sie sind; Chats, deren
  Shell in dieser Sitzung starb, bleiben zu.
- **WSL und Windows:** jeder Chat kommt in der Umgebung zurück, in der er lief. Gibt es
  sie nicht mehr (Distro oder `claude` weg), bleibt er zu, Grund „Umgebung fehlt“.
- **Ordner:** ein Chat geht in dem Ordner wieder auf, in dem seine Session startete, auch
  wenn Claude inzwischen woanders arbeitet (etwa in einem worktree): Projektregeln und
  Projekt-Gedächtnis hängen daran. Erkannt am Projektordner des Transcripts
  (`projects\<Ordnername>\…`), den das Deck gegen den Startordner des Fensters, den
  gemerkten und den gemeldeten samt Elternordnern prüft (`deck_core::start_dir`); ohne
  Treffer (WSL) gilt der Ordner, mit dem das Deck das Fenster öffnete, sonst der zuerst
  gemeldete. Ebenso beim Fortsetzen nach Absturz und beim Umzug auf ein anderes Konto.

Im Log: „Sitzung von Windows: Start …, Anmeldung … (Abbild von …)“, dann „Neue Sitzung von
Windows seit dem letzten Lauf: n Chats werden wiederhergestellt (…)“ samt übersprungenen
mit Grund, je Chat „B4 wiederhergestellt (Session …, vorher B4)“ oder „nicht
wiederhergestellt: …“. Beim Herunterfahren „Sitzungsende gemeldet: Abbild mit n Chats
eingefroren“ und „Sitzungsende: … beendet, bleiben für das Wiederherstellen gemerkt“.

## Im Betrieb noch zu prüfen

Nur gegen Attrappen getestet:

- Hell/Dunkel echt: Sonnenstand schaltet Windows um (und nach dem Aufwachen); fest dunkel bei hellem Windows: Panel, Dialoge,
  Fensterrand und ein neuer Agent dunkel, offene Agenten erst nach Neustart.

- Strg+< springt zum Wartenden, Klick auf eine Karte holt das richtige Terminal, ＋ legt
  einen Agenten an.
- Rechtsklick auf ＋ (15.12.2026 nur gegen Attrappen und echte Transcripts lesend): Menü
  geht an der Maus auf und hält das Panel offen; „Letzte Sessions“ setzt in der vorhandenen
  Reihe fort (WSL und Windows); „Anderer Ordner …“ zeigt den Dialog vor dem Panel. Das Menü
  geht sofort auf (Transcripts liest ein Hintergrund-Thread alle 30 s).
- Agenten in beiden Umgebungen (23.12.2026 nur gegen Attrappen): „Neue Windows-Session“ aus
  einem Deck mit WSL-Agenten meldet Status, Titel und Modell; Claude in Chrome geht dort;
  „Letzte Sessions“ rollt bei 50 Einträgen; Neustart des Decks und von Windows bringt beide
  Sorten dorthin zurück, wo sie liefen.
- Installation aus dem Paket auf einem frischen Rechner (Server 2025, nur PowerShell 5.1):
  Windows-Suche findet „Agent Deck“, das Terminal lädt das Fragment.
- Papier-Look und Deinstallation auf einem frischen Rechner (17.11.2026 nur gegen
  Attrappen): Schrift ohne Neuanmeldung im Terminal, Shader greift, Theme `custom:papier`
  in den Deck-Agenten, die frühere Infozeile hinter der des Decks (Git Bash), „Apps“ ›
  Deinstallieren aus dem eigenen Fenster samt Rückfrage und Enter am Ende, eine geladene
  Schrift verschwindet nach dem nächsten Anmelden.
- `crash_resume` bei einem echten Absturz.
- Chats nach einem Neustart (06.12.2026 in der VM mit der Attrappe geprüft: `shutdown /r`,
  `shutdown /s`, hartes Ausschalten, nur das Deck neu gestartet, über Kachel und Alt+F4
  geschlossen; `tools/probe/guest/restore.ps1`): mit echtem Claude, auf echter Hardware mit
  Schnellstart von Windows und Ruhezustand, nach einem Windows-Update, mit Agenten in WSL.
- Mehrere Konten im echten Deck (27.11.2026 der Mechanismus von Hand geprüft: zweiter
  Ordner mit Verknüpfungen, `claude auth login` darin, `--resume` unter dem anderen Konto;
  das Deck selbst nur gegen Attrappen und mit echten Junctions in einem Wegwerf-Ordner):
  „Konto hinzufügen“ samt Anmeldefenster, Umzug eines Agenten unter dem Vorhang (bleibt
  das Fenster an seinem Platz, schließt das alte rechtzeitig), Statuszeile mit Kontoname,
  Usage je Konto, Entfernen eines Kontos.
- Agenten in WSL mit angemeldetem Claude (24.11.2026 nur mit einer claude-Attrappe in der
  Distro und mit nachgestellten Hook-Aufrufen geprüft): echte Hook-Ereignisse samt
  Notification, Auto-Compact und Shift+Tab an die TUI, Ticket-Prompt mit Marker unter
  `/mnt/c/…`, Zusammenfassung mit dem `claude` der Distro, Usage aus deren
  `.credentials.json`, worktree-Aufräumen per git in der Distro.
- Ob `live.json` `cwd` bei Agenten im `wt/`-Ordner den worktree trägt.
- Reserve-Agent mit echtem Claude (20.11.2026 nur in der VM ohne Claude geprüft: anlegen
  unter dem Vorhang, verstecken, Fokus zurück, Übernahme in 0,1 bis 0,5 s, Neustart des
  Decks übersteht die Reserve): ob Claudes Oberfläche nach dem Größenwechsel beim
  Übernehmen sauber neu zeichnet; Reserve in WSL.
- Prozesse geschlossener Chats echt beenden (startet node/pwsh/cmd versteckt):
  `cargo test -p deck-services --test orphans_real -- --ignored --nocapture`.
- worktree-Aufräumen mit einem echten PR (die git-Abfragen am 15.12.2026 an einem
  Wegwerf-Repo mit Squash-Merge geprüft, der Dienst selbst nur gegen eine Attrappe):
  Ticket zuweisen, PR mergen, Agent schließen; spätestens nach einigen Minuten steht
  „worktrees: … entfernt“ im Protokoll.

## Offen

- **Taskleisten-Abzeichen:** der dringlichste Status als Overlay auf dem Agenten-Knopf
  (`ITaskbarList3::SetOverlayIcon`, wirkt auch auf fremde Fenster, gemessen 09.11.2026).
