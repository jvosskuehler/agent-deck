import { describe, expect, it } from "vitest";
import { durationMs, flipSteps, type Spot } from "./flip";

const at = (x: number, y: number, w = 100, h = 60): Spot => ({ x, y, w, h });
const spots = (o: Record<string, Spot>) => new Map(Object.entries(o));

describe("Kacheln rücken weich an ihren Platz", () => {
  it("beim ersten Zeichnen bewegt sich nichts, auch nichts kommt herein", () => {
    expect(flipSteps(null, spots({ A1: at(0, 0) }))).toEqual([]);
  });

  it("eine Kachel, die den Platz wechselt, gleitet von der alten Lage aus", () => {
    const before = spots({ A1: at(0, 0), A2: at(110, 0) });
    const after = spots({ A2: at(0, 0), A1: at(110, 0) });
    expect(flipSteps(before, after)).toEqual([
      { kind: "move", key: "A2", dx: 110, dy: 0 },
      { kind: "move", key: "A1", dx: -110, dy: 0 },
    ]);
  });

  it("wer stehen bleibt, bewegt sich nicht", () => {
    const s = spots({ A1: at(0, 0), A2: at(110, 0) });
    expect(flipSteps(s, new Map(s))).toEqual([]);
  });

  it("eine neue Kachel kommt herein, eine verschwundene geht an ihrer alten Lage", () => {
    const before = spots({ A1: at(0, 0), A2: at(110, 0) });
    const after = spots({ A2: at(0, 0), A3: at(110, 0) });
    expect(flipSteps(before, after)).toEqual([
      { kind: "move", key: "A2", dx: 110, dy: 0 },
      { kind: "enter", key: "A3" },
      { kind: "leave", key: "A1", spot: at(0, 0) },
    ]);
  });

  it("ein neues Raster (andere Kachelgröße) steht sofort da", () => {
    const before = spots({ A1: at(0, 0), A2: at(110, 0) });
    const after = spots({ A1: at(0, 0, 120), A2: at(0, 70, 120) });
    expect(flipSteps(before, after)).toEqual([]);
  });

  it("Bruchteile unter einem Pixel sind kein Umzug", () => {
    expect(flipSteps(spots({ A1: at(0, 0) }), spots({ A1: at(0.4, 0.5) }))).toEqual([]);
  });
});

describe("Dauern aus CSS-Variablen", () => {
  it("liest Millisekunden und Sekunden, Abgeschaltetes ist null", () => {
    expect(durationMs(" 180ms")).toBe(180);
    expect(durationMs("0.15s")).toBe(150);
    expect(durationMs("0ms")).toBe(0);
    expect(durationMs("")).toBe(0);
  });
});
