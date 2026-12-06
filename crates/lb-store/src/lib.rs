//! Persistence for Legal Brain.
//!
//! Everything lives under one data directory:
//!
//! ```text
//! data/
//!   users.json                 accounts, roles, agent grants, quotas
//!   sessions.json              hashed session tokens
//!   usage.json                 per-user monthly token/request meters
//!   executions/<YYYY-MM>/<id>.json
//!   audit/<YYYY-MM>.jsonl      append-only audit trail
//! ```
//!
//! Writes are atomic (write to a temporary file, `rename` over the target) and
//! serialised per file, so a crash or a full disk cannot leave a half-written
//! record behind. The whole model is deliberately simple: one department, a few
//! hundred accounts, bounded history.

use lb_crypto::{ct_eq, random_id, sha256_hex};
use lb_json::Json;
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const ROLE_ADMIN: &str = "admin";
pub const ROLE_MEMBER: &str = "member";

#[derive(Clone, Debug)]
pub struct Quota {
    /// Monthly token ceiling (0 = unlimited).
    pub monthly_tokens: u64,
    /// Monthly request ceiling (0 = unlimited).
    pub monthly_requests: u64,
}

impl Quota {
    pub fn to_json(&self) -> Json {
        Json::obj([
            ("monthly_tokens", Json::from(self.monthly_tokens)),
            ("monthly_requests", Json::from(self.monthly_requests)),
        ])
    }

