//! Canonical state for one matter: what JEV reads, what it commits to, what the
//! branches return, and the evidence every claim must carry.
//!
//! The types here are the contract between the layers:
//!
//! * `MatterContext` — the request after the ingestion gate (language, regime,
//!   confidentiality, attachments, missing inputs);
//! * `JevPlan` — the DAG JEV commits to: which of the four branches run, in
//!   which wave, and what depends on what;
//! * `BranchResult` — what one branch hands upstream, with citations attached;
//! * `ProvenanceCitation` — the only shape a legal claim may cite;
//! * `ConflictTicket` — a disagreement the Final Orchestrator could not settle
//!   inside the branch loop;
//! * `HitlGate` — a human approval the run is waiting on.
//!
//! The rules encoded here are the non-negotiables of the architecture: four
//! branches and no invented ones, a dependency graph that is actually acyclic,
//! a re-dispatch loop that cannot run more than twice, and no citation that is
//! unverified or repealed.

use std::collections::{BTreeMap, BTreeSet};

use lb_json::Json;

/// The four specialist branches. Nothing else may appear in a plan.
pub const BRANCHES: [&str; 4] = ["research", "due_diligence", "contract", "compliance"];

/// Hard cap on the Final Orchestrator → JEV conflict loop.
pub const CONFLICT_LOOP_CAP: u8 = 2;

