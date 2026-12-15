//! Slide/master/layout parsing orchestration (`Parser` state plus
//! slide and theme assembly).

use super::color::*;
use super::dom::*;
use super::geometry::*;
use super::package::*;
use super::text::*;
use super::{MAX_CHART_SERIES, MAX_ELEMENTS_PER_SLIDE, MAX_MEDIA_TOTAL_BYTES, emu_pt};
use hippo_core::*;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};

pub(super) struct Parser {
    pub(super) parts: BTreeMap<String, Vec<u8>>,
    pub(super) theme: Theme,
    pub(super) palette: Palette,
    pub(super) rels_cache: RefCell<HashMap<String, Vec<Rel>>>,
    pub(super) media_used: Cell<usize>,
}

impl Parser {
    pub(super) fn rels_for(&self, source: &str) -> Vec<Rel> {
        if let Some(cached) = self.rels_cache.borrow().get(source) {
            return cached.clone();
        }
        let rels_path = rels_path_for(source);
        let mut out = Vec::new();
        if let Some(xml) = self.parts.get(&rels_path)
            && let Some(root) = build_dom(xml)
        {
            let base = dir_of(source);
            let mut rels = Vec::new();
            let mut all = Vec::new();
            root.find_all("Relationship", &mut all);
            for r in all {
                if r.attr("TargetMode").as_deref() == Some("External") {
                    continue;
                }
                let (Some(id), Some(target)) = (r.attr("Id"), r.attr("Target")) else {
                    continue;
                };
                rels.push(Rel {
                    ty: r.attr("Type").unwrap_or_default(),
                    target: resolve_part(base, &target),
                    id,
                });
            }
            out = rels;
        }
        self.rels_cache
            .borrow_mut()
            .insert(source.to_string(), out.clone());
        out
    }

