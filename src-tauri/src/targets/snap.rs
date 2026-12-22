//! Restore an unambiguous two-window split without focusing the other pane.

use std::{cell::Cell, mem::size_of};
use windows::Win32::{
    Foundation::{HWND, RECT},
    Graphics::{
        Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS},
        Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONULL},
    },
    UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowLongW, IsIconic, IsWindowArranged, SetWindowPos, GWL_EXSTYLE,
        SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE,
        WS_EX_TOPMOST,
    },
};

use super::{enumerate::switchable_windows, Target};

// DWM reports the visible frame in physical pixels, without resize borders.
fn snapped_frame(hwnd: HWND) -> Option<RECT> {
    unsafe {
        if !IsWindowArranged(hwnd).as_bool()
            || IsIconic(hwnd).as_bool()
            || GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0
        {
            return None;
        }
        let mut frame = RECT::default();
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&mut frame as *mut RECT).cast(),
            size_of::<RECT>() as u32,
        )
        .ok()?;
        Some(frame)
    }
}

fn split(a: RECT, b: RECT, work: RECT) -> bool {
    // Allow a couple of pixels for rounding across DPI scales.
    let near = |x: i32, y: i32| x.abs_diff(y) <= 2;
    let full_height = |r: RECT| near(r.top, work.top) && near(r.bottom, work.bottom);
    let full_width = |r: RECT| near(r.left, work.left) && near(r.right, work.right);
    let horizontal = |l: RECT, r: RECT| {
        near(l.left, work.left) && near(l.right, r.left) && near(r.right, work.right)
    };
    let vertical = |t: RECT, b: RECT| {
        near(t.top, work.top) && near(t.bottom, b.top) && near(b.bottom, work.bottom)
    };
    (full_height(a) && full_height(b) && (horizontal(a, b) || horizontal(b, a)))
        || (full_width(a) && full_width(b) && (vertical(a, b) || vertical(b, a)))
}

// Raising a pane changes EnumWindows order. On the controller thread, remember
// where it was so the next tap still returns to the previously active app.
#[derive(Clone, Copy)]
struct Raised {
    selected: HWND,
    pane: HWND,
    after: HWND,
}

thread_local! {
    static RAISED: Cell<Option<Raised>> = const { Cell::new(None) };
}

pub(super) fn restore_order(windows: &mut [Target], active: HWND) {
    if let Some(raised) = RAISED.get() {
        if raised.selected != active || !raised.undo(windows, |t| t.hwnd) {
            RAISED.set(None);
        }
    }
}

impl Raised {
    fn undo<T>(self, windows: &mut [T], hwnd: impl Fn(&T) -> HWND) -> bool {
        let Some(start) = windows.iter().position(|t| hwnd(t) == self.selected) else {
            return false;
        };
        let rest = &mut windows[start + 1..];
        if rest.first().map(&hwnd) != Some(self.pane) {
            return false;
        }
        let Some(end) = rest.iter().position(|t| hwnd(t) == self.after) else {
            return false;
        };
        rest[..=end].rotate_left(1);
        true
    }
}

fn companion(
    frame: RECT,
    work: RECT,
    candidates: impl Iterator<Item = (usize, RECT)>,
) -> Option<usize> {
    let mut matches = candidates.filter(|(_, other)| split(frame, *other, work));
    let (index, _) = matches.next()?;
    matches.next().is_none().then_some(index)
}

pub(super) fn raise_companion(selected: HWND) {
    let Some(frame) = snapped_frame(selected) else {
        return;
    };
    unsafe {
        let monitor = MonitorFromWindow(selected, MONITOR_DEFAULTTONULL);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return;
        }
        let windows = switchable_windows();
        // Always-on-top windows can precede even the foreground window.
        let Some(start) = windows.iter().position(|&hwnd| hwnd == selected) else {
            return;
        };
        let candidates = windows
            .iter()
            .enumerate()
            .skip(start + 1)
            .filter_map(|(i, &hwnd)| snapped_frame(hwnd).map(|r| (i, r)));
        let Some(index) = companion(frame, info.rcWork, candidates) else {
            return;
        };
        if index == start + 1 || GetForegroundWindow() != selected {
            return;
        }
        let pane = windows[index];
        // Insert just behind the selected window, without moving, resizing,
        // activating or waiting on the other process.
        if SetWindowPos(
            pane,
            Some(selected),
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS,
        )
        .is_ok()
        {
            RAISED.set(Some(Raised {
                selected,
                pane,
                after: windows[index - 1],
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn splits_can_be_unequal_and_on_a_secondary_display() {
        let work = rect(-1920, 40, 0, 1080);
        let left = rect(-1920, 40, -640, 1080);
        let right = rect(-640, 40, 0, 1080);
        assert!(split(left, right, work));
        assert!(split(right, left, work));
        let top = rect(-1920, 40, 0, 560);
        let bottom = rect(-1920, 561, 0, 1080);
        assert!(split(top, bottom, work));
        assert!(split(bottom, top, work));
    }

    #[test]
    fn skip_ambiguous_partial_overlapping_and_other_monitor_windows() {
        let work = rect(0, 0, 1600, 900);
        let left = rect(0, 0, 800, 900);
        let right = rect(800, 0, 1600, 900);
        let others = [
            (1, rect(800, 0, 1600, 450)),
            (2, rect(700, 0, 1600, 900)),
            (3, rect(1600, 0, 2400, 900)),
            (4, rect(820, 0, 1600, 900)),
        ];
        assert_eq!(companion(left, work, others.into_iter()), None);
        assert_eq!(
            companion(left, work, others.into_iter().chain([(5, right)])),
            Some(5)
        );
        assert_eq!(
            companion(left, work, [(1, right), (2, right)].into_iter()),
            None
        );
    }

    #[test]
    fn moving_the_companion_does_not_change_the_next_switch() {
        let [pinned, selected, pane, previous, after] =
            [1usize, 2, 3, 4, 5].map(|n| HWND(n as *mut _));
        let raised = Raised {
            selected,
            pane,
            after,
        };
        let mut order = [pinned, selected, pane, previous, after];
        assert!(raised.undo(&mut order, |h| *h));
        assert_eq!(order, [pinned, selected, previous, after, pane]);
        assert!(!raised.undo(&mut order, |h| *h));
        let mut closed = [selected, pane, previous];
        assert!(!raised.undo(&mut closed, |h| *h));
        assert_eq!(closed, [selected, pane, previous]);
    }
}
