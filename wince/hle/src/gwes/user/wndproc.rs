//! Window procedure plumbing: built-in procedures vs guest procedures, synchronous sends, and the guest-callable
//! "gwes.internal" thunks of the built-in procedures.

use super::types::*;
use super::{commctrl, controls, defproc, dialog, menu, tree};
use crate::api::{ApiCall, ApiResult};
use crate::emu::Emu;
use crate::kernel::{self, ThreadId};
use crate::{loader, mem};

/// Fake thunk addresses for built-in procedures in headless unit tests (no loader).
const HEADLESS_THUNK_BASE: u32 = 0xF00F_0000;

pub fn cur_tid(emu: &mut Emu) -> ThreadId {
    if emu.user.headless { emu.user.cur_tid } else { kernel::current_thread(emu) }
}

/// Guest-callable address of a procedure (GetWindowLongW(GWL_WNDPROC), GetClassInfoW, ...).
pub fn proc_addr(emu: &mut Emu, p: Proc) -> u32 {
    match p {
        Proc::Guest(a) => a,
        Proc::Internal(i) => {
            if emu.user.headless {
                let idx = InternalProc::ALL.iter().position(|&x| x == i).unwrap_or(0) as u32;
                HEADLESS_THUNK_BASE + 4 * idx
            } else {
                loader::thunk_for(emu, INTERNAL_DLL, i.name())
            }
        }
    }
}

/// Maps an address back to a built-in procedure when it is one of our thunks (or coredll's DefWindowProcW /
/// DefDlgProcW thunks), so built-in procedures are always called directly.
pub fn resolve_proc(emu: &mut Emu, addr: u32) -> Proc {
    if emu.user.headless {
        if (HEADLESS_THUNK_BASE..HEADLESS_THUNK_BASE + 4 * InternalProc::ALL.len() as u32).contains(&addr) {
            return Proc::Internal(InternalProc::ALL[((addr - HEADLESS_THUNK_BASE) / 4) as usize]);
        }
        return Proc::Guest(addr);
    }
    if let Some(def) = loader::api_for_thunk(emu, addr) {
        if def.dll == INTERNAL_DLL {
            if let Some(&p) = InternalProc::ALL.iter().find(|p| p.name() == def.name) {
                return Proc::Internal(p);
            }
        } else if def.dll == "coredll.dll" && def.name == "DefWindowProcW" {
            return Proc::Internal(InternalProc::Def);
        } else if def.dll == "coredll.dll" && def.name == "DefDlgProcW" {
            return Proc::Internal(InternalProc::Dialog);
        }
    }
    Proc::Guest(addr)
}

/// Runs a built-in procedure.
pub fn call_internal(emu: &mut Emu, p: InternalProc, hwnd: u32, msg: u32, wp: u32, lp: u32) -> u32 {
    match p {
        InternalProc::Def => defproc::def_window_proc(emu, hwnd, msg, wp, lp),
        InternalProc::Button => controls::button::proc_(emu, hwnd, msg, wp, lp),
        InternalProc::Static => controls::static_ctl::proc_(emu, hwnd, msg, wp, lp),
        InternalProc::Edit => controls::edit::proc_(emu, hwnd, msg, wp, lp),
        InternalProc::ListBox => controls::listbox::proc_(emu, hwnd, msg, wp, lp),
        InternalProc::ComboBox => controls::combobox::proc_(emu, hwnd, msg, wp, lp),
        InternalProc::ComboLBox => controls::combobox::lbox_proc(emu, hwnd, msg, wp, lp),
        InternalProc::ScrollBar => controls::scrollbar::proc_(emu, hwnd, msg, wp, lp),
        InternalProc::Dialog => dialog::defdlg::def_dlg_proc(emu, hwnd, msg, wp, lp),
        InternalProc::Menu => menu::popup::proc_(emu, hwnd, msg, wp, lp),
        InternalProc::CommandBar => commctrl::proc_(emu, hwnd, msg, wp, lp),
    }
}

