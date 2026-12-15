// Die Kontenliste der Leiste steht in einem eigenen Fenster (views/accounts). Das Fenster
// ist eine feste Bühne: die Liste in ihrer größten Höhe (alle Konten im Limit
// aufgeklappt), rundum Luft für den Schatten. Wo das Fenster liegt, rechnet Rust
// (`deck_core::account_list`); hier steht, was die Oberfläche dafür misst und wie sie die
// Bühne füllt. Die Maße sind dieselben wie dort.

export interface Size {
  width: number;
  height: number;
}

/** Luft für den Schatten der Liste: er fällt nach unten (0 12px 30px -14px). */
export const STAGE_PAD = { x: 18, top: 8, bottom: 30 };
/** Abstand zwischen Panel und Liste. */
export const LIST_GAP = 6;

/**
 * Was `account_list_size` meldet. Einzelheiten neben der Liste gibt es nicht mehr, die
 * beiden Werte dafür bleiben 0 („keine“, docs/IPC.md).
 */
export interface ListSizes {
  listWidth: number;
  listHeight: number;
  tipWidth: number;
  tipHeight: number;
}

/**
 * Die Bühne ist so hoch wie die Liste, wenn jedes Konto im Limit aufgeklappt ist
 * (<expanded>): so zieht das Fenster beim Aufklappen nicht um. Ein Fehlersatz kann die
 * Liste darüber hinaus wachsen lassen, dann zählt sie selbst.
 */
export function listSizes(list: Size, expanded: Size): ListSizes {
  return {
    listWidth: Math.ceil(Math.max(list.width, expanded.width)),
    listHeight: Math.ceil(Math.max(list.height, expanded.height)),
    tipWidth: 0,
    tipHeight: 0,
  };
}

/**
 * Nur im Browser (Mock): linke obere Ecke der Bühne, wenn die Liste unter dem Panel an der
 * linken Kante des Knopfs hängt. Im echten Deck legt Rust das Fenster.
 */
export function previewOrigin(button: { left: number }, panel: { bottom: number }, origin: { left: number; top: number }): { left: number; top: number } {
  return {
    left: Math.round(button.left - origin.left - STAGE_PAD.x),
    top: Math.round(panel.bottom - origin.top + LIST_GAP - STAGE_PAD.top),
  };
}
