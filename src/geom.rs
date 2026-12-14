//! Small geometry helpers: integer rectangles and a scale+translate transform.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Rect { x, y, w, h }
    }
    pub fn right(&self) -> i32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }
    pub fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }
    pub fn area(&self) -> i64 {
        self.w.max(0) as i64 * self.h.max(0) as i64
    }
    pub fn contains(&self, px: i32, py: i32) -> bool {
        px >= self.x && py >= self.y && px < self.right() && py < self.bottom()
    }
    pub fn intersect(&self, o: &Rect) -> Rect {
        let x = self.x.max(o.x);
        let y = self.y.max(o.y);
        let r = self.right().min(o.right());
        let b = self.bottom().min(o.bottom());
        Rect::new(x, y, (r - x).max(0), (b - y).max(0))
    }
    pub fn union(&self, o: &Rect) -> Rect {
        let x = self.x.min(o.x);
        let y = self.y.min(o.y);
        let r = self.right().max(o.right());
        let b = self.bottom().max(o.bottom());
        Rect::new(x, y, r - x, b - y)
    }
    pub fn inflate(&self, d: i32) -> Rect {
        Rect::new(self.x - d, self.y - d, self.w + 2 * d, self.h + 2 * d)
    }
}

/// Maps source-image coordinates to screen coordinates: dst = (src - src_origin) * scale + dst_origin.
#[derive(Clone, Copy, Debug)]
pub struct Transform {
    pub scale: f32,
    pub src_x: f32,
    pub src_y: f32,
    pub dst_x: f32,
    pub dst_y: f32,
}

impl Transform {
    pub fn to_dst(&self, x: f32, y: f32) -> (f32, f32) {
        (
            (x - self.src_x) * self.scale + self.dst_x,
            (y - self.src_y) * self.scale + self.dst_y,
        )
    }
    pub fn to_src(&self, x: f32, y: f32) -> (f32, f32) {
        (
            (x - self.dst_x) / self.scale + self.src_x,
            (y - self.dst_y) / self.scale + self.src_y,
        )
    }
    pub fn rect_to_dst(&self, r: &Rect) -> Rect {
        let (x0, y0) = self.to_dst(r.x as f32, r.y as f32);
        let (x1, y1) = self.to_dst(r.right() as f32, r.bottom() as f32);
        let (x0, y0) = (x0.round() as i32, y0.round() as i32);
        Rect::new(x0, y0, x1.round() as i32 - x0, y1.round() as i32 - y0)
    }

    /// Fit `src` entirely inside a `w`×`h` screen, centred.
    pub fn fit(src: &Rect, w: i32, h: i32) -> Transform {
        let s = (w as f32 / src.w.max(1) as f32).min(h as f32 / src.h.max(1) as f32);
        Transform {
            scale: s,
            src_x: src.x as f32,
            src_y: src.y as f32,
            dst_x: (w as f32 - src.w as f32 * s) / 2.0,
            dst_y: (h as f32 - src.h as f32 * s) / 2.0,
        }
    }

    /// Zoom onto `target` (fit to screen, capped at `max_scale` screen px per image px),
    /// filling the rest of the screen with the surrounding page where possible.
    pub fn zoom_to(target: &Rect, img_w: i32, img_h: i32, w: i32, h: i32, max_scale: f32) -> Transform {
        let s = (w as f32 / target.w.max(1) as f32)
            .min(h as f32 / target.h.max(1) as f32)
            .min(max_scale);
        let vw = w as f32 / s;
        let vh = h as f32 / s;
        let (cx, cy) = (target.x as f32 + target.w as f32 / 2.0, target.y as f32 + target.h as f32 / 2.0);
        let place = |c: f32, view: f32, size: f32| {
            if view >= size {
                (size - view) / 2.0
            } else {
                (c - view / 2.0).clamp(0.0, size - view)
            }
        };
        Transform {
            scale: s,
            src_x: place(cx, vw, img_w as f32),
            src_y: place(cy, vh, img_h as f32),
            dst_x: 0.0,
            dst_y: 0.0,
        }
    }
}
