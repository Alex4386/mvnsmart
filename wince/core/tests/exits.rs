//! Run-loop exits: budget, traps, faults (and their restartability), breakpoints, instruction counting, PTE changes
//! and independent instances.

mod common;
use common::*;

/// Snapshot of everything architectural: registers, CPSR and the data pages.
fn snapshot(c: &mut Core) -> (Vec<u32>, u32, Vec<u32>) {
    let regs = (0..16).map(|i| c.reg(i)).collect();
    let mut mem = Vec::new();
    for a in (DATA..DATA + 2 * PAGE_SIZE).step_by(4) {
        mem.push(r32(c, a));
    }
    for a in (STACK_TOP - PAGE_SIZE..STACK_TOP).step_by(4) {
        mem.push(r32(c, a));
    }
    (regs, c.cpsr(), mem)
}

#[test]
fn budget_and_insn_count() {
    let mut c = setup();
    arm(&mut c, &[dp(ADD, false, 0, 0, op_imm(1, 0)), b(false, CODE + 4, CODE)]);
    assert_eq!(c.run(1001), EXIT_BUDGET);
    assert_eq!(c.reg(0), 501);
    assert_eq!(c.insn_count(), 1001);
    assert_eq!(c.run(0), EXIT_BUDGET);
    assert_eq!(c.insn_count(), 1001);
}

#[test]
fn trap_pages() {
    // ARM BL into a trap page: PC = the trap address, LR set, ARM state.
    let mut c = setup();
    arm(&mut c, &[mov_imm(0, 1), dp(MOV, false, 14, 0, op_sh(15, LSL, 0)), bx(1)]);
    c.set_reg(1, TRAP + 0x10);
    assert_eq!(c.run(100), EXIT_TRAP);
    assert_eq!(c.exit_args(), (TRAP + 0x10, 0));
    assert_eq!((c.reg(15), c.reg(14), c.cpsr() & CPSR_T), (TRAP + 0x10, CODE + 12, 0));
    assert_eq!(c.insn_count(), 3);
    // Running again without moving PC traps again immediately.
    assert_eq!(c.run(100), EXIT_TRAP);
    assert_eq!(c.insn_count(), 3);
    // The host "returns" and execution continues.
    c.set_reg(15, c.reg(14));
    w32(&mut c, CODE + 12, mov_imm(2, 7));
    assert_eq!(c.run(1), EXIT_BUDGET);
    assert_eq!(c.reg(2), 7);

    // Thumb BL pair into a trap page keeps Thumb state; BLX keeps the bit-0 choice.
    let mut c = setup();
    let near_trap = CODE + 0x10_0000;
    c.set_pte(near_trap, PTE_TRAP);
    thumb(&mut c, &t_bl(CODE, near_trap + 0x20));
    assert_eq!(c.run(10), EXIT_TRAP);
    assert_eq!((c.reg(15), c.reg(14), c.cpsr() & CPSR_T), (near_trap + 0x20, CODE + 5, CPSR_T));
    let mut c = setup();
    thumb(&mut c, &[0x4788]); // BLX r1 to an even trap address -> ARM
    c.set_reg(1, TRAP + 0x40);
    assert_eq!(c.run(10), EXIT_TRAP);
    assert_eq!((c.reg(15), c.cpsr() & CPSR_T), (TRAP + 0x40, 0));
    // A trap page that is also present still traps.
    let f = c.alloc_frame();
    c.set_pte(TRAP + PAGE_SIZE, f | PTE_PRESENT | PTE_TRAP);
    c.set_reg(15, TRAP + PAGE_SIZE);
    assert_eq!(c.run(10), EXIT_TRAP);
}

#[test]
fn execute_fault() {
    let mut c = setup();
    arm(&mut c, &[bx(1)]);
    c.set_reg(1, 0x0080_0000);
    assert_eq!(c.run(10), EXIT_FAULT);
    assert_eq!(c.exit_args(), (0x0080_0000, FAULT_EXEC));
    assert_eq!(c.reg(15), 0x0080_0000);
    // Map the page: the same run continues from there.
    map(&mut c, 0x0080_0000, 1, PTE_PRESENT);
    w32(&mut c, 0x0080_0000, mov_imm(3, 9));
    assert_eq!(c.run(1), EXIT_BUDGET);
    assert_eq!(c.reg(3), 9);
}

