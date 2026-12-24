// Ansicht `#/dictation`: die Anzeige beim Diktieren mit ORPHEUS (`dictation_window.rs`).
// Eine Pille mit Pegel oder Meldung; das Fenster ist nie aktiv und lässt Klicks durch.

import { useDeckPart, useDictation } from "../../ipc/hooks";
import { langFromView, t, type TextKey } from "../../logic/i18n";
import "../../styles/dictation.css";

const LABEL: Record<string, TextKey> = {
  polishing: "dictPolishing",
  connecting: "dictConnecting",
};
/** Höhe der Balken im Verhältnis zueinander; der Pegel skaliert alle. */
const BARS = [0.45, 0.8, 1, 0.7, 0.5];

export function DictationView() {
  const lang = useDeckPart((v) => langFromView(v?.lang));
  const view = useDictation();
  if (!view || view.phase === "idle") return <main className="dict" />;
  const label = LABEL[view.phase];
  const text = label ? t(lang, label) : view.text;
  return (
    <main className="dict">
      <div className="dict-pill" data-phase={view.phase}>
        {view.phase === "listening" && (
          <span className="dict-bars" aria-hidden="true">
            {BARS.map((b, i) => (
              <i key={i} style={{ height: `${Math.round(4 + 14 * b * view.level)}px` }} />
            ))}
          </span>
        )}
        {view.phase !== "listening" && view.phase !== "message" && <span className="dict-dot" aria-hidden="true" />}
        {text && <span className="dict-text">{text}</span>}
        {view.polish && view.phase === "listening" && <span className="dict-mark">{t(lang, "dictPolishMark")}</span>}
      </div>
    </main>
  );
}
