// Eine Kante der Bühne: der Stapel der Marken, beim Ziehen der freie Platz und daneben
// das Schildchen, das sagt, was ein Ablegen auf dieser Seite bedeutet.

import { useEffect, useRef, useState, type CSSProperties } from "react";
import type { StandbyGhost } from "../../bindings/StandbyGhost";
import type { StandbyMark } from "../../bindings/StandbyMark";
import type { StandbySide as SideView } from "../../bindings/StandbySide";
import { t, type Lang } from "../../logic/i18n";
import type { Scheme } from "../../logic/palette";
import { ghostLook, MARK, markLook, markRadius, pillTop, type Side } from "../../logic/standby";
import { grabHandler } from "./grab";

interface SideProps {
  side: Side;
  scheme: Scheme;
}

/** Lage an der eigenen Kante, `offset` nach innen (negativ: hinter der Kante), auf Höhe `y`. */
function atEdge(side: Side, offset: number, y: number): CSSProperties {
  return side === "left" ? { left: 0, translate: `${offset}px ${y}px` } : { right: 0, translate: `${-offset}px ${y}px` };
}

function Mark({ mark, out, side, scheme, fresh }: SideProps & { mark: StandbyMark; out: boolean; fresh: boolean }) {
  const look = markLook(mark, side, out, scheme);
  // Nur beim ersten Zeichnen entschieden: später darf die Marke nicht noch einmal hereinfahren.
  const [arriving] = useState(fresh);
  return (
    <div
      className="standby-mark"
      data-side={side}
      data-arriving={arriving || undefined}
      style={{
        ...atEdge(side, look.offset, mark.y),
        width: look.width,
        height: MARK.height,
        background: look.background,
        borderRadius: markRadius(side),
        boxShadow: look.boxShadow,
        opacity: look.opacity,
        pointerEvents: look.interactive ? "auto" : "none",
      }}
      onPointerDown={grabHandler(mark.slot, side)}
    >
      {look.blink && <i className="standby-mark-blink" style={{ background: look.blink }} />}
      <span className="standby-mark-label" style={{ color: look.ink }}>
        {mark.slot}
      </span>
    </div>
  );
}

function Ghost({ ghost, side, scheme, lang }: SideProps & { ghost: StandbyGhost; lang: Lang }) {
  const look = ghostLook(ghost, scheme);
  return (
    <>
      <div className="standby-pill" data-side={side} data-hot={ghost.hot || undefined} style={{ top: pillTop(ghost.y) }}>
        <b>{t(lang, side === "left" ? "standbyLong" : "standbyHold")}</b>
        <span>{t(lang, side === "left" ? "standbyLongSub" : "standbyHoldSub")}</span>
      </div>
      <div
        className="standby-mark standby-ghost"
        data-side={side}
        style={{
          ...atEdge(side, 0, ghost.y),
          width: look.width,
          height: MARK.height,
          background: look.background,
          borderRadius: markRadius(side),
          boxShadow: look.boxShadow,
        }}
      >
        <span className="standby-mark-label" data-plus={!look.vertical || undefined} style={{ color: look.ink }}>
          {look.label}
        </span>
      </div>
    </>
  );
}

/**
 * Slots, die diese Seite schon gezeigt hat, als Marke oder als freier Platz. Eine Marke, die
 * neu dazukommt, fährt aus der Kante herein; nicht beim ersten Bild der Bühne und nicht,
 * wenn sie aus dem freien Platz wird (der sah beim Loslassen schon aus wie sie).
 */
function useKnownSlots(view: SideView): (slot: string) => boolean {
  const known = useRef<Set<string> | null>(null);
  const first = known.current === null;
  useEffect(() => {
    const now = new Set(view.marks.map((m) => m.slot));
    if (view.ghost) now.add(view.ghost.slot);
    known.current = now;
  });
  return (slot) => first || (known.current?.has(slot) ?? true);
}

export function StandbySide({ side, view, scheme, lang }: SideProps & { view: SideView; lang: Lang }) {
  const known = useKnownSlots(view);
  return (
    <>
      {view.marks.map((mark) => (
        <Mark key={mark.slot} mark={mark} out={view.out} side={side} scheme={scheme} fresh={!known(mark.slot)} />
      ))}
      {view.ghost && <Ghost ghost={view.ghost} side={side} scheme={scheme} lang={lang} />}
    </>
  );
}
