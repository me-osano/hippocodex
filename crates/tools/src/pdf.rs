//! PDF manipulation on raw bytes via lopdf: merge, split, organize,
//! rotate, compress, and text extraction. Everything is in-memory;
//! encrypted documents are rejected up-front.

use crate::{MAX_FILES, MAX_PAGES};
use lopdf::{Dictionary, Document, Object, ObjectId};
use std::collections::{HashMap, HashSet};
use std::io::Cursor;

fn load_pdf(bytes: &[u8]) -> Result<Document, String> {
    let doc =
        Document::load_from(Cursor::new(bytes)).map_err(|e| format!("could not parse PDF: {e}"))?;
    if doc.is_encrypted() {
        return Err("encrypted PDFs are not supported by document tools".to_string());
    }
    Ok(doc)
}

fn save_pdf(doc: &mut Document) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    doc.save_to(&mut out)
        .map_err(|e| format!("could not write PDF: {e}"))?;
    Ok(out)
}

pub fn pdf_page_count(bytes: &[u8]) -> Result<u32, String> {
    let doc = load_pdf(bytes)?;
    Ok(doc.get_pages().len() as u32)
}

/// Copy reachable objects from `src` into `target`, remapping references.
/// Each source gets a fresh copier, so shared resources are duplicated per
/// source document (correct, occasionally larger than a deduplicating merge).
struct Copier<'a> {
    src: &'a Document,
    target: &'a mut Document,
    map: HashMap<ObjectId, ObjectId>,
}

impl Copier<'_> {
    fn copy_object(&mut self, id: ObjectId) -> Result<ObjectId, String> {
        if let Some(&mapped) = self.map.get(&id) {
            return Ok(mapped);
        }
        let new_id = self.target.new_object_id();
        self.map.insert(id, new_id);
        let obj = self
            .src
            .get_object(id)
            .map_err(|e| format!("could not read PDF object: {e}"))?
            .clone();
        let remapped = self.remap(&obj)?;
        self.target.set_object(new_id, remapped);
        Ok(new_id)
    }

    fn remap(&mut self, obj: &Object) -> Result<Object, String> {
        match obj {
            Object::Reference(id) => Ok(Object::Reference(self.copy_object(*id)?)),
            Object::Dictionary(dict) => {
                let mut out = Dictionary::new();
                for (key, value) in dict.iter() {
                    let mapped = self.remap(value)?;
                    out.set(key.clone(), mapped);
                }
                Ok(Object::Dictionary(out))
            }
            Object::Array(items) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    out.push(self.remap(item)?);
                }
                Ok(Object::Array(out))
            }
            Object::Stream(stream) => {
                let mut out = stream.clone();
                let mut dict = Dictionary::new();
                for (key, value) in stream.dict.iter() {
                    let mapped = self.remap(value)?;
                    dict.set(key.clone(), mapped);
                }
                out.dict = dict;
                Ok(Object::Stream(out))
            }
            other => Ok(other.clone()),
        }
    }
}

/// Inheritable page attributes (nearest ancestor wins), raw from `src`.
fn inherited_attrs(src: &Document, page_id: ObjectId) -> Vec<(Vec<u8>, Object)> {
    let keys: [&[u8]; 4] = [b"Resources", b"MediaBox", b"CropBox", b"Rotate"];
    let mut found: Vec<(Vec<u8>, Object)> = Vec::new();
    let mut seen: HashSet<Vec<u8>> = HashSet::new();
    let mut current = Some(page_id);
    while let Some(id) = current {
        let Ok(dict) = src.get_dictionary(id) else {
            break;
        };
        for key in keys {
            if !seen.contains(key)
                && let Ok(value) = dict.get(key)
            {
                found.push((key.to_vec(), value.clone()));
                seen.insert(key.to_vec());
            }
        }
        current = dict.get(b"Parent").and_then(Object::as_reference).ok();
    }
    found
}

