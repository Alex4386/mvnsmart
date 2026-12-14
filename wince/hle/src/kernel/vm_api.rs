//! VM APIs (VirtualAlloc/Free/Protect/Query, GlobalMemoryStatus, IsBad*Ptr) and the kernel page-allocation
//! helpers (alloc_pages, free_pages, host_slice).

use super::constants::*;
use super::vm::{self, RegionKind};
use super::{cpu, mapping};
use crate::api::{ApiCall, ApiResult, ApiTable};
use crate::emu::Emu;
use crate::mem;
use wince_core::abi::*;

pub fn register(t: &mut ApiTable) {
    const D: &str = "coredll.dll";
    t.def(D, "VirtualAlloc", virtual_alloc);
    t.def(D, "VirtualFree", virtual_free);
    t.def(D, "VirtualProtect", virtual_protect);
    t.def(D, "VirtualQuery", virtual_query);
    t.def(D, "GlobalMemoryStatus", global_memory_status);
    t.def(D, "GetSystemInfo", get_system_info);
    t.def(D, "GetSystemMemoryDivision", get_system_memory_division);
    t.def(D, "SetSystemMemoryDivision", set_system_memory_division);
    t.def(D, "IsBadReadPtr", is_bad_read_ptr);
    t.def(D, "IsBadWritePtr", is_bad_write_ptr);
}

// ── kernel helpers ──

pub fn alloc_pages(emu: &mut Emu, size: u32, pte_flags: u32, contiguous: bool) -> u32 {
    let Some(size) = vm::round_up(size.max(1), PAGE) else { return 0 };
    let flags = (pte_flags | PTE_PRESENT) & PTE_FLAGS_MASK;
    let prot = vm::pte_to_prot(flags);
    let Some(base) = vm::reserve(emu, None, size, prot, RegionKind::Pages) else { return 0 };
    let n = size / PAGE;
    let first = if contiguous {
        let f = cpu::alloc_frames(emu, n);
        if f == 0 {
            let _ = vm::release(emu, base);
            return 0;
        }
        Some(f)
    } else {
        None
    };
    for i in 0..n {
        let f = match first {
            Some(f) => f + i * PAGE,
            None => vm::alloc_frame(emu),
        };
        if f == 0 {
            let _ = vm::release(emu, base);
            return 0;
        }
        cpu::set_pte(emu, base + i * PAGE, f | flags);
        let r = emu.kernel.vm.regions.get_mut(&base).expect("region");
        r.prot[i as usize] = prot;
    }
    emu.kernel.vm.regions.get_mut(&base).expect("region").host = first;
    base
}

pub fn free_pages(emu: &mut Emu, addr: u32) {
    let ok = vm::region_at(emu, addr).is_some_and(|r| r.base == addr && r.kind == RegionKind::Pages);
    if ok {
        let _ = vm::release(emu, addr);
    }
}

pub fn host_slice(emu: &mut Emu, addr: u32, len: usize) -> Option<&mut [u8]> {
    let r = vm::region_at(emu, addr)?;
    let h = r.host?;
    if addr as u64 + len as u64 > r.end() as u64 {
        return None;
    }
    let off = h + (addr - r.base);
    Some(cpu::host_bytes(emu, off, len))
}

/// Touches every page of a range like a real access would (paging in lazy pages). True if all are accessible.
pub fn probe(emu: &mut Emu, addr: u32, len: u32, write: bool) -> bool {
    if len == 0 {
        return true;
    }
    let Some(last) = addr.checked_add(len - 1) else { return false };
    let need = if write { PTE_PRESENT | PTE_WRITE } else { PTE_PRESENT };
    let mut p = addr & !(PAGE - 1);
    loop {
        if cpu::pte(emu, p) & PTE_PRESENT == 0 && !mapping::handle_fault(emu, p, write) {
            return false;
        }
        if cpu::pte(emu, p) & need != need {
            return false;
        }
        if p >= last & !(PAGE - 1) {
            return true;
        }
        p += PAGE;
    }
}

// ── APIs ──

fn fail(emu: &mut Emu, c: &ApiCall, err: u32) -> ApiResult {
    c.set_last_error(emu, err);
    ApiResult::Ret(0)
}

