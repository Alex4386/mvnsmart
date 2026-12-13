//! Thumb state (placeholder until the core agent implements it: every Thumb instruction is undefined).

use crate::cpu::{Core, Res};

impl Core {
    pub(crate) fn step_thumb(&mut self, pc: u32) -> Res {
        let insn = self.fetch16(pc)?;
        self.undef(pc, insn)
    }
}
