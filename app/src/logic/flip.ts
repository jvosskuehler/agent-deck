// Kacheln und Blöcke rücken weich an ihren neuen Platz, statt zu springen (FLIP: alte und
// neue Lage vergleichen, dann von der alten zur neuen gleiten). Hier nur die Rechnung, was
// sich wie bewegt; angewandt wird sie in views/panel/useFlip.ts.

/** Lage eines Elements in seinem Behälter (CSS-Pixel, ohne Transform). */
export interface Spot {
  x: number;
  y: number;
  w: number;
  h: number;
}

export type FlipStep =
  | { kind: "move"; key: string; dx: number; dy: number }
  | { kind: "enter"; key: string }
  | { kind: "leave"; key: string; spot: Spot };

/**
 * Was zwischen zwei Ständen zu bewegen ist. Ohne vorigen Stand (erstes Zeichnen) nichts:
 * was beim Öffnen schon da ist, kommt nicht herein. Ändert sich die Größe der Elemente
 * (Spalten, Zoom), ist das ein neues Raster und kein Umzug, dann steht alles sofort.
 */
export function flipSteps(before: ReadonlyMap<string, Spot> | null, after: ReadonlyMap<string, Spot>): FlipStep[] {
  if (!before) return [];
  for (const [key, now] of after) {
    const was = before.get(key);
    if (was && (Math.abs(was.w - now.w) >= 1 || Math.abs(was.h - now.h) >= 1)) return [];
  }
  const steps: FlipStep[] = [];
  for (const [key, now] of after) {
    const was = before.get(key);
    if (!was) {
      steps.push({ kind: "enter", key });
      continue;
    }
    const dx = was.x - now.x;
    const dy = was.y - now.y;
    if (Math.abs(dx) >= 1 || Math.abs(dy) >= 1) steps.push({ kind: "move", key, dx, dy });
  }
  for (const [key, spot] of before) {
    if (!after.has(key)) steps.push({ kind: "leave", key, spot });
  }
  return steps;
}

/** Dauer aus einer CSS-Variable wie „180ms“ oder „0.18s“; unlesbar oder leer = 0. */
export function durationMs(value: string): number {
  const v = value.trim();
  const n = Number.parseFloat(v);
  if (!Number.isFinite(n) || n <= 0) return 0;
  return v.endsWith("ms") ? n : v.endsWith("s") ? n * 1000 : n;
}