    pub(super) fn rel_by_type<'a>(rels: &'a [Rel], suffix: &str) -> Option<&'a Rel> {
        rels.iter().find(|r| r.ty.ends_with(suffix))
    }

    fn media_data_url(&self, part: &str) -> Option<String> {
        let data = self.parts.get(part)?;
        let ext = part.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        let mime = match ext.as_str() {
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "gif" => "image/gif",
            "bmp" => "image/bmp",
            "webp" => "image/webp",
            "svg" => "image/svg+xml",
            _ => return None,
        };
        let used = self.media_used.get();
        if used + data.len() > MAX_MEDIA_TOTAL_BYTES {
            return None;
        }
        self.media_used.set(used + data.len());
        Some(format!("data:{mime};base64,{}", b64_encode(data)))
    }

    fn parse_fill(&self, props: Option<&Node>, source_part: &str) -> Option<Fill> {
        let props = props?;
        if props.child("noFill").is_some() {
            return None;
        }
        if let Some(sf) = props.child("solidFill")
            && let Some((color, alpha)) = self.palette.color_of(sf)
        {
            return Some(Fill::Solid { color, alpha });
        }
        if let Some(gf) = props.child("gradFill") {
            return self.parse_gradient(gf);
        }
        if let Some(bf) = props.child("blipFill")
            && let Some(blip) = bf.child("blip")
            && let Some(rid) = blip.attr("embed")
        {
            let rels = self.rels_for(source_part);
            if let Some(rel) = rels.iter().find(|r| r.id == rid)
                && let Some(url) = self.media_data_url(&rel.target)
            {
                return Some(Fill::Blip { image: url });
            }
        }
        None
    }

    fn parse_gradient(&self, gf: &Node) -> Option<Fill> {
        let mut stops = Vec::new();
        if let Some(gslst) = gf.child("gsLst") {
            for gs in gslst.children_named("gs") {
                let pos = (attr_f64(gs, "pos").unwrap_or(0.0) / 100_000.0) as f32;
                let (color, alpha) = self.palette.color_of(gs)?;
                stops.push(GradientStop { pos, color, alpha });
            }
        }
        if stops.len() < 2 {
            return None;
        }
        if gf.child("radial").is_some() {
            Some(Fill::Gradient {
                gradient_kind: "radial".to_string(),
                angle: 0.0,
                stops,
            })
        } else {
            let angle = gf
                .child("lin")
                .and_then(|l| attr_f64(l, "ang"))
                .unwrap_or(0.0) as f32
                / 60000.0;
            Some(Fill::Gradient {
                gradient_kind: "linear".to_string(),
                angle,
                stops,
            })
        }
    }

    fn parse_line(&self, props: Option<&Node>) -> Option<LineStyle> {
        let ln = props?.child("ln")?;
        if ln.child("noFill").is_some() {
            return None;
        }
        // An <a:ln> with no paint child (the empty element exporters
        // like Google Slides emit on borderless text boxes) specifies
        // no outline — defaulting it to black would box every text
        // shape. Only an explicit paint (solid/gradient) draws a line.
        let paint = ln.child("solidFill").or_else(|| ln.child("gradFill"))?;
        let (color, alpha) = if paint.name == "gradFill" {
            paint
                .child("gsLst")
                .and_then(|gs| gs.child("gs"))
                .and_then(|gs| self.palette.color_of(gs))
                .unwrap_or_else(|| ("#000000".to_string(), 1.0))
        } else {
            self.palette
                .color_of(paint)
                .unwrap_or_else(|| ("#000000".to_string(), 1.0))
        };
        let dash = ln
            .child("prstDash")
            .and_then(|d| d.attr("val"))
            .unwrap_or_else(|| "solid".to_string());
        Some(LineStyle {
            color,
            alpha,
            width: emu_pt(attr_f64(ln, "w").unwrap_or(9525.0)),
            dash,
        })
    }

    fn parse_shadow(&self, props: Option<&Node>, style_node: Option<&Node>) -> Option<Shadow> {
        let find = |container: &Node| -> Option<Shadow> {
            let eff = container
                .child("effectLst")
                .or_else(|| container.child("outerShdw").map(|_| container))?;
            let shdw = eff.child("outerShdw")?;
            let (color, alpha) = shdw
                .child("srgbClr")
                .and_then(|c| self.palette.resolve_color_node(c))
                .or_else(|| {
                    shdw.child("schemeClr")
                        .and_then(|c| self.palette.resolve_color_node(c))
                })
                .unwrap_or_else(|| ("#000000".to_string(), 0.4));
            let dist = emu_pt(attr_f64(shdw, "dist").unwrap_or(38100.0)) as f64;
            let dir = attr_f64(shdw, "dir").unwrap_or(2700000.0) / 60000.0;
            let rad = dir.to_radians();
            Some(Shadow {
                dx: (dist * rad.cos()) as f32,
                dy: (dist * rad.sin()) as f32,
                blur: emu_pt(attr_f64(shdw, "blurRad").unwrap_or(38100.0)),
                color,
                alpha,
            })
        };
        if let Some(props) = props
            && let Some(s) = find(props)
        {
            return Some(s);
        }
        // Theme effect style matrix via effectRef.
        let style = style_node?;
        let idx = style
            .child("effectRef")
            .and_then(|e| attr_f64(e, "idx"))
            .unwrap_or(0.0) as usize;
        if idx == 0 {
            return None;
        }
        let entry = self.theme.effects.get(idx - 1)?;
        find(entry)
    }

    fn style_fill_line(
        &self,
        style_node: Option<&Node>,
        source_part: &str,
    ) -> (Option<Fill>, Option<LineStyle>) {
        let Some(style) = style_node else {
            return (None, None);
        };
        // phClr in a style-matrix entry means "the colour carried by
        // the referencing fillRef/lnRef element" — resolve that first.
        let ref_color = |r: &Node| -> Option<(String, f32)> {
            r.child("schemeClr")
                .and_then(|c| self.palette.resolve_color_node(c))
        };
        let mut fill = None;
        if let Some(fr) = style.child("fillRef") {
            let idx = attr_f64(fr, "idx").unwrap_or(0.0) as usize;
            if idx > 0
                && let Some(entry) = self.theme.fills.get(idx - 1)
            {
                // Style-matrix entries are fill property bags (a:solidFill…).
                fill = self
                    .parse_fill(Some(entry), source_part)
                    .or_else(|| ref_color(fr).map(|(color, alpha)| Fill::Solid { color, alpha }));
            }
        }
        let mut line = None;
        if let Some(lr) = style.child("lnRef") {
            let idx = attr_f64(lr, "idx").unwrap_or(0.0) as usize;
            if idx > 0
                && let Some(entry) = self.theme.lines.get(idx - 1)
            {
                let entry_is_phclr = entry
                    .child("solidFill")
                    .and_then(|sf| sf.child("schemeClr"))
                    .and_then(|c| c.attr("val"))
                    .is_some_and(|v| v == "phClr");
                if entry_is_phclr {
                    if let Some((color, alpha)) = ref_color(lr) {
                        line = Some(LineStyle {
                            color,
                            alpha,
                            width: emu_pt(attr_f64(entry, "w").unwrap_or(9525.0)),
                            dash: entry
                                .child("prstDash")
                                .and_then(|d| d.attr("val"))
                                .unwrap_or_else(|| "solid".to_string()),
                        });
                    }
                } else {
                    // lnStyleLst entries wrap properties in a:ln.
                    let wrapped = Node {
                        name: "wrap".to_string(),
                        attrs: Vec::new(),
                        children: vec![entry.clone()],
                        text: String::new(),
                    };
                    line = self.parse_line(Some(&wrapped));
                }
            }
        }
        (fill, line)
    }

    fn parse_txbody(&self, tx: &Node, chain: &[Vec<LevelStyle>], slide_number: u32) -> TextBody {
        let mut body = TextBody {
            paras: Vec::new(),
            anchor: "top".to_string(),
            insets: [7.2, 3.6, 7.2, 3.6],
            font_scale: 1.0,
            line_reduction: 0.0,
        };
        if let Some(bp) = tx.child("bodyPr") {
            body.anchor = match bp.attr("anchor").as_deref() {
                Some("ctr") => "middle".to_string(),
                Some("b") => "bottom".to_string(),
                _ => "top".to_string(),
            };
            let get = |n: &str, dflt: f64| attr_f64(bp, n).map(emu_pt).unwrap_or(dflt as f32);
            body.insets = [
                get("lIns", 7.2),
                get("tIns", 3.6),
                get("rIns", 7.2),
                get("bIns", 3.6),
            ];
            if let Some(na) = bp.child("normAutofit") {
                body.font_scale =
                    (attr_f64(na, "fontScale").unwrap_or(100_000.0) / 100_000.0) as f32;
                body.line_reduction =
                    (attr_f64(na, "lnSpcReduction").unwrap_or(0.0) / 100_000.0) as f32;
            }
        }
        let empty: Vec<LevelStyle> = Vec::new();
        let shape_levels = parse_lst_style(tx.child("lstStyle"), self);
        let mut levels_chain: Vec<&Vec<LevelStyle>> = chain.iter().collect();
        levels_chain.push(&shape_levels);
        let merged = merge_levels_chain(levels_chain.into_iter());
        let _ = &empty;
        let mut counters: HashMap<usize, i32> = HashMap::new();
        for p in tx.children_named("p") {
            let ppr = p.child("pPr");
            let level = ppr.and_then(|n| attr_f64(n, "lvl")).unwrap_or(0.0) as usize;
            let mut lvl_style = merged.get(level).cloned().unwrap_or_default();
            if let Some(ppr) = ppr {
                lvl_style.merge_over(&parse_level_style(ppr, self));
            }
            let rtl = ppr.and_then(|n| bool_attr(n, "rtl")).unwrap_or(false);
            // Runs in document order (recursive descent over wrappers).
            fn collect_runs(
                node: &Node,
                parser: &Parser,
                lvl_style: &LevelStyle,
                slide_number: u32,
                runs: &mut Vec<TextRun>,
            ) {
                for child in &node.children {
                    match child.name.as_str() {
                        "r" => {
                            let rs = child
                                .child("rPr")
                                .map(|n| parse_run_style(n, parser))
                                .unwrap_or_default();
                            let text = child
                                .children_named("t")
                                .map(|t| t.text_all())
                                .collect::<Vec<_>>()
                                .join("");
                            if !text.is_empty() {
                                runs.push(parser.make_run(&text, lvl_style, &rs));
                            }
                        }
                        "br" => runs.push(TextRun {
                            text: "\n".to_string(),
                            size: lvl_style.run.size.unwrap_or(18.0),
                            bold: false,
                            italic: false,
                            underline: false,
                            strike: false,
                            color: None,
                            alpha: 1.0,
                            font: None,
                            baseline: 0,
                        }),
                        "fld" => {
                            if child.attr("type").as_deref() == Some("slidenum") {
                                let rs = child
                                    .child("rPr")
                                    .map(|n| parse_run_style(n, parser))
                                    .unwrap_or_default();
                                runs.push(parser.make_run(
                                    &slide_number.to_string(),
                                    lvl_style,
                                    &rs,
                                ));
                            }
                        }
                        _ => collect_runs(child, parser, lvl_style, slide_number, runs),
                    }
                }
            }
            let mut runs: Vec<TextRun> = Vec::new();
            collect_runs(p, self, &lvl_style, slide_number, &mut runs);
            if runs.iter().all(|r| r.text.trim().is_empty()) && runs.len() <= 1 {
                continue;
            }
            let bullet = match &lvl_style.bullet {
                Some(BulletStyle::Char(g)) => Some(g.clone()),
                Some(BulletStyle::Blip) => Some("•".to_string()),
                Some(BulletStyle::AutoNum(ty, start)) => {
                    let cur = counters.get(&level).copied().unwrap_or(*start as i32 - 1);
                    let next = cur + 1;
                    counters.insert(level, next);
                    counters.retain(|k, _| *k <= level);
                    Some(list_number(next.max(0) as u32, ty))
                }
                _ => None,
            };
            body.paras.push(TextPara {
                runs,
                level: level as u32,
                bullet,
                align: lvl_style
                    .align
                    .clone()
                    .unwrap_or_else(|| "left".to_string()),
                rtl,
                space_before: lvl_style.space_before.unwrap_or(0.0),
                space_after: lvl_style.space_after.unwrap_or(0.0),
                line_spacing: lvl_style.line_spacing,
            });
            if body.paras.len() >= 500 {
                break;
            }
        }
        body
    }

    fn make_run(&self, text: &str, lvl: &LevelStyle, rpr: &RunStyle) -> TextRun {
        let mut merged = lvl.run.clone();
        merged.merge_over(rpr);
        let (color, alpha) = match merged.color {
            Some((c, a)) => (Some(c), a),
            None => (None, 1.0),
        };
        TextRun {
            text: text.to_string(),
            size: merged.size.unwrap_or(18.0).clamp(1.0, 400.0),
            bold: merged.bold.unwrap_or(false),
            italic: merged.italic.unwrap_or(false),
            underline: merged.underline.unwrap_or(false),
            strike: merged.strike.unwrap_or(false),
            color,
            alpha,
            font: merged.font.clone(),
            baseline: merged.baseline,
        }
    }

    fn plain_text_of_txbody(&self, tx: &Node) -> String {
        let mut lines = Vec::new();
        for p in tx.children_named("p") {
            let t: String = p
                .children_named("r")
                .flat_map(|r| r.children_named("t"))
                .map(|t| t.text_all())
                .collect::<Vec<_>>()
                .join("");
            if !t.trim().is_empty() {
                lines.push(t.trim().to_string());
            }
        }
        lines.join("\n")
    }
}

