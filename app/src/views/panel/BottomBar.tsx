// Untere Leiste: links, nur mit mehreren Konten, der Kontoknopf (AccountSwitch.tsx; seine
// Liste ist ein eigenes Fenster unter dem Panel), dann
// die Nutzung des Standardkontos (Ampelpunkt, „Session 34 %“, „Woche 61 %“), rechts das
// Zahnrad. Hover über der Nutzung zeigt Resets, weitere Limits, Stand und Fehler; Klick
// öffnet claude.ai/settings/usage.
//
// Der Hover-Text steht im Panel selbst über der Leiste, nicht in einem eigenen Fenster:
// das Panel-Fenster ist genau so groß wie sein Inhalt, nach unten wäre kein Platz.

import { useLayoutEffect, useRef, useState } from "react";
import type { AccountView } from "../../bindings/AccountView";
import type { UsageView } from "../../bindings/UsageView";
import { t, type Lang } from "../../logic/i18n";
import { clampLeft } from "../../logic/popover";
import { dotColor, percentText } from "../../logic/usage";
import { useScheme } from "../useScheme";
import { GearIcon } from "../icons";
import { AccountSwitch } from "./AccountSwitch";
import { UsageTip } from "./UsageTip";

interface Props {
  usage: UsageView | null;
  lang: Lang;
  onOpenUsage(): void;
  onOpenSettings(): void;
  /** Die Konten; leer, solange es nur eines gibt. */
  accounts: AccountView[];
  /** Das Panel ist ausgeklappt. */
  active: boolean;
}

export function BottomBar({ usage, lang, onOpenUsage, onOpenSettings, accounts, active }: Props) {
  const [tipOpen, setTipOpen] = useState(false);
  const [switchOpen, setSwitchOpen] = useState(false);
  const [tipLeft, setTipLeft] = useState<number | undefined>(undefined);
  const scheme = useScheme();
  const usageRef = useRef<HTMLButtonElement>(null);
  const tipRef = useRef<HTMLDivElement>(null);
  const showTip = tipOpen && !switchOpen && usage !== null;

  // Der Hover-Text beginnt über der Nutzung, nicht am Rand der Leiste: mit dem Kontoknopf
  // davor stünde er sonst über dem Knopf. Passt er dort nicht ins Panel, rückt er nach links.
  useLayoutEffect(() => {
    const button = usageRef.current;
    const tip = tipRef.current;
    const bar = button?.closest<HTMLElement>(".bar");
    if (!showTip || !button || !tip || !bar) return;
    const left = clampLeft(button.offsetLeft, tip.offsetWidth, bar.clientWidth);
    if (left !== tipLeft) setTipLeft(left);
  });

  return (
    <footer className="bar">
      {accounts.length > 0 && (
        <AccountSwitch accounts={accounts} lang={lang} active={active} onOpenChange={setSwitchOpen} />
      )}
      {usage && usage.primary.length > 0 && (
        <button
          ref={usageRef}
          type="button"
          className="bar-usage"
          data-stale={usage.stale || undefined}
          onClick={onOpenUsage}
          onPointerEnter={() => setTipOpen(true)}
          onPointerLeave={() => setTipOpen(false)}
          onFocus={() => setTipOpen(true)}
          onBlur={() => setTipOpen(false)}
        >
          {usage.primary.map((l) => (
            <span key={l.label} className="bar-limit">
              <span className="bar-dot" style={{ background: dotColor(l, scheme) }} />
              {l.label}
              <span className="bar-value" data-unknown={l.percent === null || undefined}>
                {percentText(l)}
              </span>
            </span>
          ))}
        </button>
      )}
      <span className="bar-spacer" />
      <button
        type="button"
        className="bar-gear"
        aria-label={t(lang, "settings")}
        title={t(lang, "settings")}
        onClick={onOpenSettings}
      >
        <GearIcon size={16} />
      </button>
      {showTip && <UsageTip ref={tipRef} usage={usage} lang={lang} scheme={scheme} style={{ left: tipLeft }} />}
    </footer>
  );
}
