//! Adversarial tests added by the kernel audit: register preservation around host callbacks, fault reporting across
//! nested callbacks, timed waits on real guest threads, dirty-page eviction, VM and heap edge cases.

use super::util::*;
use crate::api::{ApiCall, ApiResult, WaitSpec};
use crate::emu::Emu;
use crate::kernel::{self, constants::*, cpu};
use crate::mem;
use std::cell::Cell;

thread_local! {
    static GO: Cell<bool> = const { Cell::new(false) };
    static CB: Cell<u32> = const { Cell::new(0) };
}

/// Blocks until GO, then returns its first argument (re-read from R0 on every retry).
fn t_wait_arg(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    if GO.with(|g| g.get()) {
        return ApiResult::Ret(c.arg(emu, 0));
    }
    ApiResult::Block(WaitSpec { until: Some(Box::new(|_: &Emu| GO.with(|g| g.get()))), timeout_ms: None })
}

/// Touches a bad pointer, then runs a guest callback, then returns.
fn t_fault_then_cb(emu: &mut Emu, _c: &mut ApiCall) -> ApiResult {
    let _ = mem::r32(emu, 0x10);
    let f = CB.with(|c| c.get());
    kernel::call_guest(emu, f, &[]);
    ApiResult::Ret(0)
}

#[test]
fn call_guest_on_a_never_run_thread_keeps_its_start_arguments() {
    // The loader creates the main thread suspended with its entry arguments, then runs DllMain on it.
    let mut t = setup(0.0);
    let mut a = Asm::new(CODE_BASE);
    let entry = a.here();
    a.add(0, 0, 1).bx_lr(); // exit code = r0 + r1
    let dllmain = a.here();
    a.mov_imm(0, 1).mov_imm(1, 0).mov_imm(4, 0).bx_lr();
    a.install(&mut t.emu);
    let tid = kernel::create_thread(&mut t.emu, entry, &[0x1200, 0x34], 0, true);
    assert_eq!(kernel::call_guest(&mut t.emu, dllmain, &[0xAAAA, 1, 0]), 1);
    kernel::resume_thread(&mut t.emu, tid);
    run_until_exit(&mut t.emu, 10);
    assert_eq!(crash_reason(&t.log), None);
    assert_eq!(exit_detail(&t.log).as_deref(), Some("exit code 0x1234"));
}

#[test]
fn host_callback_on_a_thread_blocked_in_an_api_keeps_the_api_arguments() {
    let mut t = setup(0.0);
    GO.with(|g| g.set(false));
    let w = thunk_fn("wait_arg", t_wait_arg);
    let mut a = Asm::new(CODE_BASE);
    let main = a.here();
    a.push_r4_lr().li(0, 0x777).call(w).pop_r4_pc();
    let f = a.here();
    a.mov_imm(0, 3).mov_imm(1, 4).bx_lr();
    a.install(&mut t.emu);
    kernel::create_thread(&mut t.emu, main, &[], 0, false);
    assert_eq!(kernel::run_slice(&mut t.emu, 5.0), crate::emu::StepResult::Idle);
    assert_eq!(kernel::call_guest(&mut t.emu, f, &[9, 9, 9, 9, 9]), 3);
    GO.with(|g| g.set(true));
    run_until_exit(&mut t.emu, 10);
    assert_eq!(exit_detail(&t.log).as_deref(), Some("exit code 0x777"));
}

#[test]
fn fault_before_a_nested_callback_still_crashes() {
    let mut t = setup(0.0);
    let api_fn = thunk_fn("fault_then_cb", t_fault_then_cb);
    let mut a = Asm::new(CODE_BASE);
    let cb = a.here();
    a.mov_imm(0, 5).bx_lr();
    let main = a.here();
    a.push_r4_lr().call(api_fn).pop_r4_pc();
    a.install(&mut t.emu);
    CB.with(|c| c.set(cb));
    kernel::create_thread(&mut t.emu, main, &[], 0, false);
    run_until_exit(&mut t.emu, 10);
    assert_eq!(crash_reason(&t.log).as_deref(), Some("access violation in test.dll!fault_then_cb at 0x00000010"));
}

#[test]
fn timed_wait_on_a_guest_thread_returns_wait_timeout() {
    let mut t = setup(1.0);
    // The waiter is created first (suspended) so it is the main thread and the current thread for `api`.
    let tid = kernel::create_thread(&mut t.emu, CODE_BASE, &[], 0, true);
    let ev = ret(api(&mut t.emu, "CreateEventW", &[0, 0, 0, 0]));
    let wfso = thunk("WaitForSingleObject");
    let mut a = Asm::new(CODE_BASE);
    a.push_r4_lr().li(0, ev).mov_imm(1, 30).call(wfso).pop_r4_pc();
    a.install(&mut t.emu);
    kernel::resume_thread(&mut t.emu, tid);
    let start = kernel::tick_count(&mut t.emu);
    run_until_exit(&mut t.emu, 1000);
    assert_eq!(exit_detail(&t.log).as_deref(), Some("exit code 0x102"));
    assert!(kernel::tick_count(&mut t.emu) - start >= 30);
}

