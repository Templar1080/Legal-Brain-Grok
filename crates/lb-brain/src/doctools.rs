//! Document checks a lawyer expects before reading the analysis.
//!
//! Three questions are cheap to answer locally and expensive to get wrong:
//!
//! 1. **Structure** — does every clause carry a number, and which standard
//!    clauses are missing altogether? An unnumbered clause cannot be cited, and
//!    a missing limitation-of-liability clause is a finding in itself.
//! 2. **Facts** — dates, amounts, durations and percentages, quoted with the
//!    clause they appear in, so the reader can check the arithmetic.
//! 3. **Chronology** — the dates in order, which is what a deadline calendar is
//!    made of.
//!
//! Everything here is a deterministic scan of the attached text: no model, no
//! network, and no invention. When the text has no clause numbers the audit says
//! so instead of guessing.

use lb_json::Json;

/// One clause found in the text.
#[derive(Clone, Debug, PartialEq)]
pub struct Clause {
    /// The number as written ("۹", "4", "12.3").
    pub number: String,
    /// Up to 80 characters of the clause's opening line.
    pub title: String,
    /// Character offset in the source text.
    pub at: usize,
}

/// One fact pulled out of the text.
#[derive(Clone, Debug, PartialEq)]
pub struct Fact {
    /// `date`, `amount`, `duration` or `percent`.
    pub kind: &'static str,
    /// The value as written.
    pub value: String,
    /// The clause the value sits in ("ماده ۹"), or empty.
    pub clause: String,
    /// A short window of text around the value, for verification.
    pub context: String,
}

/// A standard section the contract does not seem to have.
#[derive(Clone, Debug, PartialEq)]
pub struct Missing {
    pub label_fa: &'static str,
    pub label_en: &'static str,
    /// The keywords that were looked for.
    pub keywords: &'static [&'static str],
}

/// The clauses every commercial agreement on this desk must have, with the
/// words that identify them. Keeping the list here (and not in a prompt) means
/// the check is the same on every run and can be tested.
pub const REQUIRED: &[Missing] = &[
    Missing {
        label_fa: "طرفین",
        label_en: "parties",
        keywords: &["طرفین", "طرف قرارداد", "parties", "party"],
    },
    Missing {
        label_fa: "موضوع قرارداد",
        label_en: "subject",
        keywords: &["موضوع", "دامنهٔ خدمات", "scope", "subject"],
    },
    Missing {
        label_fa: "مدت و تمدید",
        label_en: "term and renewal",
        keywords: &["مدت", "تمدید", "term", "renewal"],
    },
    Missing {
        label_fa: "مبلغ و پرداخت",
        label_en: "price and payment",
        keywords: &["مبلغ", "اجاره‌بها", "پرداخت", "fee", "price", "payment"],
    },
    Missing {
        label_fa: "محرمیت",
        label_en: "confidentiality",
        keywords: &["محرمانگی", "محرمیت", "confidential"],
    },
    Missing {
        label_fa: "فسخ و خاتمه",
        label_en: "termination",
        keywords: &["فسخ", "خاتمه", "termination"],
    },
    Missing {
        label_fa: "سقف مسئولیت",
        label_en: "limitation of liability",
        keywords: &["سقف مسئولیت", "محدودیت مسئولیت", "liability"],
    },
    Missing {
        label_fa: "قانون حاکم و حل اختلاف",
        label_en: "governing law and disputes",
        keywords: &["قانون حاکم", "حل اختلاف", "داوری", "governing law", "arbitration"],
    },
    Missing {
        label_fa: "اخطارها",
        label_en: "notices",
        keywords: &["اخطار", "اعلام", "notice"],
    },
];

/// The whole audit, ready to become part of an execution record.
#[derive(Clone, Debug, Default)]
pub struct Audit {
    pub clauses: Vec<Clause>,
    /// Paragraphs that look like a clause but carry no number.
    pub unnumbered: usize,
    /// Opening lines of those paragraphs, for the notice.
    pub unnumbered_samples: Vec<String>,
    pub missing: Vec<&'static Missing>,
    pub facts: Vec<Fact>,
    pub chars: usize,
}

