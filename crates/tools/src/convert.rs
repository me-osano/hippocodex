//! Format conversions: Markdown→PDF, Word→PDF, images→PDF, PNG→JPEG.

use crate::layout::{BuiltPage, Para, build_pdf, paras_to_pdf};
use lopdf::{Dictionary, Object};
use std::io::Cursor;

// ---------------------------------------------------------------------------
// Markdown (deliberate subset: headings, paragraphs, lists, quotes, code
// fences, rules, tables-as-text; inline markup stripped to plain text)
// ---------------------------------------------------------------------------

fn strip_inline(text: &str) -> String {
    strip_inline_depth(text, 0)
}

fn strip_inline_depth(text: &str, depth: usize) -> String {
    // Images ![alt](url) -> alt ; links [text](url) -> text ; emphasis
    // and code markers dropped — all in one pass. Bracket pairs are
    // matched with a stack first (O(n)), instead of rescanning to
    // end-of-text per '[' (worst-case quadratic on bracket-heavy text).
    let chars: Vec<char> = text.chars().collect();
    let mut matching: Vec<Option<usize>> = vec![None; chars.len()];
    let mut stack: Vec<usize> = Vec::new();
    for (idx, &c) in chars.iter().enumerate() {
        match c {
            '[' => stack.push(idx),
            ']' => {
                if let Some(open) = stack.pop() {
                    matching[open] = Some(idx);
                }
            }
            _ => {}
        }
    }
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '!' if i + 1 < chars.len() && chars[i + 1] == '[' => {
                if let Some(end) = matching[i + 1] {
                    let alt: String = chars[i + 2..end].iter().collect();
                    out.push_str(&strip_label(&alt, depth));
                    i = skip_link_target(&chars, end);
                } else {
                    out.push('!');
                    i += 1;
                }
            }
            '[' => {
                if let Some(end) = matching[i] {
                    let label: String = chars[i + 1..end].iter().collect();
                    out.push_str(&strip_label(&label, depth));
                    i = skip_link_target(&chars, end);
                } else {
                    out.push('[');
                    i += 1;
                }
            }
            '*' | '`' | '~' => i += 1,
            '_' if i + 1 < chars.len() && chars[i + 1] == '_' => i += 2,
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

/// Strip a link label/alt recursively, with a depth cap so deeply
/// nested brackets cannot overflow the stack; past the cap only
/// emphasis markers are removed (brackets kept literally).
fn strip_label(text: &str, depth: usize) -> String {
    if depth >= 32 {
        return text
            .chars()
            .filter(|c| !matches!(c, '*' | '`' | '~'))
            .collect::<String>()
            .replace("__", "");
    }
    strip_inline_depth(text, depth + 1)
}

fn skip_link_target(chars: &[char], close: usize) -> usize {
    // chars[close] == ']'; skip "(url)" when present.
    let mut i = close + 1;
    if i < chars.len() && chars[i] == '(' {
        while i < chars.len() && chars[i] != ')' {
            i += 1;
        }
        if i < chars.len() {
            i += 1;
        }
    }
    i
}

fn parse_markdown(text: &str) -> Vec<Para> {
    let mut paras: Vec<Para> = Vec::new();
    let mut paragraph: Vec<String> = Vec::new();
    let mut in_fence = false;

    let flush = |paras: &mut Vec<Para>, paragraph: &mut Vec<String>| {
        if !paragraph.is_empty() {
            paras.push(Para::body(strip_inline(&paragraph.join(" "))));
            paragraph.clear();
        }
    };

    for raw_line in text.lines() {
        let line = raw_line.trim_end();
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            flush(&mut paras, &mut paragraph);
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            paras.push(Para::code_line(line.to_string()));
            continue;
        }
        if trimmed.is_empty() {
            flush(&mut paras, &mut paragraph);
            continue;
        }
        // Heading (# .. ######)
        let hashes = trimmed.chars().take_while(|&c| c == '#').count();
        if (1..=6).contains(&hashes)
            && trimmed.chars().nth(hashes) == Some(' ')
            && !trimmed[hashes..].trim().is_empty()
        {
            flush(&mut paras, &mut paragraph);
            let level = hashes.min(3) as u8;
            paras.push(Para::heading(strip_inline(trimmed[hashes..].trim()), level));
            continue;
        }
        if matches!(trimmed, "---" | "***" | "___") {
            flush(&mut paras, &mut paragraph);
            paras.push(Para {
                space_before: 12.0,
                ..Para::body(String::new())
            });
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("> ") {
            flush(&mut paras, &mut paragraph);
            let mut quote = Para::body(strip_inline(rest));
            quote.italic = true;
            quote.indent = 12.0;
            paras.push(quote);
            continue;
        }
        let bullet = ["- ", "* ", "+ "]
            .iter()
            .find_map(|p| trimmed.strip_prefix(p));
        let numbered = {
            let mut digits = 0;
            for ch in trimmed.chars() {
                if ch.is_ascii_digit() {
                    digits += 1;
                } else {
                    break;
                }
            }
            if digits > 0 && trimmed[digits..].starts_with(". ") {
                Some(&trimmed[digits + 2..])
            } else {
                None
            }
        };
        if let Some(rest) = bullet.or(numbered) {
            flush(&mut paras, &mut paragraph);
            let mut item = Para::body(strip_inline(rest));
            item.indent = 14.0;
            paras.push(item);
            continue;
        }
        paragraph.push(trimmed.to_string());
    }
    flush(&mut paras, &mut paragraph);
    paras
}

pub fn markdown_to_pdf(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let text = String::from_utf8_lossy(bytes).into_owned();
    let paras = parse_markdown(&text);
    paras_to_pdf(&paras)
}

// ---------------------------------------------------------------------------
// Word (.docx): paragraphs + heading styles + bullets from document.xml
// ---------------------------------------------------------------------------

pub fn docx_to_pdf(bytes: &[u8]) -> Result<Vec<u8>, String> {
    // Guarded extraction (central-directory caps, bounded inflation)
    // shared with the viewer via hippo-document; the style-faithful
    // XML walk below stays local because layout needs heading levels
    // and bullet indents that the viewer's WordBlock model drops.
    let xml_bytes = hippo_document::docx::validated_document_xml(bytes)
        .map_err(|e| format!("not a readable Word document: {e}"))?;
    let xml = String::from_utf8_lossy(&xml_bytes).into_owned();
    let paras = parse_docx_xml(&xml)?;
    paras_to_pdf(&paras)
}

fn parse_docx_xml(xml: &str) -> Result<Vec<Para>, String> {
    use quick_xml::Reader;
    use quick_xml::events::Event;
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut paras: Vec<Para> = Vec::new();
    let mut current = String::new();
    let mut style_level: u8 = 0; // 0 body, 1..3 headings
    let mut bullet = false;
    let mut in_paragraph = false;
    let mut in_text = false;

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => match e.name().as_ref() {
                b"w:p" => {
                    in_paragraph = true;
                    current.clear();
                    style_level = 0;
                    bullet = false;
                }
                b"w:pStyle" if in_paragraph => {
                    for attr in e.attributes().flatten() {
                        if attr.key.as_ref().ends_with(b"val")
                            && let Ok(val) = std::str::from_utf8(&attr.value)
                        {
                            style_level = match val {
                                "Title" => 1,
                                "Heading1" => 1,
                                "Heading2" => 2,
                                "Heading3" => 3,
                                _ => 0,
                            };
                        }
                    }
                }
                b"w:numPr" if in_paragraph => bullet = true,
                b"w:t" => in_text = true,
                b"w:tab" | b"w:br" if in_paragraph => current.push(' '),
                _ => {}
            },
            Ok(Event::Text(e)) => {
                if in_text && in_paragraph {
                    let decoded = e
                        .xml_content(quick_xml::XmlVersion::Implicit1_0)
                        .unwrap_or_else(|_| e.decode().unwrap_or_default());
                    current.push_str(&decoded);
                }
            }
            Ok(Event::End(e)) => match e.name().as_ref() {
                b"w:t" => in_text = false,
                b"w:p" => {
                    in_paragraph = false;
                    let text = strip_inline(current.trim());
                    if !text.is_empty() {
                        let mut para = if style_level > 0 {
                            Para::heading(text, style_level)
                        } else if bullet {
                            let mut p = Para::body(format!("• {text}"));
                            p.indent = 14.0;
                            p
                        } else {
                            Para::body(text)
                        };
                        if style_level == 0 && !bullet {
                            para.space_before = 2.0;
                        }
                        paras.push(para);
                    }
                    current.clear();
                }
                _ => {}
            },
            Ok(Event::Empty(e)) => {
                if in_paragraph && matches!(e.name().as_ref(), b"w:tab" | b"w:br") {
                    current.push(' ');
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(e) => return Err(format!("could not parse document.xml: {e}")),
        }
    }
    if paras.is_empty() {
        return Err("the Word document contains no text".to_string());
    }
    Ok(paras)
}

// ---------------------------------------------------------------------------
// Images → PDF (JPEG passthrough; everything else decoded to raw RGB)
// ---------------------------------------------------------------------------

fn sniff_image(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("JPEG")
    } else if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some("PNG")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("GIF")
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("WebP")
    } else if bytes.starts_with(b"BM") {
        Some("BMP")
    } else {
        None
    }
}

