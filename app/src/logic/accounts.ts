// Mehrere Konten in der Oberfläche: was in den Listen steht und wie die Pille an der
// Kachel aussieht. Welches Konto gilt, wer umzieht und wann ein Limit voll ist, rechnet
// Rust (`deck_core::account_rules`); hier stehen nur Texte und Zeilen.

import type { AccountView } from "../bindings/AccountView";
import type { LimitView } from "../bindings/LimitView";
import type { TileAccount } from "../bindings/TileAccount";
import type { UsageView } from "../bindings/UsageView";
import { t, type Lang } from "./i18n";
import { percentText } from "./usage";

type Limits = Pick<UsageView, "primary"> | null;

/** Session ist immer das erste Limit der Leiste, die Woche das zweite (`UsageView.primary`). */
export function sessionOf(usage: Limits): LimitView | null {
  return usage?.primary[0] ?? null;
}

export function weekOf(usage: Limits): LimitView | null {
  return usage?.primary[1] ?? null;
}

/** Ein Modell mit eigenem Wochenlimit steht hinter Session und Woche unter seinem Namen („Fable“, `claude::usage::usage_view`). */
export function modelOf(usage: Limits, model: string): LimitView | null {
  return usage?.primary.slice(2).find((l) => l.label === model) ?? null;
}

/** Modelle mit eigenem Wochenlimit, die irgendein Konto meldet, in der Reihenfolge ihres ersten Auftretens. */
export function limitModels(accounts: readonly Pick<AccountView, "usage">[]): string[] {
  const models: string[] = [];
  for (const l of accounts.flatMap((a) => a.usage?.primary.slice(2) ?? [])) {
    if (!models.includes(l.label)) models.push(l.label);
  }
  return models;
}

export interface LimitCell {
  label: string;
  /** null = das Konto meldet diesen Wert nicht (gezeigt wie ein abgelaufener: „—“). */
  limit: LimitView | null;
}

/**
 * Die Werte einer Zeile der Kontenliste: Session, Woche und je Modell aus `models` einer.
 * Jede Zeile hat alle, in derselben Reihenfolge, damit sie über die Zeilen hinweg eine
 * Spalte bilden.
 */
export function limitCells(usage: Limits, models: readonly string[], lang: Lang): LimitCell[] {
  return [
    { label: t(lang, "accSession"), limit: sessionOf(usage) },
    { label: t(lang, "accWeek"), limit: weekOf(usage) },
    ...models.map((m) => ({ label: m, limit: modelOf(usage, m) })),
  ];
}

/** „a@example.org“ → „example.org“. Die Leiste zeigt nie die ganze Adresse. */
export function mailDomain(mail: string | null): string | null {
  const at = mail?.lastIndexOf("@") ?? -1;
  const domain = at >= 0 ? mail!.slice(at + 1).trim() : "";
  return domain === "" ? null : domain;
}

export function agentsText(count: number, lang: Lang): string {
  return t(lang, count === 1 ? "accAgentsOne" : "accAgents", { n: String(count) });
}

/**
 * Nicht angemeldet und darum nicht wählbar. Das erste Konto ist ausgenommen: es ist
 * Claudes eigener Ordner und gilt auch ohne Anmeldedatei (so entscheidet auch Rust).
 */
export function isSignedOut(account: Pick<AccountView, "signedIn" | "index">): boolean {
  return !account.signedIn && account.index !== 0;
}

/** Zweite Zeile in der Liste der Leiste: „example.org · 4 Agenten“ oder „nicht angemeldet“. */
export function accountSub(account: Pick<AccountView, "signedIn" | "index" | "mail" | "agents">, lang: Lang): string {
  if (isSignedOut(account)) return t(lang, "accSignedOut");
  return [mailDomain(account.mail), agentsText(account.agents, lang)].filter(Boolean).join(" · ");
}

/** Alle Limits eines Kontos, wie die Kontenliste sie untereinander zeigt: erst die der Leiste, dann die weiteren. */
export function limitRows(usage: Pick<UsageView, "primary" | "extra"> | null): LimitView[] {
  return usage ? [...usage.primary, ...usage.extra] : [];
}

