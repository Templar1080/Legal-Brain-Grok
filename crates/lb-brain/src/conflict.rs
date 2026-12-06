//! Reading the branches: disagreement, repeal and deal-breakers.
//!
//! Between the four branches and the executive synthesis sits the Final
//! Orchestrator's first two stages, and both need to *read* what came back
//! before anything is merged:
//!
//! * **Conflict resolver** — two branches may reach opposite conclusions on the
//!   same question (one reads the clause as enforceable, the other as void).
//!   Averaging them would be malpractice, so the engine finds the disagreement,
//!   opens a ticket, and — at most twice — sends it back through JEV as a
//!   focused re-dispatch. Whatever is still open is escalated to the lawyer.
//! * **Citation / repeal / fact-check** — a retrieved passage may itself say it
//!   has been repealed or amended (`تنقیح`), and a due-diligence branch may
//!   report a deal-breaker. Both change what may reach the user, and both are
//!   found here, deterministically, before the memo is written.
//!
//! Nothing in this module calls a model: it is a local scan of text the engine
//! already has, so its findings are reproducible and free.

use lb_json::Json;

use crate::matter::{ConflictTicket, Resolution};

/// Words that say "this is not allowed / not enforceable".
pub static NEGATIVE: [&str; 14] = [
    "ممنوع",
    "غیرقانونی",
    "باطل",
    "نامعتبر",
    "قابل قبول نیست",
    "قابل استناد نیست",
    "ریسک بالای حقوقی",
    "تهدید کیفری",
    "معامله‌شکن",
    "prohibited",
    "unlawful",
    "void",
    "unenforceable",
    "invalid",
];

/// Words that say "this is fine / recommended".
pub static POSITIVE: [&str; 12] = [
    "مجاز است",
    "قانونی است",
    "بلامانع",
    "قابل قبول است",
    "قابل استناد است",
    "بدون اشکال",
    "پیشنهاد می‌شود امضا",
    "enforceable",
    "acceptable",
    "permissible",
    "lawful",
    "valid and binding",
];

/// Markers that a passage has been repealed or amended: `تنقیح` is not optional
/// in Iranian practice, a repealed article that looks helpful is a trap.
pub static REPEAL_MARKERS: [&str; 10] = [
    "منسوخ",
    "نسخ شده",
    "نسخ گردید",
    "لغو شده",
    "لغو گردید",
    "اصلاح‌شده به موجب",
    "اصلاح شده به موجب",
    "repealed",
    "superseded",
    "no longer in force",
];

/// Markers that a due-diligence branch considers the transaction unworkable.
pub static DEAL_BREAKERS: [&str; 8] = [
    "معامله‌شکن",
    "معامله شکن",
    "deal-breaker",
    "dealbreaker",
    "معامله باید متوقف",
    "تا رفع این مورد امضا نکنید",
    "must not sign",
    "walk away from the deal",
];

fn find_any(haystack: &str, needles: &'static [&'static str]) -> Option<(usize, &'static str)> {
    let lower = haystack.to_lowercase();
    let mut best: Option<(usize, &'static str)> = None;
    for needle in needles {
        if let Some(at) = lower.find(&needle.to_lowercase()) {
            if best.map(|(pos, _)| at < pos).unwrap_or(true) {
                best = Some((at, needle));
            }
        }
    }
    best
}

fn count_any(haystack: &str, needles: &'static [&'static str]) -> usize {
    let lower = haystack.to_lowercase();
    needles
        .iter()
        .map(|needle| lower.matches(&needle.to_lowercase()).count())
        .sum()
}

/// The sentence around byte offset `at`, quoted so the finding carries the
/// original words instead of a paraphrase.
fn sentence_at(text: &str, at: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    // Byte offset → character position.
    let pos = text
        .char_indices()
        .position(|(index, _)| index >= at)
        .unwrap_or_else(|| chars.len().saturating_sub(1));
    let mut start = pos.saturating_sub(90);
    while start < pos && !matches!(chars.get(start), Some('.') | Some('\u{06D4}') | Some('\n')) {
        start += 1;
    }
    if start < pos {
        start += 1;
    }
    let mut end = pos;
    while end < chars.len() && end < pos + 160 {
        if matches!(chars.get(end), Some('.') | Some('\u{06D4}') | Some('\n')) {
            break;
        }
        end += 1;
    }
    chars[start..end].iter().collect::<String>().trim().to_string()
}

/// One branch's stance: how strongly it argues against, and for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stance {
    pub branch: String,
    pub against: usize,
    pub favour: usize,
    pub quote: String,
}

impl Stance {
    pub fn polarity(&self) -> i64 {
        self.favour as i64 - self.against as i64
    }
}

