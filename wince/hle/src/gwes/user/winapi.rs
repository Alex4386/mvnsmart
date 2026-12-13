//! Window queries and attributes: GetParent, GetWindow, IsChild, IsWindow*, EnableWindow, Get/SetWindowLongW,
//! window text, rectangles and coordinate mapping, FindWindowW, CallWindowProcW, WindowFromPoint, EnumWindows.

use super::class::{class_of, read_class_ref, ClassRef};
use super::constants::*;
use super::wndproc::{call_proc, proc_addr, resolve_proc, send};
use super::{focus, paint, tree, UserState};
use crate::api::{ApiCall, ApiResult};
use crate::emu::Emu;
use crate::gwes::{Point, Rect};
use crate::{kernel, mem};

/// GetDesktopWindow(): a pseudo window standing for the whole screen.
pub const DESKTOP_HWND: u32 = 0x0003_0000;

fn arg_hwnd_ok(emu: &mut Emu, c: &ApiCall, hwnd: u32) -> bool {
    let ok = tree::exists(&emu.user, hwnd);
    if !ok {
        c.set_last_error(emu, ERROR_INVALID_WINDOW_HANDLE);
    }
    ok
}

pub fn api_get_parent(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let hwnd = c.arg(emu, 0);
    let Some(w) = tree::win(&emu.user, hwnd) else { return ApiResult::Ret(0) };
    ApiResult::Ret(if w.style & WS_CHILD != 0 { w.parent } else { w.owner })
}

pub fn get_window(u: &UserState, hwnd: u32, cmd: u32) -> u32 {
    let Some(w) = tree::win(u, hwnd) else { return 0 };
    let sibs = tree::siblings(u, hwnd);
    let pos = sibs.iter().position(|&h| h == hwnd);
    match cmd {
        GW_HWNDFIRST => sibs.first().copied().unwrap_or(0),
        GW_HWNDLAST => sibs.last().copied().unwrap_or(0),
        GW_HWNDNEXT => pos.and_then(|i| sibs.get(i + 1)).copied().unwrap_or(0),
        GW_HWNDPREV => pos.and_then(|i| i.checked_sub(1)).map_or(0, |i| sibs[i]),
        GW_OWNER => w.owner,
        GW_CHILD => w.children.first().copied().unwrap_or(0),
        _ => 0,
    }
}

pub fn api_get_window(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (hwnd, cmd) = (c.arg(emu, 0), c.arg(emu, 1));
    ApiResult::Ret(get_window(&emu.user, hwnd, cmd))
}

pub fn api_is_child(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (p, h) = (c.arg(emu, 0), c.arg(emu, 1));
    ApiResult::bool(tree::is_child(&emu.user, p, h))
}

pub fn api_is_window(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let h = c.arg(emu, 0);
    ApiResult::bool(tree::win(&emu.user, h).is_some_and(|w| !w.destroying) || h == DESKTOP_HWND)
}

pub fn api_is_window_visible(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let h = c.arg(emu, 0);
    ApiResult::bool(tree::is_visible(&emu.user, h))
}

pub fn api_is_window_enabled(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let h = c.arg(emu, 0);
    ApiResult::bool(tree::is_enabled(&emu.user, h))
}

/// EnableWindow semantics. Returns true if the window was disabled before.
pub fn enable_window(emu: &mut Emu, hwnd: u32, enable: bool) -> bool {
    let Some(w) = tree::win_mut(&mut emu.user, hwnd) else { return false };
    let was_disabled = w.style & WS_DISABLED != 0;
    if was_disabled == !enable {
        return was_disabled;
    }
    if enable {
        w.style &= !WS_DISABLED;
    } else {
        w.style |= WS_DISABLED;
    }
    if !enable && (emu.user.focus == hwnd || tree::is_child(&emu.user, hwnd, emu.user.focus)) {
        focus::set_focus(emu, 0);
    }
    if !enable && emu.user.capture == hwnd {
        focus::release_capture(emu);
    }
    send(emu, hwnd, WM_ENABLE, enable as u32, 0);
    paint::invalidate(emu, hwnd, None, true);
    paint::invalidate_frame(emu, hwnd);
    was_disabled
}

pub fn api_enable_window(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    let (h, en) = (c.arg(emu, 0), c.arg(emu, 1) != 0);
    ApiResult::bool(enable_window(emu, h, en))
}

