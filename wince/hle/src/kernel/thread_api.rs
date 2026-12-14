//! Thread, TLS, last-error and handle APIs.

use super::constants::*;
use super::threads::{self, tid_of_handle};
use crate::api::{ApiCall, ApiResult, ApiTable};
use crate::emu::Emu;
use crate::mem;

pub fn register(t: &mut ApiTable) {
    const D: &str = "coredll.dll";
    t.def(D, "CreateThread", create_thread);
    t.def(D, "ExitThread", exit_thread);
    t.def(D, "TerminateThread", terminate_thread);
    t.def(D, "SuspendThread", suspend_thread);
    t.def(D, "ResumeThread", resume_thread);
    t.def(D, "SetThreadPriority", set_thread_priority);
    t.def(D, "GetThreadPriority", get_thread_priority);
    t.def(D, "GetExitCodeThread", get_exit_code_thread);
    t.def(D, "TlsCall", tls_call);
    t.def(D, "TlsGetValue", tls_get_value);
    t.def(D, "TlsSetValue", tls_set_value);
    t.def(D, "GetLastError", get_last_error);
    t.def(D, "__GetUserKData", get_user_kdata);
    t.def(D, "SetLastError", set_last_error);
    t.def(D, "CloseHandle", close_handle);
}

fn invalid(emu: &mut Emu, c: &ApiCall, ret: u32) -> ApiResult {
    c.set_last_error(emu, ERROR_INVALID_HANDLE);
    ApiResult::Ret(ret)
}

/// CreateThread(lpsa, cbStack, lpStartAddr, lpvThreadParm, fdwCreate, lpIDThread)
fn create_thread(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (stack, start, param, flags, id_ptr) =
        (c.arg(emu, 1), c.arg(emu, 2), c.arg(emu, 3), c.arg(emu, 4), c.arg(emu, 5));
    // CE ignores cbStack unless it is a reservation size.
    let size = if flags & STACK_SIZE_PARAM_IS_A_RESERVATION != 0 && stack != 0 { stack } else { DEFAULT_STACK_SIZE };
    let tid = super::create_thread(emu, start, &[param], size, flags & CREATE_SUSPENDED != 0);
    if tid == 0 {
        c.set_last_error(emu, ERROR_NOT_ENOUGH_MEMORY);
        return ApiResult::Ret(0);
    }
    if id_ptr != 0 {
        mem::w32(emu, id_ptr, tid);
    }
    ApiResult::Ret(super::thread_handle(emu, tid))
}

fn exit_thread(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let code = c.arg(emu, 0);
    threads::exit(emu, c.tid, code);
    ApiResult::NoReturn
}

fn terminate_thread(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, code) = (c.arg(emu, 0), c.arg(emu, 1));
    let Some(tid) = tid_of_handle(emu, c.tid, h) else { return invalid(emu, c, 0) };
    if !threads::is_alive(emu, tid) {
        // Already ended: nothing to do.
        return ApiResult::Ret(1);
    }
    threads::exit(emu, tid, code);
    if tid == c.tid { ApiResult::NoReturn } else { ApiResult::Ret(1) }
}

fn suspend_thread(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let h = c.arg(emu, 0);
    let t = tid_of_handle(emu, c.tid, h).and_then(|tid| emu.kernel.threads.map.get_mut(&tid));
    match t {
        Some(t) => {
            let prev = t.suspend;
            t.suspend += 1;
            ApiResult::Ret(prev)
        }
        None => invalid(emu, c, u32::MAX),
    }
}

fn resume_thread(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let h = c.arg(emu, 0);
    let t = tid_of_handle(emu, c.tid, h).and_then(|tid| emu.kernel.threads.map.get_mut(&tid));
    match t {
        Some(t) => {
            let prev = t.suspend;
            t.suspend = t.suspend.saturating_sub(1);
            ApiResult::Ret(prev)
        }
        None => invalid(emu, c, u32::MAX),
    }
}

