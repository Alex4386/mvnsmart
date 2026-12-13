//! DefDlgProcW, EndDialog and IsDialogMessageW.

use super::super::constants::*;
use super::super::controls::ControlState;
use super::super::message::{dispatch, read_msg, translate};
use super::super::types::*;
use super::super::wndproc::{call_proc, resolve_proc, send};
use super::super::{class, defproc, gfx, modal, queue, tree, winpos};
use super::items::{focus_control, next_group_item, next_tab_item};
use super::{DialogState, InternalDlg};
use crate::api::{ApiCall, ApiResult};
use crate::emu::Emu;
use crate::gwes::Rect;

fn state(emu: &Emu, hwnd: u32) -> Option<DialogState> {
    match tree::win(&emu.user, hwnd).map(|w| &w.ctl) {
        Some(ControlState::Dialog(d)) => Some(d.clone()),
        _ => None,
    }
}

fn state_mut(emu: &mut Emu, hwnd: u32) -> Option<&mut DialogState> {
    let w = tree::win_mut(&mut emu.user, hwnd)?;
    if !matches!(w.ctl, ControlState::Dialog(_)) {
        // A guest dialog class whose procedure forwards to DefDlgProcW.
        w.ctl = ControlState::Dialog(DialogState::default());
    }
    match &mut w.ctl {
        ControlState::Dialog(d) => Some(d),
        _ => None,
    }
}

fn extra(emu: &Emu, hwnd: u32, off: u32) -> u32 {
    tree::win(&emu.user, hwnd).map_or(0, |w| {
        let o = off as usize;
        if w.extra.len() >= o + 4 { u32::from_le_bytes(w.extra[o..o + 4].try_into().unwrap()) } else { 0 }
    })
}

/// Messages whose DLGPROC return value is the result itself (not DWL_MSGRESULT).
fn direct_result(msg: u32) -> bool {
    matches!(msg, WM_CTLCOLORMSGBOX..=WM_CTLCOLORSTATIC | WM_COMPAREITEM | WM_VKEYTOASCII | WM_CHARTOITEM | WM_QUERYDRAGICON | WM_INITDIALOG)
}

/// The default push button's id: DM_SETDEFID, else IDOK.
pub fn default_id(emu: &mut Emu, dlg: u32) -> u32 {
    let r = send(emu, dlg, DM_GETDEFID, 0, 0);
    if r >> 16 == DC_HASDEFID { r & 0xFFFF } else { IDOK }
}

pub fn def_dlg_proc(emu: &mut Emu, hwnd: u32, msg: u32, wp: u32, lp: u32) -> u32 {
    if !tree::exists(&emu.user, hwnd) {
        return 0;
    }
    let internal = state(emu, hwnd).and_then(|s| s.internal);
    if internal == Some(InternalDlg::MessageBox) {
        if msg == WM_COMMAND {
            let mut id = wp & 0xFFFF;
            if super::items::dlg_item(&emu.user, hwnd, id) == 0 {
                // Esc / close without a Cancel button: an OK-only box returns IDOK, others ignore it.
                let ok_only = super::items::dlg_item(&emu.user, hwnd, IDOK) != 0 && tree::win(&emu.user, hwnd).is_some_and(|w| w.children.len() <= 2);
                if id == IDCANCEL && ok_only {
                    id = IDOK;
                } else {
                    return 0;
                }
            }
            end_dialog(emu, hwnd, id);
            return 0;
        }
    } else {
        let dlgproc = extra(emu, hwnd, DWL_DLGPROC);
        if dlgproc != 0 {
            let p = resolve_proc(emu, dlgproc);
            let r = if p == Proc::Internal(InternalProc::Dialog) { 0 } else { call_proc(emu, p, hwnd, msg, wp, lp) };
            if !tree::exists(&emu.user, hwnd) {
                return 0;
            }
            if r != 0 {
                return if direct_result(msg) { r } else { extra(emu, hwnd, DWL_MSGRESULT) };
            }
        }
    }
    default_dlg(emu, hwnd, msg, wp, lp)
}

