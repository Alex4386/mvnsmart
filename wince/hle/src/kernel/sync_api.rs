//! Sync APIs: waits, events (EventModify), mutexes, semaphores, critical sections, Sleep and Interlocked*.

use super::constants::*;
use super::sync::{self, CritSec, EventObj, MutexObj, SemaphoreObj};
use super::threads::{SyncWait, ThreadObj};
use super::{KernelObject, ThreadId, sched};
use crate::api::{ApiCall, ApiResult, ApiTable, WaitSpec};
use crate::emu::Emu;
use crate::mem;

pub fn register(t: &mut ApiTable) {
    const D: &str = "coredll.dll";
    t.def(D, "WaitForSingleObject", wait_for_single_object);
    t.def(D, "WaitForMultipleObjects", wait_for_multiple_objects);
    t.def(D, "MsgWaitForMultipleObjectsEx", msg_wait_for_multiple_objects_ex);
    t.def(D, "Sleep", sleep);
    t.def(D, "CreateEventW", create_event);
    t.def(D, "EventModify", event_modify);
    t.def(D, "CreateMutexW", create_mutex);
    t.def(D, "ReleaseMutex", release_mutex);
    t.def(D, "CreateSemaphoreW", create_semaphore);
    t.def(D, "ReleaseSemaphore", release_semaphore);
    t.def(D, "InitializeCriticalSection", initialize_critical_section);
    t.def(D, "DeleteCriticalSection", delete_critical_section);
    t.def(D, "EnterCriticalSection", enter_critical_section);
    t.def(D, "TryEnterCriticalSection", try_enter_critical_section);
    t.def(D, "LeaveCriticalSection", leave_critical_section);
    t.def(D, "InterlockedIncrement", interlocked_increment);
    t.def(D, "InterlockedDecrement", interlocked_decrement);
    t.def(D, "InterlockedExchange", interlocked_exchange);
    t.def(D, "InterlockedExchangeAdd", interlocked_exchange_add);
    t.def(D, "InterlockedCompareExchange", interlocked_compare_exchange);
    t.def(D, "InterlockedTestExchange", interlocked_test_exchange);
}

/// Resolves the GetCurrentThread pseudo handle to the thread's real handle.
fn real_handle(emu: &Emu, tid: ThreadId, h: u32) -> u32 {
    if h == CURRENT_THREAD_HANDLE {
        return super::thread_handle(emu, tid);
    }
    h
}

/// Takes a granted wait result (and ends the thread's sync wait) on re-invocation.
fn take_grant(emu: &mut Emu, tid: ThreadId) -> Option<u32> {
    let t = emu.kernel.threads.map.get_mut(&tid)?;
    t.sync = None;
    t.granted.take()
}

fn granted_pred(tid: ThreadId) -> crate::api::WaitPred {
    Box::new(move |e: &Emu| e.kernel.threads.map.get(&tid).is_some_and(|t| t.granted.is_some()))
}

/// Shared wait logic: any of `handles` (plus queue input with `msg_mask`), with a timeout in ms.
pub fn wait_any(emu: &mut Emu, c: &ApiCall, handles: Vec<u32>, timeout: u32, msg_mask: Option<u32>) -> ApiResult {
    let tid = c.tid;
    if c.retry > 0 {
        if let Some(g) = take_grant(emu, tid) {
            if g == WAIT_FAILED {
                c.set_last_error(emu, ERROR_INVALID_HANDLE);
            }
            return ApiResult::Ret(g);
        }
        if c.timed_out {
            return ApiResult::Ret(WAIT_TIMEOUT);
        }
    }
    let handles: Vec<u32> = handles.into_iter().map(|h| real_handle(emu, tid, h)).collect();
    if handles.iter().any(|&h| !emu.kernel.handles.get(h).is_some_and(|o| o.waitable())) {
        c.set_last_error(emu, ERROR_INVALID_HANDLE);
        return ApiResult::Ret(WAIT_FAILED);
    }
    if let Ok(Some(i)) = sync::first_signaled(emu, tid, &handles) {
        if let Some(o) = emu.kernel.handles.get_mut(handles[i]) {
            o.acquire(tid);
        }
        return ApiResult::Ret(WAIT_OBJECT_0 + i as u32);
    }
    if let Some(m) = msg_mask
        && crate::gwes::user::has_messages(emu, tid, m)
    {
        return ApiResult::Ret(WAIT_OBJECT_0 + handles.len() as u32);
    }
    if timeout == 0 {
        return ApiResult::Ret(WAIT_TIMEOUT);
    }
    let remaining = if timeout == INFINITE {
        None
    } else {
        let left = timeout as f64 - sched::blocked_for_ms(emu, tid, c.retry);
        if left <= 0.0 {
            return ApiResult::Ret(WAIT_TIMEOUT);
        }
        Some(left.ceil() as u32)
    };
    emu.kernel.sched.wait_seq += 1;
    let seq = emu.kernel.sched.wait_seq;
    if let Some(t) = emu.kernel.threads.map.get_mut(&tid) {
        t.sync = Some(SyncWait::Objects { handles, msg_mask });
        t.granted = None;
        if c.retry == 0 {
            t.wait_seq = seq;
        }
    }
    ApiResult::Block(WaitSpec { until: Some(granted_pred(tid)), timeout_ms: remaining })
}

