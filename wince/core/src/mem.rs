//! Host memory arena, frame allocator, page table access and the software TLBs.
//!
//! "Host offsets" are byte offsets into WASM linear memory. On wasm32 they are real addresses. On native targets
//! (cargo test) a fixed-size Vec plays the role of linear memory and host offsets index into it, so the same code runs
//! on both.

use crate::abi::*;

/// Number of entries in each direct-mapped data TLB (power of two).
pub const TLB_ENTRIES: usize = 256;
const TLB_MASK: u32 = TLB_ENTRIES as u32 - 1;
/// A tag no page-aligned address can equal.
pub const INVALID_TAG: u32 = 1;
const PT_BYTES: u64 = (PAGE_COUNT as u64) * 4;
/// Memory is grown in steps of at least this many bytes to amortise memory_grow calls.
const GROW_CHUNK: u64 = 1 << 20;
#[cfg(target_arch = "wasm32")]
const WASM_PAGE: u64 = 65536;
/// Size of the emulated linear memory on native targets.
#[cfg(not(target_arch = "wasm32"))]
pub const HOST_ARENA_BYTES: usize = 64 << 20;

pub struct Mem {
    base: *mut u8,
    #[cfg(not(target_arch = "wasm32"))]
    _arena: Vec<u8>,
    /// Bump allocator: [brk, limit) is owned by us and untouched.
    brk: u64,
    limit: u64,
    free_head: u32,
    in_use: u32,
    pub state_off: u32,
    pub pt_off: u32,
    pt: *mut u32,
    state: *mut u32,
    rtag: [u32; TLB_ENTRIES],
    rhost: [*mut u8; TLB_ENTRIES],
    wtag: [u32; TLB_ENTRIES],
    whost: [*mut u8; TLB_ENTRIES],
    pub code_tag: u32,
    pub code_host: *const u8,
}

/// Result of looking up a code page.
pub enum CodePage {
    Ok,
    Trap,
    Fault,
}

impl Mem {
    /// Creates the arena and allocates the state block and the page table inside it.
    pub fn new() -> Mem {
        #[cfg(not(target_arch = "wasm32"))]
        let mut arena = vec![0u8; HOST_ARENA_BYTES];
        #[cfg(not(target_arch = "wasm32"))]
        let (base, brk, limit) = (arena.as_mut_ptr(), PAGE_SIZE as u64, HOST_ARENA_BYTES as u64);
        #[cfg(target_arch = "wasm32")]
        let (base, brk, limit) = {
            let end = (core::arch::wasm32::memory_size(0) as u64) * WASM_PAGE;
            (core::ptr::null_mut::<u8>(), end, end)
        };
        let mut m = Mem {
            base,
            #[cfg(not(target_arch = "wasm32"))]
            _arena: arena,
            brk,
            limit,
            free_head: 0,
            in_use: 0,
            state_off: 0,
            pt_off: 0,
            pt: core::ptr::null_mut(),
            state: core::ptr::null_mut(),
            rtag: [INVALID_TAG; TLB_ENTRIES],
            rhost: [core::ptr::null_mut(); TLB_ENTRIES],
            wtag: [INVALID_TAG; TLB_ENTRIES],
            whost: [core::ptr::null_mut(); TLB_ENTRIES],
            code_tag: INVALID_TAG,
            code_host: core::ptr::null(),
        };
        let st = m.bump(PAGE_SIZE as u64);
        let pt = m.bump(PT_BYTES);
        assert!(st != 0 && pt != 0, "wince-core: out of memory during init");
        m.state_off = st;
        m.pt_off = pt;
        m.state = m.host(st) as *mut u32;
        m.pt = m.host(pt) as *mut u32;
        m
    }