pub fn is_branch(id: &str) -> bool {
    BRANCHES.contains(&id)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Regime {
    /// Iranian domestic law.
    Domestic,
    /// Cross-border transaction or international arbitration.
    CrossBorder,
}

impl Regime {
    pub fn as_str(&self) -> &'static str {
        match self {
            Regime::Domestic => "domestic",
            Regime::CrossBorder => "cross_border",
        }
    }

    pub fn parse(text: &str) -> Regime {
        match text.trim().to_ascii_lowercase().as_str() {
            "cross_border" | "cross-border" | "international" => Regime::CrossBorder,
            _ => Regime::Domestic,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Urgency {
    Routine,
    Urgent,
    Critical,
}

impl Urgency {
    pub fn as_str(&self) -> &'static str {
        match self {
            Urgency::Routine => "routine",
            Urgency::Urgent => "urgent",
            Urgency::Critical => "critical",
        }
    }

    pub fn parse(text: &str) -> Urgency {
        match text.trim().to_ascii_lowercase().as_str() {
            "critical" | "فوری" => Urgency::Critical,
            "urgent" | "عاجل" => Urgency::Urgent,
            _ => Urgency::Routine,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Confidentiality {
    Public,
    Internal,
    Confidential,
    Restricted,
}

impl Confidentiality {
    pub fn as_str(&self) -> &'static str {
        match self {
            Confidentiality::Public => "public",
            Confidentiality::Internal => "internal",
            Confidentiality::Confidential => "confidential",
            Confidentiality::Restricted => "restricted",
        }
    }

    pub fn parse(text: &str) -> Confidentiality {
        match text.trim().to_ascii_lowercase().as_str() {
            "public" => Confidentiality::Public,
            "confidential" | "محرمانه" => Confidentiality::Confidential,
            "restricted" | "خیلی محرمانه" => Confidentiality::Restricted,
            _ => Confidentiality::Internal,
        }
    }
}

/// One uploaded file as the gate recorded it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttachmentRef {
    pub file_id: String,
    pub filename: String,
    pub pages: u32,
    /// `contract`, `articles`, `gazette`, `license`, `ledger`, `other`.
    pub kind: String,
}

impl AttachmentRef {
    pub fn to_json(&self) -> Json {
        Json::obj([
            ("file_id", Json::from(self.file_id.clone())),
            ("filename", Json::from(self.filename.clone())),
            ("pages", Json::from(self.pages as u64)),
            ("kind", Json::from(self.kind.clone())),
        ])
    }

    pub fn from_json(json: &Json) -> Option<AttachmentRef> {
        let file_id = json.get_str("file_id").to_string();
        if file_id.is_empty() {
            return None;
        }
        Some(AttachmentRef {
            file_id,
            filename: json.get_str("filename").to_string(),
            pages: json.get_u64("pages") as u32,
            kind: json.get_str("kind").to_string(),
        })
    }
}

/// The request as JEV receives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MatterContext {
    pub id: String,
    pub language: String,
    pub request: String,
    /// Free-form matter type: `contract_review`, `due_diligence`, `dispute`, …
    pub matter_type: String,
    pub regime: Regime,
    pub urgency: Urgency,
    pub confidentiality: Confidentiality,
    pub attachments: Vec<AttachmentRef>,
    /// Inputs the clarification loop must ask for before dispatch.
    pub missing: Vec<String>,
}

impl MatterContext {
    pub fn new(request: impl Into<String>, language: impl Into<String>) -> MatterContext {
        MatterContext {
            id: lb_crypto::random_id("matter"),
            language: language.into(),
            request: request.into(),
            matter_type: String::new(),
            regime: Regime::Domestic,
            urgency: Urgency::Routine,
            confidentiality: Confidentiality::Internal,
            attachments: Vec::new(),
            missing: Vec::new(),
        }
    }

    /// The clarification loop runs only when a critical input is missing.
    pub fn needs_clarification(&self) -> bool {
        !self.missing.is_empty()
    }

    pub fn to_json(&self) -> Json {
        Json::obj([
            ("id", Json::from(self.id.clone())),
            ("language", Json::from(self.language.clone())),
            ("request", Json::from(self.request.clone())),
            ("matter_type", Json::from(self.matter_type.clone())),
            ("regime", Json::from(self.regime.as_str())),
            ("urgency", Json::from(self.urgency.as_str())),
            ("confidentiality", Json::from(self.confidentiality.as_str())),
            (
                "attachments",
                Json::Arr(self.attachments.iter().map(AttachmentRef::to_json).collect()),
            ),
            (
                "missing",
                Json::Arr(self.missing.iter().cloned().map(Json::from).collect()),
            ),
            (
                "needs_clarification",
                Json::from(self.needs_clarification()),
            ),
        ])
    }

    pub fn from_json(json: &Json) -> Option<MatterContext> {
        let id = json.get_str("id").to_string();
        if id.is_empty() {
            return None;
        }
        Some(MatterContext {
            id,
            language: json.get_str("language").to_string(),
            request: json.get_str("request").to_string(),
            matter_type: json.get_str("matter_type").to_string(),
            regime: Regime::parse(json.get_str("regime")),
            urgency: Urgency::parse(json.get_str("urgency")),
            confidentiality: Confidentiality::parse(json.get_str("confidentiality")),
            attachments: json
                .get_arr("attachments")
                .iter()
                .filter_map(AttachmentRef::from_json)
                .collect(),
            missing: json.get_strings("missing"),
        })
    }
}

/// One branch in the plan: which wave it runs in and what it waits for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanStep {
    pub branch: String,
    pub wave: u8,
    pub depends_on: Vec<String>,
    /// Conditional steps stay dark unless the matter triggers them.
    pub conditional: bool,
    /// Why JEV activated this branch, in the user's language.
    pub reason: String,
}

impl PlanStep {
    pub fn new(branch: &str, wave: u8) -> PlanStep {
        PlanStep {
            branch: branch.to_string(),
            wave,
            depends_on: Vec::new(),
            conditional: false,
            reason: String::new(),
        }
    }

    pub fn to_json(&self) -> Json {
        Json::obj([
            ("branch", Json::from(self.branch.clone())),
            ("wave", Json::from(self.wave as u64)),
            (
                "depends_on",
                Json::Arr(self.depends_on.iter().cloned().map(Json::from).collect()),
            ),
            ("conditional", Json::from(self.conditional)),
            ("reason", Json::from(self.reason.clone())),
        ])
    }

    pub fn from_json(json: &Json) -> Option<PlanStep> {
        let branch = json.get_str("branch").to_string();
        if branch.is_empty() {
            return None;
        }
        Some(PlanStep {
            branch,
            wave: json.get_u64("wave") as u8,
            depends_on: json.get_strings("depends_on"),
            conditional: json.get_bool("conditional"),
            reason: json.get_str("reason").to_string(),
        })
    }
}

/// Why a plan was rejected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlanError {
    UnknownBranch(String),
    DuplicateBranch(String),
    MissingDependency(String),
    SelfDependency(String),
    DependencyCycle(String),
    WaveBeforeDependency { branch: String, dependency: String },
    LoopCapTooHigh(u8),
    Empty,
}

