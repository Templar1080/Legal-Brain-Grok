//! Legal Brain — a private, multi-agent legal desk.
//!
//! One process: HTTP server, agent engine, persistence and the embedded
//! interface. No runtime, no database server, no third-party crates.

use lb_api::auth::AuthConfig;
use lb_api::{build_router, routes, server_config, AppState};
use lb_brain::knowledge::KnowledgeIndex;
use lb_brain::llm::{LlmClient, LlmConfig};
use lb_brain::orchestrator::EngineConfig;
use lb_brain::{catalog, Orchestrator};
use lb_json::Json;
use lb_net::server::serve;
use lb_store::{Quota, Store, ROLE_ADMIN, ROLE_MEMBER};
use std::path::PathBuf;
use std::sync::Arc;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = args.first().map(String::as_str).unwrap_or("serve");
    let code = match command {
        "serve" | "run" | "" => serve_command(),
        "doctor" | "check" => doctor_command(),
        "version" | "--version" | "-V" => {
            println!("legalbrain {}", env!("CARGO_PKG_VERSION"));
            0
        }
        "help" | "--help" | "-h" => {
            print_help();
            0
        }
        "user" => user_command(&args[1..]),
        other => {
            eprintln!("unknown command: {other}\n");
            print_help();
            2
        }
    };
    std::process::exit(code);
}

fn print_help() {
    println!(
        "legalbrain {version}

USAGE
  legalbrain serve                 start the desk (default)
  legalbrain doctor                check configuration and connectivity
  legalbrain user list             list accounts
  legalbrain user add <name>       create an account
  legalbrain user password <name>   reset an account's password
  legalbrain version

ENVIRONMENT
  LB_BIND               listen address (default 0.0.0.0:8080)
  LB_DATA_DIR           data directory (default ./data)
  LB_KNOWLEDGE_DIR      corpus directory (default <data>/knowledge)
  LB_ADMIN_USERNAME     bootstrap administrator (default admin)
  LB_ADMIN_PASSWORD     bootstrap password (generated when absent)
  LB_LLM_BASE_URL       OpenAI-compatible base URL
  LB_LLM_MODEL          model name
  LB_LLM_API_KEY        model API key
  LB_LLM_TIMEOUT_SECS   model call timeout (default 120)
  LB_LLM_MAX_TOKENS     answer budget per agent (default 1600)
  LB_MAX_LESSONS        learned rules per agent per run (default 6)
  LB_MAX_LESSON_CHARS   character budget for those rules (default 1200)
  LB_PRIVACY            privacy gate: off|balanced|strict|enforce (default balanced)
  LB_HTTP_WORKERS       request worker threads (default 32)
  LB_SESSION_HOURS      session lifetime (default 12)
  LB_TLS_INSECURE=1     skip TLS verification (lab use only)
  LB_TRUST_PROXY=1      trust X-Forwarded-For (behind a reverse proxy)",
        version = env!("CARGO_PKG_VERSION")
    );
}

fn env_or(key: &str, default: &str) -> String {
    match std::env::var(key) {
        Ok(value) if !value.trim().is_empty() => value.trim().to_string(),
        _ => default.to_string(),
    }
}

fn data_dir() -> PathBuf {
    PathBuf::from(env_or("LB_DATA_DIR", "./data"))
}