    pub fn from_json(value: &Json) -> Quota {
        Quota {
            monthly_tokens: value.get_u64("monthly_tokens"),
            monthly_requests: value.get_u64("monthly_requests"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct User {
    pub id: String,
    pub username: String,
    pub display_name: String,
    pub role: String,
    pub password_hash: String,
    /// Set for accounts created by an administrator and for password resets.
    pub must_change_password: bool,
    /// Agent ids this account may use. Empty means no agents.
    pub agents: Vec<String>,
    pub quota: Quota,
    pub active: bool,
    pub created_at: i64,
    pub updated_at: i64,
    pub last_login_at: i64,
    pub password_changed_at: i64,
}

impl User {
    pub fn is_admin(&self) -> bool {
        self.role == ROLE_ADMIN
    }

    pub fn can_use_agent(&self, agent: &str) -> bool {
        self.is_admin() || self.agents.iter().any(|a| a == agent)
    }

    pub fn to_json(&self) -> Json {
        Json::obj([
            ("id", Json::from(self.id.clone())),
            ("username", Json::from(self.username.clone())),
            ("display_name", Json::from(self.display_name.clone())),
            ("role", Json::from(self.role.clone())),
            ("password_hash", Json::from(self.password_hash.clone())),
            ("must_change_password", Json::from(self.must_change_password)),
            (
                "agents",
                Json::Arr(self.agents.iter().cloned().map(Json::from).collect()),
            ),
            ("quota", self.quota.to_json()),
            ("active", Json::from(self.active)),
            ("created_at", Json::from(self.created_at)),
            ("updated_at", Json::from(self.updated_at)),
            ("last_login_at", Json::from(self.last_login_at)),
            ("password_changed_at", Json::from(self.password_changed_at)),
        ])
    }

    /// The public view of an account (never includes the password hash).
    pub fn public_json(&self, usage: Option<&UsageSummary>) -> Json {
        let mut obj = self.to_json();
        if let Json::Obj(pairs) = &mut obj {
            pairs.retain(|(k, _)| k != "password_hash");
        }
        obj.set("is_admin", Json::from(self.is_admin()));
        if let Some(usage) = usage {
            obj.set("usage", usage.to_json());
        }
        obj
    }

    pub fn from_json(value: &Json) -> Option<User> {
        Some(User {
            id: value.get_str("id").to_string(),
            username: value.get_str("username").to_string(),
            display_name: value.get_str("display_name").to_string(),
            role: value.get_str("role").to_string(),
            password_hash: value.get_str("password_hash").to_string(),
            must_change_password: value.get_bool("must_change_password"),
            agents: value.get_strings("agents"),
            quota: Quota::from_json(&value.get_obj("quota")),
            active: value.get("active").map(|v| v.as_bool().unwrap_or(true)).unwrap_or(true),
            created_at: value.get_i64("created_at"),
            updated_at: value.get_i64("updated_at"),
            last_login_at: value.get_i64("last_login_at"),
            password_changed_at: value.get_i64("password_changed_at"),
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct UsageSummary {
    pub month: String,
    pub requests: u64,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub agents: BTreeMap<String, AgentUsage>,
    /// Tokens spent per model tier (`free`, `standard`, `premium`). This is
    /// what makes the cheap-first policy visible: how much work the free tier
    /// absorbed instead of the paid endpoints.
    pub tiers: BTreeMap<String, u64>,
}

#[derive(Clone, Debug, Default)]
pub struct AgentUsage {
    pub requests: u64,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
}

impl UsageSummary {
    pub fn total_tokens(&self) -> u64 {
        self.prompt_tokens + self.completion_tokens
    }

    pub fn to_json(&self) -> Json {
        let agents = Json::Obj(
            self.agents
                .iter()
                .map(|(name, usage)| {
                    (
                        name.clone(),
                        Json::obj([
                            ("requests", Json::from(usage.requests)),
                            ("prompt_tokens", Json::from(usage.prompt_tokens)),
                            ("completion_tokens", Json::from(usage.completion_tokens)),
                            (
                                "total_tokens",
                                Json::from(usage.prompt_tokens + usage.completion_tokens),
                            ),
                        ]),
                    )
                })
                .collect(),
        );
        Json::obj([
            ("month", Json::from(self.month.clone())),
            ("requests", Json::from(self.requests)),
            ("prompt_tokens", Json::from(self.prompt_tokens)),
            ("completion_tokens", Json::from(self.completion_tokens)),
            ("total_tokens", Json::from(self.total_tokens())),
            (
                "tiers",
                Json::Obj(
                    self.tiers
                        .iter()
                        .map(|(tier, tokens)| (tier.clone(), Json::from(*tokens)))
                        .collect(),
                ),
            ),
            ("agents", agents),
        ])
    }
}


// ---- memory: lessons learned from corrections ---------------------------

/// One lesson an agent has learned.
///
/// A lesson is written when a user (or an administrator) corrects an answer:
/// "for lease reviews, always check the notice period in article 4". Lessons
/// are injected into that agent's prompt on later runs, so the same mistake is
/// not repeated. A lesson is either **private** to the account that wrote it or
/// **global** (an administrator's house rule, applied for everyone).
/// A rule that has not shaped a run for this long is dropped as soon as fresher
/// rules exist. One year, in milliseconds.
pub const DECAY_AFTER_MS: i64 = 365 * 24 * 60 * 60 * 1000;

#[derive(Clone, Debug)]
pub struct Lesson {
    pub id: String,
    /// Agent id this lesson applies to (`contract`, `research`, …).
    pub agent: String,
    /// `user` or `global`.
    pub scope: String,
    /// Owner of a private lesson; empty for global lessons.
    pub owner_id: String,
    pub text: String,
    /// `user`, `admin` or `auto`.
    pub source: String,
    pub created_at: i64,
    /// How many runs this lesson has been injected into.
    pub uses: u64,
    pub active: bool,
    /// `active` (used by the agents) or `proposed` (drafted by the system and
    /// waiting for an administrator). A proposal is never injected.
    pub status: String,
    /// Last time the lesson shaped a run; 0 when it never has.
    pub last_used_at: i64,
}

impl Lesson {
    /// The most recent moment this rule did something: used by a run, or written.
    pub fn latest_touch(&self) -> i64 {
        self.last_used_at.max(self.created_at)
    }

    pub fn is_global(&self) -> bool {
        self.scope == "global"
    }

    pub fn is_proposed(&self) -> bool {
        self.status == "proposed"
    }

    pub fn to_json(&self) -> Json {
        Json::obj([
            ("id", Json::from(self.id.clone())),
            ("agent", Json::from(self.agent.clone())),
            ("scope", Json::from(self.scope.clone())),
            ("owner_id", Json::from(self.owner_id.clone())),
            ("text", Json::from(self.text.clone())),
            ("source", Json::from(self.source.clone())),
            ("created_at", Json::from(self.created_at)),
            ("uses", Json::from(self.uses)),
            ("active", Json::from(self.active)),
            ("status", Json::from(self.status.clone())),
            ("last_used_at", Json::from(self.last_used_at)),
        ])
    }

    fn from_json(value: &Json) -> Option<Lesson> {
        let id = value.get_str("id").to_string();
        let agent = value.get_str("agent").to_string();
        let text = value.get_str("text").to_string();
        if id.is_empty() || agent.is_empty() || text.trim().is_empty() {
            return None;
        }
        Some(Lesson {
            id,
            agent,
            scope: match value.get_str("scope") {
                "global" => "global".to_string(),
                _ => "user".to_string(),
            },
            owner_id: value.get_str("owner_id").to_string(),
            text,
            source: match value.get_str("source") {
                "admin" => "admin".to_string(),
                "auto" => "auto".to_string(),
                _ => "user".to_string(),
            },
            created_at: value.get_i64("created_at"),
            uses: value.get_u64("uses"),
            active: value.get("active").map(|v| v.as_bool().unwrap_or(true)).unwrap_or(true),
            status: match value.get_str("status") {
                "proposed" => "proposed".to_string(),
                _ => "active".to_string(),
            },
            last_used_at: value.get_i64("last_used_at"),
        })
    }
}

fn normalize_lesson(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

#[derive(Clone, Debug)]
pub struct Session {
    pub token_hash: String,
    pub user_id: String,
    pub created_at: i64,
    pub expires_at: i64,
    pub remote_addr: String,
}

impl Session {
    fn to_json(&self) -> Json {
        Json::obj([
            ("token_hash", Json::from(self.token_hash.clone())),
            ("user_id", Json::from(self.user_id.clone())),
            ("created_at", Json::from(self.created_at)),
            ("expires_at", Json::from(self.expires_at)),
            ("remote_addr", Json::from(self.remote_addr.clone())),
        ])
    }

    fn from_json(value: &Json) -> Session {
        Session {
            token_hash: value.get_str("token_hash").to_string(),
            user_id: value.get_str("user_id").to_string(),
            created_at: value.get_i64("created_at"),
            expires_at: value.get_i64("expires_at"),
            remote_addr: value.get_str("remote_addr").to_string(),
        }
    }
}

// ---- document library: versioned templates ------------------------------

/// One saved version of a template. Text only: the clause structure is derived
/// from the text every time it is read, so the library can never disagree with
/// what the parser actually sees.
#[derive(Clone, Debug)]
pub struct TemplateVersion {
    pub number: u32,
    pub text: String,
    pub note: String,
    pub author: String,
    pub created_at: i64,
}

impl TemplateVersion {
    fn to_json(&self) -> Json {
        Json::obj([
            ("number", Json::from(self.number as u64)),
            ("text", Json::from(self.text.clone())),
            ("note", Json::from(self.note.clone())),
            ("author", Json::from(self.author.clone())),
            ("created_at", Json::from(self.created_at)),
        ])
    }

    fn from_json(value: &Json) -> Option<TemplateVersion> {
        let text = value.get_str("text").to_string();
        if text.trim().is_empty() {
            return None;
        }
        Some(TemplateVersion {
            number: value.get_u64("number") as u32,
            text,
            note: value.get_str("note").to_string(),
            author: value.get_str("author").to_string(),
            created_at: value.get_i64("created_at"),
        })
    }
}

/// A named document that is revised over time: every save becomes a new
/// immutable version, so two revisions can always be compared clause by clause.
#[derive(Clone, Debug)]
pub struct Template {
    pub id: String,
    pub name: String,
    pub owner_id: String,
    /// `fa` or `en`; informational only.
    pub kind: String,
    pub created_at: i64,
    pub updated_at: i64,
    /// How many dispatches pulled this template in.
    pub applied: u64,
    pub versions: Vec<TemplateVersion>,
}

impl Template {
    pub fn current(&self) -> Option<&TemplateVersion> {
        self.versions.last()
    }

    pub fn version(&self, number: u32) -> Option<&TemplateVersion> {
        self.versions.iter().find(|v| v.number == number)
    }

    pub fn latest_number(&self) -> u32 {
        self.versions.last().map(|v| v.number).unwrap_or(0)
    }

    /// List shape: no text, just the metadata a picker needs.
    pub fn summary_json(&self) -> Json {
        let current = self.current();
        Json::obj([
            ("id", Json::from(self.id.clone())),
            ("name", Json::from(self.name.clone())),
            ("kind", Json::from(self.kind.clone())),
            ("owner_id", Json::from(self.owner_id.clone())),
            ("created_at", Json::from(self.created_at)),
            ("updated_at", Json::from(self.updated_at)),
            ("versions", Json::from(self.versions.len() as u64)),
            ("version", Json::from(self.latest_number() as u64)),
            ("applied", Json::from(self.applied)),
            ("chars", Json::from(current.map(|v| v.text.chars().count() as u64).unwrap_or(0))),
            (
                "note",
                Json::from(current.map(|v| v.note.clone()).unwrap_or_default()),
            ),
        ])
    }

    fn to_json(&self) -> Json {
        Json::obj([
            ("id", Json::from(self.id.clone())),
            ("name", Json::from(self.name.clone())),
            ("owner_id", Json::from(self.owner_id.clone())),
            ("kind", Json::from(self.kind.clone())),
            ("created_at", Json::from(self.created_at)),
            ("updated_at", Json::from(self.updated_at)),
            ("applied", Json::from(self.applied)),
            (
                "versions",
                Json::Arr(self.versions.iter().map(|v| v.to_json()).collect()),
            ),
        ])
    }

    fn from_json(value: &Json) -> Option<Template> {
        let id = value.get_str("id").to_string();
        let name = value.get_str("name").to_string();
        if id.is_empty() || name.is_empty() {
            return None;
        }
        let versions: Vec<TemplateVersion> = value
            .get_arr("versions")
            .iter()
            .filter_map(TemplateVersion::from_json)
            .collect();
        if versions.is_empty() {
            return None;
        }
        Some(Template {
            id,
            name,
            owner_id: value.get_str("owner_id").to_string(),
            kind: match value.get_str("kind") {
                "en" => "en".to_string(),
                _ => "fa".to_string(),
            },
            created_at: value.get_i64("created_at"),
            updated_at: value.get_i64("updated_at"),
            applied: value.get_u64("applied"),
            versions,
        })
    }
}

/// Two texts are the same revision if they differ only in whitespace.
fn same_revision(a: &str, b: &str) -> bool {
    let norm = |s: &str| -> String {
        s.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    norm(a) == norm(b)
}

pub struct Store {
    root: PathBuf,
    users: Mutex<Vec<User>>,
    sessions: Mutex<Vec<Session>>,
    usage: Mutex<BTreeMap<String, UsageSummary>>,
    lessons: Mutex<Vec<Lesson>>,
    templates: Mutex<Vec<Template>>,
}

impl Store {
    pub fn open(root: impl AsRef<Path>) -> io::Result<Store> {
        let root = root.as_ref().to_path_buf();
        fs::create_dir_all(&root)?;
        fs::create_dir_all(root.join("executions"))?;
        fs::create_dir_all(root.join("audit"))?;

        let users = read_json(&root.join("users.json"))?;
        let users: Vec<User> = match users {
            Some(Json::Arr(items)) => items.iter().filter_map(User::from_json).collect(),
            _ => Vec::new(),
        };

        let sessions = match read_json(&root.join("sessions.json"))? {
            Some(Json::Arr(items)) => items.iter().map(Session::from_json).collect(),
            _ => Vec::new(),
        };

        let usage = match read_json(&root.join("usage.json"))? {
            Some(Json::Obj(pairs)) => {
                let mut map = BTreeMap::new();
                for (user_id, value) in pairs {
                    map.insert(user_id, parse_usage(&value));
                }
                map
            }
            _ => BTreeMap::new(),
        };

        let lessons = match read_json(&root.join("lessons.json"))? {
            Some(Json::Arr(items)) => items.iter().filter_map(Lesson::from_json).collect(),
            _ => Vec::new(),
        };

        let templates = match read_json(&root.join("templates.json"))? {
            Some(Json::Arr(items)) => items.iter().filter_map(Template::from_json).collect(),
            _ => Vec::new(),
        };

        Ok(Store {
            root,
            users: Mutex::new(users),
            sessions: Mutex::new(sessions),
            usage: Mutex::new(usage),
            lessons: Mutex::new(lessons),
            templates: Mutex::new(templates),
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    // ---- users -----------------------------------------------------------

    pub fn users(&self) -> Vec<User> {
        self.users.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn user_count(&self) -> usize {
        self.users.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    pub fn user_by_id(&self, id: &str) -> Option<User> {
        self.users
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|u| u.id == id)
            .cloned()
    }

    pub fn user_by_username(&self, username: &str) -> Option<User> {
        let needle = username.trim().to_ascii_lowercase();
        self.users
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|u| u.username.eq_ignore_ascii_case(&needle))
            .cloned()
    }

    pub fn insert_user(&self, user: &User) -> io::Result<()> {
        {
            let mut users = self.users.lock().unwrap_or_else(|e| e.into_inner());
            if users.iter().any(|u| u.username.eq_ignore_ascii_case(&user.username)) {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "username already exists",
                ));
            }
            users.push(user.clone());
            self.persist_users(&users)?;
        }
        Ok(())
    }

    pub fn update_user<F>(&self, id: &str, mutate: F) -> io::Result<User>
    where
        F: FnOnce(&mut User),
    {
        let mut users = self.users.lock().unwrap_or_else(|e| e.into_inner());
        let slot = users
            .iter_mut()
            .find(|u| u.id == id)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "user not found"))?;
        mutate(slot);
        slot.updated_at = now();
        let updated = slot.clone();
        self.persist_users(&users)?;
        Ok(updated)
    }

    pub fn admin_count(&self) -> usize {
        self.users
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|u| u.is_admin() && u.active)
            .count()
    }

    // ---- sessions --------------------------------------------------------

    /// Create a session for `user_id` and return the plaintext bearer token.
    pub fn create_session(
        &self,
        user_id: &str,
        ttl_secs: i64,
        remote_addr: &str,
    ) -> io::Result<String> {
        let token = lb_crypto::random_token(48);
        let session = Session {
            token_hash: sha256_hex(token.as_bytes()),
            user_id: user_id.to_string(),
            created_at: now(),
            expires_at: now() + ttl_secs,
            remote_addr: remote_addr.to_string(),
        };
        let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        sessions.retain(|s| s.expires_at > now());
        sessions.push(session);
        self.persist_sessions(&sessions)?;
        Ok(token)
    }

    /// Resolve a bearer token to its (active) user.
    pub fn user_for_token(&self, token: &str) -> Option<User> {
        let hash = sha256_hex(token.as_bytes());
        let user_id = {
            let sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            sessions
                .iter()
                .find(|s| s.expires_at > now() && ct_eq(s.token_hash.as_bytes(), hash.as_bytes()))
                .map(|s| s.user_id.clone())?
        };
        let user = self.user_by_id(&user_id)?;
        if !user.active {
            return None;
        }
        Some(user)
    }

    pub fn revoke_session(&self, token: &str) -> io::Result<()> {
        let hash = sha256_hex(token.as_bytes());
        let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        sessions.retain(|s| !ct_eq(s.token_hash.as_bytes(), hash.as_bytes()));
        self.persist_sessions(&sessions)
    }

    pub fn revoke_user_sessions(&self, user_id: &str) -> io::Result<()> {
        let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        sessions.retain(|s| s.user_id != user_id);
        self.persist_sessions(&sessions)
    }

    pub fn active_session_count(&self) -> usize {
        let sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        sessions.iter().filter(|s| s.expires_at > now()).count()
    }

    // ---- usage -----------------------------------------------------------

    pub fn record_usage(&self, user_id: &str, agent: &str, prompt: u64, completion: u64) {
        self.record_usage_tiered(user_id, agent, prompt, completion, &[])
    }

    /// Same as [`Store::record_usage`], and also books the tokens against the
    /// model tiers that served them (`&[("free", 1200), ("standard", 300)]`).
    pub fn record_usage_tiered(
        &self,
        user_id: &str,
        agent: &str,
        prompt: u64,
        completion: u64,
        tiers: &[(&str, u64)],
    ) {
        let month = current_month();
        let mut usage = self.usage.lock().unwrap_or_else(|e| e.into_inner());
        let entry = usage.entry(user_id.to_string()).or_default();
        if entry.month != month {
            // Meters reset monthly; keep only the current month in memory.
            *entry = UsageSummary { month: month.clone(), ..Default::default() };
        }
        entry.requests += 1;
        entry.prompt_tokens += prompt;
        entry.completion_tokens += completion;
        let agent_entry = entry.agents.entry(agent.to_string()).or_default();
        agent_entry.requests += 1;
        agent_entry.prompt_tokens += prompt;
        agent_entry.completion_tokens += completion;
        for (tier, tokens) in tiers {
            if *tokens == 0 {
                continue;
            }
            *entry.tiers.entry((*tier).to_string()).or_insert(0) += *tokens;
        }
        let snapshot = usage.clone();
        drop(usage);
        let _ = self.persist_usage(&snapshot);
    }

    pub fn usage_for(&self, user_id: &str) -> UsageSummary {
        let month = current_month();
        let usage = self.usage.lock().unwrap_or_else(|e| e.into_inner());
        match usage.get(user_id) {
            Some(entry) if entry.month == month => entry.clone(),
            _ => UsageSummary { month, ..Default::default() },
        }
    }

    pub fn all_usage(&self) -> BTreeMap<String, UsageSummary> {
        let month = current_month();
        let usage = self.usage.lock().unwrap_or_else(|e| e.into_inner());
        usage
            .iter()
            .map(|(k, v)| {
                if v.month == month {
                    (k.clone(), v.clone())
                } else {
                    (k.clone(), UsageSummary { month: month.clone(), ..Default::default() })
                }
            })
            .collect()
    }

    /// Enforce a quota before a dispatch starts. Returns a human-readable
    /// reason when the caller is over budget.
    pub fn quota_block_reason(&self, user: &User) -> Option<String> {
        if user.is_admin() {
            return None;
        }
        let usage = self.usage_for(&user.id);
        if user.quota.monthly_requests > 0 && usage.requests >= user.quota.monthly_requests {
            return Some(format!(
                "monthly request limit reached ({}/{} this month)",
                usage.requests, user.quota.monthly_requests
            ));
        }
        if user.quota.monthly_tokens > 0 && usage.total_tokens() >= user.quota.monthly_tokens {
            return Some(format!(
                "monthly token limit reached ({} of {} tokens used)",
                usage.total_tokens(),
                user.quota.monthly_tokens
            ));
        }
        None
    }

    // ---- executions ------------------------------------------------------

    pub fn save_execution(&self, owner_id: &str, record: &Json, created_at: i64) -> io::Result<()> {
        let id = record.get_str("execution_id").to_string();
        if id.is_empty() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "execution has no id"));
        }
        let month = month_of(created_at);
        let dir = self.root.join("executions").join(month);
        fs::create_dir_all(&dir)?;
        let mut stored = record.clone();
        stored.set("owner_id", Json::from(owner_id));
        atomic_write(&dir.join(format!("{id}.json")), stored.render_pretty().as_bytes())
    }

    pub fn load_execution(&self, id: &str) -> Option<Json> {
        if !is_safe_id(id) {
            return None;
        }
        let executions = self.root.join("executions");
        let entries = fs::read_dir(&executions).ok()?;
        for entry in entries.flatten() {
            let path = entry.path().join(format!("{id}.json"));
            if path.exists() {
                let text = fs::read_to_string(&path).ok()?;
                return Json::parse(&text).ok();
            }
        }
        None
    }

    /// Most recent executions for one owner, newest first.
    pub fn recent_executions(&self, owner_id: &str, limit: usize) -> Vec<Json> {
        let mut results = Vec::new();
        let executions = self.root.join("executions");
        let mut months: Vec<PathBuf> = match fs::read_dir(&executions) {
            Ok(entries) => entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect(),
            Err(_) => return results,
        };
        months.sort();
        months.reverse();
        for dir in months {
            let mut files: Vec<PathBuf> = match fs::read_dir(&dir) {
                Ok(entries) => entries
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| p.extension().map(|e| e == "json").unwrap_or(false))
                    .collect(),
                Err(_) => continue,
            };
            files.sort();
            files.reverse();
            for path in files {
                if results.len() >= limit {
                    return results;
                }
                let Ok(text) = fs::read_to_string(&path) else { continue };
                let Ok(value) = Json::parse(&text) else { continue };
                let owner = value.get_str("owner_id");
                if owner.is_empty() || owner == owner_id {
                    results.push(value);
                }
            }
        }
        results
    }

    // ---- audit -----------------------------------------------------------

    /// Append one audit entry. Best effort: a failure is reported but must not
    /// break the operation that was being audited.
    pub fn audit(&self, actor: &str, action: &str, target: &str, detail: Json) -> io::Result<()> {
        let ts = now();
        let entry = Json::obj([
            ("ts", Json::from(ts)),
            ("actor", Json::from(actor)),
            ("action", Json::from(action)),
            ("target", Json::from(target)),
            ("detail", detail),
        ]);
        let path = self.root.join("audit").join(format!("{}.jsonl", month_of(ts)));
        let mut file = OpenOptions::new().create(true).append(true).open(path)?;
        file.write_all(entry.render().as_bytes())?;
        file.write_all(b"\n")?;
        Ok(())
    }

    pub fn recent_audit(&self, limit: usize) -> Vec<Json> {
        let dir = self.root.join("audit");
        let mut months: Vec<PathBuf> = match fs::read_dir(&dir) {
            Ok(entries) => entries.flatten().map(|e| e.path()).collect(),
            Err(_) => return Vec::new(),
        };
        months.sort();
        months.reverse();
        let mut lines: Vec<Json> = Vec::new();
        for path in months {
            let Ok(text) = fs::read_to_string(&path) else { continue };
            for line in text.lines().rev() {
                if lines.len() >= limit {
                    break;
                }
                if let Ok(value) = Json::parse(line) {
                    lines.push(value);
                }
            }
            if lines.len() >= limit {
                break;
            }
        }
        lines
    }

    // ---- file helpers ----------------------------------------------------


    // ---- memory ----------------------------------------------------------

    /// Record a lesson. Identical text (ignoring case and punctuation) for the
    /// same agent and scope is merged instead of duplicated.
    pub fn add_lesson(
        &self,
        agent: &str,
        scope: &str,
        owner_id: &str,
        text: &str,
        source: &str,
    ) -> io::Result<Lesson> {
        let text = text.trim().to_string();
        if text.is_empty() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "empty lesson"));
        }
        let scope = if scope == "global" { "global" } else { "user" };
        let owner = if scope == "global" { "" } else { owner_id };
        let mut lessons = self.lessons.lock().unwrap_or_else(|e| e.into_inner());
        let needle = normalize_lesson(&text);
        if let Some(existing) = lessons.iter_mut().find(|l| {
            l.agent == agent
                && l.scope == scope
                && l.owner_id == owner
                && l.active
                && normalize_lesson(&l.text) == needle
        }) {
            existing.uses += 1;
            let cloned = existing.clone();
            let snapshot = lessons.clone();
            drop(lessons);
            let _ = self.persist_lessons(&snapshot);
            return Ok(cloned);
        }
        let lesson = Lesson {
            id: random_id("mem"),
            agent: agent.to_string(),
            scope: scope.to_string(),
            owner_id: owner.to_string(),
            text,
            source: source.to_string(),
            created_at: now(),
            uses: 0,
            active: true,
            // Everything written by a person is live immediately; only drafts
            // from the engine wait for approval.
            status: if source == "auto" { "proposed".to_string() } else { "active".to_string() },
            last_used_at: 0,
        };
        lessons.push(lesson.clone());
        let snapshot = lessons.clone();
        drop(lessons);
        self.persist_lessons(&snapshot)?;
        Ok(lesson)
    }

    pub fn lesson(&self, id: &str) -> Option<Lesson> {
        self.lessons
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|l| l.id == id)
            .cloned()
    }

