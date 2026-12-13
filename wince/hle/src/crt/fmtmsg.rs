//! FormatMessageW: FROM_STRING, FROM_HMODULE (RT_MESSAGETABLE), FROM_SYSTEM (a small built-in table of common
//! error texts), inserts %1..%99 with optional !printf-format!, the escapes %0 %n %r %t %% %. %! %space,
//! IGNORE_INSERTS, ARGUMENT_ARRAY, ALLOCATE_BUFFER and the MAX_WIDTH_MASK "ignore line breaks" mode.
//! Wrapping at an explicit maximum width (1..254) is not implemented: such text is returned unwrapped.

use super::codepage;
use super::constants::*;
use super::printf::{format, FmtArgs, FmtOpts};
use super::util::{astr_bytes, def, write_units, wstr_units};
use crate::api::{ApiCall, ApiResult, ApiTable};
use crate::emu::Emu;
use crate::loader::{self, ResId};
use crate::{kernel, mem};

const SYSTEM_MESSAGES: &[(u32, &str)] = &[
    (0, "The operation completed successfully."),
    (1, "Incorrect function."),
    (2, "The system cannot find the file specified."),
    (3, "The system cannot find the path specified."),
    (4, "The system cannot open the file."),
    (5, "Access is denied."),
    (6, "The handle is invalid."),
    (8, "Not enough storage is available to process this command."),
    (14, "Not enough storage is available to complete this operation."),
    (18, "There are no more files."),
    (32, "The process cannot access the file because it is being used by another process."),
    (50, "The request is not supported."),
    (80, "The file exists."),
    (87, "The parameter is incorrect."),
    (112, "There is not enough space on the disk."),
    (120, "This function is not supported on this system."),
    (122, "The data area passed to a system call is too small."),
    (183, "Cannot create a file when that file already exists."),
    (1400, "Invalid window handle."),
];

/// System message text (with the trailing CR LF that Windows message tables carry).
pub fn system_message(id: u32) -> Option<Vec<u16>> {
    SYSTEM_MESSAGES.iter().find(|m| m.0 == id).map(|m| format!("{}\r\n", m.1).encode_utf16().collect())
}

/// Looks `id` up in a MESSAGE_RESOURCE_DATA blob.
pub fn find_in_message_table(data: &[u8], id: u32) -> Option<Vec<u16>> {
    let rd = |o: usize| data.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let rh = |o: usize| data.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let blocks = rd(0)? as usize;
    for b in 0..blocks.min(4096) {
        let o = 4 + b * 12;
        let (lo, hi, mut off) = (rd(o)?, rd(o + 4)?, rd(o + 8)? as usize);
        if id < lo || id > hi {
            continue;
        }
        for _ in lo..id {
            off += rh(off)? as usize;
        }
        let len = rh(off)? as usize;
        let flags = rh(off + 2)?;
        let text = data.get(off + 4..off + len.max(4))?;
        let mut units: Vec<u16> = if flags & MESSAGE_RESOURCE_UNICODE != 0 {
            text.as_chunks::<2>().0.iter().map(|p| u16::from_le_bytes(*p)).collect()
        } else {
            codepage::decode_utf16(text, CP_ACP).0
        };
        while units.last() == Some(&0) {
            units.pop();
        }
        return Some(units);
    }
    None
}

