//! Blocking HTTP requests over WinHTTP, made on worker threads.

use std::fmt;
use std::ptr::null_mut;
use windows::Win32::Foundation::GetLastError;
use windows::Win32::Networking::WinHttp::*;
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

const RESOLVE_TIMEOUT_MS: i32 = 10_000;
const CONNECT_TIMEOUT_MS: i32 = 10_000;
const TRANSFER_TIMEOUT_MS: i32 = 30_000;
const CHUNK: usize = 64 << 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetError {
    BadUrl,
    /// WinHTTP error code
    Transport(u32),
    Status(u16),
    BadBody,
}

impl fmt::Display for NetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadUrl => write!(f, "invalid address"),
            Self::Transport(code) => write!(f, "connection error {code}"),
            Self::Status(status) => write!(f, "HTTP {status}"),
            Self::BadBody => write!(f, "unexpected response"),
        }
    }
}

fn last_error() -> NetError {
    // SAFETY: plain query.
    NetError::Transport(unsafe { GetLastError() }.0)
}

/// Owned WinHTTP handle.
pub struct Handle(pub *mut core::ffi::c_void);

// SAFETY: WinHTTP handles may be used from any thread.
unsafe impl Send for Handle {}
// SAFETY: as above
unsafe impl Sync for Handle {}

