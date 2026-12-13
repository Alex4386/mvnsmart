//! Native C API (include/wince.h). `WceEmu*` is an opaque `Box` holding the `Emu`. Every entry point tolerates NULL
//! handles and NULL/invalid strings (it then fails or does nothing) so no external input can panic.
//!
//! Re-entrancy: WcePlatform callbacks run inside a wce_emu_* call. If a callback calls back into the API for the
//! same emulator, that inner call must not create a second `&mut Emu` (undefined behaviour) or free the emulator
//! under the running call. A busy flag makes such inner calls fail like an invalid handle, and an inner
//! `wce_emu_free` is deferred until the outer call returns (the same rules as the wasm handle table).

use crate::constants::RESULT_INVALID;
use crate::cplatform::{CPlatform, WcePlatform};
use crate::ops;
use std::cell::{Cell, UnsafeCell};
use std::ffi::{CStr, c_char};
use wince_hle::Emu;

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Ready,
    Busy,
    /// Busy, and wce_emu_free was called from inside the running call.
    BusyFreeRequested,
}

/// Opaque emulator handle for C. Only `state` is accessed through a shared reference; the `Emu` is reached through
/// the `UnsafeCell` by the single call that set `state` to Busy.
pub struct WceEmu {
    state: Cell<State>,
    emu: UnsafeCell<Emu>,
}

/// Runs `f` with exclusive access to the emulator behind `p`, or returns `default` if `p` is NULL or busy.
unsafe fn with_emu<R>(p: *mut WceEmu, default: R, f: impl FnOnce(&mut Emu) -> R) -> R {
    let Some(w) = (unsafe { p.as_ref() }) else { return default };
    if w.state.get() != State::Ready {
        return default;
    }
    w.state.set(State::Busy);
    let r = f(unsafe { &mut *w.emu.get() });
    if w.state.get() == State::BusyFreeRequested {
        drop(unsafe { Box::from_raw(p) });
    } else {
        w.state.set(State::Ready);
    }
    r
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
        Some(e) => Box::into_raw(Box::new(WceEmu { state: Cell::new(State::Ready), emu: UnsafeCell::new(e) })),
        None => std::ptr::null_mut(),
    }
}

/// Frees the emulator. Called from a callback of a running call on the same emulator, the free is deferred until
/// that call returns.
///
/// # Safety
/// `emu` must be NULL or a handle from `wce_emu_new` that was not freed yet.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wce_emu_free(emu: *mut WceEmu) {
    let Some(w) = (unsafe { emu.as_ref() }) else { return };
    match w.state.get() {
        State::Ready => drop(unsafe { Box::from_raw(emu) }),
        State::Busy | State::BusyFreeRequested => w.state.set(State::BusyFreeRequested),
    }
}

/// # Safety
/// `emu` as for `wce_emu_free`; `ce_path` NULL or NUL-terminated UTF-8.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wce_emu_mount(emu: *mut WceEmu, ce_path: *const c_char, host_mount: u32) -> i32 {
    let Some(p) = (unsafe { cstr(ce_path) }) else { return 0 };
    unsafe { with_emu(emu, 0, |e| ops::mount(e, p, host_mount)) }
}

/// # Safety
/// See `wce_emu_mount`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wce_emu_unmount(emu: *mut WceEmu, ce_path: *const c_char) -> i32 {
    let Some(p) = (unsafe { cstr(ce_path) }) else { return 0 };
    unsafe { with_emu(emu, 0, |e| ops::unmount(e, p)) }
}

/// # Safety
/// `emu` valid or NULL; `exe_path` NUL-terminated; `cmdline` NULL (= "") or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wce_emu_run(emu: *mut WceEmu, exe_path: *const c_char, cmdline: *const c_char) -> i32 {
    let Some(p) = (unsafe { cstr(exe_path) }) else { return 0 };
    let c = unsafe { cstr(cmdline) }.unwrap_or(b"");
    unsafe { with_emu(emu, 0, |e| ops::run(e, p, c)) }
}

/// # Safety
/// `emu` valid or NULL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wce_emu_step(emu: *mut WceEmu, budget_ms: f64) -> i32 {
    unsafe { with_emu(emu, RESULT_INVALID, |e| ops::step(e, budget_ms)) }
}

/// # Safety
/// `emu` valid or NULL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wce_emu_next_wake(emu: *mut WceEmu) -> f64 {
    unsafe { with_emu(emu, f64::INFINITY, ops::next_wake) }
}

/// # Safety
/// `emu` valid or NULL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wce_emu_pointer(emu: *mut WceEmu, action: i32, x: i32, y: i32) {
    unsafe { with_emu(emu, (), |e| ops::pointer(e, action, x, y)) }
}

/// # Safety
/// `emu` valid or NULL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wce_emu_key(emu: *mut WceEmu, down: i32, vk: u32, ch: u32) {
    unsafe { with_emu(emu, (), |e| ops::key(e, down, vk, ch)) }
}

/// # Safety
/// `emu` valid or NULL; `data` readable for `len` bytes (or NULL with len 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wce_emu_push_gps(emu: *mut WceEmu, data: *const u8, len: usize) {
    if data.is_null() || len == 0 {
        return;
    }
    let d = unsafe { std::slice::from_raw_parts(data, len) };
    unsafe { with_emu(emu, (), |e| ops::push_gps(e, d)) }
}

/// # Safety
/// `emu` valid or NULL.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn wce_emu_set_gps_fix(
    emu: *mut WceEmu,
    has_fix: i32,
    time_ms: f64,
    lat: f64,
    lon: f64,
    alt: f64,
    speed: f64,
    heading: f64,
    accuracy: f64,
    satellites: i32,
) {
    unsafe { with_emu(emu, (), |e| ops::set_gps_fix(e, has_fix, time_ms, lat, lon, alt, speed, heading, accuracy, satellites)) }
}

/// Lists a guest directory as JSON. Returns -1 if missing, else the JSON length in bytes (excluding the NUL).
/// The JSON is copied only when it fits in `cap`; a NUL follows it when `cap` > length.
///
/// # Safety
/// `emu` valid or NULL; `ce_path` NUL-terminated; `out_json` writable for `cap` bytes (or NULL with cap 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wce_emu_list(emu: *mut WceEmu, ce_path: *const c_char, out_json: *mut c_char, cap: usize) -> i32 {
    let Some(p) = (unsafe { cstr(ce_path) }) else { return RESULT_INVALID };
    let out: &mut [u8] = if out_json.is_null() || cap == 0 {
        &mut []
    } else {
        unsafe { std::slice::from_raw_parts_mut(out_json as *mut u8, cap) }
    };
    unsafe { with_emu(emu, RESULT_INVALID, |e| ops::list(e, p, out)) }
}

/// # Safety
/// `emu` valid or NULL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wce_emu_stop(emu: *mut WceEmu) {
    unsafe { with_emu(emu, (), |e| e.stop()) }
}
