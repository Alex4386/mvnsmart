//! Window timers: SetTimer, KillTimer, tick() and next_due(). A due timer becomes "ready" and is retrieved as
//! WM_TIMER when nothing else is queued; several expirations before retrieval coalesce into one message.

use super::constants::*;
use super::types::Timer;
use super::{tree, wndproc};
use crate::api::{ApiCall, ApiResult};
use crate::emu::Emu;
use crate::kernel::{self, ThreadId};

/// Message time (GetTickCount).
pub fn now_tick(emu: &mut Emu) -> u32 {
    if emu.user.headless { emu.user.now as u32 } else { kernel::tick_count(emu) }
}

pub fn tick(emu: &mut Emu, now: f64) {
    emu.user.now = now;
    for t in emu.user.timers.iter_mut() {
        if !t.ready && now >= t.due {
            t.ready = true;
            // Skip missed periods: the next expiry is one period from now.
            t.due = now + t.elapse as f64;
        }
    }
}

pub fn next_due(emu: &mut Emu) -> f64 {
    emu.user.timers.iter().filter(|t| !t.ready).map(|t| t.due).fold(f64::INFINITY, f64::min)
}

/// SetTimer. Returns the timer id (a new id when hwnd is 0), 0 on failure.
pub fn set_timer(emu: &mut Emu, tid: ThreadId, hwnd: u32, id: u32, elapse: u32, proc_: u32) -> u32 {
    let owner = if hwnd != 0 {
        match tree::win(&emu.user, hwnd) {
            Some(w) => w.tid,
            None => return 0,
        }
    } else {
        tid
    };
    let elapse = elapse.max(USER_TIMER_MINIMUM);
    // A thread timer (hwnd NULL) whose id matches an existing timer of the thread replaces it; any other id is
    // ignored and a new one is chosen.
    let existing = hwnd == 0 && id != 0 && emu.user.timers.iter().any(|t| t.hwnd == 0 && t.id == id && t.tid == owner);
    let id = if hwnd == 0 && !existing {
        let mut n = emu.user.next_timer_id.max(1);
        while emu.user.timers.iter().any(|t| t.hwnd == 0 && t.id == n) {
            n = n.wrapping_add(1).max(1);
        }
        emu.user.next_timer_id = n.wrapping_add(1).max(1);
        n
    } else {
        id
    };
    let due = emu.user.now + elapse as f64;
    if let Some(t) = emu.user.timers.iter_mut().find(|t| t.hwnd == hwnd && t.id == id && (hwnd != 0 || t.tid == owner)) {
        t.elapse = elapse;
        t.due = due;
        t.proc_ = proc_;
        t.ready = false;
    } else {
        emu.user.timers.push(Timer { hwnd, id, elapse, due, proc_, tid: owner, ready: false });
    }
    if hwnd == 0 { id } else { id.max(1) }
}

/// KillTimer. Thread timers (hwnd 0) belong to `tid`; window timers are found by (hwnd, id).
pub fn kill_timer(emu: &mut Emu, tid: ThreadId, hwnd: u32, id: u32) -> bool {
    let n = emu.user.timers.len();
    emu.user.timers.retain(|t| !(t.hwnd == hwnd && t.id == id && (hwnd != 0 || t.tid == tid)));
    n != emu.user.timers.len()
}

pub fn kill_window_timers(emu: &mut Emu, hwnd: u32) {
    emu.user.timers.retain(|t| t.hwnd != hwnd);
}

pub fn api_set_timer(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (hwnd, id, elapse, proc_) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2), c.arg(emu, 3));
    if hwnd != 0 && !tree::exists(&emu.user, hwnd) {
        c.set_last_error(emu, ERROR_INVALID_WINDOW_HANDLE);
        return ApiResult::Ret(0);
    }
    emu.user.now = emu.plat.now_ms();
    ApiResult::Ret(set_timer(emu, c.tid, hwnd, id, elapse, proc_))
}

pub fn api_kill_timer(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (hwnd, id) = (c.arg(emu, 0), c.arg(emu, 1));
    ApiResult::bool(kill_timer(emu, c.tid, hwnd, id))
}

/// Calls a TIMERPROC (DispatchMessageW of a WM_TIMER with lParam set).
pub fn call_timer_proc(emu: &mut Emu, proc_: u32, hwnd: u32, id: u32) {
    let t = now_tick(emu);
    wndproc::call_proc(emu, super::types::Proc::Guest(proc_), hwnd, WM_TIMER, id, t);
}
