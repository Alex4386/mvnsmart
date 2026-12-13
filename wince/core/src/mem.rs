//! Guest address translation: the two-level software page table, the data TLBs and the code-page cache.
//!
//! The TLBs cache host page pointers. Every PTE change through `set_pte` drops the cached translations of that
//! page, so a translation is re-checked (and PTE_ACCESSED / PTE_DIRTY set again) after the HLE changes a PTE.

use crate::abi::*;
use crate::arena::Arena;

/// Entries of each direct-mapped data TLB (power of two).
const TLB_ENTRIES: usize = 256;
const TLB_MASK: u32 = TLB_ENTRIES as u32 - 1;
/// Entries of the code TLB behind the single current-code-page cache.
const CTLB_ENTRIES: usize = 64;
const CTLB_MASK: u32 = CTLB_ENTRIES as u32 - 1;
/// A tag no page-aligned address can equal.
pub const INVALID_TAG: u32 = 1;
const L1_SHIFT: u32 = 22;
const L2_ENTRIES: usize = 1 << (L1_SHIFT - PAGE_SHIFT);
const L1_ENTRIES: usize = 1 << (32 - L1_SHIFT);

/// Two-level page table: 1024 tables of 1024 PTEs, allocated on first non-zero write.
pub struct PageTable {
    l1: Vec<Option<Box<[u32; L2_ENTRIES]>>>,
}

impl PageTable {
    fn new() -> PageTable {
        PageTable { l1: (0..L1_ENTRIES).map(|_| None).collect() }
    }

    #[inline(always)]
    pub fn get(&self, addr: u32) -> u32 {
        match &self.l1[(addr >> L1_SHIFT) as usize] {
            Some(t) => t[((addr >> PAGE_SHIFT) as usize) & (L2_ENTRIES - 1)],
            None => 0,
        }
    }

    pub fn set(&mut self, addr: u32, v: u32) {
        let slot = &mut self.l1[(addr >> L1_SHIFT) as usize];
        if slot.is_none() {
            if v == 0 {
                return;
            }
            *slot = Some(Box::new([0; L2_ENTRIES]));
        }
        if let Some(t) = slot {
            t[((addr >> PAGE_SHIFT) as usize) & (L2_ENTRIES - 1)] = v;
        }
    }
}

/// Result of looking up a code page.
pub enum CodePage {
    Ok,
    Trap,
    Fault,
}

pub struct Mem {
    pub arena: Arena,
    pt: PageTable,
    rtag: [u32; TLB_ENTRIES],
    rhost: [*mut u8; TLB_ENTRIES],
    wtag: [u32; TLB_ENTRIES],
    whost: [*mut u8; TLB_ENTRIES],
    ctag: [u32; CTLB_ENTRIES],
    chost: [*const u8; CTLB_ENTRIES],
    /// Current code page (virtual page address) and its host page.
    pub code_tag: u32,
    pub code_host: *const u8,
}

impl Mem {
    pub fn new() -> Mem {
        Mem {
            arena: Arena::new(),
            pt: PageTable::new(),
            rtag: [INVALID_TAG; TLB_ENTRIES],
            rhost: [core::ptr::null_mut(); TLB_ENTRIES],
            wtag: [INVALID_TAG; TLB_ENTRIES],
            whost: [core::ptr::null_mut(); TLB_ENTRIES],
            ctag: [INVALID_TAG; CTLB_ENTRIES],
            chost: [core::ptr::null(); CTLB_ENTRIES],
            code_tag: INVALID_TAG,
            code_host: core::ptr::null(),
        }
    }

    #[inline(always)]
    pub fn pte(&self, addr: u32) -> u32 {
        self.pt.get(addr)
    }

    pub fn set_pte(&mut self, addr: u32, v: u32) {
        self.pt.set(addr, v);
        self.invalidate_page(addr);
    }

    /// Drops every cached translation of the page containing addr.
    pub fn invalidate_page(&mut self, addr: u32) {
        let vp = addr & !PAGE_MASK;
        let i = ((addr >> PAGE_SHIFT) & TLB_MASK) as usize;
        if self.rtag[i] == vp {
            self.rtag[i] = INVALID_TAG;
        }
        if self.wtag[i] == vp {
            self.wtag[i] = INVALID_TAG;
        }
        let c = ((addr >> PAGE_SHIFT) & CTLB_MASK) as usize;
        if self.ctag[c] == vp {
            self.ctag[c] = INVALID_TAG;
        }
        if self.code_tag == vp {
            self.code_tag = INVALID_TAG;
        }
    }

    /// Drops the cached translations of every page that overlaps [addr, addr + len).
    pub fn invalidate(&mut self, addr: u32, len: u32) {
        if len == 0 {
            return;
        }
        let first = addr >> PAGE_SHIFT;
        let pages = ((addr as u64 + len as u64 - 1) >> PAGE_SHIFT) - first as u64 + 1;
        if pages >= TLB_ENTRIES as u64 {
            self.flush();
            return;
        }
        for k in 0..pages as u32 {
            self.invalidate_page(first.wrapping_add(k) << PAGE_SHIFT);
        }
    }

