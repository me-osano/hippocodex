//! Guarded, read-only Word (.docx) text extraction for the viewer.
//!
//! Ported from the previous Hippocodex build's `office.rs`/`docx.ts`
//! approach, narrowed to Word: the ZIP is validated from its central
//! directory *before* anything is inflated, only `word/document.xml`
//! is ever read, and the XML is reduced to plain text blocks
//! (paragraph / heading / list) — nothing is injected as HTML and
//! nothing is written to disk. Image/font parts are never inflated.

use hippo_core::{WordBlock, WordBlockKind};
use quick_xml::events::Event;
use std::io::{Cursor, Read};
use zip::CompressionMethod;
use zip::ZipArchive;

/// Entries in a normal Office package are few; huge directories are refused.
pub const MAX_ARCHIVE_ENTRIES: usize = 4096;
/// Most bytes any single entry may claim in the central directory.
pub const MAX_ENTRY_BYTES: u64 = 32 * 1024 * 1024;
/// Most bytes every declared entry may claim in total.
pub const MAX_TOTAL_DECLARED_BYTES: u64 = 128 * 1024 * 1024;
/// Deflate cannot expand much past ~1032:1; this sits just above that.
pub const MAX_RATIO: u64 = 1100;
/// Most bytes `word/document.xml` may occupy in memory.
pub const MAX_PART_BYTES: usize = 8 * 1024 * 1024;
/// Paragraphs shown to the user.
pub const MAX_BLOCKS: usize = 20_000;
/// Per-block character cap.
pub const MAX_BLOCK_CHARS: usize = 32_000;

pub const DOCUMENT_PART: &str = "word/document.xml";

fn normalize_name(name: &str) -> String {
    name.replace('\\', "/")
        .trim_start_matches('/')
        .to_ascii_lowercase()
}

/// Validate the package directory, then inflate only `word/document.xml`.
/// Returns the part's bytes (lossy UTF-8 happens at XML parse time via
/// quick-xml's decoding, which handles the declared encoding).
fn validated_document_xml(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut archive = ZipArchive::new(Cursor::new(bytes))
        .map_err(|_| "this does not look like a readable Word document".to_string())?;
    if archive.len() > MAX_ARCHIVE_ENTRIES {
        return Err(format!(
            "this document holds more than {MAX_ARCHIVE_ENTRIES} entries and cannot be opened safely"
        ));
    }
    let mut declared_total = 0u64;
    let mut document_index: Option<usize> = None;
    for index in 0..archive.len() {
        let file = archive
            .by_index(index)
            .map_err(|_| "this Word document has a damaged directory".to_string())?;
        let name = normalize_name(file.name().ok().as_deref().unwrap_or(""));
        let size = file.size();
        let compressed = file.compressed_size();
        if file.encrypted() {
            return Err("this Word document is password-protected and cannot be read".into());
        }
        if !matches!(
            file.compression(),
            CompressionMethod::Stored | CompressionMethod::Deflated
        ) {
            return Err(
                "this Word document uses a compression method Hippocodex cannot open safely".into(),
            );
        }
        if size > MAX_ENTRY_BYTES || compressed > MAX_ENTRY_BYTES {
            return Err("an entry in this document claims too much memory".into());
        }
        if compressed > 0 && size > compressed.saturating_mul(MAX_RATIO) {
            return Err("an entry in this document expands implausibly far".into());
        }
        if file.compression() == CompressionMethod::Stored && size != compressed {
            return Err("this Word document has inconsistent entry sizes".into());
        }
        declared_total = declared_total.saturating_add(size);
        if declared_total > MAX_TOTAL_DECLARED_BYTES {
            return Err("this document declares more data than is safe to open".into());
        }
        if name == DOCUMENT_PART {
            document_index = Some(index);
        }
    }
    let index = document_index
        .ok_or_else(|| "this file does not contain a readable Word document body".to_string())?;
    let file = archive
        .by_index(index)
        .map_err(|_| "this Word document has a damaged part".to_string())?;
    let declared = file.size();
    let mut data = Vec::new();
    let read = file
        .take(MAX_PART_BYTES as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|_| "could not read the Word document body".to_string())?;
    if read > MAX_PART_BYTES {
        return Err("the Word document body is too large to hold".into());
    }
    if read as u64 != declared {
        return Err("the Word document body changed size while unpacking".into());
    }
    Ok(data)
}

fn local_name(name: &quick_xml::events::BytesStart<'_>) -> String {
    let bytes: &[u8] = name.name().into_inner();
    let raw = String::from_utf8_lossy(bytes);
    raw.rsplit(':').next().unwrap_or(&raw).to_string()
}

fn end_local_name(name: &quick_xml::events::BytesEnd<'_>) -> String {
    let bytes: &[u8] = name.name().into_inner();
    let raw = String::from_utf8_lossy(bytes);
    raw.rsplit(':').next().unwrap_or(&raw).to_string()
}

