//! Popup menu windows ("#32768") and TrackPopupMenuEx. A chain of popups (root plus open submenus) is driven by
//! the root, which holds the mouse capture. With a modal frame (TrackPopupMenuEx) the choice ends the loop;
//! popups opened by a command bar are not modal and post WM_COMMAND.

use super::model::MenuItem;
use crate::api::{ApiCall, ApiResult};
use crate::emu::Emu;
use crate::gwes::user::class::ClassRef;
use crate::gwes::user::constants::*;
use crate::gwes::user::controls::{lp_point, paint_with, ControlState};
use crate::gwes::user::create::{create_window, destroy_window, CreateParams};
use crate::gwes::user::types::*;
use crate::gwes::user::wndproc::send;
use crate::gwes::user::{defproc, focus, gfx, modal, paint, queue, tree, winpos};
use crate::gwes::{Point, Rect};
use crate::kernel::ThreadId;

#[derive(Debug, Default, Clone)]
pub struct PopupState {
    pub menu: u32,
    /// Window receiving WM_INITMENUPOPUP / WM_COMMAND.
    pub owner: u32,
    pub flags: u32,
    pub sel: Option<usize>,
    /// Open submenu popup, parent popup, root popup.
    pub child: u32,
    pub parent: u32,
    pub root: u32,
    pub item_h: i32,
    pub pressed: bool,
}

const SEPARATOR_H: i32 = 8;
const TEXT_PAD: i32 = 20;

fn st(emu: &Emu, hwnd: u32) -> Option<PopupState> {
    match tree::win(&emu.user, hwnd).map(|w| &w.ctl) {
        Some(ControlState::Menu(p)) => Some(p.clone()),
        _ => None,
    }
}

fn st_mut(emu: &mut Emu, hwnd: u32) -> Option<&mut PopupState> {
    match tree::win_mut(&mut emu.user, hwnd).map(|w| &mut w.ctl) {
        Some(ControlState::Menu(p)) => Some(p),
        _ => None,
    }
}

fn items(emu: &Emu, menu: u32) -> Vec<MenuItem> {
    emu.user.menus.get(menu).map_or_else(Vec::new, |m| m.items.clone())
}

fn item_height(emu: &mut Emu) -> i32 {
    gfx::measure(emu, 0, "X", DT_SINGLELINE, 0).1 + 6
}

/// Item rectangles in popup client coordinates.
fn layout(items: &[MenuItem], width: i32, ih: i32) -> Vec<Rect> {
    let mut y = 0;
    items
        .iter()
        .map(|it| {
            let h = if it.is_separator() { SEPARATOR_H } else { ih };
            let r = Rect::new(0, y, width, y + h);
            y += h;
            r
        })
        .collect()
}

/// Opens a popup for `menu` at screen (x, y) with TPM alignment flags.
pub fn open(emu: &mut Emu, tid: ThreadId, menu: u32, x: i32, y: i32, owner: u32, flags: u32, parent: u32) -> Option<u32> {
    emu.user.menus.get(menu)?;
    if flags & TPM_NONOTIFY == 0 && tree::exists(&emu.user, owner) {
        send(emu, owner, WM_INITMENUPOPUP, menu, 0);
    }
    let its = items(emu, menu);
    let ih = item_height(emu);
    let mut w = 60;
    for it in &its {
        if !it.is_separator() {
            let t = it.text.replace('\t', "    ");
            w = w.max(gfx::measure(emu, 0, &t, DT_SINGLELINE, 0).0 + 2 * TEXT_PAD);
        }
    }
    let h: i32 = layout(&its, w, ih).last().map_or(ih, |r| r.bottom) + 2;
    let w = w + 2;
    let mut px = if flags & TPM_RIGHTALIGN != 0 { x - w } else if flags & TPM_CENTERALIGN != 0 { x - w / 2 } else { x };
    let mut py = if flags & TPM_BOTTOMALIGN != 0 { y - h } else if flags & TPM_VCENTERALIGN != 0 { y - h / 2 } else { y };
    let s = paint::screen_rect(emu);
    px = px.min(s.right - w).max(s.left);
    py = py.min(s.bottom - h).max(s.top);
    let p = CreateParams {
        ex_style: WS_EX_TOPMOST | WS_EX_NOACTIVATE,
        class: ClassRef::Name("#32768".into()),
        name: String::new(),
        style: WS_POPUP | WS_BORDER,
        x: px,
        y: py,
        w,
        h,
        parent: owner,
        menu: 0,
        hinstance: 0,
        param: 0,
        name_ptr: 0,
        class_ptr: 0,
    };
    let hwnd = create_window(emu, tid, &p).ok()?;
    let root = if parent != 0 { st(emu, parent).map_or(hwnd, |p| p.root) } else { hwnd };
    if let Some(wn) = tree::win_mut(&mut emu.user, hwnd) {
        wn.ctl = ControlState::Menu(PopupState { menu, owner, flags, sel: None, child: 0, parent, root, item_h: ih, pressed: false });
    }
    if parent != 0 {
        st_mut(emu, parent).map(|p| p.child = hwnd);
    }
    winpos::show(emu, hwnd, true, false);
    if parent == 0 {
        focus::set_capture(emu, hwnd);
    }
    Some(hwnd)
}

