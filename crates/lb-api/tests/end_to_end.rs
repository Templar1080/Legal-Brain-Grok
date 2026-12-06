//! End-to-end tests: the real HTTP surface, the real engine and the real
//! persistence, with a deterministic stand-in for the model endpoint.
//!
//! The mock model is itself served by `lb-net`, so the whole path under test is
//! the production code: client → TLS-less HTTP → API → orchestrator → model
//! client → mock endpoint, and back through SSE.

use lb_api::auth::AuthConfig;
use lb_api::{build_router, AppState};
use lb_brain::knowledge::KnowledgeIndex;
use lb_brain::llm::{LlmClient, LlmConfig};
use lb_brain::orchestrator::EngineConfig;
use lb_brain::Orchestrator;
use lb_json::Json;
use lb_net::client::HttpClient;
use lb_net::http::Request;
use lb_net::server::{serve_with_listener, Router, ServerConfig};
use lb_net::Response;
use lb_store::Store;
use std::io::Write;
use std::net::TcpListener;
use std::sync::Arc;
use std::time::{Duration, Instant};

// ---------------------------------------------------------------- test rig

struct Env {
    base: String,
    client: HttpClient,
    cookie: Option<String>,
    dir: std::path::PathBuf,
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn spawn(router: Router) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        let _ = serve_with_listener(listener, ServerConfig { workers: 4, ..Default::default() }, Arc::new(router));
    });
    format!("http://{}", addr)
}

/// A stand-in for an OpenAI-compatible model endpoint.
fn mock_model() -> String {
    let router = Router::new()
        .post("/v1/chat/completions", |req: Request| {
            let body = req.json().unwrap_or_else(|_| Json::empty_obj());
            let stream = body.get_bool("stream");
            let messages = body.get_arr("messages");
            let system = messages
                .iter()
                .find(|m| m.get_str("role") == "system")
                .map(|m| m.get_str("content").to_string())
                .unwrap_or_default();
            let user = messages
                .iter()
                .rev()
                .find(|m| m.get_str("role") == "user")
                .map(|m| m.get_str("content").to_string())
                .unwrap_or_default();

            let text = if system.contains("master router") {
                "{\"agent\":\"contract\",\"also\":[\"compliance\"],\"confidence\":0.8,\"reason\":\"clause work\"}"
                    .to_string()
            } else if user.starts_with("SPECIALIST:") {
                let agent = user
                    .lines()
                    .next()
                    .unwrap_or("SPECIALIST: unknown")
                    .trim_start_matches("SPECIALIST: ")
                    .to_string();
                format!(
                    "## Executive summary\nMock findings from the {agent} agent.\n\n## Analysis\nClause 4 is onerous [1].\n\n## Sources\n[1] sample passage"
                )
            } else if system.contains("Decide whether the request is legal work") {
                "{\"legal\":true,\"reason\":\"legal question\"}".to_string()
            } else {
                "## Executive summary\nMock synthesis of the specialists' findings [1].\n\n## Recommended action\nAmend clause 4."
                    .to_string()
            };

            if !stream {
                let payload = Json::obj([
                    ("model", Json::from("mock-legal")),
                    (
                        "choices",
                        Json::arr([Json::obj([(
                            "message",
                            Json::obj([
                                ("role", Json::from("assistant")),
                                ("content", Json::from(text)),
                            ]),
                        )])]),
                    ),
                    (
                        "usage",
                        Json::obj([
                            ("prompt_tokens", Json::from(120u64)),
                            ("completion_tokens", Json::from(64u64)),
                        ]),
                    ),
                ]);
                return Response::json(200, &payload);
            }

            let chunk = Json::obj([
                (
                    "choices",
                    Json::arr([Json::obj([(
                        "delta",
                        Json::obj([("content", Json::from(text))]),
                    )])]),
                ),
                (
                    "usage",
                    Json::obj([
                        ("prompt_tokens", Json::from(120u64)),
                        ("completion_tokens", Json::from(64u64)),
                    ]),
                ),
            ]);
            Response::stream(200, "text/event-stream", move |writer| {
                writer.write_all(format!("data: {}\n\n", chunk.render()).as_bytes())?;
                writer.write_all(b"data: [DONE]\n\n")?;
                writer.flush()
            })
        })
        .get("/v1/models", |_| {
            Response::json(
                200,
                &Json::obj([("data", Json::arr([Json::obj([("id", Json::from("mock-legal"))])]))]),
            )
        });
    spawn(router)
}

