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
        let remapped = self.remap_owned(obj)?;
        self.target.set_object(new_id, remapped);
        Ok(new_id)
    }

    /// Consume the (already cloned-from-source) object, moving
    /// sub-objects instead of cloning stream bytes a second time.
    fn remap_owned(&mut self, obj: Object) -> Result<Object, String> {
        match obj {
            Object::Reference(id) => Ok(Object::Reference(self.copy_object(id)?)),
            Object::Dictionary(dict) => {
                let mut out = Dictionary::new();
                for (key, value) in dict {
                    let mapped = self.remap_owned(value)?;
                    out.set(key, mapped);
                }
                Ok(Object::Dictionary(out))
            }
            Object::Array(items) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    out.push(self.remap_owned(item)?);
                }
                Ok(Object::Array(out))
            }
            Object::Stream(mut stream) => {
                let dict_obj = std::mem::replace(&mut stream.dict, Dictionary::new());
                if let Object::Dictionary(remapped) =
                    self.remap_owned(Object::Dictionary(dict_obj))?
                {
                    stream.dict = remapped;
                }
                Ok(Object::Stream(stream))
            }
            other => Ok(other),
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

/// Fresh skeleton document (catalog + empty Pages node); returns the
/// document and the Pages object id to append page kids into.
fn empty_pages_document() -> (Document, ObjectId) {
    let mut target = Document::new();
    let pages_id = target.new_object_id();
    let catalog_id = target.new_object_id();
    let mut pages_dict = Dictionary::new();
    pages_dict.set("Type", Object::Name(b"Pages".to_vec()));
    pages_dict.set("Kids", Object::Array(Vec::new()));
    pages_dict.set("Count", Object::Integer(0));
    target.set_object(pages_id, Object::Dictionary(pages_dict));
    let mut catalog = Dictionary::new();
    catalog.set("Type", Object::Name(b"Catalog".to_vec()));
    catalog.set("Pages", Object::Reference(pages_id));
    target.set_object(catalog_id, Object::Dictionary(catalog));
    target.trailer.set("Root", Object::Reference(catalog_id));
    (target, pages_id)
}

