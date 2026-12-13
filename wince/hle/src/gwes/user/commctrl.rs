//! commctrl.dll: InitCommonControls(Ex), the CE command bar (a real 26 px child window showing a menu bar, combo
//! boxes and the close/OK/help adornments) and the PropertySheet family (unsupported: fails with a warning).

use super::class::ClassRef;
use super::constants::*;
use super::controls::{lp_point, paint_with, ControlState};
use super::create::{create_window, CreateParams};
use super::menu::{api::load_menu, popup};
use super::wndproc::send;
use super::{defproc, gfx, paint, queue, tree, winpos};
use crate::api::{ApiCall, ApiResult};
use crate::emu::Emu;
use crate::gwes::Rect;
use crate::loader::{self, ResId};
use crate::platform::LogLevel;

#[derive(Debug, Default, Clone)]
pub struct CmdBarState {
    pub menu: u32,
    pub adornments: u32,
    pub has_close: bool,
    pub images: u32,
    /// (button index, control window)
    pub items: Vec<(u32, u32)>,
}

const TITLE_PAD: i32 = 8;
const ADORN_W: i32 = 22;

fn st(emu: &Emu, hwnd: u32) -> Option<CmdBarState> {
    match tree::win(&emu.user, hwnd).map(|w| &w.ctl) {
        Some(ControlState::CommandBar(s)) => Some(s.clone()),
        _ => None,
    }
}

fn st_mut(emu: &mut Emu, hwnd: u32) -> Option<&mut CmdBarState> {
    let w = tree::win_mut(&mut emu.user, hwnd)?;
    if !matches!(w.ctl, ControlState::CommandBar(_)) {
        w.ctl = ControlState::CommandBar(CmdBarState::default());
    }
    match &mut w.ctl {
        ControlState::CommandBar(s) => Some(s),
        _ => None,
    }
}

/// Menu title rectangles (client coordinates) for the top-level menu items.
fn titles(emu: &mut Emu, hwnd: u32) -> Vec<(Rect, usize)> {
    let Some(s) = st(emu, hwnd) else { return Vec::new() };
    let items = emu.user.menus.get(s.menu).map_or_else(Vec::new, |m| m.items.clone());
    let (_, ch) = tree::client_size(&emu.user, hwnd);
    let mut x = 2;
    let mut out = Vec::new();
    for (i, it) in items.iter().enumerate() {
        if it.is_separator() {
            continue;
        }
        let w = gfx::measure(emu, 0, &it.text, DT_SINGLELINE, 0).0 + 2 * TITLE_PAD;
        out.push((Rect::new(x, 2, x + w, ch - 2), i));
        x += w;
    }
    out
}

/// Adornment buttons from the right: (rect, kind) with kind 0 close, 1 OK, 2 help.
fn adornments(emu: &Emu, hwnd: u32) -> Vec<(Rect, u32)> {
    let Some(s) = st(emu, hwnd) else { return Vec::new() };
    let (cw, ch) = tree::client_size(&emu.user, hwnd);
    let mut x = cw - 2;
    let mut out = Vec::new();
    let mut add = |kind: u32| {
        out.push((Rect::new(x - ADORN_W, 3, x, ch - 3), kind));
        x -= ADORN_W + 2;
    };
    if s.has_close {
        add(0);
    }
    if s.adornments & CMDBAR_OK != 0 {
        add(1);
    }
    if s.adornments & CMDBAR_HELP != 0 {
        add(2);
    }
    out
}

fn post_parent(emu: &mut Emu, hwnd: u32, msg: u32, wp: u32, lp: u32) {
    let p = tree::parent(&emu.user, hwnd);
    if let Some(tid) = tree::win(&emu.user, p).map(|w| w.tid) {
        queue::post(emu, tid, p, msg, wp, lp);
    }
}

