# Schnittstelle Oberfläche ↔ Rust

Die Typen stammen aus `crates/deck-core/src/view.rs` und liegen erzeugt in
`app/src/bindings/`. Diese Datei legt fest, welche Fenster es gibt, welche Ereignisse
Rust schickt und welche Befehle die Oberfläche aufruft. Beide Seiten halten sich daran;
wer etwas ändert, ändert es hier zuerst.

## Fenster

Alle Fenster laden dieselbe Seite (`index.html`) und wählen ihre Ansicht über den Hash
(`app/src/start.tsx`). Ein Hash, den der Kern nicht kennt, gehört zu einer Erweiterung
(unten), sonst zeigt die Seite das Panel.

| Label | Hash | Inhalt | Eigenschaften |
|---|---|---|---|
| `panel` | `#/panel` | das Deck: Blöcke, Karten, untere Leiste | rahmenlos, deckend und auf seine Form zugeschnitten, immer oben, nicht in der Taskleiste |
| `handle` | `#/handle` | der Griff (Kapsel) im eingeklappten Zustand | rahmenlos, transparent, immer oben, klein |
| `tooltip` | `#/tooltip` | Hover-Tooltip einer Karte | rahmenlos, transparent, immer oben, nie aktiv |
| `accounts` | `#/accounts` | Kontenliste der Leiste (unten, „Kontenliste“) | rahmenlos, transparent, immer oben; nimmt als einzige Überlagerung den Tastaturfokus, aber nur nach einem Klick auf den Kontoknopf |
| `settings` | `#/settings` | Einstellungen | normales Fenster mit dunkler Titelleiste |
| `ticket` | `#/ticket` | Dialog „Ticket zuweisen“ (Kontextmenü einer Karte) | normales Fenster, klein, immer oben |
| `standby` | `#/standby` | Bühne der Standby-Ablage: Marken an den Kanten, Info-Karte, Griff, freier Platz und Umriss beim Ziehen | rahmenlos, transparent, immer oben, deckt die ganze Arbeitsfläche des Monitors mit den Agentenfenstern |
| `costs` | `#/costs` | Kostenfenster: Tokenkosten je Ticket (unten, „Kostenfenster“) | rahmenlos, transparent, nie aktiv, nicht immer oben, nicht in der Taskleiste; in der freien Kachel direkt hinter dem vordersten Agentenfenster, per Kostentaste mitten auf dem Monitor unter dem Zeiger |
| `dictation` | `#/dictation` | Anzeige beim Diktieren mit ORPHEUS (unten, „Diktieren“) | rahmenlos, transparent, nie aktiv, klickt durch, nicht immer oben; direkt über dem Agenten, in den diktiert wird |

Das Panel misst seinen natürlichen Inhalt und meldet ihn mit `panel_content_size`; Rust
setzt daraufhin die Fenstergröße. Ein- und Ausklappen entscheidet Rust (Zeigerposition)
und meldet es mit `deck://dock`.

Alle Fenster teilen sich einen Seitenprozess der WebView2 (`--process-per-site` in
`ui_windows.rs`): rund 27 MB je Fenster weniger. Stürzt er ab, startet `ui_watch` das Deck neu.

Das Panel-Fenster ist deckend: eine durchsichtige WebView2 glättet Schrift nur in
Graustufen, ClearType braucht deckenden Grund (und keine Ebene mit `position: fixed`,
`transform` oder `will-change` um die Schrift). Runde Ecken, Randlinie, Schatten und das
Gleiten zeichnet darum Rust (`panel_skin.rs`, `deck_core::panel_skin`): das Fenster ist auf
das Innere des Panels zugeschnitten, ein Bildfenster direkt darunter zeigt Form und
Schatten. Beim Gleiten wandert nur diese Form, die Seite steht still. Im Browser (Mock)
zeichnet und gleitet weiter die Seite.

## Ereignisse (Rust → Oberfläche)

| Name | Nutzlast | Wann |
|---|---|---|
| `deck://view` | `DeckView` | bei jeder Änderung (Poll-Takt 400 ms, nur wenn sich etwas geändert hat) |
| `deck://dock` | `DockView` | Ein-/Ausklappen, Kantenwechsel |
| `deck://tooltip` | `TooltipView` | Tooltip zeigen bzw. Zusammenfassung nachgeliefert |
| `deck://tooltip-hide` | – | Tooltip ausblenden; die Ansicht blendet aus, Rust verbirgt das Fenster danach (`FADE_OUT_MS`) |
| `deck://overlay-shown` | `string` (Fensterlabel `tooltip` oder `accounts`) | Rust hat das Fenster eben gezeigt: jetzt einblenden (`useOverlayPhase`) |
| `deck://account-list` | `boolean` | die Kontenliste (Fenster `accounts`) ist auf- bzw. zugegangen; an alle Fenster |
| `deck://settings` | `SettingsView` | Einstellungen haben sich geändert (auch von außen), ebenso die Kontenliste darin (Anmeldung eines Kontos durch, neue Nutzungszahlen, Agent umgezogen) |
| `deck://ticket` | `TicketView` | Ticket-Dialog für einen Slot geöffnet |
| `deck://standby` | `StandbyView` | bei jeder Änderung der Standby-Ablage (Zeiger am Rand, Karte, Griff, Ziehen, Status einer Marke) |
| `deck://ping` | `null` | alle 5 s an Panel und Griff; die Seite antwortet mit `ui_pong` (`ui_watch.rs`) |
| `deck://costs` | `CostView` | nach einem Lauf des Kostendienstes, wenn sich die Ansicht geändert hat (höchstens jede Minute, `deck_services::costs`) |
| `deck://costs-popup` | `boolean` | Kostenfenster per Kostentaste auf- (`true`) bzw. zugeklappt (`false`) |
| `deck://dictation` | `DictationState` (`contract.ts`: `phase`, `level` 0 bis 1, `polish`, `text`) | beim Diktieren: jede Phase, beim Zuhören 20-mal je Sekunde der Pegel |

