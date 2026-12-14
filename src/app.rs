//! Platform-independent application: library screen, reader with guided panel view, menu.
//!
//! Platforms feed `Input`s in and get back an `Output` telling them which part of
//! `App::frame()` to push to the screen and how (fast partial update or full flashing refresh).

use crate::book::{self, Comic};
use crate::geom::{Rect, Transform};
use crate::gesture::{Dir, Gesture};
use crate::i18n::{Lang, Tr};
use crate::pages::{boost_colors, PageCache, PageData, Params};
use crate::render::{scale_region, Frame, Rgb, Text, BLACK, GREY, LIGHT, WHITE};
use crate::store::{Settings, Store};
use image::RgbImage;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Next,
    Prev,
    Menu,
    Back,
    Home,
}

#[derive(Clone, Copy, Debug)]
pub enum Input {
    Gesture(Gesture),
    Key(Key),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Refresh {
    None,
    /// Fast, non-flashing update of a region.
    Partial(Rect),
    /// Full flashing refresh (clears e-ink ghosting).
    Full,
}

impl Refresh {
    /// Combine two pending refreshes into one that covers both.
    #[cfg_attr(target_arch = "arm", allow(dead_code))]
    pub fn merge(self, o: Refresh) -> Refresh {
        match (self, o) {
            (Refresh::Full, _) | (_, Refresh::Full) => Refresh::Full,
            (Refresh::None, x) | (x, Refresh::None) => x,
            (Refresh::Partial(a), Refresh::Partial(b)) => Refresh::Partial(a.union(&b)),
        }
    }
}

pub struct Output {
    pub refresh: Refresh,
    pub quit: bool,
}

impl Output {
    fn none() -> Output {
        Output { refresh: Refresh::None, quit: false }
    }
    fn partial(r: Rect) -> Output {
        Output { refresh: Refresh::Partial(r), quit: false }
    }
    fn full() -> Output {
        Output { refresh: Refresh::Full, quit: false }
    }
}

enum Action {
    Out(Output),
    Open(PathBuf),
    Library,
    Quit,
}

pub struct Ctx {
    pub frame: Frame,
    pub text: Text,
    pub store: Store,
    data_dir: PathBuf,
    turns: u32,
    /// Language of the device / OS, used when the setting is "auto".
    system_lang: Lang,
}

impl Ctx {
    fn lang(&self) -> Lang {
        Lang::from_code(&self.st().lang).unwrap_or(self.system_lang)
    }
    fn tr(&self) -> &'static Tr {
        Tr::get(self.lang())
    }
    fn w(&self) -> i32 {
        self.frame.w
    }
    fn h(&self) -> i32 {
        self.frame.h
    }
    fn st(&self) -> &Settings {
        &self.store.settings
    }
    fn params(&self) -> Params {
        Params {
            screen_w: self.w(),
            screen_h: self.h(),
            crop_margins: self.st().crop_margins,
            color_boost: self.st().color_boost,
        }
    }
    /// Refresh mode for a page turn: partial, with a full flash every N turns.
    fn page_turn(&mut self) -> Refresh {
        self.turns += 1;
        let n = self.st().flash_every;
        if n > 0 && self.turns >= n {
            self.turns = 0;
            Refresh::Full
        } else {
            Refresh::Partial(self.frame.rect())
        }
    }
    /// Scale UI sizes designed for a 1072 px wide screen.
    fn u(&self, v: i32) -> i32 {
        (v as f32 * self.w() as f32 / 1072.0).round() as i32
    }
    fn uf(&self, v: f32) -> f32 {
        v * self.w() as f32 / 1072.0
    }
    fn draw_text(&mut self, s: &str, x: i32, y: i32, px: f32, bold: bool, c: Rgb) -> i32 {
        self.text.draw(&mut self.frame, s, x, y, px, bold, c)
    }
    fn draw_centered(&mut self, s: &str, r: Rect, px: f32, bold: bool, c: Rgb) {
        self.text.draw_centered(&mut self.frame, s, r, px, bold, c)
    }
    fn button(&mut self, r: Rect, label: &str, on: bool) {
        let t = self.u(3).max(2);
        let px = self.uf(30.0);
        if on {
            self.frame.fill(r, BLACK);
            self.draw_centered(label, r, px, true, WHITE);
        } else {
            self.frame.fill(r, WHITE);
            self.frame.outline(r, t, BLACK);
            self.draw_centered(label, r, px, true, BLACK);
        }
    }
    fn message(&mut self, title: &str, body: &str) {
        let (w, h) = (self.w(), self.h());
        self.frame.fill(self.frame.rect(), WHITE);
        let px = self.uf(40.0);
        self.draw_centered(title, Rect::new(0, h / 3, w, self.u(80)), px, true, BLACK);
        let lines = self.text.wrap(body, self.uf(30.0), false, w - self.u(120), 8);
        for (i, l) in lines.iter().enumerate() {
            let r = Rect::new(0, h / 3 + self.u(100) + i as i32 * self.u(44), w, self.u(44));
            self.draw_centered(l, r, self.uf(30.0), false, GREY);
        }
    }
}

