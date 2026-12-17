//! Non-PDF documents: magic-byte sniffing wins over extensions. Reads are
//! bounded; corpus formats (docx/xlsx/epub/html/csv) extract to text.

use super::{AppState, err_string};
use crate::blobs::*;
use crate::vault::*;
use hippo_core::*;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Arc;

// ---------------------------------------------------------------------------
// Non-PDF documents (Phase 1.3): magic-byte sniffing wins over extensions.
// Reads are bounded, paths must canonicalise to a regular file, and the
// `hippodoc://` protocol only ever serves the one file `open_any` approved.
// ---------------------------------------------------------------------------

pub const MAX_TEXT_BYTES: u64 = 8 * 1024 * 1024;
pub const MAX_IMAGE_BYTES: u64 = 32 * 1024 * 1024;
/// Office/EPUB packages are ZIPs; the guarded parser additionally caps
/// declared/inflated sizes before anything is inflated.
pub const MAX_PACKAGE_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Clone, Serialize)]
pub struct ExifInfo {
    pub date_time: Option<String>,
    pub make: Option<String>,
    pub model: Option<String>,
    pub software: Option<String>,
    pub description: Option<String>,
}

#[derive(Clone, Serialize)]
pub struct OpenFileResult {
    pub kind: DocumentKind,
    /// Canonical source path for external previews; the opaque library
    /// document id (content hash) for managed documents.
    pub path: String,
    pub document_id: String,
    pub in_library: bool,
    pub title: Option<String>,
    pub language: Option<String>,
    pub text: Option<String>,
    pub format: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub file_size: u64,
    pub exif: Option<ExifInfo>,
    /// Word (.docx)/EPUB/HTML text blocks; empty for other kinds.
    #[serde(default)]
    pub word_blocks: Vec<WordBlock>,
    /// Spreadsheet/CSV table cells; `None` for every other kind.
    #[serde(default)]
    pub table: Option<TableData>,
    /// Presentation viewer model; `Some` only for kind `pptx`.
    #[serde(default)]
    pub presentation: Option<PresentationModel>,
}

pub(crate) enum Sniffed {
    Pdf,
    Image {
        mime: &'static str,
        format: &'static str,
    },
    Svg,
    Text,
    /// PK ZIP container (Word/Excel/EPUB packages; routed by
    /// content in `parse_zip_package`, rejected if none parse).
    Zip,
}

pub(crate) fn sniff_kind(head: &[u8]) -> Sniffed {
    if head.starts_with(b"%PDF-") {
        return Sniffed::Pdf;
    }
    if head.starts_with(b"PK\x03\x04") || head.starts_with(b"PK\x05\x06") {
        return Sniffed::Zip;
    }
    if head.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Sniffed::Image {
            mime: "image/png",
            format: "PNG",
        };
    }
    if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Sniffed::Image {
            mime: "image/jpeg",
            format: "JPEG",
        };
    }
    if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
        return Sniffed::Image {
            mime: "image/gif",
            format: "GIF",
        };
    }
    if head.len() >= 12 && &head[0..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        return Sniffed::Image {
            mime: "image/webp",
            format: "WebP",
        };
    }
    if head.len() >= 18
        && head.starts_with(b"BM")
        && matches!(u32_le(head, 14), Some(12 | 40 | 56 | 108 | 124))
    {
        return Sniffed::Image {
            mime: "image/bmp",
            format: "BMP",
        };
    }
    // SVG is textual XML; only a leading prolog/root counts as an image.
    let start = if head.starts_with(&[0xEF, 0xBB, 0xBF]) {
        3
    } else {
        0
    };
    let rest = &head[start..];
    let trimmed: &[u8] = {
        let mut s = 0;
        while s < rest.len() && matches!(rest[s], b' ' | b'\t' | b'\r' | b'\n') {
            s += 1;
        }
        &rest[s..]
    };
    let window_end = trimmed.len().min(512);
    let window = String::from_utf8_lossy(&trimmed[..window_end]).to_ascii_lowercase();
    if window.starts_with("<svg") || (window.starts_with("<?xml") && window.contains("<svg")) {
        return Sniffed::Svg;
    }
    Sniffed::Text
}

