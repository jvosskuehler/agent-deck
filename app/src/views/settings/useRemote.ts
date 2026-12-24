// Stand des Servers für das Einstellungsfenster. Die Verbindung wechselt von selbst,
// darum wird nachgefragt, solange das Fenster offen ist.

import { useCallback, useEffect, useRef, useState } from "react";
import type { RemoteView } from "../../bindings/RemoteView";
import { commands } from "../../ipc";

const REFRESH_MS = 3000;

export interface RemoteState {
  view: RemoteView | null;
  /** Läuft gerade etwas? Dann ruhen Knöpfe und Nachfragen. */
  busy: boolean;
  run(work: Promise<RemoteView>): Promise<boolean>;
}

export function useRemote(onError: (message: string) => void): RemoteState {
  const [view, setView] = useState<RemoteView | null>(null);
  const [busy, setBusy] = useState(false);
  const busyRef = useRef(false);

  useEffect(() => {
    let alive = true;
    const load = () => {
      if (busyRef.current) return;
      commands
        .getRemote()
        .then((v) => alive && !busyRef.current && setView(v))
        .catch((err: unknown) => console.warn("[deck] get_remote fehlgeschlagen:", err));
    };
    load();
    const timer = window.setInterval(load, REFRESH_MS);
    return () => {
      alive = false;
      window.clearInterval(timer);
    };
  }, []);

  const run = useCallback(
    async (work: Promise<RemoteView>) => {
      busyRef.current = true;
      setBusy(true);
      try {
        setView(await work);
        return true;
      } catch (err) {
        onError(String(err));
        return false;
      } finally {
        busyRef.current = false;
        setBusy(false);
      }
    },
    [onError],
  );

  return { view, busy, run };
}
