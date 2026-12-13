//! ARM loads and stores: addressing modes, writeback, halfword/signed forms, unaligned behaviour, LDM/STM, SWP.

mod common;
use common::*;

fn core_with(code: &[u32]) -> Core {
    let mut c = setup();
    arm(&mut c, code);
    c
}

#[test]
fn ldr_str_addressing_modes() {
    // STR r0, [r1, #4]; STR r0, [r1, #-4]!; STR r0, [r2], #8; LDR r3, [r1, r4, LSL #2]; LDR r5, [r1, -r4]
    let mut c = core_with(&[
        ldst_imm(false, false, true, true, false, 0, 1, 4),
        ldst_imm(false, false, true, false, true, 0, 1, 4),
        ldst_imm(false, false, false, true, false, 0, 2, 8),
        ldst_reg(true, false, true, true, false, 3, 1, op_sh(4, LSL, 2)),
        ldst_reg(true, false, true, false, false, 5, 1, op_sh(4, LSL, 0)),
    ]);
    c.set_reg(0, 0xAABB_CCDD);
    c.set_reg(1, DATA + 0x100);
    c.set_reg(2, DATA + 0x200);
    c.set_reg(4, 1);
    w32(&mut c, DATA + 0x100, 0x1111_1111);
    w32(&mut c, DATA + 0xF8, 0x4433_2211);
    assert_eq!(c.run(5), EXIT_BUDGET);
    assert_eq!(r32(&mut c, DATA + 0x104), 0xAABB_CCDD);
    assert_eq!(r32(&mut c, DATA + 0xFC), 0xAABB_CCDD);
    assert_eq!(c.reg(1), DATA + 0xFC, "pre-indexed writeback");
    assert_eq!(r32(&mut c, DATA + 0x200), 0xAABB_CCDD);
    assert_eq!(c.reg(2), DATA + 0x208, "post-indexed writeback");
    assert_eq!(c.reg(3), 0x1111_1111); // [0xFC + 4]
    assert_eq!(c.reg(5), 0x3322_1144); // [0xFB]: the word at 0xF8 rotated by 24
}

#[test]
fn unaligned_ldr_rotates_and_str_aligns() {
    let mut c = core_with(&[
        ldst_imm(true, false, true, true, false, 0, 1, 1),
        ldst_imm(true, false, true, true, false, 2, 1, 2),
        ldst_imm(true, false, true, true, false, 3, 1, 3),
        ldst_imm(false, false, true, true, false, 4, 1, 0x13),
        ldst_imm(true, true, true, true, false, 5, 1, 3),
    ]);
    c.set_reg(1, DATA);
    c.set_reg(4, 0xCAFE_BABE);
    w32(&mut c, DATA, 0x4433_2211);
    c.run(5);
    assert_eq!(c.reg(0), 0x1144_3322);
    assert_eq!(c.reg(2), 0x2211_4433);
    assert_eq!(c.reg(3), 0x3322_1144);
    assert_eq!(r32(&mut c, DATA + 0x10), 0xCAFE_BABE);
    assert_eq!(c.reg(5), 0x44);
}

#[test]
fn byte_and_halfword_transfers() {
    let mut c = core_with(&[
        ldst_imm(false, true, true, true, false, 0, 1, 1),                 // STRB r0, [r1, #1]
        ldst_h(false, 1, true, true, false, 0, 1, Some(4), 0),             // STRH r0, [r1, #4]
        ldst_h(true, 1, true, true, false, 2, 1, Some(4), 0),              // LDRH r2, [r1, #4]
        ldst_h(true, 2, true, true, false, 3, 1, Some(1), 0),              // LDRSB r3, [r1, #1]
        ldst_h(true, 3, true, true, false, 4, 1, Some(4), 0),              // LDRSH r4, [r1, #4]
        ldst_h(true, 3, true, true, false, 5, 1, Some(5), 0),              // LDRSH r5, [r1, #5] (aligns down)
        ldst_h(true, 1, false, true, false, 6, 1, None, 7),                // LDRH r6, [r1], r7
        ldst_h(false, 1, true, false, true, 0, 8, Some(0x12), 0),          // STRH r0, [r8, #-0x12]!
        ldst_h(false, 1, true, true, false, 0, 1, Some(0x21), 0),          // STRH r0, [r1, #0x21] (aligns down)
    ]);
    c.set_reg(0, 0x1234_8786);
    c.set_reg(1, DATA);
    c.set_reg(7, 0x40);
    c.set_reg(8, DATA + 0x112);
    c.run(9);
    assert_eq!(r8(&mut c, DATA + 1), 0x86);
    assert_eq!(r32(&mut c, DATA + 4), 0x8786);
    assert_eq!(c.reg(2), 0x8786);
    assert_eq!(c.reg(3), 0xffff_ff86);
    assert_eq!(c.reg(4), 0xffff_8786);
    assert_eq!(c.reg(5), 0xffff_8786);
    assert_eq!(c.reg(6), 0x8600, "LDRH [r1] reads bytes 0..1");
    assert_eq!(c.reg(1), DATA + 0x40);
    assert_eq!(c.reg(8), DATA + 0x100);
    assert_eq!(r32(&mut c, DATA + 0x100), 0x8786);
    assert_eq!(r32(&mut c, DATA + 0x60), 0x8786);
}

