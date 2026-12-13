//! EDIT: single-line and basic multi-line editing, ES_PASSWORD/READONLY/NUMBER/UPPERCASE/LOWERCASE, EM_* core set,
//! EN_CHANGE/EN_UPDATE/EN_MAXTEXT/EN_SETFOCUS/EN_KILLFOCUS.

use super::super::constants::*;
use super::super::{defproc, focus, gfx, paint, tree};
use super::edit_model::{EditModel, CR, LF, MAX_LIMIT};
use super::{common, ctl_brush, enabled, lp_point, notify, paint_with, style, ControlState};
use crate::emu::Emu;
use crate::gwes::Rect;
use crate::mem;

const MARGIN: i32 = 2;

#[derive(Debug, Default, Clone)]
pub struct EditState {
    pub m: EditModel,
    /// First visible character (single-line) or line (multi-line).
    pub first: usize,
    pub password: u16,
    pub focus: bool,
    pub tracking: bool,
}

fn st(emu: &mut Emu, hwnd: u32) -> Option<&mut EditState> {
    let w = tree::win_mut(&mut emu.user, hwnd)?;
    if !matches!(w.ctl, ControlState::Edit(_)) {
        let mut e = EditState::default();
        e.m.multiline = w.style & ES_MULTILINE != 0;
        if w.style & ES_PASSWORD != 0 {
            e.password = '*' as u16;
        }
        let t: Vec<u16> = w.text.encode_utf16().collect();
        e.m.set_text(&t);
        w.ctl = ControlState::Edit(e);
    }
    match &mut w.ctl {
        ControlState::Edit(e) => Some(e),
        _ => None,
    }
}

fn get(emu: &mut Emu, hwnd: u32) -> EditState {
    st(emu, hwnd).cloned().unwrap_or_default()
}

fn font(emu: &Emu, hwnd: u32) -> u32 {
    tree::win(&emu.user, hwnd).map_or(0, |w| w.font)
}

fn width(emu: &mut Emu, hwnd: u32, s: &[u16]) -> i32 {
    if s.is_empty() {
        return 0;
    }
    let f = font(emu, hwnd);
    gfx::measure(emu, f, &String::from_utf16_lossy(s), DT_SINGLELINE | DT_NOPREFIX, 0).0
}

fn line_height(emu: &mut Emu, hwnd: u32) -> i32 {
    let f = font(emu, hwnd);
    gfx::measure(emu, f, "X", DT_SINGLELINE, 0).1.max(1)
}

fn shown(e: &EditState, s: &[u16]) -> Vec<u16> {
    if e.password != 0 { vec![e.password; s.len()] } else { s.to_vec() }
}

/// Keeps the window text in sync (cross-thread GetWindowText reads it) and notifies the parent.
fn changed(emu: &mut Emu, hwnd: u32, notify_parent: bool) {
    let s = get(emu, hwnd).m.string();
    if let Some(w) = tree::win_mut(&mut emu.user, hwnd) {
        w.text = s;
    }
    scroll_to_caret(emu, hwnd);
    paint::invalidate(emu, hwnd, None, true);
    if notify_parent {
        notify(emu, hwnd, EN_UPDATE);
        notify(emu, hwnd, EN_CHANGE);
    }
}

fn scroll_to_caret(emu: &mut Emu, hwnd: u32) {
    let e = get(emu, hwnd);
    let (cw, ch) = tree::client_size(&emu.user, hwnd);
    let mut first = e.first;
    if e.m.multiline {
        let lh = line_height(emu, hwnd);
        let rows = ((ch - 2 * MARGIN) / lh).max(1) as usize;
        let line = e.m.line_from_char(e.m.caret);
        if line < first {
            first = line;
        } else if line >= first + rows {
            first = line + 1 - rows;
        }
    } else {
        let caret = e.m.caret;
        if caret < first {
            first = caret;
        }
        let avail = cw - 2 * MARGIN;
        while first < caret && width(emu, hwnd, &shown(&e, &e.m.text[first..caret])) > avail {
            first += 1;
        }
    }
    if let Some(s) = st(emu, hwnd) {
        s.first = first;
    }
}

