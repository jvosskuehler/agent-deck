import { describe, expect, it } from "vitest";
import { listSizes, previewOrigin } from "./accountList";

describe("Bühne der Kontenliste", () => {
  it("hält die Höhe der Liste frei, in der jedes Konto im Limit aufgeklappt ist", () => {
    expect(listSizes({ width: 404, height: 250.4 }, { width: 404, height: 296 })).toEqual({ listWidth: 404, listHeight: 296, tipWidth: 0, tipHeight: 0 });
  });

  it("wächst mit der Liste, wenn ein Fehlersatz sie höher macht als die aufgeklappte", () => {
    expect(listSizes({ width: 404, height: 320.2 }, { width: 404, height: 296 }).listHeight).toBe(321);
  });
});

describe("Vorschau im Browser", () => {
  it("hängt die Liste unter das Panel an die linke Kante des Knopfs", () => {
    // Ersatzfläche bei (0, 0), Panel bis 330, Knopf bei 104: die Liste beginnt bei 104 / 336.
    expect(previewOrigin({ left: 104 }, { bottom: 330 }, { left: 0, top: 0 })).toEqual({ left: 86, top: 328 });
  });
});
