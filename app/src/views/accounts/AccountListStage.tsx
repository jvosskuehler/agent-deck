// Die Bühne der Kontenliste: die Liste, rundum Luft für den Schatten. In Tauri füllt sie
// das Fenster `accounts`, im Browser liegt sie als Überlagerung unter dem Panel
// (DevAccountList.tsx).
//
// Ablauf beim Öffnen (docs/IPC.md): messen → account_list_size; die Antwort sagt, ob die
// Liste oben oder unten steht; ist das gezeichnet → account_list_ready, erst dann zeigt
// Rust das Fenster. Die Bühne hält von Anfang an die Höhe frei, die die Liste mit allen
// aufgeklappten Konten hat (gemessen an einer unsichtbaren Kopie), damit das Fenster beim
// Aufklappen nicht umzieht.

import { useEffect, useRef, useState, type KeyboardEvent, type PointerEvent } from "react";
import type { AccountListLayout } from "../../bindings/AccountListLayout";
import type { AccountView } from "../../bindings/AccountView";
import { commands } from "../../ipc";
import { useDeckView, useOverlayPhase } from "../../ipc/hooks";
import { listSizes, STAGE_PAD, type ListSizes } from "../../logic/accountList";
import { errorText } from "../../logic/accounts";
import { langFromView } from "../../logic/i18n";
import { focusMenu, moveMenuFocus } from "../panel/menuBehavior";
import { useScheme } from "../useScheme";
import { AccountListCard } from "./AccountListCard";
import "../../styles/bar.css";
import "../../styles/accounts.css";
import "../../styles/account-list.css";

const STAGE_STYLE = { padding: `${STAGE_PAD.top}px ${STAGE_PAD.x}px ${STAGE_PAD.bottom}px` };
const NONE: ReadonlySet<string> = new Set();

export function AccountListStage({ open }: { open: boolean }) {
  const view = useDeckView();
  const scheme = useScheme();
  const lang = langFromView(view?.lang);
  const accounts = view?.accounts ?? [];
  const phase = useOverlayPhase("accounts", open);
  const [layout, setLayout] = useState<AccountListLayout | null>(null);
  const [sizes, setSizes] = useState<ListSizes | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [expanded, setExpanded] = useState(NONE);
  // Der Fokusring gilt nur der Tastatur: nach einem Mausklick auf den Knopf soll keine Zeile umrandet sein.
  const [keys, setKeys] = useState(false);
  const cardRef = useRef<HTMLDivElement>(null);
  const measureRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    setError(null);
    setExpanded(NONE);
    setKeys(false);
    if (open) focusMenu(cardRef.current);
  }, [open]);

  // Die Liste gibt es nur mit mehreren Konten: fällt das vorletzte weg, wäre sie veraltet.
  const stale = open && view !== null && accounts.length < 2;
  useEffect(() => {
    if (stale) commands.accountListClose();
  }, [stale]);

  useEffect(() => {
    const card = cardRef.current;
    const measure = measureRef.current?.firstElementChild as HTMLElement | null;
    if (!open || !card || !measure) return;
    let last = "";
    let alive = true;
    const report = () => {
      const next = listSizes({ width: card.offsetWidth, height: card.offsetHeight }, { width: measure.offsetWidth, height: measure.offsetHeight });
      const key = JSON.stringify(next);
      if (key === last) return;
      last = key;
      setSizes(next);
      commands.accountListSize(next).then(
        (l) => alive && setLayout({ ...l }),
        (err: unknown) => console.warn("[deck] account_list_size fehlgeschlagen:", err),
      );
    };
    const ro = new ResizeObserver(report);
    ro.observe(card);
    ro.observe(measure);
    report();
    return () => {
      alive = false;
      ro.disconnect();
    };
  }, [open]);

  // Erst wenn die Bühne nach der Antwort gezeichnet ist, darf das Fenster erscheinen.
  useEffect(() => {
    if (open && layout) commands.accountListReady();
  }, [open, layout]);

  const close = () => commands.accountListClose();

  const toggle = (id: string) => {
    setExpanded((now) => {
      const next = new Set(now);
      if (!next.delete(id)) next.add(id);
      return next;
    });
  };

  const choose = (account: AccountView) => {
    if (account.isDefault) {
      close();
      return;
    }
    setError(null);
    commands.setDefaultAccount(account.id).then(close, (err: unknown) => setError(errorText(err)));
  };

  const add = () => {
    close();
    commands.openSettings();
  };

  const onKeyDown = (e: KeyboardEvent<HTMLElement>) => {
    setKeys(true);
    if (e.key === "Escape") close();
    else moveMenuFocus(e);
  };

  // Ein Druck neben die Liste (Luft für den Schatten, frei gehaltene Höhe) meint sie nicht.
  const onPointerDown = (e: PointerEvent<HTMLElement>) => {
    if (!(e.target as Element).closest(".acc-menu")) close();
  };

  return (
    <div
      className="acl-stage"
      data-above={layout?.above || undefined}
      data-keys={keys || undefined}
      data-phase={phase}
      style={{ ...STAGE_STYLE, minHeight: sizes ? sizes.listHeight + STAGE_PAD.top + STAGE_PAD.bottom : undefined }}
      onKeyDown={onKeyDown}
      onPointerDown={onPointerDown}
      onPointerMove={() => {
        if (keys) setKeys(false);
      }}
    >
      <AccountListCard ref={cardRef} accounts={accounts} lang={lang} scheme={scheme} error={error} expanded={expanded} onChoose={choose} onToggle={toggle} onAdd={add} />
      <div ref={measureRef} className="acl-measure">
        <AccountListCard accounts={accounts} lang={lang} scheme={scheme} expanded="all" />
      </div>
    </div>
  );
}