/**
 * Das Limit, das ein Konto sperrt: Woche oder Session bei 100 % (dieselbe Regel wie
 * `deck_core::account_limit::Load::full`). Sind beide voll, zählt die Woche: sie gibt später frei.
 */
export function fullLimit(usage: Limits): LimitView | null {
  const full = (l: LimitView | null) => (l !== null && l.percent !== null && l.percent >= 100 ? l : null);
  return full(weekOf(usage)) ?? full(sessionOf(usage));
}

/** „Woche voll · frei in 5 Std. 20 Min.“; ohne bekannte Restzeit nur „Woche voll“. */
export function fullText(limit: Pick<LimitView, "label" | "resets">, lang: Lang): string {
  const head = t(lang, "accFull", { limit: limit.label });
  return limit.resets === "" ? head : `${head} · ${t(lang, "accFreeIn", { when: limit.resets })}`;
}

/** Zeile unter den Limits, nur wenn die Zahlen nicht frisch sind: „Stand vor 1 Std. · alter Wert“. */
export function usageNote(usage: Pick<UsageView, "asOf" | "stale">, lang: Lang): string {
  return [usage.asOf, usage.stale ? t(lang, "usageStale") : ""].filter(Boolean).join(" · ");
}

/**
 * Vorlesetext einer Zeile der Liste: Name, Rolle, alle Limits. Ein Konto im Limit (`atLimit`)
 * lässt sich nur auf- und zuklappen; zugeklappt (`collapsed`) nennt es nur die Sperre.
 */
export function accountAria(account: AccountView, lang: Lang, atLimit = false, collapsed = false): string {
  if (isSignedOut(account)) return `${account.label}, ${t(lang, "accSignedOut")}`;
  const full = atLimit ? fullLimit(account.usage) : null;
  if (full && collapsed) return [account.label, fullText(full, lang), t(lang, "accExpand")].join(", ");
  const limits = limitRows(account.usage).map((l) => `${l.label} ${percentText(l)}`);
  const role = full ? t(lang, "accCollapse") : t(lang, account.isDefault ? "accIsDefault" : "accChoose");
  return [account.label, role, ...limits].join(", ");
}

export interface PillLook {
  /** In Ruhe unsichtbar: erst Hover oder Tastaturfokus der Kachel zeigt die Pille. */
  quiet: boolean;
  /** In der Kontofarbe gefüllt, mit Schloss: der Agent ist auf das Konto festgelegt. */
  filled: boolean;
  /** `line` = feiner Rand der ungefüllten Pille, `full` = Limit erreicht (Fehlerfarbe). */
  ring: "none" | "line" | "full";
  /** Der Agent zieht um: die Pille atmet. */
  breathing: boolean;
}

/**
 * Ruhige Kacheln: wer dem Standard folgt, trägt in Ruhe nichts. Sichtbar bleibt, was man
 * wissen muss, ohne zu suchen: festgelegt, im Umzug oder gerade aufgeklappt.
 */
export function pillLook(account: Pick<TileAccount, "pinned" | "movingTo" | "full">, open: boolean): PillLook {
  const moving = account.movingTo !== null;
  return {
    quiet: !account.pinned && !moving && !open,
    filled: account.pinned,
    ring: account.full ? "full" : account.pinned ? "none" : "line",
    breathing: moving,
  };
}

export function pillAria(slot: string, account: Pick<TileAccount, "label" | "pinned">, lang: Lang): string {
  return t(lang, account.pinned ? "pillAriaFixed" : "pillAriaFollow", { slot, label: account.label });
}

/**
 * Auf welches Konto der Agent festgelegt ist (null = er folgt dem Standard). `TileAccount`
 * nennt das Konto, unter dem er läuft; zieht er gerade um, ist das Ziel die Festlegung,
 * und davon kommt nur der Name an.
 */
export function pinnedId(account: TileAccount, accounts: readonly AccountView[]): string | null {
  if (!account.pinned) return null;
  if (account.movingTo === null) return account.id;
  return accounts.find((a) => a.label === account.movingTo)?.id ?? account.id;
}

