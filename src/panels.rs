//! Comic panel detection.
//!
//! Works on a downscaled luminance copy of the page:
//! 1. estimate the paper colour,
//! 2. find the content bounding box (for margin cropping),
//! 3. find dark connected components that look like panel frames (bordered panels),
//! 4. if that fails, fall back to recursive gutter splitting (X–Y cut) for borderless art,
//! 5. sort the panels into reading order (rows top→bottom, panels left→right).

use crate::geom::Rect;
use image::RgbImage;

pub struct Analysis {
    pub content: Rect,
    pub panels: Vec<Rect>,
    /// Nothing printed on the page at all.
    pub blank: bool,
}

struct Small {
    w: usize,
    h: usize,
    /// darkest luminance in each block (keeps thin black frame lines visible)
    min: Vec<u8>,
}

fn luma(p: &[u8]) -> u8 {
    ((p[0] as u32 * 77 + p[1] as u32 * 150 + p[2] as u32 * 29) >> 8) as u8
}

/// Returns block minimum luma, block mean luma and block mean colourfulness (max-min channel).
fn downscale(img: &RgbImage, f: usize) -> (Small, Vec<u8>, Vec<u8>) {
    let (iw, ih) = (img.width() as usize, img.height() as usize);
    let (w, h) = (iw / f, ih / f);
    let mut min = vec![255u8; w * h];
    let mut sum = vec![0u32; w * h * 3];
    let raw = img.as_raw();
    for y in 0..h * f {
        let row = &raw[y * iw * 3..(y * iw + w * f) * 3];
        let sy = (y / f) * w;
        for x in 0..w * f {
            let px = &row[x * 3..x * 3 + 3];
            let l = luma(px);
            let i = sy + x / f;
            if l < min[i] {
                min[i] = l;
            }
            sum[i * 3] += px[0] as u32;
            sum[i * 3 + 1] += px[1] as u32;
            sum[i * 3 + 2] += px[2] as u32;
        }
    }
    let n = (f * f) as u32;
    let mut mean = Vec::with_capacity(w * h);
    let mut sat = Vec::with_capacity(w * h);
    for c in sum.chunks_exact(3) {
        let m = [(c[0] / n) as u8, (c[1] / n) as u8, (c[2] / n) as u8];
        mean.push(luma(&m));
        sat.push(m.iter().max().unwrap() - m.iter().min().unwrap());
    }
    (Small { w, h, min }, mean, sat)
}

pub fn analyze(img: &RgbImage) -> Analysis {
    let full = Rect::new(0, 0, img.width() as i32, img.height() as i32);
    let f = (img.width().max(img.height()) as usize).div_ceil(900).max(1);
    let (s, mean, sat) = downscale(img, f);
    if s.w < 20 || s.h < 20 {
        return Analysis { content: full, panels: vec![], blank: false };
    }

    // Paper colour = most common light value.
    let mut hist = [0u32; 256];
    for &m in &mean {
        hist[m as usize] += 1;
    }
    let bg = (128..256).max_by_key(|&i| hist[i]).unwrap_or(255) as i32;

    // Anything clearly darker than paper is "content".
    let content_t = (bg - 45).max(0) as u8;
    let content_mask: Vec<bool> = s.min.iter().map(|&m| m < content_t).collect();
    let Some(content_small) = bbox_dense(&content_mask, s.w, s.h) else {
        return Analysis { content: full, panels: vec![], blank: true };
    };

    // Paper = light and grey (the page background and the gutters between panels).
    let paper_t = (bg - 28).max(0) as u8;
    let paper: Vec<bool> = mean.iter().zip(&sat).map(|(&m, &c)| m >= paper_t && c < 40).collect();

    let flood = flood_panels(&paper, s.w, s.h, &content_small);
    let mut panels = flood.panels;
    // Crop neighbouring-page strips off the displayed page as well.
    let mut content_small = content_small;
    if flood.keep_from > content_small.x || flood.keep_to < content_small.right() {
        let x0 = content_small.x.max(flood.keep_from);
        let x1 = content_small.right().min(flood.keep_to);
        if x1 - x0 > content_small.w / 2 {
            content_small = Rect::new(x0, content_small.y, x1 - x0, content_small.h);
        }
    }
    if panels.len() < 2 {
        let mut cut = Vec::new();
        xy_cut(&content_mask, s.w, s.h, content_small, 0, &mut cut);
        let min_area = content_small.area() / 40;
        cut.retain(|r| r.area() >= min_area);
        panels = if cut.len() >= 2 { cut } else { vec![] };
    }
    // A single panel covering (almost) the whole page is not worth zooming into.
    if panels.len() == 1 && panels[0].area() * 10 >= content_small.area() * 7 {
        panels.clear();
    }
    // Panels covering little of the page means an illustrated text page (e.g. a diary with
    // doodles), not a comic page: show it whole instead of zooming into scraps.
    let covered: i64 = panels.iter().map(|p| p.area()).sum();
    if covered * 20 < content_small.area() * 9 {
        panels.clear();
    }

    let up = |r: &Rect, pad: i32| {
        Rect::new(r.x * f as i32, r.y * f as i32, r.w * f as i32, r.h * f as i32)
            .inflate(pad)
            .intersect(&full)
    };
    let pad = (f as i32) * 2;
    let mut panels: Vec<Rect> = panels.iter().map(|r| up(r, pad)).collect();
    reading_order(&mut panels);
    let content = up(&content_small, (img.width() as i32) / 60);
    Analysis { content, panels, blank: false }
}

