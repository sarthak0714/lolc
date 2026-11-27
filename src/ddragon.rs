//! Data Dragon: Riot's public static data CDN (no API key).
//! Files are cached on disk per patch version so startup is cheap.

use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;

const CDN: &str = "https://ddragon.leagueoflegends.com";

#[derive(Clone, Debug)]
pub struct Champion {
    pub id: String, // "MonkeyKing"
    pub name: String, // "Wukong"
}

#[derive(Clone, Debug, Default)]
pub struct ItemInfo {
    pub name: String,
    pub gold_total: u32,
    pub purchasable: bool,
    pub tags: Vec<String>,
    pub builds_into: bool,
    pub on_sr: bool,
}

impl ItemInfo {
    pub fn is_boots(&self) -> bool {
        self.tags.iter().any(|t| t == "Boots") && self.gold_total > 300
    }
    pub fn is_legendary(&self) -> bool {
        self.on_sr
            && self.purchasable
            && !self.builds_into
            && self.gold_total >= 2000
            && !self.is_boots()
            && !self.tags.iter().any(|t| t == "Consumable" || t == "Trinket")
    }
}

#[derive(Clone, Debug)]
pub struct Rune {
    pub name: String,
    pub icon: String,
}

#[derive(Clone, Debug, Default)]
pub struct Static {
    pub version: String,
    /// numeric champion key (as string, e.g. "62") -> champion
    pub champs_by_key: HashMap<String, Champion>,
    pub items: HashMap<u32, ItemInfo>,
    pub runes: HashMap<u32, Rune>,
    /// numeric spell key -> (name, ddragon id for icon)
    pub spells: HashMap<u32, (String, String)>,
}

impl Static {
    pub fn champ_icon(&self, id: &str) -> String {
        format!("{CDN}/cdn/{}/img/champion/{id}.png", self.version)
    }
    pub fn item_icon(&self, id: u32) -> String {
        format!("{CDN}/cdn/{}/img/item/{id}.png", self.version)
    }
    pub fn rune_icon(&self, id: u32) -> Option<String> {
        self.runes.get(&id).map(|r| format!("{CDN}/cdn/img/{}", r.icon))
    }
    pub fn spell_icon(&self, key: u32) -> Option<String> {
        self.spells
            .get(&key)
            .map(|(_, id)| format!("{CDN}/cdn/{}/img/spell/{id}.png", self.version))
    }
    pub fn item_name(&self, id: u32) -> String {
        self.items.get(&id).map(|i| i.name.clone()).unwrap_or_else(|| id.to_string())
    }
    pub fn rune_name(&self, id: u32) -> String {
        self.runes.get(&id).map(|r| r.name.clone()).unwrap_or_else(|| id.to_string())
    }
    /// Champion from its numeric key (as used by the LCU / match API).
    pub fn champ_by_num(&self, key: u32) -> Option<&Champion> {
        self.champs_by_key.get(&key.to_string())
    }
    pub fn champ_name(&self, id: &str) -> String {
        self.champs_by_key
            .values()
            .find(|c| c.id == id)
            .map_or_else(|| id.to_string(), |c| c.name.clone())
    }
    /// Resolve a live-game player to a Data Dragon champion id.
    pub fn resolve_champ(&self, display_name: &str, raw_key: &str) -> Option<String> {
        self.champs_by_key
            .values()
            .find(|c| c.id.eq_ignore_ascii_case(raw_key) || c.name == display_name)
            .map(|c| c.id.clone())
    }
    /// Total gold value of a list of item ids (for item-gold diff).
    pub fn items_value(&self, ids: impl IntoIterator<Item = (u32, u32)>) -> u32 {
        ids.into_iter()
            .map(|(id, count)| self.items.get(&id).map_or(0, |i| i.gold_total) * count.max(1))
            .sum()
    }
}

fn get_json(agent: &ureq::Agent, url: &str, cache: &PathBuf) -> Result<Value, String> {
    if let Ok(bytes) = std::fs::read(cache) {
        if let Ok(v) = serde_json::from_slice(&bytes) {
            return Ok(v);
        }
    }
    let v: Value = agent
        .get(url)
        .call()
        .map_err(|e| format!("{url}: {e}"))?
        .into_json()
        .map_err(|e| format!("{url}: {e}"))?;
    if let Some(dir) = cache.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(cache, serde_json::to_vec(&v).unwrap_or_default());
    Ok(v)
}

