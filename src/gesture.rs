//! Turns raw pointer down/move/up events into taps, long presses and swipes.

use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gesture {
    Tap(i32, i32),
    LongPress(i32, i32),
    /// Finger moved in `Dir` (Left = finger travelled right-to-left).
    Swipe(Dir),
}

pub struct Tracker {
    down: Option<(i32, i32, Instant)>,
    last: (i32, i32),
    /// minimum travel in pixels for a swipe
    pub swipe_dist: i32,
    pub long_press: Duration,
}

impl Tracker {
    pub fn new(screen_w: i32) -> Tracker {
        Tracker {
            down: None,
            last: (0, 0),
            swipe_dist: (screen_w / 10).max(40),
            long_press: Duration::from_millis(650),
        }
    }

    pub fn down(&mut self, x: i32, y: i32) {
        self.down = Some((x, y, Instant::now()));
        self.last = (x, y);
    }

    pub fn moved(&mut self, x: i32, y: i32) {
        if self.down.is_some() {
            self.last = (x, y);
        }
    }

    pub fn is_down(&self) -> bool {
        self.down.is_some()
    }

    pub fn up(&mut self, x: i32, y: i32) -> Option<Gesture> {
        let (x0, y0, t0) = self.down.take()?;
        let (dx, dy) = (x - x0, y - y0);
        if dx.abs().max(dy.abs()) >= self.swipe_dist {
            return Some(Gesture::Swipe(if dx.abs() >= dy.abs() {
                if dx < 0 { Dir::Left } else { Dir::Right }
            } else if dy < 0 {
                Dir::Up
            } else {
                Dir::Down
            }));
        }
        if t0.elapsed() >= self.long_press {
            Some(Gesture::LongPress(x0, y0))
        } else {
            Some(Gesture::Tap(x0, y0))
        }
    }
}
