//! USER atoms (RegisterWindowMessageW, RegisterClipboardFormatW), the clipboard (no data), GetSystemMetrics, the
//! RECT helpers and the common file dialogs (unsupported: FALSE).

use super::constants::*;
use super::UserState;
use crate::api::{ApiCall, ApiResult};
use crate::emu::Emu;
use crate::gwes::{gdi, Rect};
use crate::mem;

/// Adds (or finds) a string atom; case-insensitive. Ids start at ATOM_FIRST.
pub fn atom_add(u: &mut UserState, s: &str) -> u32 {
    if let Some(i) = u.atoms.iter().position(|a| a.eq_ignore_ascii_case(s)) {
        return ATOM_FIRST + i as u32;
    }
    u.atoms.push(s.to_string());
    ATOM_FIRST + u.atoms.len() as u32 - 1
}

pub fn atom_name(u: &UserState, atom: u32) -> Option<String> {
    atom.checked_sub(ATOM_FIRST).and_then(|i| u.atoms.get(i as usize)).cloned()
}

pub fn api_register_window_message(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let p = c.arg(emu, 0);
    if p == 0 {
        return ApiResult::Ret(0);
    }
    let s = mem::wstr(emu, p, Some(256));
    if s.is_empty() {
        return ApiResult::Ret(0);
    }
    ApiResult::Ret(atom_add(&mut emu.user, &s))
}

pub fn api_register_clipboard_format(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    api_register_window_message(emu, c)
}

pub fn api_get_clipboard_format_name(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (fmt, buf, cch) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2));
    match atom_name(&emu.user, fmt) {
        Some(n) if cch > 0 => ApiResult::Ret(mem::write_wstr(emu, buf, &n, Some(cch as usize)) as u32),
        _ => ApiResult::Ret(0),
    }
}

/// The emulated clipboard never holds data.
pub fn api_is_clipboard_format_available(_emu: &mut Emu, _c: &mut ApiCall) -> ApiResult {
    ApiResult::Ret(0)
}

pub fn system_metric(emu: &Emu, index: u32) -> i32 {
    let (w, h) = gdi::screen_size(emu);
    let (w, h) = (w as i32, h as i32);
    match index {
        SM_CXSCREEN | SM_CXFULLSCREEN | SM_CXVIRTUALSCREEN => w,
        SM_CYSCREEN | SM_CYVIRTUALSCREEN => h,
        SM_CYFULLSCREEN => h - METRIC_CAPTION,
        SM_CXVSCROLL | SM_CYHSCROLL | SM_CYVSCROLL | SM_CXHSCROLL => METRIC_SCROLL,
        SM_CYCAPTION => METRIC_CAPTION,
        SM_CXBORDER | SM_CYBORDER => METRIC_BORDER,
        SM_CXDLGFRAME | SM_CYDLGFRAME => METRIC_DLGFRAME,
        SM_CXICON | SM_CYICON | SM_CXCURSOR | SM_CYCURSOR | SM_CXICONSPACING | SM_CYICONSPACING => METRIC_ICON,
        SM_CXSMICON | SM_CYSMICON => METRIC_SMICON,
        SM_CYMENU => METRIC_MENU,
        SM_CXEDGE | SM_CYEDGE => METRIC_EDGE,
        SM_CXDOUBLECLK | SM_CYDOUBLECLK => METRIC_DOUBLECLK,
        SM_CMONITORS => 1,
        SM_MOUSEPRESENT | SM_DEBUG | SM_XVIRTUALSCREEN | SM_YVIRTUALSCREEN => 0,
        _ => 0,
    }
}

pub fn api_get_system_metrics(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let i = c.arg(emu, 0);
    ApiResult::Ret(system_metric(emu, i) as u32)
}

