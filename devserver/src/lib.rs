mod build;
mod config;
mod http;
mod hub;
mod state;
mod watcher;

pub use build::{wasm_urls, Outcome};
pub use config::Config;
pub use http::{Request, Response, Stream, MAX_BODY};
pub use hub::{Hub, OnMessage, WsRoute};
pub use state::{Activity, BuildRecord, State, Target};

use std::collections::HashMap;
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use state::log;

pub type Json = serde_json::Value;

pub type ApiHandler = Box<dyn Fn(&Arc<State>, &Request) -> Response + Send + Sync + 'static>;

pub type RawHandler = Box<dyn Fn(&Arc<State>, &Request, &mut Stream<'_>) + Send + Sync + 'static>;

pub trait Gate: Send + Sync {
    fn early(&self, req: &Request, peer: Option<std::net::IpAddr>) -> bool;
    fn handle(&self, req: &Request, peer: Option<std::net::IpAddr>) -> GateVerdict;
}

pub enum GateVerdict {
    Allow,
    HangUp,
    Reply(GateReply),
}

pub struct GateReply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub content_type: &'static str,
    pub body: Vec<u8>,
}

pub struct Ws {
    route: WsRoute,
}

impl Ws {
    pub fn new(label: impl Into<String>) -> Ws {
        Ws {
            route: WsRoute::new(label),
        }
    }

    pub fn live(mut self, max_pending: usize, max_age: Duration) -> Self {
        self.route.max_pending = max_pending.max(1);
        self.route.max_age = Some(max_age.max(Duration::from_millis(1)));
        self
    }

    pub fn hello<F>(mut self, f: F) -> Self
    where
        F: Fn(&Hub) -> serde_json::Value + Send + Sync + 'static,
    {
        self.route.hello = Some(std::sync::Arc::new(f));
        self
    }

    pub fn on_message<F>(mut self, f: F) -> Self
    where
        F: Fn(&Arc<State>, &str) + Send + Sync + 'static,
    {
        self.route.on_message = Some(std::sync::Arc::new(f));
        self
    }
}

pub struct Server {
    config: Config,
    api: HashMap<String, ApiHandler>,
    raw: HashMap<String, RawHandler>,
    ws: HashMap<String, Ws>,
    json_only: Vec<String>,
    on_start: Option<Box<dyn FnOnce(Arc<State>) + Send + 'static>>,
    force_rebuild: bool,
    gate: Option<Arc<dyn Gate>>,
    embedded: Vec<include_dir::Dir<'static>>,
}

impl Server {
    pub fn new(config: Config) -> Server {
        Server {
            config,
            api: HashMap::new(),
            raw: HashMap::new(),
            ws: HashMap::new(),
            json_only: Vec::new(),
            on_start: None,
            force_rebuild: false,
            gate: None,
            embedded: Vec::new(),
        }
    }

    /// Register an embedded static root (single-binary / production mode).
    /// Static files are served from this in-memory dir instead of disk, and
    /// dev-only features (HMR websocket, source watching, rebuilds) are
    /// disabled — there is no source tree to watch or build.
    pub fn embedded_static(mut self, dir: include_dir::Dir<'static>) -> Self {
        self.embedded.push(dir);
        self
    }

    pub fn gate(mut self, gate: Arc<dyn Gate>) -> Self {
        self.gate = Some(gate);
        self
    }

    pub fn api<F, R>(mut self, path: &str, handler: F) -> Self
    where
        F: Fn(&Arc<State>, &Request) -> R + Send + Sync + 'static,
        R: Into<Response> + Send + 'static,
    {
        self.api
            .insert(path.to_string(), Box::new(move |s, r| handler(s, r).into()));
        self
    }

