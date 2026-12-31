//! Connection to the game server: Socket.IO 4 over a WinHTTP WebSocket.

use super::client::{Link, Task};
use super::http::{Handle, NetError, Request, Url, status_of};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::Win32::Networking::WinHttp::*;

const PATH: &str = "/socket.io/?EIO=4&transport=websocket";
const SWITCHING_PROTOCOLS: u16 = 101;
const NORMAL_CLOSURE: u16 = 1000;
const RETRY_MS: u64 = 1000;
const MAX_RETRY_MS: u64 = 5000;
const CHUNK: usize = 16 << 10;

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Connected,
    Disconnected,
    /// A connection could not be made
    Failed,
    /// The server does not know the session
    Unauthorized,
    /// The account connected from somewhere else
    Conflict,
    /// Achievements that were just reached
    Achieved(Value),
}

/* ---- Packets ------------------------------------------------------------------ */

#[derive(Debug, PartialEq)]
enum Packet {
    /// The transport is open
    Open,
    Ping,
    Connected,
    Refused {
        is_unauthorized: bool,
    },
    Dropped,
    Event(String, Value),
    Ack(u64, Value),
    Other,
}

impl Packet {
    fn parse(text: &str) -> Self {
        let rest = |prefix: &str| text.strip_prefix(prefix);
        if let Some(body) = rest("42") {
            let start = body.find('[').unwrap_or(body.len());
            return match serde_json::from_str::<Value>(&body[start..]) {
                Ok(Value::Array(mut items)) if items.first().is_some_and(Value::is_string) => {
                    let data = if items.len() > 1 { items.swap_remove(1) } else { Value::Null };
                    Self::Event(items[0].as_str().unwrap_or_default().to_owned(), data)
                }
                _ => Self::Other,
            };
        }
        if let Some(body) = rest("43") {
            let start = body.find('[').unwrap_or(body.len());
            let data =
                serde_json::from_str::<Vec<Value>>(&body[start..]).ok().and_then(|items| items.into_iter().next());
            return match (body[..start].parse(), data) {
                (Ok(id), Some(data)) => Self::Ack(id, data),
                _ => Self::Other,
            };
        }
        if let Some(body) = rest("44") {
            let error: Value = serde_json::from_str(body).unwrap_or_default();
            let is_unauthorized = error["message"] == "unauthorized" || error["data"]["code"] == "unauthorized";
            return Self::Refused { is_unauthorized };
        }
        match text.as_bytes() {
            [b'0', ..] => Self::Open,
            [b'2', ..] => Self::Ping,
            [b'4', b'0', ..] => Self::Connected,
            [b'4', b'1', ..] | [b'1', ..] => Self::Dropped,
            _ => Self::Other,
        }
    }
}

fn event_text(id: Option<u64>, name: &str, data: &Value) -> String {
    let id = id.map(|id| id.to_string()).unwrap_or_default();
    format!("42{id}{}", json!([name, data]))
}

/* ---- Transport ---------------------------------------------------------------- */

struct Wire {
    socket: Handle,
    _connection: Handle,
}

fn checked(code: u32) -> Result<(), NetError> {
    if code == 0 { Ok(()) } else { Err(NetError::Transport(code)) }
}

impl Wire {
    fn open(link: &Link) -> Result<Self, NetError> {
        let url = format!("{}{PATH}", link.addresses.game);
        Url::parse(&url)?;
        let mut headers = vec![("Origin", link.addresses.origin.clone())];
        headers.extend(link.cookie().map(|cookie| ("Cookie", cookie)));
        let request = Request { method: "GET", url: &url, headers, body: Vec::new() };
        let (connection, handle) = link.http.open(&request, true)?;
        let status = status_of(&handle)?;
        if status != SWITCHING_PROTOCOLS {
            return Err(NetError::Status(status));
        }
        // SAFETY: the request has answered with 101, and the new handle is checked.
        let socket = Handle::checked(unsafe { WinHttpWebSocketCompleteUpgrade(handle.0, None) })?;
        Ok(Self { socket, _connection: connection })
    }

    fn send(&self, text: &str) -> Result<(), NetError> {
        let bytes = Some(text.as_bytes());
        // SAFETY: the handle is open and the call is over before `text` is dropped.
        checked(unsafe { WinHttpWebSocketSend(self.socket.0, WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE, bytes) })
    }

