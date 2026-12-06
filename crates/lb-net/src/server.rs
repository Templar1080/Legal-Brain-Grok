//! A small, bounded HTTP/1.1 server.
//!
//! Design constraints that come from the deployment (one legal department, a
//! handful of concurrent lawyers, a modest VM):
//!
//! * a fixed worker pool, so memory cannot grow with connections;
//! * a keep-alive loop per connection with an idle timeout;
//! * a hard cap on request body size and header size;
//! * `Connection: close` for streaming responses (SSE), which removes the need
//!   for chunked request parsing on the response side;
//! * panics in a handler are caught per request, so one bad request cannot
//!   take down the process.

use crate::http::{
    http_date, status_text, Body, Request, Response, MAX_HEADER_BYTES, MAX_REQUEST_LINE,
};
use lb_json::Json;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{sync_channel, Receiver};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub type Handler = Box<dyn Fn(Request) -> Response + Send + Sync + 'static>;

#[derive(Clone, Debug)]
pub struct ServerConfig {
    /// Number of request-handling threads.
    pub workers: usize,
    /// Maximum accepted request body size in bytes.
    pub max_body_bytes: usize,
    /// How long a keep-alive connection may sit idle between requests.
    pub idle_timeout: Duration,
    /// How long to wait for a request head once bytes start arriving.
    pub header_timeout: Duration,
    /// Maximum number of requests served on one connection.
    pub max_keepalive_requests: usize,
    /// Honour `X-Forwarded-For` (only enable behind a trusted reverse proxy).
    pub trust_proxy: bool,
    /// Queue depth for accepted-but-not-yet-served connections.
    pub backlog: usize,
}

impl Default for ServerConfig {
    fn default() -> Self {
        ServerConfig {
            workers: 32,
            max_body_bytes: 8 * 1024 * 1024,
            idle_timeout: Duration::from_secs(65),
            header_timeout: Duration::from_secs(15),
            max_keepalive_requests: 256,
            trust_proxy: false,
            backlog: 512,
        }
    }
}

#[derive(Clone, Debug)]
enum Segment {
    Static(String),
    Param(String),
    Wildcard(String),
}

struct Route {
    method: String,
    pattern: String,
    segments: Vec<Segment>,
    handler: Arc<Handler>,
}

pub struct Router {
    routes: Vec<Route>,
    fallback: Option<Arc<Handler>>,
}

impl Default for Router {
    fn default() -> Self {
        Router::new()
    }
}

impl Router {
    pub fn new() -> Router {
        Router { routes: Vec::new(), fallback: None }
    }

    pub fn route<F>(mut self, method: &str, pattern: &str, handler: F) -> Router
    where
        F: Fn(Request) -> Response + Send + Sync + 'static,
    {
        self.routes.push(Route {
            method: method.to_ascii_uppercase(),
            pattern: pattern.to_string(),
            segments: parse_pattern(pattern),
            handler: Arc::new(Box::new(handler)),
        });
        self
    }

    pub fn get<F>(self, pattern: &str, handler: F) -> Router
    where
        F: Fn(Request) -> Response + Send + Sync + 'static,
    {
        self.route("GET", pattern, handler)
    }

    pub fn post<F>(self, pattern: &str, handler: F) -> Router
    where
        F: Fn(Request) -> Response + Send + Sync + 'static,
    {
        self.route("POST", pattern, handler)
    }

    pub fn patch<F>(self, pattern: &str, handler: F) -> Router
    where
        F: Fn(Request) -> Response + Send + Sync + 'static,
    {
        self.route("PATCH", pattern, handler)
    }

    pub fn delete<F>(self, pattern: &str, handler: F) -> Router
    where
        F: Fn(Request) -> Response + Send + Sync + 'static,
    {
        self.route("DELETE", pattern, handler)
    }

    pub fn fallback<F>(mut self, handler: F) -> Router
    where
        F: Fn(Request) -> Response + Send + Sync + 'static,
    {
        self.fallback = Some(Arc::new(Box::new(handler)));
        self
    }

