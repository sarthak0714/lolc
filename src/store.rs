//! MongoDB: the backend. Everything the crawler collects lives here as real,
//! queryable documents; clients read the aggregated builds from it.
//!
//! Database `lolc` (MONGODB_DB), three collections:
//!
//! matches  one document per crawled game, auto-deleted after LOLC_TTL_DAYS
//!   { _id: "EUW1_7234", patch: "16.23", platform: "euw1",
//!     crawled_at: Date, expires_at: Date,   // TTL index on expires_at
//!     skipped: false,                       // true = other patch, kept only so it isn't refetched
//!     players: [ { champ: "Ahri", pos: "MIDDLE", win: true,
//!                  core: [6655, 3020, 4645], boots: 3020, starters: [1056, 2003],
//!                  runes: [8100, 8112, ...], skills: "QWEQQR...", skill_key: "QWE · Q>W>E",
//!                  spells: [4, 14] }, ... 10 players ] }
//!
//! builds   one document per champion + role, rebuilt from `matches`
//!   { _id: "Ahri:MIDDLE", champ, role, patch, platform, generated_at,
//!     games, wins, win_rate, pick_rate,
//!     core: [ { v: [6655, 3020, 4645], games, wins }, ... ],
//!     boots, starters, runes, skills, spells, items: [ { v, games, wins } ] }
//!
//! meta     { _id: "builds",  patch, platform, matches, champions, generated_at }
//!          { _id: "crawler", phase, last_ok, last_error, next_run, ... }
//!
//! Retention: MongoDB's TTL monitor deletes each game LOLC_TTL_DAYS (default
//! 14, about one patch cycle) after it was crawled, so `matches` always holds
//! recent games. LOLC_MAX_MATCHES (default 150000) is a hard cap on top, to
//! stay inside Atlas' free 512 MB.
//!
//! Aggregation runs inside MongoDB ($unwind + $group), so rebuilding builds
//! doesn't download every game.

use crate::builds::{self, BuildsFile, Rec, RoleBuild};
use mongodb::bson::{doc, Bson, DateTime, Document};
use mongodb::options::IndexOptions;
use mongodb::sync::{Client, Collection};
use mongodb::IndexModel;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::time::Duration;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct MatchDoc {
    #[serde(rename = "_id")]
    pub id: String,
    pub patch: String,
    pub platform: String,
    pub crawled_at: DateTime,
    pub expires_at: DateTime,
    #[serde(default)]
    pub skipped: bool,
    #[serde(default)]
    pub players: Vec<PlayerDoc>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct PlayerDoc {
    pub champ: String,
    pub pos: String,
    pub win: bool,
    pub core: Vec<i32>,
    pub boots: Option<i32>,
    pub starters: Vec<i32>,
    pub runes: Vec<i32>,
    pub skills: String,
    pub skill_key: String,
    pub spells: Vec<i32>,
}

impl From<&Rec> for PlayerDoc {
    fn from(r: &Rec) -> Self {
        let ints = |v: &[u32]| v.iter().map(|&x| x as i32).collect();
        PlayerDoc {
            champ: r.champ.clone(),
            pos: r.pos.clone(),
            win: r.win,
            core: ints(&r.core),
            boots: r.boots.map(|b| b as i32),
            starters: ints(&r.starters),
            runes: ints(&r.runes),
            skills: r.skills.clone(),
            skill_key: if r.skills.len() >= 9 { builds::skill_key(&r.skills) } else { String::new() },
            spells: ints(&r.spells),
        }
    }
}

/// One champion + role in the `builds` collection.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct BuildDoc {
    #[serde(rename = "_id")]
    pub id: String,
    pub champ: String,
    pub role: String,
    pub patch: String,
    pub platform: String,
    pub generated_at: i64,
    pub win_rate: f64,
    pub pick_rate: f64,
    #[serde(flatten)]
    pub build: RoleBuild,
}

pub struct Store {
    matches: Collection<MatchDoc>,
    builds: Collection<BuildDoc>,
    meta: Collection<Document>,
}

