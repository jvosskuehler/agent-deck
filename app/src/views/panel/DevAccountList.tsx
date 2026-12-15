// Nur im Browser (Mock): die Kontenliste, die in Tauri ein eigenes Fenster ist, erscheint
// hier als Überlagerung unter dem Panel, an der linken Kante des Kontoknopfs. In Tauri
// wird diese Komponente nie gerendert.

import { useLayoutEffect, useState, type RefObject } from "react";
import { createPortal } from "react-dom";
import { previewOrigin } from "../../logic/accountList";
import { AccountListStage } from "../accounts/AccountListStage";

export function DevAccountList({ button }: { button: RefObject<HTMLElement | null> }) {
  const [place, setPlace] = useState<{ host: HTMLElement; left: number; top: number } | null>(null);

  useLayoutEffect(() => {
    const el = button.current;
    const panel = el?.closest(".panel");
    if (!el || !panel) return;
    const host = el.closest<HTMLElement>(".mock-stage") ?? document.body;
    setPlace({ host, ...previewOrigin(el.getBoundingClientRect(), panel.getBoundingClientRect(), host.getBoundingClientRect()) });
  }, [button]);

  if (!place) return null;
  return createPortal(
    <div className="dev-acl" style={{ left: place.left, top: place.top }}>
      <AccountListStage open />
    </div>,
    place.host,
  );
}
