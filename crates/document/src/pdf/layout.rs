//! Geometry-first text layout: char boxes -> row segments -> reading
//! order (XY-cut column reconstruction). Pure logic over PDFium char
//! geometry; split from the former monolithic `pdf.rs`.

use hippo_core::*;

#[derive(Clone)]
pub(super) struct CharBox {
    pub(super) top: f32,
    pub(super) bottom: f32,
    pub(super) left: f32,
    pub(super) right: f32,
    pub(super) tight_left: f32,
    pub(super) tight_right: f32,
    pub(super) ch: char,
}

/// X-range for a glyph: the tight (ink) extent when it is finite,
/// non-degenerate, and no wider than the loose extent; otherwise the
/// loose extent. Heights always stay loose (uniform line boxes).
#[allow(dead_code)] // pdfium text path + unit tests; unused in no-pdfium builds
pub(super) fn tightened_x_range(
    loose_l: f32,
    loose_r: f32,
    tight: Option<(f32, f32)>,
) -> (f32, f32) {
    match tight
        .filter(|&(l, r)| l.is_finite() && r.is_finite() && r > l && r - l <= loose_r - loose_l)
    {
        Some((l, r)) => (l, r),
        None => (loose_l, loose_r),
    }
}

impl CharBox {
    fn center_y(&self) -> f32 {
        (self.top + self.bottom) / 2.0
    }
    fn height(&self) -> f32 {
        (self.top - self.bottom).max(0.1)
    }
}

/// A run of characters on one visual row, split at large horizontal gaps
/// (column gutters) so columns never merge into a single line.
#[derive(Clone)]
pub(super) struct Segment {
    pub(super) top: f32,
    pub(super) bottom: f32,
    pub(super) left: f32,
    pub(super) right: f32,
    pub(super) text: String,
    /// Glyphs (plus synthesized space boxes) in reading order;
    /// concatenating their chars yields `text`.
    pub(super) chars: Vec<CharBox>,
}

impl Segment {
    fn center_y(&self) -> f32 {
        (self.top + self.bottom) / 2.0
    }
    fn center_x(&self) -> f32 {
        (self.left + self.right) / 2.0
    }
    fn height(&self) -> f32 {
        (self.top - self.bottom).max(0.1)
    }
}

