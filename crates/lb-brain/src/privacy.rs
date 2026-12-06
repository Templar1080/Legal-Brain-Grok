//! The privacy gate: nothing leaves for a model before it is audited.
//!
//! Legal work is full of data that must not be handed to a third-party model:
//! names, national IDs, bank accounts, phone numbers, addresses, file numbers,
//! API keys. Every model call therefore runs through this gate:
//!
//! ```text
//! prompt ──▶ detect ──▶ replace with [[PERSON_1]] ──▶ provider
//!                                                       │
//! answer ◀── re-identify (vault) ◀── model output ◀──────┘
//! ```
//!
//! The mapping from placeholder to original never leaves the process: it lives
//! in the vault of a single call, is used to restore the answer, and is dropped.
//! Only aggregate counts (\"3 names, 1 national ID\") reach the execution record,
//! never the values themselves.
//!
//! Four modes, per agent and per sub-agent:
//!
//! * `off` — no redaction (a deployment that runs a model inside its own trust
//!   boundary);
//! * `balanced` (default) — direct identifiers and names;
//! * `strict` — additionally dates of birth, bare digit runs, and every URL;
//! * `enforce` — like strict, but a detected secret (key, token, private key)
//!   **blocks** the call instead of only redacting it.
//!
//! Detection is deterministic and hand-written (no third-party crates, no
//! network): the goal is a defensible, auditable gate, not a perfect NLP tool.

use std::collections::BTreeMap;

use lb_json::Json;

/// How much the gate removes before the text leaves the process.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Off,
    Balanced,
    Strict,
    Enforce,
}

impl Level {
    pub fn as_str(&self) -> &'static str {
        match self {
            Level::Off => "off",
            Level::Balanced => "balanced",
            Level::Strict => "strict",
            Level::Enforce => "enforce",
        }
    }

    pub fn label_fa(&self) -> &'static str {
        match self {
            Level::Off => "خاموش",
            Level::Balanced => "متعادل",
            Level::Strict => "سختگیرانه",
            Level::Enforce => "الزامی",
        }
    }

    pub fn parse(text: &str) -> Option<Level> {
        match text.trim().to_ascii_lowercase().as_str() {
            "off" | "none" | "0" | "خاموش" => Some(Level::Off),
            "balanced" | "on" | "default" | "متعادل" => Some(Level::Balanced),
            "strict" | "high" | "سختگیرانه" => Some(Level::Strict),
            "enforce" | "block" | "الزامی" => Some(Level::Enforce),
            _ => None,
        }
    }

    pub fn from_name(text: &str) -> Level {
        Level::parse(text).unwrap_or(Level::Balanced)
    }
}

/// One detected span, in character indices.
struct Hit {
    start: usize,
    end: usize,
    category: Category,
    /// Hard secrets block a call in `enforce`.
    secret: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Category {
    Secret,
    Email,
    Url,
    Iban,
    Card,
    Phone,
    NationalId,
    PostalCode,
    CaseNumber,
    Address,
    Person,
    Organisation,
    DateOfBirth,
    Digits,
}

impl Category {
    pub fn as_str(&self) -> &'static str {
        match self {
            Category::Secret => "secret",
            Category::Email => "email",
            Category::Url => "url",
            Category::Iban => "iban",
            Category::Card => "card",
            Category::Phone => "phone",
            Category::NationalId => "national_id",
            Category::PostalCode => "postal_code",
            Category::CaseNumber => "case_number",
            Category::Address => "address",
            Category::Person => "person",
            Category::Organisation => "organisation",
            Category::DateOfBirth => "date_of_birth",
            Category::Digits => "digits",
        }
    }

    pub fn code(&self) -> &'static str {
        match self {
            Category::Secret => "SECRET",
            Category::Email => "EMAIL",
            Category::Url => "URL",
            Category::Iban => "IBAN",
            Category::Card => "CARD",
            Category::Phone => "PHONE",
            Category::NationalId => "NATIONALID",
            Category::PostalCode => "POSTAL",
            Category::CaseNumber => "CASE",
            Category::Address => "ADDRESS",
            Category::Person => "PERSON",
            Category::Organisation => "ORG",
            Category::DateOfBirth => "DOB",
            Category::Digits => "NUMBER",
        }
    }

    pub fn label_fa(&self) -> &'static str {
        match self {
            Category::Secret => "کلید یا گذرواژه",
            Category::Email => "رایانامه",
            Category::Url => "نشانی وب",
            Category::Iban => "شمارهٔ شبا",
            Category::Card => "شمارهٔ کارت",
            Category::Phone => "شمارهٔ تماس",
            Category::NationalId => "کد ملی",
            Category::PostalCode => "کد پستی",
            Category::CaseNumber => "شمارهٔ پرونده",
            Category::Address => "نشانی",
            Category::Person => "نام شخص",
            Category::Organisation => "نام سازمان",
            Category::DateOfBirth => "تاریخ تولد",
            Category::Digits => "رشتهٔ رقم",
        }
    }

}

/// What one call removed. Only counts — never the values.
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub mode: &'static str,
    pub redactions: BTreeMap<&'static str, u64>,
    pub chars_in: usize,
    pub chars_out: usize,
    /// Set when the gate refused to send the payload at all.
    pub blocked: Option<String>,
}

impl Report {
    pub fn total(&self) -> u64 {
        self.redactions.values().sum()
    }

    pub fn is_empty(&self) -> bool {
        self.total() == 0 && self.blocked.is_none()
    }

    pub fn merge(&mut self, other: &Report) {
        for (key, value) in &other.redactions {
            *self.redactions.entry(key).or_insert(0) += *value;
        }
        self.chars_in += other.chars_in;
        self.chars_out += other.chars_out;
        if self.blocked.is_none() {
            self.blocked = other.blocked.clone();
        }
    }

