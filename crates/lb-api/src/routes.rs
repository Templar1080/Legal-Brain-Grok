//! Route handlers.

use crate::auth::{self, Role};
use crate::{
    error_response, parse_body, require_admin, require_csrf, require_user, AppState,
};
use lb_brain::agents::Attachment;
use lb_brain::catalog;
use lb_brain::orchestrator::{self, detect_language};
use lb_brain::DispatchRequest;
use lb_json::Json;
use lb_net::http::Request;
use lb_net::Response;
use lb_store::{Quota, User};
use std::sync::Arc;

pub const FAVICON: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#7dd3fc"/><stop offset="1" stop-color="#6366f1"/></linearGradient></defs><rect width="64" height="64" rx="16" fill="#0b1020"/><path d="M32 12v34M22 20h20M18 46h28" stroke="url(#g)" stroke-width="3" stroke-linecap="round"/><circle cx="32" cy="14" r="3.5" fill="#7dd3fc"/></svg>"##;

pub fn healthz(_state: &Arc<AppState>) -> Response {
    Response::json(
        200,
        &Json::obj([
            ("status", Json::from("ok")),
            ("service", Json::from("legalbrain")),
            ("version", Json::from(env!("CARGO_PKG_VERSION"))),
        ]),
    )
}

pub fn readyz(state: &Arc<AppState>) -> Response {
    let mut notes_fa: Vec<String> = Vec::new();
    let mut notes: Vec<String> = Vec::new();
    if !state.engine.model_configured() {
        notes.push("no language model is configured (LB_LLM_API_KEY)".to_string());
        notes_fa.push("مدل زبانی پیکربندی نشده است.".to_string());
    }
    if state.store.user_count() == 0 {
        notes.push("no accounts exist yet".to_string());
        notes_fa.push("هیچ حساب کاربری وجود ندارد.".to_string());
    }
    let ready = state.engine.model_configured() && state.store.user_count() > 0;
    let body = Json::obj([
        ("ready", Json::from(ready)),
        ("model", Json::from(state.engine.models.primary().config.model.clone())),
        ("tls_backend", Json::from(lb_net::tls::backend_description())),
        ("knowledge_documents", Json::from(state.engine.knowledge.document_count)),
        ("notes", Json::arr(notes.iter().cloned().map(Json::from).collect::<Vec<_>>())),
        (
            "notes_fa",
            Json::arr(notes_fa.iter().cloned().map(Json::from).collect::<Vec<_>>()),
        ),
    ]);
    Response::json(if ready { 200 } else { 503 }, &body)
}

// ---- authentication -------------------------------------------------------

pub fn login(state: &Arc<AppState>, req: Request) -> Response {
    if let Err(resp) = require_csrf(&req) {
        return resp;
    }
    let body = match parse_body(&req) {
        Ok(body) => body,
        Err(resp) => return resp,
    };
    let username = body.get_str("username").trim().to_ascii_lowercase();
    let password = body.get_str("password").to_string();
    if username.is_empty() || password.is_empty() {
        return error_response(
            400,
            "missing_credentials",
            "username and password are required",
            "نام کاربری و گذرواژه لازم است.",
        );
    }
    let ip_key = format!("login-ip:{}", req.remote_addr);
    if !state
        .limiter
        .check(&ip_key, state.auth.login_attempts, state.auth.login_window)
    {
        return error_response(
            429,
            "too_many_attempts",
            "too many sign-in attempts; wait a few minutes",
            "تلاش‌های ورود بیش از حد بود؛ چند دقیقه بعد دوباره تلاش کنید.",
        );
    }

    let user = state.store.user_by_username(&username);
    // Always run the key derivation, whether or not the account exists, so
    // response timing does not reveal valid usernames.
    let valid = match &user {
        Some(u) => auth::check_password(&password, &u.password_hash),
        None => {
            let _ = auth::check_password(&password, &state.dummy_hash);
            false
        }
    };
    let Some(user) = user else {
        state
            .store
            .audit("anonymous", "login.failed", &username, Json::obj([("reason", Json::from("unknown_account"))]))
            .ok();
        return error_response(
            401,
            "invalid_credentials",
            "username or password is incorrect",
            "نام کاربری یا گذرواژه نادرست است.",
        );
    };
    if !valid {
        state
            .store
            .audit(
                &user.id,
                "login.failed",
                &user.username,
                Json::obj([("reason", Json::from("bad_password"))]),
            )
            .ok();
        return error_response(
            401,
            "invalid_credentials",
            "username or password is incorrect",
            "نام کاربری یا گذرواژه نادرست است.",
        );
    }
    if !user.active {
        return error_response(
            403,
            "account_disabled",
            "this account is disabled; contact the administrator",
            "این حساب غیرفعال شده است؛ با مدیر سامانه تماس بگیرید.",
        );
    }

    let token = match state
        .store
        .create_session(&user.id, state.auth.session_ttl_secs, &req.remote_addr)
    {
        Ok(token) => token,
        Err(err) => {
            return error_response(
                500,
                "session_failed",
                format!("could not create a session: {err}"),
                "ایجاد نشست ممکن نشد.",
            )
        }
    };
    let updated = state
        .store
        .update_user(&user.id, |u| u.last_login_at = lb_store::now())
        .unwrap_or(user);
    state
        .store
        .audit(&updated.id, "login", &updated.username, Json::obj([("ip", Json::from(req.remote_addr.clone()))]))
        .ok();
    state.limiter.reset(&ip_key);

    let usage = state.store.usage_for(&updated.id);
    let mut body_json = Json::obj([
        ("user", updated.public_json(Some(&usage))),
        ("must_change_password", Json::from(updated.must_change_password)),
        (
            "bootstrap_password_in_use",
            Json::from(state.bootstrap_password_in_use()),
        ),
    ]);
    if req
        .header("x-lb-api-client")
        .map(|v| v == "1")
        .unwrap_or(false)
    {
        body_json.set("token", Json::from(token.clone()));
    }
    Response::json(200, &body_json)
        .header("Set-Cookie", auth::session_cookie(&token, &state.auth))
        .header("Cache-Control", "no-store")
}

pub fn logout(state: &Arc<AppState>, req: Request) -> Response {
    if let Err(resp) = require_csrf(&req) {
        return resp;
    }
    if let Some(token) = auth::session_token(&req) {
        state.store.revoke_session(&token).ok();
    }
    if let Ok(user) = require_user(state, &req) {
        state.store.audit(&user.id, "logout", &user.username, Json::empty_obj()).ok();
    }
    Response::json(200, &Json::obj([("ok", Json::from(true))]))
        .header("Set-Cookie", auth::clear_cookie())
}

pub fn me(state: &Arc<AppState>, req: Request) -> Response {
    let user = match require_user(state, &req) {
        Ok(user) => user,
        Err(resp) => return resp,
    };
    let usage = state.store.usage_for(&user.id);
    let agents = allowed_agents_json(&user, true);
    let mut body = Json::obj([
            ("user", user.public_json(Some(&usage))),
            ("agents", agents),
            ("must_change_password", Json::from(user.must_change_password)),
            (
                "bootstrap_password_in_use",
                Json::from(state.bootstrap_password_in_use()),
            ),
            (
                "limits",
                Json::obj([
                    (
                        "max_request_chars",
                        Json::from(state.engine.config.max_request_chars as u64),
                    ),
                    (
                        "max_attachment_chars",
                        Json::from(state.engine.config.attachment_char_budget as u64),
                    ),
                    (
                        "max_attachments",
                        Json::from(5u64),
                    ),
                    (
                        "dispatch_per_minute",
                        Json::from(state.auth.dispatch_per_minute as u64),
                    ),
                    (
                        "max_lessons",
                        Json::from(state.engine.config.max_lessons as u64),
                    ),
                    (
                        "max_lesson_chars",
                        Json::from(state.engine.config.max_lesson_chars as u64),
                    ),
                ]),
            ),
            ("privacy", state.engine.models.privacy().describe()),
            (
                "system",
                Json::obj([
                    ("model_configured", Json::from(state.engine.model_configured())),
                    (
                        "model",
                        Json::from(state.engine.models.primary().config.model.clone()),
                    ),
                    ("pool", state.engine.models.describe()),
                    ("free", state.engine.models.free_summary()),
                    ("tiers", state.engine.planned_tiers()),
                    (
                        "knowledge_documents",
                        Json::from(state.engine.knowledge.document_count),
                    ),
                    ("live_executions", Json::from(state.engine.live_count() as u64)),
                    ("max_lessons", Json::from(state.engine.config.max_lessons as u64)),
                    (
                        "privacy_mode",
                        Json::from(state.engine.models.privacy().default_level().as_str()),
                    ),
                ]),
            ),
        ]);
    // The engine's identity is for operations, not for the desk. A non-admin
    // account sees that a model is configured, not which one, where it runs, or
    // which free provider answered.
    if !user.is_admin() {
        redact_engine_details(&mut body);
        // `system` is the last object we built, so rebuild it wholesale.
        let system = body.get_obj("system");
        let mut replaced = system.clone();
        replaced.set("pool", Json::Arr(Vec::new()));
        replaced.set("free", Json::obj([("policy", Json::from("hidden"))]));
        body.set("system", replaced);
    }
    Response::json(200, &body).header("Cache-Control", "no-store")
}

