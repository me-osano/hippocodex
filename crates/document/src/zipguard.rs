//! Guarded ZIP part extraction shared by the Office/EPUB parsers.
//!
//! The central directory is validated *before* anything is inflated:
//! entry count, per-entry and total declared sizes, expansion ratio,
//! compression method, and encryption are all refused up front. Only
//! allow-listed parts are inflated, each capped in memory. The text
//! parsers never inflate media/fonts/embedded objects; the
//! presentation parser opts into larger media caps via
//! [`extract_parts_with_limits`] (its model-level media budget still
//! applies on top).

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

/// Resource limits for [`extract_parts_with_limits`]. The defaults
/// reproduce [`extract_parts`] exactly.
pub struct ExtractLimits {
    /// Per-part inflated cap when `part_cap` returns `None`.
    pub max_part_bytes: usize,
    /// Total inflated bytes across all extracted parts.
    pub max_extracted_bytes: usize,
    /// Total declared (central-directory) bytes across all entries.
    pub max_total_declared_bytes: u64,
    /// When true, entries the caller never inflates (e.g. embedded
    /// video in a deck) skip the per-entry size/ratio/method checks —
    /// they are never read, so only the declared-total cap applies.
    pub skip_non_candidate_checks: bool,
}

impl Default for ExtractLimits {
    fn default() -> Self {
        Self {
            max_part_bytes: MAX_PART_BYTES,
            max_extracted_bytes: MAX_EXTRACTED_BYTES,
            max_total_declared_bytes: MAX_TOTAL_DECLARED_BYTES,
            skip_non_candidate_checks: false,
        }
    }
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
    extract_parts_with_limits(
        bytes,
        label,
        allow,
        required,
        &ExtractLimits::default(),
        &|_| None,
    )
}

/// Like [`extract_parts`] with caller-tuned limits: `part_cap(name)`
/// may raise (or lower) the per-part inflated cap for specific parts
/// (e.g. presentation media), within the overall extracted/total caps.
pub fn extract_parts_with_limits(
    bytes: &[u8],
    label: &str,
    allow: &dyn Fn(&str) -> bool,
    required: &[&str],
    limits: &ExtractLimits,
    part_cap: &dyn Fn(&str) -> Option<usize>,
) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut archive = ZipArchive::new(Cursor::new(bytes))
        .map_err(|_| format!("this does not look like a readable {label}"))?;
    if archive.len() > MAX_ARCHIVE_ENTRIES {
        return Err(format!(
            "this document holds more than {MAX_ARCHIVE_ENTRIES} entries and cannot be opened safely"
        ));
    }
    let mut declared_total = 0u64;
    let mut candidates: Vec<(usize, String, u64, usize)> = Vec::new();
    for index in 0..archive.len() {
        let file = archive
            .by_index(index)
            .map_err(|_| format!("this {label} has a damaged directory"))?;
        let name = normalize_name(file.name().ok().as_deref().unwrap_or(""));
        let size = file.size();
        let compressed = file.compressed_size();
        let candidate = !name.is_empty() && name.len() <= 512 && allow(&name);
        if limits.skip_non_candidate_checks && !candidate {
            declared_total = declared_total.saturating_add(size);
            if declared_total > limits.max_total_declared_bytes {
                return Err("this document declares more data than is safe to open".into());
            }
            continue;
        }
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
        if declared_total > limits.max_total_declared_bytes {
            return Err("this document declares more data than is safe to open".into());
        }
        if candidate {
            let cap = part_cap(&name).unwrap_or(limits.max_part_bytes);
            candidates.push((index, name, size, cap));
        }
    }
    candidates.sort_by(|a, b| a.1.cmp(&b.1));
    let mut parts: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut remaining = limits.max_extracted_bytes;
    for (index, name, declared, cap) in candidates {
        if declared > cap as u64 {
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
            .take(cap as u64 + 1)
            .read_to_end(&mut data)
            .map_err(|_| format!("could not read part '{name}'"))?;
        if read > cap {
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
