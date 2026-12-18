//! Die Zustandsdatei eines Arbeiters, `workers\<name>.json`. Nur der Aufseher schreibt sie
//! (atomar); `deck-worker list` setzt einen verwaisten Arbeiter auf `failed`, `stop` auf
//! `stopped`, beide erst, wenn der Aufseher nicht mehr lebt. Format in `docs/DATEIEN.md`.

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    #[default]
    Starting,
    Running,
    /// Kein Konto hat Luft; der Aufseher schläft bis `wait_until`.
    Waiting,
    Done,
    Failed,
    Stopped,
}

impl Phase {
    pub fn is_final(self) -> bool {
        matches!(self, Phase::Done | Phase::Failed | Phase::Stopped)
    }

    pub fn name(self) -> &'static str {
        match self {
            Phase::Starting => "starting",
            Phase::Running => "running",
            Phase::Waiting => "waiting",
            Phase::Done => "done",
            Phase::Failed => "failed",
            Phase::Stopped => "stopped",
        }
    }

    /// Exit-Code von `deck-worker wait`.
    pub fn exit_code(self) -> i32 {
        match self {
            Phase::Done => 0,
            Phase::Stopped => 2,
            _ => 1,
        }
    }
}

/// Ein Prozess, eindeutig über PID und Startzeit (FILETIME): Windows vergibt PIDs neu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proc {
    pub pid: u32,
    pub started: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkerRecord {
    pub name: String,
    pub phase: Phase,
    pub supervisor: Option<Proc>,
    pub claude: Option<Proc>,
    pub session_id: Option<String>,
    /// Konto, auf das die Slot-Junction gerade zeigt.
    pub account: String,
    pub slot: String,
    pub cwd: String,
    pub model: Option<String>,
    pub started_at: f64,
    pub updated_at: f64,
    pub ended_at: Option<f64>,
    pub restarts: u32,
    pub switches: u32,
    pub last_switch_at: Option<f64>,
    pub last_event: Option<String>,
    pub last_event_at: Option<f64>,
    pub wait_until: Option<f64>,
    pub result_file: String,
    /// Kurzer Grund eines Scheiterns, nie Text aus dem Verlauf.
    pub error: Option<String>,
    pub exit_code: Option<i32>,
}

impl WorkerRecord {
    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }

    /// Tolerant lesen: kaputt oder fremd = `None`.
    pub fn parse(v: &Value) -> Option<WorkerRecord> {
        serde_json::from_value::<WorkerRecord>(v.clone()).ok().filter(|r| !r.name.is_empty())
    }
}