#[derive(Default)]
pub(super) struct StyleCtx {
    pub(super) defaults: Vec<LevelStyle>,
    pub(super) master_title: Vec<LevelStyle>,
    pub(super) master_body: Vec<LevelStyle>,
    pub(super) master_other: Vec<LevelStyle>,
}

impl StyleCtx {
    fn chain_for<'a>(
        &'a self,
        category: &str,
        extra: &'a Vec<LevelStyle>,
    ) -> Vec<&'a Vec<LevelStyle>> {
        let master = match category {
            "title" => &self.master_title,
            "other" => &self.master_other,
            _ => &self.master_body,
        };
        let mut v: Vec<&Vec<LevelStyle>> = Vec::new();
        if !self.defaults.is_empty() {
            v.push(&self.defaults);
        }
        v.push(master);
        v.push(extra);
        v
    }
}

struct PhInfo {
    xfrm: Option<Xfrm>,
    levels: Vec<LevelStyle>,
}

fn ph_key(node: &Node) -> Option<(String, u32)> {
    let ph = node.child("ph")?;
    let ty = ph.attr("type").unwrap_or_else(|| "body".to_string());
    let ty = if ty == "ctrTitle" {
        "title".to_string()
    } else {
        ty
    };
    let idx = attr_f64(ph, "idx").unwrap_or(0.0) as u32;
    Some((ty, idx))
}

fn sp_xfrm(sp: &Node) -> Option<Xfrm> {
    let sppr = sp.child("spPr")?;
    parse_xfrm(sppr.child("xfrm"))
}

fn ph_of_nvpr(nvpr: &Node) -> Option<(String, u32)> {
    ph_key(nvpr)
}

fn sp_ph(sp: &Node) -> Option<(String, u32)> {
    ph_of_nvpr(sp.child("nvSpPr")?.child("nvPr")?)
}

fn pic_ph(pic: &Node) -> Option<(String, u32)> {
    ph_of_nvpr(pic.child("nvPicPr")?.child("nvPr")?)
}

struct SlideCtx<'a> {
    parser: &'a Parser,
    style: &'a StyleCtx,
    layout_ph: HashMap<(String, u32), PhInfo>,
    master_ph: HashMap<(String, u32), PhInfo>,
    slide_number: u32,
    title: String,
}

impl<'a> SlideCtx<'a> {
    fn inherit_xfrm(&self, key: Option<&(String, u32)>) -> Option<Xfrm> {
        let key = key?;
        self.layout_ph
            .get(key)
            .and_then(|p| p.xfrm)
            .or_else(|| self.master_ph.get(key).and_then(|p| p.xfrm))
    }
    fn inherit_levels(&self, key: Option<&(String, u32)>) -> Option<&Vec<LevelStyle>> {
        let key = key?;
        self.layout_ph
            .get(key)
            .map(|p| &p.levels)
            .filter(|l| !l.is_empty())
            .or_else(|| {
                self.master_ph
                    .get(key)
                    .map(|p| &p.levels)
                    .filter(|l| !l.is_empty())
            })
    }
}

