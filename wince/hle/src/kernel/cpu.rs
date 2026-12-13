//! The only place in the kernel that talks to wince-core. Everything goes through the public `Core` API; registers
//! are valid to read/write between runs.

use crate::emu::Emu;
use wince_core::abi::*;

pub fn reg(emu: &Emu, i: usize) -> u32 {
    emu.core.reg(i)
}

pub fn set_reg(emu: &mut Emu, i: usize, v: u32) {
    emu.core.set_reg(i, v);
}

pub fn cpsr(emu: &Emu) -> u32 {
    emu.core.cpsr()
}

pub fn set_cpsr(emu: &mut Emu, v: u32) {
    emu.core.set_cpsr(v);
}

/// All 16 registers plus CPSR.
pub fn regs17(emu: &Emu) -> [u32; 17] {
    let mut r = [0u32; 17];
    for (i, v) in r.iter_mut().enumerate().take(16) {
        *v = reg(emu, i);
    }
    r[16] = cpsr(emu);
    r
}

pub fn set_regs17(emu: &mut Emu, r: &[u32; 17]) {
    // CPSR first so the T bit is in place before PC is written.
    set_cpsr(emu, r[16]);
    for (i, v) in r.iter().enumerate().take(16) {
        set_reg(emu, i, *v);
    }
}

/// Sets PC with interworking (bit 0 = Thumb).
pub fn set_pc_interwork(emu: &mut Emu, addr: u32) {
    let c = cpsr(emu);
    if addr & 1 != 0 {
        set_cpsr(emu, c | CPSR_T);
        set_reg(emu, 15, addr & !1);
    } else {
        set_cpsr(emu, c & !CPSR_T);
        set_reg(emu, 15, addr & !3);
    }
}

pub fn run(emu: &mut Emu, n: u32) -> u32 {
    emu.core.run(n)
}

pub fn exit_args(emu: &Emu) -> (u32, u32) {
    emu.core.exit_args()
}

pub fn insn_count(emu: &Emu) -> u64 {
    emu.core.insn_count()
}

pub fn pte(emu: &Emu, addr: u32) -> u32 {
    emu.core.pte(addr)
}

pub fn set_pte(emu: &mut Emu, addr: u32, v: u32) {
    emu.core.set_pte(addr, v);
}

/// One zeroed frame (host offset), 0 if out of memory.
pub fn alloc_frame(emu: &mut Emu) -> u32 {
    emu.core.alloc_frame()
}

/// `n` contiguous zeroed frames, 0 if out of memory.
pub fn alloc_frames(emu: &mut Emu, n: u32) -> u32 {
    emu.core.alloc_frames(n)
}

pub fn free_frame(emu: &mut Emu, off: u32) {
    emu.core.free_frame(off);
}

pub fn frames_in_use(emu: &Emu) -> u32 {
    emu.core.frames_in_use()
}

/// Host pointer of a host offset (frame base + offset).
pub fn host_ptr(emu: &Emu, off: u32) -> *mut u8 {
    emu.core.host_ptr(off)
}

/// Mutable view of `len` bytes at host offset `off`. The caller guarantees the range is owned frames.
pub fn host_bytes(emu: &mut Emu, off: u32, len: usize) -> &mut [u8] {
    emu.core.host_slice(off, len)
}