    pub fn raw<F>(mut self, prefix: &str, handler: F) -> Self
    where
        F: Fn(&Arc<State>, &Request, &mut Stream<'_>) + Send + Sync + 'static,
    {
        self.raw.insert(
            prefix.to_string(),
            Box::new(move |s, r, o| handler(s, r, o)),
        );
        self
    }

    pub fn json_only(mut self, pattern: &str) -> Self {
        self.json_only.push(pattern.to_string());
        self
    }

    pub fn ws(mut self, path: &str, channel: Ws) -> Self {
        self.ws.insert(path.to_string(), channel);
        self
    }

    pub fn on_start<F>(mut self, f: F) -> Self
    where
        F: FnOnce(Arc<State>) + Send + 'static,
    {
        self.on_start = Some(Box::new(f));
        self
    }

    pub fn rebuild_on_start(mut self) -> Self {
        self.force_rebuild = true;
        self
    }

    pub fn run(self) -> ! {
        let has_shell = self
            .config
            .statics
            .iter()
            .any(|root| root.join("index.html").is_file())
            || self
                .embedded
                .iter()
                .any(|d| d.get_file("index.html").is_some());
        if !has_shell {
            eprintln!(
                "rustex1: no index.html in any static root under {} — is this the app root?",
                self.config.root.display()
            );
            std::process::exit(2);
        }
        for route in self.api.keys() {
            log("api", &format!("GET {route}"));
        }
        for prefix in self.raw.keys() {
            log("raw", &format!("{prefix}* · streaming"));
        }
        for pattern in &self.json_only {
            log("json", &format!("{pattern} · never the SPA shell"));
        }
        let Server {
            config,
            api,
            raw,
            ws,
            json_only,
            on_start,
            force_rebuild,
            gate,
            embedded,
        } = self;
        let app_ws: HashMap<String, Arc<WsRoute>> = ws
            .into_iter()
            .map(|(path, w)| {
                log("ws", &format!("{path} · {}", w.route.label));
                (path, Arc::new(w.route))
            })
            .collect();

        let mut state = State::new(config, api);
        state.embedded = embedded;
        let state = Arc::new(state);
        if let Some(g) = gate {
            state.set_gate(g);
        }
        if !state.production() {
            state.add_ws(
                "/__m_hmr",
                Arc::new(WsRoute {
                    label: "hmr".to_string(),
                    hub: state.hub.clone(),
                    hello: Some(crate::hub::hmr_hello(&state.boot_id)),
                    on_message: None,
                    max_pending: 64,
                    max_age: None,
                }),
            );
        }
        for (path, route) in app_ws {
            state.add_ws(&path, route);
        }
        for (prefix, handler) in raw {
            state.add_raw(&prefix, handler);
        }
        for pattern in &json_only {
            state.add_json_only(pattern);
        }
        log(
            "boot",
            &format!(
                "{} v{} pid={} boot={} root={} wasm={}",
                state.config.name,
                env!("CARGO_PKG_VERSION"),
                std::process::id(),
                state.boot_id,
                state.config.root.display(),
                state.config.app.package,
            ),
        );
        if std::env::var("RUSTEX1_RESTARTED").is_ok() {
            log("boot", "restarted after a backend source change");
        }

        if state.production() {
            log(
                "build",
                "embedded mode — serving static assets from the binary, never building",
            );
        } else if build::no_build() {
            log("build", "RUSTEX1_NO_BUILD set — serving web/pkg as shipped, never building");
        } else if force_rebuild || build::wasm_is_stale(&state) {
            build::rebuild_wasm(&state, &["startup".to_string()]);
        } else {
            log("build", "reusing web/pkg/* (pass --rebuild to force)");
        }

        if !state.production() {
            watcher::spawn(Arc::clone(&state));
        }
        if let Some(f) = on_start {
            f(Arc::clone(&state));
        }

        let (js, wasm) = state.config.pkg_urls();
        let listener = bind(state.config.host, state.config.port);
        let bound = listener
            .local_addr()
            .map(|a| a.to_string())
            .unwrap_or_else(|_| format!("{}:{}", state.config.host, state.config.port));
        log(
            "http",
            &format!(
                "http://{bound}/  ·  ws {}  ·  {js} + {wasm}  ·  {} static root(s)",
                state.ws_paths().join(" + "),
                state.config.statics.len()
            ),
        );

        for stream in listener.incoming() {
            match stream {
                Ok(stream) => {
                    let state = Arc::clone(&state);
                    std::thread::spawn(move || {
                        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            http::serve(stream, state);
                        }));
                    });
                }
                Err(e) => log("warn", &format!("accept failed: {e}")),
            }
        }

        std::process::exit(0);
    }
}

pub fn restart(state: &Arc<State>) {
    build::restart(state)
}

fn bind(host: std::net::Ipv4Addr, port: u16) -> TcpListener {
    let addr = std::net::SocketAddr::from((host, port));
    if !addr.ip().is_loopback() {
        eprintln!(
            "rustex1: WARNING — bound to {addr}, reachable beyond loopback. This is \
             only safe when the port is published to loopback as well \
             (`-p 127.0.0.1:{port}:{port}` for docker/podman), leaving a reverse \
             proxy on this host as the only way in."
        );
    }
    let mut last = None;
    for attempt in 0..50 {
        match TcpListener::bind(addr) {
            Ok(l) => return l,
            Err(e) => {
                last = Some(e);
                std::thread::sleep(Duration::from_millis(100));
                if attempt == 4 {
                    log(
                        "boot",
                        &format!("port {port} busy, waiting for the old server to exit…"),
                    );
                }
            }
        }
    }
    eprintln!("rustex1: cannot bind {addr}: {}", last.unwrap());
    std::process::exit(1);
}

pub fn args_to_config(args: &[String], mut config: Config) -> (Config, bool) {
    let mut rebuild = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--port" => {
                if let Some(v) = args.get(i + 1) {
                    if let Ok(p) = v.parse() {
                        config.port = p;
                    }
                    i += 1;
                }
            }
            "--rebuild" => rebuild = true,
            "--host" => {
                if let Some(v) = args.get(i + 1) {
                    if let Ok(h) = v.parse::<std::net::Ipv4Addr>() {
                        config.host = h;
                    }
                    i += 1;
                }
            }
            "--root" => {
                if let Some(v) = args.get(i + 1) {
                    config.root = PathBuf::from(v);
                    i += 1;
                }
            }
            other => {
                if let Ok(p) = other.parse::<u16>() {
                    config.port = p;
                }
            }
        }
        i += 1;
    }
    (config, rebuild)
}
