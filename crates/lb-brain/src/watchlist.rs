//! Local watchlist screening.
//!
//! A compliance answer is worthless if nobody checked the counterparty, and a
//! screening that leaves the building is itself a data leak. So the list stays
//! local (a CSV file named by `LB_WATCHLIST`), the matching is local, and only
//! the verdict is recorded.
//!
//! Matching is deliberately conservative about Persian/Arabic spelling: names
//! are folded (ی/ي، ک/ك، ة/ه، ء dropped, ZWNJ removed, case folded), compared
//! both as written and with the name parts reordered ("محمد رضایی" == "رضایی
//! محمد"), and scored with a bigram (Dice) coefficient plus token containment.
//!
//! * score >= 0.92 → **red**: treat as a match, stop the payment.
//! * 0.80 .. 0.92 → **yellow**: possible match, a human must decide.
//! * below           → green: nothing found.

use lb_json::Json;
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

pub const RED_THRESHOLD: f64 = 0.92;
pub const YELLOW_THRESHOLD: f64 = 0.80;

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub category: String,
    pub note: String,
    normalised: String,
    tokens: Vec<String>,
    bigrams: BTreeSet<String>,
}

#[derive(Clone, Debug)]
pub struct Hit {
    pub name: String,
    pub category: String,
    pub note: String,
    pub verdict: &'static str,
    pub score: f64,
}

impl Hit {
    pub fn to_json(&self) -> Json {
        Json::obj([
            ("name", Json::from(self.name.clone())),
            ("category", Json::from(self.category.clone())),
            ("note", Json::from(self.note.clone())),
            ("verdict", Json::from(self.verdict)),
            ("score", Json::from((self.score * 100.0).round() / 100.0)),
        ])
    }
}

#[derive(Default)]
pub struct Watchlist {
    entries: Vec<Entry>,
    pub source: String,
}

impl Watchlist {
    pub fn empty() -> Watchlist {
        Watchlist::default()
    }

    /// Load `LB_WATCHLIST`. A missing or unreadable file is not an error: the
    /// desk simply runs without a list, and the answer says so.
    pub fn from_env() -> Watchlist {
        match std::env::var("LB_WATCHLIST") {
            Ok(path) if !path.trim().is_empty() => Watchlist::load(Path::new(path.trim()))
                .unwrap_or_else(|err| {
                    eprintln!("[lb-brain] watchlist not loaded ({path}): {err}");
                    Watchlist::empty()
                }),
            _ => Watchlist::empty(),
        }
    }

    /// CSV: `name,category,note`. `#` starts a comment; blank lines are skipped.
    pub fn load(path: &Path) -> std::io::Result<Watchlist> {
        let text = fs::read_to_string(path)?;
        Ok(Watchlist::from_text(&text, &path.display().to_string()))
    }

