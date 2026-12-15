// Hover-Text der Nutzung in der Leiste: alle Limits mit Reset, Stand und Fehler. Die
// Kontenliste zeigt dasselbe ohne Hover in ihren Zeilen (views/accounts).

import { forwardRef, type CSSProperties } from "react";
import type { UsageView } from "../../bindings/UsageView";
import { t, type Lang } from "../../logic/i18n";
import type { Scheme } from "../../logic/palette";
import { dotColor, percentText } from "../../logic/usage";

interface Props {
  usage: UsageView;
  lang: Lang;
  scheme: Scheme;
  style?: CSSProperties;
}

export const UsageTip = forwardRef<HTMLDivElement, Props>(function UsageTip({ usage, lang, scheme, style }, ref) {
  const rows = [...usage.primary, ...usage.extra];
  return (
    <div ref={ref} className="usage-tip" role="tooltip" style={style}>
      <div className="usage-tip-head">{t(lang, "usageHead")}</div>
      {usage.account && <div className="usage-tip-account">{t(lang, "usageAccount", { account: usage.account })}</div>}
      {rows.map((l) => (
        <div key={l.label} className="usage-tip-row">
          <span className="bar-dot" style={{ background: dotColor(l, scheme) }} />
          <span className="usage-tip-label">{l.label}</span>
          <span className="usage-tip-value" data-unknown={l.percent === null || undefined}>
            {percentText(l)}
          </span>
          {l.resets && <span className="usage-tip-reset">{t(lang, "usageReset", { when: l.resets })}</span>}
        </div>
      ))}
      <div className="usage-tip-foot">
        {usage.asOf}
        {usage.stale && <span> · {t(lang, "usageStale")}</span>}
      </div>
      {usage.error && <div className="usage-tip-error">{usage.error}</div>}
      <div className="usage-tip-hint">{t(lang, "usageOpen")}</div>
    </div>
  );
});