pub fn change_password(state: &Arc<AppState>, req: Request) -> Response {
    if let Err(resp) = require_csrf(&req) {
        return resp;
    }
    let user = match require_user(state, &req) {
        Ok(user) => user,
        Err(resp) => return resp,
    };
    let body = match parse_body(&req) {
        Ok(body) => body,
        Err(resp) => return resp,
    };
    let current = body.get_str("current_password");
    let new_password = body.get_str("new_password");
    if !auth::check_password(current, &user.password_hash) {
        return error_response(
            403,
            "wrong_password",
            "the current password is incorrect",
            "گذرواژهٔ کنونی نادرست است.",
        );
    }
    if let Some((message, message_fa)) = state.policy.check(&user.username, new_password) {
        return error_response(422, "weak_password", message, message_fa);
    }
    if current == new_password {
        return error_response(
            422,
            "same_password",
            "the new password must differ from the current one",
            "گذرواژهٔ جدید باید با گذرواژهٔ کنونی متفاوت باشد.",
        );
    }
    let hash = auth::make_password_hash(new_password, state.auth.pbkdf2_iterations);
    if let Err(err) = state.store.update_user(&user.id, |u| {
        u.password_hash = hash;
        u.must_change_password = false;
        u.password_changed_at = lb_store::now();
    }) {
        return error_response(
            500,
            "update_failed",
            format!("could not save the password: {err}"),
            "ذخیرهٔ گذرواژه ممکن نشد.",
        );
    }
    state.store.revoke_user_sessions(&user.id).ok();
    let token = match state
        .store
        .create_session(&user.id, state.auth.session_ttl_secs, &req.remote_addr)
    {
        Ok(token) => token,
        Err(err) => {
            return error_response(
                500,
                "session_failed",
                format!("password changed but the session could not be renewed: {err}"),
                "گذرواژه تغییر کرد اما نشست تازه ساخته نشد.",
            )
        }
    };
    state
        .store
        .audit(&user.id, "password.changed", &user.username, Json::empty_obj())
        .ok();
    let refreshed = state.store.user_by_id(&user.id).unwrap_or(user);
    let usage = state.store.usage_for(&refreshed.id);
    Response::json(
        200,
        &Json::obj([
            ("user", refreshed.public_json(Some(&usage))),
            ("must_change_password", Json::from(false)),
        ]),
    )
    .header("Set-Cookie", auth::session_cookie(&token, &state.auth))
}

// ---- agents and dispatch --------------------------------------------------

fn agent_unavailable_reason(id: &str) -> Option<(&'static str, &'static str)> {
    if id == "web_research" {
        return Some((
            "external web fetch is disabled in this deployment",
            "دسترسی به وب در این استقرار غیرفعال است",
        ));
    }
    None
}

fn allowed_agents_json(user: &User, include_specs: bool) -> Json {
    let catalog_json = catalog::catalog_json(include_specs);
    let Json::Arr(entries) = catalog_json else { return Json::Arr(Vec::new()) };
    let filtered: Vec<Json> = entries
        .into_iter()
        .filter(|agent| user.can_use_agent(agent.get_str("id")))
        .map(|agent| {
            let id = agent.get_str("id").to_string();
            let mut agent = agent;
            let reason = agent_unavailable_reason(&id);
            agent.set("available", Json::from(reason.is_none()));
            if let Some((en, fa)) = reason {
                agent.set("unavailable_reason", Json::from(en));
                agent.set("unavailable_reason_fa", Json::from(fa));
            }
            agent
        })
        .collect();
    Json::Arr(filtered)
}

pub fn agents(state: &Arc<AppState>, req: Request) -> Response {
    let user = match require_user(state, &req) {
        Ok(user) => user,
        Err(resp) => return resp,
    };
    Response::json(
        200,
        &Json::obj([
            ("agents", allowed_agents_json(&user, true)),
            ("is_admin", Json::from(user.is_admin())),
            (
                "grants",
                Json::Arr(user.agents.iter().cloned().map(Json::from).collect()),
            ),
        ]),
    )
    .header("Cache-Control", "no-store")
}

pub fn dispatch(state: &Arc<AppState>, req: Request) -> Response {
    if let Err(resp) = require_csrf(&req) {
        return resp;
    }
    let user = match require_user(state, &req) {
        Ok(user) => user,
        Err(resp) => return resp,
    };
    if user.must_change_password {
        return error_response(
            403,
            "password_change_required",
            "change your password before dispatching",
            "پیش از ارسال درخواست، گذرواژه را تغییر دهید.",
        );
    }
    if !state
        .limiter
        .check(&format!("dispatch:{}", user.id), state.auth.dispatch_per_minute, std::time::Duration::from_secs(60))
    {
        return error_response(
            429,
            "rate_limited",
            "too many requests; slow down for a moment",
            "تعداد درخواست‌ها زیاد است؛ کمی صبر کنید.",
        );
    }
    let body = match parse_body(&req) {
        Ok(body) => body,
        Err(resp) => return resp,
    };
    let request_text = body.get_str("request").trim().to_string();
    if request_text.is_empty() {
        return error_response(
            400,
            "empty_request",
            "the request is empty",
            "متن درخواست خالی است.",
        );
    }
    let language = match body.get_str("language") {
        "fa" | "en" => Some(body.get_str("language").to_string()),
        _ => None,
    };
    let selected = body.get_strings("agents");
    let deep = body.get("deep").and_then(|v| v.as_bool()).unwrap_or(false);

    let mut attachments: Vec<Attachment> = Vec::new();
    let raw_attachments = body.get_arr("attachments");
    if raw_attachments.len() > 5 {
        return error_response(
            400,
            "too_many_attachments",
            "at most 5 attachments may be sent",
            "حداکثر ۵ پیوست مجاز است.",
        );
    }
    for item in raw_attachments {
        let name = item.get_str("name");
        let text = item.get_str("text");
        if text.trim().is_empty() {
            continue;
        }
        if name.is_empty() {
            attachments.push(Attachment::new(format!("attachment-{}.txt", attachments.len() + 1), text));
        } else {
            attachments.push(Attachment::new(name, text));
        }
    }

    // A saved template is attached like any other document, so the ordinary
    // local audit applies to it and the agents see the same structure report.
    let template_id = body.get_str("template_id").trim().to_string();
    if !template_id.is_empty() {
        if attachments.len() >= 5 {
            return error_response(
                400,
                "too_many_attachments",
                "a template counts as one attachment; at most 5 in total",
                "قالب هم مانند پیوست شمرده می‌شود؛ حداکثر ۵ مورد.",
            );
        }
        let Some(template) = state.store.template(&template_id) else {
            return error_response(
                404,
                "not_found",
                "no such template",
                "قالبی با این شناسه نیست.",
            );
        };
        let wanted = body
            .get_str("template_version")
            .parse::<u32>()
            .ok()
            .unwrap_or_else(|| template.latest_number());
        let Some(version) = template.version(wanted) else {
            return error_response(
                404,
                "no_such_version",
                "the requested template version does not exist",
                "نسخهٔ خواسته‌شده وجود ندارد.",
            );
        };
        attachments.push(Attachment::new(
            format!("قالب: {} (نسخهٔ {})", template.name, version.number),
            version.text.clone(),
        ));
        state.store.note_template_used(&template.id);
        state
            .store
            .audit(
                &user.id,
                "template.use",
                &template.id,
                Json::obj([("version", Json::from(version.number as u64))]),
            )
            .ok();
    }

    let dispatch_request = DispatchRequest {
        user: user.clone(),
        request: request_text,
        agents: selected,
        language: language.or_else(|| Some(detect_language(&body.get_str("request")))),
        attachments,
        deep,
    };
    match state.engine.start(dispatch_request) {
        Ok(execution_id) => {
            let stream_url = format!("/api/executions/{execution_id}/stream");
            state
                .store
                .audit(
                    &user.id,
                    "dispatch",
                    &execution_id,
                    Json::obj([("chars", Json::from(body.get_str("request").chars().count() as u64))]),
                )
                .ok();
            Response::json(
                202,
                &Json::obj([
                    ("execution_id", Json::from(execution_id)),
                    ("stream_url", Json::from(stream_url)),
                ]),
            )
        }
        Err(err) => {
            state
                .store
                .audit(
                    &user.id,
                    "dispatch.rejected",
                    &err.code,
                    Json::obj([("message", Json::from(err.message.clone()))]),
                )
                .ok();
            error_response(err.status, err.code, err.message, err.message_fa)
        }
    }
}

