//! `deck-statusline`: liefert Claude Code die Statuszeile UND schreibt die Live-Werte
//! (Modell, Effort, Kontext-% und -Tokens, Nachricht-Tokens, Kosten, Sessiontitel, Ablauf
//! des Prompt-Caches, PR, aktueller Ordner) für das Deck nach `state\<slot>.live.json`.
//! Kosten stehen nur in der Datei, nicht mehr in der Zeile. Die Auslastung des Kontos
//! (`rate_limits`) geht nach jeder Antwort je Konto nach `state\usage-live\<konto>.json`.
//!
//! Claude Code ruft sie bei jeder Antwort und zusätzlich alle
//! `hook_setup::STATUSLINE_REFRESH_S` Sekunden auf: so läuft der Cache-Countdown auch im
//! Leerlauf weiter, und `live.json` bleibt frisch genug, dass das Deck vor dem Ablauf
//! kompaktieren kann (`deck_core::auto_compact`).
//!
//! Stand vor dem Deck schon eine andere Infozeile, läuft deren Kommando weiter und steht
//! hinter der eigenen Zeile (`crate::chain`).
//!
//! Gibt IMMER eine Zeile aus (auch ohne Slot), als UTF-8-Bytes: über die
//! Konsolen-Codepage wurde aus „für“ „f◆r“. Felder mit falschem Typ gelten als fehlend
//! (`deck_core::field`). Prozent und Kosten behalten in `live.json` ihren JSON-Typ,
//! Token-Zahlen sind ganze Zahlen.

use std::path::Path;

use deck_core::claude::hook_setup::STATUSLINE_REFRESH_S;
use deck_core::claude::resume_title::{has_own_name, read_tail};
use deck_core::claude::summary_cache::{deck_title, summary_dir};
use deck_core::claude::usage_live::{self, Live};
use deck_core::i18n::Lang;
use deck_core::paths::{live_path, load_json, save_json, state_path};
use deck_core::field::{number, raw_number, text};
use deck_core::prompt_cache::{CacheLevel, view, working};
use deck_core::text::{char_len, squash_ws, take_chars};
use deck_core::tile_refs::{RefEntry, TileRefs, refs_path};
use serde_json::{Map, Value};

use crate::cache_scan::cache_until;
use crate::env::HookEnv;
use crate::status_extras::{pr_of, pr_part};

pub const SEP: &str = "  ·  ";
pub const TITLE_MAX: usize = 70;
/// Wolke als Umriss (Agent Deck Symbols 2); ☁ zeichnet Windows gefüllt. Ohne die Ersatzschriften
/// aus `look::FONT_FACES` steht im Terminal ein Fragezeichen.
pub const SERVER_MARK: &str = "\u{E753}";

/// Eine Token-Zahl: eine nicht negative JSON-Zahl, ganz gemacht.
fn tokens(v: Option<&Value>) -> Option<u64> {
    let v = v?;
    v.as_u64().or_else(|| v.as_f64().filter(|f| *f >= 0.0).map(|f| f.round() as u64))
}

/// Tokens der aktuellen Nachricht (Ein- plus Ausgabe, die Feldnamen wechselten über die
/// Versionen); ohne beide die Ausgabe der ganzen Session.
fn msg_tokens(cw: &Map<String, Value>) -> Option<u64> {
    let cur = cw.get("current_usage").and_then(Value::as_object);
    let first = |keys: [&str; 2]| cur.and_then(|c| keys.iter().find_map(|k| tokens(c.get(*k))));
    match (first(["input_tokens", "input"]), first(["output_tokens", "output"])) {
        (None, None) => tokens(cw.get("total_output_tokens")),
        (i, o) => Some(i.unwrap_or(0) + o.unwrap_or(0)),
    }
}

/// Wie groß der Kontext gerade ist, in Tokens: alles, was die letzte Anfrage
/// hineingegeben hat (frisch, neu gecacht, aus dem Cache gelesen); die Ausgabe zählt
/// nicht mit. Das Deck kompaktiert erst ab einer Mindestgröße; Prozent taugen dafür
/// nicht, weil das Fenster 200k oder 1M groß sein kann.
fn ctx_tokens(cw: &Map<String, Value>) -> Option<u64> {
    let cur = cw.get("current_usage").and_then(Value::as_object);
    let keys = ["input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens"];
    let vals: Vec<Option<u64>> = keys.iter().map(|k| tokens(cur.and_then(|c| c.get(*k)))).collect();
    if vals.iter().any(Option::is_some) {
        return Some(vals.into_iter().flatten().sum());
    }
    let pct = number(cw.get("used_percentage"))?;
    let size = number(cw.get("context_window_size")).filter(|s| *s > 0.0)?;
    let t = pct * size / 100.0;
    (t >= 0.0).then(|| t.round() as u64)
}

