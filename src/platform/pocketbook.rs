//! PocketBook backend: talks to the firmware's libinkview.so (loaded at runtime with dlopen,
//! so no PocketBook SDK is needed to build). Install as /mnt/ext1/applications/comics-reader.app

#![allow(non_upper_case_globals)]

use crate::app::{App, Input, Key, Refresh};
use crate::gesture::Tracker;
use crate::i18n::Lang;
use libloading::Library;
use std::cell::RefCell;
use std::ffi::{c_char, c_int, CStr};
use std::io::Write;
use std::path::PathBuf;
use std::sync::OnceLock;

// Values from inkview.h (PocketBook SDK 6.x)
const EVT_INIT: c_int = 21;
const EVT_EXIT: c_int = 22;
const EVT_SHOW: c_int = 23;
const EVT_KEYPRESS: c_int = 25;
const EVT_KEYREPEAT: c_int = 28;
const EVT_POINTERUP: c_int = 29;
const EVT_POINTERDOWN: c_int = 30;
const EVT_POINTERMOVE: c_int = 31;
const EVT_REPAINT: c_int = 43;
const EVT_FOREGROUND: c_int = 151;

const IV_KEY_OK: c_int = 0x0a;
const IV_KEY_UP: c_int = 0x11;
const IV_KEY_DOWN: c_int = 0x12;
const IV_KEY_LEFT: c_int = 0x13;
const IV_KEY_RIGHT: c_int = 0x14;
const IV_KEY_MINUS: c_int = 0x15;
const IV_KEY_PLUS: c_int = 0x16;
const IV_KEY_MENU: c_int = 0x17;
const IV_KEY_PREV: c_int = 0x18;
const IV_KEY_NEXT: c_int = 0x19;
const IV_KEY_HOME: c_int = 0x1a;
const IV_KEY_BACK: c_int = 0x1b;
const IV_KEY_PREV2: c_int = 0x1c;
const IV_KEY_NEXT2: c_int = 0x1d;

const IMAGE_RGB: c_int = 24;

const DATA_DIR: &str = "/mnt/ext1/system/config/comics-reader";

type Handler = extern "C" fn(c_int, c_int, c_int) -> c_int;
type TimerProc = extern "C" fn();

struct Ink {
    _lib: Library,
    main: unsafe extern "C" fn(Handler),
    close_app: unsafe extern "C" fn(),
    screen_w: unsafe extern "C" fn() -> c_int,
    screen_h: unsafe extern "C" fn() -> c_int,
    full_update: unsafe extern "C" fn(),
    partial_update: unsafe extern "C" fn(c_int, c_int, c_int, c_int),
    stretch: unsafe extern "C" fn(*const u8, c_int, c_int, c_int, c_int, c_int, c_int, c_int, c_int, c_int),
    set_weak_timer: unsafe extern "C" fn(*const c_char, TimerProc, c_int),
    set_orientation: Option<unsafe extern "C" fn(c_int)>,
    set_panel_type: Option<unsafe extern "C" fn(c_int)>,
    show_hourglass: Option<unsafe extern "C" fn()>,
    hide_hourglass: Option<unsafe extern "C" fn()>,
    message: Option<unsafe extern "C" fn(c_int, *const c_char, *const c_char, c_int)>,
    current_lang: Option<unsafe extern "C" fn() -> *const c_char>,
}

static INK: OnceLock<Ink> = OnceLock::new();