pub(super) fn default_clr_map() -> HashMap<String, String> {
    let mut m = HashMap::new();
    for (k, v) in [
        ("bg1", "lt1"),
        ("tx1", "dk1"),
        ("bg2", "lt2"),
        ("tx2", "dk2"),
        ("accent1", "accent1"),
        ("accent2", "accent2"),
        ("accent3", "accent3"),
        ("accent4", "accent4"),
        ("accent5", "accent5"),
        ("accent6", "accent6"),
        ("hlink", "hlink"),
        ("folHlink", "folHlink"),
    ] {
        m.insert(k.to_string(), v.to_string());
    }
    m
}

fn sp_xfrm_node(sppr: &Node) -> Option<Xfrm> {
    parse_xfrm(sppr.child("xfrm"))
}

impl Parser {
    fn parse_chart_model(&self, xml: &[u8]) -> Option<ChartModel> {
        let root = build_dom(xml)?;
        let chart = child_path(&root, &["chartSpace", "chart"])?;
        let mut title = String::new();
        if let Some(t) = chart.child("title") {
            let mut ts = Vec::new();
            t.find_all("t", &mut ts);
            title = ts
                .iter()
                .map(|n| n.text_all())
                .collect::<Vec<_>>()
                .join("")
                .trim()
                .to_string();
        }
        let plot = chart.child("plotArea")?;
        let type_node = plot.children.iter().find(|c| {
            matches!(
                c.name.as_str(),
                "barChart"
                    | "lineChart"
                    | "pieChart"
                    | "areaChart"
                    | "doughnutChart"
                    | "scatterChart"
                    | "radarChart"
            )
        })?;
        let kind = match type_node.name.as_str() {
            "barChart" => {
                let bar_dir = type_node
                    .child("barDir")
                    .and_then(|b| b.attr("val"))
                    .unwrap_or_else(|| "col".to_string());
                let grouping = type_node
                    .child("grouping")
                    .and_then(|g| g.attr("val"))
                    .unwrap_or_default();
                let stacked = grouping.contains("stacked");
                match (bar_dir.as_str(), stacked) {
                    ("bar", true) => "hbar-stacked",
                    ("bar", false) => "hbar",
                    (_, true) => "bar-stacked",
                    _ => "bar",
                }
                .to_string()
            }
            "lineChart" => "line".to_string(),
            "areaChart" => "area".to_string(),
            "pieChart" => "pie".to_string(),
            "doughnutChart" => "doughnut".to_string(),
            _ => "other".to_string(),
        };
        let hole_size = type_node
            .child("holeSize")
            .and_then(|h| attr_f64(h, "val"))
            .map(|v| (v / 100.0) as f32)
            .unwrap_or(0.0);
        let mut categories: Vec<String> = Vec::new();
        let mut series: Vec<ChartSeries> = Vec::new();
        for (i, ser) in type_node
            .children_named("ser")
            .enumerate()
            .take(MAX_CHART_SERIES)
        {
            let name = ser
                .child("tx")
                .map(|tx| {
                    let mut vs = Vec::new();
                    tx.find_all("v", &mut vs);
                    vs.first().map(|v| v.text_all()).unwrap_or_default()
                })
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| format!("Series {}", i + 1));
            let values: Vec<f64> = ser
                .child("val")
                .map(|val| {
                    let mut vs = Vec::new();
                    val.find_all("v", &mut vs);
                    vs.iter()
                        .filter_map(|v| v.text_all().trim().parse::<f64>().ok())
                        .collect()
                })
                .unwrap_or_default();
            if categories.is_empty()
                && let Some(cat) = ser.child("cat")
            {
                let mut vs = Vec::new();
                cat.find_all("v", &mut vs);
                categories = vs
                    .iter()
                    .map(|v| {
                        let t = v.text_all();
                        match t.trim().parse::<f64>() {
                            Ok(f) if f.fract() == 0.0 && t.contains('.') => {
                                format!("{}", f as i64)
                            }
                            _ => t.trim().to_string(),
                        }
                    })
                    .collect();
            }
            let color = ser
                .child("spPr")
                .and_then(|sp| sp.child("solidFill"))
                .and_then(|sf| self.palette.color_of(sf))
                .map(|(c, _)| c)
                .unwrap_or_else(|| self.theme.accent(i));
            series.push(ChartSeries {
                name,
                values,
                color,
            });
        }
        if series.is_empty() {
            return None;
        }
        Some(ChartModel {
            kind,
            title,
            categories,
            series,
            hole_size,
        })
    }
}

fn ph_map(root: &Node, parser: &Parser) -> HashMap<(String, u32), PhInfo> {
    let mut map = HashMap::new();
    let mut sps = Vec::new();
    root.find_all("sp", &mut sps);
    for sp in sps {
        let Some(key) = sp_ph(sp) else { continue };
        let levels = sp
            .child("txBody")
            .map(|tx| parse_lst_style(tx.child("lstStyle"), parser))
            .unwrap_or_default();
        map.entry(key).or_insert(PhInfo {
            xfrm: sp_xfrm(sp),
            levels,
        });
    }
    map
}

fn bg_fill_of(parser: &Parser, cands: [Option<&Node>; 3], source_part: &str) -> Option<Fill> {
    for c in cands.into_iter().flatten() {
        if let Some(bgpr) = c.child("bg").and_then(|b| b.child("bgPr"))
            && let Some(f) = parser.parse_fill(Some(bgpr), source_part)
        {
            return Some(f);
        }
    }
    None
}

fn show_master(root: &Node) -> bool {
    !matches!(
        root.attr("showMasterSp").as_deref(),
        Some("0") | Some("false")
    )
}

