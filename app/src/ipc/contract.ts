// Der Vertrag zwischen Oberfläche und Rust, wie er in docs/IPC.md steht, als Typen.
//
// Wer hier etwas ändert, ändert zuerst IPC.md. Die Nutzlasten sind die aus Rust
// erzeugten Bindings; nichts davon wird hier nachgebaut.

import type { AccountListLayout } from "../bindings/AccountListLayout";
import type { CostView } from "../bindings/CostView";
import type { DeckView } from "../bindings/DeckView";
import type { DockView } from "../bindings/DockView";
import type { KnownServer } from "../bindings/KnownServer";
import type { RemoteAction } from "../bindings/RemoteAction";
import type { RemoteView } from "../bindings/RemoteView";
import type { SettingsView } from "../bindings/SettingsView";
import type { StandbyView } from "../bindings/StandbyView";
import type { TicketView } from "../bindings/TicketView";
import type { TooltipView } from "../bindings/TooltipView";
import type { ListSizes } from "../logic/accountList";

/** Ereignisse Rust → Oberfläche. */
export interface EventPayloads {
  "deck://view": DeckView;
  "deck://dock": DockView;
  "deck://tooltip": TooltipView;
  "deck://tooltip-hide": null;
  /** Rust hat das Fenster mit diesem Label gezeigt (Tooltip, Kontenliste): jetzt einblenden. */
  "deck://overlay-shown": string;
  /** Die Kontenliste der Leiste (Fenster `accounts`) ist auf- bzw. zugegangen. */
  "deck://account-list": boolean;
  "deck://settings": SettingsView;
  "deck://ticket": TicketView;
  /** Standby-Ablage: Marken, Karte, Griff und Umriss der Bühne, bei jeder Änderung. */
  "deck://standby": StandbyView;
  /** Lebenszeichen-Frage an Panel und Griff; Antwort `ui_pong`. */
  "deck://ping": null;
  /** Kostenfenster: neue Tokenkosten je Ticket (nach jedem Lauf mit Änderung, etwa jede Minute). */
  "deck://costs": CostView | null;
  /** Kostenfenster per Kostentaste auf- (true) bzw. zugeklappt (false). */
  "deck://costs-popup": boolean;
  /** Anzeige beim Diktieren mit ORPHEUS. */
  "deck://dictation": DictationState;
}

/** Anzeige beim Diktieren (`dictation_window.rs`). */
export interface DictationState {
  phase: "idle" | "listening" | "writing" | "polishing" | "connecting" | "message";
  /** Pegel, 0 bis 1. */
  level: number;
  polish: boolean;
  text: string;
}

export type EventName = keyof EventPayloads;

/** Rechteck einer Karte in Bildschirm-Pixeln (physisch, wie Win32 sie zählt). */
export interface ScreenRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** Woran die Kontenliste hängt: Kontoknopf, untere Leiste und sichtbares Panel. */
export interface AccountListAnchors {
  button: ScreenRect;
  bar: ScreenRect;
  panel: ScreenRect;
}

/** Was das freie Panel beim Ziehen tut: verschieben oder an der Ecke zoomen. */
export type PanelDragMode = "move" | "zoom" | "slide";

/** Woher ein Fenster gegriffen wird: aus dem Raster (Griff) oder aus einer Ablage (Marke, Karte). */
export type StandbyOrigin = "grid" | "left" | "right";

export type SettingKey = keyof SettingsView;

