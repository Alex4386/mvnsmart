//! Shared test helpers: a small guest memory layout, memory access through the page table and instruction encoders.
#![allow(dead_code, clippy::too_many_arguments)]

pub use wince_core::Core;
pub use wince_core::abi::*;

pub const CODE: u32 = 0x0001_0000;
pub const DATA: u32 = 0x0002_0000;
pub const STACK_TOP: u32 = 0x0003_0000;
pub const RO: u32 = 0x0004_0000;
pub const TRAP: u32 = 0xF000_0000;

/// Maps `pages` fresh frames at addr with `flags`.
pub fn map(c: &mut Core, addr: u32, pages: u32, flags: u32) {
    for i in 0..pages {
        let f = c.alloc_frame();
        assert_ne!(f, 0);
        c.set_pte(addr + i * PAGE_SIZE, f | flags);
    }
}

fn host(c: &mut Core, addr: u32, len: usize) -> &mut [u8] {
    let pte = c.pte(addr);
    assert!(pte & PTE_PRESENT != 0, "test helper: {addr:#x} not mapped");
    c.host_slice((pte & PTE_FRAME_MASK) + (addr & PAGE_MASK), len)
}

pub fn w32(c: &mut Core, addr: u32, v: u32) {
    host(c, addr, 4).copy_from_slice(&v.to_le_bytes());
}
pub fn w16(c: &mut Core, addr: u32, v: u16) {
    host(c, addr, 2).copy_from_slice(&v.to_le_bytes());
}
pub fn w8(c: &mut Core, addr: u32, v: u8) {
    host(c, addr, 1)[0] = v;
}
pub fn r32(c: &mut Core, addr: u32) -> u32 {
    u32::from_le_bytes(host(c, addr, 4).try_into().unwrap())
}
pub fn r8(c: &mut Core, addr: u32) -> u8 {
    host(c, addr, 1)[0]
}

/// A core with code (2 pages, RWX) at CODE, data (2 pages RW) at DATA, a stack page below STACK_TOP, a read-only
/// page at RO and a trap page at TRAP.
pub fn setup() -> Core {
    let mut c = Core::new();
    map(&mut c, CODE, 2, PTE_PRESENT | PTE_WRITE | PTE_EXEC);
    map(&mut c, DATA, 2, PTE_PRESENT | PTE_WRITE);
    map(&mut c, STACK_TOP - PAGE_SIZE, 1, PTE_PRESENT | PTE_WRITE);
    map(&mut c, RO, 1, PTE_PRESENT);
    c.set_pte(TRAP, PTE_TRAP);
    c.set_reg(13, STACK_TOP);
    c
}

/// Loads ARM code at CODE and points PC at it in ARM state.
pub fn arm(c: &mut Core, code: &[u32]) {
    for (i, &w) in code.iter().enumerate() {
        w32(c, CODE + 4 * i as u32, w);
    }
    c.set_reg(15, CODE);
    c.set_cpsr(c.cpsr() & !CPSR_T);
}

/// Loads Thumb code at CODE and points PC at it in Thumb state.
pub fn thumb(c: &mut Core, code: &[u16]) {
    for (i, &h) in code.iter().enumerate() {
        w16(c, CODE + 2 * i as u32, h);
    }
    c.set_reg(15, CODE);
    c.set_cpsr(c.cpsr() | CPSR_T);
}

/// New core running the given ARM code for exactly code.len() instructions; asserts the budget ran out.
pub fn run_arm(code: &[u32]) -> Core {
    let mut c = setup();
    arm(&mut c, code);
    assert_eq!(c.run(code.len() as u32), EXIT_BUDGET, "exit args {:x?}", c.exit_args());
    c
}

pub fn run_thumb(code: &[u16]) -> Core {
    let mut c = setup();
    thumb(&mut c, code);
    assert_eq!(c.run(code.len() as u32), EXIT_BUDGET, "exit args {:x?}", c.exit_args());
    c
}

pub fn flags(c: &Core) -> (bool, bool, bool, bool) {
    let p = c.cpsr();
    (p & CPSR_N != 0, p & CPSR_Z != 0, p & CPSR_C != 0, p & CPSR_V != 0)
}

pub fn set_flags(c: &mut Core, n: bool, z: bool, cf: bool, v: bool) {
    let p = c.cpsr() & !(CPSR_N | CPSR_Z | CPSR_C | CPSR_V);
    c.set_cpsr(
        p | if n { CPSR_N } else { 0 } | if z { CPSR_Z } else { 0 } | if cf { CPSR_C } else { 0 } | if v { CPSR_V } else { 0 },
    );
}

// ───────────── ARM encoders (cond = AL unless noted) ─────────────

pub const AL: u32 = 0xe;
pub const LSL: u32 = 0;
pub const LSR: u32 = 1;
pub const ASR: u32 = 2;
pub const ROR: u32 = 3;

