use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use crate::build;
use crate::hub;
use crate::state::{log, State};

#[derive(Clone, Debug, Default)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub query: String,
    pub body: Vec<u8>,
    pub content_type: String,
    pub content_length: usize,
    pub headers: Vec<(String, String)>,
}

pub const DEFAULT_MAX_BODY: usize = 1 << 20;

pub const MAX_BODY: usize = DEFAULT_MAX_BODY;

pub struct Response {
    pub status: u16,
    pub body: serde_json::Value,
}

impl Response {
    pub fn new(status: u16, body: serde_json::Value) -> Response {
        Response { status, body }
    }
    pub fn ok(body: serde_json::Value) -> Response {
        Response { status: 200, body }
    }
    pub fn created(body: serde_json::Value) -> Response {
        Response { status: 201, body }
    }
    pub fn bad_request(msg: impl Into<String>) -> Response {
        Response {
            status: 400,
            body: serde_json::json!({ "ok": false, "error": msg.into() }),
        }
    }
    pub fn not_found(msg: impl Into<String>) -> Response {
        Response {
            status: 404,
            body: serde_json::json!({ "ok": false, "error": msg.into() }),
        }
    }
    pub fn server_error(msg: impl Into<String>) -> Response {
        Response {
            status: 500,
            body: serde_json::json!({ "ok": false, "error": msg.into() }),
        }
    }
}

impl From<serde_json::Value> for Response {
    fn from(body: serde_json::Value) -> Response {
        Response { status: 200, body }
    }
}

pub struct Stream<'a> {
    stream: &'a mut TcpStream,
    started: bool,
    finished: bool,
    status: u16,
    head_only: bool,
}

impl<'a> Stream<'a> {
    pub fn new(stream: &'a mut TcpStream) -> Stream<'a> {
        Stream {
            stream,
            started: false,
            finished: false,
            status: 0,
            head_only: false,
        }
    }

    pub fn start(&mut self, status: u16, headers: &[(&str, &str)]) -> std::io::Result<()> {
        if self.started {
            return Ok(());
        }
        let mut head = format!("HTTP/1.1 {status} {}\r\n", reason(status));
        for (name, value) in headers {
            if name.contains(['\r', '\n', ':']) || value.contains(['\r', '\n']) {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "invalid response header",
                ));
            }
            if ["content-length", "transfer-encoding", "connection"]
                .iter()
                .any(|n| name.eq_ignore_ascii_case(n))
            {
                continue;
            }
            head.push_str(&format!("{name}: {value}\r\n"));
        }
        if status == 204 || status == 304 {
            self.head_only = true;
        }
        if !self.head_only {
            head.push_str("Transfer-Encoding: chunked\r\n");
        }
        head.push_str("Connection: close\r\n\r\n");
        self.started = true;
        self.status = status;
        self.stream.write_all(head.as_bytes())
    }

    pub fn chunk(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        if !self.started {
            self.start(200, &[("content-type", "text/plain; charset=utf-8")])?;
        }
        if self.head_only {
            return Ok(());
        }
        self.stream
            .write_all(format!("{:x}\r\n", bytes.len()).as_bytes())?;
        self.stream.write_all(bytes)?;
        self.stream.write_all(b"\r\n")
    }

    pub fn empty(&mut self, status: u16) -> std::io::Result<()> {
        self.start(status, &[])?;
        self.finish()
    }

    pub fn json(&mut self, status: u16, body: &serde_json::Value) -> std::io::Result<()> {
        let text = body.to_string();
        self.start(status, &[("content-type", "application/json")])?;
        self.chunk(text.as_bytes())?;
        self.finish()
    }

    pub fn finish(&mut self) -> std::io::Result<()> {
        if self.finished {
            return Ok(());
        }
        if !self.started {
            return self.json(
                500,
                &serde_json::json!({"ok": false, "error": "raw handler returned without writing a response"}),
            );
        }
        self.finished = true;
        if self.head_only {
            return Ok(());
        }
        self.stream.write_all(b"0\r\n\r\n")
    }

    pub fn abort(&mut self) {
        self.finished = true;
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }

    pub fn disconnected(&mut self) -> bool {
        let old = self.stream.read_timeout().ok().flatten();
        let _ = self.stream.set_read_timeout(Some(Duration::from_millis(1)));
        let result = self.stream.peek(&mut [0u8; 1]);
        let _ = self.stream.set_read_timeout(old);
        match result {
            Ok(0) => true,
            Err(e) => !matches!(
                e.kind(),
                std::io::ErrorKind::WouldBlock
                    | std::io::ErrorKind::TimedOut
                    | std::io::ErrorKind::Interrupted
            ),
            _ => false,
        }
    }

    pub fn started(&self) -> bool {
        self.started
    }

    pub fn status(&self) -> u16 {
        self.status
    }
}