/// MONGODB_URI (or MONGO_URI) from .env / environment, if set.
pub fn uri() -> Option<String> {
    crate::net::setting("MONGODB_URI").or_else(|| crate::net::setting("MONGO_URI"))
}

/// Days a game is kept (LOLC_TTL_DAYS, default 14 = about one patch).
pub fn ttl_days() -> u64 {
    crate::net::setting("LOLC_TTL_DAYS").and_then(|v| v.parse().ok()).unwrap_or(14).max(1)
}

/// Hard cap on stored games (LOLC_MAX_MATCHES, default 150000, 0 = off).
pub fn max_matches() -> u64 {
    crate::net::setting("LOLC_MAX_MATCHES").and_then(|v| v.parse().ok()).unwrap_or(150_000)
}

/// Hide the password when showing a connection string.
pub fn redact(uri: &str) -> String {
    match (uri.find("://"), uri.rfind('@')) {
        (Some(a), Some(b)) if b > a => {
            let creds = &uri[a + 3..b];
            let user = creds.split(':').next().unwrap_or("");
            format!("{}{user}:***{}", &uri[..a + 3], &uri[b..])
        }
        _ => uri.to_string(),
    }
}

fn err(ctx: &str, e: mongodb::error::Error) -> String {
    let s = e.to_string();
    let s: String = s.lines().next().unwrap_or("").chars().take(220).collect();
    format!("MongoDB {ctx}: {s}")
}

fn now_secs() -> i64 {
    crate::progress::now() as i64
}

fn dates() -> (DateTime, DateTime) {
    let now = DateTime::now();
    let exp = DateTime::from_millis(now.timestamp_millis() + ttl_days() as i64 * 86_400_000);
    (now, exp)
}

impl Store {
    /// Connect and ping, so a bad URI or password fails here, not later.
    pub fn connect(uri: &str) -> Result<Store, String> {
        let client = Client::with_uri_str(uri).map_err(|e| err("URI", e))?;
        let name = crate::net::setting("MONGODB_DB").unwrap_or_else(|| "lolc".into());
        let db = client.database(&name);
        db.run_command(doc! { "ping": 1 }).run().map_err(|e| err("connect", e))?;
        Ok(Store { matches: db.collection("matches"), builds: db.collection("builds"), meta: db.collection("meta") })
    }

    /// Indexes the crawler relies on (idempotent; needs write access, so only
    /// the crawler calls it). The TTL index deletes each game at expires_at.
    pub fn ensure_indexes(&self) -> Result<(), String> {
        let ttl = IndexModel::builder()
            .keys(doc! { "expires_at": 1 })
            .options(IndexOptions::builder().expire_after(Duration::from_secs(0)).name("ttl_expires_at".to_string()).build())
            .build();
        let by_patch = IndexModel::builder().keys(doc! { "patch": 1, "skipped": 1 }).build();
        let by_age = IndexModel::builder().keys(doc! { "crawled_at": 1 }).build();
        for idx in [ttl, by_patch, by_age] {
            self.matches.create_index(idx).run().map_err(|e| err("create index", e))?;
        }
        Ok(())
    }

    // ------------------------------------------------------------ matches

    /// Which of these match ids are already stored (crawled or skipped).
    pub fn known_ids(&self, ids: &[String]) -> Result<HashSet<String>, String> {
        let mut known = HashSet::new();
        for chunk in ids.chunks(1000) {
            let cur = self
                .matches
                .clone_with_type::<Document>()
                .find(doc! { "_id": { "$in": chunk.to_vec() } })
                .projection(doc! { "_id": 1 })
                .run()
                .map_err(|e| err("read", e))?;
            for d in cur {
                if let Ok(id) = d.map_err(|e| err("read", e))?.get_str("_id") {
                    known.insert(id.to_string());
                }
            }
        }
        Ok(known)
    }

