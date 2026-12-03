//! The tablet's way in: a small web server in the home network.
//!
//! It answers only addresses of the local network (and this machine), only requests made
//! to its own address (a page of another site whose name was turned to this machine - DNS
//! rebinding - is turned away by its `Host`), and nothing but the page and the pairing to a
//! tablet that is not paired: the bus's displays and its keys go through a WebSocket that
//! first wants a paired tablet's token. What the tablet presses is queued here and done by
//! the game's own loop on its next frame, never by the server's threads.
//!
//! - `GET /`: the page (one file, nothing loaded from elsewhere).
//! - `POST /api/pair` `{"code": "123456", "name": "..."}`: `{"token": "..."}`, or 403 / 429.
//! - `GET /ws`: the WebSocket. The tablet says `{"t":"hello","token":...}` first; the game
//!   sends `{"t":"bus",...}` (the bus's devices, `crate::device::Device`) whenever the bus
//!   changes and each device's display as a binary message (its device's number, the bus's
//!   version as 4 bytes, a PNG) whenever it changes, and the same of the device's whole
//!   front once (its number with the bit `0x80`). The tablet sends
//!   `{"t":"key","bus":v,"dev":d,"key":k,"down":true|false}`.

use crate::pair::{PairError, Paired, Pairing};
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tungstenite::Message;

/// The port the game listens on first; the next nine if it is taken.
pub const PORT: u16 = 38095;
const HEAD_MAX: usize = 8192;
const BODY_MAX: usize = 1024;
const REQUEST_TIME: Duration = Duration::from_secs(5);
/// Tablets connected at once, at most.
const MAX_SOCKETS: usize = 8;
/// Key messages a tablet may send in a second.
const KEYS_PER_SECOND: u32 = 30;

static PAGE: &str = include_str!("../web/index.html");

/// A key the tablet pressed or let go of, for the game's loop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Press {
    /// The bus's version it was meant for (`Server::set_bus`): a press for a bus that is
    /// gone is dropped.
    pub bus: u32,
    pub device: u32,
    pub key: u32,
    pub down: bool,
}

#[derive(Default)]
struct BusState {
    version: u32,
    json: Arc<String>,
    /// Per device: the version of its display's picture and the PNG; then, per device, the
    /// same of its face (`Server::set_face`).
    displays: Vec<(u64, Arc<Vec<u8>>)>,
}

struct Shared {
    pairing: Mutex<Pairing>,
    bus: Mutex<BusState>,
    presses: Mutex<Vec<Press>>,
    sockets: AtomicUsize,
    stop: AtomicBool,
}

/// The server, running while this is kept.
pub struct Server {
    shared: Arc<Shared>,
    port: u16,
    ip: IpAddr,
}

/// Whether an address belongs to the local network or this machine.
pub fn local_peer(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return local_peer(IpAddr::V4(v4));
            }
            let s = v6.segments()[0];
            v6.is_loopback() || (s & 0xfe00) == 0xfc00 || (s & 0xffc0) == 0xfe80
        }
    }
}

/// Whether a request's `Host` names this server by an address (or as `localhost`): a name
/// of another site pointed at this machine is not one.
pub fn host_ok(host: &str) -> bool {
    let h = host.trim();
    // (the port, where there is one, is digits and nothing else: the host goes into a header)
    let port_ok = |p: Option<&str>| p.is_none_or(|p| !p.is_empty() && p.len() <= 5 && p.bytes().all(|b| b.is_ascii_digit()));
    if let Some(rest) = h.strip_prefix('[') {
        return match rest.split_once(']') {
            Some((inside, after)) => {
                inside.parse::<std::net::Ipv6Addr>().is_ok() && (after.is_empty() || port_ok(after.strip_prefix(':').or(Some(""))))
            }
            None => false,
        };
    }
    let (name, port) = match h.rsplit_once(':') {
        Some((n, p)) => (n, Some(p)),
        None => (h, None),
    };
    port_ok(port) && (name.eq_ignore_ascii_case("localhost") || name.parse::<Ipv4Addr>().is_ok())
}

