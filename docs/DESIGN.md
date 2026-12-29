# Gestaltung des Agent Decks

Verbindlich. Aufbau und Aufteilung: **Aufteilung der Karte aus Variante 05.** Der Look
ist seit 09.11.2026 der **Papier-Look, Variante „02 Farbfeld“**, passend zu den Terminal-Agenten
(Windows-Terminal-Profil „Agent Deck“: Rosé Pine Dawn / Rosé Pine, IBM Plex Mono). Die
Vorlagen liegen als HTML in `docs/design-refs/` und enthalten die exakten Werte:

| Datei | Wofür |
|---|---|
| `papier-farbfeld02.html` | Farben, Kartenfläche, Atmen, Panel, Blockkopf, Leiste, Schrift (hell und dunkel) |
| `karte-aufteilung-deck05.html` | wo was auf der Karte steht |
| `karte-farbe-deck01.html` | Maße von Panel, Schiene, Leiste und Griff (die Farben daraus gelten nicht mehr) |
| `einstellungen-glas.html` | Aufbau der Einstellungen (rechte Spalte `aside`), in den Papier-Look übertragen |

Grundsatz: **Papier statt Schwarz, die ganze Karte ist ein Feld in der Statusfarbe, ohne
Rand und ohne Leuchten.** Kein Neon-, Raumschiff- oder Glas-Look, keine Deko-Effekte. Der
Aufbau ist derselbe wie im Python-Deck: oben angedockt, Repo-Blöcke, vier Karten je Reihe,
＋ am Reihenende, unten Nutzung und Einstellungen, eingeklappt nur der Griff.

**Hell oder dunkel folgt dem System** (`prefers-color-scheme`; die Fenster setzen kein
eigenes Thema), wie das Terminal-Profil. Hell = Rosé Pine Dawn, dunkel = Rosé Pine. Die
Einstellung „Hell/Dunkel“ (seit 18.11.2026) kann Deck und Agenten fest hell oder dunkel
stellen: dann gibt Rust allen Fenstern das Thema vor (`AppHandle::set_theme`), und
`prefers-color-scheme` folgt ihm; das CSS bleibt dasselbe. Die
festen Farben stehen als CSS-Variablen in `app/src/styles/base.css`, die je Zustand
gerechneten in `app/src/logic/palette.ts`.

## Farben

Statusflächen nach Variante „01 Klar“ (09.11.2026): jede Fläche ist je Modus fest gemischt, nicht mehr Pigment mit Alpha über dem Kartengrund (auf Graphit wurde Gold so braun, Grün oliv). Pigmente fürs Atmen, Aufblühen, Griff und Punkte: hell `#e8813f` `#4f86c6` `#4fa36a` `#c4536f`, dunkel `#f5a27c` `#8db9ee` `#86d2a3` `#f08a9e`. Früher hatte jede Statusfarbe zwei Stärken: **Pigment** für Flächen, Griff und Punkte, **Ink** für
Text in dieser Farbe. Auf Creme ist das Pigment als Schrift zu hell, Ink ist dort dunkler
(Kontrast ≥ 4,5 : 1 auf der getönten Karte); dunkel trägt das Pigment den Text selbst.
Hell ist Rosé Pine Dawn wie das Terminal-Schema „papier-ebenen“; Rosé Pine hat kein Grün, ungelesen bekommt ein ergänztes Salbeigrün. Dunkel ist „Graphit“ (seit 09.11.2026) wie „papier-ebenen-nacht“: warmes Graphit statt Lila, Schrift in Papierfarbe.

| Zustand | hell Fläche / Schrift | dunkel Fläche / Schrift | Text DE / EN | Fläche |
|---|---|---|---|---|
| Rückfrage (`waiting`) | `#fce2cf` / `#a4441c` | `#4b2b1f` / `#f5a27c` | Rückfrage / needs input | getönt, atmet |
| denkt (`thinking`) | `#dce7f6` / `#2d5d95` | `#213349` / `#8db9ee` | denkt / thinking | getönt, atmet |
| ungelesen (`done`) | `#d8eedd` / `#2c7247` | `#1c392d` / `#86d2a3` | ungelesen / unread | getönt, ruhig |
| getrennt (`lost`) | `#f5e0e4` / `#a13d59` | `#3a2528` / `#f08a9e` | getrennt / disconnected | getönt, ruhig |
| idle | `#efe7df` / `#6e6a86` | `#2b2927` / `#a9a39b` | idle / idle | Overlay |

| Rolle | hell | dunkel |
|---|---|---|
| Panel | `#faf4ed` | `#1d1c1b` |
| Kartengrund | `#fffaf3` | `#242220` |
| Overlay (ruhige Karte, Segmente) | `#f2e9e1` | `#2b2927` |
| Text | `#575279` | `#e6e0d6` |
| Modell · Effort, Modus | `#575279` | `#cfc9bf` |
| gedämpft („nicht verbunden“, Leiste) | `#6e6a86` | `#8e8a84` |
| Ticket/PR (nur erkannt: gedimmt) | `#6a5590` | `#bda2e0` |
| Modus Bypass | `#8f3f58` | `#f497a8` |
| Haarlinien (hl-med / hl-high) | `#dfdad9` / `#cecacd` | `#3a3734` / `#4a4744` |

## Karte

