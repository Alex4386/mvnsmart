//! Character classification (ctype.h bits) and case mapping.
//! Narrow functions use the "C" locale for 0..=0x7F; bytes 0x80..=0xFF have no class except _LEADBYTE for 949 lead
//! bytes. Wide functions classify all of Unicode (CE's NLS tables do the same for the BMP).

use super::codepage;
use super::constants::*;
use super::util::def;
use crate::api::{ApiCall, ApiResult, ApiTable};
use crate::emu::Emu;

/// ctype bits of an ASCII/Latin-1 code point per the C locale.
fn ascii_bits(c: u32) -> u32 {
    let b = c as u8;
    if c > 0x7F {
        return 0;
    }
    let mut m = 0;
    if b.is_ascii_uppercase() {
        m |= CT_UPPER | 0x0100;
    }
    if b.is_ascii_lowercase() {
        m |= CT_LOWER | 0x0100;
    }
    if b.is_ascii_digit() {
        m |= CT_DIGIT;
    }
    if b == b' ' || (0x09..=0x0D).contains(&b) {
        m |= CT_SPACE;
    }
    if b.is_ascii_punctuation() {
        m |= CT_PUNCT;
    }
    if b < 0x20 || b == 0x7F {
        m |= CT_CONTROL;
    }
    if b == b' ' || b == b'\t' {
        m |= CT_BLANK;
    }
    if b.is_ascii_hexdigit() {
        m |= CT_HEX;
    }
    m
}

/// ctype bits of a narrow character (`c` is an int: -1 = EOF, else 0..=255) in `codepage`.
pub fn narrow_bits(c: i32, codepage: u32) -> u32 {
    if !(0..=0xFF).contains(&c) {
        return 0;
    }
    let mut m = ascii_bits(c as u32);
    if codepage::is_lead_byte(c as u8, codepage) {
        m |= CT_LEADBYTE;
    }
    m
}

/// ctype bits of a UTF-16 unit.
pub fn wide_bits(c: u32) -> u32 {
    if c <= 0x7F {
        return ascii_bits(c);
    }
    let Some(ch) = char::from_u32(c) else { return 0 };
    let mut m = 0;
    if ch.is_uppercase() {
        m |= CT_UPPER;
    }
    if ch.is_lowercase() {
        m |= CT_LOWER;
    }
    if ch.is_alphabetic() {
        m |= 0x0100;
    }
    if ch.is_numeric() {
        m |= CT_DIGIT;
    }
    if ch.is_whitespace() {
        m |= CT_SPACE;
        if ch != '\u{2028}' && ch != '\u{2029}' && ch != '\u{85}' {
            m |= CT_BLANK;
        }
    }
    if ch.is_control() {
        m |= CT_CONTROL;
    } else if !ch.is_alphanumeric() && !ch.is_whitespace() {
        m |= CT_PUNCT;
    }
    m
}

/// towlower: simple one-to-one lower-case mapping inside the BMP; anything else is unchanged.
pub fn to_lower_w(c: u16) -> u16 {
    if c < 0x80 {
        return (c as u8).to_ascii_lowercase() as u16;
    }
    map_case(c, |ch| ch.to_lowercase().collect())
}

pub fn to_upper_w(c: u16) -> u16 {
    if c < 0x80 {
        return (c as u8).to_ascii_uppercase() as u16;
    }
    map_case(c, |ch| ch.to_uppercase().collect())
}

fn map_case(c: u16, f: fn(char) -> Vec<char>) -> u16 {
    let Some(ch) = char::from_u32(c as u32) else { return c };
    let v = f(ch);
    if v.len() == 1 && (v[0] as u32) < 0x10000 { v[0] as u32 as u16 } else { c }
}

/// Case folding used by the case-insensitive compares: ASCII only for narrow strings (C locale), Unicode for wide.
pub fn fold(c: u16, wide: bool) -> u16 {
    if wide { to_lower_w(c) } else { (c as u8).to_ascii_lowercase() as u16 }
}

fn api_isctype(_: &mut Emu, c: &mut ApiCall) -> ApiResult {
    ApiResult::Ret(narrow_bits(c.regs[0] as i32, CP_ACP) & c.regs[1])
}

fn api_iswctype(_: &mut Emu, c: &mut ApiCall) -> ApiResult {
    ApiResult::Ret(wide_bits(c.regs[0] & 0xFFFF) & c.regs[1])
}

/// toupper/tolower take an int; only 'a'..'z' / 'A'..'Z' change in the C locale. EOF and others pass through.
fn api_toupper(_: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let v = c.regs[0] as i32;
    ApiResult::Ret(if (b'a' as i32..=b'z' as i32).contains(&v) { (v - 32) as u32 } else { v as u32 })
}

fn api_tolower(_: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let v = c.regs[0] as i32;
    ApiResult::Ret(if (b'A' as i32..=b'Z' as i32).contains(&v) { (v + 32) as u32 } else { v as u32 })
}

fn api_towlower(_: &mut Emu, c: &mut ApiCall) -> ApiResult {
    ApiResult::Ret(to_lower_w(c.regs[0] as u16) as u32)
}

fn api_towupper(_: &mut Emu, c: &mut ApiCall) -> ApiResult {
    ApiResult::Ret(to_upper_w(c.regs[0] as u16) as u32)
}

pub fn register(t: &mut ApiTable) {
    def(t, "_isctype", api_isctype);
    def(t, "iswctype", api_iswctype);
    def(t, "toupper", api_toupper);
    def(t, "tolower", api_tolower);
    def(t, "towlower", api_towlower);
    def(t, "towupper", api_towupper);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes() {
        assert_eq!(narrow_bits(b'A' as i32, 949) & CT_ALPHA, CT_UPPER | 0x0100);
        assert_eq!(narrow_bits(b'f' as i32, 949) & (CT_HEX | CT_LOWER), CT_HEX | CT_LOWER);
        assert_ne!(narrow_bits(b' ' as i32, 949) & CT_BLANK, 0);
        assert_ne!(narrow_bits(b'\n' as i32, 949) & CT_SPACE, 0);
        assert_eq!(narrow_bits(b'\n' as i32, 949) & CT_BLANK, 0);
        assert_ne!(narrow_bits(b',' as i32, 949) & CT_PUNCT, 0);
        assert_eq!(narrow_bits(-1, 949), 0);
        assert_eq!(narrow_bits(0xB0, 949), CT_LEADBYTE);
        assert_ne!(wide_bits(0xAC00) & CT_ALPHA, 0); // '가'
        assert_eq!(wide_bits(0xAC00) & (CT_UPPER | CT_LOWER), 0);
        assert_ne!(wide_bits(0x3000) & CT_SPACE, 0);
        assert_ne!(wide_bits(0x00C9) & CT_UPPER, 0);
        assert_ne!(wide_bits(0xFF10) & CT_DIGIT, 0); // fullwidth 0
    }

    #[test]
    fn case_mapping() {
        assert_eq!(to_lower_w('Ä' as u16), 'ä' as u16);
        assert_eq!(to_upper_w('ß' as u16), 'ß' as u16); // maps to "SS": unchanged
        assert_eq!(to_upper_w(b'q' as u16), b'Q' as u16);
        assert_eq!(to_lower_w(0xD800), 0xD800);
        assert_eq!(fold(0xC4, false), 0xC4);
    }
}
