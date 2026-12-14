//! Desktop simulator: shows the e-reader screen in a window. Mouse = finger.
//!
//! Usage: comics-reader [FOLDER|FILE]... [--size 1072x1448] [--scale 0.6] [--kaleido] [--lang en|bg]
//!        comics-reader --panels OUTDIR [--pages N] FILE...   (debug: dump detected panels)

use crate::app::{App, Input, Key, Refresh};
use crate::book::Comic;
use crate::gesture::Tracker;
use crate::i18n::Lang;
use crate::pages::{process, Params};
use crate::render::{Frame, Text};
use minifb::{KeyRepeat, MouseButton, MouseMode, ScaleMode, Window, WindowOptions};
use std::path::PathBuf;
use std::time::{Duration, Instant};

struct Args {
    paths: Vec<PathBuf>,
    w: i32,
    h: i32,
    scale: f32,
    kaleido: bool,
    panels_out: Option<PathBuf>,
    pages: usize,
    lang: Lang,
    shots: Option<PathBuf>,
}

fn parse_args() -> Args {
    let mut a = Args {
        paths: vec![],
        w: 1072,
        h: 1448,
        scale: 0.6,
        kaleido: false,
        panels_out: None,
        pages: 30,
        lang: Lang::En,
        shots: None,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--size" => {
                if let Some((w, h)) = it.next().and_then(|v| {
                    let (w, h) = v.split_once('x')?;
                    Some((w.parse().ok()?, h.parse().ok()?))
                }) {
                    a.w = w;
                    a.h = h;
                }
            }
            "--scale" => a.scale = it.next().and_then(|v| v.parse().ok()).unwrap_or(a.scale),
            "--kaleido" => a.kaleido = true,
            "--lang" => a.lang = it.next().and_then(|v| Lang::from_code(&v)).unwrap_or(a.lang),
            "--panels" => a.panels_out = it.next().map(PathBuf::from),
            "--shots" => a.shots = it.next().map(PathBuf::from),
            "--pages" => a.pages = it.next().and_then(|v| v.parse().ok()).unwrap_or(a.pages),
            "-h" | "--help" => {
                println!(
                    "comics-reader [FOLDER|FILE]... [--size WxH] [--scale F] [--kaleido] [--lang en|bg]\n\
                     comics-reader --panels OUTDIR [--pages N] FILE..."
                );
                std::process::exit(0);
            }
            _ => a.paths.push(PathBuf::from(arg)),
        }
    }
    a
}

fn data_dir() -> PathBuf {
    match std::env::var_os("LOCALAPPDATA") {
        Some(d) => PathBuf::from(d).join("comics-reader"),
        None => std::env::current_dir().unwrap_or_default().join("comics-reader-data"),
    }
}

pub fn run() {
    let args = parse_args();
    if let Some(out) = &args.panels_out {
        dump_panels(&args, out);
        return;
    }

    // A single file argument opens that book directly; its folder becomes the library.
    let (roots, open) = match args.paths.as_slice() {
        [] => (vec![std::env::current_dir().unwrap_or_default()], None),
        [one] if one.is_file() => (vec![one.parent().map(|p| p.to_path_buf()).unwrap_or_default()], Some(one.clone())),
        many => (many.to_vec(), None),
    };

    let (w, h) = (args.w, args.h);
    let mut app = App::new(w, h, roots, data_dir(), args.lang);
    if let Some(dir) = &args.shots {
        screenshots(&mut app, dir);
        return;
    }
    let ww = (w as f32 * args.scale) as usize;
    let wh = (h as f32 * args.scale) as usize;
    let opts = WindowOptions { resize: true, scale_mode: ScaleMode::Stretch, ..WindowOptions::default() };
    let mut win = Window::new("Comics Reader — PocketBook simulator", ww, wh, opts).expect("cannot open window");
    win.set_target_fps(60);

    let mut buf = vec![0u32; (w * h) as usize];
    let out = app.start(open, false);
    present(&mut win, &app, out.refresh, args.kaleido, &mut buf);

    let mut tracker = Tracker::new(w);
    let mut was_down = false;
    let mut was_right = false;
    let mut last_wheel = Instant::now();

    while win.is_open() {
        let mut inputs = Vec::new();
        let (cw, ch) = win.get_size();
        if let Some((mx, my)) = win.get_mouse_pos(MouseMode::Clamp) {
            let x = (mx * w as f32 / cw.max(1) as f32) as i32;
            let y = (my * h as f32 / ch.max(1) as f32) as i32;
            let down = win.get_mouse_down(MouseButton::Left);
            if down && !was_down {
                tracker.down(x, y);
            } else if down {
                tracker.moved(x, y);
            } else if was_down {
                if let Some(g) = tracker.up(x, y) {
                    inputs.push(Input::Gesture(g));
                }
            }
            was_down = down;
            let right = win.get_mouse_down(MouseButton::Right);
            if right && !was_right {
                inputs.push(Input::Key(Key::Menu));
            }
            was_right = right;
        }
        if let Some((_, dy)) = win.get_scroll_wheel() {
            if dy.abs() > 0.5 && last_wheel.elapsed() > Duration::from_millis(250) {
                last_wheel = Instant::now();
                inputs.push(Input::Key(if dy < 0.0 { Key::Next } else { Key::Prev }));
            }
        }
        for k in win.get_keys_pressed(KeyRepeat::Yes) {
            use minifb::Key as K;
            let key = match k {
                K::Right | K::PageDown | K::Space | K::Down => Some(Key::Next),
                K::Left | K::PageUp | K::Up | K::Backspace => Some(Key::Prev),
                K::M | K::Enter => Some(Key::Menu),
                K::Escape => Some(Key::Back),
                K::Q => Some(Key::Home),
                _ => None,
            };
            if let Some(key) = key {
                inputs.push(Input::Key(key));
            }
        }

        let mut refresh = Refresh::None;
        let mut quit = false;
        for i in inputs {
            let o = app.handle(i);
            refresh = refresh.merge(o.refresh);
            quit |= o.quit;
        }
        if !quit && app.has_idle_work() && !tracker.is_down() {
            refresh = refresh.merge(app.idle().refresh);
        }
        if quit {
            break;
        }
        if refresh != Refresh::None {
            present(&mut win, &app, refresh, args.kaleido, &mut buf);
        } else {
            win.update();
        }
    }
    app.shutdown();
}

