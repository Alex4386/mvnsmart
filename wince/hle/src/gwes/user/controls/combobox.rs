//! COMBOBOX: a selection field with a drop-down list (CBS_DROPDOWNLIST behaviour for every type; CBS_DROPDOWN's
//! field shows the selected item), CB_* core set, CBN_* notifications. The drop-down is a "ComboLBox" popup window
//! running the LISTBOX code with `combo` set; it holds the capture while open.

use super::super::constants::*;
use super::super::create::{create_window, destroy_window, CreateParams};
use super::super::class::ClassRef;
use super::super::{defproc, focus, gfx, paint, tree, winpos};
use super::list_model::ListModel;
use super::listbox::{self, ListState};
use super::{common, ctl_brush, draw_item, enabled, notify, paint_with, style, ControlState};
use crate::emu::Emu;
use crate::gwes::Rect;
use crate::mem;

#[derive(Debug, Default, Clone)]
pub struct ComboState {
    pub m: ListModel,
    pub item_h: i32,
    pub field_h: i32,
    pub drop_h: i32,
    pub drop_w: i32,
    pub list: u32,
    pub focus: bool,
    pub ext_ui: bool,
}

fn st(emu: &mut Emu, hwnd: u32) -> Option<&mut ComboState> {
    let w = tree::win_mut(&mut emu.user, hwnd)?;
    if !matches!(w.ctl, ControlState::Combo(_)) {
        let c = ComboState { m: ListModel { sorted: w.style & CBS_SORT != 0, ..Default::default() }, ..Default::default() };
        w.ctl = ControlState::Combo(c);
    }
    match &mut w.ctl {
        ControlState::Combo(c) => Some(c),
        _ => None,
    }
}

fn get(emu: &mut Emu, hwnd: u32) -> ComboState {
    st(emu, hwnd).cloned().unwrap_or_default()
}

fn item_height(emu: &mut Emu, hwnd: u32) -> i32 {
    let c = get(emu, hwnd);
    if c.item_h > 0 {
        return c.item_h;
    }
    let f = tree::win(&emu.user, hwnd).map_or(0, |w| w.font);
    gfx::measure(emu, f, "X", DT_SINGLELINE, 0).1 + 2
}

/// Mirrors the selected item into the window text (WM_GETTEXT / GetWindowText of the field).
fn sync_text(emu: &mut Emu, hwnd: u32) {
    let c = get(emu, hwnd);
    let t = c.m.cur.and_then(|i| c.m.items.get(i)).map_or_else(String::new, |i| i.text.clone());
    if let Some(w) = tree::win_mut(&mut emu.user, hwnd) {
        w.text = t;
    }
    paint::invalidate(emu, hwnd, None, true);
}

fn select(emu: &mut Emu, hwnd: u32, i: i32, user: bool) -> bool {
    let before = get(emu, hwnd).m.cur;
    let ok = st(emu, hwnd).is_some_and(|c| c.m.set_cur(i));
    sync_text(emu, hwnd);
    if user && ok && get(emu, hwnd).m.cur != before {
        notify(emu, hwnd, CBN_SELCHANGE);
    }
    ok
}