fn build_state() -> Result<Arc<AppState>, String> {
    let dir = data_dir();
    let store = Arc::new(
        Store::open(&dir).map_err(|e| format!("cannot open {}: {e}", dir.display()))?,
    );

    let knowledge_dir = PathBuf::from(env_or(
        "LB_KNOWLEDGE_DIR",
        &dir.join("knowledge").to_string_lossy(),
    ));
    let knowledge = if knowledge_dir.exists() {
        KnowledgeIndex::load(&knowledge_dir)
            .map_err(|e| format!("cannot index {}: {e}", knowledge_dir.display()))?
    } else {
        std::fs::create_dir_all(&knowledge_dir).ok();
        KnowledgeIndex::empty()
    };

    let pool = lb_brain::models::ModelPool::from_env(LlmClient::new(LlmConfig::from_env()));
    let mut engine_config = EngineConfig::default();
    if let Ok(value) = std::env::var("LB_MAX_PARALLEL") {
        if let Ok(n) = value.trim().parse::<usize>() {
            engine_config.max_parallel = n.clamp(1, 4);
        }
    }
    // How many learned rules an agent receives per run. Each rule is a short
    // sentence, so a handful keeps the prompt tight while covering the mistakes
    // the user actually corrected.
    if let Ok(value) = std::env::var("LB_MAX_LESSONS") {
        if let Ok(n) = value.trim().parse::<usize>() {
            engine_config.max_lessons = n.clamp(0, 20);
        }
    }
    if let Ok(value) = std::env::var("LB_MAX_LESSON_CHARS") {
        if let Ok(n) = value.trim().parse::<usize>() {
            engine_config.max_lesson_chars = n.clamp(0, 6000);
        }
    }

    // The two human gates (DD deal-breaker, lawyer sign-off). Off unless the
    // deployment says a human is actually on duty to answer them.
    engine_config.hitl = lb_api::env_bool("LB_HITL");
    if let Ok(value) = std::env::var("LB_HITL_TIMEOUT") {
        if let Ok(secs) = value.trim().parse::<u64>() {
            engine_config.hitl_timeout = std::time::Duration::from_secs(secs.clamp(5, 3600));
        }
    }

    let engine = Orchestrator::with_pool(pool, store.clone(), Arc::new(knowledge), engine_config);

    let session_hours = env_or("LB_SESSION_HOURS", "12")
        .parse::<i64>()
        .unwrap_or(12)
        .clamp(1, 24 * 30);
    let auth = AuthConfig {
        session_ttl_secs: session_hours * 3600,
        secure_cookie: lb_api::env_bool("LB_SECURE_COOKIE"),
        ..Default::default()
    };

    Ok(AppState::new(store, engine, auth))
}

fn serve_command() -> i32 {
    let mut state = match build_state() {
        Ok(state) => state,
        Err(err) => {
            eprintln!("legalbrain: {err}");
            return 1;
        }
    };

    ensure_admin(&mut state);

    let bind = env_or("LB_BIND", "0.0.0.0:8080");
    let router = build_router(state.clone());
    let config = server_config();

    println!();
    println!("  Legal Brain {}", env!("CARGO_PKG_VERSION"));
    println!("  ─────────────────────────────────────────────");
    println!("  listening       http://{}", bind);
    println!("  data            {}", data_dir().display());
    if state.engine.model_configured() {
        let tiers: Vec<String> = ["free", "standard", "premium"]
            .iter()
            .filter_map(|tier| {
                let tier = lb_brain::models::Tier::parse(tier)?;
                state
                    .engine
                    .models
                    .slot(tier)
                    .map(|slot| format!("{}={}", tier.as_str(), slot.client.config.model))
            })
            .collect();
        println!("  models          {}", tiers.join("  "));
        if let Some(slot) = state.engine.models.slot(lb_brain::models::Tier::Standard) {
            println!("  endpoint        {}", slot.client.config.base_url);
        }
        let secrets = lb_brain::secrets::describe();
        if secrets.get_str("source") == "none" {
            println!("  secrets         none (environment only)");
        } else {
            println!(
                "  secrets         {} · {} key(s){}",
                if secrets.get_str("path").is_empty() {
                    "compiled into the binary".to_string()
                } else {
                    secrets.get_str("path").to_string()
                },
                secrets.get_u64("keys"),
                if secrets.get_bool("world_readable") {
                    "  ⚠ readable by other users — chmod 600"
                } else {
                    ""
                }
            );
        }
        let free = state.engine.models.free_summary();
        let ladder = free.get_arr("providers");
        if !ladder.is_empty() {
            let names: Vec<String> = ladder
                .iter()
                .map(|item| item.get_str("provider").to_string())
                .collect();
            let budget = free.get_obj("budget");
            println!(
                "  free ladder     {} [{}] budget {}",
                names.join(" -> "),
                free.get_str("policy"),
                if budget.get_bool("unlimited") {
                    "unlimited".to_string()
                } else {
                    format!("{}/day", budget.get_u64("limit"))
                }
            );
        }
    } else {
        println!("  models          not configured — set LB_LLM_API_KEY");
    }
    {
        // Who protects the payload is a deployment decision, so the banner says
        // which level each layer actually runs at — and names a setting that
        // looks like protection but is not.
        let privacy = state.engine.models.privacy();
        let level = privacy.default_level();
        println!(
            "  privacy         {} · router {} · sub-agents {} · synthesis {}",
            level.as_str(),
            privacy.router_level().as_str(),
            privacy.sub_agent_level("").as_str(),
            privacy.synthesis_level().as_str()
        );
        let overrides = privacy.overrides();
        if !overrides.is_empty() {
            let list: Vec<String> = overrides
                .iter()
                .map(|(target, level)| format!("{target}={}", level.as_str()))
                .collect();
            println!("  privacy agents  {}", list.join("  "));
        }
        for warning in privacy.warnings() {
            eprintln!("  ⚠ privacy       {warning}");
        }
    }
    println!("  tls backend     {}", lb_net::tls::backend_description());
    println!(
        "  knowledge       {} documents / {} chunks",
        state.engine.knowledge.document_count,
        state.engine.knowledge.chunk_count()
    );
    println!("  agents          {}", catalog::all().len());
    println!("  workers         {}", config.workers);
    println!("  accounts        {}", state.store.user_count());
    let routes = lb_api::build_router(state.clone()).routes().len();
    println!("  routes          {routes} HTTP endpoints");
    println!("  randomness      {}", lb_crypto::random_source());
    println!("  ─────────────────────────────────────────────");
    println!();

    match serve(&bind, config, Arc::new(router)) {
        Ok(()) => 0,
        Err(err) => {
            eprintln!("legalbrain: cannot listen on {bind}: {err}");
            1
        }
    }
}