/// Bounding box of set pixels, ignoring rows/columns with only stray specks.
fn bbox_dense(mask: &[bool], w: usize, h: usize) -> Option<Rect> {
    let mut rows = vec![0u32; h];
    let mut cols = vec![0u32; w];
    for y in 0..h {
        for x in 0..w {
            if mask[y * w + x] {
                rows[y] += 1;
                cols[x] += 1;
            }
        }
    }
    let t = 2;
    let y0 = rows.iter().position(|&c| c >= t)?;
    let y1 = rows.iter().rposition(|&c| c >= t)?;
    let x0 = cols.iter().position(|&c| c >= t)?;
    let x1 = cols.iter().rposition(|&c| c >= t)?;
    Some(Rect::new(x0 as i32, y0 as i32, (x1 - x0 + 1) as i32, (y1 - y0 + 1) as i32))
}

/// Flood-fill the paper from the page edges through the gutters. Every region the paper
/// cannot reach is artwork; each connected region becomes a panel. Because all artwork
/// ends up in some region, guided reading never skips part of the page.
struct Flood {
    panels: Vec<Rect>,
    /// Neighbouring-page strips found at the sides end here (small coords); crop them off.
    keep_from: i32,
    keep_to: i32,
}

fn flood_panels(paper: &[bool], w: usize, h: usize, content: &Rect) -> Flood {
    let mut reached = vec![false; w * h];
    let mut stack = Vec::new();
    // Seed from a thin band along the edges (not just the outermost pixels: some scans
    // have a dark line right at the image border).
    let band = (w.min(h) / 50).max(2);
    for y in 0..h {
        for x in 0..w {
            if x < band || y < band || x + band >= w || y + band >= h {
                stack.push(y * w + x);
            }
        }
    }
    let in_band = |i: usize| {
        let (x, y) = (i % w, i / w);
        x < band || y < band || x + band >= w || y + band >= h
    };
    while let Some(i) = stack.pop() {
        // Everything in the edge band counts as margin, even scan lines / dark borders.
        if reached[i] || !(paper[i] || in_band(i)) {
            continue;
        }
        reached[i] = true;
        let (x, y) = (i % w, i / w);
        if x > 0 {
            stack.push(i - 1);
        }
        if x + 1 < w {
            stack.push(i + 1);
        }
        if y > 0 {
            stack.push(i - w);
        }
        if y + 1 < h {
            stack.push(i + w);
        }
    }

    // Connected regions of everything else.
    let mut seen = reached;
    let mut regions: Vec<(Rect, usize)> = Vec::new();
    for start in 0..w * h {
        if seen[start] {
            continue;
        }
        seen[start] = true;
        stack.push(start);
        let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
        let mut count = 0usize;
        while let Some(i) = stack.pop() {
            count += 1;
            let (x, y) = (i % w, i / w);
            x0 = x0.min(x);
            x1 = x1.max(x);
            y0 = y0.min(y);
            y1 = y1.max(y);
            let mut visit = |j: usize| {
                if !seen[j] {
                    seen[j] = true;
                    stack.push(j);
                }
            };
            if x > 0 {
                visit(i - 1);
            }
            if x + 1 < w {
                visit(i + 1);
            }
            if y > 0 {
                visit(i - w);
            }
            if y + 1 < h {
                visit(i + w);
            }
        }
        regions.push((Rect::new(x0 as i32, y0 as i32, (x1 - x0 + 1) as i32, (y1 - y0 + 1) as i32), count));
    }

    // Ignore specks: page numbers, stray marks, tiny sound effects.
    let min_w = (content.w / 14).max(6);
    let min_h = (content.h / 30).max(6);
    let min_area = content.area() / 120;
    regions.retain(|(b, _)| b.w >= min_w && b.h >= min_h && b.area() >= min_area);

    // Scans of magazines often show a strip of the neighbouring page at the left or right
    // edge: narrow regions touching that edge. They are not panels of this page.
    let (mut keep_from, mut keep_to) = (0i32, w as i32);
    let edge = band as i32 + 2;
    let mut not_strip = |b: &Rect, tall: bool| {
        let narrow = b.w * 5 < w as i32 && (!tall || b.h * 8 > h as i32);
        if narrow && b.x <= edge {
            keep_from = keep_from.max(b.right());
            return false;
        }
        if narrow && b.right() >= w as i32 - edge {
            keep_to = keep_to.min(b.x);
            return false;
        }
        true
    };
    regions.retain(|(b, _)| not_strip(b, true));

    // Mostly-empty regions spanning other regions are frame lines, a page fold or a border
    // joined together, not a panel: drop them instead of swallowing the panels inside.
    let all: Vec<Rect> = regions.iter().map(|(b, _)| *b).collect();
    regions.retain(|(b, n)| {
        let sparse = (*n as i64) * 10 < b.area() * 3;
        let inside = all.iter().filter(|o| *o != b && o.intersect(b).area() * 10 >= o.area() * 8).count();
        !(sparse && inside >= 2)
    });
    let mut boxes: Vec<Rect> = regions.into_iter().map(|(b, _)| b).collect();

    // Merge regions whose boxes mostly overlap (e.g. L-shaped art around another region).
    loop {
        let mut merged = false;
        'outer: for i in 0..boxes.len() {
            for j in i + 1..boxes.len() {
                let (a, b) = (boxes[i], boxes[j]);
                if a.intersect(&b).area() * 2 >= a.area().min(b.area()) {
                    boxes[i] = a.union(&b);
                    boxes.remove(j);
                    merged = true;
                    break 'outer;
                }
            }
        }
        if !merged {
            break;
        }
    }
    // Oversized regions are usually neighbouring panels joined by art or a balloon crossing a
    // thin gutter: split them along rows/columns that are mostly (not entirely) paper.
    let big = content.area() * 3 / 10;
    let mut panels = Vec::new();
    for b in boxes {
        if b.area() > big {
            let mut parts = Vec::new();
            split_gutters(paper, w, b, 0, min_w, min_h, &mut parts);
            parts.retain(|r| r.w >= min_w && r.h >= min_h && r.area() >= min_area);
            // Mostly tiny pieces means we cut up lettering or one picture, not a row of panels.
            let small = parts.iter().filter(|r| r.area() * 30 < content.area()).count();
            if parts.len() >= 2 && small * 3 <= parts.len() {
                panels.extend(parts);
                continue;
            }
        }
        panels.push(b);
    }
    // Pieces of a neighbouring-page strip can reappear after splitting.
    panels.retain(|b| not_strip(b, false));
    Flood { panels, keep_from, keep_to }
}

