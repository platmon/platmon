//! "Check for updates" in the Windows tray's menu: asks GitHub for the latest release's version, only when
//! chosen. The only request of the tray that leaves for the internet; nothing is downloaded or installed. The
//! system's WinHTTP does HTTPS (its certificates and proxy settings), so no TLS library is added.
use platmon_frontend::json;

const HOST: &str = "api.github.com";
const API: &str = "/repos/platmon/platmon/releases/latest";
/// What the user is offered to open: fixed, never an address from the answer.
pub const RELEASES: &str = "https://github.com/platmon/platmon/releases/latest";
/// The answer is about 30 KB (its notes and assets); more than this is not read.
const MAX_BODY: usize = 1 << 20;

type Version = [u32; 3];

/// MAJOR.MINOR.PATCH, with the tag's v or without; None for anything else.
fn parse_version(text: &str) -> Option<Version> {
    let mut out = [0; 3];
    let mut parts = text.strip_prefix('v').unwrap_or(text).split('.');
    for n in &mut out {
        *n = parts.next().filter(|p| !p.is_empty() && p.bytes().all(|c| c.is_ascii_digit()))?.parse().ok()?;
    }
    parts.next().is_none().then_some(out)
}

/// The version in the API's answer (its tag_name).
fn latest(body: &[u8]) -> Result<Version, String> {
    let doc = std::str::from_utf8(body).ok().and_then(|t| json::parse(t).ok());
    match doc.as_ref().and_then(|d| d.get("tag_name")) {
        Some(json::Value::Str(tag)) => parse_version(tag),
        _ => None,
    }.ok_or_else(|| "GitHub's answer names no release version".into())
}

/// What the user is told, and whether to offer the release page.
#[derive(Debug, PartialEq)]
pub struct Answer {
    pub text: String,
    pub newer: bool,
    pub failed: bool,
}

fn answer(installed: &str, found: Result<Version, String>) -> Answer {
    match found {
        Ok(v) => {
            let latest = v.map(|n| n.to_string()).join(".");
            if parse_version(installed).is_some_and(|i| v > i) {
                Answer { text: format!("platmon {} is available; {} is installed.\n\nOpen the release page?", latest, installed),
                         newer: true, failed: false }
            } else {
                Answer { text: format!("platmon {} is up to date (latest release: {}).", installed, latest), newer: false, failed: false }
            }
        }
        Err(e) => Answer { text: format!("Cannot check for updates: {}.\n\nThe releases are at {}", e, RELEASES), newer: false, failed: true },
    }
}

/// Asks GitHub; blocks for as long as the network takes, up to WinHTTP's timeouts.
#[cfg(windows)]
pub fn check(installed: &str) -> Answer {
    answer(installed, http::get(HOST, 443, true, API).and_then(|body| latest(&body)))
}

#[cfg(windows)]
mod http {
    use super::MAX_BODY;
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::GetLastError;
    use windows_sys::Win32::Networking::WinHttp::*;

    const TIMEOUT_MS: i32 = 10_000;

    /// A WinHTTP handle, closed when dropped.
    struct Handle(*mut c_void);