#[test]
fn pc_relative_load_and_store_pc() {
    // LDR r0, [pc, #4] at CODE reads CODE + 12; STR pc, [r1] stores the instruction address + 12.
    let mut c = core_with(&[
        ldst_imm(true, false, true, true, false, 0, 15, 4),
        ldst_imm(false, false, true, true, false, 15, 1, 0),
        0,
        0xDEAD_BEEF,
    ]);
    c.set_reg(1, DATA);
    c.run(2);
    assert_eq!(c.reg(0), 0xDEAD_BEEF);
    assert_eq!(r32(&mut c, DATA), CODE + 4 + 12);
}

#[test]
fn ldr_pc_interworks() {
    let mut c = core_with(&[ldst_imm(true, false, true, true, false, 15, 1, 0)]);
    c.set_reg(1, DATA);
    w32(&mut c, DATA, CODE + 0x41);
    c.run(1);
    assert_eq!(c.reg(15), CODE + 0x40);
    assert_ne!(c.cpsr() & CPSR_T, 0);
}

#[test]
fn ldr_loaded_value_wins_over_writeback() {
    let mut c = core_with(&[ldst_imm(true, false, false, true, false, 1, 1, 4)]); // LDR r1, [r1], #4
    c.set_reg(1, DATA);
    w32(&mut c, DATA, 0x5555);
    c.run(1);
    assert_eq!(c.reg(1), 0x5555);
}

#[test]
fn ldm_stm_all_modes() {
    // (P, U, start offset relative to base, base change)
    let modes = [(false, true, 0i32, 12i32), (true, true, 4, 12), (false, false, -8, -12), (true, false, -12, -12)];
    for (p, u, start, delta) in modes {
        let base = DATA + 0x100;
        let mut c = core_with(&[ldm_stm(false, p, u, false, true, 0, 0b1110), ldm_stm(true, p, u, false, true, 0, 0b111_0000)]);
        c.set_reg(0, base);
        c.set_reg(1, 11);
        c.set_reg(2, 22);
        c.set_reg(3, 33);
        c.run(1);
        let s = base.wrapping_add(start as u32);
        assert_eq!([r32(&mut c, s), r32(&mut c, s + 4), r32(&mut c, s + 8)], [11, 22, 33], "P={p} U={u}");
        assert_eq!(c.reg(0), base.wrapping_add(delta as u32));
        // Load back with the same mode from the original base.
        c.set_reg(0, base);
        c.run(1);
        assert_eq!([c.reg(4), c.reg(5), c.reg(6)], [11, 22, 33]);
        assert_eq!(c.reg(0), base.wrapping_add(delta as u32));
    }
}

#[test]
fn ldm_stm_base_in_list_and_pc() {
    // STMIA r1!, {r0, r1}: r1 is not the lowest -> the written-back value is stored.
    let mut c = core_with(&[ldm_stm(false, false, true, false, true, 1, 0b11)]);
    c.set_reg(0, 7);
    c.set_reg(1, DATA);
    c.run(1);
    assert_eq!(r32(&mut c, DATA + 4), DATA + 8);
    // STMIA r0!, {r0, r1}: r0 is the lowest -> the original value is stored.
    let mut c = core_with(&[ldm_stm(false, false, true, false, true, 0, 0b11)]);
    c.set_reg(0, DATA);
    c.run(1);
    assert_eq!(r32(&mut c, DATA), DATA);
    // LDMIA r0!, {r0, r1}: the loaded value wins.
    let mut c = core_with(&[ldm_stm(true, false, true, false, true, 0, 0b11)]);
    c.set_reg(0, DATA);
    w32(&mut c, DATA, 0x99);
    c.run(1);
    assert_eq!(c.reg(0), 0x99);
    // STMDB sp!, {lr, pc} stores pc = instruction + 12; LDMIA sp!, {pc}^ (S bit ignored) interworks.
    let mut c = core_with(&[ldm_stm(false, true, false, false, true, 13, 0xc000), ldm_stm(true, false, true, true, true, 13, 0x8000)]);
    c.set_reg(14, 0x1234);
    c.run(1);
    assert_eq!(r32(&mut c, STACK_TOP - 4), CODE + 12);
    assert_eq!(r32(&mut c, STACK_TOP - 8), 0x1234);
    w32(&mut c, STACK_TOP - 8, CODE + 0x81);
    c.run(1);
    assert_eq!(c.reg(15), CODE + 0x80);
    assert_ne!(c.cpsr() & CPSR_T, 0);
    assert_eq!(c.reg(13), STACK_TOP - 4);
}

