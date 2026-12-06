//! The model pool: free providers first, paid models when they run out.
//!
//! Legal Brain does not send every token to the most expensive endpoint. Each
//! call is classified first, then served by a tier:
//!
//! * **free** — routing, scope checks, sub-agent micro-tasks, memory notes;
//! * **standard** — specialist analysis;
//! * **premium** — final synthesis, or the explicit "deep" request.
//!
//! If a tier is unavailable or fails (timeout, 429, 5xx, empty stream), the
//! pool escalates to the next tier and records every attempt, so the record
//! always shows which model actually produced the text. Three environment
//! blocks configure the three slots — `LB_LLM_*` (standard), `LB_LLM_FREE_*`
//! and `LB_LLM_PREMIUM_*` — and a deployment with only `LB_LLM_*` behaves
//! exactly like a single-model installation.
//!
//! Costs are configuration, not guesses: `*_COST_PER_1K` sets the price per
//! thousand tokens used for the "what did this run cost" figure in the record
//! and in the administrator's usage view.

use crate::freeapi;
use crate::llm::{Completion, GenOptions, LlmClient, LlmError, LlmConfig, Message};
use crate::privacy::{Level, Privacy, Report, StreamRestorer, Vault};
use lb_json::Json;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tier {
    Free,
    Standard,
    Premium,
}

impl Tier {
    pub fn as_str(&self) -> &'static str {
        match self {
            Tier::Free => "free",
            Tier::Standard => "standard",
            Tier::Premium => "premium",
        }
    }

    pub fn label_fa(&self) -> &'static str {
        match self {
            Tier::Free => "رایگان",
            Tier::Standard => "استاندارد",
            Tier::Premium => "پیشرفته",
        }
    }

    pub fn parse(text: &str) -> Option<Tier> {
        match text.trim().to_ascii_lowercase().as_str() {
            "free" | "cheap" | "light" | "رایگان" => Some(Tier::Free),
            "standard" | "default" | "mid" | "استاندارد" => Some(Tier::Standard),
            "premium" | "deep" | "heavy" | "پیشرفته" => Some(Tier::Premium),
            _ => None,
        }
    }
}

/// How much thinking a call needs. The class decides which tier is tried first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkClass {
    /// Mechanical work: routing, scope verdicts, sub-agent extraction.
    Light,
    /// A specialist analysing the request inside its discipline.
    Standard,
    /// Final synthesis across agents, or a request the user marked as deep.
    Deep,
}

impl WorkClass {
    pub fn as_str(&self) -> &'static str {
        match self {
            WorkClass::Light => "light",
            WorkClass::Standard => "standard",
            WorkClass::Deep => "deep",
        }
    }

    /// Tiers to try, in order.
    fn chain(&self) -> &'static [Tier] {
        match self {
            WorkClass::Light => &[Tier::Free, Tier::Standard, Tier::Premium],
            WorkClass::Standard => &[Tier::Standard, Tier::Free, Tier::Premium],
            WorkClass::Deep => &[Tier::Premium, Tier::Standard, Tier::Free],
        }
    }
}

#[derive(Clone)]
pub struct Slot {
    pub tier: Tier,
    pub client: LlmClient,
    pub cost_per_1k: f64,
}

impl Slot {
    pub fn name(&self) -> String {
        self.client.config.model.clone()
    }
}

/// One call's outcome, including where it was served and what it cost.
#[derive(Clone, Debug)]
pub struct Served {
    pub completion: Completion,
    pub tier: Tier,
    pub model: String,
    pub cost_usd: f64,
    /// Every tier attempted, in order, with its error if it failed.
    pub attempts: Vec<(String, Option<String>)>,
    /// What the privacy gate removed before this call left the process.
    pub privacy: Report,
}

impl Served {
    /// Who actually answered: `free:groq-cloud`, or the tier name. The record
    /// and the live panel show this, so "which model wrote this" is never a
    /// guess.
    pub fn served_by(&self) -> String {
        self.attempts
            .iter()
            .rev()
            .find(|(_, error)| error.is_none())
            .map(|(label, _)| label.clone())
            .unwrap_or_else(|| self.tier.as_str().to_string())
    }

