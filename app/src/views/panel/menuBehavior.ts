// Was jede aufgeklappte Liste im Panel gleich tut: Escape und ein Druck daneben schließen
// sie, die Pfeiltasten wandern durch ihre Zeilen.

import { useEffect, useRef, type KeyboardEvent as ReactKeyboardEvent } from "react";
import { nextRow } from "../../logic/menuKeys";

/**
 * Solange <open>: Escape oder ein Druck außerhalb ruft <close>. `byKey` = mit Escape
 * geschlossen, dann gehört der Fokus zurück auf den Knopf, der die Liste geöffnet hat.
 */
export function useDismiss(open: boolean, isInside: (target: Node) => boolean, close: (byKey: boolean) => void): void {
  const latest = useRef({ isInside, close });
  latest.current = { isInside, close };

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") latest.current.close(true);
    };
    const onDown = (e: PointerEvent) => {
      if (!latest.current.isInside(e.target as Node)) latest.current.close(false);
    };
    // In der Capture-Phase: Karten und ihre Knöpfe halten den Druck an (stopPropagation),
    // damit kein Ziehen beginnt; die Liste soll trotzdem zugehen.
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("pointerdown", onDown, true);
    return () => {
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("pointerdown", onDown, true);
    };
  }, [open]);
}

const ROWS = "[data-menu-row]:not(:disabled)";

/** `onKeyDown` einer Liste: Pfeile, Pos1 und Ende setzen den Fokus auf die nächste Zeile. */
export function moveMenuFocus(e: ReactKeyboardEvent<HTMLElement>): void {
  const rows = Array.from(e.currentTarget.querySelectorAll<HTMLElement>(ROWS));
  const next = nextRow(e.key, rows.indexOf(document.activeElement as HTMLElement), rows.length);
  if (next === null) return;
  e.preventDefault();
  rows[next].focus({ preventScroll: false });
}

/** Beim Aufklappen: Fokus auf die gewählte Zeile, sonst auf die erste. */
export function focusMenu(menu: HTMLElement | null): void {
  const target = menu?.querySelector<HTMLElement>(`${ROWS}[aria-checked="true"]`) ?? menu?.querySelector<HTMLElement>(ROWS);
  target?.focus({ preventScroll: true });
}