enum View {
    Library,
    Reader(Box<Reader>),
}

pub struct App {
    ctx: Ctx,
    view: View,
    library: Option<Library>,
    roots: Vec<PathBuf>,
}

impl App {
    pub fn new(w: i32, h: i32, roots: Vec<PathBuf>, data_dir: PathBuf, system_lang: Lang) -> App {
        let store = Store::load(&data_dir);
        App {
            ctx: Ctx { frame: Frame::new(w, h), text: Text::new(), store, data_dir, turns: 0, system_lang },
            view: View::Library,
            library: None,
            roots,
        }
    }

    pub fn frame(&self) -> &Frame {
        &self.ctx.frame
    }

    #[cfg_attr(not(target_arch = "arm"), allow(dead_code))]
    pub fn settings(&self) -> &Settings {
        &self.ctx.store.settings
    }

    /// First screen: open `book` if given, else resume the last book if `resume`, else the library.
    pub fn start(&mut self, book: Option<PathBuf>, resume: bool) -> Output {
        let book = book.or_else(|| {
            if !resume {
                return None;
            }
            let last = PathBuf::from(self.ctx.store.last_book.clone()?);
            last.exists().then_some(last)
        });
        match book {
            Some(p) => self.open_book(&p),
            None => self.show_library(),
        }
    }

    #[cfg_attr(not(target_arch = "arm"), allow(dead_code))]
    pub fn redraw(&mut self) -> Output {
        match &mut self.view {
            View::Library => {
                if let Some(l) = self.library.as_mut() {
                    l.draw(&mut self.ctx)
                }
            }
            View::Reader(r) => r.draw(&mut self.ctx),
        }
        Output::full()
    }

    pub fn handle(&mut self, input: Input) -> Output {
        let action = match &mut self.view {
            View::Library => match self.library.as_mut() {
                Some(l) => l.input(&mut self.ctx, input),
                None => Action::Library,
            },
            View::Reader(r) => r.input(&mut self.ctx, input),
        };
        match action {
            Action::Out(o) => o,
            Action::Open(p) => self.open_book(&p),
            Action::Library => self.show_library(),
            Action::Quit => {
                self.ctx.store.save();
                Output { refresh: Refresh::None, quit: true }
            }
        }
    }

    /// True if handling this input will probably take a while (platform may show an hourglass).
    #[cfg_attr(not(target_arch = "arm"), allow(dead_code))]
    pub fn busy_hint(&self, input: &Input) -> bool {
        matches!(self.view, View::Library) && matches!(input, Input::Gesture(Gesture::Tap(..)))
    }

    pub fn has_idle_work(&self) -> bool {
        matches!(self.view, View::Library) && self.library.as_ref().is_some_and(|l| !l.pending.is_empty())
    }

    /// Do one small piece of background work (e.g. render one cover thumbnail).
    pub fn idle(&mut self) -> Output {
        match (&self.view, self.library.as_mut()) {
            (View::Library, Some(l)) => l.idle(&mut self.ctx),
            _ => Output::none(),
        }
    }

    pub fn shutdown(&mut self) {
        self.ctx.store.save();
    }

    fn open_book(&mut self, p: &Path) -> Output {
        match Reader::open(p, &mut self.ctx) {
            Ok(mut r) => {
                r.draw(&mut self.ctx);
                self.view = View::Reader(Box::new(r));
                Output::full()
            }
            Err(e) => {
                let out = self.show_library();
                if let Some(l) = self.library.as_mut() {
                    l.note = Some(format!("{} {e}", self.ctx.tr().cannot_open));
                    l.draw(&mut self.ctx);
                }
                out
            }
        }
    }

    fn show_library(&mut self) -> Output {
        self.view = View::Library;
        let lib = self.library.get_or_insert_with(|| Library::new(&mut self.ctx, &self.roots));
        lib.note = None;
        lib.reveal_last(&self.ctx);
        lib.draw(&mut self.ctx);
        Output::full()
    }
}

// ───────────────────────────── Library ─────────────────────────────

struct Entry {
    path: PathBuf,
    name: String,
}

