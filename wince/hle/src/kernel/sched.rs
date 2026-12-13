//! The scheduler: round-robin over runnable threads, blocked-thread polling, the kernel clock, and call_guest
//! (synchronous guest callbacks that nest).
//!
//! call_guest frames: `Sched::cg_depth` counts the active Rust call_guest frames. A thread owns the levels of the
//! frames started on it (`Thread::cg_frames`). Any thread may run inside a frame, but a thread that returns to
//! CALLBACK_RETURN for a frame that is not the innermost one is parked (`return_pending`) until the inner frames end.

use super::constants::*;
use super::threads::{self, Thread, Wait};
use super::{ThreadId, cpu, trap};
use crate::api::WaitSpec;
use crate::emu::{Emu, StepResult};
use crate::platform::LogLevel;
use wince_core::abi::*;

#[derive(Default)]
pub struct Sched {
    pub boot_ms: f64,
    /// Virtual time added when a nested callback had to wait for a timeout with nothing else to run.
    pub skew_ms: f64,
    pub cg_depth: u32,
    /// Owner thread of each active call_guest level (index = level - 1).
    pub cg_owner: Vec<ThreadId>,
    /// R0 of the innermost frame once its thread reached CALLBACK_RETURN.
    pub cg_result: Option<u32>,
    pub exited: bool,
    pub yield_now: bool,
    pub rr_last: ThreadId,
    pub wait_seq: u64,
    pub api_calls: u64,
    pub fault_addr: u32,
    pub fault_repeat: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Mode {
    /// `max_insns` bounds the slice when the host clock does not move (e.g. a frozen test clock).
    Slice {
        deadline: f64,
        max_insns: u64,
    },
    Callback {
        level: u32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LoopEnd {
    Busy,
    Idle,
    Exited,
    Done,
}

/// The kernel clock (ms, Platform::now_ms origin plus skew).
pub fn now(emu: &mut Emu) -> f64 {
    emu.plat.now_ms() + emu.kernel.sched.skew_ms
}

fn runnable(t: &Thread, depth: u32) -> bool {
    t.wait.is_none()
        && (t.suspend == 0 || !t.cg_frames.is_empty())
        && (!t.return_pending || t.cg_frames.last() == Some(&depth))
}

/// Wakes threads whose wait condition holds or whose timeout expired.
fn poll_waits(emu: &mut Emu) {
    super::sync::grant_pass(emu);
    let t_now = now(emu);
    let waiting: Vec<ThreadId> =
        emu.kernel.threads.map.iter().filter(|(_, t)| t.wait.is_some()).map(|(&id, _)| id).collect();
    for tid in waiting {
        let pred = emu.kernel.threads.map.get_mut(&tid).and_then(|t| t.wait.as_mut()).and_then(|w| w.until.take());
        let ready = pred.as_ref().is_some_and(|p| p(emu));
        let Some(t) = emu.kernel.threads.map.get_mut(&tid) else { continue };
        let Some(w) = t.wait.as_mut() else { continue };
        if ready {
            t.wait = None;
            t.timed_out = false;
        } else if w.deadline.is_some_and(|d| d <= t_now) {
            t.wait = None;
            t.timed_out = true;
        } else {
            w.until = pred;
        }
    }
}

/// CE scheduling: only runnable threads of the highest priority (lowest value) run; equal priorities round-robin.
/// A lower-priority thread never preempts a runnable higher-priority one, and programs rely on that for mutual
/// exclusion between threads of different priorities.
fn pick_next(emu: &Emu) -> Option<ThreadId> {
    let th = &emu.kernel.threads.map;
    let depth = emu.kernel.sched.cg_depth;
    let best = th.values().filter(|t| runnable(t, depth)).map(|t| t.priority).min()?;
    let eligible = |t: &Thread| t.priority == best && runnable(t, depth);
    let last = emu.kernel.sched.rr_last;
    let after = th.range(last.wrapping_add(1)..).find(|(_, t)| eligible(t)).map(|(&id, _)| id);
    after.or_else(|| th.range(..=last).find(|(_, t)| eligible(t)).map(|(&id, _)| id))
}

fn earliest_deadline(emu: &Emu) -> Option<f64> {
    emu.kernel.threads.map.values().filter_map(|t| t.wait.as_ref().and_then(|w| w.deadline)).reduce(f64::min)
}

/// Earliest Platform::now_ms() time a blocked thread times out.
pub fn next_wake_ms(emu: &mut Emu) -> f64 {
    match earliest_deadline(emu) {
        Some(d) => d - emu.kernel.sched.skew_ms,
        None => f64::INFINITY,
    }
}

/// Parks the thread in its current API call (the trap re-executes on wake).
pub fn block(emu: &mut Emu, tid: ThreadId, retry: u32, spec: WaitSpec) {
    let t_now = now(emu);
    let Some(t) = emu.kernel.threads.map.get_mut(&tid) else { return };
    if retry == 0 {
        t.block_start = t_now;
    }
    t.retry = retry + 1;
    t.timed_out = false;
    t.wait = Some(Wait { until: spec.until, deadline: spec.timeout_ms.map(|ms| t_now + ms as f64) });
}

/// Milliseconds since the thread first blocked in its current API call (0 when called on the first invocation).
pub fn blocked_for_ms(emu: &mut Emu, tid: ThreadId, retry: u32) -> f64 {
    if retry == 0 {
        return 0.0;
    }
    let start = emu.kernel.threads.map.get(&tid).map_or(0.0, |t| t.block_start);
    (now(emu) - start).max(0.0)
}

/// Runs one thread for up to a quantum. Stops early when it blocks, exits, yields or completes the innermost frame.
fn run_thread(emu: &mut Emu, tid: ThreadId) {
    threads::switch_to(emu, tid);
    emu.kernel.sched.rr_last = tid;
    emu.kernel.sched.yield_now = false;
    let start = cpu::insn_count(emu);
    loop {
        let used = cpu::insn_count(emu).saturating_sub(start);
        if used >= QUANTUM_INSNS as u64 {
            break;
        }
        let exit = cpu::run(emu, QUANTUM_INSNS - used as u32);
        match exit {
            EXIT_BUDGET => break,
            EXIT_BREAKPOINT => {}
            _ => trap::handle_exit(emu, tid, exit),
        }
        let s = &emu.kernel.sched;
        if s.exited || s.yield_now || s.cg_result.is_some() || emu.kernel.threads.cur != Some(tid) {
            break;
        }
        match emu.kernel.threads.map.get(&tid) {
            Some(t) if runnable(t, emu.kernel.sched.cg_depth) && !t.return_pending => {}
            _ => break,
        }
    }
}

fn run_loop(emu: &mut Emu, mode: Mode) -> LoopEnd {
    let start_insns = cpu::insn_count(emu);
    // Kernel-clock time skipped forward in this callback because nothing was runnable.
    let mut advanced_ms = 0.0f64;
    loop {
        if emu.kernel.sched.exited {
            return LoopEnd::Exited;
        }
        if let Mode::Callback { level } = mode {
            if emu.kernel.sched.cg_result.is_some() {
                return LoopEnd::Done;
            }
            let owner = emu.kernel.sched.cg_owner[level as usize - 1];
            if !threads::is_alive(emu, owner) {
                return LoopEnd::Done;
            }
        }
        poll_waits(emu);
        match pick_next(emu) {
            Some(t) => run_thread(emu, t),
            None => match mode {
                Mode::Slice { .. } => {
                    return if emu.kernel.threads.map.is_empty() { LoopEnd::Exited } else { LoopEnd::Idle };
                }
                Mode::Callback { level } => match earliest_deadline(emu) {
                    Some(d) => {
                        // Nothing can run until a timeout: advance the kernel clock to it. The host cannot step while
                        // a callback is on the Rust stack, so a callback that keeps waiting this way (e.g. for input
                        // while other threads poll with Sleep) would never return: give up after a bound.
                        let n = now(emu);
                        if d > n {
                            emu.kernel.sched.skew_ms += d - n;
                            advanced_ms += d - n;
                        }
                        if advanced_ms > CALLBACK_MAX_VIRTUAL_WAIT_MS {
                            let owner = emu.kernel.sched.cg_owner[level as usize - 1];
                            super::crash(
                                emu,
                                &format!(
                                    "deadlock: thread 0x{owner:08x} runs a guest callback (nesting depth {level}) during \
                                     which every thread sat in timed waits for over {} s of emulated time",
                                    CALLBACK_MAX_VIRTUAL_WAIT_MS / 1000.0
                                ),
                            );
                            return LoopEnd::Exited;
                        }
                    }
                    None => {
                        let owner = emu.kernel.sched.cg_owner[level as usize - 1];
                        super::crash(
                            emu,
                            &format!(
                                "deadlock: every thread is blocked while thread 0x{owner:08x} runs a guest callback (nesting depth {level})"
                            ),
                        );
                        return LoopEnd::Exited;
                    }
                },
            },
        }
        if let Mode::Slice { deadline, max_insns } = mode
            && (now(emu) >= deadline || cpu::insn_count(emu).wrapping_sub(start_insns) >= max_insns)
        {
            return LoopEnd::Busy;
        }
    }
}

pub fn run_slice(emu: &mut Emu, budget_ms: f64) -> StepResult {
    if emu.kernel.sched.exited || emu.kernel.threads.map.is_empty() {
        return StepResult::Exited;
    }
    let deadline = now(emu) + budget_ms.max(0.0);
    let max_insns = (budget_ms.max(1.0) * SLICE_INSNS_PER_MS) as u64;
    match run_loop(emu, Mode::Slice { deadline, max_insns }) {
        LoopEnd::Busy | LoopEnd::Done => StepResult::Busy,
        LoopEnd::Idle => StepResult::Idle,
        LoopEnd::Exited => StepResult::Exited,
    }
}

/// The blocking state of a thread, set aside while a callback runs on it (a host-initiated callback on a thread
/// that is blocked in an API behaves like a message sent to a thread waiting in GetMessage).
struct Parked {
    wait: Option<Wait>,
    retry: u32,
    timed_out: bool,
    block_start: f64,
    sync: Option<threads::SyncWait>,
    granted: Option<u32>,
    wait_seq: u64,
    return_pending: bool,
}

fn park_take(t: &mut Thread) -> Parked {
    Parked {
        wait: t.wait.take(),
        retry: std::mem::take(&mut t.retry),
        timed_out: std::mem::take(&mut t.timed_out),
        block_start: t.block_start,
        sync: t.sync.take(),
        granted: t.granted.take(),
        wait_seq: t.wait_seq,
        return_pending: std::mem::take(&mut t.return_pending),
    }
}

fn park_restore(t: &mut Thread, p: Parked) {
    t.wait = p.wait;
    t.retry = p.retry;
    t.timed_out = p.timed_out;
    t.block_start = p.block_start;
    t.sync = p.sync;
    t.granted = p.granted;
    t.wait_seq = p.wait_seq;
    t.return_pending = p.return_pending;
}

/// The thread a callback runs on: the current one, else the main thread, else any.
fn callback_thread(emu: &Emu) -> Option<ThreadId> {
    let th = &emu.kernel.threads;
    th.cur
        .filter(|c| th.map.contains_key(c))
        .or(th.main.filter(|m| th.map.contains_key(m)))
        .or_else(|| th.map.keys().next().copied())
}

pub fn call_guest(emu: &mut Emu, addr: u32, args: &[u32]) -> u32 {
    let tid = callback_thread(emu);
    call_guest_with(emu, tid, addr, args)
}

/// call_guest on a given thread (which may be suspended: a thread running a callback is scheduled regardless).
pub fn call_guest_on(emu: &mut Emu, tid: ThreadId, addr: u32, args: &[u32]) -> u32 {
    let tid = Some(tid).filter(|t| emu.kernel.threads.map.contains_key(t));
    call_guest_with(emu, tid, addr, args)
}

fn call_guest_with(emu: &mut Emu, tid: Option<ThreadId>, addr: u32, args: &[u32]) -> u32 {
    if emu.kernel.sched.exited {
        return 0;
    }
    let Some(tid) = tid else {
        emu.log(LogLevel::Error, "kernel", &format!("call_guest(0x{addr:08x}) with no thread"));
        return 0;
    };
    if emu.kernel.sched.cg_depth >= MAX_CALLBACK_DEPTH {
        super::crash(emu, &format!("guest callback nesting deeper than {MAX_CALLBACK_DEPTH} (calling 0x{addr:08x})"));
        return 0;
    }
    emu.kernel.trap_call = None;
    threads::switch_to(emu, tid);
    let saved = cpu::regs17(emu);
    // A fault the calling HLE code already caused must survive the nested API calls (each of which resets
    // pending_fault), so the trap handler still reports it when the outer API returns.
    let outer_fault = emu.kernel.pending_fault.take();
    let extra = args.len().saturating_sub(4) as u32;
    let sp = (saved[13].wrapping_sub(4 * extra)) & !7;
    for (i, a) in args.iter().skip(4).enumerate() {
        crate::mem::w32(emu, sp + 4 * i as u32, *a);
    }
    if let Some(a) = emu.kernel.pending_fault.take() {
        super::crash(emu, &format!("stack overflow passing arguments to guest callback 0x{addr:08x} (at 0x{a:08x})"));
        return 0;
    }
    for i in 0..4 {
        cpu::set_reg(emu, i, args.get(i).copied().unwrap_or(0));
    }
    cpu::set_reg(emu, 13, sp);
    cpu::set_reg(emu, 14, CALLBACK_RETURN);
    cpu::set_pc_interwork(emu, addr);
    let prev_result = emu.kernel.sched.cg_result.take();
    emu.kernel.sched.cg_depth += 1;
    let level = emu.kernel.sched.cg_depth;
    emu.kernel.sched.cg_owner.push(tid);
    let parked = emu.kernel.threads.map.get_mut(&tid).map(|t| {
        t.cg_frames.push(level);
        park_take(t)
    });
    let end = run_loop(emu, Mode::Callback { level });
    let r0 = emu.kernel.sched.cg_result.take().unwrap_or(0);
    emu.kernel.sched.cg_result = prev_result;
    emu.kernel.sched.cg_depth -= 1;
    emu.kernel.sched.cg_owner.pop();
    let alive = match emu.kernel.threads.map.get_mut(&tid) {
        Some(t) => {
            t.cg_frames.pop();
            if let Some(p) = parked {
                park_restore(t, p);
            }
            true
        }
        None => false,
    };
    if outer_fault.is_some() && emu.kernel.pending_fault.is_none() {
        emu.kernel.pending_fault = outer_fault;
    }
    if end == LoopEnd::Done && alive && !emu.kernel.sched.exited {
        threads::switch_to(emu, tid);
        // Restore every register, R0 included: the thread may be a never-run thread whose R0 is its start argument
        // (DllMain run by the loader before the main thread starts), or a thread parked on an API thunk whose R0 is
        // an argument the API reads again on retry. Inside an API, the API's own result replaces R0 anyway.
        cpu::set_regs17(emu, &saved);
        return r0;
    }
    0
}

/// Handles a trap at CALLBACK_RETURN on `tid`.
pub fn callback_return(emu: &mut Emu, tid: ThreadId) {
    let depth = emu.kernel.sched.cg_depth;
    let r0 = cpu::reg(emu, 0);
    let Some(t) = emu.kernel.threads.map.get_mut(&tid) else { return };
    match t.cg_frames.last() {
        Some(&l) if l == depth => {
            t.return_pending = false;
            emu.kernel.sched.cg_result = Some(r0);
        }
        Some(_) => t.return_pending = true,
        None => super::crash(emu, "return to CALLBACK_RETURN outside a guest callback"),
    }
}

pub fn tick_count(emu: &mut Emu) -> u32 {
    let ms = now(emu) - emu.kernel.sched.boot_ms;
    (ms.max(0.0) as u64) as u32
}
