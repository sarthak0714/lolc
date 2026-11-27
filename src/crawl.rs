//! Build crawler: pulls recent high-elo ranked games from the Riot API and
//! aggregates builds into builds.json.
//!
//! * `lolc-crawl`         one crawl, then exit (run it by hand or from cron)
//! * `lolc-crawl server`  long-running: crawls on a timer and serves
//!                        builds.json over HTTP for the desktop app (see server.rs)
//!
//! Incremental: every run appends to matches.jsonl and re-aggregates.

use crate::builds::Rec;
use crate::ddragon::{self, Static};
use serde_json::Value;
use std::collections::{HashSet, VecDeque};
use std::time::{Duration, Instant};

/// Below this many games on the new patch, last patch's games are mixed in
/// so builds don't go blank on patch day.
const MIN_PATCH_GAMES: u32 = 150;

/// Client-side rate limiter. Starts from dev-key limits (20/1s, 100/2min),
/// then follows whatever Riot reports in `X-App-Rate-Limit` (e.g. a
/// personal / production key), always capped at LOLC_RATE_PCT (default 90%)
/// of each window so there's headroom left.
pub struct Limiter {
    hits: VecDeque<Instant>,
    /// (riot limit, window seconds)
    windows: Vec<(u32, u64)>,
    pct: f32,
}

impl Limiter {
    fn new() -> Self {
        let pct = crate::net::setting("LOLC_RATE_PCT")
            .and_then(|v| v.parse::<f32>().ok())
            .unwrap_or(90.0)
            .clamp(10.0, 100.0);
        Limiter { hits: VecDeque::new(), windows: vec![(20, 1), (100, 120)], pct }
    }

    fn cap(&self, limit: u32) -> u32 {
        ((limit as f32 * self.pct / 100.0).floor() as u32).max(1)
    }

    /// Parse "20:1,100:120" into windows.
    fn learn(&mut self, header: &str) {
        let w: Vec<(u32, u64)> = header
            .split(',')
            .filter_map(|p| {
                let (n, s) = p.trim().split_once(':')?;
                Some((n.parse().ok()?, s.parse().ok()?))
            })
            .collect();
        if !w.is_empty() && w != self.windows {
            crate::progress::log(format!(
                "[rate] Riot limits {header}; using {:.0}% of each window",
                self.pct
            ));
            self.windows = w;
        }
    }

    fn used(&self, secs: u64, now: Instant) -> u32 {
        self.hits.iter().filter(|t| now - **t < Duration::from_secs(secs)).count() as u32
    }

    /// Block until a request fits in every window, then record it.
    fn acquire(&mut self) -> Option<Duration> {
        let now = Instant::now();
        let longest = self.windows.iter().map(|w| w.1).max().unwrap_or(120);
        while self.hits.front().is_some_and(|t| now - *t >= Duration::from_secs(longest)) {
            self.hits.pop_front();
        }
        if self.windows.iter().all(|&(lim, secs)| self.used(secs, now) < self.cap(lim)) {
            self.hits.push_back(now);
            self.publish(now);
            None
        } else {
            Some(Duration::from_millis(100))
        }
    }

    fn publish(&self, now: Instant) {
        let windows: Vec<crate::progress::RateWindow> = self
            .windows
            .iter()
            .map(|&(lim, secs)| crate::progress::RateWindow {
                secs,
                used: self.used(secs, now),
                cap: self.cap(lim),
                riot_limit: lim,
            })
            .collect();
        crate::progress::with(|s| {
            s.windows = windows;
            s.requests_total += 1;
        });
    }
}

#[cfg(test)]
mod limiter_tests {
    use super::Limiter;