/// Build a new document containing the given pages (1-based, in order)
/// copied from the given sources.
fn new_document_with_pages(sources: &[(&Document, Vec<u32>)]) -> Result<Document, String> {
    let mut target = Document::new();
    let pages_id = target.new_object_id();
    let catalog_id = target.new_object_id();
    {
        let mut pages_dict = Dictionary::new();
        pages_dict.set("Type", Object::Name(b"Pages".to_vec()));
        pages_dict.set("Kids", Object::Array(Vec::new()));
        pages_dict.set("Count", Object::Integer(0));
        target.set_object(pages_id, Object::Dictionary(pages_dict));
        let mut catalog = Dictionary::new();
        catalog.set("Type", Object::Name(b"Catalog".to_vec()));
        catalog.set("Pages", Object::Reference(pages_id));
        target.set_object(catalog_id, Object::Dictionary(catalog));
    }
    target.trailer.set("Root", Object::Reference(catalog_id));

    let mut kids: Vec<Object> = Vec::new();
    for (src, page_numbers) in sources {
        let pages_map = src.get_pages();
        let mut copier = Copier {
            src,
            target: &mut target,
            map: HashMap::new(),
        };
        for &page_number in page_numbers {
            let Some(&src_page_id) = pages_map.get(&page_number) else {
                return Err(format!("page {page_number} is out of range"));
            };
            let inherited = inherited_attrs(src, src_page_id);
            let new_page_id = copier.copy_object(src_page_id)?;
            let inherited_mapped: Vec<(Vec<u8>, Object)> = inherited
                .into_iter()
                .map(|(k, v)| {
                    let mapped = copier.remap(&v)?;
                    Ok((k, mapped))
                })
                .collect::<Result<Vec<_>, String>>()?;
            let page_obj = copier
                .target
                .get_object_mut(new_page_id)
                .map_err(|e| format!("could not fix copied page: {e}"))?;
            let dict = page_obj
                .as_dict_mut()
                .map_err(|_| "copied page is not a dictionary".to_string())?;
            dict.set("Parent", Object::Reference(pages_id));
            for (key, value) in inherited_mapped {
                if !dict.has(&key) {
                    dict.set(key, value);
                }
            }
            kids.push(Object::Reference(new_page_id));
        }
    }
    let count = kids.len() as i64;
    let pages_obj = target
        .get_object_mut(pages_id)
        .map_err(|e| format!("could not finish pages tree: {e}"))?;
    let pages_dict = pages_obj
        .as_dict_mut()
        .map_err(|_| "pages root is not a dictionary".to_string())?;
    pages_dict.set("Kids", Object::Array(kids));
    pages_dict.set("Count", Object::Integer(count));
    Ok(target)
}

pub fn merge_pdfs(inputs: &[Vec<u8>]) -> Result<Vec<u8>, String> {
    if inputs.is_empty() {
        return Err("choose at least one PDF to merge".to_string());
    }
    if inputs.len() > MAX_FILES {
        return Err(format!("too many files to merge (max {MAX_FILES})"));
    }
    let mut docs: Vec<Document> = Vec::with_capacity(inputs.len());
    let mut total_pages: u32 = 0;
    for bytes in inputs {
        let doc = load_pdf(bytes)?;
        total_pages = total_pages.saturating_add(doc.get_pages().len() as u32);
        if total_pages > MAX_PAGES {
            return Err(format!(
                "combined document is too large (max {MAX_PAGES} pages)"
            ));
        }
        docs.push(doc);
    }
    let sources: Vec<(&Document, Vec<u32>)> = docs
        .iter()
        .map(|doc| {
            let pages: Vec<u32> = (1..=doc.get_pages().len() as u32).collect();
            (doc, pages)
        })
        .collect();
    let mut merged = new_document_with_pages(&sources)?;
    save_pdf(&mut merged)
}

pub fn split_pdf(bytes: &[u8], ranges: &[(u32, u32)]) -> Result<Vec<Vec<u8>>, String> {
    let doc = load_pdf(bytes)?;
    let total = doc.get_pages().len() as u32;
    if ranges.is_empty() || ranges.len() > crate::MAX_OUTPUTS {
        return Err("choose between 1 and 500 output ranges".to_string());
    }
    let mut out = Vec::with_capacity(ranges.len());
    for &(start, end) in ranges {
        if start == 0 || end < start || end > total {
            return Err(format!(
                "range {start}-{end} is outside the document (1-{total})"
            ));
        }
        let pages: Vec<u32> = (start..=end).collect();
        let mut part = new_document_with_pages(&[(&doc, pages)])?;
        out.push(save_pdf(&mut part)?);
    }
    Ok(out)
}

