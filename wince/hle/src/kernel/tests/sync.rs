//! Sync object semantics, critical sections, waits with grants, TLS and thread APIs.

use super::util::*;
use crate::api::ApiResult;
use crate::kernel::{self, constants::*, sched};
use crate::mem;

fn block(t: &mut T, tid: u32, r: ApiResult) {
    match r {
        ApiResult::Block(spec) => sched::block(&mut t.emu, tid, 0, spec),
        _ => panic!("expected Block"),
    }
}

fn granted(t: &T, tid: u32) -> Option<u32> {
    t.emu.kernel.threads.map[&tid].granted
}

#[test]
fn events_auto_manual_and_named() {
    let mut t = setup(0.0);
    host_thread(&mut t.emu);
    let e = &mut t.emu;
    let auto = ret(api(e, "CreateEventW", &[0, 0, 1, 0]));
    assert_eq!(ret(api(e, "WaitForSingleObject", &[auto, 0])), WAIT_OBJECT_0);
    assert_eq!(ret(api(e, "WaitForSingleObject", &[auto, 0])), WAIT_TIMEOUT);
    let manual = ret(api(e, "CreateEventW", &[0, 1, 0, 0]));
    assert_eq!(ret(api(e, "EventModify", &[manual, EVENT_SET])), 1);
    assert_eq!(ret(api(e, "WaitForSingleObject", &[manual, 0])), WAIT_OBJECT_0);
    assert_eq!(ret(api(e, "WaitForSingleObject", &[manual, 0])), WAIT_OBJECT_0);
    assert_eq!(ret(api(e, "EventModify", &[manual, EVENT_RESET])), 1);
    assert_eq!(ret(api(e, "WaitForSingleObject", &[manual, 0])), WAIT_TIMEOUT);
    // Pulse with nobody waiting leaves it reset.
    assert_eq!(ret(api(e, "EventModify", &[manual, EVENT_PULSE])), 1);
    assert_eq!(ret(api(e, "WaitForSingleObject", &[manual, 0])), WAIT_TIMEOUT);
    assert_eq!(ret(api(e, "EventModify", &[manual, 9])), 0);
    assert_eq!(ret(api(e, "WaitForSingleObject", &[0x1234, 0])), WAIT_FAILED);
    map(e, 0x9000, 0x1000);
    mem::write_wstr(e, 0x9000, "ev", None);
    let n1 = ret(api(e, "CreateEventW", &[0, 1, 0, 0x9000]));
    let n2 = ret(api(e, "CreateEventW", &[0, 1, 0, 0x9000]));
    assert_eq!(n1, n2);
    assert_eq!(ret(api(e, "GetLastError", &[])), ERROR_ALREADY_EXISTS);
    // Two references: the first close keeps the object.
    assert_eq!(ret(api(e, "CloseHandle", &[n1])), 1);
    assert_eq!(kernel::handle_kind(e, n1), Some("event"));
    assert_eq!(ret(api(e, "CloseHandle", &[n1])), 1);
    assert_eq!(kernel::handle_kind(e, n1), None);
    assert_eq!(ret(api(e, "CloseHandle", &[n1])), 0);
    assert_eq!(ret(api(e, "GetLastError", &[])), ERROR_INVALID_HANDLE);
}

#[test]
fn pulse_releases_current_waiters_only() {
    let mut t = setup(0.0);
    let a = host_thread(&mut t.emu);
    let b = host_thread(&mut t.emu);
    let c = host_thread(&mut t.emu);
    let auto = ret(api(&mut t.emu, "CreateEventW", &[0, 0, 0, 0]));
    let manual = ret(api(&mut t.emu, "CreateEventW", &[0, 1, 0, 0]));
    // Manual-reset pulse releases every waiter.
    let r = api_as(&mut t.emu, a, "WaitForSingleObject", &[manual, INFINITE], 0);
    block(&mut t, a, r);
    let r = api_as(&mut t.emu, b, "WaitForSingleObject", &[manual, INFINITE], 0);
    block(&mut t, b, r);
    api_as(&mut t.emu, c, "EventModify", &[manual, EVENT_PULSE], 0);
    assert_eq!((granted(&t, a), granted(&t, b)), (Some(0), Some(0)));
    assert_eq!(ret(api_as(&mut t.emu, a, "WaitForSingleObject", &[manual, INFINITE], 1)), 0);
    assert_eq!(ret(api_as(&mut t.emu, b, "WaitForSingleObject", &[manual, INFINITE], 1)), 0);
    assert_eq!(ret(api_as(&mut t.emu, c, "WaitForSingleObject", &[manual, 0], 0)), WAIT_TIMEOUT);
    // Auto-reset pulse releases exactly one (the oldest) waiter.
    t.emu.kernel.threads.map.get_mut(&a).unwrap().wait = None;
    t.emu.kernel.threads.map.get_mut(&b).unwrap().wait = None;
    let r = api_as(&mut t.emu, a, "WaitForSingleObject", &[auto, INFINITE], 0);
    block(&mut t, a, r);
    let r = api_as(&mut t.emu, b, "WaitForSingleObject", &[auto, INFINITE], 0);
    block(&mut t, b, r);
    api_as(&mut t.emu, c, "EventModify", &[auto, EVENT_PULSE], 0);
    assert_eq!((granted(&t, a), granted(&t, b)), (Some(0), None));
    assert_eq!(ret(api_as(&mut t.emu, c, "WaitForSingleObject", &[auto, 0], 0)), WAIT_TIMEOUT);
}

