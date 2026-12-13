//! CPU state, the public Core API, the run loop, exits and flag helpers.

use crate::abi::*;
use crate::mem::{CodePage, Mem};

/// Returned (as Err) by an instruction that ended the run. The details are in Core::exit_*.
#[derive(Debug)]
pub struct Stop;
pub type Res = Result<(), Stop>;

const CPSR_FLAGS: u32 = CPSR_N | CPSR_Z | CPSR_C | CPSR_V;

/// One ARMv4T user-mode CPU with its own page table and frame arena. Instances are independent.
pub struct Core {
    /// r15 holds the address of the next instruction between instructions; while an instruction executes it holds
    /// the instruction address + 4 (ARM) or + 2 (Thumb).
    pub(crate) r: [u32; 16],
    pub(crate) n: bool,
    pub(crate) z: bool,
    pub(crate) c: bool,
    pub(crate) v: bool,
    pub(crate) t: bool,
    /// CPSR bits other than NZCV and T (mode, I, F, ...).
    cpsr_rest: u32,
    pub(crate) mem: Mem,
    exit_reason: u32,
    exit_arg0: u32,
    exit_arg1: u32,
    insns: u64,
    breakpoint: u32,
}

// SAFETY: Core exclusively owns the memory behind its raw pointers (arena chunks and TLB entries into them).
unsafe impl Send for Core {}

impl Core {
    pub fn new() -> Core {
        Core {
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
            insns: 0,
            breakpoint: BREAKPOINT_NONE,
        }
    }

    // ───────────── public API ─────────────

    /// Register r0..r15. r15 is the address of the next instruction. Panics if i > 15.
    #[inline]
    pub fn reg(&self, i: usize) -> u32 {
        self.r[i]
    }

