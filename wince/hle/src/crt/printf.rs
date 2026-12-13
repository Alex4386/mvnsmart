//! The printf engine (pure): MS rules for sprintf/swprintf/wsprintfW and friends.
//!
//! - In wide functions %s/%c are wide and %S/%C narrow; in narrow functions the reverse. %hs/%hc are always narrow,
//!   %ls/%lc/%ws/%wc always wide.
//! - Flags - + space # 0; width and precision, including '*'; sizes h l L ll I I32 I64.
//! - Conversions d i u x X o c C s S p e E f g G n %. Unknown conversions print the character itself.
//! - Arguments are 32-bit words (`FmtArgs::next`): on ARM CE a double or __int64 takes two words, low word first,
//!   with no alignment padding.
//! - wsprintf mode: only c C d i u x X s S and %; no floating point (the character is printed instead).
//!
//! Narrow output is produced in the given codepage; strings of the other width are converted (949 by default).

use super::codepage;
use super::fmtfloat::format_float;

/// Where arguments and guest strings come from.
pub trait FmtArgs {
    /// The next 32-bit argument word.
    fn next(&mut self) -> u32;
    /// Narrow string at `addr` up to its NUL, at most `max` bytes.
    fn astr(&mut self, addr: u32, max: Option<usize>) -> Vec<u8>;
    /// Wide string at `addr` up to its NUL, at most `max` units.
    fn wstr(&mut self, addr: u32, max: Option<usize>) -> Vec<u16>;
    /// %n: store `value` (`size` bytes) at `addr`.
    fn store(&mut self, addr: u32, value: u32, size: u32);
}

#[derive(Clone, Copy, Debug)]
pub struct FmtOpts {
    /// Wide function (swprintf...): output and the format are UTF-16.
    pub wide: bool,
    /// wsprintf rules (restricted conversions, no floating point).
    pub wsprintf: bool,
    pub codepage: u32,
}

impl FmtOpts {
    pub fn narrow() -> FmtOpts {
        FmtOpts { wide: false, wsprintf: false, codepage: 0 }
    }
    pub fn wide() -> FmtOpts {
        FmtOpts { wide: true, wsprintf: false, codepage: 0 }
    }
}