    #[test]
    fn caps_each_window_at_90_percent() {
        let mut l = Limiter { hits: Default::default(), windows: vec![(20, 1), (100, 120)], pct: 90.0 };
        // 18 of 20 per second allowed, the 19th must wait.
        for i in 0..18 {
            assert!(l.acquire().is_none(), "request {i} should pass");
        }
        assert!(l.acquire().is_some(), "19th request in the same second must wait");

        // Learning a bigger key's limits raises the caps (still 90%).
        l.learn("500:10,30000:600");
        assert_eq!(l.cap(500), 450);
        assert_eq!(l.cap(30000), 27000);
        assert!(l.acquire().is_none());
    }
}

/// One limiter for the whole process, so back-to-back runs share the budget.
fn limiter() -> &'static std::sync::Mutex<Limiter> {
    static L: std::sync::OnceLock<std::sync::Mutex<Limiter>> = std::sync::OnceLock::new();
    L.get_or_init(|| std::sync::Mutex::new(Limiter::new()))
}

/// Refresh the rate gauges (the TUI shows windows draining while idle).
pub fn publish_rate() {
    let l = limiter().lock().unwrap();
    let now = Instant::now();
    let windows: Vec<crate::progress::RateWindow> = l
        .windows
        .iter()
        .map(|&(lim, secs)| crate::progress::RateWindow { secs, used: l.used(secs, now), cap: l.cap(lim), riot_limit: lim })
        .collect();
    crate::progress::with(|s| s.windows = windows);
}

struct Api {
    agent: ureq::Agent,
    key: String,
}

impl Api {
    fn wait_turn(&self) {
        loop {
            let wait = limiter().lock().unwrap().acquire();
            match wait {
                None => return,
                Some(d) => std::thread::sleep(d),
            }
        }
    }

    fn get(&mut self, url: &str) -> Result<Value, String> {
        for _ in 0..5 {
            self.wait_turn();
            match self.agent.get(url).set("X-Riot-Token", &self.key).call() {
                Ok(r) => {
                    if let Some(h) = r.header("X-App-Rate-Limit") {
                        limiter().lock().unwrap().learn(h);
                    }
                    return r.into_json().map_err(|e| e.to_string());
                }
                Err(ureq::Error::Status(429, r)) => {
                    let s: u64 = r.header("Retry-After").and_then(|v| v.parse().ok()).unwrap_or(10);
                    crate::progress::error(format!("rate limited by Riot (429), waiting {s}s"));
                    std::thread::sleep(Duration::from_secs(s + 1));
                }
                Err(ureq::Error::Status(code @ (401 | 403), _)) => {
                    return Err(format!(
                        "HTTP {code}: Riot API key rejected (expired or wrong). Dev keys expire every 24h; \
                         update RIOT_API_KEY in .env (no restart needed)"
                    ))
                }
                Err(ureq::Error::Status(code, _)) if code >= 500 => {
                    std::thread::sleep(Duration::from_secs(2));
                }
                Err(e) => return Err(e.to_string()),
            }
        }
        Err(format!("gave up on {url}"))
    }
}

fn region_for(platform: &str) -> &'static str {
    match platform {
        "na1" | "br1" | "la1" | "la2" => "americas",
        "euw1" | "eun1" | "tr1" | "ru" | "me1" => "europe",
        "kr" | "jp1" => "asia",
        _ => "sea", // oc1, sg2, tw2, vn2, ph2, th2
    }
}

fn patch_of(version: &str) -> String {
    version.split('.').take(2).collect::<Vec<_>>().join(".")
}

/// Crawl settings. Read from .env / environment, then overridden by flags.
#[derive(Clone, Debug)]
pub struct Config {
    pub platform: String,
    pub players: usize,
    pub per_player: usize,
    pub key: String,
}

pub const USAGE: &str = "usage:
  lolc-crawl                one crawl, then exit
  lolc-crawl server         keep crawling on a timer (Docker runs this)
  lolc-crawl tui            live dashboard for a running server (q to quit)
  lolc-crawl status         one-shot status of a running server
  lolc-crawl run-now        tell a running server to start a crawl now
  lolc-crawl import [file]  load games from an old local matches.jsonl into MongoDB

