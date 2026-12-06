//! The legal-work gate.
//!
//! Legal Brain is a legal system, not a general assistant. Before a single
//! token is spent, every request is checked against two lexicons: one for legal
//! work and one for the tasks the system must decline (writing a personal
//! email, a poem, code, a CV, marketing copy, homework, medical advice...).
//!
//! The gate has three outcomes:
//!
//! * [`Scope::Legal`] — proceed.
//! * [`Scope::OffTopic`] — refuse with an explanation. This is decided locally,
//!   deterministically, so a clearly off-topic request never reaches a model.
//! * [`Scope::Unclear`] — the deterministic gate cannot tell. The caller may ask
//!   the model for a second opinion ([`crate::orchestrator`] does); if no model
//!   is configured the request proceeds with a caution notice, because refusing
//!   a genuine legal question is the worse failure.
//!
//! Persian text is normalised first (Arabic `ي`/`ك` to Persian `ی`/`ک`,
//! zero-width non-joiner and tatweel stripped) so matching is not fooled by
//! spelling variants.

use crate::catalog;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Legal,
    OffTopic,
    Unclear,
    Greeting,
}

#[derive(Clone, Debug)]
pub struct Assessment {
    pub scope: Scope,
    pub legal_hits: Vec<String>,
    pub off_topic_hits: Vec<String>,
    pub category: Option<&'static str>,
    pub reason_fa: String,
    pub reason_en: String,
}

impl Assessment {
    pub fn is_blocked(&self) -> bool {
        matches!(self.scope, Scope::OffTopic)
    }
}

pub fn normalize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            'ي' => out.push('ی'),
            'ك' => out.push('ک'),
            'ۀ' => out.push('ه'),
            'أ' | 'إ' | 'آ' => out.push('ا'),
            'ؤ' => out.push('و'),
            '\u{200c}' | '\u{200d}' | '\u{0640}' => out.push(' '),
            // Arabic diacritics and combining marks are stripped so that
            // "رزومهٔ" matches the keyword "رزومه".
            c if ('\u{064b}'..='\u{065f}').contains(&c) || c == '\u{0670}' => {}
            c => out.push(c.to_ascii_lowercase()),
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

struct OffTopicRule {
    category: &'static str,
    words: &'static [&'static str],
    reason_fa: &'static str,
    reason_en: &'static str,
}

