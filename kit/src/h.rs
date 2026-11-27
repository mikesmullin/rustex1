use std::cell::RefCell;
use std::fmt::Write as _;

const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

#[derive(Clone)]
pub struct Node {
    tag: String,
    text: bool,
    attrs: Vec<(String, String)>,
    children: Vec<Node>,
}


#[derive(Clone)]
pub struct Recorded {
    pub source: String,
    pub node: Node,
}

thread_local! {
    static RECORD: RefCell<Vec<Recorded>> = const { RefCell::new(Vec::new()) };
}

pub fn record(source: &str, node: &Node) {
    RECORD.with(|r| {
        r.borrow_mut().push(Recorded {
            source: source.to_string(),
            node: node.clone(),
        })
    });
}

pub fn recorded() -> Vec<Recorded> {
    RECORD.with(|r| r.borrow().clone())
}

impl Node {
    pub fn walk(&self, visit: &mut impl FnMut(&Node, usize)) {
        self.walk_at(0, visit);
    }

    fn walk_at(&self, depth: usize, visit: &mut impl FnMut(&Node, usize)) {
        visit(self, depth);
        for c in &self.children {
            c.walk_at(depth + 1, visit);
        }
    }

    pub fn tag(&self) -> &str {
        &self.tag
    }

    pub fn attrs(&self) -> &[(String, String)] {
        &self.attrs
    }

    pub fn is_text(&self) -> bool {
        self.text
    }
}

pub fn m(tag: &str) -> Node {
    Node {
        tag: tag.to_string(),
        text: false,
        attrs: Vec::new(),
        children: Vec::new(),
    }
}

pub fn lit(text: &str) -> Node {
    Node {
        tag: text.to_string(),
        text: true,
        attrs: Vec::new(),
        children: Vec::new(),
    }
}

pub fn frag(nodes: Vec<Node>) -> String {
    let mut out = String::new();
    for (i, n) in nodes.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        n.emit(&mut out, 0);
    }
    out
}

impl Node {

    pub fn at(mut self, list: &[(&str, &str)]) -> Self {
        for (k, v) in list {
            self.put(k, v);
        }
        self
    }

    pub fn attr(mut self, name: &str, value: &str) -> Self {
        self.put(name, value);
        self
    }

    fn put(&mut self, name: &str, value: &str) {
        if let Some(existing) = self.attrs.iter_mut().find(|(k, _)| k == name) {
            existing.1 = value.to_string();
        } else {
            self.attrs.push((name.to_string(), value.to_string()));
        }
    }


    pub fn bind(mut self, name: &str, expr: &str) -> Self {
        self.put(&format!(":{name}"), expr);
        self
    }

    pub fn on(mut self, event: &str, expr: &str) -> Self {
        self.put(&format!("@{event}"), expr);
        self
    }

    pub fn text(self, expr: &str) -> Self {
        self.attr("x-text", expr)
    }

    pub fn inner_html(self, expr: &str) -> Self {
        self.attr("x-html", expr)
    }

    pub fn show(self, expr: &str) -> Self {
        self.attr("x-show", expr)
    }

    pub fn iff(self, expr: &str) -> Self {
        self.attr("x-if", expr)
    }

    pub fn for_each(self, expr: &str) -> Self {
        self.attr("x-for", expr)
    }

    pub fn key(self, expr: &str) -> Self {
        self.bind("key", expr)
    }

    pub fn model(self, expr: &str) -> Self {
        self.attr("x-model", expr)
    }

    pub fn kref(self, name: &str) -> Self {
        self.attr("x-ref", name)
    }

    pub fn init(self, expr: &str) -> Self {
        self.attr("x-init", expr)
    }

    pub fn effect(self, expr: &str) -> Self {
        self.attr("x-effect", expr)
    }

    pub fn widget(self, name: &str) -> Self {
        self.attr("x-component", name)
    }

    pub fn ignore(self) -> Self {
        self.attr("x-ignore", "")
    }


    pub fn class(self, c: &str) -> Self {
        self.attr("class", c)
    }

    pub fn icon(name: &str) -> Self {
        m("i").class(&format!("ph ph-{name}"))
    }

    pub fn icon_dyn(expr: &str) -> Self {
        m("i").bind("class", &format!("'ph ph-' + {expr}"))
    }

    pub fn host(name: &str, attrs: &[(&str, &str)]) -> Self {
        m("span").widget(name).at(attrs)
    }

    pub fn host_bound(name: &str, attrs: &[(&str, &str)]) -> Self {
        let mut node = m("span").widget(name);
        for (k, v) in attrs {
            node = node.bind(k, v);
        }
        node
    }


    pub fn child(mut self, node: Node) -> Self {
        self.children.push(node);
        self
    }

    pub fn kids(mut self, nodes: Vec<Node>) -> Self {
        self.children.extend(nodes);
        self
    }


    pub fn into_html(self) -> String {
        let mut out = String::new();
        self.emit(&mut out, 0);
        out
    }

    fn emit(&self, out: &mut String, depth: usize) {
        if self.text {
            out.push_str(&escape_text(&self.tag));
            return;
        }

        let pad = "  ".repeat(depth);
        if depth > 0 {
            out.push_str(&pad);
        }
        let _ = write!(out, "<{}", self.tag);
        for (k, v) in &self.attrs {
            if v.is_empty() && !k.starts_with('@') && !k.starts_with(':') && !k.starts_with("x-") {
                let _ = write!(out, " {k}");
            } else {
                let _ = write!(out, " {k}=\"{}\"", escape_attr(v));
            }
        }

        if VOID.contains(&self.tag.as_str()) {
            out.push('>');
            return;
        }
        out.push('>');

        if self.children.is_empty() {
            let _ = write!(out, "</{}>", self.tag);
            return;
        }

        let only_text = self.children.iter().all(|c| c.text);
        if only_text {
            for c in &self.children {
                c.emit(out, 0);
            }
        } else {
            out.push('\n');
            for c in &self.children {
                c.emit(out, depth + 1);
                out.push('\n');
            }
            if depth > 0 {
                out.push_str(&pad);
            }
        }
        let _ = write!(out, "</{}>", self.tag);
    }
}

impl std::fmt::Display for Node {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.clone_html())
    }
}

impl Node {
    fn clone_html(&self) -> String {
        let mut out = String::new();
        self.emit(&mut out, 0);
        out
    }
}

fn escape_attr(v: &str) -> String {
    v.replace('&', "&amp;").replace('"', "&quot;")
}

fn escape_text(v: &str) -> String {
    v.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
