// Die Pille an der Oberkante einer Kachel: unter welchem Konto der Agent läuft. Folgt er
// dem Standard, zeigt sie sich erst beim Hover; ist er festgelegt, steht sie gefüllt mit
// Schloss da. Ein Klick öffnet die Liste (TileAccountMenu.tsx).

import type { TileAccount } from "../../bindings/TileAccount";
import { pillAria, pillLook } from "../../logic/accounts";
import type { Lang } from "../../logic/i18n";
import { accountColor, accountOnColor } from "../../logic/palette";
import { LockIcon } from "../icons";
import { useScheme } from "../useScheme";

interface Props {
  slot: string;
  account: TileAccount;
  /** Die Liste dieser Kachel ist offen. */
  open: boolean;
  lang: Lang;
  onToggle(slot: string, pill: HTMLElement): void;
}

export function AccountPill({ slot, account, open, lang, onToggle }: Props) {
  const scheme = useScheme();
  const look = pillLook(account, open);
  const color = accountColor(account.index, scheme);

  return (
    <button
      type="button"
      className={`pill${look.breathing ? " breathe" : ""}`}
      data-quiet={look.quiet || undefined}
      data-ring={look.ring}
      aria-haspopup="menu"
      aria-expanded={open}
      aria-label={pillAria(slot, account, lang)}
      style={look.filled ? { background: color, color: accountOnColor(scheme) } : undefined}
      // Ein Druck auf die Pille ist weder Klick auf die Karte noch Beginn eines Ziehens.
      onPointerDown={(e) => e.stopPropagation()}
      onClick={(e) => {
        e.stopPropagation();
        onToggle(slot, e.currentTarget);
      }}
    >
      {look.filled ? <LockIcon /> : <span className="pdot" style={{ background: color }} />}
      <span>{account.label}</span>
    </button>
  );
}