    /// Wait for a message. None: the server closed the connection.
    fn receive(&self) -> Result<Option<String>, NetError> {
        let mut message = Vec::new();
        loop {
            let start = message.len();
            message.resize(start + CHUNK, 0);
            let (mut read, mut kind) = (0, WINHTTP_WEB_SOCKET_BUFFER_TYPE::default());
            // SAFETY: the buffer has room for CHUNK bytes from `start`.
            let code = unsafe {
                let buffer = message[start..].as_mut_ptr().cast();
                WinHttpWebSocketReceive(self.socket.0, buffer, CHUNK as u32, &mut read, &mut kind)
            };
            checked(code)?;
            message.truncate(start + read as usize);
            match kind {
                WINHTTP_WEB_SOCKET_CLOSE_BUFFER_TYPE => return Ok(None),
                WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE | WINHTTP_WEB_SOCKET_BINARY_MESSAGE_BUFFER_TYPE => {
                    return String::from_utf8(message).map(Some).map_err(|_| NetError::BadBody);
                }
                _ => {}
            }
        }
    }

    /// Say goodbye, which ends `receive` once the server has answered.
    fn shut(&self) {
        // SAFETY: the handle is open.
        unsafe { WinHttpWebSocketShutdown(self.socket.0, NORMAL_CLOSURE, None, 0) };
    }
}

/* ---- Socket ------------------------------------------------------------------- */

enum Order {
    Say(String),
    Leave,
}

struct Shared {
    link: Arc<Link>,
    wire: Mutex<Option<Arc<Wire>>>,
    is_connected: AtomicBool,
    is_closed: AtomicBool,
    acks: Mutex<HashMap<u64, Sender<Value>>>,
    next_ack: AtomicU64,
    outbox: Sender<Order>,
}

impl Shared {
    fn wire(&self) -> Option<Arc<Wire>> {
        self.wire.lock().ok()?.clone()
    }

    fn set_wire(&self, wire: Option<Arc<Wire>>) {
        if let Ok(mut slot) = self.wire.lock() {
            *slot = wire;
        }
    }

    fn say(&self, text: String) {
        let _ = self.outbox.send(Order::Say(text));
    }

    fn is_closed(&self) -> bool {
        self.is_closed.load(Ordering::Acquire)
    }

    fn forget_acks(&self) {
        if let Ok(mut acks) = self.acks.lock() {
            acks.clear();
        }
    }
}

/// Sends events of a play. Kept by work that goes on after the socket was replaced.
#[derive(Clone)]
pub struct Emitter(Arc<Shared>);

impl Emitter {
    pub fn is_connected(&self) -> bool {
        self.0.is_connected.load(Ordering::Acquire)
    }

    pub fn emit(&self, name: &str, data: &Value) {
        if self.is_connected() {
            self.0.say(event_text(None, name, data));
        }
    }

    /// Send an event the server answers. The task is gone without a connection.
    pub fn request(&self, name: &str, data: &Value) -> Task<Value> {
        if !self.is_connected() {
            return Task::Gone;
        }
        let (sender, receiver) = channel();
        let id = self.0.next_ack.fetch_add(1, Ordering::Relaxed);
        if let Ok(mut acks) = self.0.acks.lock() {
            acks.insert(id, sender);
        }
        self.0.say(event_text(Some(id), name, data));
        Task::Running(receiver)
    }
}

pub struct Socket {
    emitter: Emitter,
    events: Receiver<Event>,
}

impl Socket {
    pub fn connect(link: &Arc<Link>) -> Self {
        let (outbox, orders) = channel();
        let (sender, events) = channel();
        let shared = Arc::new(Shared {
            link: link.clone(),
            wire: Mutex::default(),
            is_connected: AtomicBool::new(false),
            is_closed: AtomicBool::new(false),
            acks: Mutex::default(),
            next_ack: AtomicU64::new(0),
            outbox,
        });
        let writer = shared.clone();
        let _ = std::thread::Builder::new().name("socket out".into()).spawn(move || {
            for order in orders {
                let wire = writer.wire();
                match (order, wire) {
                    (Order::Say(text), Some(wire)) => {
                        if wire.send(&text).is_err() {
                            wire.shut();
                        }
                    }
                    (Order::Say(_), None) => {}
                    (Order::Leave, wire) => {
                        if let Some(wire) = wire {
                            let _ = wire.send("41");
                            wire.shut();
                        }
                        return;
                    }
                }
            }
        });
        let reader = shared.clone();
        let _ = std::thread::Builder::new().name("socket in".into()).spawn(move || keep_connected(&reader, &sender));
        Self { emitter: Emitter(shared), events }
    }