Beim Start ruft jede Ansicht zusätzlich einmal den passenden `get_*`-Befehl, damit sie
nicht auf das erste Ereignis warten muss.

## Befehle (Oberfläche → Rust, `invoke`)

| Befehl | Argumente | Rückgabe | Wirkung |
|---|---|---|---|
| `get_view` | – | `DeckView` | aktueller Stand |
| `get_dock` | – | `DockView` | aktueller Andock-Zustand |
| `get_settings` | – | `SettingsView` | aktuelle Einstellungen |
| `panel_content_size` | `width`, `height` (CSS-Pixel) | – | Fenstergröße anpassen |
| `focus_slot` | `slot` | – | Agent nach vorn holen (sein Windows-Terminal-Fenster), Auswahl setzen |
| `close_slot` | `slot` | – | Agent schließen; Erweiterungen hören davon (`on_slot_released`), diese Ausgabe löscht keinen worktree |
| `create_agent` | `letter` | – | neuen Agenten im Block anlegen |
| `show_tile_menu` | `slot` | – | natives Kontextmenü an der Zeigerposition |
| `reorder_tiles` | `letter`, `slots: string[]` | – | neue Kartenreihenfolge im Block |
| `reorder_blocks` | `letters: string[]` | – | neue Blockreihenfolge |
| `hover_tile` | `slot` oder `null`, `rect` (Bildschirm-Pixel der Karte) | – | Tooltip anfordern bzw. verbergen |
| `open_usage_page` | – | – | claude.ai/settings/usage im Browser |
| `open_settings` | – | – | Einstellungsfenster zeigen |
| `set_setting` | `key` (Feldname aus `SettingsView` oder Schlüssel einer Erweiterung), `value` | `SettingsView` | sofort speichern; einen Schlüssel, den der Kern nicht kennt, bekommt die Erweiterung (`DeckExtension::set_setting`) |
| `pick_folder` | `start` (Ordner, in dem der Dialog aufgeht) | Pfad oder `null` (abgebrochen) | „Ändern…“ am Repos-Ordner: Ordner-Dialog von Windows (`deck_win::folder_pick`), modal zum fragenden Fenster; gespeichert wird danach per `set_setting` |
| `restart_panel` | – | – | „Panel neu starten“: frische Instanz mit denselben Argumenten, diese endet |
| `quit_deck` | – | – | „Beenden“ in den Einstellungen: das Deck endet (Herzschlag `exit`), die Agenten laufen in ihren Fenstern weiter; weggelegte Fenster werden vorher wieder gezeigt und die Ablage geleert |
| `show_block_menu` | `letter` | – | Rechtsklick auf den Kopf eines Blocks: natives Menü (vergessen) |
| `show_plus_menu` | – | – | Rechtsklick auf die ＋-Karte: natives Menü, in jeder Reihe dasselbe (angeheftete Ordner, letzte Sessions fortsetzen, neue Session in einem Repo oder anderen Ordner, lösen; `plus_menu.rs`). Jede Session kommt in die vorhandene Reihe und läuft in ihrem Ordner |
| `panel_hold` | `hold: boolean` | – | Karte oder Block wird gezogen: Panel bleibt offen (höchstens 60 s) |
| `panel_drag` | `mode`: `move` \| `zoom` \| `slide`, `x`, `y` (Stelle des Drucks, CSS-Pixel) | – | Rust folgt dem Zeiger, bis die Taste los ist, und merkt sich das Ergebnis. `move`/`zoom` nur frei schwebend (verschieben bzw. zoomen), `slide` nur angedockt: der Streifen an der Bildschirmkante schiebt das Deck die Kante entlang (`dock_along`) |
| `focus_block` | `letter` | – | Klick auf den Repo-Namen: Fenster des Blocks nach vorn (wie `show_window` in Python) |
| `tooltip_content_size` | `width`, `height` (CSS-Pixel, inkl. 8 px Rand) | – | Größe des Tooltip-Fensters anpassen |
| `dialog_content_size` | `height` (CSS-Pixel), optional `width` | – | Ein Dialog meldet seine Inhaltshöhe, sein Fenster wächst bzw. schrumpft mit (höchstens Arbeitsbereich des Monitors). `width` setzt zusätzlich die Breite: Einstellungen kompakt 480, erweitert 960 |
| `get_ticket` | – | `TicketView` oder `null` | Inhalt des Ticket-Dialogs |
| `submit_ticket` | `ticket`: Text oder `null` | – | zuweisen (leer = abbrechen) bzw. abbrechen; schließt den Dialog |
| `open_keys` | – | – | Fenster „Tastenkürzel“ öffnen (Inhalt aus `SettingsView.shortcuts`) |
| `get_standby` | – | `StandbyView` | aktueller Stand der Standby-Ablage |
| `standby_grab` | `slot`, `origin`: `grid` \| `left` \| `right`, `x`, `y` (Stelle des Drucks, `clientX`/`clientY`, CSS-Pixel der Bühne) | – | Druck mit der Haupttaste auf eine Marke (`origin` = ihre Seite), die Info-Karte (`origin` = `card.side`) oder den Griff (`grid`). Kehrt sofort zurück; Rust folgt dem Zeiger und entscheidet: Klick (auf einer Marke: Karte auf; auf der Karte, erkannt am Abstand zur Kante: Chat daneben), Doppelklick auf Marke oder Karte (Chat zurück, hinten an) oder, ab 6 px Weg bei gedrückter Taste, Ziehen. Den Verlauf schickt es als `deck://standby` |
| `get_costs` | – | `CostView` \| `null` | Startwert des Kostenfensters; `null` vor dem ersten Lauf |
| `get_costs_popup` | – | `boolean` | ist das Kostenfenster gerade per Kostentaste aufgeklappt? |
| `close_costs_popup` | – | – | × im aufgeklappten Kostenfenster: zuklappen, danach gilt wieder die freie Kachel |
| `orpheus_link` | `connect`: `boolean` | `boolean` | mit ORPHEUS verbinden (öffnet den Browser, wartet bis zu 5 Minuten) bzw. trennen; Antwort: jetzt verbunden? Scheitert mit einem Satz in der Sprache des Decks |
| `orpheus_pick_key` | – | `string` \| `null` | Diktiertaste wählen: wartet höchstens 10 s auf den nächsten Tastendruck (jede Taste außer Esc, allein oder mit Strg, Alt, Windows) und speichert ihn; `null` = abgebrochen (Esc). Scheitert mit einem Satz, wenn nichts ankam oder das Deck die Kombination selbst benutzt |
| `orpheus_cancel_pick` | – | – | die Wahl abbrechen |
| `get_remote` | – | `RemoteView` | Server für den Remote-Modus: Einrichtung, Verbindung, Anmeldestand je Konto (`accounts`); das Einstellungsfenster fragt alle 3 s, solange steht die Verbindung auch ohne Agenten dort |
| `remote_known` | – | `KnownServer[]` | Vorschläge für den Server aus `~/.ssh/config`, direkt erreichbare zuerst; ohne Datei leer |
| `remote_check` | `host` | `RemoteView` | Server prüfen; ist alles da, gilt er als eingerichtet. Scheitert, wenn auf dem bisherigen noch Agenten laufen |
| `remote_step` | `host`, `action`: `RemoteAction` | `RemoteView` | ein Schritt der Einrichtung im eigenen Terminal-Fenster; antwortet, wenn er vorbei ist und neu geprüft wurde (höchstens 15 Minuten) |
| `remote_set_mode` | `on` | `RemoteView` | neue Agenten auf dem Server oder dem Laptop starten |
| `remote_set_repos` | `path` | `RemoteView` | Repos-Ordner auf dem Server; scheitert, wenn es ihn dort nicht gibt |
| `remote_set_sync` | `on` | `RemoteView` | Abgleich mit dem Server ein- oder ausschalten |
| `remote_sync_now` | – | `RemoteView` | sofort abgleichen, auch wenn dabei viele Erinnerungen verschwinden; der Stand steht in `RemoteView.sync` |
| `remote_remove` | – | `RemoteView` | Server entfernen; scheitert, solange dort Agenten laufen |
| `ui_pong` | – | – | Antwort auf `deck://ping`; schweigt die Seite des sichtbaren Fensters oder der Hauptthread 60 s, startet das Deck neu (`deck_core::liveness`) |
| `set_default_account` | `id` | – | Standardkonto setzen: neue Agenten starten darunter, alle nicht festgelegten ziehen um, sobald ihre Antwort zu Ende ist. Abgelehnt für ein nicht angemeldetes Konto |
| `set_agent_account` | `slot`, `id` oder `null` | – | Agent auf ein Konto festlegen; `null` = er folgt wieder dem Standard |
| `move_agent_now` | `slot` | – | „Jetzt wechseln“: einen Umzug, der auf das Ende der Antwort wartet (`TileAccount.afterAnswer`), sofort beginnen; die laufende Antwort geht verloren, Slot und alles daran bleiben. Abgelehnt, wenn kein Umzug ansteht, schon einer läuft oder das Zielkonto nicht angemeldet ist |
| `add_account` | – | Id des neuen Kontos | Konto-Ordner anlegen, eintragen (Name „Konto 2“ …), Anmeldefenster öffnen |
| `sign_in_account` | `id` | – | Anmeldefenster eines Kontos noch einmal öffnen (sichtbares Windows-Terminal-Fenster mit `claude auth login`) |
| `rename_account` | `id`, `label` | – | Name setzen: getrimmt, nicht leer, höchstens 8 Zeichen |
| `remove_account` | `id` | – | Konto samt Ordner entfernen. Abgelehnt für das erste Konto, das Standardkonto und solange ein offener Agent darunter läuft; Festlegungen darauf lösen sich |
| `account_list_toggle` | `anchors`: `{ button, bar, panel }` (je ein Rechteck in Bildschirm-Pixeln wie `hover_tile.rect`: Kontoknopf, untere Leiste, sichtbares Panel) | – | Klick auf den Kontoknopf: Kontenliste auf, beim zweiten Klick zu |
| `account_list_size` | `sizes`: `{ listWidth, listHeight, tipWidth, tipHeight }` (CSS-Pixel: die Liste; `tip*` sind 0, Einzelheiten gibt es nicht mehr) | `AccountListLayout` (`above`, `tipLeft`) | Die Liste hat sich gemessen: Rust rechnet die Lage und sagt, wie die Bühne zu füllen ist; steht das Fenster schon, zieht es nach |
| `account_list_ready` | – | – | Die Bühne ist so gezeichnet: Fenster zeigen und Fokus geben |
| `account_list_close` | – | – | Kontenliste schließen (Escape, Wahl, Klick ins Panel); hat sie den Fokus noch, bekommt ihn das Fenster von vorher |

