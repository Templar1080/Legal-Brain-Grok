//! The free ladder: free API providers first, paid models once they run out.
//!
//! Most deployments cannot pay for every token. The free tier catalogue in
//! `data/free_providers.json` is a curated subset of the Free-LLM project
//! (https://github.com/nejib1/Free-LLM, MIT — see `data/NOTICE.md`): providers
//! with an OpenAI-compatible chat endpoint and a free plan.
//!
//! The rules here are deliberately small and predictable:
//!
//! * a provider takes part only when its key is present in the environment
//!   (`GROQ_API_KEY`, `OPENROUTER_API_KEY`, …) or when it needs no key at all;
//! * `LB_FREE_PROVIDERS=groq-cloud,openrouter` pins an explicit ladder, in that
//!   order; `LB_FREE_PROVIDERS=none` switches the ladder off entirely;
//! * a daily call budget (`LB_FREE_DAILY_CALLS`) limits how far the desk will
//!   lean on free plans — when it is spent, calls move to the paid tier the
//!   deployment configured, instead of failing at the provider's rate limit;
//! * `LB_FREE_POLICY=off|prefer|only` says whether free providers may be used,
//!   should be preferred, or are the only thing that may be used (a "free only"
//!   installation for testing, where a paid call is a bug).
//!
//! Nothing in this module holds a secret: keys are read on demand and never
//! stored, logged, or returned by the API.

use lb_json::Json;
use std::sync::{Mutex, OnceLock};

/// Upstream project the catalogue comes from.
pub const SOURCE: &str = "https://github.com/nejib1/Free-LLM";

const CATALOGUE: &str = include_str!("../data/free_providers.json");

/// One free provider, as vendored in the catalogue.
#[derive(Clone, Debug, PartialEq)]
pub struct Provider {
    /// Stable id used in `LB_FREE_PROVIDERS` and in the record.
    pub slug: String,
    pub name: String,
    /// OpenAI-compatible base URL (`…/v1` style).
    pub base_url: String,
    /// Environment variable the key is read from.
    pub env: String,
    /// Other names the same key is known by.
    pub env_aliases: Vec<String>,
    /// Default model id from the snapshot.
    pub model: String,
    /// All chat models listed for this provider in the snapshot.
    pub models: Vec<String>,
    /// `permanent`, `renewable`, `trial_credits`, …
    pub category: String,
    /// The upstream rate-limit sentence, verbatim.
    pub rate_limit: String,
    /// Where to get a key.
    pub key_url: String,
}

impl Provider {
    fn from_json(value: &Json) -> Option<Provider> {
        let slug = value.get_str("slug").trim().to_string();
        let base_url = value.get_str("base_url").trim().to_string();
        let model = value.get_str("model").trim().to_string();
        if slug.is_empty() || !base_url.starts_with("http") || model.is_empty() {
            return None;
        }
        Some(Provider {
            slug,
            name: {
                let name = value.get_str("name").trim().to_string();
                if name.is_empty() {
                    value.get_str("slug").to_string()
                } else {
                    name
                }
            },
            base_url,
            env: value.get_str("env").trim().to_string(),
            env_aliases: value
                .get_arr("env_aliases")
                .iter()
                .map(|item| item.as_str().unwrap_or("").trim().to_string())
                .filter(|name| !name.is_empty())
                .collect(),
            model,
            models: value
                .get_arr("models")
                .iter()
                .map(|item| item.as_str().unwrap_or("").trim().to_string())
                .filter(|name| !name.is_empty())
                .collect(),
            category: value.get_str("category").to_string(),
            rate_limit: value.get_str("rate_limit").to_string(),
            key_url: value.get_str("key_url").to_string(),
        })
    }

    /// Environment variable holding this provider's key (empty when the
    /// provider needs no key at all).
    pub fn key_var(&self) -> Option<&str> {
        if self.env.is_empty() {
            None
        } else {
            Some(self.env.as_str())
        }
    }

    /// `GROQ-CLOUD` → `LB_FREE_GROQ_CLOUD_API_KEY` style prefix.
    fn override_prefix(&self) -> String {
        let slug: String = self
            .slug
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_uppercase() } else { '_' })
            .collect();
        format!("LB_FREE_{slug}")
    }
}

