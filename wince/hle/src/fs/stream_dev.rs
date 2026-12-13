//! The device manager's stream drivers: RegisterDevice loads a driver DLL (a guest image, or a host DLL from
//! Config::host_dlls) and calls its XXX_Init; "XXXn:" then opens through XXX_Open, and ReadFile/WriteFile/
//! DeviceIoControl/CloseHandle on that handle go to XXX_Read/XXX_Write/XXX_IOControl/XXX_Close. DeregisterDevice
//! calls XXX_Deinit and unloads the DLL. One process, so buffer pointers are passed to the driver as they are.

use super::constants::*;
use super::guest::{fail, write_opt32};
use crate::api::{ApiCall, ApiResult, ApiTable};
use crate::emu::Emu;
use crate::kernel::{self, KernelObject};
use crate::loader::{self, ProcName};
use crate::mem;
use crate::platform::LogLevel;

const DLL: &str = "coredll.dll";
const LOG_SRC: &str = "device";

/// Entry points of a stream driver (0 = not exported).
#[derive(Clone, Copy, Debug, Default)]
struct Entries {
    init: u32,
    deinit: u32,
    open: u32,
    close: u32,
    read: u32,
    write: u32,
    ioctl: u32,
}

struct Device {
    /// "XXXn:" in upper case.
    name: String,
    module: u32,
    init_ctx: u32,
    entries: Entries,
    /// The handle RegisterDevice returned.
    handle: u32,
}

#[derive(Default)]
pub struct Devices {
    list: Vec<Device>,
}

/// The handle RegisterDevice returns (kind "device"); DeregisterDevice takes it.
struct Registration;

impl KernelObject for Registration {
    fn kind(&self) -> &'static str {
        "device"
    }
}

/// A handle CreateFileW("XXXn:") returned (kind "stream").
struct StreamHandle {
    open_ctx: u32,
    entries: Entries,
}

impl KernelObject for StreamHandle {
    fn kind(&self) -> &'static str {
        "stream"
    }
    fn on_close(self: Box<Self>, emu: &mut Emu) {
        if self.entries.close != 0 {
            kernel::call_guest(emu, self.entries.close, &[self.open_ctx]);
        }
    }
}

pub fn register(t: &mut ApiTable) {
    t.def(DLL, "RegisterDevice", register_device);
    t.def(DLL, "DeregisterDevice", deregister_device);
    t.def(DLL, "DeviceIoControl", device_io_control);
}

/// "XXXn:" for a CreateFileW name, if it is a registered stream device.
fn registered(emu: &Emu, raw: &str) -> Option<usize> {
    let name = raw.trim_start_matches('\\').to_ascii_uppercase();
    let name = if name.ends_with(':') { name } else { format!("{name}:") };
    emu.fs.devices.list.iter().position(|d| d.name == name)
}

fn export(emu: &mut Emu, module: u32, prefix: &str, entry: &str) -> u32 {
    let name = format!("{prefix}_{entry}");
    loader::get_proc_address(emu, module, ProcName::Name(&name))
}

/// RegisterDevice(lpszType, dwIndex, lpszLib, dwInfo) -> HANDLE
fn register_device(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (ty, index, lib, info) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2), c.arg(emu, 3));
    let ty = if ty != 0 { mem::wstr(emu, ty, Some(MAX_PATH)) } else { String::new() };
    let lib = if lib != 0 { mem::wstr(emu, lib, Some(MAX_PATH)) } else { String::new() };
    if ty.len() != DEVICE_PREFIX_LEN || !ty.chars().all(|ch| ch.is_ascii_alphabetic()) || index > DEVICE_INDEX_MAX || lib.is_empty() {
        return fail(emu, c, ERROR_INVALID_PARAMETER, 0);
    }
    let prefix = ty.to_ascii_uppercase();
    let name = format!("{prefix}{index}:");
    if registered(emu, &name).is_some() {
        return fail(emu, c, ERROR_DEVICE_IN_USE, 0);
    }
    let module = match loader::load_library_ex(emu, &lib, 0) {
        Ok(h) => h,
        Err(e) => {
            emu.log(LogLevel::Info, LOG_SRC, &format!("RegisterDevice({name}, {lib}): cannot load the driver"));
            return fail(emu, c, e, 0);
        }
    };
    let entries = Entries {
        init: export(emu, module, &prefix, "Init"),
        deinit: export(emu, module, &prefix, "Deinit"),
        open: export(emu, module, &prefix, "Open"),
        close: export(emu, module, &prefix, "Close"),
        read: export(emu, module, &prefix, "Read"),
        write: export(emu, module, &prefix, "Write"),
        ioctl: export(emu, module, &prefix, "IOControl"),
    };
    if entries.init == 0 {
        emu.log(LogLevel::Warn, LOG_SRC, &format!("RegisterDevice({name}, {lib}): the driver has no {prefix}_Init"));
        loader::free_library(emu, module);
        return fail(emu, c, ERROR_PROC_NOT_FOUND, 0);
    }
    let init_ctx = kernel::call_guest(emu, entries.init, &[info]);
    if init_ctx == 0 {
        emu.log(LogLevel::Info, LOG_SRC, &format!("RegisterDevice({name}, {lib}): {prefix}_Init failed"));
        loader::free_library(emu, module);
        return ApiResult::Ret(0);
    }
    let handle = kernel::handle_alloc(emu, Box::new(Registration));
    emu.fs.devices.list.push(Device { name: name.clone(), module, init_ctx, entries, handle });
    emu.log(LogLevel::Info, LOG_SRC, &format!("RegisterDevice({name}, {lib})"));
    ApiResult::Ret(handle)
}

