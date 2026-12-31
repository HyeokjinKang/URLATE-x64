//! Who is playing: a guest, or an account of the site.

use crate::app::Pending;
use crate::net::api::User;
use crate::net::client::Client;
use crate::net::http::NetError;
use crate::settings::{Device, Select, Settings};
use serde_json::{Value, json};

const USER_FILE: &str = "user.json";
const UNAUTHORIZED: u16 = 401;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum News {
    /// The account was read, now or from the last time
    Arrived,
    /// The session is no longer valid
    Expired,
    Failed,
}

#[derive(Default)]
pub struct Account {
    pub user: Option<User>,
    /// Settings as the server keeps them, with what only the web pages use
    remote: Value,
    task: Option<Pending<User>>,
}

impl Account {
    pub fn nickname(&self) -> Option<&str> {
        self.user.as_ref().map(|user| user.nickname.as_str())
    }

    pub fn is_guest(&self) -> bool {
        self.user.is_none()
    }

    pub fn is_loading(&self) -> bool {
        self.task.is_some()
    }

    pub fn load(&mut self, client: &Client) {
        if client.has_session() {
            self.task = Some(client.run(|link| link.user()));
        }
    }

    pub fn update(&mut self, client: &Client) -> Option<News> {
        let answer = self.task.as_mut().and_then(Pending::take)?;
        self.task = None;
        let storage = &client.link().storage;
        match answer {
            Ok(user) => {
                storage.save(USER_FILE, &user);
                self.accept(user);
                Some(News::Arrived)
            }
            Err(NetError::Status(UNAUTHORIZED)) => {
                self.leave(client);
                Some(News::Expired)
            }
            Err(_) => {
                self.accept(storage.load(USER_FILE)?);
                Some(News::Failed)
            }
        }
    }

    fn accept(&mut self, user: User) {
        self.remote = serde_json::from_str(&user.settings).unwrap_or_default();
        self.user = Some(user);
    }

    /// Forget the account on this computer.
    pub fn leave(&mut self, client: &Client) {
        self.user = None;
        self.task = None;
        self.remote = Value::Null;
        let link = client.link();
        link.storage.remove(USER_FILE);
        link.set_session(None);
    }

    /// End the session on the server as well.
    pub fn sign_out(&mut self, client: &Client) {
        if let Some(cookie) = client.link().cookie() {
            client.send(move |link| {
                let _ = link.call_as(Some(cookie), "GET", "/auth/logout", None);
            });
        }
        self.leave(client);
    }

    /// Settings of the account, or None for a guest.
    pub fn settings(&self) -> Option<Settings> {
        self.user.as_ref().and_then(|user| Settings::parse(&user.settings))
    }

    /// Send the settings, leaving what depends on the computer as the server has it.
    pub fn send_settings(&mut self, client: &Client, settings: &Settings) {
        let Some(user) = &mut self.user else { return };
        let Ok(mut value) = serde_json::to_value(settings) else { return };
        for (group, name) in Device::REMOTE_FIELDS {
            if let Some(kept) = self.remote.get(group).and_then(|group| group.get(name)) {
                value[group][name] = kept.clone();
            }
        }
        if value == self.remote {
            return;
        }
        user.settings = value.to_string();
        client.link().storage.save(USER_FILE, user);
        self.remote = value.clone();
        client.send(move |link| {
            let _ = link.put_json("/settings", &json!({ "settings": value }));
        });
    }

    pub fn send_select(&self, client: &Client, select: &Select) {
        if self.is_guest() {
            return;
        }
        let Ok(value) = serde_json::to_value(select) else { return };
        client.send(move |link| {
            let _ = link.put_json("/selectPreferences", &json!({ "preferences": value }));
        });
    }

    pub fn finish_tutorial(&mut self, client: &Client) {
        let Some(user) = &mut self.user else { return };
        user.tutorial = 1.0;
        client.link().storage.save(USER_FILE, user);
        client.send(|link| {
            let _ = link.put_json("/tutorial", &json!({}));
        });
    }
}
