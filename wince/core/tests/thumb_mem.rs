//! Thumb loads and stores, PUSH/POP and LDMIA/STMIA.

mod common;
use common::*;

fn t_ls_reg(op: u16, rd: u16, rb: u16, ro: u16) -> u16 {
    0x5000 | (op << 9) | (ro << 6) | (rb << 3) | rd
}

#[test]
fn register_offset_forms() {
    let mut c = setup();
    thumb(&mut c, &[
        t_ls_reg(0, 0, 1, 2), // STR r0, [r1, r2]
        t_ls_reg(1, 0, 1, 3), // STRH r0, [r1, r3]
        t_ls_reg(2, 0, 1, 4), // STRB r0, [r1, r4]
        t_ls_reg(3, 5, 1, 4), // LDRSB r5, [r1, r4]
        t_ls_reg(4, 6, 1, 2), // LDR r6, [r1, r2]
        t_ls_reg(5, 7, 1, 3), // LDRH r7, [r1, r3]
        t_ls_reg(6, 5, 1, 2), // LDRB r5, [r1, r2]  (after LDRSB)
        t_ls_reg(7, 7, 1, 3), // LDRSH r7, [r1, r3]
    ]);
    c.set_reg(0, 0x1234_8786);
    c.set_reg(1, DATA);
    c.set_reg(2, 0x10);
    c.set_reg(3, 0x20);
    c.set_reg(4, 0x30);
    c.run(4);
    assert_eq!(r32(&mut c, DATA + 0x10), 0x1234_8786);
    assert_eq!(r32(&mut c, DATA + 0x20), 0x8786);
    assert_eq!(r32(&mut c, DATA + 0x30), 0x86);
    assert_eq!(c.reg(5), 0xffff_ff86);
    c.run(2);
    assert_eq!((c.reg(6), c.reg(7)), (0x1234_8786, 0x8786));
    c.run(2);
    assert_eq!((c.reg(5), c.reg(7)), (0x86, 0xffff_8786));
}

#[test]
fn immediate_offset_forms() {
    let mut c = setup();
    thumb(&mut c, &[
        0x6048, // STR r0, [r1, #4]
        0x7208, // STRB r0, [r1, #8]
        0x8188, // STRH r0, [r1, #12]
        0x684a, // LDR r2, [r1, #4]
        0x7a0b, // LDRB r3, [r1, #8]
        0x898c, // LDRH r4, [r1, #12]
        0x9001, // STR r0, [sp, #4]
        0x9d01, // LDR r5, [sp, #4]
        0x6849, // LDR r1, [r1, #4]  (base = destination)
    ]);
    c.set_reg(0, 0xA1B2_C3D4);
    c.set_reg(1, DATA);
    c.set_reg(13, STACK_TOP - 0x100);
    c.run(9);
    assert_eq!(r32(&mut c, DATA + 4), 0xA1B2_C3D4);
    assert_eq!(r32(&mut c, DATA + 8), 0xD4);
    assert_eq!(r32(&mut c, DATA + 12), 0xC3D4);
    assert_eq!([c.reg(2), c.reg(3), c.reg(4)], [0xA1B2_C3D4, 0xD4, 0xC3D4]);
    assert_eq!(r32(&mut c, STACK_TOP - 0xFC), 0xA1B2_C3D4);
    assert_eq!(c.reg(5), 0xA1B2_C3D4);
    assert_eq!(c.reg(1), 0xA1B2_C3D4);
}

#[test]
fn unaligned_word_and_halfword() {
    let mut c = setup();
    thumb(&mut c, &[t_ls_reg(4, 0, 1, 2), t_ls_reg(5, 3, 1, 2), t_ls_reg(0, 4, 1, 2)]);
    c.set_reg(1, DATA);
    c.set_reg(2, 0x3);
    c.set_reg(4, 0x5566_7788);
    w32(&mut c, DATA, 0x4433_2211);
    c.run(2);
    assert_eq!(c.reg(0), 0x3322_1144);
    assert_eq!(c.reg(3), 0x4433, "LDRH aligns down");
    c.run(1);
    assert_eq!(r32(&mut c, DATA), 0x5566_7788, "STR aligns down");
}