    /// Host pointer for a host offset.
    #[inline(always)]
    pub fn host(&self, off: u32) -> *mut u8 {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = self.base;
            core::ptr::with_exposed_provenance_mut(off as usize)
        }
        #[cfg(not(target_arch = "wasm32"))]
        unsafe {
            self.base.add(off as usize)
        }
    }

    #[inline(always)]
    pub fn state_get(&self, i: usize) -> u32 {
        debug_assert!(i < STATE_WORDS);
        unsafe { self.state.add(i).read() }
    }

    #[inline(always)]
    pub fn state_set(&mut self, i: usize, v: u32) {
        debug_assert!(i < STATE_WORDS);
        unsafe { self.state.add(i).write(v) }
    }

    #[inline(always)]
    pub fn pte(&self, addr: u32) -> u32 {
        unsafe { self.pt.add((addr >> PAGE_SHIFT) as usize).read() }
    }

    #[inline(always)]
    pub fn set_pte(&mut self, addr: u32, v: u32) {
        unsafe { self.pt.add((addr >> PAGE_SHIFT) as usize).write(v) }
    }

    // ───────────── frame allocator ─────────────

    /// Takes `bytes` (multiple of 4 KiB) from the bump region, growing memory if needed. Returns 0 on OOM.
    fn bump(&mut self, bytes: u64) -> u32 {
        if self.brk + bytes > self.limit && !self.grow(bytes) {
            return 0;
        }
        let off = self.brk;
        self.brk += bytes;
        off as u32
    }

    #[cfg(target_arch = "wasm32")]
    fn grow(&mut self, bytes: u64) -> bool {
        let want = bytes.max(GROW_CHUNK);
        let pages = want.div_ceil(WASM_PAGE);
        let old = core::arch::wasm32::memory_grow(0, pages as usize);
        if old == usize::MAX {
            // Retry with the exact amount in case the chunk was too large.
            let pages = bytes.div_ceil(WASM_PAGE);
            let old = core::arch::wasm32::memory_grow(0, pages as usize);
            if old == usize::MAX {
                return false;
            }
            return self.grown(old as u64 * WASM_PAGE, (old as u64 + pages) * WASM_PAGE);
        }
        self.grown(old as u64 * WASM_PAGE, (old as u64 + pages) * WASM_PAGE)
    }

    #[cfg(target_arch = "wasm32")]
    fn grown(&mut self, old_end: u64, new_end: u64) -> bool {
        if old_end != self.limit {
            // Somebody else (the Rust allocator) grew memory in between: start afresh at the new region.
            self.brk = old_end;
        }
        self.limit = new_end.min(1u64 << 32);
        true
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn grow(&mut self, _bytes: u64) -> bool {
        let _ = GROW_CHUNK;
        false
    }

    pub fn alloc_frame(&mut self) -> u32 {
        if self.free_head != 0 {
            let f = self.free_head;
            let p = self.host(f);
            unsafe {
                self.free_head = (p as *const u32).read();
                core::ptr::write_bytes(p, 0, PAGE_SIZE as usize);
            }
            self.in_use += 1;
            return f;
        }
        let f = self.bump(PAGE_SIZE as u64);
        if f != 0 {
            self.in_use += 1;
        }
        f
    }

    pub fn alloc_frames(&mut self, count: u32) -> u32 {
        if count == 0 {
            return 0;
        }
        if count == 1 {
            return self.alloc_frame();
        }
        let f = self.bump(count as u64 * PAGE_SIZE as u64);
        if f != 0 {
            self.in_use += count;
        }
        f
    }

    pub fn free_frame(&mut self, off: u32) {
        if off == 0 || off & PAGE_MASK != 0 || off == self.state_off {
            return;
        }
        let p = self.host(off);
        unsafe { (p as *mut u32).write(self.free_head) };
        self.free_head = off;
        self.in_use = self.in_use.saturating_sub(1);
    }

    pub fn frames_in_use(&self) -> u32 {
        self.in_use
    }

    // ───────────── translation ─────────────

    /// Forgets every cached translation (TLBs and the code page).
    pub fn flush(&mut self) {
        self.rtag = [INVALID_TAG; TLB_ENTRIES];
        self.wtag = [INVALID_TAG; TLB_ENTRIES];
        self.code_tag = INVALID_TAG;
    }

    /// Host pointer for a guest read of addr, or None if the page is not present.
    #[inline(always)]
    pub fn rptr(&mut self, addr: u32) -> Option<*mut u8> {
        let vp = addr & !PAGE_MASK;
        let i = ((addr >> PAGE_SHIFT) & TLB_MASK) as usize;
        if self.rtag[i] == vp {
            return Some(unsafe { self.rhost[i].add((addr & PAGE_MASK) as usize) });
        }
        self.rfill(addr)
    }

    #[cold]
    #[inline(never)]
    fn rfill(&mut self, addr: u32) -> Option<*mut u8> {
        let pte = self.pte(addr);
        if pte & PTE_PRESENT == 0 {
            return None;
        }
        if pte & PTE_ACCESSED == 0 {
            self.set_pte(addr, pte | PTE_ACCESSED);
        }
        let host = self.host(pte & PTE_FRAME_MASK);
        let i = ((addr >> PAGE_SHIFT) & TLB_MASK) as usize;
        self.rtag[i] = addr & !PAGE_MASK;
        self.rhost[i] = host;
        Some(unsafe { host.add((addr & PAGE_MASK) as usize) })
    }

    /// Host pointer for a guest write of addr, or None if the page is not present or not writable.
    #[inline(always)]
    pub fn wptr(&mut self, addr: u32) -> Option<*mut u8> {
        let vp = addr & !PAGE_MASK;
        let i = ((addr >> PAGE_SHIFT) & TLB_MASK) as usize;
        if self.wtag[i] == vp {
            return Some(unsafe { self.whost[i].add((addr & PAGE_MASK) as usize) });
        }
        self.wfill(addr)
    }

    #[cold]
    #[inline(never)]
    fn wfill(&mut self, addr: u32) -> Option<*mut u8> {
        let pte = self.pte(addr);
        if pte & (PTE_PRESENT | PTE_WRITE) != (PTE_PRESENT | PTE_WRITE) {
            return None;
        }
        if pte & (PTE_ACCESSED | PTE_DIRTY) != (PTE_ACCESSED | PTE_DIRTY) {
            self.set_pte(addr, pte | PTE_ACCESSED | PTE_DIRTY);
        }
        let host = self.host(pte & PTE_FRAME_MASK);
        let i = ((addr >> PAGE_SHIFT) & TLB_MASK) as usize;
        self.wtag[i] = addr & !PAGE_MASK;
        self.whost[i] = host;
        Some(unsafe { host.add((addr & PAGE_MASK) as usize) })
    }

    /// Loads the code page containing pc into the fetch cache.
    #[cold]
    #[inline(never)]
    pub fn code_fill(&mut self, pc: u32) -> CodePage {
        let pte = self.pte(pc);
        if pte & PTE_PRESENT == 0 {
            return CodePage::Fault;
        }
        if pte & PTE_TRAP != 0 {
            return CodePage::Trap;
        }
        if pte & PTE_ACCESSED == 0 {
            self.set_pte(pc, pte | PTE_ACCESSED);
        }
        self.code_tag = pc & !PAGE_MASK;
        self.code_host = self.host(pte & PTE_FRAME_MASK);
        CodePage::Ok
    }

    // ───────────── raw helpers for tests and host code ─────────────

    /// Bytes of a frame, for tests and host-side setup.
    pub fn frame_slice(&mut self, off: u32) -> &mut [u8] {
        unsafe { core::slice::from_raw_parts_mut(self.host(off), PAGE_SIZE as usize) }
    }
}

impl Default for Mem {
    fn default() -> Self {
        Mem::new()
    }
}
