//! The account while it is connected: login, game server, and records on their way.

use crate::app::Game;
use crate::net::login::{Login, Outcome};
use crate::net::session::{PlaySession, Progress, RETRY_SECONDS, submit};
use crate::net::socket::{Event, Socket};
use crate::ui::dialog::Question;
use crate::ui::toast::Kind;
use serde_json::Value;
use std::sync::mpsc::Receiver;

const NOTICE_MS: Option<f64> = Some(2000.0);
const SAVED_MS: Option<f64> = Some(3000.0);

#[derive(Default)]
pub struct Online {
    socket: Option<Socket>,
    /// The loss of the connection was announced
    is_out: bool,
    login: Option<Login>,
    records: Vec<Receiver<Progress>>,
}

impl Game {
    pub fn update_online(&mut self) {
        self.update_login();
        self.update_socket();
        self.update_records();
    }

    /* ---- Login ------------------------------------------------------------------- */

    pub fn sign_in(&mut self) {
        self.online.login = Login::start(&self.client);
        if self.online.login.is_some() {
            self.ask_login();
        } else {
            self.tell("login_failed_title", "login_failed");
        }
    }

    fn ask_login(&mut self) {
        let text = |key: &str| self.lang.get(key).to_owned();
        let question = Question {
            title: text("login_title"),
            message: text("login_message"),
            buttons: vec![text("login_open_again"), text("cancel")],
            is_waiting: true,
            ..Default::default()
        };
        self.dialog.ask(self.now, "login", question);
    }

    pub fn update_login(&mut self) {
        let Some(login) = &self.online.login else { return };
        if let Some(outcome) = login.poll() {
            self.online.login = None;
            self.dialog.close(self.now, "login");
            match outcome {
                Outcome::Done => self.account.load(&self.client),
                Outcome::Cancelled => {}
                Outcome::Failed => self.tell("login_failed_title", "login_failed"),
            }
            self.raise();
            return;
        }
        match self.dialog.take("login") {
            Some(answer) if answer.button == Some(0) => {
                login.open_again();
                self.ask_login();
            }
            Some(_) => self.online.login = None,
            None => {}
        }
    }

    pub fn sign_out(&mut self) {
        self.online.socket = None;
        self.online.is_out = false;
        self.account.sign_out(&self.client);
        self.library.forget_board();
        self.library.open_local_records(&self.client.link().storage);
    }

    /* ---- Game server ------------------------------------------------------------- */

    pub fn connect(&mut self) {
        self.online.socket = Some(Socket::connect(self.client.link()));
        self.online.is_out = false;
    }

    fn update_socket(&mut self) {
        while let Some(event) = self.online.socket.as_ref().and_then(Socket::next_event) {
            match event {
                Event::Connected => {
                    if std::mem::take(&mut self.online.is_out) {
                        self.notice(Kind::Success, "toast_connected", "socket_status_connected");
                    }
                }
                Event::Disconnected => {
                    self.online.is_out = true;
                    self.notice(Kind::Warning, "toast_disconnected", "socket_status_reconnecting");
                }
                Event::Failed => {
                    if !std::mem::replace(&mut self.online.is_out, true) {
                        self.notice(Kind::Error, "toast_connection_error", "socket_status_reconnecting");
                    }
                }
                Event::Unauthorized => {
                    self.sign_out();
                    self.tell("session_expired_title", "socket_connection_unauthorized");
                }
                Event::Conflict => {
                    self.sign_out();
                    self.tell("session_expired_title", "socket_connection_conflict");
                }
                Event::Achieved(list) => self.achievements.show(self.now, &self.lang, &list),
            }
        }
    }

    fn notice(&mut self, kind: Kind, title: &str, message: &str) {
        self.toasts.show(self.now, kind, self.lang.get(title), self.lang.get(message), NOTICE_MS);
    }

    fn tell(&mut self, title: &str, message: &str) {
        self.dialog.tell(self.now, self.lang.get(title), self.lang.get(message));
    }

    /* ---- Records ----------------------------------------------------------------- */

    /// Announce a play to the game server. None for a guest.
    pub fn start_session(&self, file_name: &str, difficulty: usize, rate: f64) -> Option<PlaySession> {
        let emitter = self.online.socket.as_ref()?.emitter().clone();
        Some(PlaySession::start(emitter, file_name, difficulty, rate))
    }

    pub fn submit(&mut self, session: Option<PlaySession>, record: Value) {
        self.toasts.replace(self.now, Kind::Info, self.lang.get("toast_uploading"), "", None);
        self.online.records.push(submit(&self.client, session, record));
    }

    fn update_records(&mut self) {
        let news: Vec<Progress> = self.online.records.iter().flat_map(Receiver::try_iter).collect();
        for progress in news {
            let why = |reason: Option<String>| reason.unwrap_or_else(|| self.lang.get("record_network").to_owned());
            match progress {
                Progress::Retrying { reason, attempt } => {
                    let delay = RETRY_SECONDS[attempt - 1];
                    let again = self
                        .lang
                        .get("record_retrying")
                        .replace("{sec}", &delay.to_string())
                        .replace("{try}", &attempt.to_string())
                        .replace("{max}", &RETRY_SECONDS.len().to_string());
                    let message = format!("{}\n{again}", why(reason));
                    let life = Some(delay as f64 * 1000.0);
                    self.toasts.replace(self.now, Kind::Warning, self.lang.get("toast_retrying"), &message, life);
                }
                Progress::Saved => {
                    self.toasts.replace(self.now, Kind::Success, self.lang.get("toast_saved"), "", SAVED_MS);
                    if let Some(nickname) = self.account.nickname() {
                        self.library.fetch_records(&self.client, nickname);
                    }
                    self.library.forget_board();
                }
                Progress::Failed { reason } => {
                    let message = format!("{}\n{}", self.lang.get("record_failed"), why(reason));
                    self.toasts.replace(self.now, Kind::Error, self.lang.get("toast_not_saved"), &message, None);
                }
            }
        }
    }
}
