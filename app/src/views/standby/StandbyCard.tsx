// Die Info-Karte der Marke unter dem Zeiger: was der geparkte Agent tut und wie weit er
// ist, in der Fläche seines Zustands. Sie hängt mittig an der Marke, bleibt aber in der
// Bühne; dafür misst sie ihre Höhe (der Inhalt ist je Agent verschieden lang).

import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties } from "react";
import type { StandbyBar } from "../../bindings/StandbyBar";
import type { StandbyCard as CardView } from "../../bindings/StandbyCard";
import type { StandbyPlan } from "../../bindings/StandbyPlan";
import { toneOf, type Scheme } from "../../logic/palette";
import { barLook, CARD, cardShift, segmentFill, sideOf } from "../../logic/standby";
import { grabHandler } from "./grab";

function useStageHeight(): number {
  const [height, setHeight] = useState(() => window.innerHeight);
  useEffect(() => {
    const onResize = () => setHeight(window.innerHeight);
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, []);
  return height;
}

function Plan({ plan, pig }: { plan: StandbyPlan; pig: string }) {
  return (
    <span className="standby-card-prog">
      <span className="standby-card-prow">
        <span className="standby-card-step">{plan.step}</span>
        <span className="standby-card-gap" />
        <b>{plan.rest}</b>
      </span>
      <span className="standby-card-segs">
        {plan.segments.map((seg, i) => (
          <i
            key={i}
            className={seg.state === "current" ? "breathe" : undefined}
            style={{ flexGrow: seg.share, background: segmentFill(seg.state, pig) }}
          />
        ))}
      </span>
      <span className="standby-card-prow standby-card-prow--small">
        <span>{plan.percent}</span>
        <span className="standby-card-gap" />
        <span>{plan.count}</span>
      </span>
    </span>
  );
}

function Bar({ bar }: { bar: StandbyBar }) {
  const look = barLook(bar.kind, bar.percent);
  return (
    <span className="standby-card-prog" data-dim={look.dim || undefined}>
      <span className="standby-card-prow">
        <span>{bar.label}</span>
        <span className="standby-card-gap" />
        <b>{bar.value}</b>
      </span>
      {look.track && (
        <span className="standby-card-bar">
          <i data-running={look.running || undefined} style={{ width: `${look.width}%` }} />
        </span>
      )}
    </span>
  );
}

function CardBody({ card }: { card: CardView }) {
  return (
    <>
      <span className="standby-card-row">
        <span className="standby-card-id">{card.slot}</span>
        {card.refs && <span className="standby-card-ref">{card.refs}</span>}
        <span className="standby-card-gap" />
        <span>{card.since}</span>
      </span>
      <span className="standby-card-title">{card.title}</span>
      {card.plan && <Plan plan={card.plan} pig="var(--st-pig)" />}
      {!card.plan && card.bars.length === 0 && card.stand && <span className="standby-card-stand">{card.stand}</span>}
      {card.bars.map((bar, i) => (
        <Bar key={i} bar={bar} />
      ))}
      {card.rows.length > 0 && (
        <span className="standby-card-notes">
          {card.rows.map((row, i) => (
            <span key={i} className="standby-card-nrow">
              <span className="standby-card-nlabel">{row.label}</span>
              <span>{row.text}</span>
            </span>
          ))}
        </span>
      )}
      {card.cache && <span className="standby-card-row standby-card-cache">{card.cache}</span>}
    </>
  );
}

/**
 * Hält die zuletzt gezeigte Karte, damit sie beim Schließen ausblenden kann statt zu
 * verschwinden. Geschlossen nimmt sie keinen Zeiger an.
 */
export function StandbyCardHost({ card, scheme }: { card: CardView | null; scheme: Scheme }) {
  const last = useRef<CardView | null>(null);
  if (card) last.current = card;
  const shown = card ?? last.current;

  const ref = useRef<HTMLDivElement>(null);
  const [height, setHeight] = useState(0);
  const stageHeight = useStageHeight();
  // Nach jedem Zeichnen messen: der Inhalt wechselt mit der Marke unter dem Zeiger.
  useLayoutEffect(() => {
    const h = ref.current?.offsetHeight ?? 0;
    if (h !== height) setHeight(h);
  });

  if (!shown) return null;
  const side = sideOf(shown.side);
  const tone = toneOf(shown.status, scheme);
  const style = {
    [side]: CARD.inset,
    top: shown.y + cardShift(shown.y, height, stageHeight),
    width: CARD.width,
    background: tone.fill,
    "--st-pig": tone.pig,
    "--st-ink": tone.ink,
  } as CSSProperties;

  return (
    <div
      // Seitenwechsel = neue Karte: sie gleitet von ihrer Kante herein statt quer über die Bühne.
      key={side}
      ref={ref}
      className="standby-card"
      data-side={side}
      data-open={card !== null || undefined}
      style={style}
      onPointerDown={grabHandler(shown.slot, side)}
    >
      <CardBody card={shown} />
    </div>
  );
}
