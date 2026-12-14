//! Settings and reading progress, persisted in a small text file.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Settings {
    /// Tap a panel to zoom; tap through panels one by one.
    pub panel_zoom: bool,
    /// When guided reading reaches a new page, show the whole page first.
    pub page_first: bool,
    /// Fade the page around the zoomed panel.
    pub dim_outside: bool,
    /// Boost colour saturation (Kaleido colour screens look washed out otherwise).
    pub color_boost: bool,
    /// Crop white page margins so the art fills more of the screen.
    pub crop_margins: bool,
    /// Do a full (flashing) e-ink refresh every N page turns; 0 = never.
    pub flash_every: u32,
    /// Maximum zoom factor for small panels (screen pixels per image pixel).
    pub max_zoom: f32,
    /// Swap red/blue when sending pixels to the device (in case a firmware expects BGR).
    pub swap_rb: bool,
    /// Interface language: "auto" (follow the device), "en" or "bg".
    pub lang: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            panel_zoom: true,
            page_first: true,
            dim_outside: true,
            color_boost: true,
            crop_margins: true,
            flash_every: 8,
            max_zoom: 2.5,
            swap_rb: false,
            lang: "auto".to_string(),
        }
    }
}

pub struct Store {
    path: PathBuf,
    pub settings: Settings,
    /// book path -> (page, page count)
    progress: HashMap<String, (usize, usize)>,
    /// "path|size|mtime" -> is it a comic?
    probes: HashMap<String, bool>,
    pub last_book: Option<String>,
}

fn parse_bool(v: &str) -> bool {
    matches!(v, "1" | "true" | "yes" | "on")
}

impl Store {
    pub fn load(dir: &Path) -> Store {
        let path = dir.join("state.txt");
        let mut s = Store {
            path,
            settings: Settings::default(),
            progress: HashMap::new(),
            probes: HashMap::new(),
            last_book: None,
        };
        let Ok(text) = std::fs::read_to_string(&s.path) else { return s };
        for line in text.lines() {
            let mut parts = line.splitn(4, '\t');
            let kind = parts.next().unwrap_or("");
            match kind {
                "progress" => {
                    let page = parts.next().and_then(|v| v.parse().ok());
                    let total = parts.next().and_then(|v| v.parse().ok());
                    if let (Some(p), Some(t), Some(path)) = (page, total, parts.next()) {
                        s.progress.insert(path.to_string(), (p, t));
                    }
                }
                "probe" => {
                    if let (Some(v), Some(key)) = (parts.next(), parts.next()) {
                        s.probes.insert(key.to_string(), parse_bool(v));
                    }
                }
                "last" => s.last_book = parts.next().map(|v| v.to_string()),
                "set" => {
                    let (Some(k), Some(v)) = (parts.next(), parts.next()) else { continue };
                    let st = &mut s.settings;
                    match k {
                        "panel_zoom" => st.panel_zoom = parse_bool(v),
                        "page_first" => st.page_first = parse_bool(v),
                        "dim_outside" => st.dim_outside = parse_bool(v),
                        "color_boost" => st.color_boost = parse_bool(v),
                        "crop_margins" => st.crop_margins = parse_bool(v),
                        "swap_rb" => st.swap_rb = parse_bool(v),
                        "flash_every" => st.flash_every = v.parse().unwrap_or(st.flash_every),
                        "max_zoom" => st.max_zoom = v.parse().unwrap_or(st.max_zoom),
                        "lang" => st.lang = v.trim().to_string(),
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        s
    }

    pub fn save(&self) {
        let st = &self.settings;
        let b = |v: bool| if v { "1" } else { "0" };
        let mut out = String::from("# comics-reader state; settings may be edited by hand\n");
        for (k, v) in [
            ("panel_zoom", b(st.panel_zoom).to_string()),
            ("page_first", b(st.page_first).to_string()),
            ("dim_outside", b(st.dim_outside).to_string()),
            ("color_boost", b(st.color_boost).to_string()),
            ("crop_margins", b(st.crop_margins).to_string()),
            ("swap_rb", b(st.swap_rb).to_string()),
            ("flash_every", st.flash_every.to_string()),
            ("max_zoom", st.max_zoom.to_string()),
            ("lang", st.lang.clone()),
        ] {
            out += &format!("set\t{k}\t{v}\n");
        }
        if let Some(l) = &self.last_book {
            out += &format!("last\t{l}\n");
        }
        for (path, (p, t)) in &self.progress {
            out += &format!("progress\t{p}\t{t}\t{path}\n");
        }
        for (key, v) in &self.probes {
            out += &format!("probe\t{}\t{key}\n", b(*v));
        }
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let tmp = self.path.with_extension("tmp");
        if std::fs::write(&tmp, out).is_ok() {
            let _ = std::fs::rename(&tmp, &self.path);
        }
    }

    pub fn progress(&self, book: &Path) -> Option<(usize, usize)> {
        self.progress.get(&book.to_string_lossy().to_string()).copied()
    }

    pub fn set_progress(&mut self, book: &Path, page: usize, total: usize) {
        let key = book.to_string_lossy().to_string();
        self.progress.insert(key.clone(), (page, total));
        self.last_book = Some(key);
        self.save();
    }

    /// Cached "is this file a comic?" check (keyed by size + mtime so edits are noticed).
    pub fn is_comic(&mut self, path: &Path) -> bool {
        let meta = std::fs::metadata(path).ok();
        let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
        let mtime = meta
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let key = format!("{size}|{mtime}|{}", path.to_string_lossy());
        if let Some(v) = self.probes.get(&key) {
            return *v;
        }
        let v = crate::book::probe(path);
        self.probes.insert(key, v);
        v
    }
}