#[derive(Clone, Copy)]
enum LibButton {
    Book(usize),
    Prev,
    Next,
    Exit,
}

struct Library {
    entries: Vec<Entry>,
    page: usize,
    thumbs: HashMap<PathBuf, Option<RgbImage>>,
    /// entry indices on the current page that still need a thumbnail
    pending: Vec<usize>,
    buttons: Vec<(Rect, LibButton)>,
    note: Option<String>,
    roots_desc: String,
}

const COLS: usize = 3;
const ROWS: usize = 3;
const PER_PAGE: usize = COLS * ROWS;

impl Library {
    fn new(ctx: &mut Ctx, roots: &[PathBuf]) -> Library {
        let mut found = Vec::new();
        for r in roots {
            if r.is_file() {
                found.push(r.clone());
            } else {
                scan(r, 0, &mut ctx.store, &mut found);
            }
        }
        ctx.store.save();
        found.sort_by(|a, b| {
            let n = |p: &PathBuf| p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            book::natural_cmp(&n(a), &n(b))
        });
        found.dedup();
        let entries = found
            .into_iter()
            .map(|path| {
                let name = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                Entry { path, name }
            })
            .collect();
        let roots_desc = roots.iter().map(|r| r.display().to_string()).collect::<Vec<_>>().join(", ");
        let mut l = Library {
            entries,
            page: 0,
            thumbs: HashMap::new(),
            pending: Vec::new(),
            buttons: Vec::new(),
            note: None,
            roots_desc,
        };
        l.reveal_last(ctx);
        l
    }

    fn pages(&self) -> usize {
        self.entries.len().div_ceil(PER_PAGE).max(1)
    }

    /// Jump to the library page containing the last book read.
    fn reveal_last(&mut self, ctx: &Ctx) {
        if let Some(last) = &ctx.store.last_book {
            if let Some(i) = self.entries.iter().position(|e| e.path.to_string_lossy() == last.as_str()) {
                self.page = i / PER_PAGE;
            }
        }
        self.queue_thumbs();
    }

    fn queue_thumbs(&mut self) {
        let start = self.page * PER_PAGE;
        let end = (start + PER_PAGE).min(self.entries.len());
        self.pending = (start..end).filter(|i| !self.thumbs.contains_key(&self.entries[*i].path)).collect();
    }

    fn layout(ctx: &Ctx) -> (i32, i32, i32, i32) {
        let header = ctx.u(120);
        let footer = ctx.u(110);
        let cw = ctx.w() / COLS as i32;
        let ch = (ctx.h() - header - footer) / ROWS as i32;
        (header, footer, cw, ch)
    }

    fn cell(ctx: &Ctx, slot: usize) -> Rect {
        let (header, _, cw, ch) = Self::layout(ctx);
        Rect::new((slot % COLS) as i32 * cw, header + (slot / COLS) as i32 * ch, cw, ch)
    }

    fn cover_box(ctx: &Ctx, cell: Rect) -> Rect {
        let m = ctx.u(18);
        Rect::new(cell.x + m, cell.y + m, cell.w - 2 * m, cell.h - m - ctx.u(108))
    }

    fn draw(&mut self, ctx: &mut Ctx) {
        let (w, h) = (ctx.w(), ctx.h());
        let (header, footer, _, _) = Self::layout(ctx);
        self.buttons.clear();
        ctx.frame.fill(ctx.frame.rect(), WHITE);

        let title_px = ctx.uf(52.0);
        let tr = ctx.tr();
        ctx.draw_text(tr.comics, ctx.u(32), ctx.u(80), title_px, true, BLACK);
        let count = tr.books(self.entries.len());
        let cx = ctx.u(32) + ctx.text.width(tr.comics, title_px, true) + ctx.u(24);
        ctx.draw_text(&count, cx, ctx.u(80), ctx.uf(30.0), false, GREY);
        let exit = Rect::new(w - ctx.u(190), ctx.u(24), ctx.u(160), ctx.u(72));
        ctx.button(exit, tr.exit, false);
        self.buttons.push((exit, LibButton::Exit));
        ctx.frame.fill(Rect::new(0, header - ctx.u(6), w, ctx.u(3)), BLACK);

        if self.entries.is_empty() {
            let body = format!("{} {}", tr.put_files, self.roots_desc);
            ctx.message(tr.no_comics, &body);
            ctx.frame.fill(Rect::new(0, 0, w, header), WHITE);
            ctx.draw_text(tr.comics, ctx.u(32), ctx.u(80), title_px, true, BLACK);
            ctx.button(exit, tr.exit, false);
            return;
        }

        let start = self.page * PER_PAGE;
        for slot in 0..PER_PAGE {
            let i = start + slot;
            if i >= self.entries.len() {
                break;
            }
            let cell = Self::cell(ctx, slot);
            self.draw_cell(ctx, i, cell);
            self.buttons.push((cell, LibButton::Book(i)));
        }

        // footer
        let fy = h - footer;
        ctx.frame.fill(Rect::new(0, fy, w, ctx.u(3)), BLACK);
        let bw = ctx.u(220);
        let bh = ctx.u(76);
        let by = fy + (footer - bh) / 2;
        if self.page > 0 {
            let r = Rect::new(ctx.u(24), by, bw, bh);
            ctx.button(r, tr.prev, false);
            self.buttons.push((r, LibButton::Prev));
        }
        if self.page + 1 < self.pages() {
            let r = Rect::new(w - ctx.u(24) - bw, by, bw, bh);
            ctx.button(r, tr.next, false);
            self.buttons.push((r, LibButton::Next));
        }
        let label = match &self.note {
            Some(n) => n.clone(),
            None => tr.page_slash(self.page + 1, self.pages()),
        };
        let mid = Rect::new(bw + ctx.u(40), fy, w - 2 * (bw + ctx.u(40)), footer);
        ctx.draw_centered(&label, mid, ctx.uf(28.0), false, BLACK);
    }

