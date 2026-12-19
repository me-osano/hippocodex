//! Document tools: pure byte-in/byte-out converters and PDF surgery.
//!
//! Every function takes document bytes (and parameters) and returns new
//! document bytes or structured text. Nothing here reads paths, writes
//! files, touches the network, or shells out — the desktop shell owns
//! file selection, destination guards, and dialogues. Encrypted PDFs are
//! rejected by every PDF tool.

pub mod annotated;
pub mod convert;
pub mod layout;
pub mod pdf;

pub use annotated::export_annotated_pdf;

/// Hard limits enforced across tools (mirrored by the desktop shell).
pub const MAX_INPUT_BYTES: u64 = 128 * 1024 * 1024;
pub const MAX_TOTAL_INPUT_BYTES: u64 = 200 * 1024 * 1024;
pub const MAX_FILES: usize = 64;
pub const MAX_PAGES: u32 = 5000;
pub const MAX_OUTPUTS: usize = 500;
pub const MAX_JPEG_BYTES: u64 = 32 * 1024 * 1024;

pub use convert::{
    docx_to_pdf, images_to_pdf, images_to_pdf_streaming, markdown_to_pdf, png_to_jpeg, rgb_to_jpeg,
};
pub use pdf::{
    CompressLevel, CompressOptions, add_page_numbers_pdf, compress_pdf, compress_pdf_options,
    merge_pdfs, merge_pdfs_streaming, organize_pdf, pdf_page_count, pdf_to_markdown, pdf_to_text,
    split_pdf, watermark_pdf,
};
