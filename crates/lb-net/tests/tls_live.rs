//! Live TLS checks. These need outbound HTTPS, so they are `#[ignore]`d by
//! default; run them with `cargo test -p lb-net -- --ignored`.

use lb_net::client::HttpClient;
use std::time::Duration;

#[test]
#[ignore]
fn https_get_via_system_tls() {
    let client = HttpClient::new(Duration::from_secs(20));
    let mut resp = client
        .send("GET", "https://pypi.org/robots.txt", &[], None)
        .unwrap();
    assert_eq!(resp.status, 200, "unexpected status");
    let body = resp.read_all(64 * 1024).unwrap();
    assert!(!body.is_empty());
}

#[test]
#[ignore]
fn https_post_json_returns_body() {
    let client = HttpClient::new(Duration::from_secs(20));
    let (status, body) = client
        .post_json("https://api.github.com/zen", "test-key", "{\"a\":1}")
        .unwrap();
    // The point of this test is the transport (TLS + POST + headers), not the
    // upstream's opinion of the path.
    assert!(status < 500, "unexpected status {status}");
    assert!(!body.is_empty());
}