    /// The free provider that answered, when one did.
    pub fn provider(&self) -> Option<String> {
        let label = self.served_by();
        label.strip_prefix("free:").map(|slug| slug.to_string())
    }
}

impl Served {
    pub fn tier_json(&self) -> Json {
        Json::obj([
            ("tier", Json::from(self.tier.as_str())),
            ("tier_fa", Json::from(self.tier.label_fa())),
            ("model", Json::from(self.model.clone())),
            ("cost_usd", Json::from(round4(self.cost_usd))),
            (
                "attempts",
                Json::Arr(
                    self.attempts
                        .iter()
                        .map(|(tier, error)| {
                            Json::obj([
                                ("tier", Json::from(tier.clone())),
                                (
                                    "error",
                                    Json::from(error.clone().unwrap_or_default()),
                                ),
                            ])
                        })
                        .collect(),
                ),
            ),
        ])
    }
}

#[derive(Clone)]
pub struct ModelPool {
    pub slots: Vec<Slot>,
    /// Force every call onto one tier (`LB_MODEL_POLICY=free|standard|premium`).
    pub forced: Option<Tier>,
    /// Free API providers, in the order they are tried (`freeapi`).
    pub free_ladder: Vec<freeapi::Resolved>,
    /// Whether the free ladder may be used, is preferred, or is the only option.
    pub free_policy: freeapi::Policy,
    /// Today's allowance of free calls; spent calls move to the paid tiers.
    pub free_budget: Arc<freeapi::Budget>,
    /// The privacy gate every model call passes through.
    privacy: Privacy,
}

impl ModelPool {
    /// Assemble a pool from explicit slots (tests, embedded deployments).
    pub fn new(slots: Vec<Slot>, forced: Option<Tier>) -> ModelPool {
        assert!(!slots.is_empty(), "a model pool needs at least one slot");
        ModelPool {
            slots,
            forced,
            free_ladder: Vec::new(),
            free_policy: freeapi::Policy::Prefer,
            free_budget: Arc::new(freeapi::Budget::new(0)),
            privacy: Privacy::from_env(),
        }
    }

    /// Attach a free ladder (tests, embedded deployments, `from_env`).
    pub fn with_free_ladder(
        mut self,
        ladder: Vec<freeapi::Resolved>,
        policy: freeapi::Policy,
        budget: freeapi::Budget,
    ) -> ModelPool {
        self.free_ladder = ladder;
        self.free_policy = policy;
        self.free_budget = Arc::new(budget);
        self
    }

    pub fn with_privacy(mut self, privacy: Privacy) -> ModelPool {
        self.privacy = privacy;
        self
    }

    pub fn privacy(&self) -> &Privacy {
        &self.privacy
    }

    pub fn single(client: LlmClient) -> ModelPool {
        ModelPool {
            slots: vec![Slot { tier: Tier::Standard, client, cost_per_1k: 0.0 }],
            forced: None,
            free_ladder: Vec::new(),
            free_policy: freeapi::Policy::Prefer,
            free_budget: Arc::new(freeapi::Budget::new(0)),
            privacy: Privacy::from_env(),
        }
    }

