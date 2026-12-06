//! The publisher — the last stage of the Final Orchestrator.
//!
//! A legal department does not read answers in a chat window; it files them. So
//! the last thing the engine does is turn the executive memo into a document:
//!
//! * **`.docx`** — a real Word file, written here with no third-party crate:
//!   a ZIP container (stored entries, CRC-32) holding the WordprocessingML
//!   parts. Persian paragraphs are marked right-to-left (`w:bidi`, `w:rtl`,
//!   `w:jc="right"`), English paragraphs stay left-to-right, so one bilingual
//!   memo reads correctly in both directions.
//! * **Track changes** — a redline is not a paragraph of prose. The contract
//!   branch writes CriticMarkup (`{+new+}` / `{-old-}`), and the publisher turns
//!   those spans into real `w:ins` / `w:del` runs, so the counterparty (and the
//!   lawyer's own review) sees the change as a change.
//! * **`.pdf`** — produced by converting the same `.docx` with LibreOffice when
//!   the server has it. Persian in a PDF needs a shaping engine and an embedded
//!   font; inventing one here would produce disconnected letters, so the engine
//!   refuses instead of shipping a broken file and says what to install.
//!
//! Everything is deterministic and offline: no model call, no network.

use lb_json::Json;

/// One paragraph of the memo, with the direction it has to be read in.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    /// `title`, `heading`, `para`, `bullet` or `note`.
    pub kind: &'static str,
    /// The text, without list markers or CriticMarkup for plain blocks.
    pub text: String,
    /// Right-to-left when the paragraph is Persian/Arabic script.
    pub rtl: bool,
}

/// The document the publisher writes: a title, the audit lines beside it, the
/// body, and the provenance table that must travel with the memo.
#[derive(Clone, Debug, Default)]
pub struct Memo {
    pub title: String,
    pub subtitle: String,
    pub meta: Vec<(String, String)>,
    pub blocks: Vec<Block>,
    /// `[n] title › heading — quote` lines appended as the source register.
    pub sources: Vec<String>,
    /// Limitations and notices the reader must see before acting.
    pub caveats: Vec<String>,
}

fn is_rtl_char(c: char) -> bool {
    matches!(c as u32,
        0x0600..=0x06FF | 0x0750..=0x077F | 0x08A0..=0x08FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF)
}

/// True when the text has more Persian/Arabic letters than Latin ones, or an
/// explicit right-to-left mark.
pub fn is_rtl_text(text: &str) -> bool {
    let mut rtl = 0usize;
    let mut ltr = 0usize;
    for c in text.chars() {
        if is_rtl_char(c) {
            rtl += 1;
        } else if c.is_ascii_alphabetic() {
            ltr += 1;
        }
    }
    if rtl == 0 {
        return false;
    }
    rtl >= ltr / 2 || rtl >= 8
}

fn xml_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            // Control characters are illegal in XML 1.0 and would make Word
            // refuse the file.
            c if (c as u32) < 0x20 && c != '\t' => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// Split one line into inline segments: plain text, a tracked insertion and a
/// tracked deletion. `{+new+}` and `{-old-}` are the CriticMarkup the contract
/// branch writes; anything else is plain.
fn inline_segments(line: &str) -> Vec<(char, String)> {
    let mut out: Vec<(char, String)> = Vec::new();
    let mut buf = String::new();
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '{' {
            let mut clone = chars.clone();
            let mark = match (clone.next(), clone.next()) {
                (Some('+'), Some(_)) => Some('+'),
                (Some('-'), Some(_)) => Some('-'),
                _ => None,
            };
            if let Some(mark) = mark {
                // Consume "{+" or "{-".
                chars.next();
                let mut body = String::new();
                let mut closed = false;
                while let Some(n) = chars.next() {
                    if n == '}' && body.ends_with(mark) {
                        body.pop();
                        closed = true;
                        break;
                    }
                    body.push(n);
                }
                if closed && !body.contains('{') {
                    if !buf.is_empty() {
                        out.push((' ', std::mem::take(&mut buf)));
                    }
                    out.push((mark, body));
                    continue;
                }
                // Not a well-formed span: put the text back and keep reading.
                buf.push('{');
                buf.push_str(&body);
                buf.push('}');
                continue;
            }
        }
        buf.push(c);
    }
    if !buf.is_empty() {
        out.push((' ', buf));
    }
    out
}

