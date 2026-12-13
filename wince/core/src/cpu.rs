//! CPU state, the run loop, exits, flag helpers and guest memory access with ARM920T semantics.

use crate::abi::*;
use crate::mem::{CodePage, Mem};

/// Returned (as Err) by an instruction that ended the run. The exit details are in Core::exit_*.
#[derive(Debug)]
pub struct Stop;
pub type Res = Result<(), Stop>;

pub struct Core {
    pub r: [u32; 16],
    pub n: bool,
    pub z: bool,
    pub c: bool,
    pub v: bool,
    pub t: bool,
    /// CPSR bits other than NZCV and T (mode, I, F, ...).
    pub cpsr_rest: u32,
    pub mem: Mem,
    pub exit_reason: u32,
    pub exit_arg0: u32,
    pub exit_arg1: u32,
}

const CPSR_FLAGS: u32 = CPSR_N | CPSR_Z | CPSR_C | CPSR_V;

impl Core {
    pub fn new() -> Core {
        let mut c = Core {
            r: [0; 16],
            n: false,
            z: false,
            c: false,
            v: false,
            t: false,
            cpsr_rest: CPSR_MODE_USER,
            mem: Mem::new(),
            exit_reason: EXIT_BUDGET,
            exit_arg0: 0,
            exit_arg1: 0,
        };
        for i in 0..STATE_WORDS {
            c.mem.state_set(i, 0);
        }
        c.mem.state_set(ST_CPSR, CPSR_MODE_USER);
        c.mem.state_set(ST_BREAKPOINT, 0xffff_ffff);
        c
    }

    pub fn cpsr(&self) -> u32 {
        ((self.n as u32) << 31)
            | ((self.z as u32) << 30)
            | ((self.c as u32) << 29)
            | ((self.v as u32) << 28)
            | ((self.t as u32) << 5)
            | (self.cpsr_rest & !(CPSR_FLAGS | CPSR_T))
    }

    pub fn set_cpsr(&mut self, v: u32) {
        self.n = v & CPSR_N != 0;
        self.z = v & CPSR_Z != 0;
        self.c = v & CPSR_C != 0;
        self.v = v & CPSR_V != 0;
        self.t = v & CPSR_T != 0;
        self.cpsr_rest = v & !(CPSR_FLAGS | CPSR_T);
    }

    /// Copies registers from the shared state block.
    pub fn load_state(&mut self) {
        for i in 0..16 {
            self.r[i] = self.mem.state_get(ST_R0 + i);
        }
        let cpsr = self.mem.state_get(ST_CPSR);
        self.set_cpsr(cpsr);
    }

    /// Copies registers, the exit and the instruction count back to the shared state block.
    pub fn save_state(&mut self, executed: u64) {
        for i in 0..16 {
            let v = self.r[i];
            self.mem.state_set(ST_R0 + i, v);
        }
        let cpsr = self.cpsr();
        self.mem.state_set(ST_CPSR, cpsr);
        self.mem.state_set(ST_EXIT_REASON, self.exit_reason);
        self.mem.state_set(ST_EXIT_ARG0, self.exit_arg0);
        self.mem.state_set(ST_EXIT_ARG1, self.exit_arg1);
        let total = ((self.mem.state_get(ST_INSN_HI) as u64) << 32 | self.mem.state_get(ST_INSN_LO) as u64)
            .wrapping_add(executed);
        self.mem.state_set(ST_INSN_LO, total as u32);
        self.mem.state_set(ST_INSN_HI, (total >> 32) as u32);
    }

    /// Executes up to max instructions. The breakpoint is not checked for the first instruction of a call, so a run
    /// can always continue from a breakpoint it stopped at.
    pub fn run(&mut self, max: u32) -> u32 {
        self.load_state();
        self.mem.flush();
        let bp = self.mem.state_get(ST_BREAKPOINT);
        self.exit_reason = EXIT_BUDGET;
        self.exit_arg0 = 0;
        self.exit_arg1 = 0;
        let mut done: u32 = 0;
        if max > 0 {
            // First instruction outside the loop so the breakpoint check can skip it.
            let pc = self.r[15];
            if self.step(pc).is_err() {
                self.r[15] = pc;
            } else {
                done = 1;
                while done < max {
                    let pc = self.r[15];
                    if pc == bp {
                        self.exit(EXIT_BREAKPOINT, pc, 0);
                        break;
                    }
                    if self.step(pc).is_err() {
                        self.r[15] = pc;
                        break;
                    }
                    done += 1;
                }
            }
        }
        self.save_state(done as u64);
        self.exit_reason
    }