    /// Build the pool from the environment. `default_client` is the standard
    /// slot; the free and premium slots are added when their model is set.
    pub fn from_env(default_client: LlmClient) -> ModelPool {
        // The plain `LB_LLM_*` block is the standard slot; a dedicated
        // `LB_LLM_STANDARD_*` block overrides it when present.
        let standard_client = tier_client("LB_LLM_STANDARD").unwrap_or(default_client);
        let mut slots = vec![Slot {
            tier: Tier::Standard,
            cost_per_1k: cost("LB_LLM_STANDARD_COST_PER_1K", 0.0),
            client: standard_client,
        }];
        for (tier, prefix, fallback_cost) in [
            (Tier::Free, "LB_LLM_FREE", 0.0),
            (Tier::Premium, "LB_LLM_PREMIUM", 0.0),
        ] {
            if let Some(client) = tier_client(prefix) {
                slots.push(Slot {
                    tier,
                    client,
                    cost_per_1k: cost(&format!("{prefix}_COST_PER_1K"), fallback_cost),
                });
            }
        }
        let forced = std::env::var("LB_MODEL_POLICY")
            .ok()
            .and_then(|value| Tier::parse(&value));
        // Free providers are discovered from the environment: any key present
        // joins the ladder, in the catalogue's order.
        ModelPool {
            slots,
            forced,
            free_ladder: freeapi::from_env(),
            free_policy: freeapi::Policy::from_env(),
            free_budget: Arc::new(freeapi::Budget::from_env()),
            privacy: Privacy::from_env(),
        }
    }

    pub fn is_configured(&self) -> bool {
        self.slots.iter().any(|slot| slot.client.is_configured()) || !self.free_ladder.is_empty()
    }

    pub fn tier_configured(&self, tier: Tier) -> bool {
        if tier == Tier::Free && self.free_policy != freeapi::Policy::Off && !self.free_ladder.is_empty() {
            return true;
        }
        self.slots
            .iter()
            .any(|slot| slot.tier == tier && slot.client.is_configured())
    }

    /// Every configured slot of one tier, in order.
    fn slots_of(&self, tier: Tier) -> Vec<&Slot> {
        self.slots
            .iter()
            .filter(|slot| slot.tier == tier && slot.client.is_configured())
            .collect()
    }

    fn free_client(&self, item: &freeapi::Resolved) -> LlmClient {
        let mut config = LlmConfig::from_env();
        config.base_url = item.base_url.clone();
        config.model = item.model.clone();
        config.api_key = item.api_key.clone();
        LlmClient::new(config)
    }

    /// The free ladder as the UI and the record see it: no keys, ever.
    pub fn free_summary(&self) -> Json {
        Json::obj([
            ("policy", Json::from(self.free_policy.as_str())),
            ("budget", self.free_budget.snapshot()),
            (
                "providers",
                Json::Arr(self.free_ladder.iter().map(|item| item.public_json()).collect()),
            ),
            ("source", Json::from(freeapi::SOURCE)),
        ])
    }

    pub fn slot(&self, tier: Tier) -> Option<&Slot> {
        self.slots
            .iter()
            .find(|slot| slot.tier == tier && slot.client.is_configured())
    }

    /// The client used for defaults (max tokens, temperature, language model
    /// name in the banners): the best configured slot.
    pub fn primary(&self) -> &LlmClient {
        self.slot(Tier::Standard)
            .or_else(|| self.slot(Tier::Premium))
            .or_else(|| self.slot(Tier::Free))
            .map(|slot| &slot.client)
            .unwrap_or(&self.slots[0].client)
    }

    pub fn has_premium(&self) -> bool {
        self.tier_configured(Tier::Premium)
    }

    pub fn describe(&self) -> Json {
        let mut rows: Vec<Json> = self
            .slots
                .iter()
                .map(|slot| {
                    Json::obj([
                        ("tier", Json::from(slot.tier.as_str())),
                        ("tier_fa", Json::from(slot.tier.label_fa())),
                        ("model", Json::from(slot.client.config.model.clone())),
                        ("base_url", Json::from(slot.client.config.base_url.clone())),
                        (
                            "configured",
                            Json::from(slot.client.is_configured()),
                        ),
                        ("cost_per_1k", Json::from(slot.cost_per_1k)),
                    ])
                })
                .collect();
        for item in &self.free_ladder {
            rows.push(Json::obj([
                ("tier", Json::from("free")),
                ("tier_fa", Json::from(Tier::Free.label_fa())),
                ("provider", Json::from(item.slug.clone())),
                ("model", Json::from(item.model.clone())),
                ("base_url", Json::from(item.base_url.clone())),
                ("configured", Json::from(true)),
                ("anonymous", Json::from(item.anonymous)),
                ("cost_per_1k", Json::from(0.0)),
            ]));
        }
        Json::Arr(rows)
    }

