//! Sessions, cookies, CSRF checks, password policy and rate limiting.

use lb_crypto::{hash_password, verify_password};
use lb_net::http::Request;
use lb_store::{User, ROLE_ADMIN, ROLE_MEMBER};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const SESSION_COOKIE: &str = "lb_session";
pub const CSRF_HEADER: &str = "x-lb-csrf";

#[derive(Clone, Debug)]
pub struct AuthConfig {
    pub session_ttl_secs: i64,
    /// Mark the cookie `Secure` (set when the service is behind TLS).
    pub secure_cookie: bool,
    /// Password hashing work factor.
    pub pbkdf2_iterations: u32,
    pub login_attempts: usize,
    pub login_window: Duration,
    pub dispatch_per_minute: usize,
}

impl Default for AuthConfig {
    fn default() -> Self {
        AuthConfig {
            session_ttl_secs: 12 * 3600,
            secure_cookie: false,
            pbkdf2_iterations: 120_000,
            login_attempts: 8,
            login_window: Duration::from_secs(300),
            dispatch_per_minute: 30,
        }
    }
}

/// Extract a cookie value from the request.
pub fn cookie(req: &Request, name: &str) -> Option<String> {
    let header = req.header("cookie")?;
    for part in header.split(';') {
        let part = part.trim();
        if let Some((key, value)) = part.split_once('=') {
            if key.trim() == name {
                return Some(value.trim().to_string());
            }
        }
    }
    None
}

/// Extract the caller's bearer token: `Authorization: Bearer ...` or the
/// session cookie.
pub fn session_token(req: &Request) -> Option<String> {
    if let Some(token) = req.bearer_token() {
        return Some(token.to_string());
    }
    cookie(req, SESSION_COOKIE).filter(|t| !t.is_empty())
}

/// CSRF guard for state-changing requests.
///
/// The interface sends `X-LB-CSRF: 1` on every mutation; API clients using a
/// bearer token are exempt because they are not cookie-authenticated.
pub fn csrf_ok(req: &Request) -> bool {
    if req.bearer_token().is_some() {
        return true;
    }
    req.header(CSRF_HEADER).map(|v| !v.is_empty()).unwrap_or(false)
}

pub fn is_state_changing(method: &str) -> bool {
    matches!(method, "POST" | "PATCH" | "PUT" | "DELETE")
}

/// The `Set-Cookie` value for a new session.
pub fn session_cookie(token: &str, config: &AuthConfig) -> String {
    let mut cookie = format!(
        "{SESSION_COOKIE}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={}",
        config.session_ttl_secs
    );
    if config.secure_cookie {
        cookie.push_str("; Secure");
    }
    cookie
}

pub fn clear_cookie() -> String {
    format!("{SESSION_COOKIE}=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0")
}

/// Result of a password check.
pub struct PasswordPolicy {
    pub min_length: usize,
}

impl Default for PasswordPolicy {
    fn default() -> Self {
        PasswordPolicy { min_length: 12 }
    }
}

impl PasswordPolicy {
    /// Returns a human-readable problem, in both languages, when the password
    /// is unacceptable.
    pub fn check(&self, username: &str, password: &str) -> Option<(String, String)> {
        let length = password.chars().count();
        if length < self.min_length {
            return Some((
                format!("password must be at least {} characters", self.min_length),
                format!("گذرواژه باید دست‌کم {} نویسه باشد.", self.min_length),
            ));
        }
        if password.chars().count() > 200 {
            return Some((
                "password is too long".to_string(),
                "گذرواژه بیش از حد بلند است.".to_string(),
            ));
        }
        let has_letter = password.chars().any(|c| c.is_alphabetic());
        let has_other = password
            .chars()
            .any(|c| !c.is_alphabetic() && !c.is_whitespace());
        if !has_letter || !has_other {
            return Some((
                "password must mix letters with digits or symbols".to_string(),
                "گذرواژه باید ترکیبی از حروف و رقم یا نماد باشد.".to_string(),
            ));
        }
        if password.eq_ignore_ascii_case(username) {
            return Some((
                "password must not be the username".to_string(),
                "گذرواژه نباید با نام کاربری یکسان باشد.".to_string(),
            ));
        }
        const WEAK: &[&str] = &[
            "password", "passw0rd", "12345678", "123456789", "qwertyuiop", "admin123",
            "letmein123", "welcome123", "legalbrain", "iran12345678",
        ];
        if WEAK.iter().any(|w| password.to_lowercase().contains(w)) {
            return Some((
                "password contains a well-known weak pattern".to_string(),
                "گذرواژه شامل الگوی ضعیف شناخته‌شده است.".to_string(),
            ));
        }
        None
    }
}

pub fn make_password_hash(password: &str, iterations: u32) -> String {
    hash_password(password, iterations)
}

