//! Format conversions: Markdown→PDF, Word→PDF, images→PDF, PNG→JPEG.

use crate::layout::{paras_to_pdf, Para, BuiltPage, build_pdf};
use lopdf::{Dictionary, Object};
use std::io::{Cursor, Read};

// ---------------------------------------------------------------------------
// Markdown (deliberate subset: headings, paragraphs, lists, quotes, code
// fences, rules, tables-as-text; inline markup stripped to plain text)
// ---------------------------------------------------------------------------

fn strip_inline(text: &str) -> String {
    // Images ![alt](url) -> alt ; links [text](url) -> text (simple scan).
    let mut out = String::with_capacity(text.len());
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '!' && i + 1 < chars.len() && chars[i + 1] == '['
            && let Some(end) = find_link_end(&chars, i + 1)
        {
            let alt: String = chars[i + 2..end].iter().collect();
            out.push_str(&alt);
            i = skip_link_target(&chars, end);
            continue;
        }
        if chars[i] == '['
            && let Some(end) = find_link_end(&chars, i)
        {
            let label: String = chars[i + 1..end].iter().collect();
            out.push_str(&label);
            i = skip_link_target(&chars, end);
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    // Emphasis/code markers.
    out.replace("**", "")
        .replace("__", "")
        .replace(['`', '~', '*'], "")
}

fn find_link_end(chars: &[char], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (offset, ch) in chars.iter().enumerate().skip(open) {
        match ch {
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(offset);
                }
            }
            _ => {}
        }
    }
    None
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
            paras.push(Para::heading(
                strip_inline(trimmed[hashes..].trim()),
                level,
            ));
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
    let cursor = Cursor::new(bytes);
    let mut archive =
        zip::ZipArchive::new(cursor).map_err(|e| format!("not a Word document: {e}"))?;
    let mut xml = String::new();
    {
        let mut entry = archive
            .by_name("word/document.xml")
            .map_err(|_| "not a Word document (word/document.xml missing)".to_string())?;
        entry
            .read_to_string(&mut xml)
            .map_err(|e| format!("could not read document.xml: {e}"))?;
    }
    let paras = parse_docx_xml(&xml)?;
    paras_to_pdf(&paras)
}

fn parse_docx_xml(xml: &str) -> Result<Vec<Para>, String> {
    use quick_xml::events::Event;
    use quick_xml::Reader;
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
            Ok(Event::Start(e)) => {
                match e.name().as_ref() {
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
                }
            }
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

pub fn images_to_pdf(inputs: &[Vec<u8>]) -> Result<Vec<u8>, String> {
    if inputs.is_empty() {
        return Err("choose at least one image".to_string());
    }
    if inputs.len() > crate::MAX_FILES {
        return Err(format!("too many images (max {})", crate::MAX_FILES));
    }
    let mut pages: Vec<BuiltPage> = Vec::new();
    for (index, bytes) in inputs.iter().enumerate() {
        let Some(format) = sniff_image(bytes) else {
            return Err(format!(
                "image {} is not a supported format (JPEG/PNG/GIF/WebP/BMP)",
                index + 1
            ));
        };
        let (width_px, height_px, stream_dict, content_bytes) = if format == "JPEG" {
            let reader = image::ImageReader::new(Cursor::new(bytes))
                .with_guessed_format()
                .map_err(|e| e.to_string())?;
            let dims = reader
                .into_dimensions()
                .map_err(|e| format!("could not read image {}: {e}", index + 1))?;
            let mut dict = Dictionary::new();
            dict.set("Type", Object::Name(b"XObject".to_vec()));
            dict.set("Subtype", Object::Name(b"Image".to_vec()));
            dict.set("Width", Object::Integer(dims.0 as i64));
            dict.set("Height", Object::Integer(dims.1 as i64));
            dict.set("ColorSpace", Object::Name(b"DeviceRGB".to_vec()));
            dict.set("BitsPerComponent", Object::Integer(8));
            dict.set("Filter", Object::Name(b"DCTDecode".to_vec()));
            (dims.0, dims.1, dict, bytes.clone())
        } else {
            let decoded = image::load_from_memory(bytes)
                .map_err(|e| format!("could not decode image {}: {e}", index + 1))?;
            let rgb = decoded.to_rgb8();
            let (w, h) = (rgb.width(), rgb.height());
            let mut encoder = flate2::write::ZlibEncoder::new(
                Vec::new(),
                flate2::Compression::default(),
            );
            use std::io::Write as _;
            encoder
                .write_all(rgb.as_raw())
                .map_err(|e| e.to_string())?;
            let compressed = encoder
                .finish()
                .map_err(|e| format!("could not compress image {}: {e}", index + 1))?;
            let mut dict = Dictionary::new();
            dict.set("Type", Object::Name(b"XObject".to_vec()));
            dict.set("Subtype", Object::Name(b"Image".to_vec()));
            dict.set("Width", Object::Integer(w as i64));
            dict.set("Height", Object::Integer(h as i64));
            dict.set("ColorSpace", Object::Name(b"DeviceRGB".to_vec()));
            dict.set("BitsPerComponent", Object::Integer(8));
            dict.set("Filter", Object::Name(b"FlateDecode".to_vec()));
            (w, h, dict, compressed)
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
        let content = format!("q {draw_w} 0 0 {draw_h} {x} {y} cm /{name} Do Q\n")
            .into_bytes();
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
    }
    build_pdf(pages)
}

/// Re-encode PNG bytes (from the PDF renderer) as JPEG.
pub fn png_to_jpeg(png_bytes: &[u8], quality: u8) -> Result<Vec<u8>, String> {
    let decoded = image::load_from_memory(png_bytes)
        .map_err(|e| format!("could not decode rendered page: {e}"))?;
    let rgb = decoded.to_rgb8();
    let mut out: Vec<u8> = Vec::new();
    {
        let encoder =
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality);
        use image::ImageEncoder as _;
        encoder
            .write_image(
                rgb.as_raw(),
                rgb.width(),
                rgb.height(),
                image::ExtendedColorType::Rgb8,
            )
            .map_err(|e| format!("could not encode JPEG: {e}"))?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_subset_parses() {
        let md = "# Title\n\nHello **world** and [link](https://x.test).\n\n- one\n- two\n\n```\ncode()\n```\n";
        let paras = parse_markdown(md);
        assert!(paras.iter().any(|p| p.size >= 24.0 && p.text.contains("Title")));
        assert!(paras.iter().any(|p| p.text.contains("Hello world and link.")));
        assert!(paras.iter().any(|p| p.mono && p.text.contains("code()")));
    }

    #[test]
    fn markdown_to_pdf_produces_pdf() {
        let pdf = markdown_to_pdf(b"# Hi\n\nBody text.\n").unwrap();
        assert!(pdf.starts_with(b"%PDF-"));
    }
}
