//! `lolc-crawl server`: one long-running process (Docker / Portainer).
//!
//! * crawls every N hours (default 3) into MongoDB and rebuilds the builds
//!   collection there (clients read it straight from MongoDB)
//! * small HTTP API for `lolc-crawl tui` / `status` / `run-now`:
//!     GET  /status        JSON progress snapshot (phase, rate use, log, errors)
//!     POST /run           start a crawl now (skips the wait)
//! * re-reads .env before every crawl, so a new RIOT_API_KEY applies
//!   without a restart
//! * optional LOLC_TOKEN: when set, requests need `Authorization: Bearer <token>`
//!
//! Std-only HTTP on purpose: a handful of routes don't need a framework.

use crate::crawl::{self, Config};
use crate::progress::{self, now};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// Lets POST /run wake the crawler from its sleep.
#[derive(Default)]
pub struct Wake {
    flag: Mutex<bool>,
    cv: Condvar,
}

impl Wake {
    fn trigger(&self) {
        *self.flag.lock().unwrap() = true;
        self.cv.notify_all();
    }
    /// Sleep up to `d`, returning early if triggered.
    fn sleep(&self, d: Duration) {
        let guard = self.flag.lock().unwrap();
        let (mut g, _) = self.cv.wait_timeout_while(guard, d, |woken| !*woken).unwrap();
        *g = false;
    }
}

pub fn run(args: &[String]) -> Result<(), String> {
    use crate::net::setting;
    let mut port: u16 = setting("LOLC_PORT").and_then(|v| v.parse().ok()).unwrap_or(8787);
    let mut bind = setting("LOLC_BIND").unwrap_or_else(|| "0.0.0.0".into());
    let mut every: f64 = setting("LOLC_EVERY_HOURS").and_then(|v| v.parse().ok()).unwrap_or(3.0);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--port" => port = it.next().and_then(|v| v.parse().ok()).ok_or("--port needs a number")?,
            "--bind" => bind = it.next().cloned().ok_or("--bind needs an address")?,
            "--every" => every = it.next().and_then(|v| v.parse().ok()).ok_or("--every needs hours")?,
            _ => {}
        }
    }
    // Validate flags + key once up front so mistakes fail fast.
    let crawl_args = args.to_vec();
    let cfg = Config::load(&crawl_args, (200, 20))?;
    progress::with(|s| {
        s.platform = cfg.platform.clone();
        s.ttl_days = crate::store::ttl_days();
    });
    // MongoDB is the backend: fail fast if it's missing or unreachable.
    let uri = crate::store::uri().ok_or("MONGO_URI (or MONGODB_URI) is not set in .env")?;
    progress::log(format!("[db] MongoDB: {}", crate::store::redact(&uri)));
    let store = crate::store::Store::connect(&uri)?;
    store.ensure_indexes()?;
    if let Ok(Some(b)) = store.get_builds() {
        let stored = store.count_all().unwrap_or(0);
        progress::with(|s| {
            s.patch = b.patch.clone();
            s.builds_matches = b.matches;
            s.builds_champions = b.champions.len();
            s.stored_games = stored;
            s.db = "ok".into();
        });
        progress::log(format!("[db] {stored} games stored, builds cover {} games", b.matches));
    }
    drop(store);

    let wake = Arc::new(Wake::default());

    // Crawl loop.
    {
        let wake = wake.clone();
        let interval = Duration::from_secs_f64((every * 3600.0).max(600.0));
        std::thread::Builder::new()
            .name("crawler".into())
            .spawn(move || loop {
                progress::with(|s| {
                    s.crawling = true;
                    s.run_started = now();
                    s.runs += 1;
                });
                // Reload settings each run: picks up a new key from .env.
                let result = Config::load(&crawl_args, (200, 20)).and_then(|c| crawl::crawl_once(&c));
                // After a key error, retry sooner so a fixed key is picked up quickly.
                let wait = match &result {
                    Err(e) if e.contains("API key") => Duration::from_secs(600).min(interval),
                    _ => interval,
                };
                progress::with(|s| {
                    s.crawling = false;
                    s.last_finish = now();
                    s.next_run = now() + wait.as_secs();
                });
                match &result {
                    Ok(sum) => {
                        progress::log(format!("[crawl] done: {sum}"));
                        progress::with(|s| s.last_ok = Some(sum.to_string()));
                        progress::phase("Sleeping", 0);
                    }
                    Err(e) => {
                        progress::error(format!("[crawl] failed: {e}"));
                        progress::phase("Error", 0);
                    }
                }
                wake.sleep(wait);
            })
            .map_err(|e| e.to_string())?;
    }

    // Keep rate gauges fresh, and mirror status into MongoDB every minute.
    std::thread::Builder::new()
        .name("ticker".into())
        .spawn(|| {
            let mut last_db = 0u64;
            loop {
                crawl::publish_rate();
                if now() - last_db >= 60 {
                    last_db = now();
                    if let Some(u) = crate::store::uri() {
                        if let Ok(store) = crate::store::Store::connect(&u) {
                            let _ = store.put_status(&progress::snapshot());
                        }
                    }
                }
                std::thread::sleep(Duration::from_secs(1));
            }
        })
        .map_err(|e| e.to_string())?;

    let listener = TcpListener::bind((bind.as_str(), port)).map_err(|e| format!("bind {bind}:{port}: {e}"))?;
    progress::log(format!("[http] listening on {bind}:{port}  (run `lolc-crawl tui` for the dashboard)"));
    if setting("LOLC_TOKEN").is_some() {
        progress::log("[http] LOLC_TOKEN set: requests need Authorization: Bearer <token>");
    }
    for stream in listener.incoming().flatten() {
        let wake = wake.clone();
        let _ = std::thread::Builder::new().name("http".into()).spawn(move || {
            if let Err(e) = handle(stream, &wake) {
                eprintln!("[http] {e}");
            }
        });
    }
    Ok(())
}