impl Handle {
    pub fn checked(raw: *mut core::ffi::c_void) -> Result<Self, NetError> {
        if raw.is_null() { Err(last_error()) } else { Ok(Self(raw)) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is owned and closed once.
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Url {
    pub is_secure: bool,
    pub host: String,
    pub port: u16,
    pub path: String,
}

impl Url {
    pub fn parse(url: &str) -> Result<Self, NetError> {
        let (scheme, rest) = url.split_once("://").ok_or(NetError::BadUrl)?;
        let is_secure = matches!(scheme, "https" | "wss");
        let (authority, path) = rest.find('/').map_or((rest, "/"), |i| rest.split_at(i));
        let (host, port) = match authority.split_once(':') {
            Some((host, port)) => (host, port.parse().map_err(|_| NetError::BadUrl)?),
            None => (authority, if is_secure { 443 } else { 80 }),
        };
        if host.is_empty() {
            return Err(NetError::BadUrl);
        }
        Ok(Self { is_secure, host: host.to_owned(), port, path: path.to_owned() })
    }
}

#[derive(Debug, Clone, Default)]
pub struct Request<'a> {
    pub method: &'a str,
    pub url: &'a str,
    pub headers: Vec<(&'a str, String)>,
    pub body: Vec<u8>,
}

#[derive(Debug, Clone, Default)]
pub struct Response {
    pub status: u16,
    pub etag: Option<String>,
    pub cookies: Vec<String>,
    pub body: Vec<u8>,
}

impl Response {
    pub fn is_ok(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

pub struct Http {
    session: Handle,
}

impl Http {
    pub fn new(agent: &str) -> Result<Self, NetError> {
        // SAFETY: the strings outlive the calls and the handle is checked.
        unsafe {
            let agent = HSTRING::from(agent);
            let session = Handle::checked(WinHttpOpen(
                &agent,
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            ))
            .or_else(|_| {
                Handle::checked(WinHttpOpen(
                    &agent,
                    WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                    PCWSTR::null(),
                    PCWSTR::null(),
                    0,
                ))
            })?;
            let _ = WinHttpSetTimeouts(
                session.0,
                RESOLVE_TIMEOUT_MS,
                CONNECT_TIMEOUT_MS,
                TRANSFER_TIMEOUT_MS,
                TRANSFER_TIMEOUT_MS,
            );
            let decompress = WINHTTP_DECOMPRESSION_FLAG_GZIP | WINHTTP_DECOMPRESSION_FLAG_DEFLATE;
            let _ = WinHttpSetOption(Some(session.0), WINHTTP_OPTION_DECOMPRESSION, Some(&decompress.to_ne_bytes()));
            let http2 = WINHTTP_PROTOCOL_FLAG_HTTP2;
            let _ = WinHttpSetOption(Some(session.0), WINHTTP_OPTION_ENABLE_HTTP_PROTOCOL, Some(&http2.to_ne_bytes()));
            Ok(Self { session })
        }
    }

    /// Open a request and send its headers and body.
    pub fn open(&self, request: &Request, is_upgrade: bool) -> Result<(Handle, Handle), NetError> {
        let url = Url::parse(request.url)?;
        let headers: String = request.headers.iter().map(|(name, value)| format!("{name}: {value}\r\n")).collect();
        let headers: Vec<u16> = headers.encode_utf16().collect();
        // SAFETY: every string and buffer outlives the call it is passed to, and handles are checked.
        unsafe {
            let connection = Handle::checked(WinHttpConnect(self.session.0, &HSTRING::from(&url.host), url.port, 0))?;
            let flags = if url.is_secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
            let handle = Handle::checked(WinHttpOpenRequest(
                connection.0,
                &HSTRING::from(request.method),
                &HSTRING::from(&url.path),
                PCWSTR::null(),
                PCWSTR::null(),
                null_mut(),
                flags,
            ))?;
            let features = WINHTTP_DISABLE_COOKIES;
            WinHttpSetOption(Some(handle.0), WINHTTP_OPTION_DISABLE_FEATURE, Some(&features.to_ne_bytes()))
                .map_err(|_| last_error())?;
            if is_upgrade {
                WinHttpSetOption(Some(handle.0), WINHTTP_OPTION_UPGRADE_TO_WEB_SOCKET, None)
                    .map_err(|_| last_error())?;
            }
            let body = (!request.body.is_empty()).then(|| request.body.as_ptr().cast());
            WinHttpSendRequest(
                handle.0,
                (!headers.is_empty()).then_some(&headers[..]),
                body,
                request.body.len() as u32,
                request.body.len() as u32,
                0,
            )
            .map_err(|_| last_error())?;
            WinHttpReceiveResponse(handle.0, null_mut()).map_err(|_| last_error())?;
            Ok((connection, handle))
        }
    }

    pub fn send(&self, request: &Request) -> Result<Response, NetError> {
        self.send_watched(request, |_| {})
    }

    /// Send a request and tell how many bytes have arrived while the answer is read.
    pub fn send_watched(&self, request: &Request, mut on_read: impl FnMut(usize)) -> Result<Response, NetError> {
        let (_connection, handle) = self.open(request, false)?;
        let mut response =
            Response { status: status_of(&handle)?, etag: header(&handle, w!("ETag"), &mut 0), ..Response::default() };
        let mut index = 0;
        while let Some(cookie) = header(&handle, w!("Set-Cookie"), &mut index) {
            response.cookies.push(cookie);
        }
        loop {
            let start = response.body.len();
            response.body.resize(start + CHUNK, 0);
            let mut read = 0;
            // SAFETY: the buffer has room for CHUNK bytes from `start`.
            unsafe { WinHttpReadData(handle.0, response.body[start..].as_mut_ptr().cast(), CHUNK as u32, &mut read) }
                .map_err(|_| last_error())?;
            response.body.truncate(start + read as usize);
            if read == 0 {
                return Ok(response);
            }
            on_read(response.body.len());
        }
    }
}

pub fn status_of(handle: &Handle) -> Result<u16, NetError> {
    let mut status = 0u32;
    let mut size = 4;
    // SAFETY: the buffer is a u32, as the number flag asks for.
    unsafe {
        WinHttpQueryHeaders(
            handle.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&raw mut status).cast()),
            &mut size,
            null_mut(),
        )
    }
    .map_err(|_| last_error())?;
    Ok(status as u16)
}

fn header(handle: &Handle, name: PCWSTR, index: &mut u32) -> Option<String> {
    let mut buffer = vec![0u16; 4096];
    let mut size = (buffer.len() * 2) as u32;
    // SAFETY: the size is that of the buffer in bytes.
    unsafe {
        WinHttpQueryHeaders(handle.0, WINHTTP_QUERY_CUSTOM, name, Some(buffer.as_mut_ptr().cast()), &mut size, index)
            .ok()?;
        PWSTR(buffer.as_mut_ptr()).to_string().ok()
    }
}

/// Percent-encode one path segment or query value.
pub fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_urls() {
        let url = Url::parse("https://api.example.com/tracks?a=1").unwrap();
        assert_eq!((url.is_secure, url.port, &*url.host, &*url.path), (true, 443, "api.example.com", "/tracks?a=1"));
        let url = Url::parse("http://127.0.0.1:8080").unwrap();
        assert_eq!((url.is_secure, url.port, &*url.path), (false, 8080, "/"));
        assert_eq!(Url::parse("nonsense"), Err(NetError::BadUrl));
    }

    #[test]
    fn encodes_like_the_browser() {
        assert_eq!(encode("a b/한!"), "a%20b%2F%ED%95%9C!");
    }
}
