//! Adversarial tests added by the crt audit: the places where a plausible implementation is subtly wrong.

use super::codepage;
use super::constants::*;
use super::nls::mb_to_wide;
use super::numparse::{scan_float, strtol, strtoul};
use super::printf::{format, FmtArgs, FmtOpts};
use super::scanf::{scan, ScanArgs, ScanVal};
use super::softfloat as sf;
use crate::api::{ApiCall, ApiResult};
use crate::testing::fake_emu;
use crate::Config;

// ── printf ──

struct Words(Vec<u32>, usize);

const HANGUL_N: u32 = 0x3000;
const HANGUL_W: u32 = 0x4000;
const AB: u32 = 0x5000;

impl FmtArgs for Words {
    fn next(&mut self) -> u32 {
        self.1 += 1;
        self.0.get(self.1 - 1).copied().unwrap_or(0)
    }
    fn astr(&mut self, addr: u32, max: Option<usize>) -> Vec<u8> {
        let mut v = match addr {
            HANGUL_N => codepage::encode("한글", 949),
            _ => b"ab".to_vec(),
        };
        v.truncate(max.unwrap_or(usize::MAX));
        v
    }
    fn wstr(&mut self, addr: u32, max: Option<usize>) -> Vec<u16> {
        let mut v: Vec<u16> = match addr {
            HANGUL_W => "한글".encode_utf16().collect(),
            _ => "ab".encode_utf16().collect(),
        };
        v.truncate(max.unwrap_or(usize::MAX));
        v
    }
    fn store(&mut self, _: u32, _: u32, _: u32) {}
}

fn wf(fmt: &str, words: &[u32]) -> String {
    let f: Vec<u16> = fmt.encode_utf16().collect();
    String::from_utf16(&format(&f, FmtOpts::wide(), &mut Words(words.to_vec(), 0))).unwrap()
}

fn nf(fmt: &str, words: &[u32]) -> Vec<u8> {
    let f: Vec<u16> = fmt.bytes().map(|b| b as u16).collect();
    format(&f, FmtOpts::narrow(), &mut Words(words.to_vec(), 0)).into_iter().map(|u| u as u8).collect()
}

fn dw(v: f64) -> Vec<u32> {
    let b = v.to_bits();
    vec![b as u32, (b >> 32) as u32]
}

#[test]
fn printf_msvc_zero_flag_rules() {
    // MSVC's _output keeps FL_LEADZERO for strings, characters and floats; integers drop it with a precision,
    // and %p always has an implicit precision.
    assert_eq!(wf("%05s|%-05s|%05c", &[AB, AB, 'x' as u32]), "000ab|ab   |0000x");
    assert_eq!(wf("%010f", &dw(f64::INFINITY)), "001.#INF00");
    assert_eq!(wf("%08.3d|%010p", &[5, 0xFF]), "     005|  000000FF");
}

#[test]
fn printf_width_counts_source_units_across_widths() {
    // swprintf "%6S" of a narrow 4-byte Hangul string: textlen = 4 bytes, so 2 spaces before 2 wide chars.
    assert_eq!(wf("%6S|", &[HANGUL_N]), "  한글|");
    // sprintf "%6S" of a 2-character wide string: textlen = 2 wide chars, so 4 spaces before 4 bytes.
    let mut want = b"    ".to_vec();
    want.extend(codepage::encode("한글", 949));
    assert_eq!(nf("%6S", &[HANGUL_W]), want);
    // Precision counts source wide characters too (MSVC), never splitting a DBCS character.
    assert_eq!(nf("%.1S", &[HANGUL_W]), codepage::encode("한", 949));
}

#[test]
fn printf_non_ascii_after_percent_is_not_a_flag_or_size() {
    // U+AC2D's low byte is '-', U+AC68's is 'h': neither may be taken as a flag or size prefix.
    assert_eq!(wf("%\u{AC2D}d", &[5]), "\u{AC2D}d");
    assert_eq!(wf("%\u{AC68}d|", &[7]), "\u{AC68}d|");
}

