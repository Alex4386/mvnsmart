//! Heaps on top of `HeapCore` and the VM: the process heap (LocalAlloc, malloc, kernel::heap_*), HeapCreate heaps,
//! and the Local* / Heap* APIs. A heap handle is the base address of its first segment.

use super::constants::*;
use super::heap::{HeapCore, block_size};
use super::vm::{self, RegionKind};
use crate::api::{ApiCall, ApiResult, ApiTable};
use crate::emu::Emu;
use crate::platform::LogLevel;
use std::collections::BTreeMap;

#[derive(Default)]
pub struct Heaps {
    pub process: u32,
    pub heaps: BTreeMap<u32, HeapCore>,
    pub invalid_frees: u32,
}

fn new_segment(emu: &mut Emu, size: u32) -> Option<u32> {
    let base = vm::reserve(emu, None, size, PAGE_READWRITE, RegionKind::Heap)?;
    vm::set_auto_commit(emu, base, base);
    Some(base)
}

pub fn create_heap(emu: &mut Emu) -> u32 {
    let Some(base) = new_segment(emu, HEAP_SEGMENT_SIZE) else { return 0 };
    let mut core = HeapCore::default();
    core.add_segment(base, HEAP_SEGMENT_SIZE);
    emu.kernel.heaps.heaps.insert(base, core);
    base
}

pub fn process_heap(emu: &mut Emu) -> u32 {
    if emu.kernel.heaps.process == 0 {
        emu.kernel.heaps.process = create_heap(emu);
    }
    emu.kernel.heaps.process
}

fn log_invalid(emu: &mut Emu, what: &str, heap: u32, ptr: u32) {
    emu.kernel.heaps.invalid_frees += 1;
    if emu.kernel.heaps.invalid_frees <= 64 {
        emu.log(LogLevel::Warn, "heap", &format!("{what}: 0x{ptr:08x} is not a live block of heap 0x{heap:08x}"));
    }
}

pub fn alloc(emu: &mut Emu, heap: u32, size: u32, zero: bool) -> u32 {
    let Some(block) = block_size(size) else { return 0 };
    if !emu.kernel.heaps.heaps.contains_key(&heap) {
        return 0;
    }
    let mut p = if block >= HEAP_LARGE_BLOCK {
        None
    } else {
        emu.kernel.heaps.heaps.get_mut(&heap).and_then(|h| h.alloc(size))
    };
    if p.is_none() {
        let seg =
            if block >= HEAP_LARGE_BLOCK { vm::round_up(block, ALLOC_GRANULARITY) } else { Some(HEAP_SEGMENT_SIZE) };
        let Some(seg) = seg else { return 0 };
        let Some(base) = new_segment(emu, seg) else { return 0 };
        let h = emu.kernel.heaps.heaps.get_mut(&heap).expect("heap");
        h.add_segment(base, seg);
        p = h.alloc(size);
    }
    let Some(p) = p else { return 0 };
    if zero {
        vm::zero_range(emu, p, size);
    }
    p
}

fn release_empty(emu: &mut Emu, heap: u32) {
    let empty = emu.kernel.heaps.heaps.get_mut(&heap).map(|h| h.take_empty_segments()).unwrap_or_default();
    for (b, _) in empty {
        let _ = vm::release(emu, b);
    }
}

/// Freed memory reads as zero again, like the fresh pages a heap starts with. The contents of a new block are
/// undefined, but programs that leave a field uninitialized were tested on devices where it happened to be zero;
/// another object's leftovers there turn the latent bug into a crash (a stale count and pointer, for example).
pub fn free(emu: &mut Emu, heap: u32, ptr: u32) -> bool {
    match emu.kernel.heaps.heaps.get_mut(&heap).and_then(|h| h.free(ptr)) {
        Some(block) => {
            vm::zero_range(emu, ptr, block);
            release_empty(emu, heap);
            true
        }
        None => {
            log_invalid(emu, "free", heap, ptr);
            false
        }
    }
}

pub fn size(emu: &Emu, heap: u32, ptr: u32) -> Option<u32> {
    emu.kernel.heaps.heaps.get(&heap)?.size(ptr)
}

pub fn realloc(emu: &mut Emu, heap: u32, ptr: u32, size: u32, may_move: bool, zero: bool) -> u32 {
    let Some(old) = self::size(emu, heap, ptr) else {
        log_invalid(emu, "realloc", heap, ptr);
        return 0;
    };
    let in_place = emu.kernel.heaps.heaps.get_mut(&heap).is_some_and(|h| h.resize_in_place(ptr, size));
    if in_place {
        if zero && size > old {
            vm::zero_range(emu, ptr + old, size - old);
        }
        if size < old {
            // The tail goes back to the free list: keep free memory zero (see `free`).
            vm::zero_range(emu, ptr + size, old - size);
        }
        return ptr;
    }
    if !may_move {
        return 0;
    }
    let np = alloc(emu, heap, size, false);
    if np == 0 {
        return 0;
    }
    crate::mem::copy(emu, np, ptr, old.min(size) as usize);
    if zero && size > old {
        vm::zero_range(emu, np + old, size - old);
    }
    free(emu, heap, ptr);
    np
}