pub fn list_executions(state: &Arc<AppState>, req: Request) -> Response {
    let user = match require_user(state, &req) {
        Ok(user) => user,
        Err(resp) => return resp,
    };
    let limit = req
        .query_param("limit")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(20)
        .clamp(1, 100);
    let records = state.engine.list(&user.id, limit);
    let items: Vec<Json> = records
        .iter()
        .map(|record| {
            let answer = record.get_str("final_answer");
            let preview: String = answer.chars().take(260).collect();
            Json::obj([
                ("execution_id", Json::from(record.get_str("execution_id"))),
                ("request", Json::from(record.get_str("request"))),
                ("status", Json::from(record.get_str("status"))),
                ("language", Json::from(record.get_str("language"))),
                ("created_at", Json::from(record.get_u64("created_at"))),
                ("primary_agent", Json::from(record.get_obj("router").get_str("primary_agent"))),
                ("preview", Json::from(preview)),
                // Enough for the history card to show what the gate removed and
                // whether the citations held up — never the payload itself.
                (
                    "privacy_total",
                    Json::from(
                        record
                            .get_obj("privacy")
                            .get_obj("totals")
                            .get_u64("total"),
                    ),
                ),
                (
                    "citations_removed",
                    Json::from(record.get_obj("verification").get_u64("removed")),
                ),
            ])
        })
        .collect();
    Response::json(200, &Json::obj([("items", Json::Arr(items))]))
        .header("Cache-Control", "no-store")
}


/// Model and provider names are an operational detail: an administrator sees
/// them, a lawyer never does. This strips them from a record before it leaves
/// the process for a non-admin account.
fn redact_engine_details(value: &mut Json) {
    match value {
        Json::Obj(pairs) => {
            pairs.retain(|(key, _)| {
                !matches!(
                    key.as_str(),
                    "model" | "provider" | "served_by" | "base_url" | "model_name"
                )
            });
            for (_, child) in pairs.iter_mut() {
                redact_engine_details(child);
            }
        }
        Json::Arr(items) => {
            for item in items.iter_mut() {
                redact_engine_details(item);
            }
        }
        _ => {}
    }
}

fn owner_check(_state: &Arc<AppState>, user: &User, record: &Json) -> bool {
    user.is_admin() || record.get_str("owner_id") == user.id
}

pub fn get_execution(state: &Arc<AppState>, req: Request) -> Response {
    let user = match require_user(state, &req) {
        Ok(user) => user,
        Err(resp) => return resp,
    };
    let Some(id) = req.param("id").map(str::to_string) else {
        return error_response(400, "missing_id", "execution id is required", "شناسهٔ اجرا لازم است.");
    };
    match state.engine.record(&id) {
        Some(mut record) if owner_check(state, &user, &record) => {
            if !user.is_admin() {
                redact_engine_details(&mut record);
            }
            Response::json(200, &record)
        }
        // Not found and not-yours are the same answer on purpose.
        _ => error_response(
            404,
            "not_found",
            "no such execution",
            "اجرای مورد نظر یافت نشد.",
        ),
    }
}

pub fn stream_execution(state: &Arc<AppState>, req: Request) -> Response {
    let user = match require_user(state, &req) {
        Ok(user) => user,
        Err(resp) => return resp,
    };
    let Some(id) = req.param("id").map(str::to_string) else {
        return error_response(400, "missing_id", "execution id is required", "شناسهٔ اجرا لازم است.");
    };

    let record = match state.engine.record(&id) {
        Some(record) if owner_check(state, &user, &record) => record,
        _ => {
            return error_response(
                404,
                "not_found",
                "no such execution",
                "اجرای مورد نظر یافت نشد.",
            )
        }
    };
    // A lawyer watching the live panel must not learn the engine's model.
    let hidden = !user.is_admin();

    if let Some((snapshot, receiver)) = state.engine.subscribe(&id) {
        return Response::stream(200, "text/event-stream", move |writer| {
            write_event_filtered(writer, "snapshot", &snapshot, hidden)?;
            loop {
                match receiver.recv_timeout(std::time::Duration::from_secs(10)) {
                    Ok(event) => {
                        write_event_filtered(writer, event.kind, &event.execution, hidden)?;
                        if event.kind == "done" {
                            return Ok(());
                        }
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                        writer.write_all(b": keep-alive\n\n")?;
                        writer.flush()?;
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
                }
            }
        });
    }

    // Already finished: replay the recorded final state as a single event.
    Response::stream(200, "text/event-stream", move |writer| {
        write_event_filtered(writer, "done", &record, hidden)
    })
}

/// Write one SSE event, optionally with the engine's identity stripped.
fn write_event_filtered(
    writer: &mut dyn std::io::Write,
    kind: &str,
    record: &Json,
    hidden: bool,
) -> std::io::Result<()> {
    if hidden {
        let mut copy = record.clone();
        redact_engine_details(&mut copy);
        return write_event(writer, kind, &copy);
    }
    write_event(writer, kind, record)
}

fn write_event(writer: &mut dyn std::io::Write, kind: &str, record: &Json) -> std::io::Result<()> {
    std::io::Write::write_all(writer, format!("event: {kind}\n").as_bytes())?;
    for line in record.render().split('\n') {
        std::io::Write::write_all(writer, format!("data: {line}\n").as_bytes())?;
    }
    std::io::Write::write_all(writer, b"\n")?;
    writer.flush()
}

/// `POST /api/executions/{id}/gate` — answer human gate 1 (deal-breaker) or 2
/// (lawyer sign-off). Body: `{"gate": 2, "decision": "approve"|"reject", "note"}`.
pub fn decide_gate(state: &Arc<AppState>, req: Request) -> Response {
    if let Err(resp) = require_csrf(&req) {
        return resp;
    }
    let user = match require_user(state, &req) {
        Ok(user) => user,
        Err(resp) => return resp,
    };
    let Some(id) = req.param("id").map(str::to_string) else {
        return error_response(400, "missing_id", "execution id is required", "شناسهٔ اجرا لازم است.");
    };
    let body = match parse_body(&req) {
        Ok(body) => body,
        Err(resp) => return resp,
    };
    let gate = body.get("gate").and_then(|value| value.as_u64()).unwrap_or(0);
    if gate != 1 && gate != 2 {
        return error_response(
            400,
            "bad_gate",
            "gate must be 1 (deal-breaker) or 2 (sign-off)",
            "دروازه باید ۱ (معامله‌شکن) یا ۲ (امضای وکیل) باشد.",
        );
    }
    let decision = body.get_str("decision").to_string();
    if decision != "approve" && decision != "reject" {
        return error_response(
            400,
            "bad_decision",
            "decision must be `approve` or `reject`",
            "تصمیم باید approve یا reject باشد.",
        );
    }
    match state.engine.record(&id) {
        Some(record) if owner_check(state, &user, &record) => {}
        _ => {
            return error_response(
                404,
                "not_found",
                "no such execution",
                "اجرای مورد نظر یافت نشد.",
            )
        }
    }
    let note = body.get_str("note").to_string();
    match state
        .engine
        .decide(&id, gate as u8, &decision, &user.username, &note)
    {
        Some(mut record) => {
            state
                .store
                .audit(
                    &user.id,
                    "execution.gate",
                    &id,
                    Json::obj([
                        ("gate", Json::from(gate)),
                        ("decision", Json::from(decision.clone())),
                    ]),
                )
                .ok();
            if !user.is_admin() {
                redact_engine_details(&mut record);
            }
            Response::json(200, &record)
        }
        None => error_response(
            409,
            "no_pending_gate",
            "the run is not waiting on that gate",
            "اجرا در انتظار این دروازه نیست.",
        ),
    }
}

/// `GET /api/executions/{id}/export.docx` — the memo as a real Word file.
pub fn export_docx(state: &Arc<AppState>, req: Request) -> Response {
    let user = match require_user(state, &req) {
        Ok(user) => user,
        Err(resp) => return resp,
    };
    let Some(id) = req.param("id").map(str::to_string) else {
        return error_response(400, "missing_id", "execution id is required", "شناسهٔ اجرا لازم است.");
    };
    let record = match state.engine.record(&id) {
        Some(record) if owner_check(state, &user, &record) => record,
        _ => {
            return error_response(
                404,
                "not_found",
                "no such execution",
                "اجرای مورد نظر یافت نشد.",
            )
        }
    };
    if record.get_str("final_answer").trim().is_empty() {
        return error_response(
            409,
            "nothing_to_export",
            "the execution has no answer yet",
            "این اجرا هنوز پاسخی ندارد.",
        );
    }
    let memo = lb_brain::publish::memo_from_record(&record);
    let bytes = lb_brain::publish::docx(&memo);
    let name = format!("{}.docx", lb_brain::publish::export_name(&memo));
    state
        .store
        .audit(&user.id, "execution.export", &id, Json::obj([("format", Json::from("docx"))]))
        .ok();
    Response::bytes(
        200,
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        bytes,
    )
    .header(
        "Content-Disposition",
        format!("attachment; filename=\"legal-brain.docx\"; filename*=UTF-8''{}", url_encode(&name)),
    )
}

/// `GET /api/executions/{id}/export.pdf` — the same memo through LibreOffice.
pub fn export_pdf(state: &Arc<AppState>, req: Request) -> Response {
    let user = match require_user(state, &req) {
        Ok(user) => user,
        Err(resp) => return resp,
    };
    let Some(id) = req.param("id").map(str::to_string) else {
        return error_response(400, "missing_id", "execution id is required", "شناسهٔ اجرا لازم است.");
    };
    let record = match state.engine.record(&id) {
        Some(record) if owner_check(state, &user, &record) => record,
        _ => {
            return error_response(
                404,
                "not_found",
                "no such execution",
                "اجرای مورد نظر یافت نشد.",
            )
        }
    };
    if record.get_str("final_answer").trim().is_empty() {
        return error_response(
            409,
            "nothing_to_export",
            "the execution has no answer yet",
            "این اجرا هنوز پاسخی ندارد.",
        );
    }
    if !lb_brain::publish::soffice_available() {
        return error_response(
            501,
            "pdf_converter_missing",
            "PDF is produced by LibreOffice, which is not installed here",
            "ساخت PDF به LibreOffice نیاز دارد که روی این سرور نصب نیست (docs/REQUIREMENTS.md).",
        );
    }
    let memo = lb_brain::publish::memo_from_record(&record);
    let docx = lb_brain::publish::docx(&memo);
    let name = lb_brain::publish::export_name(&memo);
    match lb_brain::publish::docx_to_pdf(&docx, &name) {
        Ok(bytes) => {
            state
                .store
                .audit(&user.id, "execution.export", &id, Json::obj([("format", Json::from("pdf"))]))
                .ok();
            Response::bytes(200, "application/pdf", bytes).header(
                "Content-Disposition",
                format!("attachment; filename=\"legal-brain.pdf\"; filename*=UTF-8''{}", url_encode(&format!("{name}.pdf"))),
            )
        }
        Err(error) => error_response(
            502,
            "pdf_failed",
            format!("the PDF converter failed: {error}"),
            "تبدیل به PDF ناموفق بود.",
        ),
    }
}

/// Percent-encode a filename for the `filename*` part of `Content-Disposition`.
fn url_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 3);
    for byte in text.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