    impl Handle {
        fn new(h: *mut c_void) -> Result<Handle, String> {
            if h.is_null() { Err(failure()) } else { Ok(Handle(h)) }
        }
    }

    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: a handle WinHTTP returned, closed once.
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }

    /// The last WinHTTP error in words; Windows has texts for these only in winhttp.dll's own table.
    fn failure() -> String {
        // SAFETY: a plain call.
        match unsafe { GetLastError() } {
            ERROR_WINHTTP_TIMEOUT => "GitHub did not answer in time".into(),
            ERROR_WINHTTP_NAME_NOT_RESOLVED | ERROR_WINHTTP_CANNOT_CONNECT | ERROR_WINHTTP_CONNECTION_ERROR => {
                "no connection to GitHub".into()
            }
            ERROR_WINHTTP_SECURE_FAILURE => "GitHub's certificate was not accepted".into(),
            code => format!("Windows error {}", code),
        }
    }

    fn done(ok: i32) -> Result<(), String> {
        if ok == 0 { Err(failure()) } else { Ok(()) }
    }

    /// The body of a GET answered with 200.
    pub fn get(host: &str, port: u16, tls: bool, path: &str) -> Result<Vec<u8>, String> {
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let (agent, host, verb, path) = (wide("platmon-tray"), wide(host), wide("GET"), wide(path)); // GitHub requires a user agent
        // SAFETY: NUL-terminated strings and buffers that outlive each call, their lengths given; the handles
        // are closed in reverse order, the request's first.
        unsafe {
            let session = Handle::new(WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, null(), null(), 0))?;
            done(WinHttpSetTimeouts(session.0, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS))?;
            let connection = Handle::new(WinHttpConnect(session.0, host.as_ptr(), port, 0))?;
            let flags = if tls { WINHTTP_FLAG_SECURE } else { 0 };
            let request = Handle::new(WinHttpOpenRequest(connection.0, verb.as_ptr(), path.as_ptr(), null(), null(), null(), flags))?;
            done(WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0))?;
            done(WinHttpReceiveResponse(request.0, null_mut()))?;
            let (mut status, mut size) = (0u32, 4u32);
            done(WinHttpQueryHeaders(request.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, null(),
                                     (&mut status as *mut u32).cast(), &mut size, null_mut()))?;
            if status != 200 {
                return Err(format!("GitHub answered HTTP {}", status));
            }
            let (mut body, mut chunk) = (Vec::new(), vec![0u8; 16384]);
            loop {
                let mut n = 0u32;
                done(WinHttpReadData(request.0, chunk.as_mut_ptr().cast(), chunk.len() as u32, &mut n))?;
                if n == 0 { return Ok(body) }
                body.extend_from_slice(&chunk[..n as usize]);
                if body.len() > MAX_BODY {
                    return Err("GitHub's answer is too long".into());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert_eq!(parse_version("v1.13.0"), Some([1, 13, 0]));
        assert_eq!(parse_version("1.9.10"), Some([1, 9, 10]));
        for bad in ["", "v", "1.2", "1.2.3.4", "1.2.x", "1.2.+3", "1..3", "v1.2.3-rc1", "1.2.99999999999"] {
            assert_eq!(parse_version(bad), None, "{}", bad);
        }
        assert!(parse_version(platmon_frontend::version()).is_some());
    }

    #[test]
    fn the_answer_names_the_version() {
        assert_eq!(latest(br#"{"name": "platmon 1.14.0", "tag_name": "v1.14.0", "assets": []}"#), Ok([1, 14, 0]));
        for bad in [&b"{}"[..], b"[]", b"<html>", b"\xff", br#"{"tag_name": 5}"#, br#"{"tag_name": "nightly"}"#] {
            assert!(latest(bad).is_err());
        }
    }

    #[test]
    fn only_a_newer_release_is_offered() {
        let a = answer("1.9.0", Ok([1, 13, 0])); // by number, not by text
        assert!(a.newer && !a.failed && a.text.starts_with("platmon 1.13.0 is available; 1.9.0 is installed."), "{}", a.text);
        for latest in [[1, 13, 0], [1, 12, 9]] {
            let a = answer("1.13.0", Ok(latest));
            assert!(!a.newer && !a.failed && a.text.starts_with("platmon 1.13.0 is up to date"), "{}", a.text);
        }
        let a = answer("1.13.0", Err("no connection to GitHub".into()));
        assert!(!a.newer && a.failed && a.text.contains("no connection to GitHub") && a.text.contains(RELEASES), "{}", a.text);
    }

    /// WinHTTP against a stand-in server: one request that names no version, a 200's body, another status.
    #[cfg(windows)]
    #[test]
    fn http_get() {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let server = std::thread::spawn(move || ["200 OK", "403 Forbidden"].map(|status| {
            let (mut c, _) = l.accept().unwrap();
            let (mut asked, mut buf) = (Vec::new(), [0u8; 2048]);
            while !asked.ends_with(b"\r\n\r\n") {
                let n = c.read(&mut buf).unwrap();
                assert!(n > 0);
                asked.extend_from_slice(&buf[..n]);
            }
            c.write_all(format!("HTTP/1.1 {}\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}", status).as_bytes()).unwrap();
            String::from_utf8(asked).unwrap()
        }));
        assert_eq!(http::get("127.0.0.1", port, false, "/latest"), Ok(b"{}".to_vec()));
        assert_eq!(http::get("127.0.0.1", port, false, "/latest"), Err("GitHub answered HTTP 403".into()));
        let asked = server.join().unwrap();
        assert!(asked[0].starts_with("GET /latest HTTP/1.1\r\n") && asked[0].contains("User-Agent: platmon-tray\r\n"), "{}", asked[0]);
        assert_eq!(http::get("127.0.0.1", port, false, "/latest"), Err("no connection to GitHub".into())); // no one listens now
    }

    /// The real request, over HTTPS; CI runs it by name. Its runners share addresses, so GitHub's rate limit
    /// (403 or 429) also counts: the certificate was accepted and GitHub answered.
    #[cfg(windows)]
    #[test]
    #[ignore = "needs the internet"]
    fn github_answers() {
        match http::get(HOST, 443, true, API).and_then(|body| latest(&body)) {
            Ok(v) => assert!(v >= [1, 13, 0], "{:?}", v),
            Err(e) => assert!(e == "GitHub answered HTTP 403" || e == "GitHub answered HTTP 429", "{}", e),
        }
    }
}
