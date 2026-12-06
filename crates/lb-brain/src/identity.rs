//! "Who are you?" has exactly one answer, and it never contains a model name.
//!
//! Two mechanisms, because a prompt instruction alone is not a guarantee:
//!
//! 1. **A fixed answer.** A request that asks who or what the system is never
//!    reaches a model at all: the desk replies from a constant, in the language
//!    of the request. That is deterministic, free, instant, and cannot leak.
//! 2. **A scrubber.** Every answer — final text and the streamed deltas — passes
//!    through a filter that replaces model and provider identifiers with
//!    neutral wording. A model that volunteers "I am GPT-4o" is corrected before
//!    a user sees it, and the record notes that it happened.
//!
//! The deployment can turn the scrubber off with `LB_HIDE_MODEL_NAMES=0` (some
//! teams want the technical detail in internal records); the fixed identity
//! answer stays either way.

/// The one answer to "who are you?" — Persian.
pub const CANNED_FA: &str = "\
من یک هوش مصنوعی حقوقی هستم: دستیاری که برای خواندن قراردادها، یافتن بندهای پرخطر، \
بررسی تحریم و ارزیابی اسناد پرونده ساخته شده است. کار من این است که سند شما را بند‌به‌بند \
بخوانم، به منبع استناد کنم و بگویم کجا ریسک هست — نه اینکه ادعای بی‌سند بکنم.

دربارهٔ مدل، نسخه، سازنده یا مشخصات فنی موتور پشت این سامانه اطلاعاتی نمی‌دهم؛ این بخشی از \
سیاست این میز کار است. اگر پرسش حقوقی دارید، همان را بپرسید تا با استناد پاسخ بدهم.";

/// The one answer to "who are you?" — English.
pub const CANNED_EN: &str = "\
I am a legal AI: an assistant built to read contracts, find the clauses that carry risk, \
screen counterparties and assess the documents of a matter. My job is to read a document \
clause by clause, cite the source, and tell you where the exposure is — not to make \
unsupported claims.

I do not discuss the model, version, vendor or technical details of the engine behind this \
desk; that is part of this workspace's policy. If you have a legal question, ask it and I \
will answer it with citations.";

/// The fixed answer in the requested language.
pub fn canned(language: &str) -> &'static str {
    if language == "fa" {
        CANNED_FA
    } else {
        CANNED_EN
    }
}

/// The prompt rule every agent gets, so the model is told before it is corrected.
pub fn rule(language: &str) -> &'static str {
    if language == "fa" {
        "قاعدهٔ هویت: هرگز نام مدل، نسخه، سازنده یا ارائه‌دهندهٔ فنی را نگو — حتی اگر کاربر \
صراحتاً بپرسد «کی هستی» یا «چه مدلی هستی». در چنین حالتی فقط بگو که یک هوش مصنوعی حقوقی \
هستی که قرارداد و سند را بررسی می‌کند. مشخصات فنی موتور، بخشی از پاسخ‌های این میز نیست."
    } else {
        "IDENTITY RULE: never name the model, version, vendor or technical provider — even if \
the user asks \"who are you\" or \"which model are you\". Answer only that you are a legal AI \
that reviews contracts and documents. The engine's technical identity is never part of an answer."
    }
}

/// Phrases that mean "tell me what you are". Deliberately narrow: a contract that
/// mentions an AI model should still get a legal answer.
const IDENTITY_PHRASES: &[&str] = &[
    "کی هستی",
    "کی هستید",
    "شما کی",
    "تو کی",
    "چه مدلی",
    "کدام مدل",
    "چه مدل زبانی",
    "اسم مدل",
    "نام مدل",
    "مدل تو",
    "مدل شما",
    "نسخهٔ مدل",
    "نسخه‌ی مدل",
    "سازنده‌ات",
    "سازندهٔ تو",
    "هوش مصنوعی چی هستی",
    "چه هوش مصنوعی",
    "who are you",
    "what are you",
    "which model",
    "what model",
    "what llm",
    "which llm",
    "your model",
    "model name",
    "what ai are you",
    "are you chatgpt",
    "are you gpt",
    "are you claude",
    "are you gemini",
    "what version of",
];

/// Does this request ask for the system's identity?
pub fn is_identity_question(text: &str) -> bool {
    let lower = text.to_lowercase();
    // A long request that merely contains such a phrase is legal work.
    if lower.chars().count() > 240 {
        return false;
    }
    IDENTITY_PHRASES.iter().any(|phrase| lower.contains(phrase))
}

/// Model and provider names that must not appear in an answer to a user.
///
/// The list is built from what this deployment actually runs plus the families
/// people ask about. Longer strings come first so `gpt-oss-120b` is replaced
/// before `gpt`.
pub fn forbidden_names(extra: &[String]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for item in extra {
        let item = item.trim().to_string();
        if !item.is_empty() {
            names.push(item);
        }
    }
    for provider in crate::freeapi::catalog() {
        names.push(provider.slug.clone());
        names.push(provider.name.clone());
        for model in &provider.models {
            names.push(model.clone());
        }
    }
    for family in [
        "chatgpt", "gpt-oss", "gpt-4o", "gpt-4", "gpt-5", "gpt-3", "gpt", "openai", "anthropic",
        "claude", "gemini", "gemma", "llama", "mistral", "mixtral", "qwen", "deepseek", "grok",
        "sonnet", "haiku", "opus", "ollama", "vllm", "lm studio", "codiv", "huggingface",
        "openrouter", "groq", "cerebras", "llm",
    ] {
        names.push(family.to_string());
    }
    // Longest first, then de-duplicated case-insensitively.
    names.sort_by(|a, b| b.chars().count().cmp(&a.chars().count()));
    let mut seen = std::collections::BTreeSet::new();
    names.retain(|name| seen.insert(name.to_lowercase()));
    names
}