/// Reorder/keep pages (`order` = original 1-based numbers in new sequence)
/// and apply per-page clockwise quarter-turn deltas.
pub fn organize_pdf(
    bytes: &[u8],
    order: &[u32],
    rotations: &[(u32, u8)],
) -> Result<Vec<u8>, String> {
    let doc = load_pdf(bytes)?;
    let total = doc.get_pages().len() as u32;
    if order.is_empty() {
        return Err("keep at least one page".to_string());
    }
    let mut seen = HashSet::new();
    for &page in order {
        if page == 0 || page > total {
            return Err(format!("page {page} is out of range (1-{total})"));
        }
        if !seen.insert(page) {
            return Err(format!("page {page} appears twice"));
        }
    }
    for &(page, _) in rotations {
        if !seen.contains(&page) {
            return Err(format!("rotation refers to removed page {page}"));
        }
    }
    let mut target = new_document_with_pages(&[(&doc, order.to_vec())])?;
    let new_pages = target.get_pages();
    for &(original_page, quarters) in rotations {
        let Some(position) = order.iter().position(|&p| p == original_page) else {
            continue;
        };
        let Some(&page_id) = new_pages.get(&((position + 1) as u32)) else {
            continue;
        };
        let page_obj = target
            .get_object_mut(page_id)
            .map_err(|e| format!("could not rotate page: {e}"))?;
        let dict = page_obj
            .as_dict_mut()
            .map_err(|_| "page is not a dictionary".to_string())?;
        let current = dict.get(b"Rotate").and_then(Object::as_i64).unwrap_or(0);
        let next = (current + i64::from(quarters % 4) * 90).rem_euclid(360);
        dict.set("Rotate", Object::Integer(next));
    }
    save_pdf(&mut target)
}

pub fn compress_pdf(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut doc = load_pdf(bytes)?;
    doc.compress();
    doc.prune_objects();
    save_pdf(&mut doc)
}

pub fn pdf_to_text(bytes: &[u8]) -> Result<String, String> {
    // Shared lopdf extraction loop (hippo-document); encrypted PDFs
    // are rejected there with the tools' wording preserved by mapping.
    let pages = hippo_document::lopdf_text::page_texts(bytes).map_err(|e| {
        e.replace(
            "encrypted PDFs are not supported",
            "encrypted PDFs are not supported by document tools",
        )
    })?;
    let pages: Vec<String> = pages.iter().map(|t| t.trim().to_string()).collect();
    Ok(pages.join("\n\n"))
}

fn is_heading_candidate(line: &str) -> bool {
    let trimmed = line.trim();
    let len = trimmed.chars().count();
    if !(3..=90).contains(&len) || trimmed.ends_with(['.', ',', ';', ':']) {
        return false;
    }
    let alpha: Vec<char> = trimmed.chars().filter(|c| c.is_alphabetic()).collect();
    if alpha.len() < 3 {
        return false;
    }
    let upper = alpha.iter().filter(|c| c.is_uppercase()).count();
    let upper_ratio = upper as f64 / alpha.len() as f64;
    if upper_ratio > 0.7 {
        return true;
    }
    // Title-case-ish: most words start uppercase.
    let words: Vec<&str> = trimmed.split_whitespace().collect();
    words.len() >= 2
        && words
            .iter()
            .filter(|w| w.chars().next().is_some_and(|c| c.is_uppercase()))
            .count()
            * 100
            >= words.len() * 80
}

fn strip_bullet(line: &str) -> &str {
    for prefix in ["- ", "* ", "• ", "· "] {
        if let Some(rest) = line.strip_prefix(prefix) {
            return rest.trim();
        }
    }
    line
}

/// Heuristic Markdown from extracted page texts: paragraph joining,
/// ALL-CAPS/Title-Case short lines become headings, bullets normalized.
pub fn text_to_markdown(pages: &[String]) -> String {
    let mut out = String::new();
    let mut paragraph: Vec<String> = Vec::new();
    let flush = |out: &mut String, paragraph: &mut Vec<String>| {
        if !paragraph.is_empty() {
            out.push_str(&paragraph.join(" "));
            out.push_str("\n\n");
            paragraph.clear();
        }
    };
    for (index, page) in pages.iter().enumerate() {
        if index > 0 {
            flush(&mut out, &mut paragraph);
        }
        for raw_line in page.lines() {
            let line = raw_line.trim();
            if line.is_empty() {
                flush(&mut out, &mut paragraph);
            } else if paragraph.is_empty() && is_heading_candidate(line) {
                let alpha_upper = line
                    .chars()
                    .filter(|c| c.is_alphabetic() && c.is_uppercase())
                    .count() as f64
                    / line.chars().filter(|c| c.is_alphabetic()).count().max(1) as f64;
                let level = if alpha_upper > 0.7 { "#" } else { "##" };
                out.push_str(&format!("{level} {line}\n\n"));
            } else if strip_bullet(line) != line {
                flush(&mut out, &mut paragraph);
                out.push_str(&format!("- {}\n", strip_bullet(line)));
            } else {
                paragraph.push(line.to_string());
            }
        }
        flush(&mut out, &mut paragraph);
    }
    let trimmed = out.trim();
    if trimmed.is_empty() {
        String::new()
    } else {
        format!("{trimmed}\n")
    }
}