impl Audit {
    pub fn to_json(&self) -> Json {
        let clauses: Vec<Json> = self
            .clauses
            .iter()
            .map(|clause| {
                Json::obj([
                    ("number", Json::from(clause.number.clone())),
                    ("title", Json::from(clause.title.clone())),
                ])
            })
            .collect();
        let missing: Vec<Json> = self
            .missing
            .iter()
            .map(|item| {
                Json::obj([
                    ("fa", Json::from(item.label_fa)),
                    ("en", Json::from(item.label_en)),
                ])
            })
            .collect();
        let facts: Vec<Json> = self
            .facts
            .iter()
            .map(|fact| {
                Json::obj([
                    ("kind", Json::from(fact.kind)),
                    ("value", Json::from(fact.value.clone())),
                    ("clause", Json::from(fact.clause.clone())),
                    ("context", Json::from(fact.context.clone())),
                ])
            })
            .collect();
        Json::obj([
            ("clauses", Json::from(self.clauses.len() as u64)),
            ("clause_list", Json::Arr(clauses)),
            ("unnumbered", Json::from(self.unnumbered as u64)),
            (
                "unnumbered_samples",
                Json::Arr(
                    self.unnumbered_samples
                        .iter()
                        .map(|sample| Json::from(sample.clone()))
                        .collect(),
                ),
            ),
            ("missing", Json::Arr(missing)),
            ("facts", Json::Arr(facts)),
            ("chronology", Json::Arr(self.chronology())),
            ("chars", Json::from(self.chars as u64)),
        ])
    }

    /// The dates in order, as a printable chronology. Values are normalised to
    /// ASCII digits, so a lexicographic sort is a chronological sort for the
    /// `YYYY/MM/DD` shape this desk uses.
    pub fn chronology(&self) -> Vec<Json> {
        let mut dates: Vec<&Fact> = self.facts.iter().filter(|fact| fact.kind == "date").collect();
        dates.sort_by(|a, b| a.value.cmp(&b.value));
        dates
            .into_iter()
            .map(|fact| {
                Json::obj([
                    ("date", Json::from(fact.value.clone())),
                    ("clause", Json::from(fact.clause.clone())),
                    ("context", Json::from(fact.context.clone())),
                ])
            })
            .collect()
    }

    /// Compact block for the agents' context. Empty when nothing was found.
    pub fn context_block(&self) -> String {
        if self.chars == 0 {
            return String::new();
        }
        let mut out = String::from("DOCUMENT AUDIT (computed locally from the attached text):\n");
        out.push_str(&format!(
            "- clauses with a number: {}\n- unnumbered clause-like paragraphs: {}\n",
            self.clauses.len(),
            self.unnumbered
        ));
        if !self.missing.is_empty() {
            let labels: Vec<&str> = self.missing.iter().map(|item| item.label_en).collect();
            out.push_str(&format!("- standard clauses not found: {}\n", labels.join(", ")));
        }
        if !self.facts.is_empty() {
            out.push_str("- facts (verify before quoting):\n");
            for fact in self.facts.iter().take(12) {
                out.push_str(&format!(
                    "  · {} {} {}\n",
                    fact.kind,
                    fact.value,
                    if fact.clause.is_empty() {
                        String::new()
                    } else {
                        format!("({})", fact.clause)
                    }
                ));
            }
        }
        out.push_str(
            "Do not claim a clause exists if it is listed as not found; say the document appears to lack it.",
        );
        out
    }
}

/// Run the whole audit on one document.
pub fn audit(text: &str) -> Audit {
    let mut result = Audit::default();
    if text.trim().is_empty() {
        return result;
    }
    result.chars = text.chars().count();
    result.clauses = clause_map(text);
    let (unnumbered, samples) = unnumbered_clauses(text);
    result.unnumbered = unnumbered;
    result.unnumbered_samples = samples;
    let lower = text.to_lowercase();
    result.missing = REQUIRED
        .iter()
        .filter(|item| {
            !item
                .keywords
                .iter()
                .any(|keyword| lower.contains(&keyword.to_lowercase()))
        })
        .collect();
    result.facts = facts(text, &result.clauses);
    result
}