/// Calls a window procedure: built-in ones directly, other HLE thunks through their ApiFn, guest code through the
/// kernel.
pub fn call_proc(emu: &mut Emu, p: Proc, hwnd: u32, msg: u32, wp: u32, lp: u32) -> u32 {
    match p {
        Proc::Internal(i) => call_internal(emu, i, hwnd, msg, wp, lp),
        Proc::Guest(0) => 0,
        Proc::Guest(addr) => {
            if !emu.user.headless {
                if let Some(def) = loader::api_for_thunk(emu, addr) {
                    let tid = cur_tid(emu);
                    let mut c = ApiCall {
                        dll: def.dll,
                        name: def.name,
                        tid,
                        retry: 0,
                        timed_out: false,
                        sp: 0,
                        regs: [hwnd, msg, wp, lp],
                    };
                    return match (def.func)(emu, &mut c) {
                        ApiResult::Ret(v) | ApiResult::Ret64(v, _) => v,
                        _ => 0,
                    };
                }
                return kernel::call_guest(emu, addr, &[hwnd, msg, wp, lp]);
            }
            #[cfg(test)]
            {
                emu.user.test_log.push((hwnd, msg, wp, lp));
                if let Some(f) = emu.user.test_proc {
                    return f(emu, hwnd, msg, wp, lp);
                }
            }
            0
        }
    }
}

/// Calls a procedure on behalf of a guest API call (DispatchMessageW, SendMessageW, CallWindowProcW): guest code is
/// tail-called so it runs with no HLE frame beneath it (it may run modal loops, block or switch threads), everything
/// else is called synchronously.
pub fn call_proc_for(emu: &mut Emu, c: &ApiCall, p: Proc, hwnd: u32, msg: u32, wp: u32, lp: u32) -> ApiResult {
    if let Proc::Guest(addr) = p
        && addr != 0
        && !emu.user.headless
        && kernel::is_direct_trap(emu, c)
        && loader::api_for_thunk(emu, addr).is_none()
    {
        return kernel::tail_call(emu, addr, &[hwnd, msg, wp, lp]);
    }
    ApiResult::Ret(call_proc(emu, p, hwnd, msg, wp, lp))
}

/// Synchronous SendMessage to the window's current procedure. 0 for invalid windows.
pub fn send(emu: &mut Emu, hwnd: u32, msg: u32, wp: u32, lp: u32) -> u32 {
    let Some(p) = tree::win(&emu.user, hwnd).map(|w| w.proc_) else { return 0 };
    call_proc(emu, p, hwnd, msg, wp, lp)
}

/// Sends a message whose lParam points to a structure: the bytes are placed in guest memory for the call and read
/// back afterwards. Built-in procedures get the same guest pointer.
pub fn send_with_struct(emu: &mut Emu, hwnd: u32, msg: u32, wp: u32, data: &mut [u8]) -> u32 {
    if emu.user.headless {
        return send(emu, hwnd, msg, wp, 0);
    }
    let addr = kernel::heap_alloc(emu, data.len() as u32, false);
    if addr == 0 {
        return 0;
    }
    mem::write(emu, addr, data);
    let r = send(emu, hwnd, msg, wp, addr);
    mem::read_into(emu, addr, data);
    kernel::heap_free(emu, addr);
    r
}

/// Little-endian packing helper for message structures.
pub fn words(v: &[u32]) -> Vec<u8> {
    v.iter().flat_map(|w| w.to_le_bytes()).collect()
}

pub fn word_at(data: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([data[4 * i], data[4 * i + 1], data[4 * i + 2], data[4 * i + 3]])
}

/// True when the window runs built-in code (no guest code would see message structures).
pub fn is_internal(emu: &Emu, hwnd: u32) -> bool {
    tree::win(&emu.user, hwnd).is_some_and(|w| matches!(w.proc_, Proc::Internal(_)))
}

macro_rules! internal_api {
    ($($fname:ident => $variant:ident),* $(,)?) => {
        $(
            pub fn $fname(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
                emu.user.cur_tid = c.tid;
                let [h, m, w, l] = c.regs;
                ApiResult::Ret(call_internal(emu, InternalProc::$variant, h, m, w, l))
            }
        )*
        /// (name, ApiFn) of every "gwes.internal" export.
        pub fn internal_exports() -> Vec<(&'static str, crate::api::ApiFn)> {
            vec![$((InternalProc::$variant.name(), $fname as crate::api::ApiFn)),*]
        }
    };
}

internal_api! {
    api_def_proc => Def,
    api_button_proc => Button,
    api_static_proc => Static,
    api_edit_proc => Edit,
    api_listbox_proc => ListBox,
    api_combobox_proc => ComboBox,
    api_combolbox_proc => ComboLBox,
    api_scrollbar_proc => ScrollBar,
    api_dialog_proc => Dialog,
    api_menu_proc => Menu,
    api_commandbar_proc => CommandBar,
}