pub(super) fn parse_slide(
    parser: &mut Parser,
    style: &StyleCtx,
    parts: &BTreeMap<String, Vec<u8>>,
    slide_path: &str,
    number: u32,
) -> PresentationSlide {
    let empty = PresentationSlide {
        number,
        title: String::new(),
        hidden: false,
        notes: String::new(),
        background: None,
        elements: Vec::new(),
    };
    let Some(xml) = parts.get(slide_path) else {
        return empty;
    };
    let Some(root) = build_dom(xml) else {
        return empty;
    };
    let sld = root.child("sld").cloned().unwrap_or(root.clone());
    let rels = parser.rels_for(slide_path);
    let layout_path = Parser::rel_by_type(&rels, "/slideLayout").map(|r| r.target.clone());
    let layout_dom = layout_path
        .as_ref()
        .and_then(|p| parts.get(p))
        .and_then(|x| build_dom(x));
    let master_path = layout_path.as_ref().and_then(|lp| {
        let lrels = parser.rels_for(lp);
        Parser::rel_by_type(&lrels, "/slideMaster").map(|r| r.target.clone())
    });
    let master_dom = master_path
        .as_ref()
        .and_then(|p| parts.get(p))
        .and_then(|x| build_dom(x));

    // Per-slide palette: master colour map over the deck defaults.
    if let Some(master) = &master_dom
        && let Some(clr) = master.child("clrMap")
    {
        let mut map = parser.palette.clr_map.clone();
        for (k, v) in &clr.attrs {
            map.insert(k.clone(), v.clone());
        }
        parser.palette.clr_map = map;
    }

    let layout_ph = layout_dom
        .as_ref()
        .map(|d| ph_map(d, parser))
        .unwrap_or_default();
    let master_ph = master_dom
        .as_ref()
        .map(|d| ph_map(d, parser))
        .unwrap_or_default();

    let slide_c = sld.child("cSld");
    let background = bg_fill_of(
        parser,
        [
            slide_c,
            layout_dom
                .as_ref()
                .and_then(|d| d.child("sldLayout"))
                .and_then(|l| l.child("cSld")),
            master_dom
                .as_ref()
                .and_then(|d| d.child("sldMaster"))
                .and_then(|m| m.child("cSld")),
        ],
        slide_path,
    );

    let mut ctx = SlideCtx {
        parser,
        style,
        layout_ph,
        master_ph,
        slide_number: number,
        title: String::new(),
    };
    let mut elements: Vec<SlideElement> = Vec::new();
    let identity = Affine::identity();
    if show_master(&sld)
        && layout_dom
            .as_ref()
            .is_some_and(|d| d.child("sldLayout").is_some_and(show_master))
        && let (Some(master), Some(master_path)) = (master_dom.as_ref(), master_path.as_ref())
        && let Some(tree) = child_path(master, &["sldMaster", "cSld", "spTree"]).cloned()
    {
        ctx.parse_children(&tree, master_path, identity, &mut elements, true);
    }
    if show_master(&sld)
        && let (Some(layout), Some(layout_path)) = (layout_dom.as_ref(), layout_path.as_ref())
        && let Some(tree) = child_path(layout, &["sldLayout", "cSld", "spTree"]).cloned()
    {
        ctx.parse_children(&tree, layout_path, identity, &mut elements, true);
    }
    if let Some(tree) = slide_c.and_then(|c| c.child("spTree")).cloned() {
        ctx.parse_children(&tree, slide_path, identity, &mut elements, false);
    }

    let hidden = matches!(sld.attr("show").as_deref(), Some("0") | Some("false"));
    let mut notes = String::new();
    if let Some(nrel) = Parser::rel_by_type(&rels, "/notesSlide")
        && let Some(nxml) = parts.get(&nrel.target)
        && let Some(nroot) = build_dom(nxml)
    {
        let mut sps = Vec::new();
        nroot.find_all("sp", &mut sps);
        for sp in sps {
            let is_body = sp_ph(sp).is_some_and(|(t, _)| t == "body");
            if !is_body {
                continue;
            }
            if let Some(tx) = sp.child("txBody") {
                notes = ctx.parser.plain_text_of_txbody(tx);
                if !notes.is_empty() {
                    break;
                }
            }
        }
    }
    let mut title = ctx.title.clone();
    if title.is_empty() {
        for el in &elements {
            if let SlideElement::TextShape { text, .. } = el
                && let Some(p) = text.paras.first()
            {
                let t = p
                    .runs
                    .iter()
                    .map(|r| r.text.as_str())
                    .collect::<Vec<_>>()
                    .join("")
                    .trim()
                    .to_string();
                if !t.is_empty() {
                    title = t;
                    break;
                }
            }
        }
    }
    PresentationSlide {
        number,
        title,
        hidden,
        notes,
        background,
        elements,
    }
}

pub(super) fn parse_theme(parts: &BTreeMap<String, Vec<u8>>, theme_path: Option<&str>) -> Theme {
    let path = theme_path.map(|s| s.to_string()).or_else(|| {
        parts
            .keys()
            .find(|k| k.starts_with("ppt/theme/") && k.ends_with(".xml"))
            .cloned()
    });
    let mut theme = Theme {
        colors: HashMap::new(),
        major_font: "Calibri".to_string(),
        minor_font: "Calibri".to_string(),
        fills: Vec::new(),
        lines: Vec::new(),
        effects: Vec::new(),
    };
    let Some(path) = path else { return theme };
    let Some(xml) = parts.get(&path) else {
        return theme;
    };
    let Some(root) = build_dom(xml) else {
        return theme;
    };
    let Some(theme_el) = root.child("theme") else {
        return theme;
    };
    let dummy = Parser {
        parts: BTreeMap::new(),
        theme: theme.clone(),
        palette: Palette {
            colors: HashMap::new(),
            clr_map: default_clr_map(),
        },
        rels_cache: RefCell::new(HashMap::new()),
        media_used: Cell::new(0),
    };
    if let Some(scheme) = theme_el
        .child("themeElements")
        .and_then(|e| e.child("clrScheme"))
    {
        for c in &scheme.children {
            // Entries wrap the actual colour: <a:accent1><a:srgbClr …/></a:accent1>.
            let Some(inner) = c.children.first() else {
                continue;
            };
            let hex = match inner.name.as_str() {
                "srgbClr" => inner.attr("val").map(|v| format!("#{v}")),
                "sysClr" => inner
                    .attr("lastClr")
                    .or_else(|| {
                        Some(if inner.attr("val").as_deref() == Some("window") {
                            "ffffff".to_string()
                        } else {
                            "000000".to_string()
                        })
                    })
                    .map(|v| format!("#{}", v.to_ascii_lowercase())),
                "prstClr" => inner
                    .attr("val")
                    .and_then(|v| preset_color(&v).map(|s| s.to_string())),
                _ => None,
            };
            if let Some(hex) = hex {
                theme.colors.insert(c.name.clone(), hex);
            }
        }
    }
    if let Some(fs) = theme_el
        .child("themeElements")
        .and_then(|e| e.child("fontScheme"))
    {
        let face = |kind: &str, fallback: &str| -> String {
            fs.child(kind)
                .and_then(|n| n.child("latin"))
                .and_then(|l| l.attr("typeface"))
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| fallback.to_string())
        };
        theme.major_font = face("majorFont", "Calibri");
        theme.minor_font = face("minorFont", "Calibri");
    }
    if let Some(fmt) = theme_el
        .child("themeElements")
        .and_then(|e| e.child("fmtScheme"))
    {
        if let Some(lst) = fmt.child("fillStyleLst") {
            theme.fills = lst.children.clone();
        }
        if let Some(lst) = fmt.child("lnStyleLst") {
            theme.lines = lst.children.clone();
        }
        if let Some(lst) = fmt.child("effectStyleLst") {
            theme.effects = lst.children.clone();
        }
    }
    let _ = dummy;
    theme
}