const NUMBER_WORDS: &[&str] = &[
    "ماده", "بند", "تبصره", "مادہ", "section", "clause", "article",
];

/// Find `ماده ۹`, `بند ۴-۲`, `Article 12`, `3.` and similar markers.
pub fn clause_map(text: &str) -> Vec<Clause> {
    let mut clauses = Vec::new();
    let mut offset = 0usize;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if let Some((number, rest)) = clause_number(trimmed) {
            let title: String = rest
                .chars()
                .take(80)
                .collect::<String>()
                .trim_matches(|c: char| c == '—' || c == '-' || c == ':' || c == '–' || c.is_whitespace())
                .to_string();
            // `at` is a *character* offset: everything that reads it indexes a
            // Vec<char>. Byte offsets here would silently point mid-line in a
            // Persian document.
            clauses.push(Clause {
                number,
                title,
                at: offset + line.chars().count() - trimmed.chars().count(),
            });
        }
        offset += line.chars().count() + 1;
    }
    clauses
}

fn clause_number(line: &str) -> Option<(String, &str)> {
    // "ماده ۹ — مدت اخطار", "بند 4: notice", "Article 12 — term"
    for word in NUMBER_WORDS {
        let lower = line.to_lowercase();
        if let Some(position) = lower.find(word) {
            // The marker has to start the line (or come right after a list bullet).
            let prefix = &line[..position];
            let clean_prefix = prefix.trim_start_matches(|c: char| {
                c == '#' || c == '*' || c == '-' || c == '–' || c == '•' || c.is_whitespace()
            });
            if !clean_prefix.is_empty() {
                continue;
            }
            let rest = &line[position + word.len()..];
            let rest = rest.trim_start_matches(|c: char| c == ':' || c == 'ٔ' || c.is_whitespace());
            let number: String = rest
                .chars()
                .take_while(|c| c.is_ascii_digit() || ('۰'..='۹').contains(c) || *c == '.' || *c == '-')
                .collect();
            if number.trim_matches(|c| c == '.' || c == '-').is_empty() {
                continue;
            }
            let after = &rest[number.len()..];
            return Some((number.trim_end_matches('.').to_string(), after));
        }
    }
    // "3. Payment terms" / "12.3 Notices"
    let digits: String = line
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    if !digits.is_empty() && digits.ends_with('.') {
        let number = digits.trim_end_matches('.').to_string();
        if !number.is_empty() {
            return Some((number, &line[digits.len()..]));
        }
    }
    None
}

/// Paragraphs that begin like a clause but have no number.
fn unnumbered_clauses(text: &str) -> (usize, Vec<String>) {
    let mut count = 0;
    let mut samples = Vec::new();
    // Line by line: a clause marker in the middle of a paragraph is still a
    // clause the reader will look for, and "بند محرمانگی" is exactly the shape
    // that later cannot be cited.
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if clause_number(trimmed).is_some() {
            continue;
        }
        let lower = trimmed.to_lowercase();
        let marker = NUMBER_WORDS
            .iter()
            .find(|word| lower.starts_with(*word));
        let Some(word) = marker else { continue };
        if starts_with_number(&lower[word.len()..]) {
            continue;
        }
        if trimmed.contains('؛') || trimmed.chars().count() >= 400 {
            continue;
        }
        count += 1;
        if samples.len() < 3 {
            samples.push(trimmed.chars().take(70).collect::<String>());
        }
    }
    (count, samples)
}

/// The ordinals a drafter may use instead of a digit: "ماده اول", "Article one".
const ORDINAL_WORDS: &[&str] = &[
    "اول", "یکم", "دوم", "سوم", "چهارم", "پنجم", "ششم", "هفتم", "هشتم", "نهم", "دهم",
    "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
];

/// Does this text open with a number — a digit in any script, or an ordinal word?
fn starts_with_number(text: &str) -> bool {
    let rest = text.trim_start();
    let first = match rest.chars().next() {
        Some(c) => c,
        None => return false,
    };
    if first.is_ascii_digit() || ('۰'..='۹').contains(&first) || ('٠'..='٩').contains(&first) {
        return true;
    }
    let lower = rest.to_lowercase();
    ORDINAL_WORDS.iter().any(|word| lower.starts_with(word))
}


