//! Nested modal loops for MessageBoxW, DialogBoxIndirectParamW and TrackPopupMenuEx.
//!
//! An HLE call cannot loop inside Rust while other threads run, so the modal API is a re-entrant state machine:
//! the first invocation creates the window and pushes a ModalFrame for the thread; every invocation then pumps the
//! thread's queued messages and returns `Block` when the queue is empty. The trap re-executes the API on wake
//! (`retry > 0`) and pumping continues with the innermost frame of the thread. Nested modal calls made by dispatched
//! window procedures push and pop their own frames inside the outer call.

use super::constants::*;
use super::message::{dispatch, translate, wait_for_messages};
use super::queue::{self, Filter};
use super::types::*;
use super::{create, dialog, menu, tree, winapi};
use crate::api::{ApiResult, WaitSpec};
use crate::emu::Emu;
use crate::kernel::ThreadId;

/// Messages dispatched per invocation before yielding to other threads.
const PUMP_BUDGET: u32 = 256;

/// Runs the modal loop. `start` creates the modal window on the first invocation (Err = immediate return value).
pub fn run(emu: &mut Emu, tid: ThreadId, retry: u32, start: impl FnOnce(&mut Emu) -> Result<ModalFrame, u32>) -> ApiResult {
    if retry == 0 {
        match start(emu) {
            Ok(f) => emu.user.modal.entry(tid).or_default().push(f),
            Err(r) => return ApiResult::Ret(r),
        }
    }
    let mut budget = PUMP_BUDGET;
    loop {
        let Some(frame) = emu.user.modal.get(&tid).and_then(|s| s.last()).copied() else { return ApiResult::Ret(0) };
        if frame.result.is_some() || !tree::exists(&emu.user, frame.hwnd) {
            emu.user.modal.get_mut(&tid).unwrap().pop();
            return ApiResult::Ret(finish(emu, frame));
        }
        if budget == 0 {
            return ApiResult::Block(WaitSpec { until: None, timeout_ms: Some(0) });
        }
        budget -= 1;
        let Some(m) = queue::next_message(emu, tid, Filter::any(), true) else { return wait_for_messages(tid) };
        queue::queue(&mut emu.user, tid).last = m;
        if m.msg == WM_QUIT {
            // Leave the loop and let the outer message loop see WM_QUIT too.
            queue::queue(&mut emu.user, tid).quit = Some(m.wparam);
            set_result(emu, tid, frame.hwnd, if frame.kind == ModalKind::Menu { 0 } else { IDCANCEL });
            continue;
        }
        let handled = match frame.kind {
            ModalKind::Dialog | ModalKind::MessageBox => dialog::defdlg::is_dialog_message(emu, frame.hwnd, &m),
            ModalKind::Menu => false,
        };
        if !handled {
            translate(emu, tid, &m);
            dispatch(emu, &m);
        }
    }
}

fn set_result(emu: &mut Emu, tid: ThreadId, hwnd: u32, r: u32) {
    if let Some(f) = emu.user.modal.get_mut(&tid).and_then(|s| s.iter_mut().rev().find(|f| f.hwnd == hwnd)) {
        if f.result.is_none() {
            f.result = Some(r);
        }
    }
}

/// Ends the modal loop that owns `hwnd` (any thread). False if `hwnd` runs no modal loop.
pub fn end(emu: &mut Emu, hwnd: u32, result: u32) -> bool {
    for stack in emu.user.modal.values_mut() {
        if let Some(f) = stack.iter_mut().rev().find(|f| f.hwnd == hwnd) {
            if f.result.is_none() {
                f.result = Some(result);
            }
            return true;
        }
    }
    false
}

pub fn is_modal(emu: &Emu, hwnd: u32) -> bool {
    emu.user.modal.values().any(|s| s.iter().any(|f| f.hwnd == hwnd))
}

fn finish(emu: &mut Emu, f: ModalFrame) -> u32 {
    let r = f.result.unwrap_or(0);
    if f.disabled_owner != 0 {
        winapi::enable_window(emu, f.disabled_owner, true);
    }
    match f.kind {
        ModalKind::Menu => menu::popup::close_all(emu),
        ModalKind::Dialog | ModalKind::MessageBox => {
            if tree::exists(&emu.user, f.hwnd) {
                create::destroy_window(emu, f.hwnd);
            }
        }
    }
    if f.disabled_owner != 0 && tree::exists(&emu.user, f.disabled_owner) {
        super::focus::activate(emu, f.disabled_owner, WA_ACTIVE);
    }
    r
}
