//! ARM data processing: every opcode, every shifter form with its carry-out, flags, conditions and PC operands.

mod common;
use common::*;

/// Runs `insn` with r1 = a, r2 = b, r3 = s and the given carry; returns (core, r0).
fn exec1(insn: u32, a: u32, b: u32, s: u32, carry: bool) -> (Core, u32) {
    let mut c = setup();
    arm(&mut c, &[insn]);
    c.set_reg(1, a);
    c.set_reg(2, b);
    c.set_reg(3, s);
    set_flags(&mut c, false, false, carry, false);
    assert_eq!(c.run(1), EXIT_BUDGET);
    let r0 = c.reg(0);
    (c, r0)
}

#[test]
fn encoder_matches_known_encodings() {
    assert_eq!(mov_imm(0, 1), 0xE3A0_0001);
    assert_eq!(dp(ADD, false, 0, 0, op_sh(1, LSL, 0)), 0xE080_0001);
    assert_eq!(bx(14), 0xE12F_FF1E);
    assert_eq!(ldm_stm(false, true, false, false, true, 13, 0x4010), 0xE92D_4010); // push {r4, lr}
}

#[test]
fn every_opcode_result() {
    let a: u32 = 0xF0F0_1234;
    let b: u32 = 0x0FF0_0011;
    let cases = [
        (AND, a & b),
        (EOR, a ^ b),
        (SUB, a.wrapping_sub(b)),
        (RSB, b.wrapping_sub(a)),
        (ADD, a.wrapping_add(b)),
        (ADC, a.wrapping_add(b).wrapping_add(1)),
        (SBC, a.wrapping_sub(b)),
        (RSC, b.wrapping_sub(a)),
        (ORR, a | b),
        (MOV, b),
        (BIC, a & !b),
        (MVN, !b),
    ];
    for (op, want) in cases {
        let (_, r0) = exec1(dp(op, false, 0, 1, op_sh(2, LSL, 0)), a, b, 0, true);
        assert_eq!(r0, want, "op {op:#x}");
    }
    // Carry clear: ADC adds nothing, SBC/RSC subtract one more.
    let (_, r0) = exec1(dp(ADC, false, 0, 1, op_sh(2, LSL, 0)), 5, 7, 0, false);
    assert_eq!(r0, 12);
    let (_, r0) = exec1(dp(SBC, false, 0, 1, op_sh(2, LSL, 0)), 5, 7, 0, false);
    assert_eq!(r0, 5u32.wrapping_sub(8));
    let (_, r0) = exec1(dp(RSC, false, 0, 1, op_sh(2, LSL, 0)), 5, 7, 0, false);
    assert_eq!(r0, 1);
}

#[test]
fn arithmetic_flags() {
    let adds = dp(ADD, true, 0, 1, op_sh(2, LSL, 0));
    let subs = dp(SUB, true, 0, 1, op_sh(2, LSL, 0));
    let (c, r) = exec1(adds, 0x7fff_ffff, 1, 0, false);
    assert_eq!((r, flags(&c)), (0x8000_0000, (true, false, false, true)));
    let (c, r) = exec1(adds, 0xffff_ffff, 1, 0, false);
    assert_eq!((r, flags(&c)), (0, (false, true, true, false)));
    let (c, r) = exec1(adds, 0x8000_0000, 0x8000_0000, 0, false);
    assert_eq!((r, flags(&c)), (0, (false, true, true, true)));
    let (c, r) = exec1(subs, 0, 1, 0, true);
    assert_eq!((r, flags(&c)), (0xffff_ffff, (true, false, false, false)));
    let (c, r) = exec1(subs, 5, 5, 0, false);
    assert_eq!((r, flags(&c)), (0, (false, true, true, false)));
    let (c, r) = exec1(subs, 0x8000_0000, 1, 0, false);
    assert_eq!((r, flags(&c)), (0x7fff_ffff, (false, false, true, true)));
    // ADCS with carry in producing carry out only through the carry.
    let (c, r) = exec1(dp(ADC, true, 0, 1, op_sh(2, LSL, 0)), 0xffff_ffff, 0, 0, true);
    assert_eq!((r, flags(&c)), (0, (false, true, true, false)));
    // SBCS 0 - 0 - 1 borrows.
    let (c, r) = exec1(dp(SBC, true, 0, 1, op_sh(2, LSL, 0)), 0, 0, 0, false);
    assert_eq!((r, flags(&c)), (0xffff_ffff, (true, false, false, false)));
    // RSBS r0, r1, #0 (NEG): 0 - 0 sets C.
    let (c, r) = exec1(dp(RSB, true, 0, 1, op_imm(0, 0)), 0, 0, 0, false);
    assert_eq!((r, flags(&c)), (0, (false, true, true, false)));
}

