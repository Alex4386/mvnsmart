//! ABI constants of wince-core. Mirrored by `include/wince_core.h` (WCE_* defines): change both or neither.
#![allow(dead_code)]

/// Version of the core ABI (constants, C API and run/exit semantics). Bump on any incompatible change.
pub const ABI_VERSION: u32 = 1;

pub const PAGE_SHIFT: u32 = 12;
pub const PAGE_SIZE: u32 = 1 << PAGE_SHIFT;
pub const PAGE_MASK: u32 = PAGE_SIZE - 1;
pub const PAGE_COUNT: u32 = 1 << (32 - PAGE_SHIFT);

// Page table entry: bits 31..12 = host offset of the frame, bits 11..0 = flags.
/// Page is backed by a frame and may be read (and executed).
pub const PTE_PRESENT: u32 = 1 << 0;
/// Page may be written.
pub const PTE_WRITE: u32 = 1 << 1;
/// Informational for the HLE: the core does not enforce execute permission (the ARM920T has no NX).
pub const PTE_EXEC: u32 = 1 << 2;
/// Fetching an instruction from this page exits with EXIT_TRAP (HLE thunks). Checked before PTE_PRESENT.
pub const PTE_TRAP: u32 = 1 << 3;
/// Set by the core on the first write through a fresh translation.
pub const PTE_DIRTY: u32 = 1 << 4;
/// Set by the core on the first access through a fresh translation.
pub const PTE_ACCESSED: u32 = 1 << 5;
/// HLE-only markers; the core treats them as plain flag bits.
pub const PTE_LAZY: u32 = 1 << 6;
pub const PTE_RESERVED: u32 = 1 << 7;
pub const PTE_FLAGS_MASK: u32 = 0xfff;
pub const PTE_FRAME_MASK: u32 = 0xffff_f000;

// Register indices (reg/set_reg). ST_CPSR and above are only meaningful to front ends that keep a flat state array.
pub const STATE_WORDS: usize = 32;
pub const ST_R0: usize = 0;
pub const ST_SP: usize = 13;
pub const ST_LR: usize = 14;
pub const ST_PC: usize = 15;
pub const ST_CPSR: usize = 16;
pub const ST_EXIT_REASON: usize = 17;
pub const ST_EXIT_ARG0: usize = 18;
pub const ST_EXIT_ARG1: usize = 19;
pub const ST_INSN_LO: usize = 20;
pub const ST_INSN_HI: usize = 21;
pub const ST_BREAKPOINT: usize = 22;

pub const CPSR_N: u32 = 1 << 31;
pub const CPSR_Z: u32 = 1 << 30;
pub const CPSR_C: u32 = 1 << 29;
pub const CPSR_V: u32 = 1 << 28;
pub const CPSR_T: u32 = 1 << 5;
pub const CPSR_MODE_USER: u32 = 0x10;
pub const CPSR_MODE_SYSTEM: u32 = 0x1f;

/// No breakpoint (no instruction address can equal it).
pub const BREAKPOINT_NONE: u32 = 0xffff_ffff;

// Exit reasons of run(). exit_args() gives (arg0, arg1):
/// The instruction budget is used up. (0, 0)
pub const EXIT_BUDGET: u32 = 0;
/// Fetch from a PTE_TRAP page. (pc, 0); PC = the trap address, T as the branch set it.
pub const EXIT_TRAP: u32 = 1;
/// Data or fetch access to a page that is not present (or not writable). (address, FAULT_* flags)
pub const EXIT_FAULT: u32 = 2;
/// Undefined or unsupported instruction, including coprocessor instructions. (pc, instruction)
pub const EXIT_UNDEF: u32 = 3;
/// SWI. (pc, comment field: imm24 in ARM state, imm8 in Thumb state)
pub const EXIT_SWI: u32 = 4;
/// BKPT. (pc, instruction)
pub const EXIT_BKPT: u32 = 5;
/// PC reached the address set with set_breakpoint. (pc, 0)
pub const EXIT_BREAKPOINT: u32 = 6;

pub const FAULT_WRITE: u32 = 1 << 0;
pub const FAULT_EXEC: u32 = 1 << 1;