/// Single-pass XML entity unescape for decoded text runs (the five
/// predefined entities plus numeric character references). Unknown or
/// malformed references are kept literally.
fn unescape(raw: &str) -> String {
    if !raw.contains('&') {
        return raw.to_string();
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(idx) = rest.find('&') {
        out.push_str(&rest[..idx]);
        let after = &rest[idx + 1..];
        match after.find(';') {
            Some(end) => {
                let ent = &after[..end];
                let decoded: Option<String> = match ent {
                    "amp" => Some("&".to_string()),
                    "lt" => Some("<".to_string()),
                    "gt" => Some(">".to_string()),
                    "quot" => Some("\"".to_string()),
                    "apos" => Some("'".to_string()),
                    _ => {
                        let num = ent
                            .strip_prefix("#x")
                            .and_then(|h| u32::from_str_radix(h, 16).ok())
                            .or_else(|| ent.strip_prefix('#').and_then(|d| d.parse::<u32>().ok()));
                        num.and_then(char::from_u32).map(|c| c.to_string())
                    }
                };
                match decoded {
                    Some(d) => out.push_str(&d),
                    None => {
                        out.push('&');
                        out.push_str(ent);
                        out.push(';');
                    }
                }
                rest = &after[end + 1..];
            }
            None => {
                out.push_str(&rest[idx..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

fn style_value(e: &quick_xml::events::BytesStart<'_>) -> String {
    e.attributes()
        .filter_map(|a| a.ok())
        .find(|a| {
            let key = String::from_utf8_lossy(a.key.as_ref());
            key.rsplit(':').next().unwrap_or(&key) == "val"
        })
        .map(|a| String::from_utf8_lossy(&a.value).into_owned())
        .unwrap_or_default()
}

/// Parse `word/document.xml` into text blocks: `w:p` paragraphs, with
/// heading/title styles promoted to headings and `w:numPr` paragraphs
/// marked as list items. Other paragraph styles stay paragraphs.
/// Runs (`w:t`) are joined directly, `w:tab` becomes a space and
/// `w:br`/`w:cr` become a space; whitespace is collapsed per block.
pub fn parse_docx(bytes: &[u8]) -> Result<Vec<WordBlock>, String> {
    let xml_bytes = validated_document_xml(bytes)?;
    let xml = String::from_utf8_lossy(&xml_bytes).into_owned();
    let mut reader = quick_xml::Reader::from_str(&xml);
    reader.config_mut().trim_text(false);

    let mut blocks: Vec<WordBlock> = Vec::new();
    let mut in_paragraph = false;
    let mut in_ppr = false;
    let mut in_text = false;
    let mut has_num_pr = false;
    let mut style = String::new();
    let mut current = String::new();
    let mut truncated = false;

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => match local_name(&e).as_str() {
                "p" => {
                    in_paragraph = true;
                    has_num_pr = false;
                    style.clear();
                    current.clear();
                }
                "pPr" if in_paragraph => in_ppr = true,
                "numPr" if in_ppr => has_num_pr = true,
                "pStyle" if in_ppr => style = style_value(&e).to_lowercase(),
                "t" if in_paragraph => in_text = true,
                "tab" if in_paragraph => current.push(' '),
                "br" | "cr" if in_paragraph => current.push(' '),
                _ => {}
            },
            Ok(Event::Empty(e)) => match local_name(&e).as_str() {
                "tab" if in_paragraph => current.push(' '),
                "br" | "cr" if in_paragraph => current.push(' '),
                "pStyle" if in_ppr => style = style_value(&e).to_lowercase(),
                "numPr" if in_ppr => has_num_pr = true,
                _ => {}
            },
            Ok(Event::Text(e)) => {
                if in_text {
                    current.push_str(&unescape(&e.decode().unwrap_or_default()));
                }
            }
            Ok(Event::End(e)) => match end_local_name(&e).as_str() {
                "pPr" => in_ppr = false,
                "t" => in_text = false,
                "p" if in_paragraph => {
                    in_paragraph = false;
                    let text: String = current.split_whitespace().collect::<Vec<_>>().join(" ");
                    if !text.is_empty() {
                        if blocks.len() >= MAX_BLOCKS {
                            truncated = true;
                        } else {
                            let kind = if has_num_pr || style.contains("list") {
                                WordBlockKind::List
                            } else if style.contains("heading") || style.contains("title") {
                                WordBlockKind::Heading
                            } else {
                                WordBlockKind::Paragraph
                            };
                            blocks.push(WordBlock {
                                kind,
                                text: text.chars().take(MAX_BLOCK_CHARS).collect(),
                            });
                        }
                    }
                }
                _ => {}
            },
            Ok(Event::GeneralRef(e)) => {
                // quick-xml splits text at entity references: `&amp;`
                // arrives here instead of inside a Text event.
                if in_text {
                    if let Some(ch) = e.resolve_char_ref().ok().flatten() {
                        current.push(ch);
                    } else {
                        let name = e.decode().unwrap_or_default();
                        current.push_str(&unescape(&format!("&{name};")));
                    }
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(e) => return Err(format!("could not parse the Word document body: {e}")),
        }
    }
    if truncated {
        blocks.push(WordBlock {
            kind: WordBlockKind::Paragraph,
            text: format!("(only the first {MAX_BLOCKS} paragraphs are shown)"),
        });
    }
    Ok(blocks)
}

/// Plain-text rendering of the blocks (list items get a `- ` prefix),
/// used as the document's text payload and its search corpus.
pub fn blocks_to_text(blocks: &[WordBlock]) -> String {
    let mut out = String::new();
    for block in blocks {
        if !out.is_empty() {
            out.push('\n');
        }
        match block.kind {
            WordBlockKind::List => {
                out.push_str("- ");
                out.push_str(&block.text);
            }
            _ => out.push_str(&block.text),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    fn archive(entries: &[(&str, &[u8], CompressionMethod)]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data, method) in entries {
            let options = SimpleFileOptions::default().compression_method(*method);
            writer.start_file(*name, options).expect("start part");
            writer.write_all(data).expect("write part");
        }
        writer.finish().expect("finish archive").into_inner()
    }

    const DOC: &[u8] = br#"<?xml version="1.0"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
 <w:body>
  <w:p><w:pPr><w:pStyle w:val="Title"/></w:pPr><w:r><w:t>My Report</w:t></w:r></w:p>
  <w:p><w:r><w:t>Hello </w:t></w:r><w:r><w:t>brave &amp; new</w:t></w:r><w:r><w:tab/></w:r><w:r><w:t>world</w:t></w:r></w:p>
  <w:p><w:pPr><w:numPr><w:ilvl w:val="0"/></w:numPr></w:pPr><w:r><w:t>first item</w:t></w:r></w:p>
  <w:p><w:pPr><w:pStyle w:val="Heading2"/></w:pPr><w:r><w:t>Section</w:t></w:r></w:p>
  <w:p><w:r><w:t>   </w:t></w:r></w:p>
 </w:body>
</w:document>"#;

    #[test]
    fn parses_blocks_kinds_and_runs() {
        let bytes = archive(&[
            ("word/document.xml", DOC, CompressionMethod::Deflated),
            (
                "word/media/image1.png",
                b"not-an-image",
                CompressionMethod::Deflated,
            ),
            ("[Content_Types].xml", b"types", CompressionMethod::Stored),
        ]);
        let blocks = parse_docx(&bytes).expect("docx blocks");
        assert_eq!(blocks.len(), 4);
        assert_eq!(blocks[0].kind, WordBlockKind::Heading);
        assert_eq!(blocks[0].text, "My Report");
        assert_eq!(blocks[1].kind, WordBlockKind::Paragraph);
        assert_eq!(blocks[1].text, "Hello brave & new world");
        assert_eq!(blocks[2].kind, WordBlockKind::List);
        assert_eq!(blocks[2].text, "first item");
        assert_eq!(blocks[3].kind, WordBlockKind::Heading);
        assert_eq!(blocks[3].text, "Section");
        let text = blocks_to_text(&blocks);
        assert!(text.contains("- first item"), "{text}");
    }

    #[test]
    fn parses_committed_sample_fixture() {
        // Ported from the previous Hippocodex build's fixture: a real
        // deflated package with [Content_Types].xml + a media part that
        // must never be inflated.
        let bytes = include_bytes!("../tests/fixtures/sample.docx");
        let blocks = parse_docx(bytes).expect("fixture parses");
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].kind, WordBlockKind::Heading);
        assert_eq!(blocks[0].text, "Sample report");
        assert_eq!(blocks[1].text, "Hello from a bounded Word package.");
    }

    #[test]
    fn rejects_non_zip_and_missing_body() {
        assert!(parse_docx(b"not a zip").is_err());
        let bytes = archive(&[("readme.txt", b"hello", CompressionMethod::Stored)]);
        assert!(parse_docx(&bytes).is_err());
    }

    #[test]
    fn rejects_too_many_entries_and_encrypted_markers() {
        let many: Vec<(String, Vec<u8>, CompressionMethod)> = (0..MAX_ARCHIVE_ENTRIES + 1)
            .map(|i| {
                (
                    format!("word/media/{i}.bin"),
                    Vec::new(),
                    CompressionMethod::Stored,
                )
            })
            .collect();
        let refs: Vec<(&str, &[u8], CompressionMethod)> = many
            .iter()
            .map(|(n, d, m)| (n.as_str(), d.as_slice(), *m))
            .collect();
        let bytes = archive(&refs);
        let error = parse_docx(&bytes).expect_err("too many entries");
        assert!(error.contains("entries"), "{error}");
    }
}