impl PlanError {
    pub fn describe(&self) -> String {
        match self {
            PlanError::UnknownBranch(branch) => {
                format!("'{branch}' is not one of the four specialist branches")
            }
            PlanError::DuplicateBranch(branch) => format!("'{branch}' appears twice in the plan"),
            PlanError::MissingDependency(dep) => {
                format!("the plan depends on '{dep}', which it does not dispatch")
            }
            PlanError::SelfDependency(branch) => format!("'{branch}' depends on itself"),
            PlanError::DependencyCycle(branch) => {
                format!("the dependency graph has a cycle through '{branch}'")
            }
            PlanError::WaveBeforeDependency { branch, dependency } => format!(
                "'{branch}' is scheduled in or before the wave of its dependency '{dependency}'"
            ),
            PlanError::LoopCapTooHigh(cap) => {
                format!("the conflict loop cap is {cap}; the architecture allows at most {CONFLICT_LOOP_CAP}")
            }
            PlanError::Empty => "the plan dispatches no branch".to_string(),
        }
    }
}

/// The DAG JEV commits to before any specialist starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JevPlan {
    pub id: String,
    pub steps: Vec<PlanStep>,
    /// How many times the Final Orchestrator may send the matter back.
    pub loop_cap: u8,
    /// Token budget shared by every branch, 0 = unlimited.
    pub budget_tokens: u64,
    pub created_ms: u64,
}

impl JevPlan {
    pub fn new(steps: Vec<PlanStep>) -> JevPlan {
        JevPlan {
            id: lb_crypto::random_id("plan"),
            steps,
            loop_cap: CONFLICT_LOOP_CAP,
            budget_tokens: 0,
            created_ms: crate::orchestrator::now_millis(),
        }
    }

    pub fn branches(&self) -> Vec<&str> {
        self.steps.iter().map(|step| step.branch.as_str()).collect()
    }

    /// Steps grouped by wave, so the runner can run one wave at a time.
    pub fn waves(&self) -> BTreeMap<u8, Vec<&PlanStep>> {
        let mut out: BTreeMap<u8, Vec<&PlanStep>> = BTreeMap::new();
        for step in &self.steps {
            out.entry(step.wave).or_default().push(step);
        }
        out
    }

    /// The graph must be a real DAG: known branches, no cycles, and every step
    /// strictly after the steps it waits for.
    pub fn validate(&self) -> Result<(), PlanError> {
        if self.steps.is_empty() {
            return Err(PlanError::Empty);
        }
        if self.loop_cap > CONFLICT_LOOP_CAP {
            return Err(PlanError::LoopCapTooHigh(self.loop_cap));
        }
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        for step in &self.steps {
            if !is_branch(&step.branch) {
                return Err(PlanError::UnknownBranch(step.branch.clone()));
            }
            if !seen.insert(step.branch.as_str()) {
                return Err(PlanError::DuplicateBranch(step.branch.clone()));
            }
        }
        for step in &self.steps {
            for dep in &step.depends_on {
                if dep == &step.branch {
                    return Err(PlanError::SelfDependency(step.branch.clone()));
                }
                let Some(other) = self.steps.iter().find(|s| &s.branch == dep) else {
                    return Err(PlanError::MissingDependency(dep.clone()));
                };
                if step.wave <= other.wave {
                    return Err(PlanError::WaveBeforeDependency {
                        branch: step.branch.clone(),
                        dependency: dep.clone(),
                    });
                }
            }
        }
        // Depth-first walk for cycles beyond the wave check (a cycle always
        // violates the wave rule, but the error should say so).
        for step in &self.steps {
            let mut stack = vec![step.branch.clone()];
            let mut visited: BTreeSet<String> = BTreeSet::new();
            while let Some(current) = stack.pop() {
                if !visited.insert(current.clone()) {
                    return Err(PlanError::DependencyCycle(current));
                }
                if let Some(next) = self.steps.iter().find(|s| s.branch == current) {
                    stack.extend(next.depends_on.iter().cloned());
                }
            }
        }
        Ok(())
    }

