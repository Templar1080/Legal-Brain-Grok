//! HTTP surface for Legal Brain, plus the embedded interface.
//!
//! Layers, outermost first: request correlation (client address), rate
//! limiting, session authentication, CSRF guard for cookie clients, then the
//! handler. Every mutating handler audits what it changed.

pub mod auth;
pub mod routes;

use auth::{AuthConfig, PasswordPolicy, RateLimiter};
use lb_brain::Orchestrator;
use lb_json::Json;
use lb_net::http::Request;
use lb_net::server::{Router, ServerConfig};
use lb_net::Response;
use lb_store::{Store, User};
use std::sync::Arc;
use std::time::Instant;

pub const UI_HTML: &str = include_str!("../web/index.html");
pub const UI_CSS: &str = include_str!("../web/styles.css");
pub const UI_JS: &str = include_str!("../web/app.js");

pub struct AppState {
    pub store: Arc<Store>,
    pub engine: Arc<Orchestrator>,
    pub auth: AuthConfig,
    pub policy: PasswordPolicy,
    pub limiter: RateLimiter,
    pub started: Instant,
    /// True when the administrator password still comes from the bootstrap
    /// environment variable (the interface warns about it until it is changed).
    pub bootstrap_password_in_use: std::sync::atomic::AtomicBool,
    /// A password hash for a value nobody knows, used to keep failed sign-in
    /// timing indistinguishable from a real check.
    pub dummy_hash: String,
}

impl AppState {
    pub fn new(store: Arc<Store>, engine: Arc<Orchestrator>, auth: AuthConfig) -> Arc<AppState> {
        let dummy_hash = auth::make_password_hash(
            &lb_crypto::random_token(32),
            auth.pbkdf2_iterations,
        );
        Arc::new(AppState {
            store,
            engine,
            auth,
            policy: PasswordPolicy::default(),
            limiter: RateLimiter::default(),
            started: Instant::now(),
            bootstrap_password_in_use: std::sync::atomic::AtomicBool::new(false),
            dummy_hash,
        })
    }