fn wait_for_single_object(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, ms) = (c.arg(emu, 0), c.arg(emu, 1));
    wait_any(emu, c, vec![h], ms, None)
}

fn read_handles(emu: &mut Emu, c: &ApiCall, n: u32, p: u32) -> Option<Vec<u32>> {
    if n > MAXIMUM_WAIT_OBJECTS || (n > 0 && p == 0) {
        c.set_last_error(emu, ERROR_INVALID_PARAMETER);
        return None;
    }
    Some((0..n).map(|i| mem::r32(emu, p + 4 * i)).collect())
}

fn wait_for_multiple_objects(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (n, p, wait_all, ms) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2), c.arg(emu, 3));
    // CE does not support fWaitAll = TRUE.
    if wait_all != 0 || n == 0 {
        c.set_last_error(emu, ERROR_INVALID_PARAMETER);
        return ApiResult::Ret(WAIT_FAILED);
    }
    match read_handles(emu, c, n, p) {
        Some(hs) => wait_any(emu, c, hs, ms, None),
        None => ApiResult::Ret(WAIT_FAILED),
    }
}

fn msg_wait_for_multiple_objects_ex(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (n, p, ms, mask) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2), c.arg(emu, 3));
    match read_handles(emu, c, n, p) {
        Some(hs) => wait_any(emu, c, hs, ms, Some(mask)),
        None => ApiResult::Ret(WAIT_FAILED),
    }
}

fn sleep(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let ms = c.arg(emu, 0);
    if c.retry > 0 {
        return ApiResult::Void;
    }
    match ms {
        0 => {
            emu.kernel.sched.yield_now = true;
            ApiResult::Void
        }
        INFINITE => ApiResult::Block(WaitSpec { until: None, timeout_ms: None }),
        _ => ApiResult::Block(WaitSpec { until: None, timeout_ms: Some(ms) }),
    }
}

/// Opens or creates a named object. Returns (handle, existed) or None for a name owned by another object type.
fn create_named(
    emu: &mut Emu,
    c: &ApiCall,
    name_ptr: u32,
    kind: &str,
    make: impl FnOnce() -> Box<dyn KernelObject>,
) -> Option<u32> {
    let name = if name_ptr != 0 { Some(mem::wstr(emu, name_ptr, Some(260))) } else { None };
    if let Some(n) = name.as_deref().filter(|n| !n.is_empty())
        && let Some(h) = emu.kernel.handles.by_name(n)
    {
        if emu.kernel.handles.get(h).map(|o| o.kind()) != Some(kind) {
            c.set_last_error(emu, ERROR_INVALID_HANDLE);
            return None;
        }
        emu.kernel.handles.add_ref(h);
        c.set_last_error(emu, ERROR_ALREADY_EXISTS);
        return Some(h);
    }
    let h = emu.kernel.handles.alloc(make());
    if let Some(n) = name.as_deref().filter(|n| !n.is_empty()) {
        emu.kernel.handles.set_name(h, n);
    }
    c.set_last_error(emu, ERROR_SUCCESS);
    Some(h)
}