pub fn proc_(emu: &mut Emu, hwnd: u32, msg: u32, wp: u32, lp: u32) -> u32 {
    match msg {
        WM_CREATE => {
            st_mut(emu, hwnd);
            0
        }
        WM_PAINT => {
            let t = titles(emu, hwnd);
            let a = adornments(emu, hwnd);
            let items = st(emu, hwnd).and_then(|s| emu.user.menus.get(s.menu).map(|m| m.items.clone())).unwrap_or_default();
            paint_with(emu, hwnd, |emu, hdc, rc| {
                gfx::fill_sys(emu, hdc, rc, COLOR_BTNFACE);
                gfx::edge(emu, hdc, Rect::new(rc.left, rc.bottom - 2, rc.right, rc.bottom), EDGE_ETCHED, BF_TOP);
                gfx::set_bk_mode(emu, hdc, TRANSPARENT);
                for (r, i) in &t {
                    let en = items[*i].enabled();
                    let c = gfx::sys_color(emu, if en { COLOR_MENUTEXT } else { COLOR_GRAYTEXT });
                    gfx::set_text_color(emu, hdc, c);
                    gfx::text(emu, hdc, &items[*i].text, *r, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                }
                for (r, kind) in &a {
                    gfx::edge(emu, hdc, *r, EDGE_RAISED, BF_RECT);
                    let c = gfx::sys_color(emu, COLOR_BTNTEXT);
                    gfx::set_text_color(emu, hdc, c);
                    let label = ["X", "OK", "?"][*kind as usize];
                    gfx::text(emu, hdc, label, *r, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                }
            });
            0
        }
        WM_ERASEBKGND => 1,
        WM_LBUTTONDOWN => {
            let (x, y) = lp_point(lp);
            for (r, kind) in adornments(emu, hwnd) {
                if r.contains(x, y) {
                    match kind {
                        0 => post_parent(emu, hwnd, WM_CLOSE, 0, 0),
                        1 => post_parent(emu, hwnd, WM_COMMAND, IDOK, 0),
                        _ => post_parent(emu, hwnd, WM_HELP, 0, 0),
                    }
                    return 0;
                }
            }
            let menu = st(emu, hwnd).map_or(0, |s| s.menu);
            for (r, i) in titles(emu, hwnd) {
                if !r.contains(x, y) {
                    continue;
                }
                let Some(it) = emu.user.menus.get(menu).map(|m| m.items[i].clone()) else { break };
                if !it.enabled() {
                    break;
                }
                let parent = tree::parent(&emu.user, hwnd);
                if it.submenu != 0 {
                    let o = tree::client_origin(&emu.user, hwnd);
                    let tid = tree::win(&emu.user, hwnd).map_or(0, |w| w.tid);
                    popup::close_all(emu);
                    popup::open(emu, tid, it.submenu, o.x + r.left, o.y + r.bottom + 2, parent, 0, 0);
                } else {
                    post_parent(emu, hwnd, WM_COMMAND, it.id & 0xFFFF, 0);
                }
                break;
            }
            0
        }
        // Notifications of embedded controls go to the command bar's parent.
        WM_COMMAND | WM_NOTIFY => {
            let p = tree::parent(&emu.user, hwnd);
            if p != 0 { send(emu, p, msg, wp, lp) } else { 0 }
        }
        WM_DESTROY => {
            if let Some(m) = st(emu, hwnd).map(|s| s.menu).filter(|&m| m != 0) {
                emu.user.menus.destroy(m);
            }
            0
        }
        _ => defproc::def_window_proc(emu, hwnd, msg, wp, lp),
    }
}

pub fn api_command_bar_create(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    let (hinst, parent, id) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2));
    let (pw, _) = tree::client_size(&emu.user, parent);
    let p = CreateParams {
        ex_style: 0,
        class: ClassRef::Name(TOOLBARCLASSNAME.into()),
        name: String::new(),
        style: WS_CHILD | WS_VISIBLE | CCS_TOP | CCS_NOPARENTALIGN | CCS_NORESIZE,
        x: 0,
        y: 0,
        w: pw,
        h: COMMANDBAR_HEIGHT,
        parent,
        menu: id,
        hinstance: hinst,
        param: 0,
        name_ptr: 0,
        class_ptr: 0,
    };
    match create_window(emu, c.tid, &p) {
        Ok(h) => {
            st_mut(emu, h).map(|s| s.has_close = false);
            ApiResult::Ret(h)
        }
        Err(e) => {
            c.set_last_error(emu, e);
            ApiResult::Ret(0)
        }
    }
}

pub fn api_command_bar_show(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    let (h, show) = (c.arg(emu, 0), c.arg(emu, 1) != 0);
    if !tree::exists(&emu.user, h) {
        return ApiResult::Ret(0);
    }
    winpos::show(emu, h, show, false);
    ApiResult::Ret(1)
}

pub fn api_command_bar_height(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let h = c.arg(emu, 0);
    ApiResult::Ret(tree::win(&emu.user, h).map_or(0, |w| w.rect.height()) as u32)
}

fn set_menu(emu: &mut Emu, h: u32, menu: Option<u32>) -> ApiResult {
    let Some(m) = menu else { return ApiResult::Ret(0) };
    if let Some(old) = st_mut(emu, h).map(|s| std::mem::replace(&mut s.menu, m)).filter(|&o| o != 0 && o != m) {
        emu.user.menus.destroy(old);
    }
    paint::invalidate(emu, h, None, true);
    ApiResult::Ret(1)
}