fn present(win: &mut Window, app: &App, refresh: Refresh, kaleido: bool, buf: &mut [u32]) {
    let f = app.frame();
    let (w, h) = (f.w as usize, f.h as usize);
    if refresh == Refresh::Full {
        // imitate the e-ink "flash"
        buf.fill(0);
        let _ = win.update_with_buffer(buf, w, h);
        std::thread::sleep(Duration::from_millis(70));
    }
    if kaleido {
        kaleido_sim(f, buf);
    } else {
        for (d, s) in buf.iter_mut().zip(f.buf.chunks_exact(3)) {
            *d = (s[0] as u32) << 16 | (s[1] as u32) << 8 | s[2] as u32;
        }
    }
    let _ = win.update_with_buffer(buf, w, h);
}

/// Rough look of a Kaleido 3 colour screen: 16 grey levels at full resolution,
/// colour at half resolution and reduced saturation, on slightly grey paper.
fn kaleido_sim(f: &Frame, out: &mut [u32]) {
    let (w, h) = (f.w as usize, f.h as usize);
    let px = |x: usize, y: usize| {
        let i = (y.min(h - 1) * w + x.min(w - 1)) * 3;
        [f.buf[i] as i32, f.buf[i + 1] as i32, f.buf[i + 2] as i32]
    };
    let luma = |p: [i32; 3]| (p[0] * 77 + p[1] * 150 + p[2] * 29) >> 8;
    for by in (0..h).step_by(2) {
        for bx in (0..w).step_by(2) {
            let ps = [px(bx, by), px(bx + 1, by), px(bx, by + 1), px(bx + 1, by + 1)];
            let mut avg = [0; 3];
            for p in &ps {
                for k in 0..3 {
                    avg[k] += p[k];
                }
            }
            let avg = avg.map(|v| v / 4);
            let al = luma(avg);
            let chroma = avg.map(|c| (c - al) * 11 / 20);
            for (n, p) in ps.iter().enumerate() {
                let (x, y) = (bx + n % 2, by + n / 2);
                if x >= w || y >= h {
                    continue;
                }
                let l = (luma(*p) * 15 + 127) / 255 * 17; // 16 levels
                let l = 30 + l * 200 / 255; // paper is not white, ink is not black
                let c = chroma.map(|c| (l + c).clamp(0, 255) as u32);
                out[y * w + x] = c[0] << 16 | c[1] << 8 | c[2];
            }
        }
    }
}

/// Debug helper: write PNGs of pages with detected panels outlined and numbered.
fn dump_panels(args: &Args, out: &PathBuf) {
    let _ = std::fs::create_dir_all(out);
    let text = Text::new();
    let params = Params { screen_w: args.w, screen_h: args.h, crop_margins: true, color_boost: false };
    for path in &args.paths {
        let mut comic = match Comic::open(path) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("{}: {e}", path.display());
                continue;
            }
        };
        let stem = path.file_stem().unwrap_or_default().to_string_lossy().to_string();
        let n = comic.page_count().min(args.pages);
        for i in 0..n {
            let img = match comic.decode_page(i) {
                Ok(i) => i,
                Err(e) => {
                    eprintln!("page {i}: {e}");
                    continue;
                }
            };
            let t0 = Instant::now();
            let d = process(img, &params);
            let ms = t0.elapsed().as_millis();
            let (w, h) = (d.img.width() as i32, d.img.height() as i32);
            let mut fr = Frame { w, h, buf: d.img.as_raw().clone() };
            fr.outline(d.content, 3, [0, 120, 255]);
            for (k, p) in d.panels.iter().enumerate() {
                fr.outline(*p, 6, [230, 0, 0]);
                text.draw(&mut fr, &format!("{}", k + 1), p.x + 14, p.y + 64, 60.0, true, [230, 0, 0]);
            }
            let file = out.join(format!("{stem}-{i:03}.png"));
            let _ = image::save_buffer(&file, &fr.buf, w as u32, h as u32, image::ExtendedColorType::Rgb8);
            println!("{stem} page {i}: {} panels ({ms} ms)", d.panels.len());
        }
    }
}

/// Debug helper: save the library, the first book's page and the menu as PNGs (no window).
fn screenshots(app: &mut App, dir: &PathBuf) {
    use crate::gesture::Gesture;
    let _ = std::fs::create_dir_all(dir);
    let save = |app: &App, name: &str| {
        let f = app.frame();
        let path = dir.join(name);
        let _ = image::save_buffer(&path, &f.buf, f.w as u32, f.h as u32, image::ExtendedColorType::Rgb8);
        println!("{}", path.display());
    };
    app.start(None, false);
    while app.has_idle_work() {
        app.idle();
    }
    save(app, "1-library.png");
    let (w, _) = (app.frame().w, app.frame().h);
    app.handle(Input::Gesture(Gesture::Tap(w / 6, w * 3 / 10)));
    save(app, "2-page.png");
    app.handle(Input::Gesture(Gesture::LongPress(w / 2, w / 2)));
    save(app, "3-menu.png");
    app.handle(Input::Key(Key::Back));
    app.handle(Input::Key(Key::Back));
}
