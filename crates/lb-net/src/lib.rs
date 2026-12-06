//! HTTP plumbing for Legal Brain.
//!
//! The project has no third-party dependencies, so this crate provides:
//!
//! * [`server`] — a threaded HTTP/1.1 server with keep-alive, bounded request
//!   bodies, per-connection timeouts and a small routing table. It is sized for
//!   a single-node legal department: a fixed worker pool, no allocation per
//!   idle connection, and no async runtime to schedule.
//! * [`client`] — an HTTP/HTTPS client used to reach an OpenAI-compatible
//!   model endpoint. TLS comes from the operating system's OpenSSL, loaded at
//!   runtime (see [`tls`]); if that is impossible the client falls back to the
//!   system `curl` binary, and if neither exists it reports a clear error
//!   instead of silently downgrading to plaintext.
//! * [`url`] — a strict, small URL parser (scheme, host, port, path, query).

pub mod client;
pub mod http;
pub mod server;
pub mod tls;
pub mod url;

pub use client::{ClientResponse, HttpClient};
pub use http::{Body, Request, Response};
pub use server::{Router, ServerConfig};
pub use url::Url;
