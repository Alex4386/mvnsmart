//! ARM state: decode, data processing, multiplies, branches, status register access and the misc space.

use crate::abi::*;
use crate::cpu::{Core, Res};

const BIT_S: u32 = 1 << 20;
const COND_AL: u32 = 0xe;
const COND_NV: u32 = 0xf;

const OP_AND: u32 = 0x0;
const OP_EOR: u32 = 0x1;
const OP_SUB: u32 = 0x2;
const OP_RSB: u32 = 0x3;
const OP_ADD: u32 = 0x4;
const OP_ADC: u32 = 0x5;
const OP_SBC: u32 = 0x6;
const OP_RSC: u32 = 0x7;
const OP_TST: u32 = 0x8;
const OP_TEQ: u32 = 0x9;
const OP_CMP: u32 = 0xa;
const OP_CMN: u32 = 0xb;
const OP_ORR: u32 = 0xc;
const OP_MOV: u32 = 0xd;
const OP_BIC: u32 = 0xe;

/// bits 24..23 = 10 and S = 0 in the data-processing space: TST/TEQ/CMP/CMN without S = misc instructions.
const MISC_MASK: u32 = 0x0190_0000;
const MISC_VAL: u32 = 0x0100_0000;
/// PLD (ARMv5TE): 1111 01x1 x101 xxxx 1111 ...
const PLD_MASK: u32 = 0x0d70_f000;
const PLD_VAL: u32 = 0x0550_f000;

impl Core {
    /// Register value as an ARM operand: PC reads as the instruction address + 8 (r15 already holds +4).
    #[inline(always)]
    pub fn reg_pc8(&self, i: u32) -> u32 {
        if i == 15 { self.r[15].wrapping_add(4) } else { self.r[i as usize] }
    }

    #[inline(always)]
    pub fn step_arm(&mut self, pc: u32) -> Res {
        let insn = self.fetch32(pc)?;
        self.r[15] = pc.wrapping_add(4);
        let cond = insn >> 28;
        if cond != COND_AL {
            if cond == COND_NV {
                return self.arm_uncond(insn, pc);
            }
            if !self.cond_pass(cond) {
                return Ok(());
            }
        }
        match (insn >> 25) & 7 {
            0 => {
                if insn & 0x90 == 0x90 {
                    self.arm_ext(insn, pc)
                } else if insn & MISC_MASK == MISC_VAL {
                    self.arm_misc(insn, pc)
                } else {
                    self.arm_dp_reg(insn)
                }
            }
            1 => {
                if insn & MISC_MASK == MISC_VAL {
                    if insn & (1 << 21) != 0 {
                        let rot = ((insn >> 8) & 0xf) * 2;
                        self.msr(insn, (insn & 0xff).rotate_right(rot));
                        Ok(())
                    } else {
                        self.undef(pc, insn)
                    }
                } else {
                    let rot = ((insn >> 8) & 0xf) * 2;
                    let b = (insn & 0xff).rotate_right(rot);
                    let c = if rot == 0 { self.c } else { b >> 31 != 0 };
                    self.dp(insn, b, c, 0)
                }
            }
            2 => self.arm_ldst(insn, insn & 0xfff),
            3 => {
                if insn & 0x10 != 0 {
                    return self.undef(pc, insn);
                }
                let v = self.reg_pc8(insn & 0xf);
                let (off, _) = self.shift_imm((insn >> 5) & 3, (insn >> 7) & 0x1f, v);
                self.arm_ldst(insn, off)
            }
            4 => self.arm_block(insn),
            5 => {
                let off = (((insn << 8) as i32) >> 6) as u32;
                if insn & (1 << 24) != 0 {
                    self.r[14] = pc.wrapping_add(4);
                }
                self.r[15] = pc.wrapping_add(8).wrapping_add(off);
                Ok(())
            }
            6 => self.undef(pc, insn),
            _ => {
                if insn & (1 << 24) != 0 {
                    Err(self.exit(EXIT_SWI, pc, insn & 0x00ff_ffff))
                } else {
                    self.undef(pc, insn)
                }
            }
        }
    }

