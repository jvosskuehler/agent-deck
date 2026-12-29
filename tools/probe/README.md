# Messstand: Fensterabläufe des Decks messen

Misst in einer Windows-VM unter KVM/libvirt, wie das Deck Agentenfenster öffnet, schließt,
umordnet, holt und versteckt. Nie auf
dem eigenen Rechner: die Abläufe nehmen Fokus und Maus.

## Teile

| Datei | Wo | Was |
|---|---|---|
| `guest/Probe.cs` | VM | Ereignisprotokoll (WinEvent-Hook: Lage, Zeigen, Verstecken, Vordergrund der Terminals und der Hilfsfenster des Decks, QPC-Zeit), Sync-Feld oben links (12 × 12 Pixel), Tasten, Auflösung, Skalierung |
| `guest/fake-claude.ps1` | VM | Attrappe statt Claude (als `claude.ps1` im PATH): Vollbild-Oberfläche, zeichnet nach jeder Größenänderung neu, meldet einen Zustand (Ring in Farbe), zwei Marken in Slot-Farbe für die Videoauswertung |
| `guest/scenario.ps1` | VM | ein Ablauf: `new`, `close`, `focus`, `gather`, `reorder`, `resize` (Skalierung 125 % und zurück), `idle` (Kosten im Leerlauf); Phase `setup` stellt die Ausgangslage her, `run` misst (mit `-Load n`: n Rechenschleifen dazu) |
| `guest/bursts.ps1` | VM | mehrere neue Chats schnell hintereinander und neue Chats mitten in anderen Abläufen (Tabelle unten) |
| `guest/gridmove.ps1` | VM | einen Chat am Griff an einen anderen Platz im Raster ziehen (echte Maus), Gegenprobe per Ziehen im Panel; je Zug Fotos, Ereignisprotokoll und Lage von Fenstern, Panel, `slot_order.json`, `restore.json` |
| `guest/kvm.ps1` | VM | Monitorwechsel (KVM): vier Chats auf zwei Bildschirme verteilen, den zweiten ab- und in Stufen wieder anstecken (`-Cycles n`, `-Covered`: Editor davor, `-Maximized`, `-Busy`: dazwischen einen Chat verschieben, einen verstecken, einen neuen starten), jede Lageänderung mit Zeit. Braucht den virtuellen Monitor usbmmidd in der VM |
| `guest/deck.ps1` | VM | Deck mit DevTools-Port starten (`AGENT_DECK_DEVTOOLS_PORT`, `ui_windows.rs`), Befehle der Oberfläche aufrufen (`invoke` wie ein Klick), Kosten lesen |
| `guest/accounts.ps1` | VM | Hilfen für die Prüfung mehrerer Konten: echte Mausklicks auf Elemente der Oberfläche, Bildschirmfoto in echten Pixeln, Anmeldung eines Kontos nachstellen, Nutzung vorgeben, Aufrufe der Attrappe lesen |
| `guest/restore.ps1` | VM | Chats nach einem Neustart des Rechners: zwei Blöcke, zweites Konto, zwei Chats in der Ablage herstellen, über Kachel oder Alt+F4 schließen, nur das Deck neu starten, Befund samt Foto (`restore.json`, `standby.json`, Aufrufe der Attrappe, Log). Neu gestartet wird von außen (`shutdown /r`, `shutdown /s` mit `virsh start`, `virsh destroy`) |
| `guest/blocker.ps1` | VM | hält das Herunterfahren auf (`WM_QUERYENDSESSION` mit FALSE, `ShutdownBlockReasonCreate`) und schreibt alle 50 ms mit, wann Konsolen, Terminals und Deck zugehen; Start mit `restore.ps1 -Step blocker -Arg <s>`, Herunterfahren ohne Zwang mit `-Step shutdown-soft` (über SSH käme es als `ENDSESSION_CRITICAL`) |
| `guest/session.ps1` | VM | Skript in der Desktop-Sitzung ausführen (SSH läuft in Sitzung 0 ohne Bildschirm) |
| `guest/prepare.ps1`, `guest/install-deck.ps1` | VM | einmal: Desktop einfarbig Magenta, Attrappe, Repos-Ordner; je Stand: Paket installieren |
| `host/vncrec.py` | Host | Bildschirm der VM von außen über QEMU-VNC aufnehmen (60-Bilder-Raster, echte Auflösung ~30 ms) |
| `host/analyze.py`, `host/analyze_video.py`, `host/burst.py` | Host | Kennzahlen aus Protokoll und Video; Anzahl, Reihenfolge und Zeit bis tippbereit der Burst-Abläufe |
| `host/timeline.py` | überall | Ereignisprotokoll lesbar, Zeiten ab der Marke (zur Ursachensuche) |
| `host/table.py`, `host/sidebyside.py` | Arbeitsrechner, Host | Tabelle eines oder zweier Stände; Vorher/Nachher-Video nebeneinander |
| `run.sh` | Arbeitsrechner (Git Bash) | ein Ablauf von vorn bis hinten, Ergebnis nach `docs/messung/<label>/<ablauf>/` |
| `all.sh`, `reanalyze.sh`, `videos.sh` | Arbeitsrechner | alle Abläufe eines Stands (ohne und mit Last); Neuauswertung auf dem Host; Videos vorher/nachher |
| `vm.sh` | Arbeitsrechner | welcher Host (`DECK_PROBE_HOST`, SSH-Ziel) und welche VM misst (`DECK_PROBE_VM`, Vorgabe `deck-probe`), ihr VNC-Port und der Arbeitsordner auf dem Host |

