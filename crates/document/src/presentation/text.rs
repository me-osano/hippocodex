//! Paragraph/run/level text styles (fonts, bullets, numbering).

use super::dom::*;
use super::parser::Parser;
use hippo_core::TextBody;

#[derive(Debug, Clone, Default)]
pub(super) enum BulletStyle {
    #[default]
    None,
    Char(String),
    AutoNum(String, u32),
    Blip,
}

#[derive(Debug, Clone, Default)]
pub(super) struct RunStyle {
    pub(super) size: Option<f32>,
    pub(super) bold: Option<bool>,
    pub(super) italic: Option<bool>,
    pub(super) underline: Option<bool>,
    pub(super) strike: Option<bool>,
    pub(super) color: Option<(String, f32)>,
    pub(super) font: Option<String>,
    pub(super) baseline: i32,
}

impl RunStyle {
    pub(super) fn merge_over(&mut self, over: &RunStyle) {
        if over.size.is_some() {
            self.size = over.size;
        }
        if over.bold.is_some() {
            self.bold = over.bold;
        }
        if over.italic.is_some() {
            self.italic = over.italic;
        }
        if over.underline.is_some() {
            self.underline = over.underline;
        }
        if over.strike.is_some() {
            self.strike = over.strike;
        }
        if over.color.is_some() {
            self.color = over.color.clone();
        }
        if over.font.is_some() {
            self.font = over.font.clone();
        }
        if over.baseline != 0 {
            self.baseline = over.baseline;
        }
    }
}

#[derive(Debug, Clone, Default)]
pub(super) struct LevelStyle {
    pub(super) run: RunStyle,
    pub(super) bullet: Option<BulletStyle>,
    pub(super) align: Option<String>,
    pub(super) space_before: Option<f32>,
    pub(super) space_after: Option<f32>,
    pub(super) line_spacing: Option<f32>,
}

impl LevelStyle {
    pub(super) fn merge_over(&mut self, over: &LevelStyle) {
        self.run.merge_over(&over.run);
        if over.bullet.is_some() {
            self.bullet = over.bullet.clone();
        }
        if over.align.is_some() {
            self.align = over.align.clone();
        }
        if over.space_before.is_some() {
            self.space_before = over.space_before;
        }
        if over.space_after.is_some() {
            self.space_after = over.space_after;
        }
        if over.line_spacing.is_some() {
            self.line_spacing = over.line_spacing;
        }
    }
}

pub(super) fn parse_run_style(props: &Node, parser: &Parser) -> RunStyle {
    let mut st = RunStyle {
        size: attr_f64(props, "sz").map(|v| (v / 100.0) as f32),
        bold: bool_attr(props, "b"),
        italic: bool_attr(props, "i"),
        underline: props.attr("u").map(|v| !v.eq_ignore_ascii_case("none")),
        strike: props
            .attr("strike")
            .map(|v| !v.eq_ignore_ascii_case("noStrike")),
        baseline: attr_f64(props, "baseline").unwrap_or(0.0) as i32,
        ..Default::default()
    };
    if let Some(fill) = props.child("solidFill") {
        st.color = parser.palette.color_of(fill);
    }
    for fam in ["latin", "ea", "cs", "sym"] {
        if let Some(f) = props.child(fam)
            && let Some(tf) = f.attr("typeface")
            && !tf.is_empty()
        {
            st.font = Some(parser.theme.resolve_font(&tf));
            break;
        }
    }
    st
}

pub(super) fn bullet_glyph(ch: &str, font: Option<&str>) -> String {
    let f = font.unwrap_or_default().to_ascii_lowercase();
    if f.contains("wingdings") || f.contains("symbol") {
        return match ch {
            "\u{f0b7}" => "•".to_string(),
            "\u{f0a7}" | "\u{f0d8}" => "▪".to_string(),
            "\u{f0fc}" => "✓".to_string(),
            _ => ch.to_string(),
        };
    }
    ch.to_string()
}