crawl flags: [--platform euw1] [--players 60] [--matches 10] [--key RGAPI-...]
server flags: [--port 8787] [--bind 0.0.0.0] [--every 3]

settings can also come from .env: RIOT_API_KEY, RIOT_PLATFORM, LOLC_PLAYERS, LOLC_MATCHES,
LOLC_PORT, LOLC_BIND, LOLC_EVERY_HOURS, LOLC_RATE_PCT (default 90), LOLC_TOKEN,
LOLC_DATA_DIR, MONGO_URI / MONGODB_URI, MONGODB_DB (default lolc),
LOLC_TTL_DAYS (default 14), LOLC_MAX_MATCHES (default 150000)";

impl Config {
    /// `defaults` = (players, matches per player) when neither .env nor flags set them.
    pub fn load(args: &[String], defaults: (usize, usize)) -> Result<Config, String> {
        use crate::net::setting;
        let num = |name: &str, d: usize| setting(name).and_then(|v| v.parse().ok()).unwrap_or(d);
        let mut c = Config {
            platform: setting("RIOT_PLATFORM").unwrap_or_else(|| "euw1".into()).to_lowercase(),
            players: num("LOLC_PLAYERS", defaults.0),
            per_player: num("LOLC_MATCHES", defaults.1),
            key: setting("RIOT_API_KEY").unwrap_or_default(),
        };
        let mut it = args.iter();
        while let Some(a) = it.next() {
            let mut val = || it.next().cloned().ok_or(format!("{a} needs a value"));
            match a.as_str() {
                "--platform" => c.platform = val()?.to_lowercase(),
                "--players" => c.players = val()?.parse().map_err(|_| "--players: not a number")?,
                "--matches" => c.per_player = val()?.parse().map_err(|_| "--matches: not a number")?,
                "--key" => c.key = val()?,
                // Server-only flags are parsed in server.rs; skip their values here.
                "--port" | "--bind" | "--every" => {
                    val()?;
                }
                _ => return Err(format!("unknown arg {a}\n{USAGE}")),
            }
        }
        if c.key.is_empty() {
            return Err("no Riot API key: set RIOT_API_KEY in .env or pass --key RGAPI-...".into());
        }
        Ok(c)
    }
}

/// One-shot CLI entry point.
pub fn run(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("server") => return crate::server::run(&args[1..]),
        Some("tui") => return crate::tui::run(&args[1..]),
        Some("status") => return crate::tui::print_status(&args[1..]),
        Some("run-now") => return crate::tui::run_now(&args[1..]),
        Some("import") => return import_local(&args[1..]),
        Some("-h" | "--help" | "help") => {
            println!("{USAGE}");
            return Ok(());
        }
        _ => {}
    }
    let cfg = Config::load(args, (60, 10))?;
    let s = crawl_once(&cfg)?;
    println!("{s}");
    Ok(())
}

/// `lolc-crawl import [matches.jsonl]`: load games from the old local file
/// format into MongoDB (nothing collected before the DB switch is lost),
/// then rebuild builds.
fn import_local(args: &[String]) -> Result<(), String> {
    let path = args
        .first()
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| crate::net::data_dir().join("matches.jsonl"));
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut games: std::collections::BTreeMap<String, Vec<Rec>> = Default::default();
    for line in text.lines() {
        if let Ok(r) = serde_json::from_str::<Rec>(line) {
            games.entry(r.id.clone()).or_default().push(r);
        }
    }
    let store = connect_store()?;
    let ids: Vec<String> = games.keys().cloned().collect();
    let known = store.known_ids(&ids)?;
    let platform = crate::net::setting("RIOT_PLATFORM").unwrap_or_else(|| "euw1".into()).to_lowercase();
    let mut added = 0;
    for (id, recs) in &games {
        if known.contains(id) {
            continue;
        }
        store.put_match(id, &recs[0].patch, &platform, recs)?;
        added += 1;
    }
    println!("imported {added} games ({} were already in MongoDB)", games.len() - added);
    let patch = store.patches()?.into_iter().next().ok_or("no games in MongoDB")?;
    let s = rebuild(&store, &patch, &platform)?;
    println!("builds rebuilt: {s}");
    Ok(())
}