#[test]
fn compare_ops_only_set_flags() {
    let mut c = setup();
    arm(&mut c, &[
        dp(CMP, true, 0, 1, op_sh(2, LSL, 0)),
        dp(CMN, true, 0, 1, op_sh(2, LSL, 0)),
        dp(TST, true, 0, 1, op_sh(2, LSL, 0)),
        dp(TEQ, true, 0, 1, op_sh(1, LSL, 0)),
    ]);
    c.set_reg(0, 0x55);
    c.set_reg(1, 3);
    c.set_reg(2, 0xffff_fffd); // -3
    c.run(1);
    assert_eq!(flags(&c), (false, false, false, false)); // 3 - (-3) = 6 with borrow
    c.run(1);
    assert_eq!(flags(&c), (false, true, true, false)); // 3 + -3 = 0, carry out
    c.run(1);
    assert_eq!(flags(&c), (false, false, true, false)); // 3 & -3 = 1, C from shifter (LSL #0 keeps C)
    c.run(1);
    assert!(flags(&c).1); // r1 ^ r1 = 0
    assert_eq!(c.reg(0), 0x55);
}

#[test]
fn logical_s_keeps_v_and_takes_shifter_carry() {
    let mut c = setup();
    arm(&mut c, &[dp(AND, true, 0, 1, op_sh(2, LSR, 1))]);
    c.set_reg(1, 0xffff_ffff);
    c.set_reg(2, 0x8000_0001);
    set_flags(&mut c, false, true, false, true);
    c.run(1);
    assert_eq!(c.reg(0), 0x4000_0000);
    assert_eq!(flags(&c), (false, false, true, true));
}

#[test]
fn immediate_rotation_and_carry() {
    // MOVS r0, #0xff ror 8 -> 0xff000000, C = bit 31 of the result.
    let (c, r) = exec1(dp(MOV, true, 0, 0, op_imm(0xff, 4)), 0, 0, 0, false);
    assert_eq!((r, flags(&c)), (0xff00_0000, (true, false, true, false)));
    // MOVS r0, #1 (rotation 0) keeps C.
    let (c, _) = exec1(dp(MOV, true, 0, 0, op_imm(1, 0)), 0, 0, 0, true);
    assert!(flags(&c).2);
    // #0x3f0 ror 2*15 = 0x3f << 2 rotated: imm8 0xfc ror 30 = 0x3f0.
    let (_, r) = exec1(dp(MOV, false, 0, 0, op_imm(0xfc, 15)), 0, 0, 0, false);
    assert_eq!(r, 0x3f0);
}

/// MOVS r0, r2, <shift> with r2 = v; returns (r0, C).
fn shifted(op2: u32, v: u32, s: u32, carry: bool) -> (u32, bool) {
    let (c, r) = exec1(dp(MOV, true, 0, 0, op2), 0, v, s, carry);
    (r, flags(&c).2)
}

#[test]
fn shift_by_immediate_edges() {
    let v = 0x8000_0001;
    assert_eq!(shifted(op_sh(2, LSL, 0), v, 0, true), (v, true));
    assert_eq!(shifted(op_sh(2, LSL, 0), v, 0, false), (v, false));
    assert_eq!(shifted(op_sh(2, LSL, 1), v, 0, false), (2, true));
    assert_eq!(shifted(op_sh(2, LSL, 31), v, 0, true), (0x8000_0000, false));
    assert_eq!(shifted(op_sh(2, LSR, 1), v, 0, false), (0x4000_0000, true));
    assert_eq!(shifted(op_sh(2, LSR, 0), v, 0, false), (0, true)); // LSR #32
    assert_eq!(shifted(op_sh(2, LSR, 0), 0x7fff_ffff, 0, true), (0, false));
    assert_eq!(shifted(op_sh(2, ASR, 4), 0x8000_0010, 0, false), (0xf800_0001, false));
    assert_eq!(shifted(op_sh(2, ASR, 0), v, 0, false), (0xffff_ffff, true)); // ASR #32
    assert_eq!(shifted(op_sh(2, ASR, 0), 0x7fff_ffff, 0, true), (0, false));
    assert_eq!(shifted(op_sh(2, ROR, 4), 0x0000_0018, 0, false), (0x8000_0001, true));
    assert_eq!(shifted(op_sh(2, ROR, 0), 2, 0, true), (0x8000_0001, false)); // RRX
    assert_eq!(shifted(op_sh(2, ROR, 0), 3, 0, false), (1, true));
}