    #[inline(always)]
    fn step(&mut self, pc: u32) -> Res {
        if self.t { self.step_thumb(pc) } else { self.step_arm(pc) }
    }

    #[inline(always)]
    pub fn exit(&mut self, reason: u32, a0: u32, a1: u32) -> Stop {
        self.exit_reason = reason;
        self.exit_arg0 = a0;
        self.exit_arg1 = a1;
        Stop
    }

    #[cold]
    pub fn undef(&mut self, pc: u32, insn: u32) -> Res {
        Err(self.exit(EXIT_UNDEF, pc, insn))
    }

    // ───────────── fetch ─────────────

    #[cold]
    #[inline(never)]
    fn code_miss(&mut self, pc: u32) -> Res {
        match self.mem.code_fill(pc) {
            CodePage::Ok => Ok(()),
            CodePage::Trap => Err(self.exit(EXIT_TRAP, pc, 0)),
            CodePage::Fault => Err(self.exit(EXIT_FAULT, pc, FAULT_EXEC)),
        }
    }

    #[inline(always)]
    pub fn fetch32(&mut self, pc: u32) -> Result<u32, Stop> {
        if pc & !PAGE_MASK != self.mem.code_tag {
            self.code_miss(pc)?;
        }
        let off = (pc & PAGE_MASK & !3) as usize;
        Ok(u32::from_le(unsafe { (self.mem.code_host.add(off) as *const u32).read_unaligned() }))
    }

    #[inline(always)]
    pub fn fetch16(&mut self, pc: u32) -> Result<u32, Stop> {
        if pc & !PAGE_MASK != self.mem.code_tag {
            self.code_miss(pc)?;
        }
        let off = (pc & PAGE_MASK & !1) as usize;
        Ok(u16::from_le(unsafe { (self.mem.code_host.add(off) as *const u16).read_unaligned() }) as u32)
    }

    // ───────────── flags ─────────────

    #[inline(always)]
    pub fn set_nz(&mut self, r: u32) {
        self.n = (r as i32) < 0;
        self.z = r == 0;
    }

    /// a + b + cin with NZCV.
    #[inline(always)]
    pub fn adc_flags(&mut self, a: u32, b: u32, cin: bool) -> u32 {
        let (r1, c1) = a.overflowing_add(b);
        let (r, c2) = r1.overflowing_add(cin as u32);
        self.c = c1 | c2;
        self.v = (!(a ^ b) & (a ^ r)) >> 31 != 0;
        self.set_nz(r);
        r
    }

    /// a - b - !cin with NZCV (ARM carry = NOT borrow).
    #[inline(always)]
    pub fn sbc_flags(&mut self, a: u32, b: u32, cin: bool) -> u32 {
        self.adc_flags(a, !b, cin)
    }

    #[inline(always)]
    pub fn cond_pass(&self, cond: u32) -> bool {
        match cond {
            0x0 => self.z,
            0x1 => !self.z,
            0x2 => self.c,
            0x3 => !self.c,
            0x4 => self.n,
            0x5 => !self.n,
            0x6 => self.v,
            0x7 => !self.v,
            0x8 => self.c && !self.z,
            0x9 => !self.c || self.z,
            0xa => self.n == self.v,
            0xb => self.n != self.v,
            0xc => !self.z && self.n == self.v,
            0xd => self.z || self.n != self.v,
            _ => true,
        }
    }

    /// Writes PC from a load (LDR/LDM/POP): interworks on bit 0 (ARMv5 behaviour).
    #[inline(always)]
    pub fn write_pc_interwork(&mut self, v: u32) {
        if v & 1 != 0 {
            self.t = true;
            self.r[15] = v & !1;
        } else {
            self.t = false;
            self.r[15] = v & !3;
        }
    }

    // ───────────── data access ─────────────

    #[cold]
    #[inline(never)]
    pub fn dfault(&mut self, addr: u32, write: bool) -> Stop {
        self.exit(EXIT_FAULT, addr, if write { FAULT_WRITE } else { 0 })
    }

    #[inline(always)]
    pub fn rp(&mut self, addr: u32) -> Result<*mut u8, Stop> {
        match self.mem.rptr(addr) {
            Some(p) => Ok(p),
            None => Err(self.dfault(addr, false)),
        }
    }