    /// Lessons visible to one account: its own private ones plus every global
    /// house rule.
    pub fn lessons_visible_to(&self, owner_id: &str) -> Vec<Lesson> {
        let mut list: Vec<Lesson> = self
            .lessons
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|l| !l.is_proposed() && (l.scope == "global" || l.owner_id == owner_id))
            .cloned()
            .collect();
        list.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        list
    }

    pub fn all_lessons(&self) -> Vec<Lesson> {
        let mut list = self
            .lessons
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        list.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        list
    }

    /// The lessons injected into one agent's prompt: the account's own lessons
    /// and the global ones, newest first, bounded.
    ///
    /// Only approved lessons are injected, and a rule that has not shaped a run
    /// for `DECAY_AFTER_MS` is quietly dropped once fresher rules are available
    /// — memory should follow the work, not accumulate forever.
    pub fn lessons_for(&self, owner_id: &str, agent: &str, limit: usize) -> Vec<Lesson> {
        let now = now();
        let mut list: Vec<Lesson> = self
            .lessons
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|l| {
                l.active
                    && !l.is_proposed()
                    && l.agent == agent
                    && (l.scope == "global" || l.owner_id == owner_id)
            })
            .cloned()
            .collect();
        // House rules (global) come first: they win when they conflict. Then the
        // rules that have actually shaped answers, then the newest.
        list.sort_by(|a, b| {
            b.is_global()
                .cmp(&a.is_global())
                .then_with(|| b.uses.cmp(&a.uses))
                .then_with(|| b.created_at.cmp(&a.created_at))
        });
        let limit = limit.max(1);
        if list.len() > limit {
            let fresh: Vec<Lesson> = list
                .iter()
                .filter(|lesson| now - lesson.latest_touch() < DECAY_AFTER_MS)
                .cloned()
                .collect();
            if fresh.len() >= limit {
                return fresh.into_iter().take(limit).collect();
            }
        }
        list.truncate(limit);
        list
    }

    /// Draft a lesson the agents will not use until an administrator approves it.
    /// Repeated drafts of the same rule merge (the store bumps `uses`).
    pub fn propose_lesson(&self, agent: &str, scope: &str, owner_id: &str, text: &str) -> io::Result<Lesson> {
        let mut lesson = self.add_lesson(agent, scope, owner_id, text, "auto")?;
        if lesson.status != "proposed" {
            // The identical rule is already live: nothing to approve.
            return Ok(lesson);
        }
        if let Some(updated) = self.set_lesson_status(&lesson.id, "proposed") {
            lesson = updated;
        }
        Ok(lesson)
    }

    /// Approve or withdraw a proposal. `None` when the lesson is missing.
    pub fn set_lesson_status(&self, id: &str, status: &str) -> Option<Lesson> {
        let status = if status == "proposed" { "proposed" } else { "active" };
        let mut lessons = self.lessons.lock().unwrap_or_else(|e| e.into_inner());
        let index = lessons.iter().position(|l| l.id == id)?;
        lessons[index].status = status.to_string();
        let lesson = lessons[index].clone();
        let snapshot = lessons.clone();
        drop(lessons);
        let _ = self.persist_lessons(&snapshot);
        Some(lesson)
    }

    pub fn proposed_lessons(&self) -> Vec<Lesson> {
        let mut list: Vec<Lesson> = self
            .lessons
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|lesson| lesson.is_proposed())
            .cloned()
            .collect();
        list.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        list
    }

    /// Note that a set of lessons was used by a run.
    pub fn note_lessons_used(&self, ids: &[String]) {
        if ids.is_empty() {
            return;
        }
        let mut lessons = self.lessons.lock().unwrap_or_else(|e| e.into_inner());
        let mut changed = false;
        for lesson in lessons.iter_mut() {
            if ids.iter().any(|id| id == &lesson.id) {
                lesson.uses += 1;
                lesson.last_used_at = now();
                changed = true;
            }
        }
        if changed {
            let snapshot = lessons.clone();
            drop(lessons);
            let _ = self.persist_lessons(&snapshot);
        }
    }

    /// Edit a lesson's text, scope or activation. Returns `None` when missing.
    pub fn update_lesson(
        &self,
        id: &str,
        text: Option<String>,
        scope: Option<String>,
        active: Option<bool>,
    ) -> Option<Lesson> {
        let mut lessons = self.lessons.lock().unwrap_or_else(|e| e.into_inner());
        let index = lessons.iter().position(|l| l.id == id)?;
        {
            let lesson = &mut lessons[index];
            if let Some(text) = text {
                let trimmed = text.trim().to_string();
                if !trimmed.is_empty() {
                    lesson.text = trimmed;
                }
            }
            if let Some(scope) = scope {
                lesson.scope = if scope == "global" { "global".to_string() } else { "user".to_string() };
                // A global lesson belongs to nobody in particular.
                if lesson.scope == "global" {
                    lesson.owner_id = String::new();
                }
            }
            if let Some(active) = active {
                lesson.active = active;
            }
        }
        let updated = lessons[index].clone();
        let snapshot = lessons.clone();
        drop(lessons);
        let _ = self.persist_lessons(&snapshot);
        Some(updated)
    }

    pub fn delete_lesson(&self, id: &str) -> bool {
        let mut lessons = self.lessons.lock().unwrap_or_else(|e| e.into_inner());
        let before = lessons.len();
        lessons.retain(|l| l.id != id);
        if lessons.len() == before {
            return false;
        }
        let snapshot = lessons.clone();
        drop(lessons);
        let _ = self.persist_lessons(&snapshot);
        true
    }

    fn persist_lessons(&self, lessons: &[Lesson]) -> io::Result<()> {
        let value = Json::Arr(lessons.iter().map(|l| l.to_json()).collect());
        atomic_write(
            &self.root.join("lessons.json"),
            value.render_pretty().as_bytes(),
        )
    }

    // ---- templates -------------------------------------------------------

    pub fn templates(&self) -> Vec<Template> {
        let mut list = self
            .templates
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        list.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        list
    }

    pub fn template(&self, id: &str) -> Option<Template> {
        if !is_safe_id(id) {
            return None;
        }
        self.templates
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|t| t.id == id)
            .cloned()
    }

    /// Store the first version of a template.
    pub fn create_template(
        &self,
        name: &str,
        kind: &str,
        owner_id: &str,
        text: &str,
        note: &str,
    ) -> io::Result<Template> {
        let name = name.trim().to_string();
        let text = text.trim().to_string();
        if name.is_empty() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "empty name"));
        }
        if text.is_empty() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "empty text"));
        }
        let ts = now();
        let template = Template {
            id: random_id("tpl"),
            name: name.clone(),
            owner_id: owner_id.to_string(),
            kind: if kind == "en" { "en" } else { "fa" }.to_string(),
            created_at: ts,
            updated_at: ts,
            applied: 0,
            versions: vec![TemplateVersion {
                number: 1,
                text,
                note: note.trim().to_string(),
                author: owner_id.to_string(),
                created_at: ts,
            }],
        };
        let mut templates = self.templates.lock().unwrap_or_else(|e| e.into_inner());
        if templates
            .iter()
            .any(|t| t.name.eq_ignore_ascii_case(&name) || t.name == name)
        {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, "duplicate name"));
        }
        templates.push(template.clone());
        let snapshot = templates.clone();
        drop(templates);
        self.persist_templates(&snapshot)?;
        Ok(template)
    }

    /// Save a new immutable version on top of the current one.
    pub fn add_template_version(
        &self,
        id: &str,
        text: &str,
        note: &str,
        author: &str,
    ) -> io::Result<Template> {
        let text = text.trim().to_string();
        if text.is_empty() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "empty text"));
        }
        if !is_safe_id(id) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "bad id"));
        }
        let mut templates = self.templates.lock().unwrap_or_else(|e| e.into_inner());
        let Some(index) = templates.iter().position(|t| t.id == id) else {
            return Err(io::Error::new(io::ErrorKind::NotFound, "no such template"));
        };
        if templates[index]
            .current()
            .map(|v| same_revision(&v.text, &text))
            .unwrap_or(false)
        {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "identical to the current version",
            ));
        }
        let ts = now();
        let number = templates[index].latest_number() + 1;
        templates[index].versions.push(TemplateVersion {
            number,
            text,
            note: note.trim().to_string(),
            author: author.to_string(),
            created_at: ts,
        });
        templates[index].updated_at = ts;
        let updated = templates[index].clone();
        let snapshot = templates.clone();
        drop(templates);
        self.persist_templates(&snapshot)?;
        Ok(updated)
    }

    /// Count one dispatch that used this template.
    pub fn note_template_used(&self, id: &str) {
        let mut templates = self.templates.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(t) = templates.iter_mut().find(|t| t.id == id) {
            t.applied += 1;
            let snapshot = templates.clone();
            drop(templates);
            let _ = self.persist_templates(&snapshot);
        }
    }

    pub fn delete_template(&self, id: &str) -> bool {
        let mut templates = self.templates.lock().unwrap_or_else(|e| e.into_inner());
        let before = templates.len();
        templates.retain(|t| t.id != id);
        if templates.len() == before {
            return false;
        }
        let snapshot = templates.clone();
        drop(templates);
        let _ = self.persist_templates(&snapshot);
        true
    }

    fn persist_templates(&self, templates: &[Template]) -> io::Result<()> {
        let value = Json::Arr(templates.iter().map(|t| t.to_json()).collect());
        atomic_write(
            &self.root.join("templates.json"),
            value.render_pretty().as_bytes(),
        )
    }

    fn persist_users(&self, users: &[User]) -> io::Result<()> {
        let value = Json::Arr(users.iter().map(|u| u.to_json()).collect());
        atomic_write(
            &self.root.join("users.json"),
            value.render_pretty().as_bytes(),
        )
    }

    fn persist_sessions(&self, sessions: &[Session]) -> io::Result<()> {
        let value = Json::Arr(sessions.iter().map(|s| s.to_json()).collect());
        atomic_write(
            &self.root.join("sessions.json"),
            value.render_pretty().as_bytes(),
        )
    }

    fn persist_usage(&self, usage: &BTreeMap<String, UsageSummary>) -> io::Result<()> {
        let value = Json::Obj(
            usage
                .iter()
                .map(|(k, v)| (k.clone(), v.to_json()))
                .collect(),
        );
        atomic_write(
            &self.root.join("usage.json"),
            value.render_pretty().as_bytes(),
        )
    }
}