    /// Match a request, filling in path parameters.
    /// The registered routes as `(method, pattern)` pairs, in registration
    /// order. Used by the CLI's `doctor` output and by tests.
    pub fn routes(&self) -> Vec<(String, String)> {
        self.routes
            .iter()
            .map(|route| (route.method.clone(), route.pattern.clone()))
            .collect()
    }

    pub fn handle(&self, mut req: Request) -> Response {
        let method = req.method.to_ascii_uppercase();
        let mut path_matched = false;
        for route in &self.routes {
            if let Some(params) = match_path(&route.segments, &req.path) {
                if route.method != method && !(method == "HEAD" && route.method == "GET") {
                    path_matched = true;
                    continue;
                }
                req.params = params;
                let handler = route.handler.clone();
                return run_handler(&handler, req);
            }
        }
        if path_matched {
            return Response::error(405, "method_not_allowed", "this path does not accept that method");
        }
        if let Some(fallback) = &self.fallback {
            let handler = fallback.clone();
            return run_handler(&handler, req);
        }
        Response::error(404, "not_found", "no such endpoint")
    }
}

fn run_handler(handler: &Arc<Handler>, req: Request) -> Response {
    let outcome = catch_unwind(AssertUnwindSafe(|| handler(req)));
    match outcome {
        Ok(response) => response,
        Err(payload) => {
            let message = if let Some(s) = payload.downcast_ref::<&str>() {
                (*s).to_string()
            } else if let Some(s) = payload.downcast_ref::<String>() {
                s.clone()
            } else {
                "unknown panic".to_string()
            };
            eprintln!("[lb-net] handler panicked: {message}");
            Response::error(500, "internal_error", "the request could not be completed")
        }
    }
}

fn parse_pattern(pattern: &str) -> Vec<Segment> {
    pattern
        .split('/')
        .filter(|s| !s.is_empty())
        .map(|seg| {
            if let Some(name) = seg.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
                if let Some(name) = name.strip_prefix('*') {
                    Segment::Wildcard(name.to_string())
                } else {
                    Segment::Param(name.to_string())
                }
            } else if seg == "*" {
                Segment::Wildcard("rest".to_string())
            } else {
                Segment::Static(seg.to_string())
            }
        })
        .collect()
}

fn match_path(pattern: &[Segment], path: &str) -> Option<Vec<(String, String)>> {
    let parts: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let mut params = Vec::new();
    let mut i = 0;
    for seg in pattern {
        match seg {
            Segment::Static(expected) => {
                if parts.get(i)? != expected {
                    return None;
                }
                i += 1;
            }
            Segment::Param(name) => {
                let value = parts.get(i)?;
                params.push((name.clone(), percent_decode(value)));
                i += 1;
            }
            Segment::Wildcard(name) => {
                let rest = parts[i.min(parts.len())..].join("/");
                params.push((name.clone(), percent_decode(&rest)));
                return Some(params);
            }
        }
    }
    if i != parts.len() {
        return None;
    }
    Some(params)
}

fn percent_decode(text: &str) -> String {
    crate::http::percent_decode(text)
}

/// Serve forever on `bind`. Blocks the calling thread.
pub fn serve(bind: &str, config: ServerConfig, router: Arc<Router>) -> io::Result<()> {
    let listener = TcpListener::bind(bind)?;
    serve_with_listener(listener, config, router)
}

