//! HTTPS client for OpenAI-compatible model endpoints.
//!
//! * Plain `http://` is spoken directly over a socket (used for local model
//!   gateways and for the test suite).
//! * `https://` uses the system OpenSSL (see [`crate::tls`]).
//! * If TLS is unavailable, the system `curl` binary is used instead; a
//!   response is buffered in that case, so streaming tokens degrade to a single
//!   completion rather than silently sending plaintext.
//!
//! Every call has a hard timeout and a bounded response size.

use crate::tls::TlsStream;
use crate::url::Url;
use std::io::{self, BufRead, BufReader, Cursor, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::process::{Command, Stdio};
use std::time::Duration;

const DEFAULT_MAX_RESPONSE: usize = 16 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct HttpClient {
    pub timeout: Duration,
    pub user_agent: String,
    pub max_response_bytes: usize,
}

impl Default for HttpClient {
    fn default() -> Self {
        HttpClient {
            timeout: Duration::from_secs(120),
            user_agent: format!("legalbrain/{}", env!("CARGO_PKG_VERSION")),
            max_response_bytes: DEFAULT_MAX_RESPONSE,
        }
    }
}

impl HttpClient {
    pub fn new(timeout: Duration) -> Self {
        HttpClient { timeout, ..Default::default() }
    }

    /// Send one request and return the response with a streaming body.
    pub fn send(
        &self,
        method: &str,
        url: &str,
        headers: &[(String, String)],
        body: Option<&[u8]>,
    ) -> io::Result<ClientResponse> {
        let parsed = Url::parse(url).map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
        let force_curl = std::env::var("LB_HTTP_CLIENT").as_deref() == Ok("curl");
        if force_curl {
            return self.send_curl(method, &parsed, headers, body);
        }
        match self.send_native(method, &parsed, headers, body) {
            Ok(resp) => Ok(resp),
            Err(err) if parsed.is_tls() => match self.send_curl(method, &parsed, headers, body) {
                Ok(resp) => Ok(resp),
                Err(curl_err) => Err(io::Error::other(format!(
                    "native request failed ({err}); curl fallback failed ({curl_err})"
                ))),
            },
            Err(err) => Err(err),
        }
    }

    /// POST a JSON body and read the whole response.
    pub fn post_json(
        &self,
        url: &str,
        api_key: &str,
        json_body: &str,
    ) -> io::Result<(u16, Vec<u8>)> {
        let mut headers = vec![
            ("Content-Type".to_string(), "application/json".to_string()),
            ("Accept".to_string(), "application/json".to_string()),
        ];
        if !api_key.is_empty() {
            headers.push(("Authorization".to_string(), format!("Bearer {api_key}")));
        }
        let mut resp = self.send("POST", url, &headers, Some(json_body.as_bytes()))?;
        let status = resp.status;
        let body = resp.read_all(self.max_response_bytes)?;
        Ok((status, body))
    }

    fn send_native(
        &self,
        method: &str,
        url: &Url,
        headers: &[(String, String)],
        body: Option<&[u8]>,
    ) -> io::Result<ClientResponse> {
        let mut transport = self.connect(url)?;
        let mut head = format!("{} {} HTTP/1.1\r\n", method, url.request_target());
        head.push_str(&format!("Host: {}\r\n", url.authority()));
        head.push_str(&format!("User-Agent: {}\r\n", self.user_agent));
        head.push_str("Accept-Encoding: identity\r\n");
        head.push_str("Connection: close\r\n");
        let mut has_length = false;
        for (name, value) in headers {
            // Prevent request smuggling: line breaks in header values are fatal.
            if name.contains(['\r', '\n']) || value.contains(['\r', '\n']) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "header contains a line break",
                ));
            }
            if name.eq_ignore_ascii_case("content-length") {
                has_length = true;
            }
            head.push_str(&format!("{}: {}\r\n", name, value));
        }
        if let Some(data) = body {
            if !has_length {
                head.push_str(&format!("Content-Length: {}\r\n", data.len()));
            }
        } else if method != "GET" && method != "HEAD" {
            head.push_str("Content-Length: 0\r\n");
        }
        head.push_str("\r\n");
        transport.write_all(head.as_bytes())?;
        if let Some(data) = body {
            transport.write_all(data)?;
        }
        transport.flush()?;

        let mut raw = RawReader::new(transport);
        let head = read_head(&mut raw)?;
        let framed = match head.mode {
            BodyMode::Length => Framed::with_length(raw, head.content_length),
            other => Framed::new(raw, other),
        };
        Ok(ClientResponse {
            status: head.status,
            headers: head.headers,
            body: BufReader::new(framed),
        })
    }

    fn connect(&self, url: &Url) -> io::Result<Transport> {
        let addr = format!("{}:{}", url.host, url.port);
        let mut last_err = None;
        let mut tcp = None;
        for sockaddr in addr.to_socket_addrs()? {
            match TcpStream::connect_timeout(&sockaddr, self.timeout) {
                Ok(stream) => {
                    tcp = Some(stream);
                    break;
                }
                Err(e) => last_err = Some(e),
            }
        }
        let tcp = tcp.ok_or_else(|| {
            last_err.unwrap_or_else(|| io::Error::other(format!("could not connect to {addr}")))
        })?;
        let _ = tcp.set_read_timeout(Some(self.timeout));
        let _ = tcp.set_write_timeout(Some(self.timeout));
        let _ = tcp.set_nodelay(true);
        if url.is_tls() {
            let insecure = std::env::var("LB_TLS_INSECURE").as_deref() == Ok("1");
            let stream = TlsStream::connect(tcp, &url.host, insecure)?;
            Ok(Transport::Tls(stream))
        } else {
            Ok(Transport::Tcp(tcp))
        }
    }

    fn send_curl(
        &self,
        method: &str,
        url: &Url,
        headers: &[(String, String)],
        body: Option<&[u8]>,
    ) -> io::Result<ClientResponse> {
        let mut cmd = Command::new("curl");
        cmd.arg("-sS")
            .arg("--http1.1")
            .arg("-i")
            .arg("--max-time")
            .arg(self.timeout.as_secs().max(1).to_string())
            .arg("-X")
            .arg(method)
            .arg("-A")
            .arg(&self.user_agent);
        for (name, value) in headers {
            if name.eq_ignore_ascii_case("content-length") {
                continue;
            }
            cmd.arg("-H").arg(format!("{name}: {value}"));
        }
        if body.is_some() {
            cmd.arg("--data-binary").arg("@-");
            cmd.stdin(Stdio::piped());
        } else {
            cmd.stdin(Stdio::null());
        }
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        cmd.arg(format!("{}{}", url.origin(), url.request_target()));
        let mut child = cmd.spawn().map_err(|e| {
            io::Error::other(format!("cannot start curl fallback (is curl installed?): {e}"))
        })?;
        if let Some(data) = body {
            if let Some(mut stdin) = child.stdin.take() {
                stdin.write_all(data)?;
            }
        }
        let output = child.wait_with_output()?;
        if !output.status.success() {
            let msg = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(io::Error::other(format!(
                "curl exited with {}: {}",
                output.status,
                if msg.is_empty() { "no diagnostics" } else { &msg }
            )));
        }
        let mut raw = RawReader::new(Transport::Memory(Cursor::new(output.stdout)));
        let mut head = read_head(&mut raw)?;
        // curl already de-chunked the payload; read the rest of the buffer.
        head.mode = BodyMode::UntilClose;
        Ok(ClientResponse {
            status: head.status,
            headers: head.headers,
            body: BufReader::new(Framed::new(raw, head.mode)),
        })
    }
}