impl Request {
    pub fn json(&self) -> Option<serde_json::Value> {
        if self.body.is_empty() {
            return None;
        }
        serde_json::from_slice(&self.body).ok()
    }

    pub fn param(&self, key: &str) -> Option<String> {
        query_param(&self.query, key)
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        let name = name.to_ascii_lowercase();
        self.headers
            .iter()
            .find(|(k, _)| k == &name)
            .map(|(_, v)| v.as_str())
    }
}

pub fn serve(mut stream: TcpStream, state: Arc<State>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(60)));
    let _ = stream.set_nodelay(true);
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));
    let peer = stream.peer_addr().ok().map(|a| a.ip());

    let mut buf: Vec<u8> = Vec::with_capacity(2048);
    let head_deadline = std::time::Instant::now() + Duration::from_secs(30);
    let mut peek_len = 2048usize;
    let head_end = loop {
        let mut chunk = vec![0u8; peek_len];
        match stream.peek(&mut chunk) {
            Ok(0) => return,
            Ok(n) => {
                chunk.truncate(n);
                buf.clear();
                buf.extend_from_slice(&chunk);
                if let Some(pos) = find_head_end(&buf) {
                    break pos;
                }
                if buf.len() >= 64 * 1024 {
                    let _ = respond(&mut stream, 431, "text/plain; charset=utf-8", b"", false);
                    return;
                }
                if n == peek_len {
                    peek_len = (peek_len * 2).min(64 * 1024);
                } else {
                    std::thread::sleep(Duration::from_millis(2));
                }
                if std::time::Instant::now() >= head_deadline {
                    let _ = respond(
                        &mut stream,
                        408,
                        "text/plain",
                        b"request head timeout",
                        false,
                    );
                    return;
                }
            }
            Err(_) => return,
        }
    };

    let text = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let Some(mut req) = parse_request(&text) else {
        let _ = respond(
            &mut stream,
            400,
            "text/plain; charset=utf-8",
            b"bad request",
            false,
        );
        return;
    };

    state
        .requests
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);

    let looks_like_upgrade = wants_websocket_upgrade(&text);

    if looks_like_upgrade {
        match state.ws_route(&req.path) {
            Some(route) => {
                if let Some(g) = state.gate.get() {
                    if !g.early(&req, peer) {
                        return;
                    }
                }
                hub::session(stream, Arc::clone(&state), route);
                return;
            }
            None => {
                let _ = stream.write_all(
                    b"HTTP/1.1 426 Upgrade Required\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                );
                return;
            }
        }
    }

    let head_only = req.method == "HEAD";

    if head_end > 0 {
        let mut drained = vec![0u8; head_end];
        let _ = stream.read_exact(&mut drained);
    }
    if req.header("transfer-encoding").is_some() {
        let _ = respond(
            &mut stream,
            501,
            "application/json",
            b"{\"error\":\"chunked request bodies are not supported; send Content-Length\"}",
            head_only,
        );
        return;
    }
    if req.content_length > 0 {
        if req
            .header("expect")
            .is_some_and(|v| v.eq_ignore_ascii_case("100-continue"))
            && req.content_length <= state.config.max_body_bytes
        {
            let _ = stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
        }
        let limit = state.config.max_body_bytes;
        if req.content_length > limit {
            let msg = format!(
                "request body is {} bytes; this server accepts at most {} \
                 (raise maxBodyBytes in rustex1.json)",
                req.content_length, limit
            );
            log(
                "warn",
                &format!("{} {} → 413 {}", req.method, req.path, msg),
            );
            let _ = respond(
                &mut stream,
                413,
                "application/json",
                format!("{{\"ok\":false,\"error\":\"{msg}\"}}").as_bytes(),
                head_only,
            );
            return;
        }
        req.body = vec![0u8; req.content_length];
        if stream.read_exact(&mut req.body).is_err() {
            return;
        }
    }

    if let Some(g) = state.gate.get() {
        match g.handle(&req, peer) {
            crate::GateVerdict::Allow => {}
            crate::GateVerdict::HangUp => return,
            crate::GateVerdict::Reply(r) => {
                let mut head = format!(
                    "HTTP/1.1 {} {}\r\ncontent-type: {}\r\ncontent-length: {}\r\nconnection: close\r\n",
                    r.status,
                    reason_phrase(r.status),
                    r.content_type,
                    if head_only { 0 } else { r.body.len() },
                );
                for (k, v) in &r.headers {
                    head.push_str(k);
                    head.push_str(": ");
                    head.push_str(v);
                    head.push_str("\r\n");
                }
                head.push_str("\r\n");
                let _ = stream.write_all(head.as_bytes());
                if !head_only {
                    let _ = stream.write_all(&r.body);
                }
                return;
            }
        }
    }

    let result = route(&mut stream, &req, &state, head_only);
    if let Err(e) = result {
        log("warn", &format!("{} {} → {}", req.method, req.path, e));
    }
}