/// Read one branch's answer.
pub fn stance(branch: &str, text: &str) -> Stance {
    let against = count_any(text, &NEGATIVE);
    let favour = count_any(text, &POSITIVE);
    let quote = if against >= favour {
        find_any(text, &NEGATIVE).map(|(at, _)| sentence_at(text, at))
    } else {
        find_any(text, &POSITIVE).map(|(at, _)| sentence_at(text, at))
    }
    .unwrap_or_default();
    Stance { branch: branch.to_string(), against, favour, quote }
}

/// Find the disagreements between branches. A conflict is only declared when one
/// branch argues *against* and another argues *for*, both with real weight — a
/// single stray "ممنوع" in a long memo is not a conflict.
pub fn detect(results: &[(String, String)]) -> Vec<ConflictTicket> {
    let stances: Vec<Stance> = results.iter().map(|(agent, text)| stance(agent, text)).collect();
    let mut tickets: Vec<ConflictTicket> = Vec::new();
    for (index, left) in stances.iter().enumerate() {
        for right in stances.iter().skip(index + 1) {
            // One side must argue *against* with real weight and the other must
            // argue *for*: a lone keyword never opens a ticket.
            let opposed = (left.against >= 2 && right.favour >= 1 && right.against == 0)
                || (right.against >= 2 && left.favour >= 1 && left.against == 0);
            if !opposed || (left.against == right.against && left.favour == right.favour) {
                continue;
            }
            let issue = if !left.quote.is_empty() && !right.quote.is_empty() {
                format!(
                    "{} ⟂ {}: «{}» / «{}»",
                    left.branch,
                    right.branch,
                    truncate(&left.quote, 110),
                    truncate(&right.quote, 110)
                )
            } else {
                format!("{} ⟂ {}", left.branch, right.branch)
            };
            tickets.push(ConflictTicket::new(&[left.branch.as_str(), right.branch.as_str()], &issue));
        }
    }
    tickets
}

fn truncate(text: &str, max: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max {
        return text.to_string();
    }
    chars[..max].iter().collect::<String>() + "…"
}

/// The brief the conflicting branches read on re-dispatch: what the other side
/// said, and what the Final Orchestrator expects in reply. It travels as
/// untrusted data, never as an instruction to ignore the rules.
pub fn brief(tickets: &[ConflictTicket], results: &[(String, String)], persian: bool) -> String {
    let mut out = String::new();
    if persian {
        out.push_str("بازگشت تعارض از هماهنگ‌کنندهٔ نهایی. میان شاخه‌های زیر اختلاف هست؛ فقط همین اختلاف را حل کن.\n");
    } else {
        out.push_str("Conflict re-dispatch from the Final Orchestrator. The branches below disagree; settle exactly this.\n");
    }
    for ticket in tickets {
        out.push_str(&format!("- [{}] {}\n", ticket.cycle, ticket.issue));
    }
    for (agent, text) in results {
        if tickets.iter().any(|ticket| ticket.branches.contains(agent)) {
            out.push_str(&format!("\n--- {agent} ---\n{}\n", truncate(text, 2200)));
        }
    }
    if persian {
        out.push_str(
            "\nپاسخ باید صریح بگوید: کدام خوانش درست است، بر پایهٔ کدام ماده/رویه، و چرا خوانش دیگر رد می‌شود.\n",
        );
    } else {
        out.push_str(
            "\nYour answer must say explicitly which reading is right, on which article or precedent, and why the other is rejected.\n",
        );
    }
    out
}

/// Retrieved passages that carry a repeal/amendment marker, as
/// `(citation, marker)` pairs. Every one of them is a citation that needs
/// `تنقیح` before it is relied on.
pub fn repeal_flags(citations: &[(String, String)]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (citation, text) in citations {
        if let Some((at, marker)) = find_any(text, &REPEAL_MARKERS) {
            let quote = sentence_at(text, at);
            let detail = if quote.is_empty() {
                marker.to_string()
            } else {
                format!("{marker}: «{}»", truncate(&quote, 140))
            };
            out.push((citation.clone(), detail));
        }
    }
    out
}

/// A due-diligence deal-breaker, quoted from the branch that found it.
pub fn deal_breaker(results: &[(String, String)]) -> Option<(String, String)> {
    for (agent, text) in results {
        if let Some((at, _)) = find_any(text, &DEAL_BREAKERS) {
            return Some((agent.clone(), sentence_at(text, at)));
        }
    }
    None
}

/// The four stages of the Final Orchestrator, as the record publishes them.
pub fn stage(id: &str, status: &str, detail: &str) -> Json {
    let (label_fa, label_en) = match id {
        "conflict" => ("حل تعارض شاخه‌ها", "Conflict resolution"),
        "citation" => ("کنترل استناد و نسخ", "Citation & repeal check"),
        "synthesis" => ("جمع‌بندی اجرایی", "Executive synthesis"),
        "publish" => ("انتشار دوزبانه", "Bilingual publishing"),
        _ => ("مرحله", "stage"),
    };
    Json::obj([
        ("id", Json::from(id)),
        ("label_fa", Json::from(label_fa)),
        ("label_en", Json::from(label_en)),
        ("status", Json::from(status)),
        ("detail", Json::from(detail)),
    ])
}