    pub fn put_match(&self, id: &str, patch: &str, platform: &str, players: &[Rec]) -> Result<(), String> {
        let (crawled_at, expires_at) = dates();
        let m = MatchDoc {
            id: id.into(),
            patch: patch.into(),
            platform: platform.into(),
            crawled_at,
            expires_at,
            skipped: false,
            players: players.iter().map(PlayerDoc::from).collect(),
        };
        self.matches.replace_one(doc! { "_id": id }, &m).upsert(true).run().map_err(|e| err("write match", e))?;
        Ok(())
    }

    /// Remember a game from another patch so it's never fetched again.
    pub fn put_skipped(&self, id: &str, patch: &str, platform: &str) -> Result<(), String> {
        let (crawled_at, expires_at) = dates();
        let m = MatchDoc {
            id: id.into(),
            patch: patch.into(),
            platform: platform.into(),
            crawled_at,
            expires_at,
            skipped: true,
            players: Vec::new(),
        };
        self.matches.replace_one(doc! { "_id": id }, &m).upsert(true).run().map_err(|e| err("write match", e))?;
        Ok(())
    }

    /// Patches with stored (non-skipped) games, newest first.
    pub fn patches(&self) -> Result<Vec<String>, String> {
        let v = self.matches.distinct("patch", doc! { "skipped": false }).run().map_err(|e| err("read", e))?;
        let mut p: Vec<String> = v.into_iter().filter_map(|b| b.as_str().map(String::from)).collect();
        p.sort_by_key(|s| std::cmp::Reverse(patch_key(s)));
        Ok(p)
    }

    pub fn count_games(&self, patches: &[String]) -> Result<u64, String> {
        self.matches
            .count_documents(doc! { "patch": { "$in": patches.to_vec() }, "skipped": false })
            .run()
            .map_err(|e| err("count", e))
    }

    pub fn count_all(&self) -> Result<u64, String> {
        self.matches.count_documents(doc! {}).run().map_err(|e| err("count", e))
    }

    /// Keep at most `max` stored games, deleting the oldest crawled first.
    pub fn cap_games(&self, max: u64) -> Result<u64, String> {
        if max == 0 {
            return Ok(0);
        }
        let total = self.count_all()?;
        if total <= max {
            return Ok(0);
        }
        let cur = self
            .matches
            .clone_with_type::<Document>()
            .find(doc! {})
            .sort(doc! { "crawled_at": 1 })
            .limit((total - max) as i64)
            .projection(doc! { "_id": 1 })
            .run()
            .map_err(|e| err("read", e))?;
        let ids: Vec<String> = cur
            .filter_map(|d| d.ok().and_then(|d| d.get_str("_id").ok().map(String::from)))
            .collect();
        let r = self.matches.delete_many(doc! { "_id": { "$in": ids } }).run().map_err(|e| err("cap", e))?;
        Ok(r.deleted_count)
    }

    // ------------------------------------------------------------ aggregation

    /// Group player rows by (champ, role, key) inside MongoDB.
    /// Returns ((champ, role), key, games, wins).
    #[allow(clippy::type_complexity)]
    fn group(&self, patches: &[String], extra: Vec<Document>, key: Bson) -> Result<Vec<((String, String), Bson, u32, u32)>, String> {
        let mut pipeline = vec![
            doc! { "$match": { "patch": { "$in": patches.to_vec() }, "skipped": false } },
            doc! { "$unwind": "$players" },
            doc! { "$match": { "players.pos": { "$ne": "" } } },
        ];
        pipeline.extend(extra);
        pipeline.push(doc! { "$group": {
            "_id": { "c": "$players.champ", "p": "$players.pos", "k": key },
            "g": { "$sum": 1 },
            "w": { "$sum": { "$cond": ["$players.win", 1, 0] } },
        }});
        let cur = self
            .matches
            .aggregate(pipeline)
            .allow_disk_use(true)
            .run()
            .map_err(|e| err("aggregate", e))?;
        let mut out = Vec::new();
        for d in cur {
            let d = d.map_err(|e| err("aggregate", e))?;
            let id = d.get_document("_id").map_err(|e| e.to_string())?;
            let c = id.get_str("c").unwrap_or("").to_string();
            let p = id.get_str("p").unwrap_or("").to_string();
            let k = id.get("k").cloned().unwrap_or(Bson::Null);
            out.push(((c, p), k, num(d.get("g")), num(d.get("w"))));
        }
        Ok(out)
    }