/// True when ZIP `bytes` are a PowerPoint package (content-based:
/// the `ppt/presentation.xml` entry is present). Central-directory
/// scan only — nothing is inflated.
pub(crate) fn is_pptx_package(bytes: &[u8]) -> bool {
    let Ok(mut archive) = zip::ZipArchive::new(std::io::Cursor::new(bytes)) else {
        return false;
    };
    (0..archive.len()).any(|i| {
        archive
            .by_index(i)
            .ok()
            .and_then(|f| f.name().ok().map(|n| n.to_string()))
            .is_some_and(|name| {
                name.replace('\\', "/")
                    .trim_start_matches('/')
                    .eq_ignore_ascii_case("ppt/presentation.xml")
            })
    })
}

/// A parsed ZIP/text document package: viewer payload plus the plain
/// corpus text stored for library search as one page-0 row.
pub(crate) struct ParsedDocument {
    pub(crate) kind: DocumentKind,
    pub(crate) blocks: Vec<WordBlock>,
    pub(crate) table: Option<TableData>,
    pub(crate) corpus: String,
}

pub(crate) fn corpus_parser_version(kind: DocumentKind) -> Option<&'static str> {
    match kind {
        DocumentKind::Word => Some(hippo_storage::WORD_PARSER_VERSION),
        DocumentKind::Csv => Some(hippo_storage::CSV_PARSER_VERSION),
        DocumentKind::Xlsx => Some(hippo_storage::XLSX_PARSER_VERSION),
        DocumentKind::Pptx => Some(hippo_storage::PPTX_PARSER_VERSION),
        DocumentKind::Epub => Some(hippo_storage::EPUB_PARSER_VERSION),
        DocumentKind::Html => Some(hippo_storage::HTML_PARSER_VERSION),
        _ => None,
    }
}

pub(crate) fn is_corpus_kind(kind: DocumentKind) -> bool {
    corpus_parser_version(kind).is_some()
}

pub(crate) fn read_bounded(path: &Path, max_bytes: u64, label: &str) -> Result<Vec<u8>, String> {
    use std::io::Read;
    if std::fs::metadata(path).map(|m| m.len()).unwrap_or(0) > max_bytes {
        return Err(format!("{label} is too large (max {max_bytes} bytes)"));
    }
    let file = std::fs::File::open(path).map_err(|e| format!("cannot open file: {e}"))?;
    let mut bytes = Vec::new();
    file.take(max_bytes + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("cannot read file: {e}"))?;
    if bytes.len() as u64 > max_bytes {
        return Err(format!("{label} is too large (max {max_bytes} bytes)"));
    }
    Ok(bytes)
}

pub(crate) fn decode_utf8_text(bytes: Vec<u8>) -> Result<String, String> {
    if bytes[..bytes.len().min(8192)].contains(&0) {
        return Err(
            "this file contains binary data, not text — it cannot be opened as a document"
                .to_string(),
        );
    }
    let stripped = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        bytes[3..].to_vec()
    } else {
        bytes
    };
    String::from_utf8(stripped).map_err(|_| "this file is not valid UTF-8 text".to_string())
}

pub(crate) fn table_has_text(table: &TableData) -> bool {
    table
        .sheets
        .iter()
        .flat_map(|s| s.rows.iter())
        .flat_map(|r| r.iter())
        .any(|c| !c.trim().is_empty())
}

