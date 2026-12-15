import { describe, expect, it } from "vitest";
import type { AccountView } from "../bindings/AccountView";
import type { TileAccount } from "../bindings/TileAccount";
import type { UsageView } from "../bindings/UsageView";
import {
  accountAria,
  accountSub,
  agentsText,
  errorText,
  isSignedOut,
  fullLimit,
  fullText,
  limitCells,
  limitModels,
  limitRows,
  mailDomain,
  modelOf,
  pillAria,
  pillLook,
  canMoveNow,
  pillRows,
  pinnedId,
  sessionOf,
  settingsRow,
  stillWaiting,
  usageNote,
  weekOf,
} from "./accounts";
import { t, type TextKey } from "./i18n";
import { accountColor, accountOnColor } from "./palette";

function usage(session: number | null, week: number | null, lang: "de" | "en" = "de"): UsageView {
  return {
    primary: [
      { label: "Session", percent: session, color: "#6ee7a8", resets: "" },
      { label: lang === "en" ? "Week" : "Woche", percent: week, color: "#ffc48a", resets: "" },
      { label: "Fable", percent: 43, color: "#6ee7a8", resets: "" },
    ],
    extra: [],
    stale: false,
    account: null,
    error: null,
    asOf: "",
  };
}

function account(over: Partial<AccountView> = {}): AccountView {
  return { id: "main", label: "Arbeit", index: 0, isDefault: true, signedIn: true, mail: "a@example.org", agents: 4, usage: usage(34, 61), ...over };
}

const ARBEIT = account();
const PRIVAT = account({ id: "a2", label: "Privat", index: 1, isDefault: false, mail: "b@example.org", agents: 1, usage: usage(12, 30) });
const NEU = account({ id: "a3", label: "Konto 3", index: 2, isDefault: false, signedIn: false, mail: null, agents: 0, usage: null });
const ALL = [ARBEIT, PRIVAT, NEU];

function tile(over: Partial<TileAccount> = {}): TileAccount {
  return { id: "main", label: "Arbeit", index: 0, pinned: false, movingTo: null, afterAnswer: false, full: false, ...over };
}

describe("Konten in der Leiste", () => {
  it("nimmt Session und Woche aus den ersten beiden Limits, ohne Nutzung keines", () => {
    expect(sessionOf(usage(34, 61))?.percent).toBe(34);
    expect(weekOf(usage(34, 61))?.percent).toBe(61);
    expect(sessionOf(null)).toBeNull();
    expect(weekOf({ primary: [] })).toBeNull();
  });

  it("zeigt von der Mail nur die Domain", () => {
    expect(mailDomain("a@example.org")).toBe("example.org");
    expect(mailDomain("ohne-at")).toBeNull();
    expect(mailDomain("a@")).toBeNull();
    expect(mailDomain(null)).toBeNull();
  });

  it("zählt Agenten in Einzahl und Mehrzahl, in beiden Sprachen", () => {
    expect(agentsText(1, "de")).toBe("1 Agent");
    expect(agentsText(0, "de")).toBe("0 Agenten");
    expect(agentsText(1, "en")).toBe("1 agent");
    expect(agentsText(3, "en")).toBe("3 agents");
  });

  it("nennt in der zweiten Zeile Domain und Agenten, ohne Mail nur die Agenten", () => {
    expect(accountSub(ARBEIT, "de")).toBe("example.org · 4 Agenten");
    expect(accountSub({ ...PRIVAT, mail: null }, "en")).toBe("1 agent");
  });

  it("sagt bei einem nicht angemeldeten Konto nur das", () => {
    expect(accountSub(NEU, "de")).toBe("nicht angemeldet");
    expect(accountSub(NEU, "en")).toBe("not signed in");
  });

  it("hält das erste Konto immer für wählbar, auch ohne Anmeldedatei", () => {
    expect(isSignedOut(NEU)).toBe(true);
    expect(isSignedOut(PRIVAT)).toBe(false);
    expect(isSignedOut({ signedIn: false, index: 0 })).toBe(false);
  });

  it("liest eine Zeile mit Rolle und Verbrauch vor", () => {
    expect(accountAria(ARBEIT, "de")).toBe("Arbeit, Standardkonto, Session 34 %, Woche 61 %, Fable 43 %");
    expect(accountAria(PRIVAT, "de")).toBe("Privat, als Standard wählen, Session 12 %, Woche 30 %, Fable 43 %");
    expect(accountAria(NEU, "de")).toBe("Konto 3, nicht angemeldet");
  });

  it("findet das Wochenlimit eines Modells unter dessen Namen hinter Session und Woche", () => {
    expect(modelOf(usage(34, 61), "Fable")?.percent).toBe(43);
    expect(modelOf(usage(34, 61), "Opus")).toBeNull();
    expect(modelOf(null, "Fable")).toBeNull();
    // Session und Woche sind nie ein Modell, auch wenn ihr Name zufällig passt.
    expect(modelOf({ primary: [{ label: "Fable", percent: 1, color: "", resets: "" }] }, "Fable")).toBeNull();
  });

  it("macht aus jedem Modell, das irgendein Konto meldet, eine Spalte", () => {
    const noFable: UsageView = { ...usage(1, 2), primary: usage(1, 2).primary.slice(0, 2) };
    expect(limitModels(ALL)).toEqual(["Fable"]);
    expect(limitModels([account({ usage: noFable }), NEU])).toEqual([]);
    expect(limitModels([account({ usage: noFable }), PRIVAT])).toEqual(["Fable"]);
  });

  it("gibt jeder Zeile alle Spalten in derselben Reihenfolge, Fehlendes als leeren Wert", () => {
    const noFable: UsageView = { ...usage(5, 6), primary: usage(5, 6).primary.slice(0, 2) };
    const cells = limitCells(noFable, ["Fable"], "de");
    expect(cells.map((c) => c.label)).toEqual(["Session", "Woche", "Fable"]);
    expect(cells.map((c) => c.limit?.percent ?? null)).toEqual([5, 6, null]);
    expect(limitCells(null, ["Fable"], "en").map((c) => [c.label, c.limit])).toEqual([
      ["Session", null],
      ["Week", null],
      ["Fable", null],
    ]);
  });
});