    /// cond = 1111: BLX imm, PLD (no-op); everything else is undefined.
    #[cold]
    fn arm_uncond(&mut self, insn: u32, pc: u32) -> Res {
        if (insn >> 25) & 7 == 5 {
            let off = (((insn << 8) as i32) >> 6) as u32;
            let h = (insn >> 23) & 2;
            self.r[14] = pc.wrapping_add(4);
            self.r[15] = pc.wrapping_add(8).wrapping_add(off).wrapping_add(h);
            self.t = true;
            return Ok(());
        }
        if insn & PLD_MASK == PLD_VAL {
            return Ok(());
        }
        self.undef(pc, insn)
    }

    #[inline(always)]
    fn arm_dp_reg(&mut self, insn: u32) -> Res {
        let typ = (insn >> 5) & 3;
        if insn & 0x10 == 0 {
            let v = self.reg_pc8(insn & 0xf);
            let amt = (insn >> 7) & 0x1f;
            if amt == 0 && typ == 0 {
                return self.dp(insn, v, self.c, 0);
            }
            let (b, c) = self.shift_imm(typ, amt, v);
            self.dp(insn, b, c, 0)
        } else {
            // Register-specified shift: PC operands read as +12.
            let rm = insn & 0xf;
            let v = if rm == 15 { self.r[15].wrapping_add(8) } else { self.r[rm as usize] };
            let rs = (insn >> 8) & 0xf;
            let s = if rs == 15 { self.r[15].wrapping_add(8) } else { self.r[rs as usize] };
            let (b, c) = self.shift_reg(typ, s & 0xff, v);
            self.dp(insn, b, c, 4)
        }
    }

    #[inline(always)]
    fn logic(&mut self, r: u32, sc: bool) {
        self.set_nz(r);
        self.c = sc;
    }

    /// Data processing with the shifter operand already computed. `pc_extra` is added to a PC first operand (4 when
    /// the shift amount came from a register).
    #[inline(always)]
    fn dp(&mut self, insn: u32, b: u32, sc: bool, pc_extra: u32) -> Res {
        let op = (insn >> 21) & 0xf;
        let s = insn & BIT_S != 0;
        let rn = (insn >> 16) & 0xf;
        let a = if rn == 15 { self.r[15].wrapping_add(4 + pc_extra) } else { self.r[rn as usize] };
        let res = match op {
            OP_AND => {
                let r = a & b;
                if s {
                    self.logic(r, sc);
                }
                r
            }
            OP_EOR => {
                let r = a ^ b;
                if s {
                    self.logic(r, sc);
                }
                r
            }
            OP_SUB => {
                if s { self.sbc_flags(a, b, true) } else { a.wrapping_sub(b) }
            }
            OP_RSB => {
                if s { self.sbc_flags(b, a, true) } else { b.wrapping_sub(a) }
            }
            OP_ADD => {
                if s { self.adc_flags(a, b, false) } else { a.wrapping_add(b) }
            }
            OP_ADC => {
                let c = self.c;
                if s { self.adc_flags(a, b, c) } else { a.wrapping_add(b).wrapping_add(c as u32) }
            }
            OP_SBC => {
                let c = self.c;
                if s { self.sbc_flags(a, b, c) } else { a.wrapping_sub(b).wrapping_sub(!c as u32) }
            }
            OP_RSC => {
                let c = self.c;
                if s { self.sbc_flags(b, a, c) } else { b.wrapping_sub(a).wrapping_sub(!c as u32) }
            }
            OP_TST => {
                self.logic(a & b, sc);
                return Ok(());
            }
            OP_TEQ => {
                self.logic(a ^ b, sc);
                return Ok(());
            }
            OP_CMP => {
                self.sbc_flags(a, b, true);
                return Ok(());
            }
            OP_CMN => {
                self.adc_flags(a, b, false);
                return Ok(());
            }
            OP_ORR => {
                let r = a | b;
                if s {
                    self.logic(r, sc);
                }
                r
            }
            OP_MOV => {
                if s {
                    self.logic(b, sc);
                }
                b
            }
            OP_BIC => {
                let r = a & !b;
                if s {
                    self.logic(r, sc);
                }
                r
            }
            _ => {
                let r = !b;
                if s {
                    self.logic(r, sc);
                }
                r
            }
        };
        let rd = ((insn >> 12) & 0xf) as usize;
        if rd == 15 {
            // ARMv4T: no interworking on data-processing writes to PC. With S there is no SPSR in user mode, so
            // the flags are simply those computed above.
            self.r[15] = res & !3;
        } else {
            self.r[rd] = res;
        }
        Ok(())
    }