#[derive(Default)]
struct Spec {
    left: bool,
    plus: bool,
    space: bool,
    alt: bool,
    zero: bool,
    width: usize,
    prec: Option<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Size {
    Default,
    Short,
    Long,
    Wide,
    I64,
}

/// Formats `fmt` (UTF-16 units for wide functions, bytes widened to u16 for narrow ones). Returns the output units
/// (bytes for narrow output), without a terminating NUL.
pub fn format(fmt: &[u16], opts: FmtOpts, args: &mut dyn FmtArgs) -> Vec<u16> {
    let mut out: Vec<u16> = Vec::with_capacity(fmt.len() + 16);
    let mut i = 0;
    let at = |k: usize| fmt.get(k).copied().unwrap_or(0);
    // Flags, widths and size prefixes are ASCII: a non-ASCII unit (e.g. a Hangul syllable whose low byte is '-')
    // must never be mistaken for one.
    let ac = |k: usize| match at(k) {
        u @ 0..=0x7F => u as u8,
        _ => 0xFF,
    };
    while i < fmt.len() {
        let c = fmt[i];
        if c == 0 {
            break;
        }
        if c != b'%' as u16 {
            out.push(c);
            i += 1;
            continue;
        }
        i += 1;
        let mut sp = Spec::default();
        loop {
            match ac(i) {
                b'-' => sp.left = true,
                b'+' => sp.plus = true,
                b' ' => sp.space = true,
                b'#' => sp.alt = true,
                b'0' => sp.zero = true,
                _ => break,
            }
            i += 1;
        }
        if at(i) == b'*' as u16 {
            let w = args.next() as i32;
            if w < 0 {
                sp.left = true;
            }
            sp.width = w.unsigned_abs() as usize;
            i += 1;
        } else {
            while (0x30..=0x39).contains(&at(i)) {
                sp.width = sp.width.saturating_mul(10).saturating_add((at(i) - 0x30) as usize);
                i += 1;
            }
        }
        if at(i) == b'.' as u16 {
            i += 1;
            if at(i) == b'*' as u16 {
                let p = args.next() as i32;
                sp.prec = if p < 0 { None } else { Some(p as usize) };
                i += 1;
            } else {
                let mut p = 0usize;
                while (0x30..=0x39).contains(&at(i)) {
                    p = p.saturating_mul(10).saturating_add((at(i) - 0x30) as usize);
                    i += 1;
                }
                sp.prec = Some(p);
            }
        }
        let mut size = Size::Default;
        match ac(i) {
            b'h' => {
                size = Size::Short;
                i += 1;
            }
            b'l' => {
                i += 1;
                if at(i) == b'l' as u16 {
                    size = Size::I64;
                    i += 1;
                } else {
                    size = Size::Long;
                }
            }
            b'w' => {
                size = Size::Wide;
                i += 1;
            }
            b'L' => {
                size = Size::Long;
                i += 1;
            }
            b'I' => {
                if at(i + 1) == b'6' as u16 && at(i + 2) == b'4' as u16 {
                    size = Size::I64;
                    i += 3;
                } else if at(i + 1) == b'3' as u16 && at(i + 2) == b'2' as u16 {
                    i += 3;
                } else {
                    i += 1;
                }
            }
            _ => {}
        }
        if i >= fmt.len() || at(i) == 0 {
            break;
        }
        let conv = at(i);
        i += 1;
        let field = convert(conv, &sp, size, opts, args, out.len());
        match field {
            Field::Text { prefix, body, zero_ok, src_len } => pad(&mut out, &sp, prefix, body, zero_ok, src_len),
            Field::None => {}
        }
    }
    if opts.wsprintf && out.len() > super::constants::WSPRINTF_MAX - 1 {
        out.truncate(super::constants::WSPRINTF_MAX - 1);
    }
    out
}

enum Field {
    /// `prefix` (sign, 0x) goes before zero padding; `zero_ok` lets the '0' flag pad with zeros.
    /// `src_len`: the length the field width is measured against, when it differs from the output length.
    Text { prefix: Vec<u16>, body: Vec<u16>, zero_ok: bool, src_len: Option<usize> },
    None,
}

impl Field {
    fn plain(body: Vec<u16>, zero_ok: bool) -> Field {
        Field::Text { prefix: vec![], body, zero_ok, src_len: None }
    }
}

fn ascii(s: &str) -> Vec<u16> {
    s.bytes().map(|b| b as u16).collect()
}

/// MSVC's _output: the padding is `width - textlen - prefixlen`, where textlen of a %s/%S string counts the units of
/// the *source* string (wide characters, or bytes of a narrow string), not of the converted output.
fn pad(out: &mut Vec<u16>, sp: &Spec, prefix: Vec<u16>, body: Vec<u16>, zero_ok: bool, src_len: Option<usize>) {
    let len = prefix.len() + src_len.unwrap_or(body.len());
    let fill = sp.width.saturating_sub(len);
    if sp.left {
        out.extend_from_slice(&prefix);
        out.extend_from_slice(&body);
        out.extend(std::iter::repeat_n(b' ' as u16, fill));
    } else if sp.zero && zero_ok {
        out.extend_from_slice(&prefix);
        out.extend(std::iter::repeat_n(b'0' as u16, fill));
        out.extend_from_slice(&body);
    } else {
        out.extend(std::iter::repeat_n(b' ' as u16, fill));
        out.extend_from_slice(&prefix);
        out.extend_from_slice(&body);
    }
}

fn convert(conv: u16, sp: &Spec, size: Size, opts: FmtOpts, args: &mut dyn FmtArgs, written: usize) -> Field {
    let cv = if conv < 0x80 { conv as u8 } else { 0 };
    let allowed = !opts.wsprintf || matches!(cv, b'c' | b'C' | b'd' | b'i' | b'u' | b'x' | b'X' | b's' | b'S');
    if !allowed || cv == 0 {
        return Field::plain(vec![conv], false);
    }
    match cv {
        b'd' | b'i' | b'u' | b'x' | b'X' | b'o' | b'p' => integer(cv, sp, size, args),
        b'c' | b'C' => {
            let v = args.next();
            let wide_arg = match size {
                Size::Short => false,
                Size::Long | Size::Wide => true,
                _ => (cv == b'c') == opts.wide,
            };
            let units: Vec<u16> = if wide_arg { vec![v as u16] } else { vec![v as u8 as u16] };
            let body = to_output(&units, wide_arg, opts);
            // MSVC keeps the '0' flag for %c and %s (only integers with a precision drop it): "%05s" -> "000ab".
            Field::plain(body, true)
        }
        b's' | b'S' => {
            let p = args.next();
            let wide_arg = match size {
                Size::Short => false,
                Size::Long | Size::Wide => true,
                _ => (cv == b's') == opts.wide,
            };
            let units: Vec<u16> = if p == 0 {
                let mut n = ascii("(null)");
                if let Some(pr) = sp.prec {
                    n.truncate(pr);
                }
                n
            } else if wide_arg {
                args.wstr(p, sp.prec)
            } else {
                args.astr(p, sp.prec).into_iter().map(|b| b as u16).collect()
            };
            let src_len = units.len();
            let body = if p == 0 { units } else { to_output(&units, wide_arg, opts) };
            Field::Text { prefix: vec![], body, zero_ok: true, src_len: Some(src_len) }
        }
        b'e' | b'E' | b'f' | b'g' | b'G' => {
            let lo = args.next() as u64;
            let hi = args.next() as u64;
            let v = f64::from_bits(lo | (hi << 32));
            let (neg, body) = format_float(v, cv, sp.prec, sp.alt);
            let sign = if neg { "-" } else if sp.plus { "+" } else if sp.space { " " } else { "" };
            // MSVC also pads 1.#INF / 1.#QNAN with zeros under the '0' flag.
            Field::Text { prefix: ascii(sign), body: ascii(&body), zero_ok: true, src_len: None }
        }
        b'n' => {
            let p = args.next();
            let size_bytes = if size == Size::Short { 2 } else { 4 };
            args.store(p, written as u32, size_bytes);
            Field::None
        }
        b'%' => Field::plain(vec![b'%' as u16], false),
        _ => Field::plain(vec![conv], false),
    }
}

/// Converts string units to the output width. `wide_src`: units are UTF-16, else bytes widened to u16.
fn to_output(units: &[u16], wide_src: bool, opts: FmtOpts) -> Vec<u16> {
    match (wide_src, opts.wide) {
        (true, true) | (false, false) => units.to_vec(),
        (true, false) => codepage::encode_utf16(units, opts.codepage, b'?').0.into_iter().map(|b| b as u16).collect(),
        (false, true) => {
            let bytes: Vec<u8> = units.iter().map(|&u| u as u8).collect();
            codepage::decode_utf16(&bytes, opts.codepage).0
        }
    }
}

fn integer(cv: u8, sp: &Spec, size: Size, args: &mut dyn FmtArgs) -> Field {
    let signed = cv == b'd' || cv == b'i';
    let raw: u64 = if size == Size::I64 && cv != b'p' {
        let lo = args.next() as u64;
        lo | ((args.next() as u64) << 32)
    } else {
        let w = args.next();
        match (size, signed) {
            (Size::Short, true) => w as i16 as i64 as u64,
            (Size::Short, false) => w as u16 as u64,
            (_, true) => w as i32 as i64 as u64,
            (_, false) => w as u64,
        }
    };
    let (neg, mag) = if signed && (raw as i64) < 0 { (true, (raw as i64).unsigned_abs()) } else { (false, raw) };
    let mut digits = match cv {
        b'x' => format!("{mag:x}"),
        b'X' => format!("{mag:X}"),
        b'o' => format!("{mag:o}"),
        b'p' => format!("{mag:08X}"),
        _ => format!("{mag}"),
    };
    // A precision (and %p, which has an implicit precision of 8) cancels the '0' flag.
    let zero_ok = sp.prec.is_none() && cv != b'p';
    if let (true, Some(p)) = (cv != b'p', sp.prec) {
        if p == 0 && mag == 0 {
            digits.clear();
        }
        while digits.len() < p {
            digits.insert(0, '0');
        }
    }
    let mut prefix = String::new();
    if signed {
        if neg {
            prefix.push('-');
        } else if sp.plus {
            prefix.push('+');
        } else if sp.space {
            prefix.push(' ');
        }
    }
    if sp.alt && mag != 0 {
        match cv {
            b'x' => prefix.push_str("0x"),
            b'X' => prefix.push_str("0X"),
            b'o' if !digits.starts_with('0') => digits.insert(0, '0'),
            _ => {}
        }
    }
    Field::Text { prefix: ascii(&prefix), body: ascii(&digits), zero_ok, src_len: None }
}
