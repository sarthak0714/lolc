//! Shared HTTP agents, config (.env) and app data paths.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// Agent for normal HTTPS (Data Dragon, riotgames.com, Riot API).
pub fn web_agent() -> ureq::Agent {
    let tls = native_tls::TlsConnector::new().expect("tls init");
    ureq::AgentBuilder::new()
        .tls_connector(Arc::new(tls))
        .timeout(Duration::from_secs(20))
        .user_agent("lolc/0.1")
        .build()
}

/// Agent for the local game / client APIs on 127.0.0.1.
/// They serve a self-signed Riot certificate, so verification is skipped.
/// This agent is only ever pointed at localhost.
pub fn local_agent() -> ureq::Agent {
    let tls = native_tls::TlsConnector::builder()
        .danger_accept_invalid_certs(true)
        .danger_accept_invalid_hostnames(true)
        .build()
        .expect("tls init");
    ureq::AgentBuilder::new()
        .tls_connector(Arc::new(tls))
        .timeout(Duration::from_millis(1500))
        .build()
}

/// Where `.env` lives: $LOLC_ENV_FILE, else the first `.env` found in the
/// current dir, the exe's dir or up to 3 parents (target\release -> project).
pub fn dotenv_path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("LOLC_ENV_FILE") {
        return Some(PathBuf::from(p));
    }
    let mut dirs: Vec<PathBuf> = std::env::current_dir().into_iter().collect();
    if let Ok(exe) = std::env::current_exe() {
        dirs.extend(exe.ancestors().skip(1).take(4).map(PathBuf::from));
    }
    dirs.into_iter().map(|d| d.join(".env")).find(|p| p.is_file())
}

/// All KEY=VALUE pairs from `.env`, read fresh from disk each call.
pub fn dotenv_vars() -> Vec<(String, String)> {
    let Some(text) = dotenv_path().and_then(|p| std::fs::read_to_string(p).ok()) else {
        return Vec::new();
    };
    text.lines()
        .map(|l| l.trim().trim_start_matches('\u{feff}'))
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| {
            let k = k.trim().trim_start_matches("export ").trim().to_string();
            let v = v.trim().trim_matches('"').trim_matches('\'').to_string();
            (k, v)
        })
        .filter(|(k, _)| !k.is_empty())
        .collect()
}

/// A setting: `.env` (read fresh, so edits apply without a restart), else the
/// process environment.
pub fn setting(name: &str) -> Option<String> {
    dotenv_vars()
        .into_iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v)
        .or_else(|| std::env::var(name).ok())
        .filter(|v| !v.is_empty())
}

/// Copies `.env` into the process environment (existing variables win).
pub fn load_dotenv() {
    for (k, v) in dotenv_vars() {
        if std::env::var_os(&k).is_none() {
            std::env::set_var(k, v);
        }
    }
}

/// Data folder: $LOLC_DATA_DIR, else %LOCALAPPDATA%\lolc on Windows,
/// else ~/.local/share/lolc, else ./lolc-data.
pub fn data_dir() -> PathBuf {
    let dir = if let Some(d) = std::env::var_os("LOLC_DATA_DIR") {
        PathBuf::from(d)
    } else if let Some(d) = std::env::var_os("LOCALAPPDATA") {
        PathBuf::from(d).join("lolc")
    } else if let Some(h) = std::env::var_os("HOME") {
        PathBuf::from(h).join(".local/share/lolc")
    } else {
        PathBuf::from("lolc-data")
    };
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// Write via a temp file + rename so readers never see a half-written file.
pub fn write_atomic(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}