    /// Sets r0..r15. Setting r15 does not change the instruction set state (see set_cpsr / branch_to).
    #[inline]
    pub fn set_reg(&mut self, i: usize, v: u32) {
        self.r[i] = v;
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

    /// Sets PC and the T bit from an interworking address (bit 0 set = Thumb), like BX.
    pub fn branch_to(&mut self, addr: u32) {
        self.bx(addr);
    }

    /// (arg0, arg1) of the last exit; see the EXIT_* constants.
    pub fn exit_args(&self) -> (u32, u32) {
        (self.exit_arg0, self.exit_arg1)
    }

    /// Reason of the last exit (also returned by run).
    pub fn exit_reason(&self) -> u32 {
        self.exit_reason
    }

    /// Instructions executed since creation (instructions that exited with a fault/undef/SWI/BKPT do not count).
    pub fn insn_count(&self) -> u64 {
        self.insns
    }

    /// run() exits with EXIT_BREAKPOINT before executing the instruction at addr (except as the first instruction
    /// of a run). BREAKPOINT_NONE disables it.
    pub fn set_breakpoint(&mut self, addr: u32) {
        self.breakpoint = addr;
    }

    pub fn breakpoint(&self) -> u32 {
        self.breakpoint
    }

    pub fn pte(&self, addr: u32) -> u32 {
        self.mem.pte(addr)
    }

    /// Sets the PTE of the page containing addr and drops its cached translations.
    pub fn set_pte(&mut self, addr: u32, v: u32) {
        self.mem.set_pte(addr, v);
    }

    /// A zeroed 4 KiB frame; returns its host offset, or 0 when out of memory.
    pub fn alloc_frame(&mut self) -> u32 {
        self.mem.arena.alloc_frame()
    }

    /// `n` zeroed frames, contiguous in host memory (host_slice can span them); 0 when out of memory. Each frame is
    /// freed separately with free_frame.
    pub fn alloc_frames(&mut self, n: u32) -> u32 {
        self.mem.arena.alloc_frames(n)
    }

    /// Frees one frame. Unknown offsets and double frees are ignored.
    pub fn free_frame(&mut self, off: u32) {
        self.mem.arena.free_frame(off)
    }

    pub fn frames_in_use(&self) -> u32 {
        self.mem.arena.frames_in_use()
    }

    /// Host bytes [off, off + len). Panics unless the range lies inside memory obtained from one alloc_frame /
    /// alloc_frames call (more precisely: inside one arena chunk). See try_host_slice.
    pub fn host_slice(&mut self, off: u32, len: usize) -> &mut [u8] {
        match self.mem.arena.slice(off, len) {
            Some(s) => s,
            None => panic!("wince-core: host_slice({off:#x}, {len:#x}) is outside the frame arena"),
        }
    }

    /// Like host_slice, but returns None for an invalid range.
    pub fn try_host_slice(&mut self, off: u32, len: usize) -> Option<&mut [u8]> {
        self.mem.arena.slice(off, len)
    }

    /// Host pointer of a host offset (null if it is not backed). Stable for the lifetime of the Core.
    pub fn host_ptr(&self, off: u32) -> *mut u8 {
        self.mem.arena.host(off).unwrap_or(core::ptr::null_mut())
    }

    /// Drops cached translations of [addr, addr + len). The core caches no decoded instructions, so this is only
    /// needed when translations change behind set_pte's back; it is always safe to call.
    pub fn invalidate(&mut self, addr: u32, len: u32) {
        self.mem.invalidate(addr, len);
    }

    // ───────────── run loop ─────────────

    /// Executes up to max instructions and returns the EXIT_* reason. The breakpoint is not checked for the first
    /// instruction, so a run can always continue from the breakpoint it stopped at.
    pub fn run(&mut self, max: u32) -> u32 {
        self.exit_reason = EXIT_BUDGET;
        self.exit_arg0 = 0;
        self.exit_arg1 = 0;
        if max == 0 {
            return EXIT_BUDGET;
        }
        let bp = self.breakpoint;
        let mut done: u32 = 0;
        while done < max {
            let pc = self.r[15];
            if pc == bp && done != 0 {
                self.exit(EXIT_BREAKPOINT, pc, 0);
                break;
            }
            if self.step(pc).is_err() {
                // Exits leave PC on the instruction (or, for traps and fetch faults, on the target).
                self.r[15] = pc;
                break;
            }
            done += 1;
        }
        self.insns += done as u64;
        self.exit_reason
    }

    #[inline(always)]
    fn step(&mut self, pc: u32) -> Res {
        if self.t { self.step_thumb(pc) } else { self.step_arm(pc) }
    }

    #[inline(always)]
    pub(crate) fn exit(&mut self, reason: u32, a0: u32, a1: u32) -> Stop {
        self.exit_reason = reason;
        self.exit_arg0 = a0;
        self.exit_arg1 = a1;
        Stop
    }

    #[cold]
    #[inline(never)]
    pub(crate) fn undef(&mut self, pc: u32, insn: u32) -> Res {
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
    pub(crate) fn fetch32(&mut self, pc: u32) -> Result<u32, Stop> {
        if pc & !PAGE_MASK != self.mem.code_tag {
            self.code_miss(pc)?;
        }
        let off = (pc & PAGE_MASK & !3) as usize;
        // SAFETY: code_host is the base of a valid page and off + 4 <= PAGE_SIZE.
        Ok(u32::from_le(unsafe { (self.mem.code_host.add(off) as *const u32).read_unaligned() }))
    }

    #[inline(always)]
    pub(crate) fn fetch16(&mut self, pc: u32) -> Result<u32, Stop> {
        if pc & !PAGE_MASK != self.mem.code_tag {
            self.code_miss(pc)?;
        }
        let off = (pc & PAGE_MASK & !1) as usize;
        // SAFETY: code_host is the base of a valid page and off + 2 <= PAGE_SIZE.
        Ok(u16::from_le(unsafe { (self.mem.code_host.add(off) as *const u16).read_unaligned() }) as u32)
    }

    // ───────────── flags ─────────────

    #[inline(always)]
    pub(crate) fn set_nz(&mut self, r: u32) {
        self.n = (r as i32) < 0;
        self.z = r == 0;
    }

    /// a + b + cin with NZCV.
    #[inline(always)]
    pub(crate) fn adc_flags(&mut self, a: u32, b: u32, cin: bool) -> u32 {
        let (r1, c1) = a.overflowing_add(b);
        let (r, c2) = r1.overflowing_add(cin as u32);
        self.c = c1 | c2;
        self.v = (!(a ^ b) & (a ^ r)) >> 31 != 0;
        self.set_nz(r);
        r
    }

    /// a - b - !cin with NZCV (ARM carry = NOT borrow).
    #[inline(always)]
    pub(crate) fn sbc_flags(&mut self, a: u32, b: u32, cin: bool) -> u32 {
        self.adc_flags(a, !b, cin)
    }

    #[inline(always)]
    pub(crate) fn cond_pass(&self, cond: u32) -> bool {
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

    /// BX/BLX and interworking loads into PC (LDR pc, LDM {pc}, POP {pc}): bit 0 selects Thumb.
    #[inline(always)]
    pub(crate) fn bx(&mut self, v: u32) {
        if v & 1 != 0 {
            self.t = true;
            self.r[15] = v & !1;
        } else {
            self.t = false;
            self.r[15] = v & !3;
        }
    }
}

impl Default for Core {
    fn default() -> Self {
        Core::new()
    }
}