/// The heap owning a block (process heap first).
pub fn heap_of(emu: &Emu, ptr: u32) -> Option<u32> {
    let p = emu.kernel.heaps.process;
    if emu.kernel.heaps.heaps.get(&p).is_some_and(|h| h.contains_block(ptr)) {
        return Some(p);
    }
    emu.kernel.heaps.heaps.iter().find(|(_, h)| h.contains_block(ptr)).map(|(&b, _)| b)
}

pub fn destroy(emu: &mut Emu, heap: u32) -> bool {
    if heap == emu.kernel.heaps.process {
        return false;
    }
    let Some(h) = emu.kernel.heaps.heaps.remove(&heap) else { return false };
    for (b, _) in h.segments() {
        let _ = vm::release(emu, b);
    }
    true
}

// ── APIs ──

pub fn register(t: &mut ApiTable) {
    const D: &str = "coredll.dll";
    t.def(D, "LocalAlloc", local_alloc);
    t.def(D, "LocalFree", local_free);
    t.def(D, "LocalReAlloc", local_realloc);
    t.def(D, "LocalSize", local_size);
    t.def(D, "HeapCreate", heap_create);
    t.def(D, "HeapDestroy", heap_destroy);
    t.def(D, "HeapAlloc", heap_alloc_api);
    t.def(D, "HeapReAlloc", heap_realloc_api);
    t.def(D, "HeapFree", heap_free_api);
    t.def(D, "HeapSize", heap_size_api);
    t.def(D, "GetProcessHeap", get_process_heap);
}

fn oom(emu: &mut Emu, c: &ApiCall) -> ApiResult {
    c.set_last_error(emu, ERROR_NOT_ENOUGH_MEMORY);
    ApiResult::Ret(0)
}

fn local_alloc(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (flags, bytes) = (c.arg(emu, 0), c.arg(emu, 1));
    let h = process_heap(emu);
    match alloc(emu, h, bytes, flags & LMEM_ZEROINIT != 0) {
        0 => oom(emu, c),
        p => ApiResult::Ret(p),
    }
}

fn local_free(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let p = c.arg(emu, 0);
    if p == 0 {
        return ApiResult::Ret(0);
    }
    let h = heap_of(emu, p).unwrap_or(emu.kernel.heaps.process);
    if free(emu, h, p) {
        ApiResult::Ret(0)
    } else {
        c.set_last_error(emu, ERROR_INVALID_HANDLE);
        ApiResult::Ret(p)
    }
}

fn local_realloc(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (p, bytes, flags) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2));
    let Some(h) = heap_of(emu, p) else {
        log_invalid(emu, "LocalReAlloc", 0, p);
        c.set_last_error(emu, ERROR_INVALID_HANDLE);
        return ApiResult::Ret(0);
    };
    if flags & LMEM_MODIFY != 0 {
        return ApiResult::Ret(p);
    }
    match realloc(emu, h, p, bytes, flags & LMEM_MOVEABLE != 0, flags & LMEM_ZEROINIT != 0) {
        0 => oom(emu, c),
        np => ApiResult::Ret(np),
    }
}

fn local_size(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let p = c.arg(emu, 0);
    match heap_of(emu, p).and_then(|h| size(emu, h, p)) {
        Some(s) => ApiResult::Ret(s),
        None => {
            c.set_last_error(emu, ERROR_INVALID_HANDLE);
            ApiResult::Ret(0)
        }
    }
}

fn heap_create(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    match create_heap(emu) {
        0 => oom(emu, c),
        h => ApiResult::Ret(h),
    }
}

fn heap_destroy(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let h = c.arg(emu, 0);
    let ok = destroy(emu, h);
    if !ok {
        c.set_last_error(emu, ERROR_INVALID_HANDLE);
    }
    ApiResult::bool(ok)
}

fn heap_alloc_api(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, flags, bytes) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2));
    if !emu.kernel.heaps.heaps.contains_key(&h) {
        c.set_last_error(emu, ERROR_INVALID_HANDLE);
        return ApiResult::Ret(0);
    }
    match alloc(emu, h, bytes, flags & HEAP_ZERO_MEMORY != 0) {
        0 => oom(emu, c),
        p => ApiResult::Ret(p),
    }
}

fn heap_realloc_api(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, flags, p, bytes) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2), c.arg(emu, 3));
    if size(emu, h, p).is_none() {
        log_invalid(emu, "HeapReAlloc", h, p);
        c.set_last_error(emu, ERROR_INVALID_PARAMETER);
        return ApiResult::Ret(0);
    }
    let may_move = flags & HEAP_REALLOC_IN_PLACE_ONLY == 0;
    match realloc(emu, h, p, bytes, may_move, flags & HEAP_ZERO_MEMORY != 0) {
        0 => oom(emu, c),
        np => ApiResult::Ret(np),
    }
}

fn heap_free_api(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, p) = (c.arg(emu, 0), c.arg(emu, 2));
    if p == 0 {
        return ApiResult::Ret(1);
    }
    let ok = free(emu, h, p);
    if !ok {
        c.set_last_error(emu, ERROR_INVALID_PARAMETER);
    }
    ApiResult::bool(ok)
}

fn heap_size_api(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, p) = (c.arg(emu, 0), c.arg(emu, 2));
    ApiResult::Ret(size(emu, h, p).unwrap_or(u32::MAX))
}

fn get_process_heap(emu: &mut Emu, _c: &mut ApiCall) -> ApiResult {
    ApiResult::Ret(process_heap(emu))
}
