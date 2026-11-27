//! Polls the Live Client Data API (https://127.0.0.1:2999), which the game
//! client exposes locally while you are in a match. No API key required.

use serde::Deserialize;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const URL: &str = "https://127.0.0.1:2999/liveclientdata/allgamedata";

#[derive(Deserialize, Default, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct AllGameData {
    pub active_player: ActivePlayer,
    pub all_players: Vec<Player>,
    pub game_data: GameData,
    pub events: Events,
}

#[derive(Deserialize, Default, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct ActivePlayer {
    pub riot_id: String,
    pub summoner_name: String,
    pub level: u32,
    pub current_gold: f64,
}

#[derive(Deserialize, Default, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct Player {
    pub champion_name: String,
    pub raw_champion_name: String,
    pub riot_id: String,
    pub summoner_name: String,
    pub is_bot: bool,
    pub is_dead: bool,
    pub respawn_timer: f64,
    pub level: u32,
    pub position: String,
    pub team: String,
    pub items: Vec<Item>,
    pub scores: Scores,
    pub summoner_spells: SummonerSpells,
}

#[derive(Deserialize, Default, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct Item {
    #[serde(rename = "itemID")]
    pub item_id: u32,
    pub display_name: String,
    pub count: u32,
    pub slot: u32,
}

#[derive(Deserialize, Default, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct Scores {
    pub kills: u32,
    pub deaths: u32,
    pub assists: u32,
    pub creep_score: u32,
    pub ward_score: f64,
}

#[derive(Deserialize, Default, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct SummonerSpells {
    pub summoner_spell_one: Spell,
    pub summoner_spell_two: Spell,
}

#[derive(Deserialize, Default, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct Spell {
    pub display_name: String,
}

#[derive(Deserialize, Default, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct GameData {
    pub game_mode: String,
    pub game_time: f64,
    pub map_number: u32,
}

#[derive(Deserialize, Default, Clone, Debug)]
#[serde(default)]
pub struct Events {
    #[serde(rename = "Events")]
    pub events: Vec<serde_json::Value>,
}

impl AllGameData {
    pub fn me(&self) -> Option<&Player> {
        let id = &self.active_player.riot_id;
        let name = &self.active_player.summoner_name;
        self.all_players.iter().find(|p| {
            (!id.is_empty() && &p.riot_id == id) || (!name.is_empty() && &p.summoner_name == name)
        })
    }

    /// Enemy with the same position as me (falls back to nothing if positions are blank).
    pub fn lane_opponent(&self) -> Option<&Player> {
        let me = self.me()?;
        if me.position.is_empty() {
            return None;
        }
        self.all_players
            .iter()
            .find(|p| p.team != me.team && p.position == me.position)
    }
}

impl Player {
    /// Internal champion key, e.g. "MonkeyKing" from "game_character_displayname_MonkeyKing".
    pub fn raw_key(&self) -> &str {
        self.raw_champion_name
            .strip_prefix("game_character_displayname_")
            .unwrap_or(&self.raw_champion_name)
    }
}

pub type Shared = Arc<Mutex<Option<AllGameData>>>;

/// Background poller. Fast (1s) while in game, slow (3s) while idle.
pub fn spawn(shared: Shared, ctx: eframe::egui::Context) {
    std::thread::Builder::new()
        .name("live-poll".into())
        .spawn(move || {
            let agent = crate::net::local_agent();
            // Debug: LOLC_MOCK=path\to\allgamedata.json replays a saved game.
            let mock = std::env::var_os("LOLC_MOCK");
            loop {
                let fetched = match &mock {
                    Some(p) => std::fs::read(p).ok().and_then(|b| serde_json::from_slice(&b).ok()),
                    None => agent.get(URL).call().ok().and_then(|r| r.into_json::<AllGameData>().ok()),
                };
                let result = fetched
                    // During loading screen the API answers but has no players yet.
                    .filter(|d| !d.all_players.is_empty());
                let in_game = result.is_some();
                let changed = {
                    let mut g = shared.lock().unwrap();
                    let changed = g.is_some() || in_game;
                    *g = result;
                    changed
                };
                if changed {
                    ctx.request_repaint();
                }
                std::thread::sleep(Duration::from_secs(if in_game { 1 } else { 3 }));
            }
        })
        .expect("spawn live thread");
}
