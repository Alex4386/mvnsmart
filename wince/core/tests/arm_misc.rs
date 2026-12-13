//! ARM branches, interworking, multiplies, status register access, CLZ and the exception-raising instructions.

mod common;
use common::*;

fn mul(acc: bool, s: bool, rd: u32, rm: u32, rs: u32, rn: u32) -> u32 {
    0xe000_0090 | ((acc as u32) << 21) | ((s as u32) << 20) | (rd << 16) | (rn << 12) | (rs << 8) | rm
}
fn mull(signed: bool, acc: bool, s: bool, hi: u32, lo: u32, rm: u32, rs: u32) -> u32 {
    0xe080_0090 | ((signed as u32) << 22) | ((acc as u32) << 21) | ((s as u32) << 20) | (hi << 16) | (lo << 12) | (rs << 8) | rm
}

#[test]
fn branches() {
    // B forward over one instruction; BL records the return address; B backwards.
    let mut c = setup();
    arm(&mut c, &[b(false, CODE, CODE + 8), mov_imm(0, 1), b(true, CODE + 8, CODE + 0x100)]);
    c.run(2);
    assert_eq!(c.reg(0), 0);
    assert_eq!(c.reg(14), CODE + 12);
    assert_eq!(c.reg(15), CODE + 0x100);
    w32(&mut c, CODE + 0x100, b(false, CODE + 0x100, CODE + 4));
    c.run(2);
    assert_eq!(c.reg(0), 1);
}

#[test]
fn bx_and_blx_interwork() {
    let mut c = setup();
    arm(&mut c, &[bx(0)]);
    c.set_reg(0, CODE + 0x21);
    c.run(1);
    assert_eq!((c.reg(15), c.cpsr() & CPSR_T), (CODE + 0x20, CPSR_T));
    // BLX r14 reads the old LR before it writes the new one.
    let mut c = setup();
    arm(&mut c, &[blx_reg(14)]);
    c.set_reg(14, CODE + 0x41);
    c.run(1);
    assert_eq!((c.reg(15), c.reg(14), c.cpsr() & CPSR_T), (CODE + 0x40, CODE + 4, CPSR_T));
    // BX to an even address stays in / returns to ARM.
    let mut c = setup();
    arm(&mut c, &[bx(1)]);
    c.set_reg(1, CODE + 0x80);
    c.run(1);
    assert_eq!((c.reg(15), c.cpsr() & CPSR_T), (CODE + 0x80, 0));
    // BX pc: reads instruction + 8.
    let c = run_arm(&[bx(15)]);
    assert_eq!((c.reg(15), c.cpsr() & CPSR_T), (CODE + 8, 0));
}

#[test]
fn blx_immediate() {
    // BLX #off with H = 1 targets CODE + 8 + 0x3e*4 + 2 = CODE + 0x102 in Thumb state.
    let c = run_arm(&[0xfb00_003e]);
    assert_eq!((c.reg(15), c.reg(14), c.cpsr() & CPSR_T), (CODE + 0x102, CODE + 4, CPSR_T));
}

#[test]
fn multiplies() {
    let mut c = setup();
    arm(&mut c, &[
        mul(false, false, 0, 1, 2, 0),
        mul(true, false, 3, 1, 2, 4),
        mull(false, false, false, 6, 5, 7, 7),
        mull(true, false, false, 9, 8, 7, 7),
        mull(true, false, false, 11, 10, 12, 1),
    ]);
    c.set_reg(1, 0x1234_5678);
    c.set_reg(2, 0x9abc_def0);
    c.set_reg(4, 5);
    c.set_reg(7, 0xffff_ffff);
    c.set_reg(12, 0x8000_0000);
    c.set_reg(1, 0x1234_5678);
    c.run(2);
    assert_eq!(c.reg(0), 0x1234_5678u32.wrapping_mul(0x9abc_def0));
    assert_eq!(c.reg(3), 0x1234_5678u32.wrapping_mul(0x9abc_def0).wrapping_add(5));
    c.run(2);
    assert_eq!((c.reg(6), c.reg(5)), (0xffff_fffe, 1), "UMULL");
    assert_eq!((c.reg(9), c.reg(8)), (0, 1), "SMULL -1 * -1");
    c.set_reg(1, 2);
    c.run(1);
    assert_eq!((c.reg(11), c.reg(10)), (0xffff_ffff, 0), "SMULL 0x80000000 * 2");

    // UMLAL and SMLAL accumulate into RdHi:RdLo; the S forms set N and Z from 64 bits, C/V unchanged.
    let mut c = setup();
    arm(&mut c, &[mull(false, true, true, 1, 0, 2, 3), mull(true, true, true, 5, 4, 6, 7), mul(false, true, 8, 9, 9, 0)]);
    c.set_reg(0, 0xffff_ffff);
    c.set_reg(1, 0);
    c.set_reg(2, 1);
    c.set_reg(3, 1);
    c.set_reg(4, 1);
    c.set_reg(5, 0);
    c.set_reg(6, 0xffff_ffff);
    c.set_reg(7, 1);
    c.set_reg(9, 0x10000);
    set_flags(&mut c, false, false, true, true);
    c.run(1);
    assert_eq!((c.reg(1), c.reg(0)), (1, 0));
    assert_eq!(flags(&c), (false, false, true, true));
    c.run(1);
    assert_eq!((c.reg(5), c.reg(4)), (0, 0), "1 + (-1 * 1) = 0");
    assert_eq!(flags(&c), (false, true, true, true));
    c.run(1);
    assert_eq!(c.reg(8), 0);
    assert!(flags(&c).1, "MULS 0x10000 * 0x10000 = 0 (32-bit)");
}

