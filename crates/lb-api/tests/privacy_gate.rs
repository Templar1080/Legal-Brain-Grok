//! End-to-end tests for the privacy gate.
//!
//! The promise is narrow and testable: the model endpoints never receive the
//! organisation's identifiers, and the answer the user sees is re-identified
//! inside this process. Also that a lesson taught to one sub-agent stays inside
//! that sub-agent.

use lb_api::auth::AuthConfig;
use lb_api::{build_router, AppState};
use lb_brain::knowledge::KnowledgeIndex;
use lb_brain::llm::{LlmClient, LlmConfig};
use lb_brain::models::{ModelPool, Slot, Tier};
use lb_brain::orchestrator::EngineConfig;
use lb_brain::privacy::{Level, Privacy};
use lb_brain::Orchestrator;
use lb_json::Json;
use lb_net::client::HttpClient;
use lb_net::http::Request;
use lb_net::server::{serve_with_listener, Router, ServerConfig};
use lb_net::Response;
use lb_store::Store;
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const EMAIL: &str = "sara.ahmadi@ariamehr.example";
const CASE_NUMBER: &str = "۱۴۰۳/۱۲۳۴۵";

/// A model endpoint that records every prompt it receives and answers the way a
/// cooperative model would: it repeats the placeholders it was given.
fn spawn_model(prompts: Arc<Mutex<Vec<String>>>, answer: &'static str) -> String {
    let seen = prompts.clone();
    let router = Router::new().post("/v1/chat/completions", move |req: Request| {
        let body = req.json().unwrap_or_else(|_| Json::empty_obj());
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
        seen.lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(format!("{system}\n---\n{user}"));

        let text = if system.contains("master router") {
            "{\"agent\":\"contract\",\"also\":[],\"confidence\":0.8,\"reason\":\"clause review\"}".to_string()
        } else if user.starts_with("SUB-AGENT:") {
            "THOUGHT: mapped the clauses.\nFINDINGS:\n- clause 9 has no notice period".to_string()
        } else {
            answer.to_string()
        };
        let usage = Json::obj([
            ("prompt_tokens", Json::from(10u64)),
            ("completion_tokens", Json::from(10u64)),
        ]);
        if body.get_bool("stream") {
            let chunk = Json::obj([
                ("model", Json::from("standard-mid")),
                (
                    "choices",
                    Json::arr([Json::obj([(
                        "delta",
                        Json::obj([("content", Json::from(text))]),
                    )])]),
                ),
                ("usage", usage),
            ]);
            let frame = format!("data: {}\n\ndata: [DONE]\n\n", chunk.render());
            return Response::stream(200, "text/event-stream", move |writer| {
                writer.write_all(frame.as_bytes())?;
                writer.flush()
            });
        }
        let payload = Json::obj([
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
            ("usage", usage),
        ]);
        Response::json(200, &payload)
    });
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        let _ = serve_with_listener(
            listener,
            ServerConfig { workers: 4, ..Default::default() },
            Arc::new(router),
        );
    });
    format!("http://{}", addr)
}

struct Desk {
    base: String,
    client: HttpClient,
    cookie: Option<String>,
    dir: std::path::PathBuf,
    prompts: Arc<Mutex<Vec<String>>>,
}

fn desk(privacy: Privacy, answer: &'static str) -> Desk {
    let prompts: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let base = spawn_model(prompts.clone(), answer);
    let pool = ModelPool::new(
        vec![Slot {
            tier: Tier::Standard,
            client: LlmClient::new(LlmConfig {
                base_url: format!("{base}/v1"),
                model: "standard-mid".into(),
                api_key: "k".into(),
                ..Default::default()
            }),
            cost_per_1k: 0.5,
        }],
        None,
    )
    .with_privacy(privacy);

    let dir = std::env::temp_dir().join(format!("lb-privacy-{}", lb_crypto::random_token(8)));
    std::fs::create_dir_all(dir.join("knowledge")).unwrap();
    std::fs::write(
        dir.join("knowledge/lease.md"),
        "# Lease law\n\n## Article 4\nA commercial lease may run for at most five years and the notice period must be stated.\n",
    )
    .unwrap();
    let store = Arc::new(Store::open(&dir).unwrap());
    let knowledge = Arc::new(KnowledgeIndex::load(&dir.join("knowledge")).unwrap());
    let engine = Orchestrator::with_pool(pool, store.clone(), knowledge, EngineConfig::default());
    let state = AppState::new(store, engine, AuthConfig::default());
    lb_api::routes::create_bootstrap_admin(&state, "admin", "Bootstrap-Admin-2026!", true).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let router = Arc::new(build_router(state));
    std::thread::spawn(move || {
        let _ = serve_with_listener(
            listener,
            ServerConfig { workers: 6, ..Default::default() },
            router,
        );
    });
    Desk {
        base: format!("http://{}", addr),
        client: HttpClient::new(Duration::from_secs(30)),
        cookie: None,
        dir,
        prompts,
    }
}