pub fn open_dropdown(emu: &mut Emu, hwnd: u32) {
    let c = get(emu, hwnd);
    if c.list != 0 {
        return;
    }
    notify(emu, hwnd, CBN_DROPDOWN);
    let ih = item_height(emu, hwnd);
    let wr = tree::window_rect(&emu.user, hwnd);
    let screen = paint::screen_rect(emu);
    let n = c.m.len().max(1) as i32;
    let want = (n * ih + 2).min(if c.drop_h > ih { c.drop_h } else { ih * 8 + 2 });
    let mut y = wr.bottom;
    if y + want > screen.bottom && wr.top - want >= screen.top {
        y = wr.top - want;
    }
    let width = if c.drop_w > wr.width() { c.drop_w } else { wr.width() };
    let mut sty = WS_POPUP | WS_BORDER;
    if n * ih + 2 > want {
        sty |= WS_VSCROLL;
    }
    let font = tree::win(&emu.user, hwnd).map_or(0, |w| w.font);
    let tid = tree::win(&emu.user, hwnd).map_or(0, |w| w.tid);
    let p = CreateParams {
        ex_style: WS_EX_TOPMOST | WS_EX_NOACTIVATE,
        class: ClassRef::Name("ComboLBox".into()),
        name: String::new(),
        style: sty,
        x: wr.left,
        y,
        w: width,
        h: want,
        parent: hwnd,
        menu: 0,
        hinstance: 0,
        param: 0,
        name_ptr: 0,
        class_ptr: 0,
    };
    let Ok(list) = create_window(emu, tid, &p) else { return };
    if let Some(w) = tree::win_mut(&mut emu.user, list) {
        w.font = font;
        let mut m = c.m.clone();
        m.ensure_visible(m.cur.unwrap_or(0), ((want - 2) / ih).max(1) as usize);
        w.ctl = ControlState::List(ListState { m, item_h: ih, focus: true, tracking: false, combo: hwnd });
    }
    st(emu, hwnd).map(|c| c.list = list);
    winpos::show(emu, list, true, false);
    focus::set_capture(emu, list);
    paint::invalidate(emu, hwnd, None, true);
}

/// Closes the drop-down; `accept` takes the list's selection.
pub fn close_dropdown(emu: &mut Emu, hwnd: u32, accept: bool) {
    let c = get(emu, hwnd);
    if c.list == 0 {
        return;
    }
    let chosen = listbox::get(emu, c.list).m.cur;
    st(emu, hwnd).map(|c| c.list = 0);
    if emu.user.capture == c.list {
        focus::release_capture(emu);
    }
    destroy_window(emu, c.list);
    if accept {
        if let Some(i) = chosen {
            select(emu, hwnd, i as i32, true);
        }
        notify(emu, hwnd, CBN_SELENDOK);
    } else {
        notify(emu, hwnd, CBN_SELENDCANCEL);
    }
    notify(emu, hwnd, CBN_CLOSEUP);
    paint::invalidate(emu, hwnd, None, true);
}

/// Window procedure of the drop-down list.
pub fn lbox_proc(emu: &mut Emu, hwnd: u32, msg: u32, wp: u32, lp: u32) -> u32 {
    if msg == WM_CAPTURECHANGED {
        let combo = listbox::get(emu, hwnd).combo;
        if combo != 0 && lp != hwnd && tree::exists(&emu.user, combo) {
            close_dropdown(emu, combo, false);
        }
        return 0;
    }
    listbox::proc_(emu, hwnd, msg, wp, lp)
}