/// Dates, amounts, durations and percentages with their clause.
pub fn facts(text: &str, clauses: &[Clause]) -> Vec<Fact> {
    let mut facts: Vec<Fact> = Vec::new();
    let mut offset = 0usize;
    for line in text.lines() {
        let clause = clause_at(offset, clauses);
        let mut push = |kind: &'static str, value: String, start: usize| {
            if value.trim().is_empty() || facts.len() >= 40 {
                return;
            }
            let context: String = line.chars().skip(start.saturating_sub(30)).take(90).collect();
            facts.push(Fact { kind, value: value.trim().to_string(), clause: clause.clone(), context });
        };
        // Dates: 1403/12/05, 2025-03-01, ۱۲ فروردین ۱۴۰۳
        for (value, start) in scan_dates(line) {
            push("date", value, start);
        }
        for (value, start) in scan_numbers_with_unit(line, AMOUNT_UNITS) {
            push("amount", value, start);
        }
        for (value, start) in scan_numbers_with_unit(line, DURATION_UNITS) {
            push("duration", value, start);
        }
        for (value, start) in scan_numbers_with_unit(line, PERCENT_UNITS) {
            push("percent", value, start);
        }
        offset += line.len() + 1;
    }
    facts.sort_by_key(|fact| fact.kind);
    facts
}

const AMOUNT_UNITS: &[&str] = &[
    "ریال", "تومان", "دلار", "یورو", "درهم", "میلیون", "میلیارد", "usd", "eur", "aed",
];
const DURATION_UNITS: &[&str] = &["روز", "ماه", "سال", "هفته", "ساعت", "day", "days", "month", "months", "year", "years", "week"];
const PERCENT_UNITS: &[&str] = &["٪", "%", "درصد", "percent"];

fn clause_at(offset: usize, clauses: &[Clause]) -> String {
    let mut title = String::new();
    for clause in clauses {
        if clause.at <= offset {
            title = format!("ماده {}", clause.number);
        } else {
            break;
        }
    }
    title
}

/// `۱۴۰۳/۱۲/۰۵`, `2025-03-01`, `2025/03/01`, `۱۲ فروردین ۱۴۰۳`.
fn scan_dates(line: &str) -> Vec<(String, usize)> {
    let chars: Vec<char> = line.chars().collect();
    let mut out: Vec<(String, usize)> = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        if !is_digit(chars[index]) {
            index += 1;
            continue;
        }
        let start = index;
        let mut run = String::new();
        while index < chars.len() && (is_digit(chars[index]) || matches!(chars[index], '/' | '-')) {
            run.push(ascii_digit(chars[index]));
            index += 1;
        }
        let parts: Vec<&str> = run.split(['/', '-']).filter(|part| !part.is_empty()).collect();
        let looks_like_date = parts.len() == 3
            && parts.iter().all(|part| part.len() <= 4)
            && parts[0].len() >= 2
            && parts[2].len() <= 2;
        if !looks_like_date {
            continue;
        }
        // A month name may follow: "۱۲ فروردین ۱۴۰۳".
        let tail: String = chars[index..].iter().take(24).collect();
        let tail = tail.trim_start();
        let month = MONTHS.iter().find(|month| tail.starts_with(*month));
        let value = match month {
            Some(month) => {
                let year = tail[month.len()..]
                    .trim_start()
                    .chars()
                    .take_while(|c| is_digit(*c))
                    .map(ascii_digit)
                    .collect::<String>();
                if year.is_empty() {
                    format!("{} {}", run, month)
                } else {
                    format!("{} {} {}", run, month, year)
                }
            }
            None => run.clone(),
        };
        out.push((value, start));
    }
    out
}

const MONTHS: &[&str] = &[
    "فروردین", "اردیبهشت", "خرداد", "تیر", "مرداد", "شهریور", "مهر", "آبان", "آذر", "دی",
    "بهمن", "اسفند", "January", "February", "March", "April", "May", "June", "July",
    "August", "September", "October", "November", "December",
];