impl Desk {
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
            .send(
                method,
                &format!("{}{}", self.base, path),
                &headers,
                raw.as_deref().map(str::as_bytes),
            )
            .unwrap();
        if let Some(set_cookie) = response.header("set-cookie") {
            let token = set_cookie.split(';').next().unwrap_or("").to_string();
            if token.starts_with("lb_session=") && !token.ends_with('=') {
                self.cookie = Some(token);
            }
        }
        let body = response.read_all(8 * 1024 * 1024).unwrap();
        (
            response.status,
            Json::parse(&String::from_utf8_lossy(&body)).unwrap_or_else(|_| Json::empty_obj()),
        )
    }

    fn sign_in(&mut self) {
        let (status, _) = self.call(
            "POST",
            "/api/auth/login",
            Some(Json::obj([
                ("username", Json::from("admin")),
                ("password", Json::from("Bootstrap-Admin-2026!")),
            ])),
        );
        assert_eq!(status, 200);
        let (status, _) = self.call(
            "POST",
            "/api/auth/change-password",
            Some(Json::obj([
                ("current_password", Json::from("Bootstrap-Admin-2026!")),
                ("new_password", Json::from("Admin-desk-2026!")),
            ])),
        );
        assert_eq!(status, 200);
    }

    fn dispatch(&mut self, request: &str, agents: &[&str]) -> String {
        let body = Json::obj([
            ("request", Json::from(request)),
            (
                "agents",
                Json::Arr(agents.iter().map(|a| Json::from(*a)).collect::<Vec<Json>>()),
            ),
        ]);
        let (status, json) = self.call("POST", "/api/dispatch", Some(body));
        assert_eq!(status, 202, "{json}");
        json.get_str("execution_id").to_string()
    }

    fn wait(&mut self, id: &str) -> Json {
        let deadline = Instant::now() + Duration::from_secs(40);
        loop {
            let (_, record) = self.call("GET", &format!("/api/executions/{id}"), None);
            if matches!(
                record.get_str("status"),
                "COMPLETED" | "PARTIAL" | "FAILED" | "REFUSED" | "UNAUTHORIZED" | "CANCELLED"
            ) {
                return record;
            }
            assert!(Instant::now() < deadline, "execution {id} never finished");
            std::thread::sleep(Duration::from_millis(80));
        }
    }

    fn prompts_containing(&self, needle: &str) -> usize {
        self.prompts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|prompt| prompt.contains(needle))
            .count()
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

const QUESTION: &str = "در قرارداد با شرکت آریا مهر، مدت اخطار بند ۹ چیست؟ رایانامهٔ پاسخ sara.ahmadi@ariamehr.example است و شمارهٔ پرونده ۱۴۰۳/۱۲۳۴۵ است.";