/// Copy `page_numbers` (1-based) from `src` into `target`, appending
/// the new page references to `kids`.
fn append_source_pages(
    target: &mut Document,
    pages_id: ObjectId,
    src: &Document,
    page_numbers: &[u32],
    kids: &mut Vec<Object>,
) -> Result<(), String> {
    let pages_map = src.get_pages();
    let mut copier = Copier {
        src,
        target,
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
                let mapped = copier.remap_owned(v)?;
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
    Ok(())
}

fn finish_pages_tree(
    target: &mut Document,
    pages_id: ObjectId,
    kids: Vec<Object>,
) -> Result<(), String> {
    let count = kids.len() as i64;
    let pages_obj = target
        .get_object_mut(pages_id)
        .map_err(|e| format!("could not finish pages tree: {e}"))?;
    let pages_dict = pages_obj
        .as_dict_mut()
        .map_err(|_| "pages root is not a dictionary".to_string())?;
    pages_dict.set("Kids", Object::Array(kids));
    pages_dict.set("Count", Object::Integer(count));
    Ok(())
}

/// Build a new document containing the given pages (1-based, in order)
/// copied from the given sources.
fn new_document_with_pages(sources: &[(&Document, Vec<u32>)]) -> Result<Document, String> {
    let (mut target, pages_id) = empty_pages_document();
    let mut kids: Vec<Object> = Vec::new();
    for (src, page_numbers) in sources {
        append_source_pages(&mut target, pages_id, src, page_numbers, &mut kids)?;
    }
    finish_pages_tree(&mut target, pages_id, kids)?;
    Ok(target)
}

pub fn merge_pdfs(inputs: &[Vec<u8>]) -> Result<Vec<u8>, String> {
    merge_pdfs_streaming(inputs.iter().map(Ok))
}

/// Merge PDFs pulled lazily from an iterator: each input's bytes and
/// parsed document are dropped before the next item is requested, so
/// peak memory stays at (output document + one input + one parsed
/// source) regardless of file count. The desktop shell uses this to
/// read picked/library files one at a time instead of materializing
/// every input up front.
pub fn merge_pdfs_streaming<I, B>(inputs: I) -> Result<Vec<u8>, String>
where
    I: Iterator<Item = Result<B, String>>,
    B: AsRef<[u8]>,
{
    let mut inputs = inputs.peekable();
    if inputs.peek().is_none() {
        return Err("choose at least one PDF to merge".to_string());
    }
    let (mut target, pages_id) = empty_pages_document();
    let mut kids: Vec<Object> = Vec::new();
    let mut total_pages: u32 = 0;
    let mut file_count: usize = 0;
    for item in inputs {
        file_count += 1;
        if file_count > MAX_FILES {
            return Err(format!("too many files to merge (max {MAX_FILES})"));
        }
        let bytes = item?;
        let doc = load_pdf(bytes.as_ref())?;
        let count = doc.get_pages().len() as u32;
        total_pages = total_pages.saturating_add(count);
        if total_pages > MAX_PAGES {
            return Err(format!(
                "combined document is too large (max {MAX_PAGES} pages)"
            ));
        }
        let page_numbers: Vec<u32> = (1..=count).collect();
        append_source_pages(&mut target, pages_id, &doc, &page_numbers, &mut kids)?;
    }
    finish_pages_tree(&mut target, pages_id, kids)?;
    save_pdf(&mut target)
}

pub fn split_pdf(bytes: &[u8], ranges: &[(u32, u32)]) -> Result<Vec<Vec<u8>>, String> {
    let doc = load_pdf(bytes)?;
    let total = doc.get_pages().len() as u32;
    if ranges.is_empty() || ranges.len() > crate::MAX_OUTPUTS {
        return Err("choose between 1 and 500 output ranges".to_string());
    }
    // Overlapping ranges re-copy pages per output; bound the total
    // copied pages so 500 ranges over a 5000-page document cannot
    // amplify into millions of object copies.
    let copied: u64 = ranges
        .iter()
        .map(|&(start, end)| u64::from(end.saturating_sub(start) + 1))
        .sum();
    if copied > u64::from(MAX_PAGES) {
        return Err(format!(
            "split ranges copy {copied} pages in total (max {MAX_PAGES})"
        ));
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

/// Named compression levels (target DPI + JPEG quality for embedded
/// raster images). `Balanced` mirrors common N-up defaults; all are
/// labelled lossy in the UI — text/vectors are kept untouched.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CompressLevel {
    Lossless,
    Quality,
    Balanced,
    Smallest,
}

impl CompressLevel {
    pub fn from_name(name: &str) -> Result<Self, String> {
        match name {
            "lossless" => Ok(Self::Lossless),
            "quality" => Ok(Self::Quality),
            "balanced" => Ok(Self::Balanced),
            "smallest" => Ok(Self::Smallest),
            other => Err(format!("unknown compression level: {other}")),
        }
    }

    /// (target DPI, JPEG quality) for image recompression.
    fn target(self) -> (i64, u8) {
        match self {
            Self::Quality => (200, 82),
            Self::Balanced => (150, 72),
            Self::Smallest => (120, 58),
            Self::Lossless => (0, 0),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct CompressOptions {
    pub level: CompressLevel,
    pub grayscale: bool,
}

fn resolve_object<'a>(doc: &'a Document, obj: &'a Object) -> Option<&'a Object> {
    let mut cur = obj;
    for _ in 0..8 {
        match cur {
            Object::Reference(id) => cur = doc.get_object(*id).ok()?,
            other => return Some(other),
        }
    }
    None
}

fn stream_dict_get<'a>(dict: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
    dict.get(key).ok()
}

fn filter_names(dict: &Dictionary) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(obj) = dict.get(b"Filter") {
        match obj {
            Object::Name(n) => out.push(String::from_utf8_lossy(n).into_owned()),
            Object::Array(items) => {
                for item in items {
                    if let Ok(n) = item.as_name() {
                        out.push(String::from_utf8_lossy(n).into_owned());
                    }
                }
            }
            _ => {}
        }
    }
    out
}

fn encode_jpeg_image(img: image::DynamicImage, quality: u8) -> Result<Vec<u8>, String> {
    use image::ImageEncoder as _;
    let mut out: Vec<u8> = Vec::new();
    let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality);
    match img {
        image::DynamicImage::ImageLuma8(gray) => encoder
            .write_image(
                gray.as_raw(),
                gray.width(),
                gray.height(),
                image::ExtendedColorType::L8,
            )
            .map_err(|e| format!("could not encode JPEG: {e}"))?,
        image::DynamicImage::ImageRgb8(rgb) => encoder
            .write_image(
                rgb.as_raw(),
                rgb.width(),
                rgb.height(),
                image::ExtendedColorType::Rgb8,
            )
            .map_err(|e| format!("could not encode JPEG: {e}"))?,
        other => {
            let rgb = other.to_rgb8();
            encoder
                .write_image(
                    rgb.as_raw(),
                    rgb.width(),
                    rgb.height(),
                    image::ExtendedColorType::Rgb8,
                )
                .map_err(|e| format!("could not encode JPEG: {e}"))?;
        }
    }
    Ok(out)
}

/// Pixel layout of a FlateDecode image stream (resolved once,
/// sequentially, before parallel decode workers see the payload).
#[derive(Clone, Copy, PartialEq, Eq)]
enum PixelLayout {
    Rgb,
    Gray,
    Other,
}

fn pixel_layout(doc: &Document, dict: &Dictionary) -> PixelLayout {
    let Some(cs) = stream_dict_get(dict, b"ColorSpace").and_then(|o| resolve_object(doc, o)) else {
        return PixelLayout::Other;
    };
    match cs {
        Object::Name(n) if n == b"DeviceRGB" => PixelLayout::Rgb,
        Object::Name(n) if n == b"DeviceGray" => PixelLayout::Gray,
        Object::Array(items) if items.len() >= 2 => {
            let n = resolve_object(doc, &items[1])
                .and_then(|o| o.as_dict().ok())
                .and_then(|d| d.get(b"N").ok())
                .and_then(|o| o.as_i64().ok());
            match n {
                Some(3) => PixelLayout::Rgb,
                Some(1) => PixelLayout::Gray,
                _ => PixelLayout::Other,
            }
        }
        _ => PixelLayout::Other,
    }
}

/// Decode an image XObject stream to a DynamicImage where the filter
/// chain is supported (DCTDecode passthrough decoded as JPEG, or a
/// single FlateDecode at 8 bits/pixel-component in RGB/Gray). Masked
/// (SMask) images and CMYK are skipped by the caller.
fn decode_image_stream(
    dict: &Dictionary,
    content: &[u8],
    decompressed: Vec<u8>,
    layout: PixelLayout,
) -> Option<image::DynamicImage> {
    let width = stream_dict_get(dict, b"Width")?.as_i64().ok()? as u32;
    let height = stream_dict_get(dict, b"Height")?.as_i64().ok()? as u32;
    if width == 0 || height == 0 {
        return None;
    }
    let filters = filter_names(dict);
    let bpc = stream_dict_get(dict, b"BitsPerComponent")
        .and_then(|o| o.as_i64().ok())
        .unwrap_or(8);
    if bpc != 8 {
        return None;
    }
    if filters.iter().any(|f| f == "DCTDecode") {
        return image::load_from_memory(content).ok();
    }
    if filters.len() == 1 && filters[0] == "FlateDecode" {
        let components = match layout {
            PixelLayout::Rgb => 3,
            PixelLayout::Gray => 1,
            PixelLayout::Other => return None,
        };
        let expected = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(components)?;
        if decompressed.len() < expected {
            return None;
        }
        // Move the buffer instead of copying the slice when the
        // decompressed stream is exactly the pixel data (the norm).
        let mut raw = decompressed;
        raw.truncate(expected);
        return match components {
            3 => image::RgbImage::from_raw(width, height, raw).map(image::DynamicImage::ImageRgb8),
            1 => {
                image::GrayImage::from_raw(width, height, raw).map(image::DynamicImage::ImageLuma8)
            }
            _ => None,
        };
    }
    None
}

/// Collect image XObject targets: object id -> max (target w,h) px
/// over the pages that use it (page box at the level's DPI).
fn collect_image_targets(
    doc: &Document,
    pages: &[(u32, ObjectId)],
    dpi: i64,
) -> HashMap<ObjectId, (u32, u32)> {
    let mut targets: HashMap<ObjectId, (u32, u32)> = HashMap::new();
    for &(_no, page_id) in pages {
        let (_x, _y, w, h) = crate::annotated::export_page_box(doc, page_id);
        let tw = ((w / 72.0 * dpi as f64).round() as i64).max(1) as u32;
        let th = ((h / 72.0 * dpi as f64).round() as i64).max(1) as u32;
        let Ok((direct, inherited_ids)) = doc.get_page_resources(page_id) else {
            continue;
        };
        let mut dicts: Vec<&Dictionary> = Vec::new();
        if let Some(d) = direct {
            dicts.push(d);
        }
        for id in &inherited_ids {
            if let Ok(d) = doc.get_dictionary(*id) {
                dicts.push(d);
            }
        }
        for res in dicts {
            let Ok(xobjects) = res.get(b"XObject") else {
                continue;
            };
            let Some(xdict) = resolve_object(doc, xobjects).and_then(|o| o.as_dict().ok()) else {
                continue;
            };
            for (_name, value) in xdict.iter() {
                let Object::Reference(image_id) = value else {
                    continue;
                };
                let Ok(obj) = doc.get_object(*image_id) else {
                    continue;
                };
                let Ok(stream) = obj.as_stream() else {
                    continue;
                };
                if stream.dict.get(b"Subtype").and_then(Object::as_name).ok()
                    != Some(b"Image".as_slice())
                {
                    continue;
                }
                let entry = targets.entry(*image_id).or_insert((0, 0));
                entry.0 = entry.0.max(tw);
                entry.1 = entry.1.max(th);
            }
        }
    }
    targets
}

/// One image's decode inputs, owned so worker threads never borrow
/// the document. Only the buffer the filter chain needs is populated
/// (raw JPEG bytes for DCTDecode, decompressed pixels for Flate).
struct CompressPayload {
    id: ObjectId,
    dict: Dictionary,
    raw: Vec<u8>,
    decompressed: Vec<u8>,
    layout: PixelLayout,
    target_w: u32,
    target_h: u32,
    stored_len: usize,
}

struct CompressReplacement {
    id: ObjectId,
    jpeg: Vec<u8>,
    new_w: u32,
    new_h: u32,
    grayscale: bool,
}

/// Decode → downscale → JPEG-encode one image. Runs on worker
/// threads; returns `None` for unsupported or already-optimal images.
fn process_compress_payload(
    payload: &CompressPayload,
    quality: u8,
    grayscale: bool,
) -> Option<CompressReplacement> {
    let decoded = decode_image_stream(
        &payload.dict,
        &payload.raw,
        payload.decompressed.clone(),
        payload.layout,
    )?;
    let (w, h) = (decoded.width(), decoded.height());
    if w <= payload.target_w && h <= payload.target_h {
        return None;
    }
    let ratio = (payload.target_w as f32 / w as f32).min(payload.target_h as f32 / h as f32);
    let new_w = ((w as f32 * ratio).round() as u32).max(1);
    let new_h = ((h as f32 * ratio).round() as u32).max(1);
    let resized = decoded.resize(new_w, new_h, image::imageops::FilterType::Triangle);
    let prepared = if grayscale && !matches!(resized, image::DynamicImage::ImageLuma8(_)) {
        image::DynamicImage::ImageLuma8(resized.into_luma8())
    } else {
        resized
    };
    let is_gray = matches!(prepared, image::DynamicImage::ImageLuma8(_));
    let jpeg = encode_jpeg_image(prepared, quality).ok()?;
    if jpeg.len() >= payload.stored_len {
        return None;
    }
    Some(CompressReplacement {
        id: payload.id,
        jpeg,
        new_w,
        new_h,
        grayscale: is_gray,
    })
}

/// Compress with a named level. Equivalent to `compress_pdf` for
/// `Lossless`. For lossy levels, embedded raster images are
/// downscaled to the level DPI (relative to page size) and re-encoded
/// as JPEG; text and vectors are untouched. Images are decoded,
/// downscaled and re-encoded in bounded parallel chunks (pixel
/// budget enforced from stream-dict dimensions before decoding).
/// `progress(done, total)` reports pages for `Lossless` and admitted
/// images for lossy levels, and must return false to abort (the
/// caller then surfaces a cancellation error and writes nothing).
/// If the result is not smaller than the input, the original bytes
/// are returned.
pub fn compress_pdf_options(
    bytes: &[u8],
    options: &CompressOptions,
    progress: &dyn Fn(u32, u32) -> bool,
) -> Result<Vec<u8>, String> {
    let mut doc = load_pdf(bytes)?;
    let pages: Vec<(u32, ObjectId)> = doc.get_pages().iter().map(|(n, id)| (*n, *id)).collect();
    let total = pages.len() as u32;
    if options.level == CompressLevel::Lossless {
        if !progress(0, total) {
            return Err("cancelled".to_string());
        }
        doc.compress();
        doc.prune_objects();
        let out = save_pdf(&mut doc)?;
        let _ = progress(total, total);
        return Ok(out);
    }
    let (dpi, quality) = options.level.target();
    let targets = collect_image_targets(&doc, &pages, dpi);
    // Work list from stream-dict dimensions, so the cumulative
    // decoded-pixel budget is enforced *before* any image is decoded
    // (previously a single huge image was fully decoded, then skipped).
    const PIXEL_BUDGET: u64 = 120_000_000;
    struct WorkItem {
        id: ObjectId,
        dict: Dictionary,
        target_w: u32,
        target_h: u32,
        pixels: u64,
    }
    let mut work: Vec<WorkItem> = Vec::new();
    let mut sorted_ids: Vec<ObjectId> = targets.keys().copied().collect();
    sorted_ids.sort();
    for id in sorted_ids {
        let Some(&(target_w, target_h)) = targets.get(&id) else {
            continue;
        };
        let Ok(obj) = doc.get_object(id) else {
            continue;
        };
        let Ok(stream) = obj.as_stream() else {
            continue;
        };
        if stream.dict.has(b"SMask") {
            continue;
        }
        let (Some(w), Some(h)) = (
            stream_dict_get(&stream.dict, b"Width").and_then(|o| o.as_i64().ok()),
            stream_dict_get(&stream.dict, b"Height").and_then(|o| o.as_i64().ok()),
        ) else {
            continue;
        };
        if w <= 0 || h <= 0 || (w as u32 <= target_w && h as u32 <= target_h) {
            continue;
        }
        work.push(WorkItem {
            id,
            dict: stream.dict.clone(),
            target_w,
            target_h,
            pixels: w as u64 * h as u64,
        });
    }
    // Admit a deterministic prefix within the budget (sorted ids).
    let mut admitted: u64 = 0;
    let mut admitted_end = 0usize;
    for (i, item) in work.iter().enumerate() {
        if admitted + item.pixels > PIXEL_BUDGET {
            break;
        }
        admitted += item.pixels;
        admitted_end = i + 1;
    }
    work.truncate(admitted_end);
    let total_items = work.len() as u32;
    if !progress(0, total_items) {
        return Err("cancelled".to_string());
    }

    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .clamp(1, 4);
    let mut done: u32 = 0;
    let mut idx = 0usize;
    while idx < work.len() {
        // Build one bounded chunk of owned payloads (sequential
        // extraction from the document, then parallel processing).
        let chunk_start = idx;
        let mut chunk: Vec<CompressPayload> = Vec::new();
        let mut chunk_pixels: u64 = 0;
        let mut chunk_bytes: usize = 0;
        while idx < work.len() {
            let item = &work[idx];
            if !chunk.is_empty()
                && (chunk.len() >= 8
                    || chunk_pixels + item.pixels > 32_000_000
                    || chunk_bytes > 64 * 1024 * 1024)
            {
                break;
            }
            idx += 1;
            let Ok(obj) = doc.get_object(item.id) else {
                continue;
            };
            let Ok(stream) = obj.as_stream() else {
                continue;
            };
            let filters = filter_names(&item.dict);
            let is_dct = filters.iter().any(|f| f == "DCTDecode");
            let layout = if is_dct {
                PixelLayout::Other
            } else {
                pixel_layout(&doc, &item.dict)
            };
            let raw = if is_dct {
                stream.content.clone()
            } else {
                Vec::new()
            };
            let decompressed = if !is_dct && filters.len() == 1 && filters[0] == "FlateDecode" {
                stream
                    .decompressed_content()
                    .unwrap_or_else(|_| stream.content.clone())
            } else {
                Vec::new()
            };
            chunk_bytes += raw.len() + decompressed.len();
            chunk_pixels += item.pixels;
            chunk.push(CompressPayload {
                id: item.id,
                dict: item.dict.clone(),
                raw,
                decompressed,
                layout,
                target_w: item.target_w,
                target_h: item.target_h,
                stored_len: stream.content.len(),
            });
        }
        let consumed = (idx - chunk_start) as u32;

        let replacements: Vec<CompressReplacement> = if threads > 1 && chunk.len() > 1 {
            let group = chunk.len().div_ceil(threads).max(1);
            let grouped: Vec<Vec<Option<CompressReplacement>>> = std::thread::scope(|s| {
                let mut handles = Vec::new();
                for group_items in chunk.chunks(group) {
                    handles.push(s.spawn(move || {
                        group_items
                            .iter()
                            .map(|p| process_compress_payload(p, quality, options.grayscale))
                            .collect::<Vec<_>>()
                    }));
                }
                handles
                    .into_iter()
                    .map(|h| h.join().unwrap_or_default())
                    .collect()
            });
            grouped.into_iter().flatten().flatten().collect()
        } else {
            chunk
                .iter()
                .filter_map(|p| process_compress_payload(p, quality, options.grayscale))
                .collect()
        };

        for replacement in replacements {
            let mut new_dict = Dictionary::new();
            new_dict.set("Type", Object::Name(b"XObject".to_vec()));
            new_dict.set("Subtype", Object::Name(b"Image".to_vec()));
            new_dict.set("Width", Object::Integer(replacement.new_w as i64));
            new_dict.set("Height", Object::Integer(replacement.new_h as i64));
            new_dict.set(
                "ColorSpace",
                Object::Name(if replacement.grayscale {
                    b"DeviceGray".to_vec()
                } else {
                    b"DeviceRGB".to_vec()
                }),
            );
            new_dict.set("BitsPerComponent", Object::Integer(8));
            new_dict.set("Filter", Object::Name(b"DCTDecode".to_vec()));
            let new_stream = lopdf::Stream::new(new_dict, replacement.jpeg);
            if let Ok(obj) = doc.get_object_mut(replacement.id) {
                *obj = Object::Stream(new_stream);
            }
        }
        done += consumed;
        if !progress(done, total_items) {
            return Err("cancelled".to_string());
        }
    }
    doc.compress();
    doc.prune_objects();
    let out = save_pdf(&mut doc)?;
    if out.len() >= bytes.len() {
        Ok(bytes.to_vec())
    } else {
        Ok(out)
    }
}
fn merged_page_resources(doc: &Document, page_id: ObjectId) -> Dictionary {
    let mut out = Dictionary::new();
    let mut dicts: Vec<Dictionary> = Vec::new();
    if let Ok((direct, inherited_ids)) = doc.get_page_resources(page_id) {
        if let Some(d) = direct {
            dicts.push(d.clone());
        }
        for id in inherited_ids {
            if let Ok(d) = doc.get_dictionary(id) {
                dicts.push(d.clone());
            }
        }
    }
    for dict in &dicts {
        for (key, value) in dict.iter() {
            if key.as_slice() == b"Font"
                && let (Ok(existing), Ok(incoming)) = (
                    out.get(b"Font").and_then(Object::as_dict).cloned(),
                    value.as_dict().cloned(),
                )
            {
                let mut merged = existing;
                for (name, font) in incoming.iter() {
                    if !merged.has(name) {
                        merged.set(name.clone(), font.clone());
                    }
                }
                out.set("Font", Object::Dictionary(merged));
            } else if !out.has(key) {
                out.set(key.clone(), value.clone());
            }
        }
    }
    out
}

/// Set a page's Resources to the merged base resources plus
/// `mutate`'s additions, reusing one created resources object for
/// pages that share the same source resources identity (the common
/// inherited/shared-Resources layout): previously every page got a
/// freshly cloned merged dictionary and a new object, bloating
/// output and save time on long documents. Pages with inline
/// per-page resources key on their own page id (never shared).
fn set_page_resources(
    doc: &mut Document,
    page_id: ObjectId,
    cache: &mut HashMap<Vec<ObjectId>, ObjectId>,
    mutate: &dyn Fn(&mut Dictionary),
) -> Result<(), String> {
    let direct_ref = doc
        .get_object(page_id)
        .ok()
        .and_then(|o| o.as_dict().ok())
        .and_then(|d| d.get(b"Resources").ok())
        .and_then(|o| o.as_reference().ok());
    let inherited_ids: Vec<ObjectId> = doc
        .get_page_resources(page_id)
        .map(|(_, ids)| ids)
        .unwrap_or_default();
    let mut key: Vec<ObjectId> = Vec::with_capacity(inherited_ids.len() + 1);
    key.push(direct_ref.unwrap_or(page_id));
    key.extend(inherited_ids);

    let res_id = if let Some(&cached) = cache.get(&key) {
        cached
    } else {
        let mut resources = merged_page_resources(doc, page_id);
        mutate(&mut resources);
        let res_id = doc.add_object(Object::Dictionary(resources));
        cache.insert(key, res_id);
        res_id
    };
    let page_obj = doc
        .get_object_mut(page_id)
        .map_err(|e| format!("could not update page resources: {e}"))?;
    page_obj
        .as_dict_mut()
        .map_err(|_| "page is not a dictionary".to_string())?
        .set("Resources", Object::Reference(res_id));
    Ok(())
}

fn make_font_object(doc: &mut Document, base_font: &[u8]) -> ObjectId {
    let mut font = Dictionary::new();
    font.set("Type", Object::Name(b"Font".to_vec()));
    font.set("Subtype", Object::Name(b"Type1".to_vec()));
    font.set("BaseFont", Object::Name(base_font.to_vec()));
    font.set("Encoding", Object::Name(b"WinAnsiEncoding".to_vec()));
    doc.add_object(Object::Dictionary(font))
}

fn append_content_stream(doc: &mut Document, page_id: ObjectId, ops: &[u8]) -> Result<(), String> {
    let mut stream_dict = Dictionary::new();
    stream_dict.set("Length", Object::Integer(ops.len() as i64));
    let stream_id = doc.add_object(Object::Stream(lopdf::Stream::new(
        stream_dict,
        ops.to_vec(),
    )));
    let page_obj = doc
        .get_object_mut(page_id)
        .map_err(|e| format!("could not append page content: {e}"))?;
    let dict = page_obj
        .as_dict_mut()
        .map_err(|_| "page is not a dictionary".to_string())?;
    match dict.get(b"Contents").cloned() {
        Ok(Object::Reference(old)) => {
            dict.set(
                "Contents",
                Object::Array(vec![Object::Reference(old), Object::Reference(stream_id)]),
            );
        }
        Ok(Object::Array(mut arr)) => {
            arr.push(Object::Reference(stream_id));
            dict.set("Contents", Object::Array(arr));
        }
        Ok(Object::Stream(old)) => {
            let old_content = old
                .decompressed_content()
                .unwrap_or_else(|_| old.content.clone());
            let mut od = Dictionary::new();
            od.set("Length", Object::Integer(old_content.len() as i64));
            let old_ref = doc.add_object(Object::Stream(lopdf::Stream::new(od, old_content)));
            let page_obj2 = doc
                .get_object_mut(page_id)
                .map_err(|e| format!("could not append page content: {e}"))?;
            page_obj2
                .as_dict_mut()
                .map_err(|_| "page is not a dictionary".to_string())?
                .set(
                    "Contents",
                    Object::Array(vec![
                        Object::Reference(old_ref),
                        Object::Reference(stream_id),
                    ]),
                );
        }
        _ => {
            dict.set("Contents", Object::Reference(stream_id));
        }
    }
    Ok(())
}

fn escape_pdf_literal(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() + 2);
    out.push(b'(');
    for c in text.chars() {
        match c {
            '(' | ')' | '\\' => {
                out.push(b'\\');
                out.push(c as u8);
            }
            _ => {
                let code = c as u32;
                if code < 256 {
                    out.push(code as u8);
                } else {
                    out.push(b'?');
                }
            }
        }
    }
    out.push(b')');
    out
}

fn approx_text_width(text: &str, size: f64, bold: bool) -> f64 {
    let mut width = 0.0;
    for c in text.chars() {
        width += match c {
            ' ' | '.' | ',' | ':' | ';' | '!' | '|' | '\'' => 0.278,
            'i' | 'j' | 'l' | 'I' => 0.278,
            'm' | 'M' | 'w' => 0.833,
            'W' => 0.944,
            _ if c.is_ascii_digit() => 0.556,
            _ if bold => 0.60,
            _ => 0.50,
        };
    }
    width * size
}

/// Stamp `text` diagonally (or centred) on every page. Latin-1 text
/// only — the base-14 fonts the tools use cannot shape other scripts,
/// and no font rasteriser is bundled. `opacity` clamps to 0.05–1.
pub fn watermark_pdf(
    bytes: &[u8],
    text: &str,
    opacity: f32,
    diagonal: bool,
) -> Result<Vec<u8>, String> {
    let text: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return Err("enter watermark text".to_string());
    }
    if text.chars().count() > 80 {
        return Err("watermark text is too long (max 80 characters)".to_string());
    }
    if !text
        .chars()
        .all(|c| ('\u{20}'..='\u{7e}').contains(&c) || ('\u{a0}'..='\u{ff}').contains(&c))
    {
        return Err(
            "watermark text must use Latin-1 characters (the built-in fonts cannot shape other scripts)"
                .to_string(),
        );
    }
    let mut doc = load_pdf(bytes)?;
    let font_id = make_font_object(&mut doc, b"Helvetica-Bold");
    let alpha = if opacity.is_finite() {
        opacity.clamp(0.05, 1.0)
    } else {
        0.25
    };
    let mut gs_dict = Dictionary::new();
    gs_dict.set("Type", Object::Name(b"ExtGState".to_vec()));
    gs_dict.set("ca", Object::Real(alpha));
    gs_dict.set("CA", Object::Real(alpha));
    let gs_id = doc.add_object(Object::Dictionary(gs_dict));
    let (r, g, b) = crate::annotated::parse_hex_color("#8A8A8A");
    let escaped = escape_pdf_literal(&text);
    let pages: Vec<ObjectId> = doc.get_pages().values().copied().collect();
    let mut resources_cache: HashMap<Vec<ObjectId>, ObjectId> = HashMap::new();
    for page_id in pages {
        let (x0, y0, w, h) = crate::annotated::export_page_box(&doc, page_id);
        let size = (w.min(h) * 0.11).clamp(18.0, 120.0);
        let text_width = approx_text_width(&text, size, true);
        let cx = x0 + w / 2.0;
        let cy = y0 + h / 2.0;
        let baseline = size / 2.6;
        let tm = if diagonal {
            let rad = std::f64::consts::FRAC_PI_4;
            let (sin, cos) = rad.sin_cos();
            let dx = -text_width / 2.0;
            let dy = -baseline;
            format!(
                "{cos:.5} {sin:.5} {neg:.5} {cos:.5} {tx:.2} {ty:.2} Tm",
                neg = -sin,
                tx = cx + dx * cos - dy * sin,
                ty = cy + dx * sin + dy * cos,
            )
        } else {
            format!(
                "1 0 0 1 {:.2} {:.2} Tm",
                cx - text_width / 2.0,
                cy - baseline
            )
        };
        let mut ops: Vec<u8> =
            format!("q /HippoGs gs {r:.3} {g:.3} {b:.3} rg BT /HippoFont {size:.2} Tf {tm} ")
                .into_bytes();
        ops.extend_from_slice(&escaped);
        ops.extend_from_slice(b" Tj ET Q\n");
        set_page_resources(&mut doc, page_id, &mut resources_cache, &move |resources| {
            let mut fonts = resources
                .get(b"Font")
                .and_then(Object::as_dict)
                .cloned()
                .unwrap_or_default();
            fonts.set("HippoFont", Object::Reference(font_id));
            resources.set("Font", Object::Dictionary(fonts));
            let mut gs = resources
                .get(b"ExtGState")
                .and_then(Object::as_dict)
                .cloned()
                .unwrap_or_default();
            gs.set("HippoGs", Object::Reference(gs_id));
            resources.set("ExtGState", Object::Dictionary(gs));
        })?;
        append_content_stream(&mut doc, page_id, &ops)?;
    }
    save_pdf(&mut doc)
}