#[test]
fn mrs_msr_flags_only() {
    let mut c = setup();
    arm(&mut c, &[
        0xe328_f20f,          // MSR CPSR_f, #0xf0000000
        0xe10f_0000,          // MRS r0, CPSR
        0xe121_f001,          // MSR CPSR_c, r1 (ignored in user mode)
        0xe128_f002,          // MSR CPSR_f, r2
        0xe14f_3000,          // MRS r3, SPSR (no SPSR: reads CPSR)
        0xe168_f001,          // MSR SPSR_f, r1 (ignored)
    ]);
    c.set_reg(1, 0x1f | CPSR_T);
    c.set_reg(2, CPSR_Z | 0xff);
    c.run(6);
    assert_eq!(c.reg(0), 0xf000_0000 | CPSR_MODE_USER);
    assert_eq!(c.cpsr(), CPSR_Z | CPSR_MODE_USER);
    assert_eq!(c.reg(3), CPSR_Z | CPSR_MODE_USER);
}

#[test]
fn clz() {
    let clz = |rd: u32, rm: u32| 0xe16f_0f10 | (rd << 12) | rm;
    let mut c = setup();
    arm(&mut c, &[clz(0, 1), clz(2, 3), clz(4, 5)]);
    c.set_reg(1, 0);
    c.set_reg(3, 0x0001_0000);
    c.set_reg(5, 0x8000_0000);
    c.run(3);
    assert_eq!([c.reg(0), c.reg(2), c.reg(4)], [32, 15, 0]);
}

#[test]
fn swi_bkpt_undef_leave_pc_on_the_instruction() {
    let cases = [
        (0xef12_3456, EXIT_SWI, 0x12_3456),
        (0xe120_0071, EXIT_BKPT, 0xe120_0071),
        (0xee07_0f9a, EXIT_UNDEF, 0xee07_0f9a), // MCR p15
        (0xed90_0000, EXIT_UNDEF, 0xed90_0000), // LDC
        (0xee00_0000, EXIT_UNDEF, 0xee00_0000), // CDP
        (0xe7f0_00f0, EXIT_UNDEF, 0xe7f0_00f0), // architecturally undefined
        (0xe1c0_00d0, EXIT_UNDEF, 0xe1c0_00d0), // LDRD (ARMv5TE)
        (0xe700_0010, EXIT_UNDEF, 0xe700_0010), // media space
    ];
    for (insn, exit, arg1) in cases {
        let mut c = setup();
        arm(&mut c, &[mov_imm(0, 1), insn]);
        set_flags(&mut c, true, false, true, false);
        assert_eq!(c.run(10), exit, "{insn:#x}");
        assert_eq!(c.exit_args(), (CODE + 4, arg1));
        assert_eq!(c.reg(15), CODE + 4);
        assert_eq!(c.insn_count(), 1);
        assert_eq!(flags(&c), (true, false, true, false));
        // Re-running stops again at the same place.
        assert_eq!(c.run(10), exit);
        assert_eq!(c.insn_count(), 1);
    }
    // A failing condition skips the SWI.
    let c = run_arm(&[cond(0x0, 0xef00_0001)]);
    assert_eq!(c.reg(15), CODE + 4);
}

#[test]
fn pld_is_a_nop() {
    let c = run_arm(&[0xf5d0_f000, mov_imm(0, 3)]);
    assert_eq!(c.reg(0), 3);
}
