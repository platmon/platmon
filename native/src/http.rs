//! The live HTTP API. Requests only read the latest publication (runtime::Sampler,
//! slow::Observations) and never collect. HTTP/1.0, one request per connection, at most 32 connections and
//! 8 from one address (excess ones are closed before a thread is started for them), 10 s to send the request line and
//! headers in all (a client trickling bytes cannot hold a connection), 10 s without progress per response
//! write. A request whose Host header names neither this device nor an address is refused (421): a web page
//! elsewhere cannot read the device through a name it points here (DNS rebinding). With a token set, a request
//! from another machine without it is refused (401).
//! Contract: docs/reference/api.md.
//!
//! /api/stats, /api/status, /api/observations, /api/history, /api/samples, /api/observation-samples,
//! /text and the web page.
use crate::json::Value;
use crate::metadata;
use crate::pystr::{py_float, py_repr};
use crate::replay::Refused;
use crate::runtime::Sampler;
use crate::slow::Observations;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Shutdown, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const LIVE: [&str; 7] = ["/api/stats", "/api/status", "/api/observations", "/api/history", "/api/samples",
                         "/api/observation-samples", "/text"];
/// The types of the files the web directory may hold, by extension; a file of another type is not served.
const WEB_TYPES: [(&str, &str); 8] = [
    ("html", "text/html; charset=utf-8"), ("js", "text/javascript; charset=utf-8"), ("css", "text/css; charset=utf-8"),
    ("svg", "image/svg+xml"), ("json", "application/json"), ("png", "image/png"), ("ico", "image/x-icon"),
    ("woff2", "font/woff2"),
];
/// The answer to / when the web directory has no index.html (installed without platmon-frontend).
const NO_PAGE: &[u8] = b"The web page is not installed: install the platmon-frontend package. The API answers under /api/.\n";
const MAX_POINTS: usize = 600;
const MAX_PREFIX: usize = 128;
const MAX_LINE: usize = 65536; // http.client._MAXLINE, and the request line's limit
const MAX_HEADERS: usize = 100;
const WRITE_CHUNK: usize = 64 * 1024;

pub struct Server {
    pub sampler: Arc<Sampler>,
    pub observations: Arc<Observations>,
    /// the directory of the web page (frontends/web), or None for web = no
    pub web: Option<String>,
    pub version: String,
    /// [thresholds] as /api/status and the page get them
    pub levels: Value,
    pub request_timeout: Duration,
    pub write_timeout: Duration,
    pub max_connections: usize,
    /// of max_connections, how many one peer address may hold, so that one host cannot take every slot
    pub max_per_address: usize,
    /// how long /api/stats waits for the first snapshot
    pub first_wait: Duration,
    /// the elapsed clock answers are aged on (the runtime script sets its own)
    pub clock: fn() -> i64,
    /// [http] hosts, the names a Host header may carry besides the device's own (host_allowed); None
    /// leaves Host unchecked (the runtime script's servers, which only local tools reach)
    pub hosts: Option<Vec<String>>,
    /// [http] hubs, the only other machines answered; empty: every one
    pub hubs: Vec<IpAddr>,
    /// [http] token_sha256, the SHA-256 (lowercase hex) of the token every other machine must send; None: not asked
    pub token: Option<String>,
    /// the open connections: in all, and per peer address
    active: Mutex<(usize, HashMap<IpAddr, usize>)>,
}

/// A connection's slot, given back when it is dropped.
struct Slot {
    server: Arc<Server>,
    peer: IpAddr,
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut a = self.server.active.lock().unwrap_or_else(|e| e.into_inner());
        a.0 -= 1;
        if let Some(n) = a.1.get_mut(&self.peer) {
            *n -= 1;
            if *n == 0 {
                a.1.remove(&self.peer);
            }
        }
    }
}

/// Sent with the web page and its files: no other site may frame the page, and the page loads and
/// connects to nothing but this server. Inline style attributes stay allowed, app.js sizes the bars with them.
const PAGE_HEADERS: [(&str, &str); 3] = [
    ("X-Content-Type-Options", "nosniff"),
    ("X-Frame-Options", "DENY"),
    ("Content-Security-Policy", "default-src 'self'; style-src 'self' 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'"),
];

/// This device's host name as the collectors report it ("" if it cannot be read), read for each request:
/// it can change while the service runs.
fn own_name() -> String {
    crate::platform::hostname()
}

/// Whether a request with this Host header value is meant for this device: no value, an IPv4 or bracketed
/// IPv6 address, localhost, the device's name (own), that name with .local, or one of extra ([http] hosts;
/// "*" accepts everything). The port is not compared. A browser reaches the device under any other name
/// only if that name was pointed here, which is what a DNS rebinding page does.
fn host_allowed(value: &str, own: &str, extra: &[String]) -> bool {
    let value = value.trim_matches([' ', '\t']);
    if value.is_empty() || extra.iter().any(|h| h == "*") {
        return true;
    }
    let port_ok = |p: &str| p.len() <= 5 && p.bytes().all(|b| b.is_ascii_digit());
    if let Some(rest) = value.strip_prefix('[') {
        return rest.split_once(']').is_some_and(|(addr, after)| {
            addr.parse::<std::net::Ipv6Addr>().is_ok() && (after.is_empty() || after.strip_prefix(':').is_some_and(port_ok))
        });
    }
    let name = match value.rsplit_once(':') {
        Some((name, port)) if port_ok(port) => name,
        Some(_) => return false,
        None => value,
    };
    if name.parse::<std::net::Ipv4Addr>().is_ok() {
        return true;
    }
    let lower = |n: &str| n.strip_suffix('.').unwrap_or(n).to_ascii_lowercase();
    let (name, own) = (lower(name), lower(own));
    name == "localhost" || (!own.is_empty() && (name == own || name == format!("{}.local", own))) || extra.contains(&name)
}

/// Whether a connection from peer to local, this device's end of it, comes from this device itself.
fn is_self(peer: IpAddr, local: IpAddr) -> bool {
    peer.is_loopback() || peer == local
}

/// The token in an Authorization header's value: "Bearer TOKEN" (programs), or the password of "Basic ..." with
/// any user name (a browser's own prompt). None for anything else, and for one longer than any token.
fn sent_token(value: &str) -> Option<Vec<u8>> {
    let (scheme, rest) = value.trim_matches([' ', '\t']).split_once(' ')?;
    let rest = rest.trim_matches(' ');
    if rest.len() > 512 {
        return None;
    }
    if scheme.eq_ignore_ascii_case("bearer") {
        return Some(rest.as_bytes().to_vec());
    }
    if !scheme.eq_ignore_ascii_case("basic") {
        return None;
    }
    let pair = base64(rest)?;
    let colon = pair.iter().position(|b| *b == b':')?;
    Some(pair[colon + 1..].trim_ascii().to_vec()) // blanks come along when it is pasted
}

/// The bytes of a base64 text (RFC 4648, padded or not), None when it is not one.
fn base64(text: &str) -> Option<Vec<u8>> {
    let digits = text.trim_end_matches('=');
    if digits.len() % 4 == 1 || text.len() - digits.len() > 2 {
        return None;
    }
    let (mut out, mut bits, mut held) = (Vec::with_capacity(digits.len() * 3 / 4), 0u32, 0);
    for b in digits.bytes() {
        let digit = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = bits << 6 | u32::from(digit);
        held += 6;
        if held >= 8 {
            held -= 8;
            out.push((bits >> held) as u8);
        }
    }
    Some(out)
}

/// A listening socket as Python's HTTPServer makes it: a backlog of 5 (and SO_REUSEADDR on Linux); on an
/// IPv6 address IPv6 only (platform::listen).
pub fn bind(addr: &str, port: u16) -> std::io::Result<TcpListener> {
    let ip: std::net::IpAddr = addr.parse().map_err(|_| std::io::Error::other(format!("not an IP address: {}", addr)))?;
    crate::platform::listen(ip, port, 5)
}

/// address:port as a URL writes it: [::1]:9797 for an IPv6 address.
pub fn shown(addr: &str, port: u16) -> String {
    match addr.parse::<std::net::IpAddr>() {
        Ok(ip) => std::net::SocketAddr::new(ip, port).to_string(),
        Err(_) => format!("{}:{}", addr, port),
    }
}

