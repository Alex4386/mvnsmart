/**
 * ABI between the Rust/WASM CPU core (wince/core) and TypeScript.
 * The Rust side mirrors these constants in wince/core/src/abi.rs. Change both or neither.
 */

/** Guest page size. */
export const PAGE_SHIFT = 12;
export const PAGE_SIZE = 1 << PAGE_SHIFT;
export const PAGE_MASK = PAGE_SIZE - 1;
/** Number of entries in the page table: one u32 per guest page across the 4 GiB address space. */
export const PAGE_COUNT = 1 << (32 - PAGE_SHIFT);

/**
 * Page table entry (u32) layout. The page table is a flat u32[PAGE_COUNT] in WASM memory at `pt_ptr()`.
 * bits 31..12: host byte offset of the 4 KiB frame inside WASM linear memory (offset >>> 12 << 12).
 * bits 11..0 : flags below.
 * An entry without PTE_PRESENT faults on any access, whatever the other bits say.
 */
export const PTE_PRESENT = 1 << 0;
export const PTE_WRITE = 1 << 1;
/** Informational only; the interpreter does not enforce execute permission. */
export const PTE_EXEC = 1 << 2;
/** Instruction fetch from this page exits with EXIT_TRAP instead of executing (HLE thunks). Must also be PRESENT. */
export const PTE_TRAP = 1 << 3;
/** Set by the core on every guest write to the page. Cleared only by TS. */
export const PTE_DIRTY = 1 << 4;
/** Set by the core on every guest access to the page. Cleared only by TS (used for page-cache LRU). */
export const PTE_ACCESSED = 1 << 5;
/** TS-only marker: page is backed lazily (memory-mapped file / reserved). Core treats it as non-present. */
export const PTE_LAZY = 1 << 6;
/** TS-only marker: page is reserved (VirtualAlloc MEM_RESERVE) but not committed. Core treats it as non-present. */
export const PTE_RESERVED = 1 << 7;
export const PTE_FLAGS_MASK = 0xfff;
export const PTE_FRAME_MASK = 0xfffff000;

/**
 * CPU state block: u32[STATE_WORDS] in WASM memory at `state_ptr()`.
 * TS may read and write any field while the core is not running.
 */
export const STATE_WORDS = 32;
/** r0..r15. r15 holds the address of the next instruction to execute (not the pipeline-visible +8/+4 value). */
export const ST_R0 = 0;
export const ST_SP = 13;
export const ST_LR = 14;
export const ST_PC = 15;
/** CPSR: N=31 Z=30 C=29 V=28, T (Thumb)=5, mode=4..0 (always 0x10 user or 0x1f system). */
export const ST_CPSR = 16;
/** Why the last run() call returned (EXIT_*). Same value as run()'s return value. */
export const ST_EXIT_REASON = 17;
export const ST_EXIT_ARG0 = 18;
export const ST_EXIT_ARG1 = 19;
/** Total instructions executed since init, as a u64 (lo, hi). */
export const ST_INSN_LO = 20;
export const ST_INSN_HI = 21;
/** Debug breakpoint: run() exits with EXIT_BREAKPOINT before executing an instruction at this address. 0xFFFFFFFF disables it. */
export const ST_BREAKPOINT = 22;
// 23..31 reserved.

export const CPSR_N = 1 << 31;
export const CPSR_Z = 1 << 30;
export const CPSR_C = 1 << 29;
export const CPSR_V = 1 << 28;
export const CPSR_T = 1 << 5;
export const CPSR_MODE_USER = 0x10;
export const CPSR_MODE_SYSTEM = 0x1f;

/**
 * run(maxInsns) return values. On every exit except EXIT_BUDGET and EXIT_TRAP, PC points at the instruction that
 * caused the exit and no architectural state was changed by it, so it can be restarted.
 */
/** maxInsns instructions executed. */
export const EXIT_BUDGET = 0;
/** Fetch from a PTE_TRAP page. arg0 = target address (bit 0 clear). PC == arg0; CPSR.T reflects the state the branch selected. */
export const EXIT_TRAP = 1;
/** Data or prefetch abort on a non-present page or a write to a non-writable page. arg0 = faulting address, arg1 = FAULT_* flags. */
export const EXIT_FAULT = 2;
/** Undefined or unsupported instruction (including all coprocessor instructions). arg0 = PC, arg1 = instruction word (or halfword). */
export const EXIT_UNDEF = 3;
/** SWI/SVC. arg0 = PC of the SWI, arg1 = comment field (24-bit ARM, 8-bit Thumb). PC is left at the SWI. */
export const EXIT_SWI = 4;
/** BKPT instruction. arg0 = PC. */
export const EXIT_BKPT = 5;
/** PC reached ST_BREAKPOINT. arg0 = PC. */
export const EXIT_BREAKPOINT = 6;

export const FAULT_WRITE = 1 << 0;
export const FAULT_EXEC = 1 << 1;

/**
 * Exports of wince_core.wasm (all extern "C", wasm32). Imports: none.
 */
export interface CoreExports {
  memory: WebAssembly.Memory;
  /** Allocates the state block and page table. Call once. */
  init(): void;
  state_ptr(): number;
  pt_ptr(): number;
  /** Returns the host byte offset of a fresh zeroed 4 KiB frame (4 KiB aligned). May grow memory: refresh views after. Returns 0 on OOM. */
  alloc_frame(): number;
  /** Like alloc_frame but returns `count` frames that are contiguous in host memory (for DIB sections). 0 on OOM. */
  alloc_frames(count: number): number;
  /** Returns a frame to the allocator. The caller must have removed every PTE that pointed to it. */
  free_frame(hostOffset: number): void;
  frames_in_use(): number;
  /** Executes up to maxInsns instructions. Returns EXIT_*. */
  run(maxInsns: number): number;
  /** Discards any cached decode or translation state for [addr, addr+len). Call after writing code or changing PTEs that map code. */
  invalidate(addr: number, len: number): void;
}
