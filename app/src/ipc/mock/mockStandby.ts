// Beispieldaten der Standby-Ablage für den Browser ohne Tauri, so wie Rust sie schickt.
//
// Links zwei Langläufer (A2 denkt mit Plan und Balken, B1 ist fertig und blinkt), rechts
// zwei brachliegende (A5, C2, idle). Im Browser folgt kein Rust dem Zeiger, darum gibt
// es feste Szenen: `?standby=rest|grip|left|right|drag|drop` oder
// `window.__deckMock.setStandby(...)`.

import type { StandbyCard } from "../../bindings/StandbyCard";
import type { StandbyGhost } from "../../bindings/StandbyGhost";
import type { StandbyMark } from "../../bindings/StandbyMark";
import type { StandbyView } from "../../bindings/StandbyView";
import type { Lang } from "../../logic/i18n";
import { MARK } from "../../logic/standby";

export const STANDBY_SCENES = ["rest", "grip", "left", "right", "drag", "drop"] as const;

/**
 * rest: nur die Kanten der Marken. grip: Griff am Fenster unter dem Zeiger. left/right:
 * Marken ausgefahren, Karte offen. drag: Fenster am Griff gezogen, freier Platz auf
 * beiden Seiten und Umriss im Raster. drop: der Platz links nimmt an.
 */
export type StandbyScene = (typeof STANDBY_SCENES)[number];

export function standbyScene(name: string | null): StandbyScene {
  return STANDBY_SCENES.find((s) => s === name) ?? "rest";
}

/** Abstand von Marke zu Marke im Stapel (40 hoch, 5 Luft). */
const STEP = MARK.height + 5;

/** Oberkanten eines Stapels aus `count` Marken, senkrecht mittig in der Bühne. */
function stack(count: number, stageHeight: number): number[] {
  const y0 = Math.round((stageHeight - (count * STEP - 5)) / 2);
  return Array.from({ length: count }, (_, i) => y0 + i * STEP);
}

const de = (lang: Lang, german: string, english: string) => (lang === "en" ? english : german);

function cardLeft(lang: Lang, y: number): StandbyCard {
  return {
    side: "left",
    slot: "A2",
    status: "thinking",
    y,
    title: de(lang, "Abrechnungslauf auf den neuen Zähler umstellen", "Move the billing run to the new counter"),
    refs: "DEMO-4116 #347",
    since: de(lang, "seit 1 h 12 min", "for 1 h 12 min"),
    stand: "",
    plan: {
      step: de(lang, "Integrationstests laufen", "Running integration tests"),
      rest: de(lang, "noch ca. 25 min", "about 25 min left"),
      percent: "62 %",
      count: de(lang, "Schritt 3 von 5", "step 3 of 5"),
      segments: [
        { share: 2, state: "done" },
        { share: 5, state: "done" },
        { share: 8, state: "current" },
        { share: 3, state: "open" },
        { share: 2, state: "open" },
      ],
    },
    bars: [
      { label: de(lang, "Testlauf", "Test run"), value: "214 / 380", kind: "count", percent: 56 },
      { label: de(lang, "CI für PR #347", "CI for PR #347"), value: de(lang, "läuft", "running"), kind: "wait", percent: 0 },
      { label: de(lang, "Dev-Server", "Dev server"), value: "Port 5116", kind: "steady", percent: 0 },
    ],
    rows: [
      { label: de(lang, "Auftrag", "Task"), text: de(lang, "Zähler je Lizenz statt je Konto, alte Werte übernehmen.", "Count per licence instead of per account, keep old values.") },
      { label: de(lang, "Zuletzt", "Latest"), text: de(lang, "Migration geschrieben, 3 Tests angepasst.", "Wrote the migration, adjusted 3 tests.") },
    ],
    cache: null,
  };
}

function cardRight(lang: Lang, y: number): StandbyCard {
  return {
    side: "right",
    slot: "C2",
    status: "idle",
    y,
    title: de(lang, "Hinweistext im Anmeldedialog kürzen", "Shorten the hint in the sign-in dialog"),
    refs: "DEMO-4189",
    since: de(lang, "seit gestern", "since yesterday"),
    stand: de(lang, "wartet auf Freigabe der Texte", "waiting for the copy to be approved"),
    plan: null,
    bars: [],
    rows: [
      { label: de(lang, "Wartet auf", "Waiting for"), text: de(lang, "Rückmeldung aus dem Produktteam zu zwei Varianten.", "Feedback from the product team on two variants.") },
      { label: de(lang, "Danach", "Then"), text: de(lang, "Variante einbauen und PR stellen.", "Build the chosen variant and open the PR.") },
    ],
    cache: de(lang, "Cache kalt · der nächste Zug liest alles neu ein", "Cache cold · the next turn reads everything again"),
  };
}

/** Der Stand einer Szene, mit Lagen passend zur Größe der Bühne (im Browser: des Fensters). */
export function standbyView(scene: StandbyScene, lang: Lang, stage: { width: number; height: number }): StandbyView {
  const dragging = scene === "drag" || scene === "drop";
  // Beim Ziehen rückt B1 nach unten: das gezogene A3 bekommt seinen Platz nach Namen.
  const leftY = stack(dragging ? 3 : 2, stage.height);
  const rightY = stack(dragging ? 3 : 2, stage.height);
  const mark = (slot: string, status: StandbyMark["status"], y: number, over: Partial<StandbyMark> = {}): StandbyMark => ({
    slot, status, y, on: false, blink: false, progress: null, lifted: false, leaving: false, ...over,
  });
  const ghost = (y: number, hot: boolean): StandbyGhost => ({ slot: "A3", status: "waiting", y, hot });

  const view: StandbyView = {
    left: {
      marks: [
        mark("A2", "thinking", leftY[0], { progress: 62, on: scene === "left" }),
        mark("B1", "done", leftY[dragging ? 2 : 1], { blink: true }),
      ],
      out: scene === "left" || dragging,
      ghost: dragging ? ghost(leftY[1], scene === "drop") : null,
    },
    right: {
      marks: [mark("A5", "idle", rightY[0]), mark("C2", "idle", rightY[1], { on: scene === "right" })],
      out: scene === "right" || dragging,
      ghost: dragging ? ghost(rightY[2], false) : null,
    },
    card: null,
    grip: null,
    outline: null,
    dragging,
  };
  if (scene === "left") view.card = cardLeft(lang, leftY[0] + MARK.height / 2);
  if (scene === "right") view.card = cardRight(lang, rightY[1] + MARK.height / 2);
  if (scene === "grip") view.grip = { slot: "A3", x: Math.round(stage.width / 2), y: 0, status: "waiting" };
  if (scene === "drag") {
    // Die mittlere Zelle eines Rasters aus 3 × 2 Fenstern.
    const w = Math.round(stage.width / 3);
    view.outline = { x: w, y: 0, w, h: Math.round(stage.height / 2), status: "waiting" };
  }
  return view;
}