pub fn serve_with_listener(
    listener: TcpListener,
    config: ServerConfig,
    router: Arc<Router>,
) -> io::Result<()> {
    let config = Arc::new(config);
    let active = Arc::new(AtomicUsize::new(0));
    let (tx, rx) = sync_channel::<TcpStream>(config.backlog.max(16));
    let rx = Arc::new(Mutex::new(rx));

    for index in 0..config.workers.max(1) {
        let rx: Arc<Mutex<Receiver<TcpStream>>> = rx.clone();
        let router = router.clone();
        let config = config.clone();
        let active = active.clone();
        thread::Builder::new()
            .name(format!("lb-http-{index}"))
            .spawn(move || loop {
                let stream = {
                    let guard = match rx.lock() {
                        Ok(g) => g,
                        Err(poisoned) => poisoned.into_inner(),
                    };
                    match guard.recv() {
                        Ok(s) => s,
                        Err(_) => return,
                    }
                };
                active.fetch_add(1, Ordering::Relaxed);
                let _ = stream.set_read_timeout(Some(config.idle_timeout));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(120)));
                let _ = stream.set_nodelay(true);
                if let Err(err) = serve_connection(stream, &router, &config) {
                    if err.kind() != io::ErrorKind::UnexpectedEof
                        && err.kind() != io::ErrorKind::ConnectionReset
                        && err.kind() != io::ErrorKind::BrokenPipe
                        && err.kind() != io::ErrorKind::TimedOut
                        && err.kind() != io::ErrorKind::WouldBlock
                    {
                        eprintln!("[lb-net] connection error: {err}");
                    }
                }
                active.fetch_sub(1, Ordering::Relaxed);
            })?;
    }

    for incoming in listener.incoming() {
        match incoming {
            Ok(stream) => {
                if active.load(Ordering::Relaxed) >= config.workers {
                    // Saturated: tell the caller instead of queueing forever.
                    let mut s = stream;
                    let _ = write_simple(
                        &mut s,
                        Response::error(503, "busy", "server is at capacity; retry shortly"),
                        false,
                    );
                    let _ = s.shutdown(Shutdown::Both);
                    continue;
                }
                if tx.send(stream).is_err() {
                    thread::sleep(Duration::from_millis(5));
                }
            }
            Err(err) => {
                eprintln!("[lb-net] accept error: {err}");
                thread::sleep(Duration::from_millis(20));
            }
        }
    }
    Ok(())
}

fn serve_connection(stream: TcpStream, router: &Arc<Router>, config: &ServerConfig) -> io::Result<()> {
    let peer = stream
        .peer_addr()
        .map(|a| a.ip().to_string())
        .unwrap_or_else(|_| "unknown".to_string());
    let mut writer = stream.try_clone()?;
    let mut reader = BufReader::with_capacity(16 * 1024, stream);

    for _ in 0..config.max_keepalive_requests {
        let head = match read_request_head(&mut reader, config) {
            Ok(Some(head)) => head,
            Ok(None) => return Ok(()),
            Err(err) => {
                let response = match err.kind() {
                    io::ErrorKind::InvalidData => {
                        Response::error(400, "bad_request", "malformed HTTP request")
                    }
                    io::ErrorKind::OutOfMemory => {
                        Response::error(431, "headers_too_large", "request headers are too large")
                    }
                    _ => return Ok(()),
                };
                let _ = write_simple(&mut writer, response, true);
                return Ok(());
            }
        };

        let body = match read_body(&mut reader, &head, config.max_body_bytes) {
            Ok(body) => body,
            Err(err) => {
                let status = match err.kind() {
                    io::ErrorKind::OutOfMemory => 413,
                    io::ErrorKind::Unsupported => 501,
                    _ => 400,
                };
                let message = err.to_string();
                let _ = write_simple(
                    &mut writer,
                    Response::error(status, "invalid_body", message),
                    true,
                );
                return Ok(());
            }
        };

        let remote = if config.trust_proxy {
            head.headers
                .iter()
                .find(|(k, _)| k == "x-forwarded-for")
                .and_then(|(_, v)| v.split(',').next())
                .map(|s| s.trim().to_string())
                .unwrap_or_else(|| peer.clone())
        } else {
            peer.clone()
        };

        let request = Request {
            method: head.method.to_ascii_uppercase(),
            path: percent_decode(&head.target_path),
            raw_query: head.target_query,
            headers: head.headers,
            body,
            remote_addr: remote,
            params: Vec::new(),
        };

        let keep_alive = head.keep_alive && config.max_keepalive_requests > 1;
        let is_head = request.method == "HEAD";

        let mut response = router.handle(request);
        let close_after = matches!(response.body, Body::Stream(_)) || !keep_alive;
        if close_after {
            response
                .headers
                .push(("Connection".to_string(), "close".to_string()));
        } else {
            response
                .headers
                .push(("Connection".to_string(), "keep-alive".to_string()));
        }
        write_response(&mut writer, response, is_head)?;
        if close_after {
            let _ = writer.shutdown(Shutdown::Both);
            return Ok(());
        }
    }
    let _ = writer.shutdown(Shutdown::Both);
    Ok(())
}