const OFF_TOPIC_RULES: &[OffTopicRule] = &[
    OffTopicRule {
        category: "email",
        words: &[
            "ایمیل", "ای ميل", "email", "e-mail", "gmail", "outlook", "پست الکترونیک",
            "نامه اداری برای مرخصی", "درخواست مرخصی", "cover letter", "کاور لتر",
        ],
        reason_fa: "نوشتن ایمیل و مکاتبهٔ اداری، کار حقوقی نیست. برای نگارش نامهٔ رسمی حقوقی (اخطار، مطالبه، اعتراض) از ایجنت «مهندسی قالب» استفاده کنید.",
        reason_en: "Writing email or general correspondence is not legal work. For a formal legal letter (notice, demand, objection), use Template Engineering.",
    },
    OffTopicRule {
        category: "creative",
        words: &[
            "شعر", "داستان", "ترانه", "رمان", "جوک", "لطیفه", "متن آهنگ", "سناریو", "فیلمنامه",
            "poem", "story", "song", "lyrics", "joke", "novel", "screenplay", "fiction",
        ],
        reason_fa: "تولید محتوای خلاقانه (شعر، داستان، ترانه) در حوزهٔ این سامانه نیست.",
        reason_en: "Creative writing (poetry, stories, lyrics) is outside this system's scope.",
    },
    OffTopicRule {
        category: "code",
        words: &[
            "کد بنویس", "برنامه بنویس", "اسکریپت", "پایتون", "جاوااسکریپت", "برنامه‌نویسی",
            "الگوریتم", "دیتابیس بساز", "write code", "python script", "javascript", "sql query",
            "regex", "debug this", "compile", "برنامه نویسی",
        ],
        reason_fa: "نوشتن کد و کار برنامه‌نویسی در حوزهٔ این سامانه نیست.",
        reason_en: "Writing code and software engineering are outside this system's scope.",
    },
    OffTopicRule {
        category: "career",
        words: &[
            "رزومه", "سی‌وی", "cv", "resume", "انگیزه‌نامه", "motivation letter", "پروفایل لینکدین",
            "linkedin", "مصاحبه شغلی", "job interview",
        ],
        reason_fa: "نوشتن رزومه و مطالب شغلی عمومی در حوزهٔ این سامانه نیست.",
        reason_en: "Résumés and general career documents are outside this system's scope.",
    },
    OffTopicRule {
        category: "marketing",
        words: &[
            "تبلیغ", "کمپین", "پست اینستاگرام", "کپشن", "شعار تبلیغاتی", "بازاریابی",
            "advertising", "marketing copy", "slogan", "instagram post", "caption", "seo",
        ],
        reason_fa: "تولید محتوای تبلیغاتی و بازاریابی در حوزهٔ این سامانه نیست.",
        reason_en: "Advertising and marketing copy are outside this system's scope.",
    },
    OffTopicRule {
        category: "homework",
        words: &[
            "تکلیف", "مشق", "تمرین ریاضی", "معادله حل", "فیزیک", "شیمی", "هندسه", "حل کن",
            "homework", "solve for x", "calculus", "physics problem", "chemistry", "algebra",
        ],
        reason_fa: "انجام تکالیف درسی و مسائل غیرحقوقی در حوزهٔ این سامانه نیست.",
        reason_en: "Homework and non-legal problems are outside this system's scope.",
    },
    OffTopicRule {
        category: "medical",
        words: &[
            "تشخیص بیماری", "دوز دارو", "نسخه پزشک", "علائم بیماری", "درمان بیماری", "رژیم غذایی",
            "medical advice", "diagnosis", "dosage", "symptoms", "diet plan",
        ],
        reason_fa: "ارائهٔ توصیهٔ پزشکی یا سلامت در حوزهٔ این سامانه نیست.",
        reason_en: "Medical or health advice is outside this system's scope.",
    },
    OffTopicRule {
        category: "general",
        words: &[
            "دستور پخت", "غذا بپز", "هواشناسی", "نتیجه فوتبال", "سفرنامه", "بلیت هواپیما",
            "ترجمه کن", "translate this", "recipe", "weather", "football", "travel plan",
            "flight ticket", "write my essay", "انشا",
        ],
        reason_fa: "این درخواست، کار حقوقی نیست و در حوزهٔ سامانه قرار نمی‌گیرد.",
        reason_en: "This request is not legal work and falls outside the system's scope.",
    },
];

const GREETINGS: &[&str] = &[
    "سلام", "درود", "سلام علیکم", "وقت بخیر", "صبح بخیر", "روز بخیر", "شب بخیر", "خسته نباشید",
    "hello", "hi", "hey", "good morning", "good evening", "salam", "thanks", "ممنون", "متشکرم",
];

fn legal_terms() -> Vec<String> {
    let mut terms: Vec<String> = Vec::new();
    for agent in catalog::all() {
        for keyword in agent.keywords {
            let normalized = normalize(keyword);
            if !normalized.is_empty() {
                terms.push(normalized);
            }
        }
    }
    for extra in [
        "مجوز", "پروانه", "ثبت شرکت", "سهام", "سهامدار", "صورتجلسه", "مالیات", "گمرک", "بیمه",
        "کار", "کارگر", "کارفرما", "حقوق و دستمزد", "استخدام", "اخراج", "جریمه", "خلع ید",
        "شفعه", "اجاره‌بها", "ودیعه", "سند رسمی", "دفترخانه", "وکالت", "قوه قضاییه", "دادسرا",
        "کیفرخواست", "قرارداد کار", "مناقصه", "مزایده", "تضمین", "مالکیت فکری", "علامت تجاری",
        "اختراع", "کپی‌رایت", "داده", "حفاظت داده", "حریم خصوصی", "حقوق بشر",
        "regulation", "statute", "legal", "lawyer", "attorney", "court", "tribunal", "lawsuit",
        "compliance", "sanction", "copyright", "trademark", "patent", "gdpr", "privacy",
        "policy", "indemnity", "jurisdiction", "litigation", "arbitration",
    ] {
        terms.push(normalize(extra));
    }
    terms.sort();
    terms.dedup();
    terms
}