pub fn latest_version(agent: &ureq::Agent) -> Result<String, String> {
    let v: Vec<String> = agent
        .get(&format!("{CDN}/api/versions.json"))
        .call()
        .map_err(|e| e.to_string())?
        .into_json()
        .map_err(|e| e.to_string())?;
    v.into_iter().next().ok_or_else(|| "no versions".into())
}

/// Newest version already cached on disk (for offline starts).
fn cached_version() -> Option<String> {
    let dir = crate::net::data_dir().join("ddragon");
    let key = |v: &str| v.split('.').map(|x| x.parse::<u32>().unwrap_or(0)).collect::<Vec<_>>();
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| e.path().join("item.json").is_file())
        .filter_map(|e| e.file_name().into_string().ok())
        .max_by_key(|v| key(v))
}

pub fn load(agent: &ureq::Agent) -> Result<Static, String> {
    let version = match latest_version(agent) {
        Ok(v) => v,
        Err(e) => cached_version().ok_or_else(|| format!("offline and nothing cached yet ({e})"))?,
    };
    let dir = crate::net::data_dir().join("ddragon").join(&version);
    let base = format!("{CDN}/cdn/{version}/data/en_US");

    let champs = get_json(agent, &format!("{base}/champion.json"), &dir.join("champion.json"))?;
    let items = get_json(agent, &format!("{base}/item.json"), &dir.join("item.json"))?;
    let runes = get_json(agent, &format!("{base}/runesReforged.json"), &dir.join("runes.json"))?;
    let spells = get_json(agent, &format!("{base}/summoner.json"), &dir.join("summoner.json"))?;

    let mut s = Static { version, ..Default::default() };

    if let Some(obj) = champs["data"].as_object() {
        for c in obj.values() {
            let key = c["key"].as_str().unwrap_or_default().to_string();
            s.champs_by_key.insert(
                key,
                Champion {
                    id: c["id"].as_str().unwrap_or_default().into(),
                    name: c["name"].as_str().unwrap_or_default().into(),
                },
            );
        }
    }

    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct Gold {
        total: u32,
        purchasable: bool,
    }
    if let Some(obj) = items["data"].as_object() {
        for (id, it) in obj {
            let Ok(id) = id.parse::<u32>() else { continue };
            let gold: Gold = serde_json::from_value(it["gold"].clone()).unwrap_or_default();
            s.items.insert(
                id,
                ItemInfo {
                    name: it["name"].as_str().unwrap_or_default().into(),
                    gold_total: gold.total,
                    purchasable: gold.purchasable,
                    tags: serde_json::from_value(it["tags"].clone()).unwrap_or_default(),
                    builds_into: it["into"].as_array().is_some_and(|a| !a.is_empty()),
                    on_sr: it["maps"]["11"].as_bool().unwrap_or(false),
                },
            );
        }
    }

    if let Some(trees) = runes.as_array() {
        for tree in trees {
            let tid = tree["id"].as_u64().unwrap_or(0) as u32;
            s.runes.insert(
                tid,
                Rune {
                    name: tree["name"].as_str().unwrap_or_default().into(),
                    icon: tree["icon"].as_str().unwrap_or_default().into(),
                },
            );
            for slot in tree["slots"].as_array().into_iter().flatten() {
                for r in slot["runes"].as_array().into_iter().flatten() {
                    s.runes.insert(
                        r["id"].as_u64().unwrap_or(0) as u32,
                        Rune {
                            name: r["name"].as_str().unwrap_or_default().into(),
                            icon: r["icon"].as_str().unwrap_or_default().into(),
                        },
                    );
                }
            }
        }
    }

    if let Some(obj) = spells["data"].as_object() {
        for sp in obj.values() {
            if let Ok(k) = sp["key"].as_str().unwrap_or_default().parse::<u32>() {
                s.spells.insert(
                    k,
                    (
                        sp["name"].as_str().unwrap_or_default().into(),
                        sp["id"].as_str().unwrap_or_default().into(),
                    ),
                );
            }
        }
    }

    Ok(s)
}