/// The visible text of a line: markup removed, so headings and subtitles never
/// carry raw CriticMarkup.
pub fn plain(text: &str) -> String {
    inline_segments(text)
        .into_iter()
        .map(|(_, piece)| piece)
        .collect::<Vec<_>>()
        .join("")
        .trim()
        .to_string()
}

/// Turn an answer's markdown into blocks, with the direction of each paragraph
/// decided by its own script rather than by the document default.
pub fn blocks_from_markdown(markdown: &str) -> Vec<Block> {
    let mut blocks: Vec<Block> = Vec::new();
    for raw in markdown.replace("\r\n", "\n").split('\n') {
        let line = raw.trim_end();
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("### ") {
            blocks.push(Block { kind: "heading", text: plain(rest), rtl: is_rtl_text(rest) });
        } else if let Some(rest) = trimmed.strip_prefix("## ") {
            blocks.push(Block { kind: "heading", text: plain(rest), rtl: is_rtl_text(rest) });
        } else if let Some(rest) = trimmed.strip_prefix("# ") {
            blocks.push(Block { kind: "heading", text: plain(rest), rtl: is_rtl_text(rest) });
        } else if trimmed == "---" || trimmed == "***" {
            blocks.push(Block { kind: "note", text: String::new(), rtl: false });
        } else if let Some(rest) = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* ")) {
            blocks.push(Block { kind: "bullet", text: rest.trim().to_string(), rtl: is_rtl_text(rest) });
        } else if let Some(rest) = trimmed.strip_prefix("> ") {
            blocks.push(Block { kind: "note", text: rest.trim().to_string(), rtl: is_rtl_text(rest) });
        } else {
            // Keep the CriticMarkup: the docx writer turns it into tracked
            // changes instead of dropping it.
            let plain_text = plain(trimmed);
            blocks.push(Block {
                kind: "para",
                text: trimmed.to_string(),
                rtl: is_rtl_text(&plain_text),
            });
        }
    }
    blocks
}

/// Build the memo the publisher writes. `sources` are the retrieved passages in
/// their `[n] …` form, `caveats` the limits the Final Orchestrator recorded.
pub fn memo(
    title: &str,
    subtitle: &str,
    answer: &str,
    meta: &[(String, String)],
    sources: &[String],
    caveats: &[String],
) -> Memo {
    Memo {
        title: title.to_string(),
        subtitle: subtitle.to_string(),
        meta: meta.to_vec(),
        blocks: blocks_from_markdown(answer),
        sources: sources.to_vec(),
        caveats: caveats.to_vec(),
    }
}

// --------------------------------------------------------------------- zip

fn crc32(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (i, slot) in table.iter_mut().enumerate() {
        let mut value = i as u32;
        for _ in 0..8 {
            value = if value & 1 == 1 { 0xEDB8_8320 ^ (value >> 1) } else { value >> 1 };
        }
        *slot = value;
    }
    let mut crc = 0xFFFF_FFFFu32;
    for byte in data {
        crc = table[((crc ^ *byte as u32) & 0xFF) as usize] ^ (crc >> 8);
    }
    crc ^ 0xFFFF_FFFF
}

fn dos_time_nowish() -> (u16, u16) {
    // A fixed timestamp keeps the bytes of the same memo identical, which makes
    // the export diffable and the tests deterministic. 2024-01-01 00:00.
    let time = 0u16;
    let date = ((2024u16 - 1980) << 9) | (1 << 5) | 1;
    (time, date)
}

