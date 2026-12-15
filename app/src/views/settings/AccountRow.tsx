// Eine Zeile im Abschnitt „Konten“: Farbpunkt, Name zum Ändern, Zustand der Anmeldung,
// Standard, Entfernen. Was die Zeile anbietet, rechnet logic/accounts.ts. Den Verbrauch
// zeigt die Leiste des Decks, nicht dieses Fenster.

import { useEffect, useState } from "react";
import type { AccountView } from "../../bindings/AccountView";
import { settingsRow } from "../../logic/accounts";
import { t, type Lang } from "../../logic/i18n";
import { accountColor } from "../../logic/palette";
import { useScheme } from "../useScheme";

/** So lang darf ein Name sein (Rust lehnt längere ab): er muss in die Pille passen. */
const LABEL_MAX = 8;

export interface AccountActions {
  onRename(id: string, label: string): void;
  onMakeDefault(id: string): void;
  onSignIn(id: string): void;
  onRemove(id: string): void;
}

interface Props extends AccountActions {
  account: AccountView;
  /** Für dieses Konto ist eben ein Anmeldefenster aufgegangen. */
  waiting: boolean;
  /** Der letzte abgelehnte Befehl an dieser Zeile. */
  error: string | null;
  lang: Lang;
}

export function AccountRow({ account, waiting, error, lang, onRename, onMakeDefault, onSignIn, onRemove }: Props) {
  const scheme = useScheme();
  const row = settingsRow(account, waiting, lang);

  return (
    <div className="acc-row" role="row">
      <span className="acc-dot" aria-hidden="true" style={{ background: accountColor(account.index, scheme) }} />
      <LabelInput value={account.label} rejected={error !== null} ariaLabel={t(lang, "accNameFor", { account: row.who })} onCommit={(label) => onRename(account.id, label)} />
      {/* Die Mail steht im Tooltip: sie sagt, welches Konto es ist, braucht aber keine Spalte. */}
      <span className={`acc-state${row.pending ? " breathe" : ""}`} title={account.mail ?? undefined}>
        {row.state}
      </span>
      <span className="acc-act">
        {account.isDefault && <span className="acc-std">{t(lang, "accDefaultMark")}</span>}
        {row.canMakeDefault && (
          <button type="button" className="tool-btn" onClick={() => onMakeDefault(account.id)}>
            {t(lang, "accMakeDefault")}
          </button>
        )}
        {row.canSignIn && (
          <button type="button" className="tool-btn" onClick={() => onSignIn(account.id)}>
            {t(lang, "accSignIn")}
          </button>
        )}
      </span>
      {row.canRemove ? (
        <button type="button" className="acc-rm" aria-label={t(lang, "accRemoveFor", { account: account.label })} title={t(lang, "accRemove")} onClick={() => onRemove(account.id)}>
          ×
        </button>
      ) : (
        <span />
      )}
      {error && (
        <span className="acc-row-error" role="alert">
          {error}
        </span>
      )}
    </div>
  );
}

interface LabelInputProps {
  value: string;
  /** Der Name wurde abgelehnt: das Feld zeigt wieder den gespeicherten. */
  rejected: boolean;
  ariaLabel: string;
  onCommit(label: string): void;
}

/** Gespeichert wird beim Verlassen des Felds oder mit Enter, nicht bei jedem Tastendruck. */
function LabelInput({ value, rejected, ariaLabel, onCommit }: LabelInputProps) {
  const [draft, setDraft] = useState(value);
  // Neuer Stand aus Rust (gespeichert oder abgelehnt): ins Feld übernehmen.
  useEffect(() => setDraft(value), [value, rejected]);
  const commit = () => {
    const clean = draft.trim();
    if (clean === value) return;
    // Ein leeres Feld lehnte Rust ab; der alte Name ist die ehrlichere Antwort.
    if (clean === "") setDraft(value);
    else onCommit(clean);
  };
  return (
    <input
      className="acc-name"
      aria-label={ariaLabel}
      value={draft}
      maxLength={LABEL_MAX}
      spellCheck={false}
      onChange={(e) => setDraft(e.target.value)}
      onBlur={commit}
      onKeyDown={(e) => {
        if (e.key === "Enter") e.currentTarget.blur();
        if (e.key === "Escape") setDraft(value);
      }}
    />
  );
}
