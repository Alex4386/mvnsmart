//! Number <-> string conversions (atoi, strtol, wcstod, _itow, ...) and wcstombs/mbstowcs.

use super::codepage;
use super::constants::*;
use super::numparse;
use super::strings::{read_str, unit, write_str};
use super::util::{def, write_units};
use crate::api::{ApiCall, ApiResult, ApiTable};
use crate::emu::Emu;
use crate::mem;

fn c_atol<const W: bool>(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let s = read_str::<W>(e, c.regs[0], None);
    ApiResult::Ret(numparse::atol(&s) as u32)
}

fn c_atof<const W: bool>(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let s = read_str::<W>(e, c.regs[0], None);
    ApiResult::f64(numparse::scan_float(&s, None, true).0)
}

fn set_end<const W: bool>(e: &mut Emu, endp: u32, start: u32, consumed: usize) {
    if endp != 0 {
        mem::w32(e, endp, start + consumed as u32 * unit::<W>());
    }
}

/// strtol(nptr, endptr, base). No conversion: returns 0 and *endptr = nptr.
fn c_strtol<const W: bool>(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (p, endp, base) = (c.regs[0], c.regs[1], c.regs[2]);
    let s = read_str::<W>(e, p, None);
    let (v, n, _overflow) = numparse::strtol(&s, base);
    set_end::<W>(e, endp, p, n);
    ApiResult::Ret(v as u32)
}

fn c_strtoul<const W: bool>(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (p, endp, base) = (c.regs[0], c.regs[1], c.regs[2]);
    let s = read_str::<W>(e, p, None);
    let (v, n, _overflow) = numparse::strtoul(&s, base);
    set_end::<W>(e, endp, p, n);
    ApiResult::Ret(v)
}

fn c_strtod<const W: bool>(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (p, endp) = (c.regs[0], c.regs[1]);
    let s = read_str::<W>(e, p, None);
    let (v, n) = numparse::scan_float(&s, None, true);
    set_end::<W>(e, endp, p, n);
    ApiResult::f64(v)
}

/// _itoa/_itow/_ltoa/_ltow (value, buffer, radix): signed for radix 10. Returns the buffer.
fn c_itoa<const W: bool>(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (v, buf, radix) = (c.regs[0], c.regs[1], c.regs[2]);
    let mut s: Vec<u16> = numparse::itoa(v as i32, radix).bytes().map(|b| b as u16).collect();
    s.push(0);
    write_str::<W>(e, buf, &s);
    ApiResult::Ret(buf)
}

fn c_ultoa<const W: bool>(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (v, buf, radix) = (c.regs[0], c.regs[1], c.regs[2]);
    let mut s: Vec<u16> = numparse::utoa(v, radix).bytes().map(|b| b as u16).collect();
    s.push(0);
    write_str::<W>(e, buf, &s);
    ApiResult::Ret(buf)
}

/// Pure core of wcstombs: converts `src` to the ANSI codepage, keeping whole characters within `n` bytes.
/// Returns (bytes to write, whether a NUL fits after them).
pub fn wcstombs_bytes(src: &[u16], n: usize) -> (Vec<u8>, bool) {
    let mut out = Vec::new();
    let lens = codepage::encoded_char_lengths(src, CP_ACP, b'?');
    let full = codepage::encode_utf16(src, CP_ACP, b'?').0;
    let mut used = 0;
    for l in lens {
        if used + l > n {
            break;
        }
        used += l;
    }
    out.extend_from_slice(&full[..used]);
    let nul = used < n;
    (out, nul)
}

/// wcstombs(dst, src, n): returns the bytes written (excluding the NUL); with dst NULL, the bytes needed.
fn c_wcstombs(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (d, s, n) = (c.regs[0], c.regs[1], c.regs[2] as usize);
    let src = read_str::<true>(e, s, None);
    if d == 0 {
        return ApiResult::Ret(codepage::encode_utf16(&src, CP_ACP, b'?').0.len() as u32);
    }
    let (bytes, nul) = wcstombs_bytes(&src, n);
    mem::write(e, d, &bytes);
    if nul {
        mem::w8(e, d + bytes.len() as u32, 0);
    }
    ApiResult::Ret(bytes.len() as u32)
}

/// mbstowcs(dst, src, n): returns the wide characters written (excluding the NUL); with dst NULL, the count needed.
fn c_mbstowcs(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (d, s, n) = (c.regs[0], c.regs[1], c.regs[2] as usize);
    let src = read_str::<false>(e, s, None);
    let bytes: Vec<u8> = src.iter().map(|&u| u as u8).collect();
    let w = codepage::decode_utf16(&bytes, CP_ACP).0;
    if d == 0 {
        return ApiResult::Ret(w.len() as u32);
    }
    let k = w.len().min(n);
    write_units(e, d, &w[..k]);
    if k < n {
        mem::w16(e, d + 2 * k as u32, 0);
    }
    ApiResult::Ret(k as u32)
}

pub fn register(t: &mut ApiTable) {
    def(t, "atoi", c_atol::<false>);
    def(t, "atol", c_atol::<false>);
    def(t, "_wtol", c_atol::<true>);
    def(t, "atof", c_atof::<false>);
    def(t, "strtol", c_strtol::<false>);
    def(t, "wcstol", c_strtol::<true>);
    def(t, "strtoul", c_strtoul::<false>);
    def(t, "wcstoul", c_strtoul::<true>);
    def(t, "strtod", c_strtod::<false>);
    def(t, "wcstod", c_strtod::<true>);
    def(t, "_itoa", c_itoa::<false>);
    def(t, "_itow", c_itoa::<true>);
    def(t, "_ltoa", c_itoa::<false>);
    def(t, "_ltow", c_itoa::<true>);
    def(t, "_ultoa", c_ultoa::<false>);
    def(t, "_ultow", c_ultoa::<true>);
    def(t, "wcstombs", c_wcstombs);
    def(t, "mbstowcs", c_mbstowcs);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wcstombs_never_splits_dbcs() {
        let src: Vec<u16> = "a한b".encode_utf16().collect();
        assert_eq!(wcstombs_bytes(&src, 10), (vec![b'a', 0xC7, 0xD1, b'b'], true));
        assert_eq!(wcstombs_bytes(&src, 4), (vec![b'a', 0xC7, 0xD1, b'b'], false));
        assert_eq!(wcstombs_bytes(&src, 2), (vec![b'a'], true));
        assert_eq!(wcstombs_bytes(&src, 0), (vec![], false));
    }
}