#[test]
fn mutex_ownership_and_semaphore_counts() {
    let mut t = setup(0.0);
    let a = host_thread(&mut t.emu);
    let b = host_thread(&mut t.emu);
    let m = ret(api_as(&mut t.emu, a, "CreateMutexW", &[0, 1, 0], 0));
    assert_eq!(ret(api_as(&mut t.emu, a, "WaitForSingleObject", &[m, 0], 0)), 0, "recursive");
    assert_eq!(ret(api_as(&mut t.emu, b, "WaitForSingleObject", &[m, 0], 0)), WAIT_TIMEOUT);
    let r = api_as(&mut t.emu, b, "WaitForSingleObject", &[m, INFINITE], 0);
    block(&mut t, b, r);
    assert_eq!(ret(api_as(&mut t.emu, b, "ReleaseMutex", &[m], 0)), 0);
    assert_eq!(kernel::last_error(&t.emu, b), ERROR_NOT_OWNER);
    assert_eq!(ret(api_as(&mut t.emu, a, "ReleaseMutex", &[m], 0)), 1);
    assert_eq!(granted(&t, b), None);
    assert_eq!(ret(api_as(&mut t.emu, a, "ReleaseMutex", &[m], 0)), 1);
    assert_eq!(granted(&t, b), Some(0), "handed to the waiter");
    assert_eq!(ret(api_as(&mut t.emu, a, "WaitForSingleObject", &[m, 0], 0)), WAIT_TIMEOUT);

    let s = ret(api_as(&mut t.emu, a, "CreateSemaphoreW", &[0, 1, 2, 0], 0));
    assert_ne!(s, 0);
    map(&mut t.emu, 0x9000, 0x1000);
    assert_eq!(ret(api_as(&mut t.emu, a, "ReleaseSemaphore", &[s, 1, 0x9000], 0)), 1);
    assert_eq!(mem::r32(&mut t.emu, 0x9000), 1);
    assert_eq!(ret(api_as(&mut t.emu, a, "ReleaseSemaphore", &[s, 1, 0], 0)), 0);
    assert_eq!(kernel::last_error(&t.emu, a), ERROR_TOO_MANY_POSTS);
    let hs = [s, s];
    mem::w32(&mut t.emu, 0x9010, hs[0]);
    mem::w32(&mut t.emu, 0x9014, hs[1]);
    assert_eq!(ret(api_as(&mut t.emu, a, "WaitForMultipleObjects", &[2, 0x9010, 0, 0], 0)), 0);
    assert_eq!(ret(api_as(&mut t.emu, a, "WaitForSingleObject", &[s, 0], 0)), 0);
    assert_eq!(ret(api_as(&mut t.emu, a, "WaitForSingleObject", &[s, 0], 0)), WAIT_TIMEOUT);
    assert_eq!(ret(api_as(&mut t.emu, a, "WaitForMultipleObjects", &[2, 0x9010, 1, 0], 0)), WAIT_FAILED);
    assert_eq!(ret(api_as(&mut t.emu, a, "CreateSemaphoreW", &[0, 3, 2, 0], 0)), 0);
}

