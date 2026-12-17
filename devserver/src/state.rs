use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use crate::config::Config;
use crate::hub::{Hub, WsRoute};
use crate::{ApiHandler, RawHandler};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Wasm,
    Server,
    Web,
}

impl Target {
    pub fn as_str(&self) -> &'static str {
        match self {
            Target::Wasm => "wasm",
            Target::Server => "server",
            Target::Web => "web",
        }
    }
}

#[derive(Clone)]
pub struct BuildRecord {
    pub seq: u64,
    pub target: String,
    pub at_ms: u128,
    pub duration_ms: u128,
    pub ok: bool,
    pub trigger: Vec<String>,
    pub error: Option<String>,
}

#[derive(Clone)]
pub struct Activity {
    pub target: String,
    pub trigger: Vec<String>,
    pub started_ms: u128,
}

pub struct State {
    pub config: Config,
    pub boot_id: String,
    pub started: Instant,
    pub requests: AtomicU64,
    pub hub: Hub,
    pub builds: Mutex<Vec<BuildRecord>>,
    pub seq: AtomicU64,
    pub activity: Mutex<Option<Activity>>,
    pub last_error: Mutex<Option<String>>,
    pub api: Arc<HashMap<String, ApiHandler>>,
    pub ws: Mutex<HashMap<String, Arc<WsRoute>>>,
    pub raw: Mutex<Vec<(String, Arc<RawHandler>)>>,
    pub gate: std::sync::OnceLock<Arc<dyn crate::Gate>>,

    pub json_only: Mutex<Vec<String>>,

    /// Embedded static roots (single-binary / production mode). When
    /// non-empty, static files are served from these in-memory dirs instead
    /// of disk, and dev-only features (HMR websocket, source watching,
    /// rebuilds) are disabled — there is no source tree to watch.
    pub embedded: Vec<include_dir::Dir<'static>>,
}

impl State {
    /// True when serving embedded static assets (production / single-binary).
    pub fn production(&self) -> bool {
        !self.embedded.is_empty()
    }
}

pub fn pattern_match(pattern: &str, path: &str) -> bool {
    fn seg(s: &str) -> Vec<&str> {
        s.split('/').filter(|x| !x.is_empty()).collect()
    }
    let (p, x) = (seg(pattern), seg(path));
    for (i, pat) in p.iter().enumerate() {
        if *pat == "*" {
            if i + 1 == p.len() {
                return x.len() > i;
            }
            if i >= x.len() {
                return false;
            }
            continue;
        }
        if i >= x.len() || x[i] != *pat {
            return false;
        }
    }
    p.len() == x.len()
}

impl State {
    pub fn new(config: Config, api: HashMap<String, ApiHandler>) -> State {
        let boot_id = format!(
            "{:x}-{:x}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        );
        State {
            config,
            boot_id,
            started: Instant::now(),
            requests: AtomicU64::new(0),
            hub: Hub::default(),
            builds: Mutex::new(Vec::new()),
            seq: AtomicU64::new(0),
            activity: Mutex::new(None),
            last_error: Mutex::new(None),
            api: Arc::new(api),
            ws: Mutex::new(HashMap::new()),
            raw: Mutex::new(Vec::new()),
            gate: std::sync::OnceLock::new(),
            json_only: Mutex::new(vec!["/api/*".to_string()]),
            embedded: Vec::new(),
        }
    }

    pub fn add_json_only(&self, pattern: &str) {
        let mut v = self.json_only.lock().unwrap_or_else(|p| p.into_inner());
        v.retain(|p| p != pattern);
        v.push(pattern.to_string());
    }

    pub fn json_only_match(&self, path: &str) -> bool {
        let v = self.json_only.lock().unwrap_or_else(|p| p.into_inner());
        v.iter().any(|p| pattern_match(p, path))
    }

    pub fn add_raw(&self, prefix: &str, handler: RawHandler) {
        let mut raw = self.raw.lock().unwrap();
        raw.retain(|(p, _)| p != prefix);
        raw.push((prefix.to_string(), Arc::new(handler)));
        raw.sort_by(|a, b| b.0.len().cmp(&a.0.len()));
    }

    pub fn raw_handler(&self, path: &str) -> Option<Arc<RawHandler>> {
        self.raw
            .lock()
            .unwrap()
            .iter()
            .find(|(prefix, _)| path.starts_with(prefix))
            .map(|(_, h)| Arc::clone(h))
    }

    pub fn set_gate(&self, gate: Arc<dyn crate::Gate>) {
        let _ = self.gate.set(gate);
    }

    pub fn add_ws(&self, path: &str, route: Arc<WsRoute>) {
        self.ws
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(path.to_string(), route);
    }

    pub fn ws_route(&self, path: &str) -> Option<Arc<WsRoute>> {
        self.ws
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(path)
            .cloned()
    }

    pub fn ws_broadcast(&self, path: &str, msg: &serde_json::Value) -> usize {
        match self.ws_route(path) {
            Some(r) => {
                r.hub.broadcast(&msg.to_string());
                r.hub.count()
            }
            None => 0,
        }
    }

    pub fn ws_clients(&self, path: &str) -> usize {
        self.ws_route(path).map(|r| r.hub.count()).unwrap_or(0)
    }

    pub fn ws_paths(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .ws
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .keys()
            .cloned()
            .collect();
        v.sort();
        v
    }

    pub fn next_seq(&self) -> u64 {
        self.seq.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub fn uptime_s(&self) -> u64 {
        self.started.elapsed().as_secs()
    }

    pub fn now_ms() -> u128 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0)
    }

    pub fn broadcast(&self, msg: serde_json::Value) {
        self.hub.broadcast(&msg.to_string());
    }

    pub fn record_build(&self, rec: BuildRecord) {
        let mut builds = self.builds.lock().unwrap();
        builds.push(rec);
        if builds.len() > 60 {
            let cut = builds.len() - 60;
            builds.drain(0..cut);
        }
    }

    pub fn set_activity(&self, a: Option<Activity>) {
        *self.activity.lock().unwrap() = a;
    }

    pub fn set_error(&self, e: Option<String>) {
        *self.last_error.lock().unwrap() = e.clone();
    }
}

static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

pub fn log(level: &str, msg: &str) {
    let secs = START.get_or_init(Instant::now).elapsed().as_secs_f32();
    println!("[{:>7.1}s] {:<7} {}", secs, level, msg);
}
