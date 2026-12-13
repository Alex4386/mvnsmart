//! SCROLLBAR controls (SBS_HORZ/SBS_VERT, SBM_*) and the scroll APIs for window scroll bars and controls:
//! SetScrollInfo, GetScrollInfo, SetScrollPos, SetScrollRange.

use super::super::constants::*;
use super::super::nonclient::{self, SB_HIT_THUMB};
use super::super::types::ScrollInfo;
use super::super::wndproc::send;
use super::super::{class, defproc, focus, paint, tree};
use super::{common, enabled, lp_point, paint_with, style, ControlState};
use crate::api::{ApiCall, ApiResult};
use crate::emu::Emu;
use crate::gwes::{Point, Rect};
use crate::mem;

fn info(emu: &mut Emu, hwnd: u32) -> ScrollInfo {
    match tree::win(&emu.user, hwnd).map(|w| &w.ctl) {
        Some(ControlState::ScrollBar(si, _)) => *si,
        _ => ScrollInfo::default(),
    }
}

fn set_info(emu: &mut Emu, hwnd: u32, si: ScrollInfo) {
    if let Some(w) = tree::win_mut(&mut emu.user, hwnd) {
        let tracking = matches!(w.ctl, ControlState::ScrollBar(_, true));
        w.ctl = ControlState::ScrollBar(si, tracking);
    }
}

fn set_tracking(emu: &mut Emu, hwnd: u32, t: bool) {
    if let Some(w) = tree::win_mut(&mut emu.user, hwnd) {
        if let ControlState::ScrollBar(_, tr) = &mut w.ctl {
            *tr = t;
        }
    }
}

/// Applies a SCROLLINFO-style update. Returns the new position.
pub fn apply(si: &mut ScrollInfo, mask: u32, min: i32, max: i32, page: u32, pos: i32) -> i32 {
    if mask & SIF_RANGE != 0 {
        si.min = min;
        si.max = max.max(min);
    }
    if mask & SIF_PAGE != 0 {
        si.page = page.min((si.max - si.min + 1).max(0) as u32);
    }
    if mask & SIF_POS != 0 {
        si.pos = pos;
    }
    si.pos = si.clamp(si.pos);
    si.pos
}

fn vertical(emu: &Emu, hwnd: u32) -> bool {
    style(emu, hwnd) & SBS_VERT != 0
}

fn notify_parent(emu: &mut Emu, hwnd: u32, code: u32) {
    let p = tree::parent(&emu.user, hwnd);
    if p != 0 {
        let msg = if vertical(emu, hwnd) { WM_VSCROLL } else { WM_HSCROLL };
        send(emu, p, msg, code, hwnd);
    }
}

pub fn proc_(emu: &mut Emu, hwnd: u32, msg: u32, wp: u32, lp: u32) -> u32 {
    if let Some(r) = common(emu, hwnd, msg, wp, lp) {
        return r;
    }
    let vert = vertical(emu, hwnd);
    let (cw, ch) = tree::client_size(&emu.user, hwnd);
    let rect = Rect::new(0, 0, cw, ch);
    match msg {
        WM_CREATE => {
            set_info(emu, hwnd, ScrollInfo::default());
            0
        }
        WM_PAINT => {
            let si = info(emu, hwnd);
            let en = enabled(emu, hwnd);
            paint_with(emu, hwnd, |emu, hdc, rc| nonclient::draw_scrollbar(emu, hdc, rc, vert, &si, en));
            0
        }
        WM_ERASEBKGND => 1,
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let (x, y) = lp_point(lp);
            let si = info(emu, hwnd);
            let parts = nonclient::scroll_parts(rect, vert, &si);
            if let Some(code) = nonclient::scroll_hit(&parts, vert, Point { x, y }) {
                focus::set_capture(emu, hwnd);
                set_tracking(emu, hwnd, code == SB_HIT_THUMB);
                if code != SB_HIT_THUMB {
                    notify_parent(emu, hwnd, code);
                }
            }
            0
        }
        WM_MOUSEMOVE | WM_LBUTTONUP => {
            let tracking = matches!(tree::win(&emu.user, hwnd).map(|w| &w.ctl), Some(ControlState::ScrollBar(_, true)));
            if tracking {
                let (x, y) = lp_point(lp);
                let mut si = info(emu, hwnd);
                let parts = nonclient::scroll_parts(rect, vert, &si);
                let th = if vert { parts.thumb.height() } else { parts.thumb.width() };
                let pos = nonclient::pos_from_thumb(&parts, vert, &si, if vert { y } else { x } - th / 2);
                si.track = pos;
                set_info(emu, hwnd, si);
                let code = if msg == WM_LBUTTONUP { SB_THUMBPOSITION } else { SB_THUMBTRACK };
                notify_parent(emu, hwnd, code | ((pos as u32 & 0xFFFF) << 16));
            }
            if msg == WM_LBUTTONUP {
                set_tracking(emu, hwnd, false);
                if emu.user.capture == hwnd {
                    focus::release_capture(emu);
                }
                notify_parent(emu, hwnd, SB_ENDSCROLL);
            }
            0
        }
        SBM_SETPOS => {
            let mut si = info(emu, hwnd);
            let old = si.pos;
            apply(&mut si, SIF_POS, 0, 0, 0, wp as i32);
            set_info(emu, hwnd, si);
            if lp != 0 {
                paint::invalidate(emu, hwnd, None, true);
            }
            old as u32
        }
        SBM_GETPOS => info(emu, hwnd).pos as u32,
        SBM_SETRANGE | SBM_SETRANGEREDRAW => {
            let mut si = info(emu, hwnd);
            let old = si.pos;
            apply(&mut si, SIF_RANGE, wp as i32, lp as i32, 0, 0);
            set_info(emu, hwnd, si);
            if msg == SBM_SETRANGEREDRAW {
                paint::invalidate(emu, hwnd, None, true);
            }
            old as u32
        }
        SBM_GETRANGE => {
            let si = info(emu, hwnd);
            if wp != 0 {
                mem::w32(emu, wp, si.min as u32);
            }
            if lp != 0 {
                mem::w32(emu, lp, si.max as u32);
            }
            0
        }
        SBM_SETSCROLLINFO => {
            let mut si = info(emu, hwnd);
            let pos = write_from_struct(emu, &mut si, lp);
            set_info(emu, hwnd, si);
            if wp != 0 {
                paint::invalidate(emu, hwnd, None, true);
            }
            pos as u32
        }
        SBM_GETSCROLLINFO => {
            let si = info(emu, hwnd);
            read_into_struct(emu, &si, lp) as u32
        }
        _ => defproc::def_window_proc(emu, hwnd, msg, wp, lp),
    }
}

