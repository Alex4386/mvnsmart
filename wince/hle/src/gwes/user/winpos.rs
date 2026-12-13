//! Window placement and visibility: SetWindowPos, MoveWindow, ShowWindow, BringWindowToTop, SetParent,
//! AdjustWindowRectEx.

use super::constants::*;
use super::wndproc::{is_internal, send, send_with_struct, word_at, words};
use super::{focus, nonclient, paint, tree};
use crate::api::{ApiCall, ApiResult};
use crate::emu::Emu;
use crate::gwes::Rect;

pub fn makelong(lo: i32, hi: i32) -> u32 {
    (lo as u32 & 0xFFFF) | ((hi as u32 & 0xFFFF) << 16)
}

/// Sends WM_SIZE and WM_MOVE with the current client size and position.
pub fn notify_size_move(emu: &mut Emu, hwnd: u32) {
    let (cw, ch) = tree::client_size(&emu.user, hwnd);
    send(emu, hwnd, WM_SIZE, SIZE_RESTORED, makelong(cw, ch));
    let Some(w) = tree::win(&emu.user, hwnd) else { return };
    let c = tree::client_in_window(w);
    let (x, y) = (w.rect.left + c.left, w.rect.top + c.top);
    send(emu, hwnd, WM_MOVE, 0, makelong(x, y));
}

/// Marks a window and everything in it for repainting.
pub fn repaint_all(emu: &mut Emu, hwnd: u32) {
    for h in tree::subtree(&emu.user, hwnd) {
        paint::invalidate(emu, h, None, true);
        paint::invalidate_frame(emu, h);
    }
}

/// Shows or hides a window (ShowWindow without the minimise/maximise handling).
pub fn show(emu: &mut Emu, hwnd: u32, visible: bool, activate: bool) {
    let Some(w) = tree::win(&emu.user, hwnd) else { return };
    let was = w.style & WS_VISIBLE != 0;
    let top = w.parent == 0;
    if was != visible {
        send(emu, hwnd, WM_SHOWWINDOW, visible as u32, 0);
        let old_rect = tree::window_rect(&emu.user, hwnd);
        let parent_visible = tree::win(&emu.user, hwnd).is_some_and(|w| w.parent == 0 || tree::is_visible(&emu.user, w.parent));
        let Some(w) = tree::win_mut(&mut emu.user, hwnd) else { return };
        if visible {
            w.style |= WS_VISIBLE;
            repaint_all(emu, hwnd);
        } else {
            w.style &= !WS_VISIBLE;
            let parent = w.parent;
            if parent_visible {
                paint::expose(emu, old_rect);
            }
            // A hidden child cannot keep the keyboard focus: it moves to the parent (Windows/Wine ShowWindow).
            let f = emu.user.focus;
            if !top && f != 0 && (f == hwnd || tree::is_child(&emu.user, hwnd, f)) {
                focus::set_focus(emu, parent);
            }
            if top && emu.user.active == hwnd {
                focus::activate_next(emu, hwnd);
            }
        }
    }
    if visible && activate && top {
        focus::activate(emu, hwnd, WA_ACTIVE);
    }
}

