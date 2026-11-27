use js_sys::Reflect;
use wasm_bindgen::prelude::*;

use crate::js;

thread_local! {
    static HOOKS: std::cell::RefCell<JsValue> = const { std::cell::RefCell::new(JsValue::UNDEFINED) };
}

pub fn install(hooks: JsValue) {
    HOOKS.with(|h| *h.borrow_mut() = hooks);
}

fn hooks() -> JsValue {
    HOOKS.with(|h| h.borrow().clone())
}

pub fn bind(f: &JsValue) -> JsValue {
    let h = hooks();
    if js::is_missing(&h) {
        return f.clone();
    }
    let bound = js::call(&h, "bind", &[f.clone()]);
    if js::is_missing(&bound) {
        f.clone()
    } else {
        bound
    }
}

pub fn stats() -> JsValue {
    js::get(&js::window(), "__HMR__")
}

pub fn current_boot() -> String {
    js::get_str(&js::window(), "__RUSTEX1__")
}

pub fn set_current_boot(token: &str) {
    let w = js::window();
    let _ = Reflect::set(
        &w,
        &JsValue::from_str("__RUSTEX1__"),
        &JsValue::from_str(token),
    );
}

pub fn dispatch(el: &JsValue, event_type: &str, detail: &JsValue) {
    let h = hooks();
    if js::is_missing(&h) {
        return;
    }
    js::call(
        &h,
        "dispatch",
        &[el.clone(), JsValue::from_str(event_type), detail.clone()],
    );
}

pub fn show_overlay(error: &str, target: &str) {
    let h = hooks();
    if !js::is_missing(&h) {
        js::call(
            &h,
            "overlay",
            &[JsValue::from_str(error), JsValue::from_str(target)],
        );
    }
}

pub fn hide_overlay() {
    let h = hooks();
    if !js::is_missing(&h) {
        js::call(&h, "overlay", &[JsValue::NULL, JsValue::NULL]);
    }
}