    fn draw_cell(&self, ctx: &mut Ctx, i: usize, cell: Rect) {
        ctx.frame.fill(cell, WHITE);
        let e = &self.entries[i];
        let cb = Self::cover_box(ctx, cell);
        match self.thumbs.get(&e.path) {
            Some(Some(t)) => {
                let (tw, th) = (t.width() as i32, t.height() as i32);
                let x = cb.x + (cb.w - tw) / 2;
                let y = cb.y + (cb.h - th);
                ctx.frame.put_image(t, x, y);
                ctx.frame.outline(Rect::new(x, y, tw, th), 1, GREY);
            }
            other => {
                let bw = cb.h * 2 / 3;
                let r = Rect::new(cb.x + (cb.w - bw) / 2, cb.y, bw, cb.h);
                ctx.frame.fill(r, LIGHT);
                ctx.frame.outline(r, 1, GREY);
                let label = if other.is_some() { "?" } else { "…" };
                ctx.draw_centered(label, r, ctx.uf(48.0), true, GREY);
            }
        }
        let px = ctx.uf(26.0);
        let lines = ctx.text.wrap(&e.name, px, true, cell.w - ctx.u(24), 2);
        let mut y = cb.bottom() + ctx.u(34);
        for l in &lines {
            let lw = ctx.text.width(l, px, true);
            ctx.draw_text(l, cell.x + (cell.w - lw) / 2, y, px, true, BLACK);
            y += ctx.u(30);
        }
        let tr = ctx.tr();
        let prog = match ctx.store.progress(&e.path) {
            None => tr.new_book.to_string(),
            Some((p, t)) if t > 0 && p + 1 >= t => tr.finished.to_string(),
            Some((p, t)) => tr.page_of(p + 1, t),
        };
        let ppx = ctx.uf(23.0);
        let pw = ctx.text.width(&prog, ppx, false);
        let py = cb.bottom() + ctx.u(34) + ctx.u(30) * 2;
        ctx.draw_text(&prog, cell.x + (cell.w - pw) / 2, py, ppx, false, GREY);
    }

    fn idle(&mut self, ctx: &mut Ctx) -> Output {
        let Some(i) = (if self.pending.is_empty() { None } else { Some(self.pending.remove(0)) }) else {
            return Output::none();
        };
        let path = self.entries[i].path.clone();
        let cell = Self::cell(ctx, i % PER_PAGE);
        let cb = Self::cover_box(ctx, cell);
        let thumb = make_thumb(ctx, &path, cb.w as u32, cb.h as u32);
        self.thumbs.insert(path, thumb);
        self.draw_cell(ctx, i, cell);
        Output::partial(cell)
    }

    fn set_page(&mut self, ctx: &mut Ctx, page: usize) -> Action {
        if page == self.page || page >= self.pages() {
            return Action::Out(Output::none());
        }
        self.page = page;
        self.note = None;
        self.queue_thumbs();
        self.draw(ctx);
        Action::Out(Output::partial(ctx.frame.rect()))
    }

