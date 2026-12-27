// Ansicht `#/settings`: eigenes Fenster im Papier-Look. Kein Speichern-Knopf: jede
// Änderung geht sofort per set_setting an Rust, ein kurzes „Gespeichert“ bestätigt. Das
// Fenster wächst mit dem Inhalt (useDialogFit).
//
// Ein Fenster, eine Spalte (480 breit), jede Einstellung eine Zeile. Sichtbar ist, was
// man öfter anfasst: Neue Agenten (Modell, Modus, Effort), Deck (Hell/Dunkel, Andocken)
// und die Konten. Was man einmal einrichtet (Repos-Ordner, Windows oder WSL, Sprache,
// ORPHEUS, Zeilen von Erweiterungen), klappt „Einrichtung“ auf; ob es offen ist, merkt sich die
// Oberfläche. Taugt der Repos-Ordner nicht, steht der Abschnitt mit einem Hinweis von
// selbst offen; Rust öffnet das Fenster dann beim Start. Ein- und Ausschalter: nur
// Auto-Compact und Updates, alles andere läuft immer.

import { useEffect, useRef, useState } from "react";
import type { SettingsView as Settings } from "../../bindings/SettingsView";
import { commands, isNative } from "../../ipc";
import type { SettingKey } from "../../ipc/contract";
import { useSettings } from "../../ipc/hooks";
import { langFromSetting, t } from "../../logic/i18n";
import { appearanceOptions, autoCompactOptions, edgeOptions, effortOptions, languageOptions, matchOption, modelOptions, modeOptions, updateOptions } from "../../logic/settingsOptions";
import { settingsSection } from "../../extensions";
import { useDialogFit } from "../useDialogFit";
import { AccountsSection } from "./AccountsSection";
import { AgentEnvFields } from "./AgentEnvFields";
import { PathRow, SegRow } from "./controls";
import { DictationKeyRow } from "./DictationKeyRow";
import { OrpheusRow } from "./OrpheusRow";
import { RemoteModeRow, RemoteSetupRows } from "./RemoteRows";
import { useRemote } from "./useRemote";
import "../../styles/settings.css";

/** So lange steht „Gespeichert“ nach einer Änderung (ms). */
const SAVED_MS = 1600;

/** Fensterbreite (CSS-Pixel). */
const WIDTH = 480;
const SETUP_KEY = "agentDeck.settingsSetupOpen";

function readSetupOpen(): boolean {
  try {
    return window.localStorage.getItem(SETUP_KEY) === "1";
  } catch {
    return false;
  }
}

function writeSetupOpen(on: boolean) {
  try {
    window.localStorage.setItem(SETUP_KEY, on ? "1" : "0");
  } catch {
    // Ohne Speicher gilt die Wahl nur, bis das Fenster neu lädt.
  }
}

const REPOS_NOTICE = {
  unset: "reposUnset",
  missing: "reposMissing",
  noRepos: "reposNoRepos",
} as const;