    #[inline(always)]
    pub fn wp(&mut self, addr: u32) -> Result<*mut u8, Stop> {
        match self.mem.wptr(addr) {
            Some(p) => Ok(p),
            None => Err(self.dfault(addr, true)),
        }
    }

    /// LDR semantics: the aligned word, rotated right by 8 * (addr & 3).
    #[inline(always)]
    pub fn ld32(&mut self, addr: u32) -> Result<u32, Stop> {
        let p = self.rp(addr & !3)?;
        let w = u32::from_le(unsafe { (p as *const u32).read_unaligned() });
        Ok(w.rotate_right((addr & 3) * 8))
    }

    /// Aligned-down halfword.
    #[inline(always)]
    pub fn ld16(&mut self, addr: u32) -> Result<u32, Stop> {
        let p = self.rp(addr & !1)?;
        Ok(u16::from_le(unsafe { (p as *const u16).read_unaligned() }) as u32)
    }

    #[inline(always)]
    pub fn ld8(&mut self, addr: u32) -> Result<u32, Stop> {
        let p = self.rp(addr)?;
        Ok(unsafe { p.read() } as u32)
    }

    /// STR semantics: aligns down.
    #[inline(always)]
    pub fn st32(&mut self, addr: u32, v: u32) -> Res {
        let p = self.wp(addr & !3)?;
        unsafe { (p as *mut u32).write_unaligned(v.to_le()) };
        Ok(())
    }

    #[inline(always)]
    pub fn st16(&mut self, addr: u32, v: u32) -> Res {
        let p = self.wp(addr & !1)?;
        unsafe { (p as *mut u16).write_unaligned((v as u16).to_le()) };
        Ok(())
    }

    #[inline(always)]
    pub fn st8(&mut self, addr: u32, v: u32) -> Res {
        let p = self.wp(addr)?;
        unsafe { p.write(v as u8) };
        Ok(())
    }

    // ───────────── block transfers (LDM/STM/PUSH/POP) ─────────────

    /// Validates every word of [start, start + 4*count) (start word aligned) before anything is transferred, so a
    /// faulting block transfer changes nothing. Returns host page bases for the first and the last page.
    fn block_pages(&mut self, start: u32, count: u32, write: bool) -> Result<(*mut u8, *mut u8), Stop> {
        let last = start.wrapping_add(count.wrapping_sub(1).wrapping_mul(4));
        let p0 = if write { self.wp(start)? } else { self.rp(start)? };
        let b0 = unsafe { p0.sub((start & PAGE_MASK) as usize) };
        if (last ^ start) & !PAGE_MASK == 0 {
            return Ok((b0, b0));
        }
        let first2 = last & !PAGE_MASK;
        let p1 = if write { self.wp(first2)? } else { self.rp(first2)? };
        Ok((b0, p1))
    }

    #[inline(always)]
    fn block_ptr(b0: *mut u8, b1: *mut u8, start: u32, a: u32) -> *mut u32 {
        let base = if (a ^ start) & !PAGE_MASK == 0 { b0 } else { b1 };
        unsafe { base.add((a & PAGE_MASK) as usize) as *mut u32 }
    }

    /// Loads the registers in `list` from ascending addresses at `start`. With writeback, Rn gets new_base unless it is
    /// also loaded (the loaded value wins). A loaded PC interworks on bit 0.
    pub fn block_load(&mut self, rn: usize, list: u32, start: u32, new_base: u32, wb: bool) -> Res {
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
            let v = u32::from_le(unsafe { Self::block_ptr(b0, b1, start, a).read_unaligned() });
            if i == 15 {
                self.write_pc_interwork(v);
            } else {
                self.r[i] = v;
            }
            a = a.wrapping_add(4);
        }
        Ok(())
    }

    /// Stores the registers in `list` to ascending addresses at `start`. If Rn is in the list with writeback and is
    /// not the lowest register, the written-back value is stored (ARM7/9 behaviour). PC stores `pc_val`.
    pub fn block_store(&mut self, rn: usize, list: u32, start: u32, new_base: u32, wb: bool, pc_val: u32) -> Res {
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
            unsafe { Self::block_ptr(b0, b1, start, a).write_unaligned(v.to_le()) };
            a = a.wrapping_add(4);
        }
        if wb {
            self.r[rn] = new_base;
        }
        Ok(())
    }
}

impl Default for Core {
    fn default() -> Self {
        Core::new()
    }
}