    /// Multiplies, SWP and the halfword/signed transfers (bits 7 and 4 set).
    fn arm_ext(&mut self, insn: u32, pc: u32) -> Res {
        if (insn >> 5) & 3 != 0 {
            return self.arm_ldst_half(insn, pc);
        }
        match (insn >> 23) & 0x1f {
            0 => {
                if insn & (1 << 22) != 0 {
                    return self.undef(pc, insn);
                }
                let rd = ((insn >> 16) & 0xf) as usize;
                let mut r = self.r[(insn & 0xf) as usize].wrapping_mul(self.r[((insn >> 8) & 0xf) as usize]);
                if insn & (1 << 21) != 0 {
                    r = r.wrapping_add(self.r[((insn >> 12) & 0xf) as usize]);
                }
                if insn & BIT_S != 0 {
                    self.set_nz(r);
                }
                self.r[rd] = r;
                Ok(())
            }
            1 => {
                let hi = ((insn >> 16) & 0xf) as usize;
                let lo = ((insn >> 12) & 0xf) as usize;
                let rm = self.r[(insn & 0xf) as usize];
                let rs = self.r[((insn >> 8) & 0xf) as usize];
                let mut r: u64 = if insn & (1 << 22) != 0 {
                    ((rm as i32 as i64) * (rs as i32 as i64)) as u64
                } else {
                    (rm as u64) * (rs as u64)
                };
                if insn & (1 << 21) != 0 {
                    r = r.wrapping_add(((self.r[hi] as u64) << 32) | self.r[lo] as u64);
                }
                if insn & BIT_S != 0 {
                    self.n = (r >> 63) != 0;
                    self.z = r == 0;
                }
                self.r[lo] = r as u32;
                self.r[hi] = (r >> 32) as u32;
                Ok(())
            }
            2 => {
                if (insn >> 20) & 3 != 0 {
                    return self.undef(pc, insn);
                }
                self.arm_swp(insn)
            }
            _ => self.undef(pc, insn),
        }
    }

    /// MRS, MSR (register), BX, BLX (register), CLZ, BKPT.
    fn arm_misc(&mut self, insn: u32, pc: u32) -> Res {
        let op = (insn >> 21) & 3;
        match (insn >> 4) & 0xf {
            0 => {
                if op & 1 == 0 {
                    // MRS: there is no SPSR in user mode, so both forms read the CPSR.
                    let rd = ((insn >> 12) & 0xf) as usize;
                    if rd != 15 {
                        self.r[rd] = self.cpsr();
                    }
                } else {
                    let v = self.r[(insn & 0xf) as usize];
                    self.msr(insn, v);
                }
                Ok(())
            }
            1 if op == 1 => {
                let v = self.reg_pc8(insn & 0xf);
                self.bx(v);
                Ok(())
            }
            1 if op == 3 => {
                let rd = ((insn >> 12) & 0xf) as usize;
                let v = self.r[(insn & 0xf) as usize];
                if rd != 15 {
                    self.r[rd] = v.leading_zeros();
                }
                Ok(())
            }
            3 if op == 1 => {
                let v = self.reg_pc8(insn & 0xf);
                self.r[14] = pc.wrapping_add(4);
                self.bx(v);
                Ok(())
            }
            7 if op == 1 => Err(self.exit(EXIT_BKPT, pc, insn)),
            _ => self.undef(pc, insn),
        }
    }

    /// MSR: only the flags field of the CPSR is writable from user mode; SPSR writes and control/mode changes are
    /// ignored.
    fn msr(&mut self, insn: u32, v: u32) {
        if insn & (1 << 22) != 0 {
            return;
        }
        if insn & (1 << 19) != 0 {
            self.n = v & CPSR_N != 0;
            self.z = v & CPSR_Z != 0;
            self.c = v & CPSR_C != 0;
            self.v = v & CPSR_V != 0;
        }
    }

    /// BX/BLX target: bit 0 selects Thumb.
    #[inline(always)]
    pub fn bx(&mut self, v: u32) {
        if v & 1 != 0 {
            self.t = true;
            self.r[15] = v & !1;
        } else {
            self.t = false;
            self.r[15] = v & !3;
        }
    }
}
