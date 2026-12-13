//! Input: host pointer/key events into thread input queues, non-client pointer handling (caption buttons, window
//! scroll bars), key state, cursor APIs.

use super::constants::*;
use super::nonclient::{self, HT_OKBUTTON, SB_HIT_THUMB};
use super::queue;
use super::types::*;
use super::wndproc::send;
use super::{focus, timer, tree, UserState};
use crate::api::{ApiCall, ApiResult};
use crate::emu::{Emu, InputEvent, PointerAction};
use crate::gwes::{Point, Rect};
use crate::mem;

const KEY_DOWN: u8 = 0x80;
const KEY_TOGGLED: u8 = 0x01;
const KEY_PRESSED_SINCE: u8 = 0x02;

fn pack(x: i32, y: i32) -> u32 {
    (x as u32 & 0xFFFF) | ((y as u32 & 0xFFFF) << 16)
}

fn key_down(u: &UserState, vk: u32) -> bool {
    u.keys.get(vk as usize).is_some_and(|k| k & KEY_DOWN != 0)
}

fn set_key(u: &mut UserState, vk: u32, down: bool) {
    if u.keys.len() < 256 {
        u.keys.resize(256, 0);
    }
    let k = &mut u.keys[(vk & 0xFF) as usize];
    if down {
        if *k & KEY_DOWN == 0 {
            *k ^= KEY_TOGGLED;
        }
        *k |= KEY_DOWN | KEY_PRESSED_SINCE;
    } else {
        *k &= !KEY_DOWN;
    }
    // Left/right variants feed the generic shift/control/alt keys.
    let generic = match vk {
        VK_LSHIFT | VK_RSHIFT => Some(VK_SHIFT),
        VK_LCONTROL | VK_RCONTROL => Some(VK_CONTROL),
        VK_LMENU | VK_RMENU => Some(VK_MENU),
        _ => None,
    };
    if let Some(g) = generic {
        set_key(u, g, down);
    }
}

fn post_input(emu: &mut Emu, hwnd: u32, msg: u32, wp: u32, lp: u32) {
    let Some(tid) = tree::win(&emu.user, hwnd).map(|w| w.tid) else { return };
    let m = Msg { hwnd, msg, wparam: wp, lparam: lp, time: timer::now_tick(emu), pt: emu.user.cursor_pos };
    let q = queue::queue(&mut emu.user, tid);
    if msg == WM_MOUSEMOVE || msg == WM_NCMOUSEMOVE {
        if let Some(last) = q.input.back_mut() {
            if last.msg == msg && last.hwnd == hwnd {
                *last = m;
                return;
            }
        }
    }
    q.input.push_back(m);
}

/// Where pointer input goes, and as which kind of message: (hwnd, client?).
pub fn route_pointer(u: &UserState, pt: Point) -> Option<(u32, i32)> {
    if let Some(t) = u.nc_track {
        return Some((t.hwnd, nonclient::hit_test(u, t.hwnd, pt)));
    }
    if u.capture != 0 && tree::exists(u, u.capture) {
        return Some((u.capture, HTCLIENT));
    }
    let h = tree::window_from_point(u, pt)?;
    let hit = nonclient::hit_test(u, h, pt);
    Some((h, if hit == HTNOWHERE { HTCLIENT } else { hit }))
}

pub fn inject(emu: &mut Emu, ev: InputEvent) {
    match ev {
        InputEvent::Pointer { action, x, y } => {
            let pt = Point { x, y };
            emu.user.cursor_pos = pt;
            match action {
                PointerAction::Down => set_key(&mut emu.user, VK_LBUTTON, true),
                PointerAction::Up => set_key(&mut emu.user, VK_LBUTTON, false),
                PointerAction::Move => {}
            }
            let Some((hwnd, hit)) = route_pointer(&emu.user, pt) else { return };
            // A disabled window gets no pointer input (the press is eaten, as Windows does), unless it holds the
            // capture or tracks a non-client element.
            let tracked = emu.user.nc_track.is_some() || (emu.user.capture != 0 && emu.user.capture == hwnd);
            if !tracked && !tree::is_enabled(&emu.user, hwnd) {
                return;
            }
            let nc = emu.user.nc_track.is_some() || (hit != HTCLIENT && emu.user.capture == 0);
            if nc {
                let msg = match action {
                    PointerAction::Down => WM_NCLBUTTONDOWN,
                    PointerAction::Move => WM_NCMOUSEMOVE,
                    PointerAction::Up => WM_NCLBUTTONUP,
                };
                post_input(emu, hwnd, msg, hit as u32, pack(x, y));
                return;
            }
            let o = tree::client_origin(&emu.user, hwnd);
            let lp = pack(x - o.x, y - o.y);
            let (msg, wp) = match action {
                PointerAction::Down => (WM_LBUTTONDOWN, MK_LBUTTON),
                PointerAction::Move => (WM_MOUSEMOVE, if key_down(&emu.user, VK_LBUTTON) { MK_LBUTTON } else { 0 }),
                PointerAction::Up => (WM_LBUTTONUP, 0),
            };
            post_input(emu, hwnd, msg, wp, lp);
        }
        InputEvent::Key { down, vk, ch } => {
            let was_down = key_down(&emu.user, vk);
            if vk != 0 {
                set_key(&mut emu.user, vk, down);
                if let Some(c) = ch {
                    emu.user.key_chars.insert(vk, c as u32);
                } else if down {
                    emu.user.key_chars.remove(&vk);
                }
            }
            let target = if emu.user.focus != 0 { emu.user.focus } else { emu.user.active };
            if !tree::exists(&emu.user, target) {
                return;
            }
            if vk == 0 {
                if let (true, Some(c)) = (down, ch) {
                    post_input(emu, target, WM_CHAR, c as u32, 1);
                }
                return;
            }
            let lp = if down { 1 | ((was_down as u32) << 30) } else { 0xC000_0001 };
            post_input(emu, target, if down { WM_KEYDOWN } else { WM_KEYUP }, vk, lp);
        }
    }
}