    pub fn from_text(text: &str, source: &str) -> Watchlist {
        let mut entries = Vec::new();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let mut parts = line.split(',').map(|part| part.trim());
            let name = parts.next().unwrap_or("").to_string();
            if name.is_empty() {
                continue;
            }
            let category = parts.next().unwrap_or("").to_string();
            let note = parts.next().unwrap_or("").to_string();
            entries.push(Entry {
                normalised: normalise(&name),
                tokens: name_tokens(&name),
                bigrams: bigrams(&normalise(&name)),
                name,
                category,
                note,
            });
        }
        Watchlist { entries, source: source.to_string() }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Screen free text (a request, an attachment, a party name) against the
    /// list. Returns every hit at yellow or worse, best first.
    pub fn screen(&self, text: &str) -> Vec<Hit> {
        if self.entries.is_empty() || text.trim().is_empty() {
            return Vec::new();
        }
        let haystack = normalise(text);
        let hay_tokens: Vec<&str> = haystack
            .split(' ')
            .filter(|token| !token.is_empty())
            .collect();
        let haystack_tokens: BTreeSet<&str> = hay_tokens.iter().copied().collect();

        let mut hits: Vec<Hit> = Vec::new();
        for entry in &self.entries {
            let mut score: f64 = 0.0;

            // The name appears verbatim (after folding) as whole words.
            if contains_bounded(&haystack, &entry.normalised) {
                score = 1.0;
            } else {
                // Or with its parts in any order, or with one part missing.
                if entry.tokens.len() >= 2 && !haystack_tokens.is_empty() {
                    let present = entry
                        .tokens
                        .iter()
                        .filter(|token| haystack_tokens.contains(token.as_str()))
                        .count();
                    let containment = present as f64 / entry.tokens.len() as f64;
                    // Require every token to be present for a name buried in a
                    // sentence: "رضایی" alone is common enough to be noise.
                    if present >= 2 && containment >= 0.99 {
                        score = 0.95;
                    }
                }
                if score < YELLOW_THRESHOLD {
                    // Compare the name with every window of the text that has
                    // the same number of words: a near miss ("آریان" for
                    // "آریا") must land in yellow, not be missed entirely.
                    let window_len = entry.tokens.len().max(1);
                    let a_len = entry
                        .normalised
                        .chars()
                        .filter(|c| !c.is_whitespace())
                        .count();
                    for start in 0..hay_tokens.len() {
                        if start + window_len > hay_tokens.len() {
                            break;
                        }
                        let window = hay_tokens[start..start + window_len].concat();
                        if !window.starts_with(entry.tokens[0].chars().next().unwrap_or('\0')) {
                            continue;
                        }
                        let candidate = bigrams(&window);
                        let b_len = window.chars().count();
                        let ratio = if a_len.max(b_len) == 0 {
                            0.0
                        } else {
                            a_len.min(b_len) as f64 / a_len.max(b_len) as f64
                        };
                        let score_here = (dice(&entry.bigrams, &candidate) * ratio).min(0.91);
                        if score_here > score {
                            score = score_here;
                        }
                        if score >= RED_THRESHOLD {
                            break;
                        }
                    }
                }
            }

            if score >= YELLOW_THRESHOLD {
                let verdict = if score >= RED_THRESHOLD { "red" } else { "yellow" };
                hits.push(Hit {
                    name: entry.name.clone(),
                    category: entry.category.clone(),
                    note: entry.note.clone(),
                    verdict,
                    score,
                });
            }
        }
        hits.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
        hits
    }

    /// The screening summary stored in the execution record.
    pub fn report(&self, hits: &[Hit]) -> Json {
        let red = hits.iter().filter(|hit| hit.verdict == "red").count();
        let yellow = hits.iter().filter(|hit| hit.verdict == "yellow").count();
        Json::obj([
            ("mode", Json::from(self.source.clone())),
            ("entries", Json::from(self.entries.len() as u64)),
            ("checked", Json::from(!self.entries.is_empty())),
            ("red", Json::from(red as u64)),
            ("yellow", Json::from(yellow as u64)),
            ("verdict", Json::from(if red > 0 {
                "red"
            } else if yellow > 0 {
                "yellow"
            } else {
                "green"
            })),
            ("hits", Json::Arr(hits.iter().map(|hit| hit.to_json()).collect())),
        ])
    }

    /// The block appended to the agents' context, or nothing.
    pub fn context_block(&self, hits: &[Hit]) -> String {
        if hits.is_empty() {
            return if self.is_empty() {
                "SANCTIONS SCREENING: no local watchlist is loaded in this deployment; \
                 say so, and do not claim the counterparty was cleared."
                    .to_string()
            } else {
                format!(
                    "SANCTIONS SCREENING: {} local entries checked, no hit. This is not a \
                     substitute for the official list.",
                    self.entries.len()
                )
            };
        }
        let mut out = String::from("SANCTIONS SCREENING (local list):\n");
        for hit in hits {
            out.push_str(&format!(
                "- {} — {} (score {:.2}, {}){}\n",
                hit.name,
                hit.verdict.to_uppercase(),
                hit.score,
                hit.category,
                if hit.note.is_empty() { String::new() } else { format!(" — {}", hit.note) }
            ));
        }
        out.push_str(
            "A red hit means stop the payment and escalate; a yellow hit needs a documented \
             manual decision. Never clear a yellow hit silently.",
        );
        out
    }
}

/// Fold Persian/Arabic variants so spelling is not an escape hatch.
pub fn normalise(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last_space = true;
    for ch in text.chars() {
        let mapped = match ch {
            'ي' | 'ى' | 'ئ' => 'ی',
            'ك' => 'ک',
            'ة' => 'ه',
            'أ' | 'إ' | 'آ' | 'ٱ' => 'ا',
            'ؤ' => 'و',
            'ء' | '\u{200c}' | '\u{200d}' | '\u{064B}'..='\u{0652}' => continue,
            '٠'..='٩' => char::from(b'0' + (ch as u32 - 0x0660) as u8),
            '۰'..='۹' => char::from(b'0' + (ch as u32 - 0x06F0) as u8),
            other => other,
        };
        if mapped.is_alphanumeric() {
            for lower in mapped.to_lowercase() {
                out.push(lower);
            }
            last_space = false;
        } else if !last_space {
            out.push(' ');
            last_space = true;
        }
    }
    out.trim().to_string()
}