pub fn cancel_execution(state: &Arc<AppState>, req: Request) -> Response {
    if let Err(resp) = require_csrf(&req) {
        return resp;
    }
    let user = match require_user(state, &req) {
        Ok(user) => user,
        Err(resp) => return resp,
    };
    let Some(id) = req.param("id").map(str::to_string) else {
        return error_response(400, "missing_id", "execution id is required", "شناسهٔ اجرا لازم است.");
    };
    match state.engine.record(&id) {
        Some(record) if owner_check(state, &user, &record) => {}
        _ => {
            return error_response(
                404,
                "not_found",
                "no such execution",
                "اجرای مورد نظر یافت نشد.",
            )
        }
    }
    if state.engine.cancel(&id) {
        state
            .store
            .audit(&user.id, "execution.cancelled", &id, Json::empty_obj())
            .ok();
        Response::json(200, &Json::obj([("cancelled", Json::from(true))]))
    } else {
        error_response(
            409,
            "not_running",
            "the execution is not running",
            "این اجرا در حال انجام نیست.",
        )
    }
}

pub fn my_usage(state: &Arc<AppState>, req: Request) -> Response {
    let user = match require_user(state, &req) {
        Ok(user) => user,
        Err(resp) => return resp,
    };
    let usage = state.store.usage_for(&user.id);
    Response::json(
        200,
        &Json::obj([
            ("month", Json::from(usage.month.clone())),
            ("requests", Json::from(usage.requests)),
            ("prompt_tokens", Json::from(usage.prompt_tokens)),
            ("completion_tokens", Json::from(usage.completion_tokens)),
            ("total_tokens", Json::from(usage.total_tokens())),
            ("quota", user.quota.to_json()),
            ("tiers", usage.to_json().get_obj("tiers")),
            ("agents", usage.to_json().get_obj("agents")),
            ("pool", state.engine.models.describe()),
        ]),
    )
}

// ---- administration -------------------------------------------------------

pub fn admin_overview(state: &Arc<AppState>, req: Request) -> Response {
    let admin = match require_admin(state, &req) {
        Ok(admin) => admin,
        Err(resp) => return resp,
    };
    let _ = admin;
    let users = state.store.users();
    let usage_map = state.store.all_usage();
    let mut tokens_total = 0u64;
    let mut requests_total = 0u64;
    for usage in usage_map.values() {
        tokens_total += usage.total_tokens();
        requests_total += usage.requests;
    }
    let recent = state.store.recent_executions("", 200);
    let day_start_ms = {
        let now = lb_store::now();
        let days = now.div_euclid(86_400);
        (days * 86_400 * 1000) as u64
    };
    let today = recent
        .iter()
        .filter(|record| record.get_u64("created_at") >= day_start_ms)
        .count();

    Response::json(
        200,
        &Json::obj([
            ("users_total", Json::from(users.len() as u64)),
            (
                "users_active",
                Json::from(users.iter().filter(|u| u.active).count() as u64),
            ),
            (
                "admins",
                Json::from(users.iter().filter(|u| u.is_admin() && u.active).count() as u64),
            ),
            ("sessions_active", Json::from(state.store.active_session_count() as u64)),
            ("live_executions", Json::from(state.engine.live_count() as u64)),
            ("executions_today", Json::from(today as u64)),
            ("tokens_this_month", Json::from(tokens_total)),
            ("requests_this_month", Json::from(requests_total)),
            ("month", Json::from(state.store.usage_for("").month)),
            ("model", Json::from(state.engine.models.primary().config.model.clone())),
            ("model_configured", Json::from(state.engine.model_configured())),
            ("knowledge_documents", Json::from(state.engine.knowledge.document_count)),
            ("uptime_secs", Json::from(state.started.elapsed().as_secs())),
            (
                "bootstrap_password_in_use",
                Json::from(state.bootstrap_password_in_use()),
            ),
            ("privacy", state.engine.models.privacy().describe()),
            ("tiers", state.engine.planned_tiers()),
            ("free", state.engine.models.free_summary()),
        ]),
    )
}

pub fn admin_list_users(state: &Arc<AppState>, req: Request) -> Response {
    if let Err(resp) = require_admin(state, &req) {
        return resp;
    }
    let usage_map = state.store.all_usage();
    let mut users = state.store.users();
    users.sort_by(|a, b| a.username.cmp(&b.username));
    let items: Vec<Json> = users
        .iter()
        .map(|user| user.public_json(usage_map.get(&user.id)))
        .collect();
    Response::json(200, &Json::obj([("items", Json::Arr(items)), ("agents", catalog::catalog_json(false))]))
        .header("Cache-Control", "no-store")
}

fn valid_username(name: &str) -> bool {
    let len = name.chars().count();
    (3..=32).contains(&len)
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-')
}

fn sanitize_agents(value: &Json) -> Vec<String> {
    let mut agents: Vec<String> = value
        .get_strings("agents")
        .into_iter()
        .filter(|id| catalog::is_known(id))
        .collect();
    agents.sort();
    agents.dedup();
    agents
}

pub fn admin_create_user(state: &Arc<AppState>, req: Request) -> Response {
    if let Err(resp) = require_csrf(&req) {
        return resp;
    }
    let admin = match require_admin(state, &req) {
        Ok(admin) => admin,
        Err(resp) => return resp,
    };
    let body = match parse_body(&req) {
        Ok(body) => body,
        Err(resp) => return resp,
    };
    let username = body.get_str("username").trim().to_ascii_lowercase();
    if !valid_username(&username) {
        return error_response(
            422,
            "invalid_username",
            "username must be 3–32 characters: letters, digits, dot, underscore or hyphen",
            "نام کاربری باید ۳ تا ۳۲ نویسه و شامل حروف، رقم، نقطه، زیرخط یا خط تیره باشد.",
        );
    }
    if state.store.user_by_username(&username).is_some() {
        return error_response(
            409,
            "username_taken",
            "that username already exists",
            "این نام کاربری قبلاً ثبت شده است.",
        );
    }
    let role = match Role::parse(body.get_str("role")) {
        Some(role) => role,
        None => Role::Member,
    };
    let display_name = {
        let name = body.get_str("display_name").trim().to_string();
        if name.is_empty() { username.clone() } else { name }
    };
    let provided_password = body.get_str("password").trim().to_string();
    let (password, generated) = if provided_password.is_empty() {
        (auth::generate_password(), true)
    } else {
        (provided_password, false)
    };
    if let Some((message, message_fa)) = state.policy.check(&username, &password) {
        return error_response(422, "weak_password", message, message_fa);
    }
    let quota = Quota {
        monthly_tokens: body.get_obj("quota").get_u64("monthly_tokens"),
        monthly_requests: body.get_obj("quota").get_u64("monthly_requests"),
    };
    let now = lb_store::now();
    let user = User {
        id: lb_crypto::random_id("usr"),
        username,
        display_name,
        role: role.as_str().to_string(),
        password_hash: auth::make_password_hash(&password, state.auth.pbkdf2_iterations),
        must_change_password: true,
        agents: sanitize_agents(&body),
        quota,
        active: true,
        created_at: now,
        updated_at: now,
        last_login_at: 0,
        password_changed_at: 0,
    };
    if let Err(err) = state.store.insert_user(&user) {
        return error_response(
            500,
            "create_failed",
            format!("could not create the account: {err}"),
            "ایجاد حساب ممکن نشد.",
        );
    }
    state
        .store
        .audit(
            &admin.id,
            "user.created",
            &user.id,
            Json::obj([
                ("username", Json::from(user.username.clone())),
                ("role", Json::from(user.role.clone())),
                ("agents", Json::Arr(user.agents.iter().cloned().map(Json::from).collect())),
            ]),
        )
        .ok();
    Response::json(
        201,
        &Json::obj([
            ("user", user.public_json(Some(&state.store.usage_for(&user.id)))),
            ("initial_password", Json::from(password)),
            ("password_generated", Json::from(generated)),
        ]),
    )
}

