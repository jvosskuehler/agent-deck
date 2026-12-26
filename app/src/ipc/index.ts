// Einstieg in die Schnittstelle: in Tauri die echte Anbindung, im Browser der Mock.
//
// Die Ansichten rufen nur die Funktionen hier, nie `invoke` direkt. So steht an einer
// Stelle, welche Befehle es gibt, und der Mock kann nicht vom Vertrag abweichen.

import { isTauri } from "@tauri-apps/api/core";
import type { RemoteAction } from "../bindings/RemoteAction";
import type { SettingsView } from "../bindings/SettingsView";
import type { ListSizes } from "../logic/accountList";
import type { Backend, PanelDragMode, SettingKey, StandbyOrigin, Unlisten } from "./contract";
import { createMockBackend } from "./mock/mockBackend";
import { createTauriBackend } from "./tauriBackend";

let backend: Backend | null = null;

export function getBackend(): Backend {
  backend ??= isTauri() ? createTauriBackend() : createMockBackend();
  return backend;
}

/** Ein Befehl, dessen Ausgang die Oberfläche nicht braucht: Fehler nur ins Log. */
function fire(promise: Promise<unknown>, what: string): void {
  promise.catch((err) => console.warn(`[deck] ${what} fehlgeschlagen:`, err));
}