    /// Build stats for the given patches, computed in MongoDB.
    pub fn aggregate(&self, patches: &[String], platform: &str) -> Result<BuildsFile, String> {
        let matches = self.count_games(patches)? as u32;
        let has = |field: &str| doc! { "$match": { field: { "$exists": true } } };
        let totals = self.group(patches, vec![], Bson::Null)?;
        let core = self.group(patches, vec![has("players.core.1")], "$players.core".into())?;
        let boots = self.group(patches, vec![doc! { "$match": { "players.boots": { "$gt": 0 } } }], "$players.boots".into())?;
        let starters = self.group(patches, vec![has("players.starters.0")], "$players.starters".into())?;
        let runes = self.group(patches, vec![has("players.runes.7")], "$players.runes".into())?;
        let skills = self.group(patches, vec![doc! { "$match": { "players.skill_key": { "$ne": "" } } }], "$players.skill_key".into())?;
        let spells = self.group(patches, vec![], "$players.spells".into())?;
        let items = self.group(patches, vec![doc! { "$unwind": "$players.core" }], "$players.core".into())?;

        type ByChamp<K> = HashMap<(String, String), HashMap<K, (u32, u32)>>;
        fn collect<K: Eq + Hash + Clone>(rows: Vec<((String, String), Bson, u32, u32)>, conv: impl Fn(&Bson) -> Option<K>) -> ByChamp<K> {
            let mut m: ByChamp<K> = HashMap::new();
            for (cp, k, g, w) in rows {
                if let Some(k) = conv(&k) {
                    let e = m.entry(cp).or_default().entry(k).or_default();
                    e.0 += g;
                    e.1 += w;
                }
            }
            m
        }
        fn take<K>(m: &mut ByChamp<K>, key: &(String, String)) -> HashMap<K, (u32, u32)> {
            m.remove(key).unwrap_or_default()
        }
        let mut core = collect(core, ints);
        let mut boots = collect(boots, int);
        let mut starters = collect(starters, ints);
        let mut runes = collect(runes, ints);
        let mut skills = collect(skills, |b| b.as_str().map(String::from));
        let mut spells = collect(spells, ints);
        let mut items = collect(items, int);

        let mut out = BuildsFile {
            patch: patches.join("+"),
            platform: platform.into(),
            matches,
            generated_at: crate::progress::now(),
            champions: HashMap::new(),
        };
        for ((champ, pos), _, games, wins) in totals {
            // Ignore off-role noise.
            if games < 3 {
                continue;
            }
            let key = (champ.clone(), pos.clone());
            let rb = RoleBuild {
                games,
                wins,
                core: builds::top(take(&mut core, &key), 3, 1),
                boots: builds::top(take(&mut boots, &key), 2, 1),
                starters: builds::top(take(&mut starters, &key), 2, 1),
                runes: builds::top(take(&mut runes, &key), 2, 1),
                skills: builds::top(take(&mut skills, &key), 2, 1),
                spells: builds::top(take(&mut spells, &key), 2, 1),
                items: builds::top(take(&mut items, &key), 8, 1),
            };
            out.champions.entry(champ).or_default().insert(pos, rb);
        }
        Ok(out)
    }

    // ------------------------------------------------------------ builds

