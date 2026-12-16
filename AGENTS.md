# AGENTS.md

- please do not commit code comments or unit tests in this repo (ie. we treat these as temporary and seek to avoid maintaining them)

## Development

Use the server for local development. It starts a thread per connection and
serves the app directly from the workspace. The demo loads m-js from its CDN
and uses the Phosphor icon font bundled with the kit.

The [Quick Start](README.md#quick-start) uses Cargo directly. The CLI version
must match the `wasm-bindgen` dependency in [kit/Cargo.toml](kit/Cargo.toml).
The server checks `tools/*/wasm-bindgen` in the project and kit locations before
trying `RUSTEX1_WASM_BINDGEN` and then `wasm-bindgen` on `PATH`.

The launcher adds the WebAssembly target if needed. Its automatic CLI download
targets macOS. On Linux, use the Cargo commands in the Quick Start or place a
matching Linux binary at `tools/wasm-bindgen-local/wasm-bindgen` before running
the launcher.

| Launcher | Cargo equivalent |
| --- | --- |
| `./dev.sh` | `cargo run -p rustex1-server` |
| `./dev.sh 4000` | `cargo run -p rustex1-server -- --port 4000` |
| `./dev.sh --rebuild` | `cargo run -p rustex1-server -- --rebuild` |

The default URL is <http://127.0.0.1:3001>. The server builds a missing or
stale frontend before accepting requests. Use `--rebuild` to force a fresh build.

## Hot reload

[`rustex1.json`](rustex1.json) sets the watched directories. The watcher batches
edits and ignores generated files under `target/`, `tools/` and `web/pkg/`.

```text
Rust edit in app/ or kit/
    -> cargo build --target wasm32-unknown-unknown --profile wasm
    -> wasm-bindgen --target web -> web/pkg/
    -> change events over /__m_hmr
    -> kit/web/hot.mjs -> window.__M_BOOT__(t)
    -> kit/web/app.mjs -> new WebAssembly instance
    -> kit::boot -> M.unmount() -> M.mount("#app")
```

| Edit | Result |
| --- | --- |
| Rust or `Cargo.toml` in `app/` or `kit/` | Rebuild WebAssembly and remount the UI. Stores on `window` survive. |
| CSS in `web/` or `kit/web/` | Replace the stylesheet link without redrawing the UI. |
| JavaScript modules in either static root | Import the updated module and run the boot hook. |
| `web/index.html` | Reload the document. |
| Rust or `Cargo.toml` in `server/` or `devserver/` | Rebuild and restart the process. The browser reconnects and reloads. |

The original demo measured 0.8 to 1.8 seconds from a Rust save to the next
paint. Build times depend on hardware and the Cargo cache.

### State and diagnostics

- Remounting replaces the component tree. Keep persistent values in stores.
  Input focus and scroll positions inside the replaced tree can be lost.
- Use `Runtime::on_frame` and `Runtime::every` for recurring callbacks. They
  check the boot token so old instances stop scheduling work after a swap.
  Background tabs can pause animation frames until the tab is visible again.
- The server sends `Cache-Control: no-store`. The boot module also appends a
  timestamp to both artifact URLs and retries failed loads, which can happen
  if a restart interrupts a download.
- A failed build leaves the last working app running. Check the terminal,
  browser console or `window.__HMR__.error` for Cargo diagnostics. The template
  linter runs at boot and reports directive errors separately.

Read the [Rust and m-js guide](docs/RUST_M_JS.md) before editing the demo.
Some paths in that guide predate the kit split. The current implementations
are [template trees](kit/src/h.rs), [bindings and Def](kit/src/mjs.rs),
[boot lifecycle](kit/src/lifecycle.rs) and [template linting](kit/src/lint.rs).
The demo exposes `dumpTemplate`, `lintReport`, `debugState` and `buildInfo` on
`window.__RUSTEX1__MOD`.

### Manual checks

1. Click **+10** on Home. Change `HEADLINE` or `COUNTER_LABEL` in
   [app/src/demo.rs](app/src/demo.rs) and save. Check the updated text, the
   build log and the unchanged counter. Repeat with a template change in
   [app/src/components.rs](app/src/components.rs).
2. Try a misspelled store such as `$store.sesion.x` in a binding. Check the
   lint report, then restore the correct name.
3. Change `--accent` in [web/styles.css](web/styles.css). Verify the color
   updates without another WebAssembly build.
4. Introduce a temporary Rust syntax error and check that the app stays usable.
   Fix the error and verify the next build succeeds.
5. Edit a route in [server/src/main.rs](server/src/main.rs) and check that
   the browser reconnects after the process restarts.
6. Click **rebuild wasm** and verify that the build log records the request.
   Revert any temporary edits.

## Using rustex1 in another app

Add the repository as a submodule from the root of the consuming project.

```sh
git submodule add https://github.com/mikesmullin/rustex1.git vendor/rustex1
git submodule update --init --recursive
```

In the workspace `Cargo.toml`, include both application crates and the build
profile used by the server. Exclude the submodule so its crates inherit
package metadata from their own workspace.

```toml
[workspace]
resolver = "2"
members = ["app", "server"]
exclude = ["vendor/rustex1"]

[profile.wasm]
inherits = "release"
opt-level = "s"
debug = false
strip = "debuginfo"
codegen-units = 16
```

In `app/Cargo.toml`, configure the frontend as a WebAssembly library.

```toml
[lib]
crate-type = ["cdylib"]

[dependencies]
rustex1-kit = { path = "../vendor/rustex1/kit" }
wasm-bindgen = "=0.2.129"
js-sys = "=0.3.106"
```

In `server/Cargo.toml`, add the backend dependencies.

```toml
[dependencies]
rustex1-devserver = { path = "../vendor/rustex1/devserver" }
serde_json = "1"
```

Match the package names in `rustex1.json` to the two manifests. The library
name determines the generated filenames under `web/pkg/`.

```json
{
  "name": "myapp",
  "port": 3020,
  "app":    { "package": "myapp-app", "lib": "myapp_app", "watch": ["app"] },
  "server": { "package": "myapp-server", "watch": ["server"] },
  "static": ["web"]
}
```

### Backend

In `server/src/main.rs`, discover the configuration and register API routes.

```rust
use rustex1_devserver::{args_to_config, Config, Response, Server};
use serde_json::json;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (config, rebuild) =
        args_to_config(&args, Config::discover(&std::env::current_dir().unwrap()));
    let mut server = Server::new(config)
        .api("/api/hello", |_, _| json!({ "message": "hello from rust" }))
        .api("/api/items", |_state, req| match req.method.as_str() {
            "POST" => match req.json() {
                Some(body) => Response::created(json!({ "ok": true, "created": body })),
                None => Response::bad_request("expected a JSON body"),
            },
            "DELETE" => Response::not_found("item not found"),
            _ => json!({ "ok": true }).into(),
        });
    if rebuild {
        server = server.rebuild_on_start();
    }
    server.run();
}
```

Use `req.param("key")` for query parameters and `req.json()` for the body.
Returning a JSON value sends status 200. Use `Response` to select a status.

### Frontend

In `app/src/lib.rs`, implement `App` and export the WebAssembly entry point.
The kit registers its widgets before calling your route definitions.

```rust
use rustex1_kit::{self as kit, lit, m, App, Def, Runtime};
use wasm_bindgen::prelude::*;

struct MyApp;

impl App for MyApp {
    fn register_routes(&self, rt: &mut Runtime) {
        rt.route("/", "myapp", |_| {
            let mut d = Def::new().named("route /");
            d.tree(m("main").class("page").kids(vec![
                m("h1").child(lit("hello, world")),
                kit::Node::host(
                    "uiBadge",
                    &[("tone", "ok"), ("label", "live"), ("icon", "check-circle")],
                ),
                kit::Node::host("buildFeed", &[]),
            ]));
            d.finish()
        });
    }
}

#[wasm_bindgen]
pub fn boot(m: JsValue, router: JsValue, hooks: JsValue, opts: JsValue) -> Result<(), JsValue> {
    kit::boot(m, router, hooks, opts, &MyApp)
}
```

Use [web/index.html](web/index.html) as the shell. Include `<div id="app"></div>`,
a `<script type="module" data-hmr-entry src="/app.mjs"></script>` and links to
`/kit.css` followed by `/styles.css`. The first static root wins. Files in the
app's `web/` override matching files in `vendor/rustex1/kit/web/`.

The kit supplies the splash screen, hot reload client, template lint overlay,
session and toast stores. See [kit/src/ui.rs](kit/src/ui.rs) for the widget
registry and [app/src/lib.rs](app/src/lib.rs) for the optional registration and
startup hooks.

Ignore `target/`, `web/pkg/` and downloaded tools in the consuming project.
Run `cargo run -p myapp-server` from its root after the one-time setup in the
Quick Start. To update the vendored kit, run
`git submodule update --remote vendor/rustex1` and rebuild.

## Development API

| Route | Purpose |
| --- | --- |
| `GET /api/config` | Boot ID, WebSocket path and artifact URLs |
| `GET /api/status` | Uptime, requests, connected clients, active build and last error |
| `GET /api/builds?limit=20` | Most recent builds first, with triggers, durations and errors. Maximum 60. |
| `POST /api/rebuild` | Rebuild the WebAssembly frontend and notify clients |
| `POST /api/restart` | Restart the development server |
| `WS /__m_hmr` | Stream build and change events |

### Wire protocol

The server extends the m-js `connected` and `change` messages with build and
restart events. These examples show the fields used to track a build.

```jsonl
{"type":"connected","bootId":"17d1-9f3a","server":"rustex1","clients":1}
{"type":"build","phase":"start","seq":12,"target":"wasm","trigger":["app/src/demo.rs"]}
{"type":"build","phase":"ok","seq":12,"target":"wasm","ms":1343,"changed":["/pkg/rustex1_app.js","/pkg/rustex1_app_bg.wasm"]}
{"type":"change","path":"/pkg/rustex1_app.js"}
{"type":"change","path":"/pkg/rustex1_app_bg.wasm"}
{"type":"build","phase":"error","seq":13,"target":"wasm","error":"error[E0308]: mismatched types"}
{"type":"restart","target":"server"}
```

The client batches the two artifact changes into one swap. On reconnect it
compares the new `bootId` to the previous one and reloads if the ID changed.