/// Reconstruct selectable lines from PDFium char boxes in reading order.
///
/// Approach (the geometry-based layout analysis used by MuPDF's `stext`
/// and similar extractors, rather than PDF.js's content-stream order):
/// group chars into rows by vertical overlap, split rows into segments
/// at gaps wider than a word space (column gutters), detect column
/// channels from the segments' x-projection, then emit column-major
/// order with full-width ("spanning") segments — titles, abstracts,
/// footers — placed at their vertical position. The frontend renders
/// each line as its own block-level span in this order, so dragging a
/// selection inside one column only ever selects that column, and copy
/// comes out column-by-column instead of interleaved row-by-row.
pub(super) fn layout_segments(mut chars: Vec<CharBox>, pw: f32, _ph: f32) -> Vec<Segment> {
    chars.sort_by(|a, b| {
        b.center_y()
            .partial_cmp(&a.center_y())
            .unwrap()
            .then(a.left.partial_cmp(&b.left).unwrap())
    });

    // Rows: a char joins the current row when its vertical span overlaps
    // the row band by more than half the smaller height (tolerates
    // superscripts/subscripts and slight baseline drift, unlike strict
    // containment).
    let mut rows: Vec<Vec<CharBox>> = Vec::new();
    let mut row_band: Option<(f32, f32)> = None; // (top, bottom)
    for c in chars {
        let joins = match row_band {
            Some((rt, rb)) => {
                let overlap = c.top.min(rt) - c.bottom.max(rb);
                overlap > 0.5 * c.height().min(rt - rb)
            }
            None => false,
        };
        if joins {
            let (rt, rb) = row_band.as_mut().unwrap();
            *rt = rt.max(c.top);
            *rb = rb.min(c.bottom);
            rows.last_mut().unwrap().push(c);
        } else {
            row_band = Some((c.top, c.bottom));
            rows.push(vec![c]);
        }
    }

    // Segments: within a row (left-to-right), split where the horizontal
    // gap is far wider than a word space — that is a column gutter.
    let mut segments: Vec<Segment> = Vec::new();
    for mut row in rows {
        row.sort_by(|a, b| a.left.partial_cmp(&b.left).unwrap());
        let row_height = row
            .iter()
            .map(|c| c.height())
            .fold(0.0f32, f32::max)
            .max(1.0);
        let split_gap = (row_height * 1.05).max(5.0);
        let mut cur: Option<Segment> = None;
        for c in row {
            let split = match &cur {
                Some(s) => c.left - s.right > split_gap && c.ch != ' ',
                None => false,
            };
            if split {
                segments.push(cur.take().unwrap());
            }
            match &mut cur {
                None => {
                    cur = Some(Segment {
                        top: c.top,
                        bottom: c.bottom,
                        left: c.left,
                        right: c.right,
                        text: c.ch.to_string(),
                        chars: vec![c.clone()],
                    });
                }
                Some(s) => {
                    let gap = c.left - s.right;
                    if gap > row_height * 0.28 && !s.text.ends_with(' ') && c.ch != ' ' {
                        s.text.push(' ');
                        // Synthesized word-space char spanning the gap.
                        s.chars.push(CharBox {
                            left: s.right,
                            right: c.left,
                            tight_left: s.right,
                            tight_right: c.left,
                            top: c.top,
                            bottom: c.bottom,
                            ch: ' ',
                        });
                    }
                    s.text.push(c.ch);
                    s.chars.push(c.clone());
                    s.top = s.top.max(c.top);
                    s.bottom = s.bottom.min(c.bottom);
                    s.left = s.left.min(c.left);
                    s.right = s.right.max(c.right);
                }
            }
        }
        if let Some(s) = cur {
            segments.push(s);
        }
    }
    segments.retain(|s| !s.text.trim().is_empty());
    if segments.is_empty() {
        return Vec::new();
    }

    let median_h = {
        let mut hs: Vec<f32> = segments.iter().map(|s| s.height()).collect();
        hs.sort_by(|a, b| a.partial_cmp(b).unwrap());
        hs[hs.len() / 2].max(0.1)
    };

    // Reading order via recursive XY-cut (see `order_segments`).
    order_segments(segments, pw, median_h)
}

#[allow(dead_code)] // exercised by layout unit tests; engine path uses layout_segments
fn layout_text_lines(chars: Vec<CharBox>, pw: f32, ph: f32) -> Vec<TextLine> {
    layout_segments(chars, pw, ph)
        .into_iter()
        .map(|s| segment_to_line(pw, ph, s))
        .collect()
}

/// Rotate a segment box by clockwise quarter-turns into display space
/// (`w`/`h` are the unrotated crop dimensions, y-up coordinates).
/// Rotate one crop-space point (x from left, y from bottom) by the
/// page's quarter-turns, mirroring `rotate_segment`'s mapping.
#[allow(dead_code)] // pdfium text path + unit tests; unused in no-pdfium builds
pub(super) fn rotate_point(x: f32, y: f32, quarters: u8, w: f32, h: f32) -> (f32, f32) {
    match quarters {
        1 => (y, w - x),
        2 => (w - x, h - y),
        3 => (h - y, x),
        _ => (x, y),
    }
}

#[allow(dead_code)] // pdfium text path + unit tests; unused in no-pdfium builds
pub(super) fn rotate_charbox(cb: &mut CharBox, quarters: u8, w: f32, h: f32) {
    let (l, r, b, t) = (cb.left, cb.right, cb.bottom, cb.top);
    match quarters {
        1 => {
            cb.left = b;
            cb.right = t;
            cb.bottom = w - r;
            cb.top = w - l;
        }
        2 => {
            cb.left = w - r;
            cb.right = w - l;
            cb.bottom = h - t;
            cb.top = h - b;
        }
        3 => {
            cb.left = h - t;
            cb.right = h - b;
            cb.bottom = l;
            cb.top = r;
        }
        _ => {}
    }
}