fn page_rotate(doc: &Document, page_id: ObjectId) -> i64 {
    let mut cur = Some(page_id);
    for _ in 0..12 {
        let Some(id) = cur else { break };
        let Ok(obj) = doc.get_object(id) else { break };
        let Ok(dict) = obj.as_dict() else { break };
        if let Ok(v) = dict.get(b"Rotate").and_then(Object::as_i64) {
            return v.rem_euclid(360);
        }
        cur = dict.get(b"Parent").and_then(Object::as_reference).ok();
    }
    0
}

/// Stamp a page number on every page (upright in display space even
/// on rotated pages). `align` is left/center/right; `show_total`
/// appends `/ N`.
pub fn add_page_numbers_pdf(
    bytes: &[u8],
    align: &str,
    at_top: bool,
    show_total: bool,
) -> Result<Vec<u8>, String> {
    if !matches!(align, "left" | "center" | "right") {
        return Err("page-number alignment must be left, center or right".to_string());
    }
    let mut doc = load_pdf(bytes)?;
    let font_id = make_font_object(&mut doc, b"Helvetica");
    let pages: Vec<ObjectId> = doc.get_pages().values().copied().collect();
    let mut resources_cache: HashMap<Vec<ObjectId>, ObjectId> = HashMap::new();
    let total = pages.len();
    let size = 10.0f64;
    let margin = 28.0f64;
    for (index, page_id) in pages.into_iter().enumerate() {
        let (x0, y0, w, h) = crate::annotated::export_page_box(&doc, page_id);
        let label = if show_total {
            format!("{} / {}", index + 1, total)
        } else {
            format!("{}", index + 1)
        };
        let text_w = approx_text_width(&label, size, false);
        let rotate = page_rotate(&doc, page_id);
        let sideways = rotate == 90 || rotate == 270;
        let view_w = if sideways { h } else { w };
        let view_h = if sideways { w } else { h };
        let u = match align {
            "left" => margin,
            "right" => view_w - margin - text_w,
            _ => (view_w - text_w) / 2.0,
        };
        let v = if at_top {
            view_h - margin - size * 0.7
        } else {
            margin
        };
        let (a, b, c, d, tx, ty) = match rotate {
            90 => (0.0, 1.0, -1.0, 0.0, x0 + w - v, y0 + u),
            180 => (-1.0, 0.0, 0.0, -1.0, x0 + w - u, y0 + h - v),
            270 => (0.0, -1.0, 1.0, 0.0, x0 + v, y0 + u),
            _ => (1.0, 0.0, 0.0, 1.0, x0 + u, y0 + v),
        };
        let escaped = escape_pdf_literal(&label);
        let mut ops: Vec<u8> = format!(
            "q 0 g BT /HippoFont {size:.0} Tf {a:.0} {b:.0} {c:.0} {d:.0} {tx:.2} {ty:.2} Tm "
        )
        .into_bytes();
        ops.extend_from_slice(&escaped);
        ops.extend_from_slice(b" Tj ET Q\n");
        set_page_resources(&mut doc, page_id, &mut resources_cache, &move |resources| {
            let mut fonts = resources
                .get(b"Font")
                .and_then(Object::as_dict)
                .cloned()
                .unwrap_or_default();
            fonts.set("HippoFont", Object::Reference(font_id));
            resources.set("Font", Object::Dictionary(fonts));
        })?;
        append_content_stream(&mut doc, page_id, &ops)?;
    }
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

// ---------------------------------------------------------------------------
// Structured PDF → Markdown: reconstruct lines from the content stream
// (font size/name + text positions), classify headings by size ratio to
// the body size, split two-column layouts at the gutter, detect tables
// from aligned cell gaps, and strip running headers/footers repeated
// across pages. Inspired by the structure-first approach of other
// open-source converters, reimplemented clean-room on lopdf ops; the
// lopdf plain-text heuristic (`text_to_markdown`) below remains the
// per-page fallback when a page's structured text looks incomplete
// (e.g. CID fonts without a usable encoding).
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Default)]
struct SpanFont {
    bold: bool,
    italic: bool,
    mono: bool,
    type0: bool,
}

