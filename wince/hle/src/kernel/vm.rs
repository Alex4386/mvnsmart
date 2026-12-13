//! Virtual memory regions in 0x00200000-0x0FFFFFFF: reserve / commit / decommit / release / protect, demand-commit
//! regions (thread stacks, heap segments, MEM_AUTO_COMMIT) and guard pages.
//!
//! PTEs: a reserved page is `PTE_RESERVED` (non-present). A committed page holds its frame; it is present unless its
//! protection is PAGE_NOACCESS or PAGE_GUARD. The per-page protection is tracked here (0 = reserved).

use super::constants::*;
use super::cpu;
use crate::emu::Emu;
use std::collections::BTreeMap;
use wince_core::abi::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegionKind {
    /// VirtualAlloc.
    Private,
    /// A thread stack; the lowest page is a never-committed guard.
    Stack,
    /// A heap segment.
    Heap,
    /// kernel::alloc_pages.
    Pages,
}

pub struct Region {
    pub base: u32,
    pub size: u32,
    pub alloc_protect: u32,
    pub kind: RegionKind,
    /// Reserved pages at or above this address are committed (with `alloc_protect`) on first touch.
    pub auto_commit_from: Option<u32>,
    /// Per page: 0 = reserved, else the PAGE_* protection of the committed page.
    pub prot: Vec<u32>,
    /// Host offset of the first frame when the frames are contiguous.
    pub host: Option<u32>,
}

impl Region {
    pub fn end(&self) -> u32 {
        self.base + self.size
    }
    fn idx(&self, addr: u32) -> usize {
        ((addr - self.base) / PAGE) as usize
    }
}

#[derive(Default)]
pub struct Vm {
    pub regions: BTreeMap<u32, Region>,
}

/// PAGE_* protection to PTE flags. None if the value is not a valid protection.
pub fn prot_to_pte(prot: u32) -> Option<u32> {
    let base = match prot & 0xFF {
        PAGE_NOACCESS => 0,
        PAGE_READONLY => PTE_PRESENT,
        PAGE_READWRITE | PAGE_WRITECOPY => PTE_PRESENT | PTE_WRITE,
        PAGE_EXECUTE | PAGE_EXECUTE_READ => PTE_PRESENT | PTE_EXEC,
        PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY => PTE_PRESENT | PTE_WRITE | PTE_EXEC,
        _ => return None,
    };
    if prot & !(0xFF | PAGE_GUARD | PAGE_NOCACHE | PAGE_PHYSICAL) != 0 {
        return None;
    }
    Some(if prot & PAGE_GUARD != 0 { base & !PTE_PRESENT } else { base })
}

/// PTE flags (PRESENT/WRITE/EXEC) back to a PAGE_* value (for pages the VM does not track).
pub fn pte_to_prot(pte: u32) -> u32 {
    match (pte & PTE_PRESENT != 0, pte & PTE_WRITE != 0, pte & PTE_EXEC != 0) {
        (false, _, _) => PAGE_NOACCESS,
        (true, false, false) => PAGE_READONLY,
        (true, true, false) => PAGE_READWRITE,
        (true, false, true) => PAGE_EXECUTE_READ,
        (true, true, true) => PAGE_EXECUTE_READWRITE,
    }
}

pub fn round_up(v: u32, a: u32) -> Option<u32> {
    v.checked_add(a - 1).map(|x| x & !(a - 1))
}

/// A frame for a page, reclaiming clean mapped-file pages if the allocator is dry. 0 if none.
pub fn alloc_frame(emu: &mut Emu) -> u32 {
    let f = cpu::alloc_frame(emu);
    if f != 0 {
        return f;
    }
    super::mapping::reclaim(emu, RECLAIM_BATCH);
    cpu::alloc_frame(emu)
}

pub fn region_at(emu: &Emu, addr: u32) -> Option<&Region> {
    let (_, r) = emu.kernel.vm.regions.range(..=addr).next_back()?;
    (addr < r.end()).then_some(r)
}

fn region_base_at(emu: &Emu, addr: u32) -> Option<u32> {
    region_at(emu, addr).map(|r| r.base)
}

/// True if [start, start+size) touches no region and no used PTE.
fn range_free(emu: &Emu, start: u32, size: u32) -> Result<(), u32> {
    let end = start as u64 + size as u64;
    if let Some((_, r)) = emu.kernel.vm.regions.range(..end.min(u32::MAX as u64) as u32).next_back()
        && r.end() > start
    {
        return Err(r.end());
    }
    let mut p = start;
    while (p as u64) < end {
        if cpu::pte(emu, p) != 0 {
            return Err(p + PAGE);
        }
        p += PAGE;
    }
    Ok(())
}