pub(crate) fn try_parse_package_kind(
    bytes: &[u8],
    kind: DocumentKind,
) -> Result<ParsedDocument, String> {
    match kind {
        DocumentKind::Word => {
            let blocks = hippo_document::parse_docx(bytes)?;
            if blocks.is_empty() {
                return Err("this Word document contains no readable text".to_string());
            }
            Ok(ParsedDocument {
                kind,
                corpus: hippo_document::blocks_to_text(&blocks),
                blocks,
                table: None,
            })
        }
        DocumentKind::Xlsx => {
            let table = hippo_document::parse_xlsx(bytes)?;
            if !table_has_text(&table) {
                return Err("this Excel document contains no readable cells".to_string());
            }
            Ok(ParsedDocument {
                kind,
                corpus: hippo_document::table_to_text(&table),
                blocks: Vec::new(),
                table: Some(table),
            })
        }
        DocumentKind::Pptx => {
            let model = hippo_document::parse_pptx_model(bytes)?;
            let blocks = hippo_document::model_word_blocks(&model);
            if blocks.is_empty() {
                return Err("this PowerPoint document contains no readable text".to_string());
            }
            Ok(ParsedDocument {
                kind,
                corpus: hippo_document::blocks_to_text(&blocks),
                blocks,
                table: None,
            })
        }
        DocumentKind::Epub => {
            let blocks = hippo_document::parse_epub(bytes)?;
            if blocks.is_empty() {
                return Err("this EPUB contains no readable text".to_string());
            }
            Ok(ParsedDocument {
                kind,
                corpus: hippo_document::blocks_to_text(&blocks),
                blocks,
                table: None,
            })
        }
        _ => Err("unsupported document package".to_string()),
    }
}

/// Parse a ZIP package by content. The hint path's extension only
/// chooses the *first* parser tried; every other supported package
/// parser is attempted before the file is rejected, so misnamed files
/// still open as what they actually are.
pub(crate) fn parse_zip_package(bytes: &[u8], hint: &Path) -> Result<ParsedDocument, String> {
    let extension = hint
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    let primary = match extension.as_str() {
        "xlsx" => DocumentKind::Xlsx,
        "pptx" => DocumentKind::Pptx,
        "epub" => DocumentKind::Epub,
        _ => DocumentKind::Word,
    };
    let mut attempts = vec![primary];
    for kind in [
        DocumentKind::Word,
        DocumentKind::Xlsx,
        DocumentKind::Pptx,
        DocumentKind::Epub,
    ] {
        if !attempts.contains(&kind) {
            attempts.push(kind);
        }
    }
    let mut first_error: Option<String> = None;
    for kind in attempts {
        match try_parse_package_kind(bytes, kind) {
            Ok(parsed) => return Ok(parsed),
            Err(e) => {
                if first_error.is_none() {
                    first_error = Some(e);
                }
            }
        }
    }
    Err(first_error.unwrap_or_else(|| {
        "this file is not a readable Word, Excel, PowerPoint, or EPUB document".to_string()
    }))
}

pub(crate) fn parse_csv_document(text: &str, hint: &Path) -> ParsedDocument {
    let is_tsv = hint
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("tsv"));
    let table = if is_tsv {
        hippo_document::parse_csv(text, '\t')
    } else {
        hippo_document::parse_csv_auto(text)
    };
    ParsedDocument {
        kind: DocumentKind::Csv,
        corpus: hippo_document::table_to_text(&table),
        blocks: Vec::new(),
        table: Some(table),
    }
}