fn default_dlg(emu: &mut Emu, hwnd: u32, msg: u32, wp: u32, lp: u32) -> u32 {
    match msg {
        WM_ERASEBKGND => {
            let b = send(emu, hwnd, WM_CTLCOLORDLG, wp, hwnd);
            let (cw, ch) = tree::client_size(&emu.user, hwnd);
            let brush = if b != 0 { b } else { tree::win(&emu.user, hwnd).and_then(|w| class::class_of(&emu.user, w.class)).map_or(COLOR_BTNFACE + 1, |c| c.brush) };
            gfx::fill_brush(emu, wp, Rect::new(0, 0, cw, ch), if brush == 0 { COLOR_BTNFACE + 1 } else { brush });
            1
        }
        WM_CTLCOLORMSGBOX..=WM_CTLCOLORSTATIC => {
            if msg == WM_CTLCOLOREDIT || msg == WM_CTLCOLORLISTBOX {
                defproc::ctl_color(emu, msg, wp)
            } else {
                let c = gfx::sys_color(emu, COLOR_BTNTEXT);
                gfx::set_text_color(emu, wp, c);
                let b = gfx::sys_color(emu, COLOR_BTNFACE);
                gfx::set_bk_color(emu, wp, b);
                gfx::sys_brush(emu, COLOR_BTNFACE)
            }
        }
        WM_CLOSE => {
            let cancel = super::items::dlg_item(&emu.user, hwnd, IDCANCEL);
            if cancel == 0 || tree::is_enabled(&emu.user, cancel) {
                let tid = tree::win(&emu.user, hwnd).map_or(0, |w| w.tid);
                queue::post(emu, tid, hwnd, WM_COMMAND, IDCANCEL | (BN_CLICKED << 16), cancel);
            }
            0
        }
        WM_ACTIVATE => {
            if wp & 0xFFFF == WA_INACTIVE {
                let f = emu.user.focus;
                if tree::is_child(&emu.user, hwnd, f) {
                    state_mut(emu, hwnd).map(|s| s.saved_focus = f);
                }
            } else {
                restore_focus(emu, hwnd);
            }
            0
        }
        WM_SETFOCUS => {
            restore_focus(emu, hwnd);
            0
        }
        WM_SHOWWINDOW => {
            if wp != 0 && !tree::is_child(&emu.user, hwnd, emu.user.focus) && emu.user.active == hwnd {
                restore_focus(emu, hwnd);
            }
            0
        }
        DM_GETDEFID => {
            let id = state(emu, hwnd).map_or(0, |s| s.def_id);
            if id != 0 { id | (DC_HASDEFID << 16) } else { 0 }
        }
        DM_SETDEFID => {
            let old = state(emu, hwnd).map_or(0, |s| s.def_id);
            state_mut(emu, hwnd).map(|s| s.def_id = wp);
            for (id, def) in [(old, false), (wp, true)] {
                let b = super::items::dlg_item(&emu.user, hwnd, id);
                if b != 0 && class::builtin_kind(&emu.user, b) == Some(InternalProc::Button) {
                    let st = tree::win(&emu.user, b).map_or(0, |w| w.style);
                    let k = st & BS_TYPEMASK;
                    if k == BS_PUSHBUTTON || k == BS_DEFPUSHBUTTON {
                        let ns = (st & !BS_TYPEMASK) | if def { BS_DEFPUSHBUTTON } else { BS_PUSHBUTTON };
                        send(emu, b, BM_SETSTYLE, ns, 1);
                    }
                }
            }
            1
        }
        WM_NEXTDLGCTL => {
            let target = if lp & 0xFFFF != 0 { wp } else { next_tab_item(&emu.user, hwnd, emu.user.focus, wp != 0) };
            if target != 0 {
                focus_control(emu, target);
            }
            0
        }
        WM_GETDLGCODE => 0,
        WM_NCDESTROY => {
            let f = state(emu, hwnd).map_or(0, |s| s.own_font);
            gfx::delete_object(emu, f);
            defproc::def_window_proc(emu, hwnd, msg, wp, lp)
        }
        _ => defproc::def_window_proc(emu, hwnd, msg, wp, lp),
    }
}

fn restore_focus(emu: &mut Emu, hwnd: u32) {
    let saved = state(emu, hwnd).map_or(0, |s| s.saved_focus);
    let target = if saved != 0 && tree::is_child(&emu.user, hwnd, saved) { saved } else { next_tab_item(&emu.user, hwnd, 0, false) };
    if target != 0 && !tree::is_child(&emu.user, hwnd, emu.user.focus) {
        focus_control(emu, target);
    }
}