/// A ZIP archive of stored (uncompressed) entries. Word, LibreOffice and every
/// general-purpose unzip read it; compression would buy nothing for XML this
/// small and would need a deflate implementation.
pub fn zip_stored(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    let mut central: Vec<u8> = Vec::new();
    let (time, date) = dos_time_nowish();
    for (name, data) in entries {
        let offset = out.len() as u32;
        let crc = crc32(data);
        let size = data.len() as u32;
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0u16.to_le_bytes()); // flags
        out.extend_from_slice(&0u16.to_le_bytes()); // method: store
        out.extend_from_slice(&time.to_le_bytes());
        out.extend_from_slice(&date.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra length
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);

        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes()); // version made by
        central.extend_from_slice(&20u16.to_le_bytes()); // version needed
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&time.to_le_bytes());
        central.extend_from_slice(&date.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&(name.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes()); // extra
        central.extend_from_slice(&0u16.to_le_bytes()); // comment
        central.extend_from_slice(&0u16.to_le_bytes()); // disk
        central.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        central.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let central_offset = out.len() as u32;
    let central_size = central.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // this disk
    out.extend_from_slice(&0u16.to_le_bytes()); // disk with central
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&central_size.to_le_bytes());
    out.extend_from_slice(&central_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // comment length
    out
}

// -------------------------------------------------------------------- docx

fn run_props(rtl: bool, bold: bool) -> String {
    let mut props = String::from("<w:rPr><w:rFonts w:ascii=\"Calibri\" w:hAnsi=\"Calibri\" w:cs=\"Tahoma\"/>");
    if bold {
        props.push_str("<w:b/><w:bCs/>");
    }
    if rtl {
        props.push_str("<w:rtl/>");
    }
    props.push_str("</w:rPr>");
    props
}

fn para_props(rtl: bool, style: Option<&str>) -> String {
    let mut props = String::from("<w:pPr>");
    if let Some(style) = style {
        props.push_str(&format!("<w:pStyle w:val=\"{style}\"/>"));
    }
    if rtl {
        props.push_str("<w:bidi/>");
    }
    props.push_str(&format!(
        "<w:jc w:val=\"{}\"/></w:pPr>",
        if rtl { "right" } else { "left" }
    ));
    props
}

fn run(text: &str, rtl: bool, bold: bool) -> String {
    if text.is_empty() {
        return String::new();
    }
    format!(
        "<w:r>{props}<w:t xml:space=\"preserve\">{text}</w:t></w:r>",
        props = run_props(rtl, bold),
        text = xml_escape(text)
    )
}

#[allow(dead_code)]
fn unused(_: &str) {}

/// One paragraph, with CriticMarkup spans rendered as Word track changes.
fn paragraph(block: &Block, author: &str, date: &str, index: usize) -> String {
    let style = match block.kind {
        "title" => Some("Title"),
        "heading" => Some("Heading2"),
        "note" => Some("Quote"),
        _ => None,
    };
    let mut xml = String::from("<w:p>");
    xml.push_str(&para_props(block.rtl, style));
    if block.kind == "bullet" {
        xml.push_str(&run("• ", block.rtl, false));
    }
    let segments = inline_segments(&block.text);
    let mut revision = 0usize;
    for (mark, piece) in segments {
        match mark {
            '+' => {
                revision += 1;
                let id = index * 10 + revision;
                xml.push_str(&format!(
                    "<w:ins w:id=\"{id}\" w:author=\"{}\" w:date=\"{date}\">",
                    xml_escape(author)
                ));
                xml.push_str(&run(&piece, block.rtl, false));
                xml.push_str("</w:ins>");
            }
            '-' => {
                revision += 1;
                let id = index * 10 + revision;
                xml.push_str(&format!(
                    "<w:del w:id=\"{id}\" w:author=\"{}\" w:date=\"{date}\">",
                    xml_escape(author)
                ));
                xml.push_str(&format!(
                    "<w:r><w:rPr><w:strike/>{}<w:rFonts w:ascii=\"Calibri\" w:hAnsi=\"Calibri\" w:cs=\"Tahoma\"/></w:rPr><w:delText xml:space=\"preserve\">{}</w:delText></w:r>",
                    if block.rtl { "<w:rtl/>" } else { "" },
                    xml_escape(&piece)
                ));
                xml.push_str("</w:del>");
            }
            _ => xml.push_str(&run(&piece, block.rtl, block.kind == "heading")),
        }
    }
    xml.push_str("</w:p>");
    xml
}