/// Encode a decoded image as JPEG without an extra RGB copy when it
/// is already RGB8/Luma8 (`into_rgb8`-style move semantics).
fn jpeg_bytes(img: image::DynamicImage, quality: u8) -> Result<Vec<u8>, String> {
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

/// Encode raw RGB8 pixels as JPEG (PDF→JPG pipeline: the worker can
/// hand over rasters directly, skipping the PNG encode/decode leg).
pub fn rgb_to_jpeg(rgb: &[u8], width: u32, height: u32, quality: u8) -> Result<Vec<u8>, String> {
    use image::ImageEncoder as _;
    if rgb.len() < (width as usize) * (height as usize) * 3 {
        return Err("rendered page raster is too small".to_string());
    }
    let mut out: Vec<u8> = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality)
        .write_image(rgb, width, height, image::ExtendedColorType::Rgb8)
        .map_err(|e| format!("could not encode JPEG: {e}"))?;
    Ok(out)
}

fn has_transparency(img: &image::DynamicImage) -> bool {
    match img {
        image::DynamicImage::ImageRgba8(rgba) => rgba.pixels().any(|p| p[3] < 250),
        image::DynamicImage::ImageLumaA8(la) => la.pixels().any(|p| p[1] < 250),
        _ => false,
    }
}