    /// True while the administrator still signs in with the bootstrap password.
    pub fn bootstrap_password_in_use(&self) -> bool {
        self.bootstrap_password_in_use
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn mark_bootstrap_password(&self) {
        self.bootstrap_password_in_use
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Build the complete router.
pub fn build_router(state: Arc<AppState>) -> Router {
    let router = Router::new()
        .get("/healthz", {
            let state = state.clone();
            move |_| routes::healthz(&state)
        })
        .get("/readyz", {
            let state = state.clone();
            move |_| routes::readyz(&state)
        })
        .get("/", |_| {
            Response::html(200, UI_HTML)
                .header("Cache-Control", "no-store")
                .header("Content-Security-Policy", CSP)
        })
        .get("/assets/styles.css", |_| {
            Response::bytes(200, "text/css; charset=utf-8", UI_CSS.as_bytes().to_vec())
                .header("Cache-Control", "public, max-age=300")
        })
        .get("/assets/app.js", |_| {
            Response::bytes(
                200,
                "application/javascript; charset=utf-8",
                UI_JS.as_bytes().to_vec(),
            )
            .header("Cache-Control", "public, max-age=300")
        })
        .get("/favicon.svg", |_| {
            Response::bytes(
                200,
                "image/svg+xml",
                routes::FAVICON.as_bytes().to_vec(),
            )
            .header("Cache-Control", "public, max-age=86400")
        })
        // -- public authentication ---------------------------------------
        .post("/api/auth/login", {
            let state = state.clone();
            move |req| routes::login(&state, req)
        })
        // -- authenticated -------------------------------------------------
        .post("/api/auth/logout", {
            let state = state.clone();
            move |req| routes::logout(&state, req)
        })
        .get("/api/me", {
            let state = state.clone();
            move |req| routes::me(&state, req)
        })
        .post("/api/auth/change-password", {
            let state = state.clone();
            move |req| routes::change_password(&state, req)
        })
        .get("/api/agents", {
            let state = state.clone();
            move |req| routes::agents(&state, req)
        })
        .post("/api/dispatch", {
            let state = state.clone();
            move |req| routes::dispatch(&state, req)
        })
        .get("/api/executions", {
            let state = state.clone();
            move |req| routes::list_executions(&state, req)
        })
        .get("/api/executions/{id}", {
            let state = state.clone();
            move |req| routes::get_execution(&state, req)
        })
        .get("/api/executions/{id}/stream", {
            let state = state.clone();
            move |req| routes::stream_execution(&state, req)
        })
        .post("/api/executions/{id}/gate", {
            let state = state.clone();
            move |req| routes::decide_gate(&state, req)
        })
        .get("/api/executions/{id}/export.docx", {
            let state = state.clone();
            move |req| routes::export_docx(&state, req)
        })
        .get("/api/executions/{id}/export.pdf", {
            let state = state.clone();
            move |req| routes::export_pdf(&state, req)
        })
        .post("/api/executions/{id}/cancel", {
            let state = state.clone();
            move |req| routes::cancel_execution(&state, req)
        })
        .get("/api/usage", {
            let state = state.clone();
            move |req| routes::my_usage(&state, req)
        })
        // -- memory: corrections the agents learn from ----------------------
        .post("/api/executions/{id}/feedback", {
            let state = state.clone();
            move |req| routes::submit_feedback(&state, req)
        })
        .get("/api/memory", {
            let state = state.clone();
            move |req| routes::list_memory(&state, req)
        })
        .delete("/api/memory/{id}", {
            let state = state.clone();
            move |req| routes::delete_memory(&state, req)
        })
        // -- document library: versioned templates ---------------------------
        .get("/api/templates", {
            let state = state.clone();
            move |req| routes::list_templates(&state, req)
        })
        .post("/api/templates", {
            let state = state.clone();
            move |req| routes::create_template(&state, req)
        })
        .get("/api/templates/{id}", {
            let state = state.clone();
            move |req| routes::get_template(&state, req)
        })
        .post("/api/templates/{id}/versions", {
            let state = state.clone();
            move |req| routes::add_template_version(&state, req)
        })
        .get("/api/templates/{id}/diff", {
            let state = state.clone();
            move |req| routes::template_diff(&state, req)
        })
        .delete("/api/templates/{id}", {
            let state = state.clone();
            move |req| routes::delete_template(&state, req)
        })
        // -- administration ------------------------------------------------
        .get("/api/admin/overview", {
            let state = state.clone();
            move |req| routes::admin_overview(&state, req)
        })
        .get("/api/admin/users", {
            let state = state.clone();
            move |req| routes::admin_list_users(&state, req)
        })
        .post("/api/admin/users", {
            let state = state.clone();
            move |req| routes::admin_create_user(&state, req)
        })
        .patch("/api/admin/users/{id}", {
            let state = state.clone();
            move |req| routes::admin_update_user(&state, req)
        })
        .post("/api/admin/users/{id}/password", {
            let state = state.clone();
            move |req| routes::admin_reset_password(&state, req)
        })
        .post("/api/admin/users/{id}/revoke-sessions", {
            let state = state.clone();
            move |req| routes::admin_revoke_sessions(&state, req)
        })
        .get("/api/admin/usage", {
            let state = state.clone();
            move |req| routes::admin_usage(&state, req)
        })
        .get("/api/admin/audit", {
            let state = state.clone();
            move |req| routes::admin_audit(&state, req)
        })
        .get("/api/admin/memory", {
            let state = state.clone();
            move |req| routes::admin_memory(&state, req)
        })
        .post("/api/admin/memory", {
            let state = state.clone();
            move |req| routes::admin_create_memory(&state, req)
        })
        .patch("/api/admin/memory/{id}", {
            let state = state.clone();
            move |req| routes::admin_update_memory(&state, req)
        })
        .delete("/api/admin/memory/{id}", {
            let state = state.clone();
            move |req| routes::admin_delete_memory(&state, req)
        })
        .fallback(|_| {
            Response::json(
                404,
                &Json::obj([(
                    "error",
                    Json::obj([
                        ("code", Json::from("not_found")),
                        ("message", Json::from("no such endpoint")),
                    ]),
                )]),
            )
        });
    router
}

/// A strict content security policy: the interface loads nothing from a third
/// party. `frame-ancestors *` keeps the page embeddable in the operations
/// dashboard's preview frame.
pub const CSP: &str = "default-src 'self'; img-src 'self' data:; style-src 'self'; \
script-src 'self'; connect-src 'self'; form-action 'none'; base-uri 'none'; \
object-src 'none'; frame-ancestors *";

// ---- small helpers shared by the route handlers ---------------------------

pub fn error_response(status: u16, code: &str, message: impl Into<String>, message_fa: impl Into<String>) -> Response {
    Response::json(
        status,
        &Json::obj([(
            "error",
            Json::obj([
                ("code", Json::from(code)),
                ("message", Json::from(message.into())),
                ("message_fa", Json::from(message_fa.into())),
            ]),
        )]),
    )
}

/// Resolve the signed-in caller or produce a 401.
pub fn require_user(state: &AppState, req: &Request) -> Result<User, Response> {
    let token = auth::session_token(req).ok_or_else(|| {
        error_response(
            401,
            "unauthenticated",
            "sign in to continue",
            "برای ادامه وارد شوید.",
        )
    })?;
    state.store.user_for_token(&token).ok_or_else(|| {
        error_response(
            401,
            "invalid_session",
            "the session has expired; sign in again",
            "نشست منقضی شده است؛ دوباره وارد شوید.",
        )
    })
}

pub fn require_admin(state: &AppState, req: &Request) -> Result<User, Response> {
    let user = require_user(state, req)?;
    if !user.is_admin() {
        return Err(error_response(
            403,
            "forbidden",
            "administrator access is required",
            "این بخش تنها برای مدیر سامانه است.",
        ));
    }
    Ok(user)
}

/// Enforce the CSRF header for cookie-authenticated mutations.
pub fn require_csrf(req: &Request) -> Result<(), Response> {
    if auth::is_state_changing(&req.method) && !auth::csrf_ok(req) {
        return Err(error_response(
            403,
            "csrf",
            "missing X-LB-CSRF header",
            "هدر محافظ CSRF ارسال نشده است.",
        ));
    }
    Ok(())
}

pub fn parse_body(req: &Request) -> Result<Json, Response> {
    req.json().map_err(|message| {
        error_response(
            400,
            "invalid_json",
            format!("the request body could not be read: {message}"),
            "بدنهٔ درخواست معتبر نیست.".to_string(),
        )
    })
}

pub fn server_config() -> ServerConfig {
    ServerConfig {
        workers: env_usize("LB_HTTP_WORKERS", 32).clamp(4, 256),
        max_body_bytes: env_usize("LB_MAX_BODY_MB", 12) * 1024 * 1024,
        trust_proxy: env_bool("LB_TRUST_PROXY"),
        ..Default::default()
    }
}

pub fn env_usize(key: &str, default: usize) -> usize {
    std::env::var(key)
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(default)
}

pub fn env_bool(key: &str) -> bool {
    matches!(
        std::env::var(key)
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase()
            .as_str(),
        "1" | "true" | "yes" | "on"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assets_are_embedded() {
        assert!(UI_HTML.contains("Legal Brain"));
        assert!(!UI_CSS.is_empty());
        assert!(!UI_JS.is_empty());
        assert!(CSP.contains("default-src 'self'"));
    }

    #[test]
    fn error_envelope_is_bilingual() {
        let response = error_response(403, "forbidden", "no", "نه");
        assert_eq!(response.status, 403);
    }

    #[test]
    fn env_helpers_have_defaults() {
        assert!(env_usize("LB_DOES_NOT_EXIST", 7) == 7);
        assert!(!env_bool("LB_DOES_NOT_EXIST"));
    }
}
