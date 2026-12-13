//! Auditor's adversarial tests: edge cases where a plausible implementation is subtly wrong.
mod common;
use common::*;

// ───────────── frame arena ─────────────

#[test]
fn first_allocation_of_exactly_one_chunk_is_contiguous_and_backed() {
    // Offset 0 is reserved, so a first request of exactly 4 MiB must not spill past its chunk.
    for n in [1024u32, 2048] {
        let mut c = Core::new();
        let off = c.alloc_frames(n);
        assert_ne!(off, 0);
        assert_eq!(c.frames_in_use(), n);
        let s = c.try_host_slice(off, n as usize * PAGE_SIZE as usize).expect("whole range in one chunk");
        s[0] = 1;
        let last = s.len() - 1;
        s[last] = 2;
        // Following allocations must not overlap it.
        let f = c.alloc_frame();
        assert!(f < off || f >= off + n * PAGE_SIZE);
    }
}

#[test]
fn contiguous_allocations_reuse_freed_runs() {
    let mut c = Core::new();
    let _keep = c.alloc_frame();
    let first = c.alloc_frames(64);
    for i in 0..64 {
        c.free_frame(first + i * PAGE_SIZE);
    }
    // Create/destroy cycles (DIB sections) must not grow the arena without bound.
    for round in 0..2000u32 {
        let off = c.alloc_frames(64);
        assert_ne!(off, 0, "round {round}");
        let s = c.try_host_slice(off, 64 * PAGE_SIZE as usize).unwrap();
        assert!(s.iter().all(|&b| b == 0), "reused frames must be zeroed");
        s.fill(0x5a);
        for i in 0..64 {
            c.free_frame(off + i * PAGE_SIZE);
        }
    }
    assert_eq!(c.frames_in_use(), 1);
    // 2000 * 256 KiB = 500 MiB would be needed without reuse; with reuse everything fits in the first chunk.
    let probe = c.alloc_frame();
    assert!(probe < 8 << 20, "arena grew to {probe:#x}");
}

#[test]
fn contiguous_reuse_never_spans_two_chunks() {
    let mut c = Core::new();
    // Fill the first chunk almost completely, then force a second chunk.
    // Frames 1..=1013 of chunk 1; the 10 frames left in chunk 1 become free when chunk 2 is created.
    let a = c.alloc_frames(1013);
    let b = c.alloc_frames(100);
    assert_ne!(a, 0);
    assert_ne!(b, 0);
    assert_eq!(b, a + 1023 * PAGE_SIZE, "chunk 2 starts right after chunk 1 in offset space");
    // Free the tail of chunk 1 and the head of chunk 2: 30 free frames with adjacent offsets, but in two chunks.
    for i in 1003..1013 {
        c.free_frame(a + i * PAGE_SIZE);
    }
    for i in 0..10 {
        c.free_frame(b + i * PAGE_SIZE);
    }
    let off = c.alloc_frames(25);
    assert_ne!(off, 0);
    assert!(c.try_host_slice(off, 25 * PAGE_SIZE as usize).is_some());
}

// ───────────── fault restartability ─────────────

#[test]
fn store_to_read_only_page_after_a_cached_read_faults_cleanly() {
    let mut c = setup();
    w32(&mut c, RO, 0x1234_5678);
    // ldr r1, [r0]; str r2, [r0, #4]!
    arm(&mut c, &[ldst_imm(true, false, true, true, false, 1, 0, 0), ldst_imm(false, false, true, true, true, 2, 0, 4)]);
    c.set_reg(0, RO);
    c.set_reg(2, 0xdead_beef);
    assert_eq!(c.run(10), EXIT_FAULT);
    assert_eq!(c.exit_args(), (RO + 4, FAULT_WRITE));
    assert_eq!(c.reg(1), 0x1234_5678);
    assert_eq!(c.reg(0), RO, "no writeback on a faulting store");
    assert_eq!(c.reg(15), CODE + 4);
    assert_eq!(c.pte(RO) & PTE_DIRTY, 0);
    assert_eq!(c.insn_count(), 1);
}