/// Expands a message template. `insert(n, spec)` formats insert `n` (1-based) with the printf spec (without '%').
pub fn expand(tpl: &[u16], ignore_inserts: bool, max_width: u32, insert: &mut dyn FnMut(usize, &[u16]) -> Vec<u16>) -> Vec<u16> {
    let mut out = Vec::with_capacity(tpl.len());
    let mut i = 0;
    let at = |k: usize| tpl.get(k).copied().unwrap_or(0);
    let pct = b'%' as u16;
    while i < tpl.len() && tpl[i] != 0 {
        let ch = tpl[i];
        if ch != pct {
            if max_width == FORMAT_MESSAGE_MAX_WIDTH_MASK && (ch == 0x0D || ch == 0x0A) {
                if ch == 0x0D && at(i + 1) == 0x0A {
                    i += 1;
                }
                out.push(b' ' as u16);
            } else {
                out.push(ch);
            }
            i += 1;
            continue;
        }
        let n = at(i + 1);
        match n {
            0x30 => break, // %0: end without a trailing newline
            0x31..=0x39 => {
                let start = i;
                let mut num = (n - 0x30) as usize;
                i += 2;
                if (0x30..=0x39).contains(&at(i)) {
                    num = num * 10 + (at(i) - 0x30) as usize;
                    i += 1;
                }
                let mut spec: Vec<u16> = vec![b's' as u16];
                let bang = b'!' as u16;
                if let Some(end) = tpl.get(i + 1..).filter(|_| at(i) == bang).and_then(|r| r.iter().position(|&u| u == bang)) {
                    spec = tpl[i + 1..i + 1 + end].to_vec();
                    i += end + 2;
                }
                if ignore_inserts {
                    out.extend_from_slice(&tpl[start..i]);
                } else {
                    out.extend(insert(num, &spec));
                }
                continue;
            }
            _ => {
                // Escapes are ASCII; a non-ASCII unit after '%' (whose low byte may look like 'n') is literal.
                let na = if n < 0x80 { n as u8 } else { 0xFF };
                if ignore_inserts && n != 0 && !matches!(na, b'n' | b'r' | b't' | b'%' | b'.' | b'!' | b' ') {
                    out.push(pct);
                    i += 1;
                    continue;
                }
                match na {
                    b'n' => out.extend_from_slice(&[0x0D, 0x0A]),
                    b'r' => out.push(0x0D),
                    b't' => out.push(0x09),
                    b' ' => out.push(b' ' as u16),
                    0 => {}
                    _ => out.push(n),
                }
                i += 2;
            }
        }
    }
    out
}

/// Argument words for inserts: insert n is the word at base + 4*(n-1); '*' widths take the following words.
struct InsertArgs<'a> {
    e: &'a mut Emu,
    base: u32,
    idx: usize,
}

impl FmtArgs for InsertArgs<'_> {
    fn next(&mut self) -> u32 {
        let v = mem::r32(self.e, self.base.wrapping_add(4 * self.idx as u32));
        self.idx += 1;
        v
    }
    fn astr(&mut self, addr: u32, max: Option<usize>) -> Vec<u8> {
        astr_bytes(self.e, addr, max)
    }
    fn wstr(&mut self, addr: u32, max: Option<usize>) -> Vec<u16> {
        wstr_units(self.e, addr, max)
    }
    fn store(&mut self, addr: u32, value: u32, _size: u32) {
        mem::w32(self.e, addr, value);
    }
}

fn module_message(e: &mut Emu, hmod: u32, id: u32) -> Option<Vec<u16>> {
    let (addr, size) = loader::find_resource(e, hmod, &ResId::Id(RT_MESSAGETABLE), &ResId::Id(1))?;
    let data = mem::read(e, addr, size as usize);
    find_in_message_table(&data, id)
}

