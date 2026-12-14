//! Cross-cutting tests: API coverage against docs/api-owners.md and the printf conformance table.

use super::printf::{format, FmtArgs, FmtOpts};
use crate::api::ordinals::ORDINAL_TABLES;
use crate::api::ordinals_mangled::MANGLED_ORDINAL_TABLES;
use crate::api::ApiTable;
use std::collections::HashMap;

#[test]
fn every_owned_api_is_registered_and_every_registration_is_a_coredll_export() {
    let mut t = ApiTable::default();
    super::register(&mut t);
    let doc = include_str!("../../../docs/api-owners.md");
    let section = doc.split("## crt").nth(1).unwrap().split("\n## ").next().unwrap();
    let mut owned = Vec::new();
    for line in section.lines().filter(|l| l.starts_with("- `coredll.dll!")) {
        let name = line.trim_start_matches("- `coredll.dll!").split('`').next().unwrap();
        assert!(t.get("coredll.dll", name).is_some(), "crt API {name} is not registered");
        owned.push(name);
    }
    assert_eq!(owned.len(), 142);
    let exports: Vec<&str> = ORDINAL_TABLES
        .iter()
        .chain(MANGLED_ORDINAL_TABLES)
        .filter(|(d, _)| *d == "coredll.dll")
        .flat_map(|(_, t)| t.iter().map(|e| e.1))
        .collect();
    for d in t.iter() {
        assert_eq!(d.dll, "coredll.dll");
        assert!(exports.contains(&d.name) || owned.contains(&d.name), "{} is not a coredll export", d.name);
    }
    // Extra CRT exports we register must not belong to another module (ApiTable::def panics on duplicates).
    for other in doc.split("\n## ").skip(1).filter(|s| !s.starts_with("crt")) {
        for line in other.lines().filter(|l| l.starts_with("- `")) {
            let name = line.split('!').nth(1).unwrap_or("").split('`').next().unwrap();
            assert!(t.get("coredll.dll", name).is_none(), "{name} is owned by another module");
        }
    }
    // Every owned API is a coredll export (the C++-mangled ones are in the mangled table).
    let missing: Vec<&str> = owned.iter().copied().filter(|n| !exports.contains(n)).collect();
    assert!(missing.is_empty(), "not coredll exports: {missing:?}");
}

/// Arguments for printf tests: words, plus a fake memory of strings by address.
struct Args {
    words: Vec<u32>,
    i: usize,
    astrs: HashMap<u32, Vec<u8>>,
    wstrs: HashMap<u32, Vec<u16>>,
    stored: Vec<(u32, u32, u32)>,
}

impl FmtArgs for Args {
    fn next(&mut self) -> u32 {
        let v = self.words.get(self.i).copied().unwrap_or(0);
        self.i += 1;
        v
    }
    fn astr(&mut self, addr: u32, max: Option<usize>) -> Vec<u8> {
        let mut v = self.astrs[&addr].clone();
        v.truncate(max.unwrap_or(usize::MAX));
        v
    }
    fn wstr(&mut self, addr: u32, max: Option<usize>) -> Vec<u16> {
        let mut v = self.wstrs[&addr].clone();
        v.truncate(max.unwrap_or(usize::MAX));
        v
    }
    fn store(&mut self, addr: u32, value: u32, size: u32) {
        self.stored.push((addr, value, size));
    }
}

const NARROW_STR: u32 = 0x1000;
const WIDE_STR: u32 = 0x2000;
const HANGUL_N: u32 = 0x3000;
const HANGUL_W: u32 = 0x4000;

fn args(words: &[u32]) -> Args {
    let mut a = Args { words: words.to_vec(), i: 0, astrs: HashMap::new(), wstrs: HashMap::new(), stored: vec![] };
    a.astrs.insert(NARROW_STR, b"narrow".to_vec());
    a.wstrs.insert(WIDE_STR, "wide".encode_utf16().collect());
    a.astrs.insert(HANGUL_N, super::codepage::encode("한글", 949));
    a.wstrs.insert(HANGUL_W, "한글".encode_utf16().collect());
    a
}

fn d(v: f64) -> [u32; 2] {
    let b = v.to_bits();
    [b as u32, (b >> 32) as u32]
}

fn wfmt(fmt: &str, words: &[u32]) -> String {
    let f: Vec<u16> = fmt.encode_utf16().collect();
    String::from_utf16(&format(&f, FmtOpts::wide(), &mut args(words))).unwrap()
}

fn nfmt(fmt: &str, words: &[u32]) -> Vec<u8> {
    let f: Vec<u16> = fmt.bytes().map(|b| b as u16).collect();
    format(&f, FmtOpts::narrow(), &mut args(words)).into_iter().map(|u| u as u8).collect()
}

