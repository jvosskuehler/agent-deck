// Ansicht `#/tooltip`: eigenes, nie aktives Fenster. Rust setzt Inhalt (deck://tooltip)
// und Lage; die Ansicht meldet ihre Größe zurück, damit Rust sie auf dem Monitor der
// Karte halten kann (tooltip_content_size, Vorschlag, siehe Bericht).

import { useEffect, useRef } from "react";
import { isNative, commands } from "../../ipc";
import { useOverlayPhase, useTooltip } from "../../ipc/hooks";
import { TooltipCard } from "./TooltipCard";
import "../../styles/tooltip.css";

/** Luft um die Karte für den Schatten (px), Teil der gemeldeten Größe. */
const TIP_GUTTER = 8;

export function TooltipView() {
  const { tip, showing } = useTooltip();
  const phase = useOverlayPhase("tooltip", showing);
  const ref = useRef<HTMLDivElement>(null);

  // Je Zeigen neu melden: Rust wartet nach jedem Verbergen auf die Größe, auch beim selben Slot.
  useEffect(() => {
    const el = ref.current;
    if (!el || !showing) return;
    let last = "";
    const report = () => {
      const w = Math.ceil(el.offsetWidth) + 2 * TIP_GUTTER;
      const h = Math.ceil(el.offsetHeight) + 2 * TIP_GUTTER;
      const key = `${w}x${h}`;
      if (key === last) return;
      last = key;
      commands.tooltipContentSize(w, h);
    };
    const ro = new ResizeObserver(report);
    ro.observe(el);
    report();
    return () => ro.disconnect();
  }, [tip?.slot, showing]);

  const content = tip && (
    <div className="tip-window" data-phase={isNative() ? phase : undefined} style={{ padding: TIP_GUTTER }}>
      <TooltipCard ref={ref} tip={tip} />
    </div>
  );

  if (isNative()) return content;
  // Im Browser: auf der Ersatzfläche, mit einem Beispiel, damit es etwas zu sehen gibt.
  return (
    <div className="mock-stage">
      {content ?? (
        <div className="tip-window" style={{ padding: 24 }}>
          <TooltipCard
            tip={{
              slot: "B1",
              ticket: { text: "DEMO-4062", source: "branch", detected: false, origin: "Branch" },
              pr: { text: "#355", source: "statusline", detected: false, origin: "Claude Code" },
              summary:
                "Fragt, ob die Testuhr in der Stripe-Sandbox auf den 1. des Monats vorgestellt werden soll, damit der Gratismonat abläuft.",
              lastPrompt: null,
              origin: ["demoprojekt-management-api · Fenster B · B1", "↳ wt/demo-4062"],
            }}
          />
        </div>
      )}
    </div>
  );
}
