//! Minimal PDF writer + text layout used by the converters (Markdown→PDF,
//! Word→PDF, images→PDF). Standard Type1 fonts only (Helvetica family +
//! Courier); non-WinAnsi characters are transliterated to `?` — a known
//! v1 limitation, documented in TODO Phase 3.

use lopdf::{Dictionary, Document, Object};

pub struct Para {
    pub text: String,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub mono: bool,
    pub indent: f32,
    pub space_before: f32,
}

impl Para {
    pub fn body(text: String) -> Self {
        Self {
            text,
            size: 11.0,
            bold: false,
            italic: false,
            mono: false,
            indent: 0.0,
            space_before: 6.0,
        }
    }
    pub fn heading(text: String, level: u8) -> Self {
        Self {
            size: match level {
                1 => 24.0,
                2 => 19.0,
                _ => 15.5,
            },
            bold: true,
            space_before: if level == 1 { 18.0 } else { 12.0 },
            text,
            italic: false,
            mono: false,
            indent: 0.0,
        }
    }
    pub fn code_line(text: String) -> Self {
        Self {
            size: 9.5,
            bold: false,
            italic: false,
            mono: true,
            indent: 0.0,
            space_before: 0.0,
            text,
        }
    }
}

pub struct BuiltPage {
    pub width: f32,
    pub height: f32,
    pub content: Vec<u8>,
    /// Extra resource entries (e.g. XObject) merged into the page resources.
    pub extra_resources: Vec<(Vec<u8>, Object)>,
}

fn font_dict(name: &str) -> Object {
    let mut dict = Dictionary::new();
    dict.set("Type", Object::Name(b"Font".to_vec()));
    dict.set("Subtype", Object::Name(b"Type1".to_vec()));
    dict.set("BaseFont", Object::Name(name.as_bytes().to_vec()));
    dict.set("Encoding", Object::Name(b"WinAnsiEncoding".to_vec()));
    Object::Dictionary(dict)
}

/// Assemble pages into a complete PDF document. Standard fonts F1
/// (Helvetica), F2 (Helvetica-Bold), F3 (Courier), F4 (Helvetica-Oblique)
/// are registered on every page.
pub fn build_pdf(pages: Vec<BuiltPage>) -> Result<Vec<u8>, String> {
    let mut doc = Document::new();
    let pages_id = doc.new_object_id();
    let catalog_id = doc.new_object_id();
    let f_regular = doc.add_object(font_dict("Helvetica"));
    let f_bold = doc.add_object(font_dict("Helvetica-Bold"));
    let f_oblique = doc.add_object(font_dict("Helvetica-Oblique"));
    let f_mono = doc.add_object(font_dict("Courier"));

    let mut kids: Vec<Object> = Vec::new();
    for page in pages {
        let mut stream_dict = Dictionary::new();
        stream_dict.set("Length", Object::Integer(page.content.len() as i64));
        let content_id = doc.add_object(Object::Stream(lopdf::Stream::new(
            stream_dict,
            page.content.clone(),
        )));

        let mut fonts = Dictionary::new();
        fonts.set("F1", Object::Reference(f_regular));
        fonts.set("F2", Object::Reference(f_bold));
        fonts.set("F3", Object::Reference(f_mono));
        fonts.set("F4", Object::Reference(f_oblique));
        let mut resources = Dictionary::new();
        resources.set("Font", Object::Dictionary(fonts));
        resources.set(
            "ProcSet",
            Object::Array(vec![
                Object::Name(b"PDF".to_vec()),
                Object::Name(b"Text".to_vec()),
                Object::Name(b"ImageB".to_vec()),
                Object::Name(b"ImageC".to_vec()),
                Object::Name(b"ImageI".to_vec()),
            ]),
        );
        for (key, value) in page.extra_resources {
            // Streams must be indirect objects; inline streams in a
            // resource dictionary are invalid PDF.
            let value = if matches!(value, Object::Stream(_)) {
                let id = doc.add_object(value);
                Object::Reference(id)
            } else {
                value
            };
            resources.set(key, value);
        }

        let mut page_dict = Dictionary::new();
        page_dict.set("Type", Object::Name(b"Page".to_vec()));
        page_dict.set("Parent", Object::Reference(pages_id));
        page_dict.set(
            "MediaBox",
            Object::Array(vec![
                Object::Integer(0),
                Object::Integer(0),
                Object::Real(page.width),
                Object::Real(page.height),
            ]),
        );
        page_dict.set("Contents", Object::Reference(content_id));
        page_dict.set("Resources", Object::Dictionary(resources));
        let page_id = doc.add_object(Object::Dictionary(page_dict));
        kids.push(Object::Reference(page_id));
    }

    let count = kids.len() as i64;
    let mut pages_dict = Dictionary::new();
    pages_dict.set("Type", Object::Name(b"Pages".to_vec()));
    pages_dict.set("Kids", Object::Array(kids));
    pages_dict.set("Count", Object::Integer(count));
    doc.set_object(pages_id, Object::Dictionary(pages_dict));

    let mut catalog = Dictionary::new();
    catalog.set("Type", Object::Name(b"Catalog".to_vec()));
    catalog.set("Pages", Object::Reference(pages_id));
    doc.set_object(catalog_id, Object::Dictionary(catalog));
    doc.trailer.set("Root", Object::Reference(catalog_id));

    let mut out = Vec::new();
    doc.save_to(&mut out)
        .map_err(|e| format!("could not write PDF: {e}"))?;
    Ok(out)
}

