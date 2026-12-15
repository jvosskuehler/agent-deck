// Wohin eine kleine Liste gehört, die an einem Knopf hängt (Pille an der Kachel).
//
// Das Fenster des Panels ist genau so groß wie sein Inhalt und schneidet alles ab, was
// darüber hinausragt. Eine Liste muss darum ganz in der Fläche des Panels liegen: unter
// dem Knopf, wenn dort Platz ist, sonst darüber, und wenn beides nicht reicht, so weit
// hochgeschoben und so niedrig, dass sie hineinpasst (dann rollt ihr Inhalt).

export interface Box {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

export interface Placement {
  left: number;
  top: number;
  /** Höchsthöhe der Liste; kleiner als ihre natürliche Höhe heißt: innen rollen. */
  maxHeight: number;
  /** Die Liste steht über dem Knopf. */
  above: boolean;
}

interface Options {
  /** Abstand zwischen Knopf und Liste. */
  gap?: number;
  /** Abstand der Liste zum Rand der Fläche. */
  margin?: number;
  /** Wie weit die Liste links über den Knopf hinaussteht (negativ) oder einrückt. */
  shift?: number;
}

function clamp(value: number, min: number, max: number): number {
  return Math.max(min, Math.min(value, max));
}

/**
 * Lage einer Liste der Größe <size> am Knopf <anchor>, ganz innerhalb von <bounds>. Alle
 * Angaben im selben Koordinatensystem.
 */
export function placePopover(anchor: Box, size: { width: number; height: number }, bounds: Box, options: Options = {}): Placement {
  const { gap = 4, margin = 6, shift = -4 } = options;
  const minLeft = bounds.left + margin;
  const minTop = bounds.top + margin;
  const maxBottom = bounds.bottom - margin;
  // Zu breit für die Fläche: links anlegen, statt links hinauszurutschen.
  const left = clamp(anchor.left + shift, minLeft, Math.max(minLeft, bounds.right - margin - size.width));

  const below = anchor.bottom + gap;
  if (below + size.height <= maxBottom) return { left, top: below, maxHeight: size.height, above: false };

  const above = anchor.top - gap - size.height;
  if (above >= minTop) return { left, top: above, maxHeight: size.height, above: true };

  const maxHeight = Math.max(0, Math.min(size.height, maxBottom - minTop));
  return { left, top: clamp(below, minTop, Math.max(minTop, maxBottom - maxHeight)), maxHeight, above: false };
}

/** Linke Kante eines Hover-Texts der Breite <width>, der an <anchorLeft> beginnen soll und ganz in <outer> bleibt. */
export function clampLeft(anchorLeft: number, width: number, outer: number, margin = 8): number {
  return clamp(anchorLeft, margin, Math.max(margin, outer - margin - width));
}
