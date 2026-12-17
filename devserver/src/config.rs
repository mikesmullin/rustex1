use std::path::{Path, PathBuf};

pub const KIT_WEB_CANDIDATES: &[&str] = &[
    "kit/web",
    "vendor/rustex1/kit/web",
    "../rustex1/kit/web",
    "../kit/web",
];

#[derive(Clone, Debug)]
pub struct AppSide {
    pub package: String,
    pub lib: String,
    pub profile: String,
    pub watch: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct ServerSide {
    pub package: String,
    pub watch: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub name: String,
    pub port: u16,
    pub host: std::net::Ipv4Addr,
    pub root: PathBuf,
    pub app: AppSide,
    pub server: ServerSide,
    pub statics: Vec<PathBuf>,
    pub static_watch: Vec<PathBuf>,
    pub max_body_bytes: usize,
}

impl Config {
    pub fn discover(start: &Path) -> Config {
        let mut dir = Some(start.to_path_buf());
        while let Some(d) = dir {
            let file = d.join("rustex1.json");
            if file.is_file() {
                match Config::load(&file) {
                    Ok(c) => return c,
                    Err(e) => {
                        eprintln!("rustex1: {}: {e}", file.display());
                        std::process::exit(2);
                    }
                }
            }
            dir = d.parent().map(PathBuf::from);
        }
        let root = guess_root(start);
        Config::from_json(&root, &serde_json::json!({}))
    }

    pub fn load(file: &Path) -> Result<Config, String> {
        let text = std::fs::read_to_string(file)
            .map_err(|e| format!("cannot read {}: {e}", file.display()))?;
        let json: serde_json::Value = serde_json::from_str(&text)
            .map_err(|e| format!("invalid JSON in {}: {e}", file.display()))?;
        Ok(Config::from_json(
            &file.parent().unwrap().to_path_buf(),
            &json,
        ))
    }

    /// Build a Config from an in-memory rustex1.json string (used by
    /// single-binary deployments that embed the config instead of reading it
    /// from a source tree on disk).
    pub fn from_json_str(json: &str, root: &Path) -> Result<Config, String> {
        let j: serde_json::Value =
            serde_json::from_str(json).map_err(|e| format!("invalid rustex1.json: {e}"))?;
        Ok(Config::from_json(root, &j))
    }

    fn from_json(root: &Path, j: &serde_json::Value) -> Config {
        let s = |path: &[&str], default: &str| -> String {
            lookup(j, path)
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .unwrap_or_else(|| default.to_string())
        };
        let n = |path: &[&str], default: u16| -> u16 {
            lookup(j, path)
                .and_then(|v| v.as_u64())
                .map(|v| v as u16)
                .unwrap_or(default)
        };
        let list = |path: &[&str], default: &[&str]| -> Vec<String> {
            match lookup(j, path).and_then(|v| v.as_array()) {
                Some(arr) => arr
                    .iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect(),
                None => default.iter().map(|s| s.to_string()).collect(),
            }
        };

        let host = lookup(j, &["host"])
            .and_then(|v| v.as_str())
            .and_then(|v| v.parse().ok())
            .unwrap_or(std::net::Ipv4Addr::LOCALHOST);

        let name = s(&["name"], "rustex1");
        let app_package = s(&["app", "package"], &format!("{name}-app"));
        let app_lib = s(&["app", "lib"], &app_package.replace('-', "_"));
        let server_package = s(&["server", "package"], &format!("{name}-server"));

        let statics_rel = list(&["static"], &["web"]);
        let mut statics: Vec<PathBuf> = statics_rel.iter().map(|p| root.join(p)).collect();

        let kit_web = lookup(j, &["kitWeb"])
            .and_then(|v| v.as_str())
            .map(|p| root.join(p))
            .or_else(|| find_kit_web(root));
        if let Some(kit) = &kit_web {
            if kit.is_dir() && !statics.contains(kit) {
                statics.push(kit.clone());
            }
        }

        let static_watch: Vec<PathBuf> = statics.iter().filter(|p| p.is_dir()).cloned().collect();

        Config {
            name,
            port: n(&["port"], 3000),
            host,
            root: root.to_path_buf(),
            app: AppSide {
                package: app_package,
                lib: app_lib,
                profile: s(&["app", "profile"], "wasm"),
                watch: list(&["app", "watch"], &["app"]),
            },
            server: ServerSide {
                package: server_package,
                watch: list(&["server", "watch"], &["server"]),
            },
            statics,
            static_watch,
            max_body_bytes: lookup(j, &["maxBodyBytes"])
                .and_then(|v| v.as_u64())
                .map(|v| v as usize)
                .filter(|v| *v > 0)
                .unwrap_or(crate::http::DEFAULT_MAX_BODY),
        }
    }

    pub fn pkg_urls(&self) -> (String, String) {
        (
            format!("/pkg/{}.js", self.app.lib),
            format!("/pkg/{}_bg.wasm", self.app.lib),
        )
    }

    pub fn pkg_dir(&self) -> PathBuf {
        self.statics
            .first()
            .map(|p| p.join("pkg"))
            .unwrap_or_else(|| self.root.join("web/pkg"))
    }

    pub fn wasm_artifact(&self) -> PathBuf {
        self.root.join(format!(
            "target/wasm32-unknown-unknown/{}/{}.wasm",
            self.app.profile, self.app.lib
        ))
    }

    pub fn app_watch_abs(&self) -> Vec<PathBuf> {
        self.app.watch.iter().map(|p| self.root.join(p)).collect()
    }

    pub fn server_watch_abs(&self) -> Vec<PathBuf> {
        self.server
            .watch
            .iter()
            .map(|p| self.root.join(p))
            .collect()
    }

    pub fn has_wasm_sources(&self) -> bool {
        self.app_watch_abs().iter().any(|p| p.is_dir())
    }
}

fn lookup<'a>(j: &'a serde_json::Value, path: &[&str]) -> Option<&'a serde_json::Value> {
    let mut cur = j;
    for key in path {
        cur = cur.get(*key)?;
    }
    Some(cur)
}

fn find_kit_web(root: &Path) -> Option<PathBuf> {
    KIT_WEB_CANDIDATES
        .iter()
        .map(|p| root.join(p))
        .find(|p| p.is_dir())
}

fn guess_root(start: &Path) -> PathBuf {
    let mut dir = Some(start.to_path_buf());
    while let Some(d) = dir {
        if d.join("rustex1.json").is_file()
            || (d.join("web/index.html").is_file() && d.join("Cargo.toml").is_file())
        {
            return d;
        }
        dir = d.parent().map(PathBuf::from);
    }
    start.to_path_buf()
}
