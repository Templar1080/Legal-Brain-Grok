//! End-to-end tests for the HTTP server and client talking to each other.

use lb_net::client::HttpClient;
use lb_net::http::Request;
use lb_net::server::{serve_with_listener, Router, ServerConfig};
use lb_net::Response;
use std::io::Write;
use std::net::TcpListener;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

fn start(router: Router) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let config = ServerConfig {
        workers: 4,
        idle_timeout: Duration::from_secs(5),
        ..Default::default()
    };
    thread::spawn(move || {
        let _ = serve_with_listener(listener, config, Arc::new(router));
    });
    format!("http://{}", addr)
}

#[test]
fn get_and_post_round_trip() {
    let base = start(
        Router::new()
            .get("/hello", |_| Response::text(200, "world"))
            .post("/echo", |r| Response::text(200, String::from_utf8_lossy(&r.body).to_string())),
    );
    let client = HttpClient::new(Duration::from_secs(5));

    let mut resp = client.send("GET", &format!("{base}/hello"), &[], None).unwrap();
    assert_eq!(resp.status, 200);
    assert_eq!(resp.read_all(1024).unwrap(), b"world");

    let mut resp = client
        .send("POST", &format!("{base}/echo"), &[], Some(b"payload"))
        .unwrap();
    assert_eq!(resp.read_all(1024).unwrap(), b"payload");
}

#[test]
fn keep_alive_serves_several_requests_on_one_socket() {
    let base = start(Router::new().get("/n", |_| Response::text(200, "ok")));
    let host_port = base.trim_start_matches("http://");
    let mut stream = std::net::TcpStream::connect(host_port).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    for _ in 0..3 {
        stream
            .write_all(b"GET /n HTTP/1.1\r\nHost: test\r\n\r\n")
            .unwrap();
        // Read until the full body (2 bytes) has arrived; it may be split
        // across packets.
        let mut text = String::new();
        let mut buf = [0u8; 256];
        while !text.contains("\r\n\r\nok") {
            let n = std::io::Read::read(&mut stream, &mut buf).unwrap();
            assert!(n > 0, "server closed the connection early: {text}");
            text.push_str(&String::from_utf8_lossy(&buf[..n]));
        }
        assert!(text.starts_with("HTTP/1.1 200"), "unexpected response: {text}");
        assert!(text.contains("keep-alive"), "expected keep-alive: {text}");
    }
}

#[test]
fn router_reports_its_routes() {
    let router = Router::new()
        .get("/a", |_| Response::text(200, "a"))
        .post("/b/{id}", |_| Response::text(200, "b"));
    assert_eq!(
        router.routes(),
        vec![
            ("GET".to_string(), "/a".to_string()),
            ("POST".to_string(), "/b/{id}".to_string()),
        ]
    );
}

#[test]
fn unknown_route_is_json_404() {
    let base = start(Router::new());
    let client = HttpClient::new(Duration::from_secs(5));
    let mut resp = client.send("GET", &format!("{base}/missing"), &[], None).unwrap();
    assert_eq!(resp.status, 404);
    let body = String::from_utf8(resp.read_all(4096).unwrap()).unwrap();
    assert!(body.contains("not_found"), "{body}");
}

#[test]
fn streaming_body_is_delivered_progressively() {
    let base = start(Router::new().get("/sse", |_| {
        Response::stream(200, "text/event-stream", |w| {
            w.write_all(b"data: one\n\n")?;
            w.flush()?;
            thread::sleep(Duration::from_millis(20));
            w.write_all(b"data: two\n\n")?;
            w.flush()?;
            Ok(())
        })
    }));
    let client = HttpClient::new(Duration::from_secs(5));
    let mut resp = client.send("GET", &format!("{base}/sse"), &[], None).unwrap();
    assert_eq!(resp.status, 200);
    assert_eq!(resp.read_line().unwrap().as_deref(), Some("data: one"));
    assert_eq!(resp.read_line().unwrap().as_deref(), Some(""));
    assert_eq!(resp.read_line().unwrap().as_deref(), Some("data: two"));
}

#[test]
fn oversized_body_is_rejected() {
    let base = start(Router::new().post("/x", |_| Response::text(200, "ok")));
    let host_port = base.trim_start_matches("http://");
    let mut stream = std::net::TcpStream::connect(host_port).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let head = format!(
        "POST /x HTTP/1.1\r\nHost: test\r\nContent-Length: {}\r\n\r\n",
        9 * 1024 * 1024
    );
    stream.write_all(head.as_bytes()).unwrap();
    let mut buf = [0u8; 128];
    let n = std::io::Read::read(&mut stream, &mut buf).unwrap();
    let text = String::from_utf8_lossy(&buf[..n]);
    assert!(text.contains("413"), "expected 413, got: {text}");
}

#[test]
fn chunked_request_body_is_decoded() {
    let base = start(Router::new().post("/chunk", |r| {
        Response::text(200, String::from_utf8_lossy(&r.body).to_string())
    }));
    let host_port = base.trim_start_matches("http://");
    let mut stream = std::net::TcpStream::connect(host_port).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let request = "POST /chunk HTTP/1.1\r\nHost: test\r\nTransfer-Encoding: chunked\r\n\r\n\
                   5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n";
    stream.write_all(request.as_bytes()).unwrap();
    // Head and body may arrive in separate TCP segments, so read until the
    // echoed payload shows up instead of trusting a single `read`.
    let mut text = String::new();
    let mut buf = [0u8; 512];
    while !text.contains("hello world") {
        let n = std::io::Read::read(&mut stream, &mut buf).unwrap();
        assert!(n > 0, "server closed the connection before echoing the body: {text}");
        text.push_str(&String::from_utf8_lossy(&buf[..n]));
    }
    assert!(text.starts_with("HTTP/1.1 200"), "unexpected response: {text}");
    assert!(text.contains("Content-Length: 11"), "expected the decoded body length: {text}");
}

#[test]
fn path_params_and_query_are_parsed() {
    let base = start(Router::new().get("/api/items/{id}", |r: Request| {
        let id = r.param("id").unwrap_or("").to_string();
        let q = r.query_param("q").unwrap_or_default();
        Response::text(200, format!("{id}|{q}"))
    }));
    let client = HttpClient::new(Duration::from_secs(5));
    let mut resp = client
        .send("GET", &format!("{base}/api/items/42?q=%D9%85%20x"), &[], None)
        .unwrap();
    assert_eq!(resp.read_all(1024).unwrap(), "42|م x".as_bytes());
}
