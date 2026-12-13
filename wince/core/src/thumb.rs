//! Thumb state (ARMv4T, plus the harmless ARMv5 extras BLX and BKPT): decode, ALU, hi-register ops and branches.
//! Loads and stores are in thumb_mem.rs.

use crate::abi::*;
use crate::cpu::{Core, Res};

// Format 4 ALU opcodes (bits 9..6).
const T_AND: u32 = 0x0;
const T_EOR: u32 = 0x1;
const T_LSL: u32 = 0x2;
const T_LSR: u32 = 0x3;
const T_ASR: u32 = 0x4;
const T_ADC: u32 = 0x5;
const T_SBC: u32 = 0x6;
const T_ROR: u32 = 0x7;
const T_TST: u32 = 0x8;
const T_NEG: u32 = 0x9;
const T_CMP: u32 = 0xa;
const T_CMN: u32 = 0xb;
const T_ORR: u32 = 0xc;
const T_MUL: u32 = 0xd;
const T_BIC: u32 = 0xe;

const COND_UNDEF: u32 = 0xe;
const COND_SWI: u32 = 0xf;

#[inline(always)]
fn lo(insn: u32, shift: u32) -> usize {
    ((insn >> shift) & 7) as usize
}

impl Core {
    /// Register value as a Thumb operand: PC reads as the instruction address + 4 (r15 already holds +2).
    #[inline(always)]
    pub(crate) fn reg_pc4(&self, i: usize) -> u32 {
        if i == 15 { self.r[15].wrapping_add(2) } else { self.r[i] }
    }

    /// Word-aligned PC as used by PC-relative loads and ADD Rd, PC: (instruction address + 4) & ~3.
    #[inline(always)]
    pub(crate) fn pc_aligned(&self) -> u32 {
        self.r[15].wrapping_add(2) & !3
    }

    #[inline(always)]
    pub(crate) fn step_thumb(&mut self, pc: u32) -> Res {
        let insn = self.fetch16(pc)?;
        self.r[15] = pc.wrapping_add(2);
        match insn >> 11 {
            // LSL/LSR/ASR Rd, Rm, #imm5
            0x00..=0x02 => {
                let v = self.r[lo(insn, 3)];
                let (r, c) = self.shift_imm(insn >> 11, (insn >> 6) & 0x1f, v);
                self.r[lo(insn, 0)] = r;
                self.set_nz(r);
                self.c = c;
            }
            // ADD/SUB Rd, Rn, Rm|#imm3
            0x03 => {
                let a = self.r[lo(insn, 3)];
                let b = if insn & (1 << 10) != 0 { (insn >> 6) & 7 } else { self.r[lo(insn, 6)] };
                let r = if insn & (1 << 9) != 0 { self.sbc_flags(a, b, true) } else { self.adc_flags(a, b, false) };
                self.r[lo(insn, 0)] = r;
            }
            // MOV/CMP/ADD/SUB Rd, #imm8
            0x04..=0x07 => {
                let rd = lo(insn, 8);
                let imm = insn & 0xff;
                match (insn >> 11) & 3 {
                    0 => {
                        self.r[rd] = imm;
                        self.set_nz(imm);
                    }
                    1 => {
                        self.sbc_flags(self.r[rd], imm, true);
                    }
                    2 => self.r[rd] = self.adc_flags(self.r[rd], imm, false),
                    _ => self.r[rd] = self.sbc_flags(self.r[rd], imm, true),
                }
            }
            0x08 => {
                if insn & (1 << 10) == 0 {
                    self.thumb_alu(insn);
                } else {
                    return self.thumb_hireg(insn, pc);
                }
            }
            // LDR Rd, [PC, #imm8*4]
            0x09 => {
                let addr = self.pc_aligned().wrapping_add((insn & 0xff) << 2);
                let v = self.ld32(addr)?;
                self.r[lo(insn, 8)] = v;
            }
            0x0a | 0x0b => return self.thumb_ldst_reg(insn),
            0x0c..=0x0f => return self.thumb_ldst_imm(insn),
            0x10 | 0x11 => return self.thumb_ldst_half_imm(insn),
            0x12 | 0x13 => return self.thumb_ldst_sp(insn),
            // ADD Rd, PC|SP, #imm8*4
            0x14 | 0x15 => {
                let base = if insn & (1 << 11) != 0 { self.r[13] } else { self.pc_aligned() };
                self.r[lo(insn, 8)] = base.wrapping_add((insn & 0xff) << 2);
            }
            0x16 | 0x17 => return self.thumb_misc(insn, pc),
            0x18 | 0x19 => return self.thumb_ldm_stm(insn, pc),
            // B<cond> / SWI
            0x1a | 0x1b => {
                let cond = (insn >> 8) & 0xf;
                if cond == COND_SWI {
                    return Err(self.exit(EXIT_SWI, pc, insn & 0xff));
                }
                if cond == COND_UNDEF {
                    return self.undef(pc, insn);
                }
                if self.cond_pass(cond) {
                    let off = (((insn << 24) as i32) >> 23) as u32;
                    self.r[15] = pc.wrapping_add(4).wrapping_add(off);
                }
            }
            // B
            0x1c => {
                let off = (((insn << 21) as i32) >> 20) as u32;
                self.r[15] = pc.wrapping_add(4).wrapping_add(off);
            }
            // BLX suffix (ARMv5): to ARM state, word-aligned target.
            0x1d => {
                if insn & 1 != 0 {
                    return self.undef(pc, insn);
                }
                let target = self.r[14].wrapping_add((insn & 0x7ff) << 1) & !3;
                self.r[14] = pc.wrapping_add(2) | 1;
                self.t = false;
                self.r[15] = target;
            }
            // BL/BLX prefix: LR = PC + 4 + (signed offset << 12)
            0x1e => {
                let off = (((insn << 21) as i32) >> 9) as u32;
                self.r[14] = pc.wrapping_add(4).wrapping_add(off);
            }
            // BL suffix
            _ => {
                let target = self.r[14].wrapping_add((insn & 0x7ff) << 1);
                self.r[14] = pc.wrapping_add(2) | 1;
                self.r[15] = target & !1;
            }
        }
        Ok(())
    }