fn document_xml(memo: &Memo) -> String {
    // Fixed date keeps the file byte-identical across runs.
    let date = "2024-01-01T00:00:00Z";
    let author = "Legal Brain";
    let rtl_title = is_rtl_text(&memo.title);
    let mut body = String::new();

    // Title and subtitle.
    body.push_str(&format!(
        "<w:p>{}<w:r>{}{}<w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>",
        para_props(rtl_title, Some("Title")),
        run_props(rtl_title, true),
        "",
        xml_escape(&memo.title)
    ));
    if !memo.subtitle.is_empty() {
        let rtl = is_rtl_text(&memo.subtitle);
        body.push_str(&format!(
            "<w:p>{}<w:r>{}{}<w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>",
            para_props(rtl, Some("Subtitle")),
            run_props(rtl, false),
            "",
            xml_escape(&memo.subtitle)
        ));
    }

    // Audit lines: who ran it, when, against which record.
    for (label, value) in &memo.meta {
        let text = format!("{label}: {value}");
        let rtl = is_rtl_text(&text);
        body.push_str(&format!(
            "<w:p>{}<w:r>{}{}<w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>",
            para_props(rtl, Some("Meta")),
            run_props(rtl, false),
            "",
            xml_escape(&text)
        ));
    }

    for (index, block) in memo.blocks.iter().enumerate() {
        body.push_str(&paragraph(block, author, date, index));
    }

    if !memo.caveats.is_empty() {
        let heading = if rtl_title { "محدودیت‌ها و هشدارها" } else { "Limitations" };
        body.push_str(&format!(
            "<w:p>{}<w:r>{}{}<w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>",
            para_props(rtl_title, Some("Heading2")),
            run_props(rtl_title, true),
            "",
            xml_escape(heading)
        ));
        for caveat in &memo.caveats {
            let rtl = is_rtl_text(caveat);
            body.push_str(&format!(
                "<w:p>{}<w:r>{}{}<w:t xml:space=\"preserve\">• {}</w:t></w:r></w:p>",
                para_props(rtl, Some("Quote")),
                run_props(rtl, false),
                "",
                xml_escape(caveat)
            ));
        }
    }

    if !memo.sources.is_empty() {
        let heading = if rtl_title { "منابع و استنادها" } else { "Sources" };
        body.push_str(&format!(
            "<w:p>{}<w:r>{}{}<w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>",
            para_props(rtl_title, Some("Heading2")),
            run_props(rtl_title, true),
            "",
            xml_escape(heading)
        ));
        for source in &memo.sources {
            let rtl = is_rtl_text(source);
            body.push_str(&format!(
                "<w:p>{}<w:r>{}{}<w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>",
                para_props(rtl, None),
                run_props(rtl, false),
                "",
                xml_escape(source)
            ));
        }
    }

    let section = format!(
        "<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/><w:pgMar w:top=\"1134\" w:right=\"1134\" w:bottom=\"1134\" w:left=\"1134\" w:header=\"708\" w:footer=\"708\" w:gutter=\"0\"/>{}</w:sectPr>",
        if rtl_title { "<w:bidi/>" } else { "" }
    );

    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body>{body}{section}</w:body></w:document>"
    )
}