fn find_head_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n").map(|p| p + 4)
}

fn reason_phrase(status: u16) -> &'static str {
    match status {
        200 => "OK",
        204 => "No Content",
        302 => "Found",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        _ => "",
    }
}

fn wants_websocket_upgrade(head: &str) -> bool {
    head.lines().skip(1).any(|line| match line.split_once(':') {
        Some((k, v)) => {
            k.trim().eq_ignore_ascii_case("upgrade")
                && v.trim()
                    .split(',')
                    .any(|p| p.trim().eq_ignore_ascii_case("websocket"))
        }
        None => false,
    })
}

fn parse_request(text: &str) -> Option<Request> {
    let mut lines = text.lines();
    let request_line = lines.next()?.trim();
    let mut parts = request_line.split_whitespace();
    let method = parts.next()?.to_uppercase();
    let target = parts.next()?;

    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), q.to_string()),
        None => (target.to_string(), String::new()),
    };

    let mut content_length = 0usize;
    let mut content_type = String::new();
    let mut headers: Vec<(String, String)> = Vec::new();
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let name = name.trim().to_ascii_lowercase();
        let value = value.trim().to_string();
        match name.as_str() {
            "content-length" => {
                if headers.iter().any(|(k, _)| k == "content-length") {
                    return None;
                }
                content_length = value.parse().ok()?;
                headers.push((name, value));
            }
            "content-type" => content_type = value.clone(),
            _ => {
                if name == "authorization" && headers.iter().any(|(k, _)| k == "authorization") {
                    return None;
                }
                headers.push((name, value));
            }
        }
    }
    if !content_type.is_empty() {
        headers.push(("content-type".to_string(), content_type.clone()));
    }

    Some(Request {
        method,
        path: percent_decode(&path),
        query,
        body: Vec::new(),
        content_type,
        content_length,
        headers,
    })
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("00");
                out.push(u8::from_str_radix(hex, 16).unwrap_or(b'%'));
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn query_param(query: &str, key: &str) -> Option<String> {
    query.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        (k == key).then(|| percent_decode(v))
    })
}