    pub fn to_json(&self) -> Json {
        let mut pairs = vec![
            ("mode", Json::from(self.mode)),
            ("total", Json::from(self.total())),
            ("chars_in", Json::from(self.chars_in as u64)),
            ("chars_out", Json::from(self.chars_out as u64)),
        ];
        let mut cats = Vec::new();
        for (key, value) in &self.redactions {
            cats.push(Json::obj([
                ("category", Json::from(*key)),
                ("count", Json::from(*value)),
            ]));
        }
        pairs.push(("categories", Json::Arr(cats)));
        if let Some(reason) = &self.blocked {
            pairs.push(("blocked", Json::from(reason.clone())));
        }
        Json::obj(pairs)
    }
}


/// The per-call mapping. It never leaves the process and is dropped when the
/// call returns.
#[derive(Clone, Debug, Default)]
pub struct Vault {
    entries: Vec<(String, String)>,
}

impl Vault {
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Merge another payload's mapping into this one (one call has one vault).
    pub fn extend(&mut self, other: &Vault) {
        for (placeholder, original) in &other.entries {
            if !self
                .entries
                .iter()
                .any(|(existing, _)| existing == placeholder)
            {
                self.entries.push((placeholder.clone(), original.clone()));
            }
        }
    }

    /// Put the real values back into a model answer.
    pub fn restore(&self, text: &str) -> String {
        if self.entries.is_empty() || !text.contains("[[") {
            return text.to_string();
        }
        let mut out = String::with_capacity(text.len() + 32);
        let bytes = text.as_bytes();
        let mut index = 0;
        while index < text.len() {
            if let Some(rest) = text[index..].strip_prefix("[[") {
                if let Some(close) = rest.find("]]") {
                    let inner = &rest[..close];
                    if let Some(original) = self.lookup(inner) {
                        out.push_str(&original);
                        index += 2 + close + 2;
                        continue;
                    }
                }
                let _ = bytes;
            }
            let ch = text[index..].chars().next().unwrap_or(' ');
            out.push(ch);
            index += ch.len_utf8();
        }
        out
    }

    fn lookup(&self, inner: &str) -> Option<String> {
        let key = normalize_placeholder(inner);
        self.entries
            .iter()
            .find(|(placeholder, _)| normalize_placeholder(placeholder) == key)
            .map(|(_, original)| original.clone())
    }
}

fn normalize_placeholder(value: &str) -> String {
    value
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_uppercase())
        .collect()
}

/// Streaming re-identification: model deltas reach the interface already
/// restored, but a placeholder split across two deltas is held back until it is
/// complete so the user never sees `[[PERSON_1]]` flash by.
pub struct StreamRestorer<'a> {
    vault: &'a Vault,
    buffer: String,
}

impl<'a> StreamRestorer<'a> {
    pub fn new(vault: &'a Vault) -> StreamRestorer<'a> {
        StreamRestorer { vault, buffer: String::new() }
    }

    pub fn feed(&mut self, delta: &str) -> String {
        if self.vault.is_empty() {
            return delta.to_string();
        }
        self.buffer.push_str(delta);
        let cut = safe_cut(&self.buffer);
        if cut == 0 {
            return String::new();
        }
        let head: String = self.buffer.drain(..cut).collect();
        self.vault.restore(&head)
    }

    pub fn finish(&mut self) -> String {
        if self.buffer.is_empty() {
            return String::new();
        }
        let rest = std::mem::take(&mut self.buffer);
        self.vault.restore(&rest)
    }
}

/// How much of the buffer is safe to emit: everything except a trailing
/// incomplete `[[…` fragment.
fn safe_cut(buffer: &str) -> usize {
    let Some(open) = buffer.rfind("[[") else {
        return buffer.len();
    };
    let after = &buffer[open + 2..];
    if after.contains("]]") {
        return buffer.len();
    }
    // A fragment that could still become a placeholder: hold it back, unless it
    // is already too long to be one (then it is just text).
    if after.chars().count() <= 32 {
        open
    } else {
        buffer.len()
    }
}


/// Gate configuration: a default mode plus per-agent overrides.
#[derive(Clone, Debug)]
pub struct Privacy {
    default: Option<Level>,
    overrides: BTreeMap<String, Level>,
}

impl Default for Privacy {
    fn default() -> Privacy {
        Privacy { default: Some(Level::Balanced), overrides: BTreeMap::new() }
    }
}

impl Privacy {
    pub fn off() -> Privacy {
        Privacy { default: Some(Level::Off), overrides: BTreeMap::new() }
    }

    pub fn with_default(level: Level) -> Privacy {
        Privacy { default: Some(level), overrides: BTreeMap::new() }
    }

    pub fn from_env() -> Privacy {
        let mut privacy = Privacy { default: None, overrides: BTreeMap::new() };
        if let Ok(value) = std::env::var("LB_PRIVACY") {
            if !value.trim().is_empty() {
                privacy.default = Some(Level::from_name(&value));
            }
        }
        for (key, value) in std::env::vars() {
            let Some(rest) = key.strip_prefix("LB_PRIVACY_") else { continue };
            if rest.is_empty() || rest == "OFF" {
                continue;
            }
            if let Some(level) = Level::parse(&value) {
                privacy.overrides.insert(rest.to_ascii_lowercase(), level);
            }
        }
        privacy
    }

    pub fn set_default(&mut self, level: Level) {
        self.default = Some(level);
    }

    /// The level used when a caller does not name one.
    pub fn default_level(&self) -> Level {
        self.default.unwrap_or(Level::Balanced)
    }

    pub fn is_configured(&self) -> bool {
        self.default.is_some() || !self.overrides.is_empty()
    }

    /// A configured floor, unless the gate was deliberately switched off.
    fn at_least(&self, level: Level, floor: Level) -> Level {
        if level == Level::Off {
            Level::Off
        } else {
            level.max(floor)
        }
    }

    /// The router reads the request itself, so it never runs below `strict`.
    pub fn router_level(&self) -> Level {
        self.at_least(self.level_for(None, Level::Strict), Level::Strict)
    }