enum Transport {
    Tcp(TcpStream),
    Tls(TlsStream),
    Memory(Cursor<Vec<u8>>),
}

impl Read for Transport {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Transport::Tcp(s) => s.read(buf),
            Transport::Tls(s) => s.read(buf),
            Transport::Memory(s) => s.read(buf),
        }
    }
}

impl Write for Transport {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Transport::Tcp(s) => s.write(buf),
            Transport::Tls(s) => s.write(buf),
            Transport::Memory(s) => s.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Transport::Tcp(s) => s.flush(),
            Transport::Tls(s) => s.flush(),
            Transport::Memory(s) => s.flush(),
        }
    }
}

/// Buffered byte source with line reading, shared by the head parser and the
/// body framer so no bytes are lost between the two.
struct RawReader {
    transport: Transport,
    buf: Vec<u8>,
    start: usize,
    end: usize,
}

impl RawReader {
    fn new(transport: Transport) -> RawReader {
        RawReader { transport, buf: vec![0u8; 8192], start: 0, end: 0 }
    }

    fn fill(&mut self) -> io::Result<usize> {
        if self.start > 0 {
            self.buf.copy_within(self.start..self.end, 0);
            self.end -= self.start;
            self.start = 0;
        }
        if self.end == self.buf.len() {
            self.buf.resize(self.buf.len() * 2, 0);
        }
        let n = self.transport.read(&mut self.buf[self.end..])?;
        self.end += n;
        Ok(n)
    }

