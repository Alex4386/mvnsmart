//! stdio streams. A FILE* is a zeroed 32-byte guest heap block (sizeof(FILE)) used only as an identity; the stream
//! state lives in `CrtState::files`. Streams are binary unless the mode has 't' (then CRLF <-> LF and Ctrl-Z ends
//! input). stdin/stdout/stderr (`_getstdfilex(0..=2)`) are pseudo streams: output goes to the log, input is empty.
//! Unbuffered: every fwrite goes straight to the VFS, so fflush has nothing to do.

use super::constants::*;
use super::util::def;
use crate::api::{ApiCall, ApiResult, ApiTable};
use crate::emu::Emu;
use crate::fs::{self, FileHandle, VfsFile};
use crate::platform::LogLevel;
use crate::{kernel, mem};

pub enum Backing {
    Std(u32),
    /// `handle` is set when the file was created through CreateFileW (closing the handle closes the file).
    Vfs { file: VfsFile, handle: Option<u32> },
}

pub struct CrtFile {
    pub backing: Backing,
    pub pos: u64,
    pub read: bool,
    pub write: bool,
    pub append: bool,
    pub text: bool,
    pub eof: bool,
    pub err: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Mode {
    pub read: bool,
    pub write: bool,
    pub append: bool,
    pub create: bool,
    pub truncate: bool,
    pub text: bool,
}

/// Parses an fopen mode ("r", "wb", "a+t", ...). None if it does not start with r, w or a.
pub fn parse_mode(m: &str) -> Option<Mode> {
    let mut it = m.chars();
    let mut md = match it.next()? {
        'r' => Mode { read: true, ..Default::default() },
        'w' => Mode { write: true, create: true, truncate: true, ..Default::default() },
        'a' => Mode { write: true, create: true, append: true, ..Default::default() },
        _ => return None,
    };
    for ch in it {
        match ch {
            '+' => {
                md.read = true;
                md.write = true;
            }
            't' => md.text = true,
            'b' => md.text = false,
            _ => {}
        }
    }
    Some(md)
}

/// CRLF -> LF; Ctrl-Z ends the data. Returns (translated, raw bytes consumed, hit Ctrl-Z). A trailing lone CR is
/// kept back (not consumed) unless `at_eof`, so the caller can re-read it with the next chunk.
pub fn text_in(raw: &[u8], at_eof: bool) -> (Vec<u8>, usize, bool) {
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        match raw[i] {
            0x1A => return (out, i, true),
            b'\r' if i + 1 == raw.len() && !at_eof => return (out, i, false),
            b'\r' if raw.get(i + 1) == Some(&b'\n') => {
                out.push(b'\n');
                i += 2;
                continue;
            }
            b => out.push(b),
        }
        i += 1;
    }
    (out, i, false)
}

/// LF -> CRLF.
pub fn text_out(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + data.len() / 16);
    for &b in data {
        if b == b'\n' {
            out.push(b'\r');
        }
        out.push(b);
    }
    out
}

/// Creates or opens a file for writing through the registered CreateFileW (fs::open_file cannot create files).
fn create_file(e: &mut Emu, tid: u32, path: &str, truncate: bool) -> Option<(u32, VfsFile)> {
    let api = e.api.get(super::util::DLL, "CreateFileW")?;
    let units: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    let path_bytes = (units.len() as u32 * 2 + 3) & !3;
    let scratch = kernel::heap_alloc(e, path_bytes + 12, true);
    if scratch == 0 {
        return None;
    }
    super::util::write_units(e, scratch, &units);
    let stack = scratch + path_bytes;
    let disp = if truncate { CREATE_ALWAYS } else { OPEN_ALWAYS };
    mem::w32(e, stack, disp);
    mem::w32(e, stack + 4, FILE_ATTRIBUTE_NORMAL);
    mem::w32(e, stack + 8, 0);
    let mut call = ApiCall {
        dll: api.dll,
        name: api.name,
        tid,
        retry: 0,
        timed_out: false,
        sp: stack,
        regs: [scratch, GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, 0],
    };
    let r = (api.func)(e, &mut call);
    kernel::heap_free(e, scratch);
    let h = match r {
        ApiResult::Ret(h) if h != 0 && h != INVALID_HANDLE_VALUE => h,
        _ => return None,
    };
    match kernel::handle_get::<FileHandle>(e, h).map(|fh| fh.file) {
        Some(f) => Some((h, f)),
        None => {
            kernel::handle_close(e, h);
            None
        }
    }
}