/// The whole vendored catalogue, parsed once.
pub fn catalog() -> &'static [Provider] {
    static PARSED: OnceLock<Vec<Provider>> = OnceLock::new();
    PARSED.get_or_init(|| {
        let Ok(value) = Json::parse(CATALOGUE) else {
            return Vec::new();
        };
        value
            .get_arr("providers")
            .iter()
            .filter_map(Provider::from_json)
            .collect()
    })
}

pub fn lookup(slug: &str) -> Option<&'static Provider> {
    catalog().iter().find(|provider| provider.slug == slug)
}

/// A provider that this deployment can actually use: the catalogue entry plus
/// the resolved endpoint, model and key.
#[derive(Clone, Debug)]
pub struct Resolved {
    pub slug: String,
    pub name: String,
    pub base_url: String,
    pub model: String,
    pub api_key: String,
    pub rate_limit: String,
    pub key_url: String,
    /// True when no key is needed (anonymous free access).
    pub anonymous: bool,
}

impl Resolved {
    /// Never includes the key.
    pub fn public_json(&self) -> Json {
        Json::obj([
            ("provider", Json::from(self.slug.clone())),
            ("name", Json::from(self.name.clone())),
            ("model", Json::from(self.model.clone())),
            ("base_url", Json::from(self.base_url.clone())),
            ("rate_limit", Json::from(self.rate_limit.clone())),
            ("key_url", Json::from(self.key_url.clone())),
            ("anonymous", Json::from(self.anonymous)),
        ])
    }
}

/// How free providers relate to the paid ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Policy {
    /// Free providers are tried first; paid tiers follow.
    Prefer,
    /// Paid tiers are used; the free ladder is ignored.
    Off,
    /// Only free providers may answer. A paid call is a configuration error.
    Only,
}

impl Policy {
    pub fn as_str(&self) -> &'static str {
        match self {
            Policy::Prefer => "prefer",
            Policy::Off => "off",
            Policy::Only => "only",
        }
    }

    pub fn parse(value: &str) -> Option<Policy> {
        match value.trim().to_ascii_lowercase().as_str() {
            "prefer" | "preferred" | "on" | "" => Some(Policy::Prefer),
            "off" | "none" | "paid" => Some(Policy::Off),
            "only" | "free" | "free-only" => Some(Policy::Only),
            _ => None,
        }
    }

    pub fn from_env() -> Policy {
        std::env::var("LB_FREE_POLICY")
            .ok()
            .and_then(|value| Policy::parse(&value))
            .unwrap_or(Policy::Prefer)
    }
}

/// Read a variable, treating blank as absent.
fn read_env(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

/// The key for one provider, honouring the `LB_FREE_<SLUG>_API_KEY` override.
fn key_for(provider: &Provider, env: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    let prefix = provider.override_prefix();
    if let Some(key) = env(&format!("{prefix}_API_KEY")) {
        return Some(key);
    }
    if let Some(name) = provider.key_var() {
        if let Some(key) = env(name) {
            return Some(key);
        }
    }
    for alias in &provider.env_aliases {
        if let Some(key) = env(alias) {
            return Some(key);
        }
    }
    None
}

/// The model for one provider: `LB_FREE_<SLUG>_MODEL`, then `LB_FREE_MODEL`,
/// then the catalogue.
fn model_for(provider: &Provider, env: &dyn Fn(&str) -> Option<String>) -> String {
    let prefix = provider.override_prefix();
    env(&format!("{prefix}_MODEL"))
        .or_else(|| env("LB_FREE_MODEL"))
        .unwrap_or_else(|| provider.model.clone())
}

fn base_for(provider: &Provider, env: &dyn Fn(&str) -> Option<String>) -> String {
    let prefix = provider.override_prefix();
    env(&format!("{prefix}_BASE_URL"))
        .map(|value| value.trim_end_matches('/').to_string())
        .unwrap_or_else(|| provider.base_url.trim_end_matches('/').to_string())
}

/// Resolve the ladder for this deployment.
///
/// `env` is injected so tests can describe a deployment without touching the
/// process environment.
pub fn resolve(env: &dyn Fn(&str) -> Option<String>) -> Vec<Resolved> {
    let policy = env("LB_FREE_POLICY")
        .as_deref()
        .and_then(Policy::parse)
        .unwrap_or(Policy::Prefer);
    if policy == Policy::Off {
        return Vec::new();
    }
    let explicit = env("LB_FREE_PROVIDERS").map(|value| {
        value
            .split(',')
            .map(|slug| slug.trim().to_ascii_lowercase())
            .filter(|slug| !slug.is_empty())
            .collect::<Vec<String>>()
    });
    if let Some(list) = &explicit {
        if list.iter().any(|slug| slug == "none" || slug == "off") {
            return Vec::new();
        }
    }
    let wanted: Vec<&'static Provider> = match &explicit {
        Some(list) => list
            .iter()
            .filter_map(|slug| lookup(slug))
            .collect(),
        None => catalog().iter().collect(),
    };
    let limit = env("LB_FREE_MAX_PROVIDERS")
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|limit| *limit > 0)
        .unwrap_or(3);
    let mut resolved = Vec::new();
    for provider in wanted {
        if resolved.len() >= limit {
            break;
        }
        let key = key_for(provider, env);
        let anonymous = provider.key_var().is_none();
        if key.is_none() && !anonymous {
            continue;
        }
        resolved.push(Resolved {
            slug: provider.slug.clone(),
            name: provider.name.clone(),
            base_url: base_for(provider, env),
            model: model_for(provider, env),
            api_key: key.unwrap_or_default(),
            rate_limit: provider.rate_limit.clone(),
            key_url: provider.key_url.clone(),
            anonymous,
        });
    }
    resolved
}

