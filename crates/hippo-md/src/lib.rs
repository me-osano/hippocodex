//! Hippocodex v2 Markdown: the single parser for standalone `.md` files,
//! notes import, export validation, and FTS text extraction (NOTESEDITOR
//! §1). pulldown-cmark (GFM options pinned) -> sanitised block tree.
//! Raw HTML is allow-list sanitised (`html` module); there is no HTML sink.

pub mod highlight;
pub mod html;
pub mod model;
pub mod parser;

use pulldown_cmark::HeadingLevel;

pub use highlight::{Segment, highlight_code};
pub use model::{
    Align, Block, ListItem, MdDocument, Span, blocks_plain_text, document_plain_text,
    spans_plain_text,
};
pub use parser::parse_markdown;

// Keep HeadingLevel referenced for downstream users of Heading blocks.
pub type Level = HeadingLevel;
