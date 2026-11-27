//! Build stats aggregated from high-elo matches by the crawler (`lolc crawl`).
//! Stored as `%LOCALAPPDATA%\lolc\builds.json`.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::hash::Hash;

/// One player's game, extracted from match + timeline. Kept in matches.jsonl.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Rec {
    pub id: String,
    pub patch: String,
    pub champ: String, // ddragon id
    pub pos: String,   // TOP JUNGLE MIDDLE BOTTOM UTILITY
    pub win: bool,
    pub core: Vec<u32>,     // first 3 legendaries, in buy order
    pub boots: Option<u32>, // first tier-2 boots
    pub starters: Vec<u32>, // bought before 1:00, sorted
    pub runes: Vec<u32>,    // [primary style, 4 perks, sub style, 2 perks]
    pub skills: String,     // e.g. "QEWQQRQ..." first 18 normal level-ups
    pub spells: Vec<u32>,   // sorted pair
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Opt<T> {
    pub v: T,
    pub games: u32,
    pub wins: u32,
}

impl<T> Opt<T> {
    pub fn wr(&self) -> f32 {
        if self.games == 0 { 0.0 } else { self.wins as f32 * 100.0 / self.games as f32 }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct RoleBuild {
    pub games: u32,
    pub wins: u32,
    pub core: Vec<Opt<Vec<u32>>>,
    pub boots: Vec<Opt<u32>>,
    pub starters: Vec<Opt<Vec<u32>>>,
    pub runes: Vec<Opt<Vec<u32>>>,
    pub skills: Vec<Opt<String>>,
    pub spells: Vec<Opt<Vec<u32>>>,
    /// most-bought legendaries overall (for "situational")
    pub items: Vec<Opt<u32>>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct BuildsFile {
    pub patch: String,
    pub platform: String,
    pub matches: u32,
    pub generated_at: u64,
    /// champ id -> position -> stats
    pub champions: HashMap<String, HashMap<String, RoleBuild>>,
}

impl BuildsFile {
    pub fn path() -> std::path::PathBuf {
        crate::net::data_dir().join("builds.json")
    }
    pub fn load() -> Option<Self> {
        let bytes = std::fs::read(Self::path()).ok()?;
        serde_json::from_slice(&bytes).ok()
    }
    /// Exact role if present, else the champion's most played role.
    pub fn get(&self, champ: &str, pos: &str) -> Option<(&str, &RoleBuild)> {
        let roles = self.champions.get(champ)?;
        if let Some((k, b)) = roles.get_key_value(pos) {
            return Some((k.as_str(), b));
        }
        roles.iter().max_by_key(|(_, b)| b.games).map(|(k, b)| (k.as_str(), b))
    }
}

/// "QEW" first three + "Q>E>W" max order.
pub fn skill_key(seq: &str) -> String {
    let first3: String = seq.chars().take(3).collect();
    let mut counts: HashMap<char, u32> = HashMap::new();
    let mut maxed: Vec<char> = Vec::new();
    for c in seq.chars() {
        if c == 'R' {
            continue;
        }
        let n = counts.entry(c).or_default();
        *n += 1;
        if *n == 5 {
            maxed.push(c);
        }
    }
    for c in ['Q', 'W', 'E'] {
        if !maxed.contains(&c) {
            maxed.push(c);
        }
    }
    let order: Vec<String> = maxed.iter().take(3).map(|c| c.to_string()).collect();
    format!("{first3} · {}", order.join(">"))
}

/// Expand a skill key ("QEW · Q>E>W") into the usual 18-level order:
/// the first three levels as recorded, R at 6/11/16, otherwise the highest
/// priority skill that can still be levelled (rank cap = ceil(level / 2), max 5).
pub fn skill_sequence(key: &str) -> Vec<char> {
    let first: Vec<char> = key.chars().take_while(|c| c.is_ascii_alphabetic()).take(3).collect();
    let mut order: Vec<char> = key
        .rsplit(' ')
        .next()
        .unwrap_or("")
        .split('>')
        .filter_map(|s| s.chars().next())
        .filter(|c| matches!(c, 'Q' | 'W' | 'E'))
        .collect();
    for c in ['Q', 'W', 'E'] {
        if !order.contains(&c) {
            order.push(c);
        }
    }
    let idx = |c: char| match c {
        'Q' => 0,
        'W' => 1,
        'E' => 2,
        _ => 3,
    };
    let mut rank = [0u32; 4];
    let mut out = Vec::with_capacity(18);
    for lvl in 1..=18u32 {
        let cap = lvl.div_ceil(2).min(5);
        let pick = if matches!(lvl, 6 | 11 | 16) {
            'R'
        } else if let Some(&c) = first.get(lvl as usize - 1).filter(|c| rank[idx(**c)] < cap && **c != 'R') {
            c
        } else {
            order.iter().copied().find(|&c| rank[idx(c)] < cap).unwrap_or(order[0])
        };
        rank[idx(pick)] += 1;
        out.push(pick);
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn skill_sequence_follows_max_order() {
        let s: String = super::skill_sequence("QWE \u{b7} Q>E>W").into_iter().collect();
        assert_eq!(s, "QWEQQRQEQEREEWWRWW");
        assert_eq!(s.chars().filter(|&c| c == 'R').count(), 3);
    }
}

pub fn top<K: Eq + Hash + Clone>(m: HashMap<K, (u32, u32)>, n: usize, min_games: u32) -> Vec<Opt<K>> {
    let mut v: Vec<_> = m
        .into_iter()
        .filter(|(_, (g, _))| *g >= min_games)
        .map(|(k, (games, wins))| Opt { v: k, games, wins })
        .collect();
    v.sort_by(|a, b| b.games.cmp(&a.games).then(b.wins.cmp(&a.wins)));
    v.truncate(n);
    v
}

/// Aggregate records from the given patches (newest first). The file's
/// `patch` label is e.g. "16.23" or "16.23+16.22" when mixed.
pub fn aggregate(recs: &[Rec], patches: &[String], platform: &str) -> BuildsFile {
    #[derive(Default)]
    struct Acc {
        games: u32,
        wins: u32,
        core: HashMap<Vec<u32>, (u32, u32)>,
        boots: HashMap<u32, (u32, u32)>,
        starters: HashMap<Vec<u32>, (u32, u32)>,
        runes: HashMap<Vec<u32>, (u32, u32)>,
        skills: HashMap<String, (u32, u32)>,
        spells: HashMap<Vec<u32>, (u32, u32)>,
        items: HashMap<u32, (u32, u32)>,
    }
    fn bump<K: Eq + Hash>(m: &mut HashMap<K, (u32, u32)>, k: K, win: bool) {
        let e = m.entry(k).or_default();
        e.0 += 1;
        e.1 += win as u32;
    }

    let mut acc: HashMap<(String, String), Acc> = HashMap::new();
    let mut ids = std::collections::HashSet::new();
    for r in recs.iter().filter(|r| patches.contains(&r.patch) && !r.pos.is_empty()) {
        ids.insert(&r.id);
        let a = acc.entry((r.champ.clone(), r.pos.clone())).or_default();
        a.games += 1;
        a.wins += r.win as u32;
        if r.core.len() >= 2 {
            bump(&mut a.core, r.core.clone(), r.win);
        }
        for &i in &r.core {
            bump(&mut a.items, i, r.win);
        }
        if let Some(b) = r.boots {
            bump(&mut a.boots, b, r.win);
        }
        if !r.starters.is_empty() {
            bump(&mut a.starters, r.starters.clone(), r.win);
        }
        if r.runes.len() == 8 {
            bump(&mut a.runes, r.runes.clone(), r.win);
        }
        if r.skills.len() >= 9 {
            bump(&mut a.skills, skill_key(&r.skills), r.win);
        }
        bump(&mut a.spells, r.spells.clone(), r.win);
    }

    let mut out = BuildsFile {
        patch: patches.join("+"),
        platform: platform.into(),
        matches: ids.len() as u32,
        generated_at: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs()),
        champions: HashMap::new(),
    };
    for ((champ, pos), a) in acc {
        // Ignore off-role noise.
        if a.games < 3 {
            continue;
        }
        let rb = RoleBuild {
            games: a.games,
            wins: a.wins,
            core: top(a.core, 3, 1),
            boots: top(a.boots, 2, 1),
            starters: top(a.starters, 2, 1),
            runes: top(a.runes, 2, 1),
            skills: top(a.skills, 2, 1),
            spells: top(a.spells, 2, 1),
            items: top(a.items, 8, 1),
        };
        out.champions.entry(champ).or_default().insert(pos, rb);
    }
    out
}
