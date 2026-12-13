//! Native C API (include/wince.h). `WceEmu*` is an opaque `Box<Emu>`. Every entry point tolerates NULL handles
//! and NULL/invalid strings (it then fails or does nothing) so no external input can panic.

use crate::constants::RESULT_INVALID;
use crate::cplatform::{CPlatform, WcePlatform};
use crate::ops;
use std::ffi::{CStr, c_char};
use wince_hle::Emu;

/// Opaque emulator handle for C.
pub struct WceEmu(Emu);

unsafe fn emu<'a>(p: *mut WceEmu) -> Option<&'a mut Emu> {
    unsafe { p.as_mut().map(|e| &mut e.0) }
}

unsafe fn cstr<'a>(p: *const c_char) -> Option<&'a [u8]> {
    if p.is_null() { None } else { Some(unsafe { CStr::from_ptr(p) }.to_bytes()) }
}

/// Creates an emulator. `platform` is copied; its `user` pointer must stay valid until `wce_emu_free`.
/// `config_json` (EmulatorConfig of protocol.ts) may be NULL for the defaults. Returns NULL on bad input.
///
/// # Safety
/// `platform` must be NULL or point to a valid `WcePlatform`; `config_json` must be NULL or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wce_emu_new(platform: *const WcePlatform, config_json: *const c_char) -> *mut WceEmu {
    let Some(t) = (unsafe { platform.as_ref() }) else { return std::ptr::null_mut() };
    let cfg = unsafe { cstr(config_json) }.unwrap_or(b"");
    match ops::new_emu(Box::new(CPlatform::new(*t)), cfg) {
        Some(e) => Box::into_raw(Box::new(WceEmu(e))),
        None => std::ptr::null_mut(),
    }
}

/// # Safety
/// `emu` must be NULL or a handle from `wce_emu_new` that was not freed yet.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wce_emu_free(emu: *mut WceEmu) {
    if !emu.is_null() {
        drop(unsafe { Box::from_raw(emu) });
    }
}

/// # Safety
/// `emu` as for `wce_emu_free`; `ce_path` NULL or NUL-terminated UTF-8.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wce_emu_mount(emu: *mut WceEmu, ce_path: *const c_char, host_mount: u32) -> i32 {
    match unsafe { (self::emu(emu), cstr(ce_path)) } {
        (Some(e), Some(p)) => ops::mount(e, p, host_mount),
        _ => 0,
    }
}

/// # Safety
/// See `wce_emu_mount`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wce_emu_unmount(emu: *mut WceEmu, ce_path: *const c_char) -> i32 {
    match unsafe { (self::emu(emu), cstr(ce_path)) } {
        (Some(e), Some(p)) => ops::unmount(e, p),
        _ => 0,
    }
}

/// # Safety
/// `emu` valid or NULL; `exe_path` NUL-terminated; `cmdline` NULL (= "") or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wce_emu_run(emu: *mut WceEmu, exe_path: *const c_char, cmdline: *const c_char) -> i32 {
    match unsafe { (self::emu(emu), cstr(exe_path)) } {
        (Some(e), Some(p)) => ops::run(e, p, unsafe { cstr(cmdline) }.unwrap_or(b"")),
        _ => 0,
    }
}

/// # Safety
/// `emu` valid or NULL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wce_emu_step(emu: *mut WceEmu, budget_ms: f64) -> i32 {
    match unsafe { self::emu(emu) } {
        Some(e) => ops::step(e, budget_ms),
        None => RESULT_INVALID,
    }
}

/// # Safety
/// `emu` valid or NULL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wce_emu_next_wake(emu: *mut WceEmu) -> f64 {
    unsafe { self::emu(emu) }.map_or(f64::INFINITY, ops::next_wake)
}

/// # Safety
/// `emu` valid or NULL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wce_emu_pointer(emu: *mut WceEmu, action: i32, x: i32, y: i32) {
    if let Some(e) = unsafe { self::emu(emu) } {
        ops::pointer(e, action, x, y)
    }
}

/// # Safety
/// `emu` valid or NULL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wce_emu_key(emu: *mut WceEmu, down: i32, vk: u32, ch: u32) {
    if let Some(e) = unsafe { self::emu(emu) } {
        ops::key(e, down, vk, ch)
    }
}

/// # Safety
/// `emu` valid or NULL; `data` readable for `len` bytes (or NULL with len 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wce_emu_push_gps(emu: *mut WceEmu, data: *const u8, len: usize) {
    if data.is_null() || len == 0 {
        return;
    }
    if let Some(e) = unsafe { self::emu(emu) } {
        ops::push_gps(e, unsafe { std::slice::from_raw_parts(data, len) })
    }
}

/// Lists a guest directory as JSON. Returns -1 if missing, else the JSON length in bytes (excluding the NUL).
/// The JSON is copied only when it fits in `cap`; a NUL follows it when `cap` > length.
///
/// # Safety
/// `emu` valid or NULL; `ce_path` NUL-terminated; `out_json` writable for `cap` bytes (or NULL with cap 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wce_emu_list(emu: *mut WceEmu, ce_path: *const c_char, out_json: *mut c_char, cap: usize) -> i32 {
    let (Some(e), Some(p)) = (unsafe { self::emu(emu) }, unsafe { cstr(ce_path) }) else { return RESULT_INVALID };
    let out: &mut [u8] = if out_json.is_null() || cap == 0 {
        &mut []
    } else {
        unsafe { std::slice::from_raw_parts_mut(out_json as *mut u8, cap) }
    };
    ops::list(e, p, out)
}

/// # Safety
/// `emu` valid or NULL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wce_emu_stop(emu: *mut WceEmu) {
    if let Some(e) = unsafe { self::emu(emu) } {
        e.stop()
    }
}