/// VirtualAlloc(lpAddress, dwSize, flAllocationType, flProtect)
fn virtual_alloc(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (addr, size, ty, prot) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2), c.arg(emu, 3));
    if size == 0 || vm::prot_to_pte(prot).is_none() || ty & (MEM_COMMIT | MEM_RESERVE | MEM_AUTO_COMMIT) == 0 {
        return fail(emu, c, ERROR_INVALID_PARAMETER);
    }
    let commit = ty & MEM_COMMIT != 0;
    if addr != 0 && ty & (MEM_RESERVE | MEM_AUTO_COMMIT) == 0 {
        return match vm::commit(emu, addr, size, prot) {
            Ok(()) => ApiResult::Ret(addr & !(PAGE - 1)),
            Err(e) => fail(emu, c, e),
        };
    }
    let at = (addr != 0).then_some(addr);
    let Some(base) = vm::reserve(emu, at, size, prot, RegionKind::Private) else {
        return fail(emu, c, if at.is_some() { ERROR_INVALID_ADDRESS } else { ERROR_NOT_ENOUGH_MEMORY });
    };
    if ty & MEM_AUTO_COMMIT != 0 {
        vm::set_auto_commit(emu, base, base);
    }
    if commit {
        let start = if addr != 0 { addr } else { base };
        if let Err(e) = vm::commit(emu, start, size, prot) {
            let _ = vm::release(emu, base);
            return fail(emu, c, e);
        }
    }
    ApiResult::Ret(base)
}

/// VirtualFree(lpAddress, dwSize, dwFreeType)
fn virtual_free(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (addr, size, ty) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2));
    let Some((base, end)) = vm::region_at(emu, addr).map(|r| (r.base, r.end())) else {
        return fail(emu, c, ERROR_INVALID_PARAMETER);
    };
    let r = match ty {
        MEM_RELEASE if size == 0 && addr == base => vm::release(emu, base),
        MEM_DECOMMIT => vm::decommit(emu, addr, if size == 0 { end - addr } else { size }),
        _ => Err(ERROR_INVALID_PARAMETER),
    };
    match r {
        Ok(()) => ApiResult::Ret(1),
        Err(e) => fail(emu, c, e),
    }
}

/// VirtualProtect(lpAddress, dwSize, flNewProtect, lpflOldProtect)
fn virtual_protect(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (addr, size, prot, old_ptr) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2), c.arg(emu, 3));
    let Some(flags) = vm::prot_to_pte(prot) else { return fail(emu, c, ERROR_INVALID_PARAMETER) };
    let old = if vm::region_at(emu, addr).is_some() {
        match vm::protect(emu, addr, size, prot) {
            Ok(o) => o,
            Err(e) => return fail(emu, c, e),
        }
    } else {
        // Image pages and other memory the VM does not track: change the PTE flags in place.
        let start = addr & !(PAGE - 1);
        let Some(end) = addr.checked_add(size.max(1)).and_then(|e| vm::round_up(e, PAGE)) else {
            return fail(emu, c, ERROR_INVALID_PARAMETER);
        };
        let pages: Vec<u32> = (start..end).step_by(PAGE as usize).collect();
        let ok = pages.iter().all(|&p| {
            let pte = cpu::pte(emu, p);
            pte & PTE_FRAME_MASK != 0 && pte & PTE_TRAP == 0 && !(VIEW_BASE..VIEW_END).contains(&p)
        });
        if !ok {
            return fail(emu, c, ERROR_INVALID_ADDRESS);
        }
        let old = vm::pte_to_prot(cpu::pte(emu, start));
        for p in pages {
            let pte = cpu::pte(emu, p);
            cpu::set_pte(emu, p, (pte & !(PTE_PRESENT | PTE_WRITE | PTE_EXEC)) | flags);
        }
        old
    };
    if old_ptr != 0 {
        mem::w32(emu, old_ptr, old);
    }
    ApiResult::Ret(1)
}

/// (base, alloc_base, alloc_protect, size, state, protect, type) for VirtualQuery.
fn query(emu: &Emu, addr: u32) -> [u32; 7] {
    let page = addr & !(PAGE - 1);
    if let Some(r) = vm::region_at(emu, page) {
        let i = ((page - r.base) / PAGE) as usize;
        let p = r.prot[i];
        let run = r.prot[i..].iter().take_while(|&&x| x == p).count() as u32;
        let state = if p == 0 { MEM_RESERVE } else { MEM_COMMIT };
        return [page, r.base, r.alloc_protect, run * PAGE, state, p, MEM_PRIVATE];
    }
    if let Some(v) = mapping::view_at(emu, page) {
        let prot = if v.writable { PAGE_READWRITE } else { PAGE_READONLY };
        return [page, v.base, prot, v.base + v.size - page, MEM_COMMIT, prot, MEM_MAPPED];
    }
    let pte = cpu::pte(emu, page);
    let key = |p: u32| p & (PTE_PRESENT | PTE_WRITE | PTE_EXEC) | if p == 0 { 0 } else { PTE_RESERVED };
    let k = key(pte);
    let mut end = page;
    while end < u32::MAX - PAGE
        && end - page < (256 << 20)
        && key(cpu::pte(emu, end)) == k
        && vm::region_at(emu, end).is_none()
        && mapping::view_at(emu, end).is_none()
    {
        end += PAGE;
    }
    let size = (end - page).max(PAGE);
    if pte == 0 {
        return [page, 0, 0, size, MEM_FREE, PAGE_NOACCESS, 0];
    }
    let image = (0x0001_0000..USER_VM_BASE).contains(&page) || (USER_VM_END..VIEW_BASE).contains(&page);
    let prot = vm::pte_to_prot(pte);
    [page, page, prot, size, MEM_COMMIT, prot, if image { MEM_IMAGE } else { MEM_PRIVATE }]
}

