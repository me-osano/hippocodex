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
/// Streams must be indirect objects in PDF — including streams
/// nested inside dictionaries/arrays (e.g. an XObject dictionary
/// holding an image stream). Hoist every nested stream to its own
/// indirect object, replacing it with a reference. (Top-level-only
/// handling here previously serialized inline streams inside the
/// page dictionary, which lopdf's own parser then dropped along
/// with the page object.)
fn indirectify_streams(doc: &mut Document, obj: Object) -> Object {
    match obj {
        Object::Stream(_) => {
            let id = doc.add_object(obj);
            Object::Reference(id)
        }
        Object::Dictionary(dict) => {
            let mut out = Dictionary::new();
            for (key, value) in dict {
                let value = indirectify_streams(doc, value);
                out.set(key, value);
            }
            Object::Dictionary(out)
        }
        Object::Array(items) => Object::Array(
            items
                .into_iter()
                .map(|o| indirectify_streams(doc, o))
                .collect(),
        ),
        other => other,
    }
}

pub fn build_pdf(pages: Vec<BuiltPage>) -> Result<Vec<u8>, String> {
    let mut doc = Document::new();
    let pages_id = doc.new_object_id();
    let catalog_id = doc.new_object_id();
    let f_regular = doc.add_object(font_dict("Helvetica"));
    let f_bold = doc.add_object(font_dict("Helvetica-Bold"));
    let f_oblique = doc.add_object(font_dict("Helvetica-Oblique"));
    let f_mono = doc.add_object(font_dict("Courier"));

    // One shared default resources object (fonts + ProcSet) for pages
    // without extra resources — the common case for text converters.
    let mut fonts = Dictionary::new();
    fonts.set("F1", Object::Reference(f_regular));
    fonts.set("F2", Object::Reference(f_bold));
    fonts.set("F3", Object::Reference(f_mono));
    fonts.set("F4", Object::Reference(f_oblique));
    let mut default_resources = Dictionary::new();
    default_resources.set("Font", Object::Dictionary(fonts));
    default_resources.set(
        "ProcSet",
        Object::Array(vec![
            Object::Name(b"PDF".to_vec()),
            Object::Name(b"Text".to_vec()),
            Object::Name(b"ImageB".to_vec()),
            Object::Name(b"ImageC".to_vec()),
            Object::Name(b"ImageI".to_vec()),
        ]),
    );
    let default_resources_template = default_resources.clone();
    let default_resources_id = doc.add_object(Object::Dictionary(default_resources));

    let mut kids: Vec<Object> = Vec::new();
    for page in pages {
        let BuiltPage {
            width,
            height,
            content,
            extra_resources,
        } = page;
        let mut stream_dict = Dictionary::new();
        stream_dict.set("Length", Object::Integer(content.len() as i64));
        let content_id = doc.add_object(Object::Stream(lopdf::Stream::new(stream_dict, content)));

        let resources_ref = if extra_resources.is_empty() {
            Object::Reference(default_resources_id)
        } else {
            let mut resources = default_resources_template.clone();
            for (key, value) in extra_resources {
                let value = indirectify_streams(&mut doc, value);
                resources.set(key, value);
            }
            Object::Reference(doc.add_object(Object::Dictionary(resources)))
        };

        let mut page_dict = Dictionary::new();
        page_dict.set("Type", Object::Name(b"Page".to_vec()));
        page_dict.set("Parent", Object::Reference(pages_id));
        page_dict.set(
            "MediaBox",
            Object::Array(vec![
                Object::Integer(0),
                Object::Integer(0),
                Object::Real(width),
                Object::Real(height),
            ]),
        );
        page_dict.set("Contents", Object::Reference(content_id));
        page_dict.set("Resources", resources_ref);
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
    // Single pass with incremental char counts: the previous version
    // recounted `current` per word and the whole remainder per chunk
    // of a long word (quadratic on long unbroken lines).
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut current_len = 0usize;
    for word in text.split_whitespace() {
        let word_len = word.chars().count();
        if word_len > max_chars {
            if !current.is_empty() {
                lines.push(std::mem::take(&mut current));
            }
            let mut start_byte = 0usize;
            let mut count = 0usize;
            for (byte_idx, _) in word.char_indices() {
                if count == max_chars {
                    lines.push(word[start_byte..byte_idx].to_string());
                    start_byte = byte_idx;
                    count = 0;
                }
                count += 1;
            }
            current = word[start_byte..].to_string();
            current_len = current.chars().count();
            continue;
        }
        if current_len > 0 && current_len + 1 + word_len > max_chars {
            lines.push(std::mem::take(&mut current));
            current_len = 0;
        }
        if current_len > 0 {
            current.push(' ');
            current_len += 1;
        }
        current.push_str(word);
        current_len += word_len;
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