    /// The tier a call of this class will start on, without making the call.
    pub fn planned_tier(&self, class: WorkClass) -> Tier {
        if let Some(forced) = self.forced {
            return forced;
        }
        for tier in class.chain() {
            if !self.tier_allowed(*tier) {
                continue;
            }
            if self.tier_configured(*tier) {
                return *tier;
            }
        }
        Tier::Standard
    }

    /// Does the free policy allow this tier to be used at all?
    fn tier_allowed(&self, tier: Tier) -> bool {
        match (self.free_policy, tier) {
            (freeapi::Policy::Off, Tier::Free) => false,
            (freeapi::Policy::Only, Tier::Free) => true,
            (freeapi::Policy::Only, _) => false,
            _ => true,
        }
    }

    fn order(&self, class: WorkClass) -> Vec<Tier> {
        let mut order = Vec::new();
        if let Some(forced) = self.forced {
            order.push(forced);
        }
        for tier in class.chain() {
            if !order.contains(tier) && self.tier_allowed(*tier) {
                order.push(*tier);
            }
        }
        // Any tier the chain does not name still exists as a last resort, so a
        // deployment never fails just because the preferred slot is down.
        for tier in [Tier::Free, Tier::Standard, Tier::Premium] {
            if !order.contains(&tier) && self.tier_allowed(tier) {
                order.push(tier);
            }
        }
        order
    }

    /// Run one completion, escalating through the free providers and then the
    /// tiers until one answers. Every attempt is recorded with the provider or
    /// tier it used, so the record always shows who produced the text.
    pub fn complete(
        &self,
        class: WorkClass,
        messages: &[Message],
        options: &GenOptions,
        on_delta: &mut dyn FnMut(&str),
    ) -> Result<Served, LlmError> {
        let mut attempts: Vec<(String, Option<String>)> = Vec::new();
        let mut last_error: Option<LlmError> = None;
        // When the day's free allowance is spent, the paid tiers take over. The
        // record says so instead of leaving the reader to guess.
        let free_allowed = match self.free_policy {
            freeapi::Policy::Off => false,
            _ => true,
        };
        let mut budget_spent = false;
        for tier in self.order(class) {
            if tier == Tier::Free {
                if free_allowed && !budget_spent && !self.free_ladder.is_empty() {
                    for item in &self.free_ladder {
                        if !self.free_budget.take() {
                            budget_spent = true;
                            attempts.push((
                                format!("free:{}", item.slug),
                                Some("daily free budget spent; using the paid tier".to_string()),
                            ));
                            break;
                        }
                        let client = self.free_client(item);
                        match client.complete(messages, options, on_delta) {
                            Ok(completion) => {
                                attempts.push((format!("free:{}", item.slug), None));
                                let tokens =
                                    (completion.prompt_tokens + completion.completion_tokens) as f64;
                                let cost = free_cost() * tokens / 1000.0;
                                return Ok(Served {
                                    model: completion.model.clone(),
                                    completion,
                                    tier: Tier::Free,
                                    cost_usd: cost,
                                    attempts,
                                    privacy: Report::default(),
                                });
                            }
                            Err(err) => {
                                // A rate limit, a dead key or a stale model name
                                // moves the call to the next free provider.
                                attempts.push((format!("free:{}", item.slug), Some(err.message.clone())));
                                last_error = Some(err);
                            }
                        }
                    }
                }
            }
            for slot in self.slots_of(tier) {
                match slot.client.complete(messages, options, on_delta) {
                    Ok(completion) => {
                        attempts.push((tier.as_str().to_string(), None));
                        let tokens = (completion.prompt_tokens + completion.completion_tokens) as f64;
                        let cost_usd = slot.cost_per_1k * tokens / 1000.0;
                        return Ok(Served {
                            model: completion.model.clone(),
                            completion,
                            tier,
                            cost_usd,
                            attempts,
                            privacy: Report::default(),
                        });
                    }
                    Err(err) => {
                        attempts.push((tier.as_str().to_string(), Some(err.message.clone())));
                        // A non-retryable error (bad payload, empty answer) is a
                        // property of this endpoint, so escalate to keep working.
                        last_error = Some(err);
                    }
                }
            }
        }
        if self.free_policy == freeapi::Policy::Only && self.free_ladder.is_empty() {
            return Err(LlmError {
                message: "LB_FREE_POLICY=only but no free provider is configured (set e.g. GROQ_API_KEY)".to_string(),
                retryable: false,
            });
        }
        Err(last_error.unwrap_or(LlmError {
            message: "no model is configured for this deployment".to_string(),
            retryable: false,
        }))
    }
}

