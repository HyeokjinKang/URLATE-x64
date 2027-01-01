//! Requests to the services of URLATE, run on worker threads and polled by the game.

use super::http::{Http, NetError, Request, Response};
use crate::platform::storage::Storage;
use serde::de::DeserializeOwned;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

const WORKERS: usize = 6;
const SESSION_FILE: &str = "session";
const COOKIE: &str = "urlate=";

#[derive(Debug, Clone)]
pub struct Addresses {
    pub site: String,
    pub api: String,
    pub cdn: String,
    pub game: String,
    pub mirai: String,
    /// List of the versions of this game
    pub releases: String,
    /// Origin the services expect, also when they are reached through a proxy
    pub origin: String,
}

impl Default for Addresses {
    fn default() -> Self {
        Self {
            site: "https://urlate.coupy.dev".into(),
            api: "https://api.urlate.coupy.dev".into(),
            cdn: "https://cdn.urlate.coupy.dev".into(),
            game: "https://game.urlate.coupy.dev".into(),
            mirai: "https://mirai.urlate.coupy.dev".into(),
            releases: "https://api.github.com/repos/HyeokjinKang/URLATE-x64/releases".into(),
            origin: "https://urlate.coupy.dev".into(),
        }
    }
}

/// How old a cached copy may be before it is checked again.
#[derive(Debug, Clone, Copy)]
pub enum Freshness {
    /// Check every time, and fall back to the copy without a connection
    Checked,
    Days(u64),
}

/// What requests need, shared by the workers.
pub struct Link {
    pub http: Http,
    pub addresses: Addresses,
    pub storage: Storage,
    session: RwLock<Option<String>>,
}

impl Link {
    pub fn session(&self) -> Option<String> {
        self.session.read().ok()?.clone()
    }

    pub fn set_session(&self, session: Option<String>) {
        match &session {
            Some(session) => self.storage.save_secret(SESSION_FILE, session),
            None => self.storage.remove(SESSION_FILE),
        }
        if let Ok(mut slot) = self.session.write() {
            *slot = session;
        }
    }

    /// Take over the session cookie of a response.
    pub fn adopt_session(&self, response: &Response) -> bool {
        let session = response.cookies.iter().find_map(|cookie| {
            let value = cookie.strip_prefix(COOKIE)?.split(';').next()?;
            (!value.is_empty()).then(|| value.to_owned())
        });
        let is_new = session.is_some();
        if is_new {
            self.set_session(session);
        }
        is_new
    }

    pub fn cookie(&self) -> Option<String> {
        self.session().map(|session| format!("{COOKIE}{session}"))
    }

    pub fn call(&self, method: &str, path: &str, body: Option<&serde_json::Value>) -> Result<Response, NetError> {
        self.call_as(self.cookie(), method, path, body)
    }

    pub fn call_as(
        &self,
        cookie: Option<String>,
        method: &str,
        path: &str,
        body: Option<&serde_json::Value>,
    ) -> Result<Response, NetError> {
        let url = format!("{}{path}", self.addresses.api);
        let mut headers = vec![("Origin", self.addresses.origin.clone()), ("Accept", "application/json".into())];
        headers.extend(cookie.map(|cookie| ("Cookie", cookie)));
        let mut bytes = Vec::new();
        if let Some(body) = body {
            headers.push(("Content-Type", "application/json".into()));
            bytes = serde_json::to_vec(body).map_err(|_| NetError::BadBody)?;
        }
        self.http.send(&Request { method, url: &url, headers, body: bytes })
    }

    pub fn get_json<T: DeserializeOwned>(&self, path: &str) -> Result<T, NetError> {
        let response = self.call("GET", path, None)?;
        if !response.is_ok() {
            return Err(NetError::Status(response.status));
        }
        serde_json::from_slice(&response.body).map_err(|_| NetError::BadBody)
    }

    pub fn put_json(&self, path: &str, body: &serde_json::Value) -> Result<serde_json::Value, NetError> {
        let response = self.call("PUT", path, Some(body))?;
        if !response.is_ok() {
            return Err(NetError::Status(response.status));
        }
        serde_json::from_slice(&response.body).map_err(|_| NetError::BadBody)
    }

    /// A public list that is also useful from the last session when offline.
    pub fn get_kept_json<T: DeserializeOwned>(&self, path: &str) -> Result<T, NetError> {
        let key = format!("{}{path}", self.addresses.api);
        let bytes = match self.call("GET", path, None) {
            Ok(response) if response.is_ok() => {
                self.storage.keep(&key, &response.body, None);
                response.body
            }
            Ok(response) => self.storage.cached(&key).ok_or(NetError::Status(response.status))?,
            Err(error) => self.storage.cached(&key).ok_or(error)?,
        };
        serde_json::from_slice(&bytes).map_err(|_| NetError::BadBody)
    }

    /// Download a file of the CDN, or use the copy on disk.
    pub fn file(&self, path: &str, freshness: Freshness) -> Result<Vec<u8>, NetError> {
        self.fetch(&format!("{}{path}", self.addresses.cdn), freshness)
    }