/// The status code of GET path on host:port, everything within timeout (the health command's check).
pub fn get_status(host: &str, port: u16, path: &str, timeout: Duration) -> std::io::Result<u16> {
    let ip: std::net::IpAddr = host.parse().map_err(|_| std::io::Error::other(format!("not an IP address: {}", host)))?;
    let deadline = std::time::Instant::now() + timeout;
    let left = || deadline.saturating_duration_since(std::time::Instant::now()).max(Duration::from_millis(1));
    let mut s = TcpStream::connect_timeout(&(ip, port).into(), timeout)?;
    s.set_write_timeout(Some(left()))?;
    s.write_all(format!("GET {} HTTP/1.0\r\nHost: {}\r\n\r\n", path, shown(host, port)).as_bytes())?;
    let mut head = Vec::new();
    let mut buf = [0u8; 512];
    while !head.windows(2).any(|w| w == b"\r\n") { // the status line is enough
        s.set_read_timeout(Some(left()))?;
        let n = s.read(&mut buf)?;
        if n == 0 {
            break;
        }
        head.extend_from_slice(&buf[..n]);
    }
    let line = String::from_utf8_lossy(&head);
    line.split(' ').nth(1).and_then(|c| c.parse().ok())
        .ok_or_else(|| std::io::Error::other(format!("not an HTTP answer: {:?}", line.lines().next().unwrap_or(""))))
}

/// RFC 7231 date of now, as the Date header.
fn http_date() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()) as i64;
    let (days, rem) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    // civil_from_days (H. Hinnant)
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    const WD: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MON: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    format!("{}, {:02} {} {} {:02}:{:02}:{:02} GMT", WD[days.rem_euclid(7) as usize], d, MON[m as usize - 1], y,
            rem / 3600, rem % 3600 / 60, rem % 60)
}

fn phrase(code: u16) -> (&'static str, &'static str) {
    match code {
        200 => ("OK", "Request fulfilled, document follows"),
        400 => ("Bad Request", "Bad request syntax or unsupported method"),
        401 => ("Unauthorized", "No permission -- see authorization schemes"),
        404 => ("Not Found", "Nothing matches the given URI"),
        409 => ("Conflict", "Request conflict"),
        421 => ("Misdirected Request", "Server is not able to produce a response"),
        414 => ("URI Too Long", "URI is too long."), // RFC 9110's name, Python 3.13+ (3.10: Request-URI Too Long)
        431 => ("Request Header Fields Too Large", "The server refused this request because the request header fields are too large."),
        500 => ("Internal Server Error", "Server got itself in trouble"),
        501 => ("Not Implemented", "Server does not support this operation"),
        503 => ("Service Unavailable", "The server cannot process the request due to a high load"),
        505 => ("HTTP Version Not Supported", "Cannot fulfill request."),
        _ => ("", ""),
    }
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Python's str.split() on a request line decoded as Latin-1.
fn words(line: &str) -> Vec<&str> {
    line.split(|c: char| c.is_ascii_whitespace() || matches!(c, '\x0b' | '\x1c'..='\x1f' | '\u{85}' | '\u{a0}'))
        .filter(|w| !w.is_empty()).collect()
}

struct Exchange<'a> {
    stream: &'a TcpStream,
    /// a HEAD request: an error's headers without its page (the only answer HEAD gets is 501)
    head_only: bool,
}

impl Exchange<'_> {
    fn head(&mut self, code: u16, message: &str, headers: &[(&str, String)]) -> std::io::Result<()> {
        let mut h = format!("HTTP/1.0 {} {}\r\nServer: platmon-server\r\nDate: {}\r\n", code, message, http_date());
        for (k, v) in headers {
            h.push_str(&format!("{}: {}\r\n", k, v));
        }
        h.push_str("\r\n");
        self.stream.write_all(h.as_bytes())
    }

    /// The body in chunks: each write has its own timeout, so a long answer may take longer overall
    /// while a reader that stopped is still dropped.
    fn body(&mut self, body: &[u8]) -> std::io::Result<()> {
        let mut pending = body;
        while !pending.is_empty() {
            let sent = (&*self.stream).write(&pending[..pending.len().min(WRITE_CHUNK)])?;
            if sent == 0 {
                return Err(std::io::ErrorKind::WriteZero.into());
            }
            pending = &pending[sent..];
        }
        Ok(())
    }

    fn reply(&mut self, path: &str, code: u16, body: &[u8], ctype: &str) -> std::io::Result<()> {
        self.reply_with(path, code, body, ctype, &[])
    }

    /// reply with more headers after its own (the web page's files: PAGE_HEADERS).
    fn reply_with(&mut self, path: &str, code: u16, body: &[u8], ctype: &str, more: &[(&'static str, &str)]) -> std::io::Result<()> {
        let mut headers = vec![("Content-Type", ctype.to_string()), ("Content-Length", body.len().to_string())];
        if LIVE.contains(&path) { // a cached answer would show old data as current
            headers.push(("Cache-Control", "no-store".into()));
        }
        headers.extend(more.iter().map(|(k, v)| (*k, v.to_string())));
        self.head(code, phrase(code).0, &headers)?;
        self.body(body)
    }

    /// BaseHTTPRequestHandler.send_error: the message is also the status line's reason.
    fn error(&mut self, code: u16, message: Option<&str>) -> std::io::Result<()> {
        self.error_with(code, message, &[])
    }

    /// error with more headers after its own.
    fn error_with(&mut self, code: u16, message: Option<&str>, more: &[(&'static str, &str)]) -> std::io::Result<()> {
        let (short, explain) = phrase(code);
        let message = message.unwrap_or(short);
        let body = format!("<!DOCTYPE HTML>\n<html lang=\"en\">\n    <head>\n        <meta charset=\"utf-8\">\n        \
                            <title>Error response</title>\n    </head>\n    <body>\n        <h1>Error response</h1>\n        \
                            <p>Error code: {code}</p>\n        <p>Message: {}.</p>\n        \
                            <p>Error code explanation: {code} - {}.</p>\n    </body>\n</html>\n",
                           html_escape(message), html_escape(explain));
        let mut headers = vec![("Connection", "close".to_string()), ("Content-Type", "text/html;charset=utf-8".into()),
                               ("Content-Length", body.len().to_string())];
        headers.extend(more.iter().map(|(k, v)| (*k, v.to_string())));
        self.head(code, message, &headers)?;
        if self.head_only {
            return Ok(());
        }
        self.body(body.as_bytes())
    }
}

/// The request's reads, all within one deadline: each read may wait only for what is left of it.
struct DeadlineReader<'a> {
    stream: &'a TcpStream,
    deadline: Instant,
}

impl Read for DeadlineReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let left = self.deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        self.stream.set_read_timeout(Some(left))?;
        (&*self.stream).read(buf)
    }
}

/// One line of at most limit bytes (more is read but not kept: its length tells it is too long).
fn read_line(r: &mut impl BufRead, limit: usize) -> std::io::Result<Vec<u8>> {
    let mut line = Vec::new();
    r.by_ref().take(limit as u64 + 1).read_until(b'\n', &mut line)?;
    Ok(line)
}

impl Server {
    pub fn new(sampler: Arc<Sampler>, observations: Arc<Observations>, web: Option<String>, version: String, levels: Value) -> Server {
        Server { sampler, observations, web, version, levels, request_timeout: Duration::from_secs(10),
                 write_timeout: Duration::from_secs(10), max_connections: 32, max_per_address: 8,
                 first_wait: Duration::from_secs(5), clock: metadata::clock, hosts: None, hubs: vec![], token: None,
                 active: Mutex::new((0, HashMap::new())) }
    }

    /// Whether a connection from peer to local, this device's end of it, is answered: from this device itself, and
    /// from the hubs where any are set.
    fn may_read(&self, peer: IpAddr, local: IpAddr) -> bool {
        self.hubs.is_empty() || is_self(peer, local) || self.hubs.contains(&peer)
    }

    /// A slot for a connection from peer, or None when every slot, or the peer's share of them, is taken.
    fn admit(self: &Arc<Self>, peer: IpAddr) -> Option<Slot> {
        let mut a = self.active.lock().unwrap_or_else(|e| e.into_inner());
        let mine = a.1.get(&peer).copied().unwrap_or(0);
        if a.0 >= self.max_connections || mine >= self.max_per_address {
            return None;
        }
        a.0 += 1;
        a.1.insert(peer, mine + 1);
        Some(Slot { server: self.clone(), peer })
    }

    /// Accepts connections forever: one thread each, up to max_connections and max_per_address from one peer;
    /// an excess one, or one from a machine that is not a hub, is closed at once.
    pub fn serve(self: Arc<Self>, listener: TcpListener) {
        for conn in listener.incoming() {
            let Ok(stream) = conn else { continue };
            let Some((slot, own)) = stream.peer_addr().ok().zip(stream.local_addr().ok())
                .filter(|(p, l)| self.may_read(p.ip(), l.ip()))
                .and_then(|(p, l)| Some((self.admit(p.ip())?, is_self(p.ip(), l.ip())))) else {
                let _ = stream.shutdown(Shutdown::Write); // not a hub, full, or the peer already gone
                continue;
            };
            // the slot moves into the thread and is given back when it ends, or here if it cannot start
            let _ = std::thread::Builder::new().name("http".into()).stack_size(256 * 1024).spawn(move || {
                let _ = slot.server.handle(&stream, own); // a stalled or disconnected peer: the connection just closes
                let _ = stream.shutdown(Shutdown::Write);
                drop(slot);
            });
        }
    }

