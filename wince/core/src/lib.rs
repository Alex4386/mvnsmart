//! wince-core: ARMv4T (ARM + Thumb) user-mode interpreter with a software page table and a frame arena.
//!
//! Public surface used by wince-hle: see wince/ARCHITECTURE.md ("Core API"). The same functionality is exported as
//! a handle-based C API (`wce_core_*`, see `include/wince_core.h` and `capi.rs`).
//!
//! No global state: every `Core` owns its registers, page table, TLBs and frames, so instances can coexist.
//!
//! ```
//! use wince_core::{Core, abi::*};
//!
//! let mut c = Core::new();
//! let f = c.alloc_frame();
//! c.set_pte(0x10000, f | PTE_PRESENT | PTE_EXEC);
//! c.host_slice(f, 8).copy_from_slice(&[0x2a, 0x00, 0xa0, 0xe3,   // mov r0, #42
//!                                      0x01, 0x00, 0x00, 0xef]); // swi #1
//! c.set_reg(15, 0x10000);
//! assert_eq!(c.run(1000), EXIT_SWI);
//! assert_eq!(c.exit_args(), (0x10004, 1));
//! assert_eq!(c.reg(0), 42);
//! ```

pub mod abi;
mod access;
mod alu;
mod arena;
mod arm;
mod arm_mem;
pub mod capi;
mod cpu;
mod mem;
mod thumb;
mod thumb_mem;

pub use cpu::Core;
