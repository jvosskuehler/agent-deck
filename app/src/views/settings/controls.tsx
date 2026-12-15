// Bausteine des Einstellungsfensters: jede Einstellung ist eine Zeile, der Name links,
// die Bedienung rechts (Segmente, Textfeld, Auswahlliste oder Ordner mit „Ändern…“).

import { useEffect, useId, useState, type ReactNode } from "react";
import type { Option } from "../../logic/settingsOptions";

interface RowProps {
  label: string;
  /** Kleine Zeile unter der Bedienung: was die Wahl bewirkt. */
  hint?: string;
  /** Id des Felds, zu dem der Name gehört (Textfeld, Auswahlliste). */
  htmlFor?: string;
  /** Hervorheben: hier fehlt etwas. */
  alert?: boolean;
  children: ReactNode;
}

export function Row({ label, hint, htmlFor, alert, children }: RowProps) {
  return (
    <div className="set-line" data-alert={alert || undefined}>
      {htmlFor ? (
        <label className="set-line-label" htmlFor={htmlFor}>
          {label}
        </label>
      ) : (
        <span className="set-line-label">{label}</span>
      )}
      {children}
      {hint && <span className="set-line-hint">{hint}</span>}
    </div>
  );
}

interface SegRowProps {
  label: string;
  options: Option[];
  value: string | null;
  hint?: string;
  onChange(value: string): void;
}

export function SegRow({ label, options, value, hint, onChange }: SegRowProps) {
  return (
    <Row label={label} hint={hint}>
      <div className="seg" role="radiogroup" aria-label={label}>
        {options.map((o) => {
          const on = o.value === value;
          return (
            <button
              key={o.value}
              type="button"
              role="radio"
              aria-checked={on}
              className="seg-item"
              data-on={on || undefined}
              onClick={() => !on && onChange(o.value)}
            >
              {o.label}
            </button>
          );
        })}
      </div>
    </Row>
  );
}

interface SelectRowProps {
  label: string;
  options: Option[];
  value: string;
  onChange(value: string): void;
}

/** Eine Auswahl aus einer langen Liste (zu viele für Segmente). */
export function SelectRow({ label, options, value, onChange }: SelectRowProps) {
  const id = useId();
  return (
    <Row label={label} htmlFor={id}>
      <select id={id} className="set-input set-select" value={value} onChange={(e) => onChange(e.target.value)}>
        {options.map((o) => (
          <option key={o.value} value={o.value}>
            {o.label}
          </option>
        ))}
      </select>
    </Row>
  );
}

interface TextRowProps {
  label: string;
  value: string;
  placeholder?: string;
  hint?: string;
  /** Gespeichert wird beim Verlassen des Felds oder mit Enter, nicht bei jedem Tastendruck. */
  onCommit(value: string): void;
}

export function TextRow({ label, value, placeholder, hint, onCommit }: TextRowProps) {
  const id = useId();
  const [draft, setDraft] = useState(value);
  // Neuer Stand aus Rust (gespeichert, normalisiert): ins Feld übernehmen.
  useEffect(() => setDraft(value), [value]);
  const commit = () => {
    if (draft.trim() !== value) onCommit(draft.trim());
  };
  return (
    <Row label={label} hint={hint} htmlFor={id}>
      <input
        id={id}
        className="set-input"
        value={draft}
        placeholder={placeholder}
        spellCheck={false}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={commit}
        onKeyDown={(e) => {
          if (e.key === "Enter") commit();
          if (e.key === "Escape") setDraft(value);
        }}
      />
    </Row>
  );
}

interface PathRowProps {
  label: string;
  value: string;
  empty: string;
  button: string;
  /** Hervorheben: der Ordner fehlt oder taugt nicht. */
  alert: boolean;
  onPick(): void;
}

/** Ein Ordner: Pfad zum Lesen, ändern nur über den Ordner-Dialog von Windows. */
export function PathRow({ label, value, empty, button, alert, onPick }: PathRowProps) {
  return (
    <Row label={label} alert={alert}>
      <div className="set-path">
        <span className="set-path-value" data-empty={!value || undefined} title={value || undefined}>
          {/* Das Feld läuft rechts-nach-links (lange Pfade kürzen vorn); <bdi> hält den Pfad
              selbst links-nach-rechts, sonst wandert ein führendes `/` (WSL) ans Ende. */}
          {value ? <bdi>{value}</bdi> : empty}
        </span>
        <button type="button" className="tool-btn" onClick={onPick}>
          {button}
        </button>
      </div>
    </Row>
  );
}