/// Recursive cut along gutter lines that are at least 80% paper (tolerates balloons and art
/// crossing the gutter). Leaves are trimmed to their non-paper content.
fn split_gutters(paper: &[bool], w: usize, r: Rect, depth: u32, min_w: i32, min_h: i32, out: &mut Vec<Rect>) {
    if depth < 5 {
        for horizontal in [true, false] {
            let (len, span) = if horizontal { (r.h, r.w) } else { (r.w, r.h) };
            let is_gutter: Vec<bool> = (0..len)
                .map(|t| {
                    let n = (0..span)
                        .filter(|&u| {
                            let (x, y) = if horizontal { (r.x + u, r.y + t) } else { (r.x + t, r.y + u) };
                            paper[y as usize * w + x as usize]
                        })
                        .count() as i32;
                    n * 10 >= span * 8
                })
                .collect();
            // segments of content separated by gutter runs of 2+ lines
            let mut segs: Vec<(i32, i32)> = Vec::new();
            let mut t = 0;
            let mut seg_start: Option<i32> = None;
            while t < len {
                if is_gutter[t as usize] {
                    let run = t;
                    while t < len && is_gutter[t as usize] {
                        t += 1;
                    }
                    if t - run >= 2 {
                        if let Some(s0) = seg_start.take() {
                            segs.push((s0, run));
                        }
                    }
                } else {
                    seg_start.get_or_insert(t);
                    t += 1;
                }
            }
            if let Some(s0) = seg_start {
                segs.push((s0, len));
            }
            let min_len = if horizontal { min_h } else { min_w };
            segs.retain(|(a, b)| b - a >= min_len);
            if segs.len() >= 2 {
                for (a, b) in segs {
                    let sub = if horizontal {
                        Rect::new(r.x, r.y + a, r.w, b - a)
                    } else {
                        Rect::new(r.x + a, r.y, b - a, r.h)
                    };
                    split_gutters(paper, w, sub, depth + 1, min_w, min_h, out);
                }
                return;
            }
        }
    }
    let ink: Vec<bool> = paper.iter().map(|p| !p).collect();
    if let Some(t) = trim(&ink, w, r) {
        out.push(t);
    }
}