/// Writes `s` to a WCHAR buffer of `bytes` bytes; FALSE (ERROR_INSUFFICIENT_BUFFER) when it does not fit.
fn spi_string(emu: &mut Emu, c: &mut ApiCall, buf: u32, bytes: u32, s: &str) -> ApiResult {
    let need = (s.encode_utf16().count() + 1) * 2;
    if buf == 0 || (bytes as usize) < need {
        c.set_last_error(emu, ERROR_INSUFFICIENT_BUFFER);
        return ApiResult::Ret(0);
    }
    mem::write_wstr(emu, buf, s, None);
    ApiResult::Ret(1)
}

/// SystemParametersInfoW(uiAction, uiParam, pvParam, fWinIni): the work area (the whole screen: no taskbar),
/// the platform type and the OEM info string (the device profile's oemInfo).
pub fn api_system_parameters_info(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (action, param, pv) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2));
    match action {
        SPI_GETWORKAREA if pv != 0 => {
            let (w, h) = gdi::screen_size(emu);
            Rect { left: 0, top: 0, right: w as i32, bottom: h as i32 }.write(emu, pv);
            ApiResult::Ret(1)
        }
        SPI_SETWORKAREA => ApiResult::Ret(1),
        SPI_GETPLATFORMTYPE => spi_string(emu, c, pv, param, PLATFORM_TYPE_GENERIC),
        SPI_GETOEMINFO => {
            let oem = emu.cfg.oem_info.clone();
            spi_string(emu, c, pv, param, &oem)
        }
        _ => {
            emu.log(crate::platform::LogLevel::Debug, "user", &format!("SystemParametersInfoW: action {action} is not supported"));
            c.set_last_error(emu, ERROR_INVALID_PARAMETER);
            ApiResult::Ret(0)
        }
    }
}

/// GetOpenFileNameW / GetSaveFileNameW: no file dialog UI; the user "cancels".
pub fn api_get_file_name(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.log(crate::platform::LogLevel::Warn, "user", &format!("{}: common file dialogs are not supported", c.name));
    ApiResult::Ret(0)
}

// ── RECT helpers ──

fn rd(emu: &mut Emu, p: u32) -> Option<Rect> {
    if p == 0 { None } else { Some(Rect::read(emu, p)) }
}

pub fn api_copy_rect(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (d, s) = (c.arg(emu, 0), c.arg(emu, 1));
    match (d, rd(emu, s)) {
        (d, Some(r)) if d != 0 => {
            r.write(emu, d);
            ApiResult::Ret(1)
        }
        _ => ApiResult::Ret(0),
    }
}

pub fn api_equal_rect(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (a, b) = (c.arg(emu, 0), c.arg(emu, 1));
    let (a, b) = (rd(emu, a), rd(emu, b));
    ApiResult::bool(a.is_some() && a == b)
}

pub fn api_inflate_rect(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (p, dx, dy) = (c.arg(emu, 0), c.arg_i(emu, 1), c.arg_i(emu, 2));
    let Some(r) = rd(emu, p) else { return ApiResult::Ret(0) };
    Rect::new(r.left - dx, r.top - dy, r.right + dx, r.bottom + dy).write(emu, p);
    ApiResult::Ret(1)
}

/// IntersectRect: an empty intersection stores an all-zero rectangle and returns FALSE.
pub fn intersect(a: &Rect, b: &Rect) -> Option<Rect> {
    if a.is_empty() || b.is_empty() {
        return None;
    }
    let r = a.intersect(b);
    (!r.is_empty()).then_some(r)
}

pub fn api_intersect_rect(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (d, a, b) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2));
    let (Some(a), Some(b)) = (rd(emu, a), rd(emu, b)) else { return ApiResult::Ret(0) };
    let r = intersect(&a, &b);
    r.unwrap_or_default().write(emu, d);
    ApiResult::bool(r.is_some())
}

/// UnionRect: empty inputs are ignored.
pub fn union(a: &Rect, b: &Rect) -> Rect {
    match (a.is_empty(), b.is_empty()) {
        (true, true) => Rect::default(),
        (true, false) => *b,
        (false, true) => *a,
        _ => a.union(b),
    }
}

