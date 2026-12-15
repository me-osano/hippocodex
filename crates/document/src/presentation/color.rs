//! Theme colours: preset palette, HSL/RGB conversion, colour-map
//! resolution.

use super::dom::*;
use std::collections::HashMap;

/// HSL (h: 0..360, s/l: 0..1) → #rrggbb.
pub(super) fn hsl_hex(h: f64, s: f64, l: f64) -> String {
    let h = ((h % 360.0) + 360.0) % 360.0;
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match h {
        h if h < 60.0 => (c, x, 0.0),
        h if h < 120.0 => (x, c, 0.0),
        h if h < 180.0 => (0.0, c, x),
        h if h < 240.0 => (0.0, x, c),
        h if h < 300.0 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    format!(
        "#{:02x}{:02x}{:02x}",
        ((r + m) * 255.0).round() as u8,
        ((g + m) * 255.0).round() as u8,
        ((b + m) * 255.0).round() as u8
    )
}

pub(super) fn hex_to_rgb(hex: &str) -> (f64, f64, f64) {
    let v = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0);
    (
        ((v >> 16) & 0xff) as f64 / 255.0,
        ((v >> 8) & 0xff) as f64 / 255.0,
        (v & 0xff) as f64 / 255.0,
    )
}

pub(super) fn rgb_to_hsl(r: f64, g: f64, b: f64) -> (f64, f64, f64) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    if (max - min).abs() < 1e-9 {
        return (0.0, 0.0, l);
    }
    let d = max - min;
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let h = if max == r {
        (((g - b) / d) % 6.0 + 6.0) % 6.0
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    } * 60.0;
    (h, s, l)
}

pub(super) fn preset_color(name: &str) -> Option<&'static str> {
    Some(match name {
        "black" => "#000000",
        "white" => "#ffffff",
        "red" => "#ff0000",
        "green" => "#008000",
        "blue" => "#0000ff",
        "yellow" => "#ffff00",
        "cyan" | "aqua" => "#00ffff",
        "magenta" | "fuchsia" => "#ff00ff",
        "gray" | "grey" => "#808080",
        "silver" => "#c0c0c0",
        "maroon" => "#800000",
        "olive" => "#808000",
        "lime" => "#00ff00",
        "purple" => "#800080",
        "teal" => "#008080",
        "navy" => "#000080",
        "orange" => "#ffa500",
        _ => return None,
    })
}

// ---------------------------------------------------------------- palette

#[derive(Debug, Clone)]
pub(super) struct Theme {
    pub(super) colors: HashMap<String, String>,
    pub(super) major_font: String,
    pub(super) minor_font: String,
    pub(super) fills: Vec<Node>,
    pub(super) lines: Vec<Node>,
    pub(super) effects: Vec<Node>,
}

impl Theme {
    pub(super) fn accent(&self, n: usize) -> String {
        let key = format!("accent{}", (n % 6) + 1);
        self.colors
            .get(&key)
            .cloned()
            .unwrap_or_else(|| "#4472c4".to_string())
    }
    pub(super) fn resolve_font(&self, raw: &str) -> String {
        match raw {
            "+mj-lt" | "+mj-ea" | "+mj-cs" => self.major_font.clone(),
            "+mn-lt" | "+mn-ea" | "+mn-cs" => self.minor_font.clone(),
            other => other.to_string(),
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct Palette {
    pub(super) colors: HashMap<String, String>,
    pub(super) clr_map: HashMap<String, String>,
}

impl Palette {
    pub(super) fn resolve_color_node(&self, node: &Node) -> Option<(String, f32)> {
        let mut hex: String = match node.name.as_str() {
            "srgbClr" => format!("#{}", node.attr("val")?),
            "sysClr" => {
                let v = node.attr("lastClr").or_else(|| {
                    Some(if node.attr("val").as_deref() == Some("window") {
                        "ffffff".to_string()
                    } else {
                        "000000".to_string()
                    })
                })?;
                format!("#{}", v.to_ascii_lowercase())
            }
            "schemeClr" => {
                let name = node.attr("val")?;
                let mapped = self.clr_map.get(&name).cloned().unwrap_or(name);
                self.colors.get(&mapped)?.clone()
            }
            "prstClr" => preset_color(&node.attr("val")?)?.to_string(),
            "scrgbClr" => {
                let ch = |n: &str| -> f64 {
                    attr_f64(node, n).unwrap_or(0.0).clamp(0.0, 100_000.0) / 100_000.0
                };
                format!(
                    "#{:02x}{:02x}{:02x}",
                    (ch("r") * 255.0).round() as u8,
                    (ch("g") * 255.0).round() as u8,
                    (ch("b") * 255.0).round() as u8
                )
            }
            "hslClr" => {
                let h = attr_f64(node, "h").unwrap_or(0.0) / 60000.0;
                let s = attr_f64(node, "s").unwrap_or(0.0) / 100000.0;
                let l = attr_f64(node, "l").unwrap_or(50000.0) / 100000.0;
                hsl_hex(h, s.clamp(0.0, 1.0), l.clamp(0.0, 1.0))
            }
            _ => return None,
        };
        let mut alpha: f32 = 1.0;
        for t in &node.children {
            let v = attr_f64(t, "val").unwrap_or(0.0);
            match t.name.as_str() {
                "alpha" => alpha = (v / 100_000.0) as f32,
                "alphaMod" => alpha *= (v / 100_000.0) as f32,
                "alphaOff" => alpha = (alpha as f64 + v / 100_000.0).clamp(0.0, 1.0) as f32,
                "tint" => {
                    let f = v / 100_000.0;
                    let (r, g, b) = hex_to_rgb(&hex);
                    hex = format!(
                        "#{:02x}{:02x}{:02x}",
                        (r * 255.0 + (255.0 - r * 255.0) * f).round() as u8,
                        (g * 255.0 + (255.0 - g * 255.0) * f).round() as u8,
                        (b * 255.0 + (255.0 - b * 255.0) * f).round() as u8
                    );
                }
                "shade" => {
                    let f = 1.0 - v / 100_000.0;
                    let (r, g, b) = hex_to_rgb(&hex);
                    hex = format!(
                        "#{:02x}{:02x}{:02x}",
                        (r * 255.0 * f).round() as u8,
                        (g * 255.0 * f).round() as u8,
                        (b * 255.0 * f).round() as u8
                    );
                }
                "lumMod" | "lumOff" => {
                    let (r, g, b) = hex_to_rgb(&hex);
                    let (h, s, mut l) = rgb_to_hsl(r, g, b);
                    if t.name == "lumMod" {
                        l *= v / 100_000.0;
                    } else {
                        l += v / 100_000.0;
                    }
                    hex = hsl_hex(h, s, l.clamp(0.0, 1.0));
                }
                _ => {}
            }
        }
        Some((hex, alpha.clamp(0.0, 1.0)))
    }

    pub(super) fn color_of(&self, parent: &Node) -> Option<(String, f32)> {
        parent
            .children
            .iter()
            .find(|c| {
                matches!(
                    c.name.as_str(),
                    "srgbClr" | "sysClr" | "schemeClr" | "prstClr" | "scrgbClr" | "hslClr"
                )
            })
            .and_then(|c| self.resolve_color_node(c))
    }
}

// ---------------------------------------------------------------- text styles