impl<'a> SlideCtx<'a> {
    fn parse_children(
        &mut self,
        parent: &Node,
        source_part: &str,
        affine: Affine,
        out: &mut Vec<SlideElement>,
        deco_only: bool,
    ) {
        for child in &parent.children {
            if out.len() >= MAX_ELEMENTS_PER_SLIDE {
                return;
            }
            match child.name.as_str() {
                "sp" | "cxnSp" => {
                    if deco_only && sp_ph(child).is_some() {
                        continue;
                    }
                    self.parse_sp(child, source_part, affine, out);
                }
                "pic" => {
                    if deco_only && pic_ph(child).is_some() {
                        continue;
                    }
                    self.parse_pic(child, source_part, affine, out);
                }
                "graphicFrame" => {
                    if !deco_only {
                        self.parse_frame(child, source_part, affine, out);
                    }
                }
                "grpSp" => {
                    let local = self.group_affine(child, affine);
                    self.parse_children(child, source_part, local, out, deco_only);
                }
                "AlternateContent" => {
                    if let Some(choice) = child.child("Choice") {
                        self.parse_children(choice, source_part, affine, out, deco_only);
                    }
                }
                _ => {}
            }
        }
    }

    fn group_affine(&self, grp: &Node, outer: Affine) -> Affine {
        let Some(xf) = grp
            .child("grpSpPr")
            .and_then(|g| parse_xfrm(g.child("xfrm")))
        else {
            return outer;
        };
        let grppr = grp.child("grpSpPr").and_then(|g| g.child("xfrm")).cloned();
        let (chx, chy, chw, chh) = grppr
            .as_ref()
            .and_then(|x| {
                let choff = x.child("chOff")?;
                let chext = x.child("chExt")?;
                Some((
                    attr_f64(choff, "x").unwrap_or(0.0),
                    attr_f64(choff, "y").unwrap_or(0.0),
                    attr_f64(chext, "cx").unwrap_or(0.0),
                    attr_f64(chext, "cy").unwrap_or(0.0),
                ))
            })
            .unwrap_or((0.0, 0.0, xf.w, xf.h));
        let sx0 = if chw > 0.0 { xf.w / chw } else { 1.0 };
        let sy0 = if chh > 0.0 { xf.h / chh } else { 1.0 };
        let sx = if xf.flip_h { -sx0 } else { sx0 };
        let sy = if xf.flip_v { -sy0 } else { sy0 };
        let e = (if xf.flip_h { xf.x + xf.w } else { xf.x }) - sx * chx;
        let f = (if xf.flip_v { xf.y + xf.h } else { xf.y }) - sy * chy;
        let pre = Affine {
            a: sx,
            b: 0.0,
            c: 0.0,
            d: sy,
            e,
            f,
        };
        let rot = xf.rot.to_radians();
        let (cos, sin) = (rot.cos(), rot.sin());
        let cx = xf.x + xf.w / 2.0;
        let cy = xf.y + xf.h / 2.0;
        let to_c = Affine {
            a: 1.0,
            b: 0.0,
            c: 0.0,
            d: 1.0,
            e: cx,
            f: cy,
        };
        let back = Affine {
            a: 1.0,
            b: 0.0,
            c: 0.0,
            d: 1.0,
            e: -cx,
            f: -cy,
        };
        let rotm = Affine {
            a: cos,
            b: sin,
            c: -sin,
            d: cos,
            e: 0.0,
            f: 0.0,
        };
        let local = to_c.mul(&rotm).mul(&back).mul(&pre);
        outer.mul(&local)
    }

    fn resolve_rect(
        &self,
        local: Option<Xfrm>,
        ph: Option<&(String, u32)>,
        affine: &Affine,
    ) -> Option<(f32, f32, f32, f32, f32, bool, bool)> {
        let xf = local.or_else(|| self.inherit_xfrm(ph))?;
        let (x, y, w, h, extra_rot) = transform_rect(affine, &xf);
        if w <= 0.0 && h <= 0.0 {
            return None;
        }
        Some((
            x,
            y,
            w,
            h,
            (xf.rot as f32) + extra_rot,
            xf.flip_h,
            xf.flip_v,
        ))
    }