/// Connect to MongoDB (required for crawling) and make sure indexes exist.
fn connect_store() -> Result<crate::store::Store, String> {
    let uri = crate::store::uri().ok_or("MONGO_URI (or MONGODB_URI) is not set in .env")?;
    let store = crate::store::Store::connect(&uri)?;
    store.ensure_indexes()?;
    crate::progress::with(|s| {
        s.db = "ok".into();
        s.ttl_days = crate::store::ttl_days();
    });
    Ok(store)
}

#[derive(Clone, Debug, Default)]
pub struct Summary {
    pub added: usize,
    pub patch: String,
    pub matches: u32,
    pub champions: usize,
}

impl std::fmt::Display for Summary {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(
            f,
            "added {} games; builds now cover {} games ({}), {} champions",
            self.added, self.matches, self.patch, self.champions
        )
    }
}

/// Crawl new games into MongoDB, then rebuild the builds collection.
pub fn crawl_once(cfg: &Config) -> Result<Summary, String> {
    use crate::progress::{log, phase, step};
    let region = region_for(&cfg.platform);
    let web = crate::net::web_agent();
    phase("Connecting", 0);
    let store = connect_store()?;
    phase("Loading game data", 0);
    let st = ddragon::load(&web)?;
    let patch = patch_of(&st.version);
    crate::progress::with(|s| {
        s.platform = cfg.platform.clone();
        s.patch = patch.clone();
        s.matches_added_run = 0;
    });
    log(format!("[crawl] patch {patch} \u{b7} platform {} \u{b7} region {region}", cfg.platform));

    let mut api = Api { agent: web, key: cfg.key.clone() };

    // 1. Top ladder players (challenger -> grandmaster -> master until we have enough).
    phase("Ladder", 3);
    let mut puuids = Vec::new();
    for tier in ["challengerleagues", "grandmasterleagues", "masterleagues"] {
        if puuids.len() >= cfg.players {
            break;
        }
        let url = format!(
            "https://{}.api.riotgames.com/lol/league/v4/{tier}/by-queue/RANKED_SOLO_5x5",
            cfg.platform
        );
        let v = api.get(&url)?;
        step();
        let mut entries: Vec<&Value> = v["entries"].as_array().map(|a| a.iter().collect()).unwrap_or_default();
        entries.sort_by_key(|e| std::cmp::Reverse(e["leaguePoints"].as_i64().unwrap_or(0)));
        for e in entries {
            if let Some(p) = e["puuid"].as_str() {
                puuids.push(p.to_string());
                if puuids.len() >= cfg.players {
                    break;
                }
            }
        }
    }
    log(format!("[crawl] {} ladder players", puuids.len()));

    // 2. Their recent solo-queue match ids, minus games already in MongoDB.
    phase("Match lists", puuids.len() as u64);
    let mut ids: Vec<String> = Vec::new();
    let mut set = HashSet::new();
    for (i, p) in puuids.iter().enumerate() {
        let url = format!(
            "https://{region}.api.riotgames.com/lol/match/v5/matches/by-puuid/{p}/ids?queue=420&type=ranked&start=0&count={}",
            cfg.per_player
        );
        match api.get(&url) {
            Ok(v) => {
                for id in v.as_array().into_iter().flatten().filter_map(|x| x.as_str()) {
                    if set.insert(id.to_string()) {
                        ids.push(id.to_string());
                    }
                }
            }
            Err(e) if e.contains("API key") => return Err(e),
            Err(e) => crate::progress::error(format!("player {i}: {e}")),
        }
        step();
    }
    let known = store.known_ids(&ids)?;
    let todo: Vec<String> = ids.into_iter().filter(|id| !known.contains(id)).collect();
    log(format!("[crawl] {} new games to fetch ({} already stored)", todo.len(), known.len()));

    // 3. Match + timeline -> one document per game. Rebuild every
    //    PUBLISH_EVERY games so clients see fresh data during long runs.
    const PUBLISH_EVERY: u64 = 250;
    phase("Matches", todo.len() as u64);
    let mut added = 0u64;
    for id in &todo {
        step();
        let m = match api.get(&format!("https://{region}.api.riotgames.com/lol/match/v5/matches/{id}")) {
            Ok(m) => m,
            Err(e) if e.contains("API key") => return Err(e),
            Err(e) => {
                crate::progress::error(format!("{id}: {e}"));
                continue;
            }
        };
        let game_patch = patch_of(m["info"]["gameVersion"].as_str().unwrap_or_default());
        if game_patch != patch {
            // Other patch: remember it so we never fetch it again.
            if let Err(e) = store.put_skipped(id, &game_patch, &cfg.platform) {
                crate::progress::error(e);
            }
            continue;
        }
        let tl = match api.get(&format!("https://{region}.api.riotgames.com/lol/match/v5/matches/{id}/timeline")) {
            Ok(t) => t,
            Err(e) if e.contains("API key") => return Err(e),
            Err(e) => {
                crate::progress::error(format!("{id} timeline: {e}"));
                continue;
            }
        };
        let recs = extract(id, &game_patch, &m, &tl, &st);
        if let Err(e) = store.put_match(id, &game_patch, &cfg.platform, &recs) {
            crate::progress::error(e);
            continue;
        }
        added += 1;
        crate::progress::with(|s| {
            s.matches_added_run += 1;
            s.matches_added_total += 1;
        });
        if added % PUBLISH_EVERY == 0 {
            let (ph, stp, tot) = crate::progress::with(|s| (s.phase.clone(), s.step, s.total));
            if let Err(e) = rebuild(&store, &patch, &cfg.platform) {
                crate::progress::error(format!("[db] rebuild: {e}"));
            }
            crate::progress::with(|s| {
                s.phase = ph;
                s.step = stp;
                s.total = tot;
            });
        }
    }

    phase("Aggregating", 0);
    let mut s = rebuild(&store, &patch, &cfg.platform)?;
    s.added = added as usize;
    Ok(s)
}