struct HeadData {
    method: String,
    target_path: String,
    target_query: String,
    headers: Vec<(String, String)>,
    keep_alive: bool,
}

fn read_request_head(
    reader: &mut BufReader<TcpStream>,
    _config: &ServerConfig,
) -> io::Result<Option<HeadData>> {
    let mut line = String::new();
    loop {
        line.clear();
        let n = reader.read_line(&mut line)?;
        if n == 0 {
            return Ok(None); // clean close between requests
        }
        if line.trim().is_empty() {
            continue; // tolerate leading CRLF
        }
        break;
    }
    if line.len() > MAX_REQUEST_LINE {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "request line too long"));
    }
    let mut parts = line.trim_end().split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let target = parts.next().unwrap_or("").to_string();
    let version = parts.next().unwrap_or("HTTP/1.1").to_string();
    if method.is_empty() || target.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "bad request line"));
    }
    if !version.starts_with("HTTP/1.") {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "unsupported HTTP version"));
    }

    let (target_path, target_query) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), q.to_string()),
        None => (target.clone(), String::new()),
    };

    let mut headers: Vec<(String, String)> = Vec::new();
    let mut total = line.len();
    loop {
        let mut header_line = String::new();
        let n = reader.read_line(&mut header_line)?;
        if n == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "connection closed inside headers",
            ));
        }
        total += n;
        if total > MAX_HEADER_BYTES {
            return Err(io::Error::new(io::ErrorKind::OutOfMemory, "headers too large"));
        }
        if header_line == "\r\n" || header_line == "\n" {
            break;
        }
        if let Some((name, value)) = header_line.split_once(':') {
            headers.push((
                name.trim().to_ascii_lowercase(),
                value.trim().to_string(),
            ));
        } else {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "malformed header"));
        }
    }

    let connection = headers
        .iter()
        .find(|(k, _)| k == "connection")
        .map(|(_, v)| v.to_ascii_lowercase())
        .unwrap_or_default();
    let keep_alive = if connection.contains("close") {
        false
    } else if version == "HTTP/1.0" {
        connection.contains("keep-alive")
    } else {
        true
    };

    Ok(Some(HeadData {
        method,
        target_path,
        target_query,
        headers,
        keep_alive,
    }))
}

fn read_body(
    reader: &mut BufReader<TcpStream>,
    head: &HeadData,
    max_body: usize,
) -> io::Result<Vec<u8>> {
    let chunked = head.headers.iter().any(|(k, v)| {
        k == "transfer-encoding" && v.to_ascii_lowercase().contains("chunked")
    });
    if chunked {
        return read_chunked_body(reader, max_body);
    }
    let length = head
        .headers
        .iter()
        .find(|(k, _)| k == "content-length")
        .map(|(_, v)| v.trim().to_string());
    let length = match length {
        None => return Ok(Vec::new()),
        Some(text) => text
            .parse::<usize>()
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid Content-Length"))?,
    };
    if length > max_body {
        return Err(io::Error::new(
            io::ErrorKind::OutOfMemory,
            format!("request body exceeds the {max_body} byte limit"),
        ));
    }
    let mut body = vec![0u8; length];
    reader.read_exact(&mut body)?;
    Ok(body)
}

fn read_chunked_body(reader: &mut BufReader<TcpStream>, max_body: usize) -> io::Result<Vec<u8>> {
    let mut body = Vec::new();
    loop {
        let mut size_line = String::new();
        reader.read_line(&mut size_line)?;
        let size_text = size_line.trim();
        let size = usize::from_str_radix(size_text.split(';').next().unwrap_or(""), 16)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid chunk size"))?;
        if size == 0 {
            // Consume trailers.
            loop {
                let mut trailer = String::new();
                reader.read_line(&mut trailer)?;
                if trailer == "\r\n" || trailer == "\n" || trailer.is_empty() {
                    break;
                }
            }
            return Ok(body);
        }
        if body.len() + size > max_body {
            return Err(io::Error::new(
                io::ErrorKind::OutOfMemory,
                "chunked request body is too large",
            ));
        }
        let start = body.len();
        body.resize(start + size, 0);
        reader.read_exact(&mut body[start..])?;
        let mut crlf = [0u8; 2];
        reader.read_exact(&mut crlf)?;
    }
}

