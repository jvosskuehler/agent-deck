// Hinweis über der Leiste: das Standardkonto ist am Limit oder nicht angemeldet. Text und
// Ziel kommen aus Rust; gibt es ein freies Konto, wechselt ein Klick dorthin.

import { useState } from "react";
import type { AccountNotice } from "../../bindings/AccountNotice";
import { commands } from "../../ipc";
import { errorText } from "../../logic/accounts";
import { t, type Lang } from "../../logic/i18n";

interface Props {
  notice: AccountNotice;
  lang: Lang;
}

export function AccountNoticeRow({ notice, lang }: Props) {
  const [error, setError] = useState<string | null>(null);
  const target = notice.targetId;

  return (
    <div className="acc-notice" role="status">
      <span className="acc-notice-text">
        {notice.text}
        {error && <span className="acc-notice-error">{error}</span>}
      </span>
      {target !== null && (
        <button
          type="button"
          className="acc-notice-btn"
          onClick={() => {
            setError(null);
            commands.setDefaultAccount(target).catch((err: unknown) => setError(errorText(err)));
          }}
        >
          {t(lang, "noticeSwitch", { label: notice.targetLabel ?? "" })}
        </button>
      )}
    </div>
  );
}