    /// Forgets every cached translation.
    pub fn flush(&mut self) {
        self.rtag = [INVALID_TAG; TLB_ENTRIES];
        self.wtag = [INVALID_TAG; TLB_ENTRIES];
        self.ctag = [INVALID_TAG; CTLB_ENTRIES];
        self.code_tag = INVALID_TAG;
    }

    /// Host page for a PTE that has PTE_PRESENT, or None if its frame offset is not backed by the arena.
    #[inline(always)]
    fn frame_host(&self, pte: u32) -> Option<*mut u8> {
        self.arena.host(pte & PTE_FRAME_MASK)
    }

    /// True if a read (or write) of addr would translate. Changes nothing.
    pub fn probe(&self, addr: u32, write: bool) -> bool {
        let need = if write { PTE_PRESENT | PTE_WRITE } else { PTE_PRESENT };
        let pte = self.pt.get(addr);
        pte & need == need && self.frame_host(pte).is_some()
    }

    /// Host pointer for a guest read of addr, or None if the page is not present.
    #[inline(always)]
    pub fn rptr(&mut self, addr: u32) -> Option<*mut u8> {
        let i = ((addr >> PAGE_SHIFT) & TLB_MASK) as usize;
        if self.rtag[i] == addr & !PAGE_MASK {
            // SAFETY: rhost[i] is the host base of a whole valid page.
            return Some(unsafe { self.rhost[i].add((addr & PAGE_MASK) as usize) });
        }
        self.rfill(addr)
    }

    #[cold]
    #[inline(never)]
    fn rfill(&mut self, addr: u32) -> Option<*mut u8> {
        let pte = self.pt.get(addr);
        if pte & PTE_PRESENT == 0 {
            return None;
        }
        let host = self.frame_host(pte)?;
        if pte & PTE_ACCESSED == 0 {
            self.pt.set(addr, pte | PTE_ACCESSED);
        }
        let i = ((addr >> PAGE_SHIFT) & TLB_MASK) as usize;
        self.rtag[i] = addr & !PAGE_MASK;
        self.rhost[i] = host;
        // SAFETY: host is the base of a valid page.
        Some(unsafe { host.add((addr & PAGE_MASK) as usize) })
    }

    /// Host pointer for a guest write of addr, or None if the page is not present or not writable.
    #[inline(always)]
    pub fn wptr(&mut self, addr: u32) -> Option<*mut u8> {
        let i = ((addr >> PAGE_SHIFT) & TLB_MASK) as usize;
        if self.wtag[i] == addr & !PAGE_MASK {
            // SAFETY: whost[i] is the host base of a whole valid page.
            return Some(unsafe { self.whost[i].add((addr & PAGE_MASK) as usize) });
        }
        self.wfill(addr)
    }

    #[cold]
    #[inline(never)]
    fn wfill(&mut self, addr: u32) -> Option<*mut u8> {
        let pte = self.pt.get(addr);
        if pte & (PTE_PRESENT | PTE_WRITE) != (PTE_PRESENT | PTE_WRITE) {
            return None;
        }
        let host = self.frame_host(pte)?;
        if pte & (PTE_ACCESSED | PTE_DIRTY) != (PTE_ACCESSED | PTE_DIRTY) {
            self.pt.set(addr, pte | PTE_ACCESSED | PTE_DIRTY);
        }
        let i = ((addr >> PAGE_SHIFT) & TLB_MASK) as usize;
        self.wtag[i] = addr & !PAGE_MASK;
        self.whost[i] = host;
        // A write translation implies a read translation of the same page.
        self.rtag[i] = addr & !PAGE_MASK;
        self.rhost[i] = host;
        // SAFETY: host is the base of a valid page.
        Some(unsafe { host.add((addr & PAGE_MASK) as usize) })
    }

    /// Makes the page containing pc the current code page. Trap pages are never cached, so every fetch from one
    /// comes back here.
    #[cold]
    #[inline(never)]
    pub fn code_fill(&mut self, pc: u32) -> CodePage {
        let vp = pc & !PAGE_MASK;
        let c = ((pc >> PAGE_SHIFT) & CTLB_MASK) as usize;
        if self.ctag[c] == vp {
            self.code_tag = vp;
            self.code_host = self.chost[c];
            return CodePage::Ok;
        }
        let pte = self.pt.get(pc);
        if pte & PTE_TRAP != 0 {
            return CodePage::Trap;
        }
        if pte & PTE_PRESENT == 0 {
            return CodePage::Fault;
        }
        let Some(host) = self.frame_host(pte) else {
            return CodePage::Fault;
        };
        if pte & PTE_ACCESSED == 0 {
            self.pt.set(pc, pte | PTE_ACCESSED);
        }
        self.ctag[c] = vp;
        self.chost[c] = host;
        self.code_tag = vp;
        self.code_host = host;
        CodePage::Ok
    }
}

impl Default for Mem {
    fn default() -> Self {
        Mem::new()
    }
}
