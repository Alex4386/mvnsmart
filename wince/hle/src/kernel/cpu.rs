//! The only place that touches wince-core internals. The live thread's registers live in the core's shared state
//! block (ST_R0..ST_CPSR), which `Core::run` loads at entry and saves at exit, so reading and writing them there is
//! valid between runs. Frame and page-table helpers go through `Core::mem`.

use crate::emu::Emu;
use wince_core::abi::*;

pub fn reg(emu: &Emu, i: usize) -> u32 {
    emu.core.mem.state_get(ST_R0 + i)
}

pub fn set_reg(emu: &mut Emu, i: usize, v: u32) {
    emu.core.mem.state_set(ST_R0 + i, v);
}

pub fn cpsr(emu: &Emu) -> u32 {
    emu.core.mem.state_get(ST_CPSR)
}

pub fn set_cpsr(emu: &mut Emu, v: u32) {
    emu.core.mem.state_set(ST_CPSR, v);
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
    for (i, v) in r.iter().enumerate().take(16) {
        set_reg(emu, i, *v);
    }
    set_cpsr(emu, r[16]);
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
    (emu.core.mem.state_get(ST_EXIT_ARG0), emu.core.mem.state_get(ST_EXIT_ARG1))
}

pub fn insn_count(emu: &Emu) -> u64 {
    (emu.core.mem.state_get(ST_INSN_HI) as u64) << 32 | emu.core.mem.state_get(ST_INSN_LO) as u64
}

pub fn pte(emu: &Emu, addr: u32) -> u32 {
    emu.core.mem.pte(addr)
}

pub fn set_pte(emu: &mut Emu, addr: u32, v: u32) {
    emu.core.mem.set_pte(addr, v);
}

/// One zeroed frame (host offset), 0 if out of memory.
pub fn alloc_frame(emu: &mut Emu) -> u32 {
    emu.core.mem.alloc_frame()
}

/// `n` contiguous zeroed frames, 0 if out of memory.
pub fn alloc_frames(emu: &mut Emu, n: u32) -> u32 {
    emu.core.mem.alloc_frames(n)
}

pub fn free_frame(emu: &mut Emu, off: u32) {
    emu.core.mem.free_frame(off);
}

pub fn frames_in_use(emu: &Emu) -> u32 {
    emu.core.mem.frames_in_use()
}

/// Host pointer of a host offset (frame base + offset).
pub fn host_ptr(emu: &Emu, off: u32) -> *mut u8 {
    emu.core.mem.host(off)
}

/// Mutable view of `len` bytes at host offset `off`. The caller guarantees the range is owned frames.
pub fn host_bytes(emu: &mut Emu, off: u32, len: usize) -> &mut [u8] {
    // SAFETY: frames are inside the core's arena and never move; the borrow is tied to `emu`.
    unsafe { core::slice::from_raw_parts_mut(emu.core.mem.host(off), len) }
}