/// DeregisterDevice(hDevice) -> BOOL
fn deregister_device(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let h = c.arg(emu, 0);
    let Some(i) = emu.fs.devices.list.iter().position(|d| d.handle == h) else {
        return fail(emu, c, ERROR_INVALID_HANDLE, 0);
    };
    let d = emu.fs.devices.list.remove(i);
    if d.entries.deinit != 0 {
        kernel::call_guest(emu, d.entries.deinit, &[d.init_ctx]);
    }
    loader::free_library(emu, d.module);
    kernel::handle_close(emu, h);
    ApiResult::Ret(1)
}

/// CreateFileW on a registered "XXXn:": None if `raw` names no registered device.
pub fn open(emu: &mut Emu, c: &mut ApiCall, raw: &str, access: u32, share: u32) -> Option<ApiResult> {
    let i = registered(emu, raw)?;
    let (entries, init_ctx) = (emu.fs.devices.list[i].entries, emu.fs.devices.list[i].init_ctx);
    let open_ctx = if entries.open != 0 { kernel::call_guest(emu, entries.open, &[init_ctx, access, share]) } else { init_ctx };
    if open_ctx == 0 {
        return Some(ApiResult::Ret(INVALID_HANDLE_VALUE));
    }
    c.set_last_error(emu, ERROR_SUCCESS);
    Some(ApiResult::Ret(kernel::handle_alloc(emu, Box::new(StreamHandle { open_ctx, entries }))))
}

fn stream(emu: &mut Emu, h: u32) -> Option<(u32, Entries)> {
    if kernel::handle_kind(emu, h) != Some("stream") {
        return None;
    }
    kernel::handle_get::<StreamHandle>(emu, h).map(|s| (s.open_ctx, s.entries))
}

/// ReadFile/WriteFile on a stream handle: None if `h` is not one. XXX_Read/Write return a byte count or -1.
pub fn transfer(emu: &mut Emu, c: &mut ApiCall, h: u32, buf: u32, n: u32, pdone: u32, write: bool) -> Option<ApiResult> {
    let (ctx, e) = stream(emu, h)?;
    write_opt32(emu, pdone, 0);
    let entry = if write { e.write } else { e.read };
    if entry == 0 {
        return Some(fail(emu, c, ERROR_INVALID_FUNCTION, 0));
    }
    let got = kernel::call_guest(emu, entry, &[ctx, buf, n]);
    if got == u32::MAX {
        return Some(ApiResult::Ret(0));
    }
    write_opt32(emu, pdone, got);
    Some(ApiResult::Ret(1))
}

/// DeviceIoControl(hDevice, dwIoControlCode, lpInBuf, nInBufSize, lpOutBuf, nOutBufSize, lpBytesReturned, lpOverlapped)
fn device_io_control(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let h = c.arg(emu, 0);
    let args: Vec<u32> = (1..7).map(|i| c.arg(emu, i)).collect();
    let Some((ctx, e)) = stream(emu, h) else {
        let code = args[0];
        emu.log(LogLevel::Debug, LOG_SRC, &format!("DeviceIoControl(0x{h:x}, 0x{code:08x}): not a stream driver handle"));
        return fail(emu, c, ERROR_NOT_SUPPORTED, 0);
    };
    if e.ioctl == 0 {
        return fail(emu, c, ERROR_INVALID_FUNCTION, 0);
    }
    let r = kernel::call_guest(emu, e.ioctl, &[ctx, args[0], args[1], args[2], args[3], args[4], args[5]]);
    ApiResult::bool(r != 0)
}
