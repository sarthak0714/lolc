# lolc

A lightweight League of Legends companion for your second monitor. It shows your live game, champ-select builds and patch changes in a native Rust app, using about 120 MB of RAM. The build data comes from your own crawler and database instead of a third-party site.

> **Setting it up?** See **[SETUP.md](SETUP.md)** for step-by-step instructions for the Riot key, MongoDB, the server and the desktop app.

---

## Features

**Desktop app** (`lolc.exe`)
- **Live game:** CS, CS/min and pace against your target, gold, KDA and items. Lane-opponent diffs for CS, item gold and level. A full scoreboard with death timers.
- **Champ select:** the build for whatever you're hovering or have locked in, for your assigned role. Also both teams, bans, and patch changes for every champion in the draft.
- **Builds:** a tier list (S/A/B/C) with win rate, pick rate and core build per champion, sortable and filterable by role. Each champion page shows runes, summoner spells, a level 1–18 skill-order grid, starting items, core builds with win rates, boots and other items.
- **Patch notes:** the latest patch split into one entry per champion or item, with old → new values highlighted.
- **Hands-off:** it switches to Draft in champ select and Live when the game loads. It also remembers window size, text size and settings, keeps working offline with cached data, and has a pin-on-top mode for a second monitor.

**Crawler** (`lolc-crawl`, runs in Docker on your server)
- Collects high-elo ranked games (Challenger, then Grandmaster, then Master) from the Riot API for one region.
- Uses at most **90%** of your API key's rate limit. It reads Riot's real limits from the response headers, so a higher-limit key is picked up automatically.
- Stores every game in MongoDB and aggregates builds inside the database.
- Includes a terminal dashboard (`lolc-crawl tui`) with progress, ETA, rate usage, errors and the log.

## How it works

```
                        ┌──────────────────────────── your server (Docker) ──┐
 Riot API ─────────────►│  lolc-crawl server                                │
 (league-v4, match-v5)  │    crawl every N hours, ≤90% of rate limit        │
                        │    lolc-crawl tui  ◄── docker exec / Portainer    │
                        └───────────────┬───────────────────────────────────┘
                                        │ writes games, aggregates builds
                                        ▼
                              MongoDB Atlas  (database `lolc`)
                                matches · builds · meta
                                        │ reads builds (read-only user)
                                        ▼
 League client (LCU) ──► ┌──────────────────────────── your PC ─────────────┐
 Live game API :2999 ──► │  lolc.exe  (egui, second monitor)                 │
 Data Dragon, patch notes│    Live · Draft · Builds · Patch                  │
                         └──────────────────────────────────────────────────┘
```

### Data sources

| Source | Needs | Used for |
|---|---|---|
| Live Client Data API (`127.0.0.1:2999`) | Nothing, the game serves it locally | Everything on the Live page |
| League Client API (LCU), via the client's `lockfile` | Nothing, the client serves it locally | Champ select |
| Data Dragon | Nothing | Champion, item, rune and spell names and icons |
| leagueoflegends.com patch notes | Nothing (read from the website; there's no official API) | Patch notes |
| Riot API (league-v4, match-v5 + timeline) | Riot API key | The crawler only |
| MongoDB Atlas (free tier works) | Connection string | Stores games and builds |

The desktop app only reads Riot's local APIs, which expose what the game already shows you. It never reads game memory.

### Data model

Database `lolc`, three collections, all plain queryable documents:

| Collection | One document per | Fields |
|---|---|---|
| `matches` | crawled game | `_id` (match id), `patch`, `platform`, `crawled_at`, `expires_at`, `players[]` with `champ`, `pos`, `win`, `core`, `boots`, `starters`, `runes`, `skills`, `skill_key`, `spells` |
| `builds` | champion + role, e.g. `Ahri:MIDDLE` | `games`, `wins`, `win_rate`, `pick_rate`, plus `core` / `boots` / `starters` / `runes` / `skills` / `spells` / `items` as `[{v, games, wins}]` |
| `meta` | `builds`, `crawler` | current patch and totals; live crawler status |

- **Retention:** a TTL index deletes each game `LOLC_TTL_DAYS` after it was crawled (default 14, about one patch), so the stats always reflect recent games. A hard cap (`LOLC_MAX_MATCHES`) keeps the database within Atlas' free 512 MB.
- **Patch day:** until the new patch has 150 games, the previous patch is mixed in, shown as e.g. `16.24+16.23`.
- **Freshness:** builds are re-aggregated every 250 new games during a crawl, and again at the end.
- **Tiers:** win rate is adjusted for sample size, so a 5-0 champion doesn't top the list. Under 20 games can't be S tier, and under 10 can't be above B.

## Project layout

```
src/
  main.rs          desktop app shell: sidebar, pages, settings, auto page switching
  ui/              theme (Segoe UI, black/grey), widgets, pages: live, draft, builds, patch
  live.rs          Live Client Data API poller
  lcu.rs           League client (champ select) poller
  ddragon.rs       Data Dragon static data, cached per patch
  patch.rs         patch-notes reader / parser
  builds.rs        build stats types, skill-order logic
  store.rs         MongoDB schema, TTL, aggregation pipelines
  sync.rs          desktop: pulls builds from MongoDB
  crawl.rs         crawler + rate limiter
  server.rs        crawler service (timer, status API)
  progress.rs      crawler progress / log state
  tui.rs           terminal dashboard
  bin/lolc-crawl.rs
deploy/            Dockerfile, docker-compose.yml, .env.example, systemd unit + installer
tests/             network smoke tests, sample game / champ-select data
```

**Built with:** Rust · [egui/eframe](https://github.com/emilk/egui) (OpenGL) · [ratatui](https://ratatui.rs) · [mongodb](https://crates.io/crates/mongodb) (sync driver) · ureq

## Development

```powershell
cargo build --release                       # lolc.exe + lolc-crawl.exe
cargo test --release --lib                  # unit tests (offline)
cargo test --release --lib store -- --ignored --nocapture   # MongoDB round trip on database `lolc_test`
cargo test --release --test smoke -- --ignored --nocapture  # Data Dragon, patch notes, League client
```

Server-only build (no GUI libraries): `cargo build --release --no-default-features --bin lolc-crawl`.

Debug settings for the desktop app: `LOLC_MOCK=tests/fixtures/allgamedata.json` replays a game, `LOLC_MOCK_CS=tests/fixtures/champselect.json` replays a champ select, `LOLC_PAGE=builds|patch|draft|live` and `LOLC_BROWSE=Ahri` open a page, `LOLC_SIZE=620x1000` sets the window size, and `LOLC_SHOT=out.png` saves a screenshot after 6 s and exits.

## Notes

- Not affiliated with or endorsed by Riot Games. League of Legends and Riot Games are trademarks of Riot Games, Inc.
- A **development** API key is for personal use. If you hand the app to other people, register the product on the Riot developer portal to get a personal or production key.
