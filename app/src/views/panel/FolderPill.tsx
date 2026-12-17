// Die Pille rechts neben dem Konto: in welchem Ordner der Agent läuft, wenn es nicht der
// seiner Reihe ist. Nur Anzeige, ein Klick trifft die Karte darunter.

import { FolderIcon } from "../icons";

export function FolderPill({ name }: { name: string }) {
  return (
    <span className="pill pill--folder" data-ring="line">
      <FolderIcon />
      <span className="pill-name">{name}</span>
    </span>
  );
}