fn scan_year(text: &str) -> Option<(String, usize)> {
    let digits: String = text.chars().filter(|c| is_digit(*c)).collect();
    if (digits.len() == 4).then_some(true).unwrap_or(false) {
        Some((digits, 0))
    } else {
        None
    }
}

fn scan_numbers_with_unit(line: &str, units: &[&str]) -> Vec<(String, usize)> {
    let chars: Vec<char> = line.chars().collect();
    let mut out: Vec<(String, usize)> = Vec::new();
    for unit in units {
        let needle: Vec<char> = unit.chars().collect();
        let mut from = 0;
        while let Some(at) = find_chars(&chars, &needle, from) {
            // Walk back over digits and separators to the start of the number.
            let mut start = at;
            while start > 0 {
                let previous = chars[start - 1];
                if is_digit(previous) || matches!(previous, ',' | '٬' | '.') || previous == ' ' {
                    start -= 1;
                } else {
                    break;
                }
            }
            let number: String = chars[start..at].iter().collect();
            let number = number.trim().to_string();
            if number.chars().any(is_digit) && number.chars().count() <= 24 {
                out.push((format!("{} {}", number, unit), start));
            }
            from = at + needle.len();
            if from >= chars.len() {
                break;
            }
        }
    }
    out.sort_by_key(|(_, start)| *start);
    out
}

fn find_chars(haystack: &[char], needle: &[char], from: usize) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    let last = haystack.len() - needle.len();
    let mut index = from;
    while index <= last {
        if haystack[index..index + needle.len()] == *needle {
            return Some(index);
        }
        index += 1;
    }
    None
}

fn is_digit(c: char) -> bool {
    c.is_ascii_digit() || ('۰'..='۹').contains(&c) || ('٠'..='٩').contains(&c)
}

fn ascii_digit(c: char) -> char {
    match c {
        '۰'..='۹' => char::from(b'0' + (c as u32 - 0x06F0) as u8),
        '٠'..='٩' => char::from(b'0' + (c as u32 - 0x0660) as u8),
        other => other,
    }
}

/// One clause that exists in both revisions but no longer says the same thing.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub number: String,
    pub before: String,
    pub after: String,
    /// How alike the two texts are, 0–100 (word bigram overlap).
    pub similarity: u64,
}

/// What changed between two revisions of the same document.
#[derive(Clone, Debug, Default)]
pub struct Diff {
    pub added: Vec<Clause>,
    pub removed: Vec<Clause>,
    pub changed: Vec<Change>,
    pub unchanged: usize,
}

impl Diff {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty() && self.changed.is_empty()
    }

    pub fn to_json(&self) -> Json {
        let brief = |clauses: &Vec<Clause>| -> Json {
            Json::Arr(
                clauses
                    .iter()
                    .map(|clause| {
                        Json::obj([
                            ("number", Json::from(clause.number.clone())),
                            ("title", Json::from(clause.title.clone())),
                        ])
                    })
                    .collect(),
            )
        };
        let changed: Vec<Json> = self
            .changed
            .iter()
            .map(|change| {
                Json::obj([
                    ("number", Json::from(change.number.clone())),
                    ("before", Json::from(change.before.clone())),
                    ("after", Json::from(change.after.clone())),
                    ("similarity", Json::from(change.similarity)),
                ])
            })
            .collect();
        Json::obj([
            ("added", brief(&self.added)),
            ("removed", brief(&self.removed)),
            ("changed", Json::Arr(changed)),
            ("unchanged", Json::from(self.unchanged as u64)),
            (
                "summary",
                Json::from(format!(
                    "{} +, {} -, {} ~",
                    self.added.len(),
                    self.removed.len(),
                    self.changed.len()
                )),
            ),
        ])
    }
}

/// Body text of every clause: from its own marker to the next one.
pub fn clause_bodies(text: &str) -> Vec<(Clause, String)> {
    let chars: Vec<char> = text.chars().collect();
    let clauses = clause_map(text);
    let mut out = Vec::new();
    for (index, clause) in clauses.iter().enumerate() {
        let start = clause.at.min(chars.len());
        let end = clauses
            .get(index + 1)
            .map(|next| next.at.min(chars.len()))
            .unwrap_or(chars.len());
        let body: String = chars[start..end].iter().collect();
        out.push((clause.clone(), body.trim().to_string()));
    }
    out
}

