//! wasm32 exports (ARCHITECTURE.md, WASM ABI). Strings and buffers are (ptr, len) in wasm memory, allocated by JS
//! with `wce_alloc` / `wce_free`. Emulators live in a small table; the handle is index + 1 (0 = invalid).
//! Every (ptr, len) is bounds-checked against linear memory before it is turned into a slice.

use crate::constants::RESULT_INVALID;
use crate::ops;
use crate::wasm_host::wasm_platform;
use std::alloc::{Layout, alloc, dealloc};
use std::cell::RefCell;
use wince_hle::Emu;

const WASM_PAGE_BYTES: usize = 65536;
/// Alignment of wce_alloc blocks (the stat struct and f64 data need 8).
const ALLOC_ALIGN: usize = 8;

/// A handle-table entry. While an entry point runs, its emulator is moved out and the slot is `Busy`, so a
/// re-entrant call made from inside a host import can neither alias it nor reuse the slot.
enum Slot {
    Free,
    Ready(Box<Emu>),
    Busy { free_requested: bool },
}

thread_local! {
    static EMUS: RefCell<Vec<Slot>> = const { RefCell::new(Vec::new()) };
}

fn mem_bytes() -> usize {
    core::arch::wasm32::memory_size(0) * WASM_PAGE_BYTES
}

fn in_bounds(ptr: u32, len: u32) -> bool {
    (ptr as usize).checked_add(len as usize).is_some_and(|end| end <= mem_bytes()) && (len == 0 || ptr != 0)
}

pub(crate) fn bytes<'a>(ptr: u32, len: u32) -> Option<&'a [u8]> {
    if len == 0 {
        return Some(&[]);
    }
    in_bounds(ptr, len).then(|| unsafe { std::slice::from_raw_parts(ptr as usize as *const u8, len as usize) })
}

pub(crate) fn bytes_mut<'a>(ptr: u32, len: u32) -> Option<&'a mut [u8]> {
    if len == 0 {
        return Some(&mut []);
    }
    in_bounds(ptr, len).then(|| unsafe { std::slice::from_raw_parts_mut(ptr as usize as *mut u8, len as usize) })
}

/// Moves the emulator out of its slot (leaving it `Busy`) while `f` runs, then puts it back, or drops it if
/// `wce_emu_free` was called for it meanwhile. Invalid or busy handles return `default`.
fn with_emu<R>(h: u32, default: R, f: impl FnOnce(&mut Emu) -> R) -> R {
    let Some(idx) = (h as usize).checked_sub(1) else { return default };
    let taken = EMUS.with(|t| {
        let mut t = t.try_borrow_mut().ok()?;
        let slot = t.get_mut(idx)?;
        match std::mem::replace(slot, Slot::Busy { free_requested: false }) {
            Slot::Ready(e) => Some(e),
            other => {
                *slot = other;
                None
            }
        }
    });
    let Some(mut emu) = taken else { return default };
    let r = f(&mut emu);
    // The table is never borrowed across calls into the emulator, so the borrow cannot fail. A freed emulator is
    // returned and dropped after the borrow ends.
    let dropped = EMUS.with(move |t| {
        let Ok(mut t) = t.try_borrow_mut() else { return Some(emu) };
        let Some(slot) = t.get_mut(idx) else { return Some(emu) };
        if matches!(slot, Slot::Busy { free_requested: true }) {
            *slot = Slot::Free;
            Some(emu)
        } else {
            *slot = Slot::Ready(emu);
            None
        }
    });
    drop(dropped);
    r
}

#[unsafe(no_mangle)]
pub extern "C" fn wce_alloc(len: u32) -> u32 {
    match Layout::from_size_align((len as usize).max(1), ALLOC_ALIGN) {
        Ok(l) => unsafe { alloc(l) as usize as u32 },
        Err(_) => 0,
    }
}

/// # Safety
/// `ptr` must come from `wce_alloc(len)` with the same `len`, or be 0.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wce_free(ptr: u32, len: u32) {
    if ptr == 0 {
        return;
    }
    if let Ok(l) = Layout::from_size_align((len as usize).max(1), ALLOC_ALIGN) {
        unsafe { dealloc(ptr as usize as *mut u8, l) }
    }
}

