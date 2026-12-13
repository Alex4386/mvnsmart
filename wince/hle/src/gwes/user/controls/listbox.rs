//! LISTBOX: LB_* core set, single/multiple selection, LBS_SORT/NOTIFY/OWNERDRAWFIXED/HASSTRINGS, scrolling,
//! LBN_SELCHANGE/LBN_DBLCLK. Also the drop-down list of combo boxes (`combo != 0`).

use super::super::constants::*;
use super::super::{defproc, focus, gfx, paint, tree};
use super::list_model::ListModel;
use super::{common, ctl_brush, draw_item, enabled, lp_point, notify, paint_with, style, ControlState};
use crate::emu::Emu;
use crate::gwes::Rect;
use crate::mem;

#[derive(Debug, Default, Clone)]
pub struct ListState {
    pub m: ListModel,
    pub item_h: i32,
    pub focus: bool,
    pub tracking: bool,
    /// The combo box this list drops down for (ComboLBox windows), else 0.
    pub combo: u32,
}

pub fn st(emu: &mut Emu, hwnd: u32) -> Option<&mut ListState> {
    let w = tree::win_mut(&mut emu.user, hwnd)?;
    if !matches!(w.ctl, ControlState::List(_)) {
        let mut l = ListState::default();
        l.m.sorted = w.style & LBS_SORT != 0;
        l.m.multi = w.style & (LBS_MULTIPLESEL | LBS_EXTENDEDSEL) != 0;
        w.ctl = ControlState::List(l);
    }
    match &mut w.ctl {
        ControlState::List(l) => Some(l),
        _ => None,
    }
}

pub fn get(emu: &mut Emu, hwnd: u32) -> ListState {
    st(emu, hwnd).cloned().unwrap_or_default()
}

fn owner_draw(s: u32) -> bool {
    s & (LBS_OWNERDRAWFIXED | LBS_OWNERDRAWVARIABLE) != 0
}

fn has_strings(s: u32) -> bool {
    !owner_draw(s) || s & LBS_HASSTRINGS != 0
}

pub fn item_height(emu: &mut Emu, hwnd: u32) -> i32 {
    let h = get(emu, hwnd).item_h;
    if h > 0 {
        return h;
    }
    let f = tree::win(&emu.user, hwnd).map_or(0, |w| w.font);
    let h = gfx::measure(emu, f, "X", DT_SINGLELINE, 0).1 + 2;
    st(emu, hwnd).map(|l| l.item_h = h);
    h
}

fn rows(emu: &mut Emu, hwnd: u32) -> usize {
    let (_, ch) = tree::client_size(&emu.user, hwnd);
    (ch / item_height(emu, hwnd)).max(1) as usize
}

/// Refreshes the window scroll bar from the model.
fn sync_scroll(emu: &mut Emu, hwnd: u32) {
    let n = get(emu, hwnd).m.len();
    let r = rows(emu, hwnd);
    let top = get(emu, hwnd).m.top;
    if let Some(w) = tree::win_mut(&mut emu.user, hwnd) {
        w.vscroll.min = 0;
        w.vscroll.max = n.saturating_sub(1) as i32;
        w.vscroll.page = r as u32;
        w.vscroll.pos = top as i32;
        if w.style & WS_VSCROLL != 0 {
            w.nc_dirty = true;
        }
    }
}

fn changed(emu: &mut Emu, hwnd: u32) {
    sync_scroll(emu, hwnd);
    paint::invalidate(emu, hwnd, None, true);
}

fn read_item(emu: &mut Emu, hwnd: u32, lp: u32) -> (String, u32) {
    if has_strings(style(emu, hwnd)) {
        (if lp != 0 { mem::wstr(emu, lp, None) } else { String::new() }, 0)
    } else {
        (String::new(), lp)
    }
}

/// Selects an item as the user would: updates the model and notifies (LBN_SELCHANGE with LBS_NOTIFY).
fn user_select(emu: &mut Emu, hwnd: u32, i: usize, toggle: bool) {
    let r = rows(emu, hwnd);
    let mut changed_sel = false;
    st(emu, hwnd).map(|l| {
        if i >= l.m.len() {
            return;
        }
        if l.m.multi && toggle {
            l.m.items[i].selected = !l.m.items[i].selected;
            l.m.caret = i;
            l.m.cur = Some(i);
            changed_sel = true;
        } else if l.m.cur != Some(i) {
            l.m.set_cur(i as i32);
            changed_sel = true;
        }
        l.m.ensure_visible(i, r);
    });
    changed(emu, hwnd);
    if changed_sel && style(emu, hwnd) & LBS_NOTIFY != 0 {
        notify(emu, hwnd, LBN_SELCHANGE);
    }
}