    fn read_byte(&mut self) -> io::Result<Option<u8>> {
        if self.start == self.end && self.fill()? == 0 {
            return Ok(None);
        }
        let byte = self.buf[self.start];
        self.start += 1;
        Ok(Some(byte))
    }

    /// Read one CRLF-terminated line (bounded).
    fn read_line(&mut self, limit: usize) -> io::Result<Option<String>> {
        let mut line = Vec::new();
        loop {
            match self.read_byte()? {
                None => {
                    if line.is_empty() {
                        return Ok(None);
                    }
                    break;
                }
                Some(b'\n') => break,
                Some(b) => {
                    if b != b'\r' {
                        line.push(b);
                    }
                    if line.len() > limit {
                        return Err(io::Error::other("header line too long"));
                    }
                }
            }
        }
        Ok(Some(String::from_utf8_lossy(&line).into_owned()))
    }
}

impl Read for RawReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        if self.start < self.end {
            let n = out.len().min(self.end - self.start);
            out[..n].copy_from_slice(&self.buf[self.start..self.start + n]);
            self.start += n;
            return Ok(n);
        }
        self.transport.read(out)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BodyMode {
    Length,
    Chunked,
    UntilClose,
}

struct HeadResult {
    status: u16,
    headers: Vec<(String, String)>,
    mode: BodyMode,
    content_length: u64,
}

fn read_head(raw: &mut RawReader) -> io::Result<HeadResult> {
    let status_line = raw
        .read_line(crate::http::MAX_REQUEST_LINE)?
        .ok_or_else(|| io::Error::other("server closed the connection before responding"))?;
    let mut parts = status_line.splitn(3, ' ');
    let _version = parts.next().unwrap_or("");
    let status: u16 = parts
        .next()
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| io::Error::other("malformed HTTP status line"))?;
    let mut headers: Vec<(String, String)> = Vec::new();
    let mut total = status_line.len();
    loop {
        let line = raw
            .read_line(crate::http::MAX_REQUEST_LINE)?
            .ok_or_else(|| io::Error::other("connection closed inside response headers"))?;
        total += line.len();
        if total > crate::http::MAX_HEADER_BYTES {
            return Err(io::Error::other("response headers are too large"));
        }
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            headers.push((name.trim().to_ascii_lowercase(), value.trim().to_string()));
        }
    }
    let content_length = headers
        .iter()
        .find(|(k, _)| k == "content-length")
        .and_then(|(_, v)| v.parse::<u64>().ok())
        .unwrap_or(0);
    let mode = if status == 204 || status == 304 || status == 101 {
        BodyMode::Length
    } else if headers
        .iter()
        .any(|(k, v)| k == "transfer-encoding" && v.to_ascii_lowercase().contains("chunked"))
    {
        BodyMode::Chunked
    } else if headers.iter().any(|(k, _)| k == "content-length") {
        BodyMode::Length
    } else {
        BodyMode::UntilClose
    };
    Ok(HeadResult { status, headers, mode, content_length })
}

