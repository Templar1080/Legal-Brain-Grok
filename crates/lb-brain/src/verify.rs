//! Citation verification: the answer may only point at the record it was given.
//!
//! Models occasionally attach `[3]` to a paragraph when only two passages were
//! retrieved, or cite a passage the paragraph does not actually discuss. Both
//! are unacceptable in legal work, so the engine verifies the final answer
//! before it is stored:
//!
//! * every `[n]` must refer to a retrieved source; unknown numbers are removed;
//! * a paragraph that cites a source must share real words with that source,
//!   otherwise it is counted as *weak support* and reported as a limitation.
//!
//! The check is deterministic, local and free: no model call, no network.

use lb_json::Json;

#[derive(Clone, Debug, Default)]
pub struct Verification {
    /// Citations found in the answer.
    pub found: u64,
    /// Citations removed because no such source exists.
    pub removed: u64,
    /// Paragraphs whose citation had no lexical overlap with the source.
    pub weak: u64,
    /// The numbers that were removed, for the audit line.
    pub removed_numbers: Vec<u64>,
    /// True when the answer was checked against a non-empty record.
    pub checked_against: u64,
}

impl Verification {
    pub fn to_json(&self) -> Json {
        Json::obj([
            ("found", Json::from(self.found)),
            ("removed", Json::from(self.removed)),
            ("weak", Json::from(self.weak)),
            (
                "removed_numbers",
                Json::Arr(self.removed_numbers.iter().map(|n| Json::from(*n)).collect()),
            ),
            ("sources", Json::from(self.checked_against)),
        ])
    }

    pub fn is_clean(&self) -> bool {
        self.removed == 0 && self.weak == 0
    }
}

fn digit_value(c: char) -> Option<u64> {
    match c {
        '0'..='9' => Some(c as u64 - '0' as u64),
        '\u{06F0}'..='\u{06F9}' => Some(c as u64 - '\u{06F0}' as u64),
        '\u{0660}'..='\u{0669}' => Some(c as u64 - '\u{0660}' as u64),
        _ => None,
    }
}

/// Verify an answer against the retrieved record and return the cleaned answer.
pub fn verify_answer(answer: &str, sources: &Json) -> (String, Verification) {
    let source_list: &[Json] = sources.as_arr().map(|list| list.as_slice()).unwrap_or(&[]);
    let mut report = Verification {
        checked_against: source_list.len() as u64,
        ..Verification::default()
    };
    if source_list.is_empty() {
        // With no retrieved passage, every citation is invented: strip them all.
        let mut stripped = 0;
        let cleaned = strip_citations(answer, &mut stripped, &mut report.removed_numbers);
        report.found = stripped;
        report.removed = stripped;
        return (cleaned, report);
    }
    let known: Vec<u64> = source_list.iter().map(|source| source.get_u64("rank")).collect();
    let mut removed_numbers = Vec::new();
    let (mut out, mut found) = (String::new(), 0u64);
    let chars: Vec<char> = answer.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '[' {
            if let Some((number, end)) = read_citation(&chars, index) {
                found += 1;
                let valid = known.iter().any(|rank| *rank == number) || (number >= 1 && number <= source_list.len() as u64);
                if valid {
                    out.extend(chars[index..end].iter());
                } else {
                    removed_numbers.push(number);
                }
                index = end;
                continue;
            }
        }
        out.push(chars[index]);
        index += 1;
    }
    report.found = found;
    report.removed = removed_numbers.len() as u64;
    report.removed_numbers = removed_numbers;
    report.weak = count_weak_paragraphs(&out, source_list);
    (out, report)
}

fn strip_citations(answer: &str, stripped: &mut u64, removed: &mut Vec<u64>) -> String {
    let chars: Vec<char> = answer.chars().collect();
    let mut out = String::new();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '[' {
            if let Some((number, end)) = read_citation(&chars, index) {
                *stripped += 1;
                removed.push(number);
                index = end;
                continue;
            }
        }
        out.push(chars[index]);
        index += 1;
    }
    out
}