/// FormatMessageW(dwFlags, lpSource, dwMessageId, dwLanguageId, lpBuffer, nSize, Arguments)
fn format_message_w(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (flags, source, id) = (c.regs[0], c.regs[1], c.regs[2]);
    let (buf, size, args) = (c.arg(e, 4), c.arg(e, 5), c.arg(e, 6));
    let tpl = if flags & FORMAT_MESSAGE_FROM_STRING != 0 {
        Some(wstr_units(e, source, None))
    } else {
        let mut t = None;
        if flags & FORMAT_MESSAGE_FROM_HMODULE != 0 {
            t = module_message(e, source, id);
        }
        if t.is_none() && flags & FORMAT_MESSAGE_FROM_SYSTEM != 0 {
            t = system_message(id);
        }
        t
    };
    let Some(tpl) = tpl else {
        c.set_last_error(e, ERROR_MR_MID_NOT_FOUND);
        return ApiResult::Ret(0);
    };
    let ignore = flags & FORMAT_MESSAGE_IGNORE_INSERTS != 0 || args == 0;
    let base = if args == 0 || flags & FORMAT_MESSAGE_ARGUMENT_ARRAY != 0 { args } else { mem::r32(e, args) };
    let mut insert = |n: usize, spec: &[u16]| {
        let mut f = vec![b'%' as u16];
        f.extend_from_slice(spec);
        let mut a = InsertArgs { e: &mut *e, base, idx: n - 1 };
        format(&f, FmtOpts::wide(), &mut a)
    };
    let mut text = expand(&tpl, ignore, flags & FORMAT_MESSAGE_MAX_WIDTH_MASK, &mut insert);
    text.push(0);
    let len = text.len() - 1;
    if flags & FORMAT_MESSAGE_ALLOCATE_BUFFER != 0 {
        let units = (size as usize).max(text.len());
        let p = kernel::heap_alloc(e, (units * 2) as u32, true);
        if p == 0 {
            c.set_last_error(e, ERROR_NOT_ENOUGH_MEMORY);
            return ApiResult::Ret(0);
        }
        write_units(e, p, &text);
        mem::w32(e, buf, p);
        return ApiResult::Ret(len as u32);
    }
    if text.len() > size as usize {
        c.set_last_error(e, ERROR_INSUFFICIENT_BUFFER);
        return ApiResult::Ret(0);
    }
    write_units(e, buf, &text);
    ApiResult::Ret(len as u32)
}

pub fn register(t: &mut ApiTable) {
    def(t, "FormatMessageW", format_message_w);
}

#[cfg(test)]
mod tests {
    use super::*;
    fn w(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }
    fn run(tpl: &str, ignore: bool, width: u32) -> String {
        let mut ins = |n: usize, spec: &[u16]| w(&format!("<{n}:{}>", String::from_utf16_lossy(spec)));
        String::from_utf16_lossy(&expand(&w(tpl), ignore, width, &mut ins))
    }

    #[test]
    fn inserts_and_escapes() {
        assert_eq!(run("File %1 not found%n", false, 0), "File <1:s> not found\r\n");
        assert_eq!(run("%2!08lx! and %12%0trailing", false, 0), "<2:08lx> and <12:s>");
        assert_eq!(run("100%% %. %! x%ty", false, 0), "100% . ! x\ty");
        assert_eq!(run("keep %1 and %2!d!", true, 0), "keep %1 and %2!d!");
        assert_eq!(run("a\r\nb%nc", false, FORMAT_MESSAGE_MAX_WIDTH_MASK), "a b\r\nc");
    }

    #[test]
    fn message_tables() {
        assert_eq!(String::from_utf16_lossy(&system_message(2).unwrap()), "The system cannot find the file specified.\r\n");
        assert!(system_message(9999).is_none());
        // One block, ids 5..6: an ANSI entry then a Unicode entry.
        let mut d = vec![];
        d.extend(1u32.to_le_bytes());
        d.extend(5u32.to_le_bytes());
        d.extend(6u32.to_le_bytes());
        d.extend(16u32.to_le_bytes());
        d.extend(8u16.to_le_bytes());
        d.extend(0u16.to_le_bytes());
        d.extend(b"hi\0\0");
        let uni: Vec<u8> = w("ok\0").iter().flat_map(|u| u.to_le_bytes()).collect();
        d.extend(((4 + uni.len()) as u16).to_le_bytes());
        d.extend(1u16.to_le_bytes());
        d.extend(uni);
        assert_eq!(find_in_message_table(&d, 5).unwrap(), w("hi"));
        assert_eq!(find_in_message_table(&d, 6).unwrap(), w("ok"));
        assert!(find_in_message_table(&d, 7).is_none());
    }
}