    fn input(&mut self, ctx: &mut Ctx, input: Input) -> Action {
        match input {
            Input::Gesture(Gesture::Tap(x, y)) => {
                let hit = self.buttons.iter().find(|(r, _)| r.contains(x, y)).map(|(_, b)| *b);
                match hit {
                    Some(LibButton::Book(i)) => Action::Open(self.entries[i].path.clone()),
                    Some(LibButton::Prev) => self.set_page(ctx, self.page.saturating_sub(1)),
                    Some(LibButton::Next) => self.set_page(ctx, self.page + 1),
                    Some(LibButton::Exit) => Action::Quit,
                    None => Action::Out(Output::none()),
                }
            }
            Input::Gesture(Gesture::Swipe(Dir::Left)) | Input::Key(Key::Next) => self.set_page(ctx, self.page + 1),
            Input::Gesture(Gesture::Swipe(Dir::Right)) | Input::Key(Key::Prev) => {
                self.set_page(ctx, self.page.saturating_sub(1))
            }
            Input::Key(Key::Back) | Input::Key(Key::Home) => Action::Quit,
            _ => Action::Out(Output::none()),
        }
    }
}

fn scan(dir: &Path, depth: u32, store: &mut Store, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            let skip = ["system", "applications", "$RECYCLE.BIN", "System Volume Information", "comics-reader-data"];
            if depth < 8 && !skip.contains(&name.as_str()) {
                scan(&p, depth + 1, store, out);
            }
        } else if book::is_candidate(&p) && store.is_comic(&p) {
            out.push(p);
        }
    }
}

fn fnv(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Load a cached cover thumbnail, or render one from the book's first page.
fn make_thumb(ctx: &Ctx, path: &Path, max_w: u32, max_h: u32) -> Option<RgbImage> {
    let meta = std::fs::metadata(path).ok()?;
    let mtime = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs());
    let key = format!(
        "{}|{}|{:?}|{max_w}x{max_h}|{}",
        path.to_string_lossy(),
        meta.len(),
        mtime,
        ctx.st().color_boost
    );
    let file = ctx.data_dir.join("thumbs").join(format!("{:016x}.png", fnv(&key)));
    if let Ok(img) = image::open(&file) {
        return Some(img.to_rgb8());
    }
    let mut comic = Comic::open(path).ok()?;
    let mut img = comic.decode_page(0).ok()?;
    if ctx.st().color_boost {
        boost_colors(&mut img);
    }
    let s = (max_w as f32 / img.width() as f32).min(max_h as f32 / img.height() as f32);
    let (tw, th) = ((img.width() as f32 * s) as u32, (img.height() as f32 * s) as u32);
    let full = Rect::new(0, 0, img.width() as i32, img.height() as i32);
    let t = scale_region(&img, full, tw, th);
    let _ = std::fs::create_dir_all(file.parent()?);
    let _ = t.save(&file);
    Some(t)
}

// ───────────────────────────── Reader ─────────────────────────────

#[derive(Clone, Copy)]
enum MenuButton {
    Jump(i64),
    Seek,
    Zoom,
    PageFirst,
    Dim,
    Boost,
    Crop,
    Flash,
    Library,
    Refresh,
    Language,
    Close,
}

struct Reader {
    path: PathBuf,
    title: String,
    count: usize,
    cache: PageCache,
    page: usize,
    /// Some(k) = zoomed into panel k of the current page
    panel: Option<usize>,
    /// Guided reading: next/prev step through panels instead of pages.
    guided: bool,
    menu_open: bool,
    menu_top: i32,
    buttons: Vec<(Rect, MenuButton)>,
    seek_bar: Rect,
}

impl Reader {
    fn open(path: &Path, ctx: &mut Ctx) -> Result<Reader, String> {
        let comic = Comic::open(path)?;
        let count = comic.page_count();
        let page = ctx.store.progress(path).map(|(p, _)| p).unwrap_or(0).min(count - 1);
        let title = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let r = Reader {
            path: path.to_path_buf(),
            title,
            count,
            cache: PageCache::new(comic, ctx.params()),
            page,
            panel: None,
            guided: ctx.st().panel_zoom,
            menu_open: false,
            menu_top: ctx.h(),
            buttons: Vec::new(),
            seek_bar: Rect::default(),
        };
        ctx.store.set_progress(path, page, count);
        r.prefetch();
        Ok(r)
    }

    fn rebuild_cache(&mut self, ctx: &Ctx) {
        if let Ok(c) = Comic::open(&self.path) {
            self.cache = PageCache::new(c, ctx.params());
            self.prefetch();
        }
    }

    fn prefetch(&self) {
        let p = self.page;
        let order: Vec<usize> = [p, p + 1, p + 2, p.wrapping_sub(1)].into_iter().filter(|&i| i < self.count).collect();
        self.cache.prefetch(&order, p.saturating_sub(2)..p + 4);
    }