    /// Download any public file, or use the copy on disk.
    pub fn fetch(&self, url: &str, freshness: Freshness) -> Result<Vec<u8>, NetError> {
        let copy = self.storage.cached_age(url);
        if let (Some(age), Freshness::Days(days)) = (copy, freshness)
            && age < Duration::from_secs(days * 86400)
            && let Some(bytes) = self.storage.cached(url)
        {
            return Ok(bytes);
        }
        let mut headers = Vec::new();
        if url.starts_with(&self.addresses.cdn) {
            headers.push(("Referer", format!("{}/", self.addresses.origin)));
        }
        if copy.is_some() {
            headers.extend(self.storage.cached_tag(url).map(|tag| ("If-None-Match", tag)));
        }
        match self.http.send(&Request { method: "GET", url, headers, body: Vec::new() }) {
            Ok(response) if response.is_ok() => {
                self.storage.keep(url, &response.body, response.etag.as_deref());
                Ok(response.body)
            }
            Ok(response) if response.status == 304 => {
                self.storage.touch(url);
                self.storage.cached(url).ok_or(NetError::Status(304))
            }
            Ok(response) if response.status == 404 => Err(NetError::Status(404)),
            Ok(response) => self.storage.cached(url).ok_or(NetError::Status(response.status)),
            Err(error) => self.storage.cached(url).ok_or(error),
        }
    }
}

/* ---- Workers -------------------------------------------------------------------- */

type Job = Box<dyn FnOnce(&Link) + Send>;

#[derive(Clone)]
pub struct Client {
    jobs: Sender<Job>,
    link: Arc<Link>,
    /// Work that nothing waits for and that is not done yet
    unfinished: Arc<AtomicUsize>,
}

/// A value that is on its way.
pub enum Task<T> {
    Running(Receiver<T>),
    Done(T),
    /// The worker is gone or the value was taken
    Gone,
}

impl<T> Task<T> {
    pub fn ready(value: T) -> Self {
        Self::Done(value)
    }

    pub fn poll(&mut self) -> Option<&T> {
        if let Self::Running(receiver) = self {
            match receiver.try_recv() {
                Ok(value) => *self = Self::Done(value),
                Err(TryRecvError::Disconnected) => *self = Self::Gone,
                Err(TryRecvError::Empty) => {}
            }
        }
        self.get()
    }

    pub fn get(&self) -> Option<&T> {
        if let Self::Done(value) = self { Some(value) } else { None }
    }

    /// The value, once, when it has arrived.
    pub fn take(&mut self) -> Option<T> {
        self.poll()?;
        match std::mem::replace(self, Self::Gone) {
            Self::Done(value) => Some(value),
            _ => None,
        }
    }

    pub fn is_running(&self) -> bool {
        matches!(self, Self::Running(_))
    }

    /// Block a worker until the value arrives.
    pub fn wait(self, limit: Duration) -> Option<T> {
        match self {
            Self::Running(receiver) => receiver.recv_timeout(limit).ok(),
            Self::Done(value) => Some(value),
            Self::Gone => None,
        }
    }
}

impl Client {
    pub fn new(addresses: Addresses, storage: Storage) -> Result<Self, NetError> {
        let http = Http::new(concat!("URLATE/", env!("CARGO_PKG_VERSION"), " (Windows)"))?;
        let session = RwLock::new(storage.load_secret(SESSION_FILE));
        let link = Arc::new(Link { http, addresses, storage, session });
        let (jobs, queue) = channel::<Job>();
        let queue = Arc::new(Mutex::new(queue));
        for i in 0..WORKERS {
            let queue = queue.clone();
            let link = link.clone();
            let _ = std::thread::Builder::new().name(format!("net {i}")).spawn(move || {
                loop {
                    let job = queue.lock().ok().and_then(|queue| queue.recv().ok());
                    let Some(job) = job else { return };
                    job(&link);
                }
            });
        }
        Ok(Self { jobs, link, unfinished: Arc::default() })
    }

    pub fn link(&self) -> &Arc<Link> {
        &self.link
    }

    pub fn addresses(&self) -> &Addresses {
        &self.link.addresses
    }

    pub fn has_session(&self) -> bool {
        self.link.session().is_some()
    }

    pub fn run<T: Send + 'static>(&self, work: impl FnOnce(&Link) -> T + Send + 'static) -> Task<T> {
        let (sender, receiver) = channel();
        let _ = self.jobs.send(Box::new(move |link| {
            let _ = sender.send(work(link));
        }));
        Task::Running(receiver)
    }

    /// Work that nothing waits for.
    pub fn send(&self, work: impl FnOnce(&Link) + Send + 'static) {
        let unfinished = self.unfinished.clone();
        unfinished.fetch_add(1, Ordering::Relaxed);
        let _ = self.jobs.send(Box::new(move |link| {
            work(link);
            unfinished.fetch_sub(1, Ordering::Relaxed);
        }));
    }

    /// Wait for the work given to `send`.
    pub fn finish(&self, limit: Duration) {
        let start = Instant::now();
        while self.unfinished.load(Ordering::Relaxed) > 0 && start.elapsed() < limit {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}