fn charbox_to_textchar(cb: &CharBox, pw: f32, ph: f32) -> TextChar {
    TextChar {
        rect: NormalizedRect {
            // Tight x-extent for selection precision; loose height
            // keeps per-line selection boxes uniform.
            x: (cb.tight_left / pw).clamp(0.0, 1.0),
            y: ((ph - cb.top) / ph).clamp(0.0, 1.0),
            width: ((cb.tight_right - cb.tight_left) / pw).clamp(0.0, 1.0),
            height: ((cb.top - cb.bottom) / ph).clamp(0.0, 1.0),
        },
        text: cb.ch.to_string(),
    }
}

pub(super) fn segment_to_line(pw: f32, ph: f32, s: Segment) -> TextLine {
    let chars = s
        .chars
        .iter()
        .map(|c| charbox_to_textchar(c, pw, ph))
        .collect();
    let mut line = line_from(pw, ph, s.top, s.bottom, s.left, s.right, s.text);
    line.chars = chars;
    line
}

/// Character boxes for an OCR line: words subdivided evenly across
/// their boxes, with gap rects for inter-word spaces. Falls back to
/// subdividing the whole line when word boxes are unavailable.
pub fn ocr_line_chars(line: &OcrLine) -> Vec<TextChar> {
    let mut out = Vec::new();
    if line.words.is_empty() {
        let n = line.text.chars().count();
        if n == 0 {
            return out;
        }
        let w = line.rect.width / n as f32;
        for (i, ch) in line.text.chars().enumerate() {
            out.push(TextChar {
                rect: NormalizedRect {
                    x: line.rect.x + w * i as f32,
                    y: line.rect.y,
                    width: w,
                    height: line.rect.height,
                },
                text: ch.to_string(),
            });
        }
        return out;
    }
    for (i, word) in line.words.iter().enumerate() {
        if i > 0 {
            let prev = &line.words[i - 1];
            let gap_x = prev.rect.x + prev.rect.width;
            out.push(TextChar {
                rect: NormalizedRect {
                    x: gap_x,
                    y: line.rect.y,
                    width: (word.rect.x - gap_x).max(0.0),
                    height: line.rect.height,
                },
                text: " ".to_string(),
            });
        }
        let n = word.text.chars().count();
        if n == 0 {
            continue;
        }
        let w = word.rect.width / n as f32;
        for (ci, ch) in word.text.chars().enumerate() {
            out.push(TextChar {
                rect: NormalizedRect {
                    x: word.rect.x + w * ci as f32,
                    y: word.rect.y,
                    width: w,
                    height: word.rect.height,
                },
                text: ch.to_string(),
            });
        }
    }
    out
}

#[allow(dead_code)] // pdfium text path + unit tests; unused in no-pdfium builds
pub(super) fn rotate_segment(seg: &mut Segment, quarters: u8, w: f32, h: f32) {
    let (l, r, b, t) = (seg.left, seg.right, seg.bottom, seg.top);
    match quarters {
        1 => {
            seg.left = b;
            seg.right = t;
            seg.bottom = w - r;
            seg.top = w - l;
        }
        2 => {
            seg.left = w - r;
            seg.right = w - l;
            seg.bottom = h - t;
            seg.top = h - b;
        }
        3 => {
            seg.left = h - t;
            seg.right = h - b;
            seg.bottom = l;
            seg.top = r;
        }
        _ => {}
    }
}

#[allow(dead_code)] // pdfium text path + unit tests; unused in no-pdfium builds
pub(super) fn display_dims(w: f32, h: f32, quarters: u8) -> (f32, f32) {
    if quarters % 2 == 1 { (h, w) } else { (w, h) }
}

