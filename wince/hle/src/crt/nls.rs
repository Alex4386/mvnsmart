//! NLS conversions and character helpers: MultiByteToWideChar, WideCharToMultiByte, CharLowerW/CharUpperW,
//! CharNextW, lstrcmpW/lstrcmpiW, IsDBCSLeadByte, GetUserDefaultLCID.

use super::codepage;
use super::constants::*;
use super::ctype::{to_lower_w, to_upper_w};
use super::util::{astr_bytes, def, write_units, wstr_units};
use crate::api::{ApiCall, ApiResult, ApiTable};
use crate::emu::Emu;
use crate::mem;
use std::cmp::Ordering;

/// Pure MultiByteToWideChar conversion: Err(code) for an invalid codepage/flags or (with MB_ERR_INVALID_CHARS)
/// malformed input.
pub fn mb_to_wide(input: &[u8], cp: u32, flags: u32) -> Result<Vec<u16>, u32> {
    if !codepage::is_supported(cp) {
        return Err(ERROR_INVALID_PARAMETER);
    }
    let known = MB_PRECOMPOSED | MB_COMPOSITE | MB_USEGLYPHCHARS | MB_ERR_INVALID_CHARS;
    if flags & !known != 0 || (cp == CP_UTF8 && flags & !MB_ERR_INVALID_CHARS != 0) {
        return Err(ERROR_INVALID_FLAGS);
    }
    let (w, errors) = codepage::decode_utf16(input, cp);
    if errors && flags & MB_ERR_INVALID_CHARS != 0 {
        return Err(ERROR_NO_UNICODE_TRANSLATION);
    }
    Ok(w)
}

/// Pure WideCharToMultiByte conversion: (bytes, per-character byte lengths, default used).
pub fn wide_to_mb(input: &[u16], cp: u32, flags: u32, default: Option<u8>, want_used: bool) -> Result<(Vec<u8>, Vec<usize>, bool), u32> {
    if !codepage::is_supported(cp) {
        return Err(ERROR_INVALID_PARAMETER);
    }
    if cp == CP_UTF8 && (default.is_some() || want_used) {
        return Err(ERROR_INVALID_PARAMETER);
    }
    let known = WC_COMPOSITECHECK | WC_DISCARDNS | WC_SEPCHARS | WC_DEFAULTCHAR | WC_NO_BEST_FIT_CHARS;
    if flags & !known != 0 || (cp == CP_UTF8 && flags != 0) {
        return Err(ERROR_INVALID_FLAGS);
    }
    let d = default.unwrap_or(b'?');
    let (b, used) = codepage::encode_utf16(input, cp, d);
    let lens = codepage::encoded_char_lengths(input, cp, d);
    Ok((b, lens, used))
}

/// MultiByteToWideChar(CodePage, dwFlags, lpMultiByteStr, cbMultiByte, lpWideCharStr, cchWideChar)
fn mbtwc(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (cp, flags, src, cb) = (c.regs[0], c.regs[1], c.regs[2], c.regs[3] as i32);
    let (dst, cch) = (c.arg(e, 4), c.arg_i(e, 5));
    if src == 0 || cb == 0 || cb < -1 || cch < 0 || (dst == 0 && cch != 0) {
        c.set_last_error(e, ERROR_INVALID_PARAMETER);
        return ApiResult::Ret(0);
    }
    let input = if cb == -1 {
        let mut v = astr_bytes(e, src, None);
        v.push(0);
        v
    } else {
        mem::read(e, src, cb as usize)
    };
    let w = match mb_to_wide(&input, cp, flags) {
        Ok(w) => w,
        Err(code) => {
            c.set_last_error(e, code);
            return ApiResult::Ret(0);
        }
    };
    if cch == 0 {
        return ApiResult::Ret(w.len() as u32);
    }
    if w.len() > cch as usize {
        write_units(e, dst, &w[..cch as usize]);
        c.set_last_error(e, ERROR_INSUFFICIENT_BUFFER);
        return ApiResult::Ret(0);
    }
    write_units(e, dst, &w);
    ApiResult::Ret(w.len() as u32)
}

/// WideCharToMultiByte(CodePage, dwFlags, lpWideCharStr, cchWideChar, lpMultiByteStr, cbMultiByte,
/// lpDefaultChar, lpUsedDefaultChar)
fn wctmb(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (cp, flags, src, cch) = (c.regs[0], c.regs[1], c.regs[2], c.regs[3] as i32);
    let (dst, cb, pdef, pused) = (c.arg(e, 4), c.arg_i(e, 5), c.arg(e, 6), c.arg(e, 7));
    if src == 0 || cch == 0 || cch < -1 || cb < 0 || (dst == 0 && cb != 0) {
        c.set_last_error(e, ERROR_INVALID_PARAMETER);
        return ApiResult::Ret(0);
    }
    let input = if cch == -1 {
        let mut v = wstr_units(e, src, None);
        v.push(0);
        v
    } else {
        let b = mem::read(e, src, cch as usize * 2);
        b.as_chunks::<2>().0.iter().map(|p| u16::from_le_bytes(*p)).collect()
    };
    let default = if pdef != 0 { Some(mem::r8(e, pdef) as u8) } else { None };
    let (bytes, lens, used) = match wide_to_mb(&input, cp, flags, default, pused != 0) {
        Ok(r) => r,
        Err(code) => {
            c.set_last_error(e, code);
            return ApiResult::Ret(0);
        }
    };
    if pused != 0 {
        mem::w32(e, pused, used as u32);
    }
    if cb == 0 {
        return ApiResult::Ret(bytes.len() as u32);
    }
    if bytes.len() > cb as usize {
        // Write the whole characters that fit, then fail.
        let mut n = 0;
        for l in lens {
            if n + l > cb as usize {
                break;
            }
            n += l;
        }
        mem::write(e, dst, &bytes[..n]);
        c.set_last_error(e, ERROR_INSUFFICIENT_BUFFER);
        return ApiResult::Ret(0);
    }
    mem::write(e, dst, &bytes);
    ApiResult::Ret(bytes.len() as u32)
}

