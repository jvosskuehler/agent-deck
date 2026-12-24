// Der Server im Mock: ?remote=none (Vorgabe), missing (Prüfung mit Lücken), on
// (eingerichtet, Remote-Modus an), down (nicht erreichbar), expiring (Anmeldung läuft ab).

import type { RemoteCheck } from "../../bindings/RemoteCheck";
import type { RemoteView } from "../../bindings/RemoteView";
import type { Lang } from "../../logic/i18n";
import type { Commands } from "../contract";

type RemoteCommands = "get_remote" | "remote_known" | "remote_check" | "remote_step" | "remote_set_mode" | "remote_set_repos" | "remote_copy_rules" | "remote_remove";
type Handlers = { [K in RemoteCommands]: (args: Commands[K]["args"]) => Commands[K]["ret"] };

const ok = (text: string): RemoteCheck => ({ ok: true, required: true, text, command: null, action: null });

export function createMockRemote(scene: string | null, lang: Lang): Handlers {
  const de = lang !== "en";
  const good = [ok(de ? "Verbindung steht" : "Connected"), ok("Claude Code 2.1.325"), ok(de ? "Bei Claude angemeldet" : "Signed in to Claude")];
  const gaps: RemoteCheck[] = [
    ok(de ? "Verbindung steht" : "Connected"),
    { ok: false, required: true, text: de ? "tmux fehlt" : "tmux is missing", command: "sudo apt install tmux", action: null },
    { ok: false, required: true, text: de ? "Claude Code fehlt" : "Claude Code is missing", command: null, action: "installClaude" },
  ];
  const none: RemoteView = { host: "", configured: false, mode: false, link: "off", checks: [], reposRoot: "", loginOk: null, loginUntil: null, sessions: 0 };
  const set: RemoteView = { ...none, host: "dev@server", configured: true, mode: true, link: "up", reposRoot: "/home/dev/repos", loginOk: true };
  let view: RemoteView =
    scene === "missing"
      ? { ...none, host: "dev@server", checks: gaps }
      : scene === "on"
        ? { ...set, checks: good }
        : scene === "down"
          ? { ...set, link: "unreachable" }
          : scene === "expiring"
            ? { ...set, loginUntil: Date.now() / 1000 + 3 * 86_400 }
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
    remote_copy_rules: () => 42,
    remote_remove: () => (view = none),
  };
}