/// The character TranslateMessage produces for a virtual key.
pub fn char_for_key(u: &UserState, vk: u32) -> Option<u32> {
    if let Some(&c) = u.key_chars.get(&vk) {
        return Some(c);
    }
    let shift = key_down(u, VK_SHIFT);
    let caps = u.keys.get(VK_CAPITAL as usize).is_some_and(|k| k & KEY_TOGGLED != 0);
    match vk {
        0x41..=0x5A => Some(if shift ^ caps { vk } else { vk + 0x20 }),
        0x30..=0x39 if !shift => Some(vk),
        VK_NUMPAD0..=VK_NUMPAD9 => Some(vk - VK_NUMPAD0 + 0x30),
        VK_SPACE => Some(0x20),
        VK_RETURN => Some(0x0D),
        VK_BACK => Some(0x08),
        VK_TAB => Some(0x09),
        VK_ESCAPE => Some(0x1B),
        _ => None,
    }
}

fn scroll_bar_screen(u: &UserState, hwnd: u32, vert: bool) -> Option<(Rect, ScrollInfo)> {
    let w = tree::win(u, hwnd)?;
    let (v, h) = nonclient::scrollbar_rects(w);
    let r = if vert { v? } else { h? };
    let wr = tree::window_rect(u, hwnd);
    Some((r.offset(wr.left, wr.top), if vert { w.vscroll } else { w.hscroll }))
}

/// Handles a non-client pointer message on the window's own thread (called by message retrieval).
pub fn handle_nc(emu: &mut Emu, m: Msg) {
    let hwnd = m.hwnd;
    if !tree::exists(&emu.user, hwnd) {
        emu.user.nc_track = None;
        return;
    }
    let pt = Point { x: (m.lparam & 0xFFFF) as i16 as i32, y: (m.lparam >> 16) as i16 as i32 };
    let hit = m.wparam as i32;
    match m.msg {
        WM_NCLBUTTONDOWN => {
            let top = tree::top_level_of(&emu.user, hwnd);
            if top != emu.user.active {
                focus::activate(emu, top, WA_CLICKACTIVE);
            }
            match hit {
                HTCLOSE | HT_OKBUTTON => emu.user.nc_track = Some(NcTrack { hwnd, hit, code: 0, grab: 0 }),
                HTVSCROLL | HTHSCROLL => {
                    let vert = hit == HTVSCROLL;
                    let Some((r, si)) = scroll_bar_screen(&emu.user, hwnd, vert) else { return };
                    let parts = nonclient::scroll_parts(r, vert, &si);
                    let Some(code) = nonclient::scroll_hit(&parts, vert, pt) else { return };
                    let grab = if vert { pt.y - parts.thumb.top } else { pt.x - parts.thumb.left };
                    emu.user.nc_track = Some(NcTrack { hwnd, hit, code, grab });
                    if code != SB_HIT_THUMB {
                        send(emu, hwnd, if vert { WM_VSCROLL } else { WM_HSCROLL }, code, 0);
                    }
                }
                _ => {}
            }
        }
        WM_NCMOUSEMOVE | WM_NCLBUTTONUP => {
            let Some(t) = emu.user.nc_track else { return };
            let up = m.msg == WM_NCLBUTTONUP;
            match t.hit {
                HTVSCROLL | HTHSCROLL => {
                    let vert = t.hit == HTVSCROLL;
                    let msg = if vert { WM_VSCROLL } else { WM_HSCROLL };
                    if t.code == SB_HIT_THUMB {
                        if let Some((r, si)) = scroll_bar_screen(&emu.user, hwnd, vert) {
                            let parts = nonclient::scroll_parts(r, vert, &si);
                            let coord = if vert { pt.y } else { pt.x } - t.grab;
                            let pos = nonclient::pos_from_thumb(&parts, vert, &si, coord);
                            if let Some(w) = tree::win_mut(&mut emu.user, hwnd) {
                                if vert { w.vscroll.track = pos } else { w.hscroll.track = pos }
                            }
                            let code = if up { SB_THUMBPOSITION } else { SB_THUMBTRACK };
                            send(emu, hwnd, msg, code | ((pos as u32 & 0xFFFF) << 16), 0);
                        }
                    }
                    if up {
                        send(emu, hwnd, msg, SB_ENDSCROLL, 0);
                    }
                }
                HTCLOSE | HT_OKBUTTON if up => {
                    if hit == t.hit {
                        if t.hit == HTCLOSE {
                            send(emu, hwnd, WM_CLOSE, 0, 0);
                        } else {
                            send(emu, hwnd, WM_COMMAND, IDOK, 0);
                        }
                    }
                }
                _ => {}
            }
            if up {
                emu.user.nc_track = None;
            }
        }
        _ => {}
    }
}