/// CharLowerW/CharUpperW: a single character when the high word is 0, else an in-place string.
fn char_case<const UPPER: bool>(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let p = c.regs[0];
    let f = if UPPER { to_upper_w } else { to_lower_w };
    if p >> 16 == 0 {
        return ApiResult::Ret(f(p as u16) as u32);
    }
    let v: Vec<u16> = wstr_units(e, p, None).into_iter().map(f).collect();
    write_units(e, p, &v);
    ApiResult::Ret(p)
}

fn char_next(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let p = c.regs[0];
    if p == 0 || mem::r16(e, p) == 0 {
        return ApiResult::Ret(p);
    }
    ApiResult::Ret(p + 2)
}

/// Locale comparison used by lstrcmpW (CompareString with the user locale), approximated: compare ignoring case
/// first; on a tie, lower case sorts before upper case, then by code unit.
pub fn locale_compare(a: &[u16], b: &[u16], ignore_case: bool) -> Ordering {
    let fa: Vec<u16> = a.iter().map(|&u| to_lower_w(u)).collect();
    let fb: Vec<u16> = b.iter().map(|&u| to_lower_w(u)).collect();
    let o = fa.cmp(&fb);
    if o != Ordering::Equal || ignore_case {
        return o;
    }
    for (x, y) in a.iter().zip(b.iter()) {
        if x != y {
            let (xl, yl) = (to_lower_w(*x) == *x, to_lower_w(*y) == *y);
            return match (xl, yl) {
                (true, false) => Ordering::Less,
                (false, true) => Ordering::Greater,
                _ => x.cmp(y),
            };
        }
    }
    Ordering::Equal
}

fn lstrcmp<const ICASE: bool>(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (pa, pb) = (c.regs[0], c.regs[1]);
    let o = match (pa, pb) {
        (0, 0) => Ordering::Equal,
        (0, _) => Ordering::Less,
        (_, 0) => Ordering::Greater,
        _ => {
            let a = wstr_units(e, pa, None);
            let b = wstr_units(e, pb, None);
            locale_compare(&a, &b, ICASE)
        }
    };
    ApiResult::Ret(o as i32 as u32)
}

fn is_dbcs_lead(_: &mut Emu, c: &mut ApiCall) -> ApiResult {
    ApiResult::bool(codepage::is_lead_byte(c.regs[0] as u8, CP_ACP))
}

fn user_lcid(_: &mut Emu, _: &mut ApiCall) -> ApiResult {
    ApiResult::Ret(LCID_KOREAN)
}

pub fn register(t: &mut ApiTable) {
    def(t, "MultiByteToWideChar", mbtwc);
    def(t, "WideCharToMultiByte", wctmb);
    def(t, "CharLowerW", char_case::<false>);
    def(t, "CharUpperW", char_case::<true>);
    def(t, "CharNextW", char_next);
    def(t, "lstrcmpW", lstrcmp::<false>);
    def(t, "lstrcmpiW", lstrcmp::<true>);
    def(t, "IsDBCSLeadByte", is_dbcs_lead);
    def(t, "GetUserDefaultLCID", user_lcid);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mbtwc_sizes_and_errors() {
        let mut s = codepage::encode("지도 v5", 949);
        s.push(0);
        let w = mb_to_wide(&s, CP_ACP, 0).unwrap();
        assert_eq!(w.len(), 6); // 지, 도, ' ', v, 5, NUL: the size query for cb = -1 includes the NUL
        assert_eq!(w[0], '지' as u16);
        assert_eq!(*w.last().unwrap(), 0);
        assert_eq!(mb_to_wide(&[0xB0], 949, MB_ERR_INVALID_CHARS), Err(ERROR_NO_UNICODE_TRANSLATION));
        assert_eq!(mb_to_wide(&[0xB0], 949, 0).unwrap(), vec![b'?' as u16]);
        assert_eq!(mb_to_wide(b"x", 12345, 0), Err(ERROR_INVALID_PARAMETER));
        assert_eq!(mb_to_wide(b"x", CP_UTF8, MB_PRECOMPOSED), Err(ERROR_INVALID_FLAGS));
        assert_eq!(mb_to_wide("é".as_bytes(), CP_UTF8, 0).unwrap(), vec![0xE9]);
    }

    #[test]
    fn wctmb_default_char_and_lengths() {
        let w: Vec<u16> = "a가\u{0E01}".encode_utf16().collect();
        let (b, lens, used) = wide_to_mb(&w, 949, 0, Some(b'*'), true).unwrap();
        assert_eq!(b, vec![b'a', 0xB0, 0xA1, b'*']);
        assert_eq!(lens, vec![1, 2, 1]);
        assert!(used);
        assert_eq!(wide_to_mb(&w, CP_UTF8, 0, Some(b'*'), false), Err(ERROR_INVALID_PARAMETER));
        assert_eq!(wide_to_mb(&w, CP_UTF8, 0, None, false).unwrap().0, "a가\u{0E01}".as_bytes().to_vec());
    }

    #[test]
    fn locale_compare_rules() {
        let w = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
        assert_eq!(locale_compare(&w("apple"), &w("Banana"), false), Ordering::Less);
        assert_eq!(locale_compare(&w("a"), &w("A"), false), Ordering::Less);
        assert_eq!(locale_compare(&w("a"), &w("A"), true), Ordering::Equal);
        assert_eq!(locale_compare(&w("ab"), &w("a"), false), Ordering::Greater);
    }
}
