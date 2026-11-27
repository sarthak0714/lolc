//! Live crawler state: phase, progress, request rate, recent log and errors.
//! Updated by the crawler, served as JSON on /status, drawn by the TUI.

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

const LOG_LINES: usize = 200;
const ERROR_LINES: usize = 30;

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Snapshot {
    pub started_at: u64,
    pub platform: String,
    /// Idle, Ladder, MatchIds, Matches, Aggregating, Uploading, Sleeping, Error
    pub phase: String,
    pub phase_started: u64,
    pub step: u64,
    pub total: u64,
    pub crawling: bool,
    pub run_started: u64,
    pub next_run: u64,
    pub runs: u64,
    pub requests_total: u64,
    /// Requests in the current windows, and the limits we cap at (90% of Riot's).
    pub windows: Vec<RateWindow>,
    pub matches_added_run: u64,
    pub matches_added_total: u64,
    pub patch: String,
    pub builds_matches: u32,
    pub builds_champions: usize,
    /// Games currently stored in MongoDB (after TTL expiry / cap).
    pub stored_games: u64,
    pub ttl_days: u64,
    pub last_ok: Option<String>,
    pub last_finish: u64,
    pub db: String,
    pub db_last_write: u64,
    pub errors: VecDeque<(u64, String)>,
    pub log: VecDeque<(u64, String)>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct RateWindow {
    pub secs: u64,
    pub used: u32,
    pub cap: u32,
    pub riot_limit: u32,
}

fn state() -> &'static Mutex<Snapshot> {
    static S: OnceLock<Mutex<Snapshot>> = OnceLock::new();
    S.get_or_init(|| {
        Mutex::new(Snapshot { started_at: now(), phase: "Idle".into(), db: "not configured".into(), ..Default::default() })
    })
}

/// Read or change the state.
pub fn with<R>(f: impl FnOnce(&mut Snapshot) -> R) -> R {
    f(&mut state().lock().unwrap())
}

pub fn snapshot() -> Snapshot {
    with(|s| s.clone())
}

/// Log line: printed (docker logs) and kept for the TUI.
pub fn log(msg: impl Into<String>) {
    let msg = msg.into();
    println!("{msg}");
    with(|s| {
        s.log.push_back((now(), msg));
        while s.log.len() > LOG_LINES {
            s.log.pop_front();
        }
    });
}

pub fn error(msg: impl Into<String>) {
    let msg = msg.into();
    eprintln!("ERROR {msg}");
    with(|s| {
        s.errors.push_back((now(), msg.clone()));
        while s.errors.len() > ERROR_LINES {
            s.errors.pop_front();
        }
        s.log.push_back((now(), format!("ERROR {msg}")));
        while s.log.len() > LOG_LINES {
            s.log.pop_front();
        }
    });
}

pub fn phase(name: &str, total: u64) {
    with(|s| {
        s.phase = name.into();
        s.phase_started = now();
        s.step = 0;
        s.total = total;
    });
}

pub fn step() {
    with(|s| s.step += 1);
}