describe("Kontenliste der Leiste", () => {
  const week = (resets: string): UsageView => {
    const u = usage(40, 100);
    return { ...u, primary: [u.primary[0], { ...u.primary[1], resets }, u.primary[2]] };
  };

  it("zeigt je Konto alle Limits untereinander, erst die der Leiste, dann die weiteren", () => {
    const opus = { label: "Woche Opus", percent: 22, color: "#6ee7a8", resets: "3 Tg." };
    expect(limitRows({ ...usage(34, 61), extra: [opus] }).map((l) => l.label)).toEqual(["Session", "Woche", "Fable", "Woche Opus"]);
    expect(limitRows(null)).toEqual([]);
  });

  it("hält ein Konto für gesperrt, wenn Session oder Woche voll ist, nicht bei einem vollen Modell", () => {
    expect(fullLimit(usage(100, 61))?.label).toBe("Session");
    expect(fullLimit(usage(34, 100))?.label).toBe("Woche");
    expect(fullLimit(usage(99, 99))).toBeNull();
    expect(fullLimit(usage(null, null))).toBeNull();
    expect(fullLimit(null)).toBeNull();
    const fableFull: UsageView = { ...usage(1, 2), primary: [...usage(1, 2).primary.slice(0, 2), { label: "Fable", percent: 100, color: "", resets: "" }] };
    expect(fullLimit(fableFull)).toBeNull();
  });

  it("nennt bei zwei vollen Limits die Woche: sie gibt später frei", () => {
    expect(fullLimit(usage(100, 100))?.label).toBe("Woche");
  });

  it("sagt, was voll ist und wann das Konto wieder frei ist", () => {
    expect(fullText({ label: "Woche", resets: "5 Std. 20 Min." }, "de")).toBe("Woche voll · frei in 5 Std. 20 Min.");
    expect(fullText({ label: "Session", resets: "1h 5min" }, "en")).toBe("Session full · free in 1h 5min");
    expect(fullText({ label: "Woche", resets: "" }, "de")).toBe("Woche voll");
  });

  it("nennt den Stand der Zahlen nur, wenn sie nicht frisch sind", () => {
    expect(usageNote({ asOf: "", stale: false }, "de")).toBe("");
    expect(usageNote({ asOf: "Stand vor 1 Std.", stale: true }, "de")).toBe("Stand vor 1 Std. · alter Wert");
    expect(usageNote({ asOf: "letzter Wert", stale: false }, "de")).toBe("letzter Wert");
  });

  it("liest ein Konto im Limit zugeklappt mit Sperre und Aufklappen, aufgeklappt mit Zuklappen vor", () => {
    const voll = account({ id: "a2", label: "Reserve", isDefault: false, usage: week("5 Std.") });
    expect(accountAria(voll, "de", true, true)).toBe("Reserve, Woche voll · frei in 5 Std., aufklappen");
    expect(accountAria(voll, "de", true)).toBe("Reserve, zuklappen, Session 40 %, Woche 100 %, Fable 43 %");
    expect(accountAria(voll, "de")).toBe("Reserve, als Standard wählen, Session 40 %, Woche 100 %, Fable 43 %");
    expect(accountAria(ARBEIT, "de", true, true)).toBe("Arbeit, Standardkonto, Session 34 %, Woche 61 %, Fable 43 %");
  });
});

