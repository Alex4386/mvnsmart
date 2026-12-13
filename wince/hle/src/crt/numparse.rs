//! Pure number parsing and formatting shared by strtol/wcstol, strtod/wcstod, atoi, sscanf and _itow.
//! Inputs are UTF-16 units; narrow strings are widened byte by byte (only ASCII matters for numbers).

use super::constants::*;

/// C-locale isspace: space, \t, \n, \v, \f, \r.
pub fn is_space(c: u16) -> bool {
    c == 0x20 || (0x09..=0x0D).contains(&c)
}

fn digit_val(c: u16) -> Option<u32> {
    match c {
        0x30..=0x39 => Some((c - 0x30) as u32),
        0x41..=0x5A => Some((c - 0x41) as u32 + 10),
        0x61..=0x7A => Some((c - 0x61) as u32 + 10),
        _ => None,
    }
}

/// Result of scanning an integer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IntScan {
    pub neg: bool,
    /// Magnitude, saturated at u64::MAX when `overflow`.
    pub mag: u64,
    pub overflow: bool,
    /// Units consumed (0 if no digits were found: then nothing is consumed).
    pub end: usize,
}

/// Scans [ws][sign][prefix]digits like strtol. `base` 0 auto-detects (0x = 16, leading 0 = 8, else 10).
/// `limit` bounds the number of units examined (for sscanf widths); None = unbounded.
pub fn scan_int(s: &[u16], base: u32, limit: Option<usize>, skip_ws: bool) -> IntScan {
    let s = &s[..limit.map_or(s.len(), |l| l.min(s.len()))];
    let mut i = 0;
    if skip_ws {
        while i < s.len() && is_space(s[i]) {
            i += 1;
        }
    }
    let mut neg = false;
    if i < s.len() && (s[i] == b'+' as u16 || s[i] == b'-' as u16) {
        neg = s[i] == b'-' as u16;
        i += 1;
    }
    let mut base = base;
    let at = |k: usize| s.get(k).copied().unwrap_or(0);
    let is_x = |c: u16| c == b'x' as u16 || c == b'X' as u16;
    let hex_follows = |k: usize| digit_val(at(k)).is_some_and(|d| d < 16);
    // `zero_end` is where a lone "0" ends if "0x" turns out to have no hex digits.
    let mut zero_end = None;
    if (base == 0 || base == 16) && at(i) == b'0' as u16 && is_x(at(i + 1)) {
        if hex_follows(i + 2) {
            i += 2;
            base = 16;
        } else {
            zero_end = Some(i + 1);
            base = 16;
        }
    } else if base == 0 {
        base = if at(i) == b'0' as u16 { 8 } else { 10 };
    }
    if let Some(e) = zero_end {
        return IntScan { neg, mag: 0, overflow: false, end: e };
    }
    if !(2..=36).contains(&base) {
        return IntScan { neg: false, mag: 0, overflow: false, end: 0 };
    }
    let start = i;
    let mut mag: u64 = 0;
    let mut overflow = false;
    while i < s.len() {
        let Some(d) = digit_val(s[i]).filter(|&d| d < base) else { break };
        match mag.checked_mul(base as u64).and_then(|m| m.checked_add(d as u64)) {
            Some(m) => mag = m,
            None => {
                overflow = true;
                mag = u64::MAX;
            }
        }
        i += 1;
    }
    if i == start {
        return IntScan { neg: false, mag: 0, overflow: false, end: 0 };
    }
    IntScan { neg, mag, overflow, end: i }
}

/// strtol/wcstol: (value, units consumed; 0 = no conversion, endptr = nptr). Out of range clamps to LONG_MAX/LONG_MIN.
pub fn strtol(s: &[u16], base: u32) -> (i32, usize, bool) {
    let r = scan_int(s, base, None, true);
    let limit: u64 = if r.neg { 0x8000_0000 } else { 0x7FFF_FFFF };
    if r.overflow || r.mag > limit {
        return (if r.neg { LONG_MIN } else { LONG_MAX }, r.end, true);
    }
    let v = if r.neg { (r.mag as i64).wrapping_neg() as i32 } else { r.mag as i32 };
    (v, r.end, false)
}