#[test]
fn ldm_empty_list_transfers_pc() {
    // ARMv4: an empty list transfers PC and moves the base by 0x40.
    let mut c = core_with(&[ldm_stm(false, false, true, false, true, 0, 0)]);
    c.set_reg(0, DATA);
    c.run(1);
    assert_eq!(r32(&mut c, DATA), CODE + 12);
    assert_eq!(c.reg(0), DATA + 0x40);
}

#[test]
fn ldm_stm_across_pages() {
    // STMIA r0, {r0-r7} and LDMIA r0, {r8-r14} with r0 three words before a page boundary.
    let mut c = core_with(&[ldm_stm(false, false, true, false, false, 0, 0xff), ldm_stm(true, false, true, false, false, 0, 0x7f00)]);
    for i in 1..8 {
        c.set_reg(i, i as u32 * 0x101);
    }
    c.set_reg(0, DATA + PAGE_SIZE - 12);
    c.run(2);
    assert_eq!(c.reg(8), DATA + PAGE_SIZE - 12);
    for i in 9..15 {
        assert_eq!(c.reg(i), (i as u32 - 8) * 0x101, "r{i}");
    }
}

#[test]
fn swp_and_swpb() {
    let swp = |byte: bool, rd: u32, rm: u32, rn: u32| 0xe100_0090 | ((byte as u32) << 22) | (rn << 16) | (rd << 12) | rm;
    let mut c = core_with(&[swp(false, 0, 1, 2), swp(true, 3, 4, 5), swp(false, 6, 6, 7)]);
    c.set_reg(1, 0xAAAA_AAAA);
    c.set_reg(2, DATA);
    c.set_reg(4, 0x1FF);
    c.set_reg(5, DATA + 0x10);
    c.set_reg(6, 0x0102_0304);
    c.set_reg(7, DATA + 0x21);
    w32(&mut c, DATA, 0x1234_5678);
    w32(&mut c, DATA + 0x10, 0x0000_00EE);
    w32(&mut c, DATA + 0x20, 0x4433_2211);
    assert_eq!(c.run(3), EXIT_BUDGET);
    assert_eq!(c.reg(0), 0x1234_5678);
    assert_eq!(r32(&mut c, DATA), 0xAAAA_AAAA);
    assert_eq!(c.reg(3), 0xEE);
    assert_eq!(r32(&mut c, DATA + 0x10), 0xFF);
    assert_eq!(c.reg(6), 0x1144_3322, "unaligned SWP rotates like LDR");
    assert_eq!(r32(&mut c, DATA + 0x20), 0x0102_0304);
}

#[test]
fn accessed_and_dirty_bits() {
    let mut c = core_with(&[ldst_imm(true, false, true, true, false, 0, 1, 0), ldst_imm(false, false, true, true, false, 0, 2, 0)]);
    c.set_reg(1, DATA);
    c.set_reg(2, DATA + PAGE_SIZE);
    let clear = |c: &mut Core, a: u32| {
        let p = c.pte(a);
        c.set_pte(a, p & !(PTE_ACCESSED | PTE_DIRTY));
    };
    clear(&mut c, DATA);
    clear(&mut c, DATA + PAGE_SIZE);
    c.run(1);
    assert_eq!(c.pte(DATA) & (PTE_ACCESSED | PTE_DIRTY), PTE_ACCESSED);
    assert_eq!(c.pte(DATA + PAGE_SIZE) & (PTE_ACCESSED | PTE_DIRTY), 0);
    c.run(1);
    assert_eq!(c.pte(DATA + PAGE_SIZE) & (PTE_ACCESSED | PTE_DIRTY), PTE_ACCESSED | PTE_DIRTY);
    assert_ne!(c.pte(CODE) & PTE_ACCESSED, 0);
    // Clearing DIRTY through set_pte drops the cached translation, so the next write sets it again.
    clear(&mut c, DATA + PAGE_SIZE);
    c.set_reg(15, CODE + 4);
    c.run(1);
    assert_ne!(c.pte(DATA + PAGE_SIZE) & PTE_DIRTY, 0);
}