/// Composite over white (transparent pixels must not become black
/// when the alpha channel is dropped for RGB embedding).
fn flatten_alpha_over_white(img: image::DynamicImage) -> image::RgbImage {
    let rgba = img.to_rgba8();
    let (w, h) = (rgba.width(), rgba.height());
    let mut out = image::RgbImage::new(w, h);
    for (dst, src) in out.pixels_mut().zip(rgba.pixels()) {
        let a = src[3] as u32;
        let blend = |c: u8| ((c as u32 * a + 255 * (255 - a)) / 255) as u8;
        *dst = image::Rgb([blend(src[0]), blend(src[1]), blend(src[2])]);
    }
    out
}

fn image_dict(w: u32, h: u32, filter: &[u8]) -> Dictionary {
    let mut dict = Dictionary::new();
    dict.set("Type", Object::Name(b"XObject".to_vec()));
    dict.set("Subtype", Object::Name(b"Image".to_vec()));
    dict.set("Width", Object::Integer(w as i64));
    dict.set("Height", Object::Integer(h as i64));
    dict.set("ColorSpace", Object::Name(b"DeviceRGB".to_vec()));
    dict.set("BitsPerComponent", Object::Integer(8));
    dict.set("Filter", Object::Name(filter.to_vec()));
    dict
}

/// Inputs are consumed (JPEG bytes move into the output uncopied).
/// Large opaque non-JPEG images (photos) are re-encoded as JPEG —
/// measured ~2× faster and ~10× smaller than raw-RGB FlateEncode;
/// small or transparent images keep the lossless Flate path (fast
/// compression level) so diagrams/screenshots stay crisp.
pub fn images_to_pdf(inputs: Vec<Vec<u8>>) -> Result<Vec<u8>, String> {
    let total = inputs.len() as u32;
    images_to_pdf_streaming(inputs.into_iter().map(Ok), total, &|_, _| true)
}

