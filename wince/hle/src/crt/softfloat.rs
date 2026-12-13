//! Soft-float and integer-division helpers that CE ARM compilers call for every floating-point operation and every
//! non-constant division. They are hot, so each one is a few register reads and one host operation.
//!
//! Register conventions (all verified against call sites in the target binaries, see `intdiv`):
//! - doubles: a in R0:R1, b in R2:R3 (low word first); double results in R0:R1.
//! - floats: a in R0, b in R1; float results in R0.
//! - comparisons return 1 or 0 in R0. Every comparison with a NaN is false, except __ned/__nes which are true.
//!
//! Arithmetic is IEEE 754 binary64/binary32 with round-to-nearest-even (bit-exact host arithmetic).
//!
//! Conversions truncate toward zero. Out-of-range values saturate (to INT_MIN/INT_MAX, 0/UINT_MAX, and the 64-bit
//! bounds) and NaN converts to 0; real CE leaves these cases undefined.

use super::util::def;
use crate::api::{ApiCall, ApiResult, ApiTable};
use crate::emu::Emu;

#[inline]
fn d(lo: u32, hi: u32) -> f64 {
    f64::from_bits(lo as u64 | ((hi as u64) << 32))
}
#[inline]
fn da(c: &ApiCall) -> f64 {
    d(c.regs[0], c.regs[1])
}
#[inline]
fn db(c: &ApiCall) -> f64 {
    d(c.regs[2], c.regs[3])
}
#[inline]
fn sa(c: &ApiCall) -> f32 {
    f32::from_bits(c.regs[0])
}
#[inline]
fn sb(c: &ApiCall) -> f32 {
    f32::from_bits(c.regs[1])
}
#[inline]
fn r64(v: u64) -> ApiResult {
    ApiResult::Ret64(v as u32, (v >> 32) as u32)
}
#[inline]
fn arg64(c: &ApiCall) -> u64 {
    c.regs[0] as u64 | ((c.regs[1] as u64) << 32)
}

/// Defines a pure helper over the call's registers (testable without an Emu).
macro_rules! api {
    ($name:ident, |$c:ident| $body:expr) => {
        pub fn $name($c: &ApiCall) -> ApiResult {
            $body
        }
    };
}

// ── double arithmetic ──
api!(addd, |c| ApiResult::f64(da(c) + db(c)));
api!(subd, |c| ApiResult::f64(da(c) - db(c)));
api!(muld, |c| ApiResult::f64(da(c) * db(c)));
api!(divd, |c| ApiResult::f64(da(c) / db(c)));
api!(negd, |c| ApiResult::Ret64(c.regs[0], c.regs[1] ^ 0x8000_0000));
// ── float arithmetic ──
api!(adds, |c| ApiResult::f32(sa(c) + sb(c)));
api!(subs, |c| ApiResult::f32(sa(c) - sb(c)));
api!(muls, |c| ApiResult::f32(sa(c) * sb(c)));
api!(divs, |c| ApiResult::f32(sa(c) / sb(c)));
api!(negs, |c| ApiResult::Ret(c.regs[0] ^ 0x8000_0000));
// ── comparisons ──
api!(eqd, |c| ApiResult::bool(da(c) == db(c)));
api!(ned, |c| ApiResult::bool(da(c) != db(c)));
api!(ltd, |c| ApiResult::bool(da(c) < db(c)));
api!(led, |c| ApiResult::bool(da(c) <= db(c)));
api!(gtd, |c| ApiResult::bool(da(c) > db(c)));
api!(ged, |c| ApiResult::bool(da(c) >= db(c)));
api!(eqs, |c| ApiResult::bool(sa(c) == sb(c)));
api!(nes, |c| ApiResult::bool(sa(c) != sb(c)));
api!(lts, |c| ApiResult::bool(sa(c) < sb(c)));
api!(les, |c| ApiResult::bool(sa(c) <= sb(c)));
api!(gts, |c| ApiResult::bool(sa(c) > sb(c)));
api!(ges, |c| ApiResult::bool(sa(c) >= sb(c)));
// ── conversions (Rust `as` truncates toward zero, saturates, NaN -> 0) ──
api!(dtoi, |c| ApiResult::Ret(da(c) as i32 as u32));
api!(dtou, |c| ApiResult::Ret(da(c) as u32));
api!(dtos, |c| ApiResult::f32(da(c) as f32));
api!(stod, |c| ApiResult::f64(sa(c) as f64));
api!(stoi, |c| ApiResult::Ret(sa(c) as i32 as u32));
api!(stou, |c| ApiResult::Ret(sa(c) as u32));
api!(itod, |c| ApiResult::f64(c.regs[0] as i32 as f64));
api!(itos, |c| ApiResult::f32(c.regs[0] as i32 as f32));
api!(utod, |c| ApiResult::f64(c.regs[0] as f64));
api!(utos, |c| ApiResult::f32(c.regs[0] as f32));
api!(dtoi64, |c| r64(da(c) as i64 as u64));
api!(dtou64, |c| r64(da(c) as u64));
api!(stoi64, |c| r64(sa(c) as i64 as u64));
api!(stou64, |c| r64(sa(c) as u64));
api!(i64tod, |c| ApiResult::f64(arg64(c) as i64 as f64));
api!(u64tod, |c| ApiResult::f64(arg64(c) as f64));
api!(i64tos, |c| ApiResult::f32(arg64(c) as i64 as f32));
api!(u64tos, |c| ApiResult::f32(arg64(c) as f32));