    fn parse_sp(
        &mut self,
        sp: &Node,
        source_part: &str,
        affine: Affine,
        out: &mut Vec<SlideElement>,
    ) {
        let ph = sp_ph(sp);
        let sppr = sp.child("spPr");
        let Some((x, y, w, h, rot, flip_h, flip_v)) =
            self.resolve_rect(sppr.and_then(sp_xfrm_node), ph.as_ref(), &affine)
        else {
            return;
        };
        let geom = sppr
            .and_then(|n| n.child("prstGeom"))
            .and_then(|g| g.attr("prst"))
            .unwrap_or_else(|| "rect".to_string());
        let adj = sppr.map(preset_adj).unwrap_or_default();
        let cust_path = sppr
            .and_then(|n| n.child("custGeom"))
            .and_then(|c| cust_path_svg(c, w, h));
        let style = sp.child("style");
        // Placeholder text boxes are borderless/fill-less in PowerPoint;
        // theme style-matrix fills/lines apply only to real autoshapes.
        let (style_fill, style_line) = if ph.is_none() {
            self.parser.style_fill_line(style, source_part)
        } else {
            (None, None)
        };
        let has_fill_spec = sppr.is_some_and(|n| {
            n.child("solidFill").is_some()
                || n.child("gradFill").is_some()
                || n.child("blipFill").is_some()
                || n.child("noFill").is_some()
                || n.child("pattFill").is_some()
        });
        let fill = if has_fill_spec {
            self.parser.parse_fill(sppr, source_part)
        } else {
            style_fill
        };
        let line = if sppr.is_some_and(|n| n.child("ln").is_some()) {
            self.parser.parse_line(sppr)
        } else {
            style_line
        };
        let shadow = self.parser.parse_shadow(sppr, style);
        let category = match ph.as_ref().map(|(t, _)| t.as_str()) {
            Some("title") => "title",
            Some("body") | Some("subTitle") | Some("obj") => "body",
            _ => "other",
        };
        let empty_levels: Vec<LevelStyle> = Vec::new();
        let extra = self.inherit_levels(ph.as_ref()).unwrap_or(&empty_levels);
        let merged = merge_levels_chain(self.style.chain_for(category, extra).into_iter());
        let text = match sp.child("txBody") {
            Some(tx) => {
                self.parser
                    .parse_txbody(tx, std::slice::from_ref(&merged), self.slide_number)
            }
            None => empty_text_body(),
        };
        if category == "title" && self.title.is_empty() {
            let t = text
                .paras
                .iter()
                .map(|p| {
                    p.runs
                        .iter()
                        .map(|r| r.text.as_str())
                        .collect::<Vec<_>>()
                        .join("")
                })
                .collect::<Vec<_>>()
                .join(" ")
                .trim()
                .to_string();
            if !t.is_empty() {
                self.title = t;
            }
        }
        out.push(SlideElement::TextShape {
            x,
            y,
            w,
            h,
            rot,
            flip_h,
            flip_v,
            geom,
            adj,
            cust_path,
            fill,
            line,
            shadow,
            text,
        });
    }

    fn parse_pic(
        &mut self,
        pic: &Node,
        source_part: &str,
        affine: Affine,
        out: &mut Vec<SlideElement>,
    ) {
        let ph = pic_ph(pic);
        let sppr = pic.child("spPr");
        let Some((x, y, w, h, rot, flip_h, flip_v)) =
            self.resolve_rect(sppr.and_then(sp_xfrm_node), ph.as_ref(), &affine)
        else {
            return;
        };
        let blip_fill = pic.child("blipFill");
        let rid = blip_fill
            .and_then(|b| b.child("blip"))
            .and_then(|b| b.attr("embed"));
        let rels = self.parser.rels_for(source_part);
        let image = rid
            .as_ref()
            .and_then(|id| rels.iter().find(|r| &r.id == id))
            .and_then(|rel| self.parser.media_data_url(&rel.target));
        let Some(image) = image else {
            out.push(SlideElement::Placeholder {
                x,
                y,
                w,
                h,
                rot,
                label: "Unsupported image".to_string(),
            });
            return;
        };
        let mut crop = [0.0f32; 4];
        if let Some(sr) = blip_fill.and_then(|b| b.child("srcRect")) {
            for (i, key) in ["l", "t", "r", "b"].iter().enumerate() {
                crop[i] = (attr_f64(sr, key).unwrap_or(0.0) / 100_000.0) as f32;
            }
        }
        let geom = sppr
            .and_then(|n| n.child("prstGeom"))
            .and_then(|g| g.attr("prst"))
            .unwrap_or_else(|| "rect".to_string());
        let line = self.parser.parse_line(sppr);
        let shadow = self.parser.parse_shadow(sppr, None);
        out.push(SlideElement::Picture {
            x,
            y,
            w,
            h,
            rot,
            flip_h,
            flip_v,
            geom,
            image,
            crop,
            line,
            shadow,
        });
    }