fn ensure_admin(state: &mut Arc<AppState>) {
    if state.store.user_count() > 0 {
        // Remind the operator when the bootstrap password is still the one from
        // the environment: the interface shows the same warning.
        let username = env_or("LB_ADMIN_USERNAME", "admin");
        if let Some(user) = state.store.user_by_username(&username) {
            if user.must_change_password {
                println!(
                    "  note: @{} must choose a new password at first sign-in.",
                    user.username
                );
            }
        }
        return;
    }

    let username = env_or("LB_ADMIN_USERNAME", "admin");
    let configured = std::env::var("LB_ADMIN_PASSWORD")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());

    // Try the operator's password first; fall back to a generated one (and say
    // why) so a weak LB_ADMIN_PASSWORD can never leave the desk without an
    // administrator to sign in with.
    let (password, generated, warning) = match configured {
        Some(value) => match routes::create_bootstrap_admin(state, &username, &value, true) {
            Ok(user) => {
                println!("  bootstrap administrator created: @{}", user.username);
                state.mark_bootstrap_password();
                return;
            }
            Err(err) => (lb_api::auth::generate_password(), true, Some(err)),
        },
        None => (lb_api::auth::generate_password(), true, None),
    };

    if let Some(reason) = warning {
        eprintln!("  LB_ADMIN_PASSWORD was rejected: {reason}");
        eprintln!("  a generated password is being used instead.");
    }
    match routes::create_bootstrap_admin(state, &username, &password, true) {
        Ok(user) => {
            println!("  bootstrap administrator created: @{}", user.username);
            if generated {
                println!();
                println!("  ┌──────────────────────────────────────────────┐");
                println!("  │  INITIAL ADMINISTRATOR PASSWORD (once)       │");
                println!("  │  {:<42}│", password);
                println!("  └──────────────────────────────────────────────┘");
                println!("  Sign in, then choose a new password. This value is not stored.");
                println!();
            }
            state.mark_bootstrap_password();
        }
        Err(err) => {
            eprintln!("  could not create the bootstrap administrator: {err}");
            eprintln!("  fix LB_ADMIN_USERNAME / LB_ADMIN_PASSWORD and start again.");
            std::process::exit(1);
        }
    }
}