#[derive(Clone)]
struct Span {
    x: f64,
    y: f64,
    size: f64,
    text: String,
    font: SpanFont,
}

impl Span {
    fn width(&self) -> f64 {
        let per_char = if self.font.mono {
            0.60
        } else if self.font.bold {
            0.55
        } else {
            0.50
        };
        self.text.chars().count() as f64 * self.size * per_char
    }
}

#[derive(Clone)]
struct SLine {
    x: f64,
    y: f64,
    width: f64,
    size: f64,
    plain: String,
    styled: String,
    cells: Vec<String>,
    mono_dominant: bool,
}

type Mat = [f64; 6];

fn mat_concat(outer: Mat, inner: Mat) -> Mat {
    // apply inner first, then outer: outer × inner
    [
        outer[0] * inner[0] + outer[2] * inner[1],
        outer[1] * inner[0] + outer[3] * inner[1],
        outer[0] * inner[2] + outer[2] * inner[3],
        outer[1] * inner[2] + outer[3] * inner[3],
        outer[0] * inner[4] + outer[2] * inner[5] + outer[4],
        outer[1] * inner[4] + outer[3] * inner[5] + outer[5],
    ]
}

fn mat_apply(m: Mat, x: f64, y: f64) -> (f64, f64) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

fn obj_num(o: &Object) -> Option<f64> {
    match o {
        Object::Real(r) => Some(*r as f64),
        Object::Integer(i) => Some(*i as f64),
        _ => None,
    }
}

/// Decode a simple-font PDF string: UTF-16BE BOM, else WinAnsi bytes
/// (ASCII passthrough, Latin-1 high half, common punctuation remaps).
/// `None` for Type0/CID fonts or NUL-laden strings (caller falls back).
fn decode_pdf_string(bytes: &[u8], type0: bool) -> Option<String> {
    if type0 {
        return None;
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let units: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_be_bytes(*c))
            .collect();
        return Some(String::from_utf16_lossy(&units));
    }
    if bytes.iter().filter(|&&b| b == 0).count() * 4 > bytes.len().max(1) {
        return None;
    }
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        let c = match b {
            0x80 => '€',
            0x85 => '…',
            0x91 => '‘',
            0x92 => '’',
            0x93 | 0x94 => '"',
            0x95 => '•',
            0x96 => '–',
            0x97 => '—',
            0x81 | 0x8D | 0x8F | 0x90 | 0x9D | 0x00 => continue,
            _ => b as char,
        };
        out.push(c);
    }
    Some(out)
}