/// SetWindowPos. `x, y` relative to the parent's client area (screen for top-level windows).
pub fn set_window_pos(emu: &mut Emu, hwnd: u32, after: u32, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> bool {
    let Some(w) = tree::win(&emu.user, hwnd) else { return false };
    let (mut x, mut y, mut cx, mut cy, mut flags) = (x, y, cx.max(0), cy.max(0), flags);
    let guest = !is_internal(emu, hwnd);
    let old = w.rect;
    if flags & SWP_NOMOVE != 0 {
        (x, y) = (old.left, old.top);
    }
    if flags & SWP_NOSIZE != 0 {
        (cx, cy) = (old.width(), old.height());
    }
    if guest && flags & SWP_NOSENDCHANGING == 0 {
        let mut wp = words(&[hwnd, after, x as u32, y as u32, cx as u32, cy as u32, flags]);
        send_with_struct(emu, hwnd, WM_WINDOWPOSCHANGING, 0, &mut wp);
        if !emu.user.headless {
            (x, y, cx, cy) = (word_at(&wp, 2) as i32, word_at(&wp, 3) as i32, word_at(&wp, 4) as i32, word_at(&wp, 5) as i32);
            flags = word_at(&wp, 6);
        }
    }
    let Some(w) = tree::win(&emu.user, hwnd) else { return false };
    let was_visible = tree::is_visible(&emu.user, hwnd);
    let old_screen = tree::window_rect(&emu.user, hwnd);
    let top = w.parent == 0;
    let new = Rect::new(x, y, x + cx, y + cy);
    let moved = new.left != old.left || new.top != old.top;
    let sized = new.width() != old.width() || new.height() != old.height();
    let mut zchanged = false;
    {
        let w = tree::win_mut(&mut emu.user, hwnd).unwrap();
        w.rect = new;
        if flags & SWP_SHOWWINDOW != 0 {
            w.style |= WS_VISIBLE;
        }
        if flags & SWP_HIDEWINDOW != 0 {
            w.style &= !WS_VISIBLE;
        }
        if flags & SWP_FRAMECHANGED != 0 {
            w.nc_dirty = true;
        }
        if top && after == HWND_TOPMOST {
            w.ex_style |= WS_EX_TOPMOST;
        } else if top && after == HWND_NOTOPMOST {
            w.ex_style &= !WS_EX_TOPMOST;
        }
    }
    if flags & SWP_NOZORDER == 0 && after != hwnd {
        let before = tree::siblings(&emu.user, hwnd);
        tree::unlink(&mut emu.user, hwnd);
        tree::link(&mut emu.user, hwnd, after);
        zchanged = before != tree::siblings(&emu.user, hwnd);
    }
    let now_visible = tree::is_visible(&emu.user, hwnd);
    let changed = moved || sized || zchanged || was_visible != now_visible || flags & SWP_FRAMECHANGED != 0;
    if changed && flags & SWP_NOREDRAW == 0 {
        if was_visible && (moved || sized || !now_visible) {
            paint::expose(emu, old_screen);
        }
        if now_visible {
            repaint_all(emu, hwnd);
        }
    }
    if was_visible && !now_visible && top && emu.user.active == hwnd {
        focus::activate_next(emu, hwnd);
    }
    if top && now_visible && flags & SWP_NOACTIVATE == 0 && flags & SWP_HIDEWINDOW == 0 {
        focus::activate(emu, hwnd, WA_ACTIVE);
    }
    let mut out_flags = flags;
    if !moved {
        out_flags |= SWP_NOMOVE;
    }
    if !sized {
        out_flags |= SWP_NOSIZE;
    }
    if guest {
        let mut wp = words(&[hwnd, after, x as u32, y as u32, cx as u32, cy as u32, out_flags]);
        send_with_struct(emu, hwnd, WM_WINDOWPOSCHANGED, 0, &mut wp);
    } else if moved || sized {
        notify_size_move(emu, hwnd);
    }
    true
}

pub fn api_set_window_pos(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    let a: Vec<u32> = (0..7).map(|i| c.arg(emu, i)).collect();
    let ok = set_window_pos(emu, a[0], a[1], a[2] as i32, a[3] as i32, a[4] as i32, a[5] as i32, a[6]);
    if !ok {
        c.set_last_error(emu, ERROR_INVALID_WINDOW_HANDLE);
    }
    ApiResult::bool(ok)
}

pub fn api_move_window(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    let a: Vec<u32> = (0..6).map(|i| c.arg(emu, i)).collect();
    let mut flags = SWP_NOZORDER | SWP_NOACTIVATE;
    if a[5] == 0 {
        flags |= SWP_NOREDRAW;
    }
    ApiResult::bool(set_window_pos(emu, a[0], 0, a[1] as i32, a[2] as i32, a[3] as i32, a[4] as i32, flags))
}

pub fn api_show_window(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    let (hwnd, cmd) = (c.arg(emu, 0), c.arg(emu, 1));
    let Some(w) = tree::win(&emu.user, hwnd) else {
        c.set_last_error(emu, ERROR_INVALID_WINDOW_HANDLE);
        return ApiResult::Ret(0);
    };
    let was = w.style & WS_VISIBLE != 0;
    let top = w.parent == 0;
    match cmd {
        SW_HIDE => show(emu, hwnd, false, false),
        SW_MINIMIZE | SW_SHOWMINIMIZED | SW_SHOWMINNOACTIVE => {
            // CE has no minimised state: the window is hidden and the next one activated.
            show(emu, hwnd, false, false);
        }
        SW_SHOWMAXIMIZED if top => {
            let s = paint::screen_rect(emu);
            set_window_pos(emu, hwnd, 0, s.left, s.top, s.width(), s.height(), SWP_NOZORDER | SWP_NOACTIVATE);
            show(emu, hwnd, true, true);
        }
        SW_SHOWNOACTIVATE | SW_SHOWNA => show(emu, hwnd, true, false),
        _ => show(emu, hwnd, true, true),
    }
    ApiResult::bool(was)
}

pub fn api_bring_window_to_top(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    let hwnd = c.arg(emu, 0);
    ApiResult::bool(set_window_pos(emu, hwnd, HWND_TOP, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE))
}

pub fn api_set_parent(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    let (hwnd, newp) = (c.arg(emu, 0), c.arg(emu, 1));
    if !tree::exists(&emu.user, hwnd) || (newp != 0 && !tree::exists(&emu.user, newp)) || newp == hwnd || tree::is_child(&emu.user, hwnd, newp) {
        c.set_last_error(emu, ERROR_INVALID_PARAMETER);
        return ApiResult::Ret(0);
    }
    let was_visible = tree::is_visible(&emu.user, hwnd);
    let old_screen = tree::window_rect(&emu.user, hwnd);
    let oldp = tree::parent(&emu.user, hwnd);
    tree::unlink(&mut emu.user, hwnd);
    tree::win_mut(&mut emu.user, hwnd).unwrap().parent = newp;
    tree::link(&mut emu.user, hwnd, HWND_TOP);
    if was_visible {
        paint::expose(emu, old_screen);
    }
    if tree::is_visible(&emu.user, hwnd) {
        repaint_all(emu, hwnd);
    }
    ApiResult::Ret(oldp)
}

pub fn api_adjust_window_rect_ex(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (pr, style, ex) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 3));
    if pr == 0 {
        return ApiResult::Ret(0);
    }
    let r = Rect::read(emu, pr);
    let (l, t, rr, b) = nonclient::frame_insets(style, ex);
    Rect::new(r.left - l, r.top - t, r.right + rr, r.bottom + b).write(emu, pr);
    ApiResult::Ret(1)
}