fn styles_xml() -> String {
    let font = "<w:rFonts w:ascii=\"Calibri\" w:hAnsi=\"Calibri\" w:cs=\"Tahoma\"/>";
    let style = |id: &str, name: &str, size: u32, bold: bool, extra: &str| {
        format!(
            "<w:style w:type=\"paragraph\" w:styleId=\"{id}\"><w:name w:val=\"{name}\"/><w:basedOn w:val=\"Normal\"/><w:pPr>{extra}</w:pPr><w:rPr>{font}{}{}<w:sz w:val=\"{size}\"/><w:szCs w:val=\"{size}\"/></w:rPr></w:style>",
            if bold { "<w:b/><w:bCs/>" } else { "" },
            ""
        )
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:docDefaults><w:rPrDefault><w:rPr>{font}<w:sz w:val=\"22\"/><w:szCs w:val=\"22\"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after=\"120\" w:line=\"300\" w:lineRule=\"auto\"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/><w:qFormat/></w:style>{}<w:style w:type=\"paragraph\" w:styleId=\"Title\"><w:name w:val=\"Title\"/><w:basedOn w:val=\"Normal\"/><w:pPr><w:spacing w:after=\"240\"/></w:pPr><w:rPr>{font}<w:b/><w:bCs/><w:sz w:val=\"36\"/><w:szCs w:val=\"36\"/></w:rPr></w:style><w:style w:type=\"paragraph\" w:styleId=\"Subtitle\"><w:name w:val=\"Subtitle\"/><w:basedOn w:val=\"Normal\"/><w:rPr>{font}<w:color w:val=\"555555\"/><w:sz w:val=\"20\"/><w:szCs w:val=\"20\"/></w:rPr></w:style><w:style w:type=\"paragraph\" w:styleId=\"Meta\"><w:name w:val=\"Meta\"/><w:basedOn w:val=\"Normal\"/><w:rPr>{font}<w:color w:val=\"666666\"/><w:sz w:val=\"18\"/><w:szCs w:val=\"18\"/></w:rPr></w:style><w:style w:type=\"paragraph\" w:styleId=\"Quote\"><w:name w:val=\"Quote\"/><w:basedOn w:val=\"Normal\"/><w:pPr><w:ind w:left=\"567\" w:right=\"567\"/></w:pPr><w:rPr>{font}<w:i/><w:color w:val=\"444444\"/></w:rPr></w:style>",
        style("Heading2", "heading 2", 26, true, "<w:spacing w:before=\"240\" w:after=\"120\"/>"),
    )
}

fn core_xml(memo: &Memo) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:dcterms=\"http://purl.org/dc/terms/\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\"><dc:title>{}</dc:title><dc:creator>Legal Brain</dc:creator><cp:lastModifiedBy>Legal Brain</cp:lastModifiedBy><dcterms:created xsi:type=\"dcterms:W3CDTF\">2024-01-01T00:00:00Z</dcterms:created></cp:coreProperties>",
        xml_escape(&memo.title)
    )
}

/// Write the memo as a `.docx` package.
pub fn docx(memo: &Memo) -> Vec<u8> {
    let entries = vec![
        (
            "[Content_Types].xml".to_string(),
            b"<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/><Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/><Override PartName=\"/docProps/core.xml\" ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/></Types>".to_vec(),
        ),
        (
            "_rels/.rels".to_string(),
            b"<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/><Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties\" Target=\"docProps/core.xml\"/></Relationships>".to_vec(),
        ),
        (
            "word/_rels/document.xml.rels".to_string(),
            b"<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/></Relationships>".to_vec(),
        ),
        ("word/document.xml".to_string(), document_xml(memo).into_bytes()),
        ("word/styles.xml".to_string(), styles_xml().into_bytes()),
        ("docProps/core.xml".to_string(), core_xml(memo).into_bytes()),
    ];
    zip_stored(&entries)
}

/// What the export carries besides the file: the name to save it under and the
/// formats the publisher could produce.
pub fn export_name(memo: &Memo) -> String {
    let stamp = crate::orchestrator::now_millis() / 1000;
    let base: String = memo
        .title
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("-");
    let base = if base.is_empty() { "legal-brain-memo".to_string() } else { base };
    format!("{base}-{stamp}")
}

