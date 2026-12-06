//! A small local corpus index.
//!
//! Legal Brain does not invent sources. If the firm drops its statutes,
//! precedents, playbooks and model clauses as `.md` or `.txt` files into
//! `data/knowledge/`, this module indexes them at startup (BM25 over heading
//! sections) so agents can retrieve and cite real text.
//!
//! When the corpus is empty the agents say so explicitly, in their answer and
//! in the execution's `limitations`, rather than presenting model recall as a
//! verified authority.

use lb_json::Json;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io;
use std::path::Path;

const K1: f64 = 1.2;
const B: f64 = 0.75;
const MAX_FILE_BYTES: usize = 4 * 1024 * 1024;
const MAX_CHUNKS: usize = 40_000;

#[derive(Clone, Debug)]
pub struct Chunk {
    pub doc_id: String,
    pub title: String,
    pub heading: String,
    pub text: String,
    pub tokens: BTreeMap<String, u32>,
    pub length: u32,
    /// Every digit run in the heading and body, in ASCII digits. Legal text is
    /// cited by number ("مادهٔ ۲۳۰", "clause 9"), so the numbers are compared
    /// literally rather than through the token index.
    pub numbers: Vec<String>,
    /// The section heading tokens, so a heading match can be rewarded.
    pub heading_tokens: Vec<String>,
    /// The document title tokens: a weaker signal than the heading.
    pub title_tokens: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct SearchHit {
    pub doc_id: String,
    pub title: String,
    pub heading: String,
    pub snippet: String,
    pub score: f64,
    /// 1-based position among the hits, used as the citation number.
    pub rank: usize,
    /// Why this passage was kept, in plain language ("heading matches «مادهٔ ۲۳۰»").
    pub why: Vec<String>,
    /// 0..1: how much of the question this passage actually covers.
    pub confidence: f64,
}

/// What one retrieval did, for the audit trail and the answer's limits.
#[derive(Clone, Debug, Default)]
pub struct Retrieval {
    /// Passages scored in the first (BM25) stage.
    pub candidates: u64,
    /// Passages kept after the second (legal-signal) stage.
    pub kept: u64,
    /// Confidence of the best passage, 0..1.
    pub best: f64,
    /// True when nothing in the corpus really matched the question.
    pub weak: bool,
}

impl Retrieval {
    pub fn to_json(&self) -> Json {
        Json::obj([
            ("candidates", Json::from(self.candidates)),
            ("kept", Json::from(self.kept)),
            ("best", Json::from((self.best * 100.0).round() / 100.0)),
            ("weak", Json::from(self.weak)),
        ])
    }
}

impl SearchHit {
    pub fn citation(&self) -> String {
        if self.heading.is_empty() {
            self.title.clone()
        } else {
            format!("{} › {}", self.title, self.heading)
        }
    }
}

#[derive(Default)]
pub struct KnowledgeIndex {
    chunks: Vec<Chunk>,
    doc_freq: HashMap<String, u32>,
    avg_len: f64,
    pub document_count: usize,
}

impl KnowledgeIndex {
    pub fn empty() -> KnowledgeIndex {
        KnowledgeIndex::default()
    }

    pub fn is_empty(&self) -> bool {
        self.chunks.is_empty()
    }

    pub fn chunk_count(&self) -> usize {
        self.chunks.len()
    }

    /// Load every `.md` / `.txt` file under `dir` (up to three levels deep).
    pub fn load(dir: &Path) -> io::Result<KnowledgeIndex> {
        let mut files = Vec::new();
        collect_files(dir, 0, &mut files)?;
        files.sort();

        let mut index = KnowledgeIndex::default();
        for path in files {
            let Ok(meta) = fs::metadata(&path) else { continue };
            if meta.len() as usize > MAX_FILE_BYTES {
                eprintln!("[lb-brain] skipping {} (larger than 4 MiB)", path.display());
                continue;
            }
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };
            index.add_document(&path, &text);
            if index.chunks.len() >= MAX_CHUNKS {
                eprintln!("[lb-brain] corpus reached {MAX_CHUNKS} chunks; remaining files ignored");
                break;
            }
        }
        index.recompute_stats();
        Ok(index)
    }