pub fn escape_pdf_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '(' => out.push_str("\\("),
            ')' => out.push_str("\\)"),
            c if (' '..='~').contains(&c) => out.push(c),
            _ => out.push('?'),
        }
    }
    out
}

fn wrap_line(text: &str, max_chars: usize) -> Vec<String> {
    if max_chars == 0 {
        return vec![text.to_string()];
    }
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        if word.chars().count() > max_chars {
            if !current.is_empty() {
                lines.push(std::mem::take(&mut current));
            }
            let mut rest = word;
            while rest.chars().count() > max_chars {
                let split: String = rest.chars().take(max_chars).collect();
                lines.push(split);
                rest = &rest[rest
                    .char_indices()
                    .nth(max_chars)
                    .map(|(i, _)| i)
                    .unwrap_or(rest.len())..];
            }
            current = rest.to_string();
            continue;
        }
        let candidate_len = if current.is_empty() {
            word.chars().count()
        } else {
            current.chars().count() + 1 + word.chars().count()
        };
        if candidate_len > max_chars && !current.is_empty() {
            lines.push(std::mem::take(&mut current));
        }
        if !current.is_empty() {
            current.push(' ');
        }
        current.push_str(word);
    }
    if !current.is_empty() {
        lines.push(current);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

/// Lay paragraphs out on Letter pages (612×792) with simple word wrapping.
pub fn paras_to_pdf(paras: &[Para]) -> Result<Vec<u8>, String> {
    const PAGE_W: f32 = 612.0;
    const PAGE_H: f32 = 792.0;
    const MARGIN: f32 = 56.0;
    let max_width = PAGE_W - 2.0 * MARGIN;

    let mut pages: Vec<BuiltPage> = Vec::new();
    let mut content: Vec<u8> = Vec::new();
    let mut y = PAGE_H - MARGIN;

    for para in paras {
        y -= para.space_before;
        let char_w = if para.mono {
            para.size * 0.6
        } else if para.bold {
            para.size * 0.54
        } else {
            para.size * 0.52
        };
        let avail = max_width - para.indent;
        let max_chars = ((avail / char_w).floor() as usize).max(1);
        let font = if para.mono {
            "F3"
        } else if para.bold {
            "F2"
        } else if para.italic {
            "F4"
        } else {
            "F1"
        };
        let x = MARGIN + para.indent;
        for line in wrap_line(&para.text, max_chars) {
            if y < MARGIN + para.size {
                pages.push(BuiltPage {
                    width: PAGE_W,
                    height: PAGE_H,
                    content: std::mem::take(&mut content),
                    extra_resources: Vec::new(),
                });
                y = PAGE_H - MARGIN;
            }
            let escaped = escape_pdf_text(&line);
            content.extend_from_slice(
                format!(
                    "BT /{font} {} Tf {} {} Td ({escaped}) Tj ET\n",
                    para.size, x, y
                )
                .as_bytes(),
            );
            y -= para.size * 1.45;
        }
    }
    pages.push(BuiltPage {
        width: PAGE_W,
        height: PAGE_H,
        content,
        extra_resources: Vec::new(),
    });
    build_pdf(pages)
}

/// Font object ids are registered inside `build_pdf`; callers that build
/// custom pages (images) reference F1–F4 by name in content streams.
pub fn font_name(bold: bool, mono: bool, italic: bool) -> &'static str {
    if mono {
        "F3"
    } else if bold {
        "F2"
    } else if italic {
        "F4"
    } else {
        "F1"
    }
}
