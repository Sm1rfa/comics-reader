//! Page decoding, analysis and a background prefetch cache.

use crate::book::Comic;
use crate::geom::{Rect, Transform};
use crate::panels;
use crate::render::scale_region;
use image::RgbImage;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

#[derive(Clone, Copy)]
pub struct Params {
    pub screen_w: i32,
    pub screen_h: i32,
    pub crop_margins: bool,
    pub color_boost: bool,
}

pub struct PageData {
    /// The full decoded page (after colour adjustment).
    pub img: RgbImage,
    pub content: Rect,
    /// Panels in reading order, image coordinates.
    pub panels: Vec<Rect>,
    /// Completely empty page (some conversions insert these); skipped when turning pages.
    pub blank: bool,
    /// How the page maps onto the screen in whole-page view.
    pub fit: Transform,
    /// Pre-scaled whole-page image, drawn at (fit.dst_x, fit.dst_y).
    pub fit_img: RgbImage,
}

/// Make colours punchier for colour e-ink: saturation x1.45 and a gentle S-curve.
pub fn boost_colors(img: &mut RgbImage) {
    let mut curve = [0u8; 256];
    for (i, c) in curve.iter_mut().enumerate() {
        let x = i as f32 / 255.0;
        let s = x * x * (3.0 - 2.0 * x); // smoothstep
        *c = ((0.7 * x + 0.3 * s) * 255.0).round() as u8;
    }
    for px in img.as_mut().chunks_exact_mut(3) {
        let l = (px[0] as i32 * 77 + px[1] as i32 * 150 + px[2] as i32 * 29) >> 8;
        for k in 0..3 {
            let v = l + ((px[k] as i32 - l) * 29) / 20;
            px[k] = curve[v.clamp(0, 255) as usize];
        }
    }
}

pub fn process(mut img: RgbImage, p: &Params) -> PageData {
    if p.color_boost {
        boost_colors(&mut img);
    }
    let a = panels::analyze(&img);
    let full = Rect::new(0, 0, img.width() as i32, img.height() as i32);
    let content = if p.crop_margins && a.content.area() * 20 > full.area() { a.content } else { full };
    let fit = Transform::fit(&content, p.screen_w, p.screen_h);
    let dst = fit.rect_to_dst(&content);
    let fit_img = scale_region(&img, content, dst.w as u32, dst.h as u32);
    PageData { img, content, panels: a.panels, blank: a.blank, fit, fit_img }
}

struct Shared {
    done: HashMap<usize, Arc<PageData>>,
    errors: HashMap<usize, String>,
    wanted: VecDeque<usize>,
    quit: bool,
}

pub struct PageCache {
    shared: Arc<(Mutex<Shared>, Condvar)>,
    worker: Option<JoinHandle<()>>,
}

impl PageCache {
    pub fn new(mut comic: Comic, params: Params) -> PageCache {
        let shared = Arc::new((
            Mutex::new(Shared {
                done: HashMap::new(),
                errors: HashMap::new(),
                wanted: VecDeque::new(),
                quit: false,
            }),
            Condvar::new(),
        ));
        let sh = shared.clone();
        let worker = std::thread::spawn(move || loop {
            let idx = {
                let (lock, cv) = &*sh;
                let mut s = lock.lock().unwrap();
                loop {
                    if s.quit {
                        return;
                    }
                    if let Some(i) = s.wanted.pop_front() {
                        if !s.done.contains_key(&i) && !s.errors.contains_key(&i) {
                            break i;
                        }
                        continue;
                    }
                    s = cv.wait(s).unwrap();
                }
            };
            let result = comic.decode_page(idx).map(|img| process(img, &params));
            let (lock, cv) = &*sh;
            let mut s = lock.lock().unwrap();
            match result {
                Ok(d) => {
                    s.done.insert(idx, Arc::new(d));
                }
                Err(e) => {
                    s.errors.insert(idx, e);
                }
            }
            cv.notify_all();
        });
        PageCache { shared, worker: Some(worker) }
    }

    /// Get a page, waiting for the worker if it is not ready yet.
    pub fn get(&self, i: usize) -> Result<Arc<PageData>, String> {
        let (lock, cv) = &*self.shared;
        let mut s = lock.lock().unwrap();
        loop {
            if let Some(d) = s.done.get(&i) {
                return Ok(d.clone());
            }
            if let Some(e) = s.errors.get(&i) {
                return Err(e.clone());
            }
            if !s.wanted.contains(&i) {
                s.wanted.push_front(i);
                cv.notify_all();
            }
            s = cv.wait(s).unwrap();
        }
    }

    /// Queue pages for background decoding and forget pages outside `keep`.
    pub fn prefetch(&self, order: &[usize], keep: std::ops::Range<usize>) {
        let (lock, cv) = &*self.shared;
        let mut s = lock.lock().unwrap();
        s.done.retain(|k, _| keep.contains(k));
        s.wanted.clear();
        s.wanted.extend(order.iter().copied());
        cv.notify_all();
    }
}

impl Drop for PageCache {
    fn drop(&mut self) {
        {
            let (lock, cv) = &*self.shared;
            let mut s = lock.lock().unwrap();
            s.quit = true;
            s.wanted.clear();
            cv.notify_all();
        }
        // Don't block the UI waiting for a page decode to finish; the thread exits on its own.
        drop(self.worker.take());
    }
}
