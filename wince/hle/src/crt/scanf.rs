//! The sscanf engine (pure, narrow): %d %i %u %x %X %o %s %c %[...] %e %f %g (and %lf) %n %%, widths, '*',
//! sizes h l L ll I64. %ls/%lc/%S/%C store wide strings (converted from the codepage).
//! Returns the number of assigned fields, or EOF (-1) when the input ends before the first conversion.
//! Integers wrap to the destination size (MS behaviour, no clamping).

use super::codepage;
use super::constants::EOF;
use super::numparse::{is_space, scan_float, scan_int};

/// A value to store through a pointer argument.
#[derive(Clone, Debug, PartialEq)]
pub enum ScanVal {
    /// Integer truncated to `size` bytes (1, 2, 4 or 8).
    Int { value: u64, size: u32 },
    F32(f32),
    F64(f64),
    /// Narrow characters (with a NUL appended for %s and %[).
    Bytes(Vec<u8>),
    /// Wide characters (with a NUL appended for %ls and %l[).
    Wide(Vec<u16>),
}

pub trait ScanArgs {
    fn next_ptr(&mut self) -> u32;
    fn store(&mut self, ptr: u32, v: ScanVal);
}

#[derive(PartialEq, Clone, Copy)]
enum Size {
    Default,
    Short,
    Long,
    I64,
}

pub fn scan(input: &[u8], fmt: &[u8], args: &mut dyn ScanArgs, codepage: u32) -> i32 {
    let inp: Vec<u16> = input.iter().take_while(|&&b| b != 0).map(|&b| b as u16).collect();
    let fmt: Vec<u8> = fmt.iter().take_while(|&&b| b != 0).copied().collect();
    let mut pos = 0usize;
    let mut i = 0usize;
    let mut assigned = 0i32;
    let mut converted_any = false;
    let at_end = |p: usize| p >= inp.len();
    while i < fmt.len() {
        let c = fmt[i];
        if is_space(c as u16) {
            while i < fmt.len() && is_space(fmt[i] as u16) {
                i += 1;
            }
            while !at_end(pos) && is_space(inp[pos]) {
                pos += 1;
            }
            continue;
        }
        if c != b'%' || fmt.get(i + 1) == Some(&b'%') {
            let lit = if c == b'%' { i += 1; b'%' } else { c };
            if c == b'%' {
                while !at_end(pos) && is_space(inp[pos]) {
                    pos += 1;
                }
            }
            if at_end(pos) {
                return if converted_any { assigned } else { EOF };
            }
            if inp[pos] != lit as u16 {
                return assigned;
            }
            pos += 1;
            i += 1;
            continue;
        }
        i += 1;
        let suppress = fmt.get(i) == Some(&b'*');
        if suppress {
            i += 1;
        }
        let mut width: Option<usize> = None;
        while i < fmt.len() && fmt[i].is_ascii_digit() {
            width = Some(width.unwrap_or(0) * 10 + (fmt[i] - b'0') as usize);
            i += 1;
        }
        let mut size = Size::Default;
        let mut wide = false;
        match fmt.get(i) {
            Some(b'h') => {
                size = Size::Short;
                i += 1;
            }
            Some(b'l') => {
                i += 1;
                if fmt.get(i) == Some(&b'l') {
                    size = Size::I64;
                    i += 1;
                } else {
                    size = Size::Long;
                    wide = true;
                }
            }
            Some(b'L') => {
                size = Size::Long;
                i += 1;
            }
            Some(b'w') => {
                wide = true;
                i += 1;
            }
            Some(b'I') if fmt.get(i + 1) == Some(&b'6') && fmt.get(i + 2) == Some(&b'4') => {
                size = Size::I64;
                i += 3;
            }
            _ => {}
        }
        let Some(&conv) = fmt.get(i) else { break };
        i += 1;
        if conv == b'S' || conv == b'C' {
            wide = true;
        }
        if conv == b'n' {
            if !suppress {
                let p = args.next_ptr();
                args.store(p, ScanVal::Int { value: pos as u64, size: if size == Size::Short { 2 } else { 4 } });
            }
            continue;
        }
        if conv != b'c' && conv != b'C' && conv != b'[' {
            while !at_end(pos) && is_space(inp[pos]) {
                pos += 1;
            }
        }
        if at_end(pos) {
            return if converted_any { assigned } else { EOF };
        }
        converted_any = true;
        let rest = &inp[pos..];
        match conv {
            b'd' | b'i' | b'u' | b'x' | b'X' | b'o' => {
                let base = match conv {
                    b'd' | b'u' => 10,
                    b'i' => 0,
                    b'o' => 8,
                    _ => 16,
                };
                let r = scan_int(rest, base, width, false);
                if r.end == 0 {
                    return assigned;
                }
                pos += r.end;
                if !suppress {
                    let v = if r.neg { r.mag.wrapping_neg() } else { r.mag };
                    let sz = match size {
                        Size::Short => 2,
                        Size::I64 => 8,
                        _ => 4,
                    };
                    let p = args.next_ptr();
                    args.store(p, ScanVal::Int { value: v, size: sz });
                    assigned += 1;
                }
            }
            b'e' | b'E' | b'f' | b'g' | b'G' => {
                let (v, n) = scan_float(rest, width, false);
                if n == 0 {
                    return assigned;
                }
                pos += n;
                if !suppress {
                    let p = args.next_ptr();
                    args.store(p, if size == Size::Long { ScanVal::F64(v) } else { ScanVal::F32(v as f32) });
                    assigned += 1;
                }
            }
            b's' | b'S' | b'c' | b'C' | b'[' => {
                let (take, nul) = if conv == b'[' {
                    let (set, neg, ni) = parse_set(&fmt, i);
                    i = ni;
                    let lim = width.unwrap_or(usize::MAX);
                    let n = rest.iter().take(lim).take_while(|&&u| set.contains(&(u as u8)) != neg).count();
                    (n, true)
                } else if conv == b'c' || conv == b'C' {
                    let n = width.unwrap_or(1);
                    if rest.len() < n {
                        (rest.len(), false)
                    } else {
                        (n, false)
                    }
                } else {
                    let lim = width.unwrap_or(usize::MAX);
                    (rest.iter().take(lim).take_while(|&&u| !is_space(u)).count(), true)
                };
                if take == 0 {
                    return assigned;
                }
                let bytes: Vec<u8> = rest[..take].iter().map(|&u| u as u8).collect();
                pos += take;
                if !suppress {
                    let p = args.next_ptr();
                    if wide {
                        let mut w = codepage::decode_utf16(&bytes, codepage).0;
                        if nul {
                            w.push(0);
                        }
                        args.store(p, ScanVal::Wide(w));
                    } else {
                        let mut b = bytes;
                        if nul {
                            b.push(0);
                        }
                        args.store(p, ScanVal::Bytes(b));
                    }
                    assigned += 1;
                }
            }
            _ => return assigned,
        }
    }
    assigned
}