#[test]
fn shift_by_register_edges() {
    let v = 0x8000_0001;
    // Only the bottom byte of Rs counts; 0 keeps value and carry.
    assert_eq!(shifted(op_shr(2, LSL, 3), v, 0x100, true), (v, true));
    assert_eq!(shifted(op_shr(2, ROR, 3), v, 0, false), (v, false));
    assert_eq!(shifted(op_shr(2, LSL, 3), v, 1, false), (2, true));
    assert_eq!(shifted(op_shr(2, LSL, 3), v, 32, false), (0, true));
    assert_eq!(shifted(op_shr(2, LSL, 3), v, 33, true), (0, false));
    assert_eq!(shifted(op_shr(2, LSL, 3), v, 255, true), (0, false));
    assert_eq!(shifted(op_shr(2, LSR, 3), v, 31, false), (1, false));
    assert_eq!(shifted(op_shr(2, LSR, 3), v, 32, false), (0, true));
    assert_eq!(shifted(op_shr(2, LSR, 3), v, 40, true), (0, false));
    assert_eq!(shifted(op_shr(2, ASR, 3), v, 31, false), (0xffff_ffff, false));
    assert_eq!(shifted(op_shr(2, ASR, 3), v, 32, false), (0xffff_ffff, true));
    assert_eq!(shifted(op_shr(2, ASR, 3), 0x7fff_ffff, 200, true), (0, false));
    assert_eq!(shifted(op_shr(2, ROR, 3), v, 32, false), (v, true));
    assert_eq!(shifted(op_shr(2, ROR, 3), 0x7fff_fffe, 64, true), (0x7fff_fffe, false));
    assert_eq!(shifted(op_shr(2, ROR, 3), 0x18, 36, false), (0x8000_0001, true));
    assert_eq!(shifted(op_shr(2, ROR, 3), 0x18, 0x104, false), (0x8000_0001, true));
}

#[test]
fn conditions() {
    // (cond, N, Z, C, V, passes)
    let table = [
        (0x0, false, true, false, false, true),
        (0x0, false, false, false, false, false),
        (0x1, false, false, false, false, true),
        (0x2, false, false, true, false, true),
        (0x3, false, false, true, false, false),
        (0x4, true, false, false, false, true),
        (0x5, true, false, false, false, false),
        (0x6, false, false, false, true, true),
        (0x7, false, false, false, true, false),
        (0x8, false, false, true, false, true),
        (0x8, false, true, true, false, false),
        (0x9, false, true, true, false, true),
        (0x9, false, false, true, false, false),
        (0xa, true, false, false, true, true),
        (0xa, true, false, false, false, false),
        (0xb, true, false, false, false, true),
        (0xc, false, false, false, false, true),
        (0xc, false, true, false, false, false),
        (0xd, false, true, false, false, true),
        (0xd, true, false, false, true, false),
        (0xe, false, false, false, false, true),
    ];
    for (cc, n, z, cf, v, pass) in table {
        let mut c = setup();
        arm(&mut c, &[cond(cc, mov_imm(0, 1))]);
        set_flags(&mut c, n, z, cf, v);
        assert_eq!(c.run(1), EXIT_BUDGET);
        assert_eq!(c.reg(0) == 1, pass, "cond {cc:#x}");
        assert_eq!(c.reg(15), CODE + 4);
        assert_eq!(c.insn_count(), 1, "a skipped instruction still counts");
    }
}

#[test]
fn pc_operands() {
    // ADD r0, pc, #0 -> instruction + 8; MOV r1, pc -> + 8.
    let c = run_arm(&[dp(ADD, false, 0, 15, op_imm(0, 0)), dp(MOV, false, 1, 0, op_sh(15, LSL, 0))]);
    assert_eq!(c.reg(0), CODE + 8);
    assert_eq!(c.reg(1), CODE + 4 + 8);
    // With a register-specified shift PC reads as + 12 (both as Rn and as Rm).
    let mut c = setup();
    arm(&mut c, &[dp(ADD, false, 0, 15, op_shr(4, LSL, 5)), dp(ADD, false, 1, 4, op_shr(15, LSL, 5))]);
    c.set_reg(4, 0);
    c.set_reg(5, 0);
    c.run(2);
    assert_eq!(c.reg(0), CODE + 12);
    assert_eq!(c.reg(1), CODE + 4 + 12);
}

#[test]
fn data_processing_writes_to_pc() {
    // MOV pc, r0 branches without interworking; ADD pc, pc, #4 skips one instruction.
    let mut c = setup();
    arm(&mut c, &[dp(MOV, false, 15, 0, op_sh(0, LSL, 0))]);
    c.set_reg(0, CODE + 0x101);
    c.run(1);
    assert_eq!(c.reg(15), CODE + 0x100);
    assert_eq!(c.cpsr() & CPSR_T, 0);
    let c = run_arm(&[dp(ADD, false, 15, 15, op_imm(4, 0))]);
    assert_eq!(c.reg(15), CODE + 12);
    // MOVS pc, r0 in user mode: no SPSR, the flags follow the result.
    let mut c = setup();
    arm(&mut c, &[dp(MOV, true, 15, 0, op_sh(0, LSL, 0))]);
    c.set_reg(0, 0x8000_0000 | CODE);
    c.set_pte(0x8000_0000 | CODE, 0);
    c.run(1);
    assert_eq!(c.reg(15), 0x8000_0000 | CODE);
    assert!(flags(&c).0);
}
