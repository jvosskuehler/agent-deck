// Kontoknopf der unteren Leiste, links von der Nutzung: Farbpunkt und Name des
// Standardkontos. Ein Klick klappt die Kontenliste auf, ein zweiter schließt sie.
//
// Die Liste ist ein eigenes Fenster unter dem Panel (views/accounts, Rust:
// account_list.rs): das Panel-Fenster ist genau so groß wie sein Inhalt, darunter wäre
// kein Platz. Das Panel nimmt nie den Tastaturfokus, ein Druck auf das Panel ist für
// Windows darum kein Klick „woandershin“: hier steht, was die Liste vom Panel aus schließt.

import { useEffect, useRef } from "react";
import type { AccountView } from "../../bindings/AccountView";
import { commands, isNative } from "../../ipc";
import { useAccountListOpen, useDock } from "../../ipc/hooks";
import { t, type Lang } from "../../logic/i18n";
import { accountColor } from "../../logic/palette";
import { ChevronDownIcon, ChevronUpIcon } from "../icons";
import { useScheme } from "../useScheme";
import { DevAccountList } from "./DevAccountList";

interface Props {
  /** Mindestens zwei Konten (mit einem zeigt die Leiste den Knopf nicht). */
  accounts: AccountView[];
  lang: Lang;
  /** Das Panel ist ausgeklappt; klappt es ein, geht die Liste zu. */
  active: boolean;
  /** Die Leiste blendet den Hover-Text der Nutzung aus, solange die Liste offen ist. */
  onOpenChange(open: boolean): void;
}

export function AccountSwitch({ accounts, lang, active, onOpenChange }: Props) {
  const scheme = useScheme();
  const open = useAccountListOpen();
  // Unten angedockt ist unter dem Panel kein Monitor mehr: die Liste steht über der Leiste.
  const opensUp = useDock()?.edge === "bottom";
  const buttonRef = useRef<HTMLButtonElement>(null);
  // Stand beim Druck auf den Knopf: der Druck nimmt der Liste den Fokus, sie geht also
  // schon vor dem Klick zu. Ohne den Merker klappte der Klick sie gleich wieder auf.
  const openAtPress = useRef(false);
  const standard = accounts.find((a) => a.isDefault) ?? accounts[0];

  useEffect(() => {
    onOpenChange(open);
    // onOpenChange ist je Leiste fest; eine neue Funktion je Render soll nichts melden.
  }, [open]);

  useEffect(() => {
    if (open && !active) commands.accountListClose();
  }, [open, active]);

  useEffect(() => {
    if (!open) return;
    const button = buttonRef.current;
    const panel = button?.closest<HTMLElement>(".panel");
    // In der Capture-Phase: Karten halten den Druck an, die Liste soll trotzdem zugehen.
    // Der Knopf selbst schließt über seinen Klick, die Liste (im Browser) über ihre Bühne.
    const onDown = (e: PointerEvent) => {
      if (!(e.target as Element).closest(".acc-btn, .acl-stage")) commands.accountListClose();
    };
    window.addEventListener("pointerdown", onDown, true);
    // Wächst oder schrumpft das Panel (Kachelreihe dazu oder weg), hinge die Liste falsch.
    const size = panel ? `${panel.offsetWidth}x${panel.offsetHeight}` : "";
    const ro = new ResizeObserver(() => {
      if (panel && `${panel.offsetWidth}x${panel.offsetHeight}` !== size) commands.accountListClose();
    });
    if (panel) ro.observe(panel);
    return () => {
      window.removeEventListener("pointerdown", onDown, true);
      ro.disconnect();
      // Der Knopf verschwindet (nur noch ein Konto): eine offene Liste hinge an nichts.
      if (!button?.isConnected) commands.accountListClose();
    };
  }, [open]);

  const toggle = () => {
    const wasOpen = openAtPress.current;
    openAtPress.current = false;
    if (wasOpen) {
      commands.accountListClose();
      return;
    }
    const button = buttonRef.current;
    const bar = button?.closest(".bar");
    const panel = button?.closest(".panel");
    if (button && bar && panel) void commands.accountListToggle(button, bar, panel);
  };

  return (
    <div className="acc-switch">
      <button
        ref={buttonRef}
        type="button"
        className="acc-btn"
        aria-label={`${t(lang, "accSwitch")}: ${standard.label}`}
        aria-haspopup="menu"
        aria-expanded={open}
        data-open={open || undefined}
        onPointerDown={() => {
          openAtPress.current = open;
        }}
        onClick={toggle}
      >
        <span className="pdot" style={{ background: accountColor(standard.index, scheme) }} />
        <span>{standard.label}</span>
        {opensUp ? <ChevronUpIcon /> : <ChevronDownIcon />}
      </button>
      {open && !isNative() && <DevAccountList button={buttonRef} />}
    </div>
  );
}
