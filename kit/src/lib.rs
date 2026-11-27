#![allow(dead_code)]

use wasm_bindgen::prelude::*;

pub mod api;
pub mod h;
pub mod hooks;
pub mod js;
pub mod lifecycle;
pub mod lint;
pub mod live;
pub mod mjs;
pub mod session;
pub mod ui;
pub mod ui_form;
pub mod ui_reltime;
pub mod ui_tooltip;

pub use h::{frag, lit, m, Node};
pub use js_sys;
pub use mjs::Def;
pub use session::toast;
pub use ui_form as form;
pub use wasm_bindgen_futures;

pub const BUILD_BUDGET_MS: f64 = 3000.0;

pub trait App {
    fn register_stores(&self, _rt: &mut Runtime) {}

    fn register_components(&self, _rt: &mut Runtime) {}

    fn register_routes(&self, _rt: &mut Runtime);

    fn boot_toast(&self) -> Option<(String, String)> {
        None
    }

    fn kit_dev_telemetry(&self) -> bool { true }

    fn started(&self, _rt: &mut Runtime) {}
}

pub struct Runtime {
    pub boot_id: String,
    pub superseded: bool,
}

impl Runtime {
    pub fn component(&self, name: &str, def: &JsValue) {
        mjs::component(name, def);
    }

    pub fn store(&self, name: &str, def: &JsValue) -> JsValue {
        mjs::store(name, def)
    }

    pub fn store_ref(&self, name: &str) -> JsValue {
        mjs::store_ref(name)
    }

    pub fn route<F>(&self, uri: &str, title: &str, make: F)
    where
        F: FnMut(JsValue) -> JsValue + 'static,
    {
        mjs::router_register(uri, title, make);
    }

    pub fn redirect_to(&self, uri: &str) {
        mjs::router_set(uri);
    }

    pub fn href(&self, uri: &str) -> String {
        mjs::router_href(uri)
    }

    pub fn toast(&self, text: &str, tone: &str) {
        session::toast(text, tone);
    }

    pub fn every<F>(&self, ms: f64, f: F)
    where
        F: FnMut() + 'static,
    {
        lifecycle::every(ms, f);
    }

    pub fn on_frame<F>(&self, f: F)
    where
        F: FnMut(f64) + 'static,
    {
        lifecycle::on_frame(f);
    }

    pub fn am_current(&self) -> bool {
        lifecycle::am_current()
    }
}

pub fn boot(
    m: JsValue,
    router: JsValue,
    hooks: JsValue,
    opts: JsValue,
    app: &dyn App,
) -> Result<(), JsValue> {
    install_panic_hook();

    let boot_id = js::get_str(&opts, "bootId");
    let superseded = lifecycle::booted_before();

    mjs::install(m, router);
    hooks::install(hooks);
    lifecycle::claim(&boot_id);

    js::log(&format!(
        "[rustex1] wasm boot #{boot_id} · {}",
        option_env!("RUSTC_VERSION").unwrap_or("rustc ?")
    ));

    let mut rt = Runtime {
        boot_id: boot_id.clone(),
        superseded,
    };

    session::register();
    app.register_stores(&mut rt);

    ui::register();
    app.register_components(&mut rt);

    app.register_routes(&mut rt);

    lint::run();

    if superseded {
        mjs::unmount();
    }
    mjs::mount("#app");

    if app.kit_dev_telemetry() {
        api::spawn_all();
        live::spawn();
    }
    app.started(&mut rt);

    if let Some((text, tone)) = app.boot_toast() {
        session::toast(&text, &tone);
    }

    Ok(())
}

pub fn fetch_status(callback: impl FnMut(JsValue) + 'static) {
    api::get("/api/status", None, callback);
}

pub fn template_of(name: &str) -> String {
    mjs::template_of(name)
}

pub fn lint_report() -> String {
    let issues = lint::check_all();
    if issues.is_empty() {
        return "template lint: clean".to_string();
    }
    issues
        .iter()
        .map(|i| i.render())
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn debug_state() -> String {
    format!(
        "boot={} frames={} ticks={} lint={}",
        lifecycle::token(),
        lifecycle::frames(),
        lifecycle::ticks(),
        lint::last_count()
    )
}

pub fn build_info() -> String {
    format!(
        "rustex1-kit · {} · {}",
        option_env!("RUSTC_VERSION").unwrap_or("rustc ?"),
        option_env!("BUILD_TIME").unwrap_or("?")
    )
}

fn install_panic_hook() {
    thread_local! {
        static SET: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }
    SET.with(|set| {
        if set.get() {
            return;
        }
        set.set(true);
        std::panic::set_hook(Box::new(|info| {
            js::error(&format!("[rustex1] rust panic: {info}"));
        }));
    });
}