/// Text aus einem Feld, das ein Objekt (`{key: "…"}`) oder direkt ein Text sein kann.
fn text_or_in<'a>(v: Option<&'a Value>, key: &str) -> Option<&'a str> {
    match v? {
        Value::Object(m) => text(m.get(key)),
        other => text(Some(other)),
    }
}

fn or_null<T: Into<Value>>(v: Option<T>) -> Value {
    v.map_or(Value::Null, Into::into)
}

/// Die Modell-Id für `--model`, mit dem Kontextfenster: ohne `[1m]` startete ein
/// fortgesetzter Agent mit dem kleinen Fenster.
fn model_id(m: &Map<String, Value>) -> Option<String> {
    let id = text(m.get("id"))?;
    let big = text(m.get("display_name")).is_some_and(|d| d.to_lowercase().contains("1m context"));
    Some(if big && !id.contains('[') { format!("{id}[1m]") } else { id.to_string() })
}

/// Die Live-Werte für `live.json`, in fester Feldreihenfolge.
pub fn extract(data: &Map<String, Value>, now: f64) -> Map<String, Value> {
    let model = match data.get("model") {
        Some(Value::Object(m)) => text(m.get("display_name")).or_else(|| text(m.get("id"))),
        other => text(other),
    };
    let model_id = data.get("model").and_then(Value::as_object).and_then(model_id);
    let empty = Map::new();
    let cw = data.get("context_window").and_then(Value::as_object).unwrap_or(&empty);
    let cost = data.get("cost").and_then(Value::as_object);
    let cache = cache_until(data);
    let mut rec = Map::new();
    rec.insert("model".into(), or_null(model));
    rec.insert("model_id".into(), or_null(model_id));
    rec.insert("effort".into(), or_null(text_or_in(data.get("effort"), "level")));
    rec.insert("ctx_pct".into(), or_null(raw_number(cw.get("used_percentage")).cloned()));
    rec.insert("ctx_tokens".into(), or_null(ctx_tokens(cw)));
    rec.insert("msg_tokens".into(), or_null(msg_tokens(cw)));
    rec.insert("cost_usd".into(), or_null(raw_number(cost.and_then(|c| c.get("total_cost_usd"))).cloned()));
    rec.insert("session_name".into(), or_null(data.get("session_name").and_then(Value::as_str)));
    rec.insert("cache_until".into(), or_null(cache.map(|c| c.0)));
    rec.insert("cache_ttl".into(), or_null(cache.map(|c| c.1)));
    rec.insert("pr".into(), or_null(pr_of(data.get("pr"))));
    // Der Ordner, in dem der Agent JETZT arbeitet (folgt `cd` und worktrees, anders als
    // das cwd des Hook-Prozesses): daran liest das Deck Branch und worktree-Ordner ab.
    let cwd = data.get("workspace").and_then(|w| text(w.get("current_dir"))).or_else(|| text(data.get("cwd")));
    rec.insert("cwd".into(), or_null(cwd));
    rec.insert("ts".into(), now.into());
    rec
}

/// Ticket und PR der Kachel, wie das Deck sie zeigt (`state\<slot>.refs.json`,
/// `deck_core::tile_refs`). Fehlt die Datei oder ist sie kaputt: nichts.
pub fn tile_refs(slot: &str, env: &HookEnv) -> TileRefs {
    load_json(&refs_path(&env.state_dir, slot)).map(|v| TileRefs::parse(&v)).unwrap_or_default()
}

/// Nur geraten: gedimmt (SGR 2), danach zurück zu fett. 22 nimmt beides weg; ein volles
/// Zurücksetzen machte den Rest der fetten Kopfzeile dünn.
fn shown(text: &str, detected: bool) -> String {
    if detected { format!("\x1b[22;2m{text}\x1b[22;1m") } else { text.to_string() }
}

/// (ohne Farbe, mit Farbe) eines Bezugs aus der Datei; `prefix` steht davor („PR “).
fn ref_part(e: Option<&RefEntry>, prefix: &str) -> (String, String) {
    e.map_or_else(Default::default, |e| {
        let plain = format!("{prefix}{}", e.text);
        let colored = shown(&plain, e.detected);
        (plain, colored)
    })
}