#[test]
fn identifiers_never_reach_the_model_and_come_back_in_the_answer() {
    let mut desk = desk(
        Privacy::with_default(Level::Balanced),
        "## Executive summary\nContact [[EMAIL_1]] about clause 9 [1].\n\n## Analysis\nThe notice period is missing.",
    );
    desk.sign_in();
    let id = desk.dispatch(QUESTION, &["contract"]);
    let record = desk.wait(&id);
    assert_eq!(record.get_str("status"), "COMPLETED", "{record}");

    // Nothing that left the process may carry the organisation's identifiers.
    assert_eq!(desk.prompts_containing(EMAIL), 0, "the email reached the model");
    assert_eq!(desk.prompts_containing(CASE_NUMBER), 0, "the case number reached the model");
    assert_eq!(desk.prompts_containing("آریا مهر"), 0, "the organisation name reached the model");
    assert!(desk.prompts_containing("[[EMAIL_1]]") > 0, "the model saw no placeholder");

    // The user still gets the real answer.
    let answer = record.get_str("final_answer").to_string();
    assert!(answer.contains(EMAIL), "the answer was not re-identified: {answer}");
    assert!(!answer.contains("[[EMAIL_1]]"), "a placeholder leaked: {answer}");

    // And the audit trail says how much was removed.
    let totals = record.get_obj("privacy").get_obj("totals");
    assert!(totals.get_u64("total") >= 3, "privacy totals: {totals}");
    let categories: Vec<String> = totals
        .get_arr("categories")
        .iter()
        .map(|item| item.get_str("category").to_string())
        .collect();
    assert!(categories.contains(&"email".to_string()), "{categories:?}");
    assert!(categories.contains(&"case_number".to_string()), "{categories:?}");
    assert_eq!(record.get_obj("privacy").get_str("mode"), "balanced");
}

#[test]
fn a_sub_agent_lesson_stays_inside_that_sub_agent() {
    let mut desk = desk(Privacy::with_default(Level::Balanced), "## Executive summary\nClause 9 [1] has no notice period.");
    desk.sign_in();
    let first = desk.dispatch(QUESTION, &["contract"]);
    desk.wait(&first);

    let correction = "Always quote the notice period in days before scoring clause 9.";
    let (status, body) = desk.call(
        "POST",
        &format!("/api/executions/{first}/feedback"),
        Some(Json::obj([
            ("agent", Json::from("contract")),
            ("sub_agent", Json::from("clause_analyst")),
            ("correction", Json::from(correction)),
        ])),
    );
    assert_eq!(status, 201, "{body}");
    assert_eq!(body.get_str("memory_key"), "contract/clause_analyst");

    // The list shows it as a sub-agent rule with both labels.
    let (_, memory) = desk.call("GET", "/api/memory", None);
    let lesson = memory
        .get_arr("items")
        .iter()
        .find(|item| item.get_str("agent") == "contract/clause_analyst")
        .cloned()
        .expect("sub-agent lesson missing");
    assert_eq!(lesson.get_str("sub_agent"), "clause_analyst");
    assert!(lesson.get_str("label_fa").contains('›'), "{}", lesson.get_str("label_fa"));

    // On the next run exactly one model sees it: that sub-agent.
    let before = desk.prompts_containing(correction);
    assert_eq!(before, 0, "the lesson was injected before it was taught");
    let second = desk.dispatch(QUESTION, &["contract"]);
    desk.wait(&second);
    assert_eq!(
        desk.prompts_containing(correction),
        1,
        "the sub-agent lesson should reach one prompt only"
    );
}

#[test]
fn an_unknown_sub_agent_is_refused() {
    let mut desk = desk(Privacy::with_default(Level::Balanced), "## Executive summary\nFine [1].");
    desk.sign_in();
    let first = desk.dispatch(QUESTION, &["contract"]);
    desk.wait(&first);
    let (status, body) = desk.call(
        "POST",
        &format!("/api/executions/{first}/feedback"),
        Some(Json::obj([
            ("agent", Json::from("contract")),
            ("sub_agent", Json::from("does_not_exist")),
            ("correction", Json::from("A rule that points at no sub-agent at all.")),
        ])),
    );
    assert_eq!(status, 422, "{body}");
    assert_eq!(body.get_obj("error").get_str("code"), "unknown_sub_agent", "{body}");
}

#[test]
fn enforce_mode_blocks_a_request_carrying_a_secret() {
    let mut desk = desk(
        Privacy::with_default(Level::Enforce),
        "## Executive summary\nThis answer must never be produced [1].",
    );
    desk.sign_in();
    let id = desk.dispatch(
        "Please review this contract. api_key = sk-live-9f8e7d6c5b4a3210 for the vendor portal.",
        &["contract"],
    );
    let record = desk.wait(&id);
    assert_eq!(record.get_str("status"), "FAILED", "{record}");
    assert_eq!(desk.prompts_containing("sk-live-9f8e7d6c5b4a3210"), 0, "the secret was sent");
    let blocked = record.get_obj("privacy").get_obj("totals").get_arr("blocked");
    assert!(!blocked.is_empty(), "the block was not recorded");
}
