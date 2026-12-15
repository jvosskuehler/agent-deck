import { describe, expect, it } from "vitest";
import { clampLeft, placePopover } from "./popover";

// Ein Panel mit zwei Kachelreihen: 856 breit, 330 hoch. Die Pille ist 17 hoch.
const PANEL = { left: 0, top: 0, right: 856, bottom: 330 };
const LIST = { width: 244, height: 150 };

function pill(left: number, top: number) {
  return { left, top, right: left + 56, bottom: top + 17 };
}

describe("Lage der Liste an der Pille", () => {
  it("hängt unter der Pille, ein Stück nach links gerückt, wenn darunter Platz ist", () => {
    expect(placePopover(pill(32, 26), LIST, PANEL)).toEqual({ left: 28, top: 47, maxHeight: 150, above: false });
  });

  it("klappt über die Pille, wenn darunter das Panel endet", () => {
    const place = placePopover(pill(32, 200), LIST, PANEL);
    expect(place).toEqual({ left: 28, top: 200 - 4 - 150, maxHeight: 150, above: true });
  });

  it("bleibt bei einer einzigen Kachelreihe im Panel: hochgeschoben und niedriger, wenn nötig", () => {
    const low = { left: 0, top: 0, right: 856, bottom: 130 };
    const place = placePopover(pill(32, 26), LIST, low);
    expect(place.above).toBe(false);
    expect(place.top).toBe(6);
    expect(place.maxHeight).toBe(118);
    expect(place.top + place.maxHeight).toBeLessThanOrEqual(low.bottom - 6);
  });

  it("schiebt sich nur so weit hoch wie nötig, wenn die Liste ganz hineinpasst", () => {
    const tight = { left: 0, top: 0, right: 856, bottom: 180 };
    const place = placePopover(pill(32, 26), LIST, tight);
    expect(place).toMatchObject({ top: 24, maxHeight: 150, above: false });
  });

  it("ragt an der rechten Spalte nicht über den Rand des Panels", () => {
    const place = placePopover(pill(790, 26), LIST, PANEL);
    expect(place.left).toBe(856 - 6 - 244);
  });

  it("ragt links nicht hinaus, auch wenn die Pille am Rand sitzt", () => {
    expect(placePopover(pill(2, 26), LIST, PANEL).left).toBe(6);
  });

  it("legt sich links an, wenn das Panel schmaler ist als die Liste", () => {
    const narrow = { left: 0, top: 0, right: 200, bottom: 330 };
    expect(placePopover(pill(32, 26), LIST, narrow).left).toBe(6);
  });

  it("rechnet im Koordinatensystem der Angaben, auch wenn das Panel nicht bei null beginnt", () => {
    const moved = { left: 90, top: 40, right: 946, bottom: 370 };
    expect(placePopover(pill(122, 66), LIST, moved)).toEqual({ left: 118, top: 87, maxHeight: 150, above: false });
  });

  it("achtet auf Abstand, Rand und Versatz, wenn sie vorgegeben sind", () => {
    const place = placePopover(pill(32, 26), LIST, PANEL, { gap: 10, margin: 0, shift: 0 });
    expect(place).toMatchObject({ left: 32, top: 53 });
  });
});

describe("Hover-Text der Nutzung", () => {
  it("beginnt über seinem Anker, solange er ins Panel passt", () => {
    expect(clampLeft(96, 230, 650)).toBe(96);
  });

  it("rückt nach links, statt rechts aus dem Panel zu ragen", () => {
    expect(clampLeft(96, 230, 240)).toBe(8);
    expect(clampLeft(300, 230, 500)).toBe(262);
  });
});