pub fn end_dialog(emu: &mut Emu, hwnd: u32, result: u32) -> bool {
    if !tree::exists(&emu.user, hwnd) {
        return false;
    }
    state_mut(emu, hwnd).map(|s| s.ended = Some(result));
    modal::end(emu, hwnd, result);
    winpos::show(emu, hwnd, false, false);
    true
}

pub fn api_end_dialog(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    let (h, r) = (c.arg(emu, 0), c.arg(emu, 1));
    ApiResult::bool(end_dialog(emu, h, r))
}

pub fn api_def_dlg_proc(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    let [h, m, w, l] = c.regs;
    ApiResult::Ret(def_dlg_proc(emu, h, m, w, l))
}

/// Keyboard navigation of a dialog. Returns true if the message was handled (translated/dispatched or consumed).
pub fn is_dialog_message(emu: &mut Emu, dlg: u32, m: &Msg) -> bool {
    if !tree::exists(&emu.user, dlg) || (m.hwnd != dlg && !tree::is_child(&emu.user, dlg, m.hwnd)) {
        return false;
    }
    let is_key = matches!(m.msg, WM_KEYDOWN | WM_CHAR);
    let code = if is_key && tree::exists(&emu.user, m.hwnd) { send(emu, m.hwnd, WM_GETDLGCODE, m.wparam, 0) } else { 0 };
    let shift = emu.user.keys.get(VK_SHIFT as usize).is_some_and(|k| k & 0x80 != 0);
    let tid = tree::win(&emu.user, dlg).map_or(0, |w| w.tid);
    if m.msg == WM_KEYDOWN && code & (DLGC_WANTALLKEYS | DLGC_WANTMESSAGE) == 0 {
        match m.wparam {
            VK_TAB if code & DLGC_WANTTAB == 0 => {
                let n = next_tab_item(&emu.user, dlg, emu.user.focus, shift);
                if n != 0 {
                    focus_control(emu, n);
                }
                return true;
            }
            VK_LEFT | VK_UP | VK_RIGHT | VK_DOWN if code & DLGC_WANTARROWS == 0 => {
                let prev = m.wparam == VK_LEFT || m.wparam == VK_UP;
                let n = next_group_item(&emu.user, dlg, emu.user.focus, prev);
                if n != 0 {
                    focus_control(emu, n);
                    if send(emu, n, WM_GETDLGCODE, 0, 0) & DLGC_RADIOBUTTON != 0 {
                        send(emu, n, BM_CLICK, 0, 0);
                    }
                }
                return true;
            }
            VK_RETURN => {
                let f = emu.user.focus;
                let fcode = if tree::is_child(&emu.user, dlg, f) { send(emu, f, WM_GETDLGCODE, 0, 0) } else { 0 };
                let (id, ctl) = if fcode & (DLGC_DEFPUSHBUTTON | DLGC_UNDEFPUSHBUTTON) != 0 {
                    (super::super::controls::ctl_id(emu, f), f)
                } else {
                    let id = default_id(emu, dlg);
                    (id, super::items::dlg_item(&emu.user, dlg, id))
                };
                if ctl == 0 || tree::is_enabled(&emu.user, ctl) {
                    send(emu, dlg, WM_COMMAND, (id & 0xFFFF) | (BN_CLICKED << 16), ctl);
                }
                return true;
            }
            VK_ESCAPE => {
                let ctl = super::items::dlg_item(&emu.user, dlg, IDCANCEL);
                send(emu, dlg, WM_COMMAND, IDCANCEL | (BN_CLICKED << 16), ctl);
                return true;
            }
            _ => {}
        }
    }
    if m.msg == WM_CHAR && code & (DLGC_WANTALLKEYS | DLGC_WANTCHARS) == 0 && matches!(m.wparam, 0x09 | 0x0D | 0x1B) {
        return true;
    }
    translate(emu, tid, m);
    dispatch(emu, m);
    true
}

pub fn api_is_dialog_message(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    let (dlg, p) = (c.arg(emu, 0), c.arg(emu, 1));
    let m = read_msg(emu, p);
    ApiResult::bool(is_dialog_message(emu, dlg, &m))
}
