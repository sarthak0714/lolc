//! Desktop side: reads the structured `builds` collection from MongoDB
//! (MONGO_URI in .env; give clients a read-only user) at startup, every
//! 10 min, and on Refresh. A local cache (builds.json) keeps the app working
//! offline; it's only a copy, MongoDB is the source of truth.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const EVERY: Duration = Duration::from_secs(10 * 60);

#[derive(Default)]
pub struct SyncState {
    /// MONGO_URI is configured.
    pub enabled: bool,
    pub source: String,
    pub last_ok: Option<Instant>,
    pub error: Option<String>,
    /// Set by the sync thread when new builds were saved; the UI reloads and clears it.
    pub new_data: bool,
    /// Set by the UI (Refresh) to sync right away.
    pub force: bool,
}

pub type Shared = Arc<Mutex<SyncState>>;

pub fn spawn(shared: Shared, ctx: eframe::egui::Context) {
    {
        let mut s = shared.lock().unwrap();
        s.enabled = crate::store::uri().is_some();
        s.source = "MongoDB".into();
    }
    std::thread::Builder::new()
        .name("builds-sync".into())
        .spawn(move || {
            let mut store: Option<(String, crate::store::Store)> = None;
            let mut last_try: Option<Instant> = None;
            loop {
                let force = std::mem::take(&mut shared.lock().unwrap().force);
                if force || last_try.is_none_or(|t| t.elapsed() >= EVERY) {
                    last_try = Some(Instant::now());
                    // Read the URI fresh so .env edits apply without a restart.
                    let uri = crate::store::uri();
                    let result = uri.as_deref().map(|u| sync_mongo(u, &mut store));
                    let mut s = shared.lock().unwrap();
                    s.enabled = uri.is_some();
                    match result {
                        Some(Ok(changed)) => {
                            s.last_ok = Some(Instant::now());
                            s.error = None;
                            s.new_data |= changed;
                        }
                        Some(Err(e)) => s.error = Some(e),
                        None => {}
                    }
                    drop(s);
                    ctx.request_repaint();
                }
                std::thread::sleep(Duration::from_secs(1));
            }
        })
        .expect("spawn sync thread");
}

/// Download builds if MongoDB has a newer version than the local cache.
fn sync_mongo(uri: &str, store: &mut Option<(String, crate::store::Store)>) -> Result<bool, String> {
    // Reuse the connection unless the URI changed.
    if store.as_ref().is_none_or(|(u, _)| u != uri) {
        *store = Some((uri.to_string(), crate::store::Store::connect(uri)?));
    }
    let st = &store.as_ref().unwrap().1;
    let result = (|| {
        let remote = st.builds_version()?;
        let local = crate::builds::BuildsFile::load().map(|b| b.generated_at as i64);
        match remote {
            None => Err("no builds in the database yet (crawler hasn't finished a run)".to_string()),
            Some(r) if Some(r) == local => Ok(false),
            Some(_) => {
                let b = st.get_builds()?.ok_or("builds disappeared while reading")?;
                let bytes = serde_json::to_vec(&b).map_err(|e| e.to_string())?;
                crate::net::write_atomic(&crate::builds::BuildsFile::path(), &bytes).map_err(|e| e.to_string())?;
                Ok(true)
            }
        }
    })();
    if result.is_err() {
        // Drop the connection so the next try reconnects.
        *store = None;
    }
    result
}