/// Rebuild the `builds` collection from stored games (aggregation runs in
/// MongoDB). Mixes in the previous patch while the new one has few games.
pub fn rebuild(store: &crate::store::Store, patch: &str, platform: &str) -> Result<Summary, String> {
    let prev_phase = crate::progress::with(|p| std::mem::replace(&mut p.phase, "Aggregating".into()));
    let result = (|| {
        let capped = store.cap_games(crate::store::max_matches())?;
        if capped > 0 {
            crate::progress::log(format!("[db] cap reached: deleted {capped} oldest games"));
        }
        let mut patches = vec![patch.to_string()];
        if store.count_games(&patches)? < MIN_PATCH_GAMES as u64 {
            let key = crate::store::patch_key(patch);
            if let Some(prev) = store.patches()?.into_iter().find(|p| crate::store::patch_key(p) < key) {
                patches.push(prev);
            }
        }
        let bf = store.aggregate(&patches, platform)?;
        store.put_builds(&bf)?;
        let stored = store.count_all()?;
        crate::progress::with(|p| {
            p.patch = bf.patch.clone();
            p.builds_matches = bf.matches;
            p.builds_champions = bf.champions.len();
            p.stored_games = stored;
            p.db = "ok".into();
            p.db_last_write = crate::progress::now();
        });
        let _ = store.put_status(&crate::progress::snapshot());
        crate::progress::log(format!(
            "[db] builds updated: {} games, {} champions ({stored} games stored)",
            bf.matches,
            bf.champions.len()
        ));
        Ok(Summary { added: 0, patch: bf.patch.clone(), matches: bf.matches, champions: bf.champions.len() })
    })();
    crate::progress::with(|p| p.phase = prev_phase);
    if let Err(e) = &result {
        crate::progress::with(|p| p.db = format!("error: {e}"));
    }
    result
}

