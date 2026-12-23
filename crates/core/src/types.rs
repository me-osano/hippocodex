//! Shared document types exchanged across the engine/storage/UI boundary.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::PathBuf;

/// Stable identifier for a document in the library.
pub type DocumentId = String;

/// Rendered tile edge length in pixels (high-zoom tiling).
pub const TILE_SIZE_PX: u32 = 512;

/// 0-based page index.
pub type PageIndex = u32;

/// Viewer routing kind for a stored/opened document. PDFs render through
/// the PDF engine; the other kinds are read as bounded files and rendered
/// by the corresponding frontend viewer. At open time the desktop backend
/// sniffs magic bytes (which win over extensions); at list time the kind
/// is derived from the path extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DocumentKind {
    #[default]
    Pdf,
    Markdown,
    Text,
    Code,
    Image,
    Word,
    Csv,
    Xlsx,
    Pptx,
    Epub,
    Html,
}

/// One rendered block of a Word document (text only — never HTML).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WordBlockKind {
    Paragraph,
    Heading,
    List,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WordBlock {
    pub kind: WordBlockKind,
    pub text: String,
}

/// One worksheet/table of a spreadsheet or CSV document (string cells;
/// formulas are shown as their cached values, formatting is dropped).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableSheet {
    pub name: String,
    pub rows: Vec<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableData {
    pub sheets: Vec<TableSheet>,
}