- Breite 197, Abstand 10, vier je Reihe. Radius 14, kein Rand.
- **Karte** 197 × 118, Innenabstand 10 12 9:
  oben links Statustext (11 px, fett, Ink), oben rechts „Modell · Effort“ (10,5 px,
  normal); darunter der **Sessiontitel** (IBM Plex Sans 14 px, halbfett, Zeilenhöhe 1,3,
  Textfarbe, höchstens zwei Zeilen, sonst Auslassung); unten die Fußzeile „A“ (Vorlage
  „A: 01 mit Ticket und PR“, 09.11.2026), drei Plätze mit `space-between`, 10,5 px, ohne
  Umbruch: links Ticket (fett) und PR als `#<n>` (mittel), beide in der Ticketfarbe, nur
  geraten (Titel, Chat, ein nur gelesener worktree) gedimmt; in der Mitte die Restzeit
  des Prompt-Caches (warm gedämpft `#6e6a86`/`#8e8a84` normal, knapp Textfarbe fett,
  kalt „kalt“ gedämpft mit Deckkraft 0,55; solange der Agent arbeitet leer); rechts
  Modus (mittel). Breitester
  Fall „ABCD-4116 #1234“ · „42 min“ · „bypass“ passt in 173 px gerade.
- Fläche: Pigment mit Hex-Alpha `38` (dunkel `30`) über dem Kartengrund; idle und none
  liegen stattdessen auf dem Overlay. Zustandswechsel blenden in 400 ms über.
- Atmen als eigene Ebene: bei Rückfrage und denkt Pigment `24` (dunkel `1e`), Deckkraft
  0,15 ↔ 1 in 3 s, sanft, alle Karten im selben Takt. Ungelesen, getrennt, idle: ruhig.
- Statuswechsel nach Rückfrage, ungelesen oder getrennt: die Fläche blüht einmal kurz auf
  (Pigment `66`, dunkel `55`, ≈ 1 s abklingend). Kein Aufblühen beim Wechsel nach idle.
- Ausgewählt (zuletzt angeklickt): Ring mit Abstand `0 0 0 2px Panel, 0 0 0 3.5px Text`.
- Hover: Karte minimal dunkler (dunkel: heller); oben rechts erscheint ein kleines rundes
  ✕ zum Schließen (Rand hl-high, Grund Kartengrund; Hover rot).
- Klick fokussiert den Agenten; Rechtsklick öffnet das native Kontextmenü (Modell, Ticket,
  Effort, Modus, Schließen); Ziehen sortiert um.

## ＋-Karte

Genau so groß wie eine Karte (197 × 118), gestrichelter Rand
1,5 px hl-high (dunkel hl-med), Radius 14, „+“ mittig 18 px `#9893a5` (dunkel `#6f6b66`).
Hover: Rand und „+“ eine Stufe dunkler (dunkel heller). Sie steht als letzte Karte der Reihe.

Klick legt einen Agenten im Ordner der Reihe an. Rechtsklick öffnet ein natives Menü, in
jeder Reihe dasselbe (`plus_menu.rs`): angeheftete Ordner (★, Klick startet dort), „Letzte
Sessions“ (die 50 neuesten Claude-Sessions, „Titel · Ordner“, fortsetzen), „Neue Session
in“ (Repos unter dem Repos-Ordner, je Starten / Anheften), „Anderer Ordner …“, „Lösen“.
Gibt es eine zweite Umgebung, steht dazwischen „Neue Windows-Session“ (bzw. „Neue
WSL-Session“) mit denselben Ordnern. Lange Listen nehmen höchstens die halbe Höhe des
Monitors ein und rollen. Ein Agent, der nicht in der eingestellten Umgebung läuft, trägt
hinter dem Status ein Zeichen von 9 px in gedämpfter Farbe (vier Scheiben = Windows,
Eingabezeile = WSL), in „Letzte Sessions“ steht die Umgebung hinter dem Ordner.
Natives Menü statt eigener Liste mit Nadeln wie in VS Code: es ist schon da, sieht aus wie
die anderen Menüs und braucht keine Vorlage. Jede Session kommt in die Reihe, die es schon
gibt, und läuft in ihrem Ordner; den nennt die Ordnerpille ihrer Karte („Konten“). Eine
eigene Reihe je Ordner gab es kurz (15.12.2026): ihre Fenster lagen als zweites Raster
über dem ersten, und gemeinsam gekachelt standen Karten und Fenster in verschiedener
Reihenfolge.

## Blockkopf

Repo-Name 12,5 px halbfett in Textfarbe (ist zugleich der Griff zum Umsortieren der
Blöcke; Hover in der Ticketfarbe); ist der Block nicht verbunden, steht daneben klein
„nicht verbunden“ (11 px gedämpft). Einen Host nennt der Kopf nicht: alle Agenten laufen
in Windows Terminal. Eine Schiene links neben dem Block gibt es seit 11.11.2026 nicht
mehr: sie stammte aus der Zeit, als die Blöcke VS-Code-Fenster waren. Heimat-Block
(der Repos-Ordner) steht immer oben; ohne brauchbaren Repos-Ordner gibt es keinen.

Der Kopf meint den ganzen Block: Klick auf den Repo-Namen holt seine Fenster nach vorn,
Rechtsklick öffnet das native Menü (vergessen; beim Heimat-Block kein Menü). Ein ✕ für
den ganzen Block gibt es bewusst nicht.

## Rahmen der Agentenfenster