    pub fn to_json(&self) -> Json {
        Json::obj([
            ("id", Json::from(self.id.clone())),
            ("steps", Json::Arr(self.steps.iter().map(PlanStep::to_json).collect())),
            ("loop_cap", Json::from(self.loop_cap as u64)),
            ("budget_tokens", Json::from(self.budget_tokens)),
            ("created_ms", Json::from(self.created_ms)),
            (
                "branches",
                Json::Arr(self.branches().iter().map(|b| Json::from(*b)).collect()),
            ),
        ])
    }

    pub fn from_json(json: &Json) -> Option<JevPlan> {
        let steps: Vec<PlanStep> = json
            .get_arr("steps")
            .iter()
            .filter_map(PlanStep::from_json)
            .collect();
        if steps.is_empty() {
            return None;
        }
        Some(JevPlan {
            id: json.get_str("id").to_string(),
            steps,
            loop_cap: json.get_u64("loop_cap") as u8,
            budget_tokens: json.get_u64("budget_tokens"),
            created_ms: json.get_u64("created_ms"),
        })
    }
}

/// Whether a cited authority is still good law.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verification {
    Verified,
    Unverified,
    /// Repealed or superseded (`نسخ صریح / ضمنی`): blocked from delivery.
    Repealed,
}

impl Verification {
    pub fn as_str(&self) -> &'static str {
        match self {
            Verification::Verified => "verified",
            Verification::Unverified => "unverified",
            Verification::Repealed => "repealed",
        }
    }

    pub fn parse(text: &str) -> Verification {
        match text.trim().to_ascii_lowercase().as_str() {
            "verified" => Verification::Verified,
            "repealed" | "superseded" | "منسوخ" => Verification::Repealed,
            _ => Verification::Unverified,
        }
    }
}

/// The only shape a legal claim may cite.
#[derive(Clone, Debug, PartialEq)]
pub struct ProvenanceCitation {
    pub file_id: String,
    pub filename: String,
    pub page: u32,
    /// `ماده ۱۰ / تبصره ۲` or `article 10`.
    pub clause_ref: String,
    /// The exact words, so the quote can be found again.
    pub quote: String,
    pub confidence: f64,
    pub status: Verification,
}

impl ProvenanceCitation {
    pub fn new(filename: &str, page: u32, clause_ref: &str, quote: &str) -> ProvenanceCitation {
        ProvenanceCitation {
            file_id: String::new(),
            filename: filename.to_string(),
            page,
            clause_ref: clause_ref.to_string(),
            quote: quote.to_string(),
            confidence: 0.0,
            status: Verification::Unverified,
        }
    }

    /// A citation may reach the user only if it was verified and is not repealed.
    pub fn deliverable(&self) -> bool {
        self.status == Verification::Verified
            && !self.quote.trim().is_empty()
            && !self.clause_ref.trim().is_empty()
    }

    pub fn to_json(&self) -> Json {
        Json::obj([
            ("file_id", Json::from(self.file_id.clone())),
            ("filename", Json::from(self.filename.clone())),
            ("page", Json::from(self.page as u64)),
            ("clause_ref", Json::from(self.clause_ref.clone())),
            ("quote", Json::from(self.quote.clone())),
            ("confidence", Json::from(self.confidence)),
            ("status", Json::from(self.status.as_str())),
        ])
    }

    pub fn from_json(json: &Json) -> ProvenanceCitation {
        ProvenanceCitation {
            file_id: json.get_str("file_id").to_string(),
            filename: json.get_str("filename").to_string(),
            page: json.get_u64("page") as u32,
            clause_ref: json.get_str("clause_ref").to_string(),
            quote: json.get_str("quote").to_string(),
            confidence: json.get("confidence").and_then(|v| v.as_f64()).unwrap_or(0.0),
            status: Verification::parse(json.get_str("status")),
        }
    }
}