#[test]
fn printf_conformance_table() {
    let neg = |v: i32| v as u32;
    let cases: &[(&str, &[u32], &str)] = &[
        ("%d", &[42], "42"),
        ("%5d|%-5d|%05d", &[42, 42, 42], "   42|42   |00042"),
        ("%+d % d %+d", &[5, 5, neg(-5)], "+5  5 -5"),
        ("%i", &[neg(-2147483648)], "-2147483648"),
        ("%u", &[neg(-1)], "4294967295"),
        ("%x %X %#x %#X %#o %o", &[255, 255, 255, 255, 8, 0], "ff FF 0xff 0XFF 010 0"),
        ("%#x", &[0], "0"),
        ("%.3d|%.0d|%5.3d|%-+6.2d", &[7, 0, 7, 3], "007||  007|+03   "),
        ("%08.3d", &[5], "     005"),
        ("%*d|%-*d|%.*d", &[4, 1, neg(-4), 2, 3, 9], "   1|2   |009"),
        ("%hd %hu %hx", &[0x18000, 0x18000, 0xABCDEF], "-32768 32768 cdef"),
        ("%ld %lu", &[neg(-3), 3], "-3 3"),
        ("%I64d %I64u %I64x", &[0xFFFF_FFFF, 0xFFFF_FFFF, 0, 1, 0xDEAD_BEEF, 0x1], "-1 4294967296 1deadbeef"),
        ("%lld", &[2, 0], "2"),
        ("%I32d", &[9], "9"),
        ("%p", &[0x1234ABCD], "1234ABCD"),
        ("%10p", &[0xFF], "  000000FF"),
        ("%c%c", &['A' as u32, 0xD55C], "A한"),
        ("%C", &[0xC7], "?"),
        ("%s|%S|%hs|%ls|%ws", &[WIDE_STR, NARROW_STR, NARROW_STR, WIDE_STR, WIDE_STR], "wide|narrow|narrow|wide|wide"),
        ("%-6s|%6.2s|%.0s|", &[WIDE_STR, WIDE_STR, WIDE_STR], "wide  |    wi||"),
        ("%s %S", &[0, 0], "(null) (null)"),
        ("%S|%s", &[HANGUL_N, HANGUL_W], "한글|한글"),
        ("%%|%y|%", &[], "%|y|"),
        ("%lc%hc", &[0xAE00, 'z' as u32], "글z"),
    ];
    for (fmt, words, want) in cases {
        assert_eq!(wfmt(fmt, words), *want, "format {fmt:?}");
    }
}

#[test]
fn printf_floats() {
    let w = |fmt: &str, v: f64| wfmt(fmt, &d(v));
    assert_eq!(w("%f", 1.5), "1.500000");
    assert_eq!(w("%e", 1.0), "1.000000e+000");
    assert_eq!(w("%E", 12345.678), "1.234568E+004");
    assert_eq!(w("%g", 0.0001), "0.0001");
    assert_eq!(w("%g", 1e-5), "1e-005");
    assert_eq!(w("%G", 1e20), "1E+020");
    assert_eq!(w("%10.2f|", 1.23456), "      1.23|");
    assert_eq!(w("%-10.1f|", -2.25), "-2.3      |");
    assert_eq!(w("%010.3f", -3.5), "-00003.500");
    assert_eq!(w("%+.1f", 0.0), "+0.0");
    assert_eq!(w("% .2e", 5.0), " 5.00e+000");
    assert_eq!(w("%#.0f", 2.0), "2.");
    assert_eq!(w("%.3g", 1234.5), "1.23e+003");
    assert_eq!(w("%f", f64::INFINITY), "1.#INF00");
    assert_eq!(w("%08f", f64::NEG_INFINITY), "-1.#INF00");
    // Doubles take two words without alignment: an int, then a double, then an int.
    let words = [7, d(0.5)[0], d(0.5)[1], 9];
    assert_eq!(wfmt("%d %.1f %d", &words), "7 0.5 9");
    // %Lf (long double == double on ARM)
    assert_eq!(wfmt("%Lf", &d(2.0)), "2.000000");
    // '*' precision for floats
    assert_eq!(wfmt("%.*f", &[1, d(2.25)[0], d(2.25)[1]]), "2.3");
}

#[test]
fn printf_narrow_and_wsprintf() {
    assert_eq!(nfmt("%s=%d", &[NARROW_STR, 3]), b"narrow=3".to_vec());
    assert_eq!(nfmt("%S", &[HANGUL_W]), super::codepage::encode("한글", 949));
    assert_eq!(nfmt("%C", &[0xD55C]), super::codepage::encode("한", 949));
    assert_eq!(nfmt("%c", &[0x141]), b"A".to_vec());
    // literal DBCS bytes in the format are copied untouched
    let mut f = super::codepage::encode("값:", 949);
    f.extend_from_slice(b"%d");
    let fu: Vec<u16> = f.iter().map(|&b| b as u16).collect();
    let out: Vec<u8> = format(&fu, FmtOpts::narrow(), &mut args(&[5])).into_iter().map(|u| u as u8).collect();
    assert_eq!(super::codepage::decode(&out, 949), "값:5");
    let wsp = FmtOpts { wide: true, wsprintf: true, codepage: 0 };
    let f: Vec<u16> = "%d %f %p %lu %#x".encode_utf16().collect();
    let out = format(&f, wsp, &mut args(&[1, 2, 3, 4]));
    assert_eq!(String::from_utf16(&out).unwrap(), "1 f p 2 0x3");
    let long: Vec<u16> = "%2000d".encode_utf16().collect();
    assert_eq!(format(&long, wsp, &mut args(&[1])).len(), 1023);
}

#[test]
fn printf_percent_n() {
    let f: Vec<u16> = "abc%n%hn".encode_utf16().collect();
    let mut a = args(&[0x500, 0x600]);
    let out = format(&f, FmtOpts::wide(), &mut a);
    assert_eq!(out.len(), 3);
    assert_eq!(a.stored, vec![(0x500, 3, 4), (0x600, 3, 2)]);
}