Die Fenster stehen Kante an Kante, dazwischen liegt eine feine Naht (hell `#CECACD`, dunkel
`#4A4744`), außen herum ein weicher Schatten der ganzen Gruppe. Jeder Agent leuchtet vom
Rand her nach innen in der Farbe seines Zustands, dieselbe wie auf seiner Karte; wer ruht,
schwächer und grau. Das aktive Fenster hebt sich nicht eigens hervor, und nichts bewegt sich.
Nur der Schein blendet über (200 ms, schnell beginnend, weich auslaufend), wenn er kommt,
geht oder die Farbe wechselt, etwa von Grün auf Grau nach dem Klick in einen fertigen
Agenten; ein harter Wechsel wirkte wie ein Ruckeln. Die Blende beginnt mit dem Klick, nicht
erst mit dem nächsten Takt des Decks, und läuft im Takt des Bildschirms. Der stärkere Schein
liegt dabei immer oben, sonst dunkelte der Rand mitten in der Blende ein.
Wird ein Chat fertig, während sein Fenster schon vorn ist, bleibt er grün, bis dort jemand
tippt, klickt oder scrollt, mindestens aber eine Sekunde. Die Maus nur zu bewegen reicht nicht.

Unter dem Standbild (alle verstecken, alle holen) blendet nichts: dort stehen Rand und Schein
schon fertig, wenn das Bild geht. Verschiebt sich eine Kachel nur um ein paar Pixel, wird im
selben Fenster übermalt, ohne dass der Rand dazwischen einmal fehlt.

Gerechnet in `deck_core::group_shadow` (Naht, Schatten) und `deck_core::status_glow`
(Schein), gezeigt von `border_layers.rs`. Das Kostenfenster in der freien Kachel gehört mit
zur Gruppe und hat dieselbe Naht, aber keinen Schein.

## Freie Kachel

Das Deck kachelt die Agentenfenster eines Blocks auf dem Monitor (`arrange::tile_grid`).
Geht das Raster nicht auf (5 Fenster als 3 + 2), bleibt am Ende der letzten Reihe eine
Kachel frei (`wt_gap.rs`). Dort liegt das **Kostenfenster** (`#/costs`,
`app/src/views/costs`, `styles/costs.css`, `costs-chart.css`): Tokenkosten je Ticket über 1 Std., 24 Std.,
7 Tage oder 30 Tage.

- So groß wie die Kachel, ohne Rahmen und eckig wie die Agentenfenster, direkt hinter
  dem vordersten Agentenfenster. Ohne Lücke ist es versteckt.
- Per Kostentaste (Strg+Alt+D) mitten auf dem Monitor unter dem Zeiger, so groß wie eine
  Kachel im Raster 3 × 2, Rand 1 px hl-high, Radius 8, oben eine Leiste mit „Tokenkosten“
  und ×.
- Grund Panelfarbe, eine Karte (Kartengrund, Radius 14). Kopf: „Tokenkosten“, Stand,
  rechts die Zeiträume als Segmente wie in den Einstellungen. Darunter die Summe groß
  (30 px), Satz dazu in Sans, Zusammensetzung (Cache lesen, Cache schreiben, Output, Input)
  und Modelle in 12 px gedämpft.
- Graph: gestapelte Flächen je Ticket, Trennlinie in Kartenfarbe nur an der Oberkante,
  zwei Gitterlinien (Overlay), Achse 11 px. Fadenkreuz und Tooltip (Overlay, hl-high)
  beim Überfahren. Geglättet wird nur die Zeichnung, Tooltip und Summen bleiben echt.
- Ticketfarben fest je Ticket über alle Zeiträume, acht Plätze aus einer geprüften
  Diagrammpalette (hell `#2a78d6` `#eb6834` `#1baf7a` `#eda100` `#e87ba4` `#0ca30c`
  `#6250d6` `#e34948`, dunkel eigene Stufen), weitere Tickets grau, ohne Ticket hellgrau.
  Die Statusfarben der Karten kommen im Graphen nicht vor.
- Rangliste rechts (210 px): Farbe, Ticket, Summe, dünner Balken; Klick zeigt nur dieses
  Ticket. Unter 760 px Breite steht sie als zweispaltige Legende ohne Balken unter dem
  Graphen.

## Panel, Leiste, Griff

- Panel in Panelfarbe, angedockt an der gewählten Kante, freie Ecken Radius 18, Rand 1 px
  (hl-med, dunkel Overlay; nicht an der Bildschirmkante), weicher Schatten (hell violettes
  Grau, dunkel Schwarz).
- Untere Leiste 36 px, Linie oben `#ece4dc` (dunkel `#2b2927`), Schrift 11 px gedämpft:
  links Ampelpunkt + „Session 34 %“ und „Woche 61 %“ (Prozent fett in Textfarbe), alt =
  matt; Hover zeigt Resets, weitere Limits, Stand, Fehler; Klick öffnet
  claude.ai/settings/usage. Rechts das **normale Zahnrad-Symbol** (Lucide `settings`),
  öffnet die Einstellungen.
- Eingeklappt bleibt nur der **Griff**: Kapsel 120 × 7, Radius 7, im Pigment des
  dringlichsten Zustands mit leichtem Schein, atmet bei Rückfrage/denkt; alles ruhig =
  `#9893a5` (dunkel `#6f6b66`). Zeiger auf den Griff klappt das Panel aus, Zeiger weg
  klappt es ein.