/// Parses a %[ set starting after '['. Returns (members, negated, index after ']').
fn parse_set(fmt: &[u8], mut i: usize) -> (Vec<u8>, bool, usize) {
    let mut neg = false;
    if fmt.get(i) == Some(&b'^') {
        neg = true;
        i += 1;
    }
    let mut set = Vec::new();
    if fmt.get(i) == Some(&b']') {
        set.push(b']');
        i += 1;
    }
    while i < fmt.len() && fmt[i] != b']' {
        if fmt.get(i + 1) == Some(&b'-') && i + 2 < fmt.len() && fmt[i + 2] != b']' {
            let (a, b) = (fmt[i].min(fmt[i + 2]), fmt[i].max(fmt[i + 2]));
            set.extend(a..=b);
            i += 3;
        } else {
            set.push(fmt[i]);
            i += 1;
        }
    }
    (set, neg, (i + 1).min(fmt.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Rec {
        next: u32,
        stores: Vec<(u32, ScanVal)>,
    }
    impl ScanArgs for Rec {
        fn next_ptr(&mut self) -> u32 {
            self.next += 4;
            self.next
        }
        fn store(&mut self, ptr: u32, v: ScanVal) {
            self.stores.push((ptr, v));
        }
    }
    fn run(input: &str, fmt: &str) -> (i32, Vec<ScanVal>) {
        let mut r = Rec { next: 0, stores: vec![] };
        let n = scan(input.as_bytes(), fmt.as_bytes(), &mut r, 949);
        (n, r.stores.into_iter().map(|s| s.1).collect())
    }
    fn int(v: i64) -> ScanVal {
        ScanVal::Int { value: v as u64, size: 4 }
    }

    #[test]
    fn ints_and_strings() {
        let (n, v) = run("12 -34 0x1f ff 017", "%d %i %i %x %o");
        assert_eq!(n, 5);
        assert_eq!(v[0], int(12));
        assert_eq!(v[1], ScanVal::Int { value: (-34i64) as u64, size: 4 });
        assert_eq!(v[2], int(31));
        assert_eq!(v[3], int(255));
        assert_eq!(v[4], int(15));
        let (n, v) = run("hello world", "%s %3c");
        assert_eq!(n, 2);
        assert_eq!(v[0], ScanVal::Bytes(b"hello\0".to_vec()));
        assert_eq!(v[1], ScanVal::Bytes(b"wor".to_vec()));
    }

    #[test]
    fn nmea_like() {
        let (n, v) = run("$GPGGA,123519,4807.038,N", "$GPGGA,%d,%lf,%c");
        assert_eq!(n, 3);
        assert_eq!(v[0], int(123519));
        assert_eq!(v[1], ScanVal::F64(4807.038));
        assert_eq!(v[2], ScanVal::Bytes(b"N".to_vec()));
        let (n, v) = run("a,b,,c", "%[^,],%[^,]");
        assert_eq!(n, 2);
        assert_eq!(v[1], ScanVal::Bytes(b"b\0".to_vec()));
    }

    #[test]
    fn widths_suppress_n_and_eof() {
        let (n, v) = run("12345 6.5", "%2d%*d %f%n");
        assert_eq!(n, 2);
        assert_eq!(v[0], int(12));
        assert_eq!(v[1], ScanVal::F32(6.5));
        assert_eq!(v[2], int(9));
        assert_eq!(run("", "%d").0, -1);
        assert_eq!(run("   ", "%d").0, -1);
        assert_eq!(run("abc", "%d").0, 0);
        assert_eq!(run("5 x", "%d %d").0, 1);
        assert_eq!(run("5", "%d %d").0, 1);
        assert_eq!(run("100%", "%d%%").0, 1);
        let (n, v) = run("7fffffffff", "%I64x");
        assert_eq!(n, 1);
        assert_eq!(v[0], ScanVal::Int { value: 0x7f_ffff_ffff, size: 8 });
        let (_, v) = run("70000", "%hd");
        assert_eq!(v[0], ScanVal::Int { value: 70000, size: 2 });
        let (_, v) = run("abc]x", "%[]a-c]");
        assert_eq!(v[0], ScanVal::Bytes(b"abc]\0".to_vec()));
    }

    #[test]
    fn wide_store_of_hangul() {
        let bytes = codepage::encode("한글", 949);
        let mut r = Rec { next: 0, stores: vec![] };
        assert_eq!(scan(&bytes, b"%ls", &mut r, 949), 1);
        assert_eq!(r.stores[0].1, ScanVal::Wide(vec![0xD55C, 0xAE00, 0]));
    }
}
