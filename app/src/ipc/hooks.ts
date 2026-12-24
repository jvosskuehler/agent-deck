// React-Haken auf die Schnittstelle: Startwert per get_*, danach jedes Ereignis.
//
// Jede Ansicht ruft beim Start einmal den passenden get_*-Befehl (IPC.md), damit sie
// nicht auf das erste Ereignis warten muss. Kommt ein Ereignis vor der Antwort an,
// gewinnt das Ereignis: es ist das neuere.

import { useEffect, useRef, useState } from "react";
import type { CostView } from "../bindings/CostView";
import type { DeckView } from "../bindings/DeckView";
import type { DockView } from "../bindings/DockView";
import type { StandbyView } from "../bindings/StandbyView";
import type { TicketView } from "../bindings/TicketView";
import type { TooltipView } from "../bindings/TooltipView";
import type { DictationState, EventName, EventPayloads } from "./contract";
import { sameContent } from "../logic/equal";
import { commands, getBackend } from "./index";

type Live<E extends EventName> = [EventPayloads[E] | null, (value: EventPayloads[E]) => void];

/**
 * Für Erweiterungen (`extensions.ts`): Startwert per eigenem Befehl, danach ihr Ereignis.
 * Dieselben Regeln wie `useLive`: ein Ereignis vor der Antwort gewinnt.
 */
export function useExtraLive<T>(event: string, initial: () => Promise<T | null>): [T | null, (value: T) => void] {
  const [value, setValue] = useState<T | null>(null);
  useEffect(() => {
    let gotEvent = false;
    let alive = true;
    const off = getBackend().listenAny<T>(event, (p) => {
      gotEvent = true;
      setValue(p);
    });
    initial()
      .then((v) => {
        if (alive && !gotEvent) setValue(v);
      })
      .catch((err) => console.warn(`[deck] Startwert für ${event} fehlt:`, err));
    return () => {
      alive = false;
      off();
    };
    // initial ist je Ansicht fest; eine neue Funktion je Render soll nicht neu abonnieren.
  }, [event]);
  return [value, setValue];
}

/**
 * Startwert plus jedes Ereignis. Ein Startwert null (es gibt noch nichts, etwa keinen
 * Ticket-Dialog) lässt den Wert null. Der Setzer gibt einen eigenen Stand vor, bis das
 * nächste Ereignis kommt.
 */
function useLive<E extends EventName>(event: E, initial: () => Promise<EventPayloads[E] | null>): Live<E> {
  const [value, setValue] = useState<EventPayloads[E] | null>(null);
  useEffect(() => {
    let gotEvent = false;
    let alive = true;
    const off = getBackend().listen(event, (p) => {
      gotEvent = true;
      setValue(p);
    });
    initial()
      .then((v) => {
        if (alive && !gotEvent) setValue(v);
      })
      .catch((err) => console.warn(`[deck] Startwert für ${event} fehlt:`, err));
    return () => {
      alive = false;
      off();
    };
    // initial ist je Ansicht fest; eine neue Funktion je Render soll nicht neu abonnieren.
  }, [event]);
  return [value, setValue];
}

export function useDeckView(): DeckView | null {
  return useLive("deck://view", commands.getView)[0];
}

/**
 * Nur ein Teil der Ansicht: gezeichnet wird, wenn er sich ändert, nicht bei jeder Meldung
 * irgendeiner Karte. Für die kleinen Fenster neben dem Panel. `pick` ist je Ansicht fest.
 */
export function useDeckPart<T>(pick: (view: DeckView | null) => T): T {
  const [part, setPart] = useState<T>(() => pick(null));
  useEffect(() => {
    let gotEvent = false;
    let alive = true;
    const take = (view: DeckView | null) =>
      setPart((old) => {
        const next = pick(view);
        return sameContent(old, next) ? old : next;
      });
    const off = getBackend().listen("deck://view", (view) => {
      gotEvent = true;
      take(view);
    });
    commands
      .getView()
      .then((view) => {
        if (alive && !gotEvent) take(view);
      })
      .catch((err) => console.warn("[deck] Startwert für deck://view fehlt:", err));
    return () => {
      alive = false;
      off();
    };
    // pick ist je Ansicht fest, siehe oben.
  }, []);
  return part;
}

