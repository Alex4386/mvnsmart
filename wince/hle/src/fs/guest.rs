//! Helpers shared by the API glue: guest strings, FILETIMEs, CE struct encodings, handle classification.

use super::constants::*;
use super::{FileHandle, SerialHandle, VfsFile, VfsStat};
use crate::api::{ApiCall, ApiResult};
use crate::emu::Emu;
use crate::{kernel, mem};

/// FILETIME (100 ns since 1601, UTC) from ms since the Unix epoch.
pub fn ms_to_filetime(ms: f64) -> u64 {
    let v = (ms + FILETIME_UNIX_EPOCH_MS) * 10_000.0;
    if v.is_finite() && v > 0.0 { v as u64 } else { 0 }
}

pub fn filetime_to_ms(ft: u64) -> f64 {
    ft as f64 / 10_000.0 - FILETIME_UNIX_EPOCH_MS
}

/// Stable 32-bit id of a path (file index / dwOID): FNV-1a over the lower-case path.
pub fn path_id(path: &str) -> u32 {
    let mut h: u32 = 0x811C_9DC5;
    for b in path.to_lowercase().bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

fn put32(v: &mut [u8], off: usize, x: u32) {
    v[off..off + 4].copy_from_slice(&x.to_le_bytes());
}

fn put64(v: &mut [u8], off: usize, x: u64) {
    v[off..off + 8].copy_from_slice(&x.to_le_bytes());
}

/// CE WIN32_FIND_DATAW: dwFileAttributes, ftCreationTime, ftLastAccessTime, ftLastWriteTime, nFileSizeHigh,
/// nFileSizeLow, dwOID, cFileName[MAX_PATH].
pub fn find_data_bytes(name: &str, st: &VfsStat, oid: u32) -> Vec<u8> {
    let mut v = vec![0u8; FIND_DATA_SIZE];
    put32(&mut v, 0, st.attributes);
    put64(&mut v, 4, ms_to_filetime(st.ctime_ms));
    put64(&mut v, 12, ms_to_filetime(st.atime_ms));
    put64(&mut v, 20, ms_to_filetime(st.mtime_ms));
    put32(&mut v, 28, (st.size >> 32) as u32);
    put32(&mut v, 32, st.size as u32);
    put32(&mut v, 36, oid);
    for (i, u) in name.encode_utf16().take(MAX_PATH - 1).enumerate() {
        v[FIND_DATA_NAME_OFFSET + 2 * i..FIND_DATA_NAME_OFFSET + 2 * i + 2].copy_from_slice(&u.to_le_bytes());
    }
    v
}

/// CE BY_HANDLE_FILE_INFORMATION: dwFileAttributes, 3 FILETIMEs, dwVolumeSerialNumber, nFileSizeHigh,
/// nFileSizeLow, nNumberOfLinks, nFileIndexHigh, nFileIndexLow, dwOID.
pub fn by_handle_info_bytes(st: &VfsStat, index: u32) -> Vec<u8> {
    let mut v = vec![0u8; BY_HANDLE_INFO_SIZE];
    put32(&mut v, 0, st.attributes);
    put64(&mut v, 4, ms_to_filetime(st.ctime_ms));
    put64(&mut v, 12, ms_to_filetime(st.atime_ms));
    put64(&mut v, 20, ms_to_filetime(st.mtime_ms));
    put32(&mut v, 28, VOLUME_SERIAL);
    put32(&mut v, 32, (st.size >> 32) as u32);
    put32(&mut v, 36, st.size as u32);
    put32(&mut v, 40, 1);
    put32(&mut v, 44, 0);
    put32(&mut v, 48, index);
    put32(&mut v, 52, index);
    v
}

/// Reads a path argument; None for a NULL pointer.
pub fn read_path(emu: &mut Emu, ptr: u32) -> Option<String> {
    if ptr == 0 { None } else { Some(mem::wstr(emu, ptr, None)) }
}

/// Reads an optional string argument (NULL = "").
pub fn read_opt_str(emu: &mut Emu, ptr: u32) -> String {
    if ptr == 0 { String::new() } else { mem::wstr(emu, ptr, None) }
}

pub fn write_opt32(emu: &mut Emu, ptr: u32, v: u32) {
    if ptr != 0 {
        mem::w32(emu, ptr, v);
    }
}

/// Sets the thread's last error and returns `ret`.
pub fn fail(emu: &mut Emu, c: &ApiCall, err: u32, ret: u32) -> ApiResult {
    c.set_last_error(emu, err);
    ApiResult::Ret(ret)
}

/// What a file-API handle refers to.
pub enum Target {
    File { file: VfsFile, pos: u64, read: bool, write: bool, path: String },
    Serial(u32),
    Invalid,
}

pub fn classify(emu: &mut Emu, h: u32) -> Target {
    match kernel::handle_kind(emu, h) {
        Some("file") => match kernel::handle_get::<FileHandle>(emu, h) {
            Some(f) => Target::File { file: f.file, pos: f.pos, read: f.read, write: f.write, path: f.path.clone() },
            None => Target::Invalid,
        },
        Some("serial") => match kernel::handle_get::<SerialHandle>(emu, h) {
            Some(s) => Target::Serial(s.port),
            None => Target::Invalid,
        },
        _ => Target::Invalid,
    }
}

pub fn set_pos(emu: &mut Emu, h: u32, pos: u64) {
    if let Some(f) = kernel::handle_get::<FileHandle>(emu, h) {
        f.pos = pos;
    }
}