    /// A specialist needs enough context to reason, so its own level applies.
    pub fn agent_level(&self, agent: &str) -> Level {
        self.level_for(Some(agent), Level::Balanced)
    }

    /// A sub-agent extracts facts; it never runs looser than `strict`, and a
    /// pair-level override (`LB_PRIVACY_<AGENT>__<SUB>`) decides on its own.
    pub fn sub_agent_level(&self, agent: &str) -> Level {
        self.at_least(self.agent_level(agent), Level::Strict)
    }

    /// The level for one sub-agent of one agent.
    pub fn sub_agent_level_for(&self, agent: &str, sub: &str) -> Level {
        for key in [format!("{agent}/{sub}"), format!("{agent}__{sub}")] {
            if let Some(level) = self.overrides.get(&key) {
                return *level;
            }
        }
        self.sub_agent_level(agent)
    }

    pub fn synthesis_level(&self) -> Level {
        self.level_for(None, Level::Balanced)
    }

    /// Per-agent level: an explicit override wins, then the global setting,
    /// then the catalog default of that agent.
    pub fn level_for(&self, agent: Option<&str>, fallback: Level) -> Level {
        if let Some(id) = agent {
            if let Some(level) = self.overrides.get(id) {
                return *level;
            }
        }
        self.default.unwrap_or(fallback)
    }

    pub fn describe(&self) -> Json {
        let mut overrides = Vec::new();
        for (agent, level) in &self.overrides {
            overrides.push(Json::obj([
                ("agent", Json::from(agent.clone())),
                ("level", Json::from(level.as_str())),
            ]));
        }
        Json::obj([
            ("mode", Json::from(self.default_level().as_str())),
            ("mode_fa", Json::from(self.default_level().label_fa())),
            ("configured", Json::from(self.is_configured())),
            (
                "levels",
                Json::obj([
                    ("router", Json::from(self.router_level().as_str())),
                    ("sub_agents", Json::from(self.sub_agent_level("").as_str())),
                    ("agents", Json::from(self.agent_level("").as_str())),
                    ("synthesis", Json::from(self.synthesis_level().as_str())),
                ]),
            ),
            ("overrides", Json::Arr(overrides)),
        ])
    }

    /// The overrides in force, sorted by target, for the startup banner.
    pub fn overrides(&self) -> Vec<(String, Level)> {
        self.overrides.iter().map(|(target, level)| (target.clone(), *level)).collect()
    }

    /// Misconfigurations worth telling the operator about at startup. A value
    /// that is not a level is silently ignored by `from_env`, and an override
    /// that names no agent does nothing; both are mistakes that look like
    /// protection while giving none, so they are reported instead of hidden.
    pub fn warnings(&self) -> Vec<String> {
        let mut warnings: Vec<String> = Vec::new();
        match std::env::var("LB_PRIVACY") {
            Ok(value)
                if !value.trim().is_empty() && Level::parse(&value).is_none() =>
            {
                warnings.push(format!(
                    "LB_PRIVACY=\"{value}\" is not a level (off|balanced|strict|enforce); using {}",
                    self.default_level().as_str()
                ));
            }
            _ => {}
        }
        for (target, _level) in &self.overrides {
            if self.target_exists(target) {
                continue;
            }
            warnings.push(format!(
                "LB_PRIVACY_{} names no agent or sub-agent in the catalog; this override does nothing",
                target.to_ascii_uppercase()
            ));
        }
        for (key, value) in std::env::vars() {
            let Some(rest) = key.strip_prefix("LB_PRIVACY_") else { continue };
            if rest.is_empty() || rest == "OFF" {
                continue;
            }
            if Level::parse(&value).is_none() {
                warnings.push(format!(
                    "{key}=\"{value}\" is not a level; the override is ignored"
                ));
            }
        }
        warnings.sort();
        warnings.dedup();
        warnings
    }

    /// Does `alias` name an agent, or an `agent__sub` pair, that exists?
    fn target_exists(&self, alias: &str) -> bool {
        let lower = alias.to_ascii_lowercase();
        let (agent, sub) = match lower.split_once("__").or_else(|| lower.split_once('/')) {
            Some((agent, sub)) => (agent, Some(sub)),
            None => (lower.as_str(), None),
        };
        let Some(spec) = crate::catalog::find(agent) else { return false };
        match sub {
            Some(sub) => spec
                .sub_agents
                .iter()
                .any(|item| item.id.eq_ignore_ascii_case(sub)),
            None => true,
        }
    }

