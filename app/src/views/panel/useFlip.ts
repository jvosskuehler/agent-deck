// Kinder eines Behälters rücken weich an ihren neuen Platz (Rechnung: logic/flip.ts).
//
// Gleiten über `translate` mit `composite: "add"`, nicht über `transform`: das gehört der
// Zieh-Mechanik (Inline-Stil), und ein neuer Umzug mitten in einem laufenden setzt dort an,
// wo die Kachel gerade ist. Eine verschwundene Kachel blendet als ihr eigener, von React
// schon gelöster Knoten aus; er liegt absolut über dem Raster und fängt keinen Zeiger.

import { useLayoutEffect, useRef, type RefObject } from "react";
import { durationMs, flipSteps, type Spot } from "../../logic/flip";

interface Seen {
  spots: Map<string, Spot>;
  els: Map<string, HTMLElement>;
}

const token = (name: string) => getComputedStyle(document.documentElement).getPropertyValue(name).trim();

function measure(box: HTMLElement): Seen {
  const spots = new Map<string, Spot>();
  const els = new Map<string, HTMLElement>();
  for (const child of Array.from(box.children)) {
    const key = child instanceof HTMLElement ? child.dataset.flip : undefined;
    if (!key) continue;
    const el = child as HTMLElement;
    spots.set(key, { x: el.offsetLeft, y: el.offsetTop, w: el.offsetWidth, h: el.offsetHeight });
    els.set(key, el);
  }
  return { spots, els };
}

function fadeOut(box: HTMLElement, ghost: HTMLElement, spot: Spot, ms: number, easing: string) {
  Object.assign(ghost.style, {
    position: "absolute",
    left: `${spot.x}px`,
    top: `${spot.y}px`,
    width: `${spot.w}px`,
    height: `${spot.h}px`,
    margin: "0",
    gridArea: "auto",
    transform: "none",
    pointerEvents: "none",
  });
  ghost.removeAttribute("data-flip");
  box.appendChild(ghost);
  const gone = () => ghost.remove();
  ghost.animate([{ opacity: 1 }, { opacity: 0, scale: "0.94" }], { duration: ms, easing, fill: "forwards" }).finished.then(gone, gone);
  window.setTimeout(gone, ms + 250);
}

/**
 * Kinder mit `data-flip="<key>"` gleiten nach jedem Zeichnen von der alten an die neue Lage,
 * neue blenden ein, verschwundene an ihrer alten Lage aus. `frozen`: nur Lagen merken
 * (beim Ziehen und Ablegen bewegt die Zieh-Mechanik selbst). Eingeklappt bewegt sich nichts.
 */
export function useFlip(boxRef: RefObject<HTMLElement | null>, frozen: boolean): void {
  const seen = useRef<Seen | null>(null);
  useLayoutEffect(() => {
    const box = boxRef.current;
    if (!box) return;
    const now = measure(box);
    const before = seen.current;
    seen.current = now;
    if (frozen || !before || box.closest('[data-phase="closed"]')) return;
    const steps = flipSteps(before.spots, now.spots);
    if (steps.length === 0) return;
    const move = durationMs(token("--motion-move"));
    const enter = durationMs(token("--motion-enter"));
    const exit = durationMs(token("--motion-exit"));
    const easeOut = token("--ease-out") || "ease-out";
    const easeIn = token("--ease-in") || "ease-in";
    for (const s of steps) {
      if (s.kind === "move" && move > 0) {
        now.els.get(s.key)?.animate([{ translate: `${s.dx}px ${s.dy}px` }, { translate: "0px 0px" }], {
          duration: move,
          easing: easeOut,
          composite: "add",
        });
      } else if (s.kind === "enter" && enter > 0) {
        now.els.get(s.key)?.animate([{ opacity: 0, scale: "0.94" }, { opacity: 1, scale: "1" }], { duration: enter, easing: easeOut });
      } else if (s.kind === "leave" && exit > 0) {
        const ghost = before.els.get(s.key);
        if (ghost && !ghost.isConnected) fadeOut(box, ghost, s.spot, exit, easeIn);
      }
    }
  });
}