/// Runs one faulting instruction and checks that nothing architectural changed and PC stayed on it.
fn assert_fault_no_trace(c: &mut Core, want_addr: u32, want_flags: u32) {
    let pc = c.reg(15);
    let before = snapshot(c);
    let n = c.insn_count();
    assert_eq!(c.run(1), EXIT_FAULT);
    assert_eq!(c.exit_args(), (want_addr, want_flags));
    assert_eq!(c.reg(15), pc);
    assert_eq!(c.insn_count(), n);
    assert_eq!(snapshot(c), before);
}

#[test]
fn faulting_loads_and_stores_leave_no_trace() {
    const HOLE: u32 = 0x0060_0000;
    // LDR r0, [r1], #4 (post-index) from an unmapped page.
    let mut c = setup();
    arm(&mut c, &[ldst_imm(true, false, false, true, false, 0, 1, 4)]);
    c.set_reg(1, HOLE + 8);
    assert_fault_no_trace(&mut c, HOLE + 8, 0);
    // An unaligned LDR reports the address as given (like the FAR).
    let mut c = setup();
    arm(&mut c, &[ldst_imm(true, false, true, true, false, 0, 1, 0)]);
    c.set_reg(1, HOLE + 3);
    assert_fault_no_trace(&mut c, HOLE + 3, 0);
    // STR to the read-only page; writeback form.
    let mut c = setup();
    arm(&mut c, &[ldst_imm(false, false, true, true, true, 0, 1, 4)]);
    c.set_reg(1, RO);
    assert_fault_no_trace(&mut c, RO + 4, FAULT_WRITE);
    // SWP on a read-only page.
    let mut c = setup();
    arm(&mut c, &[0xe100_0091 | (2 << 16)]);
    c.set_reg(2, RO);
    assert_fault_no_trace(&mut c, RO, FAULT_WRITE);
    // LDRH with writeback.
    let mut c = setup();
    arm(&mut c, &[ldst_h(true, 1, true, true, true, 0, 1, Some(2), 0)]);
    c.set_reg(1, HOLE);
    assert_fault_no_trace(&mut c, HOLE + 2, 0);
}

#[test]
fn faulting_block_transfers_leave_no_trace() {
    // STMIA r0!, {r1-r8} where the second half falls into a read-only page.
    let mut c = setup();
    let mut c2 = setup();
    for core in [&mut c, &mut c2] {
        map(core, DATA + 2 * PAGE_SIZE, 1, PTE_PRESENT);
    }
    arm(&mut c, &[ldm_stm(false, false, true, false, true, 0, 0x1fe)]);
    for i in 1..9 {
        c.set_reg(i, 0x100 + i as u32);
    }
    c.set_reg(0, DATA + 2 * PAGE_SIZE - 16);
    let p = c.pte(DATA + PAGE_SIZE);
    c.set_pte(DATA + PAGE_SIZE, p & !(PTE_ACCESSED | PTE_DIRTY));
    assert_fault_no_trace(&mut c, DATA + 2 * PAGE_SIZE, FAULT_WRITE);
    assert_eq!(c.pte(DATA + PAGE_SIZE) & PTE_DIRTY, 0, "the first page was not written");

    // LDMDB r0!, {r1-r4, pc} where the first word is in an unmapped page.
    arm(&mut c2, &[ldm_stm(true, true, false, false, true, 0, 0x801e)]);
    c2.set_reg(0, DATA + 8);
    c2.set_pte(DATA - PAGE_SIZE, 0);
    assert_fault_no_trace(&mut c2, DATA - 12, 0);

    // Thumb PUSH {r0-r7, lr} with SP at the bottom of the stack page.
    let mut c = setup();
    thumb(&mut c, &[0xb5ff]);
    c.set_reg(13, STACK_TOP - PAGE_SIZE + 8);
    let pc = c.reg(15);
    assert_eq!(c.run(1), EXIT_FAULT);
    assert_eq!(c.exit_args(), (STACK_TOP - PAGE_SIZE - 28, FAULT_WRITE));
    assert_eq!((c.reg(15), c.reg(13)), (pc, STACK_TOP - PAGE_SIZE + 8));
    assert_eq!(r32(&mut c, STACK_TOP - PAGE_SIZE + 4), 0);
    // Thumb POP {pc} from an unmapped page.
    let mut c = setup();
    thumb(&mut c, &[0xbd00]);
    c.set_reg(13, 0x0070_0000);
    assert_fault_no_trace(&mut c, 0x0070_0000, 0);
    assert_ne!(c.cpsr() & CPSR_T, 0);
}