    /// Write one document per champion + role, drop stale ones, then the
    /// meta document (clients check meta.generated_at to know when to refresh).
    pub fn put_builds(&self, b: &BuildsFile) -> Result<(), String> {
        let gen = b.generated_at as i64;
        let total = b.matches.max(1) as f64;
        for (champ, roles) in &b.champions {
            for (role, rb) in roles {
                let d = BuildDoc {
                    id: format!("{champ}:{role}"),
                    champ: champ.clone(),
                    role: role.clone(),
                    patch: b.patch.clone(),
                    platform: b.platform.clone(),
                    generated_at: gen,
                    win_rate: (rb.wins as f64 * 1000.0 / rb.games.max(1) as f64).round() / 10.0,
                    pick_rate: (rb.games as f64 * 1000.0 / total).round() / 10.0,
                    build: rb.clone(),
                };
                self.builds
                    .replace_one(doc! { "_id": &d.id }, &d)
                    .upsert(true)
                    .run()
                    .map_err(|e| err("write build", e))?;
            }
        }
        self.builds
            .delete_many(doc! { "generated_at": { "$ne": gen } })
            .run()
            .map_err(|e| err("delete stale builds", e))?;
        let meta = doc! {
            "_id": "builds",
            "patch": &b.patch,
            "platform": &b.platform,
            "matches": b.matches as i64,
            "champions": b.champions.len() as i64,
            "generated_at": gen,
        };
        self.meta.replace_one(doc! { "_id": "builds" }, meta).upsert(true).run().map_err(|e| err("write meta", e))?;
        Ok(())
    }

    /// generated_at of the current builds (from `meta`), if any.
    pub fn builds_version(&self) -> Result<Option<i64>, String> {
        let d = self.meta.find_one(doc! { "_id": "builds" }).run().map_err(|e| err("read", e))?;
        Ok(d.and_then(|d| d.get_i64("generated_at").ok()))
    }

    /// All champion builds, reassembled into the app's in-memory format.
    pub fn get_builds(&self) -> Result<Option<BuildsFile>, String> {
        let Some(meta) = self.meta.find_one(doc! { "_id": "builds" }).run().map_err(|e| err("read", e))? else {
            return Ok(None);
        };
        let mut out = BuildsFile {
            patch: meta.get_str("patch").unwrap_or("").into(),
            platform: meta.get_str("platform").unwrap_or("").into(),
            matches: meta.get_i64("matches").unwrap_or(0) as u32,
            generated_at: meta.get_i64("generated_at").unwrap_or(0) as u64,
            champions: HashMap::new(),
        };
        let cur = self.builds.find(doc! {}).run().map_err(|e| err("read", e))?;
        for d in cur {
            let d = d.map_err(|e| err("read build", e))?;
            out.champions.entry(d.champ).or_default().insert(d.role, d.build);
        }
        Ok(Some(out))
    }

    /// Crawler status for anyone looking at the database.
    pub fn put_status(&self, s: &crate::progress::Snapshot) -> Result<(), String> {
        let last_error = s.errors.back().map(|(t, e)| doc! { "at": *t as i64, "msg": e });
        let d = doc! {
            "_id": "crawler",
            "updated_at": now_secs(),
            "platform": &s.platform,
            "phase": &s.phase,
            "step": s.step as i64,
            "total": s.total as i64,
            "crawling": s.crawling,
            "patch": &s.patch,
            "builds_matches": s.builds_matches as i64,
            "builds_champions": s.builds_champions as i64,
            "stored_games": s.stored_games as i64,
            "matches_added_total": s.matches_added_total as i64,
            "requests_total": s.requests_total as i64,
            "last_ok": s.last_ok.clone(),
            "last_error": last_error,
            "next_run": s.next_run as i64,
        };
        self.meta.replace_one(doc! { "_id": "crawler" }, d).upsert(true).run().map_err(|e| err("write status", e))?;
        Ok(())
    }

    /// Delete everything the crawler wrote (tests use this on a test database).
    #[cfg(test)]
    pub fn clear_all(&self) -> Result<(), String> {
        self.matches.delete_many(doc! {}).run().map_err(|e| err("clear", e))?;
        self.builds.delete_many(doc! {}).run().map_err(|e| err("clear", e))?;
        self.meta.delete_many(doc! {}).run().map_err(|e| err("clear", e))?;
        Ok(())
    }
}

/// "16.9" < "16.23": compare numerically.
pub fn patch_key(p: &str) -> (u32, u32) {
    let mut it = p.split('.').map(|x| x.parse().unwrap_or(0));
    (it.next().unwrap_or(0), it.next().unwrap_or(0))
}