pub fn admin_update_user(state: &Arc<AppState>, req: Request) -> Response {
    if let Err(resp) = require_csrf(&req) {
        return resp;
    }
    let admin = match require_admin(state, &req) {
        Ok(admin) => admin,
        Err(resp) => return resp,
    };
    let Some(target_id) = req.param("id").map(str::to_string) else {
        return error_response(400, "missing_id", "user id is required", "شناسهٔ کاربر لازم است.");
    };
    let body = match parse_body(&req) {
        Ok(body) => body,
        Err(resp) => return resp,
    };
    let Some(target) = state.store.user_by_id(&target_id) else {
        return error_response(404, "not_found", "no such user", "کاربر یافت نشد.");
    };

    let new_role = body
        .get("role")
        .and_then(|v| v.as_str())
        .and_then(Role::parse);
    let new_active = body.get("active").and_then(|v| v.as_bool());
    let agents = if body.get("agents").is_some() { Some(sanitize_agents(&body)) } else { None };
    let quota = body.get("quota").map(|_| Quota {
        monthly_tokens: body.get_obj("quota").get_u64("monthly_tokens"),
        monthly_requests: body.get_obj("quota").get_u64("monthly_requests"),
    });
    let display_name = body
        .get("display_name")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    // Safety rails around the last administrator.
    let demoting = matches!(new_role, Some(Role::Member)) && target.is_admin();
    let disabling = matches!(new_active, Some(false)) && target.is_admin();
    if (demoting || disabling) && state.store.admin_count() <= 1 {
        return error_response(
            409,
            "last_admin",
            "the last active administrator cannot be demoted or disabled",
            "آخرین مدیر فعال را نمی‌توان تنزل داد یا غیرفعال کرد.",
        );
    }
    if target.id == admin.id && matches!(new_active, Some(false)) {
        return error_response(
            409,
            "self_disable",
            "you cannot disable your own account",
            "نمی‌توانید حساب خود را غیرفعال کنید.",
        );
    }

    let result = state.store.update_user(&target_id, |user| {
        if let Some(role) = new_role {
            user.role = role.as_str().to_string();
        }
        if let Some(active) = new_active {
            user.active = active;
        }
        if let Some(agents) = &agents {
            user.agents = agents.clone();
        }
        if let Some(quota) = &quota {
            user.quota = quota.clone();
        }
        if let Some(name) = &display_name {
            user.display_name = name.clone();
        }
    });
    match result {
        Ok(updated) => {
            if matches!(new_active, Some(false)) {
                state.store.revoke_user_sessions(&target_id).ok();
            }
            state
                .store
                .audit(
                    &admin.id,
                    "user.updated",
                    &target_id,
                    Json::obj([
                        ("role", Json::from(updated.role.clone())),
                        ("active", Json::from(updated.active)),
                        (
                            "agents",
                            Json::Arr(updated.agents.iter().cloned().map(Json::from).collect()),
                        ),
                        ("quota", updated.quota.to_json()),
                    ]),
                )
                .ok();
            Response::json(
                200,
                &Json::obj([(
                    "user",
                    updated.public_json(Some(&state.store.usage_for(&updated.id))),
                )]),
            )
        }
        Err(err) => error_response(
            500,
            "update_failed",
            format!("could not update the account: {err}"),
            "به‌روزرسانی حساب ممکن نشد.",
        ),
    }
}

pub fn admin_reset_password(state: &Arc<AppState>, req: Request) -> Response {
    if let Err(resp) = require_csrf(&req) {
        return resp;
    }
    let admin = match require_admin(state, &req) {
        Ok(admin) => admin,
        Err(resp) => return resp,
    };
    let Some(target_id) = req.param("id").map(str::to_string) else {
        return error_response(400, "missing_id", "user id is required", "شناسهٔ کاربر لازم است.");
    };
    let Some(target) = state.store.user_by_id(&target_id) else {
        return error_response(404, "not_found", "no such user", "کاربر یافت نشد.");
    };
    let body = parse_body(&req).unwrap_or_else(|_| Json::empty_obj());
    let provided = body.get_str("password").trim().to_string();
    let (password, generated) = if provided.is_empty() {
        (auth::generate_password(), true)
    } else {
        (provided, false)
    };
    if let Some((message, message_fa)) = state.policy.check(&target.username, &password) {
        return error_response(422, "weak_password", message, message_fa);
    }
    let hash = auth::make_password_hash(&password, state.auth.pbkdf2_iterations);
    if let Err(err) = state.store.update_user(&target_id, |user| {
        user.password_hash = hash;
        user.must_change_password = true;
        user.password_changed_at = lb_store::now();
    }) {
        return error_response(
            500,
            "reset_failed",
            format!("could not reset the password: {err}"),
            "بازنشانی گذرواژه ممکن نشد.",
        );
    }
    state.store.revoke_user_sessions(&target_id).ok();
    state
        .store
        .audit(&admin.id, "user.password_reset", &target_id, Json::empty_obj())
        .ok();
    Response::json(
        200,
        &Json::obj([
            ("password", Json::from(password)),
            ("password_generated", Json::from(generated)),
            ("must_change_password", Json::from(true)),
        ]),
    )
}

pub fn admin_revoke_sessions(state: &Arc<AppState>, req: Request) -> Response {
    if let Err(resp) = require_csrf(&req) {
        return resp;
    }
    let admin = match require_admin(state, &req) {
        Ok(admin) => admin,
        Err(resp) => return resp,
    };
    let Some(target_id) = req.param("id").map(str::to_string) else {
        return error_response(400, "missing_id", "user id is required", "شناسهٔ کاربر لازم است.");
    };
    if state.store.user_by_id(&target_id).is_none() {
        return error_response(404, "not_found", "no such user", "کاربر یافت نشد.");
    }
    state.store.revoke_user_sessions(&target_id).ok();
    state
        .store
        .audit(&admin.id, "user.sessions_revoked", &target_id, Json::empty_obj())
        .ok();
    Response::json(200, &Json::obj([("revoked", Json::from(true))]))
}

pub fn admin_usage(state: &Arc<AppState>, req: Request) -> Response {
    if let Err(resp) = require_admin(state, &req) {
        return resp;
    }
    let usage_map = state.store.all_usage();
    let mut users = state.store.users();
    users.sort_by(|a, b| a.username.cmp(&b.username));
    let items: Vec<Json> = users
        .iter()
        .map(|user| {
            let usage = usage_map.get(&user.id).cloned().unwrap_or_else(|| state.store.usage_for(&user.id));
            Json::obj([
                ("user_id", Json::from(user.id.clone())),
                ("username", Json::from(user.username.clone())),
                ("display_name", Json::from(user.display_name.clone())),
                ("role", Json::from(user.role.clone())),
                ("active", Json::from(user.active)),
                ("quota", user.quota.to_json()),
                ("usage", usage.to_json()),
                (
                    "over_quota",
                    Json::from(
                        (user.quota.monthly_tokens > 0 && usage.total_tokens() >= user.quota.monthly_tokens)
                            || (user.quota.monthly_requests > 0
                                && usage.requests >= user.quota.monthly_requests),
                    ),
                ),
            ])
        })
        .collect();
    Response::json(200, &Json::obj([("items", Json::Arr(items))]))
        .header("Cache-Control", "no-store")
}

pub fn admin_audit(state: &Arc<AppState>, req: Request) -> Response {
    if let Err(resp) = require_admin(state, &req) {
        return resp;
    }
    let limit = req
        .query_param("limit")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(100)
        .clamp(1, 500);
    let entries = state.store.recent_audit(limit);
    Response::json(200, &Json::obj([("items", Json::Arr(entries))]))
        .header("Cache-Control", "no-store")
}


