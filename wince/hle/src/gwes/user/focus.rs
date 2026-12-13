//! Activation, keyboard focus and mouse capture.

use super::constants::*;
use super::wndproc::send;
use super::{paint, tree};
use crate::api::{ApiCall, ApiResult};
use crate::emu::Emu;

/// Makes `top` (a top-level window, or 0) the active and foreground window, raising it.
pub fn activate(emu: &mut Emu, top: u32, how: u32) {
    let top = if top != 0 { tree::top_level_of(&emu.user, top) } else { 0 };
    let old = emu.user.active;
    if old == top {
        return;
    }
    emu.user.active = top;
    paint::invalidate_frame(emu, old);
    paint::invalidate_frame(emu, top);
    if top != 0 && emu.user.top_level.first() != Some(&top) {
        tree::unlink(&mut emu.user, top);
        tree::link(&mut emu.user, top, HWND_TOP);
        for h in tree::subtree(&emu.user, top) {
            paint::invalidate(emu, h, None, true);
            paint::invalidate_frame(emu, h);
        }
    }
    if tree::exists(&emu.user, old) {
        send(emu, old, WM_ACTIVATE, WA_INACTIVE, top);
    }
    if tree::exists(&emu.user, top) && emu.user.active == top {
        send(emu, top, WM_ACTIVATE, how, old);
    }
}

/// Activates the topmost remaining visible, enabled top-level window (after `gone` hides or is destroyed).
pub fn activate_next(emu: &mut Emu, gone: u32) {
    let next = emu.user.top_level.iter().copied().find(|&h| {
        h != gone && !tree::win(&emu.user, h).unwrap().destroying && tree::is_visible(&emu.user, h) && tree::is_enabled(&emu.user, h)
    });
    if emu.user.active == gone {
        emu.user.active = 0;
    }
    if let Some(n) = next {
        activate(emu, n, WA_ACTIVE);
    }
}

/// SetFocus semantics. Returns the previous focus window.
pub fn set_focus(emu: &mut Emu, hwnd: u32) -> u32 {
    if hwnd != 0 {
        if !tree::exists(&emu.user, hwnd) {
            return 0;
        }
        let top = tree::top_level_of(&emu.user, hwnd);
        if top != emu.user.active {
            activate(emu, top, WA_ACTIVE);
        }
    }
    let old = emu.user.focus;
    if old == hwnd {
        return old;
    }
    emu.user.focus = hwnd;
    if tree::exists(&emu.user, old) {
        send(emu, old, WM_KILLFOCUS, hwnd, 0);
    }
    if hwnd != 0 && emu.user.focus == hwnd && tree::exists(&emu.user, hwnd) {
        send(emu, hwnd, WM_SETFOCUS, old, 0);
    }
    old
}

pub fn set_capture(emu: &mut Emu, hwnd: u32) -> u32 {
    let old = emu.user.capture;
    emu.user.capture = hwnd;
    if old != 0 && old != hwnd && tree::exists(&emu.user, old) {
        send(emu, old, WM_CAPTURECHANGED, 0, hwnd);
    }
    old
}

pub fn release_capture(emu: &mut Emu) {
    if emu.user.capture != 0 {
        set_capture(emu, 0);
    }
}

pub fn api_get_active_window(emu: &mut Emu, _c: &mut ApiCall) -> ApiResult {
    ApiResult::Ret(emu.user.active)
}

pub fn api_set_active_window(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    let hwnd = c.arg(emu, 0);
    let old = emu.user.active;
    if hwnd != 0 && !tree::exists(&emu.user, hwnd) {
        return ApiResult::Ret(0);
    }
    activate(emu, hwnd, WA_ACTIVE);
    ApiResult::Ret(old)
}

pub fn api_get_foreground_window(emu: &mut Emu, _c: &mut ApiCall) -> ApiResult {
    ApiResult::Ret(emu.user.active)
}

pub fn api_set_foreground_window(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    let hwnd = c.arg(emu, 0);
    if !tree::exists(&emu.user, hwnd) {
        return ApiResult::Ret(0);
    }
    let top = tree::top_level_of(&emu.user, hwnd);
    activate(emu, top, WA_ACTIVE);
    ApiResult::Ret(1)
}

pub fn api_get_focus(emu: &mut Emu, _c: &mut ApiCall) -> ApiResult {
    ApiResult::Ret(emu.user.focus)
}

pub fn api_set_focus(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    let hwnd = c.arg(emu, 0);
    if hwnd != 0 && !tree::exists(&emu.user, hwnd) {
        c.set_last_error(emu, ERROR_INVALID_WINDOW_HANDLE);
        return ApiResult::Ret(0);
    }
    ApiResult::Ret(set_focus(emu, hwnd))
}

pub fn api_get_capture(emu: &mut Emu, _c: &mut ApiCall) -> ApiResult {
    ApiResult::Ret(emu.user.capture)
}

pub fn api_set_capture(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    let hwnd = c.arg(emu, 0);
    if !tree::exists(&emu.user, hwnd) {
        return ApiResult::Ret(0);
    }
    ApiResult::Ret(set_capture(emu, hwnd))
}

pub fn api_release_capture(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    release_capture(emu);
    ApiResult::Ret(1)
}