/// Extract the search corpus from document bytes. `hint` supplies
/// the original filename (CSV delimiters and HTML routing need it).
pub(crate) fn extract_corpus_from_bytes(
    bytes: &[u8],
    hint: &Path,
) -> Result<(DocumentKind, String), String> {
    let head = &bytes[..bytes.len().min(512)];
    match sniff_kind(head) {
        Sniffed::Zip => {
            if bytes.len() as u64 > MAX_PACKAGE_BYTES {
                return Err(format!(
                    "document package is too large (max {MAX_PACKAGE_BYTES} bytes)"
                ));
            }
            let parsed = parse_zip_package(bytes, hint)?;
            Ok((parsed.kind, parsed.corpus))
        }
        Sniffed::Text => {
            let hint_kind = kind_for_path(hint);
            if !matches!(hint_kind, DocumentKind::Csv | DocumentKind::Html) {
                return Err("document kind has no text corpus".to_string());
            }
            if bytes.len() as u64 > MAX_TEXT_BYTES {
                return Err(format!(
                    "text file is too large (max {MAX_TEXT_BYTES} bytes)"
                ));
            }
            let text = decode_utf8_text(bytes.to_vec())?;
            let parsed = if hint_kind == DocumentKind::Csv {
                parse_csv_document(&text, hint)
            } else {
                let blocks = hippo_document::parse_html_blocks(&text);
                ParsedDocument {
                    kind: DocumentKind::Html,
                    corpus: hippo_document::blocks_to_text(&blocks),
                    blocks,
                    table: None,
                }
            };
            if parsed.corpus.trim().is_empty() {
                return Err("this document contains no readable text".to_string());
            }
            Ok((parsed.kind, parsed.corpus))
        }
        _ => Err("document kind has no text corpus".to_string()),
    }
}

/// [`extract_corpus_from_bytes`] for a plain file on disk (batch
/// import of picked files). Background backfill reads blob bytes
/// through the vault-aware [`read_blob_bytes`] instead.
pub(crate) fn extract_corpus_text(
    path: &Path,
    hint: &Path,
) -> Result<(DocumentKind, String), String> {
    let bytes = read_bounded(path, MAX_PACKAGE_BYTES, "document package")?;
    extract_corpus_from_bytes(&bytes, hint)
}

/// Search corpus carried by an open result: table text for spreadsheets,
/// block text for Word/EPUB/HTML, raw text otherwise.
/// Register (idempotently) a library Markdown document as a linked
/// editable note. The library blob stays the immutable original; the
/// note is the versioned working copy shown in the Notes workspace.
/// Oversized documents (>2 MiB note bound) are skipped, not errors.
pub(crate) fn register_document_note(
    state: &Arc<AppState>,
    document_id: &str,
    body: &str,
) -> Result<(), String> {
    if body.len() > hippo_storage::MAX_NOTE_BODY_BYTES {
        return Ok(());
    }
    let mut storage = state.storage.lock().unwrap();
    let note = storage
        .ensure_document_note(document_id, body)
        .map_err(err_string)?;
    // Seed footer tags from the source document's tags (first registration).
    if note.tags.is_empty()
        && let Ok(Some(doc)) = storage.get_document_by_hash(document_id)
        && !doc.tags.is_empty()
    {
        let _ = storage.set_note_tags(&note.id, &doc.tags);
    }
    Ok(())
}

pub(crate) fn register_document_note_from_blob(
    state: &Arc<AppState>,
    document_id: &str,
) -> Result<(), String> {
    let bytes = read_blob_bytes(state, document_id)?;
    if bytes.len() > hippo_storage::MAX_NOTE_BODY_BYTES {
        return Ok(());
    }
    let text = decode_utf8_text(bytes)?;
    register_document_note(state, document_id, &text)
}

