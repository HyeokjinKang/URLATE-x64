//! Login in the browser. The site hands a one-time code to a port on this computer, and only the
//! holder of the verifier can turn it into a session (RFC 8252, RFC 7636).

use super::client::Client;
use crate::platform::storage::open_in_browser;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};
use windows::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};

const LIMIT: Duration = Duration::from_secs(5 * 60);
const POLL: Duration = Duration::from_millis(50);
const READ_LIMIT: Duration = Duration::from_secs(5);
const MAX_REQUEST: usize = 8 << 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The session is stored
    Done,
    /// Refused on the site, or given up here
    Cancelled,
    Failed,
}

/// A login that is under way in the browser.
pub struct Login {
    pub url: String,
    is_cancelled: Arc<AtomicBool>,
    outcome: Receiver<Outcome>,
}

fn random<const N: usize>() -> Option<[u8; N]> {
    let mut bytes = [0; N];
    // SAFETY: the buffer is filled within its length.
    unsafe { BCryptGenRandom(None, &mut bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }.ok().ok()?;
    Some(bytes)
}

/// Base64 with the alphabet for addresses, without padding.
fn base64url(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let word = chunk.iter().enumerate().fold(0u32, |word, (i, byte)| word | u32::from(*byte) << (16 - 8 * i));
        for i in 0..=chunk.len() {
            out.push(char::from(ALPHABET[(word >> (18 - 6 * i)) as usize & 63]));
        }
    }
    out
}

impl Login {
    /// Open the site in the browser and wait for its answer on another thread.
    pub fn start(client: &Client) -> Option<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).ok()?;
        listener.set_nonblocking(true).ok()?;
        let port = listener.local_addr().ok()?.port();
        let verifier = base64url(&random::<32>()?);
        let challenge = base64url(&Sha256::digest(&verifier));
        let state = base64url(&random::<16>()?);
        let site = client.addresses().site.clone();
        let url = format!("{site}/desktop?port={port}&challenge={challenge}&state={state}");

        let is_cancelled = Arc::new(AtomicBool::new(false));
        let (sender, outcome) = channel();
        let (link, stop) = (client.link().clone(), is_cancelled.clone());
        std::thread::Builder::new()
            .name("login".into())
            .spawn(move || {
                let outcome = match wait_for_code(&listener, &state, &site, &stop) {
                    Answer::Code(code) => {
                        let body = json!({ "code": code, "verifier": verifier });
                        match link.call_as(None, "POST", "/auth/desktop/token", Some(&body)) {
                            Ok(response) if response.is_ok() && link.adopt_session(&response) => Outcome::Done,
                            _ => Outcome::Failed,
                        }
                    }
                    Answer::Refused => Outcome::Cancelled,
                    Answer::None => Outcome::Failed,
                };
                let _ = sender.send(outcome);
            })
            .ok()?;
        open_in_browser(&url);
        Some(Self { url, is_cancelled, outcome })
    }

    pub fn open_again(&self) {
        open_in_browser(&self.url);
    }

    /// How the login ended, once it did.
    pub fn poll(&self) -> Option<Outcome> {
        match self.outcome.try_recv() {
            Ok(outcome) => Some(outcome),
            Err(TryRecvError::Disconnected) => Some(Outcome::Failed),
            Err(TryRecvError::Empty) => None,
        }
    }
}

impl Drop for Login {
    fn drop(&mut self) {
        self.is_cancelled.store(true, Ordering::Release);
    }
}

/* ---- Callback ----------------------------------------------------------------- */

#[derive(Debug, PartialEq, Eq)]
enum Answer {
    Code(String),
    Refused,
    None,
}

/// What a request to the port says, or None when it is not from this login.
fn read_answer(request: &str, state: &str) -> Option<Answer> {
    let target = request.lines().next()?.strip_prefix("GET ")?.split(' ').next()?;
    let query = target.strip_prefix("/callback?")?;
    let value = |name: &str| {
        query.split('&').filter_map(|pair| pair.split_once('=')).find(|(key, _)| *key == name).map(|(_, value)| value)
    };
    if value("state")? != state {
        return None;
    }
    let is_code = |code: &str| {
        !code.is_empty()
            && code.len() <= 128
            && code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    };
    Some(value("code").filter(|code| is_code(code)).map_or(Answer::Refused, |code| Answer::Code(code.to_owned())))
}

fn wait_for_code(listener: &TcpListener, state: &str, site: &str, stop: &AtomicBool) -> Answer {
    let start = Instant::now();
    while start.elapsed() < LIMIT && !stop.load(Ordering::Acquire) {
        match listener.accept() {
            Ok((stream, _)) => {
                if let Some(answer) = serve(stream, state, site) {
                    return answer;
                }
            }
            Err(error) if error.kind() == ErrorKind::WouldBlock => std::thread::sleep(POLL),
            Err(_) => return Answer::None,
        }
    }
    Answer::None
}

fn serve(mut stream: TcpStream, state: &str, site: &str) -> Option<Answer> {
    stream.set_nonblocking(false).ok()?;
    stream.set_read_timeout(Some(READ_LIMIT)).ok()?;
    stream.set_write_timeout(Some(READ_LIMIT)).ok()?;
    let mut request = Vec::new();
    let mut buffer = [0; 1024];
    while request.len() < MAX_REQUEST && !request.windows(4).any(|end| end == b"\r\n\r\n") {
        match stream.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(read) => request.extend_from_slice(&buffer[..read]),
        }
    }
    let answer = read_answer(&String::from_utf8_lossy(&request), state);
    let response = match &answer {
        Some(answer) => {
            let status = if matches!(answer, Answer::Code(_)) { "done" } else { "cancelled" };
            format!(
                "HTTP/1.1 303 See Other\r\nLocation: {site}/desktop?status={status}\r\nCache-Control: no-store\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            )
        }
        None => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_owned(),
    };
    let _ = stream.write_all(response.as_bytes());
    answer
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn challenges_follow_the_rfc() {
        assert_eq!(base64url(b""), "");
        assert_eq!(base64url(b"f"), "Zg");
        assert_eq!(base64url(b"fo"), "Zm8");
        assert_eq!(base64url(&[0xFB, 0xFF, 0xFE]), "-__-");
        let challenge = base64url(&Sha256::digest("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"));
        assert_eq!(challenge, "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    }

    #[test]
    fn reads_only_its_own_callback() {
        let answer = |target: &str| read_answer(&format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"), "s1");
        assert_eq!(answer("/callback?code=ab-c_1&state=s1"), Some(Answer::Code("ab-c_1".into())));
        assert_eq!(answer("/callback?state=s1&code=ab"), Some(Answer::Code("ab".into())));
        assert_eq!(answer("/callback?error=denied&state=s1"), Some(Answer::Refused));
        assert_eq!(answer("/callback?code=ab&state=other"), None);
        assert_eq!(answer("/favicon.ico"), None);
        assert_eq!(answer("/callback?code=a%0Ab&state=s1"), Some(Answer::Refused));
    }
}
