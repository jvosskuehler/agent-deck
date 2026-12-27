// Beispieldaten für den Browser ohne Tauri: so, wie Rust sie schicken würde.
//
// Ein Heimat-Block „Repos“ mit sechs Agenten in allen Zuständen und ein Repo-Block mit
// drei Agenten, einer davon getrennt. Die Texte entsprechen
// denen der Vorlagen in docs/design-refs, damit Screenshots vergleichbar sind.

import type { BlockView } from "../../bindings/BlockView";
import type { CacheStage } from "../../bindings/CacheStage";
import type { CacheView } from "../../bindings/CacheView";
import type { RefSource } from "../../bindings/RefSource";
import type { RefView } from "../../bindings/RefView";
import type { SettingsView } from "../../bindings/SettingsView";
import type { Status } from "../../bindings/Status";
import type { TileView } from "../../bindings/TileView";
import type { UsageView } from "../../bindings/UsageView";
import type { Lang } from "../../logic/i18n";

const STATUS_TEXT: Record<Status, [string, string]> = {
  waiting: ["Rückfrage", "needs input"],
  thinking: ["denkt", "thinking"],
  done: ["ungelesen", "unread"],
  lost: ["getrennt", "disconnected"],
  idle: ["idle", "idle"],
  none: ["", ""],
};

export function statusText(status: Status, lang: Lang): string {
  return STATUS_TEXT[status][lang === "en" ? 1 : 0];
}

/** Dringlichkeit wie im Python-Deck: Rückfrage vor getrennt vor ungelesen vor denkt. */
const RANK: Partial<Record<Status, number>> = { waiting: 0, lost: 1, done: 2, thinking: 3 };

export function urgentOf(blocks: readonly BlockView[]): Status | null {
  let best: Status | null = null;
  for (const b of blocks) {
    for (const t of b.tiles) {
      const r = RANK[t.status];
      if (r === undefined) continue;
      if (best === null || r < (RANK[best] ?? 99)) best = t.status;
    }
  }
  return best;
}

type TileSeed = Omit<TileView, "statusLabel" | "statusChangedAt" | "selected" | "ticket" | "pr" | "cache" | "account" | "folder" | "otherEnv"> &
  Partial<Pick<TileView, "ticket" | "pr" | "cache" | "folder" | "otherEnv">>;

const ORIGIN: Record<RefSource, [string, string]> = {
  assigned: ["zugewiesen", "assigned"],
  branch: ["Branch", "branch"],
  folder: ["Ordner", "folder"],
  worktree: ["Worktree", "Worktree"],
  statusline: ["Claude Code", "Claude Code"],
  title: ["Titel", "title"],
  chat: ["Chat", "Chat"],
};

/** Bezug wie aus `ref_sources.rs`: Titel und Chat sind geraten (gedimmt). */
function ref(text: string, source: RefSource): RefView {
  return { text, source, detected: source === "title" || source === "chat", origin: ORIGIN[source][0] };
}

function cache(text: string, stage: CacheStage): CacheView {
  return { text, stage };
}

const HOME: TileSeed[] = [
  { slot: "B1", status: "waiting", model: "Opus 5.5", effort: "xhigh", mode: "auto", title: "DEMO-4062 Gratismonat: Testuhr in Stripe vorstellen", ticket: ref("DEMO-4062", "assigned"), pr: ref("#355", "statusline"), cache: cache("6 min", "low") },
  { slot: "B2", status: "thinking", model: "Opus 5.5", effort: "ultracode", mode: "bypass", title: "DEMO-3773 Rechtekonzept Integrationstests", ticket: ref("DEMO-3773", "branch") },
  { slot: "B3", status: "done", model: "Fable 5.2", effort: "high", mode: "auto", title: "PR 180 Review-Threads schließen", folder: "demoprojekt-desktop", ticket: ref("DEMO-4116", "folder"), pr: ref("#1234", "statusline"), cache: cache("42 min", "warm") },
  { slot: "B4", status: "lost", model: "Opus 5.5", effort: "xhigh", mode: "auto", title: "DEMO-3192 Mehrfach-RDS auf der Test-VM", ticket: ref("DEMO-3192", "assigned"), cache: cache("kalt", "cold") },
  { slot: "B5", status: "idle", model: "Opus 5.5", effort: "max", mode: "auto", title: "Agent Deck neues Design", folder: "api", otherEnv: "windows", ticket: ref("DEMO-4116", "chat"), pr: ref("#347", "chat"), cache: cache("kalt", "cold") },
  { slot: "B6", status: "idle", model: "Opus 5.5", effort: "high", mode: "auto", title: "Raster neu legen", cache: cache("18 min", "warm") },
  { slot: "B7", status: "done", model: "Opus 5.5", effort: "xhigh", mode: "auto", title: "DEMO-4256 Tests laufen parallel", ticket: ref("DEMO-4256", "folder"), pr: ref("#213", "statusline"), cache: cache("31 min", "warm") },
  { slot: "B8", status: "thinking", model: "Opus 5.5", effort: "xhigh", mode: "bypass", title: "Backend-Monorepo: Module verschieben", ticket: ref("DEMO-4257", "branch") },
];