/// What one branch returns to the Final Orchestrator.
#[derive(Clone, Debug, PartialEq)]
pub struct BranchResult {
    pub branch: String,
    /// `COMPLETED`, `PARTIAL`, `BLOCKED`, `FAILED`.
    pub status: String,
    pub summary: String,
    pub findings: Vec<String>,
    pub citations: Vec<ProvenanceCitation>,
    /// `deal_breaker`, `high`, `medium`, `low`.
    pub risks: Vec<String>,
    pub waves_run: Vec<u8>,
    pub tokens: u64,
}

impl BranchResult {
    pub fn new(branch: &str, status: &str) -> BranchResult {
        BranchResult {
            branch: branch.to_string(),
            status: status.to_string(),
            summary: String::new(),
            findings: Vec::new(),
            citations: Vec::new(),
            risks: Vec::new(),
            waves_run: Vec::new(),
            tokens: 0,
        }
    }

    pub fn tokens_json(&self) -> u64 {
        self.tokens
    }

    /// The citation gate: anything unverified or repealed is a blocker, and a
    /// deal-breaker risk needs a human before the branch may pass.
    pub fn gate(&self) -> Result<(), Vec<String>> {
        let mut problems = Vec::new();
        for citation in &self.citations {
            if citation.status == Verification::Repealed {
                problems.push(format!(
                    "repealed authority cited: {} {}",
                    citation.filename, citation.clause_ref
                ));
            } else if !citation.deliverable() {
                problems.push(format!(
                    "unverified citation: {} {}",
                    citation.filename, citation.clause_ref
                ));
            }
        }
        if problems.is_empty() {
            Ok(())
        } else {
            Err(problems)
        }
    }

    pub fn has_deal_breaker(&self) -> bool {
        self.risks
            .iter()
            .any(|risk| risk.eq_ignore_ascii_case("deal_breaker"))
    }

    pub fn to_json(&self) -> Json {
        Json::obj([
            ("branch", Json::from(self.branch.clone())),
            ("status", Json::from(self.status.clone())),
            ("summary", Json::from(self.summary.clone())),
            (
                "findings",
                Json::Arr(self.findings.iter().cloned().map(Json::from).collect()),
            ),
            (
                "citations",
                Json::Arr(self.citations.iter().map(ProvenanceCitation::to_json).collect()),
            ),
            (
                "risks",
                Json::Arr(self.risks.iter().cloned().map(Json::from).collect()),
            ),
            (
                "waves_run",
                Json::Arr(self.waves_run.iter().map(|w| Json::from(*w as u64)).collect()),
            ),
            ("tokens", Json::from(self.tokens)),
            ("deal_breaker", Json::from(self.has_deal_breaker())),
        ])
    }
}

/// How a cross-branch conflict was settled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolution {
    /// The hierarchy of norms decided it (`قانون خاص/عام، مقدم/مؤخر`).
    Hierarchy,
    /// Sent back to JEV and re-dispatched.
    Redispatched,
    /// Escalated to the lawyer because the branches cannot be reconciled.
    Escalated,
    Open,
}

impl Resolution {
    pub fn as_str(&self) -> &'static str {
        match self {
            Resolution::Hierarchy => "hierarchy",
            Resolution::Redispatched => "redispatched",
            Resolution::Escalated => "escalated",
            Resolution::Open => "open",
        }
    }
}

/// One disagreement between branches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConflictTicket {
    pub id: String,
    pub branches: Vec<String>,
    pub issue: String,
    pub resolution: Resolution,
    /// 1-based; never above `CONFLICT_LOOP_CAP`.
    pub cycle: u8,
    pub note: String,
}

impl ConflictTicket {
    pub fn new(branches: &[&str], issue: &str) -> ConflictTicket {
        ConflictTicket {
            id: lb_crypto::random_id("conflict"),
            branches: branches.iter().map(|b| b.to_string()).collect(),
            issue: issue.to_string(),
            resolution: Resolution::Open,
            cycle: 1,
            note: String::new(),
        }
    }

    /// The loop is bounded: a ticket may not open a cycle beyond the cap.
    pub fn redispatched(&self) -> bool {
        self.resolution == Resolution::Redispatched
    }

    pub fn can_redispatch(&self) -> bool {
        self.resolution == Resolution::Open && self.cycle < CONFLICT_LOOP_CAP
    }