## Einrichten (einmal)

1. VM: Windows Server unter libvirt/KVM, Name `deck-probe`, 8 GB, 6 Kerne, per SSH unter
   ihrem Namen erreichbar (`~/.ssh/config`); in der libvirt-Beschreibung `<model type='vga' vram='32768'><resolution x='1920' y='1080'/></model>`
   (sonst 1280×800, der Basic Display Adapter kann die Auflösung nicht selbst ändern).
2. In der VM nach `C:\probe`: `ffmpeg` ist nicht nötig, aber PowerShell 7
   (`C:\Program Files\PowerShell\7`), die Dateien aus `guest/`; dann
   `session.ps1 -File C:\probe\prepare.ps1`.
3. Host (`DECK_PROBE_HOST`): `~/deckprobe/venv` mit `numpy` und `imageio-ffmpeg` (`uv venv`, `uv pip install`).
   VNC-Port der VM: `virsh -c qemu:///system vncdisplay deck-probe` (:3 = 5903).
4. Paket bauen (`tools\package.ps1 -OutDir …`), nach `C:\probe\` kopieren,
   `session.ps1 -File C:\probe\install-deck.ps1 -Params "C:\probe\<paket>.zip -Fresh"`.

## Messen

```bash
tools/probe/run.sh base new          # Ausgangsstand, neuer Agent
tools/probe/run.sh base gather 6     # dasselbe unter Last (6 Rechenschleifen)
tools/probe/all.sh v5 6              # alles für einen Stand, danach die Tabelle
python tools/probe/host/table.py docs/messung/base docs/messung/v5   # vorher → nachher
tools/probe/videos.sh base v5        # Videos nach docs/messung/videos/
```

Zwei Stände vergleichen: Paket je Stand bauen, nacheinander installieren
(`install-deck.ps1`, ohne `-Fresh` bleiben die Agenten offen) und messen.

Eine andere VM als `deck-probe` (etwa weil dort gerade jemand misst):
`DECK_PROBE_VM=deck-install tools/probe/all.sh v5 6`. Den VNC-Port fragt `vm.sh` bei
libvirt nach, Läufe und Auswertung liegen auf dem Host dann unter `~/deckprobe-<VM>`.
Andere Abläufe als die Vorgabe: `DECK_PROBE_SCENARIOS="burst burst-half"`.

| Ablauf | Ausgangslage | Was passiert |
|---|---|---|
| `burst` | leerer Block | 5 Klicks auf ＋ im Abstand von 400 ms |
| `burst-half` | 2 Agenten | 4 Klicks, 450 ms Abstand (auf 2 × 3) |
| `burst-two` | je 1 Agent in Block A und B | 5 Klicks abwechselnd A, B, A, B, A |
| `open-open` | 2 Agenten | 2 Klicks, 300 ms Abstand |
| `close-open` | 3 Agenten | Klick, 300 ms später A2 schließen |
| `reorder-open` | 3 Agenten | Klick, 300 ms später A3, A1, A2 sortieren |
| `open-reorder` | 3 Agenten | A3, A1, A2 sortieren, 100 ms später Klick |
| `open-standby` | 3 Agenten, Ablage an, A2 weggelegt | Klick |

Zusätzlich je Ablauf in `metrics.json` unter `burst`: `count_ok` (so viele Fenster wie
erwartet, keines doppelt), `order_ok` (alte Lage, dann Klickreihenfolge), `first_ready_ms`
und `all_ready_ms` (erster Klick bis zur ersten bzw. letzten Zeichnung einer neuen
Attrappe). Je Abschnitt neu: `veil_count`, `veil_total_ms` (alle Vorhänge zusammen),
`fg_changes` (Vordergrundwechsel zwischen Terminals), `first_new_visible_ms` (erstes neues
Fenster sichtbar ohne Vorhang).

`metrics.json` je Ablauf: `events` (aus dem Protokoll, exakt) und `video` (vom
Bildschirm). Wichtigste Zahlen je Abschnitt: `visible_moves` (sichtbare Lagewechsel
aller Fenster; ideal = Zahl der Fenster, die umziehen), `intermediate` (Zwischenlagen,
Ziel 0), `reversals` (Hin und Her, Ziel 0), `ring_missing_ms`/`ring_stray_ms` (aus
der Zeit der Statusringe um die Agentenfenster; seit es sie nicht mehr gibt, immer 0), `veil_ms` (Dauer unter dem Vorhang),
`hole_frames` (Bilder mit Desktop zwischen den Fenstern).

Gemessen wird außerdem `info.json`: CPU-Zeit und Arbeitsspeicher von `agent-deck.exe`
(`deck_exe_*`), samt WebView2 (`deck_*`) und der Agentenprozesse vor und nach dem Ablauf.

## Bewegungen messen

Ein- und Ausklappen, Tooltip, Kontenliste, Kacheln (neu, zu, umsortiert, Zustand) und
Leerlauf, je Ablauf ein Video von außen und `motion.json` (`host/motion.py`: Reaktion,
Dauer, aktive Bilder, größter Schritt, Umwege, Pausen, beim Klappen Lage der Vorderkante).

```bash
tools/probe/motion.sh ~/messung base             # alle Abläufe, Ausgangsstand
tools/probe/motion.sh ~/messung v2 panel tip     # nur diese
```

In der VM sind Bewegungen nur grob zu sehen (WARP, QEMU frischt alle ≈ 33 ms auf);
wie flüssig es wirklich ist, zeigt erst ein Rechner mit Grafikkarte.

## Konten prüfen

Mehrere Konten lassen sich mit der Attrappe durchspielen, nur die echte Anmeldung nicht:
`claude auth login` wartet in der Attrappe, bis `Complete-SignIn <id> <mail>` die Dateien
einer Anmeldung in den Konto-Ordner legt. Die Attrappe schreibt jeden Aufruf nach
`C:\probe\launch\<slot>.jsonl` (Argumente samt `--resume`, `CLAUDE_CONFIG_DIR`,
`AGENT_DECK_ACCOUNT`); `Set-FakeStatus <slot> idle|done|thinking|waiting` gibt ihren
Zustand vor (ein Umzug wartet auf das Ende der Antwort), `Set-FakeUsage` die Nutzung
eines Kontos (`-Fable` mit dem Wochenlimit des Modells, `-AgeMin` alt, `-ExpiredSession`
mit zurückgesetzter Session). Die Attrappe nennt in ihrer ersten Zeile das Konto
(`AGENT_DECK_ACCOUNT`) wie die Statuszeile eines echten claude. `Set-FakeLimit <slot>` lässt den Chat in sein Limit laufen (Meldung bleibt
auf „arbeitet“ stehen, das Transcript endet mit der Fehlermeldung der API),
`Set-FakeReport` lässt die Attrappe verstummen und schreibt ihre letzte Meldung selbst
(ein echtes claude meldet nur bei Ereignissen, nach `--resume` gar nicht),
`Start-FakeBackground` gibt dem Agenten einen Hintergrundbefehl, `Set-FakeResumeFails`
lässt das nächste `--resume` sofort scheitern, `Clear-Fake` nimmt alles wieder weg. Bedient wird mit echter Maus (`Open-Panel`, `Click-Element`), fotografiert
mit `Save-Shot`. Ein natives Menü der Kachel hält den Hauptthread an: bleibt es länger als
60 s offen, startet `ui_watch` das Deck neu.

Grenzen: die VM hat keine GPU (DWM und Fokus-Rahmen laufen auf WARP), das Bildschirmfoto
des Vorhangs (`BitBlt`) ist dort langsamer als auf echter Hardware. Die Attrappe startet
in Millisekunden; die Zeit bis tippbereit mit echtem Claude braucht eine Anmeldung.