- Aus-/Einklappen gleitet senkrecht zur Kante (≈ 220 ms raus, 180 ms rein), nie halb offen
  stehen bleiben. Liegt hinter der Kante nichts Sichtbares, fährt das ganze Panel samt
  Inhalt hinaus; grenzt dort ein Monitor oder die Taskleiste an, wandert nur der Umriss
  über den stehenden Inhalt (siehe „Bewegung“).
- Passt das Panel nicht auf den Monitor, wird es als Ganzes kleiner gezoomt, nie
  abgeschnitten. Frei schwebend lässt es sich an leerer Fläche verschieben; unten rechts
  sitzt eine kleine Ecke (hl-high, Hover gedämpft), an der man es zoomt.

## Standby-Ablage

Farbschema „Deck“: Marken und Karte in
der Statusfläche. Agentenfenster lassen sich an den Rand parken: **links Langläufer**
(der Agent arbeitet stundenlang weiter), **rechts Brachliegendes** (man wartet auf einen
Menschen). Gezeichnet wird in einem durchsichtigen Fenster über der ganzen Arbeitsfläche
(„Bühne“, `views/standby`); Maße und Farbwahl stehen in `logic/standby.ts`.

- **Marke** 22 × 40, je Seite gestapelt, Ecken weg von der Bildschirmkante Radius 7.
  Fläche in der Statusfläche, Rand `0 0 0 1px` hl-high, an der Innenkante ein Streifen
  3 px im Pigment; meldet der Agent Fortschritt, ist der Streifen von unten bis dorthin
  kräftig und darüber matt (Pigment zu 30 % im Panelgrund). Slotname senkrecht, Plex
  Mono 10,5 px fett, Ink. In Ruhe schauen 5 px heraus. Ganz aus fahren die Marken einer
  Seite (260 ms), wenn der Zeiger 0,4 s am Rand auf Höhe der Marken ruht, sofort bei einem
  Druck auf eine Marke und wenn ein Fenster gezogen wird. Bloßes Darüberfahren (auf dem
  Weg zum Nachbarmonitor) öffnet nichts. Ein, wenn der Zeiger 0,25 s außer Reichweite
  ist; zurück vor Ablauf, bleibt alles stehen. Ist ihre Karte offen: Breite 27, Ring
  1,5 px Ink, weicher Schatten. Wird sie herausgezogen oder fliegt zurück: Deckkraft 0,35.
- **Blinken:** Eine Marke, die sich meldet (fertig oder Rückfrage) und noch nicht
  angesehen wurde, schaut 12 px heraus, und eine Ebene im Pigment blinkt (Deckkraft
  0 ↔ 1 in 1,1 s). Das ist die eine bewusste Ausnahme von „nur Rückfrage und denkt
  atmen“: eine geparkte Marke bemerkt sonst niemand.
- **Karte** der Marke unter dem Zeiger: 344 breit, 31 von der Kante, mittig an der
  Marke, nie über die Bühne hinaus. Radius 14, Statusfläche, Rand 1 px panel-border,
  Schatten wie das Panel. Von oben: Slot (Mono fett, Ink), Ticket und PR (Ticketfarbe),
  rechts „seit …“; Titel (Plex Sans 15 px halbfett); bei angesagten Schritten der
  laufende Schritt und die Restzeit (fett, Ink) über einer Segmentleiste (7 hoch, Lücke
  2, Breite nach Zeitanteil; erledigt Pigment, laufend 70 % und atmend, offen 24 %),
  darunter Prozent und Zähler; sonst eine Zeile zum Stand (Mono 12 px halbfett, Ink).
  „Was läuft“ je Zeile: Name links, Wert rechts (fett, Ink), darunter eine Spur 4 px
  (Pigment 26 %) mit Füllung; ist die Dauer unbekannt, läuft ein Licht durch die Spur
  (2,2 s); ein Dauerläufer hat keine Spur und steht matt (0,55). Danach Zeilen aus
  Etikett (Mono 10,5 px gedämpft, 70 breit) und Text (Plex Sans 12,5 px), zuletzt leise
  der Cache. Sie gleitet 24 px von ihrer Kante herein (200 ms). Zeigen zeigt nur die
  Karte. Der Chat daneben (Vorschau, Breite 480, 14 neben der Karte) erscheint erst nach
  einem Linksklick auf die Karte. Er gehört zu dieser Karte: er bleibt, solange der Zeiger
  auf eigener Marke, Karte, dem Spalt oder der Vorschau steht (12 px Rand), und geht 0,25 s
  nachdem er diese Fläche verlassen hat, in jede Richtung, auch wenn die Seite offen bleibt.
  Die Marke eines anderen Chats zeigt sofort dessen Karte, ohne Chat.
  Mausrad und Touchpad über der Vorschau scrollen den Chat darin; geht sie zu oder kommt
  der Chat zurück, steht er wieder am Ende. Ein Klick auf die Vorschau tut nichts.
- **Klicken:** Ein Klick auf eine ruhende Marke öffnet ihre Seite, ein Klick auf die Karte
  zeigt den Chat daneben (beim Loslassen; ein zweiter einzelner Klick auf dieselbe Karte tut
  nichts), sonst tut ein Klick nichts. Ein
  **Doppelklick** auf Marke, Karte oder Zusammenfassung holt den Chat zurück als letzte
  Kachel seines Blocks: sein Abbild wächst aus der Marke (maßstabsgetreu, 56 hoch, blendet
  im ersten Siebtel ein, 280 ms) bzw. fliegt aus der Vorschau an den Platz, die Marke klappt
  weg, die anderen rücken unter dem Vorhang, das Fenster kommt nach vorn.
