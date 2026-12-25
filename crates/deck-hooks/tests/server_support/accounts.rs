//! Ein Server mit mehreren Konten und einem gespielten `claude`, das sich anmelden lässt.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Child, Stdio};

use deck_core::claude::session_copy::Owner;
use deck_core::remote::accounts::{AccountLogin, LoginSpec, LoginState, ServerAccount};
use deck_core::remote::launch::{ServerSpec, encode};
use deck_core::remote::proto::ToDeck;

use super::*;

/// Meldet an, wen `$HOME/browser` als Nächstes nennt (`konto organisation` je Zeile), und
/// schreibt je Start Konto, Prozess und Argumente auf.
const CLAUDE: &str = r#"#!/bin/bash
dir="${CLAUDE_CONFIG_DIR:-$HOME/.claude}"; json="${CLAUDE_CONFIG_DIR:-$HOME}/.claude.json"
who() { grep -o '"accountUuid": *"[^"]*"' "$json" 2>/dev/null | head -1 | cut -d'"' -f4; }
case "$1 $2" in
"auth status")
  if [ ! -f "$dir/.credentials.json" ]; then echo '{"loggedIn": false}'; exit 1; fi
  if grep -q bald "$dir/.credentials.json"; then echo "{\"loggedIn\": true, \"loginExpiresAt\": \"$(date -u -d '+2 days' +%FT%TZ)\"}"; exit 0; fi
  if grep -q alt "$dir/.credentials.json"; then echo '{"loggedIn": true, "loginExpiresAt": "2020-01-01T00:00:00Z"}'; exit 0; fi
  echo '{"loggedIn": true, "loginExpiresAt": "2099-01-01T00:00:00Z"}'; exit 0;;
"auth login")
  if [ "$3" = --help ]; then echo "  --email <mail>"; exit 0; fi
  echo "$dir $4" >> "$HOME/logins.txt"
  "$BROWSER" "https://claude.com/cai/oauth/authorize?redirect_uri=http%3A%2F%2Flocalhost%3A45454%2Fcallback&login_hint=$4"
  read -r acc org < "$HOME/browser"; sed -i 1d "$HOME/browser"
  [ -n "$acc" ] || exit 1
  mkdir -p "$dir"; echo neu > "$dir/.credentials.json"
  echo "{\"oauthAccount\": {\"accountUuid\": \"$acc\", \"organizationUuid\": \"$org\"}}" > "$json"; exit 0;;
"auth logout") rm -f "$dir/.credentials.json"; exit 0;;
esac
sid=00000000-0000-4000-8000-000000000001
a=("$@"); for i in "${!a[@]}"; do [ "${a[$i]}" = --resume ] && sid="${a[$((i+1))]}"; done
printf '%s\n' "konto=$AGENT_DECK_ACCOUNT_ID" "wer=$(who)" "pid=$$" "$@" "--" >> "$HOME/args.txt"
t="$dir/projects/p/$sid.jsonl"; mkdir -p "$(dirname "$t")"
case " $* " in *" --resume "*) [ -f "$t" ] || exit 1;; esac
[ -f "$HOME/ungefragt" ] || echo "{\"type\":\"session-owner\",\"sessionId\":\"$sid\",\"accountUuid\":\"$(who)\",\"organizationUuid\":\"org\"}" >> "$t"
if [ -f "$HOME/still" ]; then
  printf '{"session_id":"%s","transcript_path":"%s","hook_event_name":"SessionStart","source":"resume"}' "$sid" "$t" | REPORT idle
else printf '{"session_id":"%s","transcript_path":"%s","hook_event_name":"UserPromptSubmit","prompt":"hallo"}' "$sid" "$t" | REPORT thinking; fi
[ -f "$HOME/stur" ] && trap '' HUP TERM
while :; do read -r line || sleep 0.2; [ "$line" = quit ] && exit 0; done
"#;

pub const SID: &str = "00000000-0000-4000-8000-000000000001";

pub fn account(id: &str, who: &str) -> ServerAccount {
    let owner = Some(Owner { account: who.into(), org: "org".into() });
    ServerAccount { id: id.into(), label: id.to_uppercase(), owner, mail: Some(format!("{who}@example.org")), only: false }
}

pub fn three() -> Vec<ServerAccount> {
    vec![account("main", "eins"), account("zwei", "zwei"), account("drei", "drei")]
}

/// Ein Server, auf dem `~/.claude` schon als „eins“ angemeldet ist.
pub fn server() -> Box_ {
    let b = Box_::new();
    b.play(CLAUDE);
    std::fs::create_dir_all(b.home().join(".claude/skills")).unwrap();
    std::fs::create_dir_all(b.home().join(".claude/rules")).unwrap();
    std::fs::write(b.home().join(".claude/settings.json"), "{}").unwrap();
    std::fs::write(b.home().join(".claude/.credentials.json"), "da").unwrap();
    std::fs::write(b.home().join(".claude.json"), r#"{"hasCompletedOnboarding": true, "oauthAccount": {"accountUuid": "eins", "organizationUuid": "org"}}"#).unwrap();
    b
}

pub fn folder(b: &Box_, who: &str) -> PathBuf {
    b.home().join(".local/share/agent-deck/accounts").join(format!("{who}_org"))
}

/// Wer sich im Browser des Laptops nacheinander anmeldet.
pub fn browser(b: &Box_, who: &[&str]) {
    std::fs::write(b.home().join("browser"), who.iter().map(|w| format!("{w} org\n")).collect::<String>()).unwrap();
}

pub fn login(b: &Box_, accounts: &[ServerAccount], keys: &str) -> (i32, String) {
    let spec = LoginSpec { deck: "d1".into(), accounts: accounts.to_vec(), english: false, run: "lauf1".into() };
    let mut c = b.server(&["login", &encode(&spec)]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    c.stdin.take().unwrap().write_all(keys.as_bytes()).unwrap();
    let o = c.wait_with_output().unwrap();
    (o.status.code().unwrap(), String::from_utf8_lossy(&o.stdout).into_owned())
}

pub fn signed_in() -> Box_ {
    let b = server();
    browser(&b, &["zwei", "drei"]);
    assert_eq!(login(&b, &three(), "").0, 0);
    b
}

pub fn as_account(b: &Box_, a: ServerAccount, renew: u64, args: &[&str]) -> ServerSpec {
    ServerSpec { account: Some(a), renew, ..b.spec("d1-A1-1", args) }
}

pub fn states(m: &ToDeck) -> Vec<(&str, LoginState)> {
    let ToDeck::Logins { accounts } = m else { return vec![] };
    accounts.iter().map(|a: &AccountLogin| (a.id.as_str(), a.state)).collect()
}

pub fn alive(run: &[String]) -> bool {
    let pid = run[2].strip_prefix("pid=").unwrap();
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| !s.contains(") Z "))
}

pub fn state(b: &Box_) -> String {
    std::fs::read_to_string(b.home().join(".local/share/agent-deck/sessions/d1-A1-1/state/A1.json")).unwrap_or_default()
}

/// Hat der Hook dieses Gespräch gemeldet?
pub fn reported(b: &Box_, sid: &str) -> bool {
    state(b).contains(sid) && state(b).contains("\"status\":\"thinking\"")
}

pub fn gone(w: &mut Child) {
    w.kill().unwrap();
    w.wait().unwrap();
}
