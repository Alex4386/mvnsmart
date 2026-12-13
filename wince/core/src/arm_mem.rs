//! ARM state loads and stores: LDR/STR(B), LDRH/STRH/LDRSB/LDRSH, LDM/STM, SWP(B).
//! Every instruction validates its memory access before changing any register, so a fault is restartable.

use crate::cpu::{Core, Res};

const BIT_P: u32 = 1 << 24;
const BIT_U: u32 = 1 << 23;
const BIT_B: u32 = 1 << 22;
const BIT_W: u32 = 1 << 21;
const BIT_L: u32 = 1 << 20;
/// Halfword transfers: immediate offset form.
const BIT_HI: u32 = 1 << 22;
const SH_UH: u32 = 1;
const SH_SB: u32 = 2;
/// Offset ARM7/9 add to the instruction address when storing PC (STR/STM): +12.
const PC_STORE_OFFSET: u32 = 12;

impl Core {
    /// LDR/STR/LDRB/STRB with a computed offset.
    #[inline(always)]
    pub fn arm_ldst(&mut self, insn: u32, off: u32) -> Res {
        let rn = (insn >> 16) & 0xf;
        let rd = ((insn >> 12) & 0xf) as usize;
        let base = self.reg_pc8(rn);
        let off_addr = if insn & BIT_U != 0 { base.wrapping_add(off) } else { base.wrapping_sub(off) };
        let p = insn & BIT_P != 0;
        let addr = if p { off_addr } else { base };
        let wb = (!p || insn & BIT_W != 0) && rn != 15;
        if insn & BIT_L != 0 {
            let v = if insn & BIT_B != 0 { self.ld8(addr)? } else { self.ld32(addr)? };
            if wb {
                self.r[rn as usize] = off_addr;
            }
            if rd == 15 {
                self.write_pc_interwork(v);
            } else {
                self.r[rd] = v;
            }
        } else {
            let v = if rd == 15 { self.r[15].wrapping_add(PC_STORE_OFFSET - 4) } else { self.r[rd] };
            if insn & BIT_B != 0 {
                self.st8(addr, v)?;
            } else {
                self.st32(addr, v)?;
            }
            if wb {
                self.r[rn as usize] = off_addr;
            }
        }
        Ok(())
    }

    /// LDRH/STRH/LDRSB/LDRSH. LDRD/STRD (ARMv5TE) are undefined.
    pub fn arm_ldst_half(&mut self, insn: u32, pc: u32) -> Res {
        let sh = (insn >> 5) & 3;
        let load = insn & BIT_L != 0;
        if !load && sh != SH_UH {
            return self.undef(pc, insn);
        }
        let off = if insn & BIT_HI != 0 { ((insn >> 4) & 0xf0) | (insn & 0xf) } else { self.reg_pc8(insn & 0xf) };
        let rn = (insn >> 16) & 0xf;
        let rd = ((insn >> 12) & 0xf) as usize;
        let base = self.reg_pc8(rn);
        let off_addr = if insn & BIT_U != 0 { base.wrapping_add(off) } else { base.wrapping_sub(off) };
        let p = insn & BIT_P != 0;
        let addr = if p { off_addr } else { base };
        let wb = (!p || insn & BIT_W != 0) && rn != 15;
        if load {
            let v = match sh {
                SH_UH => self.ld16(addr)?,
                SH_SB => self.ld8(addr)? as u8 as i8 as i32 as u32,
                _ => self.ld16(addr)? as u16 as i16 as i32 as u32,
            };
            if wb {
                self.r[rn as usize] = off_addr;
            }
            if rd == 15 {
                self.write_pc_interwork(v);
            } else {
                self.r[rd] = v;
            }
        } else {
            let v = if rd == 15 { self.r[15].wrapping_add(PC_STORE_OFFSET - 4) } else { self.r[rd] };
            self.st16(addr, v)?;
            if wb {
                self.r[rn as usize] = off_addr;
            }
        }
        Ok(())
    }

    /// LDM/STM in all four addressing modes. The S bit is ignored (user mode). An empty list transfers PC and moves
    /// the base by 0x40 (ARMv4 behaviour).
    pub fn arm_block(&mut self, insn: u32) -> Res {
        let rn = ((insn >> 16) & 0xf) as usize;
        let mut list = insn & 0xffff;
        let bytes = if list == 0 {
            list = 1 << 15;
            0x40
        } else {
            list.count_ones() * 4
        };
        let base = if rn == 15 { self.r[15].wrapping_add(4) } else { self.r[rn] };
        let up = insn & BIT_U != 0;
        let pre = insn & BIT_P != 0;
        let start = match (pre, up) {
            (false, true) => base,
            (true, true) => base.wrapping_add(4),
            (false, false) => base.wrapping_sub(bytes).wrapping_add(4),
            (true, false) => base.wrapping_sub(bytes),
        };
        let new_base = if up { base.wrapping_add(bytes) } else { base.wrapping_sub(bytes) };
        let wb = insn & BIT_W != 0 && rn != 15;
        if insn & BIT_L != 0 {
            self.block_load(rn, list, start, new_base, wb)
        } else {
            let pcv = self.r[15].wrapping_add(PC_STORE_OFFSET - 4);
            self.block_store(rn, list, start, new_base, wb, pcv)
        }
    }

    /// SWP/SWPB. The address must be writable before anything happens; a word swap of an unaligned address returns
    /// the rotated word like LDR and stores to the aligned address.
    pub fn arm_swp(&mut self, insn: u32) -> Res {
        let addr = self.r[((insn >> 16) & 0xf) as usize];
        let rd = ((insn >> 12) & 0xf) as usize;
        let src = self.r[(insn & 0xf) as usize];
        if insn & BIT_B != 0 {
            let p = self.wp(addr)?;
            let old = unsafe { p.read() } as u32;
            unsafe { p.write(src as u8) };
            self.r[rd] = old;
        } else {
            let p = self.wp(addr & !3)? as *mut u32;
            let old = u32::from_le(unsafe { p.read_unaligned() });
            unsafe { p.write_unaligned(src.to_le()) };
            self.r[rd] = old.rotate_right((addr & 3) * 8);
        }
        Ok(())
    }
}