- **Weglegen** (Ziehen oder Taste): das Abbild schrumpft maßstabsgetreu an die Kante neben
  der Marke (`mark_seed`) und blendet in der zweiten Hälfte aus (240 ms, langsam los und
  weich an), erst danach rückt das Raster. Eine neue Marke fährt dabei aus der Kante
  (240 ms); nicht die, die aus dem freien Platz wird. Danach bleibt die Seite
  zu, bis der Zeiger den Rand verlassen hat. Gezogen wird erst, wenn der Zeiger bei
  gedrückter Taste 6 px wandert.
- **Freier Platz** beim Ziehen: eine Marke an der Stelle, an der das Fenster landen
  würde. Erst Panelgrund, innen ein Ring 1,5 px Ink (65 %), darin „+“; daneben
  (38 von der Kante) ein Schildchen (28 hoch, Radius 14, Overlay, Rand hl-high, Mono
  11,5 px): links „Langläufer arbeitet weiter“, rechts „Brachliegend wartet auf dich“
  (englisch „Long runner keeps working“, „On hold waiting for you“), der zweite Teil
  gedämpft. Nimmt der Platz an (Loslassen legt ab), wird er zur Marke des Fensters
  (Statusfläche, Ring, Slotname, Breite 27), und das Schildchen blendet aus.
- **Umriss** des Landeplatzes im Raster: gestrichelt 2 px im Pigment, 6 px innerhalb
  der Zelle, Radius 8, Statusfläche zu 45 %; wandert in 200 ms.
- **Griff** am Fenster unter dem Zeiger: Kapsel 84 × 5, Radius 3, kleiner als die am
  Panel (er liegt auf dem Terminal und soll dort nicht stören), in Textfarbe mit 4 px Hof
  im Panelgrund, 12 px unter der Oberkante des Fensters, blendet in 120 ms ein;
  Trefferfläche 200 × 30. Er erscheint erst, wenn der Zeiger 0,7 s in dieser Fläche ruht
  (höchstens 8 px Wanderung); wer zu Titelleiste oder Tabs fährt, sieht ihn nicht. Liegt
  ein Fenster des Decks (Panel, Tooltip, Kontenliste, Dialog, Menü) über dem Zeiger oder
  über der Kapsel, kommt kein Griff, ebenso wenig, solange der Zeiger auf dem Griff des
  Panels steht. An ihm zieht man ein Fenster in die
  Ablage oder an einen anderen Platz im Raster, an Marke oder Karte wieder heraus.
- **Umsortieren im Raster:** Ein am Griff gezogenes Fenster, das über einer anderen Kachel
  seines Rasters losgelassen wird, kommt dorthin; alle dazwischen rücken um eins weiter
  (einfügen, nicht tauschen: `A B [D] / C E`, D nach oben links, wird `D A B / C E`).
  Während des Ziehens zeigt der Umriss den Zielplatz, über der eigenen Kachel diese; die
  anderen Fenster bleiben stehen. Beim Loslassen gleitet das Abbild an den Zielplatz, und
  alle springen im selben Bild an ihre neuen Plätze, ohne Vorhang (gleich große Kacheln).
  Die Karten im Panel folgen wie nach dem Umsortieren dort, auch nach einem Neustart. Am
  Rand gilt weiter Weglegen; über der eigenen Kachel, dem Panel oder neben dem Raster
  (anderer Monitor) ändert Loslassen nichts, das Fenster gleitet zurück.

Die Bühne nimmt den Zeiger nur auf ausgefahrenen Marken, der Karte und dem Griff an, in
Ruhe auf dem Stück einer Marke, das herausschaut, und nie, solange er auf einem Fenster
des Decks steht: das Panel am selben Rand öffnet keine Marken.

## Konten

Nur mit mehr als einem Claude-Konto (`DeckView.accounts` nicht leer); mit einem sieht das
Panel aus wie ohne. Variante „B · Ein Schalter, ruhige Kacheln“
(27.11.2026): wer dem Standard folgt, trägt in Ruhe nichts.

- **Kontofarben** nach der Stelle des Kontos in der Liste, fünf je Modus
  (`logic/palette.ts`, ab dem sechsten von vorn): hell `#7d6212` `#1c7069` `#93398c`
  `#3d62a8` `#6a4fa3`, dunkel `#d9c27a` `#7fc8c2` `#d59ad0` `#9bb7e8` `#c9b0f0`. Schrift
  auf gefüllter Fläche: hell `#ffffff`, dunkel `#141413`. Sie sind keine Statusfarben
  und färben nur Punkt und Pille, nie die Karte.
- **Pille an der Karte**: oben links auf der Kante (oben −8, links 10, 17 hoch, Radius 9,
  10 px fett). Folgt der Agent dem Standard: Kartengrund, Rand 1 px hl-high, Farbpunkt
  und Name; in Ruhe unsichtbar, sichtbar bei Hover, Tastaturfokus, offener Liste und im
  Umzug. Festgelegt: in der Kontofarbe gefüllt, Schloss statt Punkt, immer sichtbar. Im
  Umzug atmet sie, der Statustext nennt das Ziel („nach Antwort → Privat“, „wechselt zu
  Privat“) und „Modell · Effort“ weicht ihm. Limit des Kontos erreicht: Ring 2 px in der
  Fehlerfarbe. Ein Druck auf die Pille ist weder Klick auf die Karte noch Ziehen.