pub fn api_command_bar_insert_menubar(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, hinst, id) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2));
    let m = load_menu(emu, hinst, &ResId::Id(id as u16));
    set_menu(emu, h, m)
}

/// CommandBar_InsertMenubarEx(hwndCB, hInst, pszMenu, iButton): with hInst 0, pszMenu is an HMENU.
pub fn api_command_bar_insert_menubar_ex(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, hinst, name) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2));
    let m = if hinst == 0 {
        emu.user.menus.get(name).map(|_| name)
    } else {
        let id = loader::read_res_id(emu, name);
        load_menu(emu, hinst, &id)
    };
    set_menu(emu, h, m)
}

pub fn api_command_bar_get_menu(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let h = c.arg(emu, 0);
    ApiResult::Ret(st(emu, h).map_or(0, |s| s.menu))
}

pub fn api_command_bar_draw_menu_bar(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let h = c.arg(emu, 0);
    paint::invalidate(emu, h, None, true);
    ApiResult::Ret(1)
}

pub fn api_command_bar_add_adornments(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, flags) = (c.arg(emu, 0), c.arg(emu, 1));
    let ok = st_mut(emu, h).map(|s| {
        s.adornments |= flags;
        s.has_close = true;
    });
    paint::invalidate(emu, h, None, true);
    ApiResult::bool(ok.is_some())
}

pub fn api_command_bar_add_bitmap(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, n) = (c.arg(emu, 0), c.arg(emu, 3));
    match st_mut(emu, h) {
        Some(s) => {
            let first = s.images;
            s.images += n;
            ApiResult::Ret(first)
        }
        None => ApiResult::Ret(0xFFFF_FFFF),
    }
}

/// CommandBar_InsertComboBox(hwndCB, hInst, iWidth, dwStyle, idComboBox, iButton).
pub fn api_command_bar_insert_combo_box(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    let (h, hinst, width, style, id, button) = (c.arg(emu, 0), c.arg(emu, 1), c.arg_i(emu, 2), c.arg(emu, 3), c.arg(emu, 4), c.arg(emu, 5));
    if !tree::exists(&emu.user, h) {
        return ApiResult::Ret(0);
    }
    let x = titles(emu, h).last().map_or(2, |(r, _)| r.right + 4)
        + st(emu, h).map_or(0, |s| s.items.iter().filter_map(|&(_, w)| tree::win(&emu.user, w).map(|w| w.rect.width() + 4)).sum::<i32>());
    let p = CreateParams {
        ex_style: 0,
        class: ClassRef::Name("COMBOBOX".into()),
        name: String::new(),
        style: style | WS_CHILD | WS_VISIBLE,
        x,
        y: 2,
        w: width,
        h: 200,
        parent: h,
        menu: id,
        hinstance: hinst,
        param: 0,
        name_ptr: 0,
        class_ptr: 0,
    };
    match create_window(emu, c.tid, &p) {
        Ok(cb) => {
            st_mut(emu, h).map(|s| s.items.push((button, cb)));
            ApiResult::Ret(cb)
        }
        Err(_) => ApiResult::Ret(0),
    }
}

pub fn api_command_bar_get_item_window(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, button) = (c.arg(emu, 0), c.arg(emu, 1));
    ApiResult::Ret(st(emu, h).and_then(|s| s.items.iter().find(|i| i.0 == button).map(|i| i.1)).unwrap_or(0))
}

pub fn api_is_command_bar_message(_emu: &mut Emu, _c: &mut ApiCall) -> ApiResult {
    ApiResult::Ret(0)
}

pub fn api_init_common_controls(_emu: &mut Emu, _c: &mut ApiCall) -> ApiResult {
    ApiResult::Void
}

pub fn api_init_common_controls_ex(_emu: &mut Emu, _c: &mut ApiCall) -> ApiResult {
    ApiResult::Ret(1)
}

pub fn api_create_property_sheet_page(emu: &mut Emu, _c: &mut ApiCall) -> ApiResult {
    emu.log(LogLevel::Warn, "user", "CreatePropertySheetPageW: property sheets are not supported");
    ApiResult::Ret(0)
}

pub fn api_destroy_property_sheet_page(_emu: &mut Emu, _c: &mut ApiCall) -> ApiResult {
    ApiResult::Ret(1)
}

pub fn api_property_sheet(emu: &mut Emu, _c: &mut ApiCall) -> ApiResult {
    emu.log(LogLevel::Warn, "user", "PropertySheetW: property sheets are not supported");
    ApiResult::Ret(0xFFFF_FFFF)
}