pub fn proc_(emu: &mut Emu, hwnd: u32, msg: u32, wp: u32, lp: u32) -> u32 {
    if let Some(r) = common(emu, hwnd, msg, wp, lp) {
        return r;
    }
    let err = CB_ERR;
    let ret = |o: Option<usize>| o.map_or(err, |v| v as u32);
    match msg {
        WM_CREATE => {
            st(emu, hwnd);
            let ih = item_height(emu, hwnd);
            let field = ih + 6;
            let h = tree::win(&emu.user, hwnd).map_or(0, |w| w.rect.height());
            st(emu, hwnd).map(|c| {
                c.field_h = field;
                c.drop_h = (h - field).max(0);
            });
            if let Some(w) = tree::win_mut(&mut emu.user, hwnd) {
                w.rect.bottom = w.rect.top + field;
            }
            0
        }
        WM_PAINT => {
            paint_combo(emu, hwnd);
            0
        }
        WM_ERASEBKGND => 1,
        WM_GETDLGCODE => DLGC_WANTARROWS | DLGC_WANTCHARS | if get(emu, hwnd).list != 0 { DLGC_WANTALLKEYS } else { 0 },
        WM_SETFOCUS | WM_KILLFOCUS => {
            let f = msg == WM_SETFOCUS;
            st(emu, hwnd).map(|c| c.focus = f);
            if !f {
                close_dropdown(emu, hwnd, false);
            }
            paint::invalidate(emu, hwnd, None, true);
            notify(emu, hwnd, if f { CBN_SETFOCUS } else { CBN_KILLFOCUS });
            0
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            focus::set_focus(emu, hwnd);
            if get(emu, hwnd).list != 0 { close_dropdown(emu, hwnd, false) } else { open_dropdown(emu, hwnd) }
            0
        }
        WM_KEYDOWN => {
            const VK_F4: u32 = 0x73;
            let c = get(emu, hwnd);
            if c.list != 0 {
                return listbox::proc_(emu, c.list, msg, wp, lp);
            }
            let n = c.m.len() as i32;
            let cur = c.m.cur.map_or(-1, |v| v as i32);
            match wp {
                VK_F4 => open_dropdown(emu, hwnd),
                VK_UP if cur > 0 => {
                    select(emu, hwnd, cur - 1, true);
                }
                VK_DOWN if cur + 1 < n => {
                    select(emu, hwnd, cur + 1, true);
                }
                VK_HOME if n > 0 => {
                    select(emu, hwnd, 0, true);
                }
                VK_END if n > 0 => {
                    select(emu, hwnd, n - 1, true);
                }
                _ => {}
            }
            0
        }
        WM_SETTEXT => {
            let r = defproc::def_window_proc(emu, hwnd, msg, wp, lp);
            paint::invalidate(emu, hwnd, None, true);
            r
        }
        CB_ADDSTRING => {
            let t = if lp != 0 { mem::wstr(emu, lp, None) } else { String::new() };
            ret(st(emu, hwnd).map(|c| c.m.add(t, 0)))
        }
        CB_INSERTSTRING => {
            let t = if lp != 0 { mem::wstr(emu, lp, None) } else { String::new() };
            ret(st(emu, hwnd).and_then(|c| c.m.insert(wp as i32, t, 0)))
        }
        CB_DELETESTRING => {
            let r = st(emu, hwnd).and_then(|c| c.m.delete(wp as usize));
            sync_text(emu, hwnd);
            ret(r)
        }
        CB_RESETCONTENT => {
            st(emu, hwnd).map(|c| c.m.reset());
            sync_text(emu, hwnd);
            0
        }
        CB_GETCOUNT => get(emu, hwnd).m.len() as u32,
        CB_GETCURSEL => ret(get(emu, hwnd).m.cur),
        CB_SETCURSEL => {
            if select(emu, hwnd, wp as i32, false) && (wp as i32) >= 0 { wp } else { err }
        }
        CB_GETLBTEXT | CB_GETLBTEXTLEN => {
            let Some(it) = get(emu, hwnd).m.items.get(wp as usize).cloned() else { return err };
            if msg == CB_GETLBTEXT && lp != 0 {
                mem::write_wstr(emu, lp, &it.text, None);
            }
            it.text.encode_utf16().count() as u32
        }
        CB_FINDSTRING | CB_FINDSTRINGEXACT | CB_SELECTSTRING => {
            let t = if lp != 0 { mem::wstr(emu, lp, None) } else { String::new() };
            let found = get(emu, hwnd).m.find(wp as i32, &t, msg == CB_FINDSTRINGEXACT);
            if msg == CB_SELECTSTRING {
                if let Some(i) = found {
                    select(emu, hwnd, i as i32, false);
                }
            }
            ret(found)
        }
        CB_GETITEMDATA => get(emu, hwnd).m.items.get(wp as usize).map_or(err, |i| i.data),
        CB_SETITEMDATA => {
            let ok = st(emu, hwnd).and_then(|c| c.m.items.get_mut(wp as usize)).map(|i| i.data = lp).is_some();
            if ok { 0 } else { err }
        }
        CB_SHOWDROPDOWN => {
            if wp != 0 { open_dropdown(emu, hwnd) } else { close_dropdown(emu, hwnd, false) }
            1
        }
        CB_GETDROPPEDSTATE => (get(emu, hwnd).list != 0) as u32,
        CB_GETDROPPEDCONTROLRECT => {
            let c = get(emu, hwnd);
            let wr = tree::window_rect(&emu.user, hwnd);
            Rect::new(wr.left, wr.top, wr.right.max(wr.left + c.drop_w), wr.bottom + c.drop_h).write(emu, lp);
            1
        }
        CB_SETITEMHEIGHT => {
            st(emu, hwnd).map(|c| c.item_h = (lp & 0xFFFF) as i32);
            paint::invalidate(emu, hwnd, None, true);
            0
        }
        CB_GETITEMHEIGHT => {
            if wp as i32 == -1 { get(emu, hwnd).field_h as u32 } else { item_height(emu, hwnd) as u32 }
        }
        CB_SETEXTENDEDUI => {
            st(emu, hwnd).map(|c| c.ext_ui = wp != 0);
            0
        }
        CB_GETEXTENDEDUI => get(emu, hwnd).ext_ui as u32,
        CB_GETTOPINDEX => get(emu, hwnd).m.top as u32,
        CB_SETTOPINDEX => {
            st(emu, hwnd).map(|c| c.m.top = wp as usize);
            0
        }
        CB_SETDROPPEDWIDTH => {
            st(emu, hwnd).map(|c| c.drop_w = wp as i32);
            wp
        }
        CB_GETDROPPEDWIDTH => {
            let c = get(emu, hwnd);
            c.drop_w.max(tree::window_rect(&emu.user, hwnd).width()) as u32
        }
        CB_LIMITTEXT => 1,
        CB_GETEDITSEL | CB_SETEDITSEL => err,
        _ => defproc::def_window_proc(emu, hwnd, msg, wp, lp),
    }
}