    fn data(&self) -> Result<Arc<PageData>, String> {
        self.cache.get(self.page)
    }

    fn panel_count(&self, page: usize) -> usize {
        self.cache.get(page).map(|d| d.panels.len()).unwrap_or(0)
    }

    fn draw(&mut self, ctx: &mut Ctx) {
        match self.data() {
            Err(e) => ctx.message(&format!("{} {}", ctx.tr().cannot_show, self.page + 1), &e),
            Ok(d) => {
                let panel = self.panel.and_then(|k| d.panels.get(k).copied());
                match panel {
                    None => {
                        ctx.frame.fill(ctx.frame.rect(), WHITE);
                        let dst = d.fit.rect_to_dst(&d.content);
                        ctx.frame.put_image(&d.fit_img, dst.x, dst.y);
                    }
                    Some(p) => {
                        let (iw, ih) = (d.img.width() as i32, d.img.height() as i32);
                        let pad = iw / 80;
                        let t = Transform::zoom_to(&p.inflate(pad), iw, ih, ctx.w(), ctx.h(), ctx.st().max_zoom);
                        ctx.frame.draw_view(&d.img, &t);
                        if ctx.st().dim_outside {
                            ctx.frame.wash_outside(t.rect_to_dst(&p), WHITE, 165);
                        }
                    }
                }
            }
        }
        if self.menu_open {
            self.draw_menu(ctx);
        }
    }

    fn go(&mut self, ctx: &mut Ctx, page: usize, panel: Option<usize>) -> Action {
        let changed = page != self.page;
        if !changed && panel == self.panel {
            return Action::Out(Output::none());
        }
        self.page = page;
        self.panel = panel;
        if changed {
            ctx.store.set_progress(&self.path, page, self.count);
            self.prefetch();
        }
        self.draw(ctx);
        let refresh = if changed { ctx.page_turn() } else { Refresh::Partial(ctx.frame.rect()) };
        Action::Out(Output { refresh, quit: false })
    }

    fn is_blank(&self, p: usize) -> bool {
        self.cache.get(p).map(|d| d.blank).unwrap_or(false)
    }

    /// Page `delta` pages away, not counting blank pages. Stays put if there is none.
    fn step(&self, delta: i64) -> usize {
        let dir = delta.signum();
        let mut p = self.page as i64;
        let mut left = delta.abs();
        let mut best = self.page;
        while left > 0 {
            p += dir;
            if p < 0 || p >= self.count as i64 {
                break;
            }
            if !self.is_blank(p as usize) {
                best = p as usize;
                left -= 1;
            }
        }
        best
    }

    fn turn(&mut self, ctx: &mut Ctx, delta: i64) -> Action {
        let p = self.step(delta);
        self.go(ctx, p, None)
    }

    fn next(&mut self, ctx: &mut Ctx) -> Action {
        let n = self.panel_count(self.page);
        let st = ctx.st().clone();
        match self.panel {
            Some(k) if k + 1 < n => self.go(ctx, self.page, Some(k + 1)),
            Some(_) => {
                let p = self.step(1);
                if p == self.page {
                    return self.go(ctx, self.page, None);
                }
                if st.page_first {
                    self.go(ctx, p, None)
                } else {
                    let first = (self.panel_count(p) > 0).then_some(0);
                    self.go(ctx, p, first)
                }
            }
            None if self.guided && st.panel_zoom && n > 0 => self.go(ctx, self.page, Some(0)),
            None => self.turn(ctx, 1),
        }
    }

    fn prev(&mut self, ctx: &mut Ctx) -> Action {
        let st = ctx.st().clone();
        let back_guided = |r: &mut Reader, ctx: &mut Ctx| {
            let p = r.step(-1);
            if p == r.page {
                return r.go(ctx, p, None);
            }
            let n = r.panel_count(p);
            r.go(ctx, p, n.checked_sub(1))
        };
        match self.panel {
            Some(k) if k > 0 => self.go(ctx, self.page, Some(k - 1)),
            Some(_) if st.page_first => self.go(ctx, self.page, None),
            Some(_) => back_guided(self, ctx),
            None if self.guided && st.panel_zoom => back_guided(self, ctx),
            None => self.turn(ctx, -1),
        }
    }

    fn whole_page(&mut self, ctx: &mut Ctx) -> Action {
        self.guided = false;
        self.go(ctx, self.page, None)
    }

