//! Thumb: every ARMv4T format plus BLX and BKPT, PC-relative quirks, BL pairs and interworking.

mod common;
use common::*;

fn t_alu(op: u16, rd: u16, rs: u16) -> u16 {
    0x4000 | (op << 6) | (rs << 3) | rd
}
fn t_hi(op: u16, rd: u16, rm: u16) -> u16 {
    0x4400 | (op << 8) | ((rd & 8) << 4) | (rm << 3) | (rd & 7)
}

#[test]
fn shift_immediate_and_flags() {
    let mut c = setup();
    thumb(&mut c, &[0x0048, 0x0811, 0x1012, 0x0019]); // LSL r0,r1,#1; LSR r1,r2,#32; ASR r2,r2,#32; LSL r1,r3,#0
    c.set_reg(1, 0x8000_0001);
    c.set_reg(2, 0x8000_0000);
    c.set_reg(3, 0);
    c.run(1);
    assert_eq!(c.reg(0), 2);
    assert_eq!(flags(&c), (false, false, true, false));
    c.run(1);
    assert_eq!((c.reg(1), flags(&c)), (0, (false, true, true, false)));
    c.run(1);
    assert_eq!((c.reg(2), flags(&c)), (0xffff_ffff, (true, false, true, false)));
    c.run(1);
    assert_eq!((c.reg(1), flags(&c)), (0, (false, true, true, false)), "LSL #0 keeps C");
}

#[test]
fn add_sub_and_immediates() {
    let mut c = setup();
    thumb(&mut c, &[
        0x1888, // ADD r0, r1, r2
        0x1a8b, // SUB r3, r1, r2
        0x1dcc, // ADD r4, r1, #7
        0x1e4d, // SUB r5, r1, #1
        0x26ff, // MOV r6, #255
        0x2eff, // CMP r6, #255
        0x3601, // ADD r6, #1
        0x3f01, // SUB r7, #1
    ]);
    c.set_reg(1, 0x7fff_ffff);
    c.set_reg(2, 1);
    c.set_reg(7, 0);
    c.run(1);
    assert_eq!((c.reg(0), flags(&c)), (0x8000_0000, (true, false, false, true)));
    c.run(1);
    assert_eq!((c.reg(3), flags(&c)), (0x7fff_fffe, (false, false, true, false)));
    c.run(2);
    assert_eq!((c.reg(4), c.reg(5)), (0x8000_0006, 0x7fff_fffe));
    set_flags(&mut c, false, false, true, true);
    c.run(1);
    assert_eq!((c.reg(6), flags(&c)), (255, (false, false, true, true)), "MOV imm keeps C and V");
    c.run(1);
    assert_eq!(flags(&c), (false, true, true, false));
    c.run(2);
    assert_eq!(c.reg(6), 256);
    assert_eq!((c.reg(7), flags(&c)), (0xffff_ffff, (true, false, false, false)));
}

#[test]
fn alu_operations() {
    let a: u32 = 0xF0F0_00FF;
    let b: u32 = 0x0000_0004;
    // (op, expected r0, expected C or None = unchanged-from-true)
    let cases: [(u16, u32); 16] = [
        (0x0, a & b),
        (0x1, a ^ b),
        (0x2, a << 4),
        (0x3, a >> 4),
        (0x4, ((a as i32) >> 4) as u32),
        (0x5, a + b + 1),
        (0x6, a - b),
        (0x7, a.rotate_right(4)),
        (0x8, a), // TST
        (0x9, 0u32.wrapping_sub(b)),
        (0xa, a), // CMP
        (0xb, a), // CMN
        (0xc, a | b),
        (0xd, a.wrapping_mul(b)),
        (0xe, a & !b),
        (0xf, !b),
    ];
    for (op, want) in cases {
        let mut c = setup();
        thumb(&mut c, &[t_alu(op, 0, 1)]);
        c.set_reg(0, a);
        c.set_reg(1, b);
        set_flags(&mut c, false, false, true, false);
        c.run(1);
        assert_eq!(c.reg(0), want, "op {op:#x}");
    }
    // Shift by register: 0 keeps C, 32 for LSL moves bit 0 into C.
    let mut c = setup();
    thumb(&mut c, &[t_alu(0x2, 0, 1), t_alu(0x2, 2, 3)]);
    c.set_reg(0, 1);
    c.set_reg(1, 0);
    c.set_reg(2, 1);
    c.set_reg(3, 32);
    set_flags(&mut c, false, false, true, false);
    c.run(1);
    assert_eq!((c.reg(0), flags(&c).2), (1, true));
    c.run(1);
    assert_eq!((c.reg(2), flags(&c)), (0, (false, true, true, false)));
    // TST/CMP/CMN/NEG flags.
    let mut c = setup();
    thumb(&mut c, &[t_alu(0x8, 0, 1), t_alu(0xa, 0, 1), t_alu(0xb, 0, 1), t_alu(0x9, 2, 1)]);
    c.set_reg(0, 1);
    c.set_reg(1, 2);
    c.run(1);
    assert!(flags(&c).1);
    c.run(1);
    assert_eq!(flags(&c), (true, false, false, false));
    c.run(1);
    assert_eq!(flags(&c), (false, false, false, false));
    c.run(1);
    assert_eq!((c.reg(2), flags(&c)), (0xffff_fffe, (true, false, false, false)));
}