export const commands = {
  getView: () => getBackend().invoke("get_view", {}),
  getDock: () => getBackend().invoke("get_dock", {}),
  getSettings: () => getBackend().invoke("get_settings", {}),
  panelContentSize: (width: number, height: number) =>
    fire(getBackend().invoke("panel_content_size", { width, height }), "panel_content_size"),
  focusSlot: (slot: string) => fire(getBackend().invoke("focus_slot", { slot }), "focus_slot"),
  closeSlot: (slot: string) => fire(getBackend().invoke("close_slot", { slot }), "close_slot"),
  createAgent: (letter: string) => fire(getBackend().invoke("create_agent", { letter }), "create_agent"),
  showTileMenu: (slot: string) => fire(getBackend().invoke("show_tile_menu", { slot }), "show_tile_menu"),
  reorderTiles: (letter: string, slots: string[]) =>
    fire(getBackend().invoke("reorder_tiles", { letter, slots }), "reorder_tiles"),
  reorderBlocks: (letters: string[]) => fire(getBackend().invoke("reorder_blocks", { letters }), "reorder_blocks"),
  hoverTile: async (slot: string | null, el: Element | null) => {
    const b = getBackend();
    const rect = slot && el ? await b.screenRect(el) : null;
    fire(b.invoke("hover_tile", { slot, rect }), "hover_tile");
  },
  openUsagePage: () => fire(getBackend().invoke("open_usage_page", {}), "open_usage_page"),
  openSettings: () => fire(getBackend().invoke("open_settings", {}), "open_settings"),
  setSetting: <K extends SettingKey>(key: K, value: SettingsView[K]) => getBackend().invoke("set_setting", { key, value }),
  /** Einstellung einer Erweiterung (Schlüssel, die SettingsView nicht kennt). */
  setExtraSetting: (key: string, value: unknown) => getBackend().invoke("set_setting", { key, value }),
  restartPanel: () => getBackend().invoke("restart_panel", {}),
  quitDeck: () => getBackend().invoke("quit_deck", {}),
  pickFolder: (start: string) => getBackend().invoke("pick_folder", { start }),
  focusBlock: (letter: string) => fire(getBackend().invoke("focus_block", { letter }), "focus_block"),
  tooltipContentSize: (width: number, height: number) =>
    fire(getBackend().invoke("tooltip_content_size", { width, height }), "tooltip_content_size"),
  dialogContentSize: (height: number, width?: number) =>
    fire(getBackend().invoke("dialog_content_size", width === undefined ? { height } : { height, width }), "dialog_content_size"),
  /** Wie dialogContentSize, aber mit Antwort: fertig, wenn das Fenster seine Größe hat. */
  resizeDialog: (height: number, width: number) => getBackend().invoke("dialog_content_size", { height, width }),
  showBlockMenu: (letter: string) => fire(getBackend().invoke("show_block_menu", { letter }), "show_block_menu"),
  showPlusMenu: () => fire(getBackend().invoke("show_plus_menu", {}), "show_plus_menu"),
  panelHold: (hold: boolean) => fire(getBackend().invoke("panel_hold", { hold }), "panel_hold"),
  panelDrag: (mode: PanelDragMode, x: number, y: number) =>
    fire(getBackend().invoke("panel_drag", { mode, x, y }), "panel_drag"),
  getTicket: () => getBackend().invoke("get_ticket", {}),
  submitTicket: (ticket: string | null) => fire(getBackend().invoke("submit_ticket", { ticket }), "submit_ticket"),
  openKeys: () => fire(getBackend().invoke("open_keys", {}), "open_keys"),
  getStandby: () => getBackend().invoke("get_standby", {}),
  standbyGrab: (slot: string, origin: StandbyOrigin, x: number, y: number) =>
    fire(getBackend().invoke("standby_grab", { slot, origin, x, y }), "standby_grab"),
  uiPong: () => fire(getBackend().invoke("ui_pong", {}), "ui_pong"),
  getCosts: () => getBackend().invoke("get_costs", {}),
  getCostsPopup: () => getBackend().invoke("get_costs_popup", {}),
  closeCostsPopup: () => fire(getBackend().invoke("close_costs_popup", {}), "close_costs_popup"),
  orpheusLink: (connect: boolean) => getBackend().invoke("orpheus_link", { connect }),
  orpheusPickKey: () => getBackend().invoke("orpheus_pick_key", {}),
  orpheusCancelPick: () => fire(getBackend().invoke("orpheus_cancel_pick", {}), "orpheus_cancel_pick"),
  getRemote: () => getBackend().invoke("get_remote", {}),
  remoteKnown: () => getBackend().invoke("remote_known", {}),
  remoteCheck: (host: string) => getBackend().invoke("remote_check", { host }),
  remoteStep: (host: string, action: RemoteAction) => getBackend().invoke("remote_step", { host, action }),
  remoteSetMode: (on: boolean) => getBackend().invoke("remote_set_mode", { on }),
  remoteSetRepos: (path: string) => getBackend().invoke("remote_set_repos", { path }),
  remoteSetSync: (on: boolean) => getBackend().invoke("remote_set_sync", { on }),
  remoteSyncNow: () => getBackend().invoke("remote_sync_now", {}),
  remoteRemove: () => getBackend().invoke("remote_remove", {}),
  // Konten: mit Antwort, damit die Oberfläche einen abgelehnten Befehl zeigen kann.
  setDefaultAccount: (id: string) => getBackend().invoke("set_default_account", { id }),
  setAgentAccount: (slot: string, id: string | null) => getBackend().invoke("set_agent_account", { slot, id }),
  moveAgentNow: (slot: string) => getBackend().invoke("move_agent_now", { slot }),
  addAccount: () => getBackend().invoke("add_account", {}),
  signInAccount: (id: string) => getBackend().invoke("sign_in_account", { id }),
  renameAccount: (id: string, label: string) => getBackend().invoke("rename_account", { id, label }),
  removeAccount: (id: string) => getBackend().invoke("remove_account", { id }),
  /** Kontenliste der Leiste: an Knopf, Leiste und Panel aufhängen (zweiter Klick schließt). */
  accountListToggle: async (button: Element, bar: Element, panel: Element) => {
    const b = getBackend();
    const [buttonRect, barRect, panelRect] = await Promise.all([b.screenRect(button), b.screenRect(bar), b.screenRect(panel)]);
    fire(b.invoke("account_list_toggle", { anchors: { button: buttonRect, bar: barRect, panel: panelRect } }), "account_list_toggle");
  },
  accountListSize: (sizes: ListSizes) => getBackend().invoke("account_list_size", { sizes }),
  accountListReady: () => fire(getBackend().invoke("account_list_ready", {}), "account_list_ready"),
  accountListClose: () => fire(getBackend().invoke("account_list_close", {}), "account_list_close"),
};

/** Befehle und Ereignisse einer Erweiterung (`extensions.ts`), ohne Typen im Vertrag. */
export const extra = {
  invoke: <T>(cmd: string, args: Record<string, unknown> = {}) => getBackend().invokeAny<T>(cmd, args),
  /** Wie `invoke`, aber der Ausgang interessiert nicht: Fehler nur ins Log. */
  fire: (cmd: string, args: Record<string, unknown> = {}) => fire(getBackend().invokeAny(cmd, args), cmd),
  listen: <T>(event: string, handler: (payload: T) => void): Unlisten => getBackend().listenAny<T>(event, handler),
};

export function isNative(): boolean {
  return getBackend().native;
}