/// Character index under a client point.
fn hit(emu: &mut Emu, hwnd: u32, x: i32, y: i32) -> usize {
    let e = get(emu, hwnd);
    let (line, origin) = if e.m.multiline {
        let lh = line_height(emu, hwnd);
        let l = (e.first as i32 + ((y - MARGIN).max(0) / lh)).min(e.m.line_count() as i32 - 1).max(0) as usize;
        (l, 0usize)
    } else {
        (0, e.first)
    };
    let (a, b) = e.m.line_range(line).unwrap_or((0, 0));
    let start = a.max(origin);
    let tx = x - MARGIN;
    let mut best = start;
    for i in start..=b {
        let w = width(emu, hwnd, &shown(&e, &e.m.text[start..i]));
        if w > tx {
            let prev = width(emu, hwnd, &shown(&e, &e.m.text[start..i.saturating_sub(1).max(start)]));
            return if tx - prev < w - tx { i.saturating_sub(1).max(start) } else { i };
        }
        best = i;
    }
    best
}

fn insert(emu: &mut Emu, hwnd: u32, s: &[u16]) {
    let sty = style(emu, hwnd);
    let mut v: Vec<u16> = s.to_vec();
    if sty & ES_UPPERCASE != 0 {
        v = String::from_utf16_lossy(&v).to_uppercase().encode_utf16().collect();
    } else if sty & ES_LOWERCASE != 0 {
        v = String::from_utf16_lossy(&v).to_lowercase().encode_utf16().collect();
    }
    let ok = st(emu, hwnd).map(|e| e.m.replace_sel(&v)).unwrap_or(true);
    changed(emu, hwnd, true);
    if !ok {
        notify(emu, hwnd, EN_MAXTEXT);
    }
}