/** Befehle Oberfläche → Rust (`invoke`), je mit Argumenten und Rückgabe. */
export interface Commands {
  get_view: { args: Record<string, never>; ret: DeckView };
  get_dock: { args: Record<string, never>; ret: DockView };
  get_settings: { args: Record<string, never>; ret: SettingsView };
  panel_content_size: { args: { width: number; height: number }; ret: void };
  focus_slot: { args: { slot: string }; ret: void };
  close_slot: { args: { slot: string }; ret: void };
  create_agent: { args: { letter: string }; ret: void };
  show_tile_menu: { args: { slot: string }; ret: void };
  reorder_tiles: { args: { letter: string; slots: string[] }; ret: void };
  reorder_blocks: { args: { letters: string[] }; ret: void };
  hover_tile: { args: { slot: string | null; rect: ScreenRect | null }; ret: void };
  open_usage_page: { args: Record<string, never>; ret: void };
  open_settings: { args: Record<string, never>; ret: void };
  /** Eine Einstellung; `key` ist ein Feld von SettingsView oder ein Schlüssel einer Erweiterung (`extras`). */
  set_setting: { args: { key: string; value: unknown }; ret: SettingsView };
  /** „Ändern…“ am Repos-Ordner: Ordner-Dialog von Windows; `null` = abgebrochen. Speichern danach per set_setting. */
  pick_folder: { args: { start: string }; ret: string | null };
  /** „Panel neu starten“: frische Instanz, diese endet. */
  restart_panel: { args: Record<string, never>; ret: void };
  /** „Beenden“: das Deck endet, die Agenten laufen weiter. */
  quit_deck: { args: Record<string, never>; ret: void };
  /** Rechtsklick auf den Kopf eines Blocks: natives Menü (anheften bzw. lösen, vergessen). */
  show_block_menu: { args: { letter: string }; ret: void };
  /** Rechtsklick auf die ＋-Karte: natives Menü (angeheftet, letzte Sessions, neue Session in, anderer Ordner). */
  show_plus_menu: { args: Record<string, never>; ret: void };
  /** Karte oder Block wird gezogen: Panel offen halten, auch wenn der Zeiger es verlässt. */
  panel_hold: { args: { hold: boolean }; ret: void };
  /** Freies Panel: Rust folgt dem Zeiger, bis die Taste los ist (verschieben bzw. zoomen). */
  /** x, y: Stelle des Drucks im Panel (clientX/Y, CSS-Pixel), damit das Panel genau dort am Zeiger hängt. */
  panel_drag: { args: { mode: PanelDragMode; x: number; y: number }; ret: void };
  /** Klick auf den Repo-Namen holt das Fenster des Blocks nach vorn (Python: show_window). */
  focus_block: { args: { letter: string }; ret: void };
  /** Der Tooltip meldet seine Größe, damit Rust ihn auf dem Monitor halten kann. */
  tooltip_content_size: { args: { width: number; height: number }; ret: void };
  /** Ein Dialog (z. B. „Tastenkürzel“) meldet seine Inhaltshöhe; das Fenster wächst mit. `width` setzt auch die Breite (Einstellungen kompakt/erweitert). */
  dialog_content_size: { args: { height: number; width?: number }; ret: void };
  /** Inhalt des Ticket-Dialogs (null, solange keiner geöffnet wurde). */
  get_ticket: { args: Record<string, never>; ret: TicketView | null };
  /** Ticket zuweisen (Text) oder abbrechen (null); schließt den Dialog. */
  submit_ticket: { args: { ticket: string | null }; ret: void };
  /** Fenster „Tastenkürzel“ öffnen (Inhalt aus SettingsView.shortcuts). */
  open_keys: { args: Record<string, never>; ret: void };
  /** Standby-Ablage: aktueller Stand der Bühne. */
  get_standby: { args: Record<string, never>; ret: StandbyView };
  /** Druck auf Marke, Karte oder Griff; x, y = clientX/Y (CSS-Pixel der Bühne). Danach folgt Rust dem Zeiger selbst. */
  standby_grab: { args: { slot: string; origin: StandbyOrigin; x: number; y: number }; ret: void };
  /** Antwort auf `deck://ping`: diese Seite lebt (Rust erkennt das Fenster selbst). */
  ui_pong: { args: Record<string, never>; ret: void };
  /**
   * Konten (docs/IPC.md, „Konten“). Ein abgelehnter Befehl scheitert mit einem Satz in der
   * Sprache des Decks (Konto nicht angemeldet, Agenten laufen noch darunter, Agenten in WSL).
   * Der neue Stand kommt über `deck://view` und `deck://settings`.
   */
  /** Standardkonto setzen: neue Agenten starten darunter, nicht festgelegte ziehen um. */
  set_default_account: { args: { id: string }; ret: void };
  /** Einen Agenten auf ein Konto festlegen; `id: null` = er folgt wieder dem Standard. */
  set_agent_account: { args: { slot: string; id: string | null }; ret: void };
  /**
   * Einen Umzug, der auf das Ende der Antwort wartet, sofort beginnen; die laufende
   * Antwort geht verloren. Abgelehnt, wenn kein Umzug ansteht oder schon einer läuft.
   */
  move_agent_now: { args: { slot: string }; ret: void };
  /** Neues Konto anlegen und sein Anmeldefenster öffnen; Antwort ist die neue Id. */
  add_account: { args: Record<string, never>; ret: string };
  /** Das Anmeldefenster eines Kontos noch einmal öffnen. */
  sign_in_account: { args: { id: string }; ret: void };
  /** Konto umbenennen (getrimmt, nicht leer, höchstens 8 Zeichen). */
  rename_account: { args: { id: string; label: string }; ret: void };
  /** Konto entfernen; abgelehnt für das erste Konto, das Standardkonto und solange Agenten darunter laufen. */
  remove_account: { args: { id: string }; ret: void };
  /** Kostenfenster: Startwert der Tokenkosten (null vor dem ersten Lauf). */
  get_costs: { args: Record<string, never>; ret: CostView | null };
  /** Kostenfenster: ist es per Kostentaste aufgeklappt? */
  get_costs_popup: { args: Record<string, never>; ret: boolean };
  /** × im aufgeklappten Kostenfenster: zuklappen. */
  close_costs_popup: { args: Record<string, never>; ret: void };
  /** Mit ORPHEUS verbinden (öffnet den Browser) oder trennen; Antwort: jetzt verbunden? */
  orpheus_link: { args: { connect: boolean }; ret: boolean };
  /** Diktiertaste wählen: wartet auf den nächsten Tastendruck; `null` = abgebrochen. */
  orpheus_pick_key: { args: Record<string, never>; ret: string | null };
  orpheus_cancel_pick: { args: Record<string, never>; ret: void };
  /** Server für den Remote-Modus: Stand der Einrichtung und der Verbindung. */
  get_remote: { args: Record<string, never>; ret: RemoteView };
  /** Server aus der ssh-Konfiguration des Laptops, als Vorschläge. */
  remote_known: { args: Record<string, never>; ret: KnownServer[] };
  /** Server prüfen; ist alles da, gilt er als eingerichtet. */
  remote_check: { args: { host: string }; ret: RemoteView };
  /** Ein Schritt der Einrichtung im eigenen Fenster; antwortet, wenn es zu ist und neu geprüft wurde. */
  remote_step: { args: { host: string; action: RemoteAction }; ret: RemoteView };
  /** Remote-Modus: neue Agenten auf dem Server (true) oder dem Laptop starten. */
  remote_set_mode: { args: { on: boolean }; ret: RemoteView };
  /** Repos-Ordner auf dem Server; abgelehnt, wenn es ihn dort nicht gibt. */
  remote_set_repos: { args: { path: string }; ret: RemoteView };
  /** Eigene Claude-Regeln und Erinnerungen auf den Server kopieren; Antwort: Zahl der Dateien. */
  remote_set_sync: { args: { on: boolean }; ret: RemoteView };
  /** Sofort abgleichen, auch wenn dabei viele Erinnerungen verschwinden. */
  remote_sync_now: { args: Record<string, never>; ret: RemoteView };
  /** Server entfernen; abgelehnt, solange dort Agenten laufen. */
  remote_remove: { args: Record<string, never>; ret: RemoteView };
  /** Klick auf den Kontoknopf: die Kontenliste (eigenes Fenster) auf, beim zweiten Klick zu. */
  account_list_toggle: { args: { anchors: AccountListAnchors }; ret: void };
  /** Die Liste meldet ihre Größe (CSS-Pixel); die Antwort sagt, wie sie die Bühne füllt. */
  account_list_size: { args: { sizes: ListSizes }; ret: AccountListLayout };
  /** Die Bühne ist gezeichnet: Rust zeigt das Fenster und gibt ihm den Fokus. */
  account_list_ready: { args: Record<string, never>; ret: void };
  /** Liste schließen; der Fokus geht an das Fenster von vorher zurück. */
  account_list_close: { args: Record<string, never>; ret: void };
}

export type CommandName = keyof Commands;

export type Unlisten = () => void;

/** Was eine Ansicht vom Hintergrund braucht: Befehle rufen, Ereignisse hören. */
export interface Backend {
  /** true in Tauri, false im Browser mit Mock. */
  readonly native: boolean;
  invoke<K extends CommandName>(cmd: K, args: Commands[K]["args"]): Promise<Commands[K]["ret"]>;
  listen<E extends EventName>(event: E, handler: (payload: EventPayloads[E]) => void): Unlisten;
  /** Bildschirmrechteck eines Elements (für hover_tile). */
  screenRect(el: Element): Promise<ScreenRect>;
  /** Wirksamer Zoom der Webview (DockView.zoom), für screenRect. */
  setZoom(zoom: number): void;
  /** Befehl einer Erweiterung (nicht in `Commands`, `extensions.ts`). */
  invokeAny<T>(cmd: string, args: Record<string, unknown>): Promise<T>;
  /** Ereignis einer Erweiterung (nicht in `EventPayloads`). */
  listenAny<T>(event: string, handler: (payload: T) => void): Unlisten;
}