    fn input(&mut self, ctx: &mut Ctx, input: Input) -> Action {
        if self.menu_open {
            return self.menu_input(ctx, input);
        }
        let w = ctx.w();
        let zoomed = self.panel.is_some();
        match input {
            Input::Gesture(Gesture::Tap(x, y)) => {
                if zoomed {
                    return if x < w / 3 { self.prev(ctx) } else { self.next(ctx) };
                }
                // Tap = zoom into the panel under the finger, or the nearest one (gutter taps).
                if ctx.st().panel_zoom {
                    if let Ok(d) = self.data() {
                        let dist = |p: &Rect| {
                            let r = d.fit.rect_to_dst(p);
                            let dx = (r.x - x).max(x - r.right()).max(0) as i64;
                            let dy = (r.y - y).max(y - r.bottom()).max(0) as i64;
                            dx * dx + dy * dy
                        };
                        let near = (0..d.panels.len()).min_by_key(|&k| dist(&d.panels[k]));
                        let reach = ctx.u(120) as i64;
                        if let Some(k) = near.filter(|&k| dist(&d.panels[k]) <= reach * reach) {
                            self.guided = true;
                            return self.go(ctx, self.page, Some(k));
                        }
                    }
                }
                // Page without panels (or zoom off): left quarter = back, anything else = forward.
                if x < w / 4 { self.prev(ctx) } else { self.next(ctx) }
            }
            Input::Gesture(Gesture::LongPress(..)) => self.open_menu(ctx),
            Input::Gesture(Gesture::Swipe(Dir::Left)) => {
                if zoomed { self.next(ctx) } else { self.turn(ctx, 1) }
            }
            Input::Gesture(Gesture::Swipe(Dir::Right)) => {
                if zoomed { self.prev(ctx) } else { self.turn(ctx, -1) }
            }
            Input::Gesture(Gesture::Swipe(_)) => {
                if zoomed { self.whole_page(ctx) } else { self.open_menu(ctx) }
            }
            Input::Key(Key::Next) => self.next(ctx),
            Input::Key(Key::Prev) => self.prev(ctx),
            Input::Key(Key::Menu) => self.open_menu(ctx),
            Input::Key(Key::Back) => {
                if zoomed { self.whole_page(ctx) } else { Action::Library }
            }
            Input::Key(Key::Home) => Action::Quit,
        }
    }

    // ── menu ──

    fn open_menu(&mut self, ctx: &mut Ctx) -> Action {
        self.menu_open = true;
        self.draw(ctx);
        Action::Out(Output::partial(Rect::new(0, self.menu_top, ctx.w(), ctx.h() - self.menu_top)))
    }

    fn close_menu(&mut self, ctx: &mut Ctx) -> Action {
        self.menu_open = false;
        self.draw(ctx);
        Action::Out(Output::partial(ctx.frame.rect()))
    }

    fn draw_menu(&mut self, ctx: &mut Ctx) {
        let (w, h) = (ctx.w(), ctx.h());
        let k = ctx.w() as f32 / 1072.0;
        let u = move |v: i32| (v as f32 * k).round() as i32;
        let top = h - u(640);
        self.menu_top = top;
        self.buttons.clear();
        ctx.frame.fill(Rect::new(0, top, w, h - top), WHITE);
        ctx.frame.fill(Rect::new(0, top, w, u(4)), BLACK);

        let m = u(30);
        let tr = ctx.tr();
        let pos = tr.page_slash(self.page + 1, self.count);
        let ppx = ctx.uf(30.0);
        let pw = ctx.text.width(&pos, ppx, false);
        ctx.draw_text(&pos, w - m - pw, top + u(66), ppx, false, BLACK);
        let tpx = ctx.uf(36.0);
        let title = ctx.text.ellipsize(&self.title, tpx, true, w - 3 * m - pw);
        ctx.draw_text(&title, m, top + u(66), tpx, true, BLACK);

        // progress bar: tap to jump
        let bar = Rect::new(m, top + u(100), w - 2 * m, u(56));
        ctx.frame.fill(bar, WHITE);
        let filled = (bar.w as i64 * (self.page as i64 + 1) / self.count.max(1) as i64) as i32;
        ctx.frame.fill(Rect::new(bar.x, bar.y, filled, bar.h), GREY);
        ctx.frame.outline(bar, u(3).max(2), BLACK);
        self.seek_bar = bar;
        self.buttons.push((bar, MenuButton::Seek));

        let st = ctx.st().clone();
        let flash = if st.flash_every == 0 {
            tr.flash_never.to_string()
        } else {
            format!("{} {}", tr.flash_every, st.flash_every)
        };
        let rows: [Vec<(String, MenuButton, bool)>; 4] = [
            vec![
                ("−10".into(), MenuButton::Jump(-10), false),
                ("−1".into(), MenuButton::Jump(-1), false),
                ("+1".into(), MenuButton::Jump(1), false),
                ("+10".into(), MenuButton::Jump(10), false),
            ],
            vec![
                (tr.panel_zoom.into(), MenuButton::Zoom, st.panel_zoom),
                (tr.page_first.into(), MenuButton::PageFirst, st.page_first),
                (tr.fade.into(), MenuButton::Dim, st.dim_outside),
            ],
            vec![
                (tr.color_boost.into(), MenuButton::Boost, st.color_boost),
                (tr.crop.into(), MenuButton::Crop, st.crop_margins),
                (flash, MenuButton::Flash, false),
            ],
            vec![
                (tr.library.into(), MenuButton::Library, false),
                (tr.refresh.into(), MenuButton::Refresh, false),
                (tr.language.into(), MenuButton::Language, false),
                (tr.close.into(), MenuButton::Close, false),
            ],
        ];
        let gap = u(20);
        let bh = u(88);
        for (ri, row) in rows.iter().enumerate() {
            let y = top + u(184) + ri as i32 * (bh + gap);
            let n = row.len() as i32;
            let bw = (w - 2 * m - (n - 1) * gap) / n;
            for (ci, (label, b, on)) in row.iter().enumerate() {
                let r = Rect::new(m + ci as i32 * (bw + gap), y, bw, bh);
                ctx.button(r, label, *on);
                self.buttons.push((r, *b));
            }
        }
    }