struct State {
    app: App,
    tracker: Tracker,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn log(msg: &str) {
    let _ = std::fs::create_dir_all(DATA_DIR);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(format!("{DATA_DIR}/log.txt")) {
        let _ = writeln!(f, "{msg}");
    }
}

fn load() -> Result<Ink, String> {
    unsafe {
        let lib = Library::new("libinkview.so")
            .or_else(|_| Library::new("/ebrmain/lib/libinkview.so"))
            .map_err(|e| format!("cannot load libinkview.so: {e}"))?;
        macro_rules! req {
            ($name:literal) => {
                *lib.get($name).map_err(|e| format!("{}: {e}", String::from_utf8_lossy($name)))?
            };
        }
        macro_rules! opt {
            ($name:literal) => {
                lib.get($name).ok().map(|s| *s)
            };
        }
        let main = req!(b"InkViewMain\0");
        let close_app = req!(b"CloseApp\0");
        let screen_w = req!(b"ScreenWidth\0");
        let screen_h = req!(b"ScreenHeight\0");
        let full_update = req!(b"FullUpdate\0");
        let partial_update = req!(b"PartialUpdate\0");
        let stretch = req!(b"Stretch\0");
        let set_weak_timer = req!(b"SetWeakTimer\0");
        let set_orientation = opt!(b"SetOrientation\0");
        let set_panel_type = opt!(b"SetPanelType\0");
        let show_hourglass = opt!(b"ShowHourglass\0");
        let hide_hourglass = opt!(b"HideHourglass\0");
        let message = opt!(b"Message\0");
        let current_lang = opt!(b"currentLang\0");
        Ok(Ink {
            _lib: lib,
            main,
            close_app,
            screen_w,
            screen_h,
            full_update,
            partial_update,
            stretch,
            set_weak_timer,
            set_orientation,
            set_panel_type,
            show_hourglass,
            hide_hourglass,
            message,
            current_lang,
        })
    }
}

fn ink() -> &'static Ink {
    INK.get().expect("inkview not loaded")
}

