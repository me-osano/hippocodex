//! Shape geometry: transforms, preset-geometry formulas, custom paths.

use super::dom::Node;
use super::dom::*;
use super::emu_pt;
use std::collections::HashMap;

#[derive(Debug, Clone, Copy)]
pub(super) struct Affine {
    pub(super) a: f64,
    pub(super) b: f64,
    pub(super) c: f64,
    pub(super) d: f64,
    pub(super) e: f64,
    pub(super) f: f64,
}

impl Affine {
    pub(super) fn identity() -> Self {
        Self {
            a: 1.0,
            b: 0.0,
            c: 0.0,
            d: 1.0,
            e: 0.0,
            f: 0.0,
        }
    }
    fn apply(&self, x: f64, y: f64) -> (f64, f64) {
        (
            self.a * x + self.c * y + self.e,
            self.b * x + self.d * y + self.f,
        )
    }
    pub(super) fn mul(&self, o: &Affine) -> Affine {
        Affine {
            a: self.a * o.a + self.c * o.b,
            b: self.b * o.a + self.d * o.b,
            c: self.a * o.c + self.c * o.d,
            d: self.b * o.c + self.d * o.d,
            e: self.a * o.e + self.c * o.f + self.e,
            f: self.b * o.e + self.d * o.f + self.f,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Xfrm {
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) w: f64,
    pub(super) h: f64,
    pub(super) rot: f64,
    pub(super) flip_h: bool,
    pub(super) flip_v: bool,
}

pub(super) fn parse_xfrm(node: Option<&Node>) -> Option<Xfrm> {
    let n = node?;
    let off = n.child("off")?;
    let ext = n.child("ext")?;
    Some(Xfrm {
        x: attr_f64(off, "x").unwrap_or(0.0),
        y: attr_f64(off, "y").unwrap_or(0.0),
        w: attr_f64(ext, "cx").unwrap_or(0.0),
        h: attr_f64(ext, "cy").unwrap_or(0.0),
        rot: attr_f64(n, "rot").unwrap_or(0.0) / 60000.0,
        flip_h: bool_attr(n, "flipH").unwrap_or(false),
        flip_v: bool_attr(n, "flipV").unwrap_or(false),
    })
}

/// Transform a local rect by `affine`; returns (x, y, w, h, extra_rot_deg)
/// in points. Rotation is approximated by the matrix's first-column angle.
pub(super) fn transform_rect(affine: &Affine, xf: &Xfrm) -> (f32, f32, f32, f32, f32) {
    let (x1, y1) = affine.apply(xf.x, xf.y);
    let (x2, y2) = affine.apply(xf.x + xf.w, xf.y + xf.h);
    let sx = affine.a.hypot(affine.b);
    let sy = affine.c.hypot(affine.d);
    let rot = affine.b.atan2(affine.a).to_degrees() as f32;
    (
        emu_pt(x1.min(x2)),
        emu_pt(y1.min(y2)),
        emu_pt((x2 - x1).abs().max(xf.w * sx.min(1e9))),
        emu_pt((y2 - y1).abs().max(xf.h * sy.min(1e9))),
        rot,
    )
}

/// Tiny arithmetic evaluator for custGeom guide formulas over w/h/ss.
pub(super) fn eval_formula(expr: &str, vars: &HashMap<String, f64>) -> f64 {
    let tokens: Vec<String> = expr
        .split(|c: char| c.is_whitespace() || "+-*/()".contains(c))
        .filter(|t| !t.is_empty())
        .map(|s| s.to_string())
        .collect();
    let _ = tokens;
    let chars: Vec<char> = expr.chars().filter(|c| !c.is_whitespace()).collect();
    let mut pos = 0usize;
    fn peek(chars: &[char], pos: usize) -> Option<char> {
        chars.get(pos).copied()
    }
    fn parse_expr(chars: &[char], pos: &mut usize, vars: &HashMap<String, f64>) -> f64 {
        let mut v = parse_term(chars, pos, vars);
        loop {
            match peek(chars, *pos) {
                Some('+') => {
                    *pos += 1;
                    v += parse_term(chars, pos, vars);
                }
                Some('-') => {
                    *pos += 1;
                    v -= parse_term(chars, pos, vars);
                }
                _ => break,
            }
        }
        v
    }
    fn parse_term(chars: &[char], pos: &mut usize, vars: &HashMap<String, f64>) -> f64 {
        let mut v = parse_factor(chars, pos, vars);
        loop {
            match peek(chars, *pos) {
                Some('*') => {
                    *pos += 1;
                    v *= parse_factor(chars, pos, vars);
                }
                Some('/') => {
                    *pos += 1;
                    let d = parse_factor(chars, pos, vars);
                    if d != 0.0 {
                        v /= d;
                    }
                }
                _ => break,
            }
        }
        v
    }
    fn parse_factor(chars: &[char], pos: &mut usize, vars: &HashMap<String, f64>) -> f64 {
        match peek(chars, *pos) {
            Some('-') => {
                *pos += 1;
                -parse_factor(chars, pos, vars)
            }
            Some('(') => {
                *pos += 1;
                let v = parse_expr(chars, pos, vars);
                if peek(chars, *pos) == Some(')') {
                    *pos += 1;
                }
                v
            }
            Some(c) if c.is_ascii_digit() || c == '.' => {
                let start = *pos;
                while matches!(peek(chars, *pos), Some(c) if c.is_ascii_digit() || c == '.') {
                    *pos += 1;
                }
                let s: String = chars[start..*pos].iter().collect();
                s.parse::<f64>().unwrap_or(0.0)
            }
            Some(c) if c.is_ascii_alphabetic() || c == '_' => {
                let start = *pos;
                while matches!(peek(chars, *pos), Some(c) if c.is_ascii_alphanumeric() || c == '_')
                {
                    *pos += 1;
                }
                let name: String = chars[start..*pos].iter().collect();
                // Function call min/max/abs/sqrt with one parenthesised arg list.
                if peek(chars, *pos) == Some('(') {
                    *pos += 1;
                    let mut args = vec![parse_expr(chars, pos, vars)];
                    while peek(chars, *pos) == Some(',') {
                        *pos += 1;
                        args.push(parse_expr(chars, pos, vars));
                    }
                    if peek(chars, *pos) == Some(')') {
                        *pos += 1;
                    }
                    return match name.as_str() {
                        "min" => args.iter().copied().fold(f64::INFINITY, f64::min),
                        "max" => args.iter().copied().fold(f64::NEG_INFINITY, f64::max),
                        "abs" => args.first().copied().unwrap_or(0.0).abs(),
                        "sqrt" => args.first().copied().unwrap_or(0.0).max(0.0).sqrt(),
                        _ => args.first().copied().unwrap_or(0.0),
                    };
                }
                vars.get(&name).copied().unwrap_or(0.0)
            }
            _ => {
                *pos += 1;
                0.0
            }
        }
    }
    parse_expr(&chars, &mut pos, vars)
}

pub(super) fn cust_path_svg(cust: &Node, shape_w_pt: f32, shape_h_pt: f32) -> Option<String> {
    let lst = cust.child("pathLst")?;
    let mut out = String::new();
    for path in lst.children_named("path") {
        let pw = attr_f64(path, "w").unwrap_or(0.0);
        let ph = attr_f64(path, "h").unwrap_or(0.0);
        if pw <= 0.0 || ph <= 0.0 {
            continue;
        }
        let mut vars: HashMap<String, f64> = HashMap::new();
        vars.insert("w".into(), pw);
        vars.insert("h".into(), ph);
        vars.insert("ss".into(), pw.min(ph));
        let pt = |node: &Node, vars: &HashMap<String, f64>| -> (f64, f64) {
            let ev = |n: &Node, key: &str| -> f64 {
                match n.attr(key) {
                    Some(s) => s.parse::<f64>().unwrap_or_else(|_| eval_formula(&s, vars)),
                    None => 0.0,
                }
            };
            (ev(node, "x"), ev(node, "y"))
        };
        let scale = |x: f64, y: f64| -> (f32, f32) {
            (
                (x / pw * shape_w_pt as f64) as f32,
                (y / ph * shape_h_pt as f64) as f32,
            )
        };
        let mut first = true;
        for cmd in &path.children {
            match cmd.name.as_str() {
                "moveTo" | "lnTo" => {
                    if let Some(p) = cmd.child("pt") {
                        let (x, y) = pt(p, &vars);
                        let (sx, sy) = scale(x, y);
                        out.push_str(&format!(
                            "{} {:.2} {:.2} ",
                            if cmd.name == "moveTo" { "M" } else { "L" },
                            sx,
                            sy
                        ));
                        first = false;
                    }
                }
                "cubicBezTo" => {
                    let pts: Vec<&Node> = cmd.children_named("pt").collect();
                    if pts.len() >= 3 {
                        let mut s = String::from("C");
                        for p in &pts[..3] {
                            let (x, y) = pt(p, &vars);
                            let (sx, sy) = scale(x, y);
                            s.push_str(&format!(" {:.2} {:.2}", sx, sy));
                        }
                        out.push_str(&s);
                        out.push(' ');
                        first = false;
                    }
                }
                "quadBezTo" => {
                    let pts: Vec<&Node> = cmd.children_named("pt").collect();
                    if pts.len() >= 2 {
                        let mut s = String::from("Q");
                        for p in &pts[..2] {
                            let (x, y) = pt(p, &vars);
                            let (sx, sy) = scale(x, y);
                            s.push_str(&format!(" {:.2} {:.2}", sx, sy));
                        }
                        out.push_str(&s);
                        out.push(' ');
                        first = false;
                    }
                }
                "arcTo" => {
                    if let Some(p) = cmd.child("pt") {
                        let (x, y) = pt(p, &vars);
                        let (sx, sy) = scale(x, y);
                        let rx =
                            (attr_f64(cmd, "hr").unwrap_or(0.0) / pw * shape_w_pt as f64).abs();
                        let ry = (attr_f64(cmd, "vr")
                            .unwrap_or(attr_f64(cmd, "hr").unwrap_or(0.0))
                            / ph
                            * shape_h_pt as f64)
                            .abs();
                        let sw = attr_f64(cmd, "swAng").unwrap_or(0.0);
                        out.push_str(&format!(
                            "A {:.2} {:.2} 0 {} {} {:.2} {:.2} ",
                            rx,
                            ry,
                            0,
                            if sw >= 0.0 { 1 } else { 0 },
                            sx,
                            sy
                        ));
                        first = false;
                    }
                }
                "close" => out.push_str("Z "),
                _ => {}
            }
        }
        let _ = first;
    }
    let trimmed = out.trim().to_string();
    (!trimmed.is_empty()).then_some(trimmed)
}

// ---------------------------------------------------------------- parser

pub(super) fn preset_adj(sppr: &Node) -> Vec<f32> {
    let mut out = Vec::new();
    if let Some(gd_list) = sppr.child("prstGeom").and_then(|g| g.child("avLst")) {
        for gd in gd_list.children_named("gd") {
            let fmla = gd.attr("fmla").unwrap_or_default();
            let v = fmla
                .strip_prefix("val ")
                .and_then(|s| s.trim().parse::<f64>().ok())
                .map(|v| (v / 100_000.0) as f32)
                .unwrap_or(0.0);
            out.push(v);
        }
    }
    out
}
