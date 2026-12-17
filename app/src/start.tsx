// Die Seite aller Fenster: Ansicht nach dem Hash wählen, Schriften laden, starten.

// IBM Plex wie im Terminal-Profil „Agent Deck“: Mono für alles, Sans für Prosa
// (Sessiontitel, Zusammenfassung). Mitgeliefert, nicht vom System erwartet.
import "@fontsource/ibm-plex-mono/400.css";
import "@fontsource/ibm-plex-mono/500.css";
import "@fontsource/ibm-plex-mono/600.css";
import "@fontsource/ibm-plex-mono/700.css";
import "@fontsource/ibm-plex-sans/400.css";
import "@fontsource/ibm-plex-sans/600.css";
import { StrictMode, useEffect, useState } from "react";
import { createRoot } from "react-dom/client";
import { viewFor } from "./extensions";
import { commands, getBackend, isNative } from "./ipc";
import { AccountListView } from "./views/accounts/AccountListView";
import { CostsView } from "./views/costs/CostsView";
import { DictationView } from "./views/dictation/DictationView";
import { HandleView } from "./views/handle/HandleView";
import { KeysView } from "./views/keys/KeysView";
import { PanelView } from "./views/panel/PanelView";
import { SettingsView } from "./views/settings/SettingsView";
import { StandbyView } from "./views/standby/StandbyView";
import { TicketView } from "./views/ticket/TicketView";
import { TooltipView } from "./views/tooltip/TooltipView";
import "./styles/base.css";

/** Der Name der Ansicht aus dem Hash (`#/settings` → `settings`); leer = Panel. */
function routeOf(hash: string): string {
  return hash.replace(/^#\/?/, "").split(/[/?]/)[0];
}

function App() {
  const [route, setRoute] = useState<string>(() => routeOf(window.location.hash));
  useEffect(() => {
    const onHash = () => setRoute(routeOf(window.location.hash));
    window.addEventListener("hashchange", onHash);
    return () => window.removeEventListener("hashchange", onHash);
  }, []);

  switch (route) {
    case "handle":
      return <HandleView />;
    case "tooltip":
      return <TooltipView />;
    case "accounts":
      return <AccountListView />;
    case "settings":
      return <SettingsView />;
    case "ticket":
      return <TicketView />;
    case "keys":
      return <KeysView />;
    case "costs":
      return <CostsView />;
    case "dictation":
      return <DictationView />;
    case "standby":
      return <StandbyView />;
    default: {
      // Fenster einer Erweiterung, sonst das Panel.
      const Extra = viewFor(route);
      return Extra ? <Extra /> : <PanelView />;
    }
  }
}

/** Die Seite starten: nach dem Registrieren der Erweiterungen (`extensions.ts`) aufrufen. */
export function startDeck(): void {
  // In Tauri gibt es kein Browser-Kontextmenü („Untersuchen“, „Neu laden“): Rechtsklick
  // auf eine Karte öffnet das native Menü von Rust, überall sonst passiert nichts.
  if (isNative()) {
    window.addEventListener("contextmenu", (e) => e.preventDefault());
    // Lebenszeichen für `ui_watch`: antwortet die Seite des sichtbaren Fensters nicht mehr,
    // startet Rust das Deck neu. Außerhalb von React, damit es auch ohne Render antwortet.
    getBackend().listen("deck://ping", () => commands.uiPong());
  }

  createRoot(document.getElementById("root") as HTMLElement).render(
    <StrictMode>
      <App />
    </StrictMode>,
  );
}