/**
 * Der Umzug wartet auf das Ende der Antwort: dann bietet die Liste „Jetzt wechseln“ an
 * (`move_agent_now`), und die laufende Antwort geht verloren.
 */
export function canMoveNow(account: Pick<TileAccount, "movingTo" | "afterAnswer">): boolean {
  return account.movingTo !== null && account.afterAnswer;
}

export interface PillRow {
  /** Konto, auf das die Zeile festlegt; null = „Folgt Standard“. */
  id: string | null;
  /** Stelle des Kontos für den Farbpunkt; null = kein Punkt. */
  index: number | null;
  label: string;
  /** Rechts, gedämpft: „zurzeit Arbeit“ bzw. „Woche 61 % · Fable 43 %“. */
  sub: string;
  /** Die jetzige Wahl (Haken, fett). */
  on: boolean;
  disabled: boolean;
}

/**
 * Die Wochenwerte eines Kontos für die Liste an der Pille: Woche und jedes Modell mit
 * eigenem Wochenlimit. Wer einen Chat festlegt, plant für Tage; die Session ist dafür
 * zu kurz.
 */
function weekTexts(usage: Limits): string {
  const weeks = [weekOf(usage), ...(usage?.primary.slice(2) ?? [])].filter((l) => l !== null);
  return weeks.map((l) => `${l.label} ${percentText(l)}`).join(" · ");
}

/** Zeilen der Liste an der Pille: „Folgt Standard“, dann je Konto „Fest <Name>“. */
export function pillRows(account: TileAccount, accounts: readonly AccountView[], lang: Lang): PillRow[] {
  const pinned = pinnedId(account, accounts);
  const standard = accounts.find((a) => a.isDefault);
  const follow: PillRow = {
    id: null,
    index: null,
    label: t(lang, "pillFollow"),
    sub: standard ? t(lang, "pillNow", { label: standard.label }) : "",
    on: pinned === null,
    disabled: false,
  };
  return [
    follow,
    ...accounts.map((a): PillRow => {
      const signedOut = isSignedOut(a);
      return {
        id: a.id,
        index: a.index,
        label: t(lang, "pillFixed", { label: a.label }),
        sub: signedOut ? t(lang, "accSignedOut") : weekTexts(a.usage),
        on: pinned === a.id,
        disabled: signedOut,
      };
    }),
  ];
}

export interface SettingsRow {
  /** Erste Zeile der Spalte „Konto“: die Mail der Anmeldung. */
  who: string;
  state: string;
  /** Die Anmeldung läuft: der Zustand atmet, der Verbrauch ist matt. */
  pending: boolean;
  canMakeDefault: boolean;
  canSignIn: boolean;
  canRemove: boolean;
}

/**
 * Eine Zeile im Abschnitt „Konten“. `waiting` = die Oberfläche hat für dieses Konto eben
 * ein Anmeldefenster geöffnet; es gilt, bis Rust das Konto als angemeldet meldet.
 */
export function settingsRow(account: AccountView, waiting: boolean, lang: Lang): SettingsRow {
  const signedOut = isSignedOut(account);
  const pending = signedOut && waiting;
  return {
    who: account.mail ?? t(lang, signedOut ? "accNew" : "accNoMail"),
    state: t(lang, pending ? "accPending" : signedOut ? "accSignedOut" : "accSignedIn"),
    pending,
    canMakeDefault: !account.isDefault && !signedOut,
    canSignIn: signedOut,
    // Das erste Konto ist Claudes eigener Ordner, das Standardkonto wird gebraucht.
    canRemove: account.index !== 0 && !account.isDefault,
  };
}

/** Konten, auf deren Anmeldung die Oberfläche noch wartet: fertige und entfernte fallen heraus. */
export function stillWaiting(waiting: readonly string[], accounts: readonly AccountView[]): string[] {
  return waiting.filter((id) => accounts.some((a) => a.id === id && isSignedOut(a)));
}

/** Ein abgelehnter Befehl kommt als Satz in der Sprache des Decks; `Error` trägt ihn in `message`. */
export function errorText(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}