/// First free, `align`-aligned range of `size` bytes in [lo, hi).
pub fn find_free(emu: &Emu, size: u32, lo: u32, hi: u32, align: u32) -> Option<u32> {
    let mut start = round_up(lo, align)?;
    loop {
        if start as u64 + size as u64 > hi as u64 {
            return None;
        }
        match range_free(emu, start, size) {
            Ok(()) => return Some(start),
            Err(next) => start = round_up(next, align)?,
        }
    }
}

/// Reserves a region. `at` = Some(address) reserves exactly there (rounded down to 64 KiB). Returns the base.
pub fn reserve(emu: &mut Emu, at: Option<u32>, size: u32, alloc_protect: u32, kind: RegionKind) -> Option<u32> {
    if size == 0 {
        return None;
    }
    let (base, size) = match at {
        Some(a) => {
            let base = a & !(ALLOC_GRANULARITY - 1);
            let end = round_up(a.checked_add(size)?, PAGE)?;
            if base < USER_VM_BASE || end > USER_VM_END {
                return None;
            }
            range_free(emu, base, end - base).ok()?;
            (base, end - base)
        }
        None => {
            let size = round_up(size, PAGE)?;
            (find_free(emu, size, USER_VM_BASE, USER_VM_END, ALLOC_GRANULARITY)?, size)
        }
    };
    let mut p = base;
    while p < base + size {
        cpu::set_pte(emu, p, PTE_RESERVED);
        p += PAGE;
    }
    let pages = (size / PAGE) as usize;
    let r = Region { base, size, alloc_protect, kind, auto_commit_from: None, prot: vec![0; pages], host: None };
    emu.kernel.vm.regions.insert(base, r);
    Some(base)
}

/// Marks [from, end) of a region as committed on first touch.
pub fn set_auto_commit(emu: &mut Emu, base: u32, from: u32) {
    if let Some(r) = emu.kernel.vm.regions.get_mut(&base) {
        r.auto_commit_from = Some(from);
    }
}

/// Commits (or re-protects) the pages of [addr, addr+size) which must lie inside one region.
pub fn commit(emu: &mut Emu, addr: u32, size: u32, prot: u32) -> Result<(), u32> {
    let flags = prot_to_pte(prot).ok_or(ERROR_INVALID_PARAMETER)?;
    let base = region_base_at(emu, addr).ok_or(ERROR_INVALID_ADDRESS)?;
    let start = addr & !(PAGE - 1);
    let end =
        round_up(addr.checked_add(size.max(1)).ok_or(ERROR_INVALID_PARAMETER)?, PAGE).ok_or(ERROR_INVALID_PARAMETER)?;
    if end > emu.kernel.vm.regions[&base].end() {
        return Err(ERROR_INVALID_ADDRESS);
    }
    let mut p = start;
    while p < end {
        let (i, old) = {
            let r = &emu.kernel.vm.regions[&base];
            (r.idx(p), r.prot[r.idx(p)])
        };
        let frame = if old == 0 {
            let f = alloc_frame(emu);
            if f == 0 {
                return Err(ERROR_NOT_ENOUGH_MEMORY);
            }
            f
        } else {
            cpu::pte(emu, p) & PTE_FRAME_MASK
        };
        let keep = cpu::pte(emu, p) & (PTE_DIRTY | PTE_ACCESSED);
        cpu::set_pte(emu, p, frame | flags | keep);
        emu.kernel.vm.regions.get_mut(&base).expect("region").prot[i] = prot;
        p += PAGE;
    }
    Ok(())
}

/// Decommits [addr, addr+size) inside one region (frames are freed; pages stay reserved).
pub fn decommit(emu: &mut Emu, addr: u32, size: u32) -> Result<(), u32> {
    let base = region_base_at(emu, addr).ok_or(ERROR_INVALID_ADDRESS)?;
    let start = addr & !(PAGE - 1);
    let end =
        round_up(addr.checked_add(size.max(1)).ok_or(ERROR_INVALID_PARAMETER)?, PAGE).ok_or(ERROR_INVALID_PARAMETER)?;
    if end > emu.kernel.vm.regions[&base].end() || emu.kernel.vm.regions[&base].host.is_some() {
        return Err(ERROR_INVALID_PARAMETER);
    }
    let mut p = start;
    while p < end {
        let i = emu.kernel.vm.regions[&base].idx(p);
        if emu.kernel.vm.regions[&base].prot[i] != 0 {
            let f = cpu::pte(emu, p) & PTE_FRAME_MASK;
            cpu::free_frame(emu, f);
            emu.kernel.vm.regions.get_mut(&base).expect("region").prot[i] = 0;
        }
        cpu::set_pte(emu, p, PTE_RESERVED);
        p += PAGE;
    }
    Ok(())
}