- **Ordnerpille**: rechts neben der Kontopille (Abstand 6), wenn der Agent nicht im Ordner
  seiner Reihe startete. Gleiche Maße, Kartengrund, Rand 1 px hl-high, Ordnersymbol und
  Name, immer sichtbar, ohne Klick; ein langer Name endet mit „…“. Ist die Kontopille in
  Ruhe unsichtbar, steht die Ordnerpille an ihrer Stelle und rückt bei Hover nach rechts.
- **Liste an der Pille** (308 breit, Kartengrund, Rand hl-med, Radius 10): Kopf „Konto für
  B3“ gedämpft, dann „Folgt Standard“ (rechts „zurzeit Arbeit“) und je Konto „Fest
  <Name>“ mit Farbpunkt und den Wochenwerten („Woche 61 % · Fable 43 %“: Woche und jedes
  Modell mit eigenem Wochenlimit; wer festlegt, plant für Tage); Zeilen 28 hoch, die jetzige Wahl fett mit Haken,
  ein nicht angemeldetes Konto matt und nicht wählbar. Sie steht unter der Pille, sonst
  darüber, sonst so weit hochgeschoben und so niedrig, dass sie im Panel bleibt
  (`logic/popover.ts`): das Fenster schneidet alles außerhalb ab.
  Wartet der Umzug auf das Ende der Antwort, folgen unter einer Trennlinie (1 hoch,
  hl-med) die Zeile „Jetzt wechseln“ mit „zu <Konto>“ rechts und darunter gedämpft
  (10.5, bündig mit dem Text der Zeilen) der Satz „Die laufende Antwort geht dabei
  verloren.“
- **Kontoknopf der Leiste**, links von der Nutzung: 26 hoch, Radius 8, Rand innen 1 px
  hl-high, Farbpunkt, Name des Standardkontos fett, Winkel nach unten (unten angedockt
  nach oben). Die Nutzung daneben ist die des Standardkontos.
- **Kontenliste** (404 breit, Fläche wie die Liste an der Pille) als **eigenes Fenster
  unter dem Panel** (seit 27.11.2026; vorher im Panel über der Leiste, wo sie die Kacheln
  verdeckte und bei einer Kartenreihe rollen musste): linke Kante an der des Kontoknopfs,
  6 unter der Unterkante des Panels. Reicht der Monitor darunter nicht (unten angedockt,
  tief schwebend), steht sie 6 über der Leiste, über dem Panel. Nie außerhalb der
  Arbeitsfläche des Monitors (`deck_core::account_list`). Sie ist so groß wie ihr Inhalt
  und rollt nie; das Fenster hat rundum Luft, damit der Schatten nicht abgeschnitten wird
  (seitlich 18, oben 8, unten 30), und wird wie das Panel gezoomt. Alles steht ohne Hover
  in der Liste (gewählt am 09.12.2026, Fassung „C kompakt“): je Konto ein Block (Abstand
  3), Kopfzeile 15 hoch mit Farbpunkt 8, Name 12 px fett, „Domain der Mail · 4 Agenten“
  gedämpft, beim Standardkonto rechts „Standard“ (9,5 px halbfett, gedämpft). Darunter,
  bündig unter dem Namen, je Limit eine Zeile 12 hoch: Name (gedämpft, Spalte so breit
  wie der längste Limit-Name aller Konten), Balken 4 hoch in der Ampelfarbe auf hl-med,
  Zahl fett rechtsbündig (38), Kreispfeil und Restzeit bis zum Reset (106, gedämpft);
  erst Session, Woche und Modell-Wochenlimits wie in der Leiste, dann die weiteren
  („Woche Opus“). So stehen die Werte über Zeilen und Konten hinweg untereinander.
  Unbekannt oder hinter dem Reset: „—“ ohne Balken; ein alter Wert macht die Limits matt,
  „Stand vor … · alter Wert“ und ein Abruffehler stehen als Zeile darunter (10 px, der
  Fehler in der Fehlerfarbe). Das **Standardkonto** ist der ganze Block: Overlay, Rand
  innen 1 px hl-high, links ein Streifen 3 in der Kontofarbe; kein Haken, Screenreader
  hören es über `aria-checked`. Ein **Konto im Limit** (Session oder Woche bei 100 %,
  nicht ein einzelnes Modell) ist eine einzige Zeile in der Fläche von „verloren“ mit
  Rand in der Fehlerfarbe: Name, Zahl der Agenten (nur wenn sie ganz passt), rechts fett
  „Woche voll · frei in 5 Std. 20 Min.“ und ein Winkel nach unten. Ein Klick klappt sie
  auf: getönt bleibt sie, rechts steht „Woche voll“, das volle Limit zeigt seine Restzeit
  fett, der Winkel zeigt nach oben; ein weiterer Klick klappt sie wieder zu. Ein Konto im
  Limit lässt sich hier nicht zum Standard machen: Aufklappen heißt nachsehen, und ein
  Standard im Limit schickte alle Agenten in die Sperre. Beim Öffnen ist alles wieder
  zugeklappt. Nicht angemeldet steht statt der Limits „nicht angemeldet“, der Block ist
  matt. Klick macht das Konto zum Standard und schließt die Liste. Unter einer Haarlinie
  „+ Konto hinzufügen“ (öffnet die Einstellungen). Der Hover-Text der Nutzung in der
  Leiste bleibt im Panel.