pub fn proc_(emu: &mut Emu, hwnd: u32, msg: u32, wp: u32, lp: u32) -> u32 {
    if msg != WM_SETTEXT {
        if let Some(r) = common(emu, hwnd, msg, wp, lp) {
            return r;
        }
    }
    let sty = style(emu, hwnd);
    let readonly = sty & ES_READONLY != 0;
    match msg {
        WM_CREATE => {
            st(emu, hwnd);
            0
        }
        WM_PAINT => {
            paint_edit(emu, hwnd);
            0
        }
        WM_ERASEBKGND => 1,
        WM_GETDLGCODE => {
            let mut c = DLGC_WANTCHARS | DLGC_HASSETSEL | DLGC_WANTARROWS;
            if sty & ES_MULTILINE != 0 {
                c |= DLGC_WANTALLKEYS;
            }
            c
        }
        WM_SETTEXT => {
            let t: Vec<u16> = if lp != 0 { mem::wstr(emu, lp, None).encode_utf16().collect() } else { Vec::new() };
            st(emu, hwnd).map(|e| {
                e.m.set_text(&t);
                e.first = 0;
            });
            changed(emu, hwnd, true);
            1
        }
        WM_GETTEXT => {
            let s = get(emu, hwnd).m.string();
            if wp == 0 {
                return 0;
            }
            mem::write_wstr(emu, lp, &s, Some(wp as usize)) as u32
        }
        WM_GETTEXTLENGTH => get(emu, hwnd).m.text.len() as u32,
        WM_SETFOCUS | WM_KILLFOCUS => {
            let f = msg == WM_SETFOCUS;
            st(emu, hwnd).map(|e| e.focus = f);
            paint::invalidate(emu, hwnd, None, true);
            notify(emu, hwnd, if f { EN_SETFOCUS } else { EN_KILLFOCUS });
            0
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            focus::set_focus(emu, hwnd);
            let (x, y) = lp_point(lp);
            let ci = hit(emu, hwnd, x, y);
            st(emu, hwnd).map(|e| {
                if msg == WM_LBUTTONDBLCLK {
                    e.m.set_sel(0, -1);
                } else {
                    e.m.anchor = ci;
                    e.m.caret = ci;
                    e.tracking = true;
                }
            });
            focus::set_capture(emu, hwnd);
            paint::invalidate(emu, hwnd, None, true);
            0
        }
        WM_MOUSEMOVE => {
            if get(emu, hwnd).tracking {
                let (x, y) = lp_point(lp);
                let ci = hit(emu, hwnd, x, y);
                st(emu, hwnd).map(|e| e.m.caret = ci);
                scroll_to_caret(emu, hwnd);
                paint::invalidate(emu, hwnd, None, true);
            }
            0
        }
        WM_LBUTTONUP | WM_CAPTURECHANGED => {
            if get(emu, hwnd).tracking {
                st(emu, hwnd).map(|e| e.tracking = false);
                if msg == WM_LBUTTONUP && emu.user.capture == hwnd {
                    focus::release_capture(emu);
                }
            }
            0
        }
        WM_CHAR => {
            if readonly {
                return 0;
            }
            match wp {
                0x08 => {
                    st(emu, hwnd).map(|e| e.m.backspace());
                    changed(emu, hwnd, true);
                }
                0x0D => {
                    if sty & ES_MULTILINE != 0 {
                        insert(emu, hwnd, &[CR, LF]);
                    }
                }
                c if c < 0x20 => {}
                c => {
                    let ch = c as u16;
                    if sty & ES_NUMBER != 0 && !(0x30..=0x39).contains(&ch) {
                        return 0;
                    }
                    insert(emu, hwnd, &[ch]);
                }
            }
            0
        }
        WM_KEYDOWN => {
            let shift = emu.user.keys.get(VK_SHIFT as usize).is_some_and(|k| k & 0x80 != 0);
            let mut edit = false;
            st(emu, hwnd).map(|e| match wp {
                VK_LEFT => e.m.left(shift),
                VK_RIGHT => e.m.right(shift),
                VK_HOME => e.m.home(shift),
                VK_END => e.m.end(shift),
                VK_UP => e.m.vertical(-1, shift),
                VK_DOWN => e.m.vertical(1, shift),
                VK_DELETE if !readonly => {
                    e.m.delete();
                    edit = true;
                }
                _ => {}
            });
            if edit {
                changed(emu, hwnd, true);
            } else {
                scroll_to_caret(emu, hwnd);
                paint::invalidate(emu, hwnd, None, true);
            }
            0
        }
        WM_CLEAR | WM_CUT => {
            if !readonly {
                st(emu, hwnd).map(|e| e.m.replace_sel(&[]));
                changed(emu, hwnd, true);
            }
            0
        }
        WM_COPY | WM_PASTE => 0,
        EM_GETSEL => {
            let (a, b) = get(emu, hwnd).m.sel();
            if wp != 0 {
                mem::w32(emu, wp, a as u32);
            }
            if lp != 0 {
                mem::w32(emu, lp, b as u32);
            }
            (a.min(0xFFFF) as u32) | ((b.min(0xFFFF) as u32) << 16)
        }
        EM_SETSEL => {
            st(emu, hwnd).map(|e| e.m.set_sel(wp as i32, lp as i32));
            scroll_to_caret(emu, hwnd);
            paint::invalidate(emu, hwnd, None, true);
            0
        }
        EM_REPLACESEL => {
            let t: Vec<u16> = if lp != 0 { mem::wstr(emu, lp, None).encode_utf16().collect() } else { Vec::new() };
            insert(emu, hwnd, &t);
            0
        }
        EM_LIMITTEXT => {
            let n = if wp == 0 { MAX_LIMIT } else { wp as usize };
            st(emu, hwnd).map(|e| e.m.limit = n);
            0
        }
        EM_GETLIMITTEXT => get(emu, hwnd).m.limit.min(u32::MAX as usize) as u32,
        EM_SETREADONLY => {
            if let Some(w) = tree::win_mut(&mut emu.user, hwnd) {
                if wp != 0 { w.style |= ES_READONLY } else { w.style &= !ES_READONLY }
            }
            paint::invalidate(emu, hwnd, None, true);
            1
        }
        EM_GETMODIFY => get(emu, hwnd).m.modified as u32,
        EM_SETMODIFY => {
            st(emu, hwnd).map(|e| e.m.modified = wp != 0);
            0
        }
        EM_SETPASSWORDCHAR => {
            st(emu, hwnd).map(|e| e.password = wp as u16);
            paint::invalidate(emu, hwnd, None, true);
            1
        }
        EM_GETPASSWORDCHAR => get(emu, hwnd).password as u32,
        EM_GETLINECOUNT => get(emu, hwnd).m.line_count() as u32,
        EM_LINEINDEX => {
            let e = get(emu, hwnd);
            let line = if wp as i32 == -1 { e.m.line_from_char(e.m.caret) } else { wp as usize };
            e.m.line_range(line).map_or(0xFFFF_FFFF, |(a, _)| a as u32)
        }
        EM_LINEFROMCHAR => {
            let e = get(emu, hwnd);
            let ci = if wp as i32 == -1 { e.m.sel().0 } else { wp as usize };
            e.m.line_from_char(ci) as u32
        }
        EM_LINELENGTH => {
            let e = get(emu, hwnd);
            let ci = if wp as i32 == -1 { e.m.caret } else { wp as usize };
            let l = e.m.line_from_char(ci);
            e.m.line_range(l).map_or(0, |(a, b)| (b - a) as u32)
        }
        EM_GETLINE => {
            let e = get(emu, hwnd);
            let line = if e.m.multiline { wp as usize } else { 0 };
            let max = mem::r16(emu, lp) as usize;
            let l = e.m.line(line).to_vec();
            let n = l.len().min(max);
            for (i, u) in l[..n].iter().enumerate() {
                mem::w16(emu, lp + 2 * i as u32, *u as u32);
            }
            n as u32
        }
        EM_GETFIRSTVISIBLELINE => {
            let e = get(emu, hwnd);
            if e.m.multiline { e.first as u32 } else { e.first as u32 }
        }
        EM_SCROLLCARET => {
            scroll_to_caret(emu, hwnd);
            paint::invalidate(emu, hwnd, None, true);
            1
        }
        EM_GETRECT => {
            let (cw, ch) = tree::client_size(&emu.user, hwnd);
            Rect::new(MARGIN, MARGIN, cw - MARGIN, ch - MARGIN).write(emu, lp);
            0
        }
        EM_CANUNDO | EM_UNDO => 0,
        EM_EMPTYUNDOBUFFER | EM_SETMARGINS => 0,
        EM_GETMARGINS => (MARGIN as u32) | ((MARGIN as u32) << 16),
        _ => defproc::def_window_proc(emu, hwnd, msg, wp, lp),
    }
}