#[test]
fn thumb_push_across_unmapped_page_leaves_sp_and_memory() {
    let mut c = setup();
    // SP at the bottom of the stack page + 4: PUSH {r0-r2, lr} needs 16 bytes, 12 of them below the page.
    let sp = STACK_TOP - PAGE_SIZE + 4;
    thumb(&mut c, &[0xb507]);
    c.set_reg(13, sp);
    let before = c.pte(STACK_TOP - PAGE_SIZE);
    assert_eq!(c.run(1), EXIT_FAULT);
    assert_eq!(c.exit_args(), (sp - 16, FAULT_WRITE));
    assert_eq!(c.reg(13), sp);
    assert_eq!(c.reg(15), CODE);
    assert_eq!(c.pte(STACK_TOP - PAGE_SIZE), before, "the good page is untouched");
}

#[test]
fn ldm_into_pc_fault_keeps_state_state() {
    let mut c = setup();
    // ldmia r0!, {r1, pc} with r0 at the last word of DATA's second page: the PC word is unmapped.
    let addr = DATA + 2 * PAGE_SIZE - 4;
    arm(&mut c, &[ldm_stm(true, false, true, false, true, 0, (1 << 1) | (1 << 15))]);
    c.set_reg(0, addr);
    c.set_reg(1, 77);
    assert_eq!(c.run(1), EXIT_FAULT);
    assert_eq!(c.exit_args(), (DATA + 2 * PAGE_SIZE, 0));
    assert_eq!((c.reg(0), c.reg(1), c.reg(15)), (addr, 77, CODE));
    assert_eq!(c.cpsr() & CPSR_T, 0);
}

// ───────────── PC and interworking quirks ─────────────

#[test]
fn thumb_hi_add_pc_is_not_word_aligned_but_format12_is() {
    // At an address = 2 mod 4: ADD r0, pc (hi-reg form) uses pc + 4 unaligned; ADD r1, pc, #0 aligns.
    let mut c = setup();
    thumb(&mut c, &[0x2000, 0x4478, 0x46c0, 0xa100]); // movs r0,#0; add r0,pc; nop; add r1,pc,#0
    assert_eq!(c.run(4), EXIT_BUDGET);
    assert_eq!(c.reg(0), CODE + 2 + 4);
    assert_eq!(c.reg(1), (CODE + 6 + 4) & !3);
}

#[test]
fn thumb_mov_pc_stays_in_thumb_and_bx_pc_goes_to_arm() {
    let mut c = setup();
    // mov pc, r0 (r0 = target with bit 0 clear): ARMv4T stays in Thumb.
    thumb(&mut c, &[0x4687]);
    c.set_reg(0, CODE + 0x100);
    assert_eq!(c.run(1), EXIT_BUDGET);
    assert_eq!(c.reg(15), CODE + 0x100);
    assert_ne!(c.cpsr() & CPSR_T, 0);
    // At CODE+2 (not word aligned): bx pc -> ARM at (CODE+2+4) & ~3.
    let mut c = setup();
    thumb(&mut c, &[0x46c0, 0x4778]);
    assert_eq!(c.run(2), EXIT_BUDGET);
    assert_eq!(c.reg(15), CODE + 4);
    assert_eq!(c.cpsr() & CPSR_T, 0);
}

#[test]
fn bl_prefix_then_trap_then_suffix_still_links() {
    // The two halves are separate instructions: the budget may end between them.
    let mut c = setup();
    let [hi, lo] = t_bl(CODE, CODE + 0x200);
    thumb(&mut c, &[hi, lo]);
    assert_eq!(c.run(1), EXIT_BUDGET);
    assert_eq!(c.reg(15), CODE + 2);
    assert_eq!(c.run(1), EXIT_BUDGET);
    assert_eq!(c.reg(15), CODE + 0x200);
    assert_eq!(c.reg(14), (CODE + 4) | 1);
}

#[test]
fn branch_into_thumb_trap_reports_target_and_state() {
    let mut c = setup();
    // ARM: blx r0 with r0 = TRAP + 9 (Thumb): trap at TRAP + 8, T set, LR = return address.
    arm(&mut c, &[blx_reg(0)]);
    c.set_reg(0, TRAP + 9);
    assert_eq!(c.run(5), EXIT_TRAP);
    assert_eq!(c.exit_args(), (TRAP + 8, 0));
    assert_eq!(c.reg(15), TRAP + 8);
    assert_ne!(c.cpsr() & CPSR_T, 0);
    assert_eq!(c.reg(14), CODE + 4);
    assert_eq!(c.insn_count(), 1);
    // Returning like the HLE does.
    c.branch_to(c.reg(14));
    assert_eq!(c.reg(15), CODE + 4);
    assert_eq!(c.cpsr() & CPSR_T, 0);
}

