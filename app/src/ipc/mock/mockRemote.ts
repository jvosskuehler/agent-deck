// Der Server im Mock: ?remote=none (Vorgabe), missing (Prüfung mit Lücken), on
// (eingerichtet, Remote-Modus an), logins (dort fehlen Anmeldungen), down (nicht
// erreichbar), expiring (Anmeldung läuft ab), stuck (der Abgleich klemmt).

import type { RemoteAccount } from "../../bindings/RemoteAccount";
import type { RemoteCheck } from "../../bindings/RemoteCheck";
import type { RemoteView } from "../../bindings/RemoteView";
import type { Lang } from "../../logic/i18n";
import type { Commands } from "../contract";

type RemoteCommands = "get_remote" | "remote_known" | "remote_check" | "remote_step" | "remote_set_mode" | "remote_set_repos" | "remote_set_sync" | "remote_sync_now" | "remote_remove";
type Handlers = { [K in RemoteCommands]: (args: Commands[K]["args"]) => Commands[K]["ret"] };

const ok = (text: string): RemoteCheck => ({ ok: true, required: true, text, command: null, action: null });

export function createMockRemote(scene: string | null, lang: Lang): Handlers {
  const de = lang !== "en";
  const good = [ok(de ? "Verbindung steht" : "Connected"), ok("Claude Code 2.1.325")];
  const gaps: RemoteCheck[] = [
    ok(de ? "Verbindung steht" : "Connected"),
    { ok: false, required: true, text: de ? "tmux fehlt" : "tmux is missing", command: "sudo apt install tmux", action: null },
    { ok: false, required: true, text: de ? "Claude Code fehlt" : "Claude Code is missing", command: null, action: "installClaude" },
  ];
  const acc = (id: string, label: string, state: RemoteAccount["state"], until: number | null = null): RemoteAccount => ({ id, label, state, until });
  const signedIn = [acc("main", "Arbeit", "signedIn"), acc("a2", "Privat", "signedIn"), acc("a3", "Team", "signedIn")];
  const none: RemoteView = { host: "", configured: false, mode: false, link: "off", checks: [], reposRoot: "", accounts: [], sessions: 0, sync: { on: false, running: false, last: null, notes: [], ports: [], branches: 0 } };
  const set: RemoteView = { ...none, host: "dev@server", configured: true, mode: true, link: "up", reposRoot: "/home/dev/repos", accounts: signedIn, sync: { on: true, running: false, last: Date.now() / 1000 - 120, notes: [], ports: [3000], branches: 2 } };
  let view: RemoteView =
    scene === "missing"
      ? { ...none, host: "dev@server", checks: gaps }
      : scene === "stuck"
        ? { ...set, checks: good, sync: { ...set.sync, notes: [{ kind: "failed", what: "REMOTE_SYNC_TOO_MANY_DELETIONS: 40" }, { kind: "portBusy", what: "5173" }, { kind: "hookLeft", what: "Stop: laut.ps1" }] } }
      : scene === "on"
        ? { ...set, checks: good }
        : scene === "down"
          ? { ...set, link: "unreachable" }
          : scene === "expiring"
            ? { ...set, accounts: [acc("main", "Arbeit", "signedIn", Date.now() / 1000 + 3 * 86_400), ...signedIn.slice(1)] }
            : scene === "logins"
              ? { ...set, checks: good, accounts: [signedIn[0], acc("a2", "Privat", "missing"), acc("a3", "Team", "expired")] }
              : none;
  return {
    get_remote: () => view,
    remote_known: () => [
      { host: "buildserver", names: ["buildserver", "10.0.0.5"], address: "build.example.net", behind: false },
      { host: "dev@werkbank", names: ["dev@werkbank"], address: "", behind: false },
      { host: "test-vm-1", names: ["test-vm-1"], address: "10.0.8.21", behind: true },
      { host: "test-vm-2", names: ["test-vm-2"], address: "10.0.8.22", behind: true },
    ],
    remote_check: ({ host }) => (view = { ...set, mode: view.mode, host, checks: good }),
    remote_step: ({ host }) => (view = { ...set, mode: view.mode, host, checks: good }),
    remote_set_mode: ({ on }) => (view = { ...view, mode: on }),
    remote_set_repos: ({ path }) => (view = { ...view, reposRoot: path }),
    remote_set_sync: ({ on }) => (view = { ...view, sync: { ...view.sync, on } }),
    remote_sync_now: () => (view = { ...view, sync: { ...view.sync, last: Date.now() / 1000 } }),
    remote_remove: () => (view = none),
  };
}
