/*
 * wince_core.h - C API of wince-core, an ARMv4T (ARM + Thumb) user-mode interpreter with a software page table.
 *
 * Link against the static library (wince_core.lib / libwince_core.a) or the shared library built by
 * `cargo build --release -p wince-core`. On wasm32 the same functions are the module's exports.
 *
 * Model
 *   - A WceCore is one CPU with its own page table and frame arena. Cores are independent; a core may move between
 *     threads but must not be used from two threads at once.
 *   - Guest memory is 4 KiB pages. Each page has a PTE: bits 31..12 = host offset of a frame (from
 *     wce_core_alloc_frame), bits 11..0 = WCE_PTE_* flags. A host offset is an opaque number; turn it into a pointer
 *     with wce_core_host_ptr. Frames never move, so host pointers stay valid until wce_core_free.
 *   - wce_core_run executes until the budget is used up or something needs the host (trap, fault, SWI, ...).
 *     On WCE_EXIT_FAULT, WCE_EXIT_UNDEF, WCE_EXIT_SWI and WCE_EXIT_BKPT the PC stays on the instruction and nothing
 *     architectural has changed, so the host can fix the cause and simply run again.
 *   - r15 is the address of the next instruction. The Thumb state is CPSR bit 5 (WCE_CPSR_T).
 *
 * Every function accepts a NULL handle and then does nothing / returns 0.
 */
#ifndef WINCE_CORE_H
#define WINCE_CORE_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define WCE_CORE_ABI_VERSION 1u

/* Pages */
#define WCE_PAGE_SHIFT 12u
#define WCE_PAGE_SIZE 4096u
#define WCE_PAGE_MASK 0xFFFu

/* PTE flags */
#define WCE_PTE_PRESENT 0x01u    /* backed by a frame; readable and executable */
#define WCE_PTE_WRITE 0x02u      /* writable */
#define WCE_PTE_EXEC 0x04u       /* informational; the core does not enforce execute permission */
#define WCE_PTE_TRAP 0x08u       /* instruction fetch exits with WCE_EXIT_TRAP (checked before PRESENT) */
#define WCE_PTE_DIRTY 0x10u      /* set by the core on write */
#define WCE_PTE_ACCESSED 0x20u   /* set by the core on access */
#define WCE_PTE_LAZY 0x40u       /* host-defined marker, ignored by the core */
#define WCE_PTE_RESERVED 0x80u   /* host-defined marker, ignored by the core */
#define WCE_PTE_FLAGS_MASK 0xFFFu
#define WCE_PTE_FRAME_MASK 0xFFFFF000u

/* Register indices */
#define WCE_REG_SP 13u
#define WCE_REG_LR 14u
#define WCE_REG_PC 15u

/* CPSR */
#define WCE_CPSR_N 0x80000000u
#define WCE_CPSR_Z 0x40000000u
#define WCE_CPSR_C 0x20000000u
#define WCE_CPSR_V 0x10000000u
#define WCE_CPSR_T 0x00000020u
#define WCE_CPSR_MODE_USER 0x10u
#define WCE_CPSR_MODE_SYSTEM 0x1Fu

/* Exit reasons of wce_core_run, with the meaning of (arg0, arg1) from wce_core_exit_args */
#define WCE_EXIT_BUDGET 0u     /* budget used up: (0, 0) */
#define WCE_EXIT_TRAP 1u       /* fetch from a WCE_PTE_TRAP page: (pc, 0); PC = target, T as the branch set it */
#define WCE_EXIT_FAULT 2u      /* page not present / not writable: (address, WCE_FAULT_* flags) */
#define WCE_EXIT_UNDEF 3u      /* undefined or coprocessor instruction: (pc, instruction) */
#define WCE_EXIT_SWI 4u        /* SWI: (pc, comment field: imm24 in ARM, imm8 in Thumb) */
#define WCE_EXIT_BKPT 5u       /* BKPT: (pc, instruction) */
#define WCE_EXIT_BREAKPOINT 6u /* PC reached the breakpoint: (pc, 0) */

/* Fault flags (arg1 of WCE_EXIT_FAULT); 0 = data read */
#define WCE_FAULT_WRITE 0x1u
#define WCE_FAULT_EXEC 0x2u

#define WCE_BREAKPOINT_NONE 0xFFFFFFFFu

typedef struct WceCore WceCore;

uint32_t wce_core_abi_version(void);

/* Create / destroy. A new core: registers 0, CPSR = user mode, ARM state, nothing mapped. */
WceCore *wce_core_new(void);
void wce_core_free(WceCore *c);

/* Registers. i = 0..15 (other indices: reads return 0, writes are ignored). */
uint32_t wce_core_reg(WceCore *c, uint32_t i);
void wce_core_set_reg(WceCore *c, uint32_t i, uint32_t v);
uint32_t wce_core_cpsr(WceCore *c);
void wce_core_set_cpsr(WceCore *c, uint32_t v);

/* Execution */
uint32_t wce_core_run(WceCore *c, uint32_t max_insns);                 /* returns WCE_EXIT_* */
void wce_core_exit_args(WceCore *c, uint32_t *arg0, uint32_t *arg1);   /* outputs may be NULL */
uint64_t wce_core_insn_count(WceCore *c);                              /* instructions completed so far */
void wce_core_set_breakpoint(WceCore *c, uint32_t addr);               /* WCE_BREAKPOINT_NONE disables */

/* Page table. wce_core_set_pte drops the core's cached translations of that page. */
uint32_t wce_core_pte(WceCore *c, uint32_t addr);
void wce_core_set_pte(WceCore *c, uint32_t addr, uint32_t pte);
/* Drops cached translations of [addr, addr + len); needed only if translations change outside wce_core_set_pte. */
void wce_core_invalidate(WceCore *c, uint32_t addr, uint32_t len);

/* Frames. Offsets are opaque, page aligned and never 0 (0 = out of memory). */
uint32_t wce_core_alloc_frame(WceCore *c);               /* one zeroed frame */
uint32_t wce_core_alloc_frames(WceCore *c, uint32_t n);  /* n zeroed frames, contiguous on the host side */
void wce_core_free_frame(WceCore *c, uint32_t off);      /* frees one frame; unknown offsets are ignored */
uint32_t wce_core_frames_in_use(WceCore *c);
/* Host pointer for a host offset, or NULL. Valid until wce_core_free; covers the frames of its allocation. */
uint8_t *wce_core_host_ptr(WceCore *c, uint32_t off);

#ifdef __cplusplus
}
#endif

#endif /* WINCE_CORE_H */