/// Count how many of `keywords` occur in `text` (normalisation applied).
/// Multi-word keywords score double: a phrase match is stronger evidence than
/// a single shared noun.
pub fn keyword_hits(text: &str, keywords: &[&str]) -> (usize, Vec<String>) {
    let normalized = normalize(text);
    let mut hits = Vec::new();
    let mut score = 0usize;
    for keyword in keywords {
        let needle = normalize(keyword);
        if contains_word(&normalized, &needle) {
            score += if needle.contains(' ') { 2 } else { 1 };
            hits.push(needle);
        }
    }
    (score, hits)
}

fn contains_word(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return false;
    }
    if needle.contains(' ') {
        return haystack.contains(needle);
    }
    // Word-boundary matching that also works for Persian, which has no spaces
    // inside compounds: require the character before/after not to be a letter.
    let mut start = 0;
    while let Some(idx) = haystack[start..].find(needle) {
        let abs = start + idx;
        let before_ok = abs == 0
            || !haystack[..abs]
                .chars()
                .next_back()
                .map(|c| c.is_alphabetic())
                .unwrap_or(false);
        let after_idx = abs + needle.len();
        let after_ok = after_idx >= haystack.len()
            || !haystack[after_idx..]
                .chars()
                .next()
                .map(|c| c.is_alphabetic())
                .unwrap_or(false);
        if before_ok && after_ok {
            return true;
        }
        start = abs + needle.len().max(1);
        if start >= haystack.len() {
            break;
        }
    }
    false
}

pub fn assess(request: &str) -> Assessment {
    let text = normalize(request);
    if text.is_empty() {
        return Assessment {
            scope: Scope::Unclear,
            legal_hits: Vec::new(),
            off_topic_hits: Vec::new(),
            category: None,
            reason_fa: "درخواست خالی است.".to_string(),
            reason_en: "The request is empty.".to_string(),
        };
    }

    let words: Vec<&str> = text.split_whitespace().collect();
    let is_short = words.len() <= 3;
    if is_short && GREETINGS.iter().any(|g| text == normalize(g) || text.starts_with(&normalize(g)))
    {
        return Assessment {
            scope: Scope::Greeting,
            legal_hits: Vec::new(),
            off_topic_hits: Vec::new(),
            category: Some("greeting"),
            reason_fa: "سلام و خوش‌آمد.".to_string(),
            reason_en: "Greeting.".to_string(),
        };
    }

    let legal_hits: Vec<String> = legal_terms()
        .into_iter()
        .filter(|term| contains_word(&text, term))
        .collect();

    let mut off_topic_hits: Vec<String> = Vec::new();
    let mut category: Option<&'static str> = None;
    let mut reason_fa = String::new();
    let mut reason_en = String::new();
    for rule in OFF_TOPIC_RULES {
        let mut hit = false;
        for word in rule.words {
            let needle = normalize(word);
            if contains_word(&text, &needle) {
                off_topic_hits.push(needle);
                hit = true;
            }
        }
        if hit && category.is_none() {
            category = Some(rule.category);
            reason_fa = rule.reason_fa.to_string();
            reason_en = rule.reason_en.to_string();
        }
    }

    let legal_score = legal_hits.len();
    let off_score = off_topic_hits.len();

    let scope = if legal_score == 0 && off_score == 0 {
        Scope::Unclear
    } else if off_score >= 1 && legal_score == 0 {
        Scope::OffTopic
    } else if off_score >= 2 && legal_score < off_score {
        Scope::OffTopic
    } else if legal_score >= 1 {
        Scope::Legal
    } else {
        Scope::Unclear
    };

    if scope == Scope::OffTopic && reason_fa.is_empty() {
        reason_fa = "این درخواست، کار حقوقی نیست.".to_string();
        reason_en = "This request is not legal work.".to_string();
    }

    Assessment {
        scope,
        legal_hits,
        off_topic_hits,
        category,
        reason_fa,
        reason_en,
    }
}