/// Closes every menu popup.
pub fn close_all(emu: &mut Emu) {
    let pops: Vec<u32> = emu.user.windows.values().filter(|w| matches!(w.ctl, ControlState::Menu(_))).map(|w| w.hwnd).collect();
    if pops.contains(&emu.user.capture) {
        emu.user.capture = 0;
    }
    for h in pops {
        destroy_window(emu, h);
    }
}

fn close_children(emu: &mut Emu, hwnd: u32) {
    let child = st(emu, hwnd).map_or(0, |p| p.child);
    if child != 0 {
        close_children(emu, child);
        destroy_window(emu, child);
        st_mut(emu, hwnd).map(|p| p.child = 0);
    }
}

/// Ends menu tracking with a command (`Some(id)`) or cancellation.
fn finish(emu: &mut Emu, root: u32, choice: Option<u32>) {
    let Some(p) = st(emu, root) else { return };
    let modal_result = if p.flags & TPM_RETURNCMD != 0 { choice.unwrap_or(0) } else { choice.is_some() as u32 };
    if !modal::end(emu, root, modal_result) {
        close_all(emu);
    }
    if let (Some(id), false) = (choice, p.flags & TPM_RETURNCMD != 0) {
        if tree::exists(&emu.user, p.owner) {
            let tid = tree::win(&emu.user, p.owner).map_or(0, |w| w.tid);
            queue::post(emu, tid, p.owner, WM_COMMAND, id & 0xFFFF, 0);
        }
    }
    if modal::is_modal(emu, root) {
        // Hide right away; the modal loop destroys the popups when it returns.
        for h in tree::stacking(&emu.user) {
            if matches!(tree::win(&emu.user, h).map(|w| &w.ctl), Some(ControlState::Menu(_))) {
                winpos::show(emu, h, false, false);
            }
        }
        if emu.user.capture == root {
            emu.user.capture = 0;
        }
    }
}

/// The popup of the chain (deepest first) under a screen point, and the item index there.
fn locate(emu: &Emu, root: u32, pt: Point) -> Option<(u32, Option<usize>)> {
    let mut chain = vec![root];
    while let Some(c) = st(emu, *chain.last().unwrap()).map(|p| p.child).filter(|&c| c != 0) {
        chain.push(c);
    }
    for &h in chain.iter().rev() {
        let wr = tree::window_rect(&emu.user, h);
        if !wr.contains(pt.x, pt.y) {
            continue;
        }
        let p = st(emu, h)?;
        let o = tree::client_origin(&emu.user, h);
        let (cw, _) = tree::client_size(&emu.user, h);
        let its = items(emu, p.menu);
        let idx = layout(&its, cw, p.item_h).iter().position(|r| r.contains(pt.x - o.x, pt.y - o.y));
        return Some((h, idx));
    }
    None
}

fn hover(emu: &mut Emu, popup: u32, idx: Option<usize>) {
    let Some(p) = st(emu, popup) else { return };
    if p.sel == idx {
        return;
    }
    st_mut(emu, popup).map(|s| s.sel = idx);
    paint::invalidate(emu, popup, None, true);
    close_children(emu, popup);
    let its = items(emu, p.menu);
    if let Some(i) = idx {
        let it = &its[i];
        if it.submenu != 0 && it.enabled() {
            let (cw, _) = tree::client_size(&emu.user, popup);
            let r = layout(&its, cw, p.item_h)[i];
            let o = tree::client_origin(&emu.user, popup);
            let tid = tree::win(&emu.user, popup).map_or(0, |w| w.tid);
            open(emu, tid, it.submenu, o.x + cw, o.y + r.top, p.owner, p.flags & !(TPM_RIGHTALIGN | TPM_CENTERALIGN | TPM_BOTTOMALIGN | TPM_VCENTERALIGN), popup);
        }
    }
}