/// Register every library Markdown document that has no linked note
/// yet (legacy libraries, bundle imports). Best-effort per document:
/// one unreadable/oversized file never blocks the rest. Runs on
/// workspace activation, after bundle import, and at startup; a
/// linked note the user deleted is re-registered from the document
/// (the document itself is never touched).
pub(crate) fn backfill_document_notes(state: &Arc<AppState>) {
    if vault_is_locked(state) {
        return;
    }
    let missing: Vec<String> = {
        let storage = state.storage.lock().unwrap();
        let Ok(docs) = storage.list_library() else {
            return;
        };
        docs.into_iter()
            .filter(|d| d.kind == DocumentKind::Markdown && d.deleted_at_unix.is_none())
            .filter(|d| {
                storage
                    .get_note_by_document(&d.id)
                    .map(|n| n.is_none())
                    .unwrap_or(false)
            })
            .map(|d| d.id)
            .collect()
    };
    for document_id in missing {
        if let Err(e) = register_document_note_from_blob(state, &document_id) {
            eprintln!("[notes] could not register document {document_id} as a note: {e}");
        }
    }
    // Heal duplicate twins minted before convention adoption existed
    // (a standalone note and its backfilled explicit twin per entry).
    {
        let mut storage = state.storage.lock().unwrap();
        match storage.dedupe_convention_twins() {
            Ok(n) if n > 0 => {
                eprintln!("[notes] removed {n} duplicate convention-twin notes");
            }
            Ok(_) => {}
            Err(e) => eprintln!("[notes] twin dedupe failed: {e}"),
        }
    }
}

pub(crate) fn corpus_text_for_result(result: &OpenFileResult) -> Option<String> {
    if let Some(table) = &result.table {
        return Some(hippo_document::table_to_text(table));
    }
    if !result.word_blocks.is_empty() {
        return Some(hippo_document::blocks_to_text(&result.word_blocks));
    }
    result.text.clone()
}

pub(crate) fn u16_be(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*b.get(o)?, *b.get(o + 1)?]))
}
pub(crate) fn u16_le(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*b.get(o)?, *b.get(o + 1)?]))
}
pub(crate) fn u32_be(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_be_bytes([
        *b.get(o)?,
        *b.get(o + 1)?,
        *b.get(o + 2)?,
        *b.get(o + 3)?,
    ]))
}
pub(crate) fn u32_le(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes([
        *b.get(o)?,
        *b.get(o + 1)?,
        *b.get(o + 2)?,
        *b.get(o + 3)?,
    ]))
}
pub(crate) fn i32_le(b: &[u8], o: usize) -> Option<i32> {
    Some(i32::from_le_bytes([
        *b.get(o)?,
        *b.get(o + 1)?,
        *b.get(o + 2)?,
        *b.get(o + 3)?,
    ]))
}

pub(crate) fn png_dimensions(head: &[u8]) -> Option<(u32, u32)> {
    let (w, h) = (u32_be(head, 16)?, u32_be(head, 20)?);
    (w > 0 && h > 0).then_some((w, h))
}

pub(crate) fn gif_dimensions(head: &[u8]) -> Option<(u32, u32)> {
    let (w, h) = (u16_le(head, 6)? as u32, u16_le(head, 8)? as u32);
    (w > 0 && h > 0).then_some((w, h))
}

pub(crate) fn bmp_dimensions(head: &[u8]) -> Option<(u32, u32)> {
    let dib = u32_le(head, 14)?;
    if dib == 12 {
        let (w, h) = (u16_le(head, 18)? as u32, u16_le(head, 20)? as u32);
        (w > 0 && h > 0).then_some((w, h))
    } else if dib >= 40 {
        let w = i32_le(head, 18)?.unsigned_abs();
        let h = i32_le(head, 22)?.unsigned_abs();
        (w > 0 && h > 0).then_some((w, h))
    } else {
        None
    }
}

pub(crate) fn webp_dimensions(head: &[u8]) -> Option<(u32, u32)> {
    match head.get(12..16)? {
        b"VP8X" => {
            let w = (*head.get(24)? as u32)
                | ((*head.get(25)? as u32) << 8)
                | ((*head.get(26)? as u32) << 16);
            let h = (*head.get(27)? as u32)
                | ((*head.get(28)? as u32) << 8)
                | ((*head.get(29)? as u32) << 16);
            Some((w + 1, h + 1))
        }
        b"VP8L" => {
            if *head.get(20)? != 0x2F {
                return None;
            }
            let v = u32_le(head, 21)?;
            Some(((v & 0x3FFF) + 1, ((v >> 14) & 0x3FFF) + 1))
        }
        b"VP8 " => {
            if head.get(23..26)? != [0x9D, 0x01, 0x2A] {
                return None;
            }
            let w = (u16_le(head, 26)? & 0x3FFF) as u32;
            let h = (u16_le(head, 28)? & 0x3FFF) as u32;
            (w > 0 && h > 0).then_some((w, h))
        }
        _ => None,
    }
}