describe("Kontofarben", () => {
  it("gibt jedem der ersten fünf Konten je Modus eine eigene Farbe", () => {
    for (const scheme of ["light", "dark"] as const) {
      expect(new Set([0, 1, 2, 3, 4].map((i) => accountColor(i, scheme))).size).toBe(5);
    }
    expect(accountColor(0, "dark")).toBe("#d9c27a");
    expect(accountColor(1, "light")).toBe("#1c7069");
  });

  it("beginnt ab dem sechsten Konto von vorn und verträgt Unsinn", () => {
    expect(accountColor(5, "dark")).toBe(accountColor(0, "dark"));
    expect(accountColor(Number.NaN, "light")).toBe(accountColor(0, "light"));
  });

  it("setzt die Schrift auf der gefüllten Pille dunkel auf hell und umgekehrt", () => {
    expect(accountOnColor("dark")).toBe("#141413");
    expect(accountOnColor("light")).toBe("#ffffff");
  });
});

describe("Pille an der Kachel", () => {
  it("bleibt in Ruhe unsichtbar, solange der Agent dem Standard folgt", () => {
    expect(pillLook(tile(), false)).toEqual({ quiet: true, filled: false, ring: "line", breathing: false });
  });

  it("steht gefüllt und ohne Rand da, wenn der Agent festgelegt ist", () => {
    expect(pillLook(tile({ pinned: true }), false)).toEqual({ quiet: false, filled: true, ring: "none", breathing: false });
  });

  it("bleibt sichtbar und atmet, solange der Agent umzieht", () => {
    const look = pillLook(tile({ movingTo: "Privat", afterAnswer: true }), false);
    expect(look.quiet).toBe(false);
    expect(look.breathing).toBe(true);
    expect(look.filled).toBe(false);
  });

  it("bleibt sichtbar, solange ihre Liste offen ist", () => {
    expect(pillLook(tile(), true).quiet).toBe(false);
  });

  it("trägt bei erreichtem Limit den Ring der Fehlerfarbe, gefüllt oder nicht", () => {
    expect(pillLook(tile({ full: true }), false).ring).toBe("full");
    expect(pillLook(tile({ full: true, pinned: true }), false).ring).toBe("full");
  });

  it("liest vor, ob der Agent festgelegt ist oder folgt", () => {
    expect(pillAria("B3", tile({ label: "Privat", pinned: true }), "de")).toBe("Konto von B3: fest Privat");
    expect(pillAria("B1", tile(), "en")).toBe("Account of B1: follows default, now Arbeit");
  });
});

describe("Liste an der Pille", () => {
  it("beginnt mit „Folgt Standard“ und nennt dort das jetzige Standardkonto", () => {
    const rows = pillRows(tile(), ALL, "de");
    expect(rows.map((r) => r.label)).toEqual(["Folgt Standard", "Fest Arbeit", "Fest Privat", "Fest Konto 3"]);
    expect(rows[0]).toMatchObject({ id: null, index: null, sub: "zurzeit Arbeit", on: true });
    expect(rows.filter((r) => r.on)).toHaveLength(1);
  });

  it("zeigt je Konto die Wochenwerte mit den Namen der Limits aus Rust, auch den des Modells", () => {
    const rows = pillRows(tile(), ALL, "de");
    expect(rows[1].sub).toBe("Woche 61 % · Fable 43 %");
    expect(rows[2].sub).toBe("Woche 30 % · Fable 43 %");
    const en = pillRows(tile(), [account({ usage: usage(1, 2, "en") })], "en");
    expect(en[1]).toMatchObject({ label: "Always Arbeit", sub: "Week 2 % · Fable 43 %" });
    const noFable: UsageView = { ...usage(1, 2), primary: usage(1, 2).primary.slice(0, 2) };
    expect(pillRows(tile(), [account({ usage: noFable })], "de")[1].sub).toBe("Woche 2 %");
  });

  it("hakt das Konto ab, auf das der Agent festgelegt ist", () => {
    const rows = pillRows(tile({ id: "a2", label: "Privat", index: 1, pinned: true }), ALL, "de");
    expect(rows.find((r) => r.on)?.id).toBe("a2");
  });

  it("hakt beim Umzug das Ziel ab, nicht das Konto, unter dem der Agent noch läuft", () => {
    const moving = tile({ pinned: true, movingTo: "Privat", afterAnswer: true });
    expect(pinnedId(moving, ALL)).toBe("a2");
    expect(pillRows(moving, ALL, "de").find((r) => r.on)?.id).toBe("a2");
  });

  it("hält einen Agenten, der dem Standard hinterherzieht, nicht für festgelegt", () => {
    expect(pinnedId(tile({ movingTo: "Privat" }), ALL)).toBeNull();
  });

  it("bietet „Jetzt wechseln“ nur an, solange der Umzug auf das Ende der Antwort wartet", () => {
    expect(canMoveNow(tile({ movingTo: "Privat", afterAnswer: true }))).toBe(true);
    expect(canMoveNow(tile({ movingTo: "Privat" }))).toBe(false);
    expect(canMoveNow(tile())).toBe(false);
    expect(t("de", "pillMoveNowHint")).toBe("Die laufende Antwort geht dabei verloren.");
  });

  it("sperrt ein nicht angemeldetes Konto und sagt warum", () => {
    const row = pillRows(tile(), ALL, "de")[3];
    expect(row).toMatchObject({ disabled: true, sub: "nicht angemeldet", on: false });
  });
});

