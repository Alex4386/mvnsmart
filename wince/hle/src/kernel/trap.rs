//! Handling of core exits: HLE thunk calls (ApiCall dispatch, results, blocking), kernel trap addresses, faults and
//! fatal exceptions.

use super::constants::*;
use super::{ThreadId, cpu, sched};
use crate::api::{ApiCall, ApiDef, ApiResult};
use crate::emu::Emu;
use crate::platform::LogLevel;
use wince_core::abi::*;

/// The HLE export behind a thunk address (overridable for tests).
fn resolve(emu: &Emu, pc: u32) -> Option<ApiDef> {
    match emu.kernel.hooks.resolve {
        Some(f) => f(emu, pc),
        None => crate::loader::api_for_thunk(emu, pc),
    }
}

pub fn handle_exit(emu: &mut Emu, tid: ThreadId, exit: u32) {
    let pc = cpu::reg(emu, 15);
    let (a0, a1) = cpu::exit_args(emu);
    match exit {
        EXIT_TRAP => {
            emu.kernel.sched.fault_repeat = 0;
            if pc & !(PAGE - 1) == KTRAP_PAGE {
                kernel_trap(emu, tid, pc);
            } else {
                dispatch_api(emu, tid, pc);
            }
        }
        EXIT_FAULT => fault(emu, a0, a1, pc),
        EXIT_UNDEF => super::crash(emu, &format!("undefined instruction 0x{a1:08x} at 0x{pc:08x}")),
        EXIT_SWI => super::crash(emu, &format!("unexpected SWI 0x{a1:06x} at 0x{pc:08x}")),
        EXIT_BKPT => super::crash(emu, &format!("breakpoint instruction at 0x{pc:08x}")),
        other => super::crash(emu, &format!("unknown core exit {other} at 0x{pc:08x}")),
    }
}

fn kernel_trap(emu: &mut Emu, tid: ThreadId, pc: u32) {
    match pc {
        THREAD_RETURN => {
            let code = cpu::reg(emu, 0);
            super::threads::exit(emu, tid, code);
        }
        CALLBACK_RETURN => sched::callback_return(emu, tid),
        _ => super::crash(emu, &format!("jump into the kernel trap page at 0x{pc:08x}")),
    }
}

fn fault(emu: &mut Emu, addr: u32, flags: u32, pc: u32) {
    let write = flags & FAULT_WRITE != 0;
    let s = &mut emu.kernel.sched;
    if s.fault_addr == addr {
        s.fault_repeat += 1;
    } else {
        s.fault_addr = addr;
        s.fault_repeat = 0;
    }
    if s.fault_repeat < MAX_FAULT_REPEAT && super::mapping::handle_fault(emu, addr, write) {
        return;
    }
    let what = if flags & FAULT_EXEC != 0 {
        "executing"
    } else if write {
        "writing"
    } else {
        "reading"
    };
    let guard =
        super::vm::region_at(emu, addr).is_some_and(|r| r.kind == super::vm::RegionKind::Stack && addr < r.base + PAGE);
    let extra = if guard { " (stack overflow)" } else { "" };
    super::crash(emu, &format!("access violation {what} 0x{addr:08x} at pc 0x{pc:08x}{extra}"));
}

fn dispatch_api(emu: &mut Emu, tid: ThreadId, pc: u32) {
    let Some(def) = resolve(emu, pc) else {
        super::crash(emu, &format!("call to unknown HLE thunk 0x{pc:08x}"));
        return;
    };
    let (retry, timed_out) = emu.kernel.threads.map.get(&tid).map_or((0, false), |t| (t.retry, t.timed_out));
    let regs = [cpu::reg(emu, 0), cpu::reg(emu, 1), cpu::reg(emu, 2), cpu::reg(emu, 3)];
    let sp = cpu::reg(emu, 13);
    let mut call = ApiCall { dll: def.dll, name: def.name, tid, retry, timed_out, sp, regs };
    if emu.cfg.trace_api {
        let lr = cpu::reg(emu, 14);
        let msg = format!(
            "[{tid:08x}] {}!{}(0x{:x}, 0x{:x}, 0x{:x}, 0x{:x}) sp=0x{sp:08x} lr=0x{lr:08x}{}",
            def.dll,
            def.name,
            regs[0],
            regs[1],
            regs[2],
            regs[3],
            if retry > 0 {
                format!(" retry={retry}{}", if timed_out { " timed-out" } else { "" })
            } else {
                String::new()
            }
        );
        emu.log(LogLevel::Debug, "api", &msg);
    }
    emu.kernel.pending_fault = None;
    emu.kernel.sched.api_calls += 1;
    emu.kernel.trap_call = Some((tid, def.name));
    let res = (def.func)(emu, &mut call);
    emu.kernel.trap_call = None;
    if emu.kernel.sched.exited {
        return;
    }
    if !super::threads::is_alive(emu, tid) {
        // The thread ended during the call (ExitThread, or a guest callback that exited it). Its stack is gone, so
        // a fault on it while the API unwound is moot.
        if let Some(a) = emu.kernel.pending_fault.take() {
            let msg = format!("{}!{} touched 0x{a:08x} after its thread ended", def.dll, def.name);
            emu.log(LogLevel::Debug, "kernel", &msg);
        }
        return;
    }
    if let Some(a) = emu.kernel.pending_fault.take() {
        super::crash(emu, &format!("access violation in {}!{} at 0x{a:08x}", def.dll, def.name));
        return;
    }
    super::threads::switch_to(emu, tid);
    match res {
        ApiResult::Ret(v) => finish(emu, tid, &[v]),
        ApiResult::Ret64(lo, hi) => finish(emu, tid, &[lo, hi]),
        ApiResult::Void => finish(emu, tid, &[0]),
        ApiResult::Block(spec) => sched::block(emu, tid, call.retry, spec),
        ApiResult::NoReturn => clear_retry(emu, tid),
    }
}

fn clear_retry(emu: &mut Emu, tid: ThreadId) {
    if let Some(t) = emu.kernel.threads.map.get_mut(&tid) {
        t.retry = 0;
        t.timed_out = false;
        t.sync = None;
        t.granted = None;
    }
}

/// Sets the result registers and returns to LR (interworking on bit 0).
fn finish(emu: &mut Emu, tid: ThreadId, vals: &[u32]) {
    for (i, v) in vals.iter().enumerate() {
        cpu::set_reg(emu, i, *v);
    }
    let lr = cpu::reg(emu, 14);
    cpu::set_pc_interwork(emu, lr);
    clear_retry(emu, tid);
}