/// A parsed PowerPoint presentation (native viewer model; coordinates
/// are PDF points, colours `#rrggbb`, images are data URLs).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PresentationModel {
    pub width: f32,
    pub height: f32,
    pub slides: Vec<PresentationSlide>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PresentationSlide {
    pub number: u32,
    pub title: String,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub notes: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<Fill>,
    pub elements: Vec<SlideElement>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SlideElement {
    TextShape {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        rot: f32,
        flip_h: bool,
        flip_v: bool,
        geom: String,
        #[serde(default)]
        adj: Vec<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cust_path: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fill: Option<Fill>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        line: Option<LineStyle>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shadow: Option<Shadow>,
        text: TextBody,
    },
    Picture {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        rot: f32,
        flip_h: bool,
        flip_v: bool,
        geom: String,
        image: String,
        /// Source crop fractions [left, top, right, bottom].
        #[serde(default)]
        crop: [f32; 4],
        #[serde(default, skip_serializing_if = "Option::is_none")]
        line: Option<LineStyle>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shadow: Option<Shadow>,
    },
    Table {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        rot: f32,
        cols: Vec<f32>,
        rows: Vec<TableRow>,
    },
    Chart {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        rot: f32,
        chart: ChartModel,
    },
    Placeholder {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        rot: f32,
        label: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Fill {
    Solid {
        color: String,
        alpha: f32,
    },
    Gradient {
        gradient_kind: String,
        /// Degrees clockwise (linear only).
        angle: f32,
        stops: Vec<GradientStop>,
    },
    Blip {
        image: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GradientStop {
    pub pos: f32,
    pub color: String,
    pub alpha: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LineStyle {
    pub color: String,
    pub alpha: f32,
    pub width: f32,
    pub dash: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Shadow {
    pub dx: f32,
    pub dy: f32,
    pub blur: f32,
    pub color: String,
    pub alpha: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextBody {
    pub paras: Vec<TextPara>,
    /// "top" | "middle" | "bottom"
    pub anchor: String,
    /// [left, top, right, bottom] in points.
    pub insets: [f32; 4],
    /// normAutofit font scale (1.0 = 100%); PowerPoint shrinks text by
    /// this factor when it would overflow its box.
    #[serde(default = "default_one")]
    pub font_scale: f32,
    /// normAutofit line-spacing reduction fraction (0 = none).
    #[serde(default)]
    pub line_reduction: f32,
}

fn default_one() -> f32 {
    1.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextPara {
    pub runs: Vec<TextRun>,
    pub level: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bullet: Option<String>,
    pub align: String,
    #[serde(default)]
    pub rtl: bool,
    pub space_before: f32,
    pub space_after: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_spacing: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextRun {
    pub text: String,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    pub alpha: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    /// Baseline shift in percent (superscript > 0).
    pub baseline: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableRow {
    pub height: f32,
    pub cells: Vec<TableCell>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableCell {
    pub text: TextBody,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<Fill>,
    pub col_span: u32,
    pub row_span: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChartModel {
    /// "bar" | "line" | "pie" | "area" | "doughnut" | "other"
    pub kind: String,
    pub title: String,
    pub categories: Vec<String>,
    pub series: Vec<ChartSeries>,
    pub hole_size: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChartSeries {
    pub name: String,
    pub values: Vec<f64>,
    pub color: String,
}

impl DocumentKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            DocumentKind::Pdf => "pdf",
            DocumentKind::Markdown => "markdown",
            DocumentKind::Text => "text",
            DocumentKind::Code => "code",
            DocumentKind::Image => "image",
            DocumentKind::Word => "word",
            DocumentKind::Csv => "csv",
            DocumentKind::Xlsx => "xlsx",
            DocumentKind::Pptx => "pptx",
            DocumentKind::Epub => "epub",
            DocumentKind::Html => "html",
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            DocumentKind::Pdf => "PDF",
            DocumentKind::Markdown => "Markdown",
            DocumentKind::Text => "Text",
            DocumentKind::Code => "Code",
            DocumentKind::Image => "Image",
            DocumentKind::Word => "Word",
            DocumentKind::Csv => "CSV",
            DocumentKind::Xlsx => "Excel",
            DocumentKind::Pptx => "PowerPoint",
            DocumentKind::Epub => "EPUB",
            DocumentKind::Html => "HTML",
        }
    }
}

/// Extension-based kind derivation for listing stored documents. The
/// desktop backend's magic-byte sniffing is authoritative at open time.
pub fn kind_for_path(path: &std::path::Path) -> DocumentKind {
    match path
        .file_name()
        .and_then(|n| n.to_str())
        .map(|n| n.to_ascii_lowercase())
        .as_deref()
    {
        Some("makefile") | Some("dockerfile") | Some("cmakelists.txt") => {
            return DocumentKind::Code;
        }
        _ => {}
    }
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .as_deref()
    {
        Some("pdf") => DocumentKind::Pdf,
        Some("docx") => DocumentKind::Word,
        Some("csv") | Some("tsv") => DocumentKind::Csv,
        Some("xlsx") => DocumentKind::Xlsx,
        Some("pptx") => DocumentKind::Pptx,
        Some("epub") => DocumentKind::Epub,
        Some("html") | Some("htm") => DocumentKind::Html,
        Some("md") | Some("markdown") | Some("mkd") => DocumentKind::Markdown,
        Some("png") | Some("jpg") | Some("jpeg") | Some("gif") | Some("webp") | Some("bmp")
        | Some("svg") => DocumentKind::Image,
        Some("rs") | Some("js") | Some("mjs") | Some("cjs") | Some("ts") | Some("tsx")
        | Some("jsx") | Some("py") | Some("rb") | Some("java") | Some("c") | Some("h")
        | Some("cpp") | Some("cc") | Some("cxx") | Some("hpp") | Some("cs") | Some("go")
        | Some("php") | Some("sh") | Some("bash") | Some("zsh") | Some("fish") | Some("pl")
        | Some("pm") | Some("lua") | Some("r") | Some("sql") | Some("swift") | Some("kt")
        | Some("kts") | Some("scala") | Some("hs") | Some("lhs") | Some("ex") | Some("exs")
        | Some("erl") | Some("clj") | Some("css") | Some("scss") | Some("less") | Some("xml")
        | Some("xsl") | Some("vue") | Some("svelte") | Some("json") | Some("yaml")
        | Some("yml") | Some("toml") | Some("ini") | Some("cfg") | Some("dart")
        | Some("groovy") | Some("gradle") | Some("vim") | Some("el") | Some("lisp")
        | Some("ml") | Some("fs") | Some("vb") => DocumentKind::Code,
        _ => DocumentKind::Text,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PageSize {
    /// Page width in PDF points (1/72 inch), as stored in the PDF.
    pub width: f32,
    /// Page height in PDF points.
    pub height: f32,
}

impl PageSize {
    pub fn aspect(&self) -> f32 {
        if self.height > 0.0 {
            self.width / self.height
        } else {
            1.0
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocumentInfo {
    pub id: DocumentId,
    pub title: Option<String>,
    pub author: Option<String>,
    pub page_count: u32,
    pub page_sizes: Vec<PageSize>,
    pub needs_password: bool,
    pub source_path: Option<PathBuf>,
    #[serde(default)]
    pub kind: DocumentKind,
}

/// Enriched library row for the Library view: document metadata plus the
/// names of its collections/tags, its content-addressed blob reference
/// (when a managed copy exists), and soft-delete state.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryDocument {
    /// Content-hash identity: the library owns a managed copy of the bytes
    /// under this id. No filesystem path crosses to the frontend.
    pub id: DocumentId,
    #[serde(default)]
    pub kind: DocumentKind,
    pub title: Option<String>,
    pub author: Option<String>,
    /// Display name of the file as imported (never a path).
    pub original_name: String,
    pub page_count: u32,
    pub file_size: Option<i64>,
    pub needs_password: bool,
    pub created_at: i64,
    pub last_opened_at: i64,
    /// Unix seconds when moved to trash; None while in the library.
    pub deleted_at_unix: Option<i64>,
    /// Mean per-page extraction quality (0.0–1.0) when the document has
    /// been indexed; None until then.
    pub extraction_quality: Option<f64>,
    pub collections: Vec<String>,
    pub tags: Vec<String>,
    /// For Markdown documents without an explicit rename: the title
    /// derived from the document content (linked note title, else the
    /// first line of the indexed text), mirroring note titles. The
    /// frontend prefers it over the original filename when present.
    #[serde(default)]
    pub content_title: Option<String>,
    /// True when an editable note is linked to this document
    /// (`notes.document_id` — registered for Markdown documents). The
    /// library's Notes scope filter shows only these documents.
    #[serde(default)]
    pub has_linked_note: bool,
    /// Where the document came from: `"created"` for notes authored
    /// in Hippocodex (standalone `note:<uuid>` surrogate entries,
    /// whose synthesized `original_name` like `Untitled.md` carries
    /// no information), `"imported"` for files brought into the
    /// library — including Markdown twins edited as notes.
    #[serde(default)]
    pub origin: String,
}

/// A background job (currently: text indexing) tracked in storage so the
/// UI can show honest progress instead of guessing.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexJob {
    pub id: String,
    pub document_id: DocumentId,
    pub kind: String,
    /// "running" | "done" | "error"
    pub status: String,
    pub pages_done: u32,
    pub pages_total: u32,
    pub error: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// One library-wide search result. `page` is set for text hits;
/// title/author hits have no page.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibrarySearchHit {
    pub document_id: DocumentId,
    pub page: Option<u32>,
    pub snippet: String,
    /// Provenance: `"document"` (library document) or `"note"` (created note).
    #[serde(default)]
    pub kind: String,
    /// Display title when known at hit time (metadata-row and note hits).
    #[serde(default)]
    pub title: Option<String>,
    /// Post-rerank relevance score (higher is better); 0 on the LIKE fallback.
    #[serde(default)]
    pub score: f64,
    /// Char offsets into the hit page's stored text (chunk provenance);
    /// `None` for metadata/note/LIKE-fallback hits.
    #[serde(default)]
    pub char_start: Option<u32>,
    #[serde(default)]
    pub char_end: Option<u32>,
}

/// One named facet bucket (kind / collection / tag) with its count of
/// distinct documents among the current text matches.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FacetCount {
    pub name: String,
    pub count: u64,
}

/// Facet counts over the distinct documents matching a library
/// search (top matches, mirroring `search_library`'s result set).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SearchFacets {
    pub documents: u64,
    pub notes: u64,
    pub kinds: Vec<FacetCount>,
    pub collections: Vec<FacetCount>,
    pub tags: Vec<FacetCount>,
}

/// A created Markdown note: a first-class text record owned by the
/// library (not a document blob). Every save that changes the body
/// appends a revision; `revision` is the optimistic-concurrency token
/// for the next save.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Note {
    pub id: String,
    pub title: String,
    pub body: String,
    pub revision: u32,
    pub created_at: i64,
    pub updated_at: i64,
    /// Library document this note was registered from (Markdown
    /// documents get a linked editable note); None for created notes.
    #[serde(default)]
    pub document_id: Option<String>,
    /// Footer tags (previous-build parity); seeded from the linked
    /// document's tags at registration time.
    #[serde(default)]
    pub tags: Vec<String>,
}

/// List-row projection of a [`Note`] (no body).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NoteSummary {
    pub id: String,
    pub title: String,
    pub revision: u32,
    pub updated_at: i64,
    /// Linked library document id, when this note was registered from
    /// a Markdown document (see [`Note::document_id`]).
    #[serde(default)]
    pub document_id: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    /// Short plain-text snippet derived from the body after the title
    /// line (for note-list rows); empty for title-only notes.
    #[serde(default)]
    pub preview: String,
}

/// A rectangle in normalized page coordinates (0.0..=1.0 on each axis).
/// Annotations are stored this way so they stay correctly positioned at
/// every zoom level.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NormalizedRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

fn default_annotation_opacity() -> f64 {
    1.0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Annotation {
    pub id: String,
    pub document_id: DocumentId,
    pub page: PageIndex,
    pub kind: AnnotationKind,
    pub rect: NormalizedRect,
    /// CSS hex colour, e.g. "#7FD3FF".
    pub color: String,
    /// Annotation opacity 0..1 (highlight washes default below 1).
    #[serde(default = "default_annotation_opacity")]
    pub opacity: f64,
    pub text: Option<String>,
    /// User note attached to the mark (popup contents), distinct from
    /// `text` (the captured quote for selection marks).
    #[serde(default)]
    pub note: Option<String>,
    /// Marks created together from one selection share a group id
    /// (one row per line box); `None` for single-rectangle marks.
    #[serde(default)]
    pub group_id: Option<String>,
    /// Per-line quad geometry (spec corner order). Empty for legacy
    /// rows; renderers/exporters fall back to a quad from the rect.
    #[serde(default)]
    pub quads: Vec<NormalizedQuad>,
    /// Freehand stroke points (normalized display space) for
    /// `Drawing` marks; empty for every other kind.
    #[serde(default)]
    pub strokes: Vec<NormalizedPoint>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// One point of a freehand stroke, normalized display-space
/// coordinates (0..1 across the page, origin top-left).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NormalizedPoint {
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnnotationKind {
    Highlight,
    Underline,
    Strikethrough,
    Squiggly,
    Note,
    StickyNote,
    Drawing,
}

/// One quad of a markup annotation, normalized display-space corners
/// in PDF spec order: upper-left, upper-right, lower-left, lower-right
/// (y measured from the top, like `NormalizedRect`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NormalizedQuad {
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
    pub x3: f32,
    pub y3: f32,
    pub x4: f32,
    pub y4: f32,
}

impl NormalizedQuad {
    /// Axis-aligned quad from a rect (capture path when only rects exist).
    pub fn from_rect(r: &NormalizedRect) -> Self {
        Self {
            x1: r.x,
            y1: r.y,
            x2: r.x + r.width,
            y2: r.y,
            x3: r.x,
            y3: r.y + r.height,
            x4: r.x + r.width,
            y4: r.y + r.height,
        }
    }
}

/// An annotation embedded in the PDF file itself (created by another
/// tool): rendered by the engine, listed read-only in the Marks pane.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbeddedAnnotation {
    pub page: PageIndex,
    /// Lowercase kind key: highlight/underline/strikethrough/squiggly/
    /// note/drawing/stamp/caret.
    pub kind: String,
    /// Normalized display-space rect (crop- and rotation-aware).
    pub rect: NormalizedRect,
    /// QuadPoints when the file carries them (markup kinds), in the
    /// same normalized display space; empty when absent.
    #[serde(default)]
    pub quads: Vec<NormalizedQuad>,
    pub text: Option<String>,
}

/// One recognized word with its normalized box (fractions of the
/// rendered page image, origin top-left) and engine confidence 0..100.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OcrWord {
    pub text: String,
    pub confidence: f32,
    pub rect: NormalizedRect,
}

/// One recognized text line: joined word text, mean confidence, the
/// union box (normalized), and its words in reading order.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OcrLine {
    pub text: String,
    pub confidence: f32,
    pub rect: NormalizedRect,
    pub words: Vec<OcrWord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReadingPosition {
    pub page: PageIndex,
    /// Render scale (1.0 = 100%).
    pub zoom: f32,
    /// Vertical scroll offset within the page content, in pixels.
    pub scroll_offset: f32,
}

/// One row of a PDF outline (table of contents), flattened depth-first.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutlineItem {
    pub title: String,
    /// Target page when the entry has a destination we can resolve.
    pub page: Option<PageIndex>,
    /// Nesting depth (0 = top level).
    pub level: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Bookmark {
    pub id: String,
    pub document_id: DocumentId,
    pub page: PageIndex,
    pub label: Option<String>,
    pub created_at: i64,
}

/// One visual line of extracted text with its normalized bounding rect
/// (relative to the unrotated page). Drives the selectable text layer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextLine {
    pub rect: NormalizedRect,
    pub text: String,
    /// Per-character boxes (normalized, same space as `rect`) whose
    /// concatenation is `text` — drives precise pointer hit-testing
    /// for custom selection. Empty for legacy/unknown sources.
    #[serde(default)]
    pub chars: Vec<TextChar>,
}

/// One character of a `TextLine` with its normalized box.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextChar {
    pub rect: NormalizedRect,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchHit {
    pub page: PageIndex,
    /// Character offset of the match within the page text.
    pub offset: usize,
    /// Surrounding context shown in results.
    pub snippet: String,
}

impl fmt::Display for PageSize {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}x{}pt", self.width, self.height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aspect_handles_degenerate_page() {
        assert_eq!(
            PageSize {
                width: 612.0,
                height: 0.0
            }
            .aspect(),
            1.0
        );
        assert!(
            (PageSize {
                width: 612.0,
                height: 792.0
            }
            .aspect()
                - 0.7727)
                .abs()
                < 0.001
        );
    }
}
