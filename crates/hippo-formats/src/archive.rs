//! Guarded ZIP opening/reading: entry-name validation and per-part
//! size caps before anything is decompressed for parsing.

use std::io::{Cursor, Read};

use zip::ZipArchive;

const MAX_ENTRIES: usize = 2000;
const MAX_PART_BYTES: u64 = 16 * 1024 * 1024;
const MAX_TOTAL_BYTES: u64 = 128 * 1024 * 1024;

pub(crate) type ZResult<T> = Result<T, String>;

pub(crate) fn open_zip(bytes: &[u8]) -> ZResult<ZipArchive<Cursor<&[u8]>>> {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    if archive.len() > MAX_ENTRIES {
        return Err("too many zip entries".into());
    }
    let mut total: u64 = 0;
    for i in 0..archive.len() {
        let entry = archive.by_index(i).map_err(|e| e.to_string())?;
        let name = entry.name();
        if name.is_empty() || name.starts_with('/') || name.split('/').any(|c| c == "..") {
            return Err(format!("unsafe zip entry name: {name}"));
        }
        total = total.saturating_add(entry.size());
        if total > MAX_TOTAL_BYTES {
            return Err("zip uncompressed size exceeds cap".into());
        }
    }
    Ok(archive)
}

pub(crate) fn read_entry(archive: &mut ZipArchive<Cursor<&[u8]>>, name: &str) -> ZResult<Vec<u8>> {
    let mut entry = archive.by_name(name).map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    entry
        .by_ref()
        .take(MAX_PART_BYTES + 1)
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    if buf.len() as u64 > MAX_PART_BYTES {
        return Err(format!("zip part {name} exceeds size cap"));
    }
    Ok(buf)
}

pub(crate) fn normalize_path(p: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for comp in p.split('/') {
        match comp {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            c => parts.push(c),
        }
    }
    parts.join("/")
}