/// Compare two revisions clause by clause. Clauses are matched by number, so
/// renumbering shows up as one removal and one addition — which is exactly what
/// a reader needs to see, and never a silent diff by position.
pub fn diff(before: &str, after: &str) -> Diff {
    let left = clause_bodies(before);
    let right = clause_bodies(after);
    let mut result = Diff::default();
    let mut used = vec![false; right.len()];
    for (clause, body) in &left {
        match right
            .iter()
            .enumerate()
            .position(|(index, (other, _))| !used[index] && same_number(&other.number, &clause.number))
        {
            Some(index) => {
                used[index] = true;
                let (_other, other_body) = &right[index];
                // Digits are compared in ASCII: `ماده ۹` and `ماده 9` is the
                // same clause and must not show up as a rewrite.
                if flat_digits(other_body) != flat_digits(body) {
                    result.changed.push(Change {
                        number: clause.number.clone(),
                        before: shorten(body),
                        after: shorten(other_body),
                        similarity: similarity(body, other_body),
                    });
                } else {
                    result.unchanged += 1;
                }
            }
            None => result.removed.push(clause.clone()),
        }
    }
    for (index, (clause, _)) in right.iter().enumerate() {
        if !used[index] {
            result.added.push(clause.clone());
        }
    }
    result
}

fn same_number(a: &str, b: &str) -> bool {
    let norm = |s: &str| -> String {
        s.chars()
            .map(ascii_digit)
            .filter(|c| !c.is_whitespace())
            .collect()
    };
    !a.is_empty() && norm(a) == norm(b)
}

fn flat_digits(text: &str) -> String {
    text.chars()
        .map(ascii_digit)
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn shorten(text: &str) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= 240 {
        return flat;
    }
    flat.chars().take(237).collect::<String>() + "…"
}

