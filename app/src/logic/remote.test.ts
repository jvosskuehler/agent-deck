import { describe, expect, it } from "vitest";
import type { KnownServer } from "../bindings/KnownServer";
import type { RemoteAccount } from "../bindings/RemoteAccount";
import type { RemoteView } from "../bindings/RemoteView";
import { LOGIN_WARN_S, MAX_SUGGESTIONS, accountStateText, needsLogin, remoteNotice, serverLabel, serverNeedsSetup, serverReady, serverSuggestions, syncNoteText } from "./remote";

const NOW = 1_800_000_000;
const acc = (label: string, state: RemoteAccount["state"] = "signedIn", until: number | null = null): RemoteAccount => ({ id: label, label, state, until });
const view = (over: Partial<RemoteView>): RemoteView => ({
  host: "dev@box",
  configured: true,
  mode: true,
  link: "up",
  checks: [],
  reposRoot: "/home/dev/repos",
  accounts: [acc("Konto 1")],
  sessions: 0,
  sync: { on: true, running: false, last: null, notes: [], ports: [], branches: 0 },
  ...over,
});

describe("remoteNotice", () => {
  it("schweigt, solange alles stimmt oder kein Server eingerichtet ist", () => {
    expect(remoteNotice(view({}), "de", NOW)).toBeNull();
    expect(remoteNotice(view({ link: "connecting", accounts: [acc("Konto 1", null)] }), "de", NOW)).toBeNull();
    expect(remoteNotice(view({ configured: false, link: "unreachable" }), "de", NOW)).toBeNull();
  });

  it("sagt, dass der Abgleich klemmt, aber nichts zu bloßen Hinweisen", () => {
    const sync = (notes: RemoteView["sync"]["notes"]) => view({ sync: { ...view({}).sync, notes } });
    expect(remoteNotice(sync([{ kind: "portBusy", what: "3000" }]), "de", NOW)).toBeNull();
    expect(remoteNotice(sync([{ kind: "failed", what: "REMOTE_SYNC_FAILED" }]), "de", NOW)?.text).toContain("REMOTE_SYNC_FAILED");
    expect(syncNoteText({ kind: "failed", what: "REMOTE_SYNC_TOO_MANY_DELETIONS: 40" }, "de")).toContain("40 Erinnerungen");
  });

  it("nennt den Ablauf der Anmeldung erst in der letzten Woche", () => {
    expect(remoteNotice(view({ accounts: [acc("Konto 1", "signedIn", NOW + LOGIN_WARN_S + 60)] }), "de", NOW)).toBeNull();
    expect(remoteNotice(view({ accounts: [acc("Konto 1", "signedIn", NOW + LOGIN_WARN_S - 60)] }), "de", NOW)?.login).toBe(true);
  });

  it("stellt eine fehlende Verbindung vor die Anmeldung, die dann niemand kennt", () => {
    expect(remoteNotice(view({ link: "unreachable", accounts: [acc("Konto 1", "missing")] }), "de", NOW)?.login).toBe(false);
    expect(remoteNotice(view({ accounts: [acc("Konto 1", "expired")] }), "de", NOW)?.login).toBe(true);
  });

  it("nennt bei mehreren Konten, wem die Anmeldung fehlt", () => {
    const accounts = [acc("Arbeit"), acc("Privat", "missing"), acc("Team", "other"), acc("Neu", "notHere")];
    expect(remoteNotice(view({ accounts }), "de", NOW)?.text).toBe("Auf dem Server fehlt die Anmeldung für Privat, Team.");
  });
});

describe("die Konten auf dem Server", () => {
  it("führt „Anmelden“ nur durch Konten, denen dort etwas fehlt", () => {
    const states = [acc("a"), acc("b", "missing"), acc("c", "expired"), acc("d", "other"), acc("e", "notHere"), acc("f", null), acc("g", "signedIn", NOW + 60)];
    expect(states.filter((a) => needsLogin(a, NOW)).map((a) => a.label)).toEqual(["b", "c", "d", "g"]);
  });

  it("sagt zu jedem Konto, was ist", () => {
    expect(accountStateText(acc("a"), "de", NOW)).toBe("angemeldet");
    expect(accountStateText(acc("a", "missing"), "de", NOW)).toBe("Anmeldung fehlt");
    expect(accountStateText(acc("a", "expired"), "de", NOW)).toBe("Anmeldung abgelaufen");
    expect(accountStateText(acc("a", null), "de", NOW)).toBe("wird geprüft …");
  });
});

describe("serverNeedsSetup", () => {
  const check = (ok: boolean, required: boolean) => ({ ok, required, text: "", command: null, action: null });

  it("lässt einen eingerichteten Server in Ruhe, auch wenn er gerade nicht erreichbar ist", () => {
    expect(serverNeedsSetup(view({ checks: [check(true, true), check(false, false)] }))).toBe(false);
    expect(serverNeedsSetup(view({ link: "off" }))).toBe(false);
    expect(serverNeedsSetup(view({ link: "unreachable" }))).toBe(false);
    expect(serverReady(view({ link: "unreachable" }))).toBe(false);
  });

  it("meldet sich, wenn ohne Zutun kein Agent mehr dort startet", () => {
    expect(serverNeedsSetup(view({ configured: false }))).toBe(true);
    expect(serverNeedsSetup(view({ link: "denied" }))).toBe(true);
    expect(serverNeedsSetup(view({ checks: [check(false, true)] }))).toBe(true);
  });
});

describe("serverSuggestions", () => {
  const server = (host: string, over: Partial<KnownServer> = {}): KnownServer => ({ host, names: [host], address: "", behind: false, ...over });
  const box = server("box", { names: ["box", "big"], address: "box.example.net" });
  const vms = Array.from({ length: 9 }, (_, i) => server(`vm${i}`, { behind: true }));
  const hosts = (text: string) => serverSuggestions([box, ...vms], text).map((s) => s.host);

  it("zeigt Server hinter anderen Servern erst beim Tippen und nie mehr als eine Handvoll", () => {
    expect(hosts("")).toEqual(["box"]);
    expect(hosts("vm")).toHaveLength(MAX_SUGGESTIONS);
    expect(hosts("VM7")).toEqual([]);
    expect(hosts("m7")).toEqual(["vm7"]);
  });

  it("findet einen Server unter jedem Namen und unter seiner Adresse", () => {
    expect(hosts("bi")).toEqual(["box"]);
    expect(hosts("example")).toEqual(["box"]);
  });

  it("nennt eine IP nur, wenn es keinen anderen Namen gibt", () => {
    expect(serverLabel(server("box", { names: ["box", "big", "10.8.0.1"] }))).toBe("box, big");
    expect(serverLabel(server("10.8.0.1"))).toBe("10.8.0.1");
  });

  it("schweigt, sobald ein bekannter Name im Feld steht", () => {
    expect(hosts("big")).toEqual([]);
    expect(hosts("dev@neu")).toEqual([]);
  });
});