fn page_fonts(doc: &Document, page_id: ObjectId) -> HashMap<Vec<u8>, SpanFont> {
    let mut out = HashMap::new();
    let Ok(fonts) = doc.get_page_fonts(page_id) else {
        return out;
    };
    for (name, dict) in fonts {
        let base = dict
            .get(b"BaseFont")
            .and_then(Object::as_name)
            .map(|n| String::from_utf8_lossy(n).into_owned())
            .unwrap_or_default();
        let base = base
            .rsplit_once('+')
            .map(|(_, rest)| rest.to_string())
            .unwrap_or(base);
        let lower = base.to_lowercase();
        let subtype = dict
            .get(b"Subtype")
            .and_then(Object::as_name)
            .map(|n| String::from_utf8_lossy(n).into_owned())
            .unwrap_or_default();
        out.insert(
            name,
            SpanFont {
                bold: lower.contains("bold"),
                italic: lower.contains("italic") || lower.contains("oblique"),
                mono: lower.contains("courier") || lower.contains("mono"),
                type0: subtype == "Type0",
            },
        );
    }
    out
}

/// Extract positioned spans for one page. `rotated` reports whether any
/// text matrix was rotated (line grouping by y is unsafe then).
fn page_spans(doc: &Document, page_id: ObjectId) -> (Vec<Span>, bool) {
    let Ok(content_bytes) = doc.get_page_content(page_id) else {
        return (Vec::new(), false);
    };
    let Ok(content) = lopdf::content::Content::decode(&content_bytes) else {
        return (Vec::new(), false);
    };
    let fonts = page_fonts(doc, page_id);
    let mut spans: Vec<Span> = Vec::new();
    let mut rotated = false;
    let identity: Mat = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    let mut ctm: Mat = identity;
    let mut ctm_stack: Vec<Mat> = Vec::new();
    let mut tm: Mat = identity;
    let mut tlm: Mat = identity;
    let mut font_name: Vec<u8> = Vec::new();
    let mut font_size = 0.0f64;
    let mut leading = 0.0f64;

    let show = |text: String,
                spans: &mut Vec<Span>,
                tm: &mut Mat,
                tlm: &Mat,
                ctm: Mat,
                font_name: &[u8],
                font_size: f64,
                fonts: &HashMap<Vec<u8>, SpanFont>| {
        if text.is_empty() || font_size <= 0.0 {
            return;
        }
        let font = fonts.get(font_name).copied().unwrap_or_default();
        let (x, y) = mat_apply(ctm, tm[4], tm[5]);
        let (px, py) = mat_apply(ctm, tm[4] + 1.0, tm[5]);
        let scale = ((px - x).powi(2) + (py - y).powi(2)).sqrt().max(0.01);
        let size = font_size * scale;
        let width_chars = text.chars().count() as f64;
        let per_char = if font.mono {
            0.60
        } else if font.bold {
            0.55
        } else {
            0.50
        };
        spans.push(Span {
            x,
            y,
            size,
            text,
            font,
        });
        // Advance the text matrix along its x-axis by the approx width.
        let adv = width_chars * per_char * font_size;
        let dir_x = (px - x) / scale;
        let dir_y = (py - y) / scale;
        let _ = tlm;
        tm[4] += dir_x * adv;
        tm[5] += dir_y * adv;
    };

    for op in &content.operations {
        match op.operator.as_str() {
            "BT" => {
                tm = identity;
                tlm = identity;
            }
            "ET" => {}
            "q" => ctm_stack.push(ctm),
            "Q" => {
                if let Some(prev) = ctm_stack.pop() {
                    ctm = prev;
                }
            }
            "cm" if op.operands.len() == 6 => {
                let mut m = [0.0f64; 6];
                for (i, o) in op.operands.iter().enumerate() {
                    m[i] = obj_num(o).unwrap_or(0.0);
                }
                ctm = mat_concat(m, ctm);
            }
            "Tf" if op.operands.len() == 2 => {
                if let Ok(name) = op.operands[0].as_name() {
                    font_name = name.to_vec();
                }
                font_size = obj_num(&op.operands[1]).unwrap_or(0.0);
            }
            "TL" if op.operands.len() == 1 => {
                leading = -obj_num(&op.operands[0]).unwrap_or(0.0);
            }
            "Tm" if op.operands.len() == 6 => {
                let mut m = [0.0f64; 6];
                for (i, o) in op.operands.iter().enumerate() {
                    m[i] = obj_num(o).unwrap_or(0.0);
                }
                tm = m;
                tlm = tm;
                if m[1].abs() > 0.01 || m[2].abs() > 0.01 {
                    // Rotated/skewed text (nontrivial off-diagonals
                    // relative to a possibly scaled diagonal).
                    let diag = m[0].abs().max(m[3].abs()).max(1e-9);
                    if m[1].abs() / diag > 0.05 || m[2].abs() / diag > 0.05 {
                        rotated = true;
                    }
                }
            }
            "Td" | "TD" if op.operands.len() == 2 => {
                let tx = obj_num(&op.operands[0]).unwrap_or(0.0);
                let mut ty = obj_num(&op.operands[1]).unwrap_or(0.0);
                if op.operator == "TD" {
                    leading = ty;
                }
                let _ = &mut ty;
                tlm = mat_concat([1.0, 0.0, 0.0, 1.0, tx, ty], tlm);
                tm = tlm;
            }
            "T*" => {
                tlm = mat_concat([1.0, 0.0, 0.0, 1.0, 0.0, leading], tlm);
                tm = tlm;
            }
            "Tj" | "'" if !op.operands.is_empty() => {
                if op.operator == "'" {
                    tlm = mat_concat([1.0, 0.0, 0.0, 1.0, 0.0, leading], tlm);
                    tm = tlm;
                }
                let font = fonts.get(&font_name).copied().unwrap_or_default();
                if let Ok(bytes) = op.operands[0].as_str()
                    && let Some(text) = decode_pdf_string(bytes, font.type0)
                {
                    show(
                        text, &mut spans, &mut tm, &tlm, ctm, &font_name, font_size, &fonts,
                    );
                }
            }
            "\"" if op.operands.len() == 3 => {
                tlm = mat_concat([1.0, 0.0, 0.0, 1.0, 0.0, leading], tlm);
                tm = tlm;
                let font = fonts.get(&font_name).copied().unwrap_or_default();
                if let Ok(bytes) = op.operands[2].as_str()
                    && let Some(text) = decode_pdf_string(bytes, font.type0)
                {
                    show(
                        text, &mut spans, &mut tm, &tlm, ctm, &font_name, font_size, &fonts,
                    );
                }
            }
            "TJ" if !op.operands.is_empty() => {
                let font = fonts.get(&font_name).copied().unwrap_or_default();
                if let Ok(items) = op.operands[0].as_array() {
                    let mut text = String::new();
                    for item in items {
                        if let Ok(bytes) = item.as_str() {
                            if let Some(s) = decode_pdf_string(bytes, font.type0) {
                                text.push_str(&s);
                            }
                        } else if let Some(n) = obj_num(item)
                            && n < -180.0
                            && !text.is_empty()
                            && !text.ends_with(char::is_whitespace)
                        {
                            text.push(' ');
                        }
                    }
                    show(
                        text, &mut spans, &mut tm, &tlm, ctm, &font_name, font_size, &fonts,
                    );
                }
            }
            _ => {}
        }
    }
    (spans, rotated)
}

fn style_wrap(text: &str, bold: bool, italic: bool, mono: bool) -> String {
    if text.is_empty() {
        return String::new();
    }
    if mono && !text.contains('`') {
        return format!("`{text}`");
    }
    match (bold, italic) {
        (true, true) => format!("***{text}***"),
        (true, false) => format!("**{text}**"),
        (false, true) => format!("*{text}*"),
        (false, false) => text.to_string(),
    }
}

fn spans_to_lines(spans_in: &[Span]) -> Vec<SLine> {
    let mut spans: Vec<&Span> = spans_in
        .iter()
        .filter(|s| !s.text.trim().is_empty() && s.size > 0.0)
        .collect();
    spans.sort_by(|a, b| {
        b.y.partial_cmp(&a.y)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal))
    });
    let mut lines: Vec<SLine> = Vec::new();
    let mut cluster: Vec<&Span> = Vec::new();
    let mut cluster_y = 0.0f64;
    let flush = |cluster: &mut Vec<&Span>, lines: &mut Vec<SLine>| {
        if cluster.is_empty() {
            return;
        }
        cluster.sort_by(|a, b| a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal));
        // Dominant style by char weight — spans in that style stay bare,
        // minority styles get inline markers.
        let (mut bw, mut iw, mut mw, mut tw) = (0usize, 0usize, 0usize, 0usize);
        for s in cluster.iter() {
            let n = s.text.chars().count();
            tw += n;
            if s.font.bold {
                bw += n;
            }
            if s.font.italic {
                iw += n;
            }
            if s.font.mono {
                mw += n;
            }
        }
        let dom_bold = tw > 0 && bw * 2 > tw;
        let dom_italic = tw > 0 && iw * 2 > tw;
        let dom_mono = tw > 0 && mw * 2 > tw;
        let mut plain = String::new();
        let mut styled = String::new();
        let mut cells: Vec<String> = Vec::new();
        let mut cur_cell = String::new();
        let mut prev_end: Option<f64> = None;
        let mut x0 = f64::INFINITY;
        let mut x1 = f64::NEG_INFINITY;
        let mut width = 0.0f64;
        let mut size = 0.0f64;
        for s in cluster.iter() {
            let text = s.text.trim();
            if text.is_empty() {
                continue;
            }
            x0 = x0.min(s.x);
            width = width.max(s.x + s.width());
            x1 = x1.max(s.x + s.width());
            if s.text.chars().count() > 0 && s.size > size {
                size = s.size;
            }
            let gap = prev_end.map(|e| s.x - e).unwrap_or(0.0);
            let need_space =
                !plain.is_empty() && !plain.ends_with(char::is_whitespace) && gap > s.size * 0.22;
            let new_cell = prev_end.is_some() && gap > (s.size * 1.4).max(18.0);
            if new_cell {
                cells.push(cur_cell.trim().to_string());
                cur_cell.clear();
            } else if need_space && !cur_cell.is_empty() && !cur_cell.ends_with(' ') {
                cur_cell.push(' ');
            }
            if need_space && !plain.ends_with(' ') {
                plain.push(' ');
                styled.push(' ');
            }
            let segment = style_wrap(
                text,
                s.font.bold && !dom_bold,
                s.font.italic && !dom_italic,
                s.font.mono && !dom_mono,
            );
            plain.push_str(text);
            styled.push_str(&segment);
            cur_cell.push_str(text);
            prev_end = Some(s.x + s.width());
        }
        if !cur_cell.trim().is_empty() {
            cells.push(cur_cell.trim().to_string());
        }
        if !plain.trim().is_empty() {
            lines.push(SLine {
                x: if x0.is_finite() { x0 } else { 0.0 },
                y: cluster[0].y,
                width: (x1 - x0).max(0.0),
                size,
                plain: plain.trim().to_string(),
                styled: styled.trim().to_string(),
                cells,
                mono_dominant: dom_mono,
            });
        }
        cluster.clear();
    };
    for span in spans {
        let tol = (span.size * 0.35).max(1.5);
        if cluster.is_empty() {
            cluster_y = span.y;
            cluster.push(span);
        } else if (span.y - cluster_y).abs() <= tol {
            cluster.push(span);
        } else {
            flush(&mut cluster, &mut lines);
            cluster_y = span.y;
            cluster.push(span);
        }
    }
    flush(&mut cluster, &mut lines);
    lines
}

