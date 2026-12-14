//! Scheduler, trap dispatch, blocking/retry and call_guest nesting on real ARM code.

use super::util::*;
use crate::api::{ApiCall, ApiResult, WaitSpec};
use crate::emu::Emu;
use crate::kernel::{self, constants::*};
use std::cell::{Cell, RefCell};

thread_local! {
    static FLAG: Cell<bool> = const { Cell::new(false) };
    static RETRIES: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
    static FN: Cell<u32> = const { Cell::new(0) };
}

fn t_add(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    ApiResult::Ret(c.arg(emu, 0) + c.arg(emu, 1))
}

fn t_wait(_emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    RETRIES.with(|r| r.borrow_mut().push(c.retry));
    if FLAG.with(|f| f.get()) {
        return ApiResult::Ret(c.retry);
    }
    ApiResult::Block(WaitSpec { until: Some(Box::new(|_: &Emu| FLAG.with(|f| f.get()))), timeout_ms: None })
}

fn t_set(_emu: &mut Emu, _c: &mut ApiCall) -> ApiResult {
    FLAG.with(|f| f.set(true));
    ApiResult::Void
}

/// Calls the guest function stored in FN with R0, returns its result + 1000.
fn t_cb(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let f = c.arg(emu, 0);
    let r = kernel::call_guest(emu, f, &[]);
    ApiResult::Ret(r + 1000)
}

fn t_recurse(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let n = c.arg(emu, 0);
    let f = FN.with(|f| f.get());
    ApiResult::Ret(kernel::call_guest(emu, f, &[n]))
}

fn t_bad(emu: &mut Emu, _c: &mut ApiCall) -> ApiResult {
    ApiResult::Ret(crate::mem::r32(emu, 8))
}

#[test]
fn thread_return_exits_process() {
    let mut t = setup(0.0);
    let code = Asm::new(CODE_BASE).mov_imm(0, 42).bx_lr().install(&mut t.emu);
    assert_ne!(kernel::create_thread(&mut t.emu, code, &[], 0, false), 0);
    assert!(run_until_exit(&mut t.emu, 10) < 10);
    assert_eq!(exit_detail(&t.log).as_deref(), Some("exit code 0x2a"));
}

#[test]
fn api_call_returns_to_lr() {
    let mut t = setup(0.0);
    let add = thunk_fn("add", t_add);
    let mut a = Asm::new(CODE_BASE);
    a.push_r4_lr().mov_imm(0, 2).mov_imm(1, 3).call(add).pop_r4_pc();
    let code = a.install(&mut t.emu);
    kernel::create_thread(&mut t.emu, code, &[], 0, false);
    run_until_exit(&mut t.emu, 10);
    assert_eq!(exit_detail(&t.log).as_deref(), Some("exit code 0x5"));
}

#[test]
fn block_retries_after_wake() {
    let mut t = setup(0.0);
    FLAG.with(|f| f.set(false));
    RETRIES.with(|r| r.borrow_mut().clear());
    let (wait, set) = (thunk_fn("wait", t_wait), thunk_fn("set", t_set));
    let mut a = Asm::new(CODE_BASE);
    a.push_r4_lr().call(wait).pop_r4_pc();
    let ta = a.install(&mut t.emu);
    let mut b = Asm::new(CODE_BASE + 0x1000);
    b.push_r4_lr().call(set).pop_r4_pc();
    let tb = b.install(&mut t.emu);
    kernel::create_thread(&mut t.emu, ta, &[], 0, false);
    kernel::create_thread(&mut t.emu, tb, &[], 0, false);
    run_until_exit(&mut t.emu, 10);
    assert_eq!(RETRIES.with(|r| r.borrow().clone()), vec![0, 1]);
    assert_eq!(exit_detail(&t.log).as_deref(), Some("exit code 0x1"));
}