### Was die Oberfläche bereits so umsetzt (Stand 06.11.)

- `hover_tile.rect` = `{x, y, width, height}` in physischen Bildschirm-Pixeln (aus
  `innerPosition()` + CSS-Lage × `scaleFactor()`); die Webview braucht dafür die Rechte
  für `inner_position` und `scale_factor`. Die 500-ms-Verzögerung macht die Oberfläche,
  Rust zeigt sofort. Eine nachgereichte Zusammenfassung für eine nicht mehr gehoverte
  Karte verwirft Rust.
- `panel_content_size` enthält 24 px Schattenraum gegenüber der Andockkante; das Panel
  liegt bündig an der Kante (oben-links bei top/left/off, oben-rechts bei right,
  unten-links bei bottom). Für „Zeiger weg → einklappen“ zählt nur das Panel-Rechteck.
- Gleiten: raus 220 ms, rein 180 ms (`deck_core::panel_skin`; im Mock CSS mit Deadline +80 ms). Rust zeigt das Fenster vor
  `phase: open` und verbirgt es frühestens ≈ 200 ms nach `phase: closed`.
- Griff-Fenster 152 × 30 (oben/unten) bzw. 30 × 152 (links/rechts), Kapsel 3 px von der
  Kante. Tooltip-Fenster mit `ignore_cursor_events`. Einstellungen ≈ 480 × 820.