pub(crate) fn jpeg_dimensions(head: &[u8]) -> Option<(u32, u32)> {
    // Walk markers to the first start-of-frame segment.
    let mut pos = 2usize; // skip SOI (FF D8)
    while pos + 1 < head.len() {
        if head[pos] != 0xFF {
            pos += 1;
            continue;
        }
        let marker = head[pos + 1];
        if marker == 0xFF {
            pos += 1; // padding byte
            continue;
        }
        if marker == 0xD9 {
            return None; // EOI before any frame
        }
        let standalone = marker == 0xD8 || marker == 0x01 || (0xD0..=0xD7).contains(&marker);
        if standalone {
            pos += 2;
            continue;
        }
        let len = u16_be(head, pos + 2)? as usize;
        if len < 2 {
            return None;
        }
        let is_sof = (0xC0..=0xCF).contains(&marker) && !matches!(marker, 0xC4 | 0xC8 | 0xCC);
        if is_sof {
            let h = u16_be(head, pos + 5)? as u32;
            let w = u16_be(head, pos + 7)? as u32;
            return (w > 0 && h > 0).then_some((w, h));
        }
        pos += 2 + len;
    }
    None
}

pub(crate) fn image_dimensions(format: &str, head: &[u8]) -> Option<(u32, u32)> {
    match format {
        "PNG" => png_dimensions(head),
        "GIF" => gif_dimensions(head),
        "BMP" => bmp_dimensions(head),
        "WebP" => webp_dimensions(head),
        "JPEG" => jpeg_dimensions(head),
        _ => None,
    }
}

pub(crate) fn language_for_path(path: &Path) -> Option<&'static str> {
    if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
        match name.to_ascii_lowercase().as_str() {
            "makefile" => return Some("makefile"),
            "dockerfile" => return Some("dockerfile"),
            _ => {}
        }
    }
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "rs" => "rust",
        "js" | "mjs" | "cjs" | "jsx" => "javascript",
        "ts" | "tsx" => "typescript",
        "py" => "python",
        "rb" => "ruby",
        "java" => "java",
        "c" | "h" => "c",
        "cpp" | "cc" | "cxx" | "hpp" => "cpp",
        "cs" => "csharp",
        "go" => "go",
        "php" => "php",
        "sh" | "bash" | "zsh" => "bash",
        "pl" | "pm" => "perl",
        "lua" => "lua",
        "r" => "r",
        "sql" => "sql",
        "swift" => "swift",
        "kt" | "kts" => "kotlin",
        "scala" => "scala",
        "hs" | "lhs" => "haskell",
        "ex" | "exs" => "elixir",
        "erl" => "erlang",
        "clj" => "clojure",
        "css" => "css",
        "scss" => "scss",
        "less" => "less",
        "html" | "htm" | "xml" | "xsl" | "vue" | "svelte" => "xml",
        "json" => "json",
        "yaml" | "yml" => "yaml",
        "toml" | "ini" | "cfg" => "ini",
        "dart" => "dart",
        "groovy" | "gradle" => "groovy",
        "vim" => "vim",
        "el" | "lisp" => "lisp",
        "ml" => "ocaml",
        "fs" => "fsharp",
        "fish" => "fish",
        _ => return None,
    })
}