/// Get/SetWindowLongW. None = invalid index.
pub fn window_long(emu: &mut Emu, hwnd: u32, idx: i32, set: Option<u32>) -> Option<u32> {
    let w = tree::win(&emu.user, hwnd)?;
    let (p, parent, owner, child) = (w.proc_, w.parent, w.owner, w.style & WS_CHILD != 0);
    let old = match idx {
        GWL_WNDPROC => proc_addr(emu, p),
        GWL_HINSTANCE => w.hinstance,
        GWL_HWNDPARENT => {
            if child { parent } else { owner }
        }
        GWL_ID => w.id,
        GWL_STYLE => w.style,
        GWL_EXSTYLE => w.ex_style,
        GWL_USERDATA => w.userdata,
        i if i >= 0 && (i as usize) + 4 <= w.extra.len() => {
            let i = i as usize;
            u32::from_le_bytes(w.extra[i..i + 4].try_into().unwrap())
        }
        _ => return None,
    };
    let Some(v) = set else { return Some(old) };
    let newp = if idx == GWL_WNDPROC { Some(resolve_proc(emu, v)) } else { None };
    let w = tree::win_mut(&mut emu.user, hwnd)?;
    match idx {
        GWL_WNDPROC => w.proc_ = newp.unwrap(),
        GWL_HINSTANCE => w.hinstance = v,
        GWL_HWNDPARENT => {
            if !child {
                w.owner = v;
            }
        }
        GWL_ID => w.id = v,
        GWL_STYLE => {
            w.style = v;
            w.nc_dirty = true;
        }
        GWL_EXSTYLE => {
            w.ex_style = v;
            w.nc_dirty = true;
        }
        GWL_USERDATA => w.userdata = v,
        i => {
            let i = i as usize;
            w.extra[i..i + 4].copy_from_slice(&v.to_le_bytes());
        }
    }
    if idx == GWL_STYLE || idx == GWL_EXSTYLE {
        paint::invalidate(emu, hwnd, None, true);
    }
    Some(old)
}

pub fn api_get_window_long(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, i) = (c.arg(emu, 0), c.arg_i(emu, 1));
    if !arg_hwnd_ok(emu, c, h) {
        return ApiResult::Ret(0);
    }
    match window_long(emu, h, i, None) {
        Some(v) => ApiResult::Ret(v),
        None => {
            c.set_last_error(emu, ERROR_INVALID_INDEX);
            ApiResult::Ret(0)
        }
    }
}

pub fn api_set_window_long(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, i, v) = (c.arg(emu, 0), c.arg_i(emu, 1), c.arg(emu, 2));
    if !arg_hwnd_ok(emu, c, h) {
        return ApiResult::Ret(0);
    }
    match window_long(emu, h, i, Some(v)) {
        Some(old) => ApiResult::Ret(old),
        None => {
            c.set_last_error(emu, ERROR_INVALID_INDEX);
            ApiResult::Ret(0)
        }
    }
}

pub fn api_get_window_text(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    let (h, buf, max) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2));
    if !arg_hwnd_ok(emu, c, h) || max == 0 {
        return ApiResult::Ret(0);
    }
    if tree::win(&emu.user, h).unwrap().tid != c.tid {
        let t = tree::win(&emu.user, h).unwrap().text.clone();
        return ApiResult::Ret(mem::write_wstr(emu, buf, &t, Some(max as usize)) as u32);
    }
    ApiResult::Ret(send(emu, h, WM_GETTEXT, max, buf))
}

pub fn api_get_window_text_length(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    let h = c.arg(emu, 0);
    if !arg_hwnd_ok(emu, c, h) {
        return ApiResult::Ret(0);
    }
    if tree::win(&emu.user, h).unwrap().tid != c.tid {
        return ApiResult::Ret(tree::win(&emu.user, h).unwrap().text.encode_utf16().count() as u32);
    }
    ApiResult::Ret(send(emu, h, WM_GETTEXTLENGTH, 0, 0))
}

pub fn api_set_window_text(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    let (h, s) = (c.arg(emu, 0), c.arg(emu, 1));
    if !arg_hwnd_ok(emu, c, h) {
        return ApiResult::Ret(0);
    }
    ApiResult::bool(send(emu, h, WM_SETTEXT, 0, s) != 0)
}

fn screen_or_window_rect(emu: &Emu, hwnd: u32, client: bool) -> Option<Rect> {
    if hwnd == DESKTOP_HWND {
        return Some(paint::screen_rect(emu));
    }
    tree::win(&emu.user, hwnd)?;
    Some(if client {
        let (w, h) = tree::client_size(&emu.user, hwnd);
        Rect::new(0, 0, w, h)
    } else {
        tree::window_rect(&emu.user, hwnd)
    })
}

pub fn api_get_window_rect(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, p) = (c.arg(emu, 0), c.arg(emu, 1));
    let Some(r) = screen_or_window_rect(emu, h, false) else {
        c.set_last_error(emu, ERROR_INVALID_WINDOW_HANDLE);
        return ApiResult::Ret(0);
    };
    r.write(emu, p);
    ApiResult::Ret(1)
}