- `reorder_blocks` bekommt die volle Liste (Heimat-Block vorn, nicht ziehbar),
  `reorder_tiles` alle Slots des Blocks; die Oberfläche hält die gezogene Reihenfolge
  1,5 s, bis sie im View bestätigt ist.
- `set_setting` gibt den vollen `SettingsView` zurück und sendet `deck://settings`; bei
  `language` zusätzlich ein neues `deck://view`, bei `dockEdge` ein `deck://dock`; bei
  `appearance` stellt Rust Thema und Sonnenstand neu ein (`appearance.rs`).

### Blockkopf, Neustart, Zoom (Stand 07.11., Lückenschluss zur Python-Fassung)

- Kopf eines Blocks (`connect.py`): Rechtsklick → natives Menü mit „<Repo> vergessen“
  (nicht beim Heimat-Block; der hat kein Menü). Das frühere „Mit VS-Code-Fenster
  verbinden …“ ist mit den VS-Code-Agenten entfallen (seit 09.11.2026 nur Windows Terminal).
- `TooltipView.origin`: Herkunftszeilen über Ticket und Zusammenfassung („Repo · Fenster
  A · A2“, bei worktree „↳ wt/<Ordner>“), wie `hover.py: _origin_lines`.
- „Panel neu starten“ (`restart_panel`) startet die Exe mit denselben Argumenten und
  derselben Umgebung neu (Tauri `request_restart`); im Herzschlag steht dann `restart`
  statt eines normalen Endes. Einen Wächter, der bei einem Kind ohne Start einspringt,
  gibt es nicht mehr (`deck-watchdog` ist entfallen).