describe("Konten in den Einstellungen", () => {
  it("bietet beim Standardkonto weder „Als Standard“ noch „Entfernen“ an", () => {
    expect(settingsRow(ARBEIT, false, "de")).toMatchObject({
      who: "a@example.org",
      state: "angemeldet",
      canMakeDefault: false,
      canRemove: false,
      canSignIn: false,
    });
  });

  it("lässt das erste Konto nie entfernen, auch wenn es nicht Standard ist", () => {
    expect(settingsRow({ ...ARBEIT, isDefault: false }, false, "de")).toMatchObject({ canMakeDefault: true, canRemove: false });
  });

  it("bietet ein weiteres angemeldetes Konto als Standard und zum Entfernen an", () => {
    expect(settingsRow(PRIVAT, false, "de")).toMatchObject({ canMakeDefault: true, canRemove: true, canSignIn: false, pending: false });
  });

  it("bietet einem nicht angemeldeten Konto die Anmeldung an, nicht den Standard", () => {
    expect(settingsRow(NEU, false, "de")).toMatchObject({
      who: "neues Konto",
      state: "nicht angemeldet",
      canMakeDefault: false,
      canSignIn: true,
      canRemove: true,
      pending: false,
    });
  });

  it("zeigt die laufende Anmeldung, bis das Konto angemeldet ist", () => {
    expect(settingsRow(NEU, true, "de")).toMatchObject({ state: "Anmeldung läuft im Browser …", pending: true });
    expect(settingsRow({ ...NEU, signedIn: true, mail: "c@example.org" }, true, "de")).toMatchObject({
      state: "angemeldet",
      pending: false,
      who: "c@example.org",
    });
  });

  it("wartet nur auf Konten, die es noch gibt und die noch nicht angemeldet sind", () => {
    expect(stillWaiting(["a2", "a3", "a9"], ALL)).toEqual(["a3"]);
    expect(stillWaiting([], ALL)).toEqual([]);
  });

  it("zeigt von einem abgelehnten Befehl den Satz, nicht „Error:“ davor", () => {
    expect(errorText(new Error("Privat ist nicht angemeldet."))).toBe("Privat ist nicht angemeldet.");
    expect(errorText("Das erste Konto bleibt.")).toBe("Das erste Konto bleibt.");
  });
});

describe("Texte der Konten", () => {
  const KEYS: TextKey[] = [
    "accSwitch",
    "accIsDefault",
    "accChoose",
    "accAdd",
    "accSignedOut",
    "accAgentsOne",
    "accAgents",
    "pillHead",
    "pillFollow",
    "pillNow",
    "pillFixed",
    "pillAriaFixed",
    "pillAriaFollow",
    "noticeSwitch",
    "accounts",
    "accSession",
    "accWeek",
    "accNameFor",
    "accSignedIn",
    "accPending",
    "accNew",
    "accNoMail",
    "accDefaultMark",
    "accMakeDefault",
    "accSignIn",
    "accRemove",
    "accRemoveFor",
    "accAddShort",
    "accAddHint",
  ];

  it("kommen in beiden Sprachen ohne Gedankenstrich aus", () => {
    for (const key of KEYS) {
      for (const lang of ["de", "en"] as const) {
        const text = t(lang, key, { n: "2", slot: "B1", label: "Arbeit", account: "a@example.org" });
        expect(text, key).not.toMatch(/[—–]/);
        expect(text, key).not.toBe("");
      }
    }
  });
});