/// Resolve against the real process environment, then the project's secrets
/// file (`secrets/keys.json`) and any keys compiled into the binary.
pub fn from_env() -> Vec<Resolved> {
    resolve(&|name| read_env(name).or_else(|| crate::secrets::lookup(name)))
}

/// A daily allowance for free calls, so the desk degrades to the paid tier in a
/// predictable place instead of hitting an undocumented provider limit.
#[derive(Debug)]
pub struct Budget {
    /// Calls per UTC day; 0 means unlimited.
    pub limit: u64,
    state: Mutex<(i64, u64)>,
}

impl Budget {
    pub fn new(limit: u64) -> Budget {
        Budget { limit, state: Mutex::new((today(), 0)) }
    }

    pub fn from_env() -> Budget {
        let limit = read_env("LB_FREE_DAILY_CALLS")
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(0);
        Budget::new(limit)
    }

    /// Take one call from today's allowance. Returns false when the day's free
    /// budget is already spent.
    pub fn take(&self) -> bool {
        if self.limit == 0 {
            Self::bump(&self.state);
            return true;
        }
        let day = today();
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.0 != day {
            *state = (day, 0);
        }
        if state.1 >= self.limit {
            return false;
        }
        state.1 += 1;
        true
    }

    fn bump(state: &Mutex<(i64, u64)>) {
        let day = today();
        let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
        if state.0 != day {
            *state = (day, 0);
        }
        state.1 += 1;
    }

    /// `{limit, used, remaining, exhausted}` for the record and the UI.
    pub fn snapshot(&self) -> Json {
        let day = today();
        let (used, current_day) = {
            let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            (state.1, state.0)
        };
        let used = if current_day == day { used } else { 0 };
        let remaining = if self.limit == 0 {
            u64::MAX
        } else {
            self.limit.saturating_sub(used)
        };
        Json::obj([
            ("limit", Json::from(self.limit)),
            ("used", Json::from(used)),
            ("remaining", Json::from(if self.limit == 0 { 0 } else { remaining })),
            ("unlimited", Json::from(self.limit == 0)),
            ("exhausted", Json::from(self.limit != 0 && used >= self.limit)),
            ("day", Json::from(day)),
        ])
    }
}

fn today() -> i64 {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    secs / 86_400
}