#[test]
fn hi_register_operations() {
    let mut c = setup();
    thumb(&mut c, &[
        t_hi(0, 8, 0),  // ADD r8, r0
        t_hi(2, 1, 8),  // MOV r1, r8
        t_hi(1, 8, 1),  // CMP r8, r1
        t_hi(2, 2, 15), // MOV r2, pc   (at CODE + 6 -> CODE + 10)
        t_hi(0, 3, 15), // ADD r3, pc   (at CODE + 8 -> CODE + 12 + r3)
    ]);
    c.set_reg(0, 5);
    c.set_reg(8, 10);
    c.set_reg(3, 1);
    c.run(5);
    assert_eq!((c.reg(8), c.reg(1)), (15, 15));
    assert_eq!(flags(&c), (false, true, true, false));
    assert_eq!(c.reg(2), CODE + 10);
    assert_eq!(c.reg(3), CODE + 13);
    // MOV pc, r0 / ADD pc, r0 stay in Thumb and clear bit 0.
    let mut c = setup();
    thumb(&mut c, &[t_hi(2, 15, 0)]);
    c.set_reg(0, CODE + 0x41);
    c.run(1);
    assert_eq!((c.reg(15), c.cpsr() & CPSR_T), (CODE + 0x40, CPSR_T));
    let mut c = setup();
    thumb(&mut c, &[t_hi(0, 15, 0)]);
    c.set_reg(0, 0x10);
    c.run(1);
    assert_eq!(c.reg(15), CODE + 4 + 0x10);
}

#[test]
fn bx_blx_interworking() {
    let mut c = setup();
    thumb(&mut c, &[0x4700 | (1 << 3)]); // BX r1
    c.set_reg(1, CODE + 0x100);
    c.run(1);
    assert_eq!((c.reg(15), c.cpsr() & CPSR_T), (CODE + 0x100, 0));
    let mut c = setup();
    thumb(&mut c, &[0, 0x4780 | (2 << 3)]); // nop (LSL r0,r0,#0); BLX r2
    c.set_reg(2, CODE + 0x201);
    c.run(2);
    assert_eq!((c.reg(15), c.reg(14), c.cpsr() & CPSR_T), (CODE + 0x200, CODE + 5, CPSR_T));
    // BX pc at a word-aligned address: ARM at instruction + 4.
    let c = run_thumb(&[0x4778]);
    assert_eq!((c.reg(15), c.cpsr() & CPSR_T), (CODE + 4, 0));
}

#[test]
fn pc_relative_forms_are_word_aligned() {
    let mut c = setup();
    thumb(&mut c, &[
        0x0000, // nop
        0x4800, // LDR r0, [pc, #0]  at CODE+2: (CODE+6)&~3 = CODE+4
        0xa101, // ADD r1, pc, #4    at CODE+4: CODE+8+4
        0xaa02, // ADD r2, sp, #8
        0x4801, // LDR r0, [pc, #4] at CODE+8: CODE+12+4 = CODE+16 -> overwritten below
    ]);
    w32(&mut c, CODE + 16, 0xCAFE_F00D);
    c.run(2);
    assert_eq!(c.reg(0), 0xaa02_a101);
    c.run(2);
    assert_eq!(c.reg(1), CODE + 12);
    assert_eq!(c.reg(2), STACK_TOP + 8);
    c.run(1);
    assert_eq!(c.reg(0), 0xCAFE_F00D);
}

#[test]
fn branches_and_bl_pairs() {
    // BEQ forward taken / not taken, B backwards.
    let mut c = setup();
    thumb(&mut c, &[0xd000, 0x2001, 0x2102, 0x2203]); // BEQ +0 ; MOV r0,#1 ; MOV r1,#2 ; MOV r2,#3
    set_flags(&mut c, false, true, false, false);
    c.run(2);
    assert_eq!((c.reg(0), c.reg(1)), (0, 2));
    let mut c = setup();
    thumb(&mut c, &[0xd000, 0x2001]);
    c.run(2);
    assert_eq!(c.reg(0), 1);
    let mut c = setup();
    thumb(&mut c, &[0x2001, 0xe7fd]); // MOV r0,#1 ; B -6 (to CODE - 2 + ... = CODE)
    c.run(2);
    assert_eq!(c.reg(15), CODE);
    // BL forward and backward; the pair may be split across runs.
    for target in [CODE + 0x1234, CODE - 0x0e00, CODE + 0x3f_fffe] {
        let mut c = setup();
        let pair = t_bl(CODE, target);
        thumb(&mut c, &pair);
        c.run(1);
        c.run(1);
        assert_eq!(c.reg(15), target, "BL to {target:#x}");
        assert_eq!(c.reg(14), CODE + 5);
        assert_ne!(c.cpsr() & CPSR_T, 0);
    }
    // BLX suffix: to ARM, word aligned.
    let mut c = setup();
    let pair = t_bl(CODE, CODE + 0x100);
    thumb(&mut c, &[pair[0], pair[1] & !0x1000]);
    c.run(2);
    assert_eq!((c.reg(15), c.reg(14), c.cpsr() & CPSR_T), (CODE + 0x100, CODE + 5, 0));
}

#[test]
fn swi_bkpt_and_undefined() {
    for (insn, exit, arg1) in [(0xdf42u16, EXIT_SWI, 0x42), (0xbe07, EXIT_BKPT, 0xbe07), (0xde00, EXIT_UNDEF, 0xde00), (0xb100, EXIT_UNDEF, 0xb100), (0xe801, EXIT_UNDEF, 0xe801)] {
        let mut c = setup();
        thumb(&mut c, &[0x2001, insn]);
        assert_eq!(c.run(5), exit, "{insn:#x}");
        assert_eq!(c.exit_args(), (CODE + 2, arg1));
        assert_eq!(c.reg(15), CODE + 2);
        assert_ne!(c.cpsr() & CPSR_T, 0);
        assert_eq!(c.insn_count(), 1);
    }
}