pub fn proc_(emu: &mut Emu, hwnd: u32, msg: u32, wp: u32, lp: u32) -> u32 {
    match msg {
        WM_PAINT => {
            paint_popup(emu, hwnd);
            0
        }
        WM_ERASEBKGND => 1,
        WM_MOUSEACTIVATE => 3,
        WM_LBUTTONDOWN | WM_MOUSEMOVE | WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
            let Some(p) = st(emu, hwnd) else { return 0 };
            let root = p.root;
            let (x, y) = lp_point(lp);
            let o = tree::client_origin(&emu.user, hwnd);
            let pt = Point { x: x + o.x, y: y + o.y };
            match locate(emu, root, pt) {
                None => {
                    if msg == WM_LBUTTONDOWN || (msg == WM_LBUTTONUP && st(emu, root).is_some_and(|r| r.pressed)) {
                        finish(emu, root, None);
                    }
                }
                Some((popup, idx)) => {
                    if msg == WM_LBUTTONDOWN {
                        st_mut(emu, root).map(|r| r.pressed = true);
                    }
                    hover(emu, popup, idx);
                    if msg == WM_LBUTTONUP {
                        let its = items(emu, st(emu, popup).map_or(0, |p| p.menu));
                        if let Some(it) = idx.and_then(|i| its.get(i)) {
                            if it.enabled() && !it.is_separator() && it.submenu == 0 {
                                finish(emu, root, Some(it.id));
                            }
                        }
                    }
                }
            }
            0
        }
        WM_CAPTURECHANGED => {
            let root = st(emu, hwnd).map_or(0, |p| p.root);
            if root == hwnd && lp != hwnd && !modal::is_modal(emu, hwnd) {
                close_all(emu);
            } else if root == hwnd && lp != hwnd {
                modal::end(emu, hwnd, 0);
            }
            0
        }
        WM_KEYDOWN if wp == VK_ESCAPE => {
            let root = st(emu, hwnd).map_or(hwnd, |p| p.root);
            finish(emu, root, None);
            0
        }
        _ => defproc::def_window_proc(emu, hwnd, msg, wp, lp),
    }
}

fn paint_popup(emu: &mut Emu, hwnd: u32) {
    let Some(p) = st(emu, hwnd) else { return };
    let its = items(emu, p.menu);
    paint_with(emu, hwnd, |emu, hdc, rc| {
        gfx::fill_sys(emu, hdc, rc, COLOR_MENU);
        gfx::set_bk_mode(emu, hdc, TRANSPARENT);
        for (i, (it, r)) in its.iter().zip(layout(&its, rc.width(), p.item_h)).enumerate() {
            if it.is_separator() {
                let mid = r.top + r.height() / 2 - 1;
                gfx::edge(emu, hdc, Rect::new(r.left + 2, mid, r.right - 2, mid + 2), EDGE_ETCHED, BF_TOP);
                continue;
            }
            let hl = p.sel == Some(i) && it.enabled();
            if hl {
                gfx::fill_sys(emu, hdc, r, COLOR_HIGHLIGHT);
            }
            let ci = if !it.enabled() { COLOR_GRAYTEXT } else if hl { COLOR_HIGHLIGHTTEXT } else { COLOR_MENUTEXT };
            let c = gfx::sys_color(emu, ci);
            gfx::set_text_color(emu, hdc, c);
            if it.state & MF_CHECKED != 0 {
                let m = Rect::new(r.left + 6, r.top + r.height() / 2 - 3, r.left + 12, r.top + r.height() / 2 + 3);
                gfx::fill(emu, hdc, m, c);
            }
            let (label, accel) = it.text.split_once('\t').unwrap_or((&it.text, ""));
            let tr = Rect::new(r.left + TEXT_PAD, r.top, r.right - TEXT_PAD, r.bottom);
            gfx::text(emu, hdc, label, tr, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
            if !accel.is_empty() {
                gfx::text(emu, hdc, accel, tr, DT_RIGHT | DT_VCENTER | DT_SINGLELINE);
            }
            if it.submenu != 0 {
                gfx::text(emu, hdc, ">", Rect::new(r.right - TEXT_PAD, r.top, r.right - 4, r.bottom), DT_RIGHT | DT_VCENTER | DT_SINGLELINE);
            }
        }
    });
}

/// TrackPopupMenuEx(hMenu, uFlags, x, y, hWnd, lptpm): a modal loop until a choice or cancellation.
pub fn api_track_popup_menu_ex(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    let (menu, flags, x, y, owner) = (c.arg(emu, 0), c.arg(emu, 1), c.arg_i(emu, 2), c.arg_i(emu, 3), c.arg(emu, 4));
    let tid = c.tid;
    modal::run(emu, tid, c.retry, |emu| {
        close_all(emu);
        let h = open(emu, tid, menu, x, y, owner, flags, 0).ok_or(0u32)?;
        Ok(ModalFrame { hwnd: h, kind: ModalKind::Menu, result: None, disabled_owner: 0 })
    })
}