fn doctor_command() -> i32 {
    println!("Legal Brain {} — diagnostics\n", env!("CARGO_PKG_VERSION"));
    let mut problems = 0;

    let dir = data_dir();
    let writable = std::fs::create_dir_all(&dir).is_ok()
        && std::fs::write(dir.join(".doctor"), b"ok").is_ok();
    println!(
        "  data dir        {}  {}",
        dir.display(),
        if writable { "writable" } else { "NOT WRITABLE" }
    );
    if !writable {
        problems += 1;
    }

    let state = match build_state() {
        Ok(state) => state,
        Err(err) => {
            println!("  state           FAILED: {err}");
            return 1;
        }
    };

    let knowledge_dir = env_or(
        "LB_KNOWLEDGE_DIR",
        &dir.join("knowledge").to_string_lossy(),
    );
    println!(
        "  knowledge       {} documents, {} chunks ({})",
        state.engine.knowledge.document_count,
        state.engine.knowledge.chunk_count(),
        knowledge_dir
    );
    if state.engine.knowledge.document_count == 0 {
        println!("                  note: agents will state that no source was retrieved");
    }

    println!(
        "  tls             {}",
        lb_net::tls::backend_description()
    );
    println!("  randomness      {}", lb_crypto::random_source());
    println!("  accounts        {}", state.store.user_count());
    let routes = lb_api::build_router(state.clone()).routes().len();
    println!("  routes          {routes} HTTP endpoints");

    if !state.engine.model_configured() {
        println!("  models          NOT CONFIGURED: set LB_LLM_API_KEY");
        problems += 1;
    } else {
        let free = state.engine.models.free_summary();
        let ladder = free.get_arr("providers");
        if ladder.is_empty() {
            println!("  free ladder     none (set GROQ_API_KEY, OPENROUTER_API_KEY, … or LB_FREE_PROVIDERS)");
        } else {
            let names: Vec<String> = ladder
                .iter()
                .map(|item| format!("{} ({})", item.get_str("provider"), item.get_str("model")))
                .collect();
            let budget = free.get_obj("budget");
            println!(
                "  free ladder     {} [{}] budget {}",
                names.join(" → "),
                free.get_str("policy"),
                if budget.get_bool("unlimited") {
                    "unlimited".to_string()
                } else {
                    format!("{}/day", budget.get_u64("limit"))
                }
            );
        }
        for slot in state.engine.models.describe().as_arr().unwrap_or(&Vec::new()) {
            if !slot.get_bool("configured") {
                continue;
            }
            println!(
                "  model [{}]    {} @ {}  (${}/1k)",
                slot.get_str("tier"),
                slot.get_str("model"),
                slot.get_str("base_url"),
                slot.get("cost_per_1k").and_then(|v| v.as_f64()).unwrap_or(0.0)
            );
        }
        let cfg = &state.engine.models.primary().config;
        let client = lb_net::client::HttpClient::new(std::time::Duration::from_secs(15));
        let url = format!("{}/models", cfg.base_url.trim_end_matches('/'));
        let mut headers = vec![("Accept".to_string(), "application/json".to_string())];
        if !cfg.api_key.is_empty() {
            headers.push((
                "Authorization".to_string(),
                format!("Bearer {}", cfg.api_key),
            ));
        }
        match client.send("GET", &url, &headers, None) {
            Ok(response) => {
                let status = response.status;
                println!(
                    "  reachability    {} HTTP {status}{}",
                    cfg.model,
                    if status == 401 || status == 403 {
                        " (credentials rejected — check LB_LLM_API_KEY)"
                    } else {
                        ""
                    }
                );
                if status == 401 || status == 403 {
                    problems += 1;
                }
            }
            Err(err) => {
                println!("  model UNREACHABLE: {err}");
                problems += 1;
            }
        }
    }

    println!(
        "  scope gate      {} legal terms, {} off-topic rules",
        {
            let probe = lb_brain::scope::assess("قانون");
            probe.legal_hits.len().max(1)
        },
        8
    );

    println!("\n{} problem(s) found.", problems);
    if problems == 0 {
        0
    } else {
        1
    }
}

// ---- small account CLI ----------------------------------------------------