#[test]
fn wait_for_multiple_objects_takes_the_first_signalled_object() {
    let mut t = setup(0.0);
    host_thread(&mut t.emu);
    let e = &mut t.emu;
    let ev = ret(api(e, "CreateEventW", &[0, 0, 0, 0]));
    let sem = ret(api(e, "CreateSemaphoreW", &[0, 1, 2, 0]));
    map(e, 0x9000, 0x1000);
    mem::w32(e, 0x9000, ev);
    mem::w32(e, 0x9004, sem);
    assert_eq!(ret(api(e, "WaitForMultipleObjects", &[2, 0x9000, 0, 0])), WAIT_OBJECT_0 + 1);
    assert_eq!(ret(api(e, "WaitForMultipleObjects", &[2, 0x9000, 0, 0])), WAIT_TIMEOUT);
    assert_eq!(ret(api(e, "ReleaseSemaphore", &[sem, 2, 0x9010])), 1);
    assert_eq!(mem::r32(e, 0x9010), 0);
    assert_eq!(ret(api(e, "ReleaseSemaphore", &[sem, 1, 0x9010])), 0);
    assert_eq!(ret(api(e, "GetLastError", &[])), ERROR_TOO_MANY_POSTS);
    api(e, "EventModify", &[ev, EVENT_SET]);
    assert_eq!(ret(api(e, "WaitForMultipleObjects", &[2, 0x9000, 0, 0])), WAIT_OBJECT_0);
    // The auto-reset event was consumed; the semaphore still has 2.
    assert_eq!(ret(api(e, "WaitForMultipleObjects", &[2, 0x9000, 0, 0])), WAIT_OBJECT_0 + 1);
    assert_eq!(ret(api(e, "WaitForMultipleObjects", &[2, 0x9000, 0, 0])), WAIT_OBJECT_0 + 1);
    assert_eq!(ret(api(e, "WaitForMultipleObjects", &[2, 0x9000, 0, 0])), WAIT_TIMEOUT);
}

#[test]
fn decommitted_pages_come_back_zeroed_and_released_space_is_reused() {
    let mut t = setup(0.0);
    host_thread(&mut t.emu);
    let e = &mut t.emu;
    let base = ret(api(e, "VirtualAlloc", &[0, 0x3000, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE]));
    mem::w32(e, base + 0x1000, 0xABCD);
    assert_eq!(ret(api(e, "VirtualFree", &[base + 0x1000, 0x1000, MEM_DECOMMIT])), 1);
    assert_eq!(mem::try_r32(e, base + 0x1000), None);
    assert_eq!(mem::r32(e, base), 0, "other pages stay committed");
    assert_eq!(ret(api(e, "VirtualAlloc", &[base + 0x1000, 0x1000, MEM_COMMIT, PAGE_READWRITE])), base + 0x1000);
    assert_eq!(mem::r32(e, base + 0x1000), 0);
    // Committing outside any reservation fails.
    assert_eq!(ret(api(e, "VirtualAlloc", &[0x0F00_0000, 0x1000, MEM_COMMIT, PAGE_READWRITE])), 0);
    assert_eq!(ret(api(e, "GetLastError", &[])), ERROR_INVALID_ADDRESS);
    // A bad protection is rejected.
    assert_eq!(ret(api(e, "VirtualAlloc", &[0, 0x1000, MEM_COMMIT, 0])), 0);
    assert_eq!(ret(api(e, "VirtualFree", &[base, 0, MEM_RELEASE])), 1);
    let again = ret(api(e, "VirtualAlloc", &[0, 0x3000, MEM_RESERVE, PAGE_READWRITE]));
    assert_eq!(again, base);
}

