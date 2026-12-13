//! BUTTON: push, default push, check boxes (2/3 state, auto), radio buttons (auto), group boxes, owner-draw.

use super::super::constants::*;
use super::super::wndproc::send;
use super::super::{defproc, focus, gfx, paint, tree};
use super::{common, ctl_brush, draw_item, enabled, label, lp_point, notify, paint_with, style, text, ControlState};
use crate::emu::Emu;
use crate::gwes::Rect;

#[derive(Debug, Default, Clone, Copy)]
pub struct ButtonState {
    pub check: u32,
    pub pushed: bool,
    pub focus: bool,
    pub tracking: bool,
    pub image: u32,
}

fn st(emu: &mut Emu, hwnd: u32) -> Option<&mut ButtonState> {
    let w = tree::win_mut(&mut emu.user, hwnd)?;
    if !matches!(w.ctl, ControlState::Button(_)) {
        w.ctl = ControlState::Button(ButtonState::default());
    }
    match &mut w.ctl {
        ControlState::Button(b) => Some(b),
        _ => None,
    }
}

fn get(emu: &mut Emu, hwnd: u32) -> ButtonState {
    st(emu, hwnd).copied().unwrap_or_default()
}

fn kind(emu: &Emu, hwnd: u32) -> u32 {
    style(emu, hwnd) & BS_TYPEMASK
}

fn is_radio(k: u32) -> bool {
    k == BS_RADIOBUTTON || k == BS_AUTORADIOBUTTON
}

fn is_check(k: u32) -> bool {
    matches!(k, BS_CHECKBOX | BS_AUTOCHECKBOX | BS_3STATE | BS_AUTO3STATE)
}

fn redraw(emu: &mut Emu, hwnd: u32) {
    paint::invalidate(emu, hwnd, None, true);
}

pub fn set_check(emu: &mut Emu, hwnd: u32, v: u32) {
    let k = kind(emu, hwnd);
    if !(is_radio(k) || is_check(k)) {
        return;
    }
    let max = if k == BS_3STATE || k == BS_AUTO3STATE { BST_INDETERMINATE } else { BST_CHECKED };
    if let Some(b) = st(emu, hwnd) {
        b.check = v.min(max);
    }
    // A checked radio button is a tab stop; unchecked ones in its group are not (Windows behaviour).
    if is_radio(k) {
        if let Some(w) = tree::win_mut(&mut emu.user, hwnd) {
            if v != 0 {
                w.style |= WS_TABSTOP;
            } else {
                w.style &= !WS_TABSTOP;
            }
        }
    }
    redraw(emu, hwnd);
}

/// The radio buttons of `hwnd`'s group (siblings from the previous WS_GROUP up to the next one).
pub fn radio_group(emu: &Emu, hwnd: u32) -> Vec<u32> {
    let sibs = tree::siblings(&emu.user, hwnd);
    let Some(i) = sibs.iter().position(|&h| h == hwnd) else { return vec![hwnd] };
    let grp = |h: u32| tree::win(&emu.user, h).is_some_and(|w| w.style & WS_GROUP != 0);
    let mut start = i;
    while start > 0 && !grp(sibs[start]) {
        start -= 1;
    }
    let mut end = i + 1;
    while end < sibs.len() && !grp(sibs[end]) {
        end += 1;
    }
    sibs[start..end].to_vec()
}

/// A click: auto check/radio state changes, then BN_CLICKED.
pub fn click(emu: &mut Emu, hwnd: u32) {
    let k = kind(emu, hwnd);
    let cur = get(emu, hwnd).check;
    match k {
        BS_AUTOCHECKBOX => set_check(emu, hwnd, if cur == 0 { 1 } else { 0 }),
        BS_AUTO3STATE => set_check(emu, hwnd, (cur + 1) % 3),
        BS_AUTORADIOBUTTON => {
            for h in radio_group(emu, hwnd) {
                if h != hwnd && super::super::class::builtin_kind(&emu.user, h) == Some(super::super::types::InternalProc::Button) && kind(emu, h) == BS_AUTORADIOBUTTON {
                    send(emu, h, BM_SETCHECK, 0, 0);
                }
            }
            set_check(emu, hwnd, 1);
        }
        _ => {}
    }
    notify(emu, hwnd, BN_CLICKED);
}

fn dlg_code(k: u32) -> u32 {
    match k {
        BS_PUSHBUTTON | BS_OWNERDRAW | BS_USERBUTTON => DLGC_BUTTON | DLGC_UNDEFPUSHBUTTON,
        BS_DEFPUSHBUTTON => DLGC_BUTTON | DLGC_DEFPUSHBUTTON,
        BS_RADIOBUTTON | BS_AUTORADIOBUTTON => DLGC_BUTTON | DLGC_RADIOBUTTON,
        BS_GROUPBOX => DLGC_STATIC,
        _ => DLGC_BUTTON,
    }
}