/// Word-bigram overlap of two bodies, 0–100.
fn similarity(a: &str, b: &str) -> u64 {
    let grams = |text: &str| -> Vec<String> {
        let words: Vec<String> = text
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(|w| w.to_lowercase())
            .collect();
        words.windows(2).map(|pair| format!("{} {}", pair[0], pair[1])).collect()
    };
    let left = grams(a);
    let right = grams(b);
    if left.is_empty() || right.is_empty() {
        return if left.is_empty() && right.is_empty() { 100 } else { 0 };
    }
    let mut matched = 0usize;
    let mut pool = right.clone();
    for gram in &left {
        if let Some(position) = pool.iter().position(|other| other == gram) {
            pool.remove(position);
            matched += 1;
        }
    }
    ((2 * matched) as u64 * 100) / (right.len() + left.len()) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONTRACT: &str = "\
# قرارداد خدمات

## ماده ۱ — طرفین
این قرارداد میان شرکت نمونه و آقای الف منعقد شد.

## ماده ۲ — موضوع
موضوع قرارداد ارائهٔ خدمات مشاوره است.

## ماده ۹ — مدت اخطار
مدت اخطار سی روز از تاریخ ۱۴۰۳/۰۵/۱۲ است و مبلغ ۵۰۰٬۰۰۰٬۰۰۰ ریال در سال پرداخت می‌شود.

بند بدون شماره دربارهٔ محرمانگی که در قرارداد آمده است.

## ماده ۱۲ — محرمانگی
هر طرف اطلاعات طرف دیگر را محرمانه نگه می‌دارد.
";

    #[test]
    fn clauses_are_numbered_and_counted() {
        let audit = audit(CONTRACT);
        let numbers: Vec<&str> = audit.clauses.iter().map(|c| c.number.as_str()).collect();
        assert_eq!(numbers, vec!["۱", "۲", "۹", "۱۲"]);
        assert!(audit.clauses[2].title.contains("مدت اخطار"), "{:?}", audit.clauses[2]);
    }

    #[test]
    fn a_clause_without_a_number_is_reported() {
        let audit = audit(CONTRACT);
        assert_eq!(audit.unnumbered, 1, "{:?}", audit.unnumbered_samples);
        assert!(audit.unnumbered_samples[0].starts_with("بند بدون شماره"));
    }

    #[test]
    fn missing_standard_clauses_are_named() {
        let audit = audit(CONTRACT);
        let labels: Vec<&str> = audit.missing.iter().map(|item| item.label_en).collect();
        assert!(labels.contains(&"limitation of liability"), "{labels:?}");
        assert!(labels.contains(&"termination"), "{labels:?}");
        // Present in the text: parties, subject, term, confidentiality.
        assert!(!labels.contains(&"parties"), "{labels:?}");
        assert!(!labels.contains(&"confidentiality"), "{labels:?}");
    }

    #[test]
    fn facts_carry_their_clause() {
        let audit = audit(CONTRACT);
        let date = audit
            .facts
            .iter()
            .find(|fact| fact.kind == "date")
            .expect("a date");
        assert!(date.value.starts_with("1403/05/12"), "{:?}", date.value);
        assert_eq!(date.clause, "ماده ۹");
        let amount = audit
            .facts
            .iter()
            .find(|fact| fact.kind == "amount")
            .expect("an amount");
        assert!(amount.value.contains("ریال"), "{:?}", amount.value);
    }

    #[test]
    fn a_diff_matches_clauses_by_number_not_position() {
        let before = "ماده ۱ — طرفین\nشرکت الف و شرکت ب.\nماده ۲ — مدت\nیک سال.\nماده ۳ — محرمانگی\nمحرمانه است.";
        let after = "ماده ۱ — طرفین\nشرکت الف و شرکت ج.\nماده ۲ — مدت\nیک سال.\nماده ۴ — فسخ\nبا اخطار سی روزه.";
        let result = diff(before, after);
        assert_eq!(result.unchanged, 1, "{:?}", result.changed);
        assert_eq!(result.changed.len(), 1);
        assert_eq!(result.changed[0].number, "۱");
        assert!(result.changed[0].before.contains("شرکت ب"));
        assert!(result.changed[0].after.contains("شرکت ج"));
        assert_eq!(result.removed.len(), 1);
        assert_eq!(result.removed[0].number, "۳");
        assert_eq!(result.added.len(), 1);
        assert_eq!(result.added[0].number, "۴");
    }

    #[test]
    fn persian_and_ascii_clause_numbers_are_the_same_clause() {
        let result = diff("ماده ۹ — مدت\nسی روز.", "ماده 9 — مدت\nسی روز.");
        assert!(result.is_empty(), "{:?}", result.changed);
        assert_eq!(result.unchanged, 1);
    }

    #[test]
    fn a_rewritten_clause_reports_its_similarity() {
        let result = diff(
            "بند ۲ — پرداخت\nمبلغ در سه قسط ماهانه پرداخت می‌شود.",
            "بند ۲ — پرداخت\nمبلغ در دو قسط ماهانه پرداخت می‌شود.",
        );
        assert_eq!(result.changed.len(), 1);
        let similarity = result.changed[0].similarity;
        assert!(similarity > 40 && similarity < 100, "{similarity}");
        let json = result.to_json();
        assert_eq!(json.get_str("summary"), "0 +, 0 -, 1 ~");
    }

    #[test]
    fn a_numbered_clause_at_the_start_of_a_paragraph_is_not_unnumbered() {
        let text = "ماده ۱ — طرفین\nاین قرارداد میان شرکت نمونه و شرکت آزمون منعقد شده است.\n\nماده ۲ — موضوع\nموضوع قرارداد ارائهٔ خدمات است.";
        let audit = audit(text);
        assert_eq!(audit.unnumbered, 0, "{:?}", audit.unnumbered_samples);
        assert_eq!(audit.clauses.len(), 2);
    }

    #[test]
    fn an_empty_document_produces_no_claims() {
        let audit = audit("   ");
        assert_eq!(audit.clauses.len(), 0);
        assert_eq!(audit.unnumbered, 0);
        assert!(audit.context_block().is_empty());
    }

    #[test]
    fn the_context_block_warns_about_absent_clauses() {
        let block = audit(CONTRACT).context_block();
        assert!(block.contains("limitation of liability"), "{block}");
        assert!(block.contains("unnumbered clause-like paragraphs: 1"), "{block}");
    }
}
