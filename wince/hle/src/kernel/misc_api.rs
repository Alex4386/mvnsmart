//! Debug output, process creation (unsupported: one process) and the SEH helpers.

use super::constants::*;
use crate::api::{ApiCall, ApiResult, ApiTable};
use crate::emu::Emu;
use crate::mem;
use crate::platform::LogLevel;

/// SHELLEXECUTEINFO.lpFile offset (cbSize, fMask, hwnd, lpVerb, lpFile).
const SEI_LP_FILE: u32 = 16;

pub fn register(t: &mut ApiTable) {
    const D: &str = "coredll.dll";
    t.def(D, "OutputDebugStringW", output_debug_string);
    t.def(D, "CreateProcessW", create_process);
    t.def(D, "ShellExecuteEx", shell_execute_ex);
    t.def(D, "_XcptFilter", xcpt_filter);
    t.def(D, "__C_specific_handler", c_specific_handler);
}

fn output_debug_string(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let p = c.arg(emu, 0);
    if p != 0 {
        let s = mem::wstr(emu, p, Some(4096));
        emu.log(LogLevel::Info, "debug", s.trim_end_matches(['\r', '\n']));
    }
    ApiResult::Void
}

/// CreateProcessW(lpApplicationName, lpCommandLine, ...): only one process is emulated.
fn create_process(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (app, cmd) = (c.arg(emu, 0), c.arg(emu, 1));
    let app = if app != 0 { mem::wstr(emu, app, Some(260)) } else { String::new() };
    let cmd = if cmd != 0 { mem::wstr(emu, cmd, Some(1024)) } else { String::new() };
    emu.log(LogLevel::Warn, "kernel", &format!("CreateProcessW(\"{app}\", \"{cmd}\") is not supported"));
    c.set_last_error(emu, ERROR_FILE_NOT_FOUND);
    ApiResult::Ret(0)
}

fn shell_execute_ex(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let p = c.arg(emu, 0);
    let file = if p != 0 {
        let f = mem::r32(emu, p + SEI_LP_FILE);
        if f != 0 { mem::wstr(emu, f, Some(260)) } else { String::new() }
    } else {
        String::new()
    };
    emu.log(LogLevel::Warn, "kernel", &format!("ShellExecuteEx(\"{file}\") is not supported"));
    c.set_last_error(emu, ERROR_FILE_NOT_FOUND);
    ApiResult::Ret(0)
}

/// _XcptFilter(code, EXCEPTION_POINTERS*): no exceptions are raised into the guest, so let them propagate.
fn xcpt_filter(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let code = c.arg(emu, 0);
    emu.log(LogLevel::Warn, "kernel", &format!("_XcptFilter(0x{code:08x}): continuing search"));
    ApiResult::Ret(EXCEPTION_CONTINUE_SEARCH)
}

/// __C_specific_handler(ExceptionRecord, EstablisherFrame, ContextRecord, DispatcherContext)
fn c_specific_handler(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let rec = c.arg(emu, 0);
    let code = if rec != 0 { mem::r32(emu, rec) } else { 0 };
    emu.log(LogLevel::Warn, "kernel", &format!("__C_specific_handler(code 0x{code:08x}): continuing search"));
    ApiResult::Ret(EXCEPTION_DISPOSITION_CONTINUE_SEARCH)
}
