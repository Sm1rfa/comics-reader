//! Software rendering into an RGB frame buffer: images, rectangles and text.

use crate::geom::{Rect, Transform};
use ab_glyph::{point, Font, FontArc, PxScale, ScaleFont};
use image::RgbImage;

pub type Rgb = [u8; 3];
pub const WHITE: Rgb = [255, 255, 255];
pub const BLACK: Rgb = [0, 0, 0];
pub const GREY: Rgb = [110, 110, 110];
pub const LIGHT: Rgb = [225, 225, 225];

pub struct Frame {
    pub w: i32,
    pub h: i32,
    /// RGB, 3 bytes per pixel, rows of `w * 3` bytes
    pub buf: Vec<u8>,
}

impl Frame {
    pub fn new(w: i32, h: i32) -> Frame {
        Frame { w, h, buf: vec![255; (w * h * 3) as usize] }
    }
    pub fn rect(&self) -> Rect {
        Rect::new(0, 0, self.w, self.h)
    }

    pub fn fill(&mut self, r: Rect, c: Rgb) {
        let r = r.intersect(&self.rect());
        for y in r.y..r.bottom() {
            let row = &mut self.buf[((y * self.w + r.x) * 3) as usize..((y * self.w + r.right()) * 3) as usize];
            for px in row.chunks_exact_mut(3) {
                px.copy_from_slice(&c);
            }
        }
    }

    /// Blend a rectangle towards `c` by `alpha` (0..=255).
    pub fn wash(&mut self, r: Rect, c: Rgb, alpha: u32) {
        let r = r.intersect(&self.rect());
        for y in r.y..r.bottom() {
            let row = &mut self.buf[((y * self.w + r.x) * 3) as usize..((y * self.w + r.right()) * 3) as usize];
            for px in row.chunks_exact_mut(3) {
                for k in 0..3 {
                    px[k] = ((px[k] as u32 * (255 - alpha) + c[k] as u32 * alpha) / 255) as u8;
                }
            }
        }
    }

    /// Wash everything outside `keep`.
    pub fn wash_outside(&mut self, keep: Rect, c: Rgb, alpha: u32) {
        let k = keep.intersect(&self.rect());
        let (w, h) = (self.w, self.h);
        self.wash(Rect::new(0, 0, w, k.y), c, alpha);
        self.wash(Rect::new(0, k.bottom(), w, h - k.bottom()), c, alpha);
        self.wash(Rect::new(0, k.y, k.x, k.h), c, alpha);
        self.wash(Rect::new(k.right(), k.y, w - k.right(), k.h), c, alpha);
    }

    pub fn outline(&mut self, r: Rect, t: i32, c: Rgb) {
        self.fill(Rect::new(r.x, r.y, r.w, t), c);
        self.fill(Rect::new(r.x, r.bottom() - t, r.w, t), c);
        self.fill(Rect::new(r.x, r.y, t, r.h), c);
        self.fill(Rect::new(r.right() - t, r.y, t, r.h), c);
    }

    pub fn put_image(&mut self, img: &RgbImage, x: i32, y: i32) {
        let dst = Rect::new(x, y, img.width() as i32, img.height() as i32).intersect(&self.rect());
        if dst.is_empty() {
            return;
        }
        let iw = img.width() as i32;
        let raw = img.as_raw();
        for row in dst.y..dst.bottom() {
            let sy = row - y;
            let sx = dst.x - x;
            let src = &raw[((sy * iw + sx) * 3) as usize..((sy * iw + sx + dst.w) * 3) as usize];
            let d0 = ((row * self.w + dst.x) * 3) as usize;
            self.buf[d0..d0 + src.len()].copy_from_slice(src);
        }
    }

    /// Draw `img` through transform `t` covering the whole frame (white where there is no image).
    pub fn draw_view(&mut self, img: &RgbImage, t: &Transform) {
        self.fill(self.rect(), WHITE);
        let (sx0, sy0) = t.to_src(0.0, 0.0);
        let (sx1, sy1) = t.to_src(self.w as f32, self.h as f32);
        let x0 = sx0.max(0.0).floor() as i32;
        let y0 = sy0.max(0.0).floor() as i32;
        let x1 = (sx1.ceil() as i32).min(img.width() as i32);
        let y1 = (sy1.ceil() as i32).min(img.height() as i32);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let src = Rect::new(x0, y0, x1 - x0, y1 - y0);
        let dst = t.rect_to_dst(&src);
        if dst.w <= 0 || dst.h <= 0 {
            return;
        }
        let scaled = scale_region(img, src, dst.w as u32, dst.h as u32);
        self.put_image(&scaled, dst.x, dst.y);
    }
}