#[test]
fn conditional_swi_and_undef_are_skipped_when_false() {
    let mut c = setup();
    // swine #5; cdpne (coprocessor); mov r0, #1  with Z set
    arm(&mut c, &[cond(1, 0x0f00_0005), cond(1, 0x0e00_0000), mov_imm(0, 1)]);
    set_flags(&mut c, false, true, false, false);
    assert_eq!(c.run(3), EXIT_BUDGET);
    assert_eq!(c.reg(0), 1);
}

#[test]
fn rrx_and_register_shift_by_zero_keep_carry_semantics() {
    let mut c = setup();
    // movs r1, r0, rrx (C=1) -> 0x80000000 | r0>>1, C = r0 bit 0
    arm(&mut c, &[dp(MOV, true, 1, 0, op_sh(0, ROR, 0)), dp(MOV, true, 2, 0, op_shr(0, LSL, 3))]);
    c.set_reg(0, 3);
    c.set_reg(3, 0x100); // bottom byte 0: no shift, C unchanged
    set_flags(&mut c, false, false, true, false);
    assert_eq!(c.run(2), EXIT_BUDGET);
    assert_eq!(c.reg(1), 0x8000_0001);
    assert_eq!(c.reg(2), 3);
    assert!(flags(&c).2, "C from rrx (bit 0 = 1) kept by the shift by zero");
}

#[test]
fn umlal_carries_from_low_into_high_word() {
    let mut c = setup();
    // umlal r2(lo), r3(hi), r0, r1
    let umlal = 0xe0a3_2190u32;
    arm(&mut c, &[umlal]);
    c.set_reg(0, 0xffff_ffff);
    c.set_reg(1, 2);
    c.set_reg(2, 0x0000_0002);
    c.set_reg(3, 0x1);
    assert_eq!(c.run(1), EXIT_BUDGET);
    // 0x1_FFFFFFFE + 0x1_00000002 = 0x3_00000000
    assert_eq!((c.reg(2), c.reg(3)), (0, 3));
}

#[test]
fn ldrsh_and_ldrh_unaligned_align_down() {
    let mut c = setup();
    w32(&mut c, DATA, 0x8001_7f02);
    // ldrsh r1, [r0, #1]; ldrh r2, [r0, #3]
    arm(&mut c, &[ldst_h(true, 3, true, true, false, 1, 0, Some(1), 0), ldst_h(true, 1, true, true, false, 2, 0, Some(3), 0)]);
    c.set_reg(0, DATA);
    assert_eq!(c.run(2), EXIT_BUDGET);
    assert_eq!(c.reg(1), 0x7f02);
    assert_eq!(c.reg(2), 0x8001);
}

#[test]
fn dirty_bit_is_set_again_after_the_host_clears_it() {
    let mut c = setup();
    arm(&mut c, &[ldst_imm(false, false, true, true, false, 1, 0, 0), ldst_imm(false, false, true, true, false, 1, 0, 0)]);
    c.set_reg(0, DATA);
    assert_eq!(c.run(1), EXIT_BUDGET);
    assert_ne!(c.pte(DATA) & PTE_DIRTY, 0);
    let p = c.pte(DATA);
    c.set_pte(DATA, p & !(PTE_DIRTY | PTE_ACCESSED));
    assert_eq!(c.run(1), EXIT_BUDGET);
    assert_eq!(c.pte(DATA) & (PTE_DIRTY | PTE_ACCESSED), PTE_DIRTY | PTE_ACCESSED);
}

#[test]
fn remapping_the_current_code_page_takes_effect() {
    let mut c = setup();
    arm(&mut c, &[mov_imm(0, 1), mov_imm(0, 2)]);
    assert_eq!(c.run(1), EXIT_BUDGET);
    // Point CODE at a new frame holding different code.
    let f = c.alloc_frame();
    c.host_slice(f + 4, 4).copy_from_slice(&mov_imm(0, 9).to_le_bytes());
    c.set_pte(CODE, f | PTE_PRESENT | PTE_EXEC);
    assert_eq!(c.run(1), EXIT_BUDGET);
    assert_eq!(c.reg(0), 9);
}