const REPO: TileSeed[] = [
  { slot: "A1", status: "thinking", model: "Opus 5.5", effort: "xhigh", mode: "auto", title: "Rechtstexte als PDF", ticket: ref("DEMO-4107", "assigned") },
  { slot: "A2", status: "idle", model: "Fable 5.2", effort: "high", mode: "plan", title: "Plan für /sessions", ticket: ref("DEMO-4062", "worktree") },
  { slot: "A3", status: "lost", model: "Opus 5.5", effort: "xhigh", mode: "auto", title: "Gruppen-Claim für AD FS", ticket: ref("DEMO-4105", "assigned") },
];

function tile(seed: TileSeed, lang: Lang, selected: string, now: number): TileView {
  const en = lang === "en";
  const local = (r: RefView | null | undefined) => (r ? { ...r, origin: ORIGIN[r.source][en ? 1 : 0] } : null);
  const c = seed.cache?.stage === "cold" ? { ...seed.cache, text: en ? "cold" : "kalt" } : (seed.cache ?? null);
  return {
    ...seed,
    ticket: local(seed.ticket),
    pr: local(seed.pr),
    cache: c,
    statusLabel: statusText(seed.status, lang),
    selected: seed.slot === selected,
    statusChangedAt: now,
    // Das Konto setzt `mockAccounts.ts` (mit nur einem Konto bleibt es leer).
    account: null,
    folder: seed.folder ?? null,
    otherEnv: seed.otherEnv ?? null,
  };
}

/** Zusatzblock für ?blocks=3, damit sich Blöcke ziehen lassen. */
const EXTRA: TileSeed[] = [
  { slot: "C1", status: "idle", model: "Opus 5.5", effort: "high", mode: "auto", title: "Update-Kanal prüfen" },
  { slot: "C2", status: "done", model: "Fable 5.2", effort: "medium", mode: "plan", title: "PR 347 Review", pr: ref("#347", "statusline") },
];

/**
 * <home>: Fensterreihen des Heimat-Blocks (`?rows=4,1`), <screenCols>: wie viele Fenster
 * auf dem Monitor nebeneinander passen (`?cols=4`); <only>: nur der Heimat-Block
 * (`?blocks=1`, wie im Alltag seit es nur noch Windows Terminal gibt).
 */
export function initialBlocks(lang: Lang, now: number, extra = false, home: number[] = [3, 3], screenCols = 3, only = false): BlockView[] {
  const selected = "B2";
  const count = Math.min(HOME.length, home.reduce((a, b) => a + b, 0));
  const blocks: BlockView[] = [
    { letter: "B", name: "Repos", home: true, connected: true, rows: home, screenCols, tiles: HOME.slice(0, count).map((s) => tile(s, lang, selected, now)) },
  ];
  if (!only) {
    blocks.push({ letter: "A", name: "demoprojekt-management-api", home: false, connected: true, rows: [3], screenCols: 3, tiles: REPO.map((s) => tile(s, lang, selected, now)) });
  }
  if (extra) {
    blocks.push({ letter: "C", name: "demoprojekt-desktop", home: false, connected: true, rows: [2], screenCols: 3, tiles: EXTRA.map((s) => tile(s, lang, selected, now)) });
  }
  return blocks;
}

