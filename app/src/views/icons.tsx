// Die wenigen Symbole der Oberfläche als Inline-SVG (Zahnrad: Pfad aus Lucide,
// ISC-Lizenz; Plus, Winkel, Schloss und Reset-Pfeil selbst gezeichnet). Eine Icon-Bibliothek wäre
// dafür Ballast.

import type { Env } from "../bindings/Env";

interface IconProps {
  size?: number;
  strokeWidth?: number;
}

/** Lucide `settings`: das normale Zahnrad. */
export function GearIcon({ size = 16, strokeWidth = 1.8 }: IconProps) {
  return (
    <svg
      aria-hidden="true"
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={strokeWidth}
      strokeLinecap="round"
      strokeLinejoin="round"
    >
      <path d="M12.22 2h-.44a2 2 0 0 0-2 2v.18a2 2 0 0 1-1 1.73l-.43.25a2 2 0 0 1-2 0l-.15-.08a2 2 0 0 0-2.73.73l-.22.38a2 2 0 0 0 .73 2.73l.15.1a2 2 0 0 1 1 1.72v.51a2 2 0 0 1-1 1.74l-.15.09a2 2 0 0 0-.73 2.73l.22.38a2 2 0 0 0 2.73.73l.15-.08a2 2 0 0 1 2 0l.43.25a2 2 0 0 1 1 1.73V20a2 2 0 0 0 2 2h.44a2 2 0 0 0 2-2v-.18a2 2 0 0 1 1-1.73l.43-.25a2 2 0 0 1 2 0l.15.08a2 2 0 0 0 2.73-.73l.22-.39a2 2 0 0 0-.73-2.73l-.15-.08a2 2 0 0 1-1-1.74v-.5a2 2 0 0 1 1-1.74l.15-.09a2 2 0 0 0 .73-2.73l-.22-.38a2 2 0 0 0-2.73-.73l-.15.08a2 2 0 0 1-2 0l-.43-.25a2 2 0 0 1-1-1.73V4a2 2 0 0 0-2-2z" />
      <circle cx="12" cy="12" r="3" />
    </svg>
  );
}


/** Marke eines Agenten, der nicht in der eingestellten Umgebung läuft: vier Scheiben für
 *  Windows, eine Eingabezeile für WSL, eine Wolke für den Server. */
export function EnvIcon({ env, size = 9 }: { env: Env; size?: number }) {
  return (
    <svg aria-hidden="true" width={size} height={size} viewBox="0 0 10 10">
      {env === "windows" ? (
        <path d="M0.5 0.5h4v4h-4zM5.5 0.5h4v4h-4zM0.5 5.5h4v4h-4zM5.5 5.5h4v4h-4z" fill="currentColor" />
      ) : env === "remote" ? (
        <path d="M2.9 8.2a2.1 2.1 0 0 1-.2-4.2 2.6 2.6 0 0 1 5-.3 2.25 2.25 0 0 1-.3 4.5z" fill="currentColor" />
      ) : (
        <path d="M1 2l3 3-3 3M5 8.5h4" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" />
      )}
    </svg>
  );
}

/** Plus vor „Konto hinzufügen“. */
export function PlusIcon({ size = 12 }: { size?: number }) {
  return (
    <svg aria-hidden="true" width={size} height={size} viewBox="0 0 16 16">
      <path d="M8 2.5v11M2.5 8h11" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" />
    </svg>
  );
}

/** Winkel nach oben am Kontoknopf, wenn das Deck unten andockt: die Liste klappt über der Leiste auf. */
export function ChevronUpIcon({ size = 9 }: { size?: number }) {
  return (
    <svg aria-hidden="true" width={size} height={size} viewBox="0 0 10 10">
      <path d="M2 6.5l3-3 3 3" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  );
}

/** Winkel nach unten am Kontoknopf: die Liste klappt unter dem Panel auf. */
export function ChevronDownIcon({ size = 9 }: { size?: number }) {
  return (
    <svg aria-hidden="true" width={size} height={size} viewBox="0 0 10 10">
      <path d="M2 3.5l3 3 3-3" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  );
}

/** Kreispfeil vor der Restzeit bis zum Reset eines Limits (Kontenliste). */
export function ResetIcon() {
  return (
    <svg aria-hidden="true" width="9" height="9" viewBox="0 0 12 12" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">
      <path d="M10 6a4 4 0 1 1-1.2-2.85" />
      <path d="M10 1.6v2.4H7.6" />
    </svg>
  );
}

/** Schloss in der Pille eines Agenten, der auf ein Konto festgelegt ist. */
export function LockIcon() {
  return (
    <svg aria-hidden="true" width="8" height="10" viewBox="0 0 8 10">
      <rect x="0.5" y="4" width="7" height="5.5" rx="1.2" fill="currentColor" />
      <path d="M2 4V2.8a2 2 0 0 1 4 0V4" fill="none" stroke="currentColor" strokeWidth="1.3" />
    </svg>
  );
}

/** Ordner in der Ordnerpille. */
export function FolderIcon({ size = 9 }: { size?: number }) {
  return (
    <svg aria-hidden="true" width={size} height={size} viewBox="0 0 16 16">
      <path
        d="M1.5 12.5v-9h4.6l1.6 2h6.8v7z"
        fill="none"
        stroke="currentColor"
        strokeWidth="1.8"
        strokeLinejoin="round"
      />
    </svg>
  );
}
