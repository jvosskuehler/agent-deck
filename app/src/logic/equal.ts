// Vergleich von Props für React.memo.
//
// Jeder Poll schickt die ganze Ansicht neu (frische Objekte, auch für Karten, die sich
// nicht geändert haben), und eine Verschiebung beim Ziehen ist ein neues {x, y}. Darum
// reicht der flache Vergleich von memo nicht: Daten in den Props werden nach Inhalt
// verglichen, auch verschachtelte (Konto, Ticket, PR und Cache einer Karte). Funktionen
// zählen nach Identität.

const isObject = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null;

/** Gleicher Inhalt: Objekte und Listen in der Tiefe, alles andere nach Object.is. */
export function sameContent(a: unknown, b: unknown): boolean {
  if (Object.is(a, b)) return true;
  if (!isObject(a) || !isObject(b) || Array.isArray(a) !== Array.isArray(b)) return false;
  const keys = Object.keys(a);
  return keys.length === Object.keys(b).length && keys.every((k) => Object.prototype.hasOwnProperty.call(b, k) && sameContent(a[k], b[k]));
}

/** Props gleich, wenn jeder Wert gleich ist oder denselben Inhalt hat. */
export function propsEqual<P extends object>(prev: P, next: P): boolean {
  return sameContent(prev, next);
}