    /// Audit and anonymise one payload. The vault it returns is the only way
    /// back to the originals.
    pub fn apply(&self, level: Level, text: &str) -> Outcome {
        let mut report = Report { mode: level.as_str(), chars_in: text.chars().count(), ..Report::default() };
        if level == Level::Off || text.is_empty() {
            report.chars_out = report.chars_in;
            return Outcome { text: text.to_string(), vault: Vault::default(), report };
        }
        let chars: Vec<char> = text.chars().collect();
        let hits = merge_hits(detect(&chars, level));
        if let Some(hit) = hits.iter().find(|hit| hit.secret) {
            if level >= Level::Enforce {
                report.blocked = Some("secret_detected".to_string());
                let _ = hit;
                return Outcome { text: String::new(), vault: Vault::default(), report };
            }
        }
        if hits.is_empty() {
            report.chars_out = report.chars_in;
            return Outcome { text: text.to_string(), vault: Vault::default(), report };
        }
        let mut vault = Vault::default();
        let mut out = String::with_capacity(text.len());
        let mut cursor = 0;
        let mut seen: BTreeMap<(Category, String), String> = BTreeMap::new();
        let mut counters: BTreeMap<&'static str, usize> = BTreeMap::new();
        for hit in &hits {
            if hit.start < cursor {
                continue;
            }
            let original: String = chars[cursor..hit.start].iter().collect();
            out.push_str(&original);
            let value: String = chars[hit.start..hit.end].iter().collect();
            let key = (hit.category, value.clone());
            let placeholder = match seen.get(&key) {
                Some(existing) => existing.clone(),
                None => {
                    let counter = counters.entry(hit.category.as_str()).or_insert(0);
                    *counter += 1;
                    let token = format!("[[{}_{}]]", hit.category.code(), counter);
                    seen.insert(key, token.clone());
                    vault.entries.push((token.clone(), value.clone()));
                    *report.redactions.entry(hit.category.as_str()).or_insert(0) += 1;
                    token
                }
            };
            out.push_str(&placeholder);
            cursor = hit.end;
        }
        if cursor < chars.len() {
            out.extend(chars[cursor..].iter());
        }
        report.chars_out = out.chars().count();
        Outcome { text: out, vault, report }
    }
}

pub struct Outcome {
    pub text: String,
    pub vault: Vault,
    pub report: Report,
}

fn priority(category: Category) -> u8 {
    match category {
        Category::Secret => 0,
        Category::Email => 1,
        Category::Url => 2,
        Category::Iban => 3,
        Category::Card => 4,
        Category::NationalId => 5,
        Category::Phone => 6,
        Category::PostalCode => 7,
        Category::CaseNumber => 8,
        Category::Address => 9,
        Category::Person => 10,
        Category::Organisation => 11,
        Category::DateOfBirth => 12,
        Category::Digits => 13,
    }
}

fn merge_hits(mut hits: Vec<Hit>) -> Vec<Hit> {
    hits.retain(|hit| hit.end > hit.start);
    hits.sort_by(|a, b| {
        priority(a.category)
            .cmp(&priority(b.category))
            .then(b.end.saturating_sub(b.start).cmp(&a.end.saturating_sub(a.start)))
            .then(a.start.cmp(&b.start))
    });
    let mut kept: Vec<Hit> = Vec::new();
    for hit in hits {
        if kept.iter().any(|other| hit.start < other.end && other.start < hit.end) {
            continue;
        }
        kept.push(hit);
    }
    kept.sort_by_key(|hit| hit.start);
    kept
}

fn detect(chars: &[char], level: Level) -> Vec<Hit> {
    let mut hits = Vec::new();
    hits.extend(scan_secrets(chars));
    hits.extend(scan_emails(chars));
    hits.extend(scan_urls(chars));
    hits.extend(scan_ibans(chars));
    hits.extend(scan_cards(chars));
    hits.extend(scan_national_ids(chars));
    hits.extend(scan_phones(chars));
    hits.extend(scan_keyword_numbers(
        chars,
        &["کد پستی", "postal code", "zip code"],
        Category::PostalCode,
        10,
    ));
    hits.extend(scan_case_numbers(chars));
    hits.extend(scan_addresses(chars));
    hits.extend(scan_entities(chars, PERSON_TITLES, Category::Person, 2, PERSON_STOP));
    hits.extend(scan_entities(chars, ORG_WORDS, Category::Organisation, 2, ORG_STOP));
    if level >= Level::Strict {
        hits.extend(scan_keyword_numbers(
            chars,
            &["تاریخ تولد", "date of birth", "date of birth:", "dob", "متولد"],
            Category::DateOfBirth,
            6,
        ));
        hits.extend(scan_long_digits(chars));
    }
    hits
}


const PERSON_TITLES: &[&str] = &[
    "جناب آقای", "جناب خانم", "آقای", "خانم", "جناب", "سرکار", "دکتر", "مهندس", "به نام", "به وکالت از",
    "Mr.", "Mrs.", "Ms.", "Dr.", "Prof.", "named",
];
const PERSON_STOP: &[&str] = &[
    "خدا", "در", "به", "با", "از", "که", "این", "را", "و", "یا", "برای", "تا", "بر", "است", "شد", "بود",
    "محترم", "معظم", "گفت", "افزود", "اعلام", "تصریح", "تأیید", "تایید", "امضا", "امضای", "دارد", "دارد،",
    "می‌کند", "کرد", "کرده", "می‌گوید", "باشد", "نیست", "نیز", "هم", "طبق", "مورخ", "مدیر", "نماینده",
];
const ORG_WORDS: &[&str] = &[
    "شرکت", "مؤسسه", "موسسه", "بانک", "بیمه", "سازمان", "اداره", "تعاونی", "صندوق", "کارخانه",
    "Ltd.", "Ltd", "Inc.", "Inc", "LLC", "GmbH", "Co.", "Corp.", "Corporation",
];
const ORG_STOP: &[&str] = &[
    "در", "به", "با", "از", "که", "این", "را", "و", "یا", "برای", "تا", "بر", "است", "شد", "بود", "کرد",
    "می", "طبق", "برابر", "مورخ", "محترم", "گفت", "افزود", "اعلام", "تصریح", "تأیید", "تایید", "دارد",
    "می‌کند", "کرده", "می‌گوید", "باشد", "نیست", "نیز", "هم", "قرارداد", "قرارداد،", "طرف",
];
const SECRET_PREFIXES: &[&str] = &[
    "sk-", "sk_live_", "sk_test_", "rk_live_", "whsec_", "ghp_", "gho_", "github_pat_", "xoxb-",
    "xoxp-", "AKIA", "AIza", "eyJhbGciOi", "Bearer ", "-----BEGIN",
];

fn digit_value(c: char) -> Option<u32> {
    match c {
        '0'..='9' => Some(c as u32 - '0' as u32),
        '\u{06F0}'..='\u{06F9}' => Some(c as u32 - '\u{06F0}' as u32),
        '\u{0660}'..='\u{0669}' => Some(c as u32 - '\u{0660}' as u32),
        _ => None,
    }
}

fn is_digit(c: char) -> bool {
    digit_value(c).is_some()
}

fn matches_at(chars: &[char], at: usize, needle: &str) -> bool {
    let needle: Vec<char> = needle.chars().collect();
    if at + needle.len() > chars.len() {
        return false;
    }
    needle.iter().enumerate().all(|(offset, expected)| {
        let found = chars[at + offset];
        found == *expected
            || (found.is_alphabetic()
                && found.to_lowercase().to_string() == expected.to_lowercase().to_string())
    })
}

fn find_kw(chars: &[char], needle: &str, from: usize) -> Option<usize> {
    if needle.is_empty() || chars.len() < needle.chars().count() {
        return None;
    }
    (from..chars.len()).find(|index| matches_at(chars, *index, needle))
}

fn word_char(c: char) -> bool {
    c.is_alphabetic() || c == '\u{200c}' || c == '\'' || c == '-'
}

fn token_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '-' | '_' | '+' | '/' | '=' | '.' | '~')
}

