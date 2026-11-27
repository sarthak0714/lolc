# Setup guide

You'll set up four things, in this order:

1. [Riot API key](#1-riot-api-key): lets the crawler download games
2. [MongoDB Atlas](#2-mongodb-atlas): stores games and builds (the free tier is enough)
3. [Crawler server](#3-crawler-server): Docker / Portainer (or systemd) on any always-on machine
4. [Desktop app](#4-desktop-app): on your gaming PC

Then: [monitoring](#5-monitoring-the-crawler), [routine upkeep](#6-routine-upkeep), [settings reference](#settings-reference) and [troubleshooting](#troubleshooting).

---

## 1. Riot API key

1. Sign in at <https://developer.riotgames.com>.
2. Copy the **Development API Key** (`RGAPI-xxxxxxxx-...`).
   - It **expires every 24 hours**. A newly generated key can take a minute or two to start working.
   - To avoid renewing it daily, register a product on the portal and apply for a **Personal API Key**. They're free and don't expire.
3. Pick the server (platform) to collect games from:

   `na1 euw1 eun1 kr jp1 br1 la1 la2 oc1 tr1 ru me1 sg2 tw2 vn2`

## 2. MongoDB Atlas

1. Create a free account at <https://www.mongodb.com/atlas> and a free **M0** cluster.
2. **Database Access** → add two users:

   | User | Role | Used by |
   |---|---|---|
   | e.g. `lolc_writer` | **readWrite** on database `lolc` | the crawler server |
   | e.g. `lolc_reader` | **read** on database `lolc` | desktop apps you hand out |

   Don't give clients the writer login: anyone with the app could change your data.
3. **Network Access** → add your server's IP. Desktop clients connect from changing IPs, so they need `0.0.0.0/0`. The read-only user is what protects the data then.
4. **Connect** → *Drivers* → copy the `mongodb+srv://...` string and put each user's name and password into it.

You don't need to create the database or collections yourself. The crawler creates `lolc.matches`, `lolc.builds` and `lolc.meta`, plus the TTL index, on first run.

## 3. Crawler server

The crawler runs as one long-lived process. It crawls, waits `LOLC_EVERY_HOURS`, and repeats. It needs no public port, since clients read from MongoDB.

### Option A: Docker / Docker Compose

On the server, in a copy of this repo:

```bash
cp deploy/.env.example deploy/.env
nano deploy/.env          # set RIOT_API_KEY, RIOT_PLATFORM, MONGO_URI (the writer user)
docker compose -f deploy/docker-compose.yml up -d --build
```

The first build compiles Rust and takes a few minutes. After that, check it's running:

```bash
docker exec lolc-crawl lolc-crawl status
```

### Option B: Portainer

1. **Stacks → Add stack**, name it `lolc`, choose **Repository**:
   - Repository URL: `https://github.com/sarthak0714/lolc`, reference `refs/heads/main`
   - Compose path: `deploy/docker-compose.yml`
   - Private repo: enable **Authentication** (GitHub username + a personal access token)
2. **Environment variables → Add** at least `RIOT_API_KEY`, `RIOT_PLATFORM` and `MONGO_URI` (writer user). Any other [setting](#settings-reference) works too.
3. **Deploy the stack.** The first build compiles Rust (5–10 min).
4. Updates: open the stack → **Pull and redeploy** (or enable **GitOps updates**).

Changing a variable (e.g. a new dev key) means **Update the stack** so the container restarts. To swap keys without a restart, use a file instead: create `/opt/lolc/.env` on the host and add the variable `LOLC_ENV_PATH` = `/opt/lolc/.env`. Values in the file win over stack variables.

### Option C: systemd (no Docker)

```bash
sudo apt install -y build-essential pkg-config libssl-dev
curl https://sh.rustup.rs -sSf | sh          # if Rust isn't installed
sudo ./deploy/install.sh                     # builds, installs to /opt/lolc, starts the service
sudo nano /opt/lolc/.env                     # set RIOT_API_KEY, RIOT_PLATFORM, MONGO_URI
sudo systemctl restart lolc-crawl
```

Logs: `journalctl -u lolc-crawl -f`. Dashboard: `LOLC_ENV_FILE=/opt/lolc/.env /opt/lolc/lolc-crawl tui`.

### Bringing in games you already have

If you crawled on your PC before the MongoDB setup, run this on that PC with `MONGO_URI` (the writer user) in its `.env`:

```powershell
.\target\release\lolc-crawl.exe import
```

It loads `%LOCALAPPDATA%\lolc\matches.jsonl` into MongoDB (games already stored are skipped) and rebuilds the builds.

## 4. Desktop app

### Build

Install Rust from <https://rustup.rs> (with the "Desktop development with C++" Visual Studio Build Tools when prompted), then:

```powershell
cd D:\code\lolc
cargo build --release
```

This produces `target\release\lolc.exe`. On an older Rust (1.87), either run `rustup update` first, or run `cargo update` once with `$env:CARGO_RESOLVER_INCOMPATIBLE_RUST_VERSIONS='fallback'` set.

### Configure

Create a `.env` file in the project folder, or next to `lolc.exe` if you copy it elsewhere:

```
MONGO_URI=mongodb+srv://lolc_reader:password@cluster0.xxxxx.mongodb.net/
```

That's all the app needs. It finds the League client automatically on any drive, through `C:\ProgramData\Riot Games\RiotClientInstalls.json`. If that ever fails, add `LEAGUE_DIR=D:\path\to\League of Legends`.

### Run

Start `target\release\lolc.exe` and drag it to your second monitor.

- The sidebar's **Client / Game / Sync** lights show what's connected. Hover a light for details.
- **Builds → Refresh** pulls the latest builds now. Otherwise the app checks every 10 minutes.
- **A- / A+** in the sidebar change the text size. Click the % to return to automatic, which is bigger on large monitors.
- **Pin** keeps the window on top.

## 5. Monitoring the crawler

| What | Command |
|---|---|
| Live dashboard (progress, ETA, rate use, stored games, errors, log) | `docker exec -it lolc-crawl lolc-crawl tui` (**q** quit, **r** crawl now) |
| One-shot status | `docker exec lolc-crawl lolc-crawl status` |
| Start a crawl now | `docker exec lolc-crawl lolc-crawl run-now` |
| Raw log | `docker logs -f lolc-crawl` |

- **Portainer:** Containers → `lolc-crawl` → **Console**, pick `/bin/bash` → **Connect**, then type `lolc-crawl tui`.
- **From Atlas:** the crawler writes its status to `lolc.meta` (`_id: "crawler"`) every minute.
- **From another machine:** uncomment `ports` in `deploy/docker-compose.yml`, set `LOLC_TOKEN` in the server's `.env` and the same value in your local `.env`, then run `lolc-crawl tui --url http://<server>:8787`.

The container's health check runs `lolc-crawl status`, so Docker and Portainer show the container as unhealthy if the crawler service stops responding.

## 6. Routine upkeep

- **Dev key expired** (the dashboard shows `HTTP 401/403: Riot API key rejected`): regenerate the key, put it in the server's `.env` and save. **No restart needed.** The crawler re-reads `.env` before every crawl and retries every 10 minutes after a key error. Use `run-now` to skip the wait.
- **New patch:** nothing to do. New games are tagged with the new patch, the previous patch fills in until there are 150 games, and old games expire through the TTL.
- **Storage:** about 1–2 KB per game. With the defaults (14-day TTL, 150 000-game cap) you stay well under the free tier's 512 MB. You can check the size in Atlas → Collections.
- **Updating the crawler:** `git pull`, then `docker compose -f deploy/docker-compose.yml up -d --build` (or re-run `deploy/install.sh`).

## Settings reference

All settings go in `.env` as `NAME=value`. The crawler re-reads `.env` before each crawl, and the desktop app re-reads it on each sync.

### Crawler (server)

| Setting | Default | What it does |
|---|---|---|
| `RIOT_API_KEY` | — (required) | Riot API key |
| `RIOT_PLATFORM` | `euw1` | Server to crawl |
| `MONGO_URI` (or `MONGODB_URI`) | — (required) | MongoDB connection string, writer user |
| `MONGODB_DB` | `lolc` | Database name |
| `LOLC_PLAYERS` | `200` | Top ladder players per crawl |
| `LOLC_MATCHES` | `20` | Recent ranked games per player |
| `LOLC_EVERY_HOURS` | `3` | Hours between crawls (minimum 10 min) |
| `LOLC_RATE_PCT` | `90` | % of Riot's rate limit to use (10–100) |
| `LOLC_TTL_DAYS` | `14` | Days each game is kept |
| `LOLC_MAX_MATCHES` | `150000` | Hard cap on stored games (`0` = off) |
| `LOLC_PORT` / `LOLC_BIND` | `8787` / `0.0.0.0` | Status API used by `tui` / `status` / `run-now` |
| `LOLC_TOKEN` | off | If set, the status API requires `Authorization: Bearer <token>` |
| `LOLC_DATA_DIR` | `/data` in Docker | Cache for champion and item names |

### Desktop app

| Setting | Default | What it does |
|---|---|---|
| `MONGO_URI` (or `MONGODB_URI`) | — | MongoDB connection string, read-only user |
| `MONGODB_DB` | `lolc` | Database name |
| `LEAGUE_DIR` | auto | League install folder, if auto-detection fails |
| `LOLC_DATA_DIR` | `%LOCALAPPDATA%\lolc` | Local cache folder |

### CLI

```
lolc-crawl                one crawl, then exit
lolc-crawl server         crawl on a timer (what Docker runs)
lolc-crawl tui            live dashboard          [--url http://host:8787]
lolc-crawl status         one-shot status          [--url ...]
lolc-crawl run-now        start a crawl now        [--url ...]
lolc-crawl import [file]  load an old matches.jsonl into MongoDB
crawl flags: --platform euw1 --players 60 --matches 10 --key RGAPI-...
server flags: --port 8787 --bind 0.0.0.0 --every 3
```

## Troubleshooting

| Symptom | Fix |
|---|---|
| `Riot API key rejected` / `Unknown apikey` | The key expired, or was regenerated after you copied it. A brand-new key can need a minute to activate. Paste the current one into `.env`. |
| `MongoDB connect: ... authentication failed` | Wrong user or password in the URI. URL-encode special characters in the password (`@` → `%40`, `:` → `%3A`). |
| `MongoDB connect: ... server selection timeout` | Your IP isn't allowed in Atlas → Network Access. |
| `not authorized ... to execute command insert` | The crawler is using the read-only user; it needs **readWrite**. |
| Desktop **Sync** light is red | Hover it for the exact error. The app keeps using its last downloaded builds meanwhile. |
| "No games recorded for X" | Not enough games for that champion or role yet. It fills in as the crawler runs. |
| Champ select page stays empty | The **Client** light should be green. If not, set `LEAGUE_DIR` to your League install folder. |
| `lolc-crawl tui` says "can't reach" | Run it inside the container (`docker exec -it lolc-crawl ...`), or publish the port and pass `--url`. |
| Text is too small or too big | Use **A- / A+** in the sidebar. |
