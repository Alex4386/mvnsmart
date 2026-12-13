//! wince-core: ARMv4T (ARM + Thumb) user-mode interpreter with a software page table.
//! Owner: core agent. Public surface used by wince-hle: see wince/ARCHITECTURE.md ("Core API").

pub mod abi;
mod alu;
mod arm;
mod arm_mem;
mod cpu;
mod mem;

pub use cpu::Core;
mod thumb;