fn scan_secrets(chars: &[char]) -> Vec<Hit> {
    let mut hits = Vec::new();
    for prefix in SECRET_PREFIXES {
        if *prefix == "-----BEGIN" {
            continue;
        }
        let mut from = 0;
        while let Some(at) = find_kw(chars, prefix, from) {
            let mut end = at + prefix.chars().count();
            while end < chars.len() && token_char(chars[end]) {
                end += 1;
            }
            // `Bearer ` itself is not the secret; the token after it is.
            if prefix.ends_with(' ') {
                while end < chars.len() && chars[end] == ' ' {
                    end += 1;
                }
                let mut tail = end;
                while tail < chars.len() && token_char(chars[tail]) {
                    tail += 1;
                }
                end = tail;
            }
            if end > at + prefix.chars().count() {
                hits.push(Hit { start: at, end, category: Category::Secret, secret: true });
            }
            from = at + prefix.chars().count();
        }
    }
    // PEM private keys: everything up to the END marker.
    if let Some(start) = find_kw(chars, "-----BEGIN", 0) {
        let end = match find_kw(chars, "-----END", start) {
            Some(marker) => {
                let mut end = marker + 9;
                while end < chars.len() && chars[end] == '-' {
                    end += 1;
                }
                end
            }
            None => (start + 400).min(chars.len()),
        };
        hits.push(Hit { start, end, category: Category::Secret, secret: true });
    }
    // Long opaque tokens: keys, hashes and JWTs without a known prefix.
    let mut index = 0;
    while index < chars.len() {
        if !token_char(chars[index]) {
            index += 1;
            continue;
        }
        let start = index;
        let mut has_digit = false;
        let mut has_upper = false;
        let mut has_symbol = false;
        while index < chars.len() && token_char(chars[index]) {
            let c = chars[index];
            has_digit |= is_digit(c);
            has_upper |= c.is_uppercase();
            has_symbol |= matches!(c, '+' | '/' | '=' | '_');
            index += 1;
        }
        let length = index - start;
        if length >= 32 && has_digit && (has_upper || has_symbol) {
            hits.push(Hit { start, end: index, category: Category::Secret, secret: true });
        }
    }
    hits
}

fn scan_emails(chars: &[char]) -> Vec<Hit> {
    let mut hits = Vec::new();
    for at in 1..chars.len() {
        if chars[at] != '@' {
            continue;
        }
        let mut start = at;
        while start > 0 && (chars[start - 1].is_alphanumeric() || matches!(chars[start - 1], '.' | '_' | '%' | '+' | '-')) {
            start -= 1;
        }
        let mut end = at + 1;
        while end < chars.len() && (chars[end].is_alphanumeric() || matches!(chars[end], '.' | '-')) {
            end += 1;
        }
        let local_ok = chars[start..at].iter().any(|c| c.is_alphanumeric());
        let domain: String = chars[at + 1..end].iter().collect();
        if local_ok && domain.contains('.') && !domain.starts_with('.') && !domain.ends_with('.') {
            hits.push(Hit { start, end, category: Category::Email, secret: false });
        }
    }
    hits
}

fn scan_urls(chars: &[char]) -> Vec<Hit> {
    let mut hits = Vec::new();
    for needle in ["http://", "https://", "www."] {
        let mut from = 0;
        while let Some(at) = find_kw(chars, needle, from) {
            let mut end = at;
            while end < chars.len()
                && !chars[end].is_whitespace()
                && !matches!(chars[end], '<' | '>' | '"' | '\'' | '«' | '»' | ')' | '(' | '،' | '؛')
            {
                end += 1;
            }
            while end > at && matches!(chars[end - 1], '.' | ',' | ';' | ':') {
                end -= 1;
            }
            if end > at + needle.chars().count() {
                hits.push(Hit { start: at, end, category: Category::Url, secret: false });
            }
            from = at + needle.chars().count();
        }
    }
    hits
}

fn scan_ibans(chars: &[char]) -> Vec<Hit> {
    let mut hits = Vec::new();
    if chars.len() < 6 {
        return hits;
    }
    for start in 0..chars.len() - 3 {
        if start > 0 && chars[start - 1].is_alphanumeric() {
            continue;
        }
        if !(chars[start].is_ascii_uppercase() && chars[start + 1].is_ascii_uppercase()) {
            continue;
        }
        if !is_digit(chars[start + 2]) || !is_digit(chars[start + 3]) {
            continue;
        }
        let mut index = start + 4;
        let mut digits = 2;
        let mut end = index;
        while index < chars.len() {
            if is_digit(chars[index]) {
                digits += 1;
                index += 1;
                end = index;
            } else if chars[index] == ' '
                && index + 1 < chars.len()
                && is_digit(chars[index + 1])
                && digits % 4 == 0
            {
                index += 1;
            } else {
                break;
            }
        }
        if digits >= 22 {
            hits.push(Hit { start, end, category: Category::Iban, secret: false });
        }
    }
    hits
}