/// The address of this machine in the home network: the one its default route leaves by
/// (asked of the system with a socket that sends nothing; 192.0.2.1 is an address for
/// documentation that is never reached).
pub fn lan_ip() -> IpAddr {
    UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| {
            s.connect("192.0.2.1:9")?;
            s.local_addr()
        })
        .map(|a| a.ip())
        .ok()
        .filter(|ip| !ip.is_unspecified())
        .unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST))
}

/// A request's head, read but not taken off the socket.
struct Head {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    len: usize,
}

impl Head {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

fn parse_head(raw: &[u8]) -> Option<Head> {
    let end = raw.windows(4).position(|w| w == b"\r\n\r\n")? + 4;
    let text = std::str::from_utf8(&raw[..end]).ok()?;
    let mut lines = text.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let method = first.next()?.to_string();
    let path = first.next()?.to_string();
    let headers = lines
        .filter(|l| !l.is_empty())
        .filter_map(|l| l.split_once(':').map(|(n, v)| (n.trim().to_string(), v.trim().to_string())))
        .collect();
    Some(Head { method, path, headers, len: end })
}

fn peek_head(s: &TcpStream) -> Option<Head> {
    let deadline = Instant::now() + REQUEST_TIME;
    let mut buf = vec![0u8; HEAD_MAX];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() || s.set_read_timeout(Some(left)).is_err() {
            return None;
        }
        let n = s.peek(&mut buf).ok()?;
        if n == 0 {
            return None;
        }
        if let Some(h) = parse_head(&buf[..n]) {
            return Some(h);
        }
        if n >= HEAD_MAX {
            return None;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn respond(s: &mut TcpStream, status: &str, kind: &str, body: &[u8]) {
    respond_page(s, status, kind, body, "");
}

/// `host`: the server's own address, which the page may open its WebSocket to (a browser
/// that does not count `ws:` as the page's own origin is told so).
fn respond_page(s: &mut TcpStream, status: &str, kind: &str, body: &[u8], host: &str) {
    let ws = if host.is_empty() { String::new() } else { format!(" ws://{host}") };
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src blob: data:; connect-src 'self'{ws}; base-uri 'none'; form-action 'none'; frame-ancestors 'none'\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = s.write_all(head.as_bytes());
    let _ = s.write_all(body);
    let _ = s.flush();
}

/// The `Origin` a request names is this server's own (`http://<Host>`), or none at all.
fn same_origin(origin: Option<&str>, host: &str) -> bool {
    match origin {
        None => true,
        Some(o) => o.eq_ignore_ascii_case(&format!("http://{host}")),
    }
}

impl Server {
    /// Listen on `port` (or one of the nine after it). `file`: where the paired tablets are kept.
    pub fn start(port: u16, file: Option<PathBuf>) -> std::io::Result<Server> {
        let mut last = None;
        for p in port..port.saturating_add(10) {
            match TcpListener::bind(SocketAddr::from(([0, 0, 0, 0], p))) {
                Ok(l) => return Ok(Self::serve(l, file)),
                Err(e) => last = Some(e),
            }
        }
        Err(last.unwrap_or_else(|| std::io::Error::other("no port")))
    }

    fn serve(listener: TcpListener, file: Option<PathBuf>) -> Server {
        let port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
        let shared = Arc::new(Shared {
            pairing: Mutex::new(Pairing::new(file)),
            bus: Mutex::new(BusState::default()),
            presses: Mutex::new(Vec::new()),
            sockets: AtomicUsize::new(0),
            stop: AtomicBool::new(false),
        });
        let sh = shared.clone();
        let _ = listener.set_nonblocking(true);
        let spawned = std::thread::Builder::new().name("telemetry".into()).spawn(move || {
            while !sh.stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((s, peer)) => {
                        if !local_peer(peer.ip()) {
                            log::info!("telemetry: {peer} is not in the local network, turned away");
                            continue;
                        }
                        let _ = s.set_nonblocking(false);
                        let sh = sh.clone();
                        let _ = std::thread::Builder::new().name("telemetry-conn".into()).spawn(move || connection(s, peer.ip(), &sh));
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(50)),
                    Err(_) => std::thread::sleep(Duration::from_millis(200)),
                }
            }
        });
        if let Err(e) = spawned {
            log::warn!("telemetry: no thread for the server: {e}");
        }
        log::info!("telemetry: listening on port {port}");
        Server { shared, port, ip: lan_ip() }
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// The address a tablet opens.
    pub fn address(&self) -> String {
        match self.ip {
            IpAddr::V6(v6) => format!("http://[{v6}]:{}/", self.port),
            ip => format!("http://{ip}:{}/", self.port),
        }
    }

    /// The code to show and the seconds it is good for.
    pub fn code(&self) -> (String, u64) {
        let mut p = self.shared.pairing.lock().unwrap_or_else(|e| e.into_inner());
        let c = p.code().to_string();
        (c, p.code_left())
    }

    /// The address with the code in it: what the QR code carries.
    pub fn pair_url(&self) -> String {
        format!("{}#code={}", self.address(), self.code().0)
    }

    /// The QR code of `pair_url`, as rows of dark (true) modules.
    pub fn qr(&self) -> Vec<Vec<bool>> {
        qr_modules(&self.pair_url())
    }

    /// Tablets connected now.
    pub fn connected(&self) -> usize {
        self.shared.sockets.load(Ordering::Relaxed)
    }

    pub fn paired(&self) -> Vec<Paired> {
        self.shared.pairing.lock().unwrap_or_else(|e| e.into_inner()).devices().to_vec()
    }

    /// Send a paired tablet away (by its hash), or all of them (None): their connections end.
    pub fn forget(&self, hash: Option<&str>) {
        self.shared.pairing.lock().unwrap_or_else(|e| e.into_inner()).forget(hash);
    }

    /// A new bus (or none) with `devices` devices: `json` makes its JSON from its version,
    /// which is returned.
    pub fn set_bus(&self, devices: usize, json: impl FnOnce(u32) -> String) -> u32 {
        let mut b = self.shared.bus.lock().unwrap_or_else(|e| e.into_inner());
        b.version = b.version.wrapping_add(1);
        b.json = Arc::new(json(b.version));
        b.displays = vec![(0, Arc::new(Vec::new())); devices * 2];
        b.version
    }

    /// A device's display changed.
    pub fn set_display(&self, device: usize, png: Vec<u8>) {
        let mut b = self.shared.bus.lock().unwrap_or_else(|e| e.into_inner());
        if device < b.displays.len() / 2 {
            let d = &mut b.displays[device];
            d.0 += 1;
            d.1 = Arc::new(png);
        }
    }

    /// The picture of a device's whole front, as the bus's model shows it (sent with the
    /// first byte `0x80 | device`).
    pub fn set_face(&self, device: usize, png: Vec<u8>) {
        let mut b = self.shared.bus.lock().unwrap_or_else(|e| e.into_inner());
        let n = b.displays.len() / 2;
        if device < n {
            let d = &mut b.displays[n + device];
            d.0 += 1;
            d.1 = Arc::new(png);
        }
    }

    /// What the tablets pressed since the last call.
    pub fn take_presses(&self) -> Vec<Press> {
        std::mem::take(&mut *self.shared.presses.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
    }
}

/// The QR code of a text, as rows of dark (true) modules, without the quiet zone.
pub fn qr_modules(text: &str) -> Vec<Vec<bool>> {
    match qrcodegen::QrCode::encode_text(text, qrcodegen::QrCodeEcc::Medium) {
        Ok(q) => (0..q.size()).map(|y| (0..q.size()).map(|x| q.get_module(x, y)).collect()).collect(),
        Err(_) => Vec::new(),
    }
}

fn connection(mut s: TcpStream, peer: IpAddr, sh: &Arc<Shared>) {
    let Some(head) = peek_head(&s) else { return };
    let host = head.header("host").unwrap_or("").to_string();
    if !host_ok(&host) {
        let _ = s.read_exact(&mut vec![0u8; head.len]);
        respond(&mut s, "421 Misdirected Request", "text/plain", b"Open the address the game shows.");
        return;
    }
    let path = head.path.split(['?', '#']).next().unwrap_or("").to_string();
    if path == "/ws" && head.header("upgrade").is_some_and(|u| u.eq_ignore_ascii_case("websocket")) {
        if !same_origin(head.header("origin"), &host) || head.header("origin").is_none() {
            let _ = s.read_exact(&mut vec![0u8; head.len]);
            respond(&mut s, "403 Forbidden", "text/plain", b"");
            return;
        }
        if sh.sockets.load(Ordering::Relaxed) >= MAX_SOCKETS {
            let _ = s.read_exact(&mut vec![0u8; head.len]);
            respond(&mut s, "503 Service Unavailable", "text/plain", b"Too many tablets.");
            return;
        }
        socket(s, sh);
        return;
    }
    let mut taken = vec![0u8; head.len];
    if s.read_exact(&mut taken).is_err() {
        return;
    }
    match (head.method.as_str(), path.as_str()) {
        ("GET", "/") | ("GET", "/index.html") => respond_page(&mut s, "200 OK", "text/html; charset=utf-8", PAGE.as_bytes(), &host),
        ("GET", "/favicon.ico") => respond(&mut s, "204 No Content", "text/plain", b""),
        ("POST", "/api/pair") => {
            if !same_origin(head.header("origin"), &host) {
                respond(&mut s, "403 Forbidden", "application/json", br#"{"error":"origin"}"#);
                return;
            }
            let len: usize = head.header("content-length").and_then(|l| l.parse().ok()).unwrap_or(0);
            if len > BODY_MAX {
                respond(&mut s, "413 Payload Too Large", "application/json", br#"{"error":"size"}"#);
                return;
            }
            let mut body = vec![0u8; len];
            if s.read_exact(&mut body).is_err() {
                return;
            }
            let v: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
            let code = v.get("code").and_then(|c| c.as_str()).unwrap_or("");
            let name = v.get("name").and_then(|c| c.as_str()).unwrap_or("");
            let result = sh.pairing.lock().unwrap_or_else(|e| e.into_inner()).pair(peer, code, name);
            match result {
                Ok(token) => {
                    log::info!("telemetry: a tablet at {peer} is paired");
                    respond(&mut s, "200 OK", "application/json", serde_json::json!({ "token": token }).to_string().as_bytes())
                }
                Err(PairError::Wrong) => respond(&mut s, "403 Forbidden", "application/json", br#"{"error":"wrong"}"#),
                Err(PairError::Wait) => respond(&mut s, "429 Too Many Requests", "application/json", br#"{"error":"wait"}"#),
            }
        }
        _ => respond(&mut s, "404 Not Found", "text/plain", b"Not found"),
    }
}

/// Holds the count of open sockets up while a socket lives.
struct Count<'a>(&'a AtomicUsize);
impl Drop for Count<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

fn socket(s: TcpStream, sh: &Arc<Shared>) {
    let _ = s.set_read_timeout(Some(Duration::from_millis(60)));
    let _ = s.set_nodelay(true);
    let cfg = tungstenite::protocol::WebSocketConfig::default().max_message_size(Some(4096)).max_frame_size(Some(4096));
    let Ok(mut ws) = tungstenite::accept_with_config(s, Some(cfg)) else { return };
    sh.sockets.fetch_add(1, Ordering::Relaxed);
    let _count = Count(&sh.sockets);
    let opened = Instant::now();
    let mut token: Option<String> = None;
    let mut sent_bus = 0u32;
    let mut sent_displays: Vec<u64> = Vec::new();
    let mut checked = Instant::now();
    let mut window = (Instant::now(), 0u32);
    let mut pinged = Instant::now();
    loop {
        if sh.stop.load(Ordering::Relaxed) {
            let _ = ws.close(None);
            return;
        }
        match ws.read() {
            Ok(Message::Text(t)) => {
                let v: serde_json::Value = serde_json::from_str(t.as_str()).unwrap_or_default();
                match v.get("t").and_then(|t| t.as_str()) {
                    Some("hello") if token.is_none() => {
                        let given = v.get("token").and_then(|t| t.as_str()).unwrap_or("").to_string();
                        let known = sh.pairing.lock().unwrap_or_else(|e| e.into_inner()).knows(&given);
                        if !known {
                            let _ = ws.send(Message::text(r#"{"t":"denied"}"#));
                            let _ = ws.close(None);
                            return;
                        }
                        token = Some(given);
                        let _ = ws.send(Message::text(r#"{"t":"welcome"}"#));
                    }
                    Some("key") if token.is_some() => {
                        if window.0.elapsed() >= Duration::from_secs(1) {
                            window = (Instant::now(), 0);
                        }
                        window.1 += 1;
                        if window.1 > KEYS_PER_SECOND {
                            continue;
                        }
                        let num = |k: &str| v.get(k).and_then(|x| x.as_u64()).and_then(|x| u32::try_from(x).ok());
                        if let (Some(bus), Some(device), Some(key), Some(down)) = (num("bus"), num("dev"), num("key"), v.get("down").and_then(|d| d.as_bool())) {
                            sh.presses.lock().unwrap_or_else(|e| e.into_inner()).push(Press { bus, device, key, down });
                        }
                    }
                    _ => {}
                }
            }
            Ok(Message::Close(_)) => return,
            Ok(_) => {}
            Err(tungstenite::Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(_) => return,
        }
        let Some(tok) = token.as_ref() else {
            if opened.elapsed() > Duration::from_secs(10) {
                let _ = ws.close(None);
                return;
            }
            continue;
        };
        // a tablet sent away in the game is cut off
        if checked.elapsed() > Duration::from_secs(1) {
            checked = Instant::now();
            if !sh.pairing.lock().unwrap_or_else(|e| e.into_inner()).knows(tok) {
                let _ = ws.send(Message::text(r#"{"t":"denied"}"#));
                let _ = ws.close(None);
                return;
            }
        }
        let (version, json, displays) = {
            let b = sh.bus.lock().unwrap_or_else(|e| e.into_inner());
            (b.version, b.json.clone(), b.displays.clone())
        };
        if version != sent_bus && !json.is_empty() {
            if ws.send(Message::text(json.as_str())).is_err() {
                return;
            }
            sent_bus = version;
            sent_displays = vec![0; displays.len()];
        }
        for (i, (n, png)) in displays.iter().enumerate() {
            if sent_displays.get(i).is_some_and(|s| s != n) && !png.is_empty() {
                let mut msg = Vec::with_capacity(png.len() + 5);
                let devices = displays.len() / 2;
                msg.push(if i < devices { i as u8 } else { 0x80 | (i - devices) as u8 });
                msg.extend_from_slice(&version.to_le_bytes());
                msg.extend_from_slice(png);
                if ws.send(Message::binary(msg)).is_err() {
                    return;
                }
                sent_displays[i] = *n;
            }
        }
        if pinged.elapsed() > Duration::from_secs(10) {
            pinged = Instant::now();
            if ws.send(Message::Ping(Default::default())).is_err() {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests;
