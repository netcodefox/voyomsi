use super::*;
use std::io::{Read, Write};
use std::net::TcpStream;
use tungstenite::client::IntoClientRequest;

fn server() -> Server {
    // (port 0: one the system picks)
    Server::start(0, None).unwrap()
}

fn http(port: u16, req: &str) -> (u16, String) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.write_all(req.as_bytes()).unwrap();
    let mut out = String::new();
    let _ = s.read_to_string(&mut out);
    let status = out.split(' ').nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
    let body = out.split_once("\r\n\r\n").map(|(_, b)| b.to_string()).unwrap_or_default();
    (status, body)
}

fn pair(srv: &Server, code: &str) -> (u16, String) {
    let body = format!(r#"{{"code":"{code}","name":"Test"}}"#);
    let port = srv.port();
    http(port, &format!("POST /api/pair HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: http://127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()))
}

type Ws = tungstenite::WebSocket<TcpStream>;

fn open_ws(port: u16, origin: Option<&str>) -> Result<Ws, tungstenite::Error> {
    let mut req = format!("ws://127.0.0.1:{port}/ws").into_client_request().unwrap();
    if let Some(o) = origin {
        req.headers_mut().insert("Origin", o.parse().unwrap());
    }
    let s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    tungstenite::client(req, s).map(|(ws, _)| ws).map_err(|e| match e {
        tungstenite::HandshakeError::Failure(e) => e,
        tungstenite::HandshakeError::Interrupted(_) => tungstenite::Error::ConnectionClosed,
    })
}

fn next_text(ws: &mut Ws) -> serde_json::Value {
    loop {
        match ws.read().unwrap() {
            Message::Text(t) => return serde_json::from_str(t.as_str()).unwrap(),
            Message::Binary(_) | Message::Ping(_) | Message::Pong(_) => {}
            m => panic!("unexpected {m:?}"),
        }
    }
}

#[test]
fn addresses_of_the_home_network_only() {
    for ip in ["127.0.0.1", "192.168.1.20", "10.0.0.7", "172.16.4.1", "169.254.3.3", "::1", "fe80::1", "fd00::5", "::ffff:192.168.0.2"] {
        assert!(local_peer(ip.parse().unwrap()), "{ip}");
    }
    for ip in ["8.8.8.8", "100.64.0.1", "2a00:1450::1", "::ffff:1.1.1.1", "172.32.0.1"] {
        assert!(!local_peer(ip.parse().unwrap()), "{ip}");
    }
}

#[test]
fn requests_name_the_server_by_its_address() {
    for h in ["192.168.1.5:38095", "127.0.0.1", "localhost:38095", "[fe80::1]:38095", "[::1]"] {
        assert!(host_ok(h), "{h}");
    }
    for h in ["evil.example:38095", "voyomsi.local", "", "192.168.1.5:80; script-src *", "192.168.1.5:", "[::1]x", "1.2.3.4.5"] {
        assert!(!host_ok(h), "{h}");
    }
}

#[test]
fn the_page_and_its_guards() {
    let srv = server();
    let port = srv.port();
    let (status, body) = http(port, &format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"));
    assert_eq!(status, 200);
    assert!(body.contains("VoyOMSI Telemetrie"));
    // a name of another site pointed at this machine
    let (status, _) = http(port, &format!("GET / HTTP/1.1\r\nHost: rebound.example:{port}\r\n\r\n"));
    assert_eq!(status, 421);
    let (status, _) = http(port, &format!("GET /etc/passwd HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"));
    assert_eq!(status, 404);
    // a page of another site posting a guess
    let (status, _) = http(port, &format!("POST /api/pair HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: http://evil.example\r\nContent-Length: 2\r\n\r\n{{}}"));
    assert_eq!(status, 403);
}

#[test]
fn a_paired_tablet_sees_the_bus_and_presses_its_keys() {
    let srv = server();
    let port = srv.port();
    let origin = format!("http://127.0.0.1:{port}");
    let (status, body) = pair(&srv, if srv.code().0 == "000000" { "000001" } else { "000000" });
    assert_eq!(status, 403, "{body}");
    let (status, body) = pair(&srv, &srv.code().0);
    assert_eq!(status, 200, "{body}");
    let token = serde_json::from_str::<serde_json::Value>(&body).unwrap()["token"].as_str().unwrap().to_string();
    assert_eq!(srv.paired().len(), 1);

    // no Origin: no socket (a browser always sends one)
    assert!(open_ws(port, None).is_err());
    // a wrong token is turned away
    let mut bad = open_ws(port, Some(&origin)).unwrap();
    bad.send(Message::text(r#"{"t":"hello","token":"x"}"#)).unwrap();
    assert_eq!(next_text(&mut bad)["t"], "denied");

    let version = srv.set_bus(1, |n| format!(r#"{{"t":"bus","version":{n},"name":"Bus","devices":[]}}"#));
    let mut ws = open_ws(port, Some(&origin)).unwrap();
    // keys before the hello are not taken
    ws.send(Message::text(format!(r#"{{"t":"key","bus":{version},"dev":0,"key":1,"down":true}}"#))).unwrap();
    ws.send(Message::text(format!(r#"{{"t":"hello","token":"{token}"}}"#))).unwrap();
    assert_eq!(next_text(&mut ws)["t"], "welcome");
    let bus = next_text(&mut ws);
    assert_eq!(bus["t"], "bus");
    assert_eq!(bus["version"], version);
    srv.set_display(0, vec![1, 2, 3]);
    let bin = loop {
        if let Message::Binary(b) = ws.read().unwrap() {
            break b;
        }
    };
    assert_eq!(bin[0], 0);
    assert_eq!(u32::from_le_bytes([bin[1], bin[2], bin[3], bin[4]]), version);
    assert_eq!(&bin[5..], &[1, 2, 3]);
    assert_eq!(srv.connected(), 1);

    ws.send(Message::text(format!(r#"{{"t":"key","bus":{version},"dev":0,"key":7,"down":true}}"#))).unwrap();
    ws.send(Message::text(format!(r#"{{"t":"key","bus":{version},"dev":0,"key":7,"down":false}}"#))).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut got = Vec::new();
    while got.len() < 2 && Instant::now() < deadline {
        got.extend(srv.take_presses());
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(got, vec![Press { bus: version, device: 0, key: 7, down: true }, Press { bus: version, device: 0, key: 7, down: false }]);

    // sent away in the game: cut off
    srv.forget(None);
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut denied = false;
    while Instant::now() < deadline {
        match ws.read() {
            Ok(Message::Text(t)) if t.as_str().contains("denied") => {
                denied = true;
                break;
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
    assert!(denied);
}

#[test]
fn the_qr_code_carries_the_pairing_address() {
    let srv = server();
    let url = srv.pair_url();
    assert!(url.starts_with("http://") && url.contains(&format!(":{}/#code=", srv.port())));
    let q = srv.qr();
    assert!(q.len() >= 21 && q.iter().all(|r| r.len() == q.len()));
    // the finder pattern's corner
    assert!(q[0][0] && q[0][6] && q[6][0] && !q[1][1]);
}