pub const AND: u32 = 0x0;
pub const EOR: u32 = 0x1;
pub const SUB: u32 = 0x2;
pub const RSB: u32 = 0x3;
pub const ADD: u32 = 0x4;
pub const ADC: u32 = 0x5;
pub const SBC: u32 = 0x6;
pub const RSC: u32 = 0x7;
pub const TST: u32 = 0x8;
pub const TEQ: u32 = 0x9;
pub const CMP: u32 = 0xa;
pub const CMN: u32 = 0xb;
pub const ORR: u32 = 0xc;
pub const MOV: u32 = 0xd;
pub const BIC: u32 = 0xe;
pub const MVN: u32 = 0xf;

/// Operand 2: rotated immediate (imm8 ror 2*rot).
pub fn op_imm(imm8: u32, rot: u32) -> u32 {
    (1 << 25) | (rot << 8) | imm8
}
/// Operand 2: Rm shifted by an immediate.
pub fn op_sh(rm: u32, typ: u32, amt: u32) -> u32 {
    (amt << 7) | (typ << 5) | rm
}
/// Operand 2: Rm shifted by Rs.
pub fn op_shr(rm: u32, typ: u32, rs: u32) -> u32 {
    (rs << 8) | (typ << 5) | (1 << 4) | rm
}
pub fn dp(op: u32, s: bool, rd: u32, rn: u32, op2: u32) -> u32 {
    (AL << 28) | (op << 21) | ((s as u32) << 20) | (rn << 16) | (rd << 12) | op2
}
pub fn cond(c: u32, insn: u32) -> u32 {
    (insn & 0x0fff_ffff) | (c << 28)
}
pub fn mov_imm(rd: u32, imm8: u32) -> u32 {
    dp(MOV, false, rd, 0, op_imm(imm8, 0))
}
/// LDR/STR (word or byte) with an immediate offset.
pub fn ldst_imm(load: bool, byte: bool, p: bool, u: bool, w: bool, rd: u32, rn: u32, off: u32) -> u32 {
    (AL << 28)
        | (1 << 26)
        | ((p as u32) << 24)
        | ((u as u32) << 23)
        | ((byte as u32) << 22)
        | ((w as u32) << 21)
        | ((load as u32) << 20)
        | (rn << 16)
        | (rd << 12)
        | off
}
/// LDR/STR (word or byte) with a shifted register offset.
pub fn ldst_reg(load: bool, byte: bool, p: bool, u: bool, w: bool, rd: u32, rn: u32, rm_sh: u32) -> u32 {
    ldst_imm(load, byte, p, u, w, rd, rn, rm_sh) | (1 << 25)
}
/// Halfword/signed transfers. sh: 1 = H, 2 = SB, 3 = SH. imm = Some(8-bit) or None (register in rm).
pub fn ldst_h(load: bool, sh: u32, p: bool, u: bool, w: bool, rd: u32, rn: u32, imm: Option<u32>, rm: u32) -> u32 {
    let (i, lo, hi) = match imm {
        Some(v) => (1, v & 0xf, (v >> 4) & 0xf),
        None => (0, rm, 0),
    };
    (AL << 28)
        | ((p as u32) << 24)
        | ((u as u32) << 23)
        | (i << 22)
        | ((w as u32) << 21)
        | ((load as u32) << 20)
        | (rn << 16)
        | (rd << 12)
        | (hi << 8)
        | (1 << 7)
        | (sh << 5)
        | (1 << 4)
        | lo
}
pub fn ldm_stm(load: bool, p: bool, u: bool, s: bool, w: bool, rn: u32, list: u32) -> u32 {
    (AL << 28)
        | (4 << 25)
        | ((p as u32) << 24)
        | ((u as u32) << 23)
        | ((s as u32) << 22)
        | ((w as u32) << 21)
        | ((load as u32) << 20)
        | (rn << 16)
        | list
}
/// B/BL from `from` to `to` (byte addresses).
pub fn b(link: bool, from: u32, to: u32) -> u32 {
    let off = (to.wrapping_sub(from).wrapping_sub(8) >> 2) & 0x00ff_ffff;
    (AL << 28) | (5 << 25) | ((link as u32) << 24) | off
}
pub fn bx(rm: u32) -> u32 {
    0xe12f_ff10 | rm
}
pub fn blx_reg(rm: u32) -> u32 {
    0xe12f_ff30 | rm
}

// ───────────── Thumb encoders ─────────────

/// BL pair from `from` to `to`.
pub fn t_bl(from: u32, to: u32) -> [u16; 2] {
    let off = to.wrapping_sub(from).wrapping_sub(4) as i32 >> 1;
    let hi = ((off >> 11) & 0x7ff) as u16;
    let lo = (off & 0x7ff) as u16;
    [0xf000 | hi, 0xf800 | lo]
}
