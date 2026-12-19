use std::cell::RefCell;

use js_sys::{Array, Object};
use wasm_bindgen::prelude::*;

use crate::js;

thread_local! {
    static NS: RefCell<JsValue> = const { RefCell::new(JsValue::UNDEFINED) };
    static ROUTER: RefCell<JsValue> = const { RefCell::new(JsValue::UNDEFINED) };
    static TEMPLATES: RefCell<std::collections::HashMap<String, String>> =
        RefCell::new(std::collections::HashMap::new());
}

pub fn template_of(name: &str) -> String {
    TEMPLATES.with(|t| {
        t.borrow()
            .get(name)
            .cloned()
            .unwrap_or_else(|| format!("(no component named {name} registered)"))
    })
}

fn remember(name: &str, def: &JsValue) {
    let tpl = js::get_str(def, "template");
    if !tpl.is_empty() {
        TEMPLATES.with(|t| {
            t.borrow_mut().insert(name.to_string(), tpl);
        });
    }
}

pub fn install(m: JsValue, router: JsValue) {
    NS.with(|n| *n.borrow_mut() = m);
    ROUTER.with(|r| *r.borrow_mut() = router);
}

pub fn m() -> JsValue {
    NS.with(|n| n.borrow().clone())
}

pub fn router() -> JsValue {
    ROUTER.with(|r| r.borrow().clone())
}


pub fn component(name: &str, def: &JsValue) {
    remember(name, def);
    NAMES.with(|n| n.borrow_mut().insert(name.to_string()));
    js::call(&m(), "component", &[JsValue::from_str(name), def.clone()]);
}

thread_local! {
    static NAMES: RefCell<std::collections::HashSet<String>> =
        RefCell::new(std::collections::HashSet::new());
}

pub fn has_component(name: &str) -> bool {
    NAMES.with(|n| n.borrow().contains(name))
}

pub fn component_factory<F>(name: &str, make: F)
where
    F: FnMut(JsValue) -> JsValue + 'static,
{
    NAMES.with(|n| n.borrow_mut().insert(name.to_string()));
    js::call(&m(), "component", &[JsValue::from_str(name), js::fn1(make)]);
}

pub fn store(name: &str, def: &JsValue) -> JsValue {
    STORES.with(|s| s.borrow_mut().insert(name.to_string()));
    js::call(&m(), "store", &[JsValue::from_str(name), def.clone()])
}

thread_local! {
    static STORES: RefCell<std::collections::HashSet<String>> =
        RefCell::new(std::collections::HashSet::new());
}

pub fn has_store(name: &str) -> bool {
    STORES.with(|s| s.borrow().contains(name))
}

pub fn store_ref(name: &str) -> JsValue {
    js::call(&m(), "store", &[JsValue::from_str(name)])
}

pub fn mount(selector: &str) {
    js::call(&m(), "mount", &[JsValue::from_str(selector)]);
}

pub fn unmount() {
    js::call(&m(), "unmount", &[]);
}

pub fn redraw() {
    js::call(&m(), "redraw", &[]);
}


pub fn router_set_mode(mode: &str) {
    js::call(&router(), "setMode", &[JsValue::from_str(mode)]);
}

pub fn router_set_title_format<F>(format: F)
where
    F: FnMut(JsValue) -> JsValue + 'static,
{
    js::call(&router(), "setTitleFormat", &[js::fn1(format)]);
}

pub fn router_format_title(title: &str) -> String {
    js::describe(&js::call(
        &router(),
        "formatTitle",
        &[JsValue::from_str(title)],
    ))
}

pub fn router_register<F>(uri: &str, title: &str, make: F)
where
    F: FnMut(JsValue) -> JsValue + 'static,
{
    js::call(
        &router(),
        "register",
        &[
            JsValue::from_str(uri),
            JsValue::from_str(title),
            js::fn1(make),
        ],
    );
}

pub fn router_href(uri: &str) -> String {
    js::describe(&js::call(&router(), "href", &[JsValue::from_str(uri)]))
}