/// VirtualQuery(lpAddress, lpBuffer, dwLength) -> bytes written
fn virtual_query(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (addr, buf, len) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2));
    if len < MBI_SIZE {
        return fail(emu, c, ERROR_INVALID_PARAMETER);
    }
    let info = query(emu, addr);
    let bytes: Vec<u8> = info.iter().flat_map(|v| v.to_le_bytes()).collect();
    mem::write(emu, buf, &bytes);
    ApiResult::Ret(MBI_SIZE)
}

/// GlobalMemoryStatus(LPMEMORYSTATUS)
/// GetSystemInfo(lpSystemInfo): SYSTEM_INFO of a single-core ARM device.
fn get_system_info(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let p = c.arg(emu, 0);
    let mut b = Vec::with_capacity(36);
    b.extend(PROCESSOR_ARCHITECTURE_ARM.to_le_bytes());
    b.extend(0u16.to_le_bytes());
    for v in [PAGE, MIN_APP_ADDRESS, MAX_APP_ADDRESS, 1, 1, PROCESSOR_ARM920, ALLOC_GRANULARITY] {
        b.extend(v.to_le_bytes());
    }
    b.extend(PROCESSOR_LEVEL_ARM.to_le_bytes());
    b.extend(0u16.to_le_bytes());
    mem::write(emu, p, &b);
    ApiResult::Void
}

fn global_memory_status(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let p = c.arg(emu, 0);
    // Cached mapped-file pages are reclaimable, so they do not count as used.
    let used_frames =
        cpu::frames_in_use(emu) as u64 - (emu.kernel.maps.resident_count as u64).min(cpu::frames_in_use(emu) as u64);
    let used = (used_frames * PAGE as u64).min(TOTAL_PHYS as u64) as u32;
    let total_virtual = USER_VM_END - USER_VM_BASE;
    let avail_virtual = total_virtual - (vm::reserved_bytes(emu).min(total_virtual as u64) as u32);
    let load = (used as u64 * 100 / TOTAL_PHYS as u64) as u32;
    let vals = [MEMORYSTATUS_SIZE, load, TOTAL_PHYS, TOTAL_PHYS - used, 0, 0, total_virtual, avail_virtual];
    let bytes: Vec<u8> = vals.iter().flat_map(|v| v.to_le_bytes()).collect();
    mem::write(emu, p, &bytes);
    ApiResult::Void
}

/// GetSystemMemoryDivision(lpdwStorePages, lpdwRamPages, lpdwPageSize): the object store lives on the host, so the
/// store share is the fixed object-store size and program RAM is TOTAL_PHYS.
fn get_system_memory_division(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (store, ram, page) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2));
    if store == 0 || ram == 0 || page == 0 {
        c.set_last_error(emu, ERROR_INVALID_PARAMETER);
        return ApiResult::Ret(0);
    }
    mem::w32(emu, store, OBJECT_STORE_PAGES);
    mem::w32(emu, ram, TOTAL_PHYS / PAGE);
    mem::w32(emu, page, PAGE);
    ApiResult::Ret(1)
}

/// SetSystemMemoryDivision(dwStorePages): store and program memory are not carved from one pool here, so any
/// request is accepted as applied immediately (SYSMEM_CHANGED); program RAM stays TOTAL_PHYS.
fn set_system_memory_division(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let pages = c.arg(emu, 0);
    emu.log(crate::platform::LogLevel::Debug, "kernel", &format!("SetSystemMemoryDivision({pages} store pages): accepted"));
    ApiResult::Ret(SYSMEM_CHANGED)
}

fn is_bad_read_ptr(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (p, n) = (c.arg(emu, 0), c.arg(emu, 1));
    ApiResult::bool(!probe(emu, p, n, false))
}

fn is_bad_write_ptr(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (p, n) = (c.arg(emu, 0), c.arg(emu, 1));
    ApiResult::bool(!probe(emu, p, n, true))
}
