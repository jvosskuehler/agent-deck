// Welche Kachel ihre Kontoliste offen hat. Der Stand liegt im Panel, nicht in der
// Kachel: es ist immer höchstens eine Liste offen, und sie wird im Panel gezeichnet
// (TileAccountMenu.tsx).

import { useCallback, useEffect, useState, type ReactNode } from "react";
import type { DeckView } from "../../bindings/DeckView";
import type { Lang } from "../../logic/i18n";
import { TileAccountMenu } from "./TileAccountMenu";

interface OpenMenu {
  slot: string;
  anchor: HTMLElement;
}

interface AccountMenu {
  /** Slot der Kachel mit offener Liste, sonst null. */
  openSlot: string | null;
  /** Klick auf die Pille: auf, beim zweiten Klick wieder zu. */
  toggle(slot: string, pill: HTMLElement): void;
  /** Die Liste, ins Panel zu setzen. */
  element: ReactNode;
}

export function useAccountMenu(view: DeckView | null, panelOpen: boolean, lang: Lang): AccountMenu {
  const [menu, setMenu] = useState<OpenMenu | null>(null);

  const toggle = useCallback((slot: string, anchor: HTMLElement) => {
    setMenu((prev) => (prev?.slot === slot ? null : { slot, anchor }));
  }, []);

  const tile = menu ? view?.blocks.flatMap((b) => b.tiles).find((x) => x.slot === menu.slot) : undefined;
  const account = tile?.account ?? null;
  // Die Kachel ist weg, es gibt nur noch ein Konto oder das Panel klappt ein: zu.
  const gone = menu !== null && (!account || !panelOpen);
  useEffect(() => {
    if (gone) setMenu(null);
  }, [gone]);

  const close = useCallback(
    (focusBack: boolean) => {
      if (focusBack && menu?.anchor.isConnected) menu.anchor.focus();
      setMenu(null);
    },
    [menu],
  );

  const element =
    menu && account && panelOpen && view ? (
      <TileAccountMenu key={menu.slot} slot={menu.slot} anchor={menu.anchor} account={account} accounts={view.accounts} lang={lang} onClose={close} />
    ) : null;

  return { openSlot: element ? menu!.slot : null, toggle, element };
}
