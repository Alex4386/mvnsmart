use crate::gwes::gdi::constants::*;
use crate::gwes::gdi::surface::{rop2, rop3, rop_index, rop_uses_dst, rop_uses_pat, rop_uses_src};

/// Reference ROP3: bit (p<<2 | s<<1 | d) of the index, evaluated per bit.
fn reference3(idx: u8, p: u32, s: u32, d: u32) -> u32 {
    let mut r = 0;
    for bit in 0..32 {
        let (pb, sb, db) = ((p >> bit) & 1, (s >> bit) & 1, (d >> bit) & 1);
        let m = (pb << 2) | (sb << 1) | db;
        r |= (((idx >> m) & 1) as u32) << bit;
    }
    r
}

#[test]
fn rop3_matches_truth_table_for_every_code() {
    let (p, s, d) = (0xF0F0_F0F0u32, 0xCCCC_CCCCu32, 0xAAAA_AAAAu32);
    for idx in 0..=255u8 {
        assert_eq!(rop3(idx, p, s, d), reference3(idx, p, s, d), "rop {idx:#04x}");
        // With the canonical inputs the result *is* the index pattern.
        assert_eq!(rop3(idx, p, s, d) & 0xFF, idx as u32, "rop {idx:#04x}");
    }
}

#[test]
fn named_rop3_codes() {
    let (p, s, d) = (0b1100u32, 0b1010u32, 0b0110u32);
    let i = |r: u32| rop_index(r);
    assert_eq!(rop3(i(SRCCOPY), p, s, d), s);
    assert_eq!(rop3(i(SRCAND), p, s, d), s & d);
    assert_eq!(rop3(i(SRCPAINT), p, s, d), s | d);
    assert_eq!(rop3(i(SRCINVERT), p, s, d), s ^ d);
    assert_eq!(rop3(i(SRCERASE), p, s, d), s & !d);
    assert_eq!(rop3(i(NOTSRCCOPY), p, s, d), !s);
    assert_eq!(rop3(i(NOTSRCERASE), p, s, d), !(s | d));
    assert_eq!(rop3(i(MERGECOPY), p, s, d), p & s);
    assert_eq!(rop3(i(MERGEPAINT), p, s, d), !s | d);
    assert_eq!(rop3(i(PATCOPY), p, s, d), p);
    assert_eq!(rop3(i(PATPAINT), p, s, d), p | !s | d);
    assert_eq!(rop3(i(PATINVERT), p, s, d), p ^ d);
    assert_eq!(rop3(i(DSTINVERT), p, s, d), !d);
    assert_eq!(rop3(i(BLACKNESS), p, s, d), 0);
    assert_eq!(rop3(i(WHITENESS), p, s, d), u32::MAX);
}

#[test]
fn rop_operand_usage() {
    assert!(rop_uses_src(rop_index(SRCCOPY)) && !rop_uses_pat(rop_index(SRCCOPY)) && !rop_uses_dst(rop_index(SRCCOPY)));
    assert!(!rop_uses_src(rop_index(PATCOPY)) && rop_uses_pat(rop_index(PATCOPY)));
    assert!(rop_uses_dst(rop_index(PATINVERT)) && !rop_uses_src(rop_index(PATINVERT)));
    assert!(!rop_uses_src(rop_index(BLACKNESS)) && !rop_uses_dst(rop_index(BLACKNESS)));
    assert!(rop_uses_dst(rop_index(SRCAND)) && rop_uses_src(rop_index(SRCAND)));
}

#[test]
fn rop2_truth_tables() {
    let (p, d) = (0b1100u32, 0b1010u32);
    // R2 code -> expected function of (pen, dest), from wingdi.h.
    let cases: [(u32, u32); 16] = [
        (1, 0),
        (2, !(p | d)),
        (3, !p & d),
        (4, !p),
        (5, p & !d),
        (6, !d),
        (7, p ^ d),
        (8, !(p & d)),
        (9, p & d),
        (10, !(p ^ d)),
        (11, d),
        (12, !p | d),
        (13, p),
        (14, p | !d),
        (15, p | d),
        (16, u32::MAX),
    ];
    for (op, want) in cases {
        assert_eq!(rop2(op, p, d), want, "R2 {op}");
    }
}