pub fn proc_(emu: &mut Emu, hwnd: u32, msg: u32, wp: u32, lp: u32) -> u32 {
    if let Some(r) = common(emu, hwnd, msg, wp, lp) {
        return r;
    }
    let k = kind(emu, hwnd);
    match msg {
        WM_CREATE => {
            st(emu, hwnd);
            0
        }
        WM_PAINT => {
            paint_button(emu, hwnd);
            0
        }
        WM_ERASEBKGND => 1,
        WM_GETDLGCODE => dlg_code(k),
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            if k == BS_GROUPBOX {
                return 0;
            }
            focus::set_focus(emu, hwnd);
            focus::set_capture(emu, hwnd);
            if let Some(b) = st(emu, hwnd) {
                b.pushed = true;
                b.tracking = true;
            }
            redraw(emu, hwnd);
            0
        }
        WM_MOUSEMOVE => {
            let b = get(emu, hwnd);
            if b.tracking {
                let (x, y) = lp_point(lp);
                let (cw, ch) = tree::client_size(&emu.user, hwnd);
                let inside = Rect::new(0, 0, cw, ch).contains(x, y);
                if inside != b.pushed {
                    st(emu, hwnd).unwrap().pushed = inside;
                    redraw(emu, hwnd);
                }
            }
            0
        }
        WM_LBUTTONUP => {
            let b = get(emu, hwnd);
            if b.tracking {
                if let Some(s) = st(emu, hwnd) {
                    s.tracking = false;
                    s.pushed = false;
                }
                if emu.user.capture == hwnd {
                    focus::release_capture(emu);
                }
                redraw(emu, hwnd);
                if b.pushed {
                    click(emu, hwnd);
                }
            }
            0
        }
        WM_CAPTURECHANGED => {
            if let Some(s) = st(emu, hwnd) {
                if s.tracking {
                    s.tracking = false;
                    s.pushed = false;
                }
            }
            redraw(emu, hwnd);
            0
        }
        WM_KEYDOWN if wp == VK_SPACE => {
            if let Some(s) = st(emu, hwnd) {
                s.pushed = true;
            }
            redraw(emu, hwnd);
            0
        }
        WM_KEYUP if wp == VK_SPACE => {
            let was = get(emu, hwnd).pushed;
            if let Some(s) = st(emu, hwnd) {
                s.pushed = false;
            }
            redraw(emu, hwnd);
            if was {
                click(emu, hwnd);
            }
            0
        }
        WM_SETFOCUS | WM_KILLFOCUS => {
            let f = msg == WM_SETFOCUS;
            if let Some(s) = st(emu, hwnd) {
                s.focus = f;
            }
            redraw(emu, hwnd);
            if style(emu, hwnd) & BS_NOTIFY != 0 {
                notify(emu, hwnd, if f { BN_SETFOCUS } else { BN_KILLFOCUS });
            }
            0
        }
        BM_GETCHECK => get(emu, hwnd).check,
        BM_SETCHECK => {
            set_check(emu, hwnd, wp);
            0
        }
        BM_GETSTATE => {
            let b = get(emu, hwnd);
            b.check | if b.pushed { BST_PUSHED } else { 0 } | if b.focus { BST_FOCUS } else { 0 }
        }
        BM_SETSTATE => {
            if let Some(s) = st(emu, hwnd) {
                s.pushed = wp != 0;
            }
            redraw(emu, hwnd);
            0
        }
        BM_SETSTYLE => {
            if let Some(w) = tree::win_mut(&mut emu.user, hwnd) {
                w.style = (w.style & !0xFFFF) | (wp & 0xFFFF);
            }
            if lp != 0 {
                redraw(emu, hwnd);
            }
            0
        }
        BM_CLICK => {
            click(emu, hwnd);
            0
        }
        BM_GETIMAGE => get(emu, hwnd).image,
        BM_SETIMAGE => {
            let old = get(emu, hwnd).image;
            if let Some(s) = st(emu, hwnd) {
                s.image = lp;
            }
            redraw(emu, hwnd);
            old
        }
        _ => defproc::def_window_proc(emu, hwnd, msg, wp, lp),
    }
}

fn text_format(style: u32, default_h: u32) -> u32 {
    let h = match style & BS_CENTER {
        BS_LEFT => DT_LEFT,
        BS_RIGHT => DT_RIGHT,
        BS_CENTER => DT_CENTER,
        _ => default_h,
    };
    let v = match style & BS_VCENTER {
        BS_TOP => DT_TOP,
        BS_BOTTOM => DT_BOTTOM,
        _ => DT_VCENTER,
    };
    if style & BS_MULTILINE != 0 { h | DT_WORDBREAK } else { h | v | DT_SINGLELINE }
}