/// Streaming variant: inputs are pulled (and dropped) one at a time,
/// with `progress(done, total)` after each image; returning false
/// aborts with `"cancelled"` (the desktop shell maps this to a
/// cancellation message and writes nothing).
pub fn images_to_pdf_streaming<I>(
    inputs: I,
    total: u32,
    progress: &dyn Fn(u32, u32) -> bool,
) -> Result<Vec<u8>, String>
where
    I: Iterator<Item = Result<Vec<u8>, String>>,
{
    if !progress(0, total) {
        return Err("cancelled".to_string());
    }
    let mut pages: Vec<BuiltPage> = Vec::new();
    let mut count: u32 = 0;
    for item in inputs {
        count += 1;
        if count as usize > crate::MAX_FILES {
            return Err(format!("too many images (max {})", crate::MAX_FILES));
        }
        let index = (count - 1) as usize;
        let bytes = item?;
        let Some(format) = sniff_image(&bytes) else {
            return Err(format!(
                "image {} is not a supported format (JPEG/PNG/GIF/WebP/BMP)",
                index + 1
            ));
        };
        let (width_px, height_px, stream_dict, content_bytes) = if format == "JPEG" {
            let reader = image::ImageReader::new(Cursor::new(&bytes))
                .with_guessed_format()
                .map_err(|e| e.to_string())?;
            let dims = reader
                .into_dimensions()
                .map_err(|e| format!("could not read image {}: {e}", index + 1))?;
            (
                dims.0,
                dims.1,
                image_dict(dims.0, dims.1, b"DCTDecode"),
                bytes,
            )
        } else {
            let decoded = image::load_from_memory(&bytes)
                .map_err(|e| format!("could not decode image {}: {e}", index + 1))?;
            let (w, h) = (decoded.width(), decoded.height());
            let pixels = w as u64 * h as u64;
            let transparent = has_transparency(&decoded);
            if transparent || pixels <= 2_000_000 {
                let rgb = if transparent {
                    flatten_alpha_over_white(decoded)
                } else {
                    decoded.into_rgb8()
                };
                let mut encoder =
                    flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
                use std::io::Write as _;
                encoder.write_all(rgb.as_raw()).map_err(|e| e.to_string())?;
                let compressed = encoder
                    .finish()
                    .map_err(|e| format!("could not compress image {}: {e}", index + 1))?;
                (w, h, image_dict(w, h, b"FlateDecode"), compressed)
            } else {
                let jpeg = jpeg_bytes(decoded, 85)
                    .map_err(|e| format!("could not encode image {}: {e}", index + 1))?;
                (w, h, image_dict(w, h, b"DCTDecode"), jpeg)
            }
        };
        // Fit into a Letter page box with margins.
        let box_w = 500.0f32;
        let box_h = 700.0f32;
        let scale = (box_w / width_px as f32).min(box_h / height_px as f32);
        let draw_w = width_px as f32 * scale;
        let draw_h = height_px as f32 * scale;
        let x = (612.0 - draw_w) / 2.0;
        let y = (792.0 - draw_h) / 2.0;
        let name = format!("Im{index}");
        let content = format!("q {draw_w} 0 0 {draw_h} {x} {y} cm /{name} Do Q\n").into_bytes();
        // The XObject object itself is inserted by build via extra_resources
        // replacement: we pass the stream through a placeholder resource
        // that build_pdf substitutes — instead, encode directly here by
        // using a dedicated assembly below.
        pages.push(BuiltPage {
            width: 612.0,
            height: 792.0,
            content,
            extra_resources: vec![(
                b"XObject".to_vec(),
                Object::Dictionary({
                    let mut xo = Dictionary::new();
                    xo.set(
                        name.as_bytes(),
                        Object::Stream(lopdf::Stream::new(stream_dict, content_bytes)),
                    );
                    xo
                }),
            )],
        });
        if !progress(count, total) {
            return Err("cancelled".to_string());
        }
    }
    if count == 0 {
        return Err("choose at least one image".to_string());
    }
    build_pdf(pages)
}