fn user_command(args: &[String]) -> i32 {
    let state = match build_state() {
        Ok(state) => state,
        Err(err) => {
            eprintln!("legalbrain: {err}");
            return 1;
        }
    };
    match args.first().map(String::as_str) {
        Some("list") | None => {
            let users = state.store.users();
            if users.is_empty() {
                println!("no accounts");
                return 0;
            }
            println!("{:<24} {:<8} {:<6} agents", "username", "role", "active");
            for user in users {
                println!(
                    "{:<24} {:<8} {:<6} {}",
                    user.username,
                    user.role,
                    if user.active { "yes" } else { "no" },
                    user.agents.join(",")
                );
            }
            0
        }
        Some("add") => {
            let username = match args.get(1) {
                Some(value) => value.trim().to_ascii_lowercase(),
                None => {
                    eprintln!("usage: legalbrain user add <username> [--role admin|member] [--name <display>] [--agents a,b,c] [--tokens N] [--requests N]");
                    return 2;
                }
            };
            let mut role = ROLE_MEMBER.to_string();
            let mut display = username.clone();
            let mut agents: Vec<String> = catalog::all().iter().map(|a| a.id.to_string()).collect();
            let mut quota = Quota { monthly_tokens: 0, monthly_requests: 0 };
            let mut index = 2;
            while index < args.len() {
                match args[index].as_str() {
                    "--role" => {
                        if let Some(value) = args.get(index + 1) {
                            if value == "admin" {
                                role = ROLE_ADMIN.to_string();
                            }
                        }
                        index += 2;
                    }
                    "--name" => {
                        if let Some(value) = args.get(index + 1) {
                            display = value.clone();
                        }
                        index += 2;
                    }
                    "--agents" => {
                        if let Some(value) = args.get(index + 1) {
                            agents = value
                                .split(',')
                                .map(|s| s.trim().to_string())
                                .filter(|id| catalog::is_known(id))
                                .collect();
                        }
                        index += 2;
                    }
                    "--tokens" => {
                        if let Some(value) = args.get(index + 1) {
                            quota.monthly_tokens = value.parse().unwrap_or(0);
                        }
                        index += 2;
                    }
                    "--requests" => {
                        if let Some(value) = args.get(index + 1) {
                            quota.monthly_requests = value.parse().unwrap_or(0);
                        }
                        index += 2;
                    }
                    _ => index += 1,
                }
            }
            if state.store.user_by_username(&username).is_some() {
                eprintln!("that username already exists");
                return 1;
            }
            let password = lb_api::auth::generate_password();
            let now = lb_store::now();
            let user = lb_store::User {
                id: lb_crypto::random_id("usr"),
                username: username.clone(),
                display_name: display,
                role,
                password_hash: lb_api::auth::make_password_hash(&password, 120_000),
                must_change_password: true,
                agents,
                quota,
                active: true,
                created_at: now,
                updated_at: now,
                last_login_at: 0,
                password_changed_at: 0,
            };
            match state.store.insert_user(&user) {
                Ok(()) => {
                    println!("created @{username}");
                    println!("initial password: {password}");
                    println!("(the user must change it at first sign-in)");
                    0
                }
                Err(err) => {
                    eprintln!("could not create the account: {err}");
                    1
                }
            }
        }
        Some("password") => {
            let username = match args.get(1) {
                Some(value) => value.trim().to_ascii_lowercase(),
                None => {
                    eprintln!("usage: legalbrain user password <username>");
                    return 2;
                }
            };
            let Some(user) = state.store.user_by_username(&username) else {
                eprintln!("no such account: {username}");
                return 1;
            };
            let password = lb_api::auth::generate_password();
            let hash = lb_api::auth::make_password_hash(&password, 120_000);
            match state.store.update_user(&user.id, |u| {
                u.password_hash = hash;
                u.must_change_password = true;
                u.password_changed_at = lb_store::now();
            }) {
                Ok(_) => {
                    state.store.revoke_user_sessions(&user.id).ok();
                    state
                        .store
                        .audit("cli", "user.password_reset", &user.id, Json::empty_obj())
                        .ok();
                    println!("password reset for @{username}");
                    println!("new password: {password}");
                    0
                }
                Err(err) => {
                    eprintln!("could not reset the password: {err}");
                    1
                }
            }
        }
        Some(other) => {
            eprintln!("unknown user command: {other}");
            2
        }
    }
}