/// Applies a guest SCROLLINFO. Returns the new position.
fn write_from_struct(emu: &mut Emu, si: &mut ScrollInfo, p: u32) -> i32 {
    let mask = mem::r32(emu, p + 4);
    let (min, max, page, pos) = (mem::r32(emu, p + 8) as i32, mem::r32(emu, p + 12) as i32, mem::r32(emu, p + 16), mem::r32(emu, p + 20) as i32);
    apply(si, mask, min, max, page, pos)
}

/// Fills a guest SCROLLINFO according to its fMask.
fn read_into_struct(emu: &mut Emu, si: &ScrollInfo, p: u32) -> bool {
    let mask = mem::r32(emu, p + 4);
    if mask & SIF_RANGE != 0 {
        mem::w32(emu, p + 8, si.min as u32);
        mem::w32(emu, p + 12, si.max as u32);
    }
    if mask & SIF_PAGE != 0 {
        mem::w32(emu, p + 16, si.page);
    }
    if mask & SIF_POS != 0 {
        mem::w32(emu, p + 20, si.pos as u32);
    }
    if mask & SIF_TRACKPOS != 0 {
        mem::w32(emu, p + 24, si.track as u32);
    }
    true
}

fn is_ctl(emu: &Emu, hwnd: u32) -> bool {
    class::builtin_kind(&emu.user, hwnd) == Some(super::super::types::InternalProc::ScrollBar)
}

/// Window scroll bar info (SB_HORZ / SB_VERT) or the control's (SB_CTL).
fn bar_get(emu: &mut Emu, hwnd: u32, bar: u32) -> Option<ScrollInfo> {
    match bar {
        SB_CTL if is_ctl(emu, hwnd) => Some(info(emu, hwnd)),
        SB_VERT => tree::win(&emu.user, hwnd).map(|w| w.vscroll),
        SB_HORZ => tree::win(&emu.user, hwnd).map(|w| w.hscroll),
        _ => None,
    }
}

fn bar_set(emu: &mut Emu, hwnd: u32, bar: u32, si: ScrollInfo, redraw: bool) {
    match bar {
        SB_CTL => {
            set_info(emu, hwnd, si);
            if redraw {
                paint::invalidate(emu, hwnd, None, true);
            }
        }
        _ => {
            if let Some(w) = tree::win_mut(&mut emu.user, hwnd) {
                if bar == SB_VERT { w.vscroll = si } else { w.hscroll = si }
                if redraw {
                    w.nc_dirty = true;
                }
            }
        }
    }
}

pub fn api_set_scroll_info(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, bar, p, redraw) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2), c.arg(emu, 3) != 0);
    let Some(mut si) = bar_get(emu, h, bar) else { return ApiResult::Ret(0) };
    let pos = write_from_struct(emu, &mut si, p);
    bar_set(emu, h, bar, si, redraw);
    ApiResult::Ret(pos as u32)
}

pub fn api_get_scroll_info(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, bar, p) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2));
    let Some(si) = bar_get(emu, h, bar) else { return ApiResult::Ret(0) };
    ApiResult::bool(read_into_struct(emu, &si, p))
}

pub fn api_set_scroll_pos(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, bar, pos, redraw) = (c.arg(emu, 0), c.arg(emu, 1), c.arg_i(emu, 2), c.arg(emu, 3) != 0);
    let Some(mut si) = bar_get(emu, h, bar) else { return ApiResult::Ret(0) };
    let old = si.pos;
    apply(&mut si, SIF_POS, 0, 0, 0, pos);
    bar_set(emu, h, bar, si, redraw);
    ApiResult::Ret(old as u32)
}

pub fn api_set_scroll_range(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, bar, min, max, redraw) = (c.arg(emu, 0), c.arg(emu, 1), c.arg_i(emu, 2), c.arg_i(emu, 3), c.arg(emu, 4) != 0);
    let Some(mut si) = bar_get(emu, h, bar) else { return ApiResult::Ret(0) };
    apply(&mut si, SIF_RANGE, min, max, 0, 0);
    bar_set(emu, h, bar, si, redraw);
    ApiResult::Ret(1)
}
