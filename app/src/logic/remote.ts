// Remote-Modus: was das Einstellungsfenster zum Stand des Servers sagt.

import type { KnownServer } from "../bindings/KnownServer";
import type { RemoteAccount } from "../bindings/RemoteAccount";
import type { RemoteView } from "../bindings/RemoteView";
import type { SyncNote } from "../bindings/SyncNote";
import type { SyncView } from "../bindings/SyncView";
import { t, type Lang } from "./i18n";

/** So lange vor Ablauf der Claude-Anmeldung auf dem Server erscheint der Hinweis (Sekunden, wie `accounts::RENEW_BEFORE_S`). */
export const LOGIN_WARN_S = 7 * 86_400;

export interface RemoteNotice {
  text: string;
  /** Der Hinweis lässt sich mit einer Anmeldung erledigen. */
  login: boolean;
}

function untilText(until: number, lang: Lang): string {
  return new Date(until * 1000).toLocaleDateString(lang === "en" ? "en-GB" : "de-DE", { day: "numeric", month: "long" });
}

function endsSoon(a: RemoteAccount, now: number): boolean {
  return a.state === "signedIn" && a.until !== null && a.until - now < LOGIN_WARN_S;
}

function signedOut(a: RemoteAccount): boolean {
  return a.state === "missing" || a.state === "expired" || a.state === "other";
}

/** Führt „Anmelden“ durch dieses Konto? */
export function needsLogin(a: RemoteAccount, now: number): boolean {
  return signedOut(a) || endsSoon(a, now);
}

const STATE_TEXT = { signedIn: "accSignedIn", missing: "remoteAccMissing", expired: "remoteAccExpired", other: "remoteAccOther", notHere: "remoteAccNotHere" } as const;

export function accountStateText(a: RemoteAccount, lang: Lang, now: number): string {
  if (a.state === null) return t(lang, "remoteAccUnknown");
  if (endsSoon(a, now) && a.until !== null) return t(lang, "remoteAccUntil", { date: untilText(a.until, lang) });
  return t(lang, STATE_TEXT[a.state]);
}

const TOO_MANY = /^REMOTE_SYNC_TOO_MANY_DELETIONS: (\d+)/;
const NOTE_TEXT = { failed: "remoteSyncFailed", hookLeft: "remoteSyncHook", pluginFailed: "remoteSyncPlugin", repoFailed: "remoteSyncRepo", portBusy: "remoteSyncPort" } as const;

export function syncNoteText(note: SyncNote, lang: Lang): string {
  const many = TOO_MANY.exec(note.what);
  return many ? t(lang, "remoteSyncMany", { n: many[1] }) : t(lang, NOTE_TEXT[note.kind], { what: note.what });
}

export function syncState(sync: SyncView, lang: Lang): string {
  if (sync.running) return t(lang, "remoteSyncRunning");
  if (sync.last === null) return t(lang, "remoteSyncNever");
  const time = new Date(sync.last * 1000).toLocaleTimeString(lang === "en" ? "en-GB" : "de-DE", { hour: "2-digit", minute: "2-digit" });
  return t(lang, "remoteSyncLast", { time });
}

export function remoteNotice(view: RemoteView, lang: Lang, now: number): RemoteNotice | null {
  if (!view.configured) return null;
  if (view.link === "unreachable") return { text: t(lang, "remoteUnreachable"), login: false };
  if (view.link === "denied") return { text: t(lang, "remoteDenied"), login: false };
  if (view.link === "broken") return { text: t(lang, "remoteBroken"), login: false };
  const out = view.accounts.filter(signedOut);
  if (out.length > 0) {
    const names = out.map((a) => a.label).join(", ");
    return { text: view.accounts.length > 1 ? t(lang, "remoteLoginNames", { names }) : t(lang, "remoteLoginExpired"), login: true };
  }
  const stuck = view.sync.notes.find((n) => n.kind === "failed");
  if (stuck) return { text: syncNoteText(stuck, lang), login: false };
  const soon = view.accounts.filter((a) => endsSoon(a, now)).map((a) => a.until ?? 0);
  if (soon.length > 0) return { text: t(lang, "remoteLoginSoon", { date: untilText(Math.min(...soon), lang) }), login: true };
  return null;
}

const LINK_PROBLEMS: RemoteView["link"][] = ["unreachable", "denied", "broken"];

export function serverReady(view: RemoteView): boolean {
  return view.configured && !LINK_PROBLEMS.includes(view.link);
}

/** Muss an der Einrichtung etwas getan werden? „Nicht erreichbar“ gehört nicht dazu: das legt sich von selbst. */
export function serverNeedsSetup(view: RemoteView): boolean {
  return !view.configured || view.link === "denied" || view.link === "broken" || view.checks.some((c) => c.required && !c.ok);
}

export const MAX_SUGGESTIONS = 5;

/** Vorschläge zum Text im Feld „Server“; ohne Text nur, was direkt zu erreichen ist. */
export function serverSuggestions(servers: KnownServer[], text: string): KnownServer[] {
  const wanted = text.trim().toLowerCase();
  if (servers.some((s) => s.names.some((n) => n.toLowerCase() === wanted))) return [];
  const fits = (s: KnownServer) => (wanted ? [...s.names, s.address].some((n) => n.toLowerCase().includes(wanted)) : !s.behind);
  return servers.filter(fits).slice(0, MAX_SUGGESTIONS);
}

/** Die Namen eines Vorschlags; eine reine IP nur, wenn er sonst keinen hat. */
export function serverLabel(server: KnownServer): string {
  const names = server.names.filter((n) => !/^[\d.]+$/.test(n));
  return (names.length ? names : server.names).join(", ");
}