/// Resize an image region to an exact size: integer box pre-shrink for big reductions,
/// then fixed-point bilinear. Much faster than a general filter on a weak ARM CPU.
pub fn scale_region(img: &RgbImage, src: Rect, w: u32, h: u32) -> RgbImage {
    let (w, h) = (w.max(1), h.max(1));
    let src = src.intersect(&Rect::new(0, 0, img.width() as i32, img.height() as i32));
    let f = (src.w as u32 / w).min(src.h as u32 / h);
    if f >= 2 {
        let small = box_shrink(img, src, f);
        let r = Rect::new(0, 0, small.width() as i32, small.height() as i32);
        return scale_region(&small, r, w, h);
    }
    let (iw, sw, sh) = (img.width() as usize, src.w.max(1) as i64, src.h.max(1) as i64);
    let raw = img.as_raw();
    // 16.16 fixed-point sample positions (pixel centres)
    let pos = |d: u32, n: u32, s: i64, origin: i32| -> Vec<(usize, usize, u32)> {
        (0..n)
            .map(|i| {
                let p = ((2 * i as i64 + 1) * s * 65536 / (2 * n as i64) - 32768).clamp(0, (s - 1) * 65536);
                let i0 = (p >> 16) as usize;
                let i1 = (i0 + 1).min(s as usize - 1);
                let _ = d;
                (i0 + origin as usize, i1 + origin as usize, (p & 0xffff) as u32 >> 8)
            })
            .collect()
    };
    let xs = pos(0, w, sw, src.x);
    let ys = pos(1, h, sh, src.y);
    let mut out = vec![0u8; (w * h * 3) as usize];
    for (dy, &(y0, y1, fy)) in ys.iter().enumerate() {
        let r0 = &raw[y0 * iw * 3..(y0 + 1) * iw * 3];
        let r1 = &raw[y1 * iw * 3..(y1 + 1) * iw * 3];
        let orow = &mut out[dy * w as usize * 3..(dy + 1) * w as usize * 3];
        for (dx, &(x0, x1, fx)) in xs.iter().enumerate() {
            for k in 0..3 {
                let a = r0[x0 * 3 + k] as u32;
                let b = r0[x1 * 3 + k] as u32;
                let c = r1[x0 * 3 + k] as u32;
                let d = r1[x1 * 3 + k] as u32;
                let top = a * (256 - fx) + b * fx;
                let bot = c * (256 - fx) + d * fx;
                orow[dx * 3 + k] = ((top * (256 - fy) + bot * fy + 32768) >> 16) as u8;
            }
        }
    }
    RgbImage::from_raw(w, h, out).unwrap()
}

/// Average f×f blocks of a region.
fn box_shrink(img: &RgbImage, src: Rect, f: u32) -> RgbImage {
    let (w, h) = ((src.w as u32 / f).max(1), (src.h as u32 / f).max(1));
    let iw = img.width() as usize;
    let raw = img.as_raw();
    let mut acc = vec![0u32; w as usize * 3];
    let mut out = vec![0u8; (w * h * 3) as usize];
    let n = f * f;
    for oy in 0..h as usize {
        acc.fill(0);
        for sy in 0..f as usize {
            let y = src.y as usize + oy * f as usize + sy;
            let row = &raw[(y * iw + src.x as usize) * 3..(y * iw + src.x as usize + (w * f) as usize) * 3];
            for (x, px) in row.chunks_exact(3).enumerate() {
                let o = (x / f as usize) * 3;
                acc[o] += px[0] as u32;
                acc[o + 1] += px[1] as u32;
                acc[o + 2] += px[2] as u32;
            }
        }
        for (i, v) in acc.iter().enumerate() {
            out[oy * w as usize * 3 + i] = (v / n) as u8;
        }
    }
    RgbImage::from_raw(w, h, out).unwrap()
}

pub struct Text {
    regular: FontArc,
    bold: FontArc,
}