pub(crate) fn read_exif(path: &Path) -> Option<ExifInfo> {
    use exif::{In, Tag, Value};
    let file = std::fs::File::open(path).ok()?;
    let mut reader = std::io::BufReader::new(file);
    let parsed = exif::Reader::new().read_from_container(&mut reader).ok()?;
    let field = |tag: Tag| -> Option<String> {
        let f = parsed.get_field(tag, In::PRIMARY)?;
        match &f.value {
            Value::Ascii(parts) => {
                let joined = parts
                    .iter()
                    .map(|p| String::from_utf8_lossy(p).into_owned())
                    .collect::<Vec<_>>()
                    .join(" ");
                let cleaned = joined.trim().trim_matches('\0').trim().to_string();
                (!cleaned.is_empty()).then_some(cleaned)
            }
            _ => None,
        }
    };
    Some(ExifInfo {
        date_time: field(Tag::DateTime),
        make: field(Tag::Make),
        model: field(Tag::Model),
        software: field(Tag::Software),
        description: field(Tag::ImageDescription),
    })
}

pub(crate) fn file_title(path: &Path) -> Option<String> {
    path.file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.to_string())
}

/// Open any supported non-PDF document (or report `kind: Pdf` so the
/// caller routes through the PDF engine). `canonical` must already be
/// canonicalised by the caller.
pub(crate) fn open_any_blocking(
    state: &Arc<AppState>,
    canonical: &Path,
) -> Result<OpenFileResult, String> {
    use std::io::Read;
    let metadata = std::fs::metadata(canonical).map_err(|e| format!("cannot access file: {e}"))?;
    if !metadata.is_file() {
        return Err("not a file".to_string());
    }
    let file_size = metadata.len();
    let path_string = canonical.to_string_lossy().into_owned();
    let title = file_title(canonical);

    // Library identity is the content hash: found => read the managed copy;
    // not found => external preview from the original, unregistered. A
    // managed blob path carries its hash in the filename (vault blobs
    // are ciphertext whose bytes hash to something else).
    let blobs_early = blobs_dir_of(state);
    let hash = match blob_hash_of_path(canonical).filter(|_| canonical.starts_with(&blobs_early)) {
        Some(h) => h,
        None => hash_of_file(canonical).ok_or_else(|| "cannot access file".to_string())?,
    };
    let in_library = {
        let storage = state.storage.lock().unwrap();
        storage
            .get_document_by_hash(&hash)
            .map(|doc| doc.is_some())
            .unwrap_or(false)
    };
    let document_id = if in_library {
        hash.clone()
    } else {
        format!("external:{hash}")
    };
    let result_path = if in_library {
        document_id.clone()
    } else {
        path_string.clone()
    };
    let blob_hash = if in_library {
        ensure_blob_state(state, canonical)
    } else {
        None
    };
    let working = match &blob_hash {
        Some(h) => resolve_readable_blob_path(state, h)?,
        None => canonical.to_path_buf(),
    };
    // Sniff the *working* copy: for a vault blob `canonical` is
    // ciphertext, while `working` is the decrypted temp (or the plain
    // blob / external original).
    let mut head = Vec::new();
    {
        let file = std::fs::File::open(&working).map_err(|e| format!("cannot open file: {e}"))?;
        let _ = file.take(256 * 1024).read_to_end(&mut head);
    }
    if in_library && let Ok(mut storage) = state.storage.lock() {
        let _ = storage.touch_last_opened(&hash);
    }
    // Blob-path opens (canonical == "<hash>.bin") carry no user filename:
    // take title and extension-derived kind from the stored row instead.
    let stored_row = if in_library {
        let storage = state.storage.lock().unwrap();
        storage.get_document_by_hash(&hash).ok().flatten()
    } else {
        None
    };
    let (title, kind_path) = match (&stored_row, is_blob_file_name(canonical)) {
        (Some(row), true) => {
            let stem = Path::new(&row.original_name)
                .file_stem()
                .and_then(|s| s.to_str())
                .map(|s| s.to_string());
            (
                row.title.clone().or(stem),
                PathBuf::from(&row.original_name),
            )
        }
        _ => (title, canonical.to_path_buf()),
    };
    let base = |kind: DocumentKind| OpenFileResult {
        kind,
        path: result_path.clone(),
        document_id: document_id.clone(),
        in_library,
        title: title.clone(),
        language: None,
        text: None,
        format: None,
        width: None,
        height: None,
        file_size,
        exif: None,
        word_blocks: Vec::new(),
        table: None,
        presentation: None,
    };

    match sniff_kind(&head) {
        Sniffed::Pdf => Ok(base(DocumentKind::Pdf)),
        Sniffed::Svg => {
            if file_size > MAX_IMAGE_BYTES {
                return Err(format!(
                    "image is too large ({file_size} bytes, max {MAX_IMAGE_BYTES})"
                ));
            }
            *state.current_file.lock().unwrap() = Some((working, "image/svg+xml".to_string()));
            let mut result = base(DocumentKind::Image);
            result.format = Some("SVG".to_string());
            Ok(result)
        }
        Sniffed::Image { mime, format } => {
            if file_size > MAX_IMAGE_BYTES {
                return Err(format!(
                    "image is too large ({file_size} bytes, max {MAX_IMAGE_BYTES})"
                ));
            }
            let dims = image_dimensions(format, &head);
            let exif = if format == "JPEG" {
                read_exif(&working)
            } else {
                None
            };
            *state.current_file.lock().unwrap() = Some((working, mime.to_string()));
            let mut result = base(DocumentKind::Image);
            result.format = Some(format.to_string());
            result.width = dims.map(|d| d.0);
            result.height = dims.map(|d| d.1);
            result.exif = exif;
            Ok(result)
        }
        Sniffed::Zip => {
            let bytes = read_bounded(&working, MAX_PACKAGE_BYTES, "document package")?;
            // Presentations open in the native slide viewer, fed by the
            // guarded model parser (not the text-block payload).
            if is_pptx_package(&bytes) {
                let model = hippo_document::parse_pptx_model(&bytes)?;
                let mut result = base(DocumentKind::Pptx);
                result.presentation = Some(model);
                return Ok(result);
            }
            let parsed = parse_zip_package(&bytes, &kind_path)?;
            let mut result = base(parsed.kind);
            result.text = Some(parsed.corpus);
            result.word_blocks = parsed.blocks;
            result.table = parsed.table;
            Ok(result)
        }
        Sniffed::Text => {
            let bytes = read_bounded(&working, MAX_TEXT_BYTES, "text file")?;
            let text = decode_utf8_text(bytes)?;
            let path_kind = kind_for_path(&kind_path);
            *state.current_file.lock().unwrap() = None;
            match path_kind {
                DocumentKind::Csv => {
                    let parsed = parse_csv_document(&text, &kind_path);
                    let mut result = base(DocumentKind::Csv);
                    result.table = parsed.table;
                    // Corpus text stays server-side for indexing; the
                    // table itself is the viewer payload.
                    result.text = None;
                    Ok(result)
                }
                DocumentKind::Html => {
                    let blocks = hippo_document::parse_html_blocks(&text);
                    if blocks.is_empty() {
                        return Err("this HTML document contains no readable text".to_string());
                    }
                    let mut result = base(DocumentKind::Html);
                    result.word_blocks = blocks;
                    result.text = None;
                    Ok(result)
                }
                DocumentKind::Markdown | DocumentKind::Code => {
                    let kind = path_kind;
                    let language = (kind == DocumentKind::Code)
                        .then(|| language_for_path(&kind_path).map(str::to_string))
                        .flatten();
                    let mut result = base(kind);
                    result.language = language;
                    result.text = Some(text);
                    Ok(result)
                }
                _ => {
                    let mut result = base(DocumentKind::Text);
                    result.text = Some(text);
                    Ok(result)
                }
            }
        }
    }
}