/// Recursive XY-cut reading order over strict whitespace channels
/// (projection gaps no segment crosses): peel a small horizontal slice
/// (title/abstract/footer band) when a wide y-gap isolates one, else cut
/// the widest qualifying vertical gutter (column-major), else the
/// widest y-gap; leaves sort top-to-bottom, left-to-right. Any strict
/// cut preserves order, so the result is stable for single-column pages
/// while multi-column bodies come out column-by-column.
fn order_segments(segs: Vec<Segment>, pw: f32, median_h: f32) -> Vec<Segment> {
    if segs.len() <= 1 {
        return segs;
    }
    /// Whitespace gaps in the merged projection of `intervals`.
    fn gaps(mut intervals: Vec<(f32, f32)>) -> Vec<(f32, f32)> {
        intervals.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        let mut merged: Vec<(f32, f32)> = Vec::new();
        for (l, r) in intervals {
            match merged.last_mut() {
                Some((_, mr)) if l <= *mr => *mr = mr.max(r),
                _ => merged.push((l, r)),
            }
        }
        merged
            .windows(2)
            .filter_map(|w| (w[1].0 > w[0].1).then_some((w[0].1, w[1].0)))
            .collect()
    }
    let total = segs.len();
    fn widest(gs: &[(f32, f32)]) -> Option<&(f32, f32)> {
        gs.iter()
            .max_by(|a, b| (a.1 - a.0).partial_cmp(&(b.1 - b.0)).unwrap())
    }
    // A vertical gutter is a persistent channel, not just a wide gap:
    // wide enough relative to type size AND with segments distributed
    // along both sides (each spanning a good share of the pool's
    // height). Tight textbook gutters can be ~9pt against ~11pt loose
    // glyph heights — an absolute-width threshold alone misses them
    // and the leaf falls back to row-major interleaving — while
    // localized side content (page numbers, captions) fails the
    // coverage rule instead of forming a false column.
    let gutter_ok = |pool: &[Segment], gl: f32, gr: f32| -> bool {
        if gr - gl < (median_h * 0.55).max(4.0) || gl < pw * 0.05 || gr > pw * 0.95 {
            return false;
        }
        let (mut lo, mut hi) = (f32::MAX, f32::MIN);
        for s in pool {
            lo = lo.min(s.bottom);
            hi = hi.max(s.top);
        }
        if hi <= lo {
            return false;
        }
        let total_span = hi - lo;
        let side = |left_side: bool| -> (usize, f32) {
            let (mut n, mut slo, mut shi) = (0usize, f32::MAX, f32::MIN);
            for s in pool {
                if (left_side && s.right <= gl) || (!left_side && s.left >= gr) {
                    n += 1;
                    slo = slo.min(s.bottom);
                    shi = shi.max(s.top);
                }
            }
            (n, if n > 0 { shi - slo } else { 0.0 })
        };
        let min_side = if pool.len() >= 4 { 2 } else { 1 };
        let (ln, ls) = side(true);
        let (rn, rs) = side(false);
        ln >= min_side && rn >= min_side && ls >= total_span * 0.4 && rs >= total_span * 0.4
    };
    let y_gaps = gaps(segs.iter().map(|s| (s.bottom, s.top)).collect());

    // 1. Peel a horizontal slice (title/footer band) at a wide y-gap
    //    when one side holds at most a third of the segments.
    let peel_min = (median_h * 2.2).max(14.0);
    if let Some(&(lo, hi)) = widest(&y_gaps).filter(|&&(lo, hi)| {
        hi - lo >= peel_min && {
            let mid = (lo + hi) / 2.0;
            let above = segs.iter().filter(|s| s.center_y() > mid).count();
            let small = above.min(total - above) as f32 / total as f32;
            small <= 0.34 && above > 0 && above < total
        }
    }) {
        let mid = (lo + hi) / 2.0;
        let (mut above, mut below) = (Vec::new(), Vec::new());
        for s in segs {
            if s.center_y() > mid {
                above.push(s);
            } else {
                below.push(s);
            }
        }
        let mut out = order_segments(above, pw, median_h);
        out.extend(order_segments(below, pw, median_h));
        return out;
    }

    // 1b. Gutter bridged by spanning segments: a full-width title or
    //     abstract sitting closer than a peel-gap above two columns
    //     bridges the gutter in the all-segments x-projection, hiding
    //     the column split (the leaf fallback would then interleave
    //     columns row-by-row). Detect the gutter in the projection of
    //     non-wide segments only, pull out the wide segments that
    //     bridge it, and order the rest band-by-band between them —
    //     recursive calls find the column split inside each band.
    let mut segs = segs;
    {
        let (wide, rest): (Vec<Segment>, Vec<Segment>) = std::mem::take(&mut segs)
            .into_iter()
            .partition(|s| s.right - s.left >= pw * 0.55);
        let gutter = if wide.is_empty() || rest.len() < 2 {
            None
        } else {
            let rest_gaps = gaps(rest.iter().map(|s| (s.left, s.right)).collect());
            widest(&rest_gaps)
                .filter(|&&(gl, gr)| gutter_ok(&rest, gl, gr))
                .copied()
                .filter(|&(gl, gr)| wide.iter().any(|s| s.left < gr && s.right > gl))
        };
        match gutter {
            Some((gl, gr)) => {
                let (mut bridges, others): (Vec<Segment>, Vec<Segment>) =
                    wide.into_iter().partition(|s| s.left < gr && s.right > gl);
                bridges.sort_by(|a, b| b.center_y().partial_cmp(&a.center_y()).unwrap());
                let mut pool: Vec<Segment> = rest;
                pool.extend(others);
                let mut out: Vec<Segment> = Vec::new();
                for bridge in bridges {
                    let cy = bridge.center_y();
                    let (above, remaining): (Vec<Segment>, Vec<Segment>) =
                        pool.into_iter().partition(|s| s.center_y() > cy);
                    pool = remaining;
                    out.extend(order_segments(above, pw, median_h));
                    out.push(bridge);
                }
                out.extend(order_segments(pool, pw, median_h));
                return out;
            }
            None => {
                segs = rest;
                segs.extend(wide);
            }
        }
    }

    // 1c. Centre-crossing bridges (running heads/titles too narrow
    //     for 1b's wide test but spanning the gutter, e.g. a centred
    //     "SECTION 2 · Immunology" header): their intervals merge the
    //     columns in the x-projection so no gutter exists at all.
    //     Remove the few segments crossing the page centre, detect
    //     the gutter in the remainder, and re-insert bridges
    //     band-by-band like 1b. The small-count guard keeps this off
    //     unbalanced layouts whose centre falls inside a column
    //     (many genuine segments cross it there).
    {
        let centre = pw / 2.0;
        let (crossers, rest): (Vec<Segment>, Vec<Segment>) = std::mem::take(&mut segs)
            .into_iter()
            .partition(|s| s.left < centre && s.right > centre);
        let small_crossing =
            !crossers.is_empty() && crossers.len() * 8 <= total.max(8) && rest.len() >= 2;
        let gutter = if small_crossing {
            let rest_gaps = gaps(rest.iter().map(|s| (s.left, s.right)).collect());
            widest(&rest_gaps)
                .filter(|&&(gl, gr)| gutter_ok(&rest, gl, gr))
                .copied()
                .filter(|&(gl, gr)| crossers.iter().any(|s| s.left < gr && s.right > gl))
        } else {
            None
        };
        match gutter {
            Some((gl, gr)) => {
                let (mut bridges, others): (Vec<Segment>, Vec<Segment>) = crossers
                    .into_iter()
                    .partition(|s| s.left < gr && s.right > gl);
                bridges.sort_by(|a, b| b.center_y().partial_cmp(&a.center_y()).unwrap());
                let mut pool: Vec<Segment> = rest;
                pool.extend(others);
                let mut out: Vec<Segment> = Vec::new();
                for bridge in bridges {
                    let cy = bridge.center_y();
                    let (above, remaining): (Vec<Segment>, Vec<Segment>) =
                        pool.into_iter().partition(|s| s.center_y() > cy);
                    pool = remaining;
                    out.extend(order_segments(above, pw, median_h));
                    out.push(bridge);
                }
                out.extend(order_segments(pool, pw, median_h));
                return out;
            }
            None => {
                segs = rest;
                segs.extend(crossers);
            }
        }
    }

    // 2. Vertical gutter: widest x-gap in the central page area with
    //    substantial segments on both sides.
    let x_gaps = gaps(segs.iter().map(|s| (s.left, s.right)).collect());
    if let Some(&(gl, gr)) = widest(&x_gaps).filter(|&&(gl, gr)| gutter_ok(&segs, gl, gr)) {
        let mid = (gl + gr) / 2.0;
        let (mut left, mut right) = (Vec::new(), Vec::new());
        for s in segs {
            if s.center_x() < mid {
                left.push(s);
            } else {
                right.push(s);
            }
        }
        let mut out = order_segments(left, pw, median_h);
        out.extend(order_segments(right, pw, median_h));
        return out;
    }

    // 3. Any remaining wide y-gap (spanning subheadings and the like).
    if let Some(&(lo, hi)) =
        widest(&y_gaps).filter(|&&(lo, hi)| hi - lo >= (median_h * 1.6).max(10.0))
    {
        let mid = (lo + hi) / 2.0;
        let above_count = segs.iter().filter(|s| s.center_y() > mid).count();
        if above_count > 0 && above_count < total {
            let (mut above, mut below) = (Vec::new(), Vec::new());
            for s in segs {
                if s.center_y() > mid {
                    above.push(s);
                } else {
                    below.push(s);
                }
            }
            let mut out = order_segments(above, pw, median_h);
            out.extend(order_segments(below, pw, median_h));
            return out;
        }
    }

    // Leaf: top-to-bottom, left-to-right.
    segs.sort_by(|a, b| {
        b.center_y()
            .partial_cmp(&a.center_y())
            .unwrap()
            .then(a.left.partial_cmp(&b.left).unwrap())
    });
    segs
}

