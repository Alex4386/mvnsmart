//! Barrel shifter: immediate and register shift amounts with ARM carry-out rules.

use crate::cpu::Core;

pub const SH_LSL: u32 = 0;
pub const SH_LSR: u32 = 1;
pub const SH_ASR: u32 = 2;
pub const SH_ROR: u32 = 3;

impl Core {
    /// Shift by an immediate amount (0..31) as encoded in an instruction. LSR/ASR #0 mean #32, ROR #0 means RRX.
    /// Returns (value, carry out).
    #[inline(always)]
    pub fn shift_imm(&self, typ: u32, amt: u32, v: u32) -> (u32, bool) {
        match typ {
            SH_LSL => {
                if amt == 0 {
                    (v, self.c)
                } else {
                    (v << amt, (v >> (32 - amt)) & 1 != 0)
                }
            }
            SH_LSR => {
                if amt == 0 {
                    (0, v >> 31 != 0)
                } else {
                    (v >> amt, (v >> (amt - 1)) & 1 != 0)
                }
            }
            SH_ASR => {
                if amt == 0 {
                    (((v as i32) >> 31) as u32, v >> 31 != 0)
                } else {
                    (((v as i32) >> amt) as u32, (v >> (amt - 1)) & 1 != 0)
                }
            }
            _ => {
                if amt == 0 {
                    (((self.c as u32) << 31) | (v >> 1), v & 1 != 0)
                } else {
                    (v.rotate_right(amt), (v >> (amt - 1)) & 1 != 0)
                }
            }
        }
    }

    /// Shift by a register amount (the bottom byte of Rs, 0..255). Returns (value, carry out).
    #[inline(always)]
    pub fn shift_reg(&self, typ: u32, amt: u32, v: u32) -> (u32, bool) {
        if amt == 0 {
            return (v, self.c);
        }
        match typ {
            SH_LSL => {
                if amt < 32 {
                    (v << amt, (v >> (32 - amt)) & 1 != 0)
                } else if amt == 32 {
                    (0, v & 1 != 0)
                } else {
                    (0, false)
                }
            }
            SH_LSR => {
                if amt < 32 {
                    (v >> amt, (v >> (amt - 1)) & 1 != 0)
                } else if amt == 32 {
                    (0, v >> 31 != 0)
                } else {
                    (0, false)
                }
            }
            SH_ASR => {
                if amt < 32 {
                    (((v as i32) >> amt) as u32, (v >> (amt - 1)) & 1 != 0)
                } else {
                    (((v as i32) >> 31) as u32, v >> 31 != 0)
                }
            }
            _ => {
                let r = amt & 31;
                if r == 0 {
                    (v, v >> 31 != 0)
                } else {
                    (v.rotate_right(r), (v >> (r - 1)) & 1 != 0)
                }
            }
        }
    }
}
