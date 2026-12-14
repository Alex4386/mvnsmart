//! Integer division helpers (__rt_sdiv, __rt_udiv, __rt_[su]div64by64, __rt_[su]rem64by64).
//!
//! Register convention, verified by disassembling call sites in the target binaries (all calls are ARM code that
//! loads the IAT slot and does `mov lr, pc; bx r3`):
//! - __rt_sdiv / __rt_udiv: DIVISOR in R0, DIVIDEND in R1; quotient in R0, remainder in R1.
//!   App.exe 0xda244: `mov r0, #8; ldr r1, [global]` then __rt_udiv, and the result in R0 is used as the
//!   quotient. 0xc766c: `mov r0, #100; mul r1, r3, r0; mov r0, r4` (x*100 / total). 0x46b04: rand() goes to R1,
//!   the count to R0, and after the call `mov r5, r1` takes the remainder (rand() % n). Many sites test R0 against
//!   0 right before the call (the divide-by-zero guard on the divisor), e.g. 0x4ac44:
//!   `cmp r11, #0; beq ..; mov r0, r11; mov r1, r10` then the call (independently re-checked in the audit).
//! - __rt_sdiv64by64: DIVIDEND in R0:R1, DIVISOR in R2:R3 (note: the opposite order of the 32-bit helpers);
//!   quotient in R0:R1. mfcce400.dll 0x10c89c: `subs r0, r2, r0; sbc r1, r3, r1; ldr r2, =10000000; mov r3, #0`
//!   (a FILETIME difference divided by 10^7), 0x10ca44: R2:R3 = 86400 (seconds per day), and 0x102050 (MulDiv):
//!   `smull r0, r1, r3, r1; mov r3, r2, asr #31` (a*b / c with c sign-extended into R2:R3).
//!   We also leave the remainder in R2:R3. The rem64by64 variants take the same arguments and return the
//!   remainder in R0:R1.
//!
//! Division by zero: real CE raises EXCEPTION_INT_DIVIDE_BY_ZERO; we log a warning and return 0 (quotient and
//! remainder). INT_MIN / -1 wraps to INT_MIN with remainder 0.

use super::util::{def, set_reg};
use crate::api::{ApiCall, ApiResult, ApiTable};
use crate::emu::Emu;
use crate::platform::LogLevel;

/// (quotient, remainder) of dividend / divisor, or None on division by zero.
pub fn sdiv32(divisor: u32, dividend: u32) -> Option<(u32, u32)> {
    let (n, d) = (dividend as i32, divisor as i32);
    if d == 0 {
        return None;
    }
    Some((n.wrapping_div(d) as u32, n.wrapping_rem(d) as u32))
}

pub fn udiv32(divisor: u32, dividend: u32) -> Option<(u32, u32)> {
    if divisor == 0 {
        return None;
    }
    Some((dividend / divisor, dividend % divisor))
}

pub fn sdiv64(dividend: u64, divisor: u64) -> Option<(u64, u64)> {
    let (n, d) = (dividend as i64, divisor as i64);
    if d == 0 {
        return None;
    }
    Some((n.wrapping_div(d) as u64, n.wrapping_rem(d) as u64))
}

pub fn udiv64(dividend: u64, divisor: u64) -> Option<(u64, u64)> {
    if divisor == 0 {
        return None;
    }
    Some((dividend / divisor, dividend % divisor))
}

fn div_zero(emu: &mut Emu, c: &ApiCall) {
    emu.log(LogLevel::Warn, "crt", &format!("{}: integer division by zero, returning 0", c.name));
}

fn rt_sdiv(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    match sdiv32(c.regs[0], c.regs[1]) {
        Some((q, r)) => ApiResult::Ret64(q, r),
        None => {
            div_zero(emu, c);
            ApiResult::Ret64(0, 0)
        }
    }
}

fn rt_udiv(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    match udiv32(c.regs[0], c.regs[1]) {
        Some((q, r)) => ApiResult::Ret64(q, r),
        None => {
            div_zero(emu, c);
            ApiResult::Ret64(0, 0)
        }
    }
}

fn div64(emu: &mut Emu, c: &ApiCall, signed: bool, want_rem: bool) -> ApiResult {
    let n = c.regs[0] as u64 | ((c.regs[1] as u64) << 32);
    let d = c.regs[2] as u64 | ((c.regs[3] as u64) << 32);
    let r = if signed { sdiv64(n, d) } else { udiv64(n, d) };
    let (q, rem) = r.unwrap_or_else(|| {
        div_zero(emu, c);
        (0, 0)
    });
    let (out, other) = if want_rem { (rem, q) } else { (q, rem) };
    set_reg(emu, 2, other as u32);
    set_reg(emu, 3, (other >> 32) as u32);
    ApiResult::Ret64(out as u32, (out >> 32) as u32)
}

/// __rt_srsh / __rt_ursh(value: r0:r1, shift: r2): 64-bit right shift (arithmetic / logical); shifts of 64 or
/// more give the sign fill / 0.
fn rsh64(c: &ApiCall, signed: bool) -> ApiResult {
    let v = c.regs[0] as u64 | ((c.regs[1] as u64) << 32);
    let n = c.regs[2].min(63);
    let out = if signed {
        ((v as i64) >> n) as u64
    } else if c.regs[2] >= 64 {
        0
    } else {
        v >> n
    };
    ApiResult::Ret64(out as u32, (out >> 32) as u32)
}

pub fn register(t: &mut ApiTable) {
    def(t, "__rt_sdiv", rt_sdiv);
    def(t, "__rt_udiv", rt_udiv);
    def(t, "__rt_sdiv64by64", |e, c| div64(e, c, true, false));
    def(t, "__rt_udiv64by64", |e, c| div64(e, c, false, false));
    def(t, "__rt_srem64by64", |e, c| div64(e, c, true, true));
    def(t, "__rt_urem64by64", |e, c| div64(e, c, false, true));
    def(t, "__rt_srsh", |_, c| rsh64(c, true));
    def(t, "__rt_ursh", |_, c| rsh64(c, false));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn divisor_first_32() {
        // __rt_udiv(R0 = 8, R1 = 100) = 12 rem 4
        assert_eq!(udiv32(8, 100), Some((12, 4)));
        assert_eq!(udiv32(0, 100), None);
        assert_eq!(udiv32(3, u32::MAX), Some((0x5555_5555, 0)));
        // __rt_sdiv(R0 = 3, R1 = -7) = -2 rem -1 (C truncation)
        assert_eq!(sdiv32(3, (-7i32) as u32), Some(((-2i32) as u32, (-1i32) as u32)));
        assert_eq!(sdiv32((-3i32) as u32, 7), Some(((-2i32) as u32, 1)));
        assert_eq!(sdiv32((-1i32) as u32, i32::MIN as u32), Some((i32::MIN as u32, 0)));
        assert_eq!(sdiv32(0, 1), None);
    }

    #[test]
    fn dividend_first_64() {
        // FILETIME difference / 10^7
        assert_eq!(udiv64(864_000_000_000, 10_000_000), Some((86_400, 0)));
        assert_eq!(sdiv64((-10i64) as u64, 3), Some(((-3i64) as u64, (-1i64) as u64)));
        assert_eq!(sdiv64(i64::MIN as u64, u64::MAX), Some((i64::MIN as u64, 0)));
        assert_eq!(udiv64(u64::MAX, 0x1_0000_0000), Some((0xFFFF_FFFF, 0xFFFF_FFFF)));
        assert_eq!(sdiv64(5, 0), None);
    }
}