/// Convert a `.docx` to `.pdf` with LibreOffice, when the server has it.
///
/// Persian typesetting in PDF needs a shaping engine and an embedded font; a
/// hand-written PDF would render disconnected letters, so this stage defers to
/// LibreOffice and reports honestly when it is absent.
pub fn docx_to_pdf(docx: &[u8], name: &str) -> Result<Vec<u8>, String> {
    use std::io::Write;
    use std::process::Command;

    let dir = std::env::temp_dir().join(format!(
        "lb-publish-{}-{}",
        std::process::id(),
        crate::orchestrator::now_millis()
    ));
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let source = dir.join(format!("{name}.docx"));
    {
        let mut file = std::fs::File::create(&source)
            .map_err(|e| format!("cannot write {}: {e}", source.display()))?;
        file.write_all(docx).map_err(|e| format!("cannot write {}: {e}", source.display()))?;
    }
    let binary = std::env::var("LB_SOFFICE").unwrap_or_else(|_| "soffice".to_string());
    let output = Command::new(&binary)
        .args([
            "--headless",
            "--norestore",
            "--convert-to",
            "pdf",
            "--outdir",
            &dir.to_string_lossy(),
            &source.to_string_lossy(),
        ])
        .output();
    let result = match output {
        Ok(out) if out.status.success() => {
            let pdf = dir.join(format!("{name}.pdf"));
            std::fs::read(&pdf).map_err(|e| format!("LibreOffice produced no PDF: {e}"))
        }
        Ok(out) => Err(format!(
            "LibreOffice conversion failed: {}",
            String::from_utf8_lossy(&out.stderr).trim().chars().take(240).collect::<String>()
        )),
        Err(err) => Err(format!("`{binary}` is not available: {err}")),
    };
    let _ = std::fs::remove_dir_all(&dir);
    result
}

/// Whether LibreOffice is on this server, so the UI can offer a PDF that will
/// actually be produced. Checked once and cached.
pub fn soffice_available() -> bool {
    use std::sync::OnceLock;
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    *AVAILABLE.get_or_init(|| {
        let binary = std::env::var("LB_SOFFICE").unwrap_or_else(|_| "soffice".to_string());
        std::process::Command::new(binary)
            .arg("--version")
            .output()
            .map(|out| out.status.success())
            .unwrap_or(false)
    })
}