pub fn check_password(password: &str, stored: &str) -> bool {
    verify_password(password, stored)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Role {
    Admin,
    Member,
}

impl Role {
    pub fn parse(text: &str) -> Option<Role> {
        match text.trim().to_ascii_lowercase().as_str() {
            "admin" => Some(Role::Admin),
            "member" | "user" | "lawyer" => Some(Role::Member),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Role::Admin => ROLE_ADMIN,
            Role::Member => ROLE_MEMBER,
        }
    }
}

/// Sliding-window counter used for login throttling and dispatch limits.
pub struct RateLimiter {
    buckets: Mutex<HashMap<String, Vec<Instant>>>,
}

impl Default for RateLimiter {
    fn default() -> Self {
        RateLimiter { buckets: Mutex::new(HashMap::new()) }
    }
}

impl RateLimiter {
    /// Record a hit and report whether the caller is still within `limit` hits
    /// per `window`. Expired entries are pruned on the way through.
    pub fn check(&self, key: &str, limit: usize, window: Duration) -> bool {
        let mut buckets = self.buckets.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        // Opportunistic cleanup keeps memory bounded without a background task.
        if buckets.len() > 4096 {
            buckets.retain(|_, times| {
                times.retain(|t| now.duration_since(*t) < window);
                !times.is_empty()
            });
        }
        let entry = buckets.entry(key.to_string()).or_default();
        entry.retain(|t| now.duration_since(*t) < window);
        if entry.len() >= limit {
            return false;
        }
        entry.push(now);
        true
    }

    pub fn reset(&self, key: &str) {
        let mut buckets = self.buckets.lock().unwrap_or_else(|e| e.into_inner());
        buckets.remove(key);
    }
}

/// The signed-in caller.
#[derive(Clone, Debug)]
pub struct Session {
    pub user: User,
    pub token: String,
}

/// Generate a readable but strong initial password for a new or reset account.
/// Ambiguous characters are avoided so it can be dictated over the phone.
pub fn generate_password() -> String {
    const LOWER: &[u8] = b"abcdefghjkmnpqrstuvwxyz";
    const UPPER: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ";
    const DIGITS: &[u8] = b"23456789";
    const SYMBOLS: &[u8] = b"@#$%&*?";
    let mut raw = [0u8; 16];
    lb_crypto::fill_random(&mut raw);
    let mut out = String::with_capacity(16);
    for (i, byte) in raw.iter().enumerate() {
        let alphabet = match i % 4 {
            0 => LOWER,
            1 => UPPER,
            2 => DIGITS,
            _ => SYMBOLS,
        };
        out.push(alphabet[(*byte as usize) % alphabet.len()] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request_with(headers: &[(&str, &str)]) -> Request {
        Request {
            method: "POST".to_string(),
            path: "/".to_string(),
            raw_query: String::new(),
            headers: headers
                .iter()
                .map(|(k, v)| (k.to_ascii_lowercase(), v.to_string()))
                .collect(),
            body: Vec::new(),
            remote_addr: "127.0.0.1".to_string(),
            params: Vec::new(),
        }
    }

    #[test]
    fn reads_cookies_and_bearer_tokens() {
        let req = request_with(&[("cookie", "a=1; lb_session=abc; b=2")]);
        assert_eq!(cookie(&req, SESSION_COOKIE).as_deref(), Some("abc"));
        assert_eq!(session_token(&req).as_deref(), Some("abc"));

        let req = request_with(&[("authorization", "Bearer xyz")]);
        assert_eq!(session_token(&req).as_deref(), Some("xyz"));
        assert!(csrf_ok(&req), "bearer clients are exempt from the CSRF header");
    }

    #[test]
    fn csrf_header_is_required_for_cookie_clients() {
        let req = request_with(&[("cookie", "lb_session=abc")]);
        assert!(!csrf_ok(&req));
        let req = request_with(&[("cookie", "lb_session=abc"), (CSRF_HEADER, "1")]);
        assert!(csrf_ok(&req));
    }

    #[test]
    fn password_policy_rejects_weak_values() {
        let policy = PasswordPolicy::default();
        assert!(policy.check("ali", "short").is_some());
        assert!(policy.check("ali", "onlylettershere").is_some());
        assert!(policy.check("ali", "ali").is_some());
        assert!(policy.check("ali", "Password1234!").is_some());
        assert!(policy.check("ali", "Qh7-law-2026!").is_none());
    }

    #[test]
    fn generated_passwords_satisfy_the_policy() {
        let policy = PasswordPolicy::default();
        for _ in 0..20 {
            let password = generate_password();
            assert_eq!(password.chars().count(), 16);
            assert!(policy.check("someone", &password).is_none(), "weak: {password}");
        }
    }

    #[test]
    fn rate_limiter_counts_within_the_window() {
        let limiter = RateLimiter::default();
        for _ in 0..3 {
            assert!(limiter.check("ip", 3, Duration::from_secs(60)));
        }
        assert!(!limiter.check("ip", 3, Duration::from_secs(60)));
        limiter.reset("ip");
        assert!(limiter.check("ip", 3, Duration::from_secs(60)));
    }

    #[test]
    fn roles_parse() {
        assert_eq!(Role::parse("ADMIN"), Some(Role::Admin));
        assert_eq!(Role::parse("member"), Some(Role::Member));
        assert_eq!(Role::parse("root"), None);
    }
}