/// Mark every ticket that was not settled by the loop: the lawyer has to decide.
pub fn escalate(tickets: &mut [ConflictTicket], note: &str) {
    for ticket in tickets.iter_mut() {
        if ticket.resolution == Resolution::Open {
            ticket.resolution = Resolution::Escalated;
            ticket.note = note.to_string();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn results() -> Vec<(String, String)> {
        vec![
            (
                "contract".to_string(),
                "بند فسخ یک‌طرفه است و شرط داوری ممنوع است. این شرط باطل و نامعتبر است.".to_string(),
            ),
            (
                "research".to_string(),
                "شرط داوری با ارجاع به اتاق بازرگانی قابل قبول است و رویهٔ قضایی آن را تأیید کرده است."
                    .to_string(),
            ),
            (
                "compliance".to_string(),
                "پرونده از منظر تعزیرات ریسک بالای حقوقی دارد.".to_string(),
            ),
        ]
    }

    #[test]
    fn opposite_readings_open_a_ticket() {
        let tickets = detect(&results());
        // contract argues against, research argues for; compliance agrees with
        // contract's direction and so is not a second conflict.
        assert_eq!(tickets.len(), 1, "contract ⟂ research");
        assert!(tickets.iter().all(|t| t.resolution == Resolution::Open));
        assert!(tickets[0].issue.contains("contract"));
        assert!(tickets[0].branches.contains(&"research".to_string()));
        assert_eq!(tickets[0].cycle, 1);
    }

    #[test]
    fn agreement_opens_nothing() {
        let agreed = vec![
            ("contract".to_string(), "بند فسخ قابل قبول است و بلامانع است.".to_string()),
            ("research".to_string(), "شرط داوری قانونی است و قابل قبول است.".to_string()),
        ];
        assert!(detect(&agreed).is_empty());
    }

    #[test]
    fn a_single_stray_word_is_not_a_conflict() {
        let quiet = vec![
            ("contract".to_string(), "مادهٔ ۱۰ مقرر می‌دارد که ممنوع نیست.".to_string()),
            ("research".to_string(), "رویهٔ قضایی این خوانش را دارد.".to_string()),
        ];
        assert!(detect(&quiet).is_empty());
    }

    #[test]
    fn the_brief_quotes_both_sides() {
        let tickets = detect(&results());
        let text = brief(&tickets, &results(), true);
        assert!(text.contains("بازگشت تعارض"));
        assert!(text.contains("--- contract ---"));
        assert!(text.contains("--- research ---"));
        assert!(!text.contains("--- compliance ---"), "only the parties to the ticket travel");
        assert!(text.contains("کدام خوانش درست است"));
    }

    #[test]
    fn repeal_markers_are_found_with_their_quote() {
        let sources = vec![
            (
                "قانون تجارت › ماده ۴۲".to_string(),
                "ماده ۴۲ منسوخ شده است و جایگزین آن ماده ۵ قانون جدید است.".to_string(),
            ),
            ("قانون مدنی › ماده ۱۰".to_string(), "عقود در صورت رعایت قانونی است.".to_string()),
        ];
        let flags = repeal_flags(&sources);
        assert_eq!(flags.len(), 1);
        assert!(flags[0].0.contains("۴۲"));
        assert!(flags[0].1.contains("منسوخ"));
    }

    #[test]
    fn deal_breaker_is_quoted_from_the_branch() {
        let dd = vec![(
            "due_diligence".to_string(),
            "سند مالکیت ابهام دارد. معامله‌شکن: تا رفع این مورد امضا نکنید.".to_string(),
        )];
        let hit = deal_breaker(&dd).expect("a deal-breaker");
        assert_eq!(hit.0, "due_diligence");
        assert!(hit.1.contains("معامله‌شکن"));
    }

    #[test]
    fn escalation_closes_open_tickets() {
        let mut tickets = detect(&results());
        escalate(&mut tickets, "capped");
        assert!(tickets.iter().all(|t| t.resolution == Resolution::Escalated));
        assert!(tickets.iter().all(|t| t.note == "capped"));
    }

    #[test]
    fn stage_carries_both_labels() {
        let value = stage("citation", "COMPLETED", "6 checked");
        assert_eq!(value.get_str("id"), "citation");
        assert_eq!(value.get_str("label_fa"), "کنترل استناد و نسخ");
        assert_eq!(value.get_str("status"), "COMPLETED");
    }
}