/// strtoul/wcstoul: a leading '-' negates the unsigned result (C semantics). Out of range gives ULONG_MAX.
pub fn strtoul(s: &[u16], base: u32) -> (u32, usize, bool) {
    let r = scan_int(s, base, None, true);
    if r.overflow || r.mag > ULONG_MAX as u64 {
        return (ULONG_MAX, r.end, true);
    }
    let v = r.mag as u32;
    (if r.neg { v.wrapping_neg() } else { v }, r.end, false)
}

/// atoi/atol/_wtol: decimal, accumulates with 32-bit wraparound like the classic MS CRT (no clamping).
pub fn atol(s: &[u16]) -> i32 {
    let mut i = 0;
    while i < s.len() && is_space(s[i]) {
        i += 1;
    }
    let mut neg = false;
    if i < s.len() && (s[i] == b'+' as u16 || s[i] == b'-' as u16) {
        neg = s[i] == b'-' as u16;
        i += 1;
    }
    let mut total: u32 = 0;
    while i < s.len() && (0x30..=0x39).contains(&s[i]) {
        total = total.wrapping_mul(10).wrapping_add((s[i] - 0x30) as u32);
        i += 1;
    }
    if neg { total.wrapping_neg() as i32 } else { total as i32 }
}

/// Scans a floating-point number: [ws][sign]digits[.digits][(e|E)[sign]digits]. Returns (value, units consumed);
/// consumed = 0 when there is no number. Overflow gives +-inf (HUGE_VAL), underflow 0. Correctly rounded.
pub fn scan_float(s: &[u16], limit: Option<usize>, skip_ws: bool) -> (f64, usize) {
    let s = &s[..limit.map_or(s.len(), |l| l.min(s.len()))];
    let mut i = 0;
    if skip_ws {
        while i < s.len() && is_space(s[i]) {
            i += 1;
        }
    }
    let mut text = String::new();
    if i < s.len() && (s[i] == b'+' as u16 || s[i] == b'-' as u16) {
        text.push(s[i] as u8 as char);
        i += 1;
    }
    let is_d = |c: u16| (0x30..=0x39).contains(&c);
    let mut digits = 0;
    while i < s.len() && is_d(s[i]) {
        text.push(s[i] as u8 as char);
        i += 1;
        digits += 1;
    }
    if i < s.len() && s[i] == b'.' as u16 {
        let save = i;
        i += 1;
        let mut frac = String::from(".");
        while i < s.len() && is_d(s[i]) {
            frac.push(s[i] as u8 as char);
            i += 1;
            digits += 1;
        }
        if digits == 0 {
            i = save;
        } else {
            text.push_str(&frac);
        }
    }
    if digits == 0 {
        return (0.0, 0);
    }
    if i < s.len() && (s[i] == b'e' as u16 || s[i] == b'E' as u16) {
        let mut j = i + 1;
        let mut exp = String::from("e");
        if j < s.len() && (s[j] == b'+' as u16 || s[j] == b'-' as u16) {
            exp.push(s[j] as u8 as char);
            j += 1;
        }
        let ds = j;
        while j < s.len() && is_d(s[j]) {
            exp.push(s[j] as u8 as char);
            j += 1;
        }
        if j > ds {
            text.push_str(&exp);
            i = j;
        }
    }
    (text.parse::<f64>().unwrap_or(0.0), i)
}

/// _itow/_ltow/_itoa: signed only for radix 10 (MS behaviour); other radices print the unsigned bit pattern.
pub fn itoa(v: i32, radix: u32) -> String {
    if radix == 10 && v < 0 {
        format!("-{}", utoa((v as i64).unsigned_abs() as u32, 10))
    } else {
        utoa(v as u32, radix)
    }
}