pub(super) fn list_number(n: u32, ty: &str) -> String {
    let roman = |mut v: u32| -> String {
        let table = [
            (1000, "m"),
            (900, "cm"),
            (500, "d"),
            (400, "cd"),
            (100, "c"),
            (90, "xc"),
            (50, "l"),
            (40, "xl"),
            (10, "x"),
            (9, "ix"),
            (5, "v"),
            (4, "iv"),
            (1, "i"),
        ];
        let mut s = String::new();
        for (val, sym) in table {
            while v >= val {
                s.push_str(sym);
                v -= val;
            }
        }
        if s.is_empty() { "0".to_string() } else { s }
    };
    let suffix = |body: String, ty: &str| -> String {
        if ty.contains("Paren") || ty.contains("paren") {
            format!("{body})")
        } else {
            format!("{body}.")
        }
    };
    match ty {
        "arabicParenR" | "arabicPeriod" | "arabicPlain" => suffix(n.to_string(), ty),
        "romanLcPeriod" | "romanLcParenR" => suffix(roman(n), ty),
        "romanUcPeriod" | "romanUcParenR" => suffix(roman(n).to_ascii_uppercase(), ty),
        "alphaLcPeriod" | "alphaLcParenR" => {
            let c = ((n.max(1) - 1) % 26) as u8;
            suffix(((b'a' + c) as char).to_string(), ty)
        }
        "alphaUcPeriod" | "alphaUcParenR" => {
            let c = ((n.max(1) - 1) % 26) as u8;
            suffix(((b'A' + c) as char).to_string(), ty)
        }
        _ => suffix(n.to_string(), ty),
    }
}

pub(super) fn parse_level_style(node: &Node, parser: &Parser) -> LevelStyle {
    let mut st = LevelStyle::default();
    if let Some(def) = node.child("defRPr") {
        st.run = parse_run_style(def, parser);
    }
    if let Some(ppr) = node.child("pPr") {
        let over = parse_level_style(ppr, parser);
        st.merge_over(&over);
    }
    // Bullet elements are direct children of the level props element.
    if node.child("buNone").is_some() {
        st.bullet = Some(BulletStyle::None);
    } else if let Some(bc) = node.child("buChar") {
        let font = node.child("buFont").and_then(|f| f.attr("typeface"));
        let ch = bc.attr("char").unwrap_or_else(|| "•".to_string());
        st.bullet = Some(BulletStyle::Char(bullet_glyph(&ch, font.as_deref())));
    } else if let Some(an) = node.child("buAutoNum") {
        let ty = an
            .attr("type")
            .unwrap_or_else(|| "arabicPeriod".to_string());
        let start = attr_f64(an, "startAt").unwrap_or(1.0) as u32;
        st.bullet = Some(BulletStyle::AutoNum(ty, start.max(1)));
    } else if node.child("buBlip").is_some() {
        st.bullet = Some(BulletStyle::Blip);
    }
    if let Some(al) = node.attr("algn") {
        st.align = Some(
            match al.to_ascii_lowercase().as_str() {
                "ctr" | "c" => "center",
                "r" => "right",
                "just" | "dist" => "justify",
                _ => "left",
            }
            .to_string(),
        );
    }
    if let Some(ln) = node.child("lnSpc") {
        if let Some(spc) = ln.child("spcPct") {
            st.line_spacing = attr_f64(spc, "val").map(|v| (v / 100_000.0) as f32);
        } else if let Some(spc) = ln.child("spcPts") {
            st.line_spacing = attr_f64(spc, "val").map(|v| (v / 100.0) as f32);
        }
    }
    for (tag, slot) in [
        ("spcBef", &mut st.space_before),
        ("spcAft", &mut st.space_after),
    ] {
        if let Some(spc) = node.child(tag).and_then(|n| n.child("spcPts")) {
            *slot = attr_f64(spc, "val").map(|v| (v / 100.0) as f32);
        }
    }
    st
}

pub(super) fn parse_lst_style(container: Option<&Node>, parser: &Parser) -> Vec<LevelStyle> {
    let mut levels: Vec<LevelStyle> = (0..9).map(|_| LevelStyle::default()).collect();
    let Some(container) = container else {
        return levels;
    };
    for (i, slot) in levels.iter_mut().enumerate() {
        if let Some(lvl) = container.child(&format!("lvl{}pPr", i + 1)) {
            *slot = parse_level_style(lvl, parser);
        }
    }
    levels
}

pub(super) fn merge_levels_chain<'a>(
    chain: impl Iterator<Item = &'a Vec<LevelStyle>>,
) -> Vec<LevelStyle> {
    let mut out: Vec<LevelStyle> = (0..9).map(|_| LevelStyle::default()).collect();
    for levels in chain {
        for (i, lvl) in levels.iter().enumerate() {
            if i < out.len() {
                out[i].merge_over(lvl);
            }
        }
    }
    out
}

// ---------------------------------------------------------------- geometry

pub(super) fn empty_text_body() -> TextBody {
    TextBody {
        paras: Vec::new(),
        anchor: "top".to_string(),
        insets: [7.2, 3.6, 7.2, 3.6],
        font_scale: 1.0,
        line_reduction: 0.0,
    }
}
