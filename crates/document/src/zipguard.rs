//! Guarded ZIP part extraction shared by the Office/EPUB parsers.
//!
//! The central directory is validated *before* anything is inflated:
//! entry count, per-entry and total declared sizes, expansion ratio,
//! compression method, and encryption are all refused up front. Only
//! allow-listed parts are inflated, each capped in memory. Media,
//! fonts and embedded objects are never inflated.

use std::collections::BTreeMap;
use std::io::{Cursor, Read};
use zip::CompressionMethod;
use zip::ZipArchive;

/// Entries in a normal Office/EPUB package are few; huge directories are refused.
pub const MAX_ARCHIVE_ENTRIES: usize = 4096;
/// Most bytes any single entry may claim in the central directory.
pub const MAX_ENTRY_BYTES: u64 = 32 * 1024 * 1024;
/// Most bytes every declared entry may claim in total.
pub const MAX_TOTAL_DECLARED_BYTES: u64 = 128 * 1024 * 1024;
/// Deflate cannot expand much past ~1032:1; this sits just above that.
pub const MAX_RATIO: u64 = 1100;
/// Most bytes one extracted part (e.g. a worksheet or chapter) may occupy.
pub const MAX_PART_BYTES: usize = 8 * 1024 * 1024;
/// Most bytes all extracted parts may occupy together.
pub const MAX_EXTRACTED_BYTES: usize = 32 * 1024 * 1024;

fn normalize_name(name: &str) -> String {
    name.replace('\\', "/")
        .trim_start_matches('/')
        .to_ascii_lowercase()
}

/// Validate `bytes` as a ZIP package for `label` (e.g. "Word document"),
/// then inflate only parts for which `allow(normalized_name)` is true.
/// Every name in `required` must be present among the extracted parts.
pub fn extract_parts(
    bytes: &[u8],
    label: &str,
    allow: &dyn Fn(&str) -> bool,
    required: &[&str],
) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut archive = ZipArchive::new(Cursor::new(bytes))
        .map_err(|_| format!("this does not look like a readable {label}"))?;
    if archive.len() > MAX_ARCHIVE_ENTRIES {
        return Err(format!(
            "this document holds more than {MAX_ARCHIVE_ENTRIES} entries and cannot be opened safely"
        ));
    }
    let mut declared_total = 0u64;
    let mut candidates: Vec<(usize, String, u64)> = Vec::new();
    for index in 0..archive.len() {
        let file = archive
            .by_index(index)
            .map_err(|_| format!("this {label} has a damaged directory"))?;
        let name = normalize_name(file.name().ok().as_deref().unwrap_or(""));
        let size = file.size();
        let compressed = file.compressed_size();
        if file.encrypted() {
            return Err(format!(
                "this {label} is password-protected and cannot be read"
            ));
        }
        if !matches!(
            file.compression(),
            CompressionMethod::Stored | CompressionMethod::Deflated
        ) {
            return Err(format!(
                "this {label} uses a compression method Hippocodex cannot open safely"
            ));
        }
        if size > MAX_ENTRY_BYTES || compressed > MAX_ENTRY_BYTES {
            return Err("an entry in this document claims too much memory".into());
        }
        if compressed > 0 && size > compressed.saturating_mul(MAX_RATIO) {
            return Err("an entry in this document expands implausibly far".into());
        }
        if file.compression() == CompressionMethod::Stored && size != compressed {
            return Err("this document has inconsistent entry sizes".into());
        }
        declared_total = declared_total.saturating_add(size);
        if declared_total > MAX_TOTAL_DECLARED_BYTES {
            return Err("this document declares more data than is safe to open".into());
        }
        if !name.is_empty() && name.len() <= 512 && allow(&name) {
            candidates.push((index, name, size));
        }
    }
    candidates.sort_by(|a, b| a.1.cmp(&b.1));
    let mut parts: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut remaining = MAX_EXTRACTED_BYTES;
    for (index, name, declared) in candidates {
        if declared > MAX_PART_BYTES as u64 {
            return Err(format!("the {label} part '{name}' is too large to hold"));
        }
        if (declared as usize) > remaining {
            return Err("this document declares more data than is safe to open".into());
        }
        let file = archive
            .by_index(index)
            .map_err(|_| format!("this {label} has a damaged part"))?;
        let mut data = Vec::new();
        let read = file
            .take(MAX_PART_BYTES as u64 + 1)
            .read_to_end(&mut data)
            .map_err(|_| format!("could not read part '{name}'"))?;
        if read > MAX_PART_BYTES {
            return Err(format!("the {label} part '{name}' is too large to hold"));
        }
        if read as u64 != declared {
            return Err(format!("part '{name}' changed size while unpacking"));
        }
        remaining -= read;
        parts.insert(name, data);
    }
    for req in required {
        if !parts.contains_key(*req) {
            return Err(format!(
                "this file does not contain a readable {label} body"
            ));
        }
    }
    Ok(parts)
}
