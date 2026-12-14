//! Comics Reader — a comic book reader with panel-by-panel zoom for PocketBook e-readers.
//!
//! On ARM Linux it runs as a PocketBook InkView application; everywhere else it opens a
//! desktop window that simulates the e-reader screen.

mod app;
mod book;
mod geom;
mod gesture;
mod i18n;
mod pages;
mod panels;
mod render;
mod store;

#[cfg(all(target_arch = "arm", target_os = "linux"))]
#[path = "platform/pocketbook.rs"]
mod platform;

#[cfg(not(all(target_arch = "arm", target_os = "linux")))]
#[path = "platform/desktop.rs"]
mod platform;

fn main() {
    platform::run();
}