/// The message shown when a request is refused, in the request's language.
pub fn refusal_message(assessment: &Assessment, persian: bool) -> String {
    let reason = if persian {
        &assessment.reason_fa
    } else {
        &assessment.reason_en
    };
    if persian {
        format!(
            "{reason}\n\nاین سامانه فقط برای کارهای حقوقی طراحی شده است. نمونه‌هایی از درخواست‌های درست:\n• تحلیل یک بند قرارداد و پیشنهاد اصلاح آن\n• بررسی انطباق یک معامله با تحریم‌ها\n• ارزیابی ادله و راهبرد یک دعوای مطالبهٔ طلب\n• تهیهٔ قالب لایحهٔ دفاعیه\n\nاگر پرسش حقوقی دارید، آن را با ذکر موضوع و سند مربوط بنویسید."
        )
    } else {
        format!(
            "{reason}\n\nThis system is built for legal work only. Examples of requests it handles:\n• Analyse a contract clause and propose a redline\n• Assess whether a transaction complies with sanctions\n• Weigh the evidence and strategy in a debt claim\n• Produce a defence-brief template\n\nIf you have a legal question, state the matter and the document it concerns."
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_legal_questions() {
        for request in [
            "شرایط فسخ قرارداد اجاره با توجه به قانون روابط موجر و مستأجر چیست؟",
            "آیا این معامله با تحریم‌های آمریکا مغایرت دارد؟",
            "لایحه دفاعیه برای دعوای مطالبه طلب لازم دارم",
            "Analyse the termination clause in this MSA and propose a redline",
            "What is the limitation period for a claim in contract?",
        ] {
            let assessment = assess(request);
            assert_eq!(
                assessment.scope,
                Scope::Legal,
                "expected legal scope for {request:?}, got {:?}",
                assessment.scope
            );
        }
    }

    #[test]
    fn refuses_email_and_other_off_topic_work() {
        for request in [
            "یک ایمیل برای درخواست مرخصی بنویس",
            "برای من یک شعر عاشقانه بگو",
            "کد پایتون برای مرتب‌سازی لیست بنویس",
            "رزومهٔ من را بهتر کن",
            "یک پست اینستاگرام برای فروش لباس بنویس",
            "Write a cover letter for a marketing job",
            "Solve this calculus problem for me",
            "دستور پخت قورمه سبزی بده",
        ] {
            let assessment = assess(request);
            assert!(
                assessment.is_blocked(),
                "expected refusal for {request:?}, got {:?} (legal={:?}, off={:?})",
                assessment.scope,
                assessment.legal_hits,
                assessment.off_topic_hits
            );
            assert!(!assessment.reason_fa.is_empty());
            assert!(refusal_message(&assessment, true).contains("حقوقی"));
        }
    }

    #[test]
    fn mixed_but_clearly_legal_request_passes() {
        let assessment =
            assess("متن قرارداد کار را بررسی کن و بگو کدام بند با قانون کار مغایر است");
        assert_eq!(assessment.scope, Scope::Legal);
    }

    #[test]
    fn greetings_are_recognised() {
        assert_eq!(assess("سلام").scope, Scope::Greeting);
        assert_eq!(assess("Hello!").scope, Scope::Greeting);
    }

    #[test]
    fn normalization_handles_arabic_variants_and_zwnj() {
        let text = normalize("قرارداد\u{200c}هاي كاري");
        assert_eq!(text, "قرارداد هاي کاری".replace("هاي", "های"));
    }

    #[test]
    fn unknown_short_text_is_unclear_not_blocked() {
        let assessment = assess("این را توضیح بده");
        assert_eq!(assessment.scope, Scope::Unclear);
        assert!(!assessment.is_blocked());
    }
}
