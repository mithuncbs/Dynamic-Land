//! An app opened from a dock opens on that dock's screen.
//!
//! Windows puts a new window where the app last had it, so after a click on
//! an app's button the new window is looked for and moved to the screen of
//! the dock that was clicked. The app may place itself again a moment after
//! it shows, so a new window is kept there for a short while.

use std::collections::{HashMap, HashSet};

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, IsIconic, IsZoomed, KillTimer, SW_MAXIMIZE, SW_RESTORE, SWP_NOACTIVATE, SWP_NOZORDER, SetTimer, SetWindowPos, ShowWindow};

use super::Host;
use super::buttons::now_ms;
use crate::layout::RectI;
use crate::monitors;

/// Looks at the windows this often (ms) while one is awaited.
pub(super) const PLACE_MS: u32 = 250;
/// Stops waiting for a window after this long (ms): the app may start slowly.
const GIVE_UP_MS: u64 = 10_000;
/// A window is kept on its screen for this long after it was first seen (ms).
const KEEP_MS: u64 = 1_500;

/// A window is awaited, to be put on `screen`.
pub(super) struct Placing {
    screen: RectI,
    /// The windows there were before the click: none of them is the one.
    known: HashSet<isize>,
    since: u64,
    /// New windows and when each was first seen.
    seen: HashMap<isize, u64>,
}

/// Where a window of size `size` at `at` on the screen with work area
/// `from` goes on the screen with work area `to`: the same distance from
/// its corner, and no larger than the screen. (left, top, width, height)
pub(super) fn moved_rect(at: RectI, from: RectI, to: RectI) -> (i32, i32, i32, i32) {
    let w = at.width().min(to.width());
    let h = at.height().min(to.height());
    let x = to.left + (at.left - from.left).clamp(0, (to.width() - w).max(0));
    let y = to.top + (at.top - from.top).clamp(0, (to.height() - h).max(0));
    (x, y, w, h)
}

/// Puts `hwnd` on the screen whose rectangle is `target`. False when it
/// is there already (or can't be told).
fn move_to(hwnd: HWND, target: RectI) -> bool {
    unsafe {
        if IsIconic(hwnd).as_bool() {
            return false;
        }
        let Some(now) = monitors::info_for(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST)) else { return false };
        if now.rect == target {
            return false;
        }
        let zoomed = IsZoomed(hwnd).as_bool();
        if zoomed {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let mut r = RECT::default();
        if GetWindowRect(hwnd, &mut r).is_err() {
            return false;
        }
        let at = RectI { left: r.left, top: r.top, right: r.right, bottom: r.bottom };
        let from = monitors::work_area(now.rect).unwrap_or(now.rect);
        let to = monitors::work_area(target).unwrap_or(target);
        let (x, y, w, h) = moved_rect(at, from, to);
        let _ = SetWindowPos(hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        if zoomed {
            let _ = ShowWindow(hwnd, SW_MAXIMIZE);
        }
        true
    }
}

impl Host {
    /// An app is about to be opened from dock `i`: its new window goes on
    /// that dock's screen.
    pub(super) fn expect_window_on(&mut self, i: usize) {
        // With one screen there is nothing to choose.
        if self.bars.len() < 2 || i >= self.bars.len() {
            return;
        }
        self.placing = Some(Placing { screen: self.bars[i].monitor.rect, known: self.tasks.handles().collect(), since: now_ms(), seen: HashMap::new() });
        unsafe {
            SetTimer(Some(self.bars[i].hwnd), super::TIMER_PLACE, PLACE_MS, None);
        }
    }

    pub(super) fn on_place_timer(&mut self, hwnd: HWND) {
        let now = now_ms();
        let finished = match &mut self.placing {
            Some(p) => {
                for h in self.tasks.handles() {
                    if p.known.contains(&h) {
                        continue;
                    }
                    let first = *p.seen.entry(h).or_insert(now);
                    if now.saturating_sub(first) <= KEEP_MS {
                        move_to(HWND(h as *mut _), p.screen);
                    }
                }
                now.saturating_sub(p.since) > GIVE_UP_MS || p.seen.values().any(|f| now.saturating_sub(*f) > KEEP_MS)
            }
            None => true,
        };
        if finished {
            self.placing = None;
            unsafe {
                let _ = KillTimer(Some(hwnd), super::TIMER_PLACE);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: RectI = RectI { left: 0, top: 0, right: 1920, bottom: 1040 };
    const B: RectI = RectI { left: 1920, top: 0, right: 3840, bottom: 1040 };

    #[test]
    fn a_window_keeps_its_place_on_the_new_screen() {
        let at = RectI { left: 100, top: 80, right: 900, bottom: 700 };
        assert_eq!(moved_rect(at, A, B), (2020, 80, 800, 620));
    }

    #[test]
    fn a_window_larger_than_the_screen_is_made_to_fit() {
        let small = RectI { left: 0, top: 0, right: 1280, bottom: 720 };
        let at = RectI { left: 100, top: 100, right: 1900, bottom: 1000 };
        assert_eq!(moved_rect(at, A, small), (0, 0, 1280, 720));
    }
}