    /// Whether a request with this Authorization value is answered: always without a token set.
    fn authorized(&self, value: Option<&str>) -> bool {
        self.token.as_ref().is_none_or(|hash| value.and_then(sent_token).is_some_and(|t| crate::sha256::hex(&t) == *hash))
    }

    /// One connection's request and answer; own: it comes from this device itself, which needs no token.
    fn handle(&self, stream: &TcpStream, own: bool) -> std::io::Result<()> {
        stream.set_write_timeout(Some(self.write_timeout))?;
        let mut r = BufReader::new(DeadlineReader { stream, deadline: Instant::now() + self.request_timeout });
        let mut x = Exchange { stream, head_only: false };
        let raw = read_line(&mut r, MAX_LINE)?;
        if raw.len() > MAX_LINE {
            return x.error(414, None);
        }
        let line: String = raw.iter().map(|&b| b as char).collect(); // Latin-1
        let w = words(line.trim_end_matches(['\r', '\n']));
        if w.is_empty() {
            return Ok(()); // nothing asked: closed without an answer
        }
        if w.len() != 3 { // METHOD PATH VERSION: no HTTP/0.9 request without a version
            return x.error(400, Some(&format!("Bad request syntax ({})", py_repr(line.trim_end_matches(['\r', '\n'])))));
        }
        let (command, mut path, version) = (w[0], w[1].to_string(), w[2]);
        let numbers: Option<Vec<u64>> = version.strip_prefix("HTTP/").and_then(|v| {
            let parts: Vec<&str> = v.split('.').collect();
            (parts.len() == 2 && parts.iter().all(|p| !p.is_empty() && p.len() <= 10 && p.bytes().all(|b| b.is_ascii_digit())))
                .then(|| parts.iter().map(|p| p.parse().unwrap()).collect())
        });
        match numbers {
            None => return x.error(400, Some(&format!("Bad request version ({})", py_repr(version)))),
            Some(n) if n[0] != 1 => return x.error(505, Some(&format!("Invalid HTTP version ({})", &version[5..]))), // HTTP/1.x only
            _ => {}
        }
        x.head_only = command == "HEAD";
        if path.starts_with("//") {
            path = format!("/{}", path.trim_start_matches('/'));
        }
        let mut lines = 0;
        let mut host: Option<String> = None; // the first Host header's value, Latin-1
        let mut authorization: Option<String> = None; // and the first Authorization header's
        loop { // as http.client._read_headers: the blank line (or the end) that ends them counts too
            let h = read_line(&mut r, MAX_LINE)?;
            if h.len() > MAX_LINE {
                return x.error(431, Some("Line too long"));
            }
            lines += 1;
            if lines > MAX_HEADERS {
                return x.error(431, Some("Too many headers"));
            }
            if h.is_empty() || h == b"\r\n" || h == b"\n" {
                break;
            }
            let value = |name: &[u8]| (h.len() >= name.len() && h[..name.len()].eq_ignore_ascii_case(name))
                .then(|| h[name.len()..].iter().map(|&b| b as char).collect::<String>().trim_end_matches(['\r', '\n']).to_string());
            if host.is_none() {
                host = value(b"host:");
            }
            if authorization.is_none() {
                authorization = value(b"authorization:");
            }
        }
        if let (Some(extra), Some(host)) = (&self.hosts, &host) {
            if !host_allowed(host, &own_name(), extra) {
                let shown: String = host.trim_matches([' ', '\t']).chars().take(80).collect();
                return x.error(421, Some(&format!("Host {} is not this device's address or name; to accept it, list it in [http] hosts",
                                                  py_repr(&shown))));
            }
        }
        if !own && !self.authorized(authorization.as_deref()) { // the page too: a browser asks for the token then
            return x.error_with(401, None, &[("WWW-Authenticate", "Basic realm=\"platmon\"")]);
        }
        if command != "GET" {
            return x.error(501, Some(&format!("Unsupported method ({})", py_repr(command))));
        }
        self.get(&mut x, &path)
    }

    fn get(&self, x: &mut Exchange, full: &str) -> std::io::Result<()> {
        let (path, query) = full.split_once('?').unwrap_or((full, ""));
        if path == "/api/samples" || path == "/api/observation-samples" {
            let (code, body) = self.replay_answer(query, path == "/api/observation-samples");
            return x.reply(path, code, body.as_bytes(), "application/json");
        }
        if let (Some(history), "/api/history") = (&self.sampler.history, path) { // read-only, bounded; never collects
            let Ok((prefix, seconds, points)) = history_query(history.retention, query) else {
                return x.error(400, Some(&format!("prefix (at most 128 characters), seconds (up to the retention) and points (1 to {}) only", MAX_POINTS)));
            };
            let (series, dropped) = history.view((self.clock)(), &prefix, Some(seconds), points);
            let intervals = history.intervals();
            let mut body = Value::obj();
            body.set("schema_version", 1i64.into());
            body.set("instance_id", self.sampler.instance_id.as_str().into());
            body.set("retention_s", history.retention.into());
            body.set("interval_ms", crate::json::round_to(self.sampler.interval * 1000.0, 3).into());
            body.set("dropped_series", (dropped as i64).into());
            let intervals = Value::Obj(intervals.into_iter().filter(|(sid, _)| series.contains(sid))
                .map(|(sid, ms)| (sid, ms.into())).collect());
            body.set("series", series);
            body.set("series_intervals_ms", intervals);
            return x.reply(path, 200, body.to_py().as_bytes(), "application/json");
        }
        match path { // the fixed endpoints and the page's files take no parameters: a query string is ignored
            "/api/status" => { // never waits for the first snapshot; 200 even when not ready
                let (_, mut status) = self.sampler.view(self.clock);
                status.set("levels", self.levels.clone());
                status.set("version", self.version.as_str().into());
                x.reply(path, 200, status.to_py().as_bytes(), "application/json")
            }
            "/api/observations" => x.reply(path, 200, self.observations.view(self.clock).to_py().as_bytes(), "application/json"),
            "/api/stats" => {
                self.sampler.wait_ready(self.first_wait);
                match self.sampler.view(self.clock) {
                    (Some(stats), _) => x.reply(path, 200, stats.as_bytes(), "application/json"),
                    (None, status) => { // the last good sample's identity and age, never its values
                        let mut body = Value::obj();
                        body.set("error", "no current data (not collected yet, or collection keeps failing)".into());
                        for k in ["schema_version", "code", "instance_id", "sample"] {
                            body.set(k, if k == "code" { "no_current_data".into() } else { status.get(k).cloned().unwrap_or_default() });
                        }
                        x.reply(path, 503, body.to_py().as_bytes(), "application/json")
                    }
                }
            }
            "/text" => { // the platmon command's screen, for curl and watch
                self.sampler.wait_ready(self.first_wait);
                let Some(stats) = self.sampler.current_value(self.clock) else {
                    return x.reply(path, 503, b"no current data (not collected yet, or collection keeps failing)\n", "text/plain; charset=utf-8");
                };
                let obs = self.observations.view(self.clock);
                match crate::render::render(&stats, Some(&obs)) {
                    Ok(text) => x.reply(path, 200, (text + "\n").as_bytes(), "text/plain; charset=utf-8"),
                    // a value the screen has no form for (the platmon command fails on the same snapshot)
                    Err(()) => x.reply(path, 500, b"this snapshot cannot be shown as the screen; /api/stats has it\n",
                                       "text/plain; charset=utf-8"),
                }
            }
            _ => { // the web page: any file of the web directory that web_file accepts, nothing listed here
                let Some(dir) = &self.web else { return x.error(404, None) };
                let wanted = if path == "/" { "/index.html" } else { path };
                match web_file(wanted).and_then(|(file, ctype)| regular_file(&std::path::Path::new(dir).join(file)).map(|b| (b, ctype))) {
                    Some((body, ctype)) => x.reply_with(path, 200, &body, ctype, &PAGE_HEADERS),
                    None if wanted == "/index.html" => x.reply_with(path, 404, NO_PAGE, "text/plain; charset=utf-8", &PAGE_HEADERS),
                    None => x.error(404, None),
                }
            }
        }
    }
}