impl ModelPool {
    /// The audited entry point. Every payload is anonymised before it leaves
    /// and re-identified before it is returned, so a caller can never talk to a
    /// model without the gate.
    pub fn complete_for(
        &self,
        level: Level,
        class: WorkClass,
        messages: &[Message],
        options: &GenOptions,
        on_delta: &mut dyn FnMut(&str),
    ) -> Result<Served, LlmError> {
        if level == Level::Off {
            let mut served = self.complete(class, messages, options, on_delta)?;
            served.privacy = Report { mode: Level::Off.as_str(), ..Report::default() };
            return Ok(served);
        }
        let mut vault = Vault::default();
        let mut report = Report { mode: level.as_str(), ..Report::default() };
        let mut anonymised: Vec<Message> = Vec::with_capacity(messages.len());
        for message in messages {
            let outcome = self.privacy.apply(level, &message.content);
            report.merge(&outcome.report);
            if let Some(reason) = &outcome.report.blocked {
                return Err(LlmError {
                    message: format!(
                        "privacy gate blocked this call ({reason}): the payload contains a secret that must not be sent to a model"
                    ),
                    retryable: false,
                });
            }
            vault.extend(&outcome.vault);
            anonymised.push(Message { role: message.role, content: outcome.text });
        }
        let mut served = {
            let mut restorer = StreamRestorer::new(&vault);
            let result = {
                let mut wrapped = |delta: &str| {
                    let restored = restorer.feed(delta);
                    if !restored.is_empty() {
                        on_delta(&restored);
                    }
                };
                self.complete(class, &anonymised, options, &mut wrapped)
            };
            let tail = restorer.finish();
            if !tail.is_empty() {
                on_delta(&tail);
            }
            result
        }?;
        served.completion.text = vault.restore(&served.completion.text);
        served.privacy = report;
        Ok(served)
    }
}

fn tier_client(prefix: &str) -> Option<LlmClient> {
    let model = std::env::var(format!("{prefix}_MODEL")).ok()?;
    if model.trim().is_empty() {
        return None;
    }
    let base = std::env::var(format!("{prefix}_BASE_URL"))
        .ok()
        .map(|value| value.trim().trim_end_matches('/').to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "https://api.x.ai/v1".to_string());
    let api_key = crate::secrets::lookup(&format!("{prefix}_API_KEY"))
        .or_else(|| crate::secrets::lookup("XAI_API_KEY"))
        .unwrap_or_default();
    let mut config = LlmConfig::from_env();
    config.base_url = base;
    config.model = model.trim().to_string();
    config.api_key = api_key;
    if let Ok(value) = std::env::var(format!("{prefix}_MAX_TOKENS")) {
        if let Ok(n) = value.trim().parse::<u32>() {
            if n >= 64 {
                config.max_tokens = n;
            }
        }
    }
    Some(LlmClient::new(config))
}

/// Free providers are free: the price is configuration only, for deployments
/// that route the ladder through a paid proxy.
fn free_cost() -> f64 {
    cost("LB_FREE_COST_PER_1K", 0.0)
}