fn create_event(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (manual, initial, name) = (c.arg(emu, 1) != 0, c.arg(emu, 2) != 0, c.arg(emu, 3));
    let h = create_named(emu, c, name, "event", || Box::new(EventObj { manual, signaled: initial }));
    ApiResult::Ret(h.unwrap_or(0))
}

fn event_modify(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, func) = (c.arg(emu, 0), c.arg(emu, 1));
    let Some(ev) = emu.kernel.handles.downcast_mut::<EventObj>(h) else {
        c.set_last_error(emu, ERROR_INVALID_HANDLE);
        return ApiResult::Ret(0);
    };
    match func {
        EVENT_SET => {
            ev.signaled = true;
            sync::grant_pass(emu);
        }
        EVENT_RESET => ev.signaled = false,
        EVENT_PULSE => {
            ev.signaled = true;
            sync::grant_pass(emu);
            if let Some(ev) = emu.kernel.handles.downcast_mut::<EventObj>(h) {
                ev.signaled = false;
            }
        }
        _ => {
            c.set_last_error(emu, ERROR_INVALID_PARAMETER);
            return ApiResult::Ret(0);
        }
    }
    ApiResult::Ret(1)
}

fn create_mutex(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (initial_owner, name) = (c.arg(emu, 1) != 0, c.arg(emu, 2));
    let tid = c.tid;
    let make = || -> Box<dyn KernelObject> {
        if initial_owner {
            Box::new(MutexObj { owner: Some(tid), count: 1 })
        } else {
            Box::new(MutexObj { owner: None, count: 0 })
        }
    };
    ApiResult::Ret(create_named(emu, c, name, "mutex", make).unwrap_or(0))
}

fn release_mutex(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let h = c.arg(emu, 0);
    let tid = c.tid;
    let Some(m) = emu.kernel.handles.downcast_mut::<MutexObj>(h) else {
        c.set_last_error(emu, ERROR_INVALID_HANDLE);
        return ApiResult::Ret(0);
    };
    if m.owner != Some(tid) {
        c.set_last_error(emu, ERROR_NOT_OWNER);
        return ApiResult::Ret(0);
    }
    m.count -= 1;
    if m.count == 0 {
        m.owner = None;
        sync::grant_pass(emu);
    }
    ApiResult::Ret(1)
}

fn create_semaphore(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (initial, max, name) = (c.arg_i(emu, 1), c.arg_i(emu, 2), c.arg(emu, 3));
    if max <= 0 || initial < 0 || initial > max {
        c.set_last_error(emu, ERROR_INVALID_PARAMETER);
        return ApiResult::Ret(0);
    }
    let make = || -> Box<dyn KernelObject> { Box::new(SemaphoreObj { count: initial as u32, max: max as u32 }) };
    ApiResult::Ret(create_named(emu, c, name, "semaphore", make).unwrap_or(0))
}

fn release_semaphore(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, n, prev_ptr) = (c.arg(emu, 0), c.arg_i(emu, 1), c.arg(emu, 2));
    let Some(s) = emu.kernel.handles.downcast_mut::<SemaphoreObj>(h) else {
        c.set_last_error(emu, ERROR_INVALID_HANDLE);
        return ApiResult::Ret(0);
    };
    if n <= 0 {
        c.set_last_error(emu, ERROR_INVALID_PARAMETER);
        return ApiResult::Ret(0);
    }
    let prev = s.count;
    if prev as u64 + n as u64 > s.max as u64 {
        c.set_last_error(emu, ERROR_TOO_MANY_POSTS);
        return ApiResult::Ret(0);
    }
    s.count += n as u32;
    sync::grant_pass(emu);
    if prev_ptr != 0 {
        mem::w32(emu, prev_ptr, prev);
    }
    ApiResult::Ret(1)
}

// ── Critical sections ──

fn initialize_critical_section(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let cs = c.arg(emu, 0);
    emu.kernel.sync.crit.insert(cs, CritSec::default());
    mem::fill(emu, cs, CRITICAL_SECTION_SIZE as usize, 0);
    mem::w32(emu, cs + CS_HCRIT, cs);
    ApiResult::Void
}

