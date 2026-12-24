// Ein Hintergrund ohne Rust: bedient dieselben Befehle und Ereignisse wie IPC.md, mit
// Beispieldaten. Damit lässt sich die Oberfläche allein im Browser bauen und anschauen
// (`pnpm dev`). Er wechselt ab und zu Zustände, damit Atmen und Aufblühen zu sehen sind.
//
// Startwerte über die Adresse: ?lang=en, ?edge=left, ?phase=closed, ?mode=bypassPermissions,
// ?still=1 (keine Zustandswechsel, für Screenshots), ?blocks=3 (dritter Block), ?zoom=0.8,
// ?rows=4,1&cols=4 (Fensterreihen des Heimat-Blocks und Fenster je
// Monitorreihe), ?blocks=1 (nur der Heimat-Block), ?standby=left (Szene der Standby-Ablage
// unter #/standby: rest, grip, left, right, drag, drop; `mockStandby.ts`), ?accounts=1 (nur
// ein Konto: das Panel bleibt wie ohne Konten), ?full=1 (Limit des Standardkontos erreicht),
// ?popup=1 (Kostenfenster unter #/costs wie per Kostentaste aufgeklappt, `mockCosts.ts`).
// ?dict=listening|writing|polishing|connecting|message (Diktatanzeige unter #/dictation),
// ?orpheus=1 (mit ORPHEUS verbunden).
// ?remote=missing|on|down|expiring (Server für den Remote-Modus, `mockRemote.ts`).
// Die Konten und ihre Befehle stehen in `mockAccounts.ts`.
// Playwright steuert über window.__deckMock. Befehle einer Erweiterung bedient, was sie
// mit `registerMockCommands` angemeldet hat (`extensions.ts`); ihre Ereignisse sendet sie
// über `window.__deckMock.emit`.

import type { DeckView } from "../../bindings/DeckView";
import type { DockView } from "../../bindings/DockView";
import type { SettingsView } from "../../bindings/SettingsView";
import type { StandbyView } from "../../bindings/StandbyView";
import type { Status } from "../../bindings/Status";
import type { TileView } from "../../bindings/TileView";
import { langFromSetting, type Lang } from "../../logic/i18n";
import type { Backend, CommandName, Commands, DictationState, EventName, EventPayloads, ScreenRect, Unlisten } from "../contract";
import { mockCommand } from "../../extensions";
import { mockCosts } from "./mockCosts";
import { standbyScene, standbyView, type StandbyScene } from "./mockStandby";
import { createMockAccounts } from "./mockAccounts";
import { createMockRemote } from "./mockRemote";
import { freshSettings, initialBlocks, initialSettings, statusText, SUMMARIES, urgentOf } from "./mockData";

type Handler = (payload: unknown) => void;

interface MockControl {
  setDock(dock: Partial<DockView>): void;
  setStatus(slot: string, status: Status): void;
  /** Standby-Ablage: eine Szene beim Namen oder ein ganz eigener Stand. */
  setStandby(next: StandbyScene | StandbyView): void;
  emit<E extends EventName>(event: E, payload: EventPayloads[E]): void;
  /** Ereignis einer Erweiterung (nicht im Vertrag). */
  emitAny(event: string, payload: unknown): void;
  /** Letzte gemeldete Panelgröße (panel_content_size). */
  contentSize: { width: number; height: number } | null;
  /** Mitschnitt der Befehle, zum Nachprüfen in Playwright. */
  calls: Array<{ cmd: string; args: unknown }>;
}

declare global {
  interface Window {
    __deckMock?: MockControl;
  }
}

/** Übergänge, die im Alltag vorkommen: so wechselt der Mock, nicht wahllos. */
const NEXT: Partial<Record<Status, Status[]>> = {
  idle: ["thinking"],
  thinking: ["waiting", "done", "thinking"],
  waiting: ["thinking"],
  done: ["idle", "thinking"],
};

