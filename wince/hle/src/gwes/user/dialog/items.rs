//! Dialog items: GetDlgItem, GetDlgCtrlID, Get/SetDlgItemInt, Get/SetDlgItemTextW, SendDlgItemMessageW,
//! GetNextDlgTabItem, GetNextDlgGroupItem, CheckRadioButton, MapDialogRect, GetDialogBaseUnits.

use super::super::constants::*;
use super::super::controls::ControlState;
use super::super::wndproc::send;
use super::super::{focus, tree, UserState};
use super::create::{map_rect, system_base_units};
use crate::api::{ApiCall, ApiResult};
use crate::emu::Emu;
use crate::gwes::Rect;
use crate::mem;

pub fn dlg_item(u: &UserState, dlg: u32, id: u32) -> u32 {
    tree::win(u, dlg).and_then(|w| w.children.iter().copied().find(|&c| tree::win(u, c).is_some_and(|cw| cw.id == id))).unwrap_or(0)
}

fn usable(u: &UserState, h: u32) -> bool {
    tree::win(u, h).is_some_and(|w| w.style & WS_VISIBLE != 0 && w.style & WS_DISABLED == 0)
}

/// The direct child of `dlg` containing `h` (controls nested in DS_CONTROL children count as their container).
fn direct_child(u: &UserState, dlg: u32, h: u32) -> u32 {
    let mut c = h;
    while c != 0 {
        let p = tree::parent(u, c);
        if p == dlg {
            return c;
        }
        c = p;
    }
    0
}

fn cycle(list: &[u32], from: Option<usize>, prev: bool, ok: impl Fn(u32) -> bool) -> u32 {
    let n = list.len();
    if n == 0 {
        return 0;
    }
    for k in 1..=n {
        let i = match from {
            Some(f) => {
                if prev { (f + n - k % n) % n } else { (f + k) % n }
            }
            None => {
                if prev { n - k } else { k - 1 }
            }
        };
        if ok(list[i]) {
            return list[i];
        }
    }
    0
}

pub fn next_tab_item(u: &UserState, dlg: u32, from: u32, prev: bool) -> u32 {
    let Some(w) = tree::win(u, dlg) else { return 0 };
    let list = w.children.clone();
    let pos = list.iter().position(|&h| h == direct_child(u, dlg, from));
    cycle(&list, pos, prev, |h| usable(u, h) && tree::win(u, h).is_some_and(|w| w.style & WS_TABSTOP != 0))
}

pub fn next_group_item(u: &UserState, dlg: u32, from: u32, prev: bool) -> u32 {
    let Some(w) = tree::win(u, dlg) else { return 0 };
    let list = &w.children;
    let from = direct_child(u, dlg, from);
    let Some(i) = list.iter().position(|&h| h == from) else { return cycle(list, None, prev, |h| usable(u, h)) };
    let grp = |h: u32| tree::win(u, h).is_some_and(|w| w.style & WS_GROUP != 0);
    let mut start = i;
    while start > 0 && !grp(list[start]) {
        start -= 1;
    }
    let mut end = i + 1;
    while end < list.len() && !grp(list[end]) {
        end += 1;
    }
    let group = &list[start..end];
    cycle(group, Some(i - start), prev, |h| usable(u, h))
}

/// Moves the focus to a dialog control, selecting the text of edit controls (as the dialog manager does).
pub fn focus_control(emu: &mut Emu, h: u32) {
    focus::set_focus(emu, h);
    if send(emu, h, WM_GETDLGCODE, 0, 0) & DLGC_HASSETSEL != 0 {
        send(emu, h, EM_SETSEL, 0, 0xFFFF_FFFF);
    }
}

pub fn dialog_base(emu: &mut Emu, dlg: u32) -> (i32, i32) {
    match tree::win(&emu.user, dlg).map(|w| &w.ctl) {
        Some(ControlState::Dialog(d)) if d.base.0 > 0 => d.base,
        _ => system_base_units(emu),
    }
}

/// GetDlgItemInt parsing: optional blanks, an optional '-' when signed, decimal digits.
pub fn parse_int(s: &str, signed: bool) -> Option<i64> {
    let t = s.trim_start();
    let (neg, digits) = match t.strip_prefix('-') {
        Some(rest) if signed => (true, rest),
        _ => (false, t),
    };
    let end = digits.find(|c: char| !c.is_ascii_digit()).unwrap_or(digits.len());
    if end == 0 || !digits[end..].trim().is_empty() {
        return None;
    }
    let v: i64 = digits[..end].parse().ok()?;
    let v = if neg { -v } else { v };
    let ok = if signed { (i32::MIN as i64..=i32::MAX as i64).contains(&v) } else { (0..=u32::MAX as i64).contains(&v) };
    ok.then_some(v)
}

pub fn api_get_dlg_item(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (d, id) = (c.arg(emu, 0), c.arg(emu, 1));
    let h = dlg_item(&emu.user, d, id);
    if h == 0 {
        c.set_last_error(emu, ERROR_INVALID_WINDOW_HANDLE);
    }
    ApiResult::Ret(h)
}