#[test]
fn fault_is_restartable_after_mapping() {
    let mut c = setup();
    arm(&mut c, &[ldm_stm(true, false, true, false, true, 0, 0b110)]);
    c.set_reg(0, 0x0050_0000);
    assert_eq!(c.run(10), EXIT_FAULT);
    map(&mut c, 0x0050_0000, 1, PTE_PRESENT);
    w32(&mut c, 0x0050_0000, 77);
    w32(&mut c, 0x0050_0004, 88);
    assert_eq!(c.run(1), EXIT_BUDGET);
    assert_eq!((c.reg(1), c.reg(2), c.reg(0)), (77, 88, 0x0050_0008));
}

#[test]
fn breakpoints() {
    let mut c = setup();
    arm(&mut c, &[mov_imm(0, 1), mov_imm(1, 2), mov_imm(2, 3)]);
    c.set_breakpoint(CODE + 8);
    assert_eq!(c.run(10), EXIT_BREAKPOINT);
    assert_eq!(c.exit_args(), (CODE + 8, 0));
    assert_eq!((c.reg(15), c.reg(2), c.insn_count()), (CODE + 8, 0, 2));
    // Continuing from the breakpoint executes it.
    assert_eq!(c.run(1), EXIT_BUDGET);
    assert_eq!(c.reg(2), 3);
    c.set_breakpoint(BREAKPOINT_NONE);
}

#[test]
fn pte_changes_take_effect_immediately() {
    let mut c = setup();
    arm(&mut c, &[ldst_imm(true, false, true, true, false, 0, 1, 0), ldst_imm(true, false, true, true, false, 0, 1, 0)]);
    c.set_reg(1, DATA);
    w32(&mut c, DATA, 1);
    c.run(1);
    assert_eq!(c.reg(0), 1);
    // Remap DATA to another frame: the cached translation must not survive.
    let f = c.alloc_frame();
    c.host_slice(f, 4).copy_from_slice(&2u32.to_le_bytes());
    c.set_pte(DATA, f | PTE_PRESENT);
    c.run(1);
    assert_eq!(c.reg(0), 2);
    // Unmapping the current code page makes the next fetch fault.
    c.set_reg(15, CODE);
    c.run(1);
    c.set_pte(CODE, 0);
    assert_eq!(c.run(1), EXIT_FAULT);
    assert_eq!(c.exit_args(), (CODE + 4, FAULT_EXEC));
    c.invalidate(0, u32::MAX);
}

#[test]
fn instances_are_independent() {
    let mut a = setup();
    let mut b = setup();
    arm(&mut a, &[mov_imm(0, 1)]);
    arm(&mut b, &[mov_imm(0, 2)]);
    a.run(1);
    b.run(1);
    assert_eq!((a.reg(0), b.reg(0)), (1, 2));
    assert_eq!(a.frames_in_use(), b.frames_in_use());
    // Cores can move to another thread.
    let h = std::thread::spawn(move || {
        a.set_reg(15, CODE);
        a.run(1);
        a.reg(0)
    });
    assert_eq!(h.join().unwrap(), 1);
}