impl Server {
    /// /api/samples and /api/observation-samples: (status code, compact JSON body).
    fn replay_answer(&self, query: &str, observation: bool) -> (u16, String) {
        let compact = |pairs: &[(&str, Value)]| Value::Obj(pairs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()).to_py_compact();
        let unavailable = || (404, compact(&[("code", "replay_unavailable".into())]));
        let Some(replay) = &self.sampler.replay else { return unavailable() };
        let (stream, instance_id, after, limit) = match replay_query(query, observation) {
            Ok(q) => q,
            Err(e) => return (400, compact(&[("code", "invalid_query".into()), ("error", e.into())])),
        };
        match replay.view(&stream, instance_id.as_deref(), after, limit, self.clock) {
            Ok(body) => (200, body),
            Err(Refused::Cursor(code)) => (409, compact(&[("code", code.into()), ("instance_id", self.sampler.instance_id.as_str().into())])),
            Err(Refused::Invalid(e)) => (400, compact(&[("code", "invalid_query".into()), ("error", e.into())])),
            Err(Refused::NoStream) => unavailable(),
        }
    }
}

/// The file of the web directory a path names, and its type: a relative path of segments of ASCII letters,
/// digits, '-', '_' and '.', none empty or starting with '.', with an extension in WEB_TYPES. It cannot
/// leave the directory: no "..", no percent-encoding (nothing is decoded), no backslash or drive, no hidden
/// file, and a path ending in '/' (a directory) names nothing.
fn web_file(path: &str) -> Option<(&str, &'static str)> {
    let file = path.strip_prefix('/')?;
    let segment = |s: &str| !s.is_empty() && !s.starts_with('.') && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
    if !file.split('/').all(segment) {
        return None;
    }
    let ext = file.rsplit('/').next()?.rsplit_once('.')?.1;
    WEB_TYPES.iter().find(|(e, _)| *e == ext).map(|(_, ctype)| (file, *ctype))
}

/// The bytes of a regular file, not through a symbolic link: a directory, a link or a device is None.
fn regular_file(path: &std::path::Path) -> Option<Vec<u8>> {
    std::fs::symlink_metadata(path).ok().filter(|m| m.is_file())?;
    std::fs::read(path).ok()
}

/// urllib.parse.unquote: %XX runs decoded as UTF-8 (invalid bytes replaced), everything else kept.
fn unquote(s: &str) -> String {
    let (mut out, mut bytes) = (String::new(), Vec::new());
    let mut chars = s.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        let hex = s.get(i + 1..i + 3).filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()));
        if let (Some(h), '%') = (hex, c) {
            bytes.push(u8::from_str_radix(h, 16).unwrap());
            chars.next();
            chars.next();
            continue;
        }
        out.push_str(&String::from_utf8_lossy(&std::mem::take(&mut bytes)));
        out.push(c);
    }
    out.push_str(&String::from_utf8_lossy(&bytes));
    out
}

/// urllib.parse.parse_qs(query, keep_blank_values=True, max_num_fields=max): {name: [values]} in order.
fn parse_qs(query: &str, max: usize) -> Result<Vec<(String, Vec<String>)>, String> {
    if !query.is_empty() && 1 + query.matches('&').count() > max {
        return Err("Max number of fields exceeded".into());
    }
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for field in query.split('&').filter(|f| !f.is_empty()) {
        let (n, v) = field.split_once('=').unwrap_or((field, ""));
        let (n, v) = (unquote(&n.replace('+', " ")), unquote(&v.replace('+', " ")));
        match out.iter_mut().find(|(k, _)| *k == n) {
            Some(slot) => slot.1.push(v),
            None => out.push((n, vec![v])),
        }
    }
    Ok(out)
}

fn one<'a>(q: &'a [(String, Vec<String>)], key: &str) -> Option<&'a str> {
    q.iter().find(|(k, _)| k == key).map(|(_, v)| v[0].as_str())
}

/// server.history_query: (prefix, seconds, points), bounded.
fn history_query(retention: f64, query: &str) -> Result<(String, f64, usize), ()> {
    let q = parse_qs(query, 3).map_err(|_| ())?;
    if q.iter().any(|(k, v)| !["prefix", "seconds", "points"].contains(&k.as_str()) || v.len() != 1) {
        return Err(());
    }
    let prefix = one(&q, "prefix").unwrap_or("").to_string();
    let seconds = match one(&q, "seconds") { Some(t) => py_float(t).ok_or(())?, None => retention };
    let points = match one(&q, "points") { Some(t) => metadata::py_int(t).ok_or(())?, None => 300 };
    if prefix.chars().count() > MAX_PREFIX || !(0.0 < seconds && seconds <= retention) || !(0 < points && points <= MAX_POINTS as i64) {
        return Err(());
    }
    Ok((prefix, seconds, points as usize))
}