#[test]
fn local_realloc_without_moveable_never_moves() {
    let mut t = setup(0.0);
    host_thread(&mut t.emu);
    let e = &mut t.emu;
    let p = ret(api(e, "LocalAlloc", &[0, 16]));
    let _blocker = ret(api(e, "LocalAlloc", &[0, 16]));
    assert_eq!(ret(api(e, "LocalReAlloc", &[p, 4096, 0])), 0);
    assert_eq!(ret(api(e, "GetLastError", &[])), ERROR_NOT_ENOUGH_MEMORY);
    assert_eq!(ret(api(e, "LocalSize", &[p])), 16);
    // Shrinking in place, then growing back with ZEROINIT zeroes the regrown bytes.
    mem::fill(e, p, 16, 0xEE);
    assert_eq!(ret(api(e, "LocalReAlloc", &[p, 4, 0])), p);
    assert_eq!(ret(api(e, "LocalReAlloc", &[p, 16, LMEM_ZEROINIT])), p);
    assert_eq!(mem::read(e, p, 16), [&[0xEE; 4][..], &[0; 12][..]].concat());
}

#[test]
fn wstr_straddles_pages_at_odd_addresses() {
    let mut t = setup(0.0);
    let e = &mut t.emu;
    map(e, 0x30000, 0x2000);
    let a = 0x31000 - 3;
    mem::write_wstr(e, a, "ABCD", None);
    assert_eq!(mem::wstr(e, a, None), "ABCD");
    assert_eq!(mem::wstr(e, a, Some(3)), "ABC");
    // An unterminated string running into an unmapped page stops there and flags a fault.
    mem::fill(e, 0x31000, 0x1000, 0x41);
    assert_eq!(mem::wstr(e, 0x32000 - 4, None), "\u{4141}\u{4141}");
    assert_eq!(e.kernel.pending_fault, Some(0x32000));
}

#[test]
fn stack_guard_page_crashes_with_stack_overflow() {
    let mut t = setup(0.0);
    // Recurse forever: push {r4, lr}; bl self.
    let mut a = Asm::new(CODE_BASE);
    let f = a.here();
    a.push_r4_lr().call(f);
    a.install(&mut t.emu);
    kernel::create_thread(&mut t.emu, f, &[], 0, false);
    run_until_exit(&mut t.emu, 100);
    let r = crash_reason(&t.log).expect("crash");
    assert!(r.contains("stack overflow"), "{r}");
    let _ = cpu::reg(&t.emu, 13);
}

/// Runs the guest function in CB on the calling thread, then writes below the caller's SP (as an API filling a
/// stack buffer would), and returns 1000 + its result.
fn t_run_cb(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let f = CB.with(|c| c.get());
    let r = kernel::call_guest(emu, f, &[7]);
    mem::w32(emu, c.sp - 4, r);
    ApiResult::Ret(r + 1000)
}

#[test]
fn exit_thread_inside_a_callback_ends_only_that_thread() {
    let mut t = setup(0.0);
    let run_cb = thunk_fn("run_cb", t_run_cb);
    let exit = thunk("ExitThread");
    let wfso = thunk("WaitForSingleObject");
    let gec = thunk("GetExitCodeThread");
    // The main thread is created first; its code needs the worker's handle and is installed afterwards.
    let main = kernel::create_thread(&mut t.emu, CODE_BASE + 0x1000, &[], 0, true);
    let mut a = Asm::new(CODE_BASE);
    let cb = a.here();
    a.call(exit); // ExitThread(r0 = 7)
    let worker = a.here();
    a.push_r4_lr().call(run_cb).pop_r4_pc();
    a.install(&mut t.emu);
    CB.with(|c| c.set(cb));
    let w = kernel::create_thread(&mut t.emu, worker, &[], 0, false);
    let hw = kernel::thread_handle(&t.emu, w);
    let mut m = Asm::new(CODE_BASE + 0x1000);
    m.push_r4_lr().sub_imm(13, 13, 8);
    m.li(0, hw).li(1, INFINITE).call(wfso);
    m.li(0, hw).mov(1, 13).call(gec).ldr(0, 13, 0);
    m.add_imm(13, 13, 8).pop_r4_pc();
    m.install(&mut t.emu);
    kernel::resume_thread(&mut t.emu, main);
    run_until_exit(&mut t.emu, 10);
    assert_eq!(crash_reason(&t.log), None);
    assert_eq!(exit_detail(&t.log).as_deref(), Some("exit code 0x7"));
}

#[test]
fn callback_waiting_forever_while_another_thread_polls_is_reported_not_hung() {
    let mut t = setup(0.0);
    let run_cb = thunk_fn("run_cb", t_run_cb);
    let wfso = thunk("WaitForSingleObject");
    let sleep = thunk("Sleep");
    let main = kernel::create_thread(&mut t.emu, CODE_BASE + 0x1000, &[], 0, true);
    let ev = ret(api(&mut t.emu, "CreateEventW", &[0, 0, 0, 0]));
    let mut a = Asm::new(CODE_BASE);
    let cb = a.here();
    a.push_r4_lr().li(0, ev).li(1, INFINITE).call(wfso).pop_r4_pc();
    let worker = a.here();
    a.mov_imm(0, 100).call(sleep).b(worker);
    a.install(&mut t.emu);
    CB.with(|c| c.set(cb));
    Asm::new(CODE_BASE + 0x1000).push_r4_lr().call(run_cb).pop_r4_pc().install(&mut t.emu);
    kernel::create_thread(&mut t.emu, worker, &[], 0, false);
    kernel::resume_thread(&mut t.emu, main);
    run_until_exit(&mut t.emu, 10);
    let r = crash_reason(&t.log).expect("crash instead of hanging");
    assert!(r.contains("deadlock"), "{r}");
}