- Zoom (`layout.py`): Rust rechnet `DockView.zoom` = gezogener Zoom (`panel_zoom`, 0,5 bis
  2), höchstens so groß, dass das Panel auf die Arbeitsfläche passt, und setzt ihn als
  Zoom der Panel-Webview. Die Oberfläche misst weiter ihre natürliche Größe;
  `screenRect` rechnet CSS-Pixel × `scaleFactor()` × `zoom`.
- Frei schwebend (Kante `off`): Druck auf leere Fläche verschiebt das Panel, die Ecke
  unten rechts zoomt; Lage (`panel_pos`) und Zoom (`panel_zoom`) stehen danach in
  `deck_settings.json`. Das freie Panel liegt auf dem Monitor seiner Lage.

### Was Rust dazu tut (Stand 07.11.)

- Panel, Griff und Tooltip (nicht die Kontenliste, unten) zeigt und legt Rust ohne Aktivierung (`SetWindowPos` mit
  `SWP_NOACTIVATE`): das Aufklappen per Hover nimmt dem Editor nie den Fokus. Die drei
  Fenster sind `focusable(false)`.
- Andocken wie Python: Hauptmonitor, Lage entlang der Kante aus `dock_along`, Zeiger-Takt
  70 ms, Einklappen 320 ms nach Verlassen des Panel-Rechtecks (8 px Kulanz), Aufklappen,
  sobald der Zeiger die ersten 16 px des Griffs berührt, danach 220 ms Sperre. Ein
  Zweitstart klappt auf und hält 4 s offen. Solange ein Kontextmenü oder die
  Kontenliste offen ist oder die Oberfläche zieht (`panel_hold`), bleibt das Panel offen.
- Das Kontextmenü (`show_tile_menu`) ist nativ: Model, Ticket (zuweisen öffnet `ticket`,
  entfernen), Effort, Mode, mit mehreren Konten „Konto“ (unten), „Agent schließen“.

### Prozesse geschlossener Chats (Stand 15.12.)

Keine Befehle und keine Anzeige: 30 s nachdem die Shell eines Agenten endet, beendet das
Deck die Prozesse, die aus ihr stammen, samt Nachkommen von oben nach unten, wenn im
selben Slot keine neue Shell läuft (`deck_core::orphans::abandoned`). Nie Claude, das
Deck, Docker, Konsolenwirte oder Prozesse in Sitzung 0; danach prüft es, dass Prozesse
weg und Ports frei sind, und schreibt das Ergebnis ins Protokoll. Was nicht zu beenden
war, versucht es kein zweites Mal. Verschont bleiben Hintergrund-Agenten samt ihren
Befehlen: Chats, die Claude vom Fenster löst, und `deck-worker` (`orphans/targets.rs`).
- Zugeordnet wird über die Eltern-Kette aus Schnappschüssen und, wo die gerissen ist, über
  die Herkunftsmarke `AGENT_DECK_SHELL` in der Umgebung (`docs/DATEIEN.md`).
- Gemerkt wird in `%LOCALAPPDATA%\claude-agent-deck\orphans.json`, damit ein Neustart
  des Decks die Herkunft nicht vergisst. Gescannt wird in einem eigenen Thread
  (`app/src-tauri/src/chats/orphans.rs`), nicht im Takt.

### Kostenfenster (Stand 15.12.)

- Ein Dienst (`deck_services::costs`) liest jede Minute die Transcripts
  `projects/**/*.jsonl` aller Konten (Hauptkonto und weitere, gleiche Ordner nur einmal)
  und rechnet daraus Tokenkosten je Ticket (`deck_core::costs`). Er schickt die Ansicht nur,
  wenn sie sich geändert hat. Aus den Transcripts verlassen nur Ticket-Ids, Zeiten und
  Zahlen den Dienst. Sein Gedächtnis liegt in `costs-cache.json` (alle 10 min gespeichert);
  ein Neustart liest nur nach, was danach kam.
- Was auf dem Server läuft (Chats, Arbeiter, auch ohne dieses Deck), zählt mit: der Server
  schickt seinen Verbrauch gekürzt, das Deck legt ihn unter `remote\<Server>\costs` ab und
  liest ihn wie Transcripts (`Deck::server_costs`). War der Laptop aus, kommt der Rest beim
  nächsten Verbinden.
- Ticket einer Antwort: der worktree, in dem die Sitzung zuletzt gearbeitet hat
  (`<repo>.wt/<slug>` aus dem Ticket-Dialog, `wt/<nummer>-<kürzel>`, Branch mit Ticket),
  erkannt wie auf den Karten (`ref_sources`) mit dem Projektkürzel des Decks
  (`Deck::ticket_prefix`); ohne Kürzel zählt eine bloße Nummer. Ein Werkzeugaufruf, der
  mehr als drei Tickets nennt, ist eine Übersicht und zählt nicht.
- Fenster: in der freien Kachel (`wt_gap.rs`), sonst versteckt (`cost_window.rs`). Die
  Kostentaste (`costs_hotkey`, Vorgabe Strg+Alt+D) klappt es mitten auf dem Monitor unter
  dem Zeiger auf, nochmal oder × klappt es zu (`deck://costs-popup`).
