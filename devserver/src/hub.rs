use std::collections::HashMap;
use std::net::TcpStream;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, SyncSender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tungstenite::{Error, Message};

use crate::state::log;

const POLL: Duration = Duration::from_millis(20);
const HEARTBEAT: Duration = Duration::from_secs(30);

#[derive(Default, Clone)]
pub struct Hub(Arc<Mutex<HashMap<u64, SyncSender<Queued>>>>);

#[derive(Clone)]
struct Queued { text: String, at: Instant }
impl Queued {
    fn fresh(&self, max_age: Option<Duration>) -> bool {
        max_age.is_none_or(|age|self.at.elapsed()<=age)
    }
}

static SEQ: AtomicU64 = AtomicU64::new(1);

impl Hub {
    fn register(&self, tx: SyncSender<Queued>) -> u64 {
        let id = SEQ.fetch_add(1, Ordering::SeqCst);
        self.0.lock().unwrap().insert(id, tx);
        id
    }

    fn remove(&self, id: u64) {
        self.0.lock().unwrap().remove(&id);
    }

    pub fn count(&self) -> usize {
        self.0.lock().unwrap().len()
    }

    pub fn broadcast(&self, text: &str) {
        let senders: Vec<SyncSender<Queued>> = self.0.lock().unwrap().values().cloned().collect();
        for tx in senders {
            let _ = tx.try_send(Queued {text:text.to_string(),at:Instant::now()});
        }
    }
}

pub type OnMessage = Arc<dyn Fn(&Arc<crate::state::State>, &str) + Send + Sync + 'static>;

pub type Hello = Arc<dyn Fn(&Hub) -> serde_json::Value + Send + Sync + 'static>;

pub struct WsRoute {
    pub label: String,
    pub hub: Hub,
    pub hello: Option<Hello>,
    pub on_message: Option<OnMessage>,
    pub max_pending: usize,
    pub max_age: Option<Duration>,
}

impl WsRoute {
    pub fn new(label: impl Into<String>) -> WsRoute {
        WsRoute {
            label: label.into(),
            hub: Hub::default(),
            hello: None,
            on_message: None,
            max_pending: 64,
            max_age: None,
        }
    }
}

pub fn session(stream: TcpStream, app: Arc<crate::state::State>, route: Arc<WsRoute>) {
    let hub = route.hub.clone();
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));

    let mut ws = match tungstenite::accept(stream) {
        Ok(ws) => ws,
        Err(err) => {
            log("warn", &format!("hmr handshake failed: {err}"));
            return;
        }
    };
    let _ = ws.get_ref().set_read_timeout(Some(POLL));

    if let Some(age)=route.max_age { let _=ws.get_ref().set_write_timeout(Some(age)); }
    let (tx, rx) = mpsc::sync_channel::<Queued>(route.max_pending.max(1));
    let id = hub.register(tx);

    if let Some(hello) = route.hello.as_ref() {
        if push(&mut ws, &hello(&hub).to_string()).is_err() {
            hub.remove(id);
            return;
        }
    }
    log(&route.label, &format!("client connected ({})", hub.count()));

    let mut last_beat = Instant::now();
    loop {
        loop {
            match rx.try_recv() {
                Ok(frame) => {
                    if !frame.fresh(route.max_age) {continue;}
                    if push(&mut ws, &frame.text).is_err() {
                        hub.remove(id);
                        return;
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    hub.remove(id);
                    return;
                }
            }
        }

        if last_beat.elapsed() >= HEARTBEAT {
            last_beat = Instant::now();
            let _ = ws.write(Message::Ping(Vec::new().into()));
        }
        let _ = ws.flush();

        match ws.read() {
            Ok(Message::Close(_)) => break,
            Ok(Message::Text(t)) => {
                if let Some(f) = route.on_message.as_ref() {
                    let text = t.to_string();
                    let st = Arc::clone(&app);
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        f(&st, &text)
                    }));
                }
            }
            Ok(_) => {}
            Err(Error::Io(e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(Error::WriteBufferFull(_)) => {}
            Err(_) => break,
        }
    }

    hub.remove(id);
    log(&route.label, &format!("client left ({})", hub.count()));
}

pub fn hmr_hello(boot_id: &str) -> Hello {
    let boot_id = boot_id.to_string();
    Arc::new(move |hub: &Hub| {
        serde_json::json!({
            "type": "connected",
            "bootId": boot_id,
            "server": "rustex1",
            "clients": hub.count(),
        })
    })
}

fn push<W: std::io::Read + std::io::Write>(
    ws: &mut tungstenite::WebSocket<W>,
    text: &str,
) -> Result<(), Error> {
    ws.write(Message::text(text.to_string()))?;
    ws.flush()
}