#[test]
fn critical_section_contention_and_layout() {
    let mut t = setup(0.0);
    let a = host_thread(&mut t.emu);
    let b = host_thread(&mut t.emu);
    let cs = 0x9100;
    map(&mut t.emu, cs, 0x100);
    api_as(&mut t.emu, a, "InitializeCriticalSection", &[cs], 0);
    api_as(&mut t.emu, a, "EnterCriticalSection", &[cs], 0);
    api_as(&mut t.emu, a, "EnterCriticalSection", &[cs], 0);
    assert_eq!(mem::r32(&mut t.emu, cs + CS_LOCK_COUNT), 2);
    assert_eq!(mem::r32(&mut t.emu, cs + CS_OWNER_THREAD), a);
    let r = api_as(&mut t.emu, b, "EnterCriticalSection", &[cs], 0);
    block(&mut t, b, r);
    api_as(&mut t.emu, a, "LeaveCriticalSection", &[cs], 0);
    assert_eq!(granted(&t, b), None);
    api_as(&mut t.emu, a, "LeaveCriticalSection", &[cs], 0);
    assert_eq!(granted(&t, b), Some(0));
    assert_eq!(mem::r32(&mut t.emu, cs + CS_OWNER_THREAD), b);
    assert!(matches!(api_as(&mut t.emu, b, "EnterCriticalSection", &[cs], 1), ApiResult::Void));
    assert_eq!(mem::r32(&mut t.emu, cs + CS_LOCK_COUNT), 1);
    assert_eq!(mem::r32(&mut t.emu, cs + CS_CONTENTIONS), 1);
    api_as(&mut t.emu, b, "LeaveCriticalSection", &[cs], 0);
    assert_eq!(mem::r32(&mut t.emu, cs + CS_OWNER_THREAD), 0);
    api_as(&mut t.emu, a, "DeleteCriticalSection", &[cs], 0);
    assert!(t.emu.kernel.sync.crit.is_empty());
}

#[test]
fn try_enter_critical_section_never_waits() {
    let mut t = setup(0.0);
    let a = host_thread(&mut t.emu);
    let b = host_thread(&mut t.emu);
    let cs = 0x9100;
    map(&mut t.emu, cs, 0x100);
    api_as(&mut t.emu, a, "InitializeCriticalSection", &[cs], 0);
    assert_eq!(ret(api_as(&mut t.emu, a, "TryEnterCriticalSection", &[cs], 0)), 1);
    assert_eq!(ret(api_as(&mut t.emu, a, "TryEnterCriticalSection", &[cs], 0)), 1);
    assert_eq!(mem::r32(&mut t.emu, cs + CS_LOCK_COUNT), 2);
    assert_eq!(ret(api_as(&mut t.emu, b, "TryEnterCriticalSection", &[cs], 0)), 0);
    api_as(&mut t.emu, a, "LeaveCriticalSection", &[cs], 0);
    api_as(&mut t.emu, a, "LeaveCriticalSection", &[cs], 0);
    assert_eq!(ret(api_as(&mut t.emu, b, "TryEnterCriticalSection", &[cs], 0)), 1);
    assert_eq!(mem::r32(&mut t.emu, cs + CS_OWNER_THREAD), b);
}

#[test]
fn interlocked_operations() {
    let mut t = setup(0.0);
    host_thread(&mut t.emu);
    let e = &mut t.emu;
    map(e, 0x9000, 0x1000);
    mem::w32(e, 0x9000, 5);
    assert_eq!(ret(api(e, "InterlockedIncrement", &[0x9000])), 6);
    assert_eq!(ret(api(e, "InterlockedDecrement", &[0x9000])), 5);
    assert_eq!(ret(api(e, "InterlockedExchange", &[0x9000, 9])), 5);
    assert_eq!(ret(api(e, "InterlockedExchangeAdd", &[0x9000, 3])), 9);
    assert_eq!(ret(api(e, "InterlockedCompareExchange", &[0x9000, 1, 12])), 12);
    assert_eq!(mem::r32(e, 0x9000), 1);
    assert_eq!(ret(api(e, "InterlockedCompareExchange", &[0x9000, 7, 12])), 1);
    assert_eq!(ret(api(e, "InterlockedTestExchange", &[0x9000, 1, 4])), 1);
    assert_eq!(mem::r32(e, 0x9000), 4);
}

