import { describe, expect, it } from "vitest";
import type { StandbyMark } from "../bindings/StandbyMark";
import {
  barLook,
  cardShift,
  cardTop,
  ghostLook,
  gripBox,
  markBackground,
  markLook,
  markOffset,
  markRadius,
  outlineBox,
  pillTop,
  segmentFill,
  sideOf,
  stripePercent,
} from "./standby";

const mark = (over: Partial<StandbyMark> = {}): StandbyMark => ({
  slot: "A2",
  status: "thinking",
  y: 300,
  on: false,
  blink: false,
  progress: null,
  lifted: false,
  leaving: false,
  ...over,
});

describe("Marke am Rand", () => {
  it("schaut in Ruhe 5 px heraus, blinkend 12 px, ausgefahren ganz", () => {
    expect(markOffset(false, false)).toBe(-17);
    expect(markOffset(false, true)).toBe(-10);
    expect(markOffset(true, false)).toBe(0);
    expect(markOffset(true, true)).toBe(0);
  });

  it("rundet nur die Ecken weg von der Bildschirmkante", () => {
    expect(markRadius("left")).toBe("0 7px 7px 0");
    expect(markRadius("right")).toBe("7px 0 0 7px");
  });

  it("nimmt den Zeiger auch in Ruhe an, herausgezogen nicht", () => {
    expect(markLook(mark(), "left", false, "light").interactive).toBe(true);
    expect(markLook(mark(), "left", true, "light").interactive).toBe(true);
    expect(markLook(mark({ lifted: true }), "left", true, "light").interactive).toBe(false);
  });

  it("wird breiter und bekommt einen Ring in der Ink-Farbe, wenn ihre Karte offen ist", () => {
    const quiet = markLook(mark(), "left", true, "light");
    expect(quiet.width).toBe(22);
    expect(quiet.boxShadow).toBe("0 0 0 1px var(--hl-high)");
    const on = markLook(mark({ on: true }), "left", true, "light");
    expect(on.width).toBe(27);
    expect(on.boxShadow).toBe("0 0 0 1.5px #2d5d95, 0 8px 18px -6px rgba(87, 82, 121, 0.45)");
  });

  it("blinkt im Pigment und tritt beim Herausziehen zurück", () => {
    expect(markLook(mark(), "left", false, "light").blink).toBeNull();
    expect(markLook(mark({ status: "done", blink: true }), "left", false, "dark").blink).toBe("#86d2a3");
    expect(markLook(mark({ lifted: true }), "left", true, "light").opacity).toBe(0.35);
    expect(markLook(mark(), "left", true, "light").opacity).toBe(1);
  });

  it("klappt weg, wenn ihr Chat ins Raster zurückkehrt", () => {
    const look = markLook(mark({ lifted: true, leaving: true }), "left", true, "light");
    expect([look.width, look.opacity, look.interactive]).toEqual([0, 0, false]);
  });

  it("schreibt den Slot in der Ink-Farbe des Zustands", () => {
    expect(markLook(mark({ status: "waiting" }), "right", true, "light").ink).toBe("#a4441c");
  });
});

describe("Streifen der Marke", () => {
  it("ist ohne gemeldeten Fortschritt voll und bleibt zwischen 0 und 100", () => {
    expect(stripePercent(null)).toBe(100);
    expect(stripePercent(0)).toBe(0);
    expect(stripePercent(62)).toBe(62);
    expect(stripePercent(140)).toBe(100);
    expect(stripePercent(-3)).toBe(0);
    expect(stripePercent(Number.NaN)).toBe(100);
  });

  it("liegt an der Innenkante: links rechts, rechts links", () => {
    expect(markBackground("thinking", 62, "left", "light")).toBe(
      "linear-gradient(to top, #4f86c6 62%, color-mix(in srgb, #4f86c6 30%, #faf4ed) 62%) right / 3px 100% no-repeat, #dce7f6",
    );
    expect(markBackground("idle", null, "right", "dark")).toBe(
      "linear-gradient(to top, #6f6b66 100%, color-mix(in srgb, #6f6b66 30%, #1d1c1b) 100%) left / 3px 100% no-repeat, #2b2927",
    );
  });
});

