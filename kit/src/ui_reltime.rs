use std::cell::RefCell;
use std::collections::HashMap;

use wasm_bindgen::prelude::*;

use crate::h::m;
use crate::js;
use crate::lifecycle;
use crate::mjs::{self, Def};

pub const NAME: &str = "ui-reltime";

const TICK_MS: f64 = 1000.0;

thread_local! {
    static SCOPES: RefCell<HashMap<String, JsValue>> = RefCell::new(HashMap::new());
    static NEXT_ID: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static TICK_FOR: RefCell<Option<String>> = const { RefCell::new(None) };
}

const ATTR: &str = "data-ui-reltime";

pub fn register() {
    mjs::component_factory(NAME, |_props| {
        let id = format!(
            "ui-rt-{}",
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
    d.prop_str("at", "").str("tag", id).tree(
        m("span")
            .class("ui-reltime")
            .attr("data-ui-reltime", id)
            .attr("title", ""),
    );
    d.method("init", |this, _args| {
        let tag = js::get_str(&this, "tag");
        SCOPES.with(|s| s.borrow_mut().insert(tag.clone(), this.clone()));
        ensure_tick();
        write_tag(&tag);
        JsValue::UNDEFINED
    })
    .method("destroy", |this, _args| {
        SCOPES.with(|s| s.borrow_mut().remove(&js::get_str(&this, "tag")));
        JsValue::UNDEFINED
    });
    d.finish()
}


pub fn fmt_rel_short(at_ms: f64, now_ms: f64) -> String {
    if !at_ms.is_finite() {
        return "—".to_string();
    }
    let diff = ((now_ms - at_ms) / 1000.0).round();
    let future = diff < 0.0;
    let s = diff.abs();
    let out = if s < 60.0 {
        format!("{}sec", s as i64)
    } else if s < 3600.0 {
        format!("{}min", (s / 60.0).floor() as i64)
    } else if s < 86_400.0 {
        format!("{}hr", (s / 3600.0).floor() as i64)
    } else if s < 86_400.0 * 30.0 {
        format!("{}day", (s / 86_400.0).floor() as i64)
    } else if s < 86_400.0 * 365.0 {
        format!("{}mo", (s / (86_400.0 * 30.0)).floor() as i64)
    } else {
        format!("{}yr", (s / (86_400.0 * 365.0)).floor() as i64)
    };
    if future {
        format!("in {out}")
    } else {
        format!("{out} ago")
    }
}


fn digits(v: &str, range: std::ops::Range<usize>) -> Option<i64> {
    let slice = v.get(range)?;
    if slice.is_empty() || !slice.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    slice.parse().ok()
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = ((doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365) as i64;
    let y = yoe + era * 400;
    let doy = (doe as i64) - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (y + i64::from(m <= 2), m, d)
}

pub fn to_epoch_ms(iso: &str) -> Option<f64> {
    let v = iso.trim();
    if v.len() < 10 {
        return None;
    }
    let (y, mo, d) = (digits(v, 0..4)?, digits(v, 5..7)?, digits(v, 8..10)?);
    if v.as_bytes()[4] != b'-' || v.as_bytes()[7] != b'-' {
        return None;
    }
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) {
        return None;
    }
    let days = days_from_civil(y, mo, d);
    let mut secs = 0i64;

    if v.len() > 10 {
        let sep = v.as_bytes()[10];
        if sep != b'T' && sep != b' ' {
            return None;
        }
        let rest = &v[11..];
        let (hh, mm, ss) = (
            digits(rest, 0..2)?,
            digits(rest, 3..5)?,
            digits(rest, 6..8).unwrap_or(0),
        );
        if !(0..=23).contains(&hh) || !(0..=59).contains(&mm) || !(0..=60).contains(&ss) {
            return None;
        }
        secs = hh * 3600 + mm * 60 + ss;
        let mut tail = &rest[rest.len().min(8usize)..];
        if let Some(f) = tail.strip_prefix('.') {
            tail = f.trim_start_matches(|c: char| c.is_ascii_digit());
        }
        if let Some(t) = tail.strip_prefix(['Z', 'z']) {
            if !t.is_empty() {
                return None;
            }
        } else if !tail.is_empty() {
            let sign = tail.as_bytes()[0];
            if sign != b'+' && sign != b'-' {
                return None;
            }
            let oh = digits(tail, 1..3)?;
            let om = digits(tail, 4..6).unwrap_or(0);
            let offset = oh * 3600 + om * 60;
            secs -= if sign == b'-' { -offset } else { offset };
        }
    }
    Some((days * 86_400 + secs) as f64 * 1000.0)
}

pub fn fmt_abs(iso: &str) -> String {
    match to_epoch_ms(iso) {
        None => String::new(),
        Some(ms) => {
            let total = (ms / 1000.0).floor() as i64;
            let (days, secs) = (total.div_euclid(86_400), total.rem_euclid(86_400));
            let (y, m, d) = civil_from_days(days);
            let date = format!("{y:04}-{m:02}-{d:02}");
            if iso.trim().len() > 10 {
                format!("{date} {:02}:{:02}:{:02} UTC", secs / 3600, (secs % 3600) / 60, secs % 60)
            } else {
                date
            }
        }
    }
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
    let Some(nodes) = js::query_all(&format!("[{ATTR}]")) else {
        return;
    };
    let now = js_sys::Date::now();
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
        let tag = js::call_string(&node, "getAttribute", &[JsValue::from_str(ATTR)]);
        if tag.is_empty() {
            continue;
        }
        let at = SCOPES.with(|s| {
            s.borrow()
                .get(&tag)
                .map(|scope| js::get_str(scope, "at"))
                .unwrap_or_default()
        });
        write_node(&node, &at, now);
        live.push(tag);
    }
    SCOPES.with(|s| {
        let mut m = s.borrow_mut();
        m.retain(|tag, _| live.iter().any(|l| l == tag));
    });
}

pub fn fmt_abs_long(iso: &str) -> String {
    let Some(ms) = to_epoch_ms(iso) else {
        return String::new();
    };
    let date_only = !iso.trim().contains('T') && !iso.trim().contains(' ');
    let opts = js::new_object();
    if date_only {
        js::set_str(&opts, "dateStyle", "full");
        js::set_str(&opts, "timeZone", "UTC");
    } else {
        js::set_str(&opts, "weekday", "long");
        js::set_str(&opts, "year", "numeric");
        js::set_str(&opts, "month", "long");
        js::set_str(&opts, "day", "numeric");
        js::set_str(&opts, "hour", "numeric");
        js::set_str(&opts, "minute", "2-digit");
        js::set_str(&opts, "second", "2-digit");
        js::set_str(&opts, "timeZoneName", "short");
    }
    let date: JsValue = js_sys::Date::new(&JsValue::from_f64(ms)).into();
    let text = js::call_string(&date, "toLocaleString", &[JsValue::UNDEFINED, opts.into()]);
    let text = text.trim();
    if text.is_empty() {
        fmt_abs(iso)
    } else {
        text.to_string()
    }
}

fn write_node(node: &JsValue, at: &str, now: f64) {
    let text = match to_epoch_ms(at) {
        Some(ms) => fmt_rel_short(ms, now),
        None => "—".to_string(),
    };
    if js::get_str(node, "textContent") != text {
        js::set_text(node, &text);
    }
}

fn write_tag(tag: &str) {
    let at = SCOPES.with(|s| {
        s.borrow()
            .get(tag)
            .map(|scope| js::get_str(scope, "at"))
            .unwrap_or_default()
    });
    let Some(node) = js::query(&format!("[{ATTR}=\"{tag}\"]")) else {
        return;
    };
    write_node(&node, &at, js_sys::Date::now());
}