/// Rebuild the memo of an execution from its stored record, so `/export.docx`
/// and the publisher stage cannot drift apart.
pub fn memo_from_record(record: &Json) -> Memo {
    let persian = record.get_str("language") == "fa";
    let title = if persian { "یادداشت اجرایی حقوقی" } else { "Legal memorandum" };
    let request = record.get_str("request");
    let subtitle: String = request.chars().take(160).collect();
    let mut meta: Vec<(String, String)> = Vec::new();
    meta.push((
        if persian { "شناسهٔ اجرا".to_string() } else { "Execution".to_string() },
        record.get_str("execution_id").to_string(),
    ));
    meta.push((
        if persian { "وضعیت".to_string() } else { "Status".to_string() },
        record.get_str("status").to_string(),
    ));
    let agents: Vec<String> = record
        .get("router")
        .and_then(|router| router.get("agents"))
        .and_then(|list| list.as_arr())
        .map(|list| list.iter().filter_map(|id| id.as_str().map(|text| text.to_string())).collect())
        .unwrap_or_default();
    if !agents.is_empty() {
        meta.push((
            if persian { "شاخه‌ها".to_string() } else { "Branches".to_string() },
            agents.join(" · "),
        ));
    }
    let sources: Vec<String> = record
        .get("sources")
        .and_then(|list| list.as_arr())
        .map(|list| {
            list.iter()
                .map(|source| {
                    let rank = source.get("rank").and_then(|r| r.as_u64()).unwrap_or(0);
                    let title = source.get_str("title");
                    let section = source.get_str("section");
                    if section.is_empty() {
                        format!("[{rank}] {title}")
                    } else {
                        format!("[{rank}] {title} › {section}")
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    let caveats: Vec<String> = record
        .get("limitations")
        .and_then(|list| list.as_arr())
        .map(|list| list.iter().filter_map(|item| item.as_str().map(|text| text.to_string())).collect())
        .unwrap_or_default();
    memo(title, &subtitle, record.get_str("final_answer"), &meta, &sources, &caveats)
}

/// The publisher's own report, recorded on the execution.
pub fn report(formats: &[&str], rtl: bool, name: &str, pdf_reason: Option<&str>) -> Json {
    let mut fields = vec![
        (
            "formats",
            Json::Arr(formats.iter().map(|f| Json::from(*f)).collect()),
        ),
        ("rtl", Json::from(rtl)),
        ("filename", Json::from(name)),
        ("generated_at", Json::from(crate::orchestrator::now_millis())),
    ];
    if let Some(reason) = pdf_reason {
        fields.push(("pdf_unavailable", Json::from(reason)));
    }
    Json::obj(fields)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Memo {
        memo(
            "یادداشت اجرایی: بازبینی بند فسخ",
            "اجرای آزمایشی",
            "## خلاصه\nبند فسخ باید اصلاح شود.\n\n- مدت اخطار {+سی روز+}\n- شرط داوری {-تهران-}\n\n## English summary\nThe termination clause must be revised.",
            &[("اجرا".to_string(), "exec_1".to_string())],
            &["[1] قانون مدنی › ماده ۱۰".to_string()],
            &["استناد شمارهٔ ۲ حذف شد.".to_string()],
        )
    }

    #[test]
    fn paragraphs_carry_their_own_direction() {
        let blocks = blocks_from_markdown("## خلاصه\nبند فسخ اصلاح شود.\n\n## English summary\nThe clause must change.");
        assert!(blocks[0].rtl);
        assert!(!blocks[2].rtl);
        assert_eq!(blocks.len(), 4);
    }

    #[test]
    fn critic_markup_becomes_tracked_changes() {
        let xml = document_xml(&sample());
        assert!(xml.contains("<w:ins "));
        assert!(xml.contains("<w:del "));
        assert!(xml.contains("<w:delText"));
        assert!(xml.contains("سی روز"));
        // CriticMarkup syntax itself must not survive into the document.
        assert!(!xml.contains("{+"));
        assert!(!xml.contains("{-"));
    }

    #[test]
    fn persian_paragraphs_are_marked_rtl() {
        let xml = document_xml(&sample());
        assert!(xml.contains("<w:bidi/>"));
        assert!(xml.contains("<w:rtl/>"));
        assert!(xml.contains("w:jc w:val=\"right\""));
    }

    #[test]
    fn docx_is_a_zip_with_the_word_parts() {
        let bytes = docx(&sample());
        assert_eq!(&bytes[0..4], b"PK\x03\x04");
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("word/document.xml"));
        assert!(text.contains("[Content_Types].xml"));
        assert!(text.contains("word/styles.xml"));
    }

    #[test]
    fn zip_entries_are_readable_and_crc_checked() {
        let bytes = zip_stored(&[("a.txt".to_string(), b"hello".to_vec())]);
        // Local header, name, data, then the central directory.
        let name_at = 30;
        assert_eq!(&bytes[name_at..name_at + 5], b"a.txt");
        assert_eq!(&bytes[name_at + 5..name_at + 10], b"hello");
        assert_eq!(crc32(b"hello"), 0x3610_a686);
    }

    #[test]
    fn export_name_is_filesystem_safe() {
        let memo = sample();
        let name = export_name(&memo);
        assert!(!name.contains(' '));
        assert!(!name.contains('/'));
        assert!(name.starts_with("یادداشت-اجرایی"));
    }

    #[test]
    fn missing_converter_is_reported_not_panicked() {
        let result = docx_to_pdf(b"not a docx", "probe");
        // Either LibreOffice exists and rejects the file, or it is missing: both
        // are errors, never a false PDF.
        assert!(result.is_err());
    }
}