pub fn register(t: &mut ApiTable) {
    macro_rules! reg {
        ($($n:literal => $f:ident),* $(,)?) => {
            $(def(t, $n, |_: &mut Emu, c: &mut ApiCall| $f(c));)*
        };
    }
    reg![
        "__addd" => addd,
        "__subd" => subd,
        "__muld" => muld,
        "__divd" => divd,
        "__negd" => negd,
        "__adds" => adds,
        "__subs" => subs,
        "__muls" => muls,
        "__divs" => divs,
        "__negs" => negs,
        "__eqd" => eqd,
        "__ned" => ned,
        "__ltd" => ltd,
        "__led" => led,
        "__gtd" => gtd,
        "__ged" => ged,
        "__eqs" => eqs,
        "__nes" => nes,
        "__lts" => lts,
        "__les" => les,
        "__gts" => gts,
        "__ges" => ges,
        "__dtoi" => dtoi,
        "__dtou" => dtou,
        "__dtos" => dtos,
        "__stod" => stod,
        "__stoi" => stoi,
        "__stou" => stou,
        "__itod" => itod,
        "__itos" => itos,
        "__utod" => utod,
        "__utos" => utos,
        "__dtoi64" => dtoi64,
        "__dtou64" => dtou64,
        "__stoi64" => stoi64,
        "__stou64" => stou64,
        "__i64tod" => i64tod,
        "__u64tod" => u64tod,
        "__i64tos" => i64tos,
        "__u64tos" => u64tos,
    ];
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(regs: [u32; 4]) -> ApiCall {
        ApiCall { dll: "coredll.dll", name: "", tid: 1, retry: 0, timed_out: false, sp: 0, regs }
    }
    fn dd(a: f64, b: f64) -> ApiCall {
        let (x, y) = (a.to_bits(), b.to_bits());
        call([x as u32, (x >> 32) as u32, y as u32, (y >> 32) as u32])
    }
    fn ss(a: f32, b: f32) -> ApiCall {
        call([a.to_bits(), b.to_bits(), 0, 0])
    }
    fn bits(r: ApiResult) -> (u32, u32) {
        match r {
            ApiResult::Ret(v) => (v, 0),
            ApiResult::Ret64(a, b) => (a, b),
            _ => panic!(),
        }
    }
    fn f64r(r: ApiResult) -> f64 {
        let (a, b) = bits(r);
        d(a, b)
    }

    fn f32r(r: ApiResult) -> f32 {
        f32::from_bits(bits(r).0)
    }

    #[test]
    fn double_arith_bit_exact() {
        assert_eq!(f64r(addd(&dd(0.1, 0.2))).to_bits(), (0.1f64 + 0.2).to_bits());
        assert_eq!(f64r(subd(&dd(1.0, 0.75))), 0.25);
        assert_eq!(f64r(muld(&dd(1.5, -2.0))), -3.0);
        assert_eq!(f64r(divd(&dd(1.0, 3.0))).to_bits(), (1.0f64 / 3.0).to_bits());
        assert_eq!(f64r(addd(&dd(-0.0, 0.0))).to_bits(), 0); // -0 + 0 = +0
        assert_eq!(f64r(muld(&dd(-0.0, 5.0))).to_bits(), (-0.0f64).to_bits());
        assert_eq!(f64r(divd(&dd(1.0, 0.0))), f64::INFINITY);
        assert_eq!(f64r(divd(&dd(-1.0, 0.0))), f64::NEG_INFINITY);
        assert!(f64r(subd(&dd(f64::INFINITY, f64::INFINITY))).is_nan());
        assert!(f64r(divd(&dd(0.0, 0.0))).is_nan());
        assert_eq!(f64r(addd(&dd(1.0, 2f64.powi(-53)))), 1.0); // tie -> even
        assert_eq!(f64r(addd(&dd(1.0 + 2f64.powi(-52), 2f64.powi(-53)))), 1.0 + 2.0 * 2f64.powi(-52));
        assert_eq!(f64r(muld(&dd(f64::MAX, 2.0))), f64::INFINITY);
        assert_eq!(f64r(muld(&dd(f64::MIN_POSITIVE, 0.5))), f64::MIN_POSITIVE / 2.0); // subnormal
    }

    #[test]
    fn float_arith_bit_exact() {
        assert_eq!(f32r(adds(&ss(0.1, 0.2))).to_bits(), (0.1f32 + 0.2).to_bits());
        assert_eq!(f32r(subs(&ss(1.0, 3.0))), -2.0);
        assert_eq!(f32r(muls(&ss(3.0, 0.5))), 1.5);
        assert_eq!(f32r(divs(&ss(1.0, 3.0))).to_bits(), (1.0f32 / 3.0).to_bits());
        assert_eq!(f32r(divs(&ss(1.0, -0.0))), f32::NEG_INFINITY);
        assert_eq!(bits(negs(&ss(0.0, 0.0))).0, 0x8000_0000);
        assert_eq!(f32r(negs(&ss(-2.5, 0.0))), 2.5);
    }

    #[test]
    fn comparisons_with_nan() {
        let n = dd(f64::NAN, 1.0);
        for f in [eqd, ltd, led, gtd, ged] {
            assert_eq!(bits(f(&n)).0, 0);
        }
        assert_eq!(bits(ned(&n)).0, 1);
        let z = dd(-0.0, 0.0);
        assert_eq!(bits(eqd(&z)).0, 1);
        assert_eq!(bits(led(&z)).0, 1);
        assert_eq!(bits(ltd(&z)).0, 0);
        assert_eq!(bits(ltd(&dd(1.0, 2.0))).0, 1);
        assert_eq!(bits(gtd(&dd(f64::INFINITY, f64::MAX))).0, 1);
        let ns = ss(f32::NAN, f32::NAN);
        for f in [eqs, lts, les, gts, ges] {
            assert_eq!(bits(f(&ns)).0, 0);
        }
        assert_eq!(bits(nes(&ns)).0, 1);
        assert_eq!(bits(ges(&ss(2.0, 2.0))).0, 1);
    }

    #[test]
    fn conversions_and_boundaries() {
        let d1 = |v: f64| dd(v, 0.0);
        assert_eq!(bits(dtoi(&d1(-2.9))).0 as i32, -2);
        assert_eq!(bits(dtoi(&d1(2.9))).0, 2);
        assert_eq!(bits(dtoi(&d1(3e9))).0 as i32, i32::MAX);
        assert_eq!(bits(dtoi(&d1(-3e9))).0 as i32, i32::MIN);
        assert_eq!(bits(dtoi(&d1(-2147483648.0))).0 as i32, i32::MIN);
        assert_eq!(bits(dtoi(&d1(f64::NAN))).0, 0);
        assert_eq!(bits(dtou(&d1(-1.0))).0, 0);
        assert_eq!(bits(dtou(&d1(4294967295.9))).0, u32::MAX);
        assert_eq!(bits(dtou(&d1(3e9))).0, 3_000_000_000);
        assert_eq!(f32r(dtos(&d1(1e40))), f32::INFINITY);
        assert_eq!(f32r(dtos(&d1(0.1))), 0.1f32);
        assert_eq!(f64r(stod(&ss(0.1, 0.0))), 0.1f32 as f64);
        assert_eq!(bits(stoi(&ss(-7.99, 0.0))).0 as i32, -7);
        assert_eq!(bits(stou(&ss(7.99, 0.0))).0, 7);
        assert_eq!(f64r(itod(&call([(-5i32) as u32, 0, 0, 0]))), -5.0);
        assert_eq!(f64r(itod(&call([0x8000_0000, 0, 0, 0]))), -2147483648.0);
        assert_eq!(f64r(utod(&call([0xFFFF_FFFF, 0, 0, 0]))), 4294967295.0);
        assert_eq!(f32r(itos(&call([(-3i32) as u32, 0, 0, 0]))), -3.0);
        assert_eq!(f32r(utos(&call([16_777_217, 0, 0, 0]))), 16_777_216.0); // tie -> even
        assert_eq!(f32r(utos(&call([u32::MAX, 0, 0, 0]))), 4294967296.0);
        assert_eq!(f64r(i64tod(&call([0xFFFF_FFFF, 0xFFFF_FFFF, 0, 0]))), -1.0);
        assert_eq!(f64r(u64tod(&call([0, 1, 0, 0]))), 4294967296.0);
        assert_eq!(bits(dtoi64(&d1(-1.5))), (0xFFFF_FFFF, 0xFFFF_FFFF));
        assert_eq!(bits(dtou64(&d1(4294967296.0))), (0, 1));
    }

    #[test]
    fn neg_flips_sign_only() {
        let nan = f64::from_bits(0x7FF8_0000_0000_1234);
        let r = bits(negd(&dd(nan, 0.0)));
        assert_eq!(d(r.0, r.1).to_bits(), 0xFFF8_0000_0000_1234);
        let r = bits(negd(&dd(0.0, 0.0)));
        assert_eq!(d(r.0, r.1).to_bits(), (-0.0f64).to_bits());
    }
}
