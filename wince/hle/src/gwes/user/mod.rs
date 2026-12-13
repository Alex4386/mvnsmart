//! USER: window classes and windows, per-thread message queues, input, painting coordination, dialogs, built-in
//! controls, menus, accelerators, string resources, commctrl. Owner: user agent.
//! The pub signatures in this file are the contract: keep them. Add submodules freely.

use crate::api::ApiTable;
use crate::emu::{Emu, InputEvent};
use crate::gwes::Point;
use crate::kernel::ThreadId;
use std::collections::{BTreeMap, HashMap};

pub mod constants;
pub mod region;
pub mod types;

mod class;
mod commctrl;
mod controls;
mod create;
mod defproc;
mod dialog;
mod focus;
mod gfx;
mod input;
mod menu;
mod message;
mod misc;
mod modal;
mod msgbox;
mod nonclient;
mod paint;
mod queue;
mod register;
mod resource;
mod timer;
mod tree;
mod winapi;
mod winpos;
mod wndproc;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_audit;

use types::*;

#[derive(Default)]
pub struct UserState {
    pub(crate) classes: Vec<Option<Class>>,
    pub(crate) windows: BTreeMap<u32, Window>,
    /// Top-level windows in z-order, topmost first.
    pub(crate) top_level: Vec<u32>,
    pub(crate) next_hwnd: u32,
    pub(crate) queues: HashMap<ThreadId, Queue>,
    pub(crate) timers: Vec<Timer>,
    pub(crate) next_timer_id: u32,
    /// Latest Platform::now_ms() seen by tick().
    pub(crate) now: f64,
    pub(crate) focus: u32,
    pub(crate) active: u32,
    pub(crate) capture: u32,
    /// GetKeyState bits per VK: 0x80 down, 0x01 toggled; plus 0x02 "pressed since last GetAsyncKeyState".
    pub(crate) keys: Vec<u8>,
    /// Characters the host attached to the last key-down of each VK (for TranslateMessage).
    pub(crate) key_chars: HashMap<u32, u32>,
    pub(crate) cursor_pos: Point,
    pub(crate) cursor: u32,
    pub(crate) cursors: HashMap<(u32, String), u32>,
    pub(crate) last_click: ClickInfo,
    pub(crate) nc_track: Option<NcTrack>,
    pub(crate) menus: menu::model::MenuTable,
    pub(crate) accels: HashMap<u32, Vec<resource::Accel>>,
    pub(crate) next_accel: u32,
    /// String atoms (RegisterWindowMessageW, RegisterClipboardFormatW), id = ATOM_FIRST + index.
    pub(crate) atoms: Vec<String>,
    pub(crate) modal: HashMap<ThreadId, Vec<ModalFrame>>,
    pub(crate) next_send_id: u32,
    /// Replies of cross-thread SendMessageW calls, by send id (None = not processed yet).
    pub(crate) replies: HashMap<u32, Option<u32>>,
    /// Sends a thread is blocked on, innermost last.
    pub(crate) pending_sends: HashMap<ThreadId, Vec<u32>>,
    /// Dialog base units of the system font (computed once).
    pub(crate) base_units: Option<(i32, i32)>,
    /// Thread of the API call being executed (for helpers that need one).
    pub(crate) cur_tid: ThreadId,
    /// Unit tests: skip GDI and kernel calls that the test environment does not provide.
    pub(crate) headless: bool,
    /// Unit tests: every call of a guest window procedure (hwnd, msg, wParam, lParam), in order.
    #[cfg(test)]
    pub(crate) test_log: Vec<(u32, u32, u32, u32)>,
    /// Unit tests: stands in for every guest window procedure.
    #[cfg(test)]
    pub(crate) test_proc: Option<fn(&mut Emu, u32, u32, u32, u32) -> u32>,
}

pub fn init(emu: &mut Emu) {
    class::register_builtin_classes(emu);
    emu.user.next_hwnd = 0x0003_0004;
    emu.user.next_timer_id = 1;
    emu.user.next_send_id = 1;
    emu.user.next_accel = 0x0005_0000;
    emu.user.keys = vec![0; 256];
}

/// Registers USER APIs (docs/api-owners.md, "gwes/user"), including the "gwes.internal" window procedures of the
/// built-in classes (BUTTON, STATIC, EDIT, LISTBOX, COMBOBOX, SCROLLBAR, #32770, menus) so they have thunk addresses.
pub fn register(t: &mut ApiTable) {
    register::register(t);
}

/// Pointer and key input from the host (screen pixels).
pub fn inject_input(emu: &mut Emu, ev: InputEvent) {
    input::inject(emu, ev);
}

/// True if the thread's queue has something matching a QS_* wake mask (MsgWaitForMultipleObjectsEx).
pub fn has_messages(emu: &Emu, tid: ThreadId, wake_mask: u32) -> bool {
    queue::has_messages(emu, tid, wake_mask)
}

pub fn post_message(emu: &mut Emu, hwnd: u32, msg: u32, wparam: u32, lparam: u32) -> bool {
    let tid = wndproc::cur_tid(emu);
    queue::post(emu, tid, hwnd, msg, wparam, lparam)
}

/// PostThreadMessage to thread `tid` (no window).
pub fn post_thread_message(emu: &mut Emu, tid: ThreadId, msg: u32, wparam: u32, lparam: u32) {
    queue::post_to_thread(emu, tid, 0, msg, wparam, lparam);
}

/// Same-thread SendMessage (calls the window procedure synchronously).
pub fn send_message(emu: &mut Emu, hwnd: u32, msg: u32, wparam: u32, lparam: u32) -> u32 {
    wndproc::send(emu, hwnd, msg, wparam, lparam)
}

/// Called before each time slice with Platform::now_ms(): makes due timers visible to their queues.
pub fn tick(emu: &mut Emu, now_ms: f64) {
    timer::tick(emu, now_ms);
}

/// Earliest Platform::now_ms() time a timer fires; f64::INFINITY if none.
pub fn next_timer_ms(emu: &mut Emu) -> f64 {
    timer::next_due(emu)
}