- Mock: `pnpm dev`, dann `#/costs`, mit `?popup=1` wie per Taste aufgeklappt.

### Diktieren (Stand 17.12.)

- Einstellungen, Zeile „ORPHEUS“: Verbinden meldet im Browser an (PKCE, Rückweg über einen
  Listener auf 127.0.0.1; `deck_services::connect`). Das Refresh Token liegt, mit dem
  Windows-Konto verschlüsselt, in `orpheus.dat`. Trennen widerruft es.
- Danach startet und stoppt die Diktiertaste (`dictation_key`, Vorgabe Strg rechts) die
  Aufnahme, wenn ein Agent vorn ist; der Text landet an seinem Cursor, abgeschickt wird
  von Hand. Esc verwirft. Mit Umschalt glättet Claude den Text vorher.
- Wer nicht verbunden ist, merkt davon nichts: der Tastatur-Hook startet erst mit der
  Verbindung (`dictation.rs`).
- Sprache der Erkennung ist die des Decks. Ist kein Eingabefeld zu sehen (Rückfrage, Menü),
  geht der Text in die Zwischenablage.
- Im Protokoll stehen Dauer, Zeichenzahl und Fehlercode (`ConnectError::code`), nie der Text.
- Mock: `pnpm dev`, dann `#/dictation` mit `?dict=listening` (auch `writing`, `polishing`,
  `connecting`, `message`), Einstellungen mit `?orpheus=1`.

### Standby-Ablage (Stand 27.11.)

- Das Fenster `standby` ist die Bühne: alle Lagen in `StandbyView` sind CSS-Pixel ab
  ihrer linken oberen Ecke. Die Oberfläche rechnet keine Lage selbst, außer dass sie die
  Karte in der Bühne hält (sie misst ihre Höhe) und Marken an ihre Kante setzt (rechts
  gespiegelt).
- Die Seite nimmt den Zeiger auf Marken (auch eingefahren), der Karte und dem Griff an
  (`pointer-events`), sonst nirgends. Wo Klicks die Fenster darunter erreichen, regelt
  Rust am Fenster: in Ruhe nimmt die Bühne nur das Stück einer Marke, das herausschaut.
- Ob der Zeiger lange genug am Rand ruht und ob ein Druck Klick, Doppelklick oder Zug
  ist, rechnet `deck_core::standby_hover` bzw. `standby_press`. Die Seite meldet nur den
  Druck, auch beim Doppelklick zweimal `standby_grab`.
- Ob der Zeiger am Rand ist, welche Karte offen ist, wo der Griff sitzt und wohin ein
  gezogenes Fenster fällt, entscheidet Rust. Die Oberfläche meldet nur den Druck
  (`standby_grab`) und zeichnet danach, was die Ereignisse sagen; ein Loslassen meldet
  sie nicht.
- `StandbyView` nennt keine Sprache: die zwei Schildchen beim Ziehen („Langläufer“,
  „Brachliegend“) folgen `SettingsView.language` (`get_settings`, `deck://settings`).
  Alle anderen Texte der Karte kommen fertig aus Rust.
- Mock: `pnpm dev`, dann `/?standby=<Szene>#/standby` mit `rest`, `grip`, `left`,
  `right`, `drag`, `drop`; zur Laufzeit `window.__deckMock.setStandby("drag")` oder mit
  einem ganzen `StandbyView` (`ipc/mock/mockStandby.ts`).
### Konten (Stand 27.11.)

Mehrere Claude-Konten zugleich (`deck_core::accounts`, Betrieb in `docs/BETRIEB.md`,
Dateien in `docs/DATEIEN.md`). Mit nur einem Konto ändert sich an der Ansicht nichts.

- `DeckView.accounts` (`AccountView`: `id`, `label`, `index`, `isDefault`, `signedIn`,
  `mail`, `agents`, `usage`): alle Konten, das erste (`main`) zuerst. **Leer, solange es
  nur eines gibt** und bei Agenten in WSL: daran erkennt das Panel, ob es Knopf und Pillen
  zeigt. `index` ist die Stelle in der Liste und bestimmt die Farbe. `usage` ist `null`
  für ein nicht angemeldetes Konto. `DeckView.usage` bleibt und ist die Nutzung des
  Standardkontos.
- `TileView.status`/`statusLabel` einer ruhenden Kachel (`deck_core::quiet_tile`): laufen für
  den Chat noch Arbeiter oder Subagents, steht `thinking` mit „3 Arbeiter“ bzw. „2 Subagents“
  statt `idle`; warten alle Arbeiter, bleibt es `idle` mit „2 Arbeiter warten“. Meldet sich
  ein neuer Chat nach 20 s noch nicht, steht `waiting`: `claude` fragt vor seinen Hooks (Ordner
  vertrauen, Bypass erlauben). Nur Anzeige: Kontoumzug und Abbild sehen den eigenen Zustand.
- `TileView.otherEnv` (`"windows"`, `"wsl"` oder `null`): wo der Agent läuft, wenn nicht in
  der eingestellten Umgebung.