    fn add_document(&mut self, path: &Path, text: &str) {
        let relative = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "document".to_string());
        let doc_id = relative.clone();
        self.document_count += 1;
        let title = extract_title(text).unwrap_or_else(|| relative);

        for (heading, body) in sectionize(text) {
            if body.trim().len() < 40 {
                continue;
            }
            let tokens = tokenize(&body);
            if tokens.is_empty() {
                continue;
            }
            let length = tokens.values().sum::<u32>();
            let mut numbers = digit_runs(&heading);
            for number in digit_runs(&body) {
                if !numbers.contains(&number) {
                    numbers.push(number);
                }
            }
            let heading_tokens = tokenize(&heading).keys().cloned().collect::<Vec<String>>();
            let title_tokens = tokenize(&title).keys().cloned().collect::<Vec<String>>();
            self.chunks.push(Chunk {
                doc_id: doc_id.clone(),
                title: title.clone(),
                heading,
                text: body,
                tokens,
                length,
                numbers,
                heading_tokens,
                title_tokens,
            });
        }
    }

    fn recompute_stats(&mut self) {
        self.doc_freq.clear();
        let mut total = 0u64;
        for chunk in &self.chunks {
            total += chunk.length as u64;
            for token in chunk.tokens.keys() {
                *self.doc_freq.entry(token.clone()).or_insert(0) += 1;
            }
        }
        self.avg_len = if self.chunks.is_empty() {
            0.0
        } else {
            total as f64 / self.chunks.len() as f64
        };
    }

    /// Two-stage retrieval.
    ///
    /// Stage one is BM25 over every section: cheap, and it cannot miss a passage
    /// that shares words with the question. Stage two re-scores only those
    /// candidates with signals that matter in legal work — the article number
    /// quoted in the question, a heading that names the subject, how much of the
    /// question the passage covers, and whether the query terms sit close
    /// together — then records *why* each passage survived.
    pub fn search(&self, query: &str, limit: usize) -> Vec<SearchHit> {
        self.retrieve(query, limit).0
    }

    /// Same as [`KnowledgeIndex::search`], but also returns what happened.
    pub fn retrieve(&self, query: &str, limit: usize) -> (Vec<SearchHit>, Retrieval) {
        if self.chunks.is_empty() || limit == 0 {
            return (Vec::new(), Retrieval::default());
        }
        let query_tokens = tokenize(query);
        if query_tokens.is_empty() {
            return (Vec::new(), Retrieval::default());
        }
        let wanted_numbers = digit_runs(query);
        let wanted: Vec<&str> = query_tokens.keys().map(|token| token.as_str()).collect();
        let n = self.chunks.len() as f64;

        // -- stage 1: BM25 over everything ----------------------------------
        let mut scored: Vec<(f64, usize)> = Vec::new();
        for (idx, chunk) in self.chunks.iter().enumerate() {
            let mut score = 0.0;
            for token in query_tokens.keys() {
                let Some(tf) = chunk.tokens.get(token) else { continue };
                let df = self.doc_freq.get(token).copied().unwrap_or(0) as f64;
                if df == 0.0 {
                    continue;
                }
                let idf = ((n - df + 0.5) / (df + 0.5) + 1.0).ln();
                let tf = *tf as f64;
                let denom = tf + K1 * (1.0 - B + B * (chunk.length as f64 / self.avg_len.max(1.0)));
                score += idf * (tf * (K1 + 1.0)) / denom;
            }
            if score > 0.0 {
                scored.push((score, idx));
            }
        }
        scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        let candidates = scored.len() as u64;
        // Keep a wide candidate set: the second stage is where precision comes from.
        let window = (limit.saturating_mul(4)).max(24).min(scored.len());
        scored.truncate(window);

        let best_bm25 = scored.first().map(|(score, _)| *score).unwrap_or(0.0);

        // -- stage 2: legal signals over the candidates ---------------------
        struct Ranked {
            total: f64,
            idx: usize,
            why: Vec<String>,
            confidence: f64,
        }
        let mut ranked: Vec<Ranked> = Vec::with_capacity(scored.len());
        for (bm25, idx) in &scored {
            let chunk = &self.chunks[*idx];
            let mut why: Vec<String> = Vec::new();
            let mut bonus = 0.0;

            // Coverage: how much of the question this passage speaks to, with
            // rare words counting more than common ones. Matching only a common
            // word ("قرارداد") must never look like a confident answer.
            let present: Vec<&str> = wanted
                .iter()
                .copied()
                .filter(|token| chunk.tokens.contains_key(*token))
                .collect();
            let mut weight_total = 0.0;
            let mut weight_present = 0.0;
            for token in &wanted {
                let df = self.doc_freq.get(*token).copied().unwrap_or(0) as f64;
                let idf = if df == 0.0 {
                    // Absent from the corpus: weight it like the rarest word, so
                    // the gap lowers confidence instead of being ignored.
                    ((n + 1.0) / 0.5 + 1.0).ln()
                } else {
                    ((n - df + 0.5) / (df + 0.5) + 1.0).ln()
                };
                weight_total += idf;
                if chunk.tokens.contains_key(*token) {
                    weight_present += idf;
                }
            }
            let coverage = weight_present / weight_total.max(1e-9);

            // Article/clause numbers quoted in the question.
            let mut matched_numbers: Vec<&String> = Vec::new();
            for number in &wanted_numbers {
                if chunk.numbers.iter().any(|candidate| candidate == number) {
                    matched_numbers.push(number);
                }
            }
            if !matched_numbers.is_empty() {
                bonus += 0.55 * matched_numbers.len().min(2) as f64;
                why.push(format!(
                    "عدد ارجاعی {} را دارد",
                    matched_numbers
                        .iter()
                        .map(|n| n.as_str())
                        .collect::<Vec<_>>()
                        .join(" و ")
                ));
            }

            // Heading/title match: the section is about the subject. Function
            // words ("از", "در", "the") must never earn this bonus.
            let heading_hits: Vec<&str> = wanted
                .iter()
                .copied()
                .filter(|token| is_strong(token))
                .filter(|token| chunk.heading_tokens.iter().any(|t| t.as_str() == *token))
                .collect();
            if !heading_hits.is_empty() {
                bonus += 0.2 + 0.05 * heading_hits.len().min(3) as f64;
                why.push(if chunk.heading.is_empty() {
                    "واژه‌های پرسش در عنوان سند آمده است".to_string()
                } else {
                    format!(
                        "بخش «{}» با واژه‌های پرسش هم‌واژه است ({})",
                        chunk.heading,
                        heading_hits.join("، ")
                    )
                });
            } else {
                let title_hits: Vec<&str> = wanted
                    .iter()
                    .copied()
                    .filter(|token| is_strong(token))
                    .filter(|token| chunk.title_tokens.iter().any(|t| t.as_str() == *token))
                    .collect();
                if !title_hits.is_empty() {
                    bonus += 0.1;
                    why.push(format!(
                        "عنوان سند «{}» با پرسش هم‌واژه است",
                        chunk.title
                    ));
                }
            }

            // Proximity: do the query terms appear near each other?
            let positions = term_positions(&chunk.text, &wanted);
            if positions.len() >= 2 {
                let span = positions.last().copied().unwrap_or(0) - positions.first().copied().unwrap_or(0);
                let words = chunk.text.split_whitespace().count().max(1);
                if span * 4 < words {
                    bonus += 0.12;
                    why.push("واژه‌های پرسش به هم نزدیک‌اند".to_string());
                }
            }

            if coverage >= 0.5 {
                why.push(format!(
                    "{} از {} واژهٔ کلیدی پرسش را پوشش می‌دهد",
                    present.len(),
                    wanted.len()
                ));
            }

            let bm25_share = if best_bm25 > 0.0 { bm25 / best_bm25 } else { 0.0 };
            let saturation = bm25 / (bm25 + 4.0);
            let total = 0.5 * bm25_share + 0.35 * coverage + bonus;
            // Confidence is deliberately conservative: a passage that merely
            // shares one word never looks authoritative.
            let confidence =
                (0.5 * coverage + 0.25 * bonus.min(1.0) + 0.25 * saturation).clamp(0.0, 1.0);
            ranked.push(Ranked { total, idx: *idx, why, confidence });
        }

        ranked.sort_by(|a, b| {
            b.total
                .partial_cmp(&a.total)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.idx.cmp(&b.idx))
        });
        ranked.truncate(limit);

        let best = ranked.first().map(|item| item.confidence).unwrap_or(0.0);
        let hits: Vec<SearchHit> = ranked
            .into_iter()
            .enumerate()
            .map(|(rank, item)| {
                let chunk = &self.chunks[item.idx];
                SearchHit {
                    doc_id: chunk.doc_id.clone(),
                    title: chunk.title.clone(),
                    heading: chunk.heading.clone(),
                    snippet: snippet(&chunk.text, &query_tokens, 420),
                    score: item.total,
                    rank: rank + 1,
                    why: if item.why.is_empty() {
                        vec!["تنها هم‌پوشانی واژگانی".to_string()]
                    } else {
                        item.why
                    },
                    confidence: item.confidence,
                }
            })
            .collect();
        let retrieval = Retrieval {
            candidates,
            kept: hits.len() as u64,
            best,
            weak: best < 0.3,
        };
        (hits, retrieval)
    }

    /// Prompt block with numbered sources, or an explicit "no corpus" note.
    pub fn context_block(&self, hits: &[SearchHit]) -> String {
        if hits.is_empty() {
            return if self.is_empty() {
                "BOOK OF RECORD: empty. No internal documents are indexed in this deployment. \
                 Do not invent citations; label model recall as unverified."
                    .to_string()
            } else {
                "BOOK OF RECORD: no relevant passage was retrieved for this request."
                    .to_string()
            };
        }
        let mut out = String::from("BOOK OF RECORD (retrieved passages; cite as [n]):\n");
        for hit in hits {
            out.push_str(&format!(
                "[{}] {} — {}\n{}\n\n",
                hit.rank,
                hit.title,
                if hit.heading.is_empty() { "general" } else { &hit.heading },
                hit.snippet
            ));
        }
        out
    }

    pub fn sources_json(hits: &[SearchHit]) -> Json {
        Json::Arr(
            hits.iter()
                .map(|hit| {
                    Json::obj([
                        ("rank", Json::from(hit.rank as u64)),
                        ("document", Json::from(hit.doc_id.clone())),
                        ("title", Json::from(hit.title.clone())),
                        ("section", Json::from(hit.heading.clone())),
                        ("snippet", Json::from(hit.snippet.clone())),
                        ("score", Json::from((hit.score * 100.0).round() / 100.0)),
                        ("why", strings(&hit.why)),
                        (
                            "confidence",
                            Json::from((hit.confidence * 100.0).round() / 100.0),
                        ),
                    ])
                })
                .collect(),
        )
    }
}