/// Order a page's lines: two-column layouts (a clear vertical gutter
/// near the centre that few lines cross) emit the left column first.
fn order_lines(lines: Vec<SLine>, page_width: f64) -> Vec<SLine> {
    if lines.len() < 8 || page_width <= 0.0 {
        return lines;
    }
    let centre = page_width / 2.0;
    let crosses = |l: &SLine| {
        l.x < centre - 10.0 && l.x + l.width > centre + 10.0 && l.width > page_width * 0.25
    };
    let crossing = lines.iter().filter(|l| crosses(l)).count();
    let mut left: Vec<SLine> = Vec::new();
    let mut right: Vec<SLine> = Vec::new();
    for line in lines {
        if line.x + line.width / 2.0 < centre {
            left.push(line);
        } else {
            right.push(line);
        }
    }
    if crossing * 4 <= left.len() + right.len()
        && left.len() >= 3
        && right.len() >= 3
        && crossing <= (left.len() + right.len()) / 4
    {
        left.extend(right);
        left
    } else {
        // left/right partition lost original order; caller passes
        // y-sorted lines, so restore by y.
        let mut all = left;
        all.extend(right);
        all.sort_by(|a, b| b.y.partial_cmp(&a.y).unwrap_or(std::cmp::Ordering::Equal));
        all
    }
}

fn normalize_key(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last_space = true;
    for c in text.chars() {
        if c.is_alphanumeric() {
            for lc in c.to_lowercase() {
                out.push(if lc.is_ascii_digit() { '#' } else { lc });
            }
            last_space = false;
        } else if !last_space {
            out.push(' ');
            last_space = true;
        }
    }
    out.trim().to_string()
}

fn is_page_number_line(text: &str) -> bool {
    let t = text.trim().to_lowercase();
    if t.is_empty() || t.chars().count() > 24 {
        return false;
    }
    if t.chars().all(|c| c.is_ascii_digit()) {
        return true;
    }
    let cleaned: String = t
        .chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .collect();
    let words: Vec<&str> = cleaned.split_whitespace().collect();
    words.first() == Some(&"page")
        && words
            .iter()
            .all(|w| *w == "page" || *w == "of" || w.chars().all(|c| c.is_ascii_digit()))
        && words.len() >= 2
}

fn weighted_median_size<'a>(pages: impl Iterator<Item = &'a [Span]>) -> f64 {
    let mut weighted: Vec<(f64, usize)> = Vec::new();
    for span in pages.flatten() {
        weighted.push(((span.size * 2.0).round() / 2.0, span.text.chars().count()));
    }
    weighted.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let total: usize = weighted.iter().map(|(_, w)| *w).sum();
    if total == 0 {
        return 12.0;
    }
    let mut acc = 0usize;
    for (size, w) in &weighted {
        acc += *w;
        if acc * 2 >= total {
            return *size;
        }
    }
    12.0
}

fn table_block_len(lines: &[SLine], start: usize) -> usize {
    if start >= lines.len() || lines[start].cells.len() < 3 {
        return 0;
    }
    let mut counts: HashMap<usize, usize> = HashMap::new();
    let mut len = 0usize;
    for line in &lines[start..] {
        if line.cells.len() < 3 {
            break;
        }
        *counts.entry(line.cells.len()).or_default() += 1;
        len += 1;
    }
    if len < 3 {
        return 0;
    }
    let mode = counts.values().copied().max().unwrap_or(0);
    if mode * 100 >= len * 60 { len } else { 0 }
}

fn md_cell(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace('|', "\\|")
}

fn numbered_prefix(text: &str) -> Option<usize> {
    let digits: usize = text.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits == 0 || digits > 3 {
        return None;
    }
    let rest = &text[digits..];
    if let Some(r) = rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") ")) {
        if r.is_empty() { None } else { Some(digits + 2) }
    } else {
        None
    }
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