fn scan_cards(chars: &[char]) -> Vec<Hit> {
    let mut hits = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        if !is_digit(chars[index]) {
            index += 1;
            continue;
        }
        let start = index;
        let mut digits = 0;
        while index < chars.len() {
            if is_digit(chars[index]) {
                digits += 1;
                index += 1;
            } else if matches!(chars[index], ' ' | '-')
                && index + 1 < chars.len()
                && is_digit(chars[index + 1])
            {
                index += 1;
            } else {
                break;
            }
        }
        if (15..=19).contains(&digits) {
            hits.push(Hit { start, end: index, category: Category::Card, secret: false });
        }
    }
    hits
}

fn iran_national_id_valid(digits: &[u32]) -> bool {
    if digits.len() != 10 {
        return false;
    }
    if digits.iter().all(|d| *d == digits[0]) {
        return false;
    }
    let mut sum = 0u32;
    for (index, digit) in digits.iter().take(9).enumerate() {
        sum += digit * (10 - index as u32);
    }
    let remainder = sum % 11;
    let check = if remainder < 2 { remainder } else { 11 - remainder };
    check == digits[9]
}

fn scan_national_ids(chars: &[char]) -> Vec<Hit> {
    let mut hits = Vec::new();
    // A number directly after "کد ملی" is a national ID whatever its check digit.
    for keyword in ["کد ملی", "کدملی", "national id", "national code", "melli code"] {
        let mut from = 0;
        while let Some(at) = find_kw(chars, keyword, from) {
            let mut index = at + keyword.chars().count();
            let limit = (index + 30).min(chars.len());
            while index < limit && !is_digit(chars[index]) {
                index += 1;
            }
            let start = index;
            let mut digits = 0;
            while index < limit && digits < 10 {
                if is_digit(chars[index]) {
                    digits += 1;
                    index += 1;
                } else if digits > 0
                    && matches!(chars[index], ' ' | '-')
                    && index + 1 < chars.len()
                    && is_digit(chars[index + 1])
                {
                    index += 1;
                } else {
                    break;
                }
            }
            if digits == 10 {
                hits.push(Hit { start, end: index, category: Category::NationalId, secret: false });
            }
            from = at + keyword.chars().count();
        }
    }
    // Bare 10-digit runs with a valid check digit.
    let mut index = 0;
    while index < chars.len() {
        if !is_digit(chars[index]) {
            index += 1;
            continue;
        }
        let start = index;
        let mut digits = Vec::new();
        while index < chars.len() && is_digit(chars[index]) {
            digits.push(digit_value(chars[index]).unwrap_or(0));
            index += 1;
        }
        let bounded = (start == 0 || !chars[start - 1].is_alphanumeric())
            && (index >= chars.len() || !chars[index].is_alphanumeric());
        if digits.len() == 10 && bounded && iran_national_id_valid(&digits) {
            hits.push(Hit { start, end: index, category: Category::NationalId, secret: false });
        }
    }
    hits
}

fn scan_phones(chars: &[char]) -> Vec<Hit> {
    let mut hits = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] != '+' && !is_digit(chars[index]) {
            index += 1;
            continue;
        }
        let start = index;
        let plus = chars[index] == '+';
        let mut digits = 0;
        while index < chars.len() {
            if is_digit(chars[index]) {
                digits += 1;
                index += 1;
            } else if matches!(chars[index], ' ' | '-' | '(' | ')')
                && index + 1 < chars.len()
                && (is_digit(chars[index + 1]) || chars[index + 1] == '(')
            {
                index += 1;
            } else {
                break;
            }
        }
        let starts_zero = digit_value(chars[start]) == Some(0);
        let starts_nine = starts_zero && start + 1 < chars.len() && digit_value(chars[start + 1]) == Some(9);
        let plausible = (plus && (8..=15).contains(&digits))
            || (!plus && digits == 11 && starts_nine)
            || (!plus && (10..=13).contains(&digits) && starts_zero);
        if plausible {
            hits.push(Hit { start, end: index, category: Category::Phone, secret: false });
        }
    }
    hits
}

fn scan_keyword_numbers(
    chars: &[char],
    keywords: &[&str],
    category: Category,
    min_digits: usize,
) -> Vec<Hit> {
    let mut hits = Vec::new();
    for keyword in keywords {
        let mut from = 0;
        while let Some(at) = find_kw(chars, keyword, from) {
            let mut index = at + keyword.chars().count();
            let limit = (index + 30).min(chars.len());
            while index < limit && !is_digit(chars[index]) {
                index += 1;
            }
            let start = index;
            let mut digits = 0;
            while index < limit {
                if is_digit(chars[index]) {
                    digits += 1;
                    index += 1;
                } else if digits > 0
                    && matches!(chars[index], ' ' | '-' | '/' | '.' | ':')
                    && index + 1 < chars.len()
                    && is_digit(chars[index + 1])
                {
                    index += 1;
                } else {
                    break;
                }
            }
            if digits >= min_digits {
                hits.push(Hit { start, end: index, category, secret: false });
            }
            from = at + keyword.chars().count();
        }
    }
    hits
}

fn scan_case_numbers(chars: &[char]) -> Vec<Hit> {
    const KEYWORDS: &[&str] = &[
        "شمارهٔ پرونده", "شماره پرونده", "پروندهٔ شماره", "پرونده شماره", "کلاسه", "دادنامه",
        "case no", "case number", "docket no", "docket",
    ];
    let mut hits = Vec::new();
    for keyword in KEYWORDS {
        let mut from = 0;
        while let Some(at) = find_kw(chars, keyword, from) {
            let mut index = at + keyword.chars().count();
            let limit = (index + 30).min(chars.len());
            while index < limit && !is_digit(chars[index]) {
                index += 1;
            }
            let start = index;
            let mut digits = 0;
            while index < limit {
                if is_digit(chars[index]) {
                    digits += 1;
                    index += 1;
                } else if digits > 0
                    && matches!(chars[index], '/' | '-' | ' ')
                    && index + 1 < chars.len()
                    && is_digit(chars[index + 1])
                {
                    index += 1;
                } else {
                    break;
                }
            }
            if digits >= 4 {
                hits.push(Hit { start, end: index, category: Category::CaseNumber, secret: false });
            }
            from = at + keyword.chars().count();
        }
    }
    hits
}