// ---- memory: corrections the agents learn from ---------------------------

/// Split a memory key into the agent and, when the lesson belongs to a
/// sub-agent, that sub-agent's id.
fn split_memory_key(key: &str) -> (&str, Option<&str>) {
    match key.split_once('/') {
        Some((agent, sub)) => (agent, Some(sub)),
        None => (key, None),
    }
}

/// Shared shape for lesson JSON with the agent's labels attached.
fn lesson_json(_state: &Arc<AppState>, lesson: &lb_store::Lesson, viewer: &User) -> Json {
    let mut value = lesson.to_json();
    let (base, sub_id) = split_memory_key(&lesson.agent);
    if let Some(spec) = catalog::find(base) {
        value.set("agent_id", Json::from(spec.id));
        value.set("label_fa", Json::from(spec.label_fa));
        value.set("label_en", Json::from(spec.label_en));
        value.set("icon", Json::from(spec.icon));
        value.set("accent", Json::from(spec.accent));
        if let Some(sub) = sub_id.and_then(|id| spec.sub_agents.iter().find(|s| s.id == id)) {
            // A sub-agent lesson still belongs to the specialist that owns it,
            // but the card says which part of the team learned it.
            value.set("sub_agent", Json::from(sub.id));
            value.set("label_fa", Json::from(format!("{} › {}", spec.label_fa, sub.label_fa)));
            value.set("label_en", Json::from(format!("{} › {}", spec.label_en, sub.label_en)));
            value.set("icon", Json::from(sub.icon));
        }
    }
    value.set(
        "mine",
        Json::from(lesson.scope == "user" && lesson.owner_id == viewer.id),
    );
    value.set("global", Json::from(lesson.scope == "global"));
    value
}

/// `POST /api/executions/{id}/feedback`
///
/// The user corrects an answer ("next time, quote the notice period"). The
/// correction becomes a lesson for the agent that produced the answer, and that
/// agent receives it on every later run.
pub fn submit_feedback(state: &Arc<AppState>, req: Request) -> Response {
    if let Err(resp) = require_csrf(&req) {
        return resp;
    }
    let user = match require_user(state, &req) {
        Ok(user) => user,
        Err(resp) => return resp,
    };
    let Some(id) = req.param("id").map(str::to_string) else {
        return error_response(400, "missing_id", "execution id is required", "شناسهٔ اجرا لازم است.");
    };
    let record = match state.engine.record(&id) {
        Some(record) if user.is_admin() || record.get_str("owner_id") == user.id => record,
        _ => {
            return error_response(
                404,
                "not_found",
                "no such execution",
                "اجرای مورد نظر یافت نشد.",
            )
        }
    };
    let body = match parse_body(&req) {
        Ok(body) => body,
        Err(resp) => return resp,
    };
    let correction = body.get_str("correction").trim().to_string();
    if correction.chars().count() < 8 {
        return error_response(
            422,
            "correction_too_short",
            "describe the correction in a full sentence",
            "اصلاح را در یک جملهٔ کامل بنویسید.",
        );
    }
    if correction.chars().count() > 2000 {
        return error_response(
            422,
            "correction_too_long",
            "keep the correction under 2000 characters",
            "متن اصلاح باید کمتر از ۲۰۰۰ نویسه باشد.",
        );
    }
    // The agent to teach: the explicit choice, else the run's primary agent.
    let requested_agent = body.get_str("agent").trim().to_string();
    let agent = if requested_agent.is_empty() {
        record
            .get_obj("router")
            .get_str("primary_agent")
            .to_string()
    } else {
        requested_agent
    };
    let agent = if agent.is_empty() {
        record
            .get_obj("workflow")
            .get_arr("children")
            .iter()
            .find(|node| node.get_str("kind") == "agent")
            .map(|node| node.get_str("agent").to_string())
            .unwrap_or_default()
    } else {
        agent
    };
    if agent.is_empty() || catalog::find(&agent).is_none() {
        return error_response(
            422,
            "unknown_agent",
            "choose an agent to teach",
            "ایجنت مورد نظر را انتخاب کنید.",
        );
    }
    if !user.is_admin() && !user.can_use_agent(&agent) {
        return error_response(
            403,
            "agent_not_allowed",
            "this account cannot use that agent",
            "این حساب به ایجنت انتخاب‌شده دسترسی ندارد.",
        );
    }
    // Lessons can be scoped to one sub-agent: a rule about clause mapping should
    // not be pasted into every prompt of the specialist that owns it.
    let requested_sub = body.get_str("sub_agent").trim().to_string();
    if !requested_sub.is_empty() {
        let spec = catalog::find(&agent).expect("agent validated above");
        if !spec.sub_agents.iter().any(|sub| sub.id == requested_sub) {
            return error_response(
                422,
                "unknown_sub_agent",
                "that sub-agent does not belong to the chosen agent",
                "زیرایجنت انتخاب‌شده به این ایجنت تعلق ندارد.",
            );
        }
    }
    let memory_key = if requested_sub.is_empty() {
        agent.clone()
    } else {
        orchestrator::sub_agent_key(&agent, &requested_sub)
    };
    // A correction that also carries the corrected answer is more useful: store
    // it as one lesson, prefixed with the situation it applies to.
    let mut text = String::new();
    if let Some(answer) = body.get("corrected_answer").and_then(|v| v.as_str()) {
        let answer = answer.trim();
        if !answer.is_empty() {
            text.push_str("When this comes up, prefer this wording/answer: ");
            text.push_str(&answer.chars().take(600).collect::<String>());
            text.push(' ');
        }
    }
    text.push_str(&correction);

    match state.store.add_lesson(&memory_key, "user", &user.id, &text, "user") {
        Ok(lesson) => {
            state
                .store
                .audit(
                    &user.id,
                    "memory.learned",
                    &lesson.id,
                    Json::obj([
                        ("agent", Json::from(agent.clone())),
                        ("memory_key", Json::from(memory_key.clone())),
                        ("execution", Json::from(id.clone())),
                    ]),
                )
                .ok();
            Response::json(
                201,
                &Json::obj([
                    ("lesson", lesson_json(state, &lesson, &user)),
                    ("agent", Json::from(agent)),
                    ("memory_key", Json::from(memory_key)),
                ]),
            )
        }
        Err(err) => error_response(
            500,
            "memory_failed",
            format!("could not store the correction: {err}"),
            "ذخیرهٔ اصلاح ممکن نشد.",
        ),
    }
}

/// `GET /api/memory` — the lessons this account's agents will use.
// ---- document library: versioned templates -------------------------------

const TEMPLATE_TEXT_LIMIT: usize = 48000;

fn template_version_json(version: &lb_store::TemplateVersion) -> Json {
    let audit = lb_brain::doctools::audit(&version.text);
    let clauses: Vec<Json> = audit
        .clauses
        .iter()
        .map(|clause| {
            Json::obj([
                ("number", Json::from(clause.number.clone())),
                ("title", Json::from(clause.title.clone())),
            ])
        })
        .collect();
    let missing: Vec<Json> = audit
        .missing
        .iter()
        .map(|item| {
            Json::obj([
                ("fa", Json::from(item.label_fa)),
                ("en", Json::from(item.label_en)),
            ])
        })
        .collect();
    Json::obj([
        ("number", Json::from(version.number as u64)),
        ("note", Json::from(version.note.clone())),
        ("author", Json::from(version.author.clone())),
        ("created_at", Json::from(version.created_at)),
        ("chars", Json::from(audit.chars as u64)),
        ("clauses", Json::from(audit.clauses.len() as u64)),
        ("clause_list", Json::Arr(clauses)),
        ("unnumbered", Json::from(audit.unnumbered as u64)),
        (
            "unnumbered_samples",
            Json::Arr(
                audit
                    .unnumbered_samples
                    .iter()
                    .map(|sample| Json::from(sample.clone()))
                    .collect(),
            ),
        ),
        ("missing", Json::Arr(missing)),
        ("text", Json::from(version.text.clone())),
    ])
}

fn template_detail_json(template: &lb_store::Template) -> Json {
    Json::obj([
        ("id", Json::from(template.id.clone())),
        ("name", Json::from(template.name.clone())),
        ("kind", Json::from(template.kind.clone())),
        ("owner_id", Json::from(template.owner_id.clone())),
        ("created_at", Json::from(template.created_at)),
        ("updated_at", Json::from(template.updated_at)),
        ("applied", Json::from(template.applied)),
        (
            "versions",
            Json::Arr(template.versions.iter().map(template_version_json).collect()),
        ),
    ])
}