export function SettingsView() {
  const [settings, setSettings] = useSettings();
  const [saved, setSaved] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [setupWanted, setSetupWanted] = useState(readSetupOpen);
  const savedTimer = useRef<number | null>(null);
  const remote = useRemote(setError);
  const root = useRef<HTMLDivElement | null>(null);
  useDialogFit(root, settings !== null, WIDTH);

  useEffect(
    () => () => {
      if (savedTimer.current !== null) window.clearTimeout(savedTimer.current);
    },
    [],
  );

  if (!settings) return <div className="settings" />;

  const lang = langFromSetting(settings.language);

  const confirmSaved = () => {
    setError(null);
    setSaved(true);
    if (savedTimer.current !== null) window.clearTimeout(savedTimer.current);
    savedTimer.current = window.setTimeout(() => setSaved(false), SAVED_MS);
  };

  const save = <K extends SettingKey>(key: K, value: Settings[K]) => {
    // Sofort zeigen, was gewählt wurde; Rust antwortet mit dem gespeicherten Stand.
    setSettings({ ...settings, [key]: value });
    commands
      .setSetting(key, value)
      .then((next) => {
        setSettings(next);
        confirmSaved();
      })
      .catch((err: unknown) => {
        setSettings(settings);
        setError(String(err));
      });
  };

  const saveExtra = (key: string, value: unknown) => {
    commands
      .setExtraSetting(key, value)
      .then((next) => {
        setSettings(next);
        confirmSaved();
      })
      .catch((err: unknown) => setError(String(err)));
  };

  const refresh = () => {
    commands
      .getSettings()
      .then((next) => {
        setSettings(next);
        setError(null);
      })
      .catch((err: unknown) => setError(String(err)));
  };

  const restartPanel = () => {
    commands.restartPanel().catch((err: unknown) => setError(String(err)));
  };

  const quitDeck = () => {
    commands.quitDeck().catch((err: unknown) => setError(String(err)));
  };

  const pickRepos = () => {
    commands
      .pickFolder(settings.reposRoot)
      .then((path) => {
        if (path) save("reposRoot", path);
      })
      .catch((err: unknown) => setError(String(err)));
  };

  const reposNotice = settings.reposState === "ok" ? null : REPOS_NOTICE[settings.reposState];
  // Ohne brauchbaren Repos-Ordner geht nichts: dann steht die Einrichtung offen, bis er stimmt.
  const setupOpen = setupWanted || reposNotice !== null;
  const toggleSetup = () => {
    writeSetupOpen(!setupOpen);
    setSetupWanted(!setupOpen);
  };

  // Zeilen der Erweiterungen, in der Reihenfolge, in der Rust sie meldet.
  const extras = settings.extras.flatMap((x) => {
    const entry = settingsSection(x.id);
    if (!entry) return [];
    return [
      <div key={x.id} className="set-rows">
        {entry.render({
          lang,
          values: x.values,
          save: saveExtra,
          onSaved: (next) => {
            setSettings(next);
            confirmSaved();
          },
          onError: setError,
        })}
      </div>,
    ];
  });

  const divider = <div className="set-divider" aria-hidden="true" />;

  const body = (
    <div className="settings settings--rows" ref={root}>
      <header className="set-header">
        <h1 className="set-title">{t(lang, "settings")}</h1>
        <span className="set-spacer" />
        {error ? (
          <span className="set-status set-status--error">{error}</span>
        ) : saved ? (
          <span className="set-status set-status--saved">{t(lang, "savedNote")}</span>
        ) : (
          <span className="set-status">{t(lang, "version", { version: settings.version })}</span>
        )}
      </header>

      {reposNotice && (
        <p className="set-notice" role="alert">
          {t(lang, reposNotice)}
        </p>
      )}

      <section className="set-section">
        <h2 className="set-cap">{t(lang, "newAgents")}</h2>
        <SegRow label={t(lang, "model")} options={modelOptions(lang)} value={matchOption(modelOptions(lang), settings.model)} onChange={(v) => save("model", v)} />
        <SegRow label={t(lang, "mode")} options={modeOptions(lang)} value={matchOption(modeOptions(lang), settings.mode)} onChange={(v) => save("mode", v)} />
        <SegRow label={t(lang, "effort")} options={effortOptions()} value={matchOption(effortOptions(), settings.effort)} onChange={(v) => save("effort", v)} />
        <RemoteModeRow lang={lang} remote={remote} onSaved={confirmSaved} />
      </section>
      {divider}

      <section className="set-section">
        <h2 className="set-cap">{t(lang, "deck")}</h2>
        <SegRow
          label={t(lang, "appearance")}
          options={appearanceOptions(lang)}
          value={matchOption(appearanceOptions(lang), settings.appearance)}
          onChange={(v) => save("appearance", v)}
        />
        <SegRow label={t(lang, "dockEdge")} options={edgeOptions(lang)} value={matchOption(edgeOptions(lang), settings.dockEdge)} onChange={(v) => save("dockEdge", v)} />
        <SegRow
          label={t(lang, "autoCompact")}
          options={autoCompactOptions(lang)}
          value={settings.autoCompact ? "on" : "off"}
          onChange={(v) => save("autoCompact", v === "on")}
        />
        <SegRow
          label={t(lang, "updates")}
          options={updateOptions(lang)}
          value={settings.autoUpdate ? "on" : "off"}
          onChange={(v) => save("autoUpdate", v === "on")}
        />
      </section>
      {divider}

      {/* Bei Agenten in WSL gibt es nur das eine Konto: die Liste ist leer, der Abschnitt fehlt. */}
      {settings.accounts.length > 0 && (
        <>
          <AccountsSection lang={lang} accounts={settings.accounts} onSaved={confirmSaved} />
          {divider}
        </>
      )}

      {setupOpen && (
        <>
          <section className="set-section" id="set-setup">
            <h2 className="set-cap">{t(lang, "setupTitle")}</h2>
            <PathRow
              label={t(lang, "reposRoot")}
              value={settings.reposRoot}
              empty={t(lang, "reposRootEmpty")}
              button={t(lang, "reposRootChange")}
              alert={reposNotice !== null}
              onPick={pickRepos}
            />
            <AgentEnvFields lang={lang} settings={settings} save={save} />
            <RemoteSetupRows lang={lang} remote={remote} onSaved={confirmSaved} />
            <SegRow label={t(lang, "language")} options={languageOptions()} value={matchOption(languageOptions(), settings.language)} onChange={(v) => save("language", v)} />
            <OrpheusRow lang={lang} connected={settings.orpheusConnected} onChanged={refresh} onError={setError} />
            {settings.orpheusConnected && <DictationKeyRow lang={lang} name={settings.orpheusKey} />}
            {extras}
          </section>
          {divider}
        </>
      )}

      <footer className="set-footer">
        <button type="button" className="tool-btn" aria-expanded={setupOpen} aria-controls="set-setup" disabled={reposNotice !== null} onClick={toggleSetup}>
          {t(lang, "setup")} {setupOpen ? "▾" : "▸"}
        </button>
        <span className="set-spacer" />
        <button type="button" className="tool-btn" onClick={commands.openKeys}>
          {t(lang, "shortcuts")}
        </button>
        <button type="button" className="tool-btn" onClick={restartPanel}>
          {t(lang, "restartPanel")}
        </button>
        <button type="button" className="tool-btn" onClick={quitDeck}>
          {t(lang, "quitDeck")}
        </button>
      </footer>
    </div>
  );

  if (isNative()) return body;
  return <div className="settings-stage">{body}</div>;
}
