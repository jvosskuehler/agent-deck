// Mehrere Konten im Mock: dieselben Regeln wie in Rust (`deck_core::account_rules`,
// `account_limit`), nur ohne echte Fenster. Ein Agent läuft unter einem Konto, sein Ziel
// ist das Konto, auf das er festgelegt ist, sonst der Standard; weichen beide ab, zieht er
// um, sobald seine Antwort zu Ende ist (hier nach anderthalb Sekunden).
//
// Drei Konten zum Anschauen: „Arbeit“ (Hauptkonto, Standard), „Privat“ und „Labor“, dessen
// Limit erreicht ist. B3 ist auf „Privat“ festgelegt, B7 auf „Labor“, B2 soll auf „Privat“
// und wartet auf das Ende seiner Antwort. `?accounts=1`: nur ein Konto, das Panel bleibt
// wie ohne Konten. `?full=1`: das Limit des Standardkontos ist erreicht (Hinweis über der
// Leiste).

import type { AccountNotice } from "../../bindings/AccountNotice";
import type { AccountView } from "../../bindings/AccountView";
import type { BlockView } from "../../bindings/BlockView";
import type { Status } from "../../bindings/Status";
import type { TileView } from "../../bindings/TileView";
import type { UsageView } from "../../bindings/UsageView";
import type { Lang } from "../../logic/i18n";
import { statusText, usage } from "./mockData";

const MAIN = "main";
const LABEL_MAX = 8;
/** So lange dauert im Mock ein Umzug (im echten Deck: Fenster zu, Fenster auf). */
const MOVE_MS = 1500;
/** So lange dauert im Mock die Anmeldung eines neuen Kontos. */
const SIGN_IN_MS = 4000;

interface MockAccount {
  id: string;
  label: string;
  signedIn: boolean;
  mail: string | null;
  session: number;
  week: number;
}

export interface MockAccountsOptions {
  /** Nur das Hauptkonto (`?accounts=1`). */
  single: boolean;
  /** Limit des Standardkontos erreicht (`?full=1`). */
  full: boolean;
  lang: () => Lang;
  blocks: BlockView[];
  /** Neue Ansicht senden. */
  pushView: () => void;
  /** Neue Einstellungen senden. */
  pushSettings: () => void;
}

export interface MockAccounts {
  /** Konten für die Leiste: leer, solange es nur eines gibt. */
  views(): AccountView[];
  /** Konten für das Einstellungsfenster: immer, auch mit nur einem. */
  settingsViews(): AccountView[];
  notice(): AccountNotice | null;
  /** Nutzung des Standardkontos. */
  usage(): UsageView;
  /** Pillen und Statustexte aller Kacheln neu setzen; fällige Umzüge anstoßen. */
  sync(): void;
  forget(slot: string): void;
  setDefault(id: string): void;
  setAgent(slot: string, id: string | null): void;
  /** „Jetzt wechseln“: der wartende Umzug beginnt sofort. */
  moveNow(slot: string): void;
  add(): string;
  signIn(id: string): void;
  rename(id: string, label: string): void;
  remove(id: string): void;
}

const TURN_OVER: Status[] = ["idle", "done", "none"];