    fn menu_input(&mut self, ctx: &mut Ctx, input: Input) -> Action {
        let (x, y) = match input {
            Input::Gesture(Gesture::Tap(x, y)) => (x, y),
            Input::Key(Key::Next) => return self.turn(ctx, 1),
            Input::Key(Key::Prev) => return self.turn(ctx, -1),
            Input::Key(Key::Home) => return Action::Quit,
            _ => return self.close_menu(ctx),
        };
        let Some(b) = self.buttons.iter().find(|(r, _)| r.contains(x, y)).map(|(_, b)| *b) else {
            return if y < self.menu_top { self.close_menu(ctx) } else { Action::Out(Output::none()) };
        };
        let sheet = Rect::new(0, self.menu_top, ctx.w(), ctx.h() - self.menu_top);
        let toggled = |r: &mut Reader, ctx: &mut Ctx| {
            ctx.store.save();
            r.draw(ctx);
            Action::Out(Output::partial(sheet))
        };
        match b {
            MenuButton::Jump(d) => self.turn(ctx, d),
            MenuButton::Seek => {
                let bar = self.seek_bar;
                let p = ((x - bar.x).clamp(0, bar.w - 1) as i64 * self.count as i64 / bar.w as i64) as usize;
                self.go(ctx, p.min(self.count - 1), None)
            }
            MenuButton::Zoom => {
                let st = &mut ctx.store.settings;
                st.panel_zoom = !st.panel_zoom;
                self.guided = st.panel_zoom;
                self.panel = None;
                ctx.store.save();
                self.draw(ctx);
                Action::Out(Output::partial(ctx.frame.rect()))
            }
            MenuButton::PageFirst => {
                ctx.store.settings.page_first = !ctx.store.settings.page_first;
                toggled(self, ctx)
            }
            MenuButton::Dim => {
                ctx.store.settings.dim_outside = !ctx.store.settings.dim_outside;
                self.draw(ctx);
                ctx.store.save();
                Action::Out(Output::partial(ctx.frame.rect()))
            }
            MenuButton::Flash => {
                let st = &mut ctx.store.settings;
                st.flash_every = match st.flash_every {
                    0 => 4,
                    1..=4 => 8,
                    5..=8 => 16,
                    _ => 0,
                };
                toggled(self, ctx)
            }
            MenuButton::Boost | MenuButton::Crop => {
                let st = &mut ctx.store.settings;
                if matches!(b, MenuButton::Boost) {
                    st.color_boost = !st.color_boost;
                } else {
                    st.crop_margins = !st.crop_margins;
                }
                ctx.store.save();
                self.rebuild_cache(ctx);
                self.draw(ctx);
                Action::Out(Output::full())
            }
            MenuButton::Library => {
                self.menu_open = false;
                Action::Library
            }
            MenuButton::Refresh => {
                self.menu_open = false;
                self.draw(ctx);
                Action::Out(Output::full())
            }
            MenuButton::Language => {
                let next = if ctx.lang() == Lang::Bg { Lang::En } else { Lang::Bg };
                ctx.store.settings.lang = next.code().to_string();
                toggled(self, ctx)
            }
            MenuButton::Close => self.close_menu(ctx),
        }
    }
}