fn scan_addresses(chars: &[char]) -> Vec<Hit> {
    const KEYWORDS: &[&str] = &[
        "نشانی", "آدرس", "خیابان", "کوچه", "بلوار", "میدان", "پلاک", "address", "street", "avenue",
        "suite", "p.o. box",
    ];
    let mut hits = Vec::new();
    for keyword in KEYWORDS {
        let mut from = 0;
        while let Some(at) = find_kw(chars, keyword, from) {
            let mut end = at;
            let limit = (at + 120).min(chars.len());
            while end < limit {
                let c = chars[end];
                if c == '\n' || matches!(c, '.' | '،' | '؛' | ';' | '!' | '؟' | '?' | '»' | '"') {
                    break;
                }
                end += 1;
            }
            while end > at && chars[end - 1].is_whitespace() {
                end -= 1;
            }
            // A heading that merely contains the word is not an address:
            // "## ماده ۱۰ — اخطارها و نشانی طرفین" is corpus text, and redacting
            // it hides the clause from the model. Require a house number, a
            // street word, or a digit somewhere in the span.
            if end.saturating_sub(at) >= 8 {
                let span: String = chars[at..end].iter().collect();
                let lower = span.to_lowercase();
                let street = [
                    "خیابان", "کوچه", "بلوار", "میدان", "پلاک", "street", "avenue", "suite",
                    "p.o. box",
                ]
                .iter()
                .any(|word| lower.contains(word));
                let numbered = chars[at..end].iter().any(|c| is_digit(*c));
                if street || numbered {
                    hits.push(Hit { start: at, end, category: Category::Address, secret: false });
                }
            }
            from = at + keyword.chars().count();
        }
    }
    hits
}

fn scan_entities(
    chars: &[char],
    titles: &[&str],
    category: Category,
    max_words: usize,
    stop: &[&str],
) -> Vec<Hit> {
    let mut hits = Vec::new();
    for title in titles {
        let mut from = 0;
        while let Some(at) = find_kw(chars, title, from) {
            let mut index = at + title.chars().count();
            while index < chars.len() && chars[index] == ' ' {
                index += 1;
            }
            let start = index;
            let mut words = 0;
            let mut end = index;
            while index < chars.len() && words < max_words {
                let word_start = index;
                while index < chars.len() && word_char(chars[index]) {
                    index += 1;
                }
                if index == word_start {
                    break;
                }
                let word: String = chars[word_start..index].iter().collect();
                if words == 0 && stop.contains(&word.to_lowercase().as_str()) {
                    break;
                }
                words += 1;
                end = index;
                // Another word may follow after a single space (a full name),
                // but stop at punctuation, digits or a sentence word.
                let mut probe = index;
                while probe < chars.len() && chars[probe] == ' ' {
                    probe += 1;
                }
                if probe == index || probe >= chars.len() || !word_char(chars[probe]) {
                    break;
                }
                let next_end = (probe..chars.len())
                    .find(|i| !word_char(chars[*i]))
                    .unwrap_or(chars.len());
                let next: String = chars[probe..next_end].iter().collect();
                if stop.contains(&next.to_lowercase().as_str()) {
                    break;
                }
                index = probe;
            }
            if words > 0 && end > start {
                hits.push(Hit { start, end, category, secret: false });
            }
            from = at + title.chars().count();
        }
    }
    hits
}