fn set_thread_priority(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, prio) = (c.arg(emu, 0), c.arg_i(emu, 1));
    if !(THREAD_PRIORITY_TIME_CRITICAL..=THREAD_PRIORITY_IDLE).contains(&prio) {
        c.set_last_error(emu, ERROR_INVALID_PARAMETER);
        return ApiResult::Ret(0);
    }
    let t = tid_of_handle(emu, c.tid, h).and_then(|tid| emu.kernel.threads.map.get_mut(&tid));
    match t {
        Some(t) => {
            t.priority = prio;
            ApiResult::Ret(1)
        }
        None => invalid(emu, c, 0),
    }
}

fn get_thread_priority(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let h = c.arg(emu, 0);
    match tid_of_handle(emu, c.tid, h).and_then(|tid| emu.kernel.threads.map.get(&tid)) {
        Some(t) => ApiResult::Ret(t.priority as u32),
        None => invalid(emu, c, THREAD_PRIORITY_ERROR_RETURN),
    }
}

fn get_exit_code_thread(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, out) = (c.arg(emu, 0), c.arg(emu, 1));
    let h = if h == CURRENT_THREAD_HANDLE { super::thread_handle(emu, c.tid) } else { h };
    match super::sync_api::thread_exit_code(emu, h) {
        Some(code) => {
            mem::w32(emu, out, code);
            ApiResult::Ret(1)
        }
        None => invalid(emu, c, 0),
    }
}

/// TlsCall(type, slot): TLS_FUNCALLOC returns a slot (or TLS_OUT_OF_INDEXES), TLS_FUNCFREE frees one.
fn tls_call(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (ty, slot) = (c.arg(emu, 0), c.arg(emu, 1));
    match ty {
        TLS_FUNCALLOC => ApiResult::Ret(threads::tls_alloc(emu)),
        TLS_FUNCFREE => ApiResult::bool(threads::tls_free(emu, slot)),
        _ => {
            c.set_last_error(emu, ERROR_INVALID_PARAMETER);
            ApiResult::Ret(0)
        }
    }
}

fn tls_get_value(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let slot = c.arg(emu, 0);
    let Some(base) = threads::tls_array(emu, c.tid).filter(|_| slot < TLS_MINIMUM_AVAILABLE) else {
        c.set_last_error(emu, ERROR_INVALID_PARAMETER);
        return ApiResult::Ret(0);
    };
    let v = mem::r32(emu, base + 4 * slot);
    c.set_last_error(emu, ERROR_SUCCESS);
    ApiResult::Ret(v)
}

fn tls_set_value(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (slot, v) = (c.arg(emu, 0), c.arg(emu, 1));
    let Some(base) = threads::tls_array(emu, c.tid).filter(|_| slot < TLS_MINIMUM_AVAILABLE) else {
        c.set_last_error(emu, ERROR_INVALID_PARAMETER);
        return ApiResult::Ret(0);
    };
    mem::w32(emu, base + 4 * slot, v);
    ApiResult::Ret(1)
}

/// __GetUserKData(dwOfst): CE 6 reads PUserKData through this call (kfuncs.h: GetCurrentThreadId() is
/// __GetUserKData(SYSHANDLE_OFFSET + SH_CURTHREAD * 4)).
fn get_user_kdata(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let ofs = c.arg(emu, 0);
    if ofs > KDATA_PAGE + PAGE - KDATA_TLS - 4 {
        return ApiResult::Ret(0);
    }
    ApiResult::Ret(mem::r32(emu, KDATA_TLS + ofs))
}

fn get_last_error(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    ApiResult::Ret(super::last_error(emu, c.tid))
}

fn set_last_error(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let code = c.arg(emu, 0);
    super::set_last_error(emu, c.tid, code);
    ApiResult::Void
}

fn close_handle(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let h = c.arg(emu, 0);
    if h == CURRENT_THREAD_HANDLE || h == CURRENT_PROCESS_HANDLE {
        return ApiResult::Ret(1);
    }
    if super::handle_close(emu, h) { ApiResult::Ret(1) } else { invalid(emu, c, 0) }
}