/// Kopfzeile des Chats, fett: „B2 · DEMO-4116 · PR #347 freigegeben · Überschrift“.
/// Claude Code hat oben keinen Platz für eigene Zeilen, die Statuszeile steht dagegen in
/// JEDEM Pane. Ticket und PR stehen vor der Überschrift und kürzen sie: die Zeile soll
/// nicht länger werden als mit Slot und Überschrift allein, sonst bricht sie im schmalen
/// Pane um. Ticket und, wenn Claude Code keinen meldet, PR kommen vom Deck (`refs`); ein
/// nur geratener Wert steht gedimmt. Der PR aus dem stdin gilt vor dem des Decks.
pub fn header(slot: &str, refs: &TileRefs, title: Option<&str>, pr: Option<&Value>, lang: Lang) -> String {
    let (ticket_plain, ticket_text) = ref_part(refs.ticket.as_ref(), "");
    let (mut pr_plain, mut pr_text) = pr_part(pr, lang);
    if pr_plain.is_empty() {
        (pr_plain, pr_text) = ref_part(refs.pr.as_ref(), "PR ");
    }
    let used: usize = [&ticket_plain, &pr_plain].iter().filter(|p| !p.is_empty()).map(|p| char_len(p) + 3).sum();
    let budget = TITLE_MAX.saturating_sub(used);
    let mut t = squash_ws(title.unwrap_or(""));
    if char_len(&t) > budget {
        t = format!("{}…", take_chars(&t, budget.saturating_sub(1)));
    }
    let parts = [slot, ticket_text.as_str(), pr_text.as_str(), t.as_str()];
    let text = parts.iter().filter(|p| !p.is_empty()).copied().collect::<Vec<_>>().join(" · ");
    if text.is_empty() { String::new() } else { format!("\x1b[1m{text}\x1b[0m") }
}

/// „cache 42 min“. Gezählt wird bis zum NÄCHSTEN Takt der Statuszeile: so zeigt die
/// Zeile nie mehr Restzeit an, als bis zu ihrer Erneuerung tatsächlich bleibt. Wortlaut
/// und Schwelle kommen aus `deck_core::prompt_cache`; normal, knapp gelb, kalt gedimmt.
pub fn cache_part(until: f64, ttl: f64, now: f64, lang: Lang) -> String {
    let (text, level) = view(until - now - STATUSLINE_REFRESH_S as f64, ttl, lang.l("kalt", "cold"));
    match level {
        CacheLevel::Warm => format!("cache {text}"),
        CacheLevel::Low => format!("\x1b[33mcache {text}\x1b[0m"),
        CacheLevel::Cold => format!("\x1b[2mcache {text}\x1b[0m"),
    }
}

/// Die Statuszeile: erst die Kopfzeile (Slot, Ticket, PR, Überschrift), darunter Modell,
/// Effort, Kontext und Cache-Restzeit; ohne Slot, PR und Überschrift nur diese Zeile.
pub fn line(rec: &Map<String, Value>, slot: &str, refs: &TileRefs, lang: Lang) -> String {
    line_for(rec, slot, refs, lang, None, false)
}

/// Der Kontoname für die Zeile: ohne Steuerzeichen (er kommt aus der Umgebung und landet
/// in einem Terminal) und höchstens so lang wie im Deck erlaubt.
fn account_part(account: Option<&str>) -> Option<String> {
    let clean: String = account?.chars().filter(|c| !c.is_control()).collect();
    Some(take_chars(clean.trim(), deck_core::accounts::LABEL_MAX).to_string()).filter(|s| !s.is_empty())
}

/// Wie [`line`], mit dem Konto des Agenten am Ende der zweiten Zeile (`account`, nur
/// wenn das Deck mehr als ein Konto kennt) und dahinter der Wolke, wenn er auf dem Server läuft.
pub fn line_for(rec: &Map<String, Value>, slot: &str, refs: &TileRefs, lang: Lang, account: Option<&str>, on_server: bool) -> String {
    let head = header(slot, refs, rec.get("session_name").and_then(Value::as_str), rec.get("pr"), lang);
    let mut parts = Vec::new();
    if let Some(m) = text(rec.get("model")) {
        parts.push(m.to_string());
    }
    if let Some(e) = text(rec.get("effort")) {
        parts.push(format!("effort {e}"));
    }
    if let Some(p) = number(rec.get("ctx_pct")) {
        parts.push(format!("ctx {p:.0}%"));
    }
    // Ohne Ablaufzeit (auch 0.0 = schon kalt laut Claude Code) kein Countdown.
    let nonzero = |k: &str| number(rec.get(k)).filter(|v| *v != 0.0);
    let now = nonzero("ts").unwrap_or_else(crate::env::unix_now);
    if let (Some(until), Some(ttl)) = (nonzero("cache_until"), nonzero("cache_ttl")) {
        parts.push(cache_part(until, ttl, now, lang));
    }
    parts.extend(account_part(account));
    parts.extend(on_server.then(|| SERVER_MARK.to_string()));
    let body = parts.join(SEP);
    if head.is_empty() { body } else { format!("{head}\n{body}") }
}

