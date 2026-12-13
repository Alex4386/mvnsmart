//! DefWindowProcW.

use super::class::class_of;
use super::constants::*;
use super::create::destroy_window;
use super::wndproc::{send, word_at};
use super::{focus, gfx, nonclient, paint, tree};
use crate::api::{ApiCall, ApiResult};
use crate::emu::Emu;
use crate::gwes::{Point, Rect};
use crate::mem;

fn lparam_point(lp: u32) -> Point {
    Point { x: (lp & 0xFFFF) as i16 as i32, y: (lp >> 16) as i16 as i32 }
}

/// Text get/set shared by DefWindowProc and the controls.
pub fn get_text(emu: &mut Emu, hwnd: u32, max: u32, buf: u32) -> u32 {
    let Some(t) = tree::win(&emu.user, hwnd).map(|w| w.text.clone()) else { return 0 };
    if max == 0 || buf == 0 {
        return 0;
    }
    mem::write_wstr(emu, buf, &t, Some(max as usize)) as u32
}

pub fn text_len(emu: &Emu, hwnd: u32) -> u32 {
    tree::win(&emu.user, hwnd).map_or(0, |w| w.text.encode_utf16().count() as u32)
}

pub fn set_text(emu: &mut Emu, hwnd: u32, s: String) {
    if let Some(w) = tree::win_mut(&mut emu.user, hwnd) {
        w.text = s;
        if w.style & WS_CAPTION == WS_CAPTION {
            w.nc_dirty = true;
        }
    }
}

/// Default WM_CTLCOLOR* handling: system colours, returns a brush.
pub fn ctl_color(emu: &mut Emu, msg: u32, hdc: u32) -> u32 {
    let (bk, fg) = match msg {
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => (COLOR_WINDOW, COLOR_WINDOWTEXT),
        WM_CTLCOLORSTATIC => (COLOR_STATIC, COLOR_STATICTEXT),
        _ => (COLOR_BTNFACE, COLOR_BTNTEXT),
    };
    let c = gfx::sys_color(emu, fg);
    gfx::set_text_color(emu, hdc, c);
    let b = gfx::sys_color(emu, bk);
    gfx::set_bk_color(emu, hdc, b);
    gfx::sys_brush(emu, bk)
}

pub fn def_window_proc(emu: &mut Emu, hwnd: u32, msg: u32, wp: u32, lp: u32) -> u32 {
    if !tree::exists(&emu.user, hwnd) {
        return 0;
    }
    match msg {
        WM_PAINT => {
            let (hdc, _, _) = paint::begin(emu, hwnd);
            paint::end(emu, hwnd, hdc);
            0
        }
        WM_ERASEBKGND => {
            let w = tree::win(&emu.user, hwnd).unwrap();
            let brush = class_of(&emu.user, w.class).map_or(0, |c| c.brush);
            if brush == 0 {
                return 0;
            }
            let (cw, ch) = tree::client_size(&emu.user, hwnd);
            gfx::fill_brush(emu, wp, Rect::new(0, 0, cw, ch), brush);
            1
        }
        WM_CLOSE => {
            destroy_window(emu, hwnd);
            0
        }
        WM_SETTEXT => {
            let s = if lp != 0 { mem::wstr(emu, lp, None) } else { String::new() };
            set_text(emu, hwnd, s);
            1
        }
        WM_GETTEXT => get_text(emu, hwnd, wp, lp),
        WM_GETTEXTLENGTH => text_len(emu, hwnd),
        WM_CTLCOLORMSGBOX..=WM_CTLCOLORSTATIC => ctl_color(emu, msg, wp),
        WM_NCHITTEST => nonclient::hit_test(&emu.user, hwnd, lparam_point(lp)) as u32,
        WM_MOUSEACTIVATE => {
            // Let the parent decide first, as Windows does for child windows.
            let parent = tree::win(&emu.user, hwnd).map_or(0, |w| if w.style & WS_CHILD != 0 { w.parent } else { 0 });
            if parent != 0 {
                let r = send(emu, parent, WM_MOUSEACTIVATE, wp, lp);
                if r != 0 {
                    return r;
                }
            }
            MA_ACTIVATE
        }
        WM_ACTIVATE => {
            if wp & 0xFFFF != WA_INACTIVE {
                let f = emu.user.focus;
                if f == 0 || tree::top_level_of(&emu.user, f) != hwnd {
                    focus::set_focus(emu, hwnd);
                }
            }
            0
        }
        WM_SETREDRAW => {
            if let Some(w) = tree::win_mut(&mut emu.user, hwnd) {
                w.no_redraw = wp == 0;
            }
            if wp != 0 {
                paint::invalidate(emu, hwnd, None, true);
            }
            0
        }
        WM_WINDOWPOSCHANGED => {
            let flags = if lp != 0 && !emu.user.headless {
                let d = mem::read(emu, lp, WINDOWPOS_SIZE as usize);
                word_at(&d, 6)
            } else {
                0
            };
            if flags & SWP_NOSIZE == 0 || flags & SWP_NOMOVE == 0 {
                super::winpos::notify_size_move(emu, hwnd);
            }
            0
        }
        WM_CANCELMODE => {
            if emu.user.capture == hwnd {
                focus::release_capture(emu);
            }
            0
        }
        WM_GETFONT => tree::win(&emu.user, hwnd).map_or(0, |w| w.font),
        WM_SETFONT => {
            if let Some(w) = tree::win_mut(&mut emu.user, hwnd) {
                w.font = wp;
            }
            if lp & 0xFFFF != 0 {
                paint::invalidate(emu, hwnd, None, true);
            }
            0
        }
        WM_SYSCOMMAND => {
            const SC_CLOSE: u32 = 0xF060;
            if wp & 0xFFF0 == SC_CLOSE {
                send(emu, hwnd, WM_CLOSE, 0, 0);
            }
            0
        }
        WM_KEYDOWN | WM_KEYUP | WM_CHAR | WM_SYSKEYDOWN | WM_SYSKEYUP | WM_SYSCHAR => 0,
        _ => 0,
    }
}

pub fn api_def_window_proc(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    let [h, m, w, l] = c.regs;
    ApiResult::Ret(def_window_proc(emu, h, m, w, l))
}
