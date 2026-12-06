//! A strict URL parser covering what the client needs: absolute `http`/`https`
//! URLs, optional port, path with query. No userinfo, no fragments (a fragment
//! is dropped, as it is never sent on the wire).

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Url {
    pub scheme: String,
    pub host: String,
    pub port: u16,
    pub path: String,
    pub query: String,
}

impl Url {
    pub fn parse(input: &str) -> Result<Url, String> {
        let input = input.trim();
        let (scheme, rest) = match input.split_once("://") {
            Some(v) => v,
            None => return Err(format!("URL is missing a scheme: {input}")),
        };
        let scheme = scheme.to_ascii_lowercase();
        if scheme != "http" && scheme != "https" {
            return Err(format!("unsupported URL scheme: {scheme}"));
        }
        let rest = match rest.split_once('#') {
            Some((head, _)) => head,
            None => rest,
        };
        let (authority, path_query) = match rest.find('/') {
            Some(idx) => (&rest[..idx], &rest[idx..]),
            None => (rest, "/"),
        };
        if authority.is_empty() {
            return Err("URL is missing a host".to_string());
        }
        if authority.contains('@') {
            return Err("URL credentials are not supported".to_string());
        }
        let (host, port) = match authority.rsplit_once(':') {
            Some((h, p)) if !h.contains(':') && !p.is_empty() => {
                let port: u16 = p
                    .parse()
                    .map_err(|_| format!("invalid port in URL: {p}"))?;
                (h.to_string(), port)
            }
            Some((h, _)) if !h.contains(':') => (h.to_string(), default_port(&scheme)),
            _ => (authority.to_string(), default_port(&scheme)),
        };
        if host.is_empty() {
            return Err("URL is missing a host".to_string());
        }
        let (path, query) = match path_query.split_once('?') {
            Some((p, q)) => (p.to_string(), q.to_string()),
            None => (path_query.to_string(), String::new()),
        };
        let path = if path.is_empty() { "/".to_string() } else { path };
        Ok(Url { scheme, host, port, path, query })
    }

    pub fn is_tls(&self) -> bool {
        self.scheme == "https"
    }

    /// Host and port rendered for the `Host:` header.
    pub fn authority(&self) -> String {
        if self.port == default_port(&self.scheme) {
            self.host.clone()
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }

    /// Path plus query, as sent on the request line.
    pub fn request_target(&self) -> String {
        if self.query.is_empty() {
            self.path.clone()
        } else {
            format!("{}?{}", self.path, self.query)
        }
    }

    /// Origin, for same-origin checks: `https://host:port`.
    pub fn origin(&self) -> String {
        format!("{}://{}", self.scheme, self.authority())
    }
}

pub fn default_port(scheme: &str) -> u16 {
    if scheme == "https" {
        443
    } else {
        80
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_https_urls() {
        let u = Url::parse("https://api.example.com/v1/chat/completions").unwrap();
        assert_eq!(u.scheme, "https");
        assert_eq!(u.host, "api.example.com");
        assert_eq!(u.port, 443);
        assert_eq!(u.path, "/v1/chat/completions");
        assert!(u.is_tls());
    }

    #[test]
    fn parses_port_and_query() {
        let u = Url::parse("http://127.0.0.1:8099/x?y=1").unwrap();
        assert_eq!(u.port, 8099);
        assert_eq!(u.request_target(), "/x?y=1");
        assert_eq!(u.authority(), "127.0.0.1:8099");
    }

    #[test]
    fn rejects_bad_input() {
        assert!(Url::parse("example.com/x").is_err());
        assert!(Url::parse("ftp://example.com").is_err());
        assert!(Url::parse("https://").is_err());
        assert!(Url::parse("https://u:p@example.com/").is_err());
    }

    #[test]
    fn bare_host_gets_root_path() {
        let u = Url::parse("https://example.com").unwrap();
        assert_eq!(u.path, "/");
        assert_eq!(u.authority(), "example.com");
    }
}
