// Zeile „Diktiertaste“: „Ändern“ wartet auf den nächsten Tastendruck. Den liest Rust am
// Tastatur-Hook; verliert das Fenster den Fokus, ist die Wahl abgebrochen.

import { useEffect, useState } from "react";
import { commands } from "../../ipc";
import { t, type Lang } from "../../logic/i18n";
import { Row } from "./controls";

interface Props {
  lang: Lang;
  name: string;
  onError(message: string): void;
}

export function DictationKeyRow({ lang, name, onError }: Props) {
  const [key, setKey] = useState(name);
  const [choosing, setChoosing] = useState(false);
  useEffect(() => setKey(name), [name]);
  useEffect(() => {
    if (!choosing) return;
    window.addEventListener("blur", commands.orpheusCancelPick);
    return () => {
      window.removeEventListener("blur", commands.orpheusCancelPick);
      commands.orpheusCancelPick();
    };
  }, [choosing]);

  const pick = () => {
    setChoosing(true);
    commands
      .orpheusPickKey()
      .then((picked) => picked && setKey(picked))
      .catch((err: unknown) => onError(String(err)))
      .finally(() => setChoosing(false));
  };

  return (
    <Row label={t(lang, "orpheusKey")}>
      <div className="set-path">
        <span className="set-path-value" data-empty={choosing || undefined}>
          {choosing ? t(lang, "orpheusKeyPress") : key}
        </span>
        <button type="button" className="tool-btn" onClick={choosing ? commands.orpheusCancelPick : pick}>
          {t(lang, choosing ? "orpheusKeyCancel" : "orpheusKeyChange")}
        </button>
      </div>
    </Row>
  );
}
