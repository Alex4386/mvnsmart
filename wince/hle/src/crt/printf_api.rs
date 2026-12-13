//! printf-family entry points. CE's swprintf/vswprintf are the old MS forms without a count argument.
//! Vararg functions read their own arguments with `ApiCall::arg` (which continues onto the stack); va_list functions
//! get a pointer to consecutive 32-bit words in guest memory.

use super::printf::{format, FmtArgs, FmtOpts};
use super::strings::read_str;
use super::util::{astr_bytes, def, wstr_units};
use crate::api::{ApiCall, ApiResult, ApiTable};
use crate::emu::Emu;
use crate::mem;
use crate::platform::LogLevel;

/// Where the arguments of a formatting call come from.
#[derive(Clone, Copy)]
pub enum ArgSrc {
    /// Argument word index of the first variadic argument.
    Call(usize),
    /// A va_list: guest pointer to the first argument word.
    VaList(u32),
}

struct EmuArgs<'a> {
    e: &'a mut Emu,
    c: &'a ApiCall,
    src: ArgSrc,
}

impl FmtArgs for EmuArgs<'_> {
    fn next(&mut self) -> u32 {
        match &mut self.src {
            ArgSrc::Call(i) => {
                let v = self.c.arg(self.e, *i);
                *i += 1;
                v
            }
            ArgSrc::VaList(p) => {
                let v = mem::r32(self.e, *p);
                *p = p.wrapping_add(4);
                v
            }
        }
    }
    fn astr(&mut self, addr: u32, max: Option<usize>) -> Vec<u8> {
        astr_bytes(self.e, addr, max)
    }
    fn wstr(&mut self, addr: u32, max: Option<usize>) -> Vec<u16> {
        wstr_units(self.e, addr, max)
    }
    fn store(&mut self, addr: u32, value: u32, size: u32) {
        if size == 2 {
            mem::w16(self.e, addr, value);
        } else {
            mem::w32(self.e, addr, value);
        }
    }
}

/// Formats with the format string at `fmt` (wide if `opts.wide`). Output units are bytes for narrow output.
pub fn format_guest(e: &mut Emu, c: &ApiCall, fmt: u32, src: ArgSrc, opts: FmtOpts) -> Vec<u16> {
    let f = if opts.wide { read_str::<true>(e, fmt, None) } else { read_str::<false>(e, fmt, None) };
    let mut a = EmuArgs { e, c, src };
    format(&f, opts, &mut a)
}

/// Writes `out` plus a NUL at `buf` (unbounded).
fn write_out(e: &mut Emu, buf: u32, out: &[u16], wide: bool) -> ApiResult {
    let mut v = out.to_vec();
    v.push(0);
    if wide {
        super::util::write_units(e, buf, &v);
    } else {
        let b: Vec<u8> = v.iter().map(|&u| u as u8).collect();
        mem::write(e, buf, &b);
    }
    ApiResult::Ret(out.len() as u32)
}

/// _snprintf/_vsnwprintf rules for a `count`-unit buffer: fits -> NUL-terminated, length returned; exactly `count`
/// -> no NUL, length returned; longer -> `count` units written, -1 returned.
pub fn bounded_len(len: usize, count: usize) -> (usize, bool, i32) {
    match len.cmp(&count) {
        std::cmp::Ordering::Less => (len, true, len as i32),
        std::cmp::Ordering::Equal => (len, false, len as i32),
        std::cmp::Ordering::Greater => (count, false, -1),
    }
}

fn write_bounded(e: &mut Emu, buf: u32, out: &[u16], count: usize, wide: bool) -> ApiResult {
    let (n, nul, ret) = bounded_len(out.len(), count);
    let mut v = out[..n].to_vec();
    if nul {
        v.push(0);
    }
    if wide {
        super::util::write_units(e, buf, &v);
    } else {
        let b: Vec<u8> = v.iter().map(|&u| u as u8).collect();
        mem::write(e, buf, &b);
    }
    ApiResult::Ret(ret as u32)
}

fn opts(wide: bool) -> FmtOpts {
    if wide { FmtOpts::wide() } else { FmtOpts::narrow() }
}

/// sprintf/swprintf(buf, fmt, ...)
fn p_sprintf<const W: bool>(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let out = format_guest(e, c, c.regs[1], ArgSrc::Call(2), opts(W));
    write_out(e, c.regs[0], &out, W)
}

/// vsprintf/vswprintf(buf, fmt, va)
fn p_vsprintf<const W: bool>(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let out = format_guest(e, c, c.regs[1], ArgSrc::VaList(c.regs[2]), opts(W));
    write_out(e, c.regs[0], &out, W)
}

/// _snprintf/_snwprintf(buf, count, fmt, ...)
fn p_snprintf<const W: bool>(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let out = format_guest(e, c, c.regs[2], ArgSrc::Call(3), opts(W));
    write_bounded(e, c.regs[0], &out, c.regs[1] as usize, W)
}

/// _vsnprintf/_vsnwprintf(buf, count, fmt, va)
fn p_vsnprintf<const W: bool>(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let out = format_guest(e, c, c.regs[2], ArgSrc::VaList(c.regs[3]), opts(W));
    write_bounded(e, c.regs[0], &out, c.regs[1] as usize, W)
}

fn wsp_opts() -> FmtOpts {
    FmtOpts { wide: true, wsprintf: true, codepage: 0 }
}

/// wsprintfW(buf, fmt, ...): no floating point; at most 1024 characters.
fn p_wsprintf(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let out = format_guest(e, c, c.regs[1], ArgSrc::Call(2), wsp_opts());
    write_out(e, c.regs[0], &out, true)
}

fn p_wvsprintf(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let out = format_guest(e, c, c.regs[1], ArgSrc::VaList(c.regs[2]), wsp_opts());
    write_out(e, c.regs[0], &out, true)
}

/// Text of formatted output for the log (narrow output is decoded from the ANSI codepage).
pub fn out_text(out: &[u16], wide: bool) -> String {
    if wide {
        String::from_utf16_lossy(out)
    } else {
        let b: Vec<u8> = out.iter().map(|&u| u as u8).collect();
        super::codepage::decode(&b, 0)
    }
}

/// printf/wprintf: stdout goes to the log.
fn p_printf<const W: bool>(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let out = format_guest(e, c, c.regs[0], ArgSrc::Call(1), opts(W));
    let text = out_text(&out, W);
    e.log(LogLevel::Info, "stdout", text.trim_end_matches(['\r', '\n']));
    ApiResult::Ret(out.len() as u32)
}

pub fn register(t: &mut ApiTable) {
    def(t, "sprintf", p_sprintf::<false>);
    def(t, "swprintf", p_sprintf::<true>);
    def(t, "vsprintf", p_vsprintf::<false>);
    def(t, "vswprintf", p_vsprintf::<true>);
    def(t, "_snprintf", p_snprintf::<false>);
    def(t, "_snwprintf", p_snprintf::<true>);
    def(t, "_vsnprintf", p_vsnprintf::<false>);
    def(t, "_vsnwprintf", p_vsnprintf::<true>);
    def(t, "wsprintfW", p_wsprintf);
    def(t, "wvsprintfW", p_wvsprintf);
    def(t, "printf", p_printf::<false>);
    def(t, "wprintf", p_printf::<true>);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_rules() {
        assert_eq!(bounded_len(3, 10), (3, true, 3));
        assert_eq!(bounded_len(10, 10), (10, false, 10));
        assert_eq!(bounded_len(11, 10), (10, false, -1));
        assert_eq!(bounded_len(0, 0), (0, false, 0));
    }
}