fn name_tokens(name: &str) -> Vec<String> {
    normalise(name)
        .split(' ')
        .filter(|token| token.chars().count() > 1)
        .map(|token| token.to_string())
        .collect()
}

fn bigrams(text: &str) -> BTreeSet<String> {
    let chars: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).collect();
    let mut set = BTreeSet::new();
    if chars.len() < 2 {
        if let Some(only) = chars.first() {
            set.insert(only.to_string());
        }
        return set;
    }
    for window in chars.windows(2) {
        set.insert(window.iter().collect());
    }
    set
}

/// Does `needle` occur in `haystack` on word boundaries? "آریا" must not match
/// "آریان": a listed name plus a suffix is a near miss, not a hit.
fn contains_bounded(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() || needle.len() > haystack.len() {
        return false;
    }
    let mut from = 0;
    while let Some(found) = haystack[from..].find(needle) {
        let start = from + found;
        let end = start + needle.len();
        let before_ok = start == 0 || haystack.as_bytes()[start - 1] == b' ';
        let after_ok = end == haystack.len() || haystack.as_bytes()[end] == b' ';
        if before_ok && after_ok {
            return true;
        }
        from = start + needle.chars().next().map(|c| c.len_utf8()).unwrap_or(1);
        if from >= haystack.len() {
            break;
        }
    }
    false
}

fn dice(a: &BTreeSet<String>, b: &BTreeSet<String>) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let shared = a.intersection(b).count() as f64;
    2.0 * shared / (a.len() + b.len()) as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = "\
# fictional test list
آریا مهر تجارت,entity,نمونه
محمد رضایی,person,نمونه
پارس پترولیوم,entity,نمونه
";

    fn list() -> Watchlist {
        Watchlist::from_text(LIST, "test")
    }

    #[test]
    fn an_exact_name_is_red() {
        let hits = list().screen("پرداخت به شرکت آریا مهر تجارت بابت قرارداد");
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert_eq!(hits[0].verdict, "red");
        assert!(hits[0].score >= 0.92);
    }

    #[test]
    fn spelling_variants_and_reordering_still_match() {
        // Arabic yeh, Arabic kaf and a reversed name order.
        let hits = list().screen("طرف قرارداد: رضایی محمد");
        assert!(!hits.is_empty(), "reordered name should be caught");
        assert_eq!(hits[0].verdict, "red");

        let hits = list().screen("شركت آريا مهر تجارت");
        assert!(!hits.is_empty(), "Arabic spelling should be caught");
        assert_eq!(hits[0].verdict, "red");
    }

    #[test]
    fn a_listed_name_inside_a_longer_name_is_still_red() {
        let hits = list().screen("پارس پترولیوم هلدینگ");
        assert!(!hits.is_empty(), "{hits:?}");
        assert_eq!(hits[0].verdict, "red", "{hits:?}");
    }

    #[test]
    fn a_near_miss_is_yellow_not_red() {
        let near = Watchlist::from_text("کشتیرانی آریا,entity,نمونه\n", "test");
        let hits = near.screen("قرارداد با شرکت کشتیرانی آریان");
        assert!(!hits.is_empty(), "{hits:?}");
        assert_eq!(hits[0].verdict, "yellow", "{hits:?}");
    }

    #[test]
    fn ordinary_legal_text_is_green() {
        let hits = list().screen("مدت اخطار پیش از تخلیه در قرارداد اجاره چیست؟");
        assert!(hits.is_empty(), "{hits:?}");
        let report = list().report(&hits);
        assert_eq!(report.get_str("verdict"), "green");
        assert_eq!(report.get_u64("red"), 0);
    }

    #[test]
    fn an_empty_list_says_so_instead_of_clearing_anyone() {
        let empty = Watchlist::empty();
        let block = empty.context_block(&[]);
        assert!(block.contains("no local watchlist"));
        assert!(!block.contains("no hit"));
    }
}
