import { describe, expect, it } from "vitest";
import type { RemoteView } from "../bindings/RemoteView";
import { LOGIN_WARN_S, remoteNotice } from "./remote";

const NOW = 1_800_000_000;
const view = (over: Partial<RemoteView>): RemoteView => ({
  host: "dev@box",
  configured: true,
  mode: true,
  link: "up",
  checks: [],
  reposRoot: "/home/dev/repos",
  loginOk: true,
  loginUntil: null,
  sessions: 0,
  ...over,
});

describe("remoteNotice", () => {
  it("schweigt, solange alles stimmt oder kein Server eingerichtet ist", () => {
    expect(remoteNotice(view({}), "de", NOW)).toBeNull();
    expect(remoteNotice(view({ link: "connecting", loginOk: null }), "de", NOW)).toBeNull();
    expect(remoteNotice(view({ configured: false, link: "unreachable" }), "de", NOW)).toBeNull();
  });

  it("nennt den Ablauf der Anmeldung erst in der letzten Woche", () => {
    expect(remoteNotice(view({ loginUntil: NOW + LOGIN_WARN_S + 60 }), "de", NOW)).toBeNull();
    expect(remoteNotice(view({ loginUntil: NOW + LOGIN_WARN_S - 60 }), "de", NOW)?.login).toBe(true);
  });

  it("stellt eine fehlende Verbindung vor die Anmeldung, die dann niemand kennt", () => {
    expect(remoteNotice(view({ link: "unreachable", loginOk: false }), "de", NOW)?.login).toBe(false);
    expect(remoteNotice(view({ loginOk: false }), "de", NOW)?.login).toBe(true);
  });
});
