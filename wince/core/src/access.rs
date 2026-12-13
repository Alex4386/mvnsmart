//! Guest data access with ARM920T semantics and the block transfers shared by ARM and Thumb.
//!
//! Every helper translates before it changes anything, so an instruction that faults leaves no trace.

use crate::abi::*;
use crate::cpu::{Core, Res, Stop};

impl Core {
    #[cold]
    #[inline(never)]
    pub(crate) fn dfault(&mut self, addr: u32, write: bool) -> Stop {
        self.exit(EXIT_FAULT, addr, if write { FAULT_WRITE } else { 0 })
    }

    #[inline(always)]
    pub(crate) fn rp(&mut self, addr: u32) -> Result<*mut u8, Stop> {
        match self.mem.rptr(addr) {
            Some(p) => Ok(p),
            None => Err(self.dfault(addr, false)),
        }
    }

    #[inline(always)]
    pub(crate) fn wp(&mut self, addr: u32) -> Result<*mut u8, Stop> {
        match self.mem.wptr(addr) {
            Some(p) => Ok(p),
            None => Err(self.dfault(addr, true)),
        }
    }

    /// LDR semantics: the aligned word, rotated right by 8 * (addr & 3).
    #[inline(always)]
    pub(crate) fn ld32(&mut self, addr: u32) -> Result<u32, Stop> {
        // Translate the address itself so a fault reports it unaligned, like the FAR.
        let p = self.rp(addr)?;
        // SAFETY: the aligned word lies in the same valid page, addr & 3 bytes earlier.
        let w = u32::from_le(unsafe { (p.sub((addr & 3) as usize) as *const u32).read_unaligned() });
        Ok(w.rotate_right((addr & 3) * 8))
    }

    /// LDRH semantics: the aligned-down halfword.
    #[inline(always)]
    pub(crate) fn ld16(&mut self, addr: u32) -> Result<u32, Stop> {
        let p = self.rp(addr)?;
        // SAFETY: the aligned halfword lies in the same valid page, addr & 1 bytes earlier.
        Ok(u16::from_le(unsafe { (p.sub((addr & 1) as usize) as *const u16).read_unaligned() }) as u32)
    }

    #[inline(always)]
    pub(crate) fn ld8(&mut self, addr: u32) -> Result<u32, Stop> {
        let p = self.rp(addr)?;
        // SAFETY: p points inside a valid page.
        Ok(unsafe { p.read() } as u32)
    }

    /// STR semantics: aligns down.
    #[inline(always)]
    pub(crate) fn st32(&mut self, addr: u32, v: u32) -> Res {
        let p = self.wp(addr)?;
        // SAFETY: the aligned word lies in the same valid page, addr & 3 bytes earlier.
        unsafe { (p.sub((addr & 3) as usize) as *mut u32).write_unaligned(v.to_le()) };
        Ok(())
    }

    /// STRH semantics: aligns down.
    #[inline(always)]
    pub(crate) fn st16(&mut self, addr: u32, v: u32) -> Res {
        let p = self.wp(addr)?;
        // SAFETY: the aligned halfword lies in the same valid page, addr & 1 bytes earlier.
        unsafe { (p.sub((addr & 1) as usize) as *mut u16).write_unaligned((v as u16).to_le()) };
        Ok(())
    }

    #[inline(always)]
    pub(crate) fn st8(&mut self, addr: u32, v: u32) -> Res {
        let p = self.wp(addr)?;
        // SAFETY: p points inside a valid page.
        unsafe { p.write(v as u8) };
        Ok(())
    }

    /// SWP/SWPB: needs a writable page before anything happens. A word swap at an unaligned address returns the
    /// rotated word like LDR and stores to the aligned address.
    pub(crate) fn swap(&mut self, addr: u32, src: u32, byte: bool) -> Result<u32, Stop> {
        if byte {
            let p = self.wp(addr)?;
            // SAFETY: p points inside a valid page.
            let old = unsafe { p.read() } as u32;
            unsafe { p.write(src as u8) };
            Ok(old)
        } else {
            let p = self.wp(addr)?;
            // SAFETY: the aligned word lies in the same valid page, addr & 3 bytes earlier.
            let p = unsafe { p.sub((addr & 3) as usize) } as *mut u32;
            // SAFETY: p points at an aligned word inside a valid page.
            let old = u32::from_le(unsafe { p.read_unaligned() });
            unsafe { p.write_unaligned(src.to_le()) };
            Ok(old.rotate_right((addr & 3) * 8))
        }
    }