    pub fn emitter(&self) -> &Emitter {
        &self.emitter
    }

    pub fn next_event(&self) -> Option<Event> {
        self.events.try_recv().ok()
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        let shared = &self.emitter.0;
        shared.is_closed.store(true, Ordering::Release);
        shared.is_connected.store(false, Ordering::Release);
        let _ = shared.outbox.send(Order::Leave);
    }
}

fn keep_connected(shared: &Shared, events: &Sender<Event>) {
    let mut tries = 0;
    while !shared.is_closed() {
        if let Ok(wire) = Wire::open(&shared.link) {
            let wire = Arc::new(wire);
            shared.set_wire(Some(wire.clone()));
            if shared.is_closed() {
                wire.shut();
                return;
            }
            let is_refused = converse(shared, &wire, events);
            shared.set_wire(None);
            let was_connected = shared.is_connected.swap(false, Ordering::AcqRel);
            shared.forget_acks();
            if shared.is_closed() || is_refused {
                return;
            }
            if was_connected {
                tries = 0;
                let _ = events.send(Event::Disconnected);
            } else {
                let _ = events.send(Event::Failed);
            }
        } else {
            let _ = events.send(Event::Failed);
        }
        let delay = (RETRY_MS << tries.min(8)).min(MAX_RETRY_MS);
        tries += 1;
        std::thread::sleep(Duration::from_millis(delay));
    }
}

/// Read messages until the connection ends. Returns whether it must not be made again.
fn converse(shared: &Shared, wire: &Wire, events: &Sender<Event>) -> bool {
    while let Ok(Some(text)) = wire.receive() {
        match Packet::parse(&text) {
            Packet::Open => shared.say("40".into()),
            Packet::Ping => shared.say("3".into()),
            Packet::Connected => {
                shared.is_connected.store(!shared.is_closed(), Ordering::Release);
                let _ = events.send(Event::Connected);
            }
            Packet::Refused { is_unauthorized: true } => {
                let _ = events.send(Event::Unauthorized);
                return true;
            }
            Packet::Refused { .. } | Packet::Dropped => {
                wire.shut();
                return false;
            }
            Packet::Ack(id, data) => {
                let waiting = shared.acks.lock().ok().and_then(|mut acks| acks.remove(&id));
                if let Some(waiting) = waiting {
                    let _ = waiting.send(data);
                }
            }
            Packet::Event(name, data) => {
                let event = match name.as_str() {
                    "connection:conflict" => Event::Conflict,
                    "connection:unauthorized" => Event::Unauthorized,
                    "achievement" => {
                        let list = data.as_str().and_then(|text| serde_json::from_str(text).ok());
                        Event::Achieved(list.unwrap_or(data))
                    }
                    _ => continue,
                };
                let is_over = matches!(event, Event::Conflict | Event::Unauthorized);
                let _ = events.send(event);
                if is_over {
                    wire.shut();
                    return true;
                }
            }
            Packet::Other => {}
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_packets() {
        assert_eq!(Packet::parse(r#"0{"sid":"a","pingInterval":25000}"#), Packet::Open);
        assert_eq!(Packet::parse("2"), Packet::Ping);
        assert_eq!(Packet::parse(r#"40{"sid":"b"}"#), Packet::Connected);
        assert_eq!(Packet::parse("41"), Packet::Dropped);
        assert_eq!(
            Packet::parse(r#"44{"message":"unauthorized","data":{"code":"unauthorized"}}"#),
            Packet::Refused { is_unauthorized: true }
        );
        assert_eq!(Packet::parse(r#"44{"message":"busy"}"#), Packet::Refused { is_unauthorized: false });
        assert_eq!(
            Packet::parse(r#"42["achievement","[1]"]"#),
            Packet::Event("achievement".into(), Value::String("[1]".into()))
        );
        assert_eq!(
            Packet::parse(r#"42["connection:conflict"]"#),
            Packet::Event("connection:conflict".into(), Value::Null)
        );
        assert_eq!(Packet::parse(r#"4312[{"ok":true}]"#), Packet::Ack(12, json!({ "ok": true })));
        assert_eq!(Packet::parse("42oops"), Packet::Other);
    }

    #[test]
    fn writes_events() {
        assert_eq!(event_text(None, "play:pause", &json!({ "playId": "a" })), r#"42["play:pause",{"playId":"a"}]"#);
        assert_eq!(event_text(Some(3), "play:end", &json!({ "playId": "a" })), r#"423["play:end",{"playId":"a"}]"#);
    }
}