pub fn run() {
    std::panic::set_hook(Box::new(|info| log(&format!("panic: {info}"))));
    match load() {
        Ok(i) => {
            let _ = INK.set(i);
        }
        Err(e) => {
            log(&e);
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
    unsafe { (ink().main)(handler) };
}

extern "C" fn handler(t: c_int, p1: c_int, p2: c_int) -> c_int {
    match std::panic::catch_unwind(|| handle_event(t, p1, p2)) {
        Ok(v) => v,
        Err(_) => 0,
    }
}

/// Run `f` with the app state unless we are re-entered from inside another handler call.
fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

fn handle_event(t: c_int, p1: c_int, p2: c_int) -> c_int {
    match t {
        EVT_INIT => {
            init();
            1
        }
        EVT_SHOW | EVT_REPAINT | EVT_FOREGROUND => {
            with_state(|s| {
                let o = s.app.redraw();
                present(&s.app, o.refresh);
            });
            1
        }
        EVT_POINTERDOWN => {
            with_state(|s| s.tracker.down(p1, p2));
            1
        }
        EVT_POINTERMOVE => {
            with_state(|s| s.tracker.moved(p1, p2));
            1
        }
        EVT_POINTERUP => {
            if let Some(Some(g)) = with_state(|s| s.tracker.up(p1, p2)) {
                dispatch(Input::Gesture(g));
            }
            1
        }
        EVT_KEYPRESS | EVT_KEYREPEAT => match map_key(p1) {
            Some(k) => {
                dispatch(Input::Key(k));
                1
            }
            None => 0,
        },
        EVT_EXIT => {
            with_state(|s| s.app.shutdown());
            1
        }
        _ => 0,
    }
}

fn map_key(k: c_int) -> Option<Key> {
    Some(match k {
        IV_KEY_NEXT | IV_KEY_NEXT2 | IV_KEY_RIGHT | IV_KEY_DOWN | IV_KEY_PLUS => Key::Next,
        IV_KEY_PREV | IV_KEY_PREV2 | IV_KEY_LEFT | IV_KEY_UP | IV_KEY_MINUS => Key::Prev,
        IV_KEY_MENU | IV_KEY_OK => Key::Menu,
        IV_KEY_BACK => Key::Back,
        IV_KEY_HOME => Key::Home,
        _ => return None,
    })
}

fn init() {
    let ink = ink();
    unsafe {
        if let Some(f) = ink.set_panel_type {
            f(0); // hide the status bar: comics want the whole screen
        }
        if let Some(f) = ink.set_orientation {
            f(0);
        }
        if let Some(f) = ink.show_hourglass {
            f();
        }
    }
    let (w, h) = unsafe { ((ink.screen_w)(), (ink.screen_h)()) };
    log(&format!("start: screen {w}x{h}"));
    let roots: Vec<PathBuf> =
        ["/mnt/ext1", "/mnt/ext2"].iter().map(PathBuf::from).filter(|p| p.is_dir()).collect();
    let lang = system_lang(ink);
    log(&format!("language: {lang:?}"));
    let mut app = App::new(w, h, roots, PathBuf::from(DATA_DIR), lang);
    let out = app.start(None, true);
    unsafe {
        if let Some(f) = ink.hide_hourglass {
            f();
        }
    }
    present(&app, out.refresh);
    STATE.with(|s| *s.borrow_mut() = Some(State { app, tracker: Tracker::new(w) }));
    schedule_idle();
}

/// The reader's interface language: ask InkView, else read the global config file.
fn system_lang(ink: &Ink) -> Lang {
    if let Some(f) = ink.current_lang {
        let p = unsafe { f() };
        if !p.is_null() {
            let code = unsafe { CStr::from_ptr(p) }.to_string_lossy().to_string();
            if let Some(l) = Lang::from_code(&code) {
                return l;
            }
        }
    }
    for cfg in ["/mnt/ext1/system/config/global.cfg", "/ebrmain/config/global.cfg"] {
        if let Ok(text) = std::fs::read_to_string(cfg) {
            for line in text.lines() {
                if let Some(v) = line.trim().strip_prefix("language=") {
                    if let Some(l) = Lang::from_code(v) {
                        return l;
                    }
                }
            }
        }
    }
    Lang::En
}

fn dispatch(input: Input) {
    let ink = ink();
    let quit = with_state(|s| {
        let busy = s.app.busy_hint(&input);
        if busy {
            if let Some(f) = ink.show_hourglass {
                unsafe { f() };
            }
        }
        let o = s.app.handle(input);
        if busy {
            if let Some(f) = ink.hide_hourglass {
                unsafe { f() };
            }
        }
        present(&s.app, o.refresh);
        o.quit
    });
    if quit == Some(true) {
        unsafe { (ink.close_app)() };
    } else {
        schedule_idle();
    }
}

extern "C" fn idle_tick() {
    let _ = std::panic::catch_unwind(|| {
        let more = with_state(|s| {
            if !s.app.has_idle_work() || s.tracker.is_down() {
                return s.app.has_idle_work();
            }
            let o = s.app.idle();
            present(&s.app, o.refresh);
            s.app.has_idle_work()
        });
        if more == Some(true) {
            schedule_idle();
        }
    });
}

fn schedule_idle() {
    let pending = with_state(|s| s.app.has_idle_work()).unwrap_or(false);
    if pending {
        unsafe { (ink().set_weak_timer)(c"comics_reader_idle".as_ptr(), idle_tick, 30) };
    }
}

fn present(app: &App, refresh: Refresh) {
    if refresh == Refresh::None {
        return;
    }
    let ink = ink();
    let f = app.frame();
    let swapped;
    let data: &[u8] = if app.settings().swap_rb {
        swapped = f.buf.chunks_exact(3).flat_map(|p| [p[2], p[1], p[0]]).collect::<Vec<u8>>();
        &swapped
    } else {
        &f.buf
    };
    unsafe {
        (ink.stretch)(data.as_ptr(), IMAGE_RGB, f.w, f.h, f.w * 3, 0, 0, f.w, f.h, 0);
        match refresh {
            Refresh::Full => (ink.full_update)(),
            Refresh::Partial(r) => {
                let r = r.intersect(&f.rect());
                (ink.partial_update)(r.x, r.y, r.w, r.h)
            }
            Refresh::None => {}
        }
    }
    let _ = ink.message; // available for future error popups
}