impl Text {
    pub fn new() -> Text {
        Text {
            regular: FontArc::try_from_slice(include_bytes!("../assets/FiraSans-Regular.ttf")).unwrap(),
            bold: FontArc::try_from_slice(include_bytes!("../assets/FiraSans-Bold.ttf")).unwrap(),
        }
    }

    fn font(&self, bold: bool) -> &FontArc {
        if bold { &self.bold } else { &self.regular }
    }

    pub fn width(&self, s: &str, px: f32, bold: bool) -> i32 {
        let f = self.font(bold).as_scaled(PxScale::from(px));
        let mut w = 0.0;
        let mut prev = None;
        for ch in s.chars() {
            let id = f.glyph_id(ch);
            if let Some(p) = prev {
                w += f.kern(p, id);
            }
            w += f.h_advance(id);
            prev = Some(id);
        }
        w.ceil() as i32
    }

    /// Draw text with its baseline at `y`. Returns the advance width.
    pub fn draw(&self, fr: &mut Frame, s: &str, x: i32, y: i32, px: f32, bold: bool, c: Rgb) -> i32 {
        let font = self.font(bold);
        let f = font.as_scaled(PxScale::from(px));
        let mut pen = x as f32;
        let mut prev = None;
        for ch in s.chars() {
            let id = f.glyph_id(ch);
            if let Some(p) = prev {
                pen += f.kern(p, id);
            }
            let g = id.with_scale_and_position(px, point(pen, y as f32));
            pen += f.h_advance(id);
            prev = Some(id);
            if let Some(o) = font.outline_glyph(g) {
                let b = o.px_bounds();
                o.draw(|gx, gy, cov| {
                    let (px_, py) = (b.min.x as i32 + gx as i32, b.min.y as i32 + gy as i32);
                    if px_ < 0 || py < 0 || px_ >= fr.w || py >= fr.h {
                        return;
                    }
                    let a = (cov.clamp(0.0, 1.0) * 255.0) as u32;
                    let i = ((py * fr.w + px_) * 3) as usize;
                    for k in 0..3 {
                        let d = fr.buf[i + k] as u32;
                        fr.buf[i + k] = ((d * (255 - a) + c[k] as u32 * a) / 255) as u8;
                    }
                });
            }
        }
        (pen - x as f32).ceil() as i32
    }

    /// Draw text centred in a box.
    pub fn draw_centered(&self, fr: &mut Frame, s: &str, r: Rect, px: f32, bold: bool, c: Rgb) {
        let s = self.ellipsize(s, px, bold, r.w - 8);
        let w = self.width(&s, px, bold);
        let baseline = r.y + (r.h as f32 / 2.0 + px * 0.35) as i32;
        self.draw(fr, &s, r.x + (r.w - w) / 2, baseline, px, bold, c);
    }

    pub fn ellipsize(&self, s: &str, px: f32, bold: bool, max_w: i32) -> String {
        if self.width(s, px, bold) <= max_w {
            return s.to_string();
        }
        let mut chars: Vec<char> = s.chars().collect();
        while !chars.is_empty() {
            chars.pop();
            let t: String = chars.iter().collect::<String>().trim_end().to_string() + "…";
            if self.width(&t, px, bold) <= max_w {
                return t;
            }
        }
        String::new()
    }

    /// Word-wrap into at most `max_lines` lines, ellipsizing the last one.
    pub fn wrap(&self, s: &str, px: f32, bold: bool, max_w: i32, max_lines: usize) -> Vec<String> {
        let mut lines: Vec<String> = Vec::new();
        let mut cur = String::new();
        let words: Vec<&str> = s.split_whitespace().collect();
        let mut i = 0;
        while i < words.len() {
            let trial = if cur.is_empty() { words[i].to_string() } else { format!("{cur} {}", words[i]) };
            if self.width(&trial, px, bold) <= max_w || cur.is_empty() {
                cur = trial;
                i += 1;
            } else {
                lines.push(std::mem::take(&mut cur));
                if lines.len() == max_lines - 1 {
                    let rest = words[i..].join(" ");
                    lines.push(self.ellipsize(&rest, px, bold, max_w));
                    return lines;
                }
            }
        }
        if !cur.is_empty() {
            lines.push(self.ellipsize(&cur, px, bold, max_w));
        }
        lines
    }
}
