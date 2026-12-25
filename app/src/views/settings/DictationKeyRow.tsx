// Zeile „Diktiertaste“: „Ändern“ wartet auf den nächsten Tastendruck. Den liest Rust am
// Tastatur-Hook; verliert das Fenster den Fokus, ist die Wahl abgebrochen. Warum eine Wahl
// nicht galt, steht an der Stelle der Taste.

import { useEffect, useState } from "react";
import { commands } from "../../ipc";
import { t, type Lang } from "../../logic/i18n";
import { Row } from "./controls";

interface Props {
  lang: Lang;
  name: string;
}

export function DictationKeyRow({ lang, name }: Props) {
  const [key, setKey] = useState(name);
  const [choosing, setChoosing] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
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
    setProblem(null);
    commands
      .orpheusPickKey()
      .then((picked) => picked && setKey(picked))
      .catch((err: unknown) => setProblem(String(err)))
      .finally(() => setChoosing(false));
  };

  return (
    <Row label={t(lang, "orpheusKey")} alert={problem !== null}>
      <div className="set-path">
        <span className="set-path-value" data-key data-empty={choosing || undefined} role="status">
          {choosing ? t(lang, "orpheusKeyPress") : (problem ?? key)}
        </span>
        <button type="button" className="tool-btn" onClick={choosing ? commands.orpheusCancelPick : pick}>
          {t(lang, choosing ? "orpheusKeyCancel" : "orpheusKeyChange")}
        </button>
      </div>
    </Row>
  );
}