fn index_at(emu: &mut Emu, hwnd: u32, y: i32) -> Option<usize> {
    let l = get(emu, hwnd);
    let ih = item_height(emu, hwnd);
    if y < 0 {
        return None;
    }
    let i = l.m.top + (y / ih) as usize;
    (i < l.m.len()).then_some(i)
}

pub fn proc_(emu: &mut Emu, hwnd: u32, msg: u32, wp: u32, lp: u32) -> u32 {
    if let Some(r) = common(emu, hwnd, msg, wp, lp) {
        if msg == WM_SETFONT {
            st(emu, hwnd).map(|l| l.item_h = 0);
            sync_scroll(emu, hwnd);
        }
        return r;
    }
    let s = style(emu, hwnd);
    let err = LB_ERR;
    match msg {
        WM_CREATE => {
            st(emu, hwnd);
            if owner_draw(s) {
                let id = super::ctl_id(emu, hwnd);
                let mut d = super::super::wndproc::words(&[ODT_LISTBOX, id, 0, 0, 0, 0]);
                let p = tree::parent(&emu.user, hwnd);
                if p != 0 {
                    super::super::wndproc::send_with_struct(emu, p, WM_MEASUREITEM, id, &mut d);
                    let h = super::super::wndproc::word_at(&d, 4) as i32;
                    if h > 0 {
                        st(emu, hwnd).map(|l| l.item_h = h);
                    }
                }
            }
            sync_scroll(emu, hwnd);
            0
        }
        WM_SIZE => {
            sync_scroll(emu, hwnd);
            0
        }
        WM_PAINT => {
            paint_list(emu, hwnd);
            0
        }
        WM_ERASEBKGND => 1,
        WM_GETDLGCODE => DLGC_WANTARROWS | DLGC_WANTCHARS,
        WM_SETFOCUS | WM_KILLFOCUS => {
            st(emu, hwnd).map(|l| l.focus = msg == WM_SETFOCUS);
            paint::invalidate(emu, hwnd, None, true);
            if s & LBS_NOTIFY != 0 {
                notify(emu, hwnd, if msg == WM_SETFOCUS { LBN_SETFOCUS } else { LBN_KILLFOCUS });
            }
            0
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let combo = get(emu, hwnd).combo;
            let (x, y) = lp_point(lp);
            let (cw, ch) = tree::client_size(&emu.user, hwnd);
            if combo != 0 && !Rect::new(0, 0, cw, ch).contains(x, y) {
                super::combobox::close_dropdown(emu, combo, false);
                return 0;
            }
            if combo == 0 {
                focus::set_focus(emu, hwnd);
            }
            focus::set_capture(emu, hwnd);
            st(emu, hwnd).map(|l| l.tracking = true);
            if let Some(i) = index_at(emu, hwnd, y) {
                user_select(emu, hwnd, i, true);
                if msg == WM_LBUTTONDBLCLK && s & LBS_NOTIFY != 0 {
                    notify(emu, hwnd, LBN_DBLCLK);
                }
            }
            0
        }
        WM_MOUSEMOVE => {
            let l = get(emu, hwnd);
            if (l.tracking || l.combo != 0) && !l.m.multi {
                let (_, y) = lp_point(lp);
                if let Some(i) = index_at(emu, hwnd, y) {
                    user_select(emu, hwnd, i, false);
                }
            }
            0
        }
        WM_LBUTTONUP => {
            let l = get(emu, hwnd);
            st(emu, hwnd).map(|l| l.tracking = false);
            if l.combo != 0 {
                let (x, y) = lp_point(lp);
                let (cw, ch) = tree::client_size(&emu.user, hwnd);
                if l.tracking && Rect::new(0, 0, cw, ch).contains(x, y) {
                    super::combobox::close_dropdown(emu, l.combo, true);
                }
                return 0;
            }
            if emu.user.capture == hwnd {
                focus::release_capture(emu);
            }
            0
        }
        WM_KEYDOWN => {
            let l = get(emu, hwnd);
            let n = l.m.len();
            if n == 0 {
                return 0;
            }
            let r = rows(emu, hwnd);
            let cur = l.m.cur.unwrap_or(0) as i64;
            let next = match wp {
                VK_UP => cur - 1,
                VK_DOWN => cur + 1,
                VK_PRIOR => cur - r as i64,
                VK_NEXT => cur + r as i64,
                VK_HOME => 0,
                VK_END => n as i64 - 1,
                VK_RETURN if l.combo != 0 => {
                    super::combobox::close_dropdown(emu, l.combo, true);
                    return 0;
                }
                VK_ESCAPE if l.combo != 0 => {
                    super::combobox::close_dropdown(emu, l.combo, false);
                    return 0;
                }
                _ => return 0,
            };
            user_select(emu, hwnd, next.clamp(0, n as i64 - 1) as usize, false);
            0
        }
        WM_VSCROLL => {
            let l = get(emu, hwnd);
            let r = rows(emu, hwnd) as i64;
            let max_top = (l.m.len() as i64 - r).max(0);
            let top = l.m.top as i64;
            let nt = match wp & 0xFFFF {
                SB_LINEUP => top - 1,
                SB_LINEDOWN => top + 1,
                SB_PAGEUP => top - r,
                SB_PAGEDOWN => top + r,
                SB_THUMBTRACK | SB_THUMBPOSITION => (wp >> 16) as i64,
                SB_TOP => 0,
                SB_BOTTOM => max_top,
                _ => top,
            };
            st(emu, hwnd).map(|l| l.m.top = nt.clamp(0, max_top) as usize);
            changed(emu, hwnd);
            0
        }
        _ => messages(emu, hwnd, msg, wp, lp, s, err),
    }
}

