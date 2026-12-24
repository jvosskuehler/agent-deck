// Remote-Modus: was das Einstellungsfenster zum Stand des Servers sagt.

import type { KnownServer } from "../bindings/KnownServer";
import type { RemoteView } from "../bindings/RemoteView";
import { t, type Lang } from "./i18n";

/** So lange vor Ablauf der Claude-Anmeldung auf dem Server erscheint der Hinweis (Sekunden). */
export const LOGIN_WARN_S = 7 * 86_400;

export interface RemoteNotice {
  text: string;
  /** Der Hinweis lässt sich mit einer Anmeldung erledigen. */
  login: boolean;
}

export function remoteNotice(view: RemoteView, lang: Lang, now: number): RemoteNotice | null {
  if (!view.configured) return null;
  if (view.link === "unreachable") return { text: t(lang, "remoteUnreachable"), login: false };
  if (view.link === "denied") return { text: t(lang, "remoteDenied"), login: false };
  if (view.link === "broken") return { text: t(lang, "remoteBroken"), login: false };
  if (view.loginOk === false) return { text: t(lang, "remoteLoginExpired"), login: true };
  if (view.loginUntil !== null && view.loginUntil - now < LOGIN_WARN_S) {
    const date = new Date(view.loginUntil * 1000).toLocaleDateString(lang === "en" ? "en-GB" : "de-DE", { day: "numeric", month: "long" });
    return { text: t(lang, "remoteLoginSoon", { date }), login: true };
  }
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
