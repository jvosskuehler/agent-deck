import { describe, expect, it } from "vitest";
import { nextRow } from "./menuKeys";

describe("Pfeiltasten in einer Liste", () => {
  it("gehen eine Zeile weiter und am Ende wieder nach vorn", () => {
    expect(nextRow("ArrowDown", 0, 4)).toBe(1);
    expect(nextRow("ArrowDown", 3, 4)).toBe(0);
    expect(nextRow("ArrowUp", 0, 4)).toBe(3);
    expect(nextRow("ArrowUp", 2, 4)).toBe(1);
  });

  it("beginnen ohne Fokus in der Liste an dem Ende, von dem die Taste kommt", () => {
    expect(nextRow("ArrowDown", -1, 4)).toBe(0);
    expect(nextRow("ArrowUp", -1, 4)).toBe(3);
  });

  it("springen mit Pos1 und Ende an die Ränder", () => {
    expect(nextRow("Home", 2, 4)).toBe(0);
    expect(nextRow("End", 0, 4)).toBe(3);
  });

  it("lassen jede andere Taste und eine leere Liste in Ruhe", () => {
    expect(nextRow("Tab", 0, 4)).toBeNull();
    expect(nextRow("a", 0, 4)).toBeNull();
    expect(nextRow("ArrowDown", 0, 0)).toBeNull();
  });
});
