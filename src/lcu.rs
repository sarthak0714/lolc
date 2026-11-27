//! League Client (LCU) API: the local REST API the League client exposes.
//! Used for champ select. No API key: credentials come from the client's
//! `lockfile` (name:pid:port:password:protocol) in the League install folder.

use serde::Deserialize;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Debug, Default)]
pub struct Pick {
    pub champion_id: u32, // 0 = nothing picked or hovered yet
    pub locked: bool,
    pub position: String, // TOP JUNGLE MIDDLE BOTTOM UTILITY, or "" in blind
    pub is_me: bool,
}

#[derive(Clone, Debug, Default)]
pub struct ChampSelect {
    pub phase: String, // PLANNING BAN_PICK FINALIZATION GAME_STARTING
    pub time_left_ms: f64,
    pub allies: Vec<Pick>,
    pub enemies: Vec<Pick>,
    pub bans: Vec<u32>,
}

impl ChampSelect {
    pub fn me(&self) -> Option<&Pick> {
        self.allies.iter().find(|p| p.is_me)
    }
}

// ---- raw LCU JSON

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct RawSession {
    local_player_cell_id: i64,
    my_team: Vec<RawMember>,
    their_team: Vec<RawMember>,
    actions: Vec<Vec<RawAction>>,
    timer: RawTimer,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct RawMember {
    cell_id: i64,
    champion_id: u32,
    champion_pick_intent: u32,
    assigned_position: String,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct RawAction {
    actor_cell_id: i64,
    champion_id: u32,
    completed: bool,
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct RawTimer {
    phase: String,
    adjusted_time_left_in_phase: f64,
}

fn convert(s: RawSession) -> ChampSelect {
    let actions: Vec<&RawAction> = s.actions.iter().flatten().collect();
    let locked = |cell: i64| {
        actions
            .iter()
            .any(|a| a.actor_cell_id == cell && a.kind == "pick" && a.completed)
    };
    let pick = |m: &RawMember, mine: bool| Pick {
        champion_id: if m.champion_id != 0 { m.champion_id } else { m.champion_pick_intent },
        locked: m.champion_id != 0 && locked(m.cell_id),
        position: m.assigned_position.to_uppercase(),
        is_me: mine && m.cell_id == s.local_player_cell_id,
    };
    ChampSelect {
        phase: s.timer.phase,
        time_left_ms: s.timer.adjusted_time_left_in_phase,
        allies: s.my_team.iter().map(|m| pick(m, true)).collect(),
        enemies: s.their_team.iter().map(|m| pick(m, false)).collect(),
        bans: actions
            .iter()
            .filter(|a| a.kind == "ban" && a.completed && a.champion_id != 0)
            .map(|a| a.champion_id)
            .collect(),
    }
}

// ---- credentials

struct Creds {
    port: u16,
    auth: String, // "Basic ..."
}

/// League install folders to look in for the lockfile.
fn league_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(d) = std::env::var_os("LEAGUE_DIR") {
        dirs.push(PathBuf::from(d));
    }
    // The Riot Client records every install here, whichever drive it is on.
    if let Ok(text) = std::fs::read_to_string(r"C:\ProgramData\Riot Games\RiotClientInstalls.json") {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
            if let Some(obj) = v["associated_client"].as_object() {
                dirs.extend(obj.keys().filter(|k| k.contains("League")).map(PathBuf::from));
            }
        }
    }
    for drive in ["C", "D", "E"] {
        dirs.push(PathBuf::from(format!(r"{drive}:\Riot Games\League of Legends")));
    }
    dirs
}

fn read_creds() -> Option<Creds> {
    for d in league_dirs() {
        let Ok(text) = std::fs::read_to_string(d.join("lockfile")) else { continue };
        let parts: Vec<&str> = text.trim().split(':').collect();
        if parts.len() < 5 {
            continue;
        }
        let port = parts[2].parse().ok()?;
        let auth = format!("Basic {}", base64(format!("riot:{}", parts[3]).as_bytes()));
        return Some(Creds { port, auth });
    }
    None
}

fn base64(input: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Connectivity check: returns the client's gameflow phase (e.g. "Lobby").
pub fn probe() -> Result<String, String> {
    let c = read_creds().ok_or("League client lockfile not found")?;
    crate::net::local_agent()
        .get(&format!("https://127.0.0.1:{}/lol-gameflow/v1/gameflow-phase", c.port))
        .set("Authorization", &c.auth)
        .call()
        .map_err(|e| e.to_string())?
        .into_json::<String>()
        .map_err(|e| e.to_string())
}

pub type Shared = Arc<Mutex<Option<ChampSelect>>>;

/// True while the League client answers on its local API.
pub static CLIENT_UP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Polls champ select every second while in it, every 3s otherwise.
/// Debug: LOLC_MOCK_CS=path\to\session.json replays a saved session.
pub fn spawn(shared: Shared, ctx: eframe::egui::Context) {
    std::thread::Builder::new()
        .name("lcu-poll".into())
        .spawn(move || {
            let agent = crate::net::local_agent();
            let mock = std::env::var_os("LOLC_MOCK_CS");
            let mut creds: Option<Creds> = None;
            loop {
                let raw: Option<RawSession> = if let Some(p) = &mock {
                    std::fs::read(p).ok().and_then(|b| serde_json::from_slice(&b).ok())
                } else {
                    if creds.is_none() {
                        creds = read_creds();
                    }
                    match &creds {
                        None => {
                            CLIENT_UP.store(false, std::sync::atomic::Ordering::Relaxed);
                            None
                        }
                        Some(c) => {
                            let url = format!("https://127.0.0.1:{}/lol-champ-select/v1/session", c.port);
                            use std::sync::atomic::Ordering::Relaxed;
                            match agent.get(&url).set("Authorization", &c.auth).call() {
                                Ok(r) => {
                                    CLIENT_UP.store(true, Relaxed);
                                    r.into_json().ok()
                                }
                                // 404 = client is up but not in champ select.
                                Err(ureq::Error::Status(_, _)) => {
                                    CLIENT_UP.store(true, Relaxed);
                                    None
                                }
                                // Client closed or restarted: re-read the lockfile next time.
                                Err(_) => {
                                    CLIENT_UP.store(false, Relaxed);
                                    creds = None;
                                    None
                                }
                            }
                        }
                    }
                };
                let cs = raw.map(convert).filter(|c| !c.allies.is_empty());
                let active = cs.is_some();
                let changed = {
                    let mut g = shared.lock().unwrap();
                    let changed = g.is_some() || active;
                    *g = cs;
                    changed
                };
                if changed {
                    ctx.request_repaint();
                }
                std::thread::sleep(Duration::from_secs(if active { 1 } else { 3 }));
            }
        })
        .expect("spawn lcu thread");
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64_matches_known_values() {
        assert_eq!(super::base64(b"riot:abc"), "cmlvdDphYmM=");
        assert_eq!(super::base64(b"ab"), "YWI=");
        assert_eq!(super::base64(b"abc"), "YWJj");
    }
}