/// Structured PDF → Markdown: rebuild lines from content-stream
/// geometry (see the structured-extraction section above), classify
/// headings by size ratio to the weighted body size, join paragraphs,
/// keep bullets/numbered lists and mono blocks, align detected tables,
/// order columns left-then-right, and strip running headers/footers
/// repeated across pages. Pages whose structured text is much shorter
/// than the lopdf extraction (rotated text, CID fonts) fall back to
/// the plain-text heuristic for that page only.
pub fn pdf_to_markdown(bytes: &[u8]) -> Result<String, String> {
    let doc = load_pdf(bytes)?;
    // Fallback texts from the already-loaded doc (previously this
    // re-parsed the whole file via `lopdf_text::page_texts`).
    let page_numbers: Vec<u32> = doc.get_pages().keys().copied().collect();
    let fallback_pages: Vec<String> = page_numbers
        .iter()
        .map(|no| doc.extract_text(&[*no]).unwrap_or_default())
        .collect();
    let page_ids: Vec<ObjectId> = doc.get_pages().values().copied().collect();
    let mut all_spans: Vec<Vec<Span>> = Vec::with_capacity(page_ids.len());
    let mut page_usable: Vec<bool> = Vec::with_capacity(page_ids.len());
    for (index, page_id) in page_ids.iter().enumerate() {
        let (spans, rotated) = page_spans(&doc, *page_id);
        let structured_chars: usize = spans
            .iter()
            .map(|s| s.text.chars().filter(|c| !c.is_whitespace()).count())
            .sum();
        let fallback_chars: usize = fallback_pages
            .get(index)
            .map(|t| t.chars().filter(|c| !c.is_whitespace()).count())
            .unwrap_or(0);
        let usable = !rotated && (fallback_chars == 0 || structured_chars * 2 >= fallback_chars);
        all_spans.push(spans);
        page_usable.push(usable);
    }
    let body_size = weighted_median_size(
        all_spans
            .iter()
            .zip(&page_usable)
            .filter(|(_, usable)| **usable)
            .map(|(spans, _)| spans.as_slice()),
    )
    .max(1.0);

    // Lines per page (structured), with page width for column order.
    let mut page_lines: Vec<Vec<SLine>> = Vec::with_capacity(page_ids.len());
    for (index, page_id) in page_ids.iter().enumerate() {
        if page_usable[index] {
            let lines = spans_to_lines(&all_spans[index]);
            let (x0, _y0, w, _h) = crate::annotated::export_page_box(&doc, *page_id);
            // Lines are in page coordinates; the gutter test uses
            // positions relative to the page box origin.
            let shifted: Vec<SLine> = lines
                .into_iter()
                .map(|mut l| {
                    l.x -= x0;
                    l
                })
                .collect();
            page_lines.push(order_lines(shifted, w));
        } else {
            page_lines.push(Vec::new());
        }
    }

    // Running header/footer patterns: normalized texts occurring in
    // the first/last two lines of enough pages.
    let mut pattern_counts: HashMap<String, usize> = HashMap::new();
    for lines in &page_lines {
        let mut seen: HashSet<String> = HashSet::new();
        let edge: Vec<&SLine> = lines
            .iter()
            .take(2)
            .chain(lines.iter().rev().take(2))
            .collect();
        for line in edge {
            let key = normalize_key(&line.plain);
            if !key.is_empty() && seen.insert(key.clone()) {
                *pattern_counts.entry(key).or_default() += 1;
            }
        }
    }
    let page_total = page_lines.iter().filter(|l| !l.is_empty()).count();
    let required = if page_total <= 2 {
        page_total
    } else {
        (page_total * 3).div_ceil(5)
    };
    let running: HashSet<String> = pattern_counts
        .into_iter()
        .filter(|(_, count)| page_total >= 2 && *count >= required && required > 0)
        .map(|(key, _)| key)
        .collect();

    let mut out = String::new();
    let mut paragraph: Vec<String> = Vec::new();
    let flush = |out: &mut String, paragraph: &mut Vec<String>| {
        if !paragraph.is_empty() {
            out.push_str(&paragraph.join(" "));
            out.push_str("\n\n");
            paragraph.clear();
        }
    };

    for (index, lines) in page_lines.into_iter().enumerate() {
        flush(&mut out, &mut paragraph);
        let mut paragraph_last: Option<(f64, f64)> = None;
        let mut in_list = false;
        if !page_usable[index] {
            let page_text = fallback_pages.get(index).cloned().unwrap_or_default();
            let rendered = text_to_markdown(&[page_text]);
            out.push_str(rendered.trim());
            if !rendered.trim().is_empty() {
                out.push_str("\n\n");
            }
            continue;
        }
        let kept_len = lines.len();
        let kept: Vec<SLine> = lines
            .into_iter()
            .enumerate()
            .filter(|(pos, line)| {
                let at_edge = *pos < 2 || *pos + 2 >= kept_len;
                !(at_edge && running.contains(&normalize_key(&line.plain)))
                    && !(at_edge && is_page_number_line(&line.plain))
            })
            .map(|(_, line)| line)
            .collect();

        let mut i = 0usize;
        while i < kept.len() {
            let line = &kept[i];
            // Tables: aligned cell rows.
            let table_len = table_block_len(&kept, i);
            if table_len >= 3 {
                flush(&mut out, &mut paragraph);
                paragraph_last = None;
                in_list = false;
                let rows = &kept[i..i + table_len];
                let cols = rows[0].cells.len();
                let render_row = |cells: &[String]| {
                    let padded: Vec<String> = (0..cols)
                        .map(|c| md_cell(cells.get(c).map(String::as_str).unwrap_or("")))
                        .collect();
                    format!("| {} |", padded.join(" | "))
                };
                out.push_str(&render_row(&rows[0].cells));
                out.push('\n');
                out.push_str(&format!("|{}|\n", " --- |".repeat(cols)));
                for row in &rows[1..] {
                    out.push_str(&render_row(&row.cells));
                    out.push('\n');
                }
                out.push('\n');
                i += table_len;
                continue;
            }
            // Mono-dominant runs → fenced code.
            if line.mono_dominant {
                flush(&mut out, &mut paragraph);
                paragraph_last = None;
                in_list = false;
                out.push_str("```\n");
                while i < kept.len() && kept[i].mono_dominant {
                    out.push_str(&kept[i].plain);
                    out.push('\n');
                    i += 1;
                }
                out.push_str("```\n\n");
                continue;
            }
            // Headings by size ratio to body text.
            let ratio = if line.size > 0.0 {
                line.size / body_size
            } else {
                1.0
            };
            let plain_len = line.plain.chars().count();
            let heading_level = if ratio >= 1.45 && plain_len <= 200 {
                1
            } else if ratio >= 1.25 && plain_len <= 200 {
                2
            } else if ratio >= 1.18 && plain_len <= 120 {
                3
            } else {
                0
            };
            if heading_level > 0 {
                flush(&mut out, &mut paragraph);
                paragraph_last = None;
                in_list = false;
                out.push_str(&format!("{} {}\n\n", "#".repeat(heading_level), line.plain));
                i += 1;
                continue;
            }
            // Bullets.
            let bullet_rest = ["- ", "* ", "• ", "· "]
                .iter()
                .find_map(|p| line.plain.strip_prefix(p));
            if let Some(rest) = bullet_rest {
                flush(&mut out, &mut paragraph);
                paragraph_last = None;
                in_list = true;
                out.push_str(&format!("- {}\n", rest.trim()));
                i += 1;
                continue;
            }
            // Numbered list items.
            if let Some(prefix_len) = numbered_prefix(&line.plain)
                && (in_list || paragraph.is_empty())
            {
                flush(&mut out, &mut paragraph);
                paragraph_last = None;
                in_list = true;
                out.push_str(&format!("- {}\n", line.plain[prefix_len..].trim()));
                i += 1;
                continue;
            }
            in_list = false;
            // Paragraph continuation vs new paragraph (vertical gap).
            let gap_new = match &paragraph_last {
                Some(prev) => (prev.0 - line.y).abs() > prev.1.max(line.size) * 1.9,
                None => true,
            };
            if gap_new {
                flush(&mut out, &mut paragraph);
            }
            if let Some(prev_text) = paragraph.last_mut() {
                if prev_text.ends_with('-')
                    && line.styled.chars().next().is_some_and(|c| c.is_lowercase())
                {
                    prev_text.pop();
                    prev_text.push_str(&line.styled);
                } else {
                    prev_text.push(' ');
                    prev_text.push_str(&line.styled);
                }
                // Join into the single paragraph buffer line.
                let joined = paragraph.pop().unwrap();
                paragraph.push(joined);
            } else {
                paragraph.push(line.styled.clone());
            }
            paragraph_last = Some((line.y, line.size));
            i += 1;
        }
        flush(&mut out, &mut paragraph);
    }
    let trimmed = out.trim();
    if trimmed.is_empty() {
        Ok(String::new())
    } else {
        Ok(format!("{trimmed}\n"))
    }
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

    /// Build a PDF whose pages use absolute Tm positioning and three
    /// fonts (3=Helvetica, 4=Helvetica-Bold, 5=Courier).
    fn pdf_with_contents(pages: &[&str]) -> Vec<u8> {
        let mut objects: Vec<String> = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            String::new(), // pages, filled below
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>".to_string(),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Courier >>".to_string(),
        ];
        let kids: Vec<String> = (0..pages.len())
            .map(|i| format!("{} 0 R", 6 + i * 2))
            .collect();
        objects[1] = format!(
            "<< /Type /Pages /Kids [{}] /Count {} >>",
            kids.join(" "),
            pages.len()
        );
        for content in pages {
            objects.push(format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents {} 0 R /Resources << /Font << /F1 3 0 R /F2 4 0 R /F3 5 0 R >> >> >>",
                objects.len() + 2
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

    fn line(font: &str, size: u32, x: u32, y: u32, text: &str) -> String {
        format!("BT /{font} {size} Tf 1 0 0 1 {x} {y} Tm ({text}) Tj ET\n")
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

    fn pdf_with_big_image() -> Vec<u8> {
        // 2400x1800 gradient JPEG embedded full-page.
        let mut img = image::RgbImage::new(2400, 1800);
        for (x, y, px) in img.enumerate_pixels_mut() {
            *px = image::Rgb([
                ((x * 255) / 2400) as u8,
                ((y * 255) / 1800) as u8,
                ((x + y) % 255) as u8,
            ]);
        }
        let mut jpeg: Vec<u8> = Vec::new();
        {
            use image::ImageEncoder as _;
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 92)
                .write_image(img.as_raw(), 2400, 1800, image::ExtendedColorType::Rgb8)
                .unwrap();
        }
        let mut doc = Document::new();
        let pages_id = doc.new_object_id();
        let catalog_id = doc.new_object_id();
        let mut img_dict = Dictionary::new();
        img_dict.set("Type", Object::Name(b"XObject".to_vec()));
        img_dict.set("Subtype", Object::Name(b"Image".to_vec()));
        img_dict.set("Width", Object::Integer(2400));
        img_dict.set("Height", Object::Integer(1800));
        img_dict.set("ColorSpace", Object::Name(b"DeviceRGB".to_vec()));
        img_dict.set("BitsPerComponent", Object::Integer(8));
        img_dict.set("Filter", Object::Name(b"DCTDecode".to_vec()));
        let img_id = doc.add_object(Object::Stream(lopdf::Stream::new(img_dict, jpeg)));
        let content_id = doc.add_object(Object::Stream(lopdf::Stream::new(
            Dictionary::new(),
            b"q 612 0 0 792 0 0 cm /Im1 Do Q\n".to_vec(),
        )));
        let mut xobjects = Dictionary::new();
        xobjects.set("Im1", Object::Reference(img_id));
        let mut resources = Dictionary::new();
        resources.set("XObject", Object::Dictionary(xobjects));
        let mut page = Dictionary::new();
        page.set("Type", Object::Name(b"Page".to_vec()));
        page.set("Parent", Object::Reference(pages_id));
        page.set(
            "MediaBox",
            Object::Array(vec![
                Object::Integer(0),
                Object::Integer(0),
                Object::Integer(612),
                Object::Integer(792),
            ]),
        );
        page.set("Contents", Object::Reference(content_id));
        page.set("Resources", Object::Dictionary(resources));
        let page_id = doc.add_object(Object::Dictionary(page));
        let mut pages_dict = Dictionary::new();
        pages_dict.set("Type", Object::Name(b"Pages".to_vec()));
        pages_dict.set("Kids", Object::Array(vec![Object::Reference(page_id)]));
        pages_dict.set("Count", Object::Integer(1));
        doc.set_object(pages_id, Object::Dictionary(pages_dict));
        let mut catalog = Dictionary::new();
        catalog.set("Type", Object::Name(b"Catalog".to_vec()));
        catalog.set("Pages", Object::Reference(pages_id));
        doc.set_object(catalog_id, Object::Dictionary(catalog));
        doc.trailer.set("Root", Object::Reference(catalog_id));
        let mut out = Vec::new();
        doc.save_to(&mut out).unwrap();
        out
    }

    #[test]
    fn merge_streaming_matches_merge_and_propagates_errors() {
        let a = minimal_pdf(2, "A");
        let b = minimal_pdf(1, "B");
        let streamed =
            merge_pdfs_streaming(vec![Ok(a.clone()), Ok(b.clone())].into_iter()).unwrap();
        assert_eq!(pdf_page_count(&streamed).unwrap(), 3);
        assert!(pdf_to_text(&streamed).unwrap().contains("A1"));

        let failing = merge_pdfs_streaming(vec![Ok(a), Err("boom".to_string()), Ok(b)].into_iter());
        assert_eq!(failing.unwrap_err(), "boom");

        let empty = merge_pdfs_streaming(std::iter::empty::<Result<Vec<u8>, String>>());
        assert!(empty.is_err());
    }

    #[test]
    fn compress_lossy_downscales_images_and_reports_progress() {
        let src = pdf_with_big_image();
        let seen = std::cell::RefCell::new(Vec::new());
        let out = compress_pdf_options(
            &src,
            &CompressOptions {
                level: CompressLevel::Balanced,
                grayscale: false,
            },
            &|done, total| {
                seen.borrow_mut().push((done, total));
                true
            },
        )
        .unwrap();
        assert!(out.len() < src.len(), "{} !< {}", out.len(), src.len());
        assert_eq!(pdf_page_count(&out).unwrap(), 1);
        let doc = Document::load_mem(&out).unwrap();
        let page_id = *doc.get_pages().get(&1).unwrap();
        let (direct, ids) = doc.get_page_resources(page_id).unwrap();
        let mut res_dicts: Vec<&Dictionary> = Vec::new();
        if let Some(d) = direct {
            res_dicts.push(d);
        }
        for res_id in ids {
            if let Ok(d) = doc.get_dictionary(res_id) {
                res_dicts.push(d);
            }
        }
        let mut widths = Vec::new();
        for res in res_dicts {
            if let Ok(xo) = res.get(b"XObject").and_then(Object::as_dict)
                && let Ok(Object::Reference(img_id)) = xo.get(b"Im1")
                && let Ok(stream) = doc.get_object(*img_id).and_then(Object::as_stream)
            {
                widths.push(
                    stream
                        .dict
                        .get(b"Width")
                        .and_then(Object::as_i64)
                        .unwrap_or(0),
                );
            }
        }
        // 612pt at 150dpi = 1275px max.
        assert!(
            !widths.is_empty() && widths.iter().all(|w| *w <= 1275 && *w > 0),
            "{widths:?}"
        );
        assert!(seen.borrow().contains(&(1, 1)), "{:?}", seen.borrow());
    }

    #[test]
    fn compress_lossy_falls_back_when_not_smaller() {
        let src = minimal_pdf(2, "A");
        let out = compress_pdf_options(
            &src,
            &CompressOptions {
                level: CompressLevel::Smallest,
                grayscale: true,
            },
            &|_, _| true,
        )
        .unwrap();
        // No images to shrink; lopdf re-serialisation may still be
        // smaller than the hand-built fixture, which is fine — the
        // guarantee is only "never larger than the input".
        assert!(out.len() <= src.len());
        assert_eq!(pdf_page_count(&out).unwrap(), 2);
    }

    #[test]
    fn compress_cancel_aborts() {
        let src = pdf_with_big_image();
        let err = compress_pdf_options(
            &src,
            &CompressOptions {
                level: CompressLevel::Balanced,
                grayscale: false,
            },
            &|_, _| false,
        )
        .unwrap_err();
        assert_eq!(err, "cancelled");
    }

    #[test]
    fn watermark_and_page_numbers_stamp_content() {
        let src = minimal_pdf(2, "A");
        let out = watermark_pdf(&src, "DRAFT", 0.3, true).unwrap();
        assert_eq!(pdf_page_count(&out).unwrap(), 2);
        let doc = Document::load_mem(&out).unwrap();
        let page_id = *doc.get_pages().get(&1).unwrap();
        let content = String::from_utf8_lossy(&doc.get_page_content(page_id).unwrap()).into_owned();
        assert!(content.contains("(DRAFT)"), "{content}");
        assert!(content.contains("/HippoGs gs"), "{content}");

        let out = add_page_numbers_pdf(&src, "center", false, true).unwrap();
        let doc = Document::load_mem(&out).unwrap();
        let page_id = *doc.get_pages().get(&2).unwrap();
        let content = String::from_utf8_lossy(&doc.get_page_content(page_id).unwrap()).into_owned();
        assert!(content.contains("(2 / 2)"), "{content}");

        assert!(watermark_pdf(&src, "日本語", 0.3, true).is_err());
        assert!(add_page_numbers_pdf(&src, "middle", false, false).is_err());
    }

    #[test]
    fn watermark_shares_resources_for_shared_source_resources() {
        // Three pages sharing one indirect /Resources object: stamping
        // must reuse a single merged resources object for all of them.
        let mut doc = Document::new();
        let pages_id = doc.new_object_id();
        let catalog_id = doc.new_object_id();
        let mut font = Dictionary::new();
        font.set("Type", Object::Name(b"Font".to_vec()));
        font.set("Subtype", Object::Name(b"Type1".to_vec()));
        font.set("BaseFont", Object::Name(b"Helvetica".to_vec()));
        let font_id = doc.add_object(Object::Dictionary(font));
        let mut fonts = Dictionary::new();
        fonts.set("F1", Object::Reference(font_id));
        let mut resources = Dictionary::new();
        resources.set("Font", Object::Dictionary(fonts));
        let shared_res_id = doc.add_object(Object::Dictionary(resources));
        let mut kids = Vec::new();
        for _ in 0..3 {
            let content_id = doc.add_object(Object::Stream(lopdf::Stream::new(
                Dictionary::new(),
                b"BT /F1 12 Tf 72 720 Td (Hi) Tj ET\n".to_vec(),
            )));
            let mut page = Dictionary::new();
            page.set("Type", Object::Name(b"Page".to_vec()));
            page.set("Parent", Object::Reference(pages_id));
            page.set(
                "MediaBox",
                Object::Array(vec![
                    Object::Integer(0),
                    Object::Integer(0),
                    Object::Integer(612),
                    Object::Integer(792),
                ]),
            );
            page.set("Contents", Object::Reference(content_id));
            page.set("Resources", Object::Reference(shared_res_id));
            let page_id = doc.add_object(Object::Dictionary(page));
            kids.push(Object::Reference(page_id));
        }
        let mut pages_dict = Dictionary::new();
        pages_dict.set("Type", Object::Name(b"Pages".to_vec()));
        pages_dict.set("Kids", Object::Array(kids));
        pages_dict.set("Count", Object::Integer(3));
        doc.set_object(pages_id, Object::Dictionary(pages_dict));
        let mut catalog = Dictionary::new();
        catalog.set("Type", Object::Name(b"Catalog".to_vec()));
        catalog.set("Pages", Object::Reference(pages_id));
        doc.set_object(catalog_id, Object::Dictionary(catalog));
        doc.trailer.set("Root", Object::Reference(catalog_id));
        let mut src = Vec::new();
        doc.save_to(&mut src).unwrap();

        let out = watermark_pdf(&src, "DRAFT", 0.3, false).unwrap();
        let reloaded = Document::load_mem(&out).unwrap();
        let mut res_ids = Vec::new();
        for page_id in reloaded.get_pages().values() {
            let page = reloaded.get_dictionary(*page_id).unwrap();
            res_ids.push(
                page.get(b"Resources")
                    .and_then(Object::as_reference)
                    .unwrap(),
            );
        }
        assert_eq!(res_ids.len(), 3);
        assert!(
            res_ids.iter().all(|id| *id == res_ids[0]),
            "expected one shared resources object, got {res_ids:?}"
        );
    }

    #[test]
    fn compress_keeps_pages() {
        let pdf = minimal_pdf(2, "A");
        let out = compress_pdf(&pdf).unwrap();
        assert_eq!(pdf_page_count(&out).unwrap(), 2);
    }

    #[test]
    fn structured_markdown_headings_table_and_running_furniture() {
        let mut p1 = String::new();
        p1.push_str(&line("F1", 9, 72, 750, "My Journal"));
        p1.push_str(&line("F2", 24, 72, 720, "Big Title"));
        p1.push_str(&line("F1", 12, 72, 690, "The quick brown fox"));
        p1.push_str(&line("F1", 12, 72, 672, "jumps over dogs."));
        p1.push_str(&line("F1", 12, 72, 650, "\\225 first point"));
        for (row_y, cells) in [
            (610, ["Name", "Count", "Note"]),
            (592, ["Apples", "3", "ripe"]),
            (574, ["Pears", "5", "green"]),
        ] {
            for (cx, cell) in [72, 200, 330].into_iter().zip(cells) {
                p1.push_str(&line("F1", 12, cx, row_y, cell));
            }
        }
        p1.push_str(&line("F1", 9, 300, 20, "Confidential Draft"));
        p1.push_str(&line("F1", 9, 300, 32, "1"));
        let mut p2 = String::new();
        p2.push_str(&line("F1", 9, 72, 750, "My Journal"));
        p2.push_str(&line("F2", 15, 72, 720, "Second Section"));
        p2.push_str(&line("F1", 12, 72, 690, "More body text follows here."));
        p2.push_str(&line("F1", 9, 300, 20, "Confidential Draft"));
        p2.push_str(&line("F1", 9, 300, 32, "2"));

        let md = pdf_to_markdown(&pdf_with_contents(&[&p1, &p2])).unwrap();
        assert!(md.contains("# Big Title"), "{md}");
        assert!(md.contains("## Second Section"), "{md}");
        assert!(md.contains("The quick brown fox jumps over dogs."), "{md}");
        assert!(md.contains("- first point"), "{md}");
        assert!(md.contains("| Name | Count | Note |"), "{md}");
        assert!(md.contains("| --- | --- | --- |"), "{md}");
        assert!(md.contains("| Apples | 3 | ripe |"), "{md}");
        assert!(!md.contains("Confidential Draft"), "{md}");
        assert!(!md.contains("My Journal"), "{md}");
    }

    #[test]
    #[ignore = "perf spike: run with --release --ignored"]
    fn perf_pdf_to_markdown_large() {
        let mut md = String::from("# Big Document\n\n");
        for i in 0..8000 {
            md.push_str(&format!(
                "Paragraph {i} with a fair amount of ordinary body text that the layout engine must wrap into several lines on the page.\n\n"
            ));
        }
        let pdf = crate::markdown_to_pdf(md.as_bytes()).unwrap();
        let pages = pdf_page_count(&pdf).unwrap();
        let t = std::time::Instant::now();
        let text = pdf_to_text(&pdf).unwrap();
        eprintln!(
            "pdf_to_text: {} pages, {} bytes in {:?}",
            pages,
            text.len(),
            t.elapsed()
        );
        let t = std::time::Instant::now();
        let out = pdf_to_markdown(&pdf).unwrap();
        eprintln!(
            "pdf_to_markdown: {} pages, {} bytes in {:?}",
            pages,
            out.len(),
            t.elapsed()
        );
        assert!(pages > 100);
        assert!(out.contains("Paragraph 0"));
    }

    #[test]
    #[ignore = "perf spike: run with --release --ignored"]
    fn perf_compress_balanced_multi_image() {
        let one = pdf_with_big_image();
        let pdf = merge_pdfs(&[one.clone(), one.clone(), one.clone(), one]).unwrap();
        let t = std::time::Instant::now();
        let out = compress_pdf_options(
            &pdf,
            &CompressOptions {
                level: CompressLevel::Balanced,
                grayscale: false,
            },
            &|_, _| true,
        )
        .unwrap();
        eprintln!(
            "compress balanced 4x2400x1800: {} -> {} bytes in {:?}",
            pdf.len(),
            out.len(),
            t.elapsed()
        );
        assert_eq!(pdf_page_count(&out).unwrap(), 4);
        assert!(out.len() < pdf.len());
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
