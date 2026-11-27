use rustex1_kit::{self as kit, App, Runtime};
use wasm_bindgen::prelude::*;

mod components;
mod demo;
mod live;
mod pages;
mod store;

struct Rustex1Demo;

impl App for Rustex1Demo {
    fn register_stores(&self, _rt: &mut Runtime) {
        store::register();
    }

    fn register_components(&self, _rt: &mut Runtime) {
        components::register();
    }

    fn register_routes(&self, _rt: &mut Runtime) {
        pages::register();
    }

    fn boot_toast(&self) -> Option<(String, String)> {
        Some((demo::BOOT_TOAST.to_string(), "ok".to_string()))
    }

    fn started(&self, rt: &mut Runtime) {
        live::spawn(rt);
    }
}

#[wasm_bindgen]
pub fn boot(m: JsValue, router: JsValue, hooks: JsValue, opts: JsValue) -> Result<(), JsValue> {
    kit::boot(m, router, hooks, opts, &Rustex1Demo)
}


#[wasm_bindgen(js_name = buildInfo)]
pub fn build_info() -> String {
    kit::build_info()
}

#[wasm_bindgen(js_name = debugState)]
pub fn debug_state() -> String {
    kit::debug_state()
}

#[wasm_bindgen(js_name = dumpTemplate)]
pub fn dump_template(name: &str) -> String {
    kit::template_of(name)
}

#[wasm_bindgen(js_name = lintReport)]
pub fn lint_report() -> String {
    kit::lint_report()
}

#[wasm_bindgen]
pub fn pulse() {
    live::pulse();
}