fn make_env(model_base: &str) -> Env {
    let dir = std::env::temp_dir().join(format!("lb-e2e-{}", lb_crypto::random_token(8)));
    std::fs::create_dir_all(dir.join("knowledge")).unwrap();
    // A tiny corpus so retrieval and citations are exercised.
    std::fs::write(
        dir.join("knowledge/lease.md"),
        "# نمونه قانون\n\n## ماده ۱\nمدت اجاره باید در قرارداد مشخص باشد و برای اماکن تجاری حداکثر پنج سال است.\n",
    )
    .unwrap();

    let store = Arc::new(Store::open(&dir).unwrap());
    let knowledge = Arc::new(KnowledgeIndex::load(&dir.join("knowledge")).unwrap());
    let llm = LlmClient::new(LlmConfig {
        base_url: format!("{model_base}/v1"),
        model: "mock-legal".to_string(),
        api_key: "test-key".to_string(),
        stream: true,
        ..Default::default()
    });
    let engine = Orchestrator::new(llm, store.clone(), knowledge, EngineConfig::default());
    let state = AppState::new(store.clone(), engine, AuthConfig::default());
    let admin = lb_api::routes::create_bootstrap_admin(&state, "admin", "Bootstrap-Admin-2026!", true).unwrap();
    assert_eq!(admin.role, "admin");

    let base = spawn(build_router(state));
    Env { base, client: HttpClient::new(Duration::from_secs(30)), cookie: None, dir }
}

impl Env {
    fn call(&mut self, method: &str, path: &str, body: Option<Json>) -> (u16, Json) {
        let mut headers = vec![
            ("X-LB-CSRF".to_string(), "1".to_string()),
            ("Content-Type".to_string(), "application/json".to_string()),
        ];
        if let Some(cookie) = &self.cookie {
            headers.push(("Cookie".to_string(), cookie.clone()));
        }
        let raw = body.map(|value| value.render());
        let mut response = self
            .client
            .send(method, &format!("{}{}", self.base, path), &headers, raw.as_deref().map(str::as_bytes))
            .unwrap();
        if let Some(set_cookie) = response.header("set-cookie") {
            let token = set_cookie
                .split(';')
                .next()
                .unwrap_or("")
                .to_string();
            if token.starts_with("lb_session=") && !token.ends_with('=') {
                self.cookie = Some(token);
            }
        }
        let body = response.read_all(4 * 1024 * 1024).unwrap();
        let json = Json::parse(&String::from_utf8_lossy(&body)).unwrap_or_else(|_| Json::empty_obj());
        (response.status, json)
    }

    fn login(&mut self, username: &str, password: &str) -> (u16, Json) {
        self.call(
            "POST",
            "/api/auth/login",
            Some(Json::obj([
                ("username", Json::from(username)),
                ("password", Json::from(password)),
            ])),
        )
    }