#[test]
fn printf_nan_signs_and_float_edges() {
    assert_eq!(wf("%f", &dw(f64::from_bits(0xFFF8_0000_0000_0000))), "-1.#IND00");
    assert_eq!(wf("%f", &dw(f64::from_bits(0xFFF8_0000_0000_0001))), "-1.#QNAN0");
    assert_eq!(wf("%f", &dw(f64::from_bits(0x7FF8_0000_0000_0000))), "1.#QNAN0");
    assert_eq!(wf("%e", &dw(5e-324)), "4.940656e-324");
    assert_eq!(wf("%.17g", &dw(0.1)), "0.10000000000000001");
    assert_eq!(wf("%.15g", &dw(0.1)), "0.1");
    assert_eq!(wf("%.1f", &dw(0.05)), "0.1");
    assert_eq!(wf("%.0f|%.0e", &[dw(0.4), dw(9.5)].concat()), "0|1e+001");
    assert_eq!(wf("%f", &dw(1e22)), "10000000000000000000000.000000");
    assert_eq!(wf("%g|%G", &[dw(1e-310), dw(123456789.0)].concat()), "1e-310|1.23457E+008");
    assert_eq!(wf("%I64d|%+.0d|%#.3o", &[0, 0x8000_0000, 0, 8]), "-9223372036854775808|+|010");
}

// ── sscanf ──

struct Rec(Vec<ScanVal>, u32);
impl ScanArgs for Rec {
    fn next_ptr(&mut self) -> u32 {
        self.1 += 4;
        self.1
    }
    fn store(&mut self, _: u32, v: ScanVal) {
        self.0.push(v);
    }
}

fn sc(input: &str, fmt: &str) -> (i32, Vec<ScanVal>) {
    let mut r = Rec(vec![], 0);
    let n = scan(input.as_bytes(), fmt.as_bytes(), &mut r, 949);
    (n, r.0)
}

fn i4(v: i64) -> ScanVal {
    ScanVal::Int { value: v as u64, size: 4 }
}

#[test]
fn sscanf_edges() {
    assert_eq!(sc("-", "%d").0, 0); // input present but no digits: 0, not EOF
    assert_eq!(sc(" ", "%s").0, -1);
    assert_eq!(sc("", "x%d").0, -1);
    assert_eq!(sc("y", "x%d").0, 0);
    assert_eq!(sc("12345", "%3d%d").1, vec![i4(123), i4(45)]);
    assert_eq!(sc("-0x1A", "%i").1, vec![i4(-26)]);
    assert_eq!(sc("ABC", "%[a-z]").0, 0);
    assert_eq!(sc(" x", "%c").1, vec![ScanVal::Bytes(b" ".to_vec())]);
    let (n, v) = sc("skip keep", "%*s %s");
    assert_eq!((n, v), (1, vec![ScanVal::Bytes(b"keep\0".to_vec())]));
    assert_eq!(sc("42 ", "%d%n").1, vec![i4(42), i4(2)]);
    assert_eq!(sc("1e400", "%lf").1, vec![ScanVal::F64(f64::INFINITY)]);
    assert_eq!(sc("4294967295", "%u").1, vec![ScanVal::Int { value: 0xFFFF_FFFF, size: 4 }]);
}

// ── strtol / strtod ──

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

#[test]
fn strtol_adversarial() {
    assert_eq!(strtol(&w("-0x10"), 0), (-16, 5, false));
    assert_eq!(strtol(&w("0x"), 0), (0, 1, false));
    assert_eq!(strtol(&w("+"), 10), (0, 0, false));
    assert_eq!(strtol(&w("08"), 0), (0, 1, false)); // octal: '8' ends the number
    assert_eq!(strtol(&w(" \t\n-0"), 10), (0, 5, false));
    assert_eq!(strtol(&w("0x7FFFFFFF"), 16), (i32::MAX, 10, false));
    assert_eq!(strtol(&w("-80000000"), 16), (i32::MIN, 9, false));
    assert_eq!(strtol(&w("-80000001"), 16), (i32::MIN, 9, true));
    assert_eq!(strtoul(&w("-4294967295"), 10), (1, 11, false));
    assert_eq!(strtoul(&w("-4294967296"), 10), (u32::MAX, 11, true));
}