fn delete_critical_section(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let cs = c.arg(emu, 0);
    emu.kernel.sync.crit.remove(&cs);
    mem::fill(emu, cs, CRITICAL_SECTION_SIZE as usize, 0);
    ApiResult::Void
}

fn enter_critical_section(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (cs, tid) = (c.arg(emu, 0), c.tid);
    if c.retry > 0 && take_grant(emu, tid).is_some() {
        return ApiResult::Void;
    }
    let e = emu.kernel.sync.crit.entry(cs).or_default();
    match e.owner {
        None => {
            e.owner = Some(tid);
            e.count = 1;
        }
        Some(o) if o == tid => e.count += 1,
        Some(_) => {
            if c.retry == 0 {
                e.contentions += 1;
            }
            emu.kernel.sched.wait_seq += 1;
            let seq = emu.kernel.sched.wait_seq;
            if let Some(t) = emu.kernel.threads.map.get_mut(&tid) {
                t.sync = Some(SyncWait::CritSec(cs));
                t.granted = None;
                if c.retry == 0 {
                    t.wait_seq = seq;
                }
            }
            sync::write_cs(emu, cs);
            return ApiResult::Block(WaitSpec { until: Some(granted_pred(tid)), timeout_ms: None });
        }
    }
    sync::write_cs(emu, cs);
    ApiResult::Void
}

/// TryEnterCriticalSection: takes the section if it is free or already ours (TRUE); never waits.
fn try_enter_critical_section(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (cs, tid) = (c.arg(emu, 0), c.tid);
    let e = emu.kernel.sync.crit.entry(cs).or_default();
    match e.owner {
        None => {
            e.owner = Some(tid);
            e.count = 1;
        }
        Some(o) if o == tid => e.count += 1,
        Some(_) => return ApiResult::Ret(0),
    }
    sync::write_cs(emu, cs);
    ApiResult::Ret(1)
}

fn leave_critical_section(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (cs, tid) = (c.arg(emu, 0), c.tid);
    let Some(e) = emu.kernel.sync.crit.get_mut(&cs) else { return ApiResult::Void };
    if e.owner != Some(tid) {
        return ApiResult::Void;
    }
    e.count -= 1;
    if e.count == 0 {
        e.owner = None;
        sync::write_cs(emu, cs);
        sync::grant_pass(emu);
    } else {
        sync::write_cs(emu, cs);
    }
    ApiResult::Void
}

/// Exit code and state of a thread handle (used by GetExitCodeThread).
pub fn thread_exit_code(emu: &Emu, h: u32) -> Option<u32> {
    emu.kernel.handles.downcast::<ThreadObj>(h).map(|o| if o.exited { o.exit_code } else { STILL_ACTIVE })
}

// ── Interlocked (atomic by construction: HLE calls never interleave) ──

fn interlocked_increment(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let p = c.arg(emu, 0);
    let v = mem::r32(emu, p).wrapping_add(1);
    mem::w32(emu, p, v);
    ApiResult::Ret(v)
}

fn interlocked_decrement(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let p = c.arg(emu, 0);
    let v = mem::r32(emu, p).wrapping_sub(1);
    mem::w32(emu, p, v);
    ApiResult::Ret(v)
}

fn interlocked_exchange(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (p, v) = (c.arg(emu, 0), c.arg(emu, 1));
    let old = mem::r32(emu, p);
    mem::w32(emu, p, v);
    ApiResult::Ret(old)
}

fn interlocked_exchange_add(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (p, v) = (c.arg(emu, 0), c.arg(emu, 1));
    let old = mem::r32(emu, p);
    mem::w32(emu, p, old.wrapping_add(v));
    ApiResult::Ret(old)
}

/// InterlockedCompareExchange(Destination, Exchange, Comperand).
fn interlocked_compare_exchange(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (p, exch, cmp) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2));
    let old = mem::r32(emu, p);
    if old == cmp {
        mem::w32(emu, p, exch);
    }
    ApiResult::Ret(old)
}

/// InterlockedTestExchange(Target, OldValue, NewValue).
fn interlocked_test_exchange(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (p, oldv, newv) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2));
    let old = mem::r32(emu, p);
    if old == oldv {
        mem::w32(emu, p, newv);
    }
    ApiResult::Ret(old)
}