/// `GET /api/templates` — the library, with what the parser sees today.
pub fn list_templates(state: &Arc<AppState>, req: Request) -> Response {
    let _user = match require_user(state, &req) {
        Ok(user) => user,
        Err(resp) => return resp,
    };
    let items: Vec<Json> = state
        .store
        .templates()
        .iter()
        .map(|template| {
            let mut summary = template.summary_json();
            let audit = template
                .current()
                .map(|version| lb_brain::doctools::audit(&version.text))
                .unwrap_or_default();
            summary.set("clauses", Json::from(audit.clauses.len() as u64));
            summary.set("unnumbered", Json::from(audit.unnumbered as u64));
            summary.set("missing", Json::from(audit.missing.len() as u64));
            summary
        })
        .collect();
    Response::json(200, &Json::obj([("templates", Json::Arr(items))]))
        .header("Cache-Control", "no-store")
}

/// `GET /api/templates/{id}` — every version; clauses are derived from the text.
pub fn get_template(state: &Arc<AppState>, req: Request) -> Response {
    let _user = match require_user(state, &req) {
        Ok(user) => user,
        Err(resp) => return resp,
    };
    let Some(id) = req.param("id").map(str::to_string) else {
        return error_response(400, "missing_id", "template id is required", "شناسهٔ قالب لازم است.");
    };
    match state.store.template(&id) {
        Some(template) => Response::json(200, &template_detail_json(&template))
            .header("Cache-Control", "no-store"),
        None => error_response(404, "not_found", "no such template", "قالبی با این شناسه نیست."),
    }
}

/// Refuse a revision that has clause-like paragraphs without numbers.
fn unnumbered_gate(audit: &lb_brain::doctools::Audit, allow: bool) -> Option<Response> {
    if audit.unnumbered == 0 || allow {
        return None;
    }
    let samples = audit.unnumbered_samples.join(" | ");
    Some(
        Response::json(
            400,
            &Json::obj([
                ("error", Json::from("unnumbered_clauses")),
                (
                    "message",
                    Json::from(format!(
                        "{} clause-like paragraphs carry no number: {}",
                        audit.unnumbered, samples
                    )),
                ),
                (
                    "message_fa",
                    Json::from(format!(
                        "{} بند بدون شماره در سند هست: {}",
                        audit.unnumbered, samples
                    )),
                ),
                ("unnumbered", Json::from(audit.unnumbered as u64)),
                (
                    "samples",
                    Json::Arr(
                        audit
                            .unnumbered_samples
                            .iter()
                            .map(|sample| Json::from(sample.clone()))
                            .collect(),
                    ),
                ),
            ]),
        )
        .header("Cache-Control", "no-store"),
    )
}

/// `POST /api/templates` — save the first version. `force: true` overrides the
/// unnumbered-clause gate and is written to the audit log.
pub fn create_template(state: &Arc<AppState>, req: Request) -> Response {
    if let Err(resp) = require_csrf(&req) {
        return resp;
    }
    let user = match require_user(state, &req) {
        Ok(user) => user,
        Err(resp) => return resp,
    };
    let body = match parse_body(&req) {
        Ok(body) => body,
        Err(resp) => return resp,
    };
    let name = body.get_str("name").trim().to_string();
    let text = body.get_str("text").trim().to_string();
    if name.is_empty() || text.is_empty() {
        return error_response(
            400,
            "empty_template",
            "a template needs a name and text",
            "قالب باید نام و متن داشته باشد.",
        );
    }
    if name.chars().count() > 120 || text.chars().count() > TEMPLATE_TEXT_LIMIT {
        return error_response(
            400,
            "template_too_large",
            "the name or the text is too long",
            "نام یا متن قالب بیش از حد بلند است.",
        );
    }
    let audit = lb_brain::doctools::audit(&text);
    let allow = body.get("force").and_then(|v| v.as_bool()).unwrap_or(false);
    if let Some(resp) = unnumbered_gate(&audit, allow) {
        return resp;
    }
    let kind = match body.get_str("kind") {
        "en" => "en",
        _ => "fa",
    };
    match state.store.create_template(&name, kind, &user.id, &text, body.get_str("note")) {
        Ok(template) => {
            state
                .store
                .audit(
                    &user.id,
                    "template.create",
                    &template.id,
                    Json::obj([
                        ("name", Json::from(template.name.clone())),
                        ("clauses", Json::from(audit.clauses.len() as u64)),
                        ("forced", Json::from(allow && audit.unnumbered > 0)),
                    ]),
                )
                .ok();
            Response::json(201, &template_detail_json(&template)).header("Cache-Control", "no-store")
        }
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => error_response(
            409,
            "duplicate_name",
            "a template with this name already exists",
            "قالبی با این نام از قبل هست.",
        ),
        Err(_) => error_response(
            400,
            "template_rejected",
            "the template could not be saved",
            "ذخیرهٔ قالب ممکن نشد.",
        ),
    }
}

/// `POST /api/templates/{id}/versions` — save a new immutable revision.
pub fn add_template_version(state: &Arc<AppState>, req: Request) -> Response {
    if let Err(resp) = require_csrf(&req) {
        return resp;
    }
    let user = match require_user(state, &req) {
        Ok(user) => user,
        Err(resp) => return resp,
    };
    let Some(id) = req.param("id").map(str::to_string) else {
        return error_response(400, "missing_id", "template id is required", "شناسهٔ قالب لازم است.");
    };
    let body = match parse_body(&req) {
        Ok(body) => body,
        Err(resp) => return resp,
    };
    let text = body.get_str("text").trim().to_string();
    if text.is_empty() {
        return error_response(400, "empty_text", "the text is empty", "متن خالی است.");
    }
    if text.chars().count() > TEMPLATE_TEXT_LIMIT {
        return error_response(
            400,
            "template_too_large",
            "the text is too long",
            "متن قالب بیش از حد بلند است.",
        );
    }
    let Some(template) = state.store.template(&id) else {
        return error_response(404, "not_found", "no such template", "قالبی با این شناسه نیست.");
    };
    if template.owner_id != user.id && !user.is_admin() {
        return error_response(
            403,
            "not_owner",
            "only the author or an administrator can revise this template",
            "فقط نویسنده یا مدیر می‌تواند قالب را بازبینی کند.",
        );
    }
    let audit = lb_brain::doctools::audit(&text);
    let allow = body.get("force").and_then(|v| v.as_bool()).unwrap_or(false);
    if let Some(resp) = unnumbered_gate(&audit, allow) {
        return resp;
    }
    match state
        .store
        .add_template_version(&id, &text, body.get_str("note"), &user.id)
    {
        Ok(updated) => {
            state
                .store
                .audit(
                    &user.id,
                    "template.version",
                    &id,
                    Json::obj([
                        ("version", Json::from(updated.latest_number() as u64)),
                        ("clauses", Json::from(audit.clauses.len() as u64)),
                        ("forced", Json::from(allow && audit.unnumbered > 0)),
                    ]),
                )
                .ok();
            Response::json(201, &template_detail_json(&updated))
                .header("Cache-Control", "no-store")
        }
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => error_response(
            409,
            "unchanged_version",
            "this text is identical to the current version",
            "این متن با نسخهٔ فعلی یکسان است.",
        ),
        Err(_) => error_response(
            400,
            "template_rejected",
            "the new version could not be saved",
            "ذخیرهٔ نسخهٔ تازه ممکن نشد.",
        ),
    }
}

/// `GET /api/templates/{id}/diff?a=1&b=2` — clause-by-clause comparison.
pub fn template_diff(state: &Arc<AppState>, req: Request) -> Response {
    let _user = match require_user(state, &req) {
        Ok(user) => user,
        Err(resp) => return resp,
    };
    let Some(id) = req.param("id").map(str::to_string) else {
        return error_response(400, "missing_id", "template id is required", "شناسهٔ قالب لازم است.");
    };
    let Some(template) = state.store.template(&id) else {
        return error_response(404, "not_found", "no such template", "قالبی با این شناسه نیست.");
    };
    let latest = template.latest_number();
    let parse = |name: &str, fallback: u32| -> u32 {
        req.query_param(name)
            .and_then(|value| value.parse::<u32>().ok())
            .filter(|number| *number >= 1)
            .unwrap_or(fallback)
    };
    let b = parse("b", latest);
    let a = parse("a", if b > 1 { b - 1 } else { 1 });
    let (Some(before), Some(after)) = (template.version(a), template.version(b)) else {
        return error_response(
            404,
            "no_such_version",
            "one of the versions does not exist",
            "یکی از نسخه‌ها وجود ندارد.",
        );
    };
    let result = lb_brain::doctools::diff(&before.text, &after.text);
    let mut body = result.to_json();
    body.set("template_id", Json::from(template.id.clone()));
    body.set("name", Json::from(template.name.clone()));
    body.set("from", Json::from(a as u64));
    body.set("to", Json::from(b as u64));
    Response::json(200, &body).header("Cache-Control", "no-store")
}

