//! <math.h> and <stdlib.h> integer helpers. Each double arrives as two words (low first, no alignment) and comes back
//! in R0:R1; floats travel in R0. Special values follow C99 Annex F (the host libm); MSVC's _matherr hooks and errno
//! are not emulated.

use super::util::def;
use crate::api::{ApiCall, ApiResult, ApiTable};
use crate::emu::Emu;
use crate::mem;

/// frexp: (mantissa in [0.5, 1), exponent) with x = m * 2^e. 0, inf and NaN return (x, 0).
pub fn frexp(x: f64) -> (f64, i32) {
    if x == 0.0 || !x.is_finite() {
        return (x, 0);
    }
    let bits = x.to_bits();
    let exp = ((bits >> 52) & 0x7FF) as i32;
    if exp == 0 {
        // Subnormal: scale into the normal range first.
        let (m, e) = frexp(x * 2f64.powi(64));
        return (m, e - 64);
    }
    let m = f64::from_bits((bits & !(0x7FFu64 << 52)) | (1022u64 << 52));
    (m, exp - 1022)
}

/// modf: (fractional part, integer part), both with the sign of x. modf(inf) = (0, inf).
pub fn modf(x: f64) -> (f64, f64) {
    let ip = x.trunc();
    let fp = if x.is_infinite() { 0.0f64.copysign(x) } else { (x - ip).copysign(x) };
    (fp, ip)
}

macro_rules! unary {
    ($name:ident, $f:expr) => {
        fn $name(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
            let x = c.arg_f64(e, 0);
            let f: fn(f64) -> f64 = $f;
            ApiResult::f64(f(x))
        }
    };
}

unary!(m_sin, f64::sin);
unary!(m_cos, f64::cos);
unary!(m_tan, f64::tan);
unary!(m_asin, f64::asin);
unary!(m_acos, f64::acos);
unary!(m_atan, f64::atan);
unary!(m_exp, f64::exp);
unary!(m_log, f64::ln);
unary!(m_log10, f64::log10);
unary!(m_sqrt, f64::sqrt);
unary!(m_floor, f64::floor);
unary!(m_ceil, f64::ceil);
unary!(m_fabs, f64::abs);
unary!(m_sinh, f64::sinh);
unary!(m_cosh, f64::cosh);
unary!(m_tanh, f64::tanh);

fn m_atan2(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (y, x) = (c.arg_f64(e, 0), c.arg_f64(e, 2));
    ApiResult::f64(y.atan2(x))
}

fn m_pow(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (x, y) = (c.arg_f64(e, 0), c.arg_f64(e, 2));
    ApiResult::f64(x.powf(y))
}

fn m_fmod(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (x, y) = (c.arg_f64(e, 0), c.arg_f64(e, 2));
    ApiResult::f64(x % y)
}

/// ldexp/scalbn: x * 2^n with a single final rounding (the musl algorithm). Scaling in steps of 2^1023 and
/// 2^(-1022+53) keeps every intermediate exact, so subnormal and overflowing results round correctly.
pub fn ldexp(mut x: f64, mut n: i32) -> f64 {
    let p1023 = f64::from_bits(0x7FE0_0000_0000_0000); // 2^1023
    let pm969 = f64::from_bits(0x0360_0000_0000_0000); // 2^-969 = 2^-1022 * 2^53
    if n > 1023 {
        x *= p1023;
        n -= 1023;
        if n > 1023 {
            x *= p1023;
            n -= 1023;
            n = n.min(1023);
        }
    } else if n < -1022 {
        x *= pm969;
        n += 969;
        if n < -1022 {
            x *= pm969;
            n += 969;
            n = n.max(-1022);
        }
    }
    x * f64::from_bits(((0x3FF + n) as u64) << 52)
}

fn m_ldexp(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (x, n) = (c.arg_f64(e, 0), c.arg_i(e, 2));
    ApiResult::f64(ldexp(x, n))
}

fn m_modf(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let x = c.arg_f64(e, 0);
    let p = c.arg(e, 2);
    let (fp, ip) = modf(x);
    if p != 0 {
        mem::w64(e, p, ip.to_bits());
    }
    ApiResult::f64(fp)
}

fn m_frexp(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let x = c.arg_f64(e, 0);
    let p = c.arg(e, 2);
    let (m, ex) = frexp(x);
    if p != 0 {
        mem::w32(e, p, ex as u32);
    }
    ApiResult::f64(m)
}

fn m_sqrtf(_: &mut Emu, c: &mut ApiCall) -> ApiResult {
    ApiResult::f32(f32::from_bits(c.regs[0]).sqrt())
}

fn m_fabsf(_: &mut Emu, c: &mut ApiCall) -> ApiResult {
    ApiResult::Ret(c.regs[0] & 0x7FFF_FFFF)
}

fn m_abs(_: &mut Emu, c: &mut ApiCall) -> ApiResult {
    ApiResult::Ret((c.regs[0] as i32).wrapping_abs() as u32)
}

pub fn register(t: &mut ApiTable) {
    def(t, "sin", m_sin);
    def(t, "cos", m_cos);
    def(t, "tan", m_tan);
    def(t, "asin", m_asin);
    def(t, "acos", m_acos);
    def(t, "atan", m_atan);
    def(t, "atan2", m_atan2);
    def(t, "exp", m_exp);
    def(t, "log", m_log);
    def(t, "log10", m_log10);
    def(t, "pow", m_pow);
    def(t, "sqrt", m_sqrt);
    def(t, "floor", m_floor);
    def(t, "ceil", m_ceil);
    def(t, "fmod", m_fmod);
    def(t, "modf", m_modf);
    def(t, "frexp", m_frexp);
    def(t, "ldexp", m_ldexp);
    def(t, "fabs", m_fabs);
    def(t, "sinh", m_sinh);
    def(t, "cosh", m_cosh);
    def(t, "tanh", m_tanh);
    def(t, "sqrtf", m_sqrtf);
    def(t, "fabsf", m_fabsf);
    def(t, "abs", m_abs);
    def(t, "labs", m_abs);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frexp_values() {
        assert_eq!(frexp(8.0), (0.5, 4));
        assert_eq!(frexp(-3.0), (-0.75, 2));
        assert_eq!(frexp(0.0), (0.0, 0));
        assert_eq!(frexp(1.0), (0.5, 1));
        let (m, e) = frexp(f64::MIN_POSITIVE / 4.0);
        assert_eq!((m, e), (0.5, -1023));
        assert_eq!(frexp(f64::INFINITY).0, f64::INFINITY);
    }

    #[test]
    fn modf_values() {
        assert_eq!(modf(3.75), (0.75, 3.0));
        assert_eq!(modf(-3.75), (-0.75, -3.0));
        assert_eq!(modf(f64::NEG_INFINITY), (-0.0, f64::NEG_INFINITY));
        assert_eq!(modf(-2.0).0.to_bits(), (-0.0f64).to_bits());
    }

    #[test]
    fn host_math_semantics() {
        assert!((5.5f64 % 0.0).is_nan());
        assert_eq!(-5.5f64 % 2.0, -1.5);
        assert_eq!(1f64.powf(f64::NAN), 1.0);
        assert_eq!(0f64.ln(), f64::NEG_INFINITY);
    }
}
