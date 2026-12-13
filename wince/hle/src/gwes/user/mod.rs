//! USER: window classes and windows, per-thread message queues, input, painting coordination, dialogs, built-in
//! controls, menus, accelerators, string resources, commctrl. Owner: user agent.
//! The pub signatures in this file are the contract: keep them. Add submodules freely.

use crate::api::ApiTable;
use crate::emu::{Emu, InputEvent};
use crate::kernel::ThreadId;

#[derive(Default)]
pub struct UserState {}

pub fn init(emu: &mut Emu) {
    let _ = emu;
}

/// Registers USER APIs (docs/api-ownership.md, "gwes/user"), including the "gwes.internal" window procedures of the
/// built-in classes (BUTTON, STATIC, EDIT, LISTBOX, COMBOBOX, SCROLLBAR, #32770, menus) so they have thunk addresses.
pub fn register(t: &mut ApiTable) {
    let _ = t;
}

/// Pointer and key input from the host (screen pixels).
pub fn inject_input(emu: &mut Emu, ev: InputEvent) {
    let _ = (emu, ev);
    todo!("user::inject_input")
}

/// True if the thread's queue has something matching a QS_* wake mask (MsgWaitForMultipleObjectsEx).
pub fn has_messages(emu: &Emu, tid: ThreadId, wake_mask: u32) -> bool {
    let _ = (emu, tid, wake_mask);
    todo!("user::has_messages")
}

pub fn post_message(emu: &mut Emu, hwnd: u32, msg: u32, wparam: u32, lparam: u32) -> bool {
    let _ = (emu, hwnd, msg, wparam, lparam);
    todo!("user::post_message")
}

/// Same-thread SendMessage (calls the window procedure synchronously).
pub fn send_message(emu: &mut Emu, hwnd: u32, msg: u32, wparam: u32, lparam: u32) -> u32 {
    let _ = (emu, hwnd, msg, wparam, lparam);
    todo!("user::send_message")
}

/// Called before each time slice with Platform::now_ms(): makes due timers visible to their queues.
pub fn tick(emu: &mut Emu, now_ms: f64) {
    let _ = (emu, now_ms);
}

/// Earliest Platform::now_ms() time a timer fires; f64::INFINITY if none.
pub fn next_timer_ms(emu: &mut Emu) -> f64 {
    let _ = emu;
    f64::INFINITY
}
