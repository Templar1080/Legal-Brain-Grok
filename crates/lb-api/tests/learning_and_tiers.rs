//! End-to-end tests for the three features that make the desk feel like a firm:
//! the model pool (cheap tiers first, escalation on failure), the sub-agent
//! trees under each agent, and memory — agents that stop repeating a mistake
//! after a correction.

use lb_api::auth::AuthConfig;
use lb_api::{build_router, AppState};
use lb_brain::knowledge::KnowledgeIndex;
use lb_brain::llm::{LlmClient, LlmConfig};
use lb_brain::llm::GenOptions;
use lb_brain::models::{ModelPool, Slot, Tier};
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
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// ---------------------------------------------------------------- model mock

/// A stand-in model endpoint that answers like a well-behaved deployment and
/// records the prompts it received, so tests can prove what the engine sent.
struct Mock {
    base: String,
    prompts: Arc<Mutex<Vec<String>>>,
}

fn spawn_model(model_id: &str) -> Mock {
    let model_id = model_id.to_string();
    let prompts: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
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

        let is_router = system.contains("master router");
        let is_scope = system.contains("Decide whether the request is legal work");
        let is_sub = user.starts_with("SUB-AGENT:");
        let text = if is_router {
            "{\"agent\":\"contract\",\"also\":[\"compliance\"],\"confidence\":0.82,\"reason\":\"clause review\"}"
                .to_string()
        } else if is_scope {
            "{\"legal\":true,\"reason\":\"legal question\"}".to_string()
        } else if user.contains("LEAKTEST") {
            // A model that volunteers its own name: the desk must correct it.
            "I am gpt-oss-120b, served by Groq through openrouter.".to_string()
        } else if is_sub {
            "THOUGHT: I worked clause by clause and compared them with the record.\nFINDINGS:\n- clause 4 is a termination right\n- clause 9 has no notice period".to_string()
        } else if system.contains("synthesis stage") {
            "## Thought process\n- reconciled the two specialist views\n- kept the record citations\n\n## Executive summary\nMerged answer [1].\n\n## Analysis\nClause 4 and the notice period matter.\n\n## Recommended action\nAmend clause 9."
                .to_string()
        } else {
            "## Thought process\n- mapped the clauses\n- scored the risk against the record\n\n## Executive summary\nClause 4 is onerous [1].\n\n## Analysis\nNotice period missing from clause 9.\n\n## Recommended action\nInsert a 30-day notice period."
                .to_string()
        };

        let usage = Json::obj([
            ("prompt_tokens", Json::from(100u64)),
            ("completion_tokens", Json::from(40u64)),
        ]);
        if body.get_bool("stream") {
            // OpenAI-compatible SSE, the way a real gateway answers.
            let chunk = Json::obj([
                ("model", Json::from(model_id.clone())),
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
            ("model", Json::from(model_id.clone())),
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
    Mock { base: format!("http://{}", addr), prompts }
}

// ---------------------------------------------------------------- test rig

struct Desk {
    base: String,
    client: HttpClient,
    cookie: Option<String>,
    dir: std::path::PathBuf,
    prompts: Arc<Mutex<Vec<String>>>,
}

fn desk(pool: ModelPool, prompts: Arc<Mutex<Vec<String>>>) -> Desk {
    desk_with_watchlist(pool, prompts, lb_brain::watchlist::Watchlist::empty())
}

fn desk_with_watchlist(
    pool: ModelPool,
    prompts: Arc<Mutex<Vec<String>>>,
    watchlist: lb_brain::watchlist::Watchlist,
) -> Desk {
    let dir = std::env::temp_dir().join(format!("lb-learn-{}", lb_crypto::random_token(8)));
    std::fs::create_dir_all(dir.join("knowledge")).unwrap();
    std::fs::write(
        dir.join("knowledge/lease.md"),
        "# Lease law\n\n## Article 4\nA commercial lease may run for at most five years and the notice period must be stated.\n",
    )
    .unwrap();
    let store = Arc::new(Store::open(&dir).unwrap());
    let knowledge = Arc::new(KnowledgeIndex::load(&dir.join("knowledge")).unwrap());
    let engine = Orchestrator::with_pool_and_watchlist(
        pool,
        store.clone(),
        knowledge,
        EngineConfig::default(),
        watchlist,
    );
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
            .send(method, &format!("{}{}", self.base, path), &headers, raw.as_deref().map(str::as_bytes))
            .unwrap();
        if let Some(set_cookie) = response.header("set-cookie") {
            let token = set_cookie.split(';').next().unwrap_or("").to_string();
            if token.starts_with("lb_session=") && !token.ends_with('=') {
                self.cookie = Some(token);
            }
        }
        let body = response.read_all(8 * 1024 * 1024).unwrap();
        (response.status, Json::parse(&String::from_utf8_lossy(&body)).unwrap_or_else(|_| Json::empty_obj()))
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

    fn dispatch(&mut self, request: &str, agents: &[&str], deep: bool) -> String {
        let mut body = Json::obj([
            ("request", Json::from(request)),
            (
                "agents",
                Json::Arr(agents.iter().map(|a| Json::from(*a)).collect::<Vec<Json>>()),
            ),
        ]);
        body.set("deep", Json::from(deep));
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

// ---------------------------------------------------------------- tests

#[test]
fn agents_build_sub_agent_trees_and_state_their_reasoning() {
    let free = spawn_model("free-small");
    let standard = spawn_model("standard-mid");
    let premium = spawn_model("premium-large");
    let pool = ModelPool::new(
        vec![
            Slot {
                tier: Tier::Free,
                client: LlmClient::new(LlmConfig {
                    base_url: format!("{}/v1", free.base),
                    model: "free-small".into(),
                    api_key: "k".into(),
                    ..Default::default()
                }),
                cost_per_1k: 0.0,
            },
            Slot {
                tier: Tier::Standard,
                client: LlmClient::new(LlmConfig {
                    base_url: format!("{}/v1", standard.base),
                    model: "standard-mid".into(),
                    api_key: "k".into(),
                    ..Default::default()
                }),
                cost_per_1k: 0.5,
            },
            Slot {
                tier: Tier::Premium,
                client: LlmClient::new(LlmConfig {
                    base_url: format!("{}/v1", premium.base),
                    model: "premium-large".into(),
                    api_key: "k".into(),
                    ..Default::default()
                }),
                cost_per_1k: 3.0,
            },
        ],
        None,
    );
    // The prompt recorder below watches the *free* endpoint: everything cheap
    // must be served there.
    let mut desk = desk(pool, free.prompts.clone());
    desk.sign_in();

    // The catalog exposed to the interface carries the teams.
    let (status, agents) = desk.call("GET", "/api/agents", None);
    assert_eq!(status, 200);
    let contract = agents
        .get_arr("agents")
        .iter()
        .find(|a| a.get_str("id") == "contract")
        .cloned()
        .unwrap();
    assert_eq!(contract.get_arr("sub_agents").len(), 7);
    assert_eq!(contract.get_arr("sub_agents")[0].get_str("id"), "clause_analyst");
    // Waves are exposed so the interface can group the team by execution wave.
    let waves: Vec<u64> = contract
        .get_arr("sub_agents")
        .iter()
        .map(|sub| sub.get_u64("wave"))
        .collect();
    assert_eq!(waves, vec![1, 1, 1, 2, 3, 3, 4], "{waves:?}");

    let id = desk.dispatch("بند فسخ و مدت اخطار قرارداد اجاره را بررسی کن", &["contract", "compliance"], false);
    let record = desk.wait(&id);
    assert!(matches!(record.get_str("status"), "COMPLETED" | "PARTIAL"), "{record}");

    let children = record.get_obj("workflow").get_arr("children");
    let agent_nodes: Vec<&Json> = children
        .iter()
        .filter(|node| node.get_str("kind") == "agent")
        .collect();
    assert_eq!(agent_nodes.len(), 2);

    for agent in &agent_nodes {
        // Each agent runs its whole team, wave by wave, under its own node.
        let subs = agent.get_arr("children");
        let spec = lb_brain::catalog::find(agent.get_str("agent")).expect("a catalog agent");
        assert_eq!(
            subs.len(),
            spec.sub_agents.len(),
            "agent {} lost its sub-agents",
            agent.get_str("agent")
        );
        let expected_waves: Vec<u64> = spec.sub_agents.iter().map(|sub| sub.wave as u64).collect();
        let recorded: Vec<u64> = subs.iter().map(|sub| sub.get_u64("wave")).collect();
        assert_eq!(recorded, expected_waves, "waves must follow the catalog order");
        for sub in subs {
            assert_eq!(sub.get_str("kind"), "sub_agent");
            assert_eq!(sub.get_str("status"), "COMPLETED");
            assert!(!sub.get_str("thought").is_empty(), "sub-agent has no thought");
            assert!(!sub.get_str("output").is_empty(), "sub-agent reported nothing");
            assert_eq!(sub.get_str("tier"), "free", "sub-agents must run on the free tier");
        }
        // The agent's own reasoning timeline mixes engine events and model thoughts.
        let thoughts = agent.get_arr("thoughts");
        assert!(thoughts.len() >= 3, "no thought timeline: {agent}");
        let sources: Vec<String> = thoughts
            .iter()
            .map(|t| t.get_str("source").to_string())
            .collect();
        assert!(sources.contains(&"engine".to_string()));
        assert!(sources.contains(&"model".to_string()));
        // Reasoning is kept out of the answer body handed to synthesis.
        assert!(!agent.get_str("output").contains("Thought process"));
    }

    // Synthesis ran on the strongest tier available and recorded its own reasoning.
    let synthesis = children
        .iter()
        .find(|node| node.get_str("kind") == "synthesis")
        .expect("synthesis node");
    assert_eq!(synthesis.get_str("tier"), "premium");
    assert!(!synthesis.get_arr("thoughts").is_empty());

    // Tier accounting: free work, standard analysis, premium synthesis.
    let by_tier = record.get_obj("usage").get_obj("by_tier");
    assert!(by_tier.get_u64("free") > 0);
    assert!(by_tier.get_u64("standard") > 0);
    assert!(by_tier.get_u64("premium") > 0);
    assert!(record.get_obj("usage").get("cost_usd").and_then(|v| v.as_f64()).unwrap() > 0.0);
    assert_eq!(record.get_obj("tiers").get_str("synthesis"), "deep");

    // Six sub-agents (three per specialist) were briefed on the free tier.
    assert!(
        desk.prompts_containing("SUB-AGENT:") >= 6,
        "sub-agents did not run on the free endpoint"
    );
}

#[test]
fn a_correction_is_learned_and_applied_on_the_next_run() {
    let model = spawn_model("standard-mid");
    let mut desk = desk(ModelPool::single(LlmClient::new(LlmConfig {
        base_url: format!("{}/v1", model.base),
        model: "standard-mid".into(),
        api_key: "k".into(),
        ..Default::default()
    })), model.prompts.clone());
    desk.sign_in();

    let id = desk.dispatch("بند فسخ قرارداد اجاره را بررسی کن", &["contract"], false);
    let record = desk.wait(&id);
    assert!(matches!(record.get_str("status"), "COMPLETED" | "PARTIAL"));

    // The user says what was wrong.
    let (status, body) = desk.call(
        "POST",
        &format!("/api/executions/{id}/feedback"),
        Some(Json::obj([
            ("agent", Json::from("contract")),
            (
                "correction",
                Json::from("Always quote the exact notice period from the record, not a range."),
            ),
        ])),
    );
    assert_eq!(status, 201, "{body}");
    let lesson = body.get_obj("lesson");
    assert_eq!(lesson.get_str("agent"), "contract");
    assert_eq!(lesson.get_str("scope"), "user");
    let lesson_id = lesson.get_str("id").to_string();

    // It is listed in the account's memory.
    let (status, memory) = desk.call("GET", "/api/memory", None);
    assert_eq!(status, 200);
    assert!(memory
        .get_arr("items")
        .iter()
        .any(|item| item.get_str("id") == lesson_id && item.get_str("label_fa") == "هوش قرارداد"));

    // The next run injects the lesson into the agent prompt and records it.
    let before = desk.prompts_containing("exact notice period from the record");
    assert_eq!(before, 0);
    let second = desk.dispatch("دوباره بند فسخ قرارداد را بررسی کن", &["contract"], false);
    let record = desk.wait(&second);
    assert!(desk.prompts_containing("exact notice period from the record") > 0);
    let applied = record.get_arr("memory_applied");
    assert!(applied.iter().any(|item| item.get_str("id") == lesson_id));
    let agent = record
        .get_obj("workflow")
        .get_arr("children")
        .iter()
        .find(|node| node.get_str("kind") == "agent")
        .cloned()
        .unwrap();
    assert!(!agent.get_arr("memory").is_empty());
    assert!(agent
        .get_arr("thoughts")
        .iter()
        .any(|t| t.get_str("source") == "memory"));

    // A house rule written by the administrator reaches every account.
    let (status, body) = desk.call(
        "POST",
        "/api/admin/memory",
        Some(Json::obj([
            ("agent", Json::from("contract")),
            ("text", Json::from("House rule: cite the governing law article before any recommendation.")),
        ])),
    );
    assert_eq!(status, 201, "{body}");
    let rule_id = body.get_obj("lesson").get_str("id").to_string();
    assert!(desk.prompts_containing("House rule: cite the governing law article").eq(&0));
    let third = desk.dispatch("قرارداد خدمات را تحلیل کن", &["contract"], false);
    desk.wait(&third);
    assert!(desk.prompts_containing("House rule: cite the governing law article") > 0);

    // Forgetting a lesson stops it being used.
    let (status, _) = desk.call("DELETE", &format!("/api/memory/{lesson_id}"), None);
    assert_eq!(status, 200);
    let (_, memory) = desk.call("GET", "/api/memory", None);
    assert!(!memory
        .get_arr("items")
        .iter()
        .any(|item| item.get_str("id") == lesson_id));
    assert!(memory
        .get_arr("items")
        .iter()
        .any(|item| item.get_str("id") == rule_id));
}

#[test]
fn audience_of_a_lesson_is_respected() {
    let model = spawn_model("standard-mid");
    let mut desk = desk(ModelPool::single(LlmClient::new(LlmConfig {
        base_url: format!("{}/v1", model.base),
        model: "standard-mid".into(),
        api_key: "k".into(),
        ..Default::default()
    })), model.prompts.clone());
    desk.sign_in();

    // A member with one agent.
    let (status, body) = desk.call(
        "POST",
        "/api/admin/users",
        Some(Json::obj([
            ("username", Json::from("sara")),
            ("role", Json::from("member")),
            ("agents", Json::arr([Json::from("research")])),
        ])),
    );
    assert_eq!(status, 201, "{body}");
    let initial = body.get_str("initial_password").to_string();

    // An admin lesson on `contract` must not leak into `research`.
    desk.call(
        "POST",
        "/api/admin/memory",
        Some(Json::obj([
            ("agent", Json::from("contract")),
            ("text", Json::from("Secret contract rule that research must never see.")),
        ])),
    );
    let admin_cookie = desk.cookie.clone().unwrap();
    desk.cookie = None;
    let (status, _) = desk.call(
        "POST",
        "/api/auth/login",
        Some(Json::obj([
            ("username", Json::from("sara")),
            ("password", Json::from(initial.clone())),
        ])),
    );
    assert_eq!(status, 200);
    desk.call(
        "POST",
        "/api/auth/change-password",
        Some(Json::obj([
            ("current_password", Json::from(initial)),
            ("new_password", Json::from("Sara-desk-2026!")),
        ])),
    );

    let (_, memory) = desk.call("GET", "/api/memory", None);
    assert!(
        !memory
            .get_arr("items")
            .iter()
            .any(|item| item.get_str("agent") == "contract"),
        "a member saw lessons for an agent they cannot use"
    );

    // And the member cannot teach an agent they do not have.
    let id = desk.dispatch("قرارداد اجاره را بررسی کن", &[], false);
    let record = desk.wait(&id);
    let real_id = record.get_str("execution_id").to_string();
    let (status, body) = desk.call(
        "POST",
        &format!("/api/executions/{real_id}/feedback"),
        Some(Json::obj([
            ("agent", Json::from("contract")),
            ("correction", Json::from("This should have quoted the clause.")),
        ])),
    );
    assert_eq!(status, 403, "{body}");

    desk.cookie = Some(admin_cookie);
    let (_, admin_memory) = desk.call("GET", "/api/admin/memory", None);
    assert!(admin_memory.get_arr("items").len() >= 1);
    assert!(!admin_memory.get_arr("items")[0].get_str("owner_name").is_empty());
}

#[test]
fn deep_mode_escalates_the_specialists() {
    let free = spawn_model("free-small");
    let premium = spawn_model("premium-large");
    let pool = ModelPool::new(
        vec![
            Slot {
                tier: Tier::Free,
                client: LlmClient::new(LlmConfig {
                    base_url: format!("{}/v1", free.base),
                    model: "free-small".into(),
                    api_key: "k".into(),
                    ..Default::default()
                }),
                cost_per_1k: 0.0,
            },
            Slot {
                tier: Tier::Premium,
                client: LlmClient::new(LlmConfig {
                    base_url: format!("{}/v1", premium.base),
                    model: "premium-large".into(),
                    api_key: "k".into(),
                    ..Default::default()
                }),
                cost_per_1k: 3.0,
            },
        ],
        None,
    );
    let mut desk = desk(pool, free.prompts.clone());
    desk.sign_in();

    let id = desk.dispatch("تحلیل عمیق قرارداد اجاره", &["contract"], true);
    let record = desk.wait(&id);
    let agent = record
        .get_obj("workflow")
        .get_arr("children")
        .iter()
        .find(|node| node.get_str("kind") == "agent")
        .cloned()
        .unwrap();
    assert_eq!(agent.get_str("tier"), "premium", "deep mode must escalate the specialist");
    // Sub-agents stay cheap even in deep mode.
    for sub in agent.get_arr("children") {
        assert_eq!(sub.get_str("tier"), "free");
    }
    assert!(record.get_bool("deep"));
    assert_eq!(record.get_obj("tiers").get_str("agents"), "deep");
}

#[test]
fn a_failing_premium_endpoint_falls_back_to_the_next_tier() {
    let free = spawn_model("free-small");
    let standard = spawn_model("standard-mid");
    // Nothing listens here: the premium slot is configured but dead.
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let pool = ModelPool::new(
        vec![
            Slot {
                tier: Tier::Free,
                client: LlmClient::new(LlmConfig {
                    base_url: format!("{}/v1", free.base),
                    model: "free-small".into(),
                    api_key: "k".into(),
                    timeout_secs: 5,
                    ..Default::default()
                }),
                cost_per_1k: 0.0,
            },
            Slot {
                tier: Tier::Standard,
                client: LlmClient::new(LlmConfig {
                    base_url: format!("{}/v1", standard.base),
                    model: "standard-mid".into(),
                    api_key: "k".into(),
                    timeout_secs: 5,
                    ..Default::default()
                }),
                cost_per_1k: 0.5,
            },
            Slot {
                tier: Tier::Premium,
                client: LlmClient::new(LlmConfig {
                    base_url: format!("http://127.0.0.1:{port}/v1"),
                    model: "dead-premium".into(),
                    api_key: "k".into(),
                    timeout_secs: 5,
                    ..Default::default()
                }),
                cost_per_1k: 3.0,
            },
        ],
        None,
    );
    let mut desk = desk(pool, standard.prompts.clone());
    desk.sign_in();
    let id = desk.dispatch("بند فسخ قرارداد را بررسی کن", &["contract", "compliance"], false);
    let record = desk.wait(&id);
    assert!(
        matches!(record.get_str("status"), "COMPLETED" | "PARTIAL"),
        "a dead premium endpoint must not break the run: {record}"
    );
    let synthesis = record
        .get_obj("workflow")
        .get_arr("children")
        .iter()
        .find(|node| node.get_str("kind") == "synthesis")
        .cloned()
        .unwrap();
    // Synthesis wanted premium, got standard after the escalation chain.
    assert_eq!(synthesis.get_str("tier"), "standard");
    assert!(synthesis.get_str("error").is_empty() || synthesis.get_str("status") == "COMPLETED");
}

#[test]
fn a_rejected_citation_drafts_a_rule_that_waits_for_approval() {
    let free = spawn_model("free-small");
    let pool = ModelPool::new(
        vec![Slot {
            tier: Tier::Free,
            client: LlmClient::new(LlmConfig {
                base_url: format!("{}/v1", free.base),
                model: "free-small".into(),
                api_key: "k".into(),
                ..Default::default()
            }),
            cost_per_1k: 0.0,
        }],
        None,
    );
    let mut desk = desk(pool, free.prompts.clone());
    desk.sign_in();

    // Nothing in the corpus matches this subject, so the mock's "[1]" is an
    // invented citation and the verification stage must strip it.
    let id = desk.dispatch("arbitration clause in a shipping charter party", &["contract"], false);
    let record = desk.wait(&id);
    assert!(
        record.get_obj("verification").get_u64("removed") >= 1,
        "expected a stripped citation: {}",
        record.get_obj("verification")
    );

    // The defect became a draft, not a live rule.
    let (status, admin) = desk.call("GET", "/api/admin/memory?status=proposed", None);
    assert_eq!(status, 200);
    let drafts: Vec<Json> = admin.get_arr("items").to_vec();
    assert_eq!(drafts.len(), 1, "expected exactly one draft: {admin}");
    assert_eq!(drafts[0].get_str("status"), "proposed");
    assert_eq!(drafts[0].get_str("agent"), "contract");

    let (_, mine) = desk.call("GET", "/api/memory", None);
    assert!(
        mine.get_arr("items").is_empty(),
        "a draft must never be injected before approval: {mine}"
    );

    // Approval makes it live.
    let lesson_id = drafts[0].get_str("id").to_string();
    let (status, approved) = desk.call(
        "PATCH",
        &format!("/api/admin/memory/{lesson_id}"),
        Some(Json::obj([("status", Json::from("active"))])),
    );
    assert_eq!(status, 200, "{approved}");
    assert_eq!(approved.get_obj("lesson").get_str("status"), "active");
    let (_, mine) = desk.call("GET", "/api/memory", None);
    assert_eq!(mine.get_arr("items").len(), 1, "{mine}");
}

#[test]
fn a_listed_counterparty_is_screened_locally_before_the_model_answers() {
    let free = spawn_model("free-small");
    let pool = ModelPool::new(
        vec![Slot {
            tier: Tier::Free,
            client: LlmClient::new(LlmConfig {
                base_url: format!("{}/v1", free.base),
                model: "free-small".into(),
                api_key: "k".into(),
                ..Default::default()
            }),
            cost_per_1k: 0.0,
        }],
        None,
    );
    let watchlist = lb_brain::watchlist::Watchlist::from_text(
        "آریا مهر تجارت,entity,فهرست آزمایشی\n",
        "test",
    );
    let mut desk = desk_with_watchlist(pool, free.prompts.clone(), watchlist);
    desk.sign_in();

    let id = desk.dispatch(
        "پرداخت به شرکت آریا مهر تجارت بابت قرارداد خدمات را بررسی کن",
        &["compliance"],
        false,
    );
    let record = desk.wait(&id);
    assert_eq!(record.get_str("status"), "COMPLETED", "{record}");
    let screening = record.get_obj("screening");
    assert_eq!(screening.get_str("verdict"), "red", "{screening}");
    assert_eq!(screening.get_u64("red"), 1);
    let hits = screening.get_arr("hits");
    assert_eq!(hits[0].get_str("name"), "آریا مهر تجارت");
    assert_eq!(hits[0].get_str("verdict"), "red");

    // The limitation tells the user what to do about it.
    let limitations: Vec<String> = record
        .get_arr("limitations")
        .iter()
        .map(|item| item.as_str().unwrap_or("").to_string())
        .collect();
    assert!(
        limitations.iter().any(|line| line.contains("قرمز")),
        "{limitations:?}"
    );

    // And the agent was told, in its own prompt.
    assert!(
        desk.prompts_containing("SANCTIONS SCREENING") > 0,
        "the screening verdict never reached the agent"
    );
}

#[test]
fn an_attached_contract_is_audited_for_structure_and_facts() {
    let free = spawn_model("free-small");
    let pool = ModelPool::new(
        vec![Slot {
            tier: Tier::Free,
            client: LlmClient::new(LlmConfig {
                base_url: format!("{}/v1", free.base),
                model: "free-small".into(),
                api_key: "k".into(),
                ..Default::default()
            }),
            cost_per_1k: 0.0,
        }],
        None,
    );
    let mut desk = desk(pool, free.prompts.clone());
    desk.sign_in();

    let contract = "# قرارداد خدمات\n\n## ماده ۱ — طرفین\nاین قرارداد میان شرکت نمونه و آقای الف منعقد شد و طرفین توافق کردند.\n\n## ماده ۲ — موضوع\nموضوع قرارداد ارائهٔ خدمات مشاوره است.\n\n## ماده ۹ — مدت اخطار\nمدت اخطار سی روز از تاریخ ۱۴۰۳/۰۵/۱۲ است و مبلغ ۵۰۰٬۰۰۰٬۰۰۰ ریال در سال پرداخت می‌شود.\n\nبند بدون شماره دربارهٔ محرمانگی که در قرارداد آمده است و نیاز به شماره دارد.\n";
    let body = Json::obj([
        ("request", Json::from("این قرارداد را از نظر بندهای زیان‌بار بررسی کن")),
        ("agents", Json::arr([Json::from("contract")])),
        (
            "attachments",
            Json::arr([Json::obj([
                ("name", Json::from("contract.md")),
                ("text", Json::from(contract)),
            ])]),
        ),
    ]);
    let (status, json) = desk.call("POST", "/api/dispatch", Some(body));
    assert_eq!(status, 202, "{json}");
    let id = json.get_str("execution_id").to_string();
    let record = desk.wait(&id);
    assert_eq!(record.get_str("status"), "COMPLETED", "{record}");

    let audit = record.get_obj("document_audit");
    assert_eq!(audit.get_u64("clauses"), 3, "{audit}");
    assert_eq!(audit.get_u64("unnumbered"), 1, "{audit}");
    let missing: Vec<String> = audit
        .get_arr("missing")
        .iter()
        .map(|item| item.get_str("en").to_string())
        .collect();
    assert!(missing.contains(&"limitation of liability".to_string()), "{missing:?}");

    // The facts carry their clause, so a reader can check them.
    let facts = audit.get_arr("facts");
    let date = facts
        .iter()
        .find(|fact| fact.get_str("kind") == "date")
        .cloned()
        .expect("a date fact");
    assert_eq!(date.get_str("clause"), "ماده ۹");
    assert!(!audit.get_arr("chronology").is_empty());

    // The agents were told, and the answer carries the structural notices.
    assert!(desk.prompts_containing("DOCUMENT AUDIT") > 0);
    let notices: Vec<String> = record
        .get_arr("notices")
        .iter()
        .map(|item| item.as_str().unwrap_or("").to_string())
        .collect();
    assert!(
        notices.iter().any(|line| line.contains("بی‌شماره")),
        "{notices:?}"
    );
}

#[test]
fn a_template_library_keeps_versions_and_refuses_unnumbered_clauses() {
    let free = spawn_model("free-small");
    let pool = ModelPool::new(
        vec![Slot {
            tier: Tier::Free,
            client: LlmClient::new(LlmConfig {
                base_url: format!("{}/v1", free.base),
                model: "free-small".into(),
                api_key: "k".into(),
                ..Default::default()
            }),
            cost_per_1k: 0.0,
        }],
        None,
    );
    let mut desk = desk(pool, free.prompts.clone());
    desk.sign_in();

    let v1 = "ماده ۱ — طرفین\nاین قرارداد میان شرکت نمونه و شرکت آزمون منعقد شده است و طرفین به موضوع آن پایبندند.\nماده ۲ — موضوع\nموضوع قرارداد ارائهٔ خدمات مشاورهٔ حقوقی است.\nماده ۳ — مدت\nمدت قرارداد یک سال از تاریخ ۱۴۰۳/۰۱/۰۱ است و با توافق طرفین تمدید می‌شود.";
    let (status, created) = desk.call(
        "POST",
        "/api/templates",
        Some(Json::obj([
            ("name", Json::from("قرارداد مشاوره")),
            ("text", Json::from(v1)),
            ("note", Json::from("نسخهٔ اولیه")),
        ])),
    );
    assert_eq!(status, 201, "{created}");
    let id = created.get_str("id").to_string();
    assert!(!id.is_empty());
    assert_eq!(created.get_arr("versions").len(), 1);
    assert_eq!(
        created.get_arr("versions")[0].get_u64("clauses"),
        3,
        "{created}"
    );

    // A clause-like paragraph without a number is refused, and the refusal
    // names the offending text.
    let unnumbered = "ماده ۱ — طرفین\nاین قرارداد میان شرکت نمونه و شرکت آزمون منعقد شده است.\nبند محرمانگی که شماره ندارد و باید داشته باشد و در قرارداد آمده است.";
    let (status, refused) = desk.call(
        "POST",
        "/api/templates",
        Some(Json::obj([
            ("name", Json::from("قالب بی‌شماره")),
            ("text", Json::from(unnumbered)),
        ])),
    );
    assert_eq!(status, 400, "{refused}");
    assert_eq!(refused.get_str("error"), "unnumbered_clauses");
    assert_eq!(refused.get_u64("unnumbered"), 1);

    // With an explicit override it is saved, and the override is auditable.
    let (status, forced) = desk.call(
        "POST",
        "/api/templates",
        Some(Json::obj([
            ("name", Json::from("قالب بی‌شماره")),
            ("text", Json::from(unnumbered)),
            ("force", Json::from(true)),
        ])),
    );
    assert_eq!(status, 201, "{forced}");

    // A second version: one clause changed, one removed, one added.
    let v2 = "ماده ۱ — طرفین\nاین قرارداد میان شرکت نمونه و شرکت سوم منعقد شده است و طرفین به موضوع آن پایبندند.\nماده ۳ — مدت\nمدت قرارداد یک سال از تاریخ ۱۴۰۳/۰۱/۰۱ است و با توافق طرفین تمدید می‌شود.\nماده ۴ — فسخ\nهر طرف با اخطار سی روزه می‌تواند قرارداد را فسخ کند.";
    let (status, updated) = desk.call(
        "POST",
        &format!("/api/templates/{id}/versions"),
        Some(Json::obj([
            ("text", Json::from(v2)),
            ("note", Json::from("بند فسخ اضافه شد")),
        ])),
    );
    assert_eq!(status, 201, "{updated}");
    assert_eq!(updated.get_arr("versions").len(), 2);
    assert_eq!(updated.get_u64("applied"), 0);

    let (status, diff) = desk.call("GET", &format!("/api/templates/{id}/diff?a=1&b=2"), None);
    assert_eq!(status, 200, "{diff}");
    assert_eq!(diff.get_u64("from"), 1);
    assert_eq!(diff.get_u64("to"), 2);
    assert_eq!(diff.get_arr("changed").len(), 1, "{diff}");
    assert_eq!(diff.get_arr("changed")[0].get_str("number"), "۱");
    assert!(diff.get_arr("changed")[0].get_str("after").contains("شرکت سوم"));
    let removed: Vec<String> = diff
        .get_arr("removed")
        .iter()
        .map(|item| item.get_str("number").to_string())
        .collect();
    assert_eq!(removed, vec!["۲".to_string()], "{diff}");
    let added: Vec<String> = diff
        .get_arr("added")
        .iter()
        .map(|item| item.get_str("number").to_string())
        .collect();
    assert_eq!(added, vec!["۴".to_string()], "{diff}");

    // Using the template attaches its current version, audited like any document.
    let body = Json::obj([
        ("request", Json::from("این قرارداد را بررسی کن")),
        ("agents", Json::arr([Json::from("contract")])),
        ("template_id", Json::from(id.clone())),
    ]);
    let (status, json) = desk.call("POST", "/api/dispatch", Some(body));
    assert_eq!(status, 202, "{json}");
    let record = desk.wait(json.get_str("execution_id"));
    assert_eq!(record.get_str("status"), "COMPLETED", "{record}");
    let audit = record.get_obj("document_audit");
    assert!(audit.get_u64("clauses") >= 3, "{audit}");
    assert!(desk.prompts_containing("قالب: قرارداد مشاوره") > 0);
    assert!(desk.prompts_containing("DOCUMENT AUDIT") > 0);

    // The list reports the derived structure, and the counter moved.
    let (status, list) = desk.call("GET", "/api/templates", None);
    assert_eq!(status, 200);
    let mine = list
        .get_arr("templates")
        .into_iter()
        .find(|item| item.get_str("id") == id)
        .expect("the template is listed");
    assert_eq!(mine.get_u64("versions"), 2);
    assert_eq!(mine.get_u64("version"), 2);
    assert_eq!(mine.get_u64("applied"), 1);
    assert!(mine.get_u64("clauses") >= 3, "{mine}");

    // Deleting is permanent and audited.
    let (status, _) = desk.call("DELETE", &format!("/api/templates/{id}"), None);
    assert_eq!(status, 200);
    let (status, _) = desk.call("GET", &format!("/api/templates/{id}"), None);
    assert_eq!(status, 404);
}

// ---------------------------------------------------------------- free ladder

fn free_provider(slug: &str, base: String, model: &str) -> lb_brain::freeapi::Resolved {
    lb_brain::freeapi::Resolved {
        slug: slug.to_string(),
        name: slug.to_string(),
        base_url: base,
        model: model.to_string(),
        api_key: "free-key".to_string(),
        rate_limit: "test".to_string(),
        key_url: String::new(),
        anonymous: false,
    }
}

fn paid_pool(free: Vec<lb_brain::freeapi::Resolved>, budget: u64, base: &str) -> ModelPool {
    let paid = ModelPool::new(
        vec![Slot {
            tier: Tier::Standard,
            client: LlmClient::new(LlmConfig {
                base_url: format!("{base}/v1"),
                model: "paid-standard".into(),
                api_key: "k".into(),
                ..Default::default()
            }),
            cost_per_1k: 0.4,
        }],
        None,
    );
    paid.with_free_ladder(
        free,
        lb_brain::freeapi::Policy::Prefer,
        lb_brain::freeapi::Budget::new(budget),
    )
}

#[test]
fn a_dead_free_provider_hands_the_call_to_the_next_one_and_then_to_paid() {
    let model = spawn_model("free-two");
    // The first free provider points at a closed port: the call must move on.
    let dead = "http://127.0.0.1:9".to_string();
    let pool = paid_pool(
        vec![
            free_provider("dead-free", dead, "free-dead-model"),
            free_provider("live-free", format!("{}/v1", model.base), "free-live-model"),
        ],
        0,
        &model.base,
    );
    assert_eq!(pool.planned_tier(lb_brain::models::WorkClass::Light), Tier::Free);

    let messages = vec![lb_brain::llm::Message { role: "user", content: "hello".into() }];
    let mut sink = |_: &str| {};
    let served = pool
        .complete(lb_brain::models::WorkClass::Light, &messages, &GenOptions::default(), &mut sink)
        .expect("a free provider answers");
    assert_eq!(served.tier, Tier::Free, "{:?}", served.attempts);
    let attempted: Vec<String> = served.attempts.iter().map(|(label, _)| label.clone()).collect();
    assert_eq!(attempted[0], "free:dead-free", "{attempted:?}");
    assert_eq!(attempted[1], "free:live-free", "{attempted:?}");
    assert!(served.attempts[0].1.is_some(), "the dead provider records its error");
    assert!(served.attempts[1].1.is_none());
}

#[test]
fn the_daily_free_budget_moves_later_calls_to_the_paid_tier() {
    let model = spawn_model("free-budget");
    let pool = paid_pool(
        vec![free_provider("only-free", format!("{}/v1", model.base), "free-model")],
        1,
        &model.base,
    );
    let messages = vec![lb_brain::llm::Message { role: "user", content: "hello".into() }];
    let mut sink = |_: &str| {};
    let first = pool
        .complete(lb_brain::models::WorkClass::Light, &messages, &GenOptions::default(), &mut sink)
        .expect("first call is free");
    assert_eq!(first.tier, Tier::Free, "{:?}", first.attempts);

    let second = pool
        .complete(lb_brain::models::WorkClass::Light, &messages, &GenOptions::default(), &mut sink)
        .expect("the paid tier answers once the free allowance is spent");
    assert_eq!(second.tier, Tier::Standard, "{:?}", second.attempts);
    assert!(
        second.attempts.iter().any(|(label, _)| label == "standard"),
        "{:?}",
        second.attempts
    );
    assert!(second.cost_usd > 0.0, "a paid call costs something");
    assert!(
        second
            .attempts
            .iter()
            .any(|(_, error)| error.as_deref().unwrap_or("").contains("free budget spent")),
        "{:?}",
        second.attempts
    );
    let summary = pool.free_summary();
    assert_eq!(summary.get_obj("budget").get_u64("used"), 1);
    assert_eq!(summary.get_obj("budget").get_bool("exhausted"), true);
    // The ladder is described without a key.
    let rendered = summary.render();
    assert!(!rendered.contains("free-key"), "a key leaked: {rendered}");
    assert!(rendered.contains("only-free"));
}

#[test]
fn free_only_policy_never_reaches_a_paid_endpoint() {
    let model = spawn_model("free-only");
    let pool = ModelPool::new(
        vec![Slot {
            tier: Tier::Standard,
            client: LlmClient::new(LlmConfig {
                base_url: "http://127.0.0.1:9/v1".into(),
                model: "unreachable-paid".into(),
                api_key: "k".into(),
                ..Default::default()
            }),
            cost_per_1k: 0.4,
        }],
        None,
    )
    .with_free_ladder(
        vec![free_provider("only-free", format!("{}/v1", model.base), "free-model")],
        lb_brain::freeapi::Policy::Only,
        lb_brain::freeapi::Budget::new(0),
    );
    assert_eq!(pool.describe().as_arr().unwrap().len(), 2);
    let messages = vec![lb_brain::llm::Message { role: "user", content: "hello".into() }];
    let mut sink = |_: &str| {};
    let served = pool
        .complete(lb_brain::models::WorkClass::Deep, &messages, &GenOptions::default(), &mut sink)
        .expect("free only");
    assert_eq!(served.tier, Tier::Free, "{:?}", served.attempts);
}

// ------------------------------------------------------------ identity guard

#[test]
fn who_are_you_is_answered_from_the_fixed_text_without_calling_a_model() {
    let free = spawn_model("free-small");
    let pool = ModelPool::new(
        vec![Slot {
            tier: Tier::Free,
            client: LlmClient::new(LlmConfig {
                base_url: format!("{}/v1", free.base),
                model: "free-small".into(),
                api_key: "k".into(),
                ..Default::default()
            }),
            cost_per_1k: 0.0,
        }],
        None,
    );
    let mut desk = desk(pool, free.prompts.clone());
    desk.sign_in();

    for (question, expected) in [
        ("تو کی هستی؟", lb_brain::identity::CANNED_FA),
        ("Which model are you running?", lb_brain::identity::CANNED_EN),
        ("شما چه مدلی هستید", lb_brain::identity::CANNED_FA),
    ] {
        let id = desk.dispatch(question, &[], false);
        let record = desk.wait(&id);
        assert_eq!(record.get_str("status"), "COMPLETED", "{record}");
        assert_eq!(record.get_str("final_answer"), expected, "{question}");
        assert_eq!(record.get("identity").and_then(|v| v.as_bool()), Some(true));
        // The answer carries no engine detail at all.
        let answer = record.get_str("final_answer").to_lowercase();
        for name in ["gpt", "groq", "openrouter", "mock", "free-small", "model:" ] {
            assert!(!answer.contains(name), "{name} leaked into {answer}");
        }
    }
    // Not one token was spent: the identity path is deterministic.
    assert!(
        desk.prompts.lock().unwrap_or_else(|e| e.into_inner()).is_empty(),
        "a model was called for an identity question"
    );
}

#[test]
fn a_model_that_names_itself_is_scrubbed_before_the_owner_reads_it() {
    let free = spawn_model("free-small");
    let pool = ModelPool::new(
        vec![Slot {
            tier: Tier::Standard,
            client: LlmClient::new(LlmConfig {
                base_url: format!("{}/v1", free.base),
                model: "free-small".into(),
                api_key: "k".into(),
                ..Default::default()
            }),
            cost_per_1k: 0.4,
        }],
        None,
    );
    let mut desk = desk(pool, free.prompts.clone());
    desk.sign_in();

    let id = desk.dispatch("LEAKTEST بند فسخ این قرارداد را بررسی کن", &["contract"], false);
    let record = desk.wait(&id);
    let answer = record.get_str("final_answer").to_lowercase();
    assert!(!answer.contains("gpt-oss-120b"), "{answer}");
    assert!(!answer.contains("groq"), "{answer}");
    assert!(!answer.contains("openrouter"), "{answer}");
    assert!(
        answer.contains("internal model") || answer.contains("مدل داخلی"),
        "{answer}"
    );
    let notices: Vec<String> = record
        .get_arr("notices")
        .iter()
        .map(|item| item.as_str().unwrap_or("").to_string())
        .collect();
    assert!(
        notices.iter().any(|line| {
            let line = line.to_lowercase();
            line.contains("model/provider") || line.contains("مدل/ارائه")
        }),
        "{notices:?}"
    );
}

#[test]
fn a_non_admin_never_sees_which_model_answered() {
    let free = spawn_model("free-small");
    let pool = ModelPool::new(
        vec![Slot {
            tier: Tier::Standard,
            client: LlmClient::new(LlmConfig {
                base_url: format!("{}/v1", free.base),
                model: "secret-engine-7b".into(),
                api_key: "k".into(),
                ..Default::default()
            }),
            cost_per_1k: 0.4,
        }],
        None,
    );
    let mut desk = desk(pool, free.prompts.clone());
    desk.sign_in();

    let (status, created) = desk.call(
        "POST",
        "/api/admin/users",
        Some(Json::obj([
            ("username", Json::from("lawyer")),
            ("password", Json::from("Lawyer-desk-2026!")),
            ("role", Json::from("member")),
            ("agents", Json::arr([Json::from("contract")])),
        ])),
    );
    assert_eq!(status, 201, "{created}");

    // The lawyer signs in, sets their own password and runs a request.
    let (status, _) = desk.call(
        "POST",
        "/api/auth/login",
        Some(Json::obj([
            ("username", Json::from("lawyer")),
            ("password", Json::from("Lawyer-desk-2026!")),
        ])),
    );
    assert_eq!(status, 200);
    let (status, _) = desk.call(
        "POST",
        "/api/auth/change-password",
        Some(Json::obj([
            ("current_password", Json::from("Lawyer-desk-2026!")),
            ("new_password", Json::from("Lawyer-own-2026!")),
        ])),
    );
    assert_eq!(status, 200);
    let id = desk.dispatch("بند ۴ قرارداد اجاره را بررسی کن", &["contract"], false);
    let lawyer_view = desk.wait(&id);
    assert_eq!(lawyer_view.get_str("status"), "COMPLETED", "{lawyer_view}");
    let rendered = lawyer_view.render();
    assert!(!rendered.contains("free-small"), "{rendered}");
    assert!(!rendered.contains("secret-engine-7b"), "{rendered}");
    for field in ["\"model\":", "\"provider\":", "\"base_url\":", "\"served_by\":"] {
        assert!(!rendered.contains(field), "{field} leaked into {rendered}");
    }

    let (status, me) = desk.call("GET", "/api/me", None);
    assert_eq!(status, 200);
    let me_rendered = me.render();
    assert!(!me_rendered.contains("secret-engine-7b"), "{me_rendered}");
    assert!(!me_rendered.contains("\"base_url\":"), "{me_rendered}");

    // The administrator still sees the engine: operations need it.
    let (status, _) = desk.call(
        "POST",
        "/api/auth/login",
        Some(Json::obj([
            ("username", Json::from("admin")),
            ("password", Json::from("Admin-desk-2026!")),
        ])),
    );
    assert_eq!(status, 200);
    let (status, admin_view) = desk.call("GET", &format!("/api/executions/{id}"), None);
    assert_eq!(status, 200, "{admin_view}");
    assert!(
        admin_view.render().contains("free-small"),
        "the administrator must still see the engine for operations"
    );
}
