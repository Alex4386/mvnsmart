//! KernelIoControl: HAL requests. None is served; codes with OEM function numbers are device specific anyway (a
//! device's own DLLs can be provided as host DLLs, see host_dll.rs).

use super::constants::*;
use crate::api::{ApiCall, ApiResult, ApiTable};
use crate::emu::Emu;
use crate::platform::LogLevel;

const D: &str = "coredll.dll";

pub fn register(t: &mut ApiTable) {
    t.def(D, "KernelIoControl", kernel_io_control);
}

/// KernelIoControl(dwIoControlCode, lpInBuf, nInBufSize, lpOutBuf, nOutBufSize, lpBytesReturned)
fn kernel_io_control(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let code = c.arg(emu, 0);
    let function = (code >> CTL_FUNCTION_SHIFT) & CTL_FUNCTION_MASK;
    let kind = if function >= CTL_FUNCTION_OEM_FIRST { "OEM-defined" } else { "standard" };
    emu.log(
        LogLevel::Debug,
        "kernel",
        &format!("KernelIoControl(0x{code:08x}: device 0x{:x}, {kind} function 0x{function:x}): not supported", code >> CTL_DEVICE_SHIFT),
    );
    c.set_last_error(emu, ERROR_NOT_SUPPORTED);
    ApiResult::Ret(0)
}