/// Re-encode PNG bytes (from the PDF renderer) as JPEG.
pub fn png_to_jpeg(png_bytes: &[u8], quality: u8) -> Result<Vec<u8>, String> {
    let decoded = image::load_from_memory(png_bytes)
        .map_err(|e| format!("could not decode rendered page: {e}"))?;
    jpeg_bytes(decoded, quality)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_subset_parses() {
        let md = "# Title\n\nHello **world** and [link](https://x.test).\n\n- one\n- two\n\n```\ncode()\n```\n";
        let paras = parse_markdown(md);
        assert!(
            paras
                .iter()
                .any(|p| p.size >= 24.0 && p.text.contains("Title"))
        );
        assert!(
            paras
                .iter()
                .any(|p| p.text.contains("Hello world and link."))
        );
        assert!(paras.iter().any(|p| p.mono && p.text.contains("code()")));
    }

    #[test]
    fn strip_inline_links_and_emphasis() {
        assert_eq!(
            strip_inline("a [**b**](u) [[x] *em* __s__ _u_ `c`"),
            "a b [x em s _u_ c"
        );
        assert_eq!(strip_inline("![alt *x*](u)"), "alt x");
        assert_eq!(strip_inline("no brackets ] here"), "no brackets ] here");
        // Deeply nested brackets must not overflow via label recursion.
        let deep = format!("{}x{}", "[".repeat(10_000), "]".repeat(10_000));
        assert!(strip_inline(&deep).contains('x'));
    }

    #[test]
    fn markdown_to_pdf_produces_pdf() {
        let pdf = markdown_to_pdf(b"# Hi\n\nBody text.\n").unwrap();
        assert!(pdf.starts_with(b"%PDF-"));
    }

    #[test]
    #[ignore = "perf spike: run with --release --ignored"]
    fn perf_images_to_pdf_png_large() {
        let mut img = image::RgbImage::new(2000, 1500);
        for (x, y, px) in img.enumerate_pixels_mut() {
            *px = image::Rgb([
                ((x * 255) / 2000) as u8,
                ((y * 255) / 1500) as u8,
                ((x + y) % 255) as u8,
            ]);
        }
        let mut png: Vec<u8> = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let inputs = vec![png.clone(), png.clone(), png.clone(), png];
        let t = std::time::Instant::now();
        let pdf = images_to_pdf(inputs).unwrap();
        eprintln!(
            "images_to_pdf 4xPNG 2000x1500: {} bytes in {:?}",
            pdf.len(),
            t.elapsed()
        );
        assert_eq!(crate::pdf_page_count(&pdf).unwrap(), 4);
    }

    #[test]
    fn images_to_pdf_streaming_progress_and_cancel() {
        let mut img = image::RgbImage::new(8, 8);
        for px in img.pixels_mut() {
            *px = image::Rgb([10, 20, 30]);
        }
        let mut png: Vec<u8> = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let seen = std::cell::RefCell::new(Vec::new());
        let pdf = images_to_pdf_streaming(
            vec![Ok(png.clone()), Ok(png.clone())].into_iter(),
            2,
            &|done, total| {
                seen.borrow_mut().push((done, total));
                true
            },
        )
        .unwrap();
        assert_eq!(crate::pdf_page_count(&pdf).unwrap(), 2);
        assert!(seen.borrow().contains(&(0, 2)));
        assert!(seen.borrow().contains(&(2, 2)));

        let err = images_to_pdf_streaming(vec![Ok(png)].into_iter(), 1, &|_, _| false).unwrap_err();
        assert_eq!(err, "cancelled");
    }

    #[test]
    fn images_to_pdf_round_trips_through_lopdf_tools() {
        // Regression: image streams used to be serialized inline inside
        // the page dictionary; lopdf re-parsing then dropped the page
        // object (0 pages) and pruning tools destroyed the file.
        let mut img = image::RgbImage::new(16, 16);
        for px in img.pixels_mut() {
            *px = image::Rgb([200, 40, 40]);
        }
        let mut png: Vec<u8> = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let pdf = images_to_pdf(vec![png.clone(), png]).unwrap();
        assert_eq!(crate::pdf_page_count(&pdf).unwrap(), 2);
        let compressed = crate::compress_pdf_options(
            &pdf,
            &crate::CompressOptions {
                level: crate::CompressLevel::Balanced,
                grayscale: false,
            },
            &|_, _| true,
        )
        .unwrap();
        assert_eq!(crate::pdf_page_count(&compressed).unwrap(), 2);
        let text = crate::pdf_to_text(&pdf).unwrap();
        let _ = text; // image-only pages: extraction must not error
    }
}