fn extract(id: &str, patch: &str, m: &Value, tl: &Value, st: &Static) -> Vec<Rec> {
    let parts = m["info"]["participants"].as_array().cloned().unwrap_or_default();
    // Per participant (1..=10): (timestamp, item) purchases and skill level-ups.
    let mut buys: Vec<Vec<(i64, u32)>> = vec![Vec::new(); 11];
    let mut skills: Vec<String> = vec![String::new(); 11];
    for f in tl["info"]["frames"].as_array().into_iter().flatten() {
        for e in f["events"].as_array().into_iter().flatten() {
            let pid = e["participantId"].as_u64().unwrap_or(0) as usize;
            if pid == 0 || pid > 10 {
                continue;
            }
            match e["type"].as_str().unwrap_or("") {
                "ITEM_PURCHASED" => buys[pid].push((e["timestamp"].as_i64().unwrap_or(0), e["itemId"].as_u64().unwrap_or(0) as u32)),
                "ITEM_UNDO" => {
                    let before = e["beforeId"].as_u64().unwrap_or(0) as u32;
                    if let Some(pos) = buys[pid].iter().rposition(|(_, i)| *i == before) {
                        buys[pid].remove(pos);
                    }
                }
                "SKILL_LEVEL_UP" if e["levelUpType"].as_str() == Some("NORMAL") => {
                    let c = match e["skillSlot"].as_u64() {
                        Some(1) => 'Q',
                        Some(2) => 'W',
                        Some(3) => 'E',
                        Some(4) => 'R',
                        _ => continue,
                    };
                    if skills[pid].len() < 18 {
                        skills[pid].push(c);
                    }
                }
                _ => {}
            }
        }
    }

    let mut out = Vec::new();
    for p in &parts {
        let pid = p["participantId"].as_u64().unwrap_or(0) as usize;
        if pid == 0 || pid > 10 {
            continue;
        }
        let key = p["championId"].as_u64().unwrap_or(0).to_string();
        let Some(champ) = st.champs_by_key.get(&key) else { continue };

        let mut core = Vec::new();
        let mut boots = None;
        let mut starters = Vec::new();
        for &(t, item) in &buys[pid] {
            let Some(info) = st.items.get(&item) else { continue };
            if t < 60_000 && info.gold_total > 0 && info.purchasable {
                starters.push(item);
            }
            if boots.is_none() && info.is_boots() {
                boots = Some(item);
            }
            if core.len() < 3 && info.is_legendary() && !core.contains(&item) {
                core.push(item);
            }
        }
        starters.sort_unstable();

        let mut runes = Vec::new();
        for style in p["perks"]["styles"].as_array().into_iter().flatten() {
            runes.push(style["style"].as_u64().unwrap_or(0) as u32);
            for s in style["selections"].as_array().into_iter().flatten() {
                runes.push(s["perk"].as_u64().unwrap_or(0) as u32);
            }
        }
        let mut spells = vec![
            p["summoner1Id"].as_u64().unwrap_or(0) as u32,
            p["summoner2Id"].as_u64().unwrap_or(0) as u32,
        ];
        spells.sort_unstable();

        out.push(Rec {
            id: id.into(),
            patch: patch.into(),
            champ: champ.id.clone(),
            pos: p["teamPosition"].as_str().unwrap_or("").into(),
            win: p["win"].as_bool().unwrap_or(false),
            core,
            boots,
            starters,
            runes,
            skills: std::mem::take(&mut skills[pid]),
            spells,
        });
    }
    out
}