fn scan_long_digits(chars: &[char]) -> Vec<Hit> {
    let mut hits = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        if !is_digit(chars[index]) {
            index += 1;
            continue;
        }
        let start = index;
        while index < chars.len() && is_digit(chars[index]) {
            index += 1;
        }
        if index - start >= 8 {
            hits.push(Hit { start, end: index, category: Category::Digits, secret: false });
        }
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gate() -> Privacy {
        Privacy::with_default(Level::Balanced)
    }

    #[test]
    fn direct_identifiers_are_removed_and_restored() {
        let text = "با آقای رضا محمدی به شمارهٔ ۰۹۱۲۳۴۵۶۷۸۹ و رایانامه r.mohammadi@example.com تماس بگیرید. کد ملی ۰۴۹۹۳۷۰۸۹۹ و شبا IR062960000000100324200001 را ثبت کنید.";
        let outcome = gate().apply(Level::Balanced, text);
        assert!(outcome.report.redactions.contains_key("phone"));
        assert!(outcome.report.redactions.contains_key("email"));
        assert!(outcome.report.redactions.contains_key("national_id"));
        assert!(outcome.report.redactions.contains_key("iban"));
        assert!(outcome.report.redactions.contains_key("person"));
        for secret in ["09123456789", "r.mohammadi@example.com", "IR062960000000100324200001"] {
            assert!(!outcome.text.contains(secret), "leaked: {secret} in {}", outcome.text);
        }
        assert!(outcome.text.contains("[[PHONE_1]]"));
        assert_eq!(outcome.vault.restore(&outcome.text), text);
    }

    #[test]
    fn the_same_value_keeps_the_same_placeholder() {
        let text = "شرکت داده‌پرداز پارس قرارداد را امضا کرد؛ نمایندهٔ شرکت داده‌پرداز پارس گفت.";
        let outcome = gate().apply(Level::Balanced, text);
        let first = outcome.text.matches("[[ORG_1]]").count();
        assert!(first >= 2, "expected one stable placeholder, got {}", outcome.text);
        assert!(!outcome.text.contains("[[ORG_2]]"));
        assert_eq!(outcome.vault.len(), 1);
    }

    #[test]
    fn legal_dates_survive_balanced_but_long_numbers_do_not() {
        let text = "قرارداد مورخ ۱۴۰۲/۰۵/۱۲ با مبلغ ۱۲۳۴۵۶۷۸۹۰۱۲۳ ریال بسته شد.";
        let balanced = gate().apply(Level::Balanced, text);
        assert_eq!(balanced.text, text);
        let strict = gate().apply(Level::Strict, text);
        assert!(strict.text.contains("[[NUMBER_1]]"), "{}", strict.text);
        assert!(strict.text.contains("۱۴۰۲/۰۵/۱۲"));
    }

    #[test]
    fn a_secret_blocks_the_call_in_enforce_mode() {
        let text = "کلید: sk-live-abcdef1234567890xyz";
        let balanced = gate().apply(Level::Balanced, text);
        assert!(balanced.report.blocked.is_none());
        assert!(!balanced.text.contains("abcdef1234567890"));
        let blocked = gate().apply(Level::Enforce, text);
        assert_eq!(blocked.report.blocked.as_deref(), Some("secret_detected"));
        assert!(blocked.text.is_empty());
    }

    #[test]
    fn streaming_never_shows_a_partial_placeholder() {
        let outcome = gate().apply(Level::Balanced, "رایانامه r.mohammadi@example.com ثبت شد.");
        let placeholder = outcome
            .text
            .split_whitespace()
            .find(|token| token.starts_with("[["))
            .expect("a placeholder was produced")
            .to_string();
        // Split the placeholder in the middle, the way a token stream would.
        let chars: Vec<char> = placeholder.chars().collect();
        let cut = chars.len() / 2;
        let head: String = chars[..cut].iter().collect();
        let tail: String = chars[cut..].iter().collect();
        let mut restorer = StreamRestorer::new(&outcome.vault);
        let mut seen = restorer.feed(&format!("رایانامه {head}"));
        assert!(!seen.contains("[["), "a partial placeholder reached the interface: {seen}");
        seen.push_str(&restorer.feed(&format!("{tail} ثبت شد.")));
        seen.push_str(&restorer.finish());
        assert!(seen.contains("r.mohammadi@example.com"), "{seen}");
        assert!(!seen.contains("[["), "{seen}");
    }

    #[test]
    fn off_mode_is_a_true_passthrough() {
        let text = "a@b.com 09121234567";
        let outcome = Privacy::off().apply(Level::Off, text);
        assert_eq!(outcome.text, text);
        assert!(outcome.report.is_empty());
    }

    #[test]
    fn per_agent_override_wins_over_the_global_setting() {
        let mut privacy = Privacy::with_default(Level::Strict);
        privacy.overrides.insert("contract".to_string(), Level::Off);
        assert_eq!(privacy.level_for(Some("contract"), Level::Strict), Level::Off);
        assert_eq!(privacy.level_for(Some("research"), Level::Balanced), Level::Strict);
        let bare = Privacy { default: None, overrides: BTreeMap::new() };
        assert_eq!(bare.level_for(Some("research"), Level::Strict), Level::Strict);
    }

    #[test]
    fn case_numbers_and_addresses_are_redacted() {
        let text = "پروندهٔ شمارهٔ ۱۴۰۲۱۲۳۴۵۶/۹۸ در شعبهٔ ۳ مطرح شد. نشانی: خیابان ولیعصر، کوچهٔ بهار، پلاک ۱۲.";
        let outcome = gate().apply(Level::Balanced, text);
        assert!(outcome.report.redactions.contains_key("case_number"), "{}", outcome.text);
        assert!(outcome.report.redactions.contains_key("address"), "{}", outcome.text);
        assert!(!outcome.text.contains("ولیعصر"));
        assert_eq!(outcome.vault.restore(&outcome.text), text);
    }

    #[test]
    fn a_misconfigured_override_is_reported_not_hidden() {
        let mut gate = Privacy::with_default(Level::Balanced);
        gate.overrides.insert("contract".to_string(), Level::Strict);
        gate.overrides.insert("contract__clause_analyst".to_string(), Level::Enforce);
        gate.overrides.insert("no-such-agent".to_string(), Level::Strict);
        gate.overrides.insert("contract__no_such_sub".to_string(), Level::Off);
        let warnings = gate.warnings();
        assert!(
            warnings.iter().any(|line| line.contains("NO-SUCH-AGENT")),
            "{warnings:?}"
        );
        assert!(
            warnings.iter().any(|line| line.contains("CONTRACT__NO_SUCH_SUB")),
            "{warnings:?}"
        );
        assert!(
            !warnings.iter().any(|line| line.contains("CONTRACT__CLAUSE_ANALYST")),
            "{warnings:?}"
        );
        assert_eq!(
            gate.overrides().len(),
            4,
            "the banner must see every override, valid or not"
        );
    }

    #[test]
    fn a_clause_heading_is_not_mistaken_for_an_address() {
        let gate = Privacy::with_default(Level::Balanced);
        let heading = "## ماده ۱۰ — اخطارها و نشانی طرفین، با ذکر ایمیل.";
        let outcome = gate.apply(Level::Balanced, heading);
        assert!(
            !outcome.report.redactions.contains_key("address"),
            "{:?}",
            outcome.report.redactions
        );
        assert!(outcome.text.contains("نشانی طرفین"));

        // A real address is still redacted.
        let real = "نشانی: خیابان ولیعصر، پلاک ۱۲، طبقهٔ سوم";
        let outcome = gate.apply(Level::Balanced, real);
        assert_eq!(outcome.report.redactions.get("address"), Some(&1), "{:?}", outcome.report.redactions);
        assert!(!outcome.text.contains("ولیعصر"), "{}", outcome.text);
    }

    #[test]
    fn english_title_cases_are_recognised() {
        let text = "Ms. Sarah Jenkins signed for Acme Holdings Ltd. on 12 May.";
        let outcome = gate().apply(Level::Balanced, text);
        assert!(outcome.report.redactions.contains_key("person"), "{}", outcome.text);
        assert!(outcome.report.redactions.contains_key("organisation"), "{}", outcome.text);
        assert!(!outcome.text.contains("Jenkins"));
        assert_eq!(outcome.vault.restore(&outcome.text), text);
    }
}