pub fn pdf_to_markdown(bytes: &[u8]) -> Result<String, String> {
    let pages = hippo_document::lopdf_text::page_texts(bytes).map_err(|e| {
        e.replace(
            "encrypted PDFs are not supported",
            "encrypted PDFs are not supported by document tools",
        )
    })?;
    Ok(text_to_markdown(&pages))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minimal_pdf(pages: u32, prefix: &str) -> Vec<u8> {
        let mut objects: Vec<String> = Vec::new();
        // 1: catalog, 2: pages, 3: font, then per-page: page obj + content.
        let kids: Vec<String> = (0..pages).map(|i| format!("{} 0 R", 4 + i * 2)).collect();
        objects.push("<< /Type /Catalog /Pages 2 0 R >>".to_string());
        objects.push(format!(
            "<< /Type /Pages /Kids [{}] /Count {} >>",
            kids.join(" "),
            pages
        ));
        objects.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string());
        for i in 0..pages {
            let content = format!("BT /F1 24 Tf 100 700 Td ({}{}) Tj ET", prefix, i + 1);
            objects.push(format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents {} 0 R /Resources << /Font << /F1 3 0 R >> >> >>",
                5 + i * 2
            ));
            objects.push(format!(
                "<< /Length {} >>\nstream\n{}\nendstream",
                content.len(),
                content
            ));
        }
        let mut pdf = String::from("%PDF-1.4\n");
        let mut offsets = Vec::new();
        for (i, obj) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.push_str(&format!("{} 0 obj\n{}\nendobj\n", i + 1, obj));
        }
        let xref_pos = pdf.len();
        pdf.push_str(&format!("xref\n0 {}\n", objects.len() + 1));
        pdf.push_str("0000000000 65535 f \n");
        for offset in &offsets {
            pdf.push_str(&format!("{offset:010} 00000 n \n"));
        }
        pdf.push_str(&format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n",
            objects.len() + 1
        ));
        pdf.into_bytes()
    }

    #[test]
    fn merge_split_organize_round_trip() {
        let a = minimal_pdf(2, "A");
        let b = minimal_pdf(1, "B");
        let merged = merge_pdfs(&[a.clone(), b]).unwrap();
        assert_eq!(pdf_page_count(&merged).unwrap(), 3);
        let parts = split_pdf(&merged, &[(1, 2), (3, 3)]).unwrap();
        assert_eq!(parts.len(), 2);
        assert_eq!(pdf_page_count(&parts[0]).unwrap(), 2);
        assert_eq!(pdf_page_count(&parts[1]).unwrap(), 1);
        let organized = organize_pdf(&merged, &[3, 1], &[(1, 1)]).unwrap();
        assert_eq!(pdf_page_count(&organized).unwrap(), 2);
        let text = pdf_to_text(&organized).unwrap();
        assert!(text.contains("B1"), "{text}");
        assert!(text.contains("A1"), "{text}");
        assert!(!text.contains("A2"), "{text}");
    }

    #[test]
    fn compress_keeps_pages() {
        let pdf = minimal_pdf(2, "A");
        let out = compress_pdf(&pdf).unwrap();
        assert_eq!(pdf_page_count(&out).unwrap(), 2);
    }

    #[test]
    fn markdown_heuristic_headings_and_lists() {
        let pages = vec![
            "QUICK BROWN FOX\n\nThe quick brown fox jumps.\n- first item\n- second item\n"
                .to_string(),
        ];
        let md = text_to_markdown(&pages);
        assert!(md.starts_with("# QUICK BROWN FOX"), "{md}");
        assert!(md.contains("- first item"), "{md}");
        assert!(md.contains("The quick brown fox jumps."), "{md}");
    }
}
