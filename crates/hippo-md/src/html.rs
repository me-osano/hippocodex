//! Conservative HTML sanitiser for raw HTML in Markdown (blocks and inline).
//! Allow-listed tags/attributes only; dangerous elements (script/style/
//! iframe/…) are dropped with their contents; event handlers, styles, and
//! unsafe URL schemes are stripped. No script execution sink exists in v2.

const ALLOWED_TAGS: &[&str] = &[
    "a",
    "p",
    "div",
    "span",
    "img",
    "br",
    "hr",
    "table",
    "thead",
    "tbody",
    "tr",
    "td",
    "th",
    "ul",
    "ol",
    "li",
    "strong",
    "em",
    "b",
    "i",
    "u",
    "code",
    "pre",
    "blockquote",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "sub",
    "sup",
    "small",
    "center",
    "details",
    "summary",
];

/// Tags removed together with their contents.
const DROP_WITH_CONTENTS: &[&str] = &["script", "style", "iframe", "object", "embed"];

fn safe_url(value: &str, is_src: bool) -> bool {
    let v = value.trim();
    let lower = v.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") || v.starts_with('#') {
        return true;
    }
    if is_src && lower.starts_with("data:image/") {
        return true;
    }
    if lower.starts_with("mailto:") && !is_src {
        return true;
    }
    // Relative references: no scheme colon before any '/', '?', '#'.
    !v.contains(':') || v.find(':').unwrap() > v.find(['/', '?', '#']).unwrap_or(usize::MAX)
}

fn safe_attr(tag: &str, name: &str, value: &str) -> bool {
    let n = name.to_ascii_lowercase();
    match n.as_str() {
        "href" if tag == "a" => safe_url(value, false),
        "src" if tag == "img" => safe_url(value, true),
        "alt" | "title" if tag == "img" => true,
        "title" => true,
        "width" | "height" => value.chars().all(|c| c.is_ascii_alphanumeric() || c == '%'),
        "align" => matches!(value, "left" | "right" | "center" | "justify"),
        "colspan" | "rowspan" => value.chars().all(|c| c.is_ascii_digit()),
        "data-hippo-color" if tag == "span" => {
            matches!(value, "red" | "green" | "blue" | "yellow")
        }
        "data-hippo-highlight" if tag == "span" => value == "true",
        "open" if tag == "details" => true,
        _ => false,
    }
}

/// Parse attributes from the inside of a tag (after the tag name).
/// Returns (name, Option<value>) pairs with lowercased names.
fn parse_attrs(s: &str) -> Vec<(String, Option<String>)> {
    let mut out = Vec::new();
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'/'
        {
            i += 1;
        }
        let name = s[start..i].to_ascii_lowercase();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut value = None;
        if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') {
                let quote = bytes[i];
                i += 1;
                let vstart = i;
                while i < bytes.len() && bytes[i] != quote {
                    i += 1;
                }
                value = Some(s[vstart..i].to_string());
                if i < bytes.len() {
                    i += 1;
                }
            } else {
                let vstart = i;
                while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' {
                    i += 1;
                }
                value = Some(s[vstart..i].to_string());
            }
        }
        if !name.is_empty() {
            out.push((name, value));
        }
    }
    out
}

fn escape_attr(v: &str) -> String {
    v.replace('&', "&amp;").replace('"', "&quot;")
}

/// Sanitise an HTML fragment (block or inline). Text between tags is kept
/// verbatim (the Markdown parser already decoded entities).
pub fn sanitize_html(input: &str) -> String {
    let mut out = String::new();
    let mut rest = input;
    let mut skip_until: Option<&str> = None;

    while let Some(lt) = rest.find('<') {
        let before = &rest[..lt];
        if skip_until.is_none() {
            out.push_str(before);
        }
        rest = &rest[lt..];
        // Comments and declarations are dropped.
        if let Some(end) = rest.strip_prefix("<!--").and_then(|r| r.find("-->")) {
            rest = &rest[end + 7..];
            continue;
        }
        let Some(gt_rel) = rest.find('>') else {
            if skip_until.is_none() {
                out.push_str(rest);
            }
            break;
        };
        let inside = &rest[1..gt_rel];
        rest = &rest[gt_rel + 1..];

        let trimmed = inside.trim_start();
        let closing = trimmed.starts_with('/');
        let body = trimmed.trim_start_matches('/');
        let self_closing = body.trim_end().ends_with('/');
        let name_end = body
            .find(|c: char| c.is_ascii_whitespace() || c == '/')
            .unwrap_or(body.len());
        let tag = body[..name_end].to_ascii_lowercase();
        if tag.is_empty() || !tag.chars().all(|c| c.is_ascii_alphanumeric()) {
            continue; // not a tag (e.g. "< 3") — drop the markup, keep nothing
        }

        if let Some(drop_tag) = skip_until {
            if closing && tag == drop_tag {
                skip_until = None;
            }
            continue;
        }
        if !closing && DROP_WITH_CONTENTS.contains(&tag.as_str()) {
            if !self_closing {
                skip_until = match tag.as_str() {
                    "script" => Some("script"),
                    "style" => Some("style"),
                    "iframe" => Some("iframe"),
                    "object" => Some("object"),
                    _ => Some("embed"),
                };
            }
            continue;
        }
        if !ALLOWED_TAGS.contains(&tag.as_str()) {
            continue; // strip tag, keep inner text (handled as following text)
        }
        if closing {
            out.push_str(&format!("</{tag}>"));
            continue;
        }
        out.push('<');
        out.push_str(&tag);
        for (name, value) in parse_attrs(&body[name_end..]) {
            if safe_attr(&tag, &name, value.as_deref().unwrap_or("")) {
                match &value {
                    Some(v) => out.push_str(&format!(" {name}=\"{}\"", escape_attr(v))),
                    None => out.push_str(&format!(" {name}")),
                }
            }
        }
        if self_closing {
            out.push_str(" /");
        }
        out.push('>');
    }
    if skip_until.is_none() {
        out.push_str(rest);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::sanitize_html;

    #[test]
    fn strips_scripts_handlers_and_unsafe_urls() {
        let html = r#"<p onclick="evil()">hi<script>alert(1)</script><a href="javascript:alert(1)" title="ok">link</a><img src="https://x/y.png" onerror="evil()"></p>"#;
        let out = sanitize_html(html);
        assert!(out.contains("hi"), "{out}");
        assert!(!out.contains("script"), "{out}");
        assert!(!out.contains("onclick"), "{out}");
        assert!(!out.contains("javascript:"), "{out}");
        assert!(!out.contains("onerror"), "{out}");
        assert!(out.contains("src=\"https://x/y.png\""), "{out}");
        assert!(out.contains("title=\"ok\""), "{out}");
        assert!(out.contains("<p>"), "{out}");
    }

    #[test]
    fn keeps_safe_markup_and_relative_links() {
        let out = sanitize_html(r#"<a href="/docs/page.html">rel</a> <strong>bold</strong>"#);
        assert!(out.contains("href=\"/docs/page.html\""), "{out}");
        assert!(out.contains("<strong>bold</strong>"), "{out}");
    }
}