/// server.replay_query: (stream, instance_id, after, limit), strict and bounded.
fn replay_query(query: &str, observation: bool) -> Result<(String, Option<String>, i64, i64), String> {
    let q = parse_qs(query, 4)?;
    let allowed: &[&str] = if observation { &["instance_id", "after", "limit", "group"] } else { &["instance_id", "after", "limit"] };
    if q.iter().any(|(k, v)| !allowed.contains(&k.as_str()) || v.len() != 1) {
        return Err("unknown or repeated query field".into());
    }
    let instance_id = one(&q, "instance_id").map(str::to_string);
    let (after, limit) = (one(&q, "after").unwrap_or("0"), one(&q, "limit").unwrap_or("100"));
    let decimal = |t: &str, n: usize| !t.is_empty() && t.len() <= n && t.bytes().all(|b| b.is_ascii_digit());
    if !decimal(after, 19) {
        return Err("after must be a nonnegative integer".into());
    }
    if !decimal(limit, 3) {
        return Err("invalid limit".into());
    }
    let (after, limit): (u64, i64) = (after.parse().unwrap(), limit.parse().unwrap());
    if after > i64::MAX as u64 || !(1..=crate::replay::MAX_LIMIT).contains(&limit) {
        return Err("cursor or limit out of range".into());
    }
    if instance_id.as_ref().is_some_and(|i| !(1..=128).contains(&i.chars().count())) {
        return Err("invalid instance_id".into());
    }
    if after > 0 && instance_id.is_none() {
        return Err("instance_id is required when after > 0".into());
    }
    let stream = if observation { one(&q, "group").unwrap_or("").to_string() } else { "core".into() };
    if observation && !crate::history::OBSERVED.contains(&stream.as_str()) && stream != "processes" {
        return Err("group must be storage, wifi, battery, probe or processes".into());
    }
    Ok((stream, instance_id, after as i64, limit))
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::json;
    use crate::runtime::Collection;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    static STOP: AtomicBool = AtomicBool::new(false);

    /// A server on a free port with a Sampler collecting every 50 ms (each collection counted).
    fn server(tune: impl FnOnce(&mut Server)) -> (std::net::SocketAddr, Arc<AtomicUsize>) {
        let sampler = Arc::new(Sampler::new(0.05, None, "test".into(), "boottime"));
        let calls = Arc::new(AtomicUsize::new(0));
        let (s, c) = (sampler.clone(), calls.clone());
        std::thread::spawn(move || s.run(move || -> Collection {
            c.fetch_add(1, Ordering::SeqCst);
            let mut v = Value::obj();
            v.set("stats", json::parse(r#"{"cpu": []}"#).unwrap());
            Ok(v)
        }, &STOP));
        let obs = Arc::new(Observations { groups: vec![], instance_id: "test".into(), clock_source: "boottime" });
        let mut srv = Server::new(sampler, obs, None, "0".into(), Value::obj());
        tune(&mut srv);
        let listener = bind("127.0.0.1", 0).unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = Arc::new(srv);
        std::thread::spawn(move || srv.serve(listener));
        (addr, calls)
    }

    fn get(addr: std::net::SocketAddr, request: &str) -> String {
        let mut s = TcpStream::connect(addr).unwrap();
        s.write_all(request.as_bytes()).unwrap();
        let mut out = String::new();
        let _ = s.read_to_string(&mut out);
        out
    }

    #[test]
    fn host_allowed_addresses_own_names_and_the_listed() {
        let listed = ["monitor.example".to_string()];
        for host in ["", " ", "192.0.2.7", "192.0.2.7:9797", "127.0.0.1:80", "[::1]", "[2001:db8::1]:9797", "localhost", "LOCALHOST:9797",
                     "localhost.", "orin", "Orin:9797", "orin:", "orin.local", "orin.local.:9797", "monitor.example", "MONITOR.example.:443"] {
            assert!(host_allowed(host, "Orin", &listed), "{:?}", host);
        }
        for host in ["evil.example", "evil.example:9797", "orin.evil.example", "orin.local.evil.example", "localhost.evil.example",
                     "192.0.2.7.evil.example", "192.0.2.7:x", "192.0.2.7:123456", "[::1", "[::1]x", "[orin]", "2001:db8::1",
                     "monitor.example.org", "a b", "orin.lan"] {
            assert!(!host_allowed(host, "Orin", &listed), "{:?}", host);
        }
        // a device whose name could not be read accepts no name for it, not the empty one or ".local"
        assert!(!host_allowed(".local", "", &[]) && !host_allowed("local", "", &[]) && host_allowed("192.0.2.7", "", &[]));
        // a fully qualified device name is compared whole
        assert!(host_allowed("orin.lab.example", "orin.lab.example.", &[]) && !host_allowed("orin", "orin.lab.example", &[]));
        assert!(host_allowed("evil.example", "orin", &["*".to_string()]));
    }

    #[test]
    fn base64_as_rfc_4648_has_it() {
        for (text, bytes) in [("", ""), ("Zg==", "f"), ("Zg", "f"), ("Zm8=", "fo"), ("Zm9v", "foo"), ("Zm9vYmFy", "foobar")] {
            assert_eq!(base64(text).unwrap(), bytes.as_bytes(), "{}", text);
        }
        assert_eq!(base64("+/+/").unwrap(), [0xfb, 0xff, 0xbf]);
        for text in ["Z", "Zm9vY", "Zg===", "Z=g=", "Zm9 v", "Zm9-", "\u{e9}\u{e9}"] {
            assert!(base64(text).is_none(), "{:?}", text);
        }
    }

    /// request's answer from a server that takes the client for another machine (own false) or for the device.
    fn ask_as(srv: &Arc<Server>, own: bool, request: &str) -> String {
        let listener = bind("127.0.0.1", 0).unwrap();
        let addr = listener.local_addr().unwrap();
        let s = srv.clone();
        let t = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let _ = s.handle(&stream, own);
        });
        let out = get(addr, request);
        t.join().unwrap();
        out
    }

    #[test]
    fn other_machines_need_the_token() {
        let token = "0123456789abcdef0123456789abcdef";
        let sampler = Arc::new(Sampler::new(0.05, None, "test".into(), "boottime"));
        let obs = Arc::new(Observations { groups: vec![], instance_id: "test".into(), clock_source: "boottime" });
        let web = web_dir("token", &[("index.html", b"page")]);
        let mut srv = Server::new(sampler, obs, Some(web), "0".into(), Value::obj());
        srv.hosts = Some(vec![]);
        let open = |srv: &Arc<Server>, own, path: &str, headers: &str| {
            ask_as(srv, own, &format!("GET {} HTTP/1.1\r\n{}\r\n", path, headers))
        };
        // no token set: nothing is asked, and a header is ignored
        let plain = Arc::new(srv);
        assert!(open(&plain, false, "/api/status", "").starts_with("HTTP/1.0 200 OK\r\n"));
        assert!(open(&plain, false, "/api/status", "Authorization: Bearer x\r\n").starts_with("HTTP/1.0 200 OK\r\n"));
        let mut srv = Arc::try_unwrap(plain).unwrap_or_else(|_| panic!("still shared"));
        srv.token = Some(crate::sha256::hex(token.as_bytes()));
        let srv = Arc::new(srv);
        // the device itself, without it or with a wrong one
        assert!(open(&srv, true, "/api/status", "").starts_with("HTTP/1.0 200 OK\r\n"));
        assert!(open(&srv, true, "/api/status", "Authorization: Bearer x\r\n").starts_with("HTTP/1.0 200 OK\r\n"));
        // another machine: as Bearer, or as the password of Basic whatever the user name is
        // printf '%s' ":$token" | base64, "me:$token", and "me:$token " (pasted with a blank)
        for value in [&format!("Bearer {}", token), &format!("bearer  {}  ", token),
                      "Basic OjAxMjM0NTY3ODlhYmNkZWYwMTIzNDU2Nzg5YWJjZGVm", "BASIC bWU6MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=",
                      "Basic bWU6MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWYg"] {
            for path in ["/api/status", "/"] {
                let r = open(&srv, false, path, &format!("Host: 127.0.0.1\r\nauthorization: {}\r\n", value));
                assert!(r.starts_with("HTTP/1.0 200 OK\r\n"), "{} {}: {}", path, value, r);
            }
        }
        // none, a wrong one, its hash, another scheme, not base64, no colon, far too long; the first header counts
        let hash = crate::sha256::hex(token.as_bytes());
        for headers in [String::new(), "Authorization:\r\n".into(), "Authorization: Bearer\r\n".into(), "Authorization: Bearer \r\n".into(),
                        format!("Authorization: {}\r\n", token), format!("Authorization: Bearer {}0\r\n", token),
                        format!("Authorization: Bearer {}\r\n", hash), format!("Authorization: Digest {}\r\n", token),
                        "Authorization: Basic ?\r\n".into(), "Authorization: Basic Zm9v\r\n".into(),
                        format!("Authorization: Bearer {}\r\n", "a".repeat(5000)),
                        format!("Authorization: Bearer x\r\nAuthorization: Bearer {}\r\n", token)] {
            for path in ["/", "/index.html", "/api/status", "/api/stats", "/api/observations", "/api/history", "/api/samples",
                         "/api/observation-samples", "/text", "/none"] {
                let r = open(&srv, false, path, &headers);
                assert!(r.starts_with("HTTP/1.0 401 Unauthorized\r\n") && r.contains("\r\nWWW-Authenticate: Basic realm=\"platmon\"\r\n")
                        && !r.contains("instance_id") && !r.contains(&hash), "{} {}: {}", path, headers, r);
            }
        }
        // the Host check comes first: a page under a foreign name does not get to ask for the token
        let r = open(&srv, false, "/", "Host: evil.example\r\n");
        assert!(r.starts_with("HTTP/1.0 421 ") && !r.contains("WWW-Authenticate"), "{}", r);
        assert!(ask_as(&srv, false, "POST / HTTP/1.1\r\n\r\n").starts_with("HTTP/1.0 401 "));
    }

    #[test]
    fn a_foreign_host_header_is_refused() {
        let (addr, _) = server(|s| s.hosts = Some(vec!["monitor.example".into()]));
        let ask = |host: &str| get(addr, &format!("GET /api/status HTTP/1.1\r\n{}\r\n", host));
        for host in ["", "Host: 127.0.0.1\r\n", &format!("host: {}\r\n", addr), "HOST: localhost:9797\r\n", "Host: Monitor.Example\r\n",
                     "Accept: */*\r\nHost:\r\n", "Host: 127.0.0.1\r\nHost: evil.example\r\n"] { // the first Host header is the one read
            assert!(ask(host).starts_with("HTTP/1.0 200 OK\r\n"), "{:?}", host);
        }
        let r = ask("Host: evil.example:9797\r\n");
        assert!(r.starts_with("HTTP/1.0 421 Host 'evil.example:9797' is not this device's address or name; to accept it, list it in [http] hosts\r\n"), "{}", r);
        assert!(r.contains("\r\nConnection: close\r\n") && r.contains("<p>Error code: 421</p>") && !r.contains("instance_id"), "{}", r);
        // every path and method is refused the same way, and what the page shows of the value is escaped and bounded
        assert!(get(addr, "POST / HTTP/1.1\r\nHost: evil.example\r\n\r\n").starts_with("HTTP/1.0 421 "));
        let r = ask(&format!("Host: <b>{}\r\n", "x".repeat(500)));
        assert!(r.starts_with("HTTP/1.0 421 ") && r.contains("Host '&lt;b&gt;x") && !r.contains(&"x".repeat(81)), "{}", r);
        // the runtime script's servers do not check; [http] hosts = * turns the check off for a service
        let (unchecked, _) = server(|_| {});
        assert!(get(unchecked, "GET /api/status HTTP/1.1\r\nHost: evil.example\r\n\r\n").starts_with("HTTP/1.0 200 OK\r\n"));
        let (any, _) = server(|s| s.hosts = Some(vec!["*".into()]));
        assert!(get(any, "GET /api/status HTTP/1.1\r\nHost: evil.example\r\n\r\n").starts_with("HTTP/1.0 200 OK\r\n"));
    }

    #[test]
    fn the_page_and_its_files_say_what_a_browser_may_do_with_them() {
        // its own copy of the page's files: native/build.sh's container has the crate, not frontends/
        let web = web_dir("page-headers", &[("index.html", b"page"), ("app.js", b"js"), ("styles.css", b"css"),
                                            ("assets/brand/favicon.svg", b"<svg/>")]);
        let (addr, _) = server(|s| s.web = Some(web));
        for path in ["/", "/index.html", "/app.js", "/styles.css", "/assets/brand/favicon.svg"] {
            let r = get(addr, &format!("GET {} HTTP/1.0\r\n\r\n", path));
            assert!(r.starts_with("HTTP/1.0 200 OK\r\n"), "{}: {}", path, &r[..r.len().min(200)]);
            let head = r.split("\r\n\r\n").next().unwrap();
            for (name, value) in PAGE_HEADERS {
                assert!(head.contains(&format!("\r\n{}: {}", name, value)), "{}: {}", path, head);
            }
        }
        let api = get(addr, "GET /api/status HTTP/1.0\r\n\r\n"); // the API's answers keep their headers
        assert!(api.starts_with("HTTP/1.0 200 OK\r\n") && !api.contains("Content-Security-Policy") && !api.contains("X-Frame-Options"), "{}", api);
    }

    #[test]
    fn concurrent_reads_never_collect() {
        // its 16 clients are all 127.0.0.1, and one may open its next connection before the server has given
        // back the slot of its last: the share is the whole, as before the per-address limit
        let (addr, calls) = server(|s| s.max_per_address = s.max_connections);
        std::thread::sleep(Duration::from_millis(100));
        let t0 = std::time::Instant::now();
        let before = calls.load(Ordering::SeqCst);
        let clients: Vec<_> = (0..16).map(|_| std::thread::spawn(move || {
            let mut last = 0;
            for _ in 0..25 {
                let r = get(addr, "GET /api/stats HTTP/1.1\r\nHost: x\r\n\r\n");
                assert!(r.starts_with("HTTP/1.0 200 OK\r\n") && r.contains("\r\nCache-Control: no-store\r\n"), "{}", r);
                let body = json::parse(r.split("\r\n\r\n").nth(1).unwrap()).unwrap();
                let Some(Value::Int(seq)) = body.get("sample").and_then(|s| s.get("sequence")) else { panic!() };
                assert!(*seq >= last); // never back in time
                last = *seq;
            }
        })).collect();
        for c in clients {
            c.join().unwrap();
        }
        let rounds = t0.elapsed().as_secs_f64() / 0.05;
        let collected = (calls.load(Ordering::SeqCst) - before) as f64;
        assert!(collected <= rounds + 2.0, "{} collections in {} intervals for 400 requests", collected, rounds);
    }

    #[test]
    fn an_ipv6_address_is_served_ipv6_only() {
        // IPv6 only (IPV6_V6ONLY): IPv4 on the same port stays free for another socket; dual stack would hold it.
        // The port chosen for [::] can still be taken for IPv4 by another socket, a test running beside this one:
        // the OS chooses it without regard to IPv4 sockets, and one of them can take it before the second bind.
        // Then a fresh port; dual stack holds every one.
        const PORTS: u32 = 5;
        let mut tries = 0;
        let any = loop {
            tries += 1;
            let any = match bind("::", 0) {
                Ok(l) => l,
                Err(e) if tries == 1 => return eprintln!("no IPv6 here ({}): skipped", e), // a container without IPv6
                Err(e) => panic!("IPv6 on a fresh port: {}", e),
            };
            let port = any.local_addr().unwrap().port();
            match bind("0.0.0.0", port) {
                Ok(_) => break any,
                Err(e) if e.kind() == std::io::ErrorKind::AddrInUse && tries < PORTS => {}
                Err(e) => panic!("port {} taken for IPv4 too ({}), {} of {} ports", port, e, tries, PORTS),
            }
        };
        let port = any.local_addr().unwrap().port();
        assert_eq!(shown("::", port), format!("[::]:{}", port));
        drop(any);
        // served over IPv6 loopback, with the Host header bracketed
        let Ok(listener) = bind("::1", 0) else { return eprintln!("no IPv6 loopback here: skipped") };
        let port = listener.local_addr().unwrap().port();
        let sampler = Arc::new(Sampler::new(0.05, None, "test".into(), "boottime"));
        let obs = Arc::new(Observations { groups: vec![], instance_id: "test".into(), clock_source: "boottime" });
        let mut srv = Server::new(sampler, obs, None, "0".into(), Value::obj());
        srv.hosts = Some(vec![]); // the Host check on: "[::1]:port" is an address
        let srv = Arc::new(srv);
        std::thread::spawn(move || srv.serve(listener));
        assert_eq!(get_status("::1", port, "/api/status", Duration::from_secs(4)).unwrap(), 200);
    }

    #[test]
    fn with_hubs_only_they_and_this_device_are_answered() {
        let sampler = Arc::new(Sampler::new(0.05, None, "test".into(), "boottime"));
        let obs = Arc::new(Observations { groups: vec![], instance_id: "test".into(), clock_source: "boottime" });
        let mut srv = Server::new(sampler, obs, None, "0".into(), Value::obj());
        let ip = |t: &str| t.parse::<IpAddr>().unwrap();
        let own = ip("192.0.2.9");
        assert!(srv.may_read(ip("192.0.2.3"), own)); // none set: bind alone decides
        srv.hubs = vec![ip("192.0.2.1"), ip("192.0.2.2")];
        for (peer, answered) in [("192.0.2.1", true), ("192.0.2.2", true), ("192.0.2.3", false), ("192.0.2.9", true)] {
            assert_eq!(srv.may_read(ip(peer), own), answered, "{}", peer);
        }
        assert!(srv.may_read(ip("127.0.0.1"), ip("127.0.0.1")) && srv.may_read(ip("::1"), ip("::1")));
    }

    #[test]
    fn excess_connections_are_closed() {
        let (addr, _) = server(|s| s.max_connections = 4);
        let held: Vec<TcpStream> = (0..4).map(|_| TcpStream::connect(addr).unwrap()).collect();
        std::thread::sleep(Duration::from_millis(100));
        let mut extra = TcpStream::connect(addr).unwrap();
        extra.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut buf = [0u8; 16];
        assert_eq!(extra.read(&mut buf).unwrap(), 0); // closed without an answer
        drop(held);
        std::thread::sleep(Duration::from_millis(100));
        assert!(get(addr, "GET /api/status HTTP/1.0\r\n\r\n").starts_with("HTTP/1.0 200 OK"));
    }

    #[test]
    fn one_address_cannot_hold_every_connection() {
        // all from 127.0.0.1: its share (3) taken by idle connections, a fourth is closed though slots are free
        let (addr, _) = server(|s| { s.max_connections = 8; s.max_per_address = 3; });
        let held: Vec<TcpStream> = (0..3).map(|_| TcpStream::connect(addr).unwrap()).collect();
        std::thread::sleep(Duration::from_millis(100));
        let mut extra = TcpStream::connect(addr).unwrap();
        extra.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut buf = [0u8; 16];
        assert_eq!(extra.read(&mut buf).unwrap(), 0); // closed without an answer
        drop(held);
        std::thread::sleep(Duration::from_millis(100));
        assert!(get(addr, "GET /api/status HTTP/1.0\r\n\r\n").starts_with("HTTP/1.0 200 OK"));
    }

    #[test]
    fn another_address_is_admitted_while_one_holds_its_share() {
        let sampler = Arc::new(Sampler::new(0.05, None, "test".into(), "boottime"));
        let obs = Arc::new(Observations { groups: vec![], instance_id: "test".into(), clock_source: "boottime" });
        let mut srv = Server::new(sampler, obs, None, "0".into(), Value::obj());
        (srv.max_connections, srv.max_per_address) = (5, 2);
        let srv = Arc::new(srv);
        let (a, b, c): (IpAddr, IpAddr, IpAddr) = ("192.0.2.1".parse().unwrap(), "192.0.2.2".parse().unwrap(), "2001:db8::1".parse().unwrap());
        let a_slots: Vec<_> = (0..2).map(|_| srv.admit(a).unwrap()).collect();
        assert!(srv.admit(a).is_none()); // a's share is taken
        let b_slots: Vec<_> = (0..2).map(|_| srv.admit(b).unwrap()).collect(); // b is still answered
        let c_slot = srv.admit(c).unwrap();
        assert!(srv.admit("192.0.2.3".parse().unwrap()).is_none()); // every slot taken
        drop(a_slots);
        assert!(srv.admit(a).is_some()); // given back
        assert_eq!(srv.active.lock().unwrap().1.get(&a), None); // and the address forgotten when it has none
        drop((b_slots, c_slot));
        assert_eq!(srv.active.lock().unwrap().0, 0);
    }

    #[test]
    fn a_silent_client_is_dropped() {
        let (addr, _) = server(|s| s.request_timeout = Duration::from_millis(200));
        let mut s = TcpStream::connect(addr).unwrap();
        s.write_all(b"GET /api/sta").unwrap(); // part of a request line, then nothing
        s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let t0 = std::time::Instant::now();
        let mut out = Vec::new();
        assert_eq!(s.read_to_end(&mut out).unwrap(), 0);
        assert!(t0.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn a_trickling_client_is_dropped_at_the_deadline() {
        let (addr, _) = server(|s| s.request_timeout = Duration::from_millis(300));
        let mut s = TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let t0 = std::time::Instant::now();
        // one byte every 50 ms, each well within the timeout: the whole request still has 300 ms
        for b in b"GET /api/status HTTP/1.0\r\nX-Slow: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa" {
            if s.write_all(&[*b]).is_err() {
                break; // already closed
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let mut out = Vec::new();
        let _ = s.read_to_end(&mut out);
        assert!(out.is_empty(), "{:?}", String::from_utf8_lossy(&out)); // closed without an answer
        assert!(t0.elapsed() < Duration::from_secs(3), "{:?}", t0.elapsed());
        // a request sent at once is still answered
        assert!(get(addr, "GET /api/status HTTP/1.0\r\n\r\n").starts_with("HTTP/1.0 200 OK"));
    }

    #[test]
    fn a_query_string_on_a_fixed_endpoint_is_ignored() {
        let web = web_dir("query-string", &[("index.html", b"page"), ("app.js", b"js")]);
        let (addr, _) = server(|s| s.web = Some(web));
        let head = |r: &str| r.split("\r\n\r\n").next().unwrap().to_string();
        for (path, query) in [("/api/status", "?pretty"), ("/api/stats", "?x=1"), ("/api/observations", "?_=1700000000"),
                              ("/text", "?x"), ("/", "?v=2"), ("/app.js", "?v=2")] {
            let (plain, asked) = (get(addr, &format!("GET {} HTTP/1.0\r\n\r\n", path)), get(addr, &format!("GET {}{} HTTP/1.0\r\n\r\n", path, query)));
            // never 404: the same status line and headers as without it (but the date and length), Cache-Control:
            // no-store on the live answers included; /text answers 500 here, its test snapshot has no screen
            assert!(!asked.starts_with("HTTP/1.0 404"), "{}{}: {}", path, query, &asked[..asked.len().min(200)]);
            let strip = |h: String| h.lines().filter(|l| !l.starts_with("Date:") && !l.starts_with("Content-Length:")).collect::<Vec<_>>().join("\n");
            assert_eq!(strip(head(&asked)), strip(head(&plain)), "{}{}", path, query);
        }
        // the endpoints that take parameters still check theirs (replay_http_rejects_invalid_queries_and_needs_a_group)
    }

    #[test]
    fn answers_at_the_protocols_edges() {
        let (addr, _) = server(|_| {});
        let status = |r: &str| r.lines().next().unwrap_or("").to_string();
        assert_eq!(status(&get(addr, "GET /nothing HTTP/1.0\r\n\r\n")), "HTTP/1.0 404 Not Found");
        assert_eq!(status(&get(addr, "GET /nothing?x HTTP/1.0\r\n\r\n")), "HTTP/1.0 404 Not Found");
        assert_eq!(status(&get(addr, "POST /api/stats HTTP/1.0\r\n\r\n")), "HTTP/1.0 501 Unsupported method ('POST')");
        assert_eq!(status(&get(addr, "get / HTTP/1.0\r\n\r\n")), "HTTP/1.0 501 Unsupported method ('get')");
        // errors about the request line: a status line and headers too (no HTTP/0.9)
        assert_eq!(status(&get(addr, "GET /api/stats HTTP/2.0\r\n\r\n")), "HTTP/1.0 505 Invalid HTTP version (2.0)");
        let bad = get(addr, "GET / HTTP/x\r\n\r\n");
        assert!(bad.starts_with("HTTP/1.0 400 Bad request version ('HTTP/x')\r\n") && bad.contains("<p>Message: Bad request version ('HTTP/x').</p>"));
        assert_eq!(status(&get(addr, "A B C D\r\n\r\n")), "HTTP/1.0 400 Bad request syntax ('A B C D')");
        assert_eq!(status(&get(addr, &format!("GET /{} HTTP/1.0\r\n\r\n", "a".repeat(70000)))), "HTTP/1.0 414 URI Too Long");
        assert_eq!(status(&get(addr, &format!("GET / HTTP/1.0\r\n{}\r\n", "A: b\r\n".repeat(101)))),
                   "HTTP/1.0 431 Too many headers");
        let r = get(addr, "GET /api/samples?after=1 HTTP/1.0\r\n\r\n");
        assert!(r.starts_with("HTTP/1.0 404 Not Found\r\n") && r.contains("no-store") && r.ends_with(r#"{"code":"replay_unavailable"}"#));
        assert_eq!(get(addr, "GET //api/status HTTP/1.0\r\n\r\n").lines().next(), Some("HTTP/1.0 200 OK"));
        assert_eq!(status(&get(addr, "GET /api/status\r\n\r\n")), "HTTP/1.0 400 Bad request syntax ('GET /api/status')"); // no version
        assert_eq!(get(addr, "\r\n"), ""); // an empty request line: no answer
        let head = get(addr, "HEAD /api/status HTTP/1.0\r\n\r\n"); // 501: its headers, no page
        assert!(head.starts_with("HTTP/1.0 501 Unsupported method ('HEAD')\r\n") && head.ends_with("\r\n\r\n"), "{}", head);
        assert!(head.contains("\r\nContent-Length: "));
        assert_eq!(status(&get(addr, "GET /api/status HTTP/0.9\r\n\r\n")), "HTTP/1.0 505 Invalid HTTP version (0.9)");
        assert!(get(addr, "GET /api/status HTTP/1.1\r\n\r\n").starts_with("HTTP/1.0 200 OK")); // answered as 1.0
        assert!(get(addr, "GET /api/status HTTP/01.1\r\n\r\n").starts_with("HTTP/1.0 200 OK")); // the numbers, not the text
        // 99 header lines and the blank one: 100 lines, accepted; 100 and the blank one: 101, refused
        assert!(get(addr, &format!("GET /api/status HTTP/1.0\r\n{}\r\n", "A: b\r\n".repeat(99))).starts_with("HTTP/1.0 200 OK"));
        assert_eq!(status(&get(addr, &format!("GET / HTTP/1.0\r\n{}\r\n", "A: b\r\n".repeat(100)))),
                   "HTTP/1.0 431 Too many headers");
    }

    #[test]
    fn a_reader_that_stops_is_dropped() {
        // an answer far larger than the socket buffers, a client that never reads it: the write stops making
        // progress, times out, and the one connection slot is free again while the core keeps collecting
        let dir = std::env::temp_dir().join(format!("platmon-server-web-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("app.js"), vec![b'x'; 64 << 20]).unwrap();
        let web = dir.to_str().unwrap().to_string();
        let (addr, calls) = server(|s| {
            s.web = Some(web);
            s.max_connections = 1;
            s.write_timeout = Duration::from_millis(300);
        });
        let mut stuck = TcpStream::connect(addr).unwrap();
        stuck.write_all(b"GET /app.js HTTP/1.0\r\n\r\n").unwrap();
        std::thread::sleep(Duration::from_millis(200));
        let before = calls.load(Ordering::SeqCst);
        let t0 = std::time::Instant::now();
        let answer = loop { // refused while the slot is held, answered once the write gave up
            let r = get(addr, "GET /api/status HTTP/1.0\r\n\r\n");
            if !r.is_empty() || t0.elapsed() > Duration::from_secs(5) {
                break r;
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        assert!(answer.starts_with("HTTP/1.0 200 OK"), "{:?}", &answer[..answer.len().min(80)]);
        assert!(t0.elapsed() < Duration::from_secs(3), "slot held for {:?}", t0.elapsed());
        assert!(calls.load(Ordering::SeqCst) > before); // collecting went on meanwhile
        drop(stuck);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn no_snapshot_is_503() {
        let sampler = Arc::new(Sampler::new(1.0, None, "x".into(), "boottime"));
        let obs = Arc::new(Observations { groups: vec![], instance_id: "x".into(), clock_source: "boottime" });
        let mut srv = Server::new(sampler, obs, None, "0".into(), Value::obj());
        srv.first_wait = Duration::from_millis(50);
        let listener = bind("127.0.0.1", 0).unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || Arc::new(srv).serve(listener));
        let r = get(addr, "GET /api/stats HTTP/1.0\r\n\r\n");
        assert!(r.starts_with("HTTP/1.0 503 Service Unavailable\r\n"), "{}", r);
        assert!(r.ends_with(r#"{"error": "no current data (not collected yet, or collection keeps failing)", "schema_version": 1, "code": "no_current_data", "instance_id": "x", "sample": null}"#));
    }

    // tests/runtime/test_server.py, ported where live_http.py and runtime_fixture.py do not show it
    // (docs/development/python-test-port.md).
    fn web_dir(name: &str, files: &[(&str, &[u8])]) -> String {
        let dir = std::env::temp_dir().join(format!("platmon-server-{}-{}", name, std::process::id()));
        for (path, bytes) in files {
            let p = dir.join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, bytes).unwrap();
        }
        dir.to_str().unwrap().to_string()
    }

    #[test]
    fn web_paths_stay_inside_the_web_directory() {
        // the directory is web/ inside a parent holding files the server must never send
        let parent = web_dir("inside", &[("secret.js", b"outside"), ("web/index.html", b"page"), ("web/app.js", b"js"),
                                          ("web/assets/brand/new.svg", b"<svg/>"), ("web/notes.txt", b"unknown type"),
                                          ("web/.hidden.js", b"hidden"), ("web/app.js.bak", b"backup"), ("web/dir.js/x.js", b"x")]);
        let web = format!("{}/web", parent);
        #[cfg(unix)]
        std::os::unix::fs::symlink(format!("{}/secret.js", parent), format!("{}/link.js", web)).unwrap();
        let (addr, _) = server(|s| s.web = Some(web.clone()));
        // any regular file of a known type is served, listed nowhere, with its type from the extension
        for (path, ctype, body) in [("/assets/brand/new.svg", "image/svg+xml", "<svg/>"), ("/app.js?v=2", "text/javascript; charset=utf-8", "js"),
                                    ("/index.html", "text/html; charset=utf-8", "page"), ("/dir.js/x.js", "text/javascript; charset=utf-8", "x")] {
            let r = get(addr, &format!("GET {} HTTP/1.0\r\n\r\n", path));
            assert!(r.starts_with("HTTP/1.0 200 OK\r\n") && r.contains(&format!("\r\nContent-Type: {}\r\n", ctype)) && r.ends_with(body),
                    "{}: {:?}", path, &r[..r.len().min(200)]);
        }
        for path in ["/private.js", "/../secret.js", "/%2e%2e/secret.js", "/..%2fsecret.js", "/assets/brand/", "/assets/brand", "/assets",
                     "/assets/brand/../../index.html", "/assets/brand/%2e%2e/%2e%2e/index.html", "/assets//brand/new.svg",
                     "/notes.txt", "/.hidden.js", "/app.js.bak", "/dir.js", "/link.js", "/app.js%00", "/assets\\brand\\new.svg",
                     "/C:/secret.js", "/APP.JS", "/web/app.js"] {
            let r = get(addr, &format!("GET {} HTTP/1.0\r\n\r\n", path));
            assert!(r.starts_with("HTTP/1.0 404 Not Found\r\n") && !r.contains("outside"), "{}: {:?}", path, &r[..r.len().min(60)]);
        }
        std::fs::remove_dir_all(&parent).unwrap();
    }

    #[test]
    fn a_missing_page_names_its_package_and_the_api_still_answers() {
        let web = web_dir("no-page", &[("app.js", b"js")]); // a web directory without index.html
        let (addr, _) = server(|s| s.web = Some(web.clone()));
        for path in ["/", "/index.html", "/?x"] {
            let r = get(addr, &format!("GET {} HTTP/1.0\r\n\r\n", path));
            assert!(r.starts_with("HTTP/1.0 404 Not Found\r\n") && r.contains("\r\nContent-Type: text/plain; charset=utf-8\r\n")
                    && r.ends_with(std::str::from_utf8(NO_PAGE).unwrap()) && r.contains("platmon-frontend"), "{}: {}", path, r);
        }
        assert!(get(addr, "GET /api/status HTTP/1.0\r\n\r\n").starts_with("HTTP/1.0 200 OK\r\n"));
        assert!(get(addr, "GET /nothing.js HTTP/1.0\r\n\r\n").contains("<p>Error code: 404</p>")); // other files: the usual 404
        std::fs::remove_dir_all(&web).unwrap();
        // web = no: / is a plain 404, the page is off rather than missing
        let (off, _) = server(|_| {});
        assert!(!get(off, "GET / HTTP/1.0\r\n\r\n").contains("platmon-frontend"));
    }

    #[test]
    fn status_carries_the_version_and_levels() {
        let (addr, _) = server(|s| { s.version = "9.8.7".into(); s.levels = json::parse(r#"{"cpu": [70.0, 85.0]}"#).unwrap(); });
        let r = get(addr, "GET /api/status HTTP/1.0\r\n\r\n");
        let body = json::parse(r.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        assert_eq!(body.get("version"), Some(&Value::from("9.8.7")));
        assert_eq!(body.get("levels").and_then(|l| l.get("cpu")).map(|c| c.to_py()), Some("[70.0, 85.0]".to_string()));
    }

    #[test]
    #[cfg(target_os = "linux")] // the send buffer is set through libc
    fn a_slow_but_steady_reader_gets_the_whole_answer() {
        // the write timeout is a limit on no progress, not on the whole answer: /api/history can be large
        let web = web_dir("steady", &[("app.js", &vec![b'x'; 4 << 20])]);
        let sampler = Arc::new(Sampler::new(1.0, None, "test".into(), "boottime"));
        let obs = Arc::new(Observations { groups: vec![], instance_id: "test".into(), clock_source: "boottime" });
        let mut srv = Server::new(sampler, obs, Some(web.clone()), "0".into(), Value::obj());
        srv.write_timeout = Duration::from_millis(300);
        let listener = bind("127.0.0.1", 0).unwrap();
        // a small send buffer, as Python's test sets it: the kernel wakes a blocked writer once a third of the
        // buffer is free, so with the buffers it grows to by itself one wait could outlast a short timeout
        let size: libc::c_int = 4096;
        let fd = std::os::fd::AsRawFd::as_raw_fd(&listener);
        assert_eq!(unsafe { libc::setsockopt(fd, libc::SOL_SOCKET, libc::SO_SNDBUF, (&size as *const libc::c_int).cast(), 4) }, 0);
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || Arc::new(srv).serve(listener));
        let mut c = TcpStream::connect(addr).unwrap();
        c.write_all(b"GET /app.js HTTP/1.0\r\n\r\n").unwrap();
        let (mut got, mut buf, t0) = (Vec::new(), vec![0u8; 64 << 10], std::time::Instant::now()); // 64 reads at least: over 1 s
        loop {
            let n = c.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            got.extend_from_slice(&buf[..n]);
            std::thread::sleep(Duration::from_millis(20)); // reading slowly, but always within the timeout
        }
        assert!(t0.elapsed() > Duration::from_millis(300), "{:?}", t0.elapsed()); // longer than one timeout in all
        let start = got.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
        assert_eq!(got.len() - start, 4 << 20);
        std::fs::remove_dir_all(&web).unwrap();
    }

    #[test]
    fn replay_http_rejects_invalid_queries_and_needs_a_group() {
        let mut sampler = Sampler::new(1.0, None, "test".into(), "boottime");
        sampler.replay = Some(Arc::new(crate::replay::Replay::new("test".into(), "boottime", &["battery"], 600.0, 1 << 20)));
        let obs = Arc::new(Observations { groups: vec![], instance_id: "test".into(), clock_source: "boottime" });
        let listener = bind("127.0.0.1", 0).unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = Arc::new(Server::new(Arc::new(sampler), obs, None, "0".into(), Value::obj()));
        std::thread::spawn(move || srv.serve(listener));
        let long = format!("instance_id={}", "x".repeat(129));
        let big = format!("after={}", "9".repeat(20));
        for query in ["after=1", "after=-1", "after=1.0", "after=", "limit=0", "limit=101", "limit=", "limit=nan", "limit=1&limit=2",
                      "extra=x", "group=battery", "instance_id=", &long, &big, "limit=1&after=0&instance_id=x&extra=x&other=y"] {
            let r = get(addr, &format!("GET /api/samples?{} HTTP/1.0\r\n\r\n", query));
            assert!(r.starts_with("HTTP/1.0 400 ") && r.contains(r#""code":"invalid_query""#) && r.contains("Cache-Control: no-store"), "{}: {}", query, r);
        }
        for query in ["", "group=core", "group=unknown", "group=wifi&group=battery"] {
            let r = get(addr, &format!("GET /api/observation-samples?{} HTTP/1.0\r\n\r\n", query));
            assert!(r.starts_with("HTTP/1.0 400 "), "{}: {}", query, r);
        }
    }

    #[test]
    fn get_status_reads_the_status_line() {
        let (addr, _) = server(|_| {});
        let port = addr.port();
        let t0 = std::time::Instant::now();
        let code = loop { // 503 until the first snapshot, then 200
            let c = get_status("127.0.0.1", port, "/api/stats", Duration::from_secs(4)).unwrap();
            if c == 200 || t0.elapsed() > Duration::from_secs(5) {
                break c;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        assert_eq!(code, 200);
        assert_eq!(get_status("127.0.0.1", port, "/nope", Duration::from_secs(4)).unwrap(), 404);
        let closed = crate::platform::HeldPort::new(); // bound, never listening: no parallel test's listener can take it
        assert!(get_status("127.0.0.1", closed.port, "/api/stats", Duration::from_secs(1)).is_err()); // refused
    }
}