fn short_ret(v: u16) -> ApiResult {
    ApiResult::Ret(v as i16 as i32 as u32)
}

pub fn api_get_async_key_state(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let vk = c.arg(emu, 0) & 0xFF;
    let k = emu.user.keys.get_mut(vk as usize).map_or(0, |k| {
        let v = *k;
        *k &= !KEY_PRESSED_SINCE;
        v
    });
    let mut r = 0u16;
    if k & KEY_DOWN != 0 {
        r |= 0x8000;
    }
    if k & KEY_PRESSED_SINCE != 0 {
        r |= 1;
    }
    short_ret(r)
}

pub fn api_get_key_state(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let vk = c.arg(emu, 0) & 0xFF;
    let k = emu.user.keys.get(vk as usize).copied().unwrap_or(0);
    short_ret(if k & KEY_DOWN != 0 { 0x8000 } else { 0 } | (k & KEY_TOGGLED) as u16)
}

pub fn api_get_cursor_pos(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let p = c.arg(emu, 0);
    let pt = emu.user.cursor_pos;
    mem::w32(emu, p, pt.x as u32);
    mem::w32(emu, p + 4, pt.y as u32);
    ApiResult::Ret(1)
}

pub fn api_set_cursor_pos(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cursor_pos = Point { x: c.arg_i(emu, 0), y: c.arg_i(emu, 1) };
    ApiResult::Ret(1)
}

pub fn api_set_cursor(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let h = c.arg(emu, 0);
    let old = emu.user.cursor;
    emu.user.cursor = h;
    ApiResult::Ret(old)
}

pub fn api_get_cursor(emu: &mut Emu, _c: &mut ApiCall) -> ApiResult {
    ApiResult::Ret(emu.user.cursor)
}

pub fn api_show_cursor(_emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    // Touch screens have no visible cursor; report the display count as Windows would after the call.
    let _ = c;
    ApiResult::Ret(0)
}

pub fn api_clip_cursor(_emu: &mut Emu, _c: &mut ApiCall) -> ApiResult {
    ApiResult::Ret(1)
}

/// LoadCursorW: stable fake handles per (module, resource).
pub fn api_load_cursor(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (hinst, name) = (c.arg(emu, 0), c.arg(emu, 1));
    let key = if name < 0x10000 { format!("#{name}") } else { mem::wstr(emu, name, Some(256)).to_ascii_uppercase() };
    let n = emu.user.cursors.len() as u32;
    let h = *emu.user.cursors.entry((hinst, key)).or_insert(0x0006_0000 + 4 * (n + 1));
    ApiResult::Ret(h)
}

pub fn api_keybd_event(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    const KEYEVENTF_KEYUP: u32 = 0x0002;
    let (vk, flags) = (c.arg(emu, 0) & 0xFF, c.arg(emu, 2));
    inject(emu, InputEvent::Key { down: flags & KEYEVENTF_KEYUP == 0, vk, ch: None });
    ApiResult::Void
}

pub fn api_mouse_event(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    const MOUSEEVENTF_MOVE: u32 = 0x0001;
    const MOUSEEVENTF_LEFTDOWN: u32 = 0x0002;
    const MOUSEEVENTF_LEFTUP: u32 = 0x0004;
    const MOUSEEVENTF_ABSOLUTE: u32 = 0x8000;
    let (flags, dx, dy) = (c.arg(emu, 0), c.arg_i(emu, 1), c.arg_i(emu, 2));
    let (sw, sh) = crate::gwes::gdi::screen_size(emu);
    let (x, y) = if flags & MOUSEEVENTF_ABSOLUTE != 0 {
        (dx * sw as i32 / 65536, dy * sh as i32 / 65536)
    } else {
        (emu.user.cursor_pos.x + dx, emu.user.cursor_pos.y + dy)
    };
    if flags & MOUSEEVENTF_MOVE != 0 {
        inject(emu, InputEvent::Pointer { action: PointerAction::Move, x, y });
    }
    if flags & MOUSEEVENTF_LEFTDOWN != 0 {
        inject(emu, InputEvent::Pointer { action: PointerAction::Down, x, y });
    }
    if flags & MOUSEEVENTF_LEFTUP != 0 {
        inject(emu, InputEvent::Pointer { action: PointerAction::Up, x, y });
    }
    ApiResult::Void
}