fn messages(emu: &mut Emu, hwnd: u32, msg: u32, wp: u32, lp: u32, s: u32, err: u32) -> u32 {
    let ret = |o: Option<usize>| o.map_or(err, |v| v as u32);
    match msg {
        LB_ADDSTRING => {
            let (t, d) = read_item(emu, hwnd, lp);
            let i = st(emu, hwnd).map(|l| l.m.add(t, d));
            changed(emu, hwnd);
            ret(i)
        }
        LB_INSERTSTRING => {
            let (t, d) = read_item(emu, hwnd, lp);
            let i = st(emu, hwnd).and_then(|l| l.m.insert(wp as i32, t, d));
            changed(emu, hwnd);
            ret(i)
        }
        LB_DELETESTRING => {
            let r = st(emu, hwnd).and_then(|l| l.m.delete(wp as usize));
            changed(emu, hwnd);
            ret(r)
        }
        LB_RESETCONTENT => {
            st(emu, hwnd).map(|l| l.m.reset());
            changed(emu, hwnd);
            0
        }
        LB_GETCOUNT => get(emu, hwnd).m.len() as u32,
        LB_GETCURSEL => {
            let l = get(emu, hwnd);
            if l.m.multi { l.m.caret as u32 } else { ret(l.m.cur) }
        }
        LB_SETCURSEL => {
            let r = rows(emu, hwnd);
            let ok = st(emu, hwnd).map(|l| {
                let ok = l.m.set_cur(wp as i32);
                if ok && (wp as i32) >= 0 {
                    l.m.ensure_visible(wp as usize, r);
                }
                ok
            });
            changed(emu, hwnd);
            if ok == Some(true) && (wp as i32) >= 0 { wp } else { err }
        }
        LB_GETTEXT | LB_GETTEXTLEN => {
            let l = get(emu, hwnd);
            let Some(it) = l.m.items.get(wp as usize).cloned() else { return err };
            if !has_strings(s) {
                if msg == LB_GETTEXT && lp != 0 {
                    mem::w32(emu, lp, it.data);
                }
                return 4;
            }
            let n = it.text.encode_utf16().count() as u32;
            if msg == LB_GETTEXT && lp != 0 {
                mem::write_wstr(emu, lp, &it.text, None);
            }
            n
        }
        LB_FINDSTRING | LB_FINDSTRINGEXACT | LB_SELECTSTRING => {
            let t = if lp != 0 { mem::wstr(emu, lp, None) } else { String::new() };
            let l = get(emu, hwnd);
            let found = l.m.find(wp as i32, &t, msg == LB_FINDSTRINGEXACT);
            if msg == LB_SELECTSTRING {
                if let Some(i) = found {
                    let r = rows(emu, hwnd);
                    st(emu, hwnd).map(|l| {
                        l.m.set_cur(i as i32);
                        l.m.ensure_visible(i, r);
                    });
                    changed(emu, hwnd);
                }
            }
            ret(found)
        }
        LB_GETITEMDATA => get(emu, hwnd).m.items.get(wp as usize).map_or(err, |i| i.data),
        LB_SETITEMDATA => {
            let ok = st(emu, hwnd).and_then(|l| l.m.items.get_mut(wp as usize)).map(|i| i.data = lp).is_some();
            if ok { 0 } else { err }
        }
        LB_GETSEL => get(emu, hwnd).m.items.get(wp as usize).map_or(err, |i| i.selected as u32),
        LB_SETSEL => {
            let l = get(emu, hwnd);
            if !l.m.multi {
                return err;
            }
            st(emu, hwnd).map(|l| {
                if lp as i32 == -1 {
                    l.m.items.iter_mut().for_each(|i| i.selected = wp != 0);
                } else if let Some(i) = l.m.items.get_mut(lp as usize) {
                    i.selected = wp != 0;
                }
            });
            changed(emu, hwnd);
            0
        }
        LB_GETSELCOUNT => {
            let l = get(emu, hwnd);
            if !l.m.multi { err } else { l.m.items.iter().filter(|i| i.selected).count() as u32 }
        }
        LB_GETSELITEMS => {
            let l = get(emu, hwnd);
            let sel: Vec<usize> = l.m.items.iter().enumerate().filter(|(_, i)| i.selected).map(|(n, _)| n).take(wp as usize).collect();
            for (k, i) in sel.iter().enumerate() {
                mem::w32(emu, lp + 4 * k as u32, *i as u32);
            }
            sel.len() as u32
        }
        LB_GETTOPINDEX => get(emu, hwnd).m.top as u32,
        LB_SETTOPINDEX => {
            let n = get(emu, hwnd).m.len();
            if wp as usize >= n.max(1) {
                return err;
            }
            st(emu, hwnd).map(|l| l.m.top = wp as usize);
            changed(emu, hwnd);
            0
        }
        LB_GETITEMHEIGHT => item_height(emu, hwnd) as u32,
        LB_SETITEMHEIGHT => {
            st(emu, hwnd).map(|l| l.item_h = (lp & 0xFFFF) as i32);
            changed(emu, hwnd);
            0
        }
        LB_GETITEMRECT => {
            let l = get(emu, hwnd);
            if wp as usize >= l.m.len() {
                return err;
            }
            let ih = item_height(emu, hwnd);
            let (cw, _) = tree::client_size(&emu.user, hwnd);
            let y = (wp as i32 - l.m.top as i32) * ih;
            Rect::new(0, y, cw, y + ih).write(emu, lp);
            1
        }
        LB_ITEMFROMPOINT => {
            let (x, y) = lp_point(lp);
            let (cw, ch) = tree::client_size(&emu.user, hwnd);
            let outside = !Rect::new(0, 0, cw, ch).contains(x, y);
            let n = get(emu, hwnd).m.len();
            let i = index_at(emu, hwnd, y.max(0)).unwrap_or(n.saturating_sub(1));
            (i as u32 & 0xFFFF) | ((outside as u32) << 16)
        }
        LB_GETCARETINDEX => get(emu, hwnd).m.caret as u32,
        LB_SETCARETINDEX => {
            st(emu, hwnd).map(|l| l.m.caret = wp as usize);
            changed(emu, hwnd);
            0
        }
        _ => defproc::def_window_proc(emu, hwnd, msg, wp, lp),
    }
}