#[test]
fn idle_when_everything_blocks_and_sleep_times_out() {
    let mut t = setup(1.0);
    let (sleep, tick) = (thunk("Sleep"), thunk("GetTickCount"));
    let mut a = Asm::new(CODE_BASE);
    a.push_r4_lr().mov_imm(0, 200).call(sleep).call(tick).pop_r4_pc();
    let code = a.install(&mut t.emu);
    kernel::create_thread(&mut t.emu, code, &[], 0, false);
    assert_eq!(kernel::run_slice(&mut t.emu, 5.0), crate::emu::StepResult::Idle);
    let wake = kernel::next_wake_ms(&mut t.emu);
    assert!(wake.is_finite());
    run_until_exit(&mut t.emu, 1000);
    let detail = exit_detail(&t.log).expect("exited");
    let code = u32::from_str_radix(detail.trim_start_matches("exit code 0x"), 16).unwrap();
    assert!(code >= 200, "tick {code}");
}

#[test]
fn call_guest_nests_on_a_suspended_first_thread() {
    let mut t = setup(0.0);
    let rec = thunk_fn("recurse", t_recurse);
    let mut a = Asm::new(CODE_BASE);
    let f = a.here();
    a.push_r4_lr().cmp_imm(0, 0);
    let beq_at = a.w.len();
    a.raw(0).sub_imm(0, 0, 1).call(rec).add_imm(0, 0, 1).pop_r4_pc();
    let ret0 = a.here();
    a.mov_imm(0, 0).pop_r4_pc();
    let off = ((ret0 - (CODE_BASE + 4 * beq_at as u32 + 8)) >> 2) & 0x00FF_FFFF;
    a.w[beq_at] = 0x0A00_0000 | off;
    a.install(&mut t.emu);
    FN.with(|c| c.set(f));
    let entry = Asm::new(CODE_BASE + 0x1000).mov_imm(0, 9).bx_lr().install(&mut t.emu);
    let tid = kernel::create_thread(&mut t.emu, entry, &[], 0, true);
    assert_eq!(kernel::current_thread(&t.emu), tid);
    assert_eq!(kernel::call_guest(&mut t.emu, f, &[70]), 70);
    // The thread is still suspended at its entry point; resuming runs it normally.
    kernel::resume_thread(&mut t.emu, tid);
    run_until_exit(&mut t.emu, 10);
    assert_eq!(exit_detail(&t.log).as_deref(), Some("exit code 0x9"));
}

#[test]
fn call_guest_passes_stack_arguments() {
    let mut t = setup(0.0);
    let mut a = Asm::new(CODE_BASE);
    a.ldr(4, 13, 0).add(0, 0, 1).add(0, 0, 2).add(0, 0, 3).add(0, 0, 4).ldr(4, 13, 4).add(0, 0, 4).bx_lr();
    let f = a.install(&mut t.emu);
    host_thread(&mut t.emu);
    let sp_before = crate::kernel::cpu::reg(&t.emu, 13);
    assert_eq!(kernel::call_guest(&mut t.emu, f, &[1, 2, 3, 4, 5, 6]), 21);
    assert_eq!(crate::kernel::cpu::reg(&t.emu, 13), sp_before);
}

fn event(t: &mut T) -> u32 {
    let h = ret(api(&mut t.emu, "CreateEventW", &[0, 0, 0, 0]));
    assert_ne!(h, 0);
    h
}

/// Guest code: WaitForSingleObject(h, INFINITE); return r0 + extra.
fn waiter(a: &mut Asm, h: u32, extra: u32) -> u32 {
    let wfso = thunk("WaitForSingleObject");
    let f = a.here();
    a.push_r4_lr().li(0, h).li(1, INFINITE).call(wfso).add_imm(0, 0, extra).pop_r4_pc();
    f
}

fn setter(a: &mut Asm, h: u32) -> u32 {
    let em = thunk("EventModify");
    let f = a.here();
    a.push_r4_lr().li(0, h).mov_imm(1, EVENT_SET).call(em).pop_r4_pc();
    f
}

#[test]
fn blocked_callback_lets_other_threads_run() {
    let mut t = setup(0.0);
    let ev = event(&mut t);
    let cb = thunk_fn("cb", t_cb);
    let mut a = Asm::new(CODE_BASE);
    let g = waiter(&mut a, ev, 7);
    let main = a.here();
    a.push_r4_lr().li(0, g).call(cb).pop_r4_pc();
    let other = setter(&mut a, ev);
    a.install(&mut t.emu);
    kernel::create_thread(&mut t.emu, main, &[], 0, false);
    kernel::create_thread(&mut t.emu, other, &[], 0, false);
    run_until_exit(&mut t.emu, 10);
    assert_eq!(crash_reason(&t.log), None);
    assert_eq!(exit_detail(&t.log).as_deref(), Some("exit code 0x3ef"));
}