    pub fn to_json(&self) -> Json {
        Json::obj([
            ("id", Json::from(self.id.clone())),
            (
                "branches",
                Json::Arr(self.branches.iter().cloned().map(Json::from).collect()),
            ),
            ("issue", Json::from(self.issue.clone())),
            ("resolution", Json::from(self.resolution.as_str())),
            ("cycle", Json::from(self.cycle as u64)),
            ("note", Json::from(self.note.clone())),
        ])
    }
}

/// Which human decision the run is waiting for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HitlKind {
    /// Gate #1: a deal-breaker from due diligence.
    DealBreaker,
    /// Gate #2: lawyer sign-off before export.
    LawyerSignOff,
    /// The clarification loop's question to the user.
    Clarification,
}

impl HitlKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            HitlKind::DealBreaker => "deal_breaker",
            HitlKind::LawyerSignOff => "lawyer_sign_off",
            HitlKind::Clarification => "clarification",
        }
    }

    pub fn parse(text: &str) -> HitlKind {
        match text.trim() {
            "deal_breaker" => HitlKind::DealBreaker,
            "clarification" => HitlKind::Clarification,
            _ => HitlKind::LawyerSignOff,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GateStatus {
    Pending,
    Approved,
    Rejected,
    /// The run went on without a decision because the deployment has no gate.
    Bypassed,
}

impl GateStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            GateStatus::Pending => "pending",
            GateStatus::Approved => "approved",
            GateStatus::Rejected => "rejected",
            GateStatus::Bypassed => "bypassed",
        }
    }

    pub fn parse(text: &str) -> GateStatus {
        match text.trim() {
            "approved" => GateStatus::Approved,
            "rejected" => GateStatus::Rejected,
            "bypassed" => GateStatus::Bypassed,
            _ => GateStatus::Pending,
        }
    }
}

/// A human approval the run is paused on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HitlGate {
    pub id: String,
    pub kind: HitlKind,
    pub status: GateStatus,
    pub question: String,
    pub requested_ms: u64,
    pub decided_ms: u64,
    pub decided_by: String,
}

impl HitlGate {
    pub fn new(kind: HitlKind, question: &str) -> HitlGate {
        HitlGate {
            id: lb_crypto::random_id("gate"),
            kind,
            status: GateStatus::Pending,
            question: question.to_string(),
            requested_ms: crate::orchestrator::now_millis(),
            decided_ms: 0,
            decided_by: String::new(),
        }
    }

    pub fn pending(&self) -> bool {
        self.status == GateStatus::Pending
    }

    pub fn decide(&mut self, approved: bool, by: &str, note: &str) {
        self.status = if approved {
            GateStatus::Approved
        } else {
            GateStatus::Rejected
        };
        self.decided_ms = crate::orchestrator::now_millis();
        self.decided_by = by.to_string();
        if !note.is_empty() {
            self.question = format!("{} — {}", self.question, note);
        }
    }

    pub fn to_json(&self) -> Json {
        Json::obj([
            ("id", Json::from(self.id.clone())),
            ("kind", Json::from(self.kind.as_str())),
            ("status", Json::from(self.status.as_str())),
            ("question", Json::from(self.question.clone())),
            ("requested_ms", Json::from(self.requested_ms)),
            ("decided_ms", Json::from(self.decided_ms)),
            ("decided_by", Json::from(self.decided_by.clone())),
        ])
    }

