// Ansicht `#/costs`: das Kostenfenster (`cost_window.rs`). Tokenkosten je Ticket über
// einen Zeitraum, mit Zusammensetzung, Modellen und Rangliste; ein Klick auf ein Ticket
// zeigt nur dieses. Per Kostentaste aufgeklappt (`deck://costs-popup`) steht oben eine
// Leiste mit ×, sonst liegt das Fenster randlos in der freien Kachel.

import { useState } from "react";
import type { CostView } from "../../bindings/CostView";
import { commands } from "../../ipc";
import { useCosts, useCostsPopup, useDeckPart } from "../../ipc/hooks";
import { chartModel, fmtCost, nameOf, rangeLabel, RANGE_KEYS, type Focus, type RangeKey } from "../../logic/costChart";
import { langFromView, t, type Lang } from "../../logic/i18n";
import { CostChart } from "./CostChart";
import "../../styles/costs.css";

const RANGE_STORE = "deck.costs.range";

function storedRange(): RangeKey {
  try {
    const v = window.localStorage.getItem(RANGE_STORE);
    return RANGE_KEYS.includes(v as RangeKey) ? (v as RangeKey) : "w1";
  } catch {
    return "w1";
  }
}

function standText(stand: number, lang: Lang): string {
  const d = new Date(stand * 1000);
  return `· ${t(lang, "costsAsOf", { time: `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}` })}`;
}

export function CostsView() {
  const costs = useCosts();
  const lang = useDeckPart((v) => langFromView(v?.lang));
  const popup = useCostsPopup();
  const [range, setRange] = useState<RangeKey>(storedRange);
  const [focus, setFocus] = useState<Focus>(null);
  const pickRange = (k: RangeKey) => {
    setRange(k);
    setFocus(null);
    try {
      window.localStorage.setItem(RANGE_STORE, k);
    } catch {
      // ohne Speicher eben jedes Mal 7 Tage
    }
  };
  return (
    <main className="costs-window" data-popup={popup ? "" : undefined}>
      {popup && (
        <div className="costs-popup-bar">
          <span>{t(lang, "costsTitle")}</span>
          <button type="button" className="costs-close" aria-label={t(lang, "costsClose")} title={t(lang, "costsClose")} onClick={commands.closeCostsPopup}>
            ×
          </button>
        </div>
      )}
      <div className="costs-body">
        <section className="costs-card">
          <header className="costs-head">
            <span>{t(lang, "costsTitle")}</span>
            {costs && <span className="costs-stand">{standText(costs.stand, lang)}</span>}
            <div className="costs-seg" role="group" aria-label={t(lang, "costsRange")}>
              {RANGE_KEYS.map((k) => (
                <button key={k} type="button" data-on={k === range ? "" : undefined} onClick={() => pickRange(k)}>
                  {rangeLabel(k, lang)}
                </button>
              ))}
            </div>
          </header>
          <CostPane costs={costs} range={range} focus={focus} setFocus={setFocus} lang={lang} />
        </section>
      </div>
    </main>
  );
}

function CostPane({ costs, range, focus, setFocus, lang }: { costs: CostView | null; range: RangeKey; focus: Focus; setFocus(f: Focus): void; lang: Lang }) {
  const [plotPx, setPlotPx] = useState(0);
  const model = costs ? chartModel(costs, range, focus, lang, plotPx) : null;
  if (!model || !costs) {
    return <p className="costs-empty">{t(lang, "costsReading")}</p>;
  }
  const first = costs.firstAt;
  const short = range === "m1" && first !== null && first > costs.stand - 29 * 86_400;
  const tip = (key: string, value: number, mix: { read: number; write: number; output: number; input: number }) =>
    t(lang, "costsRowTip", {
      name: nameOf(key, lang),
      pct: String(Math.round((value / (model.total || 1)) * 100)),
      read: fmtCost(mix.read, lang),
      write: fmtCost(mix.write, lang),
      output: fmtCost(mix.output, lang),
      input: fmtCost(mix.input, lang),
    });
  return (
    <>
      <div className="costs-big">
        <b>{fmtCost(model.shown, lang)}</b>
        <span className="costs-sub">{model.headline}</span>
        {model.delta && <span className="costs-sub costs-strong">{model.delta}</span>}
      </div>
      <div className="costs-mix">
        {model.mix.map((m) => (
          <span key={m.name}>
            {m.name} <b>{m.pct}</b>
          </span>
        ))}
        <span className="costs-models">{model.models}</span>
      </div>
      <div className="costs-row">
        <CostChart model={model} rangeKey={range} lang={lang} onWidth={setPlotPx} />
        <div className="costs-rank">
          {model.rank.map((r) => (
            <button
              key={r.key || "none"}
              type="button"
              data-on={focus === r.key ? "" : undefined}
              data-dim={focus !== null && focus !== r.key ? "" : undefined}
              onClick={() => setFocus(focus === r.key ? null : r.key)}
              title={tip(r.key, r.value, r.mix)}
            >
              <span className="costs-rank-l">
                <i style={{ background: r.color }} />
                <span className="costs-rank-name">{r.name}</span>
                <b>{fmtCost(r.value, lang)}</b>
              </span>
              <span className="costs-rank-bar">
                <span style={{ width: `${r.share * 100}%`, background: r.color }} />
              </span>
            </button>
          ))}
          <p className="costs-hint">
            {short
              ? t(lang, "costsSince", { date: new Date((first ?? 0) * 1000).toLocaleDateString(lang === "en" ? "en-GB" : "de-DE") })
              : t(lang, "costsClickHint")}
          </p>
        </div>
      </div>
    </>
  );
}