pub fn api_get_dlg_ctrl_id(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let h = c.arg(emu, 0);
    ApiResult::Ret(tree::win(&emu.user, h).map_or(0, |w| if w.style & WS_CHILD != 0 { w.id } else { 0 }))
}

fn item_text(emu: &mut Emu, h: u32) -> String {
    let n = send(emu, h, WM_GETTEXTLENGTH, 0, 0);
    if emu.user.headless {
        return tree::win(&emu.user, h).map_or_else(String::new, |w| w.text.clone());
    }
    let buf = crate::kernel::heap_alloc(emu, 2 * (n + 1), true);
    send(emu, h, WM_GETTEXT, n + 1, buf);
    let s = mem::wstr(emu, buf, Some(n as usize + 1));
    crate::kernel::heap_free(emu, buf);
    s
}

pub fn api_get_dlg_item_int(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    let (d, id, ptr, signed) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2), c.arg(emu, 3) != 0);
    let h = dlg_item(&emu.user, d, id);
    let v = if h != 0 { parse_int(&item_text(emu, h), signed) } else { None };
    if ptr != 0 {
        mem::w32(emu, ptr, v.is_some() as u32);
    }
    ApiResult::Ret(v.unwrap_or(0) as u32)
}

fn set_item_text(emu: &mut Emu, h: u32, s: &str) {
    if emu.user.headless {
        super::super::defproc::set_text(emu, h, s.to_string());
        return;
    }
    let n = s.encode_utf16().count() as u32 + 1;
    let buf = crate::kernel::heap_alloc(emu, 2 * n, true);
    mem::write_wstr(emu, buf, s, None);
    send(emu, h, WM_SETTEXT, 0, buf);
    crate::kernel::heap_free(emu, buf);
}

pub fn api_set_dlg_item_int(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    let (d, id, v, signed) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2), c.arg(emu, 3) != 0);
    let h = dlg_item(&emu.user, d, id);
    if h == 0 {
        return ApiResult::Ret(0);
    }
    let s = if signed { (v as i32).to_string() } else { v.to_string() };
    set_item_text(emu, h, &s);
    ApiResult::Ret(1)
}

pub fn api_get_dlg_item_text(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    let (d, id, buf, max) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2), c.arg(emu, 3));
    let h = dlg_item(&emu.user, d, id);
    if h == 0 {
        if max > 0 {
            mem::w16(emu, buf, 0);
        }
        return ApiResult::Ret(0);
    }
    ApiResult::Ret(send(emu, h, WM_GETTEXT, max, buf))
}

pub fn api_set_dlg_item_text(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    let (d, id, s) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2));
    let h = dlg_item(&emu.user, d, id);
    if h == 0 {
        return ApiResult::Ret(0);
    }
    ApiResult::bool(send(emu, h, WM_SETTEXT, 0, s) != 0)
}

pub fn api_send_dlg_item_message(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    let (d, id, m, w, l) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2), c.arg(emu, 3), c.arg(emu, 4));
    let h = dlg_item(&emu.user, d, id);
    ApiResult::Ret(if h != 0 { send(emu, h, m, w, l) } else { 0 })
}

pub fn api_get_next_dlg_tab_item(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (d, h, prev) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2) != 0);
    ApiResult::Ret(next_tab_item(&emu.user, d, h, prev))
}

pub fn api_get_next_dlg_group_item(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (d, h, prev) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2) != 0);
    ApiResult::Ret(next_group_item(&emu.user, d, h, prev))
}

pub fn api_check_radio_button(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    let (d, first, last, check) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2), c.arg(emu, 3));
    for id in first.min(last)..=first.max(last) {
        let h = dlg_item(&emu.user, d, id);
        if h != 0 {
            send(emu, h, BM_SETCHECK, (id == check) as u32, 0);
        }
    }
    ApiResult::Ret(1)
}

pub fn api_map_dialog_rect(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (d, p) = (c.arg(emu, 0), c.arg(emu, 1));
    let base = dialog_base(emu, d);
    let r = Rect::read(emu, p);
    map_rect(base, r).write(emu, p);
    ApiResult::Ret(1)
}

pub fn api_get_dialog_base_units(emu: &mut Emu, _c: &mut ApiCall) -> ApiResult {
    let (x, y) = system_base_units(emu);
    ApiResult::Ret((x as u32 & 0xFFFF) | ((y as u32 & 0xFFFF) << 16))
}

#[cfg(test)]
mod tests {
    use super::parse_int;

    #[test]
    fn dlg_item_int_parsing() {
        assert_eq!(parse_int("  42", false), Some(42));
        assert_eq!(parse_int("-7", true), Some(-7));
        assert_eq!(parse_int("-7", false), None);
        assert_eq!(parse_int("12x", false), None);
        assert_eq!(parse_int("", false), None);
        assert_eq!(parse_int("99999999999", true), None);
    }
}