pub fn api_get_client_rect(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, p) = (c.arg(emu, 0), c.arg(emu, 1));
    let Some(r) = screen_or_window_rect(emu, h, true) else {
        c.set_last_error(emu, ERROR_INVALID_WINDOW_HANDLE);
        return ApiResult::Ret(0);
    };
    r.write(emu, p);
    ApiResult::Ret(1)
}

/// Screen position of a window's client origin; 0 / the desktop window = the screen origin.
pub fn origin_of(u: &UserState, hwnd: u32) -> Point {
    if hwnd == 0 || hwnd == DESKTOP_HWND { Point::default() } else { tree::client_origin(u, hwnd) }
}

pub fn api_map_window_points(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (from, to, pts, n) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2), c.arg(emu, 3));
    let (a, b) = (origin_of(&emu.user, from), origin_of(&emu.user, to));
    let (dx, dy) = (a.x - b.x, a.y - b.y);
    for i in 0..n.min(0x10000) {
        let p = pts + 8 * i;
        let x = mem::r32(emu, p) as i32 + dx;
        let y = mem::r32(emu, p + 4) as i32 + dy;
        mem::w32(emu, p, x as u32);
        mem::w32(emu, p + 4, y as u32);
    }
    ApiResult::Ret((dx as u32 & 0xFFFF) | ((dy as u32 & 0xFFFF) << 16))
}

fn shift_point(emu: &mut Emu, p: u32, dx: i32, dy: i32) {
    let x = mem::r32(emu, p) as i32 + dx;
    let y = mem::r32(emu, p + 4) as i32 + dy;
    mem::w32(emu, p, x as u32);
    mem::w32(emu, p + 4, y as u32);
}

pub fn api_client_to_screen(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, p) = (c.arg(emu, 0), c.arg(emu, 1));
    if !tree::exists(&emu.user, h) && h != DESKTOP_HWND {
        return ApiResult::Ret(0);
    }
    let o = origin_of(&emu.user, h);
    shift_point(emu, p, o.x, o.y);
    ApiResult::Ret(1)
}

pub fn api_screen_to_client(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, p) = (c.arg(emu, 0), c.arg(emu, 1));
    if !tree::exists(&emu.user, h) && h != DESKTOP_HWND {
        return ApiResult::Ret(0);
    }
    let o = origin_of(&emu.user, h);
    shift_point(emu, p, -o.x, -o.y);
    ApiResult::Ret(1)
}

pub fn find_window(u: &UserState, class: Option<&ClassRef>, title: Option<&str>) -> u32 {
    for &h in &u.top_level {
        let w = tree::win(u, h).unwrap();
        if w.destroying {
            continue;
        }
        if let Some(cr) = class {
            let Some(cls) = class_of(u, w.class) else { continue };
            let ok = match cr {
                ClassRef::Name(n) => cls.name.eq_ignore_ascii_case(n),
                ClassRef::Atom(a) => cls.atom == *a,
            };
            if !ok {
                continue;
            }
        }
        // Window names compare case-insensitively, like class names.
        if title.is_some_and(|t| t != w.text && t.to_lowercase() != w.text.to_lowercase()) {
            continue;
        }
        return h;
    }
    0
}

pub fn api_find_window(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (pc, pt) = (c.arg(emu, 0), c.arg(emu, 1));
    let class = if pc != 0 { Some(read_class_ref(emu, pc)) } else { None };
    let title = if pt != 0 { Some(mem::wstr(emu, pt, None)) } else { None };
    ApiResult::Ret(find_window(&emu.user, class.as_ref(), title.as_deref()))
}

pub fn api_call_window_proc(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    let a: Vec<u32> = (0..5).map(|i| c.arg(emu, i)).collect();
    let p = resolve_proc(emu, a[0]);
    ApiResult::Ret(call_proc(emu, p, a[1], a[2], a[3], a[4]))
}

pub fn api_window_from_point(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let pt = Point { x: c.arg_i(emu, 0), y: c.arg_i(emu, 1) };
    ApiResult::Ret(tree::window_from_point(&emu.user, pt).unwrap_or(0))
}

pub fn api_child_window_from_point(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let h = c.arg(emu, 0);
    let pt = Point { x: c.arg_i(emu, 1), y: c.arg_i(emu, 2) };
    ApiResult::Ret(tree::child_from_point(&emu.user, h, pt))
}

pub fn api_enum_windows(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (f, lp) = (c.arg(emu, 0), c.arg(emu, 1));
    for h in emu.user.top_level.clone() {
        if tree::exists(&emu.user, h) && kernel::call_guest(emu, f, &[h, lp]) == 0 {
            break;
        }
    }
    ApiResult::Ret(1)
}

pub fn api_get_desktop_window(_emu: &mut Emu, _c: &mut ApiCall) -> ApiResult {
    ApiResult::Ret(DESKTOP_HWND)
}