    // ───────────── block transfers (LDM/STM/PUSH/POP) ─────────────

    /// Translates every word of [start, start + 4*count) (start word aligned, count 1..=16, so at most two pages)
    /// before anything is transferred. Returns the host bases of the first and the last page.
    fn block_pages(&mut self, start: u32, count: u32, write: bool) -> Result<(*mut u8, *mut u8), Stop> {
        let last = start.wrapping_add((count - 1) * 4);
        if (last ^ start) & !PAGE_MASK != 0 && !self.mem.probe(last, write) && self.mem.probe(start, write) {
            // Only the second page is bad: fault on it without touching the first page's PTE flags.
            return Err(self.dfault(last & !PAGE_MASK, write));
        }
        let p0 = if write { self.wp(start)? } else { self.rp(start)? };
        // SAFETY: p0 lies (start & PAGE_MASK) bytes into its page.
        let b0 = unsafe { p0.sub((start & PAGE_MASK) as usize) };
        if (last ^ start) & !PAGE_MASK == 0 {
            return Ok((b0, b0));
        }
        let second = last & !PAGE_MASK;
        let b1 = if write { self.wp(second)? } else { self.rp(second)? };
        Ok((b0, b1))
    }

    #[inline(always)]
    fn block_ptr(b0: *mut u8, b1: *mut u8, start: u32, a: u32) -> *mut u32 {
        let base = if (a ^ start) & !PAGE_MASK == 0 { b0 } else { b1 };
        // SAFETY: base is the host page of a, and a word-aligned offset leaves room for 4 bytes.
        unsafe { base.add((a & PAGE_MASK) as usize) as *mut u32 }
    }

    /// Loads the registers in `list` (non-empty) from ascending addresses at `start`. With writeback Rn gets
    /// new_base unless it is also loaded (the loaded value wins). A loaded PC interworks on bit 0.
    pub(crate) fn block_load(&mut self, rn: usize, list: u32, start: u32, new_base: u32, wb: bool) -> Res {
        let start = start & !3;
        let (b0, b1) = self.block_pages(start, list.count_ones(), false)?;
        if wb {
            self.r[rn] = new_base;
        }
        let mut a = start;
        let mut l = list;
        while l != 0 {
            let i = l.trailing_zeros() as usize;
            l &= l - 1;
            // SAFETY: the page was validated by block_pages.
            let v = u32::from_le(unsafe { Self::block_ptr(b0, b1, start, a).read_unaligned() });
            if i == 15 {
                self.bx(v);
            } else {
                self.r[i] = v;
            }
            a = a.wrapping_add(4);
        }
        Ok(())
    }

    /// Stores the registers in `list` (non-empty) to ascending addresses at `start`. If Rn is in the list with
    /// writeback and is not the lowest register, the written-back value is stored (ARM7/ARM9 behaviour). PC stores
    /// `pc_val`.
    pub(crate) fn block_store(&mut self, rn: usize, list: u32, start: u32, new_base: u32, wb: bool, pc_val: u32) -> Res {
        let start = start & !3;
        let (b0, b1) = self.block_pages(start, list.count_ones(), true)?;
        let lowest = list.trailing_zeros() as usize;
        let mut a = start;
        let mut l = list;
        while l != 0 {
            let i = l.trailing_zeros() as usize;
            l &= l - 1;
            let v = if i == 15 {
                pc_val
            } else if wb && i == rn && i != lowest {
                new_base
            } else {
                self.r[i]
            };
            // SAFETY: the page was validated by block_pages.
            unsafe { Self::block_ptr(b0, b1, start, a).write_unaligned(v.to_le()) };
            a = a.wrapping_add(4);
        }
        if wb {
            self.r[rn] = new_base;
        }
        Ok(())
    }
}