pub(super) fn line_from(
    pw: f32,
    ph: f32,
    top: f32,
    bottom: f32,
    left: f32,
    right: f32,
    text: String,
) -> TextLine {
    TextLine {
        rect: NormalizedRect {
            x: (left / pw).clamp(0.0, 1.0),
            y: ((ph - top) / ph).clamp(0.0, 1.0),
            width: ((right - left) / pw).clamp(0.0, 1.0),
            height: ((top - bottom) / ph).clamp(0.0, 1.0),
        },
        text,
        chars: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn glyphs(text: &str, top: f32, left: f32) -> Vec<CharBox> {
        text.chars()
            .enumerate()
            .map(|(i, c)| CharBox {
                top,
                bottom: top - 10.0,
                left: left + i as f32 * 6.0,
                right: left + (i as f32 + 1.0) * 6.0,
                tight_left: left + i as f32 * 6.0,
                tight_right: left + (i as f32 + 1.0) * 6.0,
                ch: c,
            })
            .collect()
    }

    fn texts(lines: &[TextLine]) -> Vec<&str> {
        lines.iter().map(|l| l.text.as_str()).collect()
    }

    #[test]
    fn tightened_x_range_prefers_valid_tight_extent() {
        // Narrower finite tight range wins.
        assert_eq!(
            tightened_x_range(10.0, 20.0, Some((12.0, 18.0))),
            (12.0, 18.0)
        );
        // Equal width tight range wins (same extents).
        assert_eq!(
            tightened_x_range(10.0, 20.0, Some((10.0, 20.0))),
            (10.0, 20.0)
        );
    }

    #[test]
    fn tightened_x_range_falls_back_to_loose() {
        // Missing, wider-than-loose, degenerate, and non-finite tight
        // ranges all keep the loose extent (spaces often report
        // zero-width tight boxes in PDFium).
        assert_eq!(tightened_x_range(10.0, 20.0, None), (10.0, 20.0));
        assert_eq!(
            tightened_x_range(10.0, 20.0, Some((9.0, 21.0))),
            (10.0, 20.0)
        );
        assert_eq!(
            tightened_x_range(10.0, 20.0, Some((15.0, 15.0))),
            (10.0, 20.0)
        );
        assert_eq!(
            tightened_x_range(10.0, 20.0, Some((18.0, 12.0))),
            (10.0, 20.0)
        );
        assert_eq!(
            tightened_x_range(10.0, 20.0, Some((f32::NAN, 18.0))),
            (10.0, 20.0)
        );
        assert_eq!(
            tightened_x_range(10.0, 20.0, Some((12.0, f32::INFINITY))),
            (10.0, 20.0)
        );
    }

    #[test]
    fn layout_chars_concatenate_to_line_text() {
        // Char geometry must stay parallel to line text (selection
        // hit-testing indexes chars directly), incl. synthesized spaces.
        let mut chars = glyphs("HELLO", 700.0, 60.0);
        chars.extend(glyphs("WORLD", 700.0, 60.0 + 6.0 * 6.0));
        let lines = layout_text_lines(chars, 700.0, 800.0);
        assert_eq!(texts(&lines), ["HELLO WORLD"]);
        let joined: String = lines[0].chars.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(joined, "HELLO WORLD");
        assert_eq!(lines[0].chars.len(), 11);
        // Space char spans the word gap.
        let space = &lines[0].chars[5];
        assert_eq!(space.text, " ");
        assert!(space.rect.width > 0.0);
    }

    #[test]
    fn two_columns_read_column_by_column() {
        // Rows interleave the columns (same tops); input order is shuffled
        // like a real content stream. Output must be all of the left
        // column, then all of the right — never merged across the gutter.
        let mut chars = Vec::new();
        for (i, top) in [700.0, 680.0, 660.0].iter().enumerate() {
            chars.extend(glyphs(&format!("R{}", i + 1), *top, 320.0));
            chars.extend(glyphs(&format!("L{}", i + 1), *top, 60.0));
        }
        let lines = layout_text_lines(chars, 612.0, 792.0);
        assert_eq!(texts(&lines), ["L1", "L2", "L3", "R1", "R2", "R3"]);
    }

    #[test]
    fn narrow_gutter_still_splits_columns() {
        // Tight textbook gutter: the x-projection gap is only 9pt
        // (one right-column segment starts closer than the rest),
        // below the old absolute threshold — ordering must still be
        // column-major, not row-major interleaving.
        let mut chars = Vec::new();
        chars.extend(glyphs("CR", 720.0, 81.0));
        for (i, top) in [700.0, 680.0, 660.0].iter().enumerate() {
            chars.extend(glyphs(&format!("R{}", i + 1), *top, 84.0));
            chars.extend(glyphs(&format!("L{}", i + 1), *top, 60.0));
        }
        let lines = layout_text_lines(chars, 612.0, 792.0);
        assert_eq!(texts(&lines), ["L1", "L2", "L3", "CR", "R1", "R2", "R3"]);
    }

    #[test]
    fn header_bridging_gutter_orders_column_major() {
        // A centred running head spans the gutter (and page centre),
        // merging the x-projection into one interval; columns must
        // still come out column-major after the head.
        let head = "RUNNINGHEADXXXXXX"; // 17 chars * 6pt = [10,112]
        let mut chars = glyphs(head, 720.0, 10.0);
        for (i, top) in [700.0, 680.0, 660.0].iter().enumerate() {
            chars.extend(glyphs(&format!("R{}", i + 1), *top, 34.0));
            chars.extend(glyphs(&format!("L{}", i + 1), *top, 10.0));
        }
        let lines = layout_text_lines(chars, 200.0, 792.0);
        assert_eq!(texts(&lines), [head, "L1", "L2", "L3", "R1", "R2", "R3"]);
    }

    #[test]
    fn localized_right_segments_do_not_form_column() {
        // Two short segments at the top-right (running head/page
        // number) must not become a "column" that reorders after
        // the body; coverage along the side is too small.
        let mut chars = Vec::new();
        chars.extend(glyphs("PG", 720.0, 500.0));
        chars.extend(glyphs("RH", 700.0, 480.0));
        for (i, top) in [680.0, 660.0, 640.0, 620.0].iter().enumerate() {
            chars.extend(glyphs(&format!("B{}", i + 1), *top, 60.0));
        }
        let lines = layout_text_lines(chars, 612.0, 792.0);
        assert_eq!(texts(&lines), ["PG", "RH", "B1", "B2", "B3", "B4"]);
    }

    #[test]
    fn spanning_title_and_footer_wrap_columns() {
        let mut chars = Vec::new();
        chars.extend(glyphs("FULL WIDTH TITLE", 760.0, 80.0));
        for (i, top) in [700.0, 680.0].iter().enumerate() {
            chars.extend(glyphs(&format!("L{}", i + 1), *top, 60.0));
            chars.extend(glyphs(&format!("R{}", i + 1), *top, 320.0));
        }
        chars.extend(glyphs("PAGE FOOTER", 40.0, 80.0));
        let lines = layout_text_lines(chars, 612.0, 792.0);
        assert_eq!(
            texts(&lines),
            ["FULL WIDTH TITLE", "L1", "L2", "R1", "R2", "PAGE FOOTER"]
        );
    }

    #[test]
    fn close_spanning_title_does_not_interleave_columns() {
        // A full-width title closer than a peel-gap to the columns
        // bridges the gutter in the all-segments x-projection; the
        // split must still be found (in non-wide segments) so columns
        // stay independent instead of interleaving row-by-row.
        let title = "FULL WIDTH TITLE ".repeat(4); // 408pt wide, spans gutter
        let mut chars = glyphs(&title, 722.0, 80.0);
        for (i, top) in [700.0, 680.0, 660.0].iter().enumerate() {
            chars.extend(glyphs(&format!("R{}", i + 1), *top, 320.0));
            chars.extend(glyphs(&format!("L{}", i + 1), *top, 60.0));
        }
        let lines = layout_text_lines(chars, 612.0, 792.0);
        assert_eq!(
            texts(&lines),
            [title.as_str(), "L1", "L2", "L3", "R1", "R2", "R3"]
        );
    }

    #[test]
    fn rotate_segment_quarter_turns() {
        // Crop frame 612x792; a box near the top-left of the unrotated
        // page (left=72, right=200, bottom=700, top=714).
        let base = Segment {
            left: 72.0,
            right: 200.0,
            bottom: 700.0,
            top: 714.0,
            text: String::new(),
            chars: Vec::new(),
        };
        let mut s = Segment { ..base.clone() };
        rotate_segment(&mut s, 1, 612.0, 792.0);
        // 90 CW: left'=bottom=700, right'=top=714, bottom'=612-200=412, top'=612-72=540.
        assert_eq!(
            (s.left, s.right, s.bottom, s.top),
            (700.0, 714.0, 412.0, 540.0)
        );
        assert_eq!(display_dims(612.0, 792.0, 1), (792.0, 612.0));

        let mut s = Segment { ..base.clone() };
        rotate_segment(&mut s, 2, 612.0, 792.0);
        assert_eq!(
            (s.left, s.right, s.bottom, s.top),
            (412.0, 540.0, 78.0, 92.0)
        );

        let mut s = base;
        rotate_segment(&mut s, 3, 612.0, 792.0);
        assert_eq!(
            (s.left, s.right, s.bottom, s.top),
            (78.0, 92.0, 72.0, 200.0)
        );
        assert_eq!(display_dims(612.0, 792.0, 0), (612.0, 792.0));
    }

    #[test]
    fn single_column_lines_stay_intact_and_ordered() {
        // Word gaps without space glyphs get a space inserted, but
        // justified gaps must not split the line.
        let mut chars = glyphs("AA", 700.0, 60.0);
        chars.extend(glyphs("BB", 700.0, 60.0 + 14.0)); // 2pt gap after AA(12 wide)+... left edge 74, AA right 72 → gap 2... widen below
        let lines = layout_text_lines(chars, 612.0, 792.0);
        // Gap 2 <= 2.8 (0.28*10) → no space inserted, single segment.
        assert_eq!(texts(&lines), ["AABB"]);

        let mut chars = glyphs("AA", 700.0, 60.0);
        chars.extend(glyphs("BB", 700.0, 60.0 + 16.0)); // gap 4 → space, no split
        chars.extend(glyphs("CC", 680.0, 60.0));
        let lines = layout_text_lines(chars, 612.0, 792.0);
        assert_eq!(texts(&lines), ["AA BB", "CC"]);
    }
}