#[test]
fn strtod_adversarial() {
    assert_eq!(scan_float(&w("1e99999999999999999999"), None, true).0, f64::INFINITY);
    assert_eq!(scan_float(&w("1e-99999999999999999999"), None, true).0, 0.0);
    let long = format!("0.{}1", "0".repeat(400));
    assert_eq!(scan_float(&w(&long), None, true), (0.0, long.len()));
    let digits = format!("{}e-300", "1".repeat(320));
    assert_eq!(scan_float(&w(&digits), None, true).0, digits.parse::<f64>().unwrap());
    assert_eq!(scan_float(&w("0x1p3"), None, true), (0.0, 1));
    assert_eq!(scan_float(&w("infinity"), None, true), (0.0, 0));
    assert_eq!(scan_float(&w(".e5"), None, true), (0.0, 0));
    assert_eq!(scan_float(&w("-.5e-1x"), None, true), (-0.05, 6));
    assert_eq!(scan_float(&w("-0"), None, true).0.to_bits(), (-0.0f64).to_bits());
}

// ── soft-float ──

fn call(regs: [u32; 4]) -> ApiCall {
    ApiCall { dll: "coredll.dll", name: "", tid: 1, retry: 0, timed_out: false, sp: 0, regs }
}

fn d2(a: f64, b: f64) -> ApiCall {
    let (x, y) = (a.to_bits(), b.to_bits());
    call([x as u32, (x >> 32) as u32, y as u32, (y >> 32) as u32])
}

fn r(res: ApiResult) -> (u32, u32) {
    match res {
        ApiResult::Ret(v) => (v, 0),
        ApiResult::Ret64(a, b) => (a, b),
        ApiResult::Void => (0, 0),
        _ => panic!("unexpected result"),
    }
}

fn rf(res: ApiResult) -> f64 {
    let (a, b) = r(res);
    f64::from_bits(a as u64 | ((b as u64) << 32))
}

#[test]
fn softfloat_operand_order_and_boundaries() {
    // a is R0:R1, b is R2:R3: a - b and a / b, not the reverse.
    assert_eq!(rf(sf::subd(&d2(1.0, 3.0))), -2.0);
    assert_eq!(rf(sf::divd(&d2(6.0, 3.0))), 2.0);
    assert_eq!(f32::from_bits(r(sf::subs(&call([1f32.to_bits(), 3f32.to_bits(), 0, 0]))).0), -2.0);
    assert_eq!(f32::from_bits(r(sf::divs(&call([6f32.to_bits(), 3f32.to_bits(), 0, 0]))).0), 2.0);
    assert_eq!(r(sf::gtd(&d2(-0.0, 0.0))).0, 0);
    assert_eq!(r(sf::ged(&d2(-0.0, 0.0))).0, 1);
    let d1 = |v: f64| d2(v, 0.0);
    assert_eq!(r(sf::dtoi(&d1(2147483647.9))).0 as i32, i32::MAX);
    assert_eq!(r(sf::dtoi(&d1(-2147483648.9))).0 as i32, i32::MIN);
    assert_eq!(r(sf::dtoi(&d1(f64::INFINITY))).0 as i32, i32::MAX);
    assert_eq!(r(sf::dtoi(&d1(-0.0))).0, 0);
    assert_eq!(r(sf::dtou(&d1(-0.9))).0, 0);
    assert_eq!(r(sf::dtou(&d1(4294967296.0))).0, u32::MAX);
    assert_eq!(r(sf::stoi(&call([f32::NAN.to_bits(), 0, 0, 0]))).0, 0);
    // __utod must not sign-extend; __itos/__utos round to nearest even.
    assert_eq!(rf(sf::utod(&call([0x8000_0000, 0, 0, 0]))), 2147483648.0);
    assert_eq!(f32::from_bits(r(sf::itos(&call([i32::MIN as u32, 0, 0, 0]))).0), -2147483648.0);
    assert_eq!(f32::from_bits(r(sf::itos(&call([16_777_219, 0, 0, 0]))).0), 16_777_220.0);
    assert_eq!(f32::from_bits(r(sf::adds(&call([f32::MAX.to_bits(), f32::MAX.to_bits(), 0, 0]))).0), f32::INFINITY);
    let tiny = f32::from_bits(1);
    assert_eq!(r(sf::divs(&call([tiny.to_bits(), 2f32.to_bits(), 0, 0]))).0, 0); // 0.5 ulp ties to even (0)
}