/// Recursive split along empty gutters, alternating horizontal and vertical cuts.
fn xy_cut(mask: &[bool], w: usize, h: usize, r: Rect, depth: u32, out: &mut Vec<Rect>) {
    let Some(r) = trim(mask, w, r) else { return };
    if depth > 6 {
        out.push(r);
        return;
    }
    let min_gap = 3;
    for horizontal in [true, false] {
        let len = if horizontal { r.h } else { r.w };
        let empty: Vec<bool> = (0..len)
            .map(|t| {
                if horizontal {
                    let y = (r.y + t) as usize;
                    (r.x..r.right()).all(|x| !mask[y * w + x as usize])
                } else {
                    let x = (r.x + t) as usize;
                    (r.y..r.bottom()).all(|y| !mask[y as usize * w + x])
                }
            })
            .collect();
        // segments separated by runs of >= min_gap empty lines
        let mut segs = Vec::new();
        let mut t = 0;
        let mut seg_start: Option<i32> = None;
        while t < len {
            if empty[t as usize] {
                let run_start = t;
                while t < len && empty[t as usize] {
                    t += 1;
                }
                if t - run_start >= min_gap || run_start == 0 || t == len {
                    if let Some(s) = seg_start.take() {
                        segs.push((s, run_start));
                    }
                }
            } else {
                if seg_start.is_none() {
                    seg_start = Some(t);
                }
                t += 1;
            }
        }
        if let Some(s) = seg_start {
            segs.push((s, len));
        }
        if segs.len() > 1 {
            for (a, b) in segs {
                let sub = if horizontal {
                    Rect::new(r.x, r.y + a, r.w, b - a)
                } else {
                    Rect::new(r.x + a, r.y, b - a, r.h)
                };
                xy_cut(mask, w, h, sub, depth + 1, out);
            }
            return;
        }
    }
    out.push(r);
}

fn trim(mask: &[bool], w: usize, r: Rect) -> Option<Rect> {
    let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, -1, -1);
    for y in r.y..r.bottom() {
        for x in r.x..r.right() {
            if mask[y as usize * w + x as usize] {
                x0 = x0.min(x);
                x1 = x1.max(x);
                y0 = y0.min(y);
                y1 = y1.max(y);
            }
        }
    }
    (x1 >= 0).then(|| Rect::new(x0, y0, x1 - x0 + 1, y1 - y0 + 1))
}

/// Western reading order: group panels into rows by vertical overlap, then left to right.
pub fn reading_order(panels: &mut Vec<Rect>) {
    panels.sort_by_key(|r| (r.y, r.x));
    let mut rows: Vec<(Rect, Vec<Rect>)> = Vec::new();
    for p in panels.drain(..) {
        let joined = rows.iter_mut().find(|(band, _)| {
            let ov = band.bottom().min(p.bottom()) - band.y.max(p.y);
            ov * 2 > p.h.min(band.h)
        });
        match joined {
            Some((band, items)) => {
                *band = band.union(&p);
                items.push(p);
            }
            None => rows.push((p, vec![p])),
        }
    }
    rows.sort_by_key(|(b, _)| b.y);
    for (_, mut items) in rows {
        items.sort_by_key(|r| r.x);
        panels.extend(items);
    }
}
