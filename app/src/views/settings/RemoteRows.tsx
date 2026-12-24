// Remote-Modus: neue Agenten starten auf einem Server statt auf dem Laptop.
// `RemoteModeRow` steht bei „Neue Agenten“ und erst, wenn ein Server eingerichtet ist;
// `RemoteSetupRows` richtet ihn unter „Einrichtung“ ein.

import { useEffect, useId, useState } from "react";
import type { RemoteAction } from "../../bindings/RemoteAction";
import type { RemoteCheck } from "../../bindings/RemoteCheck";
import { commands } from "../../ipc";
import { t, type Lang } from "../../logic/i18n";
import { remoteNotice } from "../../logic/remote";
import { Row, SegRow, TextRow } from "./controls";
import type { RemoteState } from "./useRemote";

interface Props {
  lang: Lang;
  remote: RemoteState;
  onSaved(): void;
}

const ACTION_TEXT = { access: "remoteAccess", installClaude: "remoteInstall", login: "accSignIn" } as const;

export function RemoteModeRow({ lang, remote, onSaved }: Props) {
  const { view, busy, run } = remote;
  if (!view?.configured) return null;
  const notice = remoteNotice(view, lang, Date.now() / 1000);
  const options = [
    { value: "off", label: t(lang, "remoteOff") },
    { value: "on", label: t(lang, "remoteOn") },
  ];
  const change = async (v: string) => {
    if (!busy && (await run(commands.remoteSetMode(v === "on")))) onSaved();
  };
  return (
    <>
      <SegRow label={t(lang, "remoteMode")} options={options} value={view.mode ? "on" : "off"} onChange={(v) => void change(v)} />
      {notice && (
        <div className="remote-notice" role="status">
          <span>{notice.text}</span>
          {notice.login && (
            <button type="button" className="tool-btn" disabled={busy} onClick={() => void run(commands.remoteStep(view.host, "login"))}>
              {t(lang, "accSignIn")}
            </button>
          )}
        </div>
      )}
    </>
  );
}

interface CheckProps {
  lang: Lang;
  check: RemoteCheck;
  busy: boolean;
  onAction(action: RemoteAction): void;
}

function CheckLine({ lang, check, busy, onAction }: CheckProps) {
  const { action } = check;
  return (
    <li className="remote-check" data-ok={check.ok || undefined} data-required={check.required || undefined}>
      <span className="remote-check-mark" aria-hidden="true">
        {check.ok ? "✓" : check.required ? "!" : "·"}
      </span>
      <span className="remote-check-text">
        {check.text}
        {check.command && <code className="remote-check-cmd">{check.command}</code>}
      </span>
      {action && !check.ok && (
        <button type="button" className="tool-btn" disabled={busy} onClick={() => onAction(action)}>
          {t(lang, ACTION_TEXT[action])}
        </button>
      )}
    </li>
  );
}

interface SetupProps extends Props {
  onError(message: string): void;
}

export function RemoteSetupRows({ lang, remote, onSaved, onError }: SetupProps) {
  const { view, busy, run } = remote;
  const id = useId();
  const [host, setHost] = useState("");
  const [copied, setCopied] = useState<number | null>(null);
  const [copying, setCopying] = useState(false);
  const known = view?.host ?? "";
  useEffect(() => setHost(known), [known]);
  if (!view) return null;

  const check = () => {
    if (host.trim() && !busy) void run(commands.remoteCheck(host.trim()));
  };
  const copyRules = () => {
    setCopying(true);
    commands
      .remoteCopyRules()
      .then(setCopied)
      .catch((err: unknown) => onError(String(err)))
      .finally(() => setCopying(false));
  };
  const act = async (work: ReturnType<typeof commands.remoteCheck>) => {
    if (await run(work)) onSaved();
  };

  return (
    <>
      <Row label={t(lang, "remoteServer")} htmlFor={id}>
        <div className="remote-host">
          <input
            id={id}
            className="set-input"
            value={host}
            placeholder={t(lang, "remoteHostHint")}
            spellCheck={false}
            onChange={(e) => setHost(e.target.value)}
            onKeyDown={(e) => e.key === "Enter" && check()}
          />
          <button type="button" className="tool-btn" disabled={busy || !host.trim()} onClick={check}>
            {t(lang, busy ? "remoteChecking" : "remoteCheck")}
          </button>
          {view.configured && (
            <button type="button" className="tool-btn" disabled={busy || copying} onClick={() => void act(commands.remoteRemove())}>
              {t(lang, "accRemove")}
            </button>
          )}
        </div>
      </Row>
      {view.checks.length > 0 && (
        <ul className="remote-checks">
          {view.checks.map((c) => (
            <CheckLine key={c.text} lang={lang} check={c} busy={busy} onAction={(a) => void run(commands.remoteStep(view.host, a))} />
          ))}
        </ul>
      )}
      {view.configured && (
        <>
          <TextRow label={t(lang, "remoteRepos")} value={view.reposRoot} onCommit={(p) => void act(commands.remoteSetRepos(p))} />
          <Row label={t(lang, "remoteRules")}>
            <div className="set-path">
              <span className="set-path-value" data-empty>
                {copied === null ? t(lang, "remoteRulesHint") : t(lang, "remoteRulesDone", { n: String(copied) })}
              </span>
              <button type="button" className="tool-btn" disabled={busy || copying} onClick={copyRules}>
                {t(lang, copying ? "remoteCopying" : "remoteCopy")}
              </button>
            </div>
          </Row>
        </>
      )}
    </>
  );
}
