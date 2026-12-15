// Die Kontenliste selbst: je Konto ein Block (Farbpunkt, Name, Domain der Mail und Zahl der
// Agenten; darunter jedes Limit als Zeile mit Balken, Zahl und Restzeit bis zum Reset),
// das Standardkonto hervorgehoben. Ein Konto im Limit ist eine einzige getönte Zeile; ein
// Klick klappt es auf und wieder zu, wählen lässt es sich nicht. Darunter „Konto hinzufügen“ und der Satz eines abgelehnten
// Befehls. Sie zeichnet nur; was ein Klick tut und wo sie steht, entscheidet
// AccountListStage.tsx.

import { forwardRef, type CSSProperties } from "react";
import type { AccountView } from "../../bindings/AccountView";
import type { LimitView } from "../../bindings/LimitView";
import { accountAria, accountSub, agentsText, fullLimit, fullText, isSignedOut, limitRows, usageNote } from "../../logic/accounts";
import { t, type Lang } from "../../logic/i18n";
import { accountColor, PALETTES, type Scheme } from "../../logic/palette";
import { dotColor, percentText } from "../../logic/usage";
import { ChevronDownIcon, PlusIcon, ResetIcon } from "../icons";

interface Props {
  accounts: AccountView[];
  lang: Lang;
  scheme: Scheme;
  error?: string | null;
  /** Aufgeklappte Konten im Limit; `all` = jedes (die Kopie, an der die Bühne ihre Höhe misst). */
  expanded: ReadonlySet<string> | "all";
  onChoose?(account: AccountView): void;
  onToggle?(id: string): void;
  onAdd?(): void;
}

/** Die Spalte der Limit-Namen ist so breit wie der längste Name irgendeines Kontos (Schrift mit fester Breite). */
function labelWidth(accounts: readonly AccountView[]): number {
  return Math.max(7, ...accounts.flatMap((a) => limitRows(a.usage).map((l) => l.label.length)));
}

export const AccountListCard = forwardRef<HTMLDivElement, Props>(function AccountListCard(
  { accounts, lang, scheme, error = null, expanded, onChoose, onToggle, onAdd },
  ref,
) {
  const measure = expanded === "all";
  const style = { "--full-bg": PALETTES[scheme].status.lost.fill, "--label": `${labelWidth(accounts)}ch` } as CSSProperties;
  return (
    <div ref={ref} className="acc-menu" role={measure ? undefined : "menu"} aria-label={measure ? undefined : t(lang, "accSwitch")} aria-hidden={measure || undefined} inert={measure} style={style}>
      {accounts.map((a) => (
        <AccountRow key={a.id} account={a} open={measure || expanded.has(a.id)} measure={measure} lang={lang} scheme={scheme} onChoose={onChoose} onToggle={onToggle} />
      ))}
      <div className="am-line" aria-hidden="true" />
      <button type="button" role="menuitem" className="am-add" data-menu-row={!measure || undefined} onClick={onAdd}>
        <PlusIcon />
        {t(lang, "accAdd")}
      </button>
      {error && (
        <p className="acc-error" role="alert">
          {error}
        </p>
      )}
    </div>
  );
});

type RowProps = Pick<Props, "lang" | "scheme" | "onChoose" | "onToggle"> & {
  account: AccountView;
  /** Ein Konto im Limit zeigt seine Limits (aufgeklappt); für alle anderen ohne Bedeutung. */
  open: boolean;
  measure: boolean;
};

function AccountRow({ account, open, measure, lang, scheme, onChoose, onToggle }: RowProps) {
  const signedOut = isSignedOut(account);
  const full = signedOut ? null : fullLimit(account.usage);
  const collapsed = full !== null && !open;
  const usage = signedOut || collapsed ? null : account.usage;
  const rows = limitRows(usage);
  const note = usage ? usageNote(usage, lang) : "";
  const color = accountColor(account.index, scheme);
  return (
    <button
      type="button"
      role="menuitemradio"
      aria-checked={account.isDefault}
      aria-expanded={full ? !collapsed : undefined}
      aria-label={accountAria(account, lang, full !== null, collapsed)}
      className="am-row"
      data-menu-row={!measure || undefined}
      data-account={account.id}
      data-default={account.isDefault || undefined}
      data-full={full !== null || undefined}
      style={{ "--acc": color } as CSSProperties}
      disabled={signedOut}
      onClick={() => (full ? onToggle?.(account.id) : onChoose?.(account))}
    >
      <span className="am-head">
        <span className="pdot pdot--list" style={{ background: color }} />
        <span className="am-name">{account.label}</span>
        {collapsed ? (
          <>
            <span className="am-fit">
              <i />
              {account.agents > 0 && <span className="am-sub am-sub--full">{agentsText(account.agents, lang)}</span>}
            </span>
            <span className="am-full">{fullText(full, lang)}</span>
            <ChevronDownIcon />
          </>
        ) : (
          <>
            <span className="am-sub">{accountSub(account, lang)}</span>
            {full && (
              <>
                <span className="am-full">{t(lang, "accFull", { limit: full.label })}</span>
                <span className="am-chevron-up">
                  <ChevronDownIcon />
                </span>
              </>
            )}
            {!full && account.isDefault && <span className="am-tag">{t(lang, "accDefaultTag")}</span>}
          </>
        )}
      </span>
      {rows.length > 0 && (
        <span className="am-limits" data-stale={usage?.stale || undefined}>
          {rows.map((l, i) => (
            <LimitRow key={`${i}-${l.label}`} limit={l} scheme={scheme} />
          ))}
        </span>
      )}
      {note && <span className="am-note">{note}</span>}
      {usage?.error && <span className="am-note am-note--error">{usage.error}</span>}
    </button>
  );
}

function LimitRow({ limit, scheme }: { limit: LimitView; scheme: Scheme }) {
  const percent = limit.percent;
  const width = percent === null ? 0 : Math.max(0, Math.min(100, percent));
  return (
    <span className="am-limit" data-full={(percent !== null && percent >= 100) || undefined}>
      <span className="am-limit-label">{limit.label}</span>
      <span className="am-meter">
        <i style={{ width: `${width}%`, background: dotColor(limit, scheme) }} />
      </span>
      <b data-unknown={percent === null || undefined}>{percentText(limit)}</b>
      <span className="am-reset">
        {limit.resets && (
          <>
            <ResetIcon />
            {limit.resets}
          </>
        )}
      </span>
    </span>
  );
}