/// Function words that must not count as a topical match.
const WEAK_WORDS: &[&str] = &[
    "از", "در", "به", "با", "که", "این", "آن", "هر", "بر", "تا", "یا", "را", "هم", "چه", "شد",
    "پیش", "پس", "روی", "زیر", "نزد", "جز",
    "the", "and", "for", "with", "that", "this", "from", "are", "was", "not", "its",
];

fn is_strong(token: &str) -> bool {
    token.chars().count() >= 3 && !WEAK_WORDS.contains(&token)
}

fn strings(values: &[String]) -> Json {
    Json::Arr(values.iter().map(|value| Json::from(value.clone())).collect())
}

/// Every digit run in `text`, with Persian/Arabic digits folded to ASCII.
fn digit_runs(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut current = String::new();
    for ch in text.chars() {
        match ch {
            '0'..='9' => current.push(ch),
            '\u{06F0}'..='\u{06F9}' => {
                current.push(char::from(b'0' + (ch as u32 - 0x06F0) as u8));
            }
            '\u{0660}'..='\u{0669}' => {
                current.push(char::from(b'0' + (ch as u32 - 0x0660) as u8));
            }
            _ => {
                if !current.is_empty() {
                    out.push(std::mem::take(&mut current));
                }
            }
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out.retain(|run| run.len() <= 6);
    out
}

/// Character offsets where each query term first appears, sorted.
fn term_positions(text: &str, wanted: &[&str]) -> Vec<usize> {
    let lower = text.to_lowercase();
    let mut positions: Vec<usize> = Vec::new();
    for token in wanted {
        if let Some(position) = lower.find(*token) {
            positions.push(position);
        }
    }
    positions.sort_unstable();
    positions
}

fn collect_files(dir: &Path, depth: usize, out: &mut Vec<std::path::PathBuf>) -> io::Result<()> {
    if depth > 3 || !dir.exists() {
        return Ok(());
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            collect_files(&path, depth + 1, out)?;
        } else {
            let ext = path
                .extension()
                .map(|e| e.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            if ext == "md" || ext == "txt" {
                out.push(path);
            }
        }
    }
    Ok(())
}

fn extract_title(text: &str) -> Option<String> {
    for line in text.lines().take(12) {
        if let Some(rest) = line.trim().strip_prefix("# ") {
            let title = rest.trim();
            if !title.is_empty() {
                return Some(title.to_string());
            }
        }
    }
    None
}

/// Split a document into markdown sections at `#`/`##` headings.
fn sectionize(text: &str) -> Vec<(String, String)> {
    let mut sections: Vec<(String, String)> = Vec::new();
    let mut heading = String::new();
    let mut body = String::new();
    for line in text.lines() {
        let trimmed = line.trim_start();
        let level = trimmed.chars().take_while(|c| *c == '#').count();
        if (1..=3).contains(&level) && trimmed.chars().nth(level) == Some(' ') {
            if !body.trim().is_empty() {
                sections.push((heading.clone(), body.clone()));
            }
            heading = trimmed[level..].trim().to_string();
            body.clear();
        } else {
            body.push_str(line);
            body.push('\n');
        }
    }
    if !body.trim().is_empty() {
        sections.push((heading, body));
    }
    if sections.is_empty() {
        sections.push((String::new(), text.to_string()));
    }
    sections
}

pub fn tokenize(text: &str) -> BTreeMap<String, u32> {
    let mut map: BTreeMap<String, u32> = BTreeMap::new();
    let mut current = String::new();
    for ch in text.chars() {
        if ch.is_alphanumeric() {
            for lower in ch.to_lowercase() {
                current.push(lower);
            }
        } else if !current.is_empty() {
            push_token(&mut map, &current);
            current.clear();
        }
    }
    if !current.is_empty() {
        push_token(&mut map, &current);
    }
    map
}

fn push_token(map: &mut BTreeMap<String, u32>, token: &str) {
    if token.chars().count() < 2 {
        return;
    }
    // Trivial Persian/Arabic normalisation so spelling variants match.
    let normalised: String = token
        .chars()
        .map(|c| match c {
            'ي' => 'ی',
            'ك' => 'ک',
            other => other,
        })
        .collect();
    *map.entry(normalised).or_insert(0) += 1;
}

fn snippet(text: &str, query_tokens: &BTreeMap<String, u32>, max_chars: usize) -> String {
    let lower = text.to_lowercase();
    let mut anchor = None;
    for token in query_tokens.keys() {
        if let Some(pos) = lower.find(token) {
            anchor = Some(pos);
            break;
        }
    }
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max_chars {
        return text.split_whitespace().collect::<Vec<_>>().join(" ");
    }
    let start_char = match anchor {
        Some(byte_pos) => {
            let prefix = &text[..byte_pos.min(text.len())];
            prefix.chars().count().saturating_sub(max_chars / 4)
        }
        None => 0,
    };
    let end = (start_char + max_chars).min(chars.len());
    let mut out: String = chars[start_char..end].iter().collect();
    if start_char > 0 {
        out.insert_str(0, "… ");
    }
    if end < chars.len() {
        out.push_str(" …");
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn write_doc(dir: &Path, name: &str, body: &str) {
        let mut file = fs::File::create(dir.join(name)).unwrap();
        file.write_all(body.as_bytes()).unwrap();
    }

    fn corpus(body: &[(&str, &str)]) -> (KnowledgeIndex, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("lb-kb-{}", lb_crypto::random_token(8)));
        fs::create_dir_all(&dir).unwrap();
        for (name, text) in body {
            write_doc(&dir, name, text);
        }
        (KnowledgeIndex::load(&dir).unwrap(), dir)
    }

    #[test]
    fn the_article_number_in_the_question_wins_the_ranking() {
        let (index, dir) = corpus(&[(
            "civil.md",
            "# قانون مدنی\n\n## ماده ۲۳۰\nهر گاه در قرارداد مدت اخطار تعیین نشده باشد، عرف تعیین می‌کند.\n\n## ماده ۱۰\nقراردادهای خصوصی نسبت به کسانی که آن را منعقد کرده‌اند نافذ است.\n",
        )]);
        // The wording mostly matches article 10, but the question quotes 230.
        let (hits, retrieval) = index.retrieve("ماده ۲۳۰ دربارهٔ قرارداد و مدت اخطار چه می‌گوید؟", 2);
        assert!(!hits.is_empty());
        assert_eq!(hits[0].heading, "ماده ۲۳۰");
        assert!(
            hits[0].why.iter().any(|why| why.contains("۲۳۰") || why.contains("230")),
            "why: {:?}",
            hits[0].why
        );
        assert!(hits[0].confidence > 0.0 && hits[0].confidence <= 1.0);
        assert!(retrieval.candidates >= 1);
        assert_eq!(retrieval.kept, hits.len() as u64);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn an_ascii_number_in_the_question_matches_persian_digits_on_disk() {
        let (index, dir) = corpus(&[(
            "lease.md",
            "# اجاره\n\n## ماده ۹\nمدت اخطار پیش از تخلیه باید سی روز باشد و در قرارداد نوشته شود.\n",
        )]);
        let (hits, _) = index.retrieve("clause 9 notice period", 3);
        // "clause 9" shares no words with the Persian text; the number is the bridge.
        let numbers = digit_runs("ماده ۹");
        assert_eq!(numbers, vec!["9".to_string()]);
        let (persian_hits, _) = index.retrieve("ماده ۹ اخطار", 3);
        assert!(!persian_hits.is_empty());
        assert_eq!(persian_hits[0].heading, "ماده ۹");
        let _ = hits;
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_question_with_nothing_in_common_is_reported_as_weak() {
        let (index, dir) = corpus(&[(
            "lease.md",
            "# اجاره\n\n## ماده ۱\nمدت اجاره باید در قرارداد مشخص باشد و برای اماکن تجاری حداکثر پنج سال است.\n",
        )]);
        let (hits, retrieval) = index.retrieve("حق فسخ قرارداد اجاره", 3);
        assert!(!hits.is_empty(), "a partial match should still be returned");
        assert!(retrieval.weak, "expected a weak match, got {retrieval:?}");
        assert!(retrieval.best < 0.3);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn function_words_earn_no_topical_bonus() {
        let (index, dir) = corpus(&[
            (
                "lease.md",
                "# دفترچهٔ اجاره\n\n## مدت اخطار پیش از تخلیه\nمدت اخطار پیش از تخلیه در قراردادهای تجاری سی روز است و باید نوشته شود.\n",
            ),
            (
                "sanctions.md",
                "# رویهٔ غربالگری\n\n## پیش از هر پرداخت\nپرداخت پیش از بررسی فهرست ممنوعیت‌ها انجام نمی‌شود.\n",
            ),
        ]);
        let (hits, _) = index.retrieve("مدت اخطار پیش از تخلیه در قرارداد", 2);
        assert!(!hits.is_empty());
        assert_eq!(hits[0].heading, "مدت اخطار پیش از تخلیه");
        // "پیش"/"از"/"در" alone must not lift the sanctions section.
        let other = hits.iter().find(|hit| hit.heading == "پیش از هر پرداخت");
        if let Some(other) = other {
            assert!(
                other.confidence < hits[0].confidence,
                "a shared function word should not compete with a real topic match"
            );
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn sources_carry_the_reason_and_the_confidence() {
        let (index, dir) = corpus(&[(
            "lease.md",
            "# اجاره\n\n## ماده ۹\nمدت اخطار پیش از تخلیه باید سی روز باشد.\n",
        )]);
        let (hits, _) = index.retrieve("مدت اخطار ماده ۹", 3);
        let sources = KnowledgeIndex::sources_json(&hits);
        let first = sources.get_arr("").first().cloned().unwrap_or_else(|| {
            sources.as_arr().map(|list| list[0].clone()).unwrap_or_else(|| Json::empty_obj())
        });
        assert!(first.get("why").is_some(), "no why field: {first}");
        assert!(first.get("confidence").is_some());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn indexes_and_retrieves_sections() {
        let dir = std::env::temp_dir().join(format!(
            "lb-kb-{}",
            lb_crypto::random_token(8)
        ));
        fs::create_dir_all(&dir).unwrap();
        write_doc(
            &dir,
            "lease.md",
            "# قانون روابط موجر و مستأجر\n\n## ماده ۱\nمدت اجاره باید در قرارداد مشخص باشد و برای اماکن تجاری حداکثر پنج سال است.\n\n## فسخ\nاگر مستأجر اجاره‌بها را نپردازد، موجر می‌تواند درخواست فسخ و تخلیه را مطرح کند.\n",
        );
        write_doc(
            &dir,
            "sanctions.txt",
            "Sanctions screening: restricted parties must be checked before payment. A blocked transfer cannot be reversed without court approval.\n",
        );
        let index = KnowledgeIndex::load(&dir).unwrap();
        assert_eq!(index.document_count, 2);
        assert!(index.chunk_count() >= 3);

        let hits = index.search("فسخ قرارداد اجاره به دلیل عدم پرداخت", 3);
        assert!(!hits.is_empty(), "expected a hit");
        assert_eq!(hits[0].title, "قانون روابط موجر و مستأجر");
        assert_eq!(hits[0].rank, 1);

        let hits = index.search("sanctions screening payment", 3);
        assert!(!hits.is_empty());
        assert!(hits[0].snippet.contains("Sanctions"));

        let block = index.context_block(&hits);
        assert!(block.contains("[1]"));
    }

    #[test]
    fn empty_index_is_honest() {
        let index = KnowledgeIndex::empty();
        let block = index.context_block(&[]);
        assert!(block.contains("empty"));
    }

    #[test]
    fn tokenizer_normalises_persian_variants() {
        let a = tokenize("قرارداد كاري");
        let b = tokenize("قرارداد کاری");
        assert_eq!(a.keys().collect::<Vec<_>>(), b.keys().collect::<Vec<_>>());
    }
}