fn route(
    stream: &mut TcpStream,
    req: &Request,
    state: &Arc<State>,
    head_only: bool,
) -> std::io::Result<()> {
    if req.method == "OPTIONS" {
        return respond_extra(
            stream,
            204,
            "text/plain",
            b"",
            head_only,
            &[
                ("Access-Control-Allow-Origin", "*"),
                ("Access-Control-Allow-Methods", "GET, POST, OPTIONS"),
                ("Access-Control-Allow-Headers", "content-type"),
            ],
        );
    }

    if let Some(handler) = state.api.get(&req.path) {
        if matches!(
            req.method.as_str(),
            "GET" | "HEAD" | "POST" | "PUT" | "PATCH" | "DELETE"
        ) {
            let resp = handler(state, req);
            return json_response(stream, resp.status, &resp.body, head_only);
        }
    }

    match (req.method.as_str(), req.path.as_str()) {
        ("GET" | "HEAD", "/api/status") => {
            let activity = state.activity.lock().unwrap().clone();
            let last_error = state.last_error.lock().unwrap().clone();
            let (js, wasm) = state.config.pkg_urls();
            let json = serde_json::json!({
                "ok": true,
                "app": state.config.name,
                "server": "rustex1-devserver",
                "version": env!("CARGO_PKG_VERSION"),
                "port": state.config.port,
                "bootId": state.boot_id,
                "uptimeS": state.uptime_s(),
                "requests": state.requests.load(std::sync::atomic::Ordering::Relaxed),
                "clients": state.hub.count(),
                "root": state.config.root.display().to_string(),
                "wasmPackage": state.config.app.package,
                "wasmProfile": state.config.app.profile,
                "watching": {
                    "wasm": state.config.app.watch,
                    "server": state.config.server.watch,
                    "static": state.config.static_watch.iter().map(|p| rel(state, p)).collect::<Vec<_>>(),
                },
                "building": activity.map(|a| serde_json::json!({
                    "target": a.target, "trigger": a.trigger,
                    "elapsedMs": State::now_ms() - a.started_ms,
                })),
                "lastError": last_error,
                "artifacts": [js, wasm],
            });
            return json_response(stream, 200, &json, head_only);
        }
        ("GET" | "HEAD", "/api/config") => {
            let (js, wasm) = state.config.pkg_urls();
            return json_response(
                stream,
                200,
                &serde_json::json!({
                    "app": state.config.name,
                    "dev": !state.production(),
                    "pkgJs": js,
                    "pkgWasm": wasm,
                    "hmrPath": "/__m_hmr",
                    "bootId": state.boot_id,
                }),
                head_only,
            );
        }
        ("GET" | "HEAD", "/api/builds") => {
            let limit = query_param(&req.query, "limit")
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(20)
                .min(60);
            let builds = state.builds.lock().unwrap();
            let items: Vec<serde_json::Value> = builds
                .iter()
                .rev()
                .take(limit)
                .map(|b| {
                    serde_json::json!({
                        "seq": b.seq, "target": b.target, "atMs": b.at_ms, "ms": b.duration_ms,
                        "ok": b.ok, "trigger": b.trigger, "error": b.error,
                    })
                })
                .collect();
            return json_response(
                stream,
                200,
                &serde_json::json!({ "builds": items }),
                head_only,
            );
        }
        ("POST", "/api/rebuild") => {
            let out = build::rebuild_wasm(state, &["POST /api/rebuild".to_string()]);
            return json_response(
                stream,
                if out.ok { 200 } else { 500 },
                &serde_json::json!({
                    "ok": out.ok, "ms": out.ms, "changed": out.changed, "error": out.error,
                }),
                head_only,
            );
        }
        ("POST", "/api/restart") => {
            let state = Arc::clone(state);
            let _ = json_response(
                stream,
                200,
                &serde_json::json!({ "ok": true, "restarting": true }),
                head_only,
            );
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(250));
                build::restart(&state);
            });
            return Ok(());
        }
        _ => {}
    }

    if let Some(handler) = state.raw_handler(&req.path) {
        let mut out = Stream::new(stream);
        out.head_only = head_only;
        handler(state, req, &mut out);
        return out.finish();
    }

    if state.json_only_match(&req.path) {
        let error = if req.path.starts_with("/api/") {
            format!(
                "no route for {} {} — register it with Server::api()",
                req.method, req.path
            )
        } else {
            format!("no route for {} {}", req.method, req.path)
        };
        return json_response(
            stream,
            404,
            &serde_json::json!({
                "ok": false,
                "error": error,
            }),
            head_only,
        );
    }

    if req.method != "GET" && req.method != "HEAD" {
        return respond(
            stream,
            405,
            "text/plain; charset=utf-8",
            b"method not allowed",
            head_only,
        );
    }

    match static_file(state, &req.path) {
        Some((src, mime)) => {
            let body: std::borrow::Cow<[u8]> = match src {
                StaticSource::Disk(p) => std::fs::read(&p)?.into(),
                StaticSource::Embedded(b) => b.into(),
            };
            respond_extra(
                stream,
                200,
                &mime,
                &body,
                head_only,
                &[("Cache-Control", "no-store")],
            )
        }
        None => respond(
            stream,
            404,
            "text/plain; charset=utf-8",
            format!("404 {}\n", req.path).as_bytes(),
            head_only,
        ),
    }
}

