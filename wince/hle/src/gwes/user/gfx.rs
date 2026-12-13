//! Drawing helpers for USER. Everything goes through the gwes::gdi contract; a few DC attributes the contract does
//! not cover (text colour, background mode, font selection, bitmaps) are set by invoking gdi's registered coredll
//! exports directly through the API table. In headless unit tests (`UserState::headless`) all of this is skipped.

use super::constants::*;
use crate::api::{ApiCall, ApiResult};
use crate::emu::Emu;
use crate::gwes::{gdi, Point, Rect};
use crate::{kernel, mem};

/// Calls an HLE export (e.g. gdi's "SelectObject") with `args`, as if the guest called it. None if not registered.
pub fn hle_call(emu: &mut Emu, dll: &'static str, name: &'static str, args: &[u32]) -> Option<u32> {
    if emu.user.headless {
        return None;
    }
    let def = emu.api.get(dll, name)?;
    let mut regs = [0u32; 4];
    for (i, a) in args.iter().take(4).enumerate() {
        regs[i] = *a;
    }
    let mut sp = 0;
    if args.len() > 4 {
        sp = kernel::heap_alloc(emu, 4 * (args.len() as u32 - 4), false);
        for (i, a) in args[4..].iter().enumerate() {
            mem::w32(emu, sp + 4 * i as u32, *a);
        }
    }
    let tid = emu.user.cur_tid;
    let mut c = ApiCall { dll: def.dll, name: def.name, tid, retry: 0, timed_out: false, sp, regs };
    let r = (def.func)(emu, &mut c);
    if sp != 0 {
        kernel::heap_free(emu, sp);
    }
    Some(match r {
        ApiResult::Ret(v) | ApiResult::Ret64(v, _) => v,
        _ => 0,
    })
}

fn coredll(emu: &mut Emu, name: &'static str, args: &[u32]) -> Option<u32> {
    hle_call(emu, "coredll.dll", name, args)
}

pub fn screen_dc(emu: &mut Emu, hwnd: u32, origin: Point, clip: Rect) -> u32 {
    if emu.user.headless {
        return 0;
    }
    gdi::create_screen_dc(emu, hwnd, origin, clip)
}

pub fn release_dc(emu: &mut Emu, hdc: u32) {
    if hdc != 0 && !emu.user.headless {
        gdi::delete_dc(emu, hdc);
    }
}

pub fn invalidate_screen(emu: &mut Emu, r: Rect) {
    if !emu.user.headless && !r.is_empty() {
        gdi::invalidate_screen(emu, r);
    }
}

pub fn sys_color(emu: &Emu, index: u32) -> u32 {
    if emu.user.headless { 0 } else { gdi::sys_color(index) }
}

pub fn fill(emu: &mut Emu, hdc: u32, r: Rect, colorref: u32) {
    if hdc != 0 && !r.is_empty() {
        gdi::fill_rect(emu, hdc, r, colorref);
    }
}

pub fn fill_sys(emu: &mut Emu, hdc: u32, r: Rect, color_index: u32) {
    if hdc != 0 && !r.is_empty() {
        gdi::fill_rect_brush(emu, hdc, r, color_index + 1);
    }
}

pub fn fill_brush(emu: &mut Emu, hdc: u32, r: Rect, brush: u32) -> bool {
    if hdc == 0 || r.is_empty() || brush == 0 {
        return false;
    }
    gdi::fill_rect_brush(emu, hdc, r, brush)
}

/// A one-pixel frame.
pub fn frame(emu: &mut Emu, hdc: u32, r: Rect, colorref: u32) {
    fill(emu, hdc, Rect::new(r.left, r.top, r.right, r.top + 1), colorref);
    fill(emu, hdc, Rect::new(r.left, r.bottom - 1, r.right, r.bottom), colorref);
    fill(emu, hdc, Rect::new(r.left, r.top, r.left + 1, r.bottom), colorref);
    fill(emu, hdc, Rect::new(r.right - 1, r.top, r.right, r.bottom), colorref);
}

pub fn edge(emu: &mut Emu, hdc: u32, r: Rect, edge_kind: u32, flags: u32) {
    if hdc != 0 && !r.is_empty() {
        gdi::draw_edge(emu, hdc, r, edge_kind, flags);
    }
}

pub fn text(emu: &mut Emu, hdc: u32, s: &str, r: Rect, format: u32) {
    if hdc != 0 && !s.is_empty() {
        let mut rr = r;
        gdi::draw_text(emu, hdc, s, &mut rr, format);
    }
}

