//! printf floating-point conversions, formatted like the MSVC CRT of the CE 5.0 era:
//! - exponents always have at least 3 digits: "1.000000e+000", "1.5E-010";
//! - -0.0 prints a minus sign ("-0.000000");
//! - infinities and NaNs print as "1.#INF", "1.#QNAN", "1.#SNAN" and "-1.#IND" (the default "indefinite" NaN, whose
//!   sign bit is set), with the sign of the value, padded
//!   with zeros to the precision for %e/%f ("1.#INF00"); unlike MSVC we do not round these strings when the
//!   precision is shorter than the text.
//! - like MSVC's _fltout, at most 17 significant digits are exact; later digits are zeros, and rounding to the
//!   precision is half-up on that 17-digit string ("%.0f" of 0.5 is "1", "%.20f" of 0.1 is
//!   "0.10000000000000001000").

/// Bits of the x86/ARM "indefinite" quiet NaN with the sign set (MSVC prints it as "-1.#IND").
const INDEFINITE_BITS: u64 = 0xFFF8_0000_0000_0000;
const QUIET_BIT: u64 = 0x0008_0000_0000_0000;

/// Formats |v| for conversion `conv` (e E f g G). Returns (negative, body). `alt` is the '#' flag.
pub fn format_float(v: f64, conv: u8, prec: Option<usize>, alt: bool) -> (bool, String) {
    let neg = v.is_sign_negative();
    let a = v.abs();
    let upper = conv.is_ascii_uppercase();
    let prec = prec.unwrap_or(6);
    let body = if !v.is_finite() {
        special(v, conv, prec)
    } else {
        match conv.to_ascii_lowercase() {
            b'e' => fmt_e(a, prec, alt),
            b'f' => fmt_f(a, prec, alt),
            _ => fmt_g(a, prec, alt),
        }
    };
    let body = if upper { body.to_ascii_uppercase() } else { body };
    // MSVC prints the sign of every NaN ("-1.#QNAN0" for a negative quiet NaN with a payload).
    (neg, body)
}

fn special(v: f64, conv: u8, prec: usize) -> String {
    let core = if v.is_infinite() {
        "1.#INF"
    } else if v.to_bits() == INDEFINITE_BITS {
        "1.#IND"
    } else if v.to_bits() & QUIET_BIT != 0 {
        "1.#QNAN"
    } else {
        "1.#SNAN"
    };
    let mut s = core.to_string();
    let lc = conv.to_ascii_lowercase();
    if lc == b'e' || lc == b'f' {
        let after_dot = s.len() - 2;
        while s.len() - 2 < prec.max(after_dot) {
            s.push('0');
        }
        if lc == b'e' {
            s.push_str("e+000");
        }
    }
    s
}

/// 17 significant decimal digits of a finite |v| (what the MSVC CRT's _fltout produces) and the decimal exponent
/// of the first digit.
fn decimal(a: f64) -> (Vec<u8>, i32) {
    if a == 0.0 {
        return (vec![0; 17], 0);
    }
    let s = format!("{:.16e}", a);
    let (m, e) = s.split_once('e').unwrap();
    (m.bytes().filter(u8::is_ascii_digit).map(|b| b - b'0').collect(), e.parse().unwrap())
}

/// Keeps `keep` leading digits, rounding half up on the 17-digit string like MSVC (0.5 -> "1", 2.5 -> "3").
/// A carry out of the first digit prepends a 1 and bumps the exponent.
fn round_at(d: &[u8], e: i32, keep: i32) -> (Vec<u8>, i32) {
    if keep < 0 {
        return (Vec::new(), e);
    }
    let k = keep as usize;
    let mut out: Vec<u8> = (0..k).map(|i| d.get(i).copied().unwrap_or(0)).collect();
    let mut e = e;
    if d.get(k).copied().unwrap_or(0) >= 5 {
        let mut i = k;
        loop {
            if i == 0 {
                out.insert(0, 1);
                e += 1;
                break;
            }
            i -= 1;
            if out[i] == 9 {
                out[i] = 0;
            } else {
                out[i] += 1;
                break;
            }
        }
    }
    (out, e)
}

fn exp_suffix(e: i32) -> String {
    format!("e{}{:03}", if e < 0 { '-' } else { '+' }, e.unsigned_abs())
}

/// (mantissa "d.ddd", exponent) with `prec` digits after the point.
fn e_parts(a: f64, prec: usize, alt: bool) -> (String, i32) {
    let (d, e) = decimal(a);
    let (r, e) = round_at(&d, e, prec as i32 + 1);
    let mut m = String::with_capacity(prec + 2);
    m.push((b'0' + r[0]) as char);
    if prec > 0 || alt {
        m.push('.');
    }
    for &x in &r[1..=prec] {
        m.push((b'0' + x) as char);
    }
    (m, if a == 0.0 { 0 } else { e })
}