fn rel(state: &State, p: &PathBuf) -> String {
    p.strip_prefix(&state.config.root)
        .map(|r| r.to_string_lossy().to_string())
        .unwrap_or_else(|_| p.display().to_string())
}

enum StaticSource {
    Disk(PathBuf),
    Embedded(&'static [u8]),
}

fn static_file(state: &State, url_path: &str) -> Option<(StaticSource, String)> {
    let rel = url_path.trim_start_matches('/');
    if rel.split('/').any(|seg| seg == "..") {
        return None;
    }
    let no_ext = Path::new(rel).extension().is_none();

    // Embedded roots first (production / single-binary mode): serve straight
    // from the binary's memory, no disk involved.
    for dir in &state.embedded {
        if let Some(f) = dir.get_file(rel) {
            return Some((
                StaticSource::Embedded(f.contents()),
                mime_type(Path::new(rel)).to_string(),
            ));
        }
        if dir.get_dir(rel).is_some() {
            let idx = format!("{rel}/index.html");
            if let Some(f) = dir.get_file(&idx) {
                return Some((
                    StaticSource::Embedded(f.contents()),
                    mime_type(Path::new(&idx)).to_string(),
                ));
            }
        }
    }
    // SPA fallback: extensionless route paths resolve to the embedded index.html.
    if no_ext {
        if let Some(f) = state
            .embedded
            .iter()
            .find_map(|d| d.get_file("index.html"))
        {
            return Some((
                StaticSource::Embedded(f.contents()),
                mime_type(Path::new("index.html")).to_string(),
            ));
        }
    }

    // Disk roots (dev mode).
    let mut fallback = None;
    for root in &state.config.statics {
        let mut candidate = root.join(rel);
        if candidate.is_dir() {
            candidate = candidate.join("index.html");
        }
        if candidate.is_file() {
            let mime = mime_type(&candidate).to_string();
            return Some((StaticSource::Disk(candidate), mime));
        }
        if fallback.is_none() && no_ext {
            let index = root.join("index.html");
            if index.is_file() {
                fallback = Some(index);
            }
        }
    }

    fallback.map(|p| {
        let mime = mime_type(&p).to_string();
        (StaticSource::Disk(p), mime)
    })
}

fn mime_type(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "wasm" => "application/wasm",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn json_response(
    stream: &mut TcpStream,
    status: u16,
    value: &serde_json::Value,
    head: bool,
) -> std::io::Result<()> {
    let body = value.to_string();
    respond_extra(
        stream,
        status,
        "application/json; charset=utf-8",
        body.as_bytes(),
        head,
        &[
            ("Cache-Control", "no-store"),
            ("Access-Control-Allow-Origin", "*"),
        ],
    )
}

fn respond(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &[u8],
    head: bool,
) -> std::io::Result<()> {
    respond_extra(
        stream,
        status,
        content_type,
        body,
        head,
        &[("Cache-Control", "no-store")],
    )
}

fn respond_extra(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &[u8],
    head: bool,
    extra: &[(&str, &str)],
) -> std::io::Result<()> {
    let mut out = Vec::with_capacity(body.len() + 256);
    out.extend_from_slice(format!("HTTP/1.1 {} {}\r\n", status, reason(status)).as_bytes());
    out.extend_from_slice(format!("Content-Type: {content_type}\r\n").as_bytes());
    out.extend_from_slice(format!("Content-Length: {}\r\n", body.len()).as_bytes());
    for (k, v) in extra {
        out.extend_from_slice(format!("{k}: {v}\r\n").as_bytes());
    }
    out.extend_from_slice(b"Connection: close\r\n\r\n");
    if !head {
        out.extend_from_slice(body);
    }
    stream.write_all(&out)?;
    stream.flush()
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        413 => "Content Too Large",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "OK",
    }
}