#[test]
fn self_suspended_thread_resumes_where_it_stopped() {
    let mut t = setup(0.0);
    let suspend = thunk("SuspendThread");
    let resume = thunk("ResumeThread");
    let main = kernel::create_thread(&mut t.emu, CODE_BASE + 0x1000, &[], 0, true);
    let mut a = Asm::new(CODE_BASE);
    let worker = a.here();
    // SuspendThread(GetCurrentThread()); *0x9000 = 0x55; return.
    a.push_r4_lr().mov_imm(0, CURRENT_THREAD_HANDLE).call(suspend);
    a.li(1, 0x9000).mov_imm(0, 0x55).str(0, 1, 0).pop_r4_pc();
    a.install(&mut t.emu);
    map(&mut t.emu, 0x9000, 0x1000);
    let w = kernel::create_thread(&mut t.emu, worker, &[], 0, false);
    let hw = kernel::thread_handle(&t.emu, w);
    // main: ResumeThread(worker) until the worker's store shows up, then return the stored value.
    let mut m = Asm::new(CODE_BASE + 0x1000);
    m.push_r4_lr().li(4, 0x9000);
    let lp = m.here();
    m.li(0, hw).call(resume).ldr(0, 4, 0).cmp_imm(0, 0).b_cond(0x0, lp).pop_r4_pc();
    m.install(&mut t.emu);
    assert_eq!(kernel::run_slice(&mut t.emu, 1.0), crate::emu::StepResult::Idle);
    assert_eq!(t.emu.kernel.threads.map[&w].suspend, 1);
    kernel::resume_thread(&mut t.emu, main);
    run_until_exit(&mut t.emu, 10);
    assert_eq!(crash_reason(&t.log), None);
    assert_eq!(exit_detail(&t.log).as_deref(), Some("exit code 0x55"));
}

#[test]
fn noaccess_protection_round_trip_keeps_contents() {
    let mut t = setup(0.0);
    host_thread(&mut t.emu);
    let e = &mut t.emu;
    let p = ret(api(e, "VirtualAlloc", &[0, 0x2000, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE]));
    mem::w32(e, p + 0x1000, 0x1234_5678);
    map(e, 0x9000, 0x1000);
    assert_eq!(ret(api(e, "VirtualProtect", &[p + 0x1000, 0x1000, PAGE_NOACCESS, 0x9000])), 1);
    assert_eq!(mem::try_r32(e, p + 0x1000), None);
    assert_eq!(ret(api(e, "IsBadReadPtr", &[p + 0xFFC, 8])), 1);
    assert_eq!(ret(api(e, "VirtualQuery", &[p + 0x1000, 0x9100, 28])), 28);
    assert_eq!(mem::r32(e, 0x9100 + 16), MEM_COMMIT);
    assert_eq!(mem::r32(e, 0x9100 + 20), PAGE_NOACCESS);
    assert_eq!(ret(api(e, "VirtualProtect", &[p + 0x1000, 4, PAGE_READONLY, 0x9000])), 1);
    assert_eq!(mem::r32(e, 0x9000), PAGE_NOACCESS);
    assert_eq!(mem::r32(e, p + 0x1000), 0x1234_5678);
    assert_eq!(ret(api(e, "IsBadWritePtr", &[p + 0x1000, 4])), 1);
    assert_eq!(ret(api(e, "IsBadWritePtr", &[p, 4])), 0);
}

#[test]
fn large_overlapping_memmove_across_chunks() {
    let mut t = setup(0.0);
    let e = &mut t.emu;
    let n = 150_000usize;
    map(e, 0x0010_0000, 0x3_0000);
    let data: Vec<u8> = (0..n).map(|i| (i * 7 % 251) as u8).collect();
    mem::write(e, 0x0010_0000, &data);
    mem::copy(e, 0x0010_0000 + 13, 0x0010_0000, n);
    assert_eq!(mem::read(e, 0x0010_0000 + 13, n), data);
    mem::copy(e, 0x0010_0000, 0x0010_0000 + 13, n);
    assert_eq!(mem::read(e, 0x0010_0000, n), data);
}
