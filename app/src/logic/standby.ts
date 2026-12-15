// Standby-Ablage: die Rechnung hinter Marken, Platzhalter, Karte, Umriss und Griff.
//
// Wo etwas liegt, entscheidet Rust (StandbyView, CSS-Pixel in der Bühne). Hier steht nur,
// was die Oberfläche daraus macht: wie weit eine Marke herausschaut, welche Farben sie
// trägt, wo die Karte hängt. Reine Funktionen, damit ein Test die Maße festhält
// (docs/DESIGN.md, „Standby-Ablage“).

import type { Status } from "../bindings/Status";
import type { StandbyGhost } from "../bindings/StandbyGhost";
import type { StandbyGrip } from "../bindings/StandbyGrip";
import type { StandbyMark } from "../bindings/StandbyMark";
import type { StandbyOutline } from "../bindings/StandbyOutline";
import { PALETTES, toneOf, type Scheme } from "./palette";

export type Side = "left" | "right";

/** Maße einer Marke (px). */
export const MARK = { width: 22, widthOn: 27, height: 40, peek: 5, peekBlink: 12 } as const;

/** Maße der Karte: Breite, Abstand zur Kante, Luft zum Rand der Bühne. */
export const CARD = { width: 344, inset: 31, margin: 8 } as const;

/** Maße des Griffs: Trefferfläche, Kapsel und ihr Abstand zur Oberkante des Fensters. */
export const GRIP = { hitWidth: 200, hitHeight: 30, width: 84, height: 5, top: 12 } as const;

/** Abstand des Umrisses zum Rand seiner Rasterzelle. */
const OUTLINE_INSET = 6;

/** Seite aus dem Vertrag (`left`/`right` als Text); alles Unbekannte liegt links. */
export function sideOf(side: string): Side {
  return side === "right" ? "right" : "left";
}

/**
 * Wie weit eine Marke gegenüber der Kante verschoben ist: ausgefahren gar nicht, in Ruhe
 * schauen nur 5 px heraus, eine blinkende 12 px, damit man sie aus dem Augenwinkel sieht.
 */
export function markOffset(out: boolean, blink: boolean): number {
  if (out) return 0;
  return -(MARK.width - (blink ? MARK.peekBlink : MARK.peek));
}

/** Ecken weg von der Bildschirmkante rund, die an der Kante bleiben eckig. */
export function markRadius(side: Side): string {
  return side === "left" ? "0 7px 7px 0" : "7px 0 0 7px";
}

/** Gemeldeter Fortschritt als Prozent des Streifens; ohne Meldung ist er voll. */
export function stripePercent(progress: number | null): number {
  if (progress === null || !Number.isFinite(progress)) return 100;
  return Math.min(100, Math.max(0, progress));
}

/**
 * Fläche einer Marke: Statusfläche, an der Innenkante ein 3-px-Streifen im Pigment. Mit
 * Fortschritt ist er von unten bis dorthin kräftig, darüber matt (Pigment zu 30 % im
 * Terminalgrund).
 */
export function markBackground(status: Status, progress: number | null, side: Side, scheme: Scheme): string {
  const tone = toneOf(status, scheme);
  const pct = stripePercent(progress);
  const soft = `color-mix(in srgb, ${tone.pig} 30%, ${PALETTES[scheme].panel})`;
  const inner = side === "left" ? "right" : "left";
  return `linear-gradient(to top, ${tone.pig} ${pct}%, ${soft} ${pct}%) ${inner} / 3px 100% no-repeat, ${tone.fill}`;
}

/** Ring und Schatten der Marke, deren Karte offen ist (auch: Platzhalter, der annimmt). */
function ringOn(status: Status, scheme: Scheme): string {
  return `0 0 0 1.5px ${toneOf(status, scheme).ink}, 0 8px 18px -6px ${PALETTES[scheme].lift}`;
}

/** Alles, was eine Marke zum Zeichnen braucht, fertig als CSS-Werte. */
export interface MarkLook {
  offset: number;
  width: number;
  background: string;
  boxShadow: string;
  ink: string;
  /** Farbe der blinkenden Ebene, `null` ohne Blinken. */
  blink: string | null;
  opacity: number;
  /**
   * Auch in Ruhe: ein Druck auf das Stück, das herausschaut, öffnet die Karte sofort. Wann
   * die Bühne überhaupt Klicks annimmt, entscheidet Rust; eine herausgezogene nimmt keine.
   */
  interactive: boolean;
}