fn open_stream(e: &mut Emu, c: &ApiCall, path: &str, mode: &str) -> u32 {
    let Some(md) = parse_mode(mode) else {
        c.set_last_error(e, ERROR_INVALID_PARAMETER);
        return 0;
    };
    let backing = if !md.create {
        match fs::open_file(e, path, md.write) {
            Some(f) => Backing::Vfs { file: f, handle: None },
            None => {
                c.set_last_error(e, ERROR_FILE_NOT_FOUND);
                return 0;
            }
        }
    } else {
        let existing = if md.truncate { None } else { fs::open_file(e, path, true) };
        match existing {
            Some(f) => Backing::Vfs { file: f, handle: None },
            None => match create_file(e, c.tid, path, md.truncate) {
                Some((h, f)) => Backing::Vfs { file: f, handle: Some(h) },
                None => {
                    c.set_last_error(e, ERROR_ACCESS_DENIED);
                    return 0;
                }
            },
        }
    };
    let id = kernel::heap_alloc(e, FILE_STRUCT_SIZE, true);
    if id == 0 {
        close_backing(e, &backing);
        return 0;
    }
    let f = CrtFile { backing, pos: 0, read: md.read, write: md.write, append: md.append, text: md.text, eof: false, err: false };
    e.crt.files.insert(id, f);
    id
}

fn close_backing(e: &mut Emu, b: &Backing) {
    match *b {
        Backing::Vfs { handle: Some(h), .. } => {
            kernel::handle_close(e, h);
        }
        Backing::Vfs { file, handle: None } => fs::file_close(e, file),
        Backing::Std(_) => {}
    }
}

fn s_fopen(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let path = super::codepage::decode(&super::util::astr_bytes(e, c.regs[0], None), CP_ACP);
    let mode = super::codepage::decode(&super::util::astr_bytes(e, c.regs[1], None), CP_ACP);
    ApiResult::Ret(open_stream(e, c, &path, &mode))
}

fn s_wfopen(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let path = String::from_utf16_lossy(&super::util::wstr_units(e, c.regs[0], None));
    let mode = String::from_utf16_lossy(&super::util::wstr_units(e, c.regs[1], None));
    ApiResult::Ret(open_stream(e, c, &path, &mode))
}

fn s_fclose(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let id = c.regs[0];
    let Some(f) = e.crt.files.remove(&id) else { return ApiResult::Ret(EOF as u32) };
    if matches!(f.backing, Backing::Std(_)) {
        // The standard streams stay usable.
        e.crt.files.insert(id, f);
        return ApiResult::Ret(0);
    }
    close_backing(e, &f.backing);
    kernel::heap_free(e, id);
    ApiResult::Ret(0)
}

/// Reads up to `n` bytes of stream data (after text translation). Returns the bytes; sets eof/err.
pub fn stream_read(e: &mut Emu, id: u32, n: usize) -> Vec<u8> {
    let Some(f) = e.crt.files.get(&id) else { return Vec::new() };
    let (file, mut pos, text) = match f.backing {
        Backing::Vfs { file, .. } if f.read => (file, f.pos, f.text),
        _ => {
            let f = e.crt.files.get_mut(&id).unwrap();
            if matches!(f.backing, Backing::Std(_)) {
                f.eof = true;
            } else {
                f.err = true;
            }
            return Vec::new();
        }
    };
    let mut out = Vec::with_capacity(n);
    let mut eof = false;
    while out.len() < n {
        let want = if text { (n - out.len()).max(2) } else { n - out.len() };
        let mut raw = vec![0u8; want];
        let got = fs::file_read(e, file, pos, &mut raw);
        raw.truncate(got);
        if !text {
            out.extend_from_slice(&raw);
            pos += got as u64;
            if got < want {
                eof = true;
                break;
            }
            continue;
        }
        let at_eof = got < want;
        let (t, used, ctrl_z) = text_in(&raw, at_eof);
        let room = n - out.len();
        if t.len() > room {
            // Only possible by one byte at most per chunk boundary; re-read the rest next time.
            let (keep, _) = t.split_at(room);
            out.extend_from_slice(keep);
            let raw_used = raw_len_for(&raw, room);
            pos += raw_used as u64;
            break;
        }
        out.extend_from_slice(&t);
        pos += used as u64;
        if ctrl_z || (at_eof && used == got) || got == 0 {
            eof = true;
            break;
        }
    }
    let f = e.crt.files.get_mut(&id).unwrap();
    f.pos = pos;
    f.eof |= eof;
    out
}

/// Raw bytes that produce the first `n` translated bytes.
fn raw_len_for(raw: &[u8], n: usize) -> usize {
    let (mut i, mut k) = (0, 0);
    while k < n && i < raw.len() {
        i += if raw[i] == b'\r' && raw.get(i + 1) == Some(&b'\n') { 2 } else { 1 };
        k += 1;
    }
    i
}

/// Writes raw stream bytes (text translation applied here). Returns false on a short write.
pub fn stream_write(e: &mut Emu, id: u32, data: &[u8]) -> bool {
    let Some(f) = e.crt.files.get(&id) else { return false };
    match f.backing {
        Backing::Std(n) => {
            let text = super::codepage::decode(data, CP_ACP);
            let level = if n == 2 { LogLevel::Warn } else { LogLevel::Info };
            let src = if n == 2 { "stderr" } else { "stdout" };
            e.log(level, src, text.trim_end_matches(['\r', '\n']));
            true
        }
        Backing::Vfs { file, .. } => {
            if !f.write {
                e.crt.files.get_mut(&id).unwrap().err = true;
                return false;
            }
            let bytes = if f.text { text_out(data) } else { data.to_vec() };
            let pos = if f.append { fs::file_size(e, file) } else { f.pos };
            let n = fs::file_write(e, file, pos, &bytes);
            let f = e.crt.files.get_mut(&id).unwrap();
            f.pos = pos + n as u64;
            if n < bytes.len() {
                f.err = true;
                return false;
            }
            true
        }
    }
}