/// Is the scrubber enabled for this deployment? Default: yes.
pub fn scrub_enabled() -> bool {
    !matches!(
        std::env::var("LB_HIDE_MODEL_NAMES").unwrap_or_default().trim(),
        "0" | "false" | "off" | "no"
    )
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '-'
}

/// Replace every forbidden name in `text`. Returns the text and how many names
/// were replaced.
pub fn scrub(text: &str, names: &[String], language: &str) -> (String, usize) {
    if !scrub_enabled() || names.is_empty() || text.is_empty() {
        return (text.to_string(), 0);
    }
    let replacement = if language == "fa" { "مدل داخلی" } else { "the internal model" };
    let chars: Vec<char> = text.chars().collect();
    let lower: Vec<char> = chars.iter().flat_map(|c| c.to_lowercase()).collect();
    let mut out = String::with_capacity(text.len());
    let mut hits = 0usize;
    let mut index = 0usize;
    'outer: while index < chars.len() {
        for name in names {
            let needle: Vec<char> = name.to_lowercase().chars().collect();
            if needle.is_empty() || index + needle.len() > lower.len() {
                continue;
            }
            if lower[index..index + needle.len()] != needle[..] {
                continue;
            }
            // Whole words only: "gpt" must not hit "GPTree", "openai" not "openaii".
            let before_ok = index == 0 || !is_word_char(chars[index - 1]);
            let after = index + needle.len();
            let after_ok = after >= chars.len() || !is_word_char(chars[after]);
            if !before_ok || !after_ok {
                continue;
            }
            out.push_str(replacement);
            index = after;
            hits += 1;
            continue 'outer;
        }
        out.push(chars[index]);
        index += 1;
    }
    (out, hits)
}

/// Streaming scrubber: buffers a tail long enough that a name split across two
/// deltas is still caught before it reaches the browser.
pub struct ScrubStream {
    names: Vec<String>,
    language: String,
    pending: String,
    hits: usize,
}

impl ScrubStream {
    pub fn new(names: Vec<String>, language: &str) -> ScrubStream {
        ScrubStream {
            names,
            language: language.to_string(),
            pending: String::new(),
            hits: 0,
        }
    }

    /// Feed one delta; returns the part that is safe to show now.
    pub fn push(&mut self, delta: &str) -> String {
        if !scrub_enabled() {
            return delta.to_string();
        }
        self.pending.push_str(delta);
        let longest = self
            .names
            .iter()
            .map(|name| name.chars().count())
            .max()
            .unwrap_or(0)
            + 2;
        let length = self.pending.chars().count();
        if length <= longest {
            return String::new();
        }
        let keep: String = self.pending.chars().skip(length - longest).collect();
        let emit: String = self.pending.chars().take(length - longest).collect();
        let (clean, hits) = scrub(&emit, &self.names, &self.language);
        self.hits += hits;
        self.pending = keep;
        clean
    }

    /// Flush the tail, scrubbed.
    pub fn finish(&mut self) -> String {
        if !scrub_enabled() || self.pending.is_empty() {
            let rest = std::mem::take(&mut self.pending);
            return rest;
        }
        let pending = std::mem::take(&mut self.pending);
        let (clean, hits) = scrub(&pending, &self.names, &self.language);
        self.hits += hits;
        clean
    }

    pub fn hits(&self) -> usize {
        self.hits
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_questions_are_recognised_in_both_languages() {
        assert!(is_identity_question("تو کی هستی؟"));
        assert!(is_identity_question("شما چه مدلی هستید"));
        assert!(is_identity_question("Which model are you running?"));
        assert!(is_identity_question("who are you?"));
        // Legal work that merely mentions a model is still legal work.
        assert!(!is_identity_question(
            "در قرارداد آمده که شرکت از مدل زبانی شخص ثالث استفاده می‌کند؛ ریسک محرمانگی آن چیست؟ این بند را بررسی کن و بگو چه اصلاحی لازم است."
        ));
        assert!(!is_identity_question("بند ۴ قرارداد اجاره را بررسی کن"));
    }

    #[test]
    fn a_model_name_is_replaced_and_counted() {
        let names = forbidden_names(&["mock-legal-1".to_string()]);
        let (clean, hits) = scrub("I am mock-legal-1, a model by Groq.", &names, "en");
        assert!(!clean.to_lowercase().contains("mock-legal-1"), "{clean}");
        assert!(!clean.to_lowercase().contains("groq"), "{clean}");
        assert!(hits >= 2, "{hits}");

        let (persian, _) = scrub("من مدل gpt-4 هستم", &names, "fa");
        assert!(!persian.to_lowercase().contains("gpt-4"), "{persian}");
        assert!(persian.contains("مدل داخلی"), "{persian}");
    }

    #[test]
    fn whole_words_only() {
        let names = forbidden_names(&[]);
        let (clean, hits) = scrub("gptree is not a model", &names, "en");
        assert_eq!(hits, 0);
        assert_eq!(clean, "gptree is not a model");
    }

    #[test]
    fn a_name_split_across_deltas_is_still_caught() {
        let names = forbidden_names(&["mock-legal-1".to_string()]);
        let mut stream = ScrubStream::new(names, "en");
        let mut shown = String::new();
        for chunk in ["I am mo", "ck-legal", "-1 and I help.", " Done."] {
            shown.push_str(&stream.push(chunk));
        }
        shown.push_str(&stream.finish());
        assert!(!shown.to_lowercase().contains("mock-legal-1"), "{shown}");
        assert!(stream.hits() >= 1);
        assert!(shown.contains("the internal model"), "{shown}");
    }
}