fn cost(key: &str, fallback: f64) -> f64 {
    std::env::var(key)
        .ok()
        .and_then(|value| value.trim().parse::<f64>().ok())
        .filter(|value| *value >= 0.0)
        .unwrap_or(fallback)
}

fn round4(value: f64) -> f64 {
    (value * 10_000.0).round() / 10_000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client(model: &str, base: &str) -> LlmClient {
        LlmClient::new(LlmConfig {
            base_url: base.to_string(),
            model: model.to_string(),
            api_key: "k".to_string(),
            ..Default::default()
        })
    }

    #[test]
    fn tiers_order_by_cost() {
        assert!(Tier::Free < Tier::Standard);
        assert!(Tier::Standard < Tier::Premium);
        assert_eq!(Tier::parse("PREMIUM"), Some(Tier::Premium));
        assert_eq!(Tier::parse("nope"), None);
    }

    #[test]
    fn light_work_starts_free_and_deep_work_starts_premium() {
        let pool = ModelPool {
            slots: vec![
                Slot { tier: Tier::Free, client: client("free-small", "https://free.test/v1"), cost_per_1k: 0.0 },
                Slot { tier: Tier::Standard, client: client("std", "https://std.test/v1"), cost_per_1k: 0.4 },
                Slot { tier: Tier::Premium, client: client("big", "https://big.test/v1"), cost_per_1k: 3.0 },
            ],
            forced: None,
            free_ladder: Vec::new(),
            free_policy: freeapi::Policy::Prefer,
            free_budget: Arc::new(freeapi::Budget::new(0)),
            privacy: Privacy::from_env(),
        };
        assert_eq!(pool.planned_tier(WorkClass::Light), Tier::Free);
        assert_eq!(pool.planned_tier(WorkClass::Standard), Tier::Standard);
        assert_eq!(pool.planned_tier(WorkClass::Deep), Tier::Premium);
        assert_eq!(pool.order(WorkClass::Light).first(), Some(&Tier::Free));
        assert_eq!(pool.order(WorkClass::Deep)[..2], [Tier::Premium, Tier::Standard]);
    }

    #[test]
    fn a_single_slot_pool_serves_everything_from_standard() {
        let pool = ModelPool::single(client("only", "https://only.test/v1"));
        assert!(pool.is_configured());
        assert_eq!(pool.planned_tier(WorkClass::Light), Tier::Standard);
        assert_eq!(pool.planned_tier(WorkClass::Deep), Tier::Standard);
        assert!(!pool.has_premium());
    }

    #[test]
    fn forcing_a_policy_narrows_the_chain() {
        let pool = ModelPool {
            slots: vec![
                Slot { tier: Tier::Free, client: client("free", "https://free.test/v1"), cost_per_1k: 0.0 },
                Slot { tier: Tier::Standard, client: client("std", "https://std.test/v1"), cost_per_1k: 0.4 },
            ],
            forced: Some(Tier::Free),
            free_ladder: Vec::new(),
            free_policy: freeapi::Policy::Prefer,
            free_budget: Arc::new(freeapi::Budget::new(0)),
            privacy: Privacy::from_env(),
        };
        assert_eq!(pool.planned_tier(WorkClass::Deep), Tier::Free);
        // The policy picks the starting tier; the class chain is the escalation
        // order behind it, so a failing free endpoint still reaches a paid one.
        // Deep work escalates free → premium → standard when forced onto the
        // free tier; availability always beats the preference.
        assert_eq!(
            pool.order(WorkClass::Deep),
            vec![Tier::Free, Tier::Premium, Tier::Standard]
        );
    }

    #[test]
    fn description_lists_every_slot() {
        let pool = ModelPool::single(client("only", "https://only.test/v1"));
        let described = pool.describe();
        assert_eq!(described.as_arr().unwrap().len(), 1);
        assert_eq!(described.as_arr().unwrap()[0].get_str("tier"), "standard");
    }
}