/// Read `[12]` (or `[۱۲]`) at `start`; returns the number and the index after `]`.
fn read_citation(chars: &[char], start: usize) -> Option<(u64, usize)> {
    let mut index = start + 1;
    let mut number = 0u64;
    let mut digits = 0usize;
    while index < chars.len() {
        match digit_value(chars[index]) {
            Some(value) => {
                number = number.saturating_mul(10).saturating_add(value);
                digits += 1;
                index += 1;
                if digits > 3 {
                    return None;
                }
            }
            None => break,
        }
    }
    if digits == 0 || index >= chars.len() || chars[index] != ']' {
        return None;
    }
    Some((number, index + 1))
}

fn content_words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphabetic())
        .filter(|word| word.chars().count() >= 4)
        .map(|word| word.to_lowercase())
        .collect()
}

/// Count paragraphs that cite a source but share no content word with it.
fn count_weak_paragraphs(answer: &str, sources: &[Json]) -> u64 {
    let mut weak = 0;
    for paragraph in answer.split("\n\n") {
        let chars: Vec<char> = paragraph.chars().collect();
        let mut cited: Vec<u64> = Vec::new();
        let mut index = 0;
        while index < chars.len() {
            if chars[index] == '[' {
                if let Some((number, end)) = read_citation(&chars, index) {
                    cited.push(number);
                    index = end;
                    continue;
                }
            }
            index += 1;
        }
        if cited.is_empty() {
            continue;
        }
        let words = content_words(paragraph);
        if words.is_empty() {
            continue;
        }
        let mut supported = false;
        for number in cited {
            let Some(source) = sources.get(number.saturating_sub(1) as usize) else {
                continue;
            };
            let haystack = format!(
                "{} {} {}",
                source.get_str("title"),
                source.get_str("section"),
                source.get_str("snippet")
            )
            .to_lowercase();
            if words.iter().any(|word| haystack.contains(word.as_str())) {
                supported = true;
                break;
            }
        }
        if !supported {
            weak += 1;
        }
    }
    weak
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sources() -> Json {
        Json::Arr(vec![
            Json::obj([
                ("rank", Json::from(1u64)),
                ("title", Json::from("قانون مدنی")),
                ("section", Json::from("مادهٔ ۲۳۰")),
                ("snippet", Json::from("هر گاه در قرارداد مدت اخطار تعیین نشده باشد، عرف تعیین می‌کند.")),
            ]),
            Json::obj([
                ("rank", Json::from(2u64)),
                ("title", Json::from("قانون تجارت")),
                ("section", Json::from("مادهٔ ۱۰")),
                ("snippet", Json::from("شرکت تجاری از تاریخ ثبت شخصیت حقوقی پیدا می‌کند.")),
            ]),
        ])
    }

    #[test]
    fn an_invented_citation_is_removed() {
        let answer = "بند ۴ مسئولیت نامحدود تحمیل می‌کند [1]. همچنین عرف حاکم است [9].";
        let (cleaned, report) = verify_answer(answer, &sources());
        assert_eq!(report.found, 2);
        assert_eq!(report.removed, 1);
        assert_eq!(report.removed_numbers, vec![9]);
        assert!(!cleaned.contains("[9]"));
        assert!(cleaned.contains("[1]"));
    }

    #[test]
    fn a_citation_with_no_shared_words_is_flagged_weak() {
        let answer = "قرارداد باید در دفترخانه ثبت شود [2].\n\nمدت اخطار طبق عرف تعیین می‌شود [1].";
        let (_, report) = verify_answer(answer, &sources());
        assert_eq!(report.removed, 0);
        assert_eq!(report.weak, 1);
    }

    #[test]
    fn without_a_record_every_citation_goes() {
        let answer = "طبق ماده ۱۰ قانون تجارت [1] و عرف [2].";
        let (cleaned, report) = verify_answer(answer, &Json::Arr(Vec::new()));
        assert_eq!(report.removed, 2);
        assert!(!cleaned.contains('['));
    }

    #[test]
    fn persian_digits_are_understood() {
        let answer = "عرف تعیین می‌کند [۱] و مادهٔ ناموجود [۷].";
        let (cleaned, report) = verify_answer(answer, &sources());
        assert_eq!(report.removed, 1);
        assert!(cleaned.contains("[۱]"));
    }
}