export function markLook(mark: StandbyMark, side: Side, out: boolean, scheme: Scheme): MarkLook {
  const tone = toneOf(mark.status, scheme);
  return {
    offset: markOffset(out, mark.blink),
    width: mark.leaving ? 0 : mark.on ? MARK.widthOn : MARK.width,
    background: markBackground(mark.status, mark.progress, side, scheme),
    boxShadow: mark.on ? ringOn(mark.status, scheme) : "0 0 0 1px var(--hl-high)",
    ink: tone.ink,
    blink: mark.blink ? tone.pig : null,
    opacity: mark.leaving ? 0 : mark.lifted ? 0.35 : 1,
    interactive: !mark.lifted,
  };
}

/** Aussehen des freien Platzes beim Ziehen. */
export interface GhostLook {
  width: number;
  background: string;
  boxShadow: string;
  ink: string;
  /** Slotname, sobald Loslassen hier ablegt, sonst „+“. */
  label: string;
  vertical: boolean;
}

export function ghostLook(ghost: StandbyGhost, scheme: Scheme): GhostLook {
  const tone = toneOf(ghost.status, scheme);
  if (ghost.hot) {
    return {
      width: MARK.widthOn,
      background: tone.fill,
      boxShadow: ringOn(ghost.status, scheme),
      ink: tone.ink,
      label: ghost.slot,
      vertical: true,
    };
  }
  return {
    width: MARK.width,
    background: PALETTES[scheme].panel,
    boxShadow: `inset 0 0 0 1.5px color-mix(in srgb, ${tone.ink} 65%, transparent)`,
    ink: tone.ink,
    label: "+",
    vertical: false,
  };
}

/** Oberkante des Schildchens neben dem Platzhalter (28 hoch, mittig zur 40 hohen Marke). */
export function pillTop(ghostY: number): number {
  return ghostY + (MARK.height - 28) / 2;
}

/**
 * Oberkante der Karte: mittig auf der Marke, aber nie über den Rand der Bühne hinaus.
 * Ist die Karte höher als die Bühne, bleibt ihr Kopf sichtbar.
 */
export function cardTop(y: number, height: number, stageHeight: number, margin: number = CARD.margin): number {
  const max = stageHeight - height - margin;
  return Math.max(margin, Math.min(y - height / 2, max));
}

/**
 * Um wie viel die Karte aus der Mitte ihrer Marke rückt, damit sie in der Bühne bleibt
 * (0 = hängt mittig). Die Mitte selbst setzt das CSS (`translate: 0 -50%`): so springt
 * die Karte beim ersten Zeichnen nicht, bevor ihre Höhe gemessen ist.
 */
export function cardShift(y: number, height: number, stageHeight: number, margin: number = CARD.margin): number {
  return cardTop(y, height, stageHeight, margin) - (y - height / 2);
}

/** Farbe eines Plan-Segments: erledigt voll, laufend 70 %, offen 24 % Pigment. */
export function segmentFill(state: string, pig: string): string {
  if (state === "done") return pig;
  return `color-mix(in srgb, ${pig} ${state === "current" ? 70 : 24}%, transparent)`;
}

/** Wie eine Zeile „Was läuft“ gezeichnet wird. */
export interface BarLook {
  /** Die Zeile hat eine Spur unter dem Text. */
  track: boolean;
  /** Breite der Füllung in Prozent der Spur. */
  width: number;
  /** Die Füllung läuft als Licht von links nach rechts (Dauer unbekannt). */
  running: boolean;
  /** Dauerläufer: die ganze Zeile tritt zurück. */
  dim: boolean;
}

export function barLook(kind: string, percent: number): BarLook {
  if (kind === "steady") return { track: false, width: 0, running: false, dim: true };
  if (kind === "wait") return { track: true, width: 28, running: true, dim: false };
  return { track: true, width: Math.min(100, Math.max(0, percent)), running: false, dim: false };
}

export interface Box {
  left: number;
  top: number;
  width: number;
  height: number;
}

/** Der Umriss liegt 6 px innerhalb seiner Zelle; eine zu kleine Zelle wird nie negativ. */
export function outlineBox(o: Pick<StandbyOutline, "x" | "y" | "w" | "h">): Box {
  return {
    left: o.x + OUTLINE_INSET,
    top: o.y + OUTLINE_INSET,
    width: Math.max(0, o.w - 2 * OUTLINE_INSET),
    height: Math.max(0, o.h - 2 * OUTLINE_INSET),
  };
}

/** Trefferfläche des Griffs: 240 × 34, mittig über `x`, ab der Oberkante des Fensters. */
export function gripBox(grip: Pick<StandbyGrip, "x" | "y">): Box {
  return { left: grip.x - GRIP.hitWidth / 2, top: grip.y, width: GRIP.hitWidth, height: GRIP.hitHeight };
}