    fn parse_frame(
        &mut self,
        frame: &Node,
        source_part: &str,
        affine: Affine,
        out: &mut Vec<SlideElement>,
    ) {
        let frame_xfrm =
            parse_xfrm(frame.child("xfrm")).or_else(|| frame.child("spPr").and_then(sp_xfrm_node));
        let Some((x, y, w, h, rot, _, _)) = self.resolve_rect(frame_xfrm, None, &affine) else {
            return;
        };
        let Some(data) = frame
            .child("graphic")
            .and_then(|g| g.child("graphicData"))
            .or_else(|| frame.child("graphicData"))
        else {
            return;
        };
        let uri = data.attr("uri").unwrap_or_default();
        let local_xf = frame_xfrm.unwrap_or_default();
        if uri.ends_with("/table") {
            if let Some(tbl) = data.child("tbl") {
                out.push(self.parse_table(tbl, x, y, w, h, rot, source_part));
            }
            return;
        }
        if uri.ends_with("/chart") {
            let rid = data
                .child("chart")
                .and_then(|c| c.attr("id"))
                .unwrap_or_default();
            let rels = self.parser.rels_for(source_part);
            let chart = rels
                .iter()
                .find(|r| r.id == rid)
                .and_then(|rel| self.parser.parts.get(&rel.target))
                .and_then(|xml| self.parser.parse_chart_model(xml));
            match chart {
                Some(chart) => out.push(SlideElement::Chart {
                    x,
                    y,
                    w,
                    h,
                    rot,
                    chart,
                }),
                None => out.push(SlideElement::Placeholder {
                    x,
                    y,
                    w,
                    h,
                    rot,
                    label: "Chart".to_string(),
                }),
            }
            return;
        }
        if uri.contains("diagram") {
            let rels = self.parser.rels_for(source_part);
            let before = out.len();
            if let Some(rel) = rels.iter().find(|r| r.target.contains("diagrams/drawing"))
                && let Some(xml) = self.parser.parts.get(&rel.target)
                && let Some(root) = build_dom(xml)
            {
                let mut trees = Vec::new();
                root.find_all("spTree", &mut trees);
                if let Some(tree) = trees.first() {
                    let shift = Affine {
                        a: 1.0,
                        b: 0.0,
                        c: 0.0,
                        d: 1.0,
                        e: local_xf.x,
                        f: local_xf.y,
                    };
                    let combined = affine.mul(&shift);
                    let tree = (*tree).clone();
                    self.parse_children(&tree, source_part, combined, out, false);
                }
            }
            if out.len() == before {
                out.push(SlideElement::Placeholder {
                    x,
                    y,
                    w,
                    h,
                    rot,
                    label: "SmartArt diagram".to_string(),
                });
            }
            return;
        }
        out.push(SlideElement::Placeholder {
            x,
            y,
            w,
            h,
            rot,
            label: "Embedded object".to_string(),
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn parse_table(
        &self,
        tbl: &Node,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        rot: f32,
        source_part: &str,
    ) -> SlideElement {
        let mut cols = Vec::new();
        if let Some(grid) = tbl.child("tblGrid") {
            for c in grid.children_named("gridCol") {
                cols.push(emu_pt(attr_f64(c, "w").unwrap_or(0.0)));
            }
        }
        let empty_levels: Vec<LevelStyle> = Vec::new();
        let merged = merge_levels_chain(self.style.chain_for("body", &empty_levels).into_iter());
        let mut rows = Vec::new();
        for tr in tbl.children_named("tr") {
            let mut cells = Vec::new();
            for tc in tr.children_named("tc") {
                let tcpr = tc.child("tcPr");
                let fill = self.parser.parse_fill(tcpr, source_part);
                let text = match tc.child("txBody") {
                    Some(tx) => self.parser.parse_txbody(
                        tx,
                        std::slice::from_ref(&merged),
                        self.slide_number,
                    ),
                    None => empty_text_body(),
                };
                cells.push(TableCell {
                    text,
                    fill,
                    col_span: attr_f64(tc, "gridSpan").unwrap_or(1.0).max(1.0) as u32,
                    row_span: attr_f64(tc, "rowSpan").unwrap_or(1.0).max(1.0) as u32,
                });
                if cells.len() >= 64 {
                    break;
                }
            }
            rows.push(TableRow {
                height: emu_pt(attr_f64(tr, "h").unwrap_or(0.0)),
                cells,
            });
            if rows.len() >= 200 {
                break;
            }
        }
        SlideElement::Table {
            x,
            y,
            w,
            h,
            rot,
            cols,
            rows,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bare_parser() -> Parser {
        Parser {
            parts: BTreeMap::new(),
            theme: Theme {
                colors: HashMap::new(),
                major_font: "Calibri".to_string(),
                minor_font: "Calibri".to_string(),
                fills: Vec::new(),
                lines: Vec::new(),
                effects: Vec::new(),
            },
            palette: Palette {
                colors: HashMap::new(),
                clr_map: default_clr_map(),
            },
            rels_cache: RefCell::new(HashMap::new()),
            media_used: Cell::new(0),
        }
    }

    fn props_with_ln(ln_xml: &str) -> Node {
        let xml = format!(
            "<spPr xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\">{ln_xml}</spPr>"
        );
        build_dom(xml.as_bytes())
            .unwrap()
            .children
            .into_iter()
            .next()
            .unwrap()
    }

    #[test]
    fn empty_ln_means_no_line() {
        let parser = bare_parser();
        let props = props_with_ln("<a:ln/>");
        assert!(parser.parse_line(Some(&props)).is_none());
        let props = props_with_ln("<a:ln w=\"12700\"/>");
        assert!(
            parser.parse_line(Some(&props)).is_none(),
            "width alone specifies no paint"
        );
    }

    #[test]
    fn ln_with_paint_draws_a_line() {
        let parser = bare_parser();
        let props = props_with_ln(
            "<a:ln w=\"12700\"><a:solidFill><a:srgbClr val=\"C9502F\"/></a:solidFill></a:ln>",
        );
        let line = parser
            .parse_line(Some(&props))
            .expect("painted ln must draw");
        assert!(line.color.eq_ignore_ascii_case("#c9502f"), "{}", line.color);
        assert!((line.width - 1.0).abs() < 0.01);
        let props = props_with_ln("<a:ln><a:noFill/></a:ln>");
        assert!(parser.parse_line(Some(&props)).is_none());
    }
}

#[cfg(test)]
mod theme_tests {
    use super::*;

    #[test]
    fn clr_scheme_entries_resolve_wrapped_colours() {
        // clrScheme children (dk1, accent1, …) wrap the actual colour
        // element — matching the wrapper name against srgbClr/sysClr
        // (the old bug) yielded an empty palette and every schemeClr
        // fill silently fell back to none/black.
        let theme_xml = br#"<?xml version="1.0"?><a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="T"><a:themeElements><a:clrScheme name="Office"><a:dk1><a:sysClr val="windowText" lastClr="000000"/></a:dk1><a:lt1><a:srgbClr val="FFFFFF"/></a:lt1><a:accent1><a:srgbClr val="C9500F"/></a:accent1></a:clrScheme><a:fontScheme name="Office"><a:majorFont><a:latin typeface="Calibri"/></a:majorFont><a:minorFont><a:latin typeface="Arial"/></a:minorFont></a:fontScheme></a:themeElements></a:theme>"#;
        let mut parts: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        parts.insert("ppt/theme/theme1.xml".to_string(), theme_xml.to_vec());
        let theme = parse_theme(&parts, Some("ppt/theme/theme1.xml"));
        assert_eq!(
            theme.colors.get("accent1").map(|s| s.as_str()),
            Some("#C9500F")
        );
        assert_eq!(theme.colors.get("dk1").map(|s| s.as_str()), Some("#000000"));
        assert_eq!(theme.colors.get("lt1").map(|s| s.as_str()), Some("#FFFFFF"));
        assert_eq!(theme.major_font, "Calibri");
        assert_eq!(theme.minor_font, "Arial");
    }
}
