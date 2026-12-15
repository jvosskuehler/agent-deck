// Die Liste an der Pille einer Kachel: „Folgt Standard“ oder fest auf ein Konto. Wartet
// der Umzug auf das Ende der Antwort, steht darunter „Jetzt wechseln“.
//
// Sie hängt nicht in der Kachel, sondern im Panel: so liegt sie über Nachbarkacheln und
// Leiste, und ihre Lage lässt sich gegen die Fläche des Panels rechnen. Das Fenster ist
// genau so groß wie das Panel; was hinausragte, wäre abgeschnitten (logic/popover.ts).

import { useLayoutEffect, useRef, useState, type CSSProperties } from "react";
import type { AccountView } from "../../bindings/AccountView";
import type { TileAccount } from "../../bindings/TileAccount";
import { commands } from "../../ipc";
import { canMoveNow, errorText, pillRows, type PillRow } from "../../logic/accounts";
import { t, type Lang } from "../../logic/i18n";
import { accountColor } from "../../logic/palette";
import { placePopover, type Placement } from "../../logic/popover";
import { useScheme } from "../useScheme";
import { focusMenu, moveMenuFocus, useDismiss } from "./menuBehavior";

interface Props {
  slot: string;
  /** Die Pille, an der die Liste hängt. */
  anchor: HTMLElement;
  account: TileAccount;
  accounts: AccountView[];
  lang: Lang;
  /** `focusBack`: der Fokus gehört zurück auf die Pille (mit der Tastatur geschlossen). */
  onClose(focusBack: boolean): void;
}

export function TileAccountMenu({ slot, anchor, account, accounts, lang, onClose }: Props) {
  const scheme = useScheme();
  const menuRef = useRef<HTMLDivElement>(null);
  const [place, setPlace] = useState<Placement | null>(null);
  const [error, setError] = useState<string | null>(null);
  const rows = pillRows(account, accounts, lang);

  useDismiss(true, (target) => menuRef.current?.contains(target) === true || anchor.contains(target), onClose);

  // Nach jedem Zeichnen neu messen: Zeilen kommen dazu, die Kachel rückt, ein Fehler
  // macht die Liste höher. Gesetzt wird nur, was sich geändert hat.
  useLayoutEffect(() => {
    const menu = menuRef.current;
    const panel = menu?.offsetParent;
    if (!menu || !(panel instanceof HTMLElement)) return;
    const outer = panel.getBoundingClientRect();
    const left = outer.left + panel.clientLeft;
    const top = outer.top + panel.clientTop;
    const bounds = { left, top, right: left + panel.clientWidth, bottom: top + panel.clientHeight };
    // Ohne die eigene Höchsthöhe messen und aufrunden: bei 125 % ist die Höhe gebrochen, mit
    // Höchsthöhe gemessen sprang sie um ein Pixel hin und her (React-Fehler 185, Panel leer).
    const limit = menu.style.maxHeight;
    menu.style.maxHeight = "none";
    const height = Math.ceil(menu.getBoundingClientRect().height);
    menu.style.maxHeight = limit;
    const next = placePopover(anchor.getBoundingClientRect(), { width: menu.offsetWidth, height }, bounds);
    const local = { ...next, left: next.left - left, top: next.top - top };
    setPlace((prev) =>
      prev && prev.left === local.left && prev.top === local.top && prev.maxHeight === local.maxHeight && prev.above === local.above ? prev : local,
    );
  });

  const placed = place !== null;
  useLayoutEffect(() => {
    if (placed) focusMenu(menuRef.current);
  }, [placed]);

  const pick = (row: PillRow) => {
    if (row.on) {
      onClose(true);
      return;
    }
    setError(null);
    commands.setAgentAccount(slot, row.id).then(
      () => onClose(true),
      (err: unknown) => setError(errorText(err)),
    );
  };

  const moveNow = () => {
    setError(null);
    commands.moveAgentNow(slot).then(
      () => onClose(true),
      (err: unknown) => setError(errorText(err)),
    );
  };

  const style: CSSProperties = place
    ? { left: place.left, top: place.top, maxHeight: place.maxHeight }
    : { left: 0, top: 0, visibility: "hidden" };

  return (
    <div ref={menuRef} className="pill-pop" role="menu" aria-label={t(lang, "pillHead", { slot })} style={style} onKeyDown={moveMenuFocus}>
      <div className="pill-pop-head">{t(lang, "pillHead", { slot })}</div>
      {rows.map((row) => (
        <button
          key={row.id ?? ""}
          type="button"
          role="menuitemradio"
          aria-checked={row.on}
          className="pill-pop-row"
          data-menu-row
          data-on={row.on || undefined}
          disabled={row.disabled}
          onClick={() => pick(row)}
        >
          <span className="acc-check" aria-hidden="true">
            {row.on ? "✓" : ""}
          </span>
          <span className="pdot" style={{ background: row.index === null ? "transparent" : accountColor(row.index, scheme) }} />
          <span>{row.label}</span>
          <span className="pill-pop-sub">{row.sub}</span>
        </button>
      ))}
      {canMoveNow(account) && (
        <>
          <div className="pill-pop-sep" role="separator" />
          <button type="button" role="menuitem" className="pill-pop-row" data-menu-row data-move-now onClick={moveNow}>
            <span className="acc-check" aria-hidden="true" />
            <span className="pdot" style={{ background: "transparent" }} />
            <span>{t(lang, "pillMoveNow")}</span>
            <span className="pill-pop-sub">{t(lang, "pillMoveTo", { label: account.movingTo ?? "" })}</span>
          </button>
          <p className="pill-pop-note">{t(lang, "pillMoveNowHint")}</p>
        </>
      )}
      {error && (
        <p className="acc-error" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}