#[test]
fn push_pop_and_sp_adjust() {
    let mut c = setup();
    thumb(&mut c, &[
        0xb082, // SUB sp, #8
        0xb513, // PUSH {r0, r1, r4, lr}
        0xbc0c, // POP {r2, r3}
        0xbd30, // POP {r4, r5, pc}
    ]);
    c.set_reg(0, 10);
    c.set_reg(1, 11);
    c.set_reg(4, 14);
    c.set_reg(14, CODE + 0x101);
    c.run(2);
    let sp = STACK_TOP - 8 - 16;
    assert_eq!(c.reg(13), sp);
    assert_eq!([r32(&mut c, sp), r32(&mut c, sp + 4), r32(&mut c, sp + 8), r32(&mut c, sp + 12)], [10, 11, 14, CODE + 0x101]);
    c.run(1);
    assert_eq!((c.reg(2), c.reg(3)), (10, 11));
    c.run(1);
    assert_eq!((c.reg(4), c.reg(5)), (14, CODE + 0x101));
    // POP {pc} would have popped the word above the pushed registers; check interworking instead with a fresh POP.
    let mut c = setup();
    thumb(&mut c, &[0xbd00, 0x0000]); // POP {pc}
    c.set_reg(13, STACK_TOP - 4);
    w32(&mut c, STACK_TOP - 4, CODE + 0x200);
    c.run(1);
    assert_eq!((c.reg(15), c.cpsr() & CPSR_T, c.reg(13)), (CODE + 0x200, 0, STACK_TOP), "POP {{pc}} to ARM");
    let mut c = setup();
    thumb(&mut c, &[0xbd00]);
    c.set_reg(13, STACK_TOP - 4);
    w32(&mut c, STACK_TOP - 4, CODE + 0x201);
    c.run(1);
    assert_eq!((c.reg(15), c.cpsr() & CPSR_T), (CODE + 0x200, CPSR_T));
    // ADD sp, #imm7*4.
    let c = run_thumb(&[0xb07f]);
    assert_eq!(c.reg(13), STACK_TOP + 0x1fc);
}

#[test]
fn ldmia_stmia() {
    let mut c = setup();
    thumb(&mut c, &[
        0xc00e, // STMIA r0!, {r1, r2, r3}
        0xc870, // LDMIA r0!, {r4, r5, r6}
        0xc903, // LDMIA r1!, {r0, r1}  (base in list: loaded value wins)
        0xc205, // STMIA r2!, {r0, r2}  (base not lowest: new base stored)
    ]);
    c.set_reg(0, DATA);
    c.set_reg(1, 1);
    c.set_reg(2, 2);
    c.set_reg(3, 3);
    c.run(1);
    assert_eq!(c.reg(0), DATA + 12);
    assert_eq!([r32(&mut c, DATA), r32(&mut c, DATA + 4), r32(&mut c, DATA + 8)], [1, 2, 3]);
    w32(&mut c, DATA + 12, 4);
    w32(&mut c, DATA + 16, 5);
    w32(&mut c, DATA + 20, 6);
    c.run(1);
    assert_eq!([c.reg(4), c.reg(5), c.reg(6), c.reg(0)], [4, 5, 6, DATA + 24]);
    c.set_reg(1, DATA);
    c.run(1);
    assert_eq!((c.reg(0), c.reg(1)), (1, 2));
    c.set_reg(2, DATA + 0x40);
    c.run(1);
    assert_eq!(r32(&mut c, DATA + 0x44), DATA + 0x48);
    assert_eq!(c.reg(2), DATA + 0x48);
}