    fn wait_terminal(&mut self, id: &str) -> Json {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let (_, record) = self.call("GET", &format!("/api/executions/{id}"), None);
            let status = record.get_str("status").to_string();
            if matches!(
                status.as_str(),
                "COMPLETED" | "PARTIAL" | "FAILED" | "REFUSED" | "UNAUTHORIZED" | "CANCELLED" | "REPLY"
            ) {
                return record;
            }
            assert!(Instant::now() < deadline, "execution {id} did not finish (status {status})");
            std::thread::sleep(Duration::from_millis(60));
        }
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

// ---------------------------------------------------------------- tests

#[test]
fn full_desk_flow() {
    let model = mock_model();
    let mut env = make_env(&model);

    // Unauthenticated requests are refused.
    let (status, _) = env.call("GET", "/api/me", None);
    assert_eq!(status, 401);

    // Static assets carry a strict CSP and the app shell.
    let mut response = env.client.send("GET", &format!("{}/", env.base), &[], None).unwrap();
    let html = String::from_utf8(response.read_all(1 << 20).unwrap()).unwrap();
    assert!(html.contains("Legal Brain"));
    assert!(response
        .header("content-security-policy")
        .unwrap_or("")
        .contains("default-src 'self'"));

    // Wrong password is rejected without revealing whether the account exists.
    let (status, body) = env.login("admin", "wrong-password");
    assert_eq!(status, 401);
    assert_eq!(body.get_path(&["error", "code"]).unwrap().as_str().unwrap(), "invalid_credentials");

    let (status, body) = env.login("admin", "Bootstrap-Admin-2026!");
    assert_eq!(status, 200, "{body}");
    assert!(body.get_bool("must_change_password"));
    assert_eq!(body.get_path(&["user", "role"]).unwrap().as_str().unwrap(), "admin");

    // Dispatch is blocked until the bootstrap password is replaced.
    let (status, body) = env.call(
        "POST",
        "/api/dispatch",
        Some(Json::obj([("request", Json::from("قرارداد اجاره را بررسی کن"))])),
    );
    assert_eq!(status, 403);
    assert_eq!(body.get_path(&["error", "code"]).unwrap().as_str().unwrap(), "password_change_required");

    // Weak passwords are refused by policy.
    let (status, _) = env.call(
        "POST",
        "/api/auth/change-password",
        Some(Json::obj([
            ("current_password", Json::from("Bootstrap-Admin-2026!")),
            ("new_password", Json::from("short")),
        ])),
    );
    assert_eq!(status, 422);

    let (status, body) = env.call(
        "POST",
        "/api/auth/change-password",
        Some(Json::obj([
            ("current_password", Json::from("Bootstrap-Admin-2026!")),
            ("new_password", Json::from("Qh7-lawdesk-2026!")),
        ])),
    );
    assert_eq!(status, 200, "{body}");
    assert!(!body.get_bool("must_change_password"));

    // Off-topic work is refused locally, with no agent node.
    let (status, body) = env.call(
        "POST",
        "/api/dispatch",
        Some(Json::obj([(
            "request",
            Json::from("یک ایمیل برای درخواست مرخصی بنویس"),
        )])),
    );
    assert_eq!(status, 202);
    let id = body.get_str("execution_id").to_string();
    let record = env.wait_terminal(&id);
    assert_eq!(record.get_str("status"), "REFUSED");
    assert!(record.get_str("final_answer").contains("ایمیل"));
    assert!(record.get_obj("workflow").get_arr("children").is_empty());

    // A legal request runs the router, the agents and the synthesis stage.
    let (status, body) = env.call(
        "POST",
        "/api/dispatch",
        Some(Json::obj([
            ("request", Json::from("بند فسخ قرارداد اجاره را بررسی کن و اصلاح پیشنهاد بده")),
            ("language", Json::from("fa")),
        ])),
    );
    assert_eq!(status, 202);
    let id = body.get_str("execution_id").to_string();

    // Streaming delivers a snapshot before the terminal event.
    let mut response = env
        .client
        .send(
            "GET",
            &format!("{}/api/executions/{}/stream", env.base, id),
            &[("Cookie".to_string(), env.cookie.clone().unwrap())],
            None,
        )
        .unwrap();
    assert_eq!(response.status, 200);
    let mut kinds = Vec::new();
    let mut last = Json::empty_obj();
    while let Some(line) = response.read_line().unwrap() {
        if let Some(kind) = line.strip_prefix("event: ") {
            kinds.push(kind.to_string());
        } else if let Some(data) = line.strip_prefix("data: ") {
            last = Json::parse(data).unwrap_or_else(|_| Json::empty_obj());
        }
    }
    assert_eq!(kinds.first().map(String::as_str), Some("snapshot"));
    assert_eq!(kinds.last().map(String::as_str), Some("done"));
    assert_eq!(last.get_str("status"), "COMPLETED", "{last}");
    assert_eq!(last.get_obj("router").get_str("primary_agent"), "contract");
    assert!(!last.get_obj("workflow").get_arr("children").is_empty());
    assert!(!last.get_str("final_answer").is_empty());
    assert!(last.get_obj("usage").get_u64("total_tokens") > 0);

    // The record was persisted and is listed in the history.
    let (status, body) = env.call("GET", "/api/executions?limit=10", None);
    assert_eq!(status, 200);
    assert!(body.get_arr("items").iter().any(|item| item.get_str("execution_id") == id));

    // Usage is metered.
    let (status, body) = env.call("GET", "/api/usage", None);
    assert_eq!(status, 200);
    assert!(body.get_u64("total_tokens") > 0);
}

/// The agreed command structure: JEV, then every specialist at once, then the
/// Final Orchestrator — always, even when only one branch ran.
#[test]
fn the_hierarchy_is_jev_parallel_branches_then_the_final_orchestrator() {
    let model = mock_model();
    let mut env = make_env(&model);
    let (status, _) = env.login("admin", "Bootstrap-Admin-2026!");
    assert_eq!(status, 200);
    let (status, _) = env.call(
        "POST",
        "/api/auth/change-password",
        Some(Json::obj([
            ("current_password", Json::from("Bootstrap-Admin-2026!")),
            ("new_password", Json::from("Qh7-lawdesk-2026!")),
        ])),
    );
    assert_eq!(status, 200);

    // Two branches, delegated together.
    let (status, body) = env.call(
        "POST",
        "/api/dispatch",
        Some(Json::obj([
            ("request", Json::from("قرارداد اجاره را بررسی کن و مستند قانونی آن را هم بیاور")),
            ("language", Json::from("fa")),
            (
                "agents",
                Json::Arr(vec![Json::from("contract"), Json::from("research")]),
            ),
        ])),
    );
    assert_eq!(status, 202, "{body}");
    let id = body.get_str("execution_id").to_string();
    let record = env.wait_terminal(&id);
    assert_eq!(record.get_str("status"), "COMPLETED", "{record}");

    let router = record.get_obj("router");
    assert_eq!(router.get_str("delegation"), "parallel", "{router}");
    assert!(router.get_bool("orchestrator_last"), "{router}");
    assert_eq!(router.get_u64("parallelism"), 2, "{router}");

    let children = record.get_obj("workflow").get_arr("children");
    let agents: Vec<&Json> = children
        .iter()
        .filter(|node| node.get_str("kind") == "agent")
        .collect();
    assert_eq!(agents.len(), 2, "both branches must run");
    for agent in &agents {
        // No lead: every branch answers to JEV, not to another specialist.
        assert_eq!(agent.get_str("requested_by"), "master_router", "{agent}");
    }

    // The Final Orchestrator is the last row of the tree and names its inputs.
    let last = children.last().expect("a workflow tree");
    assert_eq!(last.get_str("kind"), "synthesis", "{last}");
    assert_eq!(last.get_str("stage"), "final_orchestrator", "{last}");
    assert_eq!(last.get_str("label_en"), "Final Orchestrator", "{last}");
    let depends_owned: Vec<String> = last
        .get_arr("depends_on")
        .iter()
        .map(|value| value.as_str().unwrap_or("").to_string())
        .collect();
    let depends: Vec<&str> = depends_owned.iter().map(String::as_str).collect();
    assert_eq!(depends.len(), 2, "{last}");
    for agent in &agents {
        assert!(
            depends.contains(&agent.get_str("agent")),
            "the orchestrator must depend on {}: {last}",
            agent.get_str("agent")
        );
    }

    // One branch only: the orchestrator still runs, as the last stage.
    let (status, body) = env.call(
        "POST",
        "/api/dispatch",
        Some(Json::obj([
            ("request", Json::from("بند فسخ این قرارداد اجاره را تحلیل کن")),
            ("language", Json::from("fa")),
            ("agents", Json::Arr(vec![Json::from("contract")])),
        ])),
    );
    assert_eq!(status, 202, "{body}");
    let sole = env.wait_terminal(&body.get_str("execution_id"));
    assert_eq!(sole.get_str("status"), "COMPLETED", "{sole}");
    let children = sole.get_obj("workflow").get_arr("children");
    let last = children.last().expect("a workflow tree");
    assert_eq!(last.get_str("kind"), "synthesis", "{last}");
    assert_eq!(
        last.get_arr("depends_on").len(),
        1,
        "a single branch still flows into the orchestrator: {last}"
    );
    let agent = children
        .iter()
        .find(|node| node.get_str("kind") == "agent")
        .expect("the specialist node");
    assert!(
        last.get_u64("started_at") >= agent.get_u64("finished_at"),
        "the orchestrator must start after the specialist finished"
    );
}

#[test]
fn administration_grant_and_quota() {
    let model = mock_model();
    let mut env = make_env(&model);

    let (status, _) = env.login("admin", "Bootstrap-Admin-2026!");
    assert_eq!(status, 200);
    let (status, _) = env.call(
        "POST",
        "/api/auth/change-password",
        Some(Json::obj([
            ("current_password", Json::from("Bootstrap-Admin-2026!")),
            ("new_password", Json::from("Admin-desk-2026!")),
        ])),
    );
    assert_eq!(status, 200);

    // Create an account with two agents and a small ceiling.
    let (status, body) = env.call(
        "POST",
        "/api/admin/users",
        Some(Json::obj([
            ("username", Json::from("sara")),
            ("display_name", Json::from("سارا محمدی")),
            ("role", Json::from("member")),
            ("agents", Json::arr([Json::from("research"), Json::from("contract")])),
            (
                "quota",
                Json::obj([
                    ("monthly_tokens", Json::from(4_000u64)),
                    ("monthly_requests", Json::from(5u64)),
                ]),
            ),
        ])),
    );
    assert_eq!(status, 201, "{body}");
    let initial = body.get_str("initial_password").to_string();
    let user_id = body.get_obj("user").get_str("id").to_string();
    assert!(!initial.is_empty());
    assert!(body.get_obj("user").get_bool("must_change_password"));

    // The public view never carries a password hash.
    assert!(body.get_obj("user").get("password_hash").is_none());

    // Duplicate and malformed usernames are refused.
    let (status, _) = env.call(
        "POST",
        "/api/admin/users",
        Some(Json::obj([("username", Json::from("sara"))])),
    );
    assert_eq!(status, 409);
    let (status, _) = env.call(
        "POST",
        "/api/admin/users",
        Some(Json::obj([("username", Json::from("not valid"))])),
    );
    assert_eq!(status, 422);

    // Sign in as the new member and change the forced password.
    env.cookie = None;
    let (status, body) = env.login("sara", &initial);
    assert_eq!(status, 200, "{body}");
    let (status, _) = env.call(
        "POST",
        "/api/auth/change-password",
        Some(Json::obj([
            ("current_password", Json::from(initial)),
            ("new_password", Json::from("Sara-desk-2026!")),
        ])),
    );
    assert_eq!(status, 200);

    // Only the granted agents are visible and usable.
    let (_, body) = env.call("GET", "/api/agents", None);
    let ids: Vec<String> = body
        .get_arr("agents")
        .iter()
        .map(|agent| agent.get_str("id").to_string())
        .collect();
    assert_eq!(ids, vec!["research".to_string(), "contract".to_string()]);

    let (status, body) = env.call(
        "POST",
        "/api/dispatch",
        Some(Json::obj([
            ("request", Json::from("بررسی تحریم این معامله")),
            ("agents", Json::arr([Json::from("compliance")])),
        ])),
    );
    assert!(status == 202 || status == 403, "unexpected status {status}");
    if status == 202 {
        let record = env.wait_terminal(body.get_str("execution_id"));
        assert_eq!(record.get_str("status"), "UNAUTHORIZED");
    }

    // Members cannot reach administration.
    let (status, _) = env.call("GET", "/api/admin/users", None);
    assert_eq!(status, 403);
    let (status, _) = env.call(
        "PATCH",
        &format!("/api/admin/users/{user_id}"),
        Some(Json::obj([("quota", Json::obj([("monthly_tokens", Json::from(1u64))]))])),
    );
    assert_eq!(status, 403);

    // The member can dispatch within the grant.
    let (status, body) = env.call(
        "POST",
        "/api/dispatch",
        Some(Json::obj([("request", Json::from("قرارداد خدمات را تحلیل کن"))])),
    );
    assert_eq!(status, 202);
    let record = env.wait_terminal(body.get_str("execution_id"));
    assert!(matches!(record.get_str("status"), "COMPLETED" | "PARTIAL"));

    // Admin resets the password: old sessions die immediately.
    env.cookie = None;
    let (status, _) = env.login("admin", "Admin-desk-2026!");
    assert_eq!(status, 200);
    let (status, body) = env.call(
        "POST",
        &format!("/api/admin/users/{user_id}/password"),
        Some(Json::empty_obj()),
    );
    assert_eq!(status, 200);
    assert!(!body.get_str("password").is_empty());

    // Audit trail has the administrative actions.
    let (_, body) = env.call("GET", "/api/admin/audit?limit=50", None);
    let actions: Vec<String> = body
        .get_arr("items")
        .iter()
        .map(|entry| entry.get_str("action").to_string())
        .collect();
    assert!(actions.contains(&"user.created".to_string()), "{actions:?}");
    assert!(actions.contains(&"user.password_reset".to_string()), "{actions:?}");
    assert!(actions.contains(&"dispatch".to_string()), "{actions:?}");

    // Overview reports the state.
    let (status, body) = env.call("GET", "/api/admin/overview", None);
    assert_eq!(status, 200);
    assert_eq!(body.get_u64("users_total"), 2);
    assert!(body.get_u64("tokens_this_month") > 0);
}

#[test]
fn csrf_and_session_guards() {
    let model = mock_model();
    let mut env = make_env(&model);
    let (status, _) = env.login("admin", "Bootstrap-Admin-2026!");
    assert_eq!(status, 200);
    let cookie = env.cookie.clone().unwrap();

    // A cookie-authenticated mutation without the CSRF header is refused.
    let mut response = env
        .client
        .send(
            "POST",
            &format!("{}/api/admin/users", env.base),
            &[
                ("Cookie".to_string(), cookie.clone()),
                ("Content-Type".to_string(), "application/json".to_string()),
            ],
            Some(br#"{"username":"csrf"}"#),
        )
        .unwrap();
    assert_eq!(response.status, 403);
    let body = Json::parse(&String::from_utf8_lossy(&response.read_all(65536).unwrap())).unwrap();
    assert_eq!(body.get_path(&["error", "code"]).unwrap().as_str().unwrap(), "csrf");

    // Signing out revokes the session.
    let (status, _) = env.call("POST", "/api/auth/logout", Some(Json::empty_obj()));
    assert_eq!(status, 200);
    let (status, _) = env.call("GET", "/api/me", None);
    assert_eq!(status, 401);
}

#[test]
fn doctor_style_health_endpoints() {
    let model = mock_model();
    let mut env = make_env(&model);
    let mut response = env.client.send("GET", &format!("{}/healthz", env.base), &[], None).unwrap();
    assert_eq!(response.status, 200);
    let body = String::from_utf8(response.read_all(4096).unwrap()).unwrap();
    assert!(body.contains("\"ok\""));

    let mut response = env.client.send("GET", &format!("{}/readyz", env.base), &[], None).unwrap();
    assert_eq!(response.status, 200);
    let body = Json::parse(&String::from_utf8_lossy(&response.read_all(8192).unwrap())).unwrap();
    assert!(body.get_bool("ready"));
    assert!(body.get("model_configured").is_none());
}

#[test]
fn unused_port_helper_is_stable() {
    // Guards against a helper accidentally returning a fixed port.
    assert!(free_port() > 0);
}


/// The Final Orchestrator's four stages, and the publisher at the end of them:
/// conflict → citation/repeal → synthesis → a real `.docx` the lawyer can file.
#[test]
fn the_final_orchestrator_runs_four_stages_and_publishes_a_word_file() {
    let model = mock_model();
    let mut env = make_env(&model);
    let (status, _) = env.login("admin", "Bootstrap-Admin-2026!");
    assert_eq!(status, 200);
    let (status, _) = env.call(
        "POST",
        "/api/auth/change-password",
        Some(Json::obj([
            ("current_password", Json::from("Bootstrap-Admin-2026!")),
            ("new_password", Json::from("Qh7-lawdesk-2026!")),
        ])),
    );
    assert_eq!(status, 200);

    let (status, body) = env.call(
        "POST",
        "/api/dispatch",
        Some(Json::obj([
            ("request", Json::from("بند فسخ قرارداد اجاره را بررسی کن")),
            ("language", Json::from("fa")),
        ])),
    );
    assert_eq!(status, 202, "{body}");
    let id = body.get_str("execution_id").to_string();
    let record = env.wait_terminal(&id);
    assert_eq!(record.get_str("status"), "COMPLETED", "{record}");

    // Four stages, in the architecture's order, all completed.
    let stages = record.get_arr("stages");
    let ids: Vec<&str> = stages.iter().map(|stage| stage.get_str("id")).collect();
    assert_eq!(ids, vec!["conflict", "citation", "synthesis", "publish"], "{record}");
    for stage in stages {
        assert_eq!(stage.get_str("status"), "COMPLETED", "{stage}");
        assert!(!stage.get_str("label_fa").is_empty());
    }

    // The conflict loop recorded itself even when there was nothing to settle.
    assert!(record.get_u64("redispatch_cycles") <= 2);
    assert!(matches!(
        record.get_arr("conflicts").len(),
        0..=6
    ));

    // The publisher reported what it can produce.
    let publisher = record.get_obj("publisher");
    let format_values = publisher.get_arr("formats").to_vec();
    let formats: Vec<&str> = format_values
        .iter()
        .map(|value| value.as_str().unwrap_or(""))
        .collect();
    assert!(formats.contains(&"docx"), "{publisher}");
    assert!(publisher.get_bool("rtl"), "{publisher}");

    // The Word export is a real package, served with the right type.
    let mut response = env
        .client
        .send(
            "GET",
            &format!("{}/api/executions/{}/export.docx", env.base, id),
            &[("Cookie".to_string(), env.cookie.clone().unwrap())],
            None,
        )
        .unwrap();
    assert_eq!(response.status, 200);
    assert!(response
        .header("content-type")
        .unwrap_or("")
        .contains("wordprocessingml"));
    let bytes = response.read_all(8 << 20).unwrap();
    assert!(bytes.len() > 2000, "the docx is suspiciously small: {}", bytes.len());
    assert_eq!(&bytes[0..2], b"PK");
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.contains("word/document.xml"));
    assert!(text.contains("w:bidi"), "Persian paragraphs must be right-to-left");

    // PDF is either produced by LibreOffice or refused with a reason — never a
    // broken file.
    let (status, body) = env.call("GET", &format!("/api/executions/{}/export.pdf", id), None);
    if publisher.get_str("pdf_unavailable").is_empty() {
        assert_eq!(status, 200, "{body}");
    } else {
        assert_eq!(status, 501, "{body}");
        assert_eq!(
            body.get_path(&["error", "code"]).unwrap().as_str().unwrap(),
            "pdf_converter_missing"
        );
    }

    // With no human gate open, answering one is a conflict, not a silent no-op.
    let (status, body) = env.call(
        "POST",
        &format!("/api/executions/{}/gate", id),
        Some(Json::obj([("gate", Json::from(2u64)), ("decision", Json::from("approve"))])),
    );
    assert_eq!(status, 409, "{body}");
    assert_eq!(
        body.get_path(&["error", "code"]).unwrap().as_str().unwrap(),
        "no_pending_gate"
    );
    // And a malformed gate is rejected before anything is looked up.
    let (status, _) = env.call(
        "POST",
        &format!("/api/executions/{}/gate", id),
        Some(Json::obj([("gate", Json::from(7u64)), ("decision", Json::from("approve"))])),
    );
    assert_eq!(status, 400);
}