- Die Kontenliste geht nur durch einen Klick auf den Knopf auf und nimmt dann den
  Tastaturfokus (Panel, Griff und Tooltip nehmen ihn nie). Sie schließt mit einem zweiten
  Klick auf den Knopf, einem Klick irgendwo anders, Escape, der Wahl eines Kontos, wenn das
  Panel einklappt oder seine Größe ändert und wenn der Zeiger Panel und Liste länger als
  1,5 s verlassen hat. Solange sie offen ist, klappt das Panel nicht ein. Danach hat das
  Fenster den Fokus wieder, das ihn vorher hatte.
- **Hinweis über der Leiste**, wenn das Limit des Standardkontos erreicht oder es nicht
  mehr angemeldet ist („Privat ist nicht angemeldet.“): wie der
  Hinweis im Einstellungsfenster (Pigment von „Rückfrage“ 22 % über Panel, Schrift Ink,
  11,5 px halbfett, Radius 10), rechts der Knopf „Auf <Name> wechseln“ (Fläche Ink,
  Schrift Panel), wenn ein Konto frei ist.
- Beide Listen schließen mit Escape oder einem Klick daneben, die Pfeiltasten wandern
  durch die Zeilen (die Liste an der Pille steht weiter im Panel). Ein abgelehnter Befehl steht als Satz in der Liste, in der geklickt
  wurde.
- **Einstellungen, Abschnitt „Konten“**: unter „Deck“, sobald es Konten gibt (bei Agenten
  in WSL nicht). Im Kopf rechts der Knopf „+ Konto“ (Tooltip: öffnet die Anmeldung im
  Browser). Je Konto eine Zeile im Raster `10px 76px 1fr auto 22px`: Farbpunkt, Name fett
  (sieht aus wie Text, unter der Maus und im Fokus ein Feld; höchstens 8 Zeichen),
  Zustand („angemeldet“, „nicht angemeldet“, atmend „Anmeldung läuft im Browser …“; die
  Mail im Tooltip), „✓ Standard“ oder der Knopf „Als Standard“ bzw. „Anmelden“, rechts
  „×“ zum Entfernen (Hover in der Fehlerfarbe; nicht beim ersten und nicht beim
  Standardkonto). Keinen Verbrauch: den zeigt die Leiste. Keine Wahl beim Limit: ein
  volles Standardkonto gibt den Standard von selbst ab (`docs/BETRIEB.md`, „Konten“).

## Tooltip

Nach ≈ 500 ms Hover über einer Karte: Fläche im Kartengrund, Rand hl-med, Radius 10,
max. 360 px. Ganz oben klein (11 px, gedämpft) die Herkunft „Repo · Fenster A · A2“, bei
einem worktree darunter „↳ wt/<Ordner>“; dann Ticket und PR (Ticketfarbe, je mit der
Herkunft klein dahinter: zugewiesen, Branch, Ordner, Claude Code, Titel, Chat), darunter die
KI-Zusammenfassung (IBM Plex Sans 13 px), solange sie rechnet die letzte Frage gedämpft.
Bleibt auf dem Monitor der Karte. Blendet ein und aus wie die Kontenliste („Bewegung“).

## Bewegung

Wenige Dauern und zwei Kurven, als CSS-Variablen in `app/src/styles/base.css`; das Panel
gleitet in Rust mit denselben Werten (`deck_core::panel_skin`, `panel_motion`).

| Variable | Wert | Wofür |
|---|---|---|
| `--motion-quick` | 120 ms | Hover, Farbe kleiner Knöpfe |
| `--motion-enter` | 150 ms | Einblenden: Tooltip, Kontenliste, neue Kachel |
| `--motion-exit` | 90 ms | Ausblenden: Tooltip, Kontenliste, verschwundene Kachel |
| `--motion-move` | 180 ms | Kacheln und Blöcke rücken an ihren neuen Platz |
| `--motion-land` | 140 ms | gezogene Kachel landet |
| `--motion-blend` | 400 ms | Zustandsfarbe überblenden (keine Bewegung) |
| `--ease-out` | `cubic-bezier(0.22, 1, 0.36, 1)` | was ankommt: Panel aus, Einblenden, Rücken |
| `--ease-in` | `cubic-bezier(0.4, 0, 1, 1)` | was geht: Ausblenden |

- **Nichts springt, was der Nutzer verfolgen soll.** Kacheln, die durch Schließen,
  Hinzufügen oder eine Reihenfolge aus Rust den Platz wechseln, gleiten dorthin
  (`useFlip`); eine neue Kachel blendet aus 94 % Größe ein, eine verschwundene an ihrer
  alten Stelle aus. Was beim Öffnen des Panels schon da ist, kommt nicht herein.
- **Eigene Fenster blenden erst ein, wenn Rust sie gezeigt hat** (`deck://overlay-shown`):
  das erste Bild eines frisch gezeigten Fensters ist oft noch das alte oder halb
  gezeichnet. Beim Verbergen blenden sie aus, das Fenster geht danach.
- **„Animationen anzeigen“ aus** (Windows, kommt als `prefers-reduced-motion` an): alle
  Dauern außer Farbe und Hover sind 0, das Panel steht sofort offen oder zu.
- **Eingeklappt ruht alles.** Das Panel hält seine Animationen an (Atmen, Aufblühen), der
  Griff atmet weiter.

## Anzeige beim Diktieren