/// Den Titel des Decks (`deck_core::claude::title`) vor Claude Codes automatischen setzen, der
/// als `claude_name` stehen bleibt. Ein eigener Name (`/rename`) geht beiden vor; aus
/// `session_name` allein ist er nicht zu erkennen, darum der Blick ins Transcript.
fn prefer_deck_title(env: &HookEnv, data: &Map<String, Value>, rec: &mut Map<String, Value>) {
    let Some(title) = text(data.get("session_id")).and_then(|sid| deck_title(&summary_dir(&env.state_dir), sid)) else { return };
    let claude = text(data.get("session_name")).filter(|n| *n != title);
    if let Some(name) = claude {
        let own = text(data.get("transcript_path")).and_then(|p| read_tail(Path::new(p)).ok()).is_some_and(|t| has_own_name(&t));
        if own {
            return;
        }
        rec.insert("claude_name".into(), name.into());
    }
    rec.insert("session_name".into(), title.into());
}

/// Hat die Sitzung seit dem letzten Lauf eine Antwort bekommen? Ohne früheren Stand: nein.
fn answered_since(before: Option<&Value>, rec: &Map<String, Value>) -> bool {
    before.is_some_and(|b| ["ctx_tokens", "msg_tokens", "cost_usd"].iter().any(|k| b.get(*k).unwrap_or(&Value::Null) != rec.get(*k).unwrap_or(&Value::Null)))
}

/// Die Auslastung aus `rate_limits` je Konto mitschreiben (`usage_live`).
pub fn note_rate_limits(env: &HookEnv, data: &Map<String, Value>) {
    let Some(account) = env.account_id() else { return };
    let Some(live) = data.get("rate_limits").and_then(|r| Live::from_statusline(r, env.now)) else { return };
    // Wie live.json: ein Fehler hier kostet nur Frische, der Poller bleibt.
    let _ = usage_live::write(&env.state_dir, account, live);
}

/// Ein Lauf: Live-Datei schreiben (wenn ein Slot feststeht) und die Zeile liefern.
pub fn run(env: &HookEnv, stdin: Option<&[u8]>) -> String {
    let data = env.input(stdin);
    let mut rec = extract(&data, env.now);
    // Deck-Zustand ist Beiwerk: ein Fehler hier macht nie die Statuszeile kaputt.
    let (mut shown_slot, mut refs) = (String::new(), TileRefs::default());
    let slot = env.resolve_slot();
    if slot.is_some() {
        prefer_deck_title(env, &data, &mut rec);
    }
    // `rate_limits` sind die Zahlen der letzten Antwort DIESER Sitzung. Eine ruhende Sitzung
    // meldet alle 15 s ihren alten Stand und überschriebe sonst den einer arbeitenden.
    let answered = slot.as_ref().is_some_and(|s| answered_since(load_json(&live_path(&env.state_dir, s)).as_ref(), &rec));
    if let Some(slot) = slot
        && save_json(&live_path(&env.state_dir, &slot), &Value::Object(rec.clone())).is_ok()
    {
        if answered {
            note_rate_limits(env, &data);
        }
        refs = tile_refs(&slot, env);
        shown_slot = refs.slot.clone().unwrap_or_else(|| slot.clone());
        // Arbeitet der Agent, kein Timer (`prompt_cache::working`). Nur die Anzeige:
        // live.json behält die Ablaufzeit, das Deck entscheidet selbst.
        let st = load_json(&state_path(&env.state_dir, &slot));
        if working(st.as_ref().and_then(Value::as_object), env.now) {
            rec.insert("cache_until".into(), Value::Null);
        }
    }
    // Die Sprache nur lesen, wenn ein Wort sie braucht (Cache „kalt“, PR-Zustand): die
    // Statuszeile läuft alle paar Sekunden in jedem Pane.
    let shows_cache = !rec.get("cache_until").is_none_or(Value::is_null);
    let shows_pr = !rec.get("pr").is_none_or(Value::is_null);
    let lang = if shows_cache || shows_pr { Lang::from_settings(&env.claude_settings) } else { Lang::German };
    let own = line_for(&rec, &shown_slot, &refs, lang, env.account.as_deref(), env.on_server && !shown_slot.is_empty());
    // Die Infozeile, die vor dem Deck da war, steht dahinter (`chain`).
    let previous = crate::chain::previous_line(&env.app_dir, stdin.unwrap_or_default(), env.wsl.as_ref().map(|w| w.distro.as_str()), env.previous_line_timeout);
    crate::chain::append(&own, previous.as_deref())
}