/// Size of `s` drawn with `font` (DT_CALCRECT; `width` limits word-wrapped text). Headless: 6x13 cells.
pub fn measure(emu: &mut Emu, font: u32, s: &str, format: u32, width: i32) -> (i32, i32) {
    if emu.user.headless {
        let n = s.chars().count() as i32;
        return (n * 6, 13);
    }
    let dc = gdi::create_screen_dc(emu, 0, Point::default(), Rect::default());
    let old = select_font(emu, dc, font);
    let mut r = Rect::new(0, 0, if width > 0 { width } else { 0x7FFF }, 0);
    let probe = if s.is_empty() { " " } else { s };
    let h = gdi::draw_text(emu, dc, probe, &mut r, format | DT_CALCRECT);
    let _ = old;
    gdi::delete_dc(emu, dc);
    (if s.is_empty() { 0 } else { r.width() }, h.max(r.height()))
}

pub fn set_text_color(emu: &mut Emu, hdc: u32, c: u32) -> u32 {
    if hdc == 0 { 0 } else { coredll(emu, "SetTextColor", &[hdc, c]).unwrap_or(0) }
}

pub fn set_bk_color(emu: &mut Emu, hdc: u32, c: u32) -> u32 {
    if hdc == 0 { 0 } else { coredll(emu, "SetBkColor", &[hdc, c]).unwrap_or(0) }
}

pub fn set_bk_mode(emu: &mut Emu, hdc: u32, mode: u32) -> u32 {
    if hdc == 0 { 0 } else { coredll(emu, "SetBkMode", &[hdc, mode]).unwrap_or(0) }
}

/// Selects `font` (0 = leave the DC's font). Returns the previous font.
pub fn select_font(emu: &mut Emu, hdc: u32, font: u32) -> u32 {
    if hdc == 0 || font == 0 { 0 } else { coredll(emu, "SelectObject", &[hdc, font]).unwrap_or(0) }
}

pub fn select_object(emu: &mut Emu, hdc: u32, obj: u32) -> u32 {
    if hdc == 0 || obj == 0 { 0 } else { coredll(emu, "SelectObject", &[hdc, obj]).unwrap_or(0) }
}

/// GetSysColorBrush, or the COLOR_xxx + 1 pseudo-brush FillRect also accepts.
pub fn sys_brush(emu: &mut Emu, index: u32) -> u32 {
    coredll(emu, "GetSysColorBrush", &[index]).filter(|&b| b != 0).unwrap_or(index + 1)
}

/// Creates a font from a face name and pixel height (negative = character height, LOGFONT semantics).
pub fn create_font(emu: &mut Emu, face: &str, height: i32, weight: i32, italic: bool, charset: u8) -> u32 {
    if emu.user.headless {
        return 0;
    }
    let lf = kernel::heap_alloc(emu, LOGFONTW_SIZE, true);
    if lf == 0 {
        return 0;
    }
    mem::w32(emu, lf, height as u32);
    mem::w32(emu, lf + 16, weight as u32);
    mem::w8(emu, lf + 20, italic as u32);
    mem::w8(emu, lf + 23, charset as u32);
    mem::write_wstr(emu, lf + 28, face, Some(LF_FACESIZE));
    let f = coredll(emu, "CreateFontIndirectW", &[lf]).unwrap_or(0);
    kernel::heap_free(emu, lf);
    f
}

/// (width, height) of a bitmap handle.
pub fn bitmap_size(emu: &mut Emu, hbmp: u32) -> Option<(i32, i32)> {
    if emu.user.headless || hbmp == 0 {
        return None;
    }
    let buf = kernel::heap_alloc(emu, BITMAP_SIZE, true);
    let n = coredll(emu, "GetObjectW", &[hbmp, BITMAP_SIZE, buf]).unwrap_or(0);
    let r = if n >= 12 { Some((mem::r32(emu, buf + 4) as i32, mem::r32(emu, buf + 8) as i32)) } else { None };
    kernel::heap_free(emu, buf);
    r
}

/// Draws a bitmap at (x, y) of `hdc` (logical coordinates).
pub fn blit_bitmap(emu: &mut Emu, hdc: u32, hbmp: u32, x: i32, y: i32) {
    let Some((w, h)) = bitmap_size(emu, hbmp) else { return };
    let Some(mdc) = coredll(emu, "CreateCompatibleDC", &[hdc]).filter(|&d| d != 0) else { return };
    let old = select_object(emu, mdc, hbmp);
    coredll(emu, "BitBlt", &[hdc, x as u32, y as u32, w as u32, h as u32, mdc, 0, 0, SRCCOPY]);
    select_object(emu, mdc, old);
    coredll(emu, "DeleteDC", &[mdc]);
}

pub fn delete_object(emu: &mut Emu, obj: u32) {
    if obj != 0 {
        coredll(emu, "DeleteObject", &[obj]);
    }
}