export function createMockAccounts(o: MockAccountsOptions): MockAccounts {
  const accounts: MockAccount[] = [
    { id: MAIN, label: "Arbeit", signedIn: true, mail: "a@example.org", session: o.full ? 100 : 34, week: 61 },
  ];
  if (!o.single) {
    accounts.push(
      { id: "a2", label: "Privat", signedIn: true, mail: "b@example.org", session: 12, week: 30 },
      { id: "a3", label: "Labor", signedIn: true, mail: "c@example.org", session: 100, week: 88 },
    );
  }
  let defaultId = MAIN;
  /** Slot → Konto, unter dem der Agent läuft (kein Eintrag: Hauptkonto). */
  const running = new Map<string, string>(o.single ? [] : [["B3", "a2"], ["B7", "a3"]]);
  /** Slot → Konto, auf das er festgelegt ist. */
  const pins = new Map<string, string>(o.single ? [] : [["B3", "a2"], ["B7", "a3"], ["B2", "a2"]]);
  const moving = new Map<string, number>();
  /** Slots, die von Hand sofort umziehen, obwohl ihre Antwort noch läuft. */
  const forced = new Set<string>();

  const en = () => o.lang() === "en";
  const find = (id: string) => accounts.find((a) => a.id === id);
  const known = (id: string): MockAccount => {
    const a = find(id);
    if (!a) throw new Error(en() ? "This account does not exist." : "Dieses Konto gibt es nicht.");
    return a;
  };
  /** Ein Konto, das es nicht mehr gibt, zählt als Hauptkonto. */
  const resolve = (id: string | undefined): MockAccount => find(id ?? MAIN) ?? accounts[0];
  const isFull = (a: MockAccount) => a.session >= 100 || a.week >= 100;
  const tiles = (): TileView[] => o.blocks.flatMap((b) => b.tiles);
  const runningOf = (slot: string) => resolve(running.get(slot));
  const targetOf = (slot: string) => resolve(pins.get(slot) ?? defaultId);
  const suggestion = (): MockAccount | null => {
    const free = accounts.filter((a) => a.id !== defaultId && a.signedIn && !isFull(a));
    free.sort((a, b) => Math.max(a.session, a.week) - Math.max(b.session, b.week));
    return free[0] ?? null;
  };

  const finishMove = (slot: string) => {
    moving.delete(slot);
    forced.delete(slot);
    const target = targetOf(slot);
    if (target.id === MAIN) running.delete(slot);
    else running.set(slot, target.id);
    sync();
    o.pushView();
    o.pushSettings();
  };

  function sync(): void {
    const several = accounts.length > 1;
    for (const t of tiles()) {
      const plain = statusText(t.status, o.lang());
      if (!several) {
        t.account = null;
        t.statusLabel = plain;
        continue;
      }
      const run = runningOf(t.slot);
      const target = targetOf(t.slot);
      const goes = target.id !== run.id;
      const afterAnswer = goes && !TURN_OVER.includes(t.status) && !forced.has(t.slot);
      t.account = {
        id: run.id,
        label: run.label,
        index: accounts.indexOf(run),
        pinned: pins.has(t.slot),
        movingTo: goes ? target.label : null,
        afterAnswer,
        full: isFull(run),
      };
      if (!goes) {
        window.clearTimeout(moving.get(t.slot));
        moving.delete(t.slot);
        t.statusLabel = plain;
      } else if (afterAnswer) {
        t.statusLabel = `${en() ? "after reply" : "nach Antwort"} → ${target.label}`;
      } else {
        t.statusLabel = `${en() ? "switching to" : "wechselt zu"} ${target.label}`;
        if (!moving.has(t.slot)) moving.set(t.slot, window.setTimeout(() => finishMove(t.slot), MOVE_MS));
      }
    }
  }

  const changed = () => {
    sync();
    o.pushView();
    o.pushSettings();
  };

  const view = (a: MockAccount): AccountView => ({
    id: a.id,
    label: a.label,
    index: accounts.indexOf(a),
    isDefault: a.id === defaultId,
    signedIn: a.signedIn,
    mail: a.mail,
    agents: tiles().filter((t) => runningOf(t.slot).id === a.id).length,
    usage: a.signedIn ? usage(o.lang(), { session: a.session, week: a.week, account: a.mail }) : null,
  });

  const autoSwitch = () => {
    const to = suggestion();
    if (isFull(resolve(defaultId)) && to) defaultId = to.id;
  };
  // Wie das Deck: ein volles Standardkonto gibt den Standard von selbst ab.
  autoSwitch();

  const mustBeSignedIn = (a: MockAccount) => {
    if (a.id !== MAIN && !a.signedIn) throw new Error(en() ? `${a.label} is not signed in.` : `${a.label} ist nicht angemeldet.`);
  };

  sync();

  return {
    views: () => (accounts.length > 1 ? accounts.map(view) : []),
    settingsViews: () => accounts.map(view),
    notice: () => {
      const def = resolve(defaultId);
      if (accounts.length < 2 || !isFull(def)) return null;
      const to = suggestion();
      const text = en()
        ? `${def.label} has reached its limit${to ? "." : ", no other account is free."}`
        : `Limit von ${def.label} erreicht${to ? "." : ", kein anderes Konto ist frei."}`;
      return { text, targetId: to?.id ?? null, targetLabel: to?.label ?? null };
    },
    usage: () => {
      const def = resolve(defaultId);
      return usage(o.lang(), { session: def.session, week: def.week, account: def.mail });
    },
    sync,
    forget: (slot) => {
      window.clearTimeout(moving.get(slot));
      moving.delete(slot);
      forced.delete(slot);
      running.delete(slot);
      pins.delete(slot);
    },
    setDefault: (id) => {
      const a = known(id);
      mustBeSignedIn(a);
      defaultId = a.id;
      changed();
    },
    setAgent: (slot, id) => {
      if (!tiles().some((t) => t.slot === slot)) throw new Error(en() ? `Agent ${slot} is not open.` : `Agent ${slot} ist nicht offen.`);
      if (id === null) pins.delete(slot);
      else {
        const a = known(id);
        mustBeSignedIn(a);
        pins.set(slot, a.id);
      }
      changed();
    },
    moveNow: (slot) => {
      const tile = tiles().find((t) => t.slot === slot);
      if (!tile) throw new Error(en() ? `Agent ${slot} is not open.` : `Agent ${slot} ist nicht offen.`);
      if (!tile.account?.afterAnswer) {
        throw new Error(en() ? `Agent ${slot} already runs under its account.` : `Agent ${slot} läuft schon unter seinem Konto.`);
      }
      forced.add(slot);
      // Die abgebrochene Antwort ist weg: unter dem neuen Konto steht er an der Eingabezeile.
      tile.status = "idle";
      changed();
    },
    add: () => {
      let n = 2;
      while (find(`a${n}`)) n += 1;
      const id = `a${n}`;
      accounts.push({ id, label: `${en() ? "Account" : "Konto"} ${accounts.length + 1}`, signedIn: false, mail: null, session: 0, week: 0 });
      changed();
      window.setTimeout(() => {
        const a = find(id);
        if (!a) return;
        a.signedIn = true;
        a.mail = `${id}@example.org`;
        changed();
      }, SIGN_IN_MS);
      return id;
    },
    signIn: (id) => {
      const a = known(id);
      window.setTimeout(() => {
        a.signedIn = true;
        a.mail ??= `${a.id}@example.org`;
        changed();
      }, MOVE_MS);
    },
    rename: (id, label) => {
      const a = known(id);
      const clean = label.trim();
      if (clean === "") throw new Error(en() ? "The name must not be empty." : "Der Name darf nicht leer sein.");
      if ([...clean].length > LABEL_MAX) throw new Error(en() ? "The name can have at most 8 characters." : "Der Name darf höchstens 8 Zeichen haben.");
      a.label = clean;
      changed();
    },
    remove: (id) => {
      const a = known(id);
      if (a.id === MAIN) throw new Error(en() ? "The first account stays." : "Das erste Konto bleibt.");
      if (a.id === defaultId) {
        throw new Error(
          en()
            ? "The default account cannot be removed. Make another one the default first."
            : "Das Standardkonto lässt sich nicht entfernen. Erst ein anderes zum Standard machen.",
        );
      }
      const used = tiles().filter((t) => runningOf(t.slot).id === a.id).length;
      if (used === 1) throw new Error(en() ? `1 open agent still runs under ${a.label}.` : `Unter ${a.label} läuft noch 1 offener Agent.`);
      if (used > 1) throw new Error(en() ? `${used} open agents still run under ${a.label}.` : `Unter ${a.label} laufen noch ${used} offene Agenten.`);
      accounts.splice(accounts.indexOf(a), 1);
      for (const [slot, pin] of [...pins]) if (pin === a.id) pins.delete(slot);
      changed();
    },
  };
}
