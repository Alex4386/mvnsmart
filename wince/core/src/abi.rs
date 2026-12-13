//! ABI constants shared with TypeScript. Mirrors wince/src/shared/abi.ts exactly: change both or neither.
#![allow(dead_code)]

pub const PAGE_SHIFT: u32 = 12;
pub const PAGE_SIZE: u32 = 1 << PAGE_SHIFT;
pub const PAGE_MASK: u32 = PAGE_SIZE - 1;
pub const PAGE_COUNT: u32 = 1 << (32 - PAGE_SHIFT);

pub const PTE_PRESENT: u32 = 1 << 0;
pub const PTE_WRITE: u32 = 1 << 1;
pub const PTE_EXEC: u32 = 1 << 2;
pub const PTE_TRAP: u32 = 1 << 3;
pub const PTE_DIRTY: u32 = 1 << 4;
pub const PTE_ACCESSED: u32 = 1 << 5;
pub const PTE_LAZY: u32 = 1 << 6;
pub const PTE_RESERVED: u32 = 1 << 7;
pub const PTE_FLAGS_MASK: u32 = 0xfff;
pub const PTE_FRAME_MASK: u32 = 0xffff_f000;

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

pub const EXIT_BUDGET: u32 = 0;
pub const EXIT_TRAP: u32 = 1;
pub const EXIT_FAULT: u32 = 2;
pub const EXIT_UNDEF: u32 = 3;
pub const EXIT_SWI: u32 = 4;
pub const EXIT_BKPT: u32 = 5;
pub const EXIT_BREAKPOINT: u32 = 6;

pub const FAULT_WRITE: u32 = 1 << 0;
pub const FAULT_EXEC: u32 = 1 << 1;