pub fn api_union_rect(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (d, a, b) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2));
    let (Some(a), Some(b)) = (rd(emu, a), rd(emu, b)) else { return ApiResult::Ret(0) };
    let r = union(&a, &b);
    r.write(emu, d);
    ApiResult::bool(!r.is_empty())
}

/// SubtractRect: only when `b` removes a whole side of `a` does the result shrink.
pub fn subtract(a: &Rect, b: &Rect) -> Rect {
    let i = a.intersect(b);
    if i.is_empty() {
        return *a;
    }
    let mut r = *a;
    if i.left == a.left && i.right == a.right {
        if i.top == a.top {
            r.top = i.bottom;
        } else if i.bottom == a.bottom {
            r.bottom = i.top;
        }
    } else if i.top == a.top && i.bottom == a.bottom {
        if i.left == a.left {
            r.left = i.right;
        } else if i.right == a.right {
            r.right = i.left;
        }
    }
    if r.is_empty() { Rect::default() } else { r }
}

pub fn api_subtract_rect(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (d, a, b) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2));
    let (Some(a), Some(b)) = (rd(emu, a), rd(emu, b)) else { return ApiResult::Ret(0) };
    let r = subtract(&a, &b);
    r.write(emu, d);
    ApiResult::bool(!r.is_empty())
}

pub fn api_is_rect_empty(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let p = c.arg(emu, 0);
    ApiResult::bool(rd(emu, p).is_none_or(|r| r.is_empty()))
}

pub fn api_offset_rect(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (p, dx, dy) = (c.arg(emu, 0), c.arg_i(emu, 1), c.arg_i(emu, 2));
    let Some(r) = rd(emu, p) else { return ApiResult::Ret(0) };
    r.offset(dx, dy).write(emu, p);
    ApiResult::Ret(1)
}

/// PtInRect(const RECT*, POINT): the POINT is passed by value in R1 (x) and R2 (y).
pub fn api_pt_in_rect(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (p, x, y) = (c.arg(emu, 0), c.arg_i(emu, 1), c.arg_i(emu, 2));
    ApiResult::bool(rd(emu, p).is_some_and(|r| r.contains(x, y)))
}

pub fn api_set_rect(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (p, l, t, r, b) = (c.arg(emu, 0), c.arg_i(emu, 1), c.arg_i(emu, 2), c.arg_i(emu, 3), c.arg_i(emu, 4));
    if p == 0 {
        return ApiResult::Ret(0);
    }
    Rect::new(l, t, r, b).write(emu, p);
    ApiResult::Ret(1)
}

pub fn api_set_rect_empty(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let p = c.arg(emu, 0);
    if p == 0 {
        return ApiResult::Ret(0);
    }
    Rect::default().write(emu, p);
    ApiResult::Ret(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_helpers() {
        let a = Rect::new(0, 0, 10, 10);
        assert_eq!(intersect(&a, &Rect::new(5, 5, 20, 20)), Some(Rect::new(5, 5, 10, 10)));
        assert_eq!(intersect(&a, &Rect::new(10, 0, 20, 10)), None);
        assert_eq!(union(&Rect::default(), &a), a);
        assert_eq!(subtract(&a, &Rect::new(0, 0, 10, 4)), Rect::new(0, 4, 10, 10));
        assert_eq!(subtract(&a, &Rect::new(2, 2, 4, 4)), a);
        assert_eq!(subtract(&a, &Rect::new(-1, -1, 11, 11)), Rect::default());
    }

    #[test]
    fn atoms_are_case_insensitive_and_stable() {
        let mut u = UserState::default();
        let a = atom_add(&mut u, "MyMessage");
        assert!(a >= 0xC000);
        assert_eq!(atom_add(&mut u, "mymessage"), a);
        assert_ne!(atom_add(&mut u, "Other"), a);
        assert_eq!(atom_name(&u, a).as_deref(), Some("MyMessage"));
    }
}
