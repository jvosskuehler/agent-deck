// Remote-Modus: neue Agenten starten auf einem Server statt auf dem Laptop.
// `RemoteModeRow` steht bei „Neue Agenten“ und erst, wenn ein Server eingerichtet ist;
// `RemoteSetupRows` richtet ihn unter „Einrichtung“ ein und ist danach nur noch eine Zeile.

import { useEffect, useId, useState } from "react";
import type { KnownServer } from "../../bindings/KnownServer";
import type { RemoteAccount } from "../../bindings/RemoteAccount";
import type { RemoteAction } from "../../bindings/RemoteAction";
import type { RemoteCheck } from "../../bindings/RemoteCheck";
import { commands } from "../../ipc";
import { t, type Lang } from "../../logic/i18n";
import { accountStateText, needsLogin, remoteNotice, serverLabel, serverNeedsSetup, serverReady, serverSuggestions } from "../../logic/remote";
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

interface AccountsProps {
  lang: Lang;
  accounts: RemoteAccount[];
  busy: boolean;
  onSignIn(): void;
}

function AccountLines({ lang, accounts, busy, onSignIn }: AccountsProps) {
  const now = Date.now() / 1000;
  const open = accounts.some((a) => needsLogin(a, now));
  return (
    <>
      <Row label={t(lang, "remoteAccounts")}>
        {open && (
          <div className="remote-done">
            <button type="button" className="tool-btn" disabled={busy} onClick={onSignIn}>
              {t(lang, busy ? "remoteSigningIn" : "accSignIn")}
            </button>
          </div>
        )}
      </Row>
      <ul className="remote-checks">
        {accounts.map((a) => {
          const ok = a.state === "signedIn";
          return (
            <li key={a.id} className="remote-check" data-ok={ok || undefined} data-required={needsLogin(a, now) || undefined}>
              <span className="remote-check-mark" aria-hidden="true">
                {ok ? "✓" : a.state === null ? "·" : "!"}
              </span>
              <span className="remote-check-text">
                {a.label}: {accountStateText(a, lang, now)}
              </span>
            </li>
          );
        })}
      </ul>
    </>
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
  const [servers, setServers] = useState<KnownServer[]>([]);
  const [open, setOpen] = useState(false);
  const known = view?.host ?? "";
  const needsSetup = view !== null && serverNeedsSetup(view);
  // Bleibt nach dem Einrichten offen: „Regeln kopieren“ kommt erst danach.
  useEffect(() => {
    if (needsSetup) setOpen(true);
  }, [needsSetup]);
  useEffect(() => setHost(known), [known]);
  useEffect(() => {
    commands
      .remoteKnown()
      .then(setServers)
      .catch((err: unknown) => console.warn("[deck] remote_known fehlgeschlagen:", err));
  }, []);
  if (!view) return null;
  if (!open && !needsSetup) {
    return (
      <Row label={t(lang, "remoteServer")}>
        <div className="set-path">
          <span className="set-path-value remote-set">
            {view.host}
            {serverReady(view) && <span className="remote-set-mark"> ✓</span>}
          </span>
          <button type="button" className="tool-btn" aria-expanded={false} onClick={() => setOpen(true)}>
            {t(lang, "reposRootChange")}
          </button>
        </div>
      </Row>
    );
  }

  const check = (name = host.trim()) => {
    if (name && !busy) void run(commands.remoteCheck(name));
  };
  const pick = (name: string) => {
    setHost(name);
    check(name);
  };
  const suggestions = busy ? [] : serverSuggestions(servers, host);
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
          <button type="button" className="tool-btn" disabled={busy || !host.trim()} onClick={() => check()}>
            {t(lang, busy ? "remoteChecking" : "remoteCheck")}
          </button>
          {view.configured && (
            <button type="button" className="tool-btn" disabled={busy || copying} onClick={() => void act(commands.remoteRemove())}>
              {t(lang, "accRemove")}
            </button>
          )}
        </div>
      </Row>
      {suggestions.length > 0 && (
        <ul className="remote-known" aria-label={t(lang, "remoteKnown")}>
          {suggestions.map((s) => (
            <li key={s.host}>
              <button type="button" className="remote-known-item" onClick={() => pick(s.host)}>
                <span className="remote-known-name">{serverLabel(s)}</span>
                {s.address && <span className="remote-known-address">{s.address}</span>}
              </button>
            </li>
          ))}
        </ul>
      )}
      {view.checks.length > 0 && (
        <ul className="remote-checks">
          {view.checks.map((c) => (
            <CheckLine key={c.text} lang={lang} check={c} busy={busy} onAction={(a) => void run(commands.remoteStep(view.host, a))} />
          ))}
        </ul>
      )}
      {view.configured && (
        <>
          {view.accounts.length > 0 && <AccountLines lang={lang} accounts={view.accounts} busy={busy} onSignIn={() => void run(commands.remoteStep(view.host, "login"))} />}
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
          {!needsSetup && (
            <div className="remote-done">
              <button type="button" className="tool-btn" disabled={busy || copying} onClick={() => setOpen(false)}>
                {t(lang, "remoteDone")}
              </button>
            </div>
          )}
        </>
      )}
    </>
  );
}