- `TileView.account` (`TileAccount`: `id`, `label`, `index`, `pinned`, `movingTo`,
  `afterAnswer`, `full`), `null` mit nur einem Konto. `id`/`label`/`index` nennen das
  Konto, unter dem der Agent läuft. `movingTo` ist der Name des Zielkontos, solange er
  umzieht; `afterAnswer` heißt, der Umzug wartet auf das Ende der Antwort. Der Statustext
  dazu kommt fertig in `statusLabel`: „wechselt zu Privat“ bzw. „nach Antwort → Privat“
  (en „switching to …“, „after reply → …“); `status` bleibt der echte Zustand.
- `DeckView.accountNotice` (`AccountNotice`: `text`, `targetId`, `targetLabel`): das Limit
  des Standardkontos ist erreicht. Mit `targetId` bietet die Oberfläche den Wechsel an
  (`set_default_account`); ohne ist kein anderes Konto frei.
- `SettingsView.accounts`: dieselbe Liste, hier auch mit nur einem Konto (der Abschnitt
  „Konten“ braucht es zum Hinzufügen); leer bei Agenten in WSL. Ist das Standardkonto
  voll, wechselt Rust selbst; eine Einstellung dafür gibt es nicht.
- Die Konto-Befehle antworten erst, wenn sie ausgeführt sind, und scheitern mit einem Satz
  in der Sprache des Decks (nicht angemeldet, Agenten laufen noch darunter, Agenten in
  WSL). Danach kommen `deck://settings` und ein neues `deck://view`.
- Kontextmenü der Kachel: mit mehr als einem Konto ein Untermenü „Konto“ mit „Folgt
  Standard“ und je einem Eintrag je Konto, Haken an der jetzigen Wahl
  (`MenuAction::Account`, Id `account|<slot>|<id>`, leere Id = folgt dem Standard).
  Wartet der Umzug auf den Agenten, darunter „Jetzt wechseln (laufende Antwort geht
  verloren)“ (`MenuAction::AccountNow`, Id `account-now|<slot>`); die Liste an der Pille
  bietet dasselbe an, mit dem Satz „Die laufende Antwort geht dabei verloren.“

### Kontenliste (Stand 27.11.)

Die Liste am Kontoknopf der Leiste ist ein eigenes Fenster (`accounts`,
`app/src-tauri/src/accounts/account_list.rs`, Ansicht `views/accounts`), weil das Panel-Fenster
genau so groß ist wie sein Inhalt. Ihren Inhalt nimmt sie aus `deck://view`
(`DeckView.accounts`) und zeichnet mit jedem neuen Stand neu.

- **Ablauf:** `account_list_toggle` (Anker) → Rust merkt sich das Fenster im Vordergrund,
  gibt der Webview den Zoom des Panels und sendet `deck://account-list` `true` → die
  Ansicht misst sich (`account_list_size`), bekommt `AccountListLayout`, zeichnet danach
  und meldet `account_list_ready` → Rust legt das Fenster (`deck_core::account_list::place`:
  unter dem Panel, sonst über der Leiste, in der Arbeitsfläche des Monitors, auf dem der
  Knopf liegt), zeigt es und gibt ihm den Fokus.
- **Bühne:** Das Fenster ist die Liste in ihrer größten Höhe (jedes Konto im Limit
  aufgeklappt, gemessen an einer unsichtbaren Kopie) plus Luft für den Schatten (seitlich
  18, oben 8, unten 30 CSS-Pixel; dieselben Werte in `logic/accountList.ts`). `above` =
  die Liste liegt am unteren Rand der Bühne. Die Größe ändert sich beim Aufklappen nicht.
  Einzelheiten neben der Liste gibt es nicht mehr: die Oberfläche meldet `tipWidth` und
  `tipHeight` als 0, `tipLeft` bleibt ungenutzt.
- **Zu geht sie** durch `account_list_close` (Escape, Wahl eines Kontos, „Konto
  hinzufügen“, Druck neben die Liste in ihrem Fenster, Druck ins Panel, das Panel ändert
  seine Größe, weniger als zwei Konten), durch den zweiten `account_list_toggle`, wenn ihr
  Fenster den Fokus verliert (ein Klick woandershin), wenn das Panel einklappt und über
  einen eigenen Takt (70 ms, `deck_core::account_list_watch`): Zeiger länger als 1,5 s
  weder im Panel noch im Fenster der Liste, oder die Maustaste geht außerhalb von beidem
  herunter. Jedes Schließen sendet `deck://account-list` `false`.
- **Fokus:** Panel, Griff und Tooltip nehmen ihn nie; die Liste nimmt ihn, weil sie nur
  nach einem Klick aufgeht und Windows so selbst meldet, wann woandershin geklickt wurde.
  Beim Schließen bekommt das Fenster von vorher den Fokus zurück, außer ein anderes hat
  ihn inzwischen.
- **Panel halten:** Solange die Liste offen ist, klappt das Panel nicht ein
  (`dock::pointer_tick` fragt `account_list::is_open`, wie beim Kontextmenü).