fn paint_edit(emu: &mut Emu, hwnd: u32) {
    let e = get(emu, hwnd);
    let sty = style(emu, hwnd);
    let en = enabled(emu, hwnd);
    let lh = line_height(emu, hwnd);
    paint_with(emu, hwnd, |emu, hdc, rc| {
        let msg = if sty & ES_READONLY != 0 || !en { WM_CTLCOLORSTATIC } else { WM_CTLCOLOREDIT };
        let brush = ctl_brush(emu, hwnd, hdc, msg);
        gfx::fill_brush(emu, hdc, rc, brush);
        gfx::set_bk_mode(emu, hdc, TRANSPARENT);
        if !en {
            let c = gfx::sys_color(emu, COLOR_GRAYTEXT);
            gfx::set_text_color(emu, hdc, c);
        }
        let (sa, sb) = e.m.sel();
        let show_sel = (e.focus || sty & ES_NOHIDESEL != 0) && sa != sb;
        let lines: Vec<usize> = if e.m.multiline { (e.first..e.m.line_count()).collect() } else { vec![0] };
        for (row, line) in lines.into_iter().enumerate() {
            let y = MARGIN + row as i32 * lh;
            if y >= rc.bottom {
                break;
            }
            let (a, b) = e.m.line_range(line).unwrap_or((0, 0));
            let start = if e.m.multiline { a } else { a.max(e.first) };
            let vis = shown(&e, &e.m.text[start..b]);
            let mut x0 = MARGIN;
            if !e.m.multiline {
                let tw = width(emu, hwnd, &vis);
                if sty & ES_CENTER != 0 {
                    x0 = (rc.width() - tw) / 2;
                } else if sty & ES_RIGHT != 0 {
                    x0 = rc.width() - MARGIN - tw;
                }
            }
            let row_r = Rect::new(x0, y, rc.right, y + lh);
            gfx::text(emu, hdc, &String::from_utf16_lossy(&vis), row_r, DT_LEFT | DT_SINGLELINE | DT_NOPREFIX);
            if show_sel {
                let (s0, s1) = (sa.max(start).min(b), sb.max(start).min(b));
                if s0 < s1 {
                    let px = x0 + width(emu, hwnd, &shown(&e, &e.m.text[start..s0]));
                    let seg = shown(&e, &e.m.text[s0..s1]);
                    let sw = width(emu, hwnd, &seg);
                    let hr = Rect::new(px, y, px + sw, y + lh);
                    gfx::fill_sys(emu, hdc, hr, COLOR_HIGHLIGHT);
                    let c = gfx::sys_color(emu, COLOR_HIGHLIGHTTEXT);
                    let old = gfx::set_text_color(emu, hdc, c);
                    gfx::text(emu, hdc, &String::from_utf16_lossy(&seg), hr, DT_LEFT | DT_SINGLELINE | DT_NOPREFIX);
                    gfx::set_text_color(emu, hdc, old);
                }
            }
            if e.focus && e.m.caret >= start && e.m.caret <= b {
                let cx = x0 + width(emu, hwnd, &shown(&e, &e.m.text[start..e.m.caret]));
                gfx::fill_sys(emu, hdc, Rect::new(cx, y, cx + 1, y + lh), COLOR_WINDOWTEXT);
            }
        }
    });
}