/// Returns a handle (>= 1), or 0 if the config is invalid (the reason is logged through the "log" import).
#[unsafe(no_mangle)]
pub extern "C" fn wce_emu_new(cfg_ptr: u32, cfg_len: u32) -> u32 {
    let cfg = bytes(cfg_ptr, cfg_len).unwrap_or(b"");
    let Some(mut emu) = ops::new_emu(Box::new(wasm_platform()), cfg) else { return 0 };
    emu.set_host_dlls(Box::new(crate::wasm_hostdll::WasmHostDlls));
    EMUS.with(|t| {
        let Ok(mut t) = t.try_borrow_mut() else { return 0 };
        let slot = t.iter().position(|e| matches!(e, Slot::Free)).unwrap_or_else(|| {
            t.push(Slot::Free);
            t.len() - 1
        });
        t[slot] = Slot::Ready(Box::new(emu));
        slot as u32 + 1
    })
}

/// Frees an emulator. Called from inside a host import for the emulator that is running, the free is deferred
/// until that entry point returns.
#[unsafe(no_mangle)]
pub extern "C" fn wce_emu_free(emu: u32) {
    let Some(idx) = (emu as usize).checked_sub(1) else { return };
    let taken = EMUS.with(|t| {
        let mut t = t.try_borrow_mut().ok()?;
        let slot = t.get_mut(idx)?;
        match slot {
            Slot::Ready(_) => match std::mem::replace(slot, Slot::Free) {
                Slot::Ready(e) => Some(e),
                _ => None,
            },
            Slot::Busy { free_requested } => {
                *free_requested = true;
                None
            }
            Slot::Free => None,
        }
    });
    drop(taken);
}

#[unsafe(no_mangle)]
pub extern "C" fn wce_emu_mount(emu: u32, path_ptr: u32, path_len: u32, mount: u32) -> i32 {
    let Some(p) = bytes(path_ptr, path_len) else { return 0 };
    with_emu(emu, 0, |e| ops::mount(e, p, mount))
}

#[unsafe(no_mangle)]
pub extern "C" fn wce_emu_unmount(emu: u32, path_ptr: u32, path_len: u32) -> i32 {
    let Some(p) = bytes(path_ptr, path_len) else { return 0 };
    with_emu(emu, 0, |e| ops::unmount(e, p))
}

#[unsafe(no_mangle)]
pub extern "C" fn wce_emu_run(emu: u32, path_ptr: u32, path_len: u32, cmd_ptr: u32, cmd_len: u32) -> i32 {
    let (Some(p), Some(c)) = (bytes(path_ptr, path_len), bytes(cmd_ptr, cmd_len)) else { return 0 };
    with_emu(emu, 0, |e| ops::run(e, p, c))
}

#[unsafe(no_mangle)]
pub extern "C" fn wce_emu_step(emu: u32, budget_ms: f64) -> i32 {
    with_emu(emu, RESULT_INVALID, |e| ops::step(e, budget_ms))
}

#[unsafe(no_mangle)]
pub extern "C" fn wce_emu_next_wake(emu: u32) -> f64 {
    with_emu(emu, f64::INFINITY, ops::next_wake)
}

#[unsafe(no_mangle)]
pub extern "C" fn wce_emu_pointer(emu: u32, action: i32, x: i32, y: i32) {
    with_emu(emu, (), |e| ops::pointer(e, action, x, y))
}

#[unsafe(no_mangle)]
pub extern "C" fn wce_emu_key(emu: u32, down: i32, vk: u32, ch: u32) {
    with_emu(emu, (), |e| ops::key(e, down, vk, ch))
}

#[unsafe(no_mangle)]
pub extern "C" fn wce_emu_push_gps(emu: u32, ptr: u32, len: u32) {
    let Some(d) = bytes(ptr, len) else { return };
    with_emu(emu, (), |e| ops::push_gps(e, d))
}

#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn wce_emu_set_gps_fix(
    emu: u32,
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
    with_emu(emu, (), |e| ops::set_gps_fix(e, has_fix, time_ms, lat, lon, alt, speed, heading, accuracy, satellites))
}

/// -1 = missing, else the JSON length; the JSON is copied only if it fits in `out_cap`.
#[unsafe(no_mangle)]
pub extern "C" fn wce_emu_list(emu: u32, path_ptr: u32, path_len: u32, out_ptr: u32, out_cap: u32) -> i32 {
    let (Some(p), Some(out)) = (bytes(path_ptr, path_len), bytes_mut(out_ptr, out_cap)) else { return RESULT_INVALID };
    with_emu(emu, RESULT_INVALID, |e| ops::list(e, p, out))
}

#[unsafe(no_mangle)]
pub extern "C" fn wce_emu_stop(emu: u32) {
    with_emu(emu, (), |e| e.stop())
}