- Im Browser (`pnpm dev`) ist die Liste eine Überlagerung unter dem Panel
  (`DevAccountList.tsx`), der Mock antwortet auf dieselben vier Befehle.

Ohne Tauri (`pnpm dev` im Browser) bedient ein Mock dieselben Befehle und Ereignisse mit
Beispieldaten, damit die Oberfläche allein entwickelt und angeschaut werden kann. Er hat
drei Konten (`ipc/mock/mockAccounts.ts`): „Arbeit“ (Standard), „Privat“, „Labor“ (Limit
erreicht); B3 und B7 sind festgelegt, B2 wartet mit „nach Antwort → Privat“ und zeigt in
seiner Liste „Jetzt wechseln“.
`?accounts=1` zeigt den Stand mit nur einem Konto, `?full=1` den Hinweis über der Leiste.

## Erweiterungen

Diese Ausgabe startet ohne Erweiterung (`main.rs` ruft
`agent_deck_lib::run_with(tauri::generate_context!(), Vec::new())`). Eine andere Ausgabe
baut eine eigene Binärdatei gegen dieselbe Bibliothek und übergibt ihre Erweiterungen;
Schalter oder Einstellungen, die hier etwas freischalten, gibt es bewusst nicht.

- **Rust** (`app/src-tauri/src/extension.rs`, Trait `DeckExtension`, jeder Haken mit
  leerer Vorgabe): `setup` (beim Start, nach den Fenstern des Kerns), `commands` +
  `invoke_handler` (eigene Befehle), `on_tick` (je Takt unter der Sperre des Decks),
  `after_tick` (danach ohne Sperre), `ticket_prefix`, `settings_section`,
  `set_setting`, `shortcuts` (Zeilen im Fenster „Tastenkürzel“), `on_slot_released`
  (Agent zu oder neues Ticket), `reserve_agent` (einen Agenten versteckt vorwärmen,
  `deck_core::reserve`; der Kern kann es, schaltet es aber nie selbst ein), `self_update`
  (`false` schaltet das Selbst-Update ab; jede Ausgabe mit eigener Binärdatei muss das,
  sonst ersetzt das Update sie durch die Team-Ausgabe), `owns_free_tile` (`true`: die
  Erweiterung stellt ein eigenes Fenster in die freie Kachel, Kostenfenster und Kostentaste
  des Kerns bleiben aus). Unter der Sperre des Decks darf eine Erweiterung ihre
  eigenen Mutexe nehmen, nie umgekehrt.
- **Tokenkosten:** Eine Erweiterung mit eigenem Kostenfenster nimmt denselben Dienst
  (`CostService::with_rules`) und dieselbe Grafik (`views/costs/CostChart.tsx`,
  `logic/costChart.ts`) und bringt nur mit, welcher Ordner zu welchem Ticket gehört
  (`deck_core::costs::TicketRules`).
- **Befehle:** Ein `invoke`, dessen Name eine Erweiterung in `commands` führt, geht zuerst
  an deren Handler, alle anderen an den Kern. Die Oberfläche ruft sie über `extra.invoke`
  / `extra.fire` und hört mit `extra.listen` bzw. `useExtraLive` (`ipc/hooks.ts`) auf
  eigene Ereignisse; dahinter stehen `Backend.invokeAny`/`listenAny`, ohne Typen im
  Vertrag oben.
- **Fenster:** Eine Erweiterung legt ihre Fenster in `setup` mit
  `ui_windows::companion(app, label, title, size)` an (rahmenlos, nie aktiv, nicht immer
  oben, Seite `index.html#/<label>`) und registriert vorn die Ansicht dazu
  (`registerView(label, View)` in `app/src/extensions.ts`). Die freie Kachel neben den
  Agentenfenstern (`wt_gap.rs`, `WtHost::gap`) füllt der Kern mit dem Kostenfenster
  (`cost_window.rs`). `Gap.rect` ist die ganze Kachel. Eigene
  Tasten über `hotkey::listen`; Strg+Alt+D belegt der Kern (Kostentaste).
- **Einstellungen:** `settings_section` liefert einen Abschnitt (`SettingsSection`: `id`,
  `values`), der in `SettingsView.extras` ankommt; die Oberfläche zeichnet ihn nur, wenn
  `registerSettingsSection(id, …)` eine Ansicht dafür hat. Sie bringt Zeilen
  (`views/settings/controls`: `TextRow`, `SegRow`, `SelectRow`, `PathRow`) für den
  Abschnitt „Einmal einrichten“, ohne eigenen Titel und ohne Ein- und Ausschalter.
  Gespeichert wird mit `commands.setExtraSetting(key, value)` über `set_setting`.
- **Einstieg vorn:** `app/src/main.tsx` ruft nur `startDeck()` (`start.tsx`). Eine andere
  Ausgabe hat einen eigenen Einstieg, registriert Ansichten, Abschnitte und für
  `pnpm dev` Mock-Befehle (`registerMockCommands`) und ruft dann `startDeck()`.