#[test]
fn tls_slots_and_thread_apis() {
    let mut t = setup(0.0);
    let a = host_thread(&mut t.emu);
    let b = host_thread(&mut t.emu);
    let e = &mut t.emu;
    let s = ret(api(e, "TlsCall", &[TLS_FUNCALLOC, 0]));
    assert_eq!(s, TLS_RESERVED_SLOTS);
    assert_eq!(ret(api_as(e, a, "TlsSetValue", &[s, 77], 0)), 1);
    assert_eq!(ret(api_as(e, a, "TlsGetValue", &[s], 0)), 77);
    assert_eq!(ret(api_as(e, b, "TlsGetValue", &[s], 0)), 0);
    // The TLS array pointer in KData follows the current thread.
    kernel::threads::switch_to(e, a);
    let tls = mem::r32(e, KDATA_TLS);
    assert_eq!(mem::r32(e, tls + 4 * s), 77);
    assert_eq!(ret(api(e, "TlsCall", &[TLS_FUNCFREE, s])), 1);
    assert_eq!(ret(api_as(e, a, "TlsGetValue", &[s], 0)), 0);
    assert_eq!(ret(api(e, "TlsCall", &[TLS_FUNCFREE, 1])), 0);
    for _ in TLS_RESERVED_SLOTS..TLS_MINIMUM_AVAILABLE {
        assert_ne!(ret(api(e, "TlsCall", &[TLS_FUNCALLOC, 0])), TLS_OUT_OF_INDEXES);
    }
    assert_eq!(ret(api(e, "TlsCall", &[TLS_FUNCALLOC, 0])), TLS_OUT_OF_INDEXES);

    let hb = kernel::thread_handle(e, b);
    assert_ne!(hb, b, "handles and ids differ");
    assert_eq!(ret(api(e, "SuspendThread", &[hb])), 1);
    assert_eq!(ret(api(e, "ResumeThread", &[hb])), 2);
    assert_eq!(ret(api(e, "SetThreadPriority", &[hb, THREAD_PRIORITY_HIGHEST as u32])), 1);
    assert_eq!(ret(api(e, "GetThreadPriority", &[hb])), THREAD_PRIORITY_HIGHEST as u32);
    assert_eq!(ret(api(e, "SetThreadPriority", &[hb, 8])), 0);
    assert_eq!(ret(api_as(e, a, "GetThreadPriority", &[CURRENT_THREAD_HANDLE], 0)), THREAD_PRIORITY_NORMAL as u32);
    map(e, 0x9000, 0x1000);
    assert_eq!(ret(api(e, "GetExitCodeThread", &[hb, 0x9000])), 1);
    assert_eq!(mem::r32(e, 0x9000), STILL_ACTIVE);
    api_as(e, a, "SetLastError", &[1234], 0);
    assert_eq!(ret(api_as(e, a, "GetLastError", &[], 0)), 1234);
    assert_eq!(ret(api(e, "TerminateThread", &[hb, 3])), 1);
    assert_eq!(ret(api(e, "GetExitCodeThread", &[hb, 0x9000])), 1);
    assert_eq!(mem::r32(e, 0x9000), 3);
    assert_eq!(ret(api(e, "WaitForSingleObject", &[hb, 0])), 0, "an exited thread is signalled");
}

#[test]
fn create_thread_api_runs_threads() {
    let mut t = setup(0.0);
    let ct = thunk("CreateThread");
    let wfso = thunk("WaitForSingleObject");
    let gec = thunk("GetExitCodeThread");
    let mut a = Asm::new(CODE_BASE);
    let worker = a.here();
    a.add_imm(0, 0, 1).bx_lr();
    // main: h = CreateThread(0, 0, worker, 41, 0, 0); WaitForSingleObject(h); GetExitCodeThread(h, sp-8); return it.
    let main = a.here();
    a.push_r4_lr().sub_imm(13, 13, 16);
    a.mov_imm(0, 0).str(0, 13, 0).str(0, 13, 4); // stack args: fdwCreate, lpIDThread
    a.mov_imm(0, 0).mov_imm(1, 0).li(2, worker).mov_imm(3, 41).call(ct).mov(4, 0);
    a.li(1, INFINITE).call(wfso);
    a.mov(0, 4).add_imm(1, 13, 8).call(gec).ldr(0, 13, 8);
    a.add_imm(13, 13, 16).pop_r4_pc();
    a.install(&mut t.emu);
    kernel::create_thread(&mut t.emu, main, &[], 0, false);
    run_until_exit(&mut t.emu, 10);
    assert_eq!(crash_reason(&t.log), None);
    assert_eq!(exit_detail(&t.log).as_deref(), Some("exit code 0x2a"));
}
