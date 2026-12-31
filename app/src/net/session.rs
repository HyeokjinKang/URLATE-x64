//! A play as the game server follows it, and the record sent after it.

use super::client::{Client, Link, Task};
use super::http::NetError;
use super::socket::Emitter;
use serde_json::{Value, json};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

const ACK_WAIT: Duration = Duration::from_secs(3);
pub const RETRY_SECONDS: [u64; 4] = [2, 5, 10, 20];

pub struct PlaySession {
    emitter: Emitter,
    starting: Task<Value>,
    id: Option<String>,
}

fn id_of(reply: &Value) -> Option<String> {
    if reply["ok"] == true { reply["playId"].as_str().map(str::to_owned) } else { None }
}

impl PlaySession {
    pub fn start(emitter: Emitter, file_name: &str, difficulty: usize, rate: f64) -> Self {
        let play = json!({ "fileName": file_name, "difficultySelection": difficulty + 1, "rate": rate });
        let starting = emitter.request("play:start", &play);
        Self { emitter, starting, id: None }
    }

    fn emit(&mut self, name: &str) {
        if let Some(reply) = self.starting.take() {
            self.id = id_of(&reply);
        }
        if let Some(id) = &self.id {
            self.emitter.emit(name, &json!({ "playId": id }));
        }
    }

    pub fn pause(&mut self) {
        self.emit("play:pause");
    }

    pub fn resume(&mut self) {
        self.emit("play:resume");
    }

    /// Tell the server that the play is over, and return its id. Blocks.
    fn end(self) -> Option<String> {
        let id = self.id.or_else(|| id_of(&self.starting.wait(ACK_WAIT)?))?;
        self.emitter.request("play:end", &json!({ "playId": id })).wait(ACK_WAIT);
        Some(id)
    }
}

/* ---- Record ------------------------------------------------------------------- */

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Progress {
    /// Trying again in a moment. No reason: the server could not be reached.
    Retrying {
        reason: Option<String>,
        attempt: usize,
    },
    Saved,
    Failed {
        reason: Option<String>,
    },
}

/// Send the record of a finished play, again if the server is busy or out of reach.
pub fn submit(client: &Client, session: Option<PlaySession>, mut record: Value) -> Receiver<Progress> {
    let (progress, receiver) = channel();
    client.send(move |link| {
        record["playId"] = session.and_then(PlaySession::end).into();
        send(link, &record, &progress);
    });
    receiver
}

fn send(link: &Link, record: &Value, progress: &Sender<Progress>) {
    let mut delays = RETRY_SECONDS.iter();
    let mut attempt = 0;
    loop {
        let (reason, can_retry) = match try_once(link, record) {
            Ok(()) => {
                let _ = progress.send(Progress::Saved);
                return;
            }
            Err(failure) => failure,
        };
        let Some(delay) = delays.next().filter(|_| can_retry) else {
            let _ = progress.send(Progress::Failed { reason });
            return;
        };
        attempt += 1;
        let _ = progress.send(Progress::Retrying { reason, attempt });
        std::thread::sleep(Duration::from_secs(*delay));
    }
}

/// Send the record once. A failure comes with its reason and whether trying again can help.
fn try_once(link: &Link, record: &Value) -> Result<(), (Option<String>, bool)> {
    let response = match link.call("PUT", "/playRecord", Some(record)) {
        Ok(response) => response,
        Err(NetError::BadUrl | NetError::BadBody) => return Err((None, false)),
        Err(_) => return Err((None, true)),
    };
    let answer: Value = serde_json::from_slice(&response.body).unwrap_or_default();
    if answer["result"] == "success" {
        return Ok(());
    }
    let text = |name: &str| answer[name].as_str().map(str::to_owned);
    let reason = text("description").or_else(|| text("error")).unwrap_or_else(|| format!("HTTP {}", response.status));
    Err((Some(reason), response.status >= 500 || response.status == 429))
}