    pub fn from_json(json: &Json) -> HitlGate {
        HitlGate {
            id: json.get_str("id").to_string(),
            kind: HitlKind::parse(json.get_str("kind")),
            status: GateStatus::parse(json.get_str("status")),
            question: json.get_str("question").to_string(),
            requested_ms: json.get_u64("requested_ms"),
            decided_ms: json.get_u64("decided_ms"),
            decided_by: json.get_str("decided_by").to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan_of(steps: Vec<PlanStep>) -> JevPlan {
        JevPlan::new(steps)
    }

    #[test]
    fn four_parallel_branches_form_a_valid_plan() {
        let plan = plan_of(BRANCHES.iter().map(|b| PlanStep::new(b, 1)).collect());
        assert!(plan.validate().is_ok(), "{:?}", plan.validate());
        assert_eq!(plan.waves().len(), 1);
        assert_eq!(plan.branches(), BRANCHES.to_vec());
    }

    #[test]
    fn a_fifth_branch_is_refused() {
        let plan = plan_of(vec![PlanStep::new("research", 1), PlanStep::new("litigation", 1)]);
        assert_eq!(
            plan.validate(),
            Err(PlanError::UnknownBranch("litigation".to_string()))
        );
    }

    #[test]
    fn a_cycle_or_a_late_dependency_is_refused() {
        let mut step = PlanStep::new("compliance", 1);
        step.depends_on = vec!["due_diligence".to_string()];
        let late = PlanStep::new("due_diligence", 1);
        let plan = plan_of(vec![late, step]);
        assert!(matches!(
            plan.validate(),
            Err(PlanError::WaveBeforeDependency { .. })
        ));

        let mut first = PlanStep::new("research", 2);
        first.depends_on = vec!["compliance".to_string()];
        let mut second = PlanStep::new("compliance", 1);
        second.depends_on = vec!["research".to_string()];
        assert!(matches!(
            plan_of(vec![first, second]).validate(),
            Err(PlanError::WaveBeforeDependency { .. }) | Err(PlanError::DependencyCycle(_))
        ));
    }

    #[test]
    fn the_conflict_loop_cannot_exceed_two_cycles() {
        let mut plan = plan_of(vec![PlanStep::new("research", 1)]);
        plan.loop_cap = 3;
        assert_eq!(plan.validate(), Err(PlanError::LoopCapTooHigh(3)));

        let mut ticket = ConflictTicket::new(&["contract", "research"], "clause 5 vs article 10");
        ticket.cycle = 1;
        assert!(ticket.can_redispatch());
        ticket.cycle = 2;
        assert!(!ticket.can_redispatch(), "a third cycle is not allowed");
    }

    #[test]
    fn a_repealed_or_unverified_citation_never_reaches_the_user() {
        let mut result = BranchResult::new("research", "COMPLETED");
        let mut good = ProvenanceCitation::new("قانون مدنی.pdf", 12, "ماده ۱۰", "متن ماده");
        good.status = Verification::Verified;
        result.citations.push(good.clone());
        assert!(result.gate().is_ok());

        let mut repealed = good.clone();
        repealed.status = Verification::Repealed;
        result.citations.push(repealed);
        assert!(result.gate().is_err());

        let mut bare = good;
        bare.quote = "  ".to_string();
        let mut other = BranchResult::new("contract", "COMPLETED");
        other.citations.push(bare);
        assert!(other.gate().is_err());
    }

    #[test]
    fn a_deal_breaker_is_recognised_as_a_human_gate() {
        let mut result = BranchResult::new("due_diligence", "PARTIAL");
        result.risks = vec!["high".to_string(), "deal_breaker".to_string()];
        assert!(result.has_deal_breaker());
        let mut gate = HitlGate::new(HitlKind::DealBreaker, "تأیید وکیل لازم است");
        assert!(gate.pending());
        gate.decide(true, "sara", "بررسی شد");
        assert_eq!(gate.status, GateStatus::Approved);
        assert!(!gate.pending());
    }

    #[test]
    fn the_matter_context_survives_a_round_trip() {
        let mut matter = MatterContext::new("قرارداد را بررسی کن", "fa");
        matter.matter_type = "contract_review".to_string();
        matter.regime = Regime::CrossBorder;
        matter.confidentiality = Confidentiality::Restricted;
        matter.attachments.push(AttachmentRef {
            file_id: "f1".to_string(),
            filename: "lease.pdf".to_string(),
            pages: 12,
            kind: "contract".to_string(),
        });
        let back = MatterContext::from_json(&matter.to_json()).expect("round trip");
        assert_eq!(back, matter);

        let plan = plan_of(BRANCHES.iter().map(|b| PlanStep::new(b, 1)).collect());
        let plan_back = JevPlan::from_json(&plan.to_json()).expect("plan round trip");
        assert_eq!(plan_back.steps.len(), 4);
        assert_eq!(plan_back.loop_cap, CONFLICT_LOOP_CAP);
        assert!(plan_back.validate().is_ok());
    }
}