fn fmt_e(a: f64, prec: usize, alt: bool) -> String {
    let (m, e) = e_parts(a, prec, alt);
    m + &exp_suffix(e)
}

fn fmt_f(a: f64, prec: usize, alt: bool) -> String {
    let (d, e) = decimal(a);
    let (r, e) = round_at(&d, e, e + 1 + prec as i32);
    let digit = |i: i32| if i < 0 { 0 } else { r.get(i as usize).copied().unwrap_or(0) };
    let mut s = String::new();
    if r.is_empty() || e < 0 {
        s.push('0');
    } else {
        for i in 0..=e {
            s.push((b'0' + digit(i)) as char);
        }
    }
    if prec > 0 || alt {
        s.push('.');
    }
    for j in 0..prec as i32 {
        s.push((b'0' + if r.is_empty() { 0 } else { digit(e + 1 + j) }) as char);
    }
    s
}

fn strip_zeros(s: &mut String) {
    if s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
}

fn fmt_g(a: f64, prec: usize, alt: bool) -> String {
    let p = if prec == 0 { 1 } else { prec };
    let x = e_parts(a, p - 1, false).1;
    let mut s = if x < -4 || x >= p as i32 {
        let (mut m, e) = e_parts(a, p - 1, alt);
        if !alt {
            strip_zeros(&mut m);
        }
        return m + &exp_suffix(e);
    } else {
        fmt_f(a, (p as i32 - 1 - x).max(0) as usize, alt)
    };
    if !alt {
        strip_zeros(&mut s);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    fn f(v: f64, conv: u8, prec: Option<usize>) -> String {
        let (n, b) = format_float(v, conv, prec, false);
        if n { format!("-{b}") } else { b }
    }

    #[test]
    fn msvc_style() {
        assert_eq!(f(1.0, b'e', None), "1.000000e+000");
        assert_eq!(f(-1.5e-10, b'E', Some(1)), "-1.5E-010");
        assert_eq!(f(1e300, b'e', Some(2)), "1.00e+300");
        assert_eq!(f(1.23456, b'f', Some(2)), "1.23");
        assert_eq!(f(-0.0, b'f', None), "-0.000000");
        assert_eq!(f(0.5, b'f', Some(0)), "1");
        assert_eq!(f(2.5, b'f', Some(0)), "3");
        assert_eq!(f(0.125, b'f', Some(2)), "0.13");
        assert_eq!(f(0.1, b'f', Some(20)), "0.10000000000000001000");
        assert_eq!(f(9.999, b'f', Some(2)), "10.00");
        assert_eq!(f(9.96, b'e', Some(1)), "1.0e+001");
        assert_eq!(f(0.004, b'f', Some(2)), "0.00");
        assert_eq!(f(0.006, b'f', Some(2)), "0.01");
        assert_eq!(f(123456789.0, b'f', Some(1)), "123456789.0");
        assert_eq!(f(0.0, b'e', Some(2)), "0.00e+000");
        assert_eq!(f(100000.0, b'g', None), "100000");
        assert_eq!(f(1000000.0, b'g', None), "1e+006");
        assert_eq!(f(0.0001, b'g', None), "0.0001");
        assert_eq!(f(0.00001, b'g', None), "1e-005");
        assert_eq!(f(1.5, b'G', Some(0)), "2");
        assert_eq!(f(0.0, b'g', None), "0");
        assert_eq!(f(123.456, b'g', Some(4)), "123.5");
        assert_eq!(format_float(1.0, b'g', None, true).1, "1.00000");
        assert_eq!(format_float(1.0, b'e', Some(0), true).1, "1.e+000");
    }

    #[test]
    fn specials() {
        assert_eq!(f(f64::INFINITY, b'f', None), "1.#INF00");
        assert_eq!(f(f64::NEG_INFINITY, b'e', None), "-1.#INF00e+000");
        assert_eq!(f(f64::INFINITY, b'g', None), "1.#INF");
        assert_eq!(f(f64::from_bits(INDEFINITE_BITS), b'f', None), "-1.#IND00");
        assert_eq!(f(f64::from_bits(0x7FF8_0000_0000_0001), b'f', None), "1.#QNAN0");
        assert_eq!(f(f64::from_bits(0x7FF0_0000_0000_0001), b'f', None), "1.#SNAN0");
    }
}