fn num(b: Option<&Bson>) -> u32 {
    match b {
        Some(Bson::Int32(v)) => *v as u32,
        Some(Bson::Int64(v)) => *v as u32,
        Some(Bson::Double(v)) => *v as u32,
        _ => 0,
    }
}

fn int(b: &Bson) -> Option<u32> {
    match b {
        Bson::Int32(v) => Some(*v as u32),
        Bson::Int64(v) => Some(*v as u32),
        _ => None,
    }
}

fn ints(b: &Bson) -> Option<Vec<u32>> {
    b.as_array().map(|a| a.iter().filter_map(int).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redact_hides_password() {
        assert_eq!(
            redact("mongodb+srv://reader:hunter2@cluster0.abc.mongodb.net/?retryWrites=true"),
            "mongodb+srv://reader:***@cluster0.abc.mongodb.net/?retryWrites=true"
        );
        assert_eq!(redact("mongodb://localhost:27017"), "mongodb://localhost:27017");
    }

    fn rec(champ: &str, pos: &str, win: bool, core: &[u32]) -> Rec {
        Rec {
            id: String::new(),
            patch: String::new(),
            champ: champ.into(),
            pos: pos.into(),
            win,
            core: core.to_vec(),
            boots: Some(3020),
            starters: vec![1056, 2003],
            runes: vec![8100, 8112, 8139, 8138, 8106, 8200, 8210, 8236],
            skills: "QWEQQRQEQEREEWWRWW".into(),
            spells: vec![4, 14],
        }
    }

    /// Real MongoDB round trip on a separate database (`lolc_test`).
    /// Run with: cargo test --lib store -- --ignored --nocapture
    #[test]
    #[ignore]
    fn mongo_round_trip_on_test_database() {
        std::env::set_var("MONGODB_DB", "lolc_test");
        let store = Store::connect(&uri().expect("MONGO_URI in .env")).unwrap();
        store.clear_all().unwrap();
        store.ensure_indexes().unwrap();

        // 4 games: Ahri mid wins 3 with core A, loses 1 with core B.
        let a = [6655, 3020, 4645];
        let b = [3089, 4645];
        for (i, (win, core)) in [(true, &a[..]), (true, &a[..]), (true, &a[..]), (false, &b[..])].iter().enumerate() {
            let players = vec![rec("Ahri", "MIDDLE", *win, core), rec("Darius", "TOP", !*win, &[6631, 3071])];
            store.put_match(&format!("TEST_{i}"), "16.23", "euw1", &players).unwrap();
        }
        store.put_skipped("TEST_OLD", "16.22", "euw1").unwrap();

        let known = store.known_ids(&["TEST_0".into(), "TEST_OLD".into(), "NEW_1".into()]).unwrap();
        assert!(known.contains("TEST_0") && known.contains("TEST_OLD") && !known.contains("NEW_1"));
        assert_eq!(store.patches().unwrap(), vec!["16.23".to_string()], "skipped games don't count as a patch");

        let bf = store.aggregate(&["16.23".into()], "euw1").unwrap();
        assert_eq!(bf.matches, 4);
        let ahri = &bf.champions["Ahri"]["MIDDLE"];
        assert_eq!((ahri.games, ahri.wins), (4, 3));
        assert_eq!(ahri.core[0].v, a.to_vec());
        assert_eq!((ahri.core[0].games, ahri.core[0].wins), (3, 3));
        assert_eq!(ahri.skills[0].v, builds::skill_key("QWEQQRQEQEREEWWRWW"));
        assert_eq!(ahri.items.iter().find(|o| o.v == 4645).unwrap().games, 4);

        store.put_builds(&bf).unwrap();
        assert_eq!(store.builds_version().unwrap(), Some(bf.generated_at as i64));
        let back = store.get_builds().unwrap().unwrap();
        assert_eq!(back.champions["Ahri"]["MIDDLE"].core[0].v, a.to_vec());
        assert_eq!(back.champions["Darius"]["TOP"].games, 4);

        store.clear_all().unwrap();
        println!("MongoDB round trip OK (test database cleaned)");
    }
}