fn write_response(writer: &mut TcpStream, response: Response, head_only: bool) -> io::Result<()> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut head = format!("HTTP/1.1 {} {}\r\n", response.status, status_text(response.status));
    head.push_str(&format!("Date: {}\r\n", http_date(now)));
    head.push_str("Server: legalbrain\r\n");
    head.push_str("X-Content-Type-Options: nosniff\r\n");
    head.push_str("Referrer-Policy: same-origin\r\n");
    head.push_str("Cross-Origin-Opener-Policy: same-origin\r\n");

    let mut has_content_type = false;
    for (name, value) in &response.headers {
        if name.eq_ignore_ascii_case("content-type") {
            has_content_type = true;
        }
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    if !has_content_type {
        head.push_str("Content-Type: application/octet-stream\r\n");
    }
    match &response.body {
        Body::Bytes(bytes) => {
            head.push_str(&format!("Content-Length: {}\r\n", bytes.len()));
            head.push_str("\r\n");
            writer.write_all(head.as_bytes())?;
            if !head_only {
                writer.write_all(bytes)?;
            }
        }
        Body::Empty => {
            head.push_str("Content-Length: 0\r\n\r\n");
            writer.write_all(head.as_bytes())?;
        }
        Body::Stream(_) => {
            head.push_str("\r\n");
            writer.write_all(head.as_bytes())?;
            writer.flush()?;
            if !head_only {
                if let Body::Stream(write) = response.body {
                    write(writer)?;
                }
            }
        }
    }
    writer.flush()
}

fn write_simple(writer: &mut TcpStream, response: Response, close: bool) -> io::Result<()> {
    let mut response = response;
    if close {
        response
            .headers
            .push(("Connection".to_string(), "close".to_string()));
    }
    write_response(writer, response, false)
}

/// JSON error helper shared by the API layer.
pub fn json_error(status: u16, code: &str, message: impl Into<String>) -> Response {
    Response::json(
        status,
        &Json::obj([(
            "error",
            Json::obj([
                ("code", Json::from(code)),
                ("message", Json::from(message.into())),
            ]),
        )]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(method: &str, path: &str) -> Request {
        Request {
            method: method.to_string(),
            path: path.to_string(),
            raw_query: String::new(),
            headers: Vec::new(),
            body: Vec::new(),
            remote_addr: "127.0.0.1".to_string(),
            params: Vec::new(),
        }
    }

    #[test]
    fn routes_match_static_and_params() {
        let router = Router::new()
            .get("/api/me", |_| Response::text(200, "me"))
            .get("/api/executions/{id}", |r| {
                Response::text(200, r.param("id").unwrap_or("missing"))
            })
            .post("/api/executions/{id}/cancel", |_| Response::text(200, "cancelled"));

        assert_eq!(router.handle(req("GET", "/api/me")).status, 200);
        let resp = router.handle(req("GET", "/api/executions/abc"));
        match resp.body {
            Body::Bytes(b) => assert_eq!(String::from_utf8_lossy(&b), "abc"),
            _ => panic!("expected bytes"),
        }
        assert_eq!(
            router.handle(req("POST", "/api/executions/abc/cancel")).status,
            200
        );
        assert_eq!(router.handle(req("GET", "/api/nope")).status, 404);
        assert_eq!(router.handle(req("DELETE", "/api/me")).status, 405);
    }

    #[test]
    fn wildcard_captures_remainder() {
        let router = Router::new().get("/static/{*rest}", |r| {
            Response::text(200, r.param("rest").unwrap_or(""))
        });
        let resp = router.handle(req("GET", "/static/js/app.js"));
        match resp.body {
            Body::Bytes(b) => assert_eq!(String::from_utf8_lossy(&b), "js/app.js"),
            _ => panic!("expected bytes"),
        }
    }

    #[test]
    fn handler_panics_are_contained() {
        let router = Router::new().get("/boom", |_| panic!("handler failure"));
        let resp = router.handle(req("GET", "/boom"));
        assert_eq!(resp.status, 500);
    }
}