export function createMockBackend(): Backend {
  const params = new URLSearchParams(window.location.search);
  const handlers = new Map<string, Set<Handler>>();
  const now = () => Date.now() / 1000;

  const settings: SettingsView = { ...initialSettings() };
  // Abschnitte einer Erweiterung im Einstellungsfenster: ihr Mock liefert sie
  // (`registerMockCommands({ mock_settings_extras: … })`, `extensions.ts`).
  settings.extras = (mockCommand("mock_settings_extras")?.({ settings }) as SettingsView["extras"] | undefined) ?? [];
  if (params.get("lang") === "en") settings.language = "english";
  if (params.get("mode")) settings.mode = params.get("mode")!;
  if (params.get("edge")) settings.dockEdge = params.get("edge")!;
  // `?fresh=1`: eine neue Installation (kein Repos-Ordner).
  if (params.get("fresh") === "1") Object.assign(settings, freshSettings());
  // `?appearance=sun`: Hell/Dunkel vorgewählt (system, light, dark, sun).
  if (params.get("appearance")) settings.appearance = params.get("appearance")!;

  let lang: Lang = langFromSetting(settings.language);
  const homeRows = (params.get("rows") ?? "3,3").split(",").map(Number).filter((n) => n > 0);
  const blocks = initialBlocks(lang, now() - 600, params.get("blocks") === "3", homeRows, Number(params.get("cols") ?? 3), params.get("blocks") === "1");
  let dock: DockView = { edge: settings.dockEdge, phase: params.get("phase") ?? "open", zoom: Number(params.get("zoom") ?? 1) };

  const accounts = createMockAccounts({
    single: params.get("accounts") === "1",
    full: params.get("full") === "1",
    lang: () => lang,
    blocks,
    pushView: () => pushView(),
    pushSettings: () => emit("deck://settings", settingsNow()),
  });
  const view = (): DeckView => ({
    blocks, usage: accounts.usage(), urgent: urgentOf(blocks), lang,
    accounts: accounts.views(), accountNotice: accounts.notice(),
  });
  /** Die Einstellungen samt Kontenliste, wie Rust sie schickt. */
  const settingsNow = (): SettingsView => ({ ...settings, accounts: accounts.settingsViews() });

  const emitAny = (event: string, payload: unknown) => {
    handlers.get(event)?.forEach((h) => h(structuredClone(payload)));
  };
  const emit = <E extends EventName>(event: E, payload: EventPayloads[E]) => emitAny(event, payload);
  const pushView = () => emit("deck://view", view());

  const findTile = (slot: string): TileView | undefined => {
    for (const b of blocks) {
      const t = b.tiles.find((x) => x.slot === slot);
      if (t) return t;
    }
    return undefined;
  };

  const setStatus = (slot: string, status: Status) => {
    const t = findTile(slot);
    if (!t || t.status === status) return;
    t.status = status;
    t.statusChangedAt = now();
    // Statustext und Konto: eine zu Ende gegangene Antwort gibt einen wartenden Umzug frei.
    accounts.sync();
    pushView();
  };

  const relabel = () => accounts.sync();

  let scene = standbyScene(params.get("standby"));
  // Ein von außen gesetzter Stand gilt, bis wieder eine Szene gewählt wird.
  let standbyOverride: StandbyView | null = null;
  const standby = (): StandbyView =>
    standbyOverride ?? standbyView(scene, lang, { width: window.innerWidth, height: window.innerHeight });
  const pushStandby = () => emit("deck://standby", standby());
  // Die Lagen der Szenen hängen an der Fenstergröße des Browsers.
  window.addEventListener("resize", pushStandby);

  let nextSlotNo = 6;
  let tipSlot: string | null = null;
  // Kontenliste der Leiste: im Browser eine Überlagerung (DevAccountList.tsx), auf und zu wie in Rust.
  let accountListOpen = false;
  const setAccountList = (open: boolean) => {
    if (accountListOpen === open) return;
    accountListOpen = open;
    emit("deck://account-list", open);
  };
  let summaryTimer = 0;
  const commands: { [K in CommandName]: (args: Commands[K]["args"]) => Commands[K]["ret"] } = {
    get_view: () => view(),
    get_dock: () => ({ ...dock }),
    get_settings: () => settingsNow(),
    panel_content_size: (a) => {
      control.contentSize = { width: a.width, height: a.height };
    },
    focus_slot: ({ slot }) => {
      for (const b of blocks) for (const t of b.tiles) t.selected = t.slot === slot;
      const t = findTile(slot);
      // Wie im echten Deck: wer eine ungelesene Antwort anschaut, hat sie gelesen.
      if (t?.status === "done") setStatus(slot, "idle");
      pushView();
    },
    close_slot: ({ slot }) => {
      for (const b of blocks) b.tiles = b.tiles.filter((t) => t.slot !== slot);
      accounts.forget(slot);
      pushView();
    },
    create_agent: ({ letter }) => {
      const b = blocks.find((x) => x.letter === letter);
      if (!b) return;
      const slot = `${letter}${nextSlotNo++}`;
      b.tiles.push({
        slot, status: "thinking", statusLabel: statusText("thinking", lang), model: "Opus 5.5", effort: "xhigh",
        mode: "auto", title: lang === "en" ? "New session" : "Neue Sitzung",
        ticket: null, pr: null, cache: null, selected: false, statusChangedAt: now(), account: null, folder: null, otherEnv: null,
      });
      // Ein neuer Agent startet unter dem Standardkonto.
      accounts.forget(slot);
      accounts.sync();
      pushView();
    },
    show_tile_menu: ({ slot }) => console.info("[mock] Kontextmenü für", slot),
    reorder_tiles: ({ letter, slots }) => {
      const b = blocks.find((x) => x.letter === letter);
      if (!b) return;
      b.tiles = slots.map((s) => b.tiles.find((t) => t.slot === s)).filter((t): t is TileView => !!t);
      pushView();
    },
    reorder_blocks: ({ letters }) => {
      const sorted = letters.map((l) => blocks.find((b) => b.letter === l)).filter((b): b is (typeof blocks)[number] => !!b);
      blocks.splice(0, blocks.length, ...sorted);
      pushView();
    },
    hover_tile: ({ slot }) => {
      window.clearTimeout(summaryTimer);
      tipSlot = slot;
      if (!slot) {
        emit("deck://tooltip-hide", null);
        return;
      }
      const t = findTile(slot);
      const s = SUMMARIES[slot];
      const origin = originOf(slot);
      const refs = { ticket: t?.ticket ?? null, pr: t?.pr ?? null };
      emit("deck://tooltip", { slot, ...refs, summary: null, lastPrompt: s?.lastPrompt ?? null, origin });
      // Die Zusammenfassung rechnet erst noch, dann kommt sie nach; aber nur, wenn der
      // Tooltip dann noch derselben Karte gilt.
      summaryTimer = window.setTimeout(() => {
        if (tipSlot !== slot) return;
        emit("deck://tooltip", { slot, ...refs, summary: s?.summary ?? null, lastPrompt: s?.lastPrompt ?? null, origin });
      }, 900);
    },
    open_usage_page: () => console.info("[mock] claude.ai/settings/usage"),
    open_settings: () => console.info("[mock] Einstellungen öffnen"),
    set_setting: ({ key, value }) => {
      // Schlüssel einer Erweiterung: ihr Mock antwortet (er ändert ihren Abschnitt in `extras`).
      const ext = mockCommand(`set_setting:${key}`);
      if (ext) {
        ext({ value, settings });
        emit("deck://settings", settingsNow());
        return settingsNow();
      }
      (settings as Record<string, unknown>)[key] = value;
      if (key === "language") {
        lang = langFromSetting(String(value));
        relabel();
        pushView();
        pushStandby();
      }
      if (key === "reposRoot") settings.reposState = String(value) === "" ? "unset" : "ok";
      if (key === "dockEdge") {
        dock = { ...dock, edge: String(value) };
        emit("deck://dock", { ...dock });
      }
      emit("deck://settings", settingsNow());
      return settingsNow();
    },
    set_default_account: ({ id }) => accounts.setDefault(id),
    set_agent_account: ({ slot, id }) => accounts.setAgent(slot, id),
    move_agent_now: ({ slot }) => accounts.moveNow(slot),
    add_account: () => accounts.add(),
    sign_in_account: ({ id }) => accounts.signIn(id),
    rename_account: ({ id, label }) => accounts.rename(id, label),
    remove_account: ({ id }) => accounts.remove(id),
    account_list_toggle: () => setAccountList(!accountListOpen),
    // Im Browser steht die Liste immer unter dem Panel, die Einzelheiten rechts daneben.
    account_list_size: () => ({ above: false, tipLeft: false }),
    account_list_ready: () => emit("deck://overlay-shown", "accounts"),
    account_list_close: () => setAccountList(false),
    restart_panel: () => console.info("[mock] Panel neu starten"),
    quit_deck: () => console.info("[mock] Deck beenden"),
    pick_folder: ({ start }) => {
      console.info("[mock] Ordner-Dialog ab", start);
      return "C:/Users/nutzer/src";
    },
    show_block_menu: ({ letter }) => console.info("[mock] Kontextmenü des Kopfes", letter),
    show_plus_menu: () => console.info("[mock] Kontextmenü der ＋-Karte"),
    panel_hold: () => undefined,
    panel_drag: ({ mode }) => console.info("[mock] Panel ziehen", mode),
    focus_block: ({ letter }) => console.info("[mock] Fenster nach vorn", letter),
    tooltip_content_size: () => {
      if (tipSlot) emit("deck://overlay-shown", "tooltip");
    },
    dialog_content_size: () => undefined,
    get_ticket: () => ({ slot: "B3", current: "", lang }),
    submit_ticket: ({ ticket }) => console.info("[mock] Ticket", ticket),
    get_standby: () => standby(),
    standby_grab: ({ slot, origin }) => console.info("[mock] Standby greifen", slot, origin),
    ui_pong: () => undefined,
    open_keys: () => console.info("[mock] Tastenkürzel öffnen"),
    get_costs: () => mockCosts(Math.floor(Date.now() / 1000)),
    get_costs_popup: () => params.get("popup") === "1",
    close_costs_popup: () => emit("deck://costs-popup", false),
    orpheus_link: ({ connect }) => (settings.orpheusConnected = connect),
    orpheus_pick_key: () => (settings.orpheusKey = "F9"),
    orpheus_cancel_pick: () => undefined,
    ...createMockRemote(params.get("remote"), lang),
  };

  function originOf(slot: string): string[] {
    const b = blocks.find((x) => x.tiles.some((t) => t.slot === slot));
    const win = slot.slice(0, 1);
    const head = [b?.name ?? "", `${lang === "en" ? "Window" : "Fenster"} ${win}`, slot].filter(Boolean).join(" · ");
    const wt = findTile(slot)?.ticket;
    return wt && !wt.detected ? [head, `↳ wt/${wt.text.toLowerCase()}`] : [head];
  }

  const control: MockControl = {
    setDock: (d) => {
      dock = { ...dock, ...d };
      emit("deck://dock", { ...dock });
    },
    setStatus,
    setStandby: (next) => {
      if (typeof next === "string") {
        scene = standbyScene(next);
        standbyOverride = null;
      } else {
        standbyOverride = next;
      }
      pushStandby();
    },
    emit,
    emitAny,
    contentSize: null,
    calls: [],
  };
  window.__deckMock = control;

  if (params.get("orpheus") === "1") settings.orpheusConnected = true;
  const phase = params.get("dict") as DictationState["phase"] | null;
  if (phase) {
    const text = phase === "message" ? "ORPHEUS nicht erreichbar" : "";
    setInterval(() => emit("deck://dictation", { phase, level: Math.random(), polish: params.has("polish"), text }), 120);
  }

  if (params.get("still") !== "1") {
    // Ab und zu einen Zustand weiterdrehen. Getrennte Karten bleiben getrennt.
    window.setInterval(() => {
      const all = blocks.flatMap((b) => b.tiles).filter((t) => NEXT[t.status]);
      if (all.length === 0) return;
      const t = all[Math.floor(Math.random() * all.length)];
      const options = NEXT[t.status]!;
      setStatus(t.slot, options[Math.floor(Math.random() * options.length)]);
    }, 3500);
  }

  // Im Browser entscheidet kein Rust über Ein- und Ausklappen: die Taste d schaltet
  // um, damit sich die Animation ausprobieren lässt.
  window.addEventListener("keydown", (e) => {
    if (e.key === "d") control.setDock({ phase: dock.phase === "open" ? "closed" : "open" });
  });

  function listenAny<T>(event: string, handler: (payload: T) => void): Unlisten {
    const set = handlers.get(event) ?? new Set<Handler>();
    handlers.set(event, set);
    const h = handler as Handler;
    set.add(h);
    return () => set.delete(h);
  }

  return {
    native: false,
    invoke<K extends CommandName>(cmd: K, args: Commands[K]["args"]): Promise<Commands[K]["ret"]> {
      control.calls.push({ cmd, args });
      try {
        // Kopie wie über die echte Schnittstelle (JSON): sonst hielte die Oberfläche die
        // Objekte des Mocks, die er später verändert, und memo sähe keinen Unterschied.
        return Promise.resolve(structuredClone(commands[cmd](args)));
      } catch (err) {
        return Promise.reject(err);
      }
    },
    listen<E extends EventName>(event: E, handler: (payload: EventPayloads[E]) => void): Unlisten {
      return listenAny(event, handler);
    },
    invokeAny<T>(cmd: string, args: Record<string, unknown>): Promise<T> {
      control.calls.push({ cmd, args });
      const run = mockCommand(cmd);
      if (!run) return Promise.reject(new Error(`[mock] unbekannter Befehl ${cmd}`));
      try {
        return Promise.resolve(structuredClone(run(args)) as T);
      } catch (err) {
        return Promise.reject(err);
      }
    },
    listenAny,
    async screenRect(el: Element): Promise<ScreenRect> {
      // Im Browser zählt die Seite als Bildschirm: der Tooltip erscheint als Überlagerung.
      const r = el.getBoundingClientRect();
      return { x: r.left, y: r.top, width: r.width, height: r.height };
    },
    setZoom: () => undefined,
  };
}