fn paint_button(emu: &mut Emu, hwnd: u32) {
    let b = get(emu, hwnd);
    let s = style(emu, hwnd);
    let k = s & BS_TYPEMASK;
    let en = enabled(emu, hwnd);
    let t = text(emu, hwnd);
    paint_with(emu, hwnd, |emu, hdc, rc| {
        if k == BS_OWNERDRAW {
            let mut state = 0;
            if b.pushed {
                state |= ODS_SELECTED;
            }
            if b.focus {
                state |= ODS_FOCUS;
            }
            if !en {
                state |= ODS_DISABLED;
            }
            draw_item(emu, hwnd, ODT_BUTTON, 0, ODA_DRAWENTIRE, state, hdc, rc, 0);
            return;
        }
        let push_like = k == BS_PUSHBUTTON || k == BS_DEFPUSHBUTTON || k == BS_USERBUTTON || s & BS_PUSHLIKE != 0;
        if push_like {
            let down = b.pushed || (s & BS_PUSHLIKE != 0 && b.check != 0);
            let brush = ctl_brush(emu, hwnd, hdc, WM_CTLCOLORBTN);
            gfx::fill_brush(emu, hdc, rc, brush);
            gfx::fill_sys(emu, hdc, rc, COLOR_BTNFACE);
            let mut r = rc;
            if k == BS_DEFPUSHBUTTON || (b.focus && k == BS_PUSHBUTTON) {
                gfx::frame(emu, hdc, r, gfx::sys_color(emu, COLOR_WINDOWFRAME));
                r = Rect::new(r.left + 1, r.top + 1, r.right - 1, r.bottom - 1);
            }
            gfx::edge(emu, hdc, r, if down { EDGE_SUNKEN } else { EDGE_RAISED }, BF_RECT);
            let off = if down { 1 } else { 0 };
            let tr = Rect::new(r.left + 2 + off, r.top + 2 + off, r.right - 2 + off, r.bottom - 2 + off);
            if b.image != 0 {
                if let Some((bw, bh)) = gfx::bitmap_size(emu, b.image) {
                    gfx::blit_bitmap(emu, hdc, b.image, tr.left + (tr.width() - bw) / 2, tr.top + (tr.height() - bh) / 2);
                }
            } else {
                label(emu, hdc, &t, tr, text_format(s, DT_CENTER), en, COLOR_BTNTEXT);
            }
            if b.focus {
                let c = gfx::sys_color(emu, COLOR_BTNSHADOW);
                gfx::frame(emu, hdc, Rect::new(r.left + 3, r.top + 3, r.right - 3, r.bottom - 3), c);
            }
            return;
        }
        let brush = ctl_brush(emu, hwnd, hdc, WM_CTLCOLORSTATIC);
        if k == BS_GROUPBOX {
            let (_, th) = gfx::measure(emu, tree::win(&emu.user, hwnd).map_or(0, |w| w.font), "X", DT_SINGLELINE, 0);
            gfx::fill_brush(emu, hdc, rc, brush);
            let fr = Rect::new(rc.left, rc.top + th / 2, rc.right, rc.bottom);
            gfx::edge(emu, hdc, fr, EDGE_ETCHED, BF_RECT);
            if !t.is_empty() {
                let (tw, _) = gfx::measure(emu, tree::win(&emu.user, hwnd).map_or(0, |w| w.font), &t, DT_SINGLELINE, 0);
                let tr = Rect::new(rc.left + 8, rc.top, rc.left + 12 + tw, rc.top + th);
                gfx::fill_brush(emu, hdc, tr, brush);
                label(emu, hdc, &t, Rect::new(tr.left + 2, tr.top, tr.right, tr.bottom), DT_LEFT | DT_SINGLELINE, en, COLOR_BTNTEXT);
            }
            return;
        }
        // Check box or radio button: a 13 px box and the label.
        gfx::fill_brush(emu, hdc, rc, brush);
        let bx = 13.min(rc.height());
        let left_text = s & BS_LEFTTEXT != 0 || s & BS_CENTER == BS_RIGHT;
        let x0 = if left_text { rc.right - bx } else { rc.left };
        let y0 = rc.top + (rc.height() - bx) / 2;
        let boxr = Rect::new(x0, y0, x0 + bx, y0 + bx);
        gfx::fill_sys(emu, hdc, boxr, if b.pushed || !en { COLOR_BTNFACE } else { COLOR_WINDOW });
        gfx::edge(emu, hdc, boxr, EDGE_SUNKEN, BF_RECT);
        if b.check != 0 {
            let inset = if is_radio(k) { 4 } else { 3 };
            let mark = Rect::new(boxr.left + inset, boxr.top + inset, boxr.right - inset, boxr.bottom - inset);
            let idx = if b.check == BST_INDETERMINATE || !en { COLOR_GRAYTEXT } else { COLOR_WINDOWTEXT };
            gfx::fill_sys(emu, hdc, mark, idx);
        }
        let tr = if left_text { Rect::new(rc.left, rc.top, boxr.left - 4, rc.bottom) } else { Rect::new(boxr.right + 4, rc.top, rc.right, rc.bottom) };
        label(emu, hdc, &t, tr, text_format(s, DT_LEFT), en, COLOR_BTNTEXT);
        if b.focus && !t.is_empty() {
            let c = gfx::sys_color(emu, COLOR_WINDOWFRAME);
            gfx::frame(emu, hdc, Rect::new(tr.left - 1, tr.top, tr.right, tr.bottom), c);
        }
    });
}