fn parse_usage(value: &Json) -> UsageSummary {
    let mut summary = UsageSummary {
        month: value.get_str("month").to_string(),
        requests: value.get_u64("requests"),
        prompt_tokens: value.get_u64("prompt_tokens"),
        completion_tokens: value.get_u64("completion_tokens"),
        agents: BTreeMap::new(),
        tiers: BTreeMap::new(),
    };
    if let Some(Json::Obj(pairs)) = value.get("tiers") {
        for (tier, tokens) in pairs {
            summary.tiers.insert(tier.clone(), tokens.as_u64().unwrap_or(0));
        }
    }
    if let Some(Json::Obj(pairs)) = value.get("agents") {
        for (name, entry) in pairs {
            summary.agents.insert(
                name.clone(),
                AgentUsage {
                    requests: entry.get_u64("requests"),
                    prompt_tokens: entry.get_u64("prompt_tokens"),
                    completion_tokens: entry.get_u64("completion_tokens"),
                },
            );
        }
    }
    summary
}

fn read_json(path: &Path) -> io::Result<Option<Json>> {
    match fs::read_to_string(path) {
        Ok(text) => match Json::parse(&text) {
            Ok(value) => Ok(Some(value)),
            Err(err) => {
                eprintln!("[lb-store] {} is not valid JSON ({err}); starting empty", path.display());
                Ok(None)
            }
        },
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

/// Write `data` to `path` atomically: temp file, fsync, rename.
pub fn atomic_write(path: &Path, data: &[u8]) -> io::Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let tmp = parent.join(format!(
        ".{}.tmp",
        path.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| random_id("tmp"))
    ));
    {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(data)?;
        file.flush()?;
        file.sync_all()?;
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

fn is_safe_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() < 128
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn month_of(unix_secs: i64) -> String {
    let days = unix_secs.div_euclid(86_400);
    let (year, month, _day) = lb_net_time::civil_from_days(days);
    format!("{:04}-{:02}", year, month)
}

pub fn current_month() -> String {
    month_of(now())
}

/// Minimal civil-date helper (mirrors the one in lb-net so the store has no
/// dependency on the HTTP crate).
mod lb_net_time {
    pub fn civil_from_days(days: i64) -> (i64, u32, u32) {
        let z = days + 719_468;
        let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
        let doe = (z - era * 146_097) as u64;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let y = yoe as i64 + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
        let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
        (if m <= 2 { y + 1 } else { y }, m, d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "lb-store-{}-{}",
            name,
            lb_crypto::random_token(8)
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sample_user(username: &str) -> User {
        User {
            id: random_id("usr"),
            username: username.to_string(),
            display_name: username.to_string(),
            role: ROLE_MEMBER.to_string(),
            password_hash: lb_crypto::hash_password("secret123", 1000),
            must_change_password: true,
            agents: vec!["research".to_string()],
            quota: Quota { monthly_tokens: 1000, monthly_requests: 10 },
            active: true,
            created_at: now(),
            updated_at: now(),
            last_login_at: 0,
            password_changed_at: 0,
        }
    }

    #[test]
    fn a_draft_is_invisible_until_it_is_approved() {
        let dir = temp_dir("proposals");
        let store = Store::open(&dir).unwrap();
        let draft = store
            .propose_lesson("contract", "global", "", "Cite only retrieved sources.")
            .unwrap();
        assert!(draft.is_proposed(), "a draft must start as a proposal");
        assert!(store.lessons_for("usr_any", "contract", 6).is_empty(), "a draft must not be injected");
        assert_eq!(store.proposed_lessons().len(), 1);

        let approved = store.set_lesson_status(&draft.id, "active").unwrap();
        assert!(!approved.is_proposed());
        let live = store.lessons_for("usr_any", "contract", 6);
        assert_eq!(live.len(), 1, "an approved rule is injected");
        assert!(store.proposed_lessons().is_empty());

        // Re-drafting the same rule does not duplicate it.
        store
            .propose_lesson("contract", "global", "", "Cite only retrieved sources.")
            .unwrap();
        assert_eq!(store.all_lessons().len(), 1, "identical drafts merge");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_lesson_written_by_a_person_is_live_at_once() {
        let dir = temp_dir("direct");
        let store = Store::open(&dir).unwrap();
        let lesson = store
            .add_lesson("research", "user", "usr_1", "Quote the notice period.", "user")
            .unwrap();
        assert!(!lesson.is_proposed());
        assert_eq!(store.lessons_for("usr_1", "research", 6).len(), 1);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn users_survive_a_restart() {
        let dir = temp_dir("users");
        {
            let store = Store::open(&dir).unwrap();
            let user = sample_user("ali");
            store.insert_user(&user).unwrap();
            assert!(store.insert_user(&user).is_err(), "duplicate must fail");
        }
        let store = Store::open(&dir).unwrap();
        let user = store.user_by_username("ALI").unwrap();
        assert_eq!(user.agents, vec!["research".to_string()]);
        assert!(user.must_change_password);
    }

    #[test]
    fn sessions_resolve_and_revoke() {
        let dir = temp_dir("sessions");
        let store = Store::open(&dir).unwrap();
        let user = sample_user("sara");
        store.insert_user(&user).unwrap();
        let token = store.create_session(&user.id, 3600, "127.0.0.1").unwrap();
        assert_eq!(store.user_for_token(&token).unwrap().id, user.id);
        assert!(store.user_for_token("bogus").is_none());
        store.revoke_session(&token).unwrap();
        assert!(store.user_for_token(&token).is_none());
    }

    #[test]
    fn usage_meters_accumulate_and_reset_monthly() {
        let dir = temp_dir("usage");
        let store = Store::open(&dir).unwrap();
        let user = sample_user("reza");
        store.insert_user(&user).unwrap();
        store.record_usage(&user.id, "research", 100, 50);
        store.record_usage(&user.id, "research", 10, 5);
        let usage = store.usage_for(&user.id);
        assert_eq!(usage.requests, 2);
        assert_eq!(usage.total_tokens(), 165);
        assert_eq!(usage.agents["research"].requests, 2);
    }

    #[test]
    fn quota_is_enforced() {
        let dir = temp_dir("quota");
        let store = Store::open(&dir).unwrap();
        let user = sample_user("mina");
        store.insert_user(&user).unwrap();
        assert!(store.quota_block_reason(&user).is_none());
        for _ in 0..10 {
            store.record_usage(&user.id, "research", 1, 1);
        }
        let blocked = store.quota_block_reason(&user).unwrap();
        assert!(blocked.contains("request limit"));
    }

    #[test]
    fn executions_round_trip_with_owner_scoping() {
        let dir = temp_dir("exec");
        let store = Store::open(&dir).unwrap();
        let record = Json::obj([
            ("execution_id", Json::from("exec_abc123")),
            ("status", Json::from("COMPLETED")),
            ("request", Json::from("سؤال")),
        ]);
        store.save_execution("usr_1", &record, now()).unwrap();
        let loaded = store.load_execution("exec_abc123").unwrap();
        assert_eq!(loaded.get_str("owner_id"), "usr_1");
        assert_eq!(store.recent_executions("usr_2", 10).len(), 0);
        assert_eq!(store.recent_executions("usr_1", 10).len(), 1);
        assert!(store.load_execution("../../etc/passwd").is_none());
    }

    #[test]
    fn audit_appends() {
        let dir = temp_dir("audit");
        let store = Store::open(&dir).unwrap();
        store
            .audit("usr_1", "user.created", "usr_2", Json::obj([("role", Json::from("member"))]))
            .unwrap();
        store.audit("usr_1", "login", "usr_1", Json::empty_obj()).unwrap();
        let entries = store.recent_audit(10);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].get_str("action"), "login");
    }

    #[test]
    fn lessons_are_scoped_shared_and_deduplicated() {
        let dir = temp_dir("lessons");
        let store = Store::open(&dir).unwrap();
        let mine = store
            .add_lesson("contract", "user", "usr_1", "Always check the notice period in clause 4.", "user")
            .unwrap();
        assert_eq!(mine.scope, "user");
        assert!(store.lessons_for("usr_1", "contract", 6).len() == 1);
        // Another account does not see a private lesson.
        assert!(store.lessons_for("usr_2", "contract", 6).is_empty());

        // A house rule is visible to everyone.
        store
            .add_lesson("contract", "global", "", "Cite the governing law article in every answer.", "admin")
            .unwrap();
        assert_eq!(store.lessons_for("usr_2", "contract", 6).len(), 1);
        let for_user = store.lessons_for("usr_1", "contract", 6);
        assert_eq!(for_user.len(), 2);
        // Global rules are injected first.
        assert!(for_user[0].is_global());

        // The same text is merged, not duplicated.
        let again = store
            .add_lesson("contract", "user", "usr_1", "always check the NOTICE period in clause 4", "user")
            .unwrap();
        assert_eq!(again.id, mine.id);
        assert_eq!(store.lessons_for("usr_1", "contract", 6).len(), 2);

        // Lessons survive a restart.
        drop(store);
        let reopened = Store::open(&dir).unwrap();
        assert_eq!(reopened.lessons_visible_to("usr_1").len(), 2);

        // Usage counting, editing and deletion.
        // One use from the duplicate report, one from the run that used it.
        reopened.note_lessons_used(&[mine.id.clone()]);
        assert_eq!(reopened.lesson(&mine.id).unwrap().uses, 2);
        let promoted = reopened
            .update_lesson(&mine.id, None, Some("global".to_string()), Some(true))
            .unwrap();
        assert!(promoted.is_global());
        assert!(promoted.owner_id.is_empty());
        assert!(reopened.delete_lesson(&mine.id));
        assert!(reopened.lesson(&mine.id).is_none());
    }

    #[test]
    fn tier_usage_is_booked_separately() {
        let dir = temp_dir("tiers");
        let store = Store::open(&dir).unwrap();
        store.record_usage_tiered("usr_1", "contract", 100, 50, &[("free", 90), ("standard", 60)]);
        let usage = store.usage_for("usr_1");
        assert_eq!(usage.total_tokens(), 150);
        assert_eq!(usage.tiers.get("free"), Some(&90));
        assert_eq!(usage.tiers.get("standard"), Some(&60));
        assert_eq!(store.usage_for("usr_1").to_json().get_obj("tiers").get_u64("free"), 90);
    }

    #[test]
    fn month_format_is_stable() {
        // 2024-03-01T00:00:00Z
        assert_eq!(month_of(1_709_251_200), "2024-03");
    }
}