export function useDock(): DockView | null {
  return useLive("deck://dock", commands.getDock)[0];
}

/**
 * Einstellungen samt Setzer für das sofortige Zeigen einer Auswahl. Die Antwort auf
 * set_setting kann vor dem Ereignis ankommen; beides ist derselbe Stand, gezeigt wird
 * der jeweils letzte. Darum genügt ein Stand für beides.
 */
export function useSettings(): Live<"deck://settings"> {
  return useLive("deck://settings", commands.getSettings);
}

/** Inhalt des Ticket-Dialogs; jedes Öffnen schickt den Slot neu. */
export function useTicket(): TicketView | null {
  return useLive("deck://ticket", commands.getTicket)[0];
}

/** Standby-Ablage: was die Bühne über dem Monitor der Agentenfenster zeigt. */
export function useStandby(): StandbyView | null {
  return useLive("deck://standby", commands.getStandby)[0];
}

/** Kostenfenster: Tokenkosten je Ticket; null, solange der erste Lauf fehlt. */
export function useCosts(): CostView | null {
  return useLive("deck://costs", commands.getCosts)[0];
}

/** Kostenfenster: per Kostentaste aufgeklappt (dann mit Leiste und ×)? */
export function useCostsPopup(): boolean {
  return useLive("deck://costs-popup", commands.getCostsPopup)[0] ?? false;
}

/**
 * Wie weit ein Overlay-Fenster eingeblendet ist. `waiting`: der Inhalt steht schon,
 * aber durchsichtig, bis Rust das Fenster gezeigt hat (`deck://overlay-shown`); das erste
 * Bild eines frisch gezeigten Fensters ist oft noch das alte. `out` blendet aus und ist
 * zugleich der Ruhestand, das Fenster verbirgt Rust nach dem Ausblenden.
 */
export type OverlayPhase = "waiting" | "in" | "out";

export function useOverlayPhase(label: string, wanted: boolean): OverlayPhase {
  const [phase, setPhase] = useState<OverlayPhase>("out");
  const want = useRef(wanted);
  want.current = wanted;
  useEffect(() => setPhase((p) => (wanted ? (p === "in" ? "in" : "waiting") : "out")), [wanted]);
  useEffect(
    () =>
      getBackend().listen("deck://overlay-shown", (shown) => {
        if (shown === label && want.current) setPhase("in");
      }),
    [label],
  );
  return phase;
}

/** Ist die Kontenliste der Leiste offen? Rust öffnet und schließt sie (eigenes Fenster). */
export function useAccountListOpen(): boolean {
  const [open, setOpen] = useState(false);
  useEffect(() => getBackend().listen("deck://account-list", setOpen), []);
  return open;
}

/** Tooltip-Inhalt und ob er gewollt ist. Nach dem Verbergen bleibt der letzte Inhalt
 * stehen, damit er ausblenden kann. */
export function useTooltip(): { tip: TooltipView | null; showing: boolean } {
  const [state, setState] = useState<{ tip: TooltipView | null; showing: boolean }>({ tip: null, showing: false });
  useEffect(() => {
    const b = getBackend();
    const offShow = b.listen("deck://tooltip", (tip) => setState({ tip, showing: true }));
    const offHide = b.listen("deck://tooltip-hide", () => setState((s) => ({ ...s, showing: false })));
    return () => {
      offShow();
      offHide();
    };
  }, []);
  return state;
}

/** Anzeige beim Diktieren; null, bis Rust das erste Mal etwas meldet. */
export function useDictation(): DictationState | null {
  return useLive("deck://dictation", () => Promise.resolve(null))[0];
}
