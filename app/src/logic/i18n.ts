// Texte der Oberfläche, Deutsch und Englisch.
//
// Statustexte, Limit-Namen und Reset-Zeiten kommen fertig aus Rust (DeckView); hier
// stehen nur die Texte, die die Oberfläche selbst setzt. Keine Gedankenstriche.

export type Lang = "de" | "en";

/** DeckView.lang und TicketView.lang („de“/„en“) → Sprache; alles Unbekannte wird Deutsch. */
export function langFromView(lang: string | undefined): Lang {
  return lang === "en" ? "en" : "de";
}

/** SettingsView.language („german“/„english“) → Sprache. */
export function langFromSetting(language: string | undefined): Lang {
  return language === "english" ? "en" : "de";
}

const TEXTS = {
  settings: ["Einstellungen", "Settings"],
  newAgentIn: ["Neuer Agent in {name}", "New agent in {name}"],
  closeAgent: ["Agent schließen", "Close agent"],
  notConnected: ["nicht verbunden", "not connected"],
  slideGrip: ["Ziehen verschiebt das Deck entlang der Kante", "Drag to move the deck along the edge"],
  zoomGrip: ["Ziehen zum Vergrößern oder Verkleinern", "Drag to zoom"],
  waitingForAgents: ["Noch keine Agenten.", "No agents yet."],
  usageHead: ["Claude Nutzung", "Claude usage"],
  usageAccount: ["Konto: {account}", "Account: {account}"],
  usageReset: ["Reset {when}", "resets {when}"],
  usageOpen: ["Klick öffnet claude.ai/settings/usage", "Click opens claude.ai/settings/usage"],
  usageStale: ["alter Wert", "old value"],
  // Einstellungen
  savedNote: ["Gespeichert", "Saved"],
  newAgents: ["Neue Agenten", "New agents"],
  model: ["Modell", "Model"],
  mode: ["Modus", "Mode"],
  effort: ["Effort", "Effort"],
  deck: ["Deck", "Deck"],
  language: ["Sprache", "Language"],
  dockEdge: ["Andocken", "Dock"],
  autoCompact: ["Auto-Compact", "Auto-compact"],
  updates: ["Updates", "Updates"],
  version: ["Version {version}", "Version {version}"],
  restartPanel: ["Neu starten", "Restart"],
  quitDeck: ["Beenden", "Quit"],
  appearance: ["Hell/Dunkel", "Light/Dark"],
  setup: ["Einrichtung", "Setup"],
  setupTitle: ["Einmal einrichten", "Set up once"],
  reposRoot: ["Repos-Ordner", "Repos folder"],
  agentEnv: ["Agenten in", "Agents in"],
  wslDistro: ["WSL-Distro", "WSL distro"],
  wslNone: ["WSL ist nicht installiert", "WSL is not installed"],
  reposRootEmpty: ["nicht gewählt", "not chosen"],
  reposRootChange: ["Ändern…", "Change…"],
  reposUnset: ["Repos-Ordner fehlt. Wähle den Ordner, in dem deine Repos liegen.", "Repos folder missing. Choose the folder that holds your repos."],
  reposMissing: ["Repos-Ordner nicht gefunden. Wähle ihn neu.", "Repos folder not found. Choose it again."],
  reposNoRepos: ["Im Repos-Ordner liegt kein git-Repo. Wähle den Ordner darüber.", "No git repo in the repos folder. Choose the folder above them."],
  modelDefault: ["Standard", "Default"],
  shortcuts: ["Tastenkürzel", "Shortcuts"],
  shortcutsHint: ["Alt+V im Agenten, die übrigen überall", "Alt+V in the agent, the rest everywhere"],
  // Konten: Leiste, Pille an der Kachel, Hinweis
  accSwitch: ["Konto wechseln", "Switch account"],
  accIsDefault: ["Standardkonto", "default account"],
  accChoose: ["als Standard wählen", "make default"],
  accAdd: ["Konto hinzufügen", "Add account"],
  accSignedOut: ["nicht angemeldet", "not signed in"],
  accAgentsOne: ["{n} Agent", "{n} agent"],
  accAgents: ["{n} Agenten", "{n} agents"],
  accDefaultTag: ["Standard", "Default"],
  accFull: ["{limit} voll", "{limit} full"],
  accFreeIn: ["frei in {when}", "free in {when}"],
  accExpand: ["aufklappen", "expand"],
  accCollapse: ["zuklappen", "collapse"],
  pillHead: ["Konto für {slot}", "Account for {slot}"],
  pillFollow: ["Folgt Standard", "Follows default"],
  pillNow: ["zurzeit {label}", "now {label}"],
  pillFixed: ["Fest {label}", "Always {label}"],
  pillMoveNow: ["Jetzt wechseln", "Switch now"],
  pillMoveTo: ["zu {label}", "to {label}"],
  pillMoveNowHint: ["Die laufende Antwort geht dabei verloren.", "The running reply is lost."],
  pillAriaFixed: ["Konto von {slot}: fest {label}", "Account of {slot}: always {label}"],
  pillAriaFollow: ["Konto von {slot}: folgt Standard, zurzeit {label}", "Account of {slot}: follows default, now {label}"],
  noticeSwitch: ["Auf {label} wechseln", "Switch to {label}"],
  // Konten: Einstellungen
  accounts: ["Konten", "Accounts"],
  accSession: ["Session", "Session"],
  accWeek: ["Woche", "Week"],
  accNameFor: ["Name für {account}", "Name for {account}"],
  accSignedIn: ["angemeldet", "signed in"],
  accPending: ["Anmeldung läuft im Browser …", "Signing in in the browser …"],
  accNew: ["neues Konto", "new account"],
  accNoMail: ["Mail unbekannt", "mail unknown"],
  accDefaultMark: ["✓ Standard", "✓ Default"],
  accMakeDefault: ["Als Standard", "Make default"],
  accSignIn: ["Anmelden", "Sign in"],
  accRemove: ["Entfernen", "Remove"],
  accRemoveFor: ["{account} entfernen", "Remove {account}"],
  accAddShort: ["+ Konto", "+ Account"],
  accAddHint: ["Öffnet einmal die Anmeldung im Browser.", "Opens the sign in once in your browser."],
  // Standby-Ablage: Schildchen neben dem freien Platz beim Ziehen
  standbyLong: ["Langläufer", "Long runner"],
  standbyLongSub: ["arbeitet weiter", "keeps working"],
  standbyHold: ["Brachliegend", "On hold"],
  standbyHoldSub: ["wartet auf dich", "waiting for you"],
  // ORPHEUS: Zeilen in „Einrichtung“ und die Anzeige beim Diktieren
  orpheusWait: ["Bitte im Browser anmelden …", "Please sign in in the browser …"],
  orpheusOn: ["verbunden", "connected"],
  orpheusOff: ["nicht verbunden", "not connected"],
  orpheusConnect: ["Verbinden", "Connect"],
  orpheusDisconnect: ["Trennen", "Disconnect"],
  orpheusKey: ["Diktiertaste", "Dictation key"],
  orpheusKeyPress: ["Taste drücken …", "Press a key …"],
  orpheusKeyChange: ["Ändern", "Change"],
  orpheusKeyCancel: ["Abbrechen", "Cancel"],
  // Server (Remote-Modus)
  remoteMode: ["Remote-Modus", "Remote mode"],
  remoteOn: ["An", "On"],
  remoteOff: ["Aus", "Off"],
  remoteServer: ["Server", "Server"],
  remoteDone: ["Fertig", "Done"],
  remoteHostHint: ["name@server", "name@server"],
  remoteKnown: ["Bekannte Server", "Known servers"],
  remoteCheck: ["Prüfen", "Check"],
  remoteChecking: ["Prüft …", "Checking …"],
  remoteAccess: ["Zugang einrichten", "Set up access"],
  remoteInstall: ["Installieren", "Install"],
  remoteRepos: ["Repos dort", "Repos there"],
  remoteSync: ["Abgleich", "Sync"],
  remoteSyncNow: ["Jetzt abgleichen", "Sync now"],
  remoteSyncRunning: ["Gleicht ab …", "Syncing …"],
  remoteSyncLast: ["zuletzt um {time}", "last at {time}"],
  remoteSyncNever: ["noch nicht abgeglichen", "not synced yet"],
  remoteSyncFailed: ["Der Abgleich mit dem Server klemmt ({what}).", "Syncing with the server is stuck ({what})."],
  remoteSyncMany: ["Es würden {n} Erinnerungen verschwinden. Unter „Einrichtung“ macht „Jetzt abgleichen“ es trotzdem.", "{n} memories would disappear. Under “Setup”, “Sync now” does it anyway."],
  remoteSyncHook: ["Läuft nur auf dem Laptop: {what}", "Only runs on the laptop: {what}"],
  remoteSyncPlugin: ["Plugin fehlt auf dem Server: {what}", "Plugin missing on the server: {what}"],
  remoteSyncRepo: ["Repo nicht abgeglichen: {what}", "Repo not synced: {what}"],
  remoteSyncPort: ["localhost:{what} ist hier schon belegt", "localhost:{what} is already in use here"],
  remoteSyncOpen: ["Vom Server geöffnet: {what}", "Opened from the server: {what}"],
  remoteSyncBranches: ["Branches vom Server: {n}", "Branches from the server: {n}"],
  remoteUnreachable: ["Der Server ist gerade nicht erreichbar.", "The server cannot be reached right now."],
  remoteDenied: ["Der Server lässt dich nicht hinein. Unter „Einrichtung“ neu prüfen.", "The server does not let you in. Check it again under “Setup”."],
  remoteBroken: ["Der Server antwortet nicht richtig. Unter „Einrichtung“ neu prüfen.", "The server does not answer properly. Check it again under “Setup”."],
  remoteLoginExpired: ["Claude ist auf dem Server nicht angemeldet.", "Claude is not signed in on the server."],
  remoteLoginNames: ["Auf dem Server fehlt die Anmeldung für {names}.", "On the server, the sign-in is missing for {names}."],
  remoteAccounts: ["Konten dort", "Accounts there"],
  remoteSigningIn: ["Meldet an …", "Signing in …"],
  remoteAccMissing: ["Anmeldung fehlt", "sign-in missing"],
  remoteAccExpired: ["Anmeldung abgelaufen", "sign-in expired"],
  remoteAccOther: ["ein anderes Konto ist angemeldet", "another account is signed in"],
  remoteAccNotHere: ["erst auf diesem Rechner anmelden", "sign in on this computer first"],
  remoteAccUnknown: ["wird geprüft …", "checking …"],
  remoteAccUntil: ["angemeldet bis {date}", "signed in until {date}"],
  remoteLoginSoon: ["Die Claude-Anmeldung auf dem Server endet am {date}.", "The Claude sign-in on the server ends on {date}."],
  dictPolishing: ["Glättet …", "Tidying up …"],
  dictConnecting: ["Bitte im Browser bei ORPHEUS anmelden", "Please sign in to ORPHEUS in the browser"],
  dictPolishMark: ["mit Glätten", "with tidy-up"],
  // Ticket-Dialog
  ticketNumber: ["Ticketnummer", "Ticket number"],
  assign: ["Zuweisen", "Assign"],
  cancel: ["Abbrechen", "Cancel"],
  // Kostenfenster (Tokenkosten je Ticket)
  costsTitle: ["Tokenkosten", "Token cost"],
  costsClose: ["Schließen", "Close"],
  costsReading: ["Die Transcripts werden gelesen…", "Reading transcripts…"],
  costsRange: ["Zeitraum", "Range"],
  costsAsOf: ["Stand {time}", "as of {time}"],
  costsClickHint: ["Klick auf ein Ticket zeigt nur dieses.", "Click a ticket to show only it."],
  costsSince: ["Die Transcripts reichen bis {date} zurück.", "Transcripts go back to {date}."],
  costsRowTip: [
    "{name}: {pct} %. Cache lesen {read}, Cache schreiben {write}, Output {output}, Input {input}",
    "{name}: {pct} %. Cache read {read}, cache write {write}, output {output}, input {input}",
  ],
  costsOther: ["weitere Tickets", "other tickets"],
  costsNone: ["ohne Ticket", "no ticket"],
  costsMore: ["+{n} weitere", "+{n} more"],
  costsHeadAll: ["Kosten in Input-Tokens {range}, etwa {usd} $ zu API-Preisen", "cost in input tokens {range}, about ${usd} at API prices"],
  costsHeadOne: ["{name}, {pct} % von allem {range}", "{name}, {pct} % of all {range}"],
  costsDelta: ["{sign}{pct} % ggü. {prev}", "{sign}{pct} % vs. {prev}"],
  costsMixRead: ["Cache lesen", "cache read"],
  costsMixWrite: ["Cache schreiben", "cache write"],
  costsRangeH1: ["1 Std.", "1 h"],
  costsRangeD1: ["24 Std.", "24 h"],
  costsRangeW1: ["7 Tage", "7 days"],
  costsRangeM1: ["30 Tage", "30 days"],
  costsInH1: ["in der letzten Stunde", "in the last hour"],
  costsInD1: ["in den letzten 24 Std.", "in the last 24 h"],
  costsInW1: ["in den letzten 7 Tagen", "in the last 7 days"],
  costsInM1: ["in den letzten 30 Tagen", "in the last 30 days"],
  costsPrevH1: ["der Stunde davor", "the hour before"],
  costsPrevD1: ["den 24 Std. davor", "the 24 h before"],
  costsPrevW1: ["den 7 Tagen davor", "the 7 days before"],
  costsPrevM1: ["den 30 Tagen davor", "the 30 days before"],
} as const satisfies Record<string, readonly [string, string]>;

export type TextKey = keyof typeof TEXTS;

/**
 * Eine Übersetzungsfunktion für eine eigene Tabelle (Erweiterungen bringen ihre Texte
 * mit, `extensions.ts`). Gleiche Regeln: Platzhalter `{name}`, keine Gedankenstriche.
 */
export function translator<K extends string>(texts: Record<K, readonly [string, string]>) {
  return (lang: Lang, key: K, vars: Record<string, string> = {}): string => {
    const raw: string = texts[key][lang === "en" ? 1 : 0];
    return raw.replace(/\{(\w+)\}/g, (_, k: string) => vars[k] ?? "");
  };
}

/** Text in der gewählten Sprache; `{name}`-Platzhalter werden ersetzt. */
export const t: (lang: Lang, key: TextKey, vars?: Record<string, string>) => string = translator(TEXTS);