describe("Freier Platz beim Ziehen", () => {
  it("zeigt ein Plus auf Terminalgrund, solange Loslassen dort nicht ablegt", () => {
    expect(ghostLook({ slot: "A3", status: "waiting", y: 0, hot: false }, "light")).toEqual({
      width: 22,
      background: "#faf4ed",
      boxShadow: "inset 0 0 0 1.5px color-mix(in srgb, #a4441c 65%, transparent)",
      ink: "#a4441c",
      label: "+",
      vertical: false,
    });
  });

  it("wird zur Marke des gezogenen Fensters, sobald Loslassen dort ablegt", () => {
    const look = ghostLook({ slot: "A3", status: "waiting", y: 0, hot: true }, "dark");
    expect(look.width).toBe(27);
    expect(look.background).toBe("#4b2b1f");
    expect(look.label).toBe("A3");
    expect(look.vertical).toBe(true);
    expect(look.boxShadow).toBe("0 0 0 1.5px #f5a27c, 0 8px 18px -6px rgba(0, 0, 0, 0.7)");
  });

  it("setzt das Schildchen mittig neben den Platz", () => {
    expect(pillTop(300)).toBe(306);
  });
});

describe("Karte", () => {
  it("hängt mittig an ihrer Marke", () => {
    expect(cardTop(500, 200, 1000)).toBe(400);
  });

  it("verlässt die Bühne weder oben noch unten", () => {
    expect(cardTop(40, 200, 1000)).toBe(8);
    expect(cardTop(980, 200, 1000)).toBe(792);
  });

  it("zeigt ihren Kopf, wenn sie höher als die Bühne ist", () => {
    expect(cardTop(300, 900, 600)).toBe(8);
  });

  it("rückt nur dann aus der Mitte ihrer Marke, wenn sie sonst die Bühne verließe", () => {
    expect(cardShift(500, 201, 1000)).toBe(0);
    expect(cardShift(40, 200, 1000)).toBe(68);
    expect(cardShift(980, 200, 1000)).toBe(-88);
  });

  it("liegt links, wenn die Seite unbekannt ist", () => {
    expect(sideOf("right")).toBe("right");
    expect(sideOf("left")).toBe("left");
    expect(sideOf("")).toBe("left");
  });
});

describe("Plan und Balken", () => {
  it("färbt erledigte Schritte voll, den laufenden zu 70 %, offene zu 24 %", () => {
    expect(segmentFill("done", "#4f86c6")).toBe("#4f86c6");
    expect(segmentFill("current", "#4f86c6")).toBe("color-mix(in srgb, #4f86c6 70%, transparent)");
    expect(segmentFill("open", "#4f86c6")).toBe("color-mix(in srgb, #4f86c6 24%, transparent)");
  });

  it("zählt einen Balken in Prozent und hält ihn in der Spur", () => {
    expect(barLook("count", 56)).toEqual({ track: true, width: 56, running: false, dim: false });
    expect(barLook("count", 130).width).toBe(100);
    expect(barLook("count", -1).width).toBe(0);
  });

  it("lässt bei unbekannter Dauer ein Licht von 28 % Breite laufen", () => {
    expect(barLook("wait", 0)).toEqual({ track: true, width: 28, running: true, dim: false });
  });

  it("zeigt einen Dauerläufer ohne Spur und matt", () => {
    expect(barLook("steady", 80)).toEqual({ track: false, width: 0, running: false, dim: true });
  });
});

describe("Umriss und Griff", () => {
  it("legt den Umriss 6 px in seine Zelle", () => {
    expect(outlineBox({ x: 640, y: 0, w: 640, h: 520 })).toEqual({ left: 646, top: 6, width: 628, height: 508 });
    expect(outlineBox({ x: 0, y: 0, w: 8, h: 8 })).toEqual({ left: 6, top: 6, width: 0, height: 0 });
  });

  it("gibt dem Griff 200 × 30 Trefferfläche mittig über dem Fenster", () => {
    expect(gripBox({ x: 960, y: 40 })).toEqual({ left: 860, top: 40, width: 200, height: 30 });
  });
});