/** Ampel wie `deck_core::claude::usage::severity_color` ohne Angabe der API. */
function light(percent: number): string {
  if (percent < 50) return "#6ee7a8";
  return percent < 80 ? "#ffc48a" : "#ff6b6b";
}

/** Nutzung eines Kontos; ohne `of` die des Hauptkontos (34 % Session, 61 % Woche). */
export function usage(lang: Lang, of: { session: number; week: number; account: string | null } = { session: 34, week: 61, account: "a@example.org" }): UsageView {
  const de = lang !== "en";
  return {
    primary: [
      { label: "Session", percent: of.session, color: light(of.session), resets: de ? "2 Std. 10 Min." : "2h 10min" },
      { label: de ? "Woche" : "Week", percent: of.week, color: light(of.week), resets: de ? "4 Tg. 9 Std." : "4d 9h" },
      { label: "Fable", percent: 43, color: "#6ee7a8", resets: de ? "4 Tg. 9 Std." : "4d 9h" },
    ],
    extra: [{ label: de ? "Woche Opus" : "Week Opus", percent: 22, color: "#6ee7a8", resets: de ? "4 Tg. 9 Std." : "4d 9h" }],
    stale: false,
    account: of.account,
    error: null,
    asOf: "",
  };
}

export function initialSettings(): SettingsView {
  return {
    model: "opus[1m]",
    mode: "auto",
    effort: "xhigh",
    language: "german",
    dockEdge: "top",
    reposRoot: "C:/Users/name/Repos",
    reposState: "ok",
    agentEnv: "windows",
    wslDistro: "",
    wslDistros: ["Ubuntu", "Debian"],
    appearance: "system",
    autoCompact: true,
    autoUpdate: true,
    orpheusConnected: false,
    orpheusKey: "Strg rechts",
    version: "0.8.0",
    // Die Konten trägt `mockAccounts.ts` bei jedem Senden ein.
    accounts: [],
    extras: [],
    shortcuts: [
      { keys: "Strg+<", action: "Zum Agenten, der am längsten wartet" },
      { keys: "Strg+Shift+<", action: "Alle Agenten nach vorn, nochmal: zurück" },
      { keys: "Alt+V", action: "Bild aus der Zwischenablage einfügen" },
    ],
  };
}

/** Eine neue Installation: so sieht das Fenster beim ersten Start aus. */
export function freshSettings(): Partial<SettingsView> {
  return {
    model: "",
    mode: "default",
    reposRoot: "",
    reposState: "unset",
    agentEnv: "wsl",
    wslDistro: "Ubuntu",
  };
}

/** Zusammenfassungen für den Tooltip, wie die KI sie liefern würde. */
export const SUMMARIES: Record<string, { summary: string; lastPrompt: string }> = {
  B1: { summary: "Fragt, ob die Testuhr in der Stripe-Sandbox auf den 1. des Monats vorgestellt werden soll, damit der Gratismonat abläuft.", lastPrompt: "Stell die Testuhr vor und prüf die Rechnung" },
  B2: { summary: "Lässt die Integrationstests zum Rechtekonzept auf dem Testserver laufen; 3 von 41 sind noch rot.", lastPrompt: "Mach die Integrationstests grün" },
  B3: { summary: "Alle Review-Threads in PR 180 beantwortet und aufgelöst, Commit 4ca3429 gepusht.", lastPrompt: "Schließ die Review-Threads" },
  B4: { summary: "Zweite RDP-Sitzung auf der Test-VM gestartet; das Fenster antwortet nicht mehr.", lastPrompt: "Teste die zweite Sitzung auf demo3192-ts" },
  B5: { summary: "Neues Aussehen des Decks: Karten nach Variante 05, Farben nach Variante 01.", lastPrompt: "Bau die Oberfläche nach DESIGN.md" },
  A1: { summary: "Rechtstexte als PDF: baut die Vorschau für die Endnutzer-Seite.", lastPrompt: "Bau das PDF für die Rechtstexte" },
  A2: { summary: "Plant die Umstellung der Sessions-Route, wartet auf Freigabe.", lastPrompt: "Mach einen Plan für /sessions" },
  A3: { summary: "Gruppen-Claim: Anleitung für AD FS geschrieben, Fenster getrennt.", lastPrompt: "Schreib die Anleitung für den Gruppen-Claim" },
};