    /// Format 4: data processing on low registers. Rd/Rn = bits 2..0, Rm/Rs = bits 5..3.
    fn thumb_alu(&mut self, insn: u32) {
        let rd = lo(insn, 0);
        let a = self.r[rd];
        let b = self.r[lo(insn, 3)];
        let r = match (insn >> 6) & 0xf {
            T_AND => a & b,
            T_EOR => a ^ b,
            T_LSL | T_LSR | T_ASR | T_ROR => {
                let typ = match (insn >> 6) & 0xf {
                    T_LSL => crate::alu::SH_LSL,
                    T_LSR => crate::alu::SH_LSR,
                    T_ASR => crate::alu::SH_ASR,
                    _ => crate::alu::SH_ROR,
                };
                let (r, c) = self.shift_reg(typ, b & 0xff, a);
                self.c = c;
                r
            }
            T_ADC => {
                let c = self.c;
                self.r[rd] = self.adc_flags(a, b, c);
                return;
            }
            T_SBC => {
                let c = self.c;
                self.r[rd] = self.sbc_flags(a, b, c);
                return;
            }
            T_TST => {
                self.set_nz(a & b);
                return;
            }
            T_NEG => {
                self.r[rd] = self.sbc_flags(0, b, true);
                return;
            }
            T_CMP => {
                self.sbc_flags(a, b, true);
                return;
            }
            T_CMN => {
                self.adc_flags(a, b, false);
                return;
            }
            T_ORR => a | b,
            // MUL: N and Z only; C is UNPREDICTABLE on ARMv4 and left unchanged.
            T_MUL => a.wrapping_mul(b),
            T_BIC => a & !b,
            _ => !b,
        };
        self.r[rd] = r;
        self.set_nz(r);
    }

    /// Format 5: ADD/CMP/MOV with high registers, BX and BLX (register). Writes to PC stay in Thumb state (no
    /// interworking on ARMv4T), except BX/BLX.
    fn thumb_hireg(&mut self, insn: u32, pc: u32) -> Res {
        let rd = (((insn >> 4) & 8) | (insn & 7)) as usize;
        let rm = ((insn >> 3) & 0xf) as usize;
        let vm = self.reg_pc4(rm);
        match (insn >> 8) & 3 {
            0 => {
                let r = self.reg_pc4(rd).wrapping_add(vm);
                self.write_thumb_reg(rd, r);
            }
            1 => {
                self.sbc_flags(self.reg_pc4(rd), vm, true);
            }
            2 => self.write_thumb_reg(rd, vm),
            _ => {
                if insn & 0x80 != 0 {
                    // BLX Rm (ARMv5)
                    self.r[14] = pc.wrapping_add(2) | 1;
                }
                self.bx(vm);
            }
        }
        Ok(())
    }

    #[inline(always)]
    fn write_thumb_reg(&mut self, rd: usize, v: u32) {
        if rd == 15 {
            self.r[15] = v & !1;
        } else {
            self.r[rd] = v;
        }
    }

    /// 1011 space: ADD/SUB SP, PUSH, POP, BKPT.
    fn thumb_misc(&mut self, insn: u32, pc: u32) -> Res {
        match insn & 0xff00 {
            0xb000 => {
                let imm = (insn & 0x7f) << 2;
                self.r[13] =
                    if insn & 0x80 != 0 { self.r[13].wrapping_sub(imm) } else { self.r[13].wrapping_add(imm) };
                Ok(())
            }
            0xb400 | 0xb500 => self.thumb_push(insn, pc),
            0xbc00 | 0xbd00 => self.thumb_pop(insn, pc),
            0xbe00 => Err(self.exit(EXIT_BKPT, pc, insn)),
            _ => self.undef(pc, insn),
        }
    }
}