/// Releases a whole region (base must be its base address).
pub fn release(emu: &mut Emu, base: u32) -> Result<(), u32> {
    let r = emu.kernel.vm.regions.remove(&base).ok_or(ERROR_INVALID_PARAMETER)?;
    for (i, &prot) in r.prot.iter().enumerate() {
        let p = r.base + i as u32 * PAGE;
        if prot != 0 {
            let f = cpu::pte(emu, p) & PTE_FRAME_MASK;
            cpu::free_frame(emu, f);
        }
        cpu::set_pte(emu, p, 0);
    }
    Ok(())
}

/// Changes the protection of committed pages; returns the old protection of the first page.
pub fn protect(emu: &mut Emu, addr: u32, size: u32, prot: u32) -> Result<u32, u32> {
    let flags = prot_to_pte(prot).ok_or(ERROR_INVALID_PARAMETER)?;
    let base = region_base_at(emu, addr).ok_or(ERROR_INVALID_ADDRESS)?;
    let start = addr & !(PAGE - 1);
    let end =
        round_up(addr.checked_add(size.max(1)).ok_or(ERROR_INVALID_PARAMETER)?, PAGE).ok_or(ERROR_INVALID_PARAMETER)?;
    let r = &emu.kernel.vm.regions[&base];
    if end > r.end() || (start..end).step_by(PAGE as usize).any(|p| r.prot[r.idx(p)] == 0) {
        return Err(ERROR_INVALID_ADDRESS);
    }
    let old = r.prot[r.idx(start)];
    let mut p = start;
    while p < end {
        let pte = cpu::pte(emu, p);
        cpu::set_pte(emu, p, (pte & (PTE_FRAME_MASK | PTE_DIRTY | PTE_ACCESSED)) | flags);
        let r = emu.kernel.vm.regions.get_mut(&base).expect("region");
        let i = r.idx(p);
        r.prot[i] = prot;
        p += PAGE;
    }
    Ok(old)
}

/// Fault on a page of a VM region: commits demand pages and fires one-shot guard pages.
pub fn fault(emu: &mut Emu, addr: u32) -> bool {
    let Some(r) = region_at(emu, addr) else { return false };
    let (base, i) = (r.base, r.idx(addr));
    let prot = r.prot[i];
    let page = addr & !(PAGE - 1);
    if prot != 0 {
        if prot & PAGE_GUARD == 0 {
            return false;
        }
        let np = prot & !PAGE_GUARD;
        let flags = prot_to_pte(np).unwrap_or(0);
        let pte = cpu::pte(emu, page);
        cpu::set_pte(emu, page, (pte & PTE_FRAME_MASK) | flags);
        emu.kernel.vm.regions.get_mut(&base).expect("region").prot[i] = np;
        return flags & PTE_PRESENT != 0;
    }
    match r.auto_commit_from {
        Some(from) if page >= from => {
            let ap = r.alloc_protect;
            commit(emu, page, PAGE, ap).is_ok() && cpu::pte(emu, page) & PTE_PRESENT != 0
        }
        _ => false,
    }
}

/// Zeroes [addr, addr+len), skipping reserved demand-commit pages (they will be zero when first touched).
pub fn zero_range(emu: &mut Emu, addr: u32, len: u32) {
    let end = addr as u64 + len as u64;
    let mut a = addr as u64;
    while a < end {
        let next = ((a | (PAGE as u64 - 1)) + 1).min(end);
        let pte = cpu::pte(emu, a as u32);
        let lazy = pte & PTE_RESERVED != 0
            && region_at(emu, a as u32).is_some_and(|r| r.auto_commit_from.is_some_and(|f| a as u32 >= f));
        if !lazy {
            crate::mem::fill(emu, a as u32, (next - a) as usize, 0);
        }
        a = next;
    }
}

pub fn reserved_bytes(emu: &Emu) -> u64 {
    emu.kernel.vm.regions.values().map(|r| r.size as u64).sum()
}
