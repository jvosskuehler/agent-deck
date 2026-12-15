// Abschnitt „Konten“ im Einstellungsfenster: je Konto eine Zeile mit Name, Anmeldung und
// Standard, im Kopf „+ Konto“. Ist das Standardkonto voll, wechselt das Deck von selbst;
// eine Wahl dazu gibt es nicht.
//
// Die Liste selbst kommt aus Rust (`SettingsView.accounts`, neu mit jedem
// `deck://settings`). Hier lebt nur, was Rust nicht weiß: für welches Konto diese
// Oberfläche eben ein Anmeldefenster geöffnet hat (bis es als angemeldet gemeldet wird)
// und welcher Befehl an welcher Zeile abgelehnt wurde.

import { useEffect, useRef, useState } from "react";
import type { AccountView } from "../../bindings/AccountView";
import { commands } from "../../ipc";
import { errorText, isSignedOut, stillWaiting } from "../../logic/accounts";
import { t, type Lang } from "../../logic/i18n";
import { AccountRow } from "./AccountRow";
import "../../styles/settings-accounts.css";

/** Schlüssel für einen Fehler, der zu keiner Zeile gehört („+ Konto“). */
const ADD = "";

interface Props {
  lang: Lang;
  accounts: AccountView[];
  /** Ein Befehl ist durch: das Fenster bestätigt mit „Gespeichert“. */
  onSaved(): void;
}

export function AccountsSection({ lang, accounts, onSaved }: Props) {
  const [waiting, setWaiting] = useState<string[]>([]);
  const [errors, setErrors] = useState<Record<string, string>>({});
  // „+ Konto“ läuft: das neue Konto kann in der Liste stehen, bevor der Befehl seine Id
  // nennt. Was es vorher nicht gab, gilt so lange schon als „Anmeldung läuft“.
  const [adding, setAdding] = useState(false);
  const knownBefore = useRef<string[]>([]);

  useEffect(() => {
    setWaiting((prev) => {
      const next = stillWaiting(prev, accounts);
      return next.length === prev.length ? prev : next;
    });
  }, [accounts]);

  const fail = (key: string) => (err: unknown) => setErrors((prev) => ({ ...prev, [key]: errorText(err) }));
  const clear = (key: string) => setErrors(({ [key]: _, ...rest }) => rest);
  const run = (key: string, command: Promise<unknown>, then: () => void = onSaved) => {
    clear(key);
    command.then(then, fail(key));
  };
  const expect = (id: string) => setWaiting((prev) => (prev.includes(id) ? prev : [...prev, id]));

  const add = () => {
    knownBefore.current = accounts.map((a) => a.id);
    setAdding(true);
    clear(ADD);
    commands
      .addAccount()
      .then(expect, fail(ADD))
      .finally(() => setAdding(false));
  };

  const isWaiting = (a: AccountView) => waiting.includes(a.id) || (adding && !knownBefore.current.includes(a.id));

  return (
    <section className="set-section">
      <div className="set-cap-row">
        <h2 className="set-cap">{t(lang, "accounts")}</h2>
        {/* Ein Anmeldefenster nach dem anderen: zwei offene Anmeldungen im Browser verwechselt man. */}
        <button
          type="button"
          className="tool-btn"
          title={t(lang, "accAddHint")}
          disabled={adding || accounts.some((a) => isSignedOut(a) && isWaiting(a))}
          onClick={add}
        >
          {t(lang, "accAddShort")}
        </button>
      </div>

      <div className="acc-table" role="table" aria-label={t(lang, "accounts")}>
        {accounts.map((a) => (
          <AccountRow
            key={a.id}
            account={a}
            waiting={isWaiting(a)}
            error={errors[a.id] ?? null}
            lang={lang}
            onRename={(id, label) => run(id, commands.renameAccount(id, label))}
            onMakeDefault={(id) => run(id, commands.setDefaultAccount(id))}
            onSignIn={(id) => run(id, commands.signInAccount(id), () => expect(id))}
            onRemove={(id) => run(id, commands.removeAccount(id))}
          />
        ))}
      </div>

      {errors[ADD] && (
        <span className="acc-add-error" role="alert">
          {errors[ADD]}
        </span>
      )}
    </section>
  );
}