#[test]
fn outer_callback_return_waits_for_inner_frame() {
    let mut t = setup(0.0);
    let (ev1, ev2) = (event(&mut t), event(&mut t));
    let cb = thunk_fn("cb", t_cb);
    let wfso = thunk("WaitForSingleObject");
    let em = thunk("EventModify");
    let mut a = Asm::new(CODE_BASE);
    let g_a = waiter(&mut a, ev1, 7);
    // g_b: set ev1, wait ev2, return 9.
    let g_b = a.here();
    a.push_r4_lr().li(0, ev1).mov_imm(1, EVENT_SET).call(em);
    a.li(0, ev2).li(1, INFINITE).call(wfso).mov_imm(0, 9).pop_r4_pc();
    let ta = a.here();
    a.push_r4_lr().li(0, g_a).call(cb).pop_r4_pc();
    let tb = a.here();
    a.push_r4_lr().li(0, g_b).call(cb).pop_r4_pc();
    let tc = setter(&mut a, ev2);
    a.install(&mut t.emu);
    kernel::create_thread(&mut t.emu, ta, &[], 0, false);
    kernel::create_thread(&mut t.emu, tb, &[], 0, false);
    kernel::create_thread(&mut t.emu, tc, &[], 0, false);
    run_until_exit(&mut t.emu, 10);
    assert_eq!(crash_reason(&t.log), None);
    assert_eq!(exit_detail(&t.log).as_deref(), Some("exit code 0x3ef"));
}

#[test]
fn host_callback_on_a_blocked_thread_keeps_its_wait() {
    let mut t = setup(0.0);
    let ev = event(&mut t);
    let mut a = Asm::new(CODE_BASE);
    let main = waiter(&mut a, ev, 5);
    let f = a.here();
    a.mov_imm(0, 3).bx_lr();
    a.install(&mut t.emu);
    kernel::create_thread(&mut t.emu, main, &[], 0, false);
    assert_eq!(kernel::run_slice(&mut t.emu, 5.0), crate::emu::StepResult::Idle);
    assert_eq!(kernel::call_guest(&mut t.emu, f, &[]), 3);
    assert_eq!(kernel::run_slice(&mut t.emu, 5.0), crate::emu::StepResult::Idle);
    api(&mut t.emu, "EventModify", &[ev, EVENT_SET]);
    run_until_exit(&mut t.emu, 10);
    assert_eq!(exit_detail(&t.log).as_deref(), Some("exit code 0x5"));
}

#[test]
fn deadlock_inside_callback_crashes() {
    let mut t = setup(0.0);
    let ev = event(&mut t);
    let cb = thunk_fn("cb", t_cb);
    let mut a = Asm::new(CODE_BASE);
    let g = waiter(&mut a, ev, 0);
    let main = a.here();
    a.push_r4_lr().li(0, g).call(cb).pop_r4_pc();
    a.install(&mut t.emu);
    kernel::create_thread(&mut t.emu, main, &[], 0, false);
    run_until_exit(&mut t.emu, 10);
    assert!(crash_reason(&t.log).is_some_and(|r| r.contains("deadlock")));
}

#[test]
fn timed_wait_inside_callback_advances_clock() {
    let mut t = setup(0.0);
    let sleep = thunk("Sleep");
    let cb = thunk_fn("cb", t_cb);
    let mut a = Asm::new(CODE_BASE);
    let g = a.here();
    a.push_r4_lr().mov_imm(0, 100).call(sleep).mov_imm(0, 1).pop_r4_pc();
    let main = a.here();
    a.push_r4_lr().li(0, g).call(cb).pop_r4_pc();
    a.install(&mut t.emu);
    kernel::create_thread(&mut t.emu, main, &[], 0, false);
    run_until_exit(&mut t.emu, 10);
    assert_eq!(exit_detail(&t.log).as_deref(), Some("exit code 0x3e9"));
    assert!(kernel::tick_count(&mut t.emu) >= 100);
}

