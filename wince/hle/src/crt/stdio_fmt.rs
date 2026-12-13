//! Formatted and character stream I/O on top of `stdio`: fprintf, fwprintf, fputs, fgets, fputc, fgetc.
//! Wide output to a text-mode (or standard) stream is converted to the ANSI codepage, as the MS CRT does; binary
//! streams receive raw UTF-16LE.

use super::constants::*;
use super::printf::FmtOpts;
use super::printf_api::{format_guest, ArgSrc};
use super::stdio::{stream_read, stream_write, Backing};
use super::util::{astr_bytes, def};
use crate::api::{ApiCall, ApiResult, ApiTable};
use crate::emu::Emu;
use crate::mem;

fn is_text(e: &Emu, id: u32) -> bool {
    e.crt.files.get(&id).is_some_and(|f| f.text || matches!(f.backing, Backing::Std(_)))
}

/// fprintf(stream, fmt, ...): returns the characters written or -1.
fn f_fprintf(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let id = c.regs[0];
    if !e.crt.files.contains_key(&id) {
        return ApiResult::Ret(-1i32 as u32);
    }
    let out = format_guest(e, c, c.regs[1], ArgSrc::Call(2), FmtOpts::narrow());
    let bytes: Vec<u8> = out.iter().map(|&u| u as u8).collect();
    ApiResult::Ret(if stream_write(e, id, &bytes) { out.len() as u32 } else { -1i32 as u32 })
}

/// fwprintf(stream, fmt, ...)
fn f_fwprintf(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let id = c.regs[0];
    if !e.crt.files.contains_key(&id) {
        return ApiResult::Ret(-1i32 as u32);
    }
    let out = format_guest(e, c, c.regs[1], ArgSrc::Call(2), FmtOpts::wide());
    let bytes = if is_text(e, id) {
        super::codepage::encode_utf16(&out, CP_ACP, b'?').0
    } else {
        out.iter().flat_map(|u| u.to_le_bytes()).collect()
    };
    ApiResult::Ret(if stream_write(e, id, &bytes) { out.len() as u32 } else { -1i32 as u32 })
}

/// fputs(str, stream): non-negative on success, EOF on failure.
fn f_fputs(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let s = astr_bytes(e, c.regs[0], None);
    ApiResult::Ret(if stream_write(e, c.regs[1], &s) { 0 } else { EOF as u32 })
}

/// fputc(ch, stream): the character, or EOF.
fn f_fputc(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let ch = c.regs[0] as u8;
    ApiResult::Ret(if stream_write(e, c.regs[1], &[ch]) { ch as u32 } else { EOF as u32 })
}

fn f_fgetc(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let d = stream_read(e, c.regs[0], 1);
    ApiResult::Ret(d.first().map_or(EOF as u32, |&b| b as u32))
}

/// fgets(buf, n, stream): reads up to n-1 bytes, stopping after '\n'; NULL at end of file with nothing read.
fn f_fgets(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (buf, n, id) = (c.regs[0], c.regs[1] as i32, c.regs[2]);
    if n <= 0 || !e.crt.files.contains_key(&id) {
        return ApiResult::Ret(0);
    }
    let mut line = Vec::new();
    while line.len() + 1 < n as usize {
        let d = stream_read(e, id, 1);
        let Some(&b) = d.first() else { break };
        line.push(b);
        if b == b'\n' {
            break;
        }
    }
    if line.is_empty() && n > 1 {
        return ApiResult::Ret(0);
    }
    line.push(0);
    mem::write(e, buf, &line);
    ApiResult::Ret(buf)
}

pub fn register(t: &mut ApiTable) {
    def(t, "fprintf", f_fprintf);
    def(t, "fwprintf", f_fwprintf);
    def(t, "fputs", f_fputs);
    def(t, "fputc", f_fputc);
    def(t, "fgetc", f_fgetc);
    def(t, "fgets", f_fgets);
}