fn paint_combo(emu: &mut Emu, hwnd: u32) {
    let c = get(emu, hwnd);
    let s = style(emu, hwnd);
    let en = enabled(emu, hwnd);
    paint_with(emu, hwnd, |emu, hdc, rc| {
        let brush = ctl_brush(emu, hwnd, hdc, WM_CTLCOLOREDIT);
        gfx::fill_brush(emu, hdc, rc, brush);
        gfx::edge(emu, hdc, rc, EDGE_SUNKEN, BF_RECT);
        let bw = METRIC_SCROLL + 2;
        let btn = Rect::new(rc.right - 2 - bw, rc.top + 2, rc.right - 2, rc.bottom - 2);
        gfx::fill_sys(emu, hdc, btn, COLOR_BTNFACE);
        gfx::edge(emu, hdc, btn, if c.list != 0 { EDGE_SUNKEN } else { EDGE_RAISED }, BF_RECT);
        let col = gfx::sys_color(emu, if en { COLOR_BTNTEXT } else { COLOR_GRAYTEXT });
        gfx::set_text_color(emu, hdc, col);
        gfx::set_bk_mode(emu, hdc, TRANSPARENT);
        gfx::text(emu, hdc, "v", btn, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        let field = Rect::new(rc.left + 3, rc.top + 3, btn.left - 1, rc.bottom - 3);
        let cur = c.m.cur.and_then(|i| c.m.items.get(i).map(|it| (i, it.clone())));
        if s & CBS_OWNERDRAWFIXED != 0 {
            let state = if c.focus { ODS_SELECTED | ODS_FOCUS } else { 0 };
            let (i, data) = cur.as_ref().map_or((u32::MAX, 0), |(i, it)| (*i as u32, it.data));
            draw_item(emu, hwnd, ODT_COMBOBOX, i, ODA_DRAWENTIRE, state, hdc, field, data);
            return;
        }
        if c.focus && c.list == 0 {
            gfx::fill_sys(emu, hdc, field, COLOR_HIGHLIGHT);
        }
        let tc = gfx::sys_color(emu, if !en { COLOR_GRAYTEXT } else if c.focus && c.list == 0 { COLOR_HIGHLIGHTTEXT } else { COLOR_WINDOWTEXT });
        gfx::set_text_color(emu, hdc, tc);
        let t = cur.map_or_else(|| super::text(emu, hwnd), |(_, it)| it.text);
        gfx::text(emu, hdc, &t, Rect::new(field.left + 1, field.top, field.right, field.bottom), DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
    });
}
