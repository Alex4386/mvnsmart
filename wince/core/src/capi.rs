//! Platform-independent C API over `Core` (see include/wince_core.h). Handle based: `WceCore*` is an opaque pointer
//! from `wce_core_new`. Every function accepts a null handle and then does nothing / returns 0.
//! On wasm32 the same functions are the module's exports and pointers are offsets into its linear memory.
//!
//! # Safety
//! For every `unsafe` function here: the handle is null or a live pointer from `wce_core_new` that is not used from
//! two threads at once, and every non-null output pointer points at writable memory of the right type.
#![allow(clippy::missing_safety_doc)]

use crate::abi::{ABI_VERSION, EXIT_BUDGET};
use crate::cpu::Core;

/// Opaque handle type for C (`typedef struct WceCore WceCore;`).
pub type WceCore = Core;

#[inline]
unsafe fn handle<'a>(c: *mut WceCore) -> Option<&'a mut Core> {
    // SAFETY: see the module docs.
    unsafe { c.as_mut() }
}

#[unsafe(no_mangle)]
pub extern "C" fn wce_core_abi_version() -> u32 {
    ABI_VERSION
}

/// Creates a core: all registers 0, CPSR = user mode, ARM state, no pages mapped.
#[unsafe(no_mangle)]
pub extern "C" fn wce_core_new() -> *mut WceCore {
    Box::into_raw(Box::new(Core::new()))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wce_core_free(c: *mut WceCore) {
    if !c.is_null() {
        // SAFETY: c came from Box::into_raw in wce_core_new and is freed once.
        drop(unsafe { Box::from_raw(c) });
    }
}

/// Register i (0..15); 0 for i > 15.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wce_core_reg(c: *mut WceCore, i: u32) -> u32 {
    match unsafe { handle(c) } {
        Some(c) if i < 16 => c.reg(i as usize),
        _ => 0,
    }
}

/// Sets register i (0..15); ignored for i > 15.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wce_core_set_reg(c: *mut WceCore, i: u32, v: u32) {
    if let Some(c) = unsafe { handle(c) }
        && i < 16
    {
        c.set_reg(i as usize, v);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wce_core_cpsr(c: *mut WceCore) -> u32 {
    unsafe { handle(c) }.map_or(0, |c| c.cpsr())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wce_core_set_cpsr(c: *mut WceCore, v: u32) {
    if let Some(c) = unsafe { handle(c) } {
        c.set_cpsr(v);
    }
}

/// Runs up to max instructions; returns WCE_EXIT_*. A null handle returns WCE_EXIT_BUDGET.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wce_core_run(c: *mut WceCore, max: u32) -> u32 {
    unsafe { handle(c) }.map_or(EXIT_BUDGET, |c| c.run(max))
}

/// Writes the arguments of the last exit. Either output pointer may be null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wce_core_exit_args(c: *mut WceCore, a0: *mut u32, a1: *mut u32) {
    let (x, y) = unsafe { handle(c) }.map_or((0, 0), |c| c.exit_args());
    // SAFETY: see the module docs.
    unsafe {
        if let Some(p) = a0.as_mut() {
            *p = x;
        }
        if let Some(p) = a1.as_mut() {
            *p = y;
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wce_core_insn_count(c: *mut WceCore) -> u64 {
    unsafe { handle(c) }.map_or(0, |c| c.insn_count())
}

/// WCE_BREAKPOINT_NONE (0xFFFFFFFF) disables the breakpoint.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wce_core_set_breakpoint(c: *mut WceCore, addr: u32) {
    if let Some(c) = unsafe { handle(c) } {
        c.set_breakpoint(addr);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wce_core_pte(c: *mut WceCore, addr: u32) -> u32 {
    unsafe { handle(c) }.map_or(0, |c| c.pte(addr))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wce_core_set_pte(c: *mut WceCore, addr: u32, v: u32) {
    if let Some(c) = unsafe { handle(c) } {
        c.set_pte(addr, v);
    }
}

/// One zeroed frame; returns its host offset or 0.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wce_core_alloc_frame(c: *mut WceCore) -> u32 {
    unsafe { handle(c) }.map_or(0, |c| c.alloc_frame())
}

/// n zeroed frames, contiguous in host memory; returns the host offset of the first or 0.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wce_core_alloc_frames(c: *mut WceCore, n: u32) -> u32 {
    unsafe { handle(c) }.map_or(0, |c| c.alloc_frames(n))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wce_core_free_frame(c: *mut WceCore, off: u32) {
    if let Some(c) = unsafe { handle(c) } {
        c.free_frame(off);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wce_core_frames_in_use(c: *mut WceCore) -> u32 {
    unsafe { handle(c) }.map_or(0, |c| c.frames_in_use())
}

/// Host pointer of a host offset, or null. The pointer stays valid until wce_core_free; it covers the frames of the
/// allocation the offset belongs to.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wce_core_host_ptr(c: *mut WceCore, off: u32) -> *mut u8 {
    unsafe { handle(c) }.map_or(core::ptr::null_mut(), |c| c.host_ptr(off))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wce_core_invalidate(c: *mut WceCore, addr: u32, len: u32) {
    if let Some(c) = unsafe { handle(c) } {
        c.invalidate(addr, len);
    }
}