fn handle(stream: TcpStream, wake: &Wake) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(30)))?;
    let mut reader = BufReader::new(stream.try_clone()?);

    let mut line = String::new();
    reader.read_line(&mut line)?;
    let mut parts = line.split_whitespace();
    let (method, target) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let path = target.split('?').next().unwrap_or("");

    let mut auth = None;
    let mut header_bytes = 0;
    loop {
        let mut h = String::new();
        let n = reader.read_line(&mut h)?;
        header_bytes += n;
        if n == 0 || h.trim().is_empty() || header_bytes > 16 * 1024 {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            match k.trim().to_ascii_lowercase().as_str() {
                "authorization" => auth = Some(v.trim().to_string()),
                _ => {}
            }
        }
    }

    let mut out = stream;
    if let Some(tok) = crate::net::setting("LOLC_TOKEN") {
        if auth.as_deref() != Some(format!("Bearer {tok}").as_str()) {
            return respond(&mut out, "401 Unauthorized", "text/plain", b"bad or missing token\n", None, method);
        }
    }
    match (method, path) {
        ("POST", "/run") => {
            let busy = progress::with(|s| s.crawling);
            if busy {
                respond(&mut out, "409 Conflict", "text/plain", b"a crawl is already running\n", None, method)
            } else {
                progress::log("[http] crawl requested via run-now");
                wake.trigger();
                respond(&mut out, "202 Accepted", "text/plain", b"crawl starting\n", None, method)
            }
        }
        ("GET" | "HEAD", "/status" | "/") => {
            let body = serde_json::to_vec(&progress::snapshot()).unwrap_or_default();
            respond(&mut out, "200 OK", "application/json", &body, None, method)
        }
        ("GET" | "HEAD" | "POST", _) => respond(&mut out, "404 Not Found", "text/plain", b"not found\n", None, method),
        _ => respond(&mut out, "405 Method Not Allowed", "text/plain", b"GET or POST only\n", None, method),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn req(port: u16, method: &str, path: &str, extra: &str) -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(s, "{method} {path} HTTP/1.1\r\nHost: x\r\n{extra}\r\n").unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        out
    }

    /// One test (not several) because it sets process-wide env vars.
    #[test]
    fn status_run_now_and_token() {
        let dir = std::env::temp_dir().join(format!("lolc-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("LOLC_ENV_FILE", dir.join("none.env"));
        progress::with(|s| s.patch = "16.23".into());

        // HTTP: status, 404, run-now, token.
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let wake = Arc::new(Wake::default());
        let w = wake.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let _ = handle(stream, &w);
            }
        });

        let r = req(port, "GET", "/status", "");
        assert!(r.starts_with("HTTP/1.1 200"), "{r}");
        let body = r.split("\r\n\r\n").nth(1).unwrap();
        let snap: progress::Snapshot = serde_json::from_str(body).unwrap();
        assert_eq!(snap.patch, "16.23");
        assert!(req(port, "GET", "/builds.json", "").starts_with("HTTP/1.1 404"), "builds come from MongoDB now");
        assert!(req(port, "GET", "/nope", "").starts_with("HTTP/1.1 404"));

        // run-now wakes a sleeping crawler.
        let w = wake.clone();
        let t = std::thread::spawn(move || {
            let start = std::time::Instant::now();
            w.sleep(Duration::from_secs(30));
            start.elapsed()
        });
        std::thread::sleep(Duration::from_millis(100));
        assert!(req(port, "POST", "/run", "").starts_with("HTTP/1.1 202"));
        assert!(t.join().unwrap() < Duration::from_secs(5), "run-now should cut the sleep short");

        // Token: once set, requests without it are refused.
        std::fs::write(dir.join("none.env"), "LOLC_TOKEN=secret\n").unwrap();
        assert!(req(port, "GET", "/status", "").starts_with("HTTP/1.1 401"));
        assert!(req(port, "GET", "/status", "Authorization: Bearer secret\r\n").starts_with("HTTP/1.1 200"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}

fn respond(
    out: &mut TcpStream,
    status: &str,
    ctype: &str,
    body: &[u8],
    etag: Option<&str>,
    method: &str,
) -> std::io::Result<()> {
    let mut head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nCache-Control: no-cache\r\nConnection: close\r\n",
        body.len()
    );
    if let Some(e) = etag {
        head.push_str(&format!("ETag: {e}\r\n"));
    }
    head.push_str("\r\n");
    out.write_all(head.as_bytes())?;
    if method != "HEAD" {
        out.write_all(body)?;
    }
    out.flush()
}
