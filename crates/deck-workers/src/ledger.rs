//! Aus dem, was über ein Konto bekannt ist, die Sicht des Aufsehers ([`AccountInfo`]).

use std::path::PathBuf;

use deck_core::account_choice::Standing;
use deck_core::claude::usage::{self, UsageSnapshot};
use deck_core::claude::usage_live::Live;
use deck_core::i18n::Lang;
use deck_core::isotime::parse_iso;
use deck_core::model_limit::ModelLimits;
use deck_core::worker::limits::Limits;
use serde_json::Value;

use crate::sys::AccountInfo;

pub struct Known {
    pub id: String,
    pub dir: PathBuf,
    pub signed_in: bool,
    /// Cache des Pollers (`usage.json`).
    pub cache: Option<Value>,
    /// Stand aus der letzten Antwort.
    pub live: Option<Live>,
}

fn snapshot(cache: &Value, now: f64) -> Option<UsageSnapshot> {
    let data = cache.get("data").filter(|d| d.is_object())?;
    let mut snap = UsageSnapshot::default();
    usage::apply(&mut snap, data, cache.get("data_ts").and_then(Value::as_f64), None, now, Lang::German);
    Some(snap)
}

pub fn info(k: Known, limits: &Limits, now: f64) -> AccountInfo {
    let snap = k.cache.as_ref().and_then(|c| snapshot(c, now));
    let mut resets: Vec<f64> = snap.iter().flat_map(|s| &s.limits).filter_map(|l| l.resets_at.as_deref().and_then(parse_iso)).collect();
    resets.extend(k.live.iter().flat_map(|l| [l.session, l.week]).flatten().filter_map(|w| w.resets_at));
    resets.extend(limits.week.get(&k.id).and_then(|l| l.until));
    let standing = limits.apply(&k.id, Standing::of(snap.as_ref(), k.live.as_ref(), now), now);
    AccountInfo { standing, models: ModelLimits::of(snap.as_ref(), &[], now), id: k.id, dir: k.dir, signed_in: k.signed_in, resets }
}
