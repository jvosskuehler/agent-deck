// Zeile „ORPHEUS“: Anmeldung zum Diktieren. Verbinden öffnet den Browser.

import { useState } from "react";
import { commands } from "../../ipc";
import { t, type Lang } from "../../logic/i18n";
import { Row } from "./controls";

interface Props {
  lang: Lang;
  connected: boolean;
  /** Verbunden oder getrennt: die Einstellungen neu holen. */
  onChanged(): void;
  onError(message: string): void;
}

export function OrpheusRow({ lang, connected, onChanged, onError }: Props) {
  const [busy, setBusy] = useState(false);
  const toggle = () => {
    setBusy(true);
    commands
      .orpheusLink(!connected)
      .then(onChanged)
      .catch((err: unknown) => onError(String(err)))
      .finally(() => setBusy(false));
  };
  const state = busy && !connected ? "orpheusWait" : connected ? "orpheusOn" : "orpheusOff";
  return (
    <Row label="ORPHEUS">
      <div className="set-path">
        <span className="set-path-value" data-empty={!connected || undefined}>
          {t(lang, state)}
        </span>
        <button type="button" className="tool-btn" disabled={busy} onClick={toggle}>
          {t(lang, connected ? "orpheusDisconnect" : "orpheusConnect")}
        </button>
      </div>
    </Row>
  );
}