/// `DELETE /api/templates/{id}` — the author or an administrator.
pub fn delete_template(state: &Arc<AppState>, req: Request) -> Response {
    if let Err(resp) = require_csrf(&req) {
        return resp;
    }
    let user = match require_user(state, &req) {
        Ok(user) => user,
        Err(resp) => return resp,
    };
    let Some(id) = req.param("id").map(str::to_string) else {
        return error_response(400, "missing_id", "template id is required", "شناسهٔ قالب لازم است.");
    };
    let Some(template) = state.store.template(&id) else {
        return error_response(404, "not_found", "no such template", "قالبی با این شناسه نیست.");
    };
    if template.owner_id != user.id && !user.is_admin() {
        return error_response(
            403,
            "not_owner",
            "only the author or an administrator can delete this template",
            "فقط نویسنده یا مدیر می‌تواند قالب را حذف کند.",
        );
    }
    state.store.delete_template(&id);
    state
        .store
        .audit(
            &user.id,
            "template.delete",
            &id,
            Json::obj([("name", Json::from(template.name.clone()))]),
        )
        .ok();
    Response::json(200, &Json::obj([("deleted", Json::from(true))]))
}

pub fn list_memory(state: &Arc<AppState>, req: Request) -> Response {
    let user = match require_user(state, &req) {
        Ok(user) => user,
        Err(resp) => return resp,
    };
    let items: Vec<Json> = state
        .store
        .lessons_visible_to(&user.id)
        .iter()
        // Never show the rules of an agent this account cannot use.
        .filter(|lesson| user.is_admin() || user.can_use_agent(split_memory_key(&lesson.agent).0))
        .map(|lesson| lesson_json(state, lesson, &user))
        .collect();
    Response::json(200, &Json::obj([("items", Json::Arr(items))]))
        .header("Cache-Control", "no-store")
}

/// `DELETE /api/memory/{id}` — forget a lesson you wrote.
pub fn delete_memory(state: &Arc<AppState>, req: Request) -> Response {
    if let Err(resp) = require_csrf(&req) {
        return resp;
    }
    let user = match require_user(state, &req) {
        Ok(user) => user,
        Err(resp) => return resp,
    };
    let Some(id) = req.param("id").map(str::to_string) else {
        return error_response(400, "missing_id", "lesson id is required", "شناسهٔ درس لازم است.");
    };
    let Some(lesson) = state.store.lesson(&id) else {
        return error_response(404, "not_found", "no such lesson", "درسی با این شناسه نیست.");
    };
    let mine = lesson.scope == "user" && lesson.owner_id == user.id;
    if !mine && !user.is_admin() {
        return error_response(
            403,
            "forbidden",
            "only the author or an administrator can delete a lesson",
            "فقط نویسنده یا مدیر می‌تواند درس را حذف کند.",
        );
    }
    state.store.delete_lesson(&id);
    state
        .store
        .audit(&user.id, "memory.deleted", &id, Json::obj([("agent", Json::from(lesson.agent.clone()))]))
        .ok();
    Response::json(200, &Json::obj([("deleted", Json::from(true))]))
}

/// `GET /api/admin/memory` — everything the desk has learned.
pub fn admin_memory(state: &Arc<AppState>, req: Request) -> Response {
    let admin = match require_admin(state, &req) {
        Ok(user) => user,
        Err(resp) => return resp,
    };
    let wanted = req.query_param("status").unwrap_or_default();
    let mut lessons = state.store.all_lessons();
    if wanted == "proposed" || wanted == "active" {
        lessons.retain(|lesson| lesson.status == wanted);
    }
    let owners: std::collections::HashMap<String, String> = state
        .store
        .users()
        .into_iter()
        .map(|u| (u.id, u.display_name))
        .collect();
    let items: Vec<Json> = lessons
        .iter()
        .map(|lesson| {
            let mut value = lesson_json(state, lesson, &admin);
            value.set(
                "owner_name",
                Json::from(
                    owners
                        .get(&lesson.owner_id)
                        .cloned()
                        .unwrap_or_else(|| if lesson.is_global() { "house rule".to_string() } else { String::new() }),
                ),
            );
            value
        })
        .collect();
    Response::json(200, &Json::obj([("items", Json::Arr(items))]))
        .header("Cache-Control", "no-store")
}

/// `POST /api/admin/memory` — write a house rule for every account.
pub fn admin_create_memory(state: &Arc<AppState>, req: Request) -> Response {
    if let Err(resp) = require_csrf(&req) {
        return resp;
    }
    let admin = match require_admin(state, &req) {
        Ok(user) => user,
        Err(resp) => return resp,
    };
    let body = match parse_body(&req) {
        Ok(body) => body,
        Err(resp) => return resp,
    };
    let agent = body.get_str("agent").trim().to_string();
    if catalog::find(&agent).is_none() {
        return error_response(422, "unknown_agent", "unknown agent", "ایجنت ناشناخته است.");
    }
    let text = body.get_str("text").trim().to_string();
    if text.chars().count() < 8 {
        return error_response(
            422,
            "text_too_short",
            "write the rule as a full sentence",
            "قاعده را در یک جملهٔ کامل بنویسید.",
        );
    }
    let scope = if body.get_str("scope") == "user" { "user" } else { "global" };
    match state.store.add_lesson(&agent, scope, &admin.id, &text, "admin") {
        Ok(lesson) => {
            state
                .store
                .audit(&admin.id, "memory.house_rule", &lesson.id, Json::obj([("agent", Json::from(agent))]))
                .ok();
            Response::json(201, &Json::obj([("lesson", lesson_json(state, &lesson, &admin))]))
        }
        Err(err) => error_response(
            500,
            "memory_failed",
            format!("could not store the rule: {err}"),
            "ذخیرهٔ قاعده ممکن نشد.",
        ),
    }
}

/// `PATCH /api/admin/memory/{id}` — edit, promote to a house rule, or retire.
pub fn admin_update_memory(state: &Arc<AppState>, req: Request) -> Response {
    if let Err(resp) = require_csrf(&req) {
        return resp;
    }
    let admin = match require_admin(state, &req) {
        Ok(user) => user,
        Err(resp) => return resp,
    };
    let Some(id) = req.param("id").map(str::to_string) else {
        return error_response(400, "missing_id", "lesson id is required", "شناسهٔ درس لازم است.");
    };
    let body = match parse_body(&req) {
        Ok(body) => body,
        Err(resp) => return resp,
    };
    let text = body.get("text").and_then(|v| v.as_str()).map(str::to_string);
    let scope = body.get("scope").and_then(|v| v.as_str()).map(str::to_string);
    let active = body.get("active").and_then(|v| v.as_bool());
    // Approving an auto-drafted rule is a status change, not an edit.
    let status = body.get("status").and_then(|v| v.as_str()).map(str::to_string);
    if let Some(status) = status.as_deref() {
        if !matches!(status, "active" | "proposed") {
            return error_response(
                422,
                "unknown_status",
                "status must be active or proposed",
                "وضعیت باید active یا proposed باشد.",
            );
        }
    }
    match state.store.update_lesson(&id, text, scope, active) {
        Some(lesson) => {
            let lesson = match status {
                Some(status) => state.store.set_lesson_status(&id, &status).unwrap_or(lesson),
                None => lesson,
            };
            state
                .store
                .audit(
                    &admin.id,
                    if lesson.is_proposed() { "memory.proposed" } else { "memory.updated" },
                    &id,
                    Json::obj([
                        ("agent", Json::from(lesson.agent.clone())),
                        ("status", Json::from(lesson.status.clone())),
                    ]),
                )
                .ok();
            Response::json(200, &Json::obj([("lesson", lesson_json(state, &lesson, &admin))]))
        }
        None => error_response(404, "not_found", "no such lesson", "درسی با این شناسه نیست."),
    }
}

pub fn admin_delete_memory(state: &Arc<AppState>, req: Request) -> Response {
    delete_memory(state, req)
}

/// Used by the binary at startup for the bootstrap administrator.
pub fn create_bootstrap_admin(
    state: &Arc<AppState>,
    username: &str,
    password: &str,
    force_change: bool,
) -> Result<User, String> {
    let username = username.trim().to_ascii_lowercase();
    if !valid_username(&username) {
        return Err("LB_ADMIN_USERNAME must be 3–32 characters (letters, digits, . _ -)".into());
    }
    if let Some((message, _)) = state.policy.check(&username, password) {
        return Err(format!("LB_ADMIN_PASSWORD is too weak: {message}"));
    }
    let now = lb_store::now();
    let user = User {
        id: lb_crypto::random_id("usr"),
        username,
        display_name: "Administrator".to_string(),
        role: "admin".to_string(),
        password_hash: auth::make_password_hash(password, state.auth.pbkdf2_iterations),
        must_change_password: force_change,
        agents: catalog::all().iter().map(|a| a.id.to_string()).collect(),
        quota: Quota { monthly_tokens: 0, monthly_requests: 0 },
        active: true,
        created_at: now,
        updated_at: now,
        last_login_at: 0,
        password_changed_at: 0,
    };
    state
        .store
        .insert_user(&user)
        .map_err(|e| format!("could not create the administrator: {e}"))?;
    state
        .store
        .audit("system", "user.bootstrap_admin", &user.id, Json::obj([("username", Json::from(user.username.clone()))]))
        .ok();
    Ok(user)
}
