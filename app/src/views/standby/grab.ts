// Der eine Befehl der Bühne: Druck auf Marke, Karte oder Griff. Ab dann folgt Rust dem
// Zeiger selbst (auch außerhalb der Webview), die Ansicht zeichnet nur weiter.

import type { PointerEvent } from "react";
import { commands } from "../../ipc";
import type { StandbyOrigin } from "../../ipc/contract";

/** Druck mit der Haupttaste meldet Slot, Herkunft und Stelle (clientX/Y). */
export function grabHandler(slot: string, origin: StandbyOrigin) {
  return (e: PointerEvent) => {
    if (e.button !== 0) return;
    // Sonst beginnt die Webview eine eigene Auswahl oder ein eigenes Ziehen.
    e.preventDefault();
    commands.standbyGrab(slot, origin, e.clientX, e.clientY);
  };
}