Pille (34 px hoch, Kartengrund, Rand 1 px hl-high) unten in der Mitte des Agenten, über
seinem Eingabefeld (`#/dictation`, `styles/dictation.css`). Beim Zuhören fünf Balken in der
Farbe von „Getrennt“, die dem Pegel folgen, mit Umschalt dazu „ohne Glätten“; danach ein
blinkender Punkt, bis der Text da ist. Meldungen stehen 3,5 s. Klicks gehen durch.

## Einstellungen

Eigenes Fenster im Papier-Look: Grund in Panelfarbe, Segmente auf dem Overlay (gewählt
hell als Blatt im Kartengrund, dunkel eine Stufe heller). Die Höhe folgt dem Inhalt
(`useDialogFit`), höchstens bis zur Arbeitsfläche, darüber rollt es.

**Aufs Nötigste** (seit 09.12.2026, Variante „A Zeilen“): ein Fenster, eine Spalte, 480 breit, jede Einstellung
eine Zeile im Raster `88px 1fr` (Name links 12 px, die Bedienung rechts; Segmente 26 px
hoch, Felder 32 px). Abschnittstitel klein in Versalien (11 px, halbfett, gedämpft),
Abschnitte durch Haarlinien getrennt. Unter den Zeilen stehen keine Erklärungen. Oben
rechts steht die Version, nach einer Änderung kurz „Gespeichert“ oder der Fehler:

- **Neue Agenten**: Modell („Standard“ = ohne `--model`), Modus, Effort.
- **Deck**: Hell/Dunkel „System | Hell | Dunkel | Sonne“ (englisch „Sun“), Andocken,
  Auto-Compact „An | Aus“, Updates.
- **Konten** (eigener Abschnitt weiter oben).
- **Einmal einrichten**, zugeklappt: Repos-Ordner als Pfad in Plex Mono auf dem Overlay
  (zu lang: vorn gekürzt) mit „Ändern…“ darin, „Agenten in“ Windows | WSL (samt Distro),
  Sprache, ORPHEUS (Zustand und „Verbinden“ bzw. „Trennen“) und, sobald verbunden, die
  Diktiertaste mit „Ändern“, darunter die Zeilen von Erweiterungen (`SettingsView.extras`, ohne eigenen
  Titel, in der Reihenfolge, in der Rust sie meldet). Der Kern bringt keine mit.

Unten eine Fußzeile aus leisen Knöpfen (`tool-btn`): links „Einrichtung ▸/▾“ klappt den
letzten Abschnitt auf und zu (die Oberfläche merkt es sich, `localStorage`), rechts
„Tastenkürzel“, „Neu starten“, „Beenden“ (das Deck endet, die Agenten laufen weiter;
weggelegte Fenster kommen vorher zurück).

**Ein- und Ausschalter nur für Auto-Compact und Updates.** Was das Deck sonst kann, läuft: Chats nach einem
Neustart wiederherstellen, Standby-Ablage, beim Limit von selbst das Konto wechseln. Ein
Startmodus „Auto“ ist der Modus „Auto“ (Claude Code liest ihn aus `settings.json`), kein
Tastendruck des Decks. Den Ort für „Sonne“ nimmt das Deck aus der Zeitzone von Windows,
eine Auswahl dafür gibt es nicht. Wer etwas Neues ins Fenster bringen will, prüft zuerst,
ob es nicht einfach immer gelten kann.

Taugt der Repos-Ordner nicht (nicht gewählt, nicht gefunden, kein git-Repo darin), steht
unter der Kopfzeile ein Hinweis in der Farbe von „Rückfrage“ (Fläche Pigment 22 % über
Panel, Schrift Ink, halbfett, Radius 10), und die Ordnerzeile trägt einen Ring im
Pigment, ihr Name die Ink-Farbe; „Einmal einrichten“ steht dann offen, und der Knopf in
der Fußzeile ruht, bis der Ordner taugt. Das Deck öffnet das Fenster dann beim Start selbst.
Kein Speichern-Knopf: jede Änderung gilt sofort, ein kurzes „Gespeichert“ bestätigt.

**Kein Dialog zeigt von sich aus einen Rollbalken** (Einstellungen, Tastenkürzel, Ticket
und jeder neue): das Fenster ist so hoch wie sein Inhalt (`useDialogFit` +
`fit_dialog`). Gerollt wird nur, wenn der Inhalt höher als der Bildschirm ist. Wer einem
Dialog Zeilen hinzufügt oder einen neuen baut, prüft das am Screenshot.

Bewusst **nicht** (seit 09.11.2026): kein Warnsatz und kein Rot bei Bypass, kein Ring um
den Chat, kein „Repo öffnen“. Der Repos-Ordner war vom 09.11. bis 17.11.2026 ebenfalls
draußen, weil nur der Autor das Deck benutzte. Diese Entscheidung ist zurückgenommen:
seit andere das Deck installieren, darf nichts Persönliches fest
eingebaut sein, und der Ordner muss sich ohne Handarbeit an `deck_settings.json`
einstellen lassen. Ein Feld für ein Jira-Projekt gibt es in dieser Ausgabe nicht: das
Deck erkennt Tickets an ausgeschriebenen Keys (`docs/DATEIEN.md`).

## Schrift und Texte

IBM Plex Mono für alles (mitgeliefert, `@fontsource/ibm-plex-mono` 400–700), IBM Plex Sans
für Prosa: Sessiontitel und Zusammenfassung (`@fontsource/ibm-plex-sans` 400, 600).
Deutsch und Englisch, je nach Spracheinstellung. Keine Gedankenstriche („—“, „–“) in
sichtbaren Texten.
