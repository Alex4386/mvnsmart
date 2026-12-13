//! Thumb loads and stores: register and immediate offsets, SP-relative, PUSH/POP and LDMIA/STMIA.
//! Unaligned accesses behave like the ARM forms (LDR rotates, STR/LDRH/STRH/LDRSH align down).

use crate::cpu::{Core, Res};

// Format 7/8 opcodes (bits 11..9).
const LS_STR: u32 = 0;
const LS_STRH: u32 = 1;
const LS_STRB: u32 = 2;
const LS_LDRSB: u32 = 3;
const LS_LDR: u32 = 4;
const LS_LDRH: u32 = 5;
const LS_LDRB: u32 = 6;

const BIT_L: u32 = 1 << 11;
const BIT_B: u32 = 1 << 12;
const LIST_LR: u32 = 1 << 14;
const LIST_PC: u32 = 1 << 15;

#[inline(always)]
fn lo(insn: u32, shift: u32) -> usize {
    ((insn >> shift) & 7) as usize
}

impl Core {
    /// Formats 7 and 8: [Rn, Rm].
    pub(crate) fn thumb_ldst_reg(&mut self, insn: u32) -> Res {
        let addr = self.r[lo(insn, 3)].wrapping_add(self.r[lo(insn, 6)]);
        let rd = lo(insn, 0);
        let v = match (insn >> 9) & 7 {
            LS_STR => return self.st32(addr, self.r[rd]),
            LS_STRH => return self.st16(addr, self.r[rd]),
            LS_STRB => return self.st8(addr, self.r[rd]),
            LS_LDRSB => self.ld8(addr)? as u8 as i8 as i32 as u32,
            LS_LDR => self.ld32(addr)?,
            LS_LDRH => self.ld16(addr)?,
            LS_LDRB => self.ld8(addr)?,
            _ => self.ld16(addr)? as u16 as i16 as i32 as u32,
        };
        self.r[rd] = v;
        Ok(())
    }

    /// Format 9: LDR/STR/LDRB/STRB Rd, [Rn, #imm5 (scaled by 4 for words)].
    pub(crate) fn thumb_ldst_imm(&mut self, insn: u32) -> Res {
        let imm = (insn >> 6) & 0x1f;
        let rd = lo(insn, 0);
        let base = self.r[lo(insn, 3)];
        if insn & BIT_B != 0 {
            let addr = base.wrapping_add(imm);
            if insn & BIT_L != 0 {
                self.r[rd] = self.ld8(addr)?;
            } else {
                self.st8(addr, self.r[rd])?;
            }
        } else {
            let addr = base.wrapping_add(imm << 2);
            if insn & BIT_L != 0 {
                self.r[rd] = self.ld32(addr)?;
            } else {
                self.st32(addr, self.r[rd])?;
            }
        }
        Ok(())
    }

    /// Format 10: LDRH/STRH Rd, [Rn, #imm5*2].
    pub(crate) fn thumb_ldst_half_imm(&mut self, insn: u32) -> Res {
        let addr = self.r[lo(insn, 3)].wrapping_add(((insn >> 6) & 0x1f) << 1);
        let rd = lo(insn, 0);
        if insn & BIT_L != 0 {
            self.r[rd] = self.ld16(addr)?;
            Ok(())
        } else {
            self.st16(addr, self.r[rd])
        }
    }

    /// Format 11: LDR/STR Rd, [SP, #imm8*4].
    pub(crate) fn thumb_ldst_sp(&mut self, insn: u32) -> Res {
        let addr = self.r[13].wrapping_add((insn & 0xff) << 2);
        let rd = lo(insn, 8);
        if insn & BIT_L != 0 {
            self.r[rd] = self.ld32(addr)?;
            Ok(())
        } else {
            self.st32(addr, self.r[rd])
        }
    }

    /// PUSH {rlist[, LR]} = STMDB SP!. An empty list is UNPREDICTABLE and reported as undefined.
    pub(crate) fn thumb_push(&mut self, insn: u32, pc: u32) -> Res {
        let list = (insn & 0xff) | if insn & 0x100 != 0 { LIST_LR } else { 0 };
        if list == 0 {
            return self.undef(pc, insn);
        }
        let start = self.r[13].wrapping_sub(list.count_ones() * 4);
        self.block_store(13, list, start, start, true, 0)
    }

    /// POP {rlist[, PC]} = LDMIA SP!. A popped PC interworks on bit 0 (ARMv5 behaviour).
    pub(crate) fn thumb_pop(&mut self, insn: u32, pc: u32) -> Res {
        let list = (insn & 0xff) | if insn & 0x100 != 0 { LIST_PC } else { 0 };
        if list == 0 {
            return self.undef(pc, insn);
        }
        let sp = self.r[13];
        self.block_load(13, list, sp, sp.wrapping_add(list.count_ones() * 4), true)
    }

    /// Format 15: LDMIA/STMIA Rb!, {rlist}. Writeback always happens; a loaded base wins over the writeback.
    pub(crate) fn thumb_ldm_stm(&mut self, insn: u32, pc: u32) -> Res {
        let rb = lo(insn, 8);
        let list = insn & 0xff;
        if list == 0 {
            return self.undef(pc, insn);
        }
        let base = self.r[rb];
        let new_base = base.wrapping_add(list.count_ones() * 4);
        if insn & BIT_L != 0 {
            self.block_load(rb, list, base, new_base, true)
        } else {
            self.block_store(rb, list, base, new_base, true, 0)
        }
    }
}
