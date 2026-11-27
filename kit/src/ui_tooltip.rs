use std::cell::RefCell;
use std::collections::HashMap;

use wasm_bindgen::prelude::*;

use crate::h::m;
use crate::js;
use crate::lifecycle;
use crate::mjs::{self, Def};

pub const NAME: &str = "ui-tooltip";

const TICK_MS: f64 = 400.0;
const GAP: f64 = 9.0;
const MARGIN: f64 = 8.0;

thread_local! {
    static SCOPES: RefCell<HashMap<String, JsValue>> = RefCell::new(HashMap::new());
    static NEXT_ID: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static TICK_FOR: RefCell<Option<String>> = const { RefCell::new(None) };
}

pub fn register() {
    mjs::component_factory(NAME, |_props| {
        let id = format!(
            "ui-tt-{}",
            NEXT_ID.with(|n| {
                let v = n.get() + 1;
                n.set(v);
                v
            })
        );
        def(&id)
    });
}

fn def(id: &str) -> JsValue {
    let mut d = Def::new().named(NAME);
    d.prop_str("label", "")
        .prop_str("from", "")
        .prop_str("expected", "")
        .prop_str("placement", "top")
        .prop_bool("multiline", false)
        .prop_bool("hover", false)
        .str("tag", id)
        .tree(
            m("span")
                .class("ui-tt-anchor")
                .on("mouseenter", "open()")
                .on("mouseleave", "close()")
                .kids(vec![
                    m("slot"),
                    m("div")
                        .class("ui-tooltip")
                        .bind("class", "(placement === 'bottom' ? 'ui-tt-bottom' : 'ui-tt-top') + (multiline ? ' ui-tt-multiline' : '')")
                        .child(m("span").attr("class", "ui-tt-label").attr("data-ui-tt", id)),
                ]),
        )
        .method("open", |this, _args| {
            js::set_bool(&this, "hover", true);
            place(&this);
            JsValue::UNDEFINED
        })
        .method("close", |this, _args| {
            js::set_bool(&this, "hover", false);
            place(&this);
            JsValue::UNDEFINED
        })
        .method("init", |this, _args| {
            let tag = js::get_str(&this, "tag");
            SCOPES.with(|s| s.borrow_mut().insert(tag.clone(), this.clone()));
            ensure_tick();
            tick(&this);
            JsValue::UNDEFINED
        })
        .method("destroy", |this, _args| {
            SCOPES.with(|s| s.borrow_mut().remove(&js::get_str(&this, "tag")));
            JsValue::UNDEFINED
        });
    d.finish()
}


fn ensure_tick() {
    let token = lifecycle::token();
    if TICK_FOR.with(|t| *t.borrow() == Some(token.clone())) {
        return;
    }
    TICK_FOR.with(|t| *t.borrow_mut() = Some(token.clone()));
    let for_cb = token.clone();
    lifecycle::every(TICK_MS, move || {
        if !lifecycle::am_current_token(&for_cb) {
            return;
        }
        tick_all();
    });
}

fn tick_all() {
    let Some(nodes) = js::query_all("[data-ui-tt]") else {
        return;
    };
    let count = js_sys::Reflect::get(&nodes, &JsValue::from_str("length"))
        .ok()
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0) as usize;
    let mut live: Vec<String> = Vec::with_capacity(count);
    for i in 0..count {
        let node = js_sys::Reflect::get(&nodes, &JsValue::from(i as u32))
            .unwrap_or_else(|_| JsValue::UNDEFINED);
        if node.is_null() || node.is_undefined() {
            continue;
        }
        let tag = js::call_string(&node, "getAttribute", &[JsValue::from_str("data-ui-tt")]);
        if tag.is_empty() {
            continue;
        }
        let scope = SCOPES.with(|s| s.borrow().get(&tag).cloned());
        if let Some(scope) = scope {
            tick(&scope);
            live.push(tag);
        }
    }
    SCOPES.with(|s| {
        let mut m = s.borrow_mut();
        m.retain(|tag, _| live.iter().any(|l| l == tag));
    });
}

fn place(scope: &JsValue) {
    let tag = js::get_str(scope, "tag");
    let Some(label) = js::query(&format!("[data-ui-tt=\"{tag}\"]")) else {
        return;
    };
    let bubble = js::get(&label, "parentElement");
    let anchor = js::get(&bubble, "parentElement");
    if js::is_missing(&bubble) || js::is_missing(&anchor) {
        return;
    }

    let hover = js::get_bool(scope, "hover");
    let text = js::get_str(scope, "label");
    let live = !js::get_str(scope, "from").is_empty() && !js::get_str(scope, "expected").is_empty();
    let on = hover && (!text.is_empty() || live);

    let style = js::get(&bubble, "style");
    if !on {
        if js::get_str(&style, "visibility") != "hidden" {
            js::set_str(&style, "visibility", "hidden");
            js::set_str(&style, "opacity", "0");
        }
        return;
    }

    let ar = rect(&anchor);
    let w = js::get_num(&bubble, "offsetWidth");
    let h = js::get_num(&bubble, "offsetHeight");
    let vw = js::get_num(&js::window(), "innerWidth");
    let vh = js::get_num(&js::window(), "innerHeight");

    let room_above = ar.top - GAP - h >= MARGIN;
    let room_below = ar.bottom + GAP + h <= vh - MARGIN;
    let prefer_below = js::get_str(scope, "placement") == "bottom";
    let below = if prefer_below {
        room_below || !room_above
    } else {
        !room_above && room_below
    };
    let top = if below {
        ar.bottom + GAP
    } else {
        ar.top - GAP - h
    };
    let left = (ar.left + ar.width / 2.0 - w / 2.0)
        .max(MARGIN)
        .min(vw - w - MARGIN);

    if js::get_str(&style, "visibility") != "visible" {
        js::set_str(&style, "visibility", "visible");
        js::set_str(&style, "opacity", "1");
    }
    if js::get_str(&style, "position") != "fixed" {
        js::set_str(&style, "position", "fixed");
    }
    let top_px = format!("{top:.0}px");
    let left_px = format!("{left:.0}px");
    if js::get_str(&style, "top") != top_px {
        js::set_str(&style, "top", &top_px);
    }
    if js::get_str(&style, "left") != left_px {
        js::set_str(&style, "left", &left_px);
    }

    let tail_x = format!("{:.0}px", (ar.left + ar.width / 2.0) - left);
    let _ = js::call(
        &style,
        "setProperty",
        &[JsValue::from_str("--tt-tail-x"), JsValue::from_str(&tail_x)],
    );
}

struct Rect {
    top: f64,
    bottom: f64,
    left: f64,
    width: f64,
}

fn rect(el: &JsValue) -> Rect {
    let r = js::call(el, "getBoundingClientRect", &[]);
    Rect {
        top: js::get_num(&r, "top"),
        bottom: js::get_num(&r, "bottom"),
        left: js::get_num(&r, "left"),
        width: js::get_num(&r, "width"),
    }
}

fn tick(scope: &JsValue) {
    let tag = js::get_str(scope, "tag");
    if let Some(label) = js::query(&format!("[data-ui-tt=\"{tag}\"]")) {
        let text = js::get_str(scope, "label");
        let from = js::get_str(scope, "from");
        let expected = js::get_str(scope, "expected");
        let want = if !from.is_empty() && !expected.is_empty() {
            text.clone()
        } else {
            text.clone()
        };
        if js::get_str(&label, "textContent") != want {
            js::set_str(&label, "textContent", &want);
        }
    }
    place(scope);
}