pub fn router_link(event: &JsValue) {
    js::call(&router(), "link", &[event.clone()]);
}

pub fn router_set(uri: &str) {
    js::call(&router(), "set", &[JsValue::from_str(uri)]);
}

pub fn router_uri() -> String {
    js::describe(&js::get(&router(), "uri"))
}


pub struct Def {
    o: Object,
    props: Vec<String>,
    label: String,
}

impl Def {
    pub fn new() -> Def {
        Def {
            o: Object::new(),
            props: Vec::new(),
            label: "anonymous".to_string(),
        }
    }

    pub fn named(mut self, label: &str) -> Self {
        self.label = label.to_string();
        self
    }

    pub fn template(&mut self, html: &str) -> &mut Def {
        js::set_str(&self.o, "template", html);
        self
    }

    pub fn tree(&mut self, node: crate::h::Node) -> &mut Def {
        crate::h::record(&self.label, &node);
        js::set_str(&self.o, "template", &node.into_html());
        self
    }

    pub fn trees(&mut self, nodes: Vec<crate::h::Node>) -> &mut Def {
        for node in &nodes {
            crate::h::record(&self.label, node);
        }
        js::set_str(&self.o, "template", &crate::h::frag(nodes));
        self
    }

    pub fn prop(&mut self, name: &str, default: &JsValue) -> &mut Def {
        self.props.push(name.to_string());
        js::set(&self.o, name, default);
        self
    }

    pub fn prop_str(&mut self, name: &str, default: &str) -> &mut Def {
        self.prop(name, &JsValue::from_str(default))
    }

    pub fn prop_num(&mut self, name: &str, default: f64) -> &mut Def {
        self.prop(name, &JsValue::from(default))
    }

    pub fn prop_bool(&mut self, name: &str, default: bool) -> &mut Def {
        self.prop(name, &JsValue::from_bool(default))
    }

    pub fn val(&mut self, name: &str, value: &JsValue) -> &mut Def {
        js::set(&self.o, name, value);
        self
    }

    pub fn str(&mut self, name: &str, value: &str) -> &mut Def {
        self.val(name, &JsValue::from_str(value))
    }

    pub fn num(&mut self, name: &str, value: f64) -> &mut Def {
        self.val(name, &JsValue::from(value))
    }

    pub fn method<F>(&mut self, name: &str, f: F) -> &mut Def
    where
        F: FnMut(JsValue, js_sys::Array) -> JsValue + 'static,
    {
        js::set(&self.o, name, &js::cb(f));
        self
    }

    pub fn getter<F>(&mut self, name: &str, get: F) -> &mut Def
    where
        F: FnMut(JsValue, js_sys::Array) -> JsValue + 'static,
    {
        let descriptor = js::obj();
        js::set(&descriptor, "get", &js::cb(get));
        js::set_bool(&descriptor, "configurable", true);
        js::set_bool(&descriptor, "enumerable", true);
        let _ = js_sys::Object::define_property(&self.o, &JsValue::from_str(name), &descriptor);
        self
    }

    pub fn action<F>(&mut self, name: &str, f: F) -> &mut Def
    where
        F: FnMut(JsValue, js_sys::Array) + 'static,
    {
        js::set(&self.o, name, &js::cb_void(f));
        self
    }

    pub fn bool(&mut self, name: &str, value: bool) -> &mut Def {
        self.val(name, &JsValue::from_bool(value))
    }

    pub fn js(&self) -> JsValue {
        self.o.clone().into()
    }

    pub fn finish(&mut self) -> JsValue {
        if !self.props.is_empty() {
            let a = Array::new();
            for p in &self.props {
                a.push(&JsValue::from_str(p));
            }
            js::set(&self.o, "props", &a.into());
        }
        self.o.clone().into()
    }
}

pub fn simple_component(name: &str, build: impl FnOnce(&mut Def)) {
    let mut def = Def::new();
    build(&mut def);
    component(name, &def.finish());
}