// ── integer division through the registered helpers (fake_emu: no guest memory needed) ──

fn api(emu: &mut crate::Emu, name: &'static str, regs: [u32; 4]) -> (u32, u32) {
    let def = emu.api.get("coredll.dll", name).unwrap();
    let mut c = ApiCall { dll: "coredll.dll", name: def.name, tid: 1, retry: 0, timed_out: false, sp: 0, regs };
    r((def.func)(emu, &mut c))
}

#[test]
fn rt_div_register_conventions() {
    let (mut emu, log) = fake_emu(Config::default());
    // 32-bit: divisor in R0, dividend in R1 -> quotient R0, remainder R1.
    assert_eq!(api(&mut emu, "__rt_udiv", [8, 100, 0, 0]), (12, 4));
    assert_eq!(api(&mut emu, "__rt_sdiv", [3, (-7i32) as u32, 0, 0]), ((-2i32) as u32, (-1i32) as u32));
    assert_eq!(api(&mut emu, "__rt_sdiv", [(-1i32) as u32, i32::MIN as u32, 0, 0]), (i32::MIN as u32, 0));
    // 64-bit: dividend in R0:R1, divisor in R2:R3 (FILETIME delta / 10^7); remainder left in R2:R3.
    let n: u64 = 864_000_000_123;
    assert_eq!(api(&mut emu, "__rt_udiv64by64", [n as u32, (n >> 32) as u32, 10_000_000, 0]), (86_400, 0));
    assert_eq!(emu.core.reg(2), 123);
    let m = (-10i64) as u64;
    assert_eq!(api(&mut emu, "__rt_sdiv64by64", [m as u32, (m >> 32) as u32, 3, 0]), ((-3i64) as u32, u32::MAX));
    assert_eq!(api(&mut emu, "__rt_srem64by64", [m as u32, (m >> 32) as u32, 3, 0]), ((-1i64) as u32, u32::MAX));
    // Division by zero: 0 and a warning, not a host panic.
    assert_eq!(api(&mut emu, "__rt_udiv", [0, 5, 0, 0]), (0, 0));
    let m = -0x1_2345_6789i64 as u64;
    assert_eq!(api(&mut emu, "__rt_srsh", [m as u32, (m >> 32) as u32, 4, 0]), ((-0x1234_5679i64) as u32, u32::MAX));
    assert_eq!(api(&mut emu, "__rt_srsh", [m as u32, (m >> 32) as u32, 70, 0]), (u32::MAX, u32::MAX));
    assert_eq!(api(&mut emu, "__rt_ursh", [0, 0x8000_0000, 63, 0]), (1, 0));
    assert_eq!(api(&mut emu, "__rt_ursh", [0, 0x8000_0000, 64, 0]), (0, 0));
    assert_eq!(api(&mut emu, "__rt_sdiv64by64", [5, 0, 0, 0]), (0, 0));
    assert!(log.borrow().lines.iter().any(|l| l.2.contains("division by zero")));
}