#[test]
fn undefined_instruction_crashes() {
    let mut t = setup(0.0);
    let code = Asm::new(CODE_BASE).raw(0xE7F0_00F0).install(&mut t.emu);
    kernel::create_thread(&mut t.emu, code, &[], 0, false);
    run_until_exit(&mut t.emu, 10);
    assert!(crash_reason(&t.log).is_some_and(|r| r.contains("undefined instruction")));
}

#[test]
fn bad_pointer_in_api_crashes_with_api_name() {
    let mut t = setup(0.0);
    let bad = thunk_fn("bad", t_bad);
    let mut a = Asm::new(CODE_BASE);
    a.push_r4_lr().call(bad).pop_r4_pc();
    let code = a.install(&mut t.emu);
    kernel::create_thread(&mut t.emu, code, &[], 0, false);
    run_until_exit(&mut t.emu, 10);
    assert_eq!(crash_reason(&t.log).as_deref(), Some("access violation in test.dll!bad at 0x00000008"));
}

#[test]
fn guest_null_read_crashes() {
    let mut t = setup(0.0);
    let code = Asm::new(CODE_BASE).mov_imm(1, 0).ldr(0, 1, 0).bx_lr().install(&mut t.emu);
    kernel::create_thread(&mut t.emu, code, &[], 0, false);
    run_until_exit(&mut t.emu, 10);
    assert!(crash_reason(&t.log).is_some_and(|r| r.starts_with("access violation reading 0x00000000")));
}

#[test]
fn crash_names_the_dlls_whose_imports_are_stubs() {
    let mut t = setup(0.0);
    t.emu.loader.missing_dlls = vec!["mfcce400.dll".into(), "olece400.dll".into()];
    let code = Asm::new(CODE_BASE).mov_imm(1, 0).ldr(0, 1, 0).bx_lr().install(&mut t.emu);
    kernel::create_thread(&mut t.emu, code, &[], 0, false);
    run_until_exit(&mut t.emu, 10);
    let r = crash_reason(&t.log).unwrap();
    assert!(r.starts_with("access violation reading 0x00000000"), "{r}");
    assert!(r.ends_with("(missing DLL: mfcce400.dll, olece400.dll; calls into it return 0)"), "{r}");
}

#[test]
fn kdata_holds_current_thread_id() {
    let mut t = setup(0.0);
    let code = Asm::new(CODE_BASE).li(1, KDATA_TID).ldr(0, 1, 0).bx_lr().install(&mut t.emu);
    let tid = kernel::create_thread(&mut t.emu, code, &[], 0, false);
    run_until_exit(&mut t.emu, 10);
    assert_eq!(exit_detail(&t.log), Some(format!("exit code 0x{tid:x}")));
}

#[test]
fn exit_thread_signals_waiters() {
    let mut t = setup(0.0);
    let exit = thunk("ExitThread");
    let mut a = Asm::new(CODE_BASE);
    let tb = a.here();
    a.mov_imm(0, 5).call(exit);
    a.install(&mut t.emu);
    // The main thread is created suspended first; its code (which needs B's handle) is installed afterwards.
    let main_entry = CODE_BASE + 0x1000;
    let main = kernel::create_thread(&mut t.emu, main_entry, &[], 0, true);
    let b = kernel::create_thread(&mut t.emu, tb, &[], 0, false);
    let hb = kernel::thread_handle(&t.emu, b);
    let mut m = Asm::new(CODE_BASE + 0x1000);
    waiter(&mut m, hb, 50);
    m.install(&mut t.emu);
    kernel::resume_thread(&mut t.emu, main);
    run_until_exit(&mut t.emu, 10);
    assert_eq!(exit_detail(&t.log).as_deref(), Some("exit code 0x32"));
    api(&mut t.emu, "GetExitCodeThread", &[hb, 0xF000]);
    assert_eq!(crate::mem::r32(&mut t.emu, 0xF000), 5);
}