fn paint_list(emu: &mut Emu, hwnd: u32) {
    let l = get(emu, hwnd);
    let s = style(emu, hwnd);
    let en = enabled(emu, hwnd);
    let ih = item_height(emu, hwnd);
    paint_with(emu, hwnd, |emu, hdc, rc| {
        let brush = ctl_brush(emu, hwnd, hdc, WM_CTLCOLORLISTBOX);
        gfx::fill_brush(emu, hdc, rc, brush);
        let fg = gfx::sys_color(emu, if en { COLOR_WINDOWTEXT } else { COLOR_GRAYTEXT });
        gfx::set_bk_mode(emu, hdc, TRANSPARENT);
        for (row, i) in (l.m.top..l.m.len()).enumerate() {
            let y = row as i32 * ih;
            if y >= rc.bottom {
                break;
            }
            let it = &l.m.items[i];
            let r = Rect::new(0, y, rc.right, y + ih);
            let sel = it.selected || (!l.m.multi && l.m.cur == Some(i));
            if owner_draw(s) {
                let mut state = if sel { ODS_SELECTED } else { 0 };
                if l.focus && l.m.caret == i {
                    state |= ODS_FOCUS;
                }
                if !en {
                    state |= ODS_DISABLED;
                }
                draw_item(emu, hwnd, ODT_LISTBOX, i as u32, ODA_DRAWENTIRE, state, hdc, r, it.data);
                continue;
            }
            if sel {
                gfx::fill_sys(emu, hdc, r, COLOR_HIGHLIGHT);
                let c = gfx::sys_color(emu, COLOR_HIGHLIGHTTEXT);
                gfx::set_text_color(emu, hdc, c);
            } else {
                gfx::set_text_color(emu, hdc, fg);
            }
            let tr = Rect::new(2, y, rc.right - 2, y + ih);
            gfx::text(emu, hdc, &it.text, tr, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
        }
    });
}