/// A response with a lazily-read, framed body.
pub struct ClientResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: BufReader<Framed>,
}

impl ClientResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        let lower = name.to_ascii_lowercase();
        self.headers
            .iter()
            .find(|(k, _)| *k == lower)
            .map(|(_, v)| v.as_str())
    }

    pub fn read_all(&mut self, limit: usize) -> io::Result<Vec<u8>> {
        let mut out = Vec::new();
        let mut chunk = [0u8; 16 * 1024];
        loop {
            let n = self.body.read(&mut chunk)?;
            if n == 0 {
                return Ok(out);
            }
            if out.len() + n > limit {
                return Err(io::Error::other(format!(
                    "response exceeded the {limit} byte limit"
                )));
            }
            out.extend_from_slice(&chunk[..n]);
        }
    }

    /// Read one line (SSE frames are line-delimited). Returns `Ok(None)` at EOF.
    pub fn read_line(&mut self) -> io::Result<Option<String>> {
        let mut line = String::new();
        match self.body.read_line(&mut line) {
            Ok(0) => Ok(None),
            Ok(_) => {
                while line.ends_with('\n') || line.ends_with('\r') {
                    line.pop();
                }
                Ok(Some(line))
            }
            Err(e) => Err(e),
        }
    }
}

/// Response body framer: hides `Content-Length`, chunking and close-delimited
/// bodies behind a plain [`Read`].
pub struct Framed {
    raw: RawReader,
    mode: BodyMode,
    remaining: u64,
    finished: bool,
}

impl Framed {
    fn new(raw: RawReader, mode: BodyMode) -> Framed {
        Framed { raw, mode, remaining: 0, finished: false }
    }

    /// Construct a length-bounded framer (used by the head parser).
    fn with_length(raw: RawReader, len: u64) -> Framed {
        Framed { raw, mode: BodyMode::Length, remaining: len, finished: len == 0 }
    }
}

impl Read for Framed {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() || self.finished {
            return Ok(0);
        }
        match self.mode {
            BodyMode::UntilClose => {
                let n = self.raw.read(out)?;
                if n == 0 {
                    self.finished = true;
                }
                Ok(n)
            }
            BodyMode::Length => {
                if self.remaining == 0 {
                    self.finished = true;
                    return Ok(0);
                }
                let want = (self.remaining.min(out.len() as u64)) as usize;
                let n = self.raw.read(&mut out[..want])?;
                if n == 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "connection closed before the response body was complete",
                    ));
                }
                self.remaining -= n as u64;
                Ok(n)
            }
            BodyMode::Chunked => self.read_chunked(out),
        }
    }
}

impl Framed {
    fn read_chunked(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.remaining == 0 {
            let line = match self.raw.read_line(256)? {
                Some(l) => l,
                None => {
                    self.finished = true;
                    return Ok(0);
                }
            };
            let size_text = line.split(';').next().unwrap_or("").trim().to_string();
            let size = u64::from_str_radix(&size_text, 16)
                .map_err(|_| io::Error::other(format!("malformed chunk size: {size_text:?}")))?;
            if size == 0 {
                // Trailers until the blank line (bounded).
                for _ in 0..32 {
                    match self.raw.read_line(1024)? {
                        Some(l) if !l.is_empty() => continue,
                        _ => break,
                    }
                }
                self.finished = true;
                return Ok(0);
            }
            self.remaining = size;
        }
        let want = (self.remaining.min(out.len() as u64)) as usize;
        let n = self.raw.read(&mut out[..want])?;
        if n == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "connection closed inside a chunk",
            ));
        }
        self.remaining -= n as u64;
        if self.remaining == 0 {
            // Trailing CRLF after the chunk payload.
            match self.raw.read_line(2)? {
                Some(l) if l.is_empty() => {}
                Some(_) => {}
                None => {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "connection closed after a chunk",
                    ))
                }
            }
        }
        Ok(n)
    }
}
