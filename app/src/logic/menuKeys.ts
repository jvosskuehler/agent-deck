// Pfeiltasten in einer aufgeklappten Liste: welche Zeile als nächste den Fokus bekommt.

/**
 * Nächste Zeile für <key> bei <count> wählbaren Zeilen; <current> = -1, wenn der Fokus
 * auf keiner steht. null = die Taste gehört nicht der Liste (Tab, Buchstaben).
 */
export function nextRow(key: string, current: number, count: number): number | null {
  if (count <= 0) return null;
  switch (key) {
    case "ArrowDown":
      return current < 0 ? 0 : (current + 1) % count;
    case "ArrowUp":
      return current < 0 ? count - 1 : (current - 1 + count) % count;
    case "Home":
      return 0;
    case "End":
      return count - 1;
    default:
      return null;
  }
}