/// _ultow/_ultoa. Digits above 9 are lower-case. Radix outside 2..=36 gives "".
pub fn utoa(mut v: u32, radix: u32) -> String {
    if !(2..=36).contains(&radix) {
        return String::new();
    }
    let mut buf = Vec::new();
    loop {
        let d = (v % radix) as u8;
        buf.push(if d < 10 { b'0' + d } else { b'a' + d - 10 });
        v /= radix;
        if v == 0 {
            break;
        }
    }
    buf.reverse();
    String::from_utf8(buf).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn w(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    #[test]
    fn strtol_edges() {
        assert_eq!(strtol(&w("  -123xyz"), 10), (-123, 6, false));
        assert_eq!(strtol(&w("0x1F"), 0), (31, 4, false));
        assert_eq!(strtol(&w("0x1F"), 16), (31, 4, false));
        assert_eq!(strtol(&w("017"), 0), (15, 3, false));
        assert_eq!(strtol(&w("0xg"), 0), (0, 1, false));
        assert_eq!(strtol(&w("abc"), 10), (0, 0, false));
        assert_eq!(strtol(&w("   "), 10), (0, 0, false));
        assert_eq!(strtol(&w("2147483647"), 10), (i32::MAX, 10, false));
        assert_eq!(strtol(&w("2147483648"), 10), (i32::MAX, 10, true));
        assert_eq!(strtol(&w("-2147483648"), 10), (i32::MIN, 11, false));
        assert_eq!(strtol(&w("-2147483649"), 10), (i32::MIN, 11, true));
        assert_eq!(strtol(&w("99999999999999999999999"), 10).0, i32::MAX);
        assert_eq!(strtol(&w("zz"), 36), (36 * 35 + 35, 2, false));
        assert_eq!(strtol(&w("12"), 1), (0, 0, false));
    }

    #[test]
    fn strtoul_edges() {
        assert_eq!(strtoul(&w("4294967295"), 10), (u32::MAX, 10, false));
        assert_eq!(strtoul(&w("4294967296"), 10), (u32::MAX, 10, true));
        assert_eq!(strtoul(&w("-1"), 10), (u32::MAX, 2, false));
        assert_eq!(strtoul(&w("0XFFFFFFFF"), 0), (u32::MAX, 10, false));
    }

    #[test]
    fn atol_wraps() {
        assert_eq!(atol(&w(" +42abc")), 42);
        assert_eq!(atol(&w("-7")), -7);
        assert_eq!(atol(&w("4294967297")), 1);
        assert_eq!(atol(&w("x")), 0);
    }

    #[test]
    fn strtod_edges() {
        assert_eq!(scan_float(&w("  3.25e2xyz"), None, true), (325.0, 8));
        assert_eq!(scan_float(&w("-.5"), None, true), (-0.5, 3));
        assert_eq!(scan_float(&w("5."), None, true), (5.0, 2));
        assert_eq!(scan_float(&w("1e"), None, true), (1.0, 1));
        assert_eq!(scan_float(&w("1e+"), None, true), (1.0, 1));
        assert_eq!(scan_float(&w("."), None, true), (0.0, 0));
        assert_eq!(scan_float(&w("abc"), None, true), (0.0, 0));
        assert_eq!(scan_float(&w("1e999"), None, true).0, f64::INFINITY);
        assert_eq!(scan_float(&w("-1e999"), None, true).0, f64::NEG_INFINITY);
        assert_eq!(scan_float(&w("1e-999"), None, true).0, 0.0);
        assert_eq!(scan_float(&w("0.1"), None, true).0, 0.1);
        assert_eq!(scan_float(&w("123.456"), Some(4), true), (123.0, 4));
    }

    #[test]
    fn itoa_radix() {
        assert_eq!(itoa(-255, 10), "-255");
        assert_eq!(itoa(-1, 16), "ffffffff");
        assert_eq!(itoa(i32::MIN, 10), "-2147483648");
        assert_eq!(utoa(255, 2), "11111111");
        assert_eq!(utoa(0, 8), "0");
        assert_eq!(utoa(35, 36), "z");
    }
}