#[test]
fn rand_is_ms_lcg_per_thread_and_register_only_apis() {
    let (mut emu, _) = fake_emu(Config::default());
    let call_t = |emu: &mut crate::Emu, name: &'static str, tid: u32, a0: u32| {
        let def = emu.api.get("coredll.dll", name).unwrap();
        let mut c = ApiCall { dll: "coredll.dll", name: def.name, tid, retry: 0, timed_out: false, sp: 0, regs: [a0, 0, 0, 0] };
        r((def.func)(emu, &mut c)).0
    };
    assert_eq!(call_t(&mut emu, "rand", 1, 0), 41);
    assert_eq!(call_t(&mut emu, "rand", 2, 0), 41); // another thread starts from seed 1
    assert_eq!(call_t(&mut emu, "rand", 1, 0), 18467);
    call_t(&mut emu, "srand", 2, 1);
    assert_eq!(call_t(&mut emu, "rand", 2, 0), 41);
    assert_eq!(call_t(&mut emu, "toupper", 1, b'a' as u32), b'A' as u32);
    assert_eq!(call_t(&mut emu, "toupper", 1, 0xE4), 0xE4); // C locale: only ASCII
    assert_eq!(call_t(&mut emu, "toupper", 1, (-1i32) as u32), (-1i32) as u32); // EOF passes through
    assert_eq!(call_t(&mut emu, "CharUpperW", 1, 'ä' as u32), 'Ä' as u32); // high word 0: a character
    assert_eq!(call_t(&mut emu, "IsDBCSLeadByte", 1, 0xB0), 1);
    assert_eq!(call_t(&mut emu, "IsDBCSLeadByte", 1, 0x80), 0);
    assert_eq!(call_t(&mut emu, "GetUserDefaultLCID", 1, 0), LCID_KOREAN);
}

// ── codepages and MultiByteToWideChar ──

#[test]
fn every_hangul_syllable_round_trips_through_949() {
    for cp in 0xAC00u32..=0xD7A3 {
        let s = char::from_u32(cp).unwrap().to_string();
        let b = codepage::encode(&s, 949);
        assert_eq!(b.len(), 2, "U+{cp:04X}");
        assert!(codepage::is_lead_byte(b[0], 949), "U+{cp:04X}");
        assert_eq!(codepage::decode(&b, 0), s, "U+{cp:04X}");
    }
}

#[test]
fn multibyte_to_widechar_lengths() {
    let b = codepage::encode("가나", 949);
    // An explicit length without the NUL yields no NUL.
    assert_eq!(mb_to_wide(&b, CP_ACP, MB_PRECOMPOSED).unwrap(), w("가나"));
    // A DBCS character cut in half: '?' (or an error with MB_ERR_INVALID_CHARS).
    assert_eq!(mb_to_wide(&b[..3], CP_ACP, 0).unwrap(), w("가?"));
    assert_eq!(mb_to_wide(&b[..3], CP_ACP, MB_ERR_INVALID_CHARS), Err(ERROR_NO_UNICODE_TRANSLATION));
    // 0xB0 0x41 is a UHC extension character, not an error...
    assert_eq!(mb_to_wide(&[0xB0, b'A'], 949, 0).unwrap(), vec![0xCE9A]);
    // ...but an invalid trail byte that is ASCII is not swallowed.
    assert_eq!(mb_to_wide(&[0xB0, b' ', b'A'], 949, 0).unwrap(), w("? A"));
}

// ── FormatMessage and math ──

#[test]
fn format_message_non_ascii_after_percent() {
    let mut ins = |_: usize, _: &[u16]| Vec::new();
    // U+AC6E's low byte is 'n': it is not the %n escape.
    let out = super::fmtmsg::expand(&w("a%\u{AC6E}b"), false, 0, &mut ins);
    assert_eq!(String::from_utf16(&out).unwrap(), "a\u{AC6E}b");
}

#[test]
fn ldexp_rounds_once() {
    use super::math::ldexp;
    assert_eq!(ldexp(1.0, -1074), f64::from_bits(1));
    assert_eq!(ldexp(3.0, -1075), f64::from_bits(2)); // 1.5 ulp of the smallest subnormal: ties to even
    assert_eq!(ldexp(f64::from_bits(1), 2096), 2f64.powi(1022));
    assert_eq!(ldexp(1.0, 1024), f64::INFINITY);
    assert_eq!(ldexp(2f64.powi(1023), -2090), f64::from_bits(1 << 7)); // 2^-1067
    assert_eq!(ldexp(-0.0, 5).to_bits(), (-0.0f64).to_bits());
    assert_eq!(ldexp(1.5, i32::MIN), 0.0);
    assert_eq!(ldexp(1.5, i32::MAX), f64::INFINITY);
}
