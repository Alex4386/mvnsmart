//! The C API path: create, map a page, write a program through wce_core_host_ptr, run, check.

mod common;
use common::*;
use wince_core::capi::*;

#[test]
fn c_api_round_trip() {
    unsafe {
        assert_eq!(wce_core_abi_version(), ABI_VERSION);
        let c = wce_core_new();
        assert!(!c.is_null());

        let code = wce_core_alloc_frame(c);
        let data = wce_core_alloc_frames(c, 2);
        assert!(code != 0 && data != 0);
        assert_eq!(wce_core_frames_in_use(c), 3);
        wce_core_set_pte(c, 0x10000, code | PTE_PRESENT | PTE_EXEC);
        wce_core_set_pte(c, 0x20000, data | PTE_PRESENT | PTE_WRITE);
        wce_core_set_pte(c, 0x21000, (data + PAGE_SIZE) | PTE_PRESENT | PTE_WRITE);

        // r0 = 0; loop: r0 += r1; subs r1, r1, #1; bne loop; str r0, [r2]; swi #1
        let prog: [u32; 6] = [
            mov_imm(0, 0),
            dp(ADD, false, 0, 0, op_sh(1, LSL, 0)),
            dp(SUB, true, 1, 1, op_imm(1, 0)),
            cond(0x1, b(false, 0x1000c, 0x10004)),
            ldst_imm(false, false, true, true, false, 0, 2, 0),
            0xef00_0001,
        ];
        let p = wce_core_host_ptr(c, code);
        assert!(!p.is_null());
        for (i, w) in prog.iter().enumerate() {
            std::ptr::copy_nonoverlapping(w.to_le_bytes().as_ptr(), p.add(i * 4), 4);
        }
        // The two data frames are contiguous on the host side.
        let d = wce_core_host_ptr(c, data);
        *d.add(PAGE_SIZE as usize) = 0x5a;
        assert_eq!(*wce_core_host_ptr(c, data + PAGE_SIZE), 0x5a);

        wce_core_set_reg(c, 1, 100);
        wce_core_set_reg(c, 2, 0x21000);
        wce_core_set_reg(c, 15, 0x10000);
        wce_core_set_cpsr(c, CPSR_MODE_USER);
        assert_eq!(wce_core_run(c, 1_000_000), EXIT_SWI);
        let (mut a0, mut a1) = (0u32, 0u32);
        wce_core_exit_args(c, &mut a0, &mut a1);
        assert_eq!((a0, a1), (0x10014, 1));
        assert_eq!(wce_core_reg(c, 0), 5050);
        assert_eq!(wce_core_reg(c, 15), 0x10014);
        assert_eq!(wce_core_cpsr(c) & (CPSR_Z | CPSR_C), CPSR_Z | CPSR_C);
        assert_eq!(wce_core_insn_count(c), 1 + 300 + 1);
        let out = wce_core_host_ptr(c, data + PAGE_SIZE) as *const u32;
        assert_eq!(u32::from_le(out.read_unaligned()), 5050);
        assert_ne!(wce_core_pte(c, 0x21000) & PTE_DIRTY, 0);

        // Breakpoint, invalidate, out-of-range register indices and output pointers.
        wce_core_set_reg(c, 15, 0x10000);
        wce_core_set_breakpoint(c, 0x10010);
        wce_core_set_reg(c, 1, 1);
        assert_eq!(wce_core_run(c, 100), EXIT_BREAKPOINT);
        wce_core_set_breakpoint(c, BREAKPOINT_NONE);
        wce_core_invalidate(c, 0x10000, 4);
        wce_core_set_reg(c, 16, 5);
        assert_eq!(wce_core_reg(c, 16), 0);
        wce_core_exit_args(c, std::ptr::null_mut(), std::ptr::null_mut());

        wce_core_free_frame(c, data);
        assert_eq!(wce_core_frames_in_use(c), 2);
        wce_core_free(c);
    }
}

#[test]
fn c_api_null_handles() {
    let n = std::ptr::null_mut();
    unsafe {
        assert_eq!(wce_core_run(n, 10), EXIT_BUDGET);
        assert_eq!(wce_core_reg(n, 0), 0);
        assert_eq!(wce_core_alloc_frame(n), 0);
        assert!(wce_core_host_ptr(n, 0x1000).is_null());
        wce_core_set_pte(n, 0, 0);
        wce_core_free(n);
        let c = wce_core_new();
        assert!(wce_core_host_ptr(c, 0x7fff_f000).is_null());
        wce_core_free(c);
    }
}