fn s_fread(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (buf, size, count, id) = (c.regs[0], c.regs[1], c.regs[2], c.regs[3]);
    let Some(total) = size.checked_mul(count).filter(|&t| t > 0) else { return ApiResult::Ret(0) };
    let data = stream_read(e, id, total as usize);
    mem::write(e, buf, &data);
    ApiResult::Ret(data.len() as u32 / size)
}

fn s_fwrite(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (buf, size, count, id) = (c.regs[0], c.regs[1], c.regs[2], c.regs[3]);
    let Some(total) = size.checked_mul(count).filter(|&t| t > 0) else { return ApiResult::Ret(0) };
    let data = mem::read(e, buf, total as usize);
    ApiResult::Ret(if stream_write(e, id, &data) { count } else { 0 })
}

/// fseek(stream, offset, origin): 0 on success, -1 on a bad origin or a negative position. Clears EOF.
fn s_fseek(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (id, off, origin) = (c.regs[0], c.regs[1] as i32 as i64, c.regs[2]);
    let Some(f) = e.crt.files.get(&id) else { return ApiResult::Ret(-1i32 as u32) };
    let base = match (origin, &f.backing) {
        (_, Backing::Std(_)) => return ApiResult::Ret(0),
        (SEEK_SET, _) => 0,
        (SEEK_CUR, _) => f.pos as i64,
        (SEEK_END, Backing::Vfs { file, .. }) => {
            let file = *file;
            fs::file_size(e, file) as i64
        }
        _ => return ApiResult::Ret(-1i32 as u32),
    };
    let np = base + off;
    if np < 0 {
        return ApiResult::Ret(-1i32 as u32);
    }
    let f = e.crt.files.get_mut(&id).unwrap();
    f.pos = np as u64;
    f.eof = false;
    ApiResult::Ret(0)
}

fn s_ftell(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    match e.crt.files.get(&c.regs[0]) {
        Some(f) if f.pos <= i32::MAX as u64 => ApiResult::Ret(f.pos as u32),
        _ => ApiResult::Ret(-1i32 as u32),
    }
}

fn s_fflush(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let id = c.regs[0];
    ApiResult::Ret(if id == 0 || e.crt.files.contains_key(&id) { 0 } else { EOF as u32 })
}

fn s_feof(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    ApiResult::bool(e.crt.files.get(&c.regs[0]).is_some_and(|f| f.eof))
}

fn s_ferror(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    ApiResult::bool(e.crt.files.get(&c.regs[0]).is_some_and(|f| f.err))
}

/// _getstdfilex(n): the FILE* of stdin (0), stdout (1) or stderr (2).
fn s_getstdfilex(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let n = c.regs[0];
    if n > 2 {
        return ApiResult::Ret(0);
    }
    if e.crt.std_files[n as usize] == 0 {
        let id = kernel::heap_alloc(e, FILE_STRUCT_SIZE, true);
        if id == 0 {
            return ApiResult::Ret(0);
        }
        let f = CrtFile { backing: Backing::Std(n), pos: 0, read: n == 0, write: n != 0, append: false, text: true, eof: false, err: false };
        e.crt.files.insert(id, f);
        e.crt.std_files[n as usize] = id;
    }
    ApiResult::Ret(e.crt.std_files[n as usize])
}

pub fn register(t: &mut ApiTable) {
    def(t, "fopen", s_fopen);
    def(t, "_wfopen", s_wfopen);
    def(t, "fclose", s_fclose);
    def(t, "fread", s_fread);
    def(t, "fwrite", s_fwrite);
    def(t, "fseek", s_fseek);
    def(t, "ftell", s_ftell);
    def(t, "fflush", s_fflush);
    def(t, "feof", s_feof);
    def(t, "ferror", s_ferror);
    def(t, "_getstdfilex", s_getstdfilex);
    super::stdio_fmt::register(t);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes() {
        assert_eq!(parse_mode("r"), Some(Mode { read: true, ..Default::default() }));
        assert_eq!(parse_mode("wb"), Some(Mode { write: true, create: true, truncate: true, ..Default::default() }));
        let m = parse_mode("a+t").unwrap();
        assert!(m.read && m.write && m.append && m.text && !m.truncate);
        assert_eq!(parse_mode("x"), None);
        assert_eq!(parse_mode(""), None);
    }

    #[test]
    fn text_translation() {
        assert_eq!(text_in(b"a\r\nb\rc", true), (b"a\nb\rc".to_vec(), 6, false));
        assert_eq!(text_in(b"ab\r", false), (b"ab".to_vec(), 2, false));
        assert_eq!(text_in(b"ab\x1Acd", true), (b"ab".to_vec(), 2, true));
        assert_eq!(text_out(b"x\ny\n"), b"x\r\ny\r\n".to_vec());
        assert_eq!(raw_len_for(b"a\r\nb", 2), 3);
    }
}
