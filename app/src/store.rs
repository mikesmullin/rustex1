use wasm_bindgen::prelude::*;

use rustex1_kit::js;
use rustex1_kit::mjs;
use rustex1_kit::mjs::Def;

use crate::demo;

pub fn register() {
    counter();
    meters();
}

fn counter() {
    let mut d = Def::new();
    d.num("count", 0.0)
        .num("clicks", 0.0)
        .str("lastOp", "—")
        .method("inc", |this, args| {
            let step = js::arg_num(&args, 0, demo::COUNTER_STEP);
            js::set_num(&this, "count", js::get_num(&this, "count") + step);
            js::set_num(&this, "clicks", js::get_num(&this, "clicks") + 1.0);
            js::set_str(&this, "lastOp", &format!("inc({step})"));
            JsValue::UNDEFINED
        })
        .method("reset", |this, _args| {
            js::set_num(&this, "count", 0.0);
            js::set_str(&this, "lastOp", "reset");
            JsValue::UNDEFINED
        });
    mjs::store("counter", &d.finish());
}

fn meters() {
    let mut d = Def::new();
    d.num("load", 0.0)
        .str("pctText", "0%")
        .num("peak", 0.0)
        .str("phase", "idle");
    mjs::store("meters", &d.finish());
}