/// One-line summary for the startup banner and the admin view.
pub fn describe(providers: &[Resolved], policy: Policy) -> String {
    if providers.is_empty() {
        return format!("free ladder: none (policy {})", policy.as_str());
    }
    let slugs: Vec<String> = providers.iter().map(|item| item.slug.clone()).collect();
    format!(
        "free ladder ({}): {}",
        policy.as_str(),
        slugs.join(" → ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn env_of(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: BTreeMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |name: &str| map.get(name).cloned()
    }

    #[test]
    fn the_catalogue_loads_and_is_well_formed() {
        let catalog = catalog();
        assert!(catalog.len() >= 10, "only {} providers", catalog.len());
        let mut seen = std::collections::BTreeSet::new();
        for provider in catalog {
            assert!(seen.insert(provider.slug.clone()), "duplicate {}", provider.slug);
            assert!(provider.base_url.starts_with("http"), "{}", provider.slug);
            assert!(!provider.model.is_empty(), "{}", provider.slug);
            assert!(!provider.name.is_empty(), "{}", provider.slug);
        }
        // The catalogue must never contain a secret: no bearer-looking strings.
        assert!(!CATALOGUE.contains("sk-"), "a key leaked into the data file");
        assert!(catalog.iter().any(|p| p.slug == "groq-cloud"));
    }

    #[test]
    fn only_providers_with_a_key_join_the_ladder() {
        let ladder = resolve(&env_of(&[("GROQ_API_KEY", "k1"), ("OPENROUTER_API_KEY", "k2")]));
        let slugs: Vec<&str> = ladder.iter().map(|item| item.slug.as_str()).collect();
        assert_eq!(slugs[0], "groq-cloud");
        assert!(slugs.contains(&"openrouter"));
        assert!(!slugs.contains(&"nvidia-nim"), "{slugs:?}");
        assert!(ladder.iter().all(|item| !item.api_key.is_empty()));
    }

    #[test]
    fn an_explicit_ladder_pins_the_order_and_can_be_switched_off() {
        let ladder = resolve(&env_of(&[
            ("GROQ_API_KEY", "k1"),
            ("NVIDIA_API_KEY", "k2"),
            ("LB_FREE_PROVIDERS", "nvidia-nim,groq-cloud"),
        ]));
        let slugs: Vec<&str> = ladder.iter().map(|item| item.slug.as_str()).collect();
        assert_eq!(slugs, vec!["nvidia-nim", "groq-cloud"]);

        let off = resolve(&env_of(&[("GROQ_API_KEY", "k1"), ("LB_FREE_PROVIDERS", "none")]));
        assert!(off.is_empty());
    }

    #[test]
    fn model_and_endpoint_can_be_overridden_without_editing_the_catalogue() {
        let ladder = resolve(&env_of(&[
            ("GROQ_API_KEY", "k1"),
            ("LB_FREE_GROQ_CLOUD_MODEL", "custom-model"),
            ("LB_FREE_GROQ_CLOUD_BASE_URL", "https://proxy.test/v1/"),
            ("LB_FREE_PROVIDERS", "groq-cloud"),
        ]));
        assert_eq!(ladder.len(), 1);
        assert_eq!(ladder[0].model, "custom-model");
        assert_eq!(ladder[0].base_url, "https://proxy.test/v1");
        // The key is never part of the public view.
        let public = ladder[0].public_json();
        assert!(!public.render().contains("k1"));
    }

    #[test]
    fn the_policy_off_clears_the_ladder_and_only_keeps_it() {
        let off = resolve(&env_of(&[("GROQ_API_KEY", "k1"), ("LB_FREE_POLICY", "off")]));
        assert!(off.is_empty());
        let only = resolve(&env_of(&[("GROQ_API_KEY", "k1"), ("LB_FREE_POLICY", "only")]));
        assert_eq!(only.len(), 1);
    }

    #[test]
    fn the_daily_budget_stops_taking_and_reports_itself() {
        let budget = Budget::new(2);
        assert!(budget.take());
        assert!(budget.take());
        assert!(!budget.take(), "the third call must go to the paid tier");
        let snapshot = budget.snapshot();
        assert_eq!(snapshot.get_u64("limit"), 2);
        assert_eq!(snapshot.get_u64("used"), 2);
        assert_eq!(snapshot.get_bool("exhausted"), true);
        assert_eq!(snapshot.get_u64("remaining"), 0);

        let unlimited = Budget::new(0);
        for _ in 0..10 {
            assert!(unlimited.take());
        }
        assert_eq!(unlimited.snapshot().get_bool("exhausted"), false);
    }
}
