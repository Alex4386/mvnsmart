//! Handle-based file APIs: CreateFileW, ReadFile, WriteFile, SetFilePointer, GetFileSize, SetEndOfFile,
//! FlushFileBuffers, GetFileTime, SetFileTime, GetFileInformationByHandle.

use super::constants::*;
use super::guest::{self, classify, fail, set_pos, write_opt32, Target};
use super::{comm_api, path, stream_dev, FileHandle};
use crate::api::{ApiCall, ApiResult, ApiTable};
use crate::emu::Emu;
use crate::{kernel, mem};

const DLL: &str = "coredll.dll";
/// Largest host buffer used per ReadFile/WriteFile chunk.
const IO_CHUNK: usize = 1024 * 1024;

pub fn register(t: &mut ApiTable) {
    t.def(DLL, "CreateFileW", create_file_w);
    t.def(DLL, "ReadFile", read_file);
    t.def(DLL, "WriteFile", write_file);
    t.def(DLL, "SetFilePointer", set_file_pointer);
    t.def(DLL, "GetFileSize", get_file_size);
    t.def(DLL, "SetEndOfFile", set_end_of_file);
    t.def(DLL, "FlushFileBuffers", flush_file_buffers);
    t.def(DLL, "GetFileTime", get_file_time);
    t.def(DLL, "SetFileTime", set_file_time);
    t.def(DLL, "GetFileInformationByHandle", get_file_information_by_handle);
}

/// CreateFileW(lpFileName, dwDesiredAccess, dwShareMode, lpSecurityAttributes, dwCreationDisposition,
/// dwFlagsAndAttributes, hTemplateFile)
fn create_file_w(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let name_ptr = c.arg(emu, 0);
    let access = c.arg(emu, 1);
    let share = c.arg(emu, 2);
    let disposition = c.arg(emu, 4);
    let flags = c.arg(emu, 5);
    let Some(raw) = guest::read_path(emu, name_ptr) else {
        return fail(emu, c, ERROR_INVALID_PARAMETER, INVALID_HANDLE_VALUE);
    };
    // A stream driver registered under this name (RegisterDevice) comes first.
    if path::is_device_name(&raw)
        && let Some(r) = stream_dev::open(emu, c, &raw, access, share)
    {
        return r;
    }
    let gps_device = || path::device_name(&raw).filter(|d| emu.cfg.gps.stream_for(d).is_some());
    if let Some(port) = path::com_port_name(&raw).or_else(gps_device) {
        return comm_api::open_port(emu, c, &port);
    }
    if path::is_device_name(&raw) {
        return fail(emu, c, ERROR_FILE_NOT_FOUND, INVALID_HANDLE_VALUE);
    }
    if raw.is_empty() {
        return fail(emu, c, ERROR_PATH_NOT_FOUND, INVALID_HANDLE_VALUE);
    }
    let comps = path::components(&raw);
    let write = access & GENERIC_WRITE != 0;
    match emu.fs.vfs.create(emu.plat.as_mut(), &comps, disposition, write, flags) {
        Ok(cr) => {
            let fh = FileHandle { file: cr.file, path: path::join(&comps), pos: 0, read: access & GENERIC_READ != 0, write };
            let h = kernel::handle_alloc(emu, Box::new(fh));
            let reopened = cr.existed && matches!(disposition, CREATE_ALWAYS | OPEN_ALWAYS);
            c.set_last_error(emu, if reopened { ERROR_ALREADY_EXISTS } else { ERROR_SUCCESS });
            ApiResult::Ret(h)
        }
        Err(e) => fail(emu, c, e, INVALID_HANDLE_VALUE),
    }
}

/// ReadFile(hFile, lpBuffer, nNumberOfBytesToRead, lpNumberOfBytesRead, lpOverlapped)
fn read_file(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let h = c.arg(emu, 0);
    let buf = c.arg(emu, 1);
    let n = c.arg(emu, 2);
    let pread = c.arg(emu, 3);
    if let Some(r) = stream_dev::transfer(emu, c, h, buf, n, pread, false) {
        return r;
    }
    match classify(emu, h) {
        Target::File { file, pos, read, .. } => {
            write_opt32(emu, pread, 0);
            if !read {
                return fail(emu, c, ERROR_ACCESS_DENIED, 0);
            }
            let mut done: usize = 0;
            let total = n as usize;
            let mut tmp = vec![0u8; total.min(IO_CHUNK)];
            while done < total {
                let want = (total - done).min(IO_CHUNK);
                let got = emu.fs.vfs.read(emu.plat.as_mut(), file, pos + done as u64, &mut tmp[..want]);
                mem::write(emu, buf.wrapping_add(done as u32), &tmp[..got]);
                done += got;
                if got < want {
                    break;
                }
            }
            set_pos(emu, h, pos + done as u64);
            write_opt32(emu, pread, done as u32);
            ApiResult::Ret(1)
        }
        Target::Serial(port) => comm_api::serial_read(emu, c, port, buf, n, pread),
        Target::Invalid => fail(emu, c, ERROR_INVALID_HANDLE, 0),
    }
}

/// WriteFile(hFile, lpBuffer, nNumberOfBytesToWrite, lpNumberOfBytesWritten, lpOverlapped)
fn write_file(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let h = c.arg(emu, 0);
    let buf = c.arg(emu, 1);
    let n = c.arg(emu, 2);
    let pwritten = c.arg(emu, 3);
    if let Some(r) = stream_dev::transfer(emu, c, h, buf, n, pwritten, true) {
        return r;
    }
    match classify(emu, h) {
        Target::File { file, pos, write, .. } => {
            write_opt32(emu, pwritten, 0);
            if !write {
                return fail(emu, c, ERROR_ACCESS_DENIED, 0);
            }
            let total = n as usize;
            let mut done: usize = 0;
            while done < total {
                let want = (total - done).min(IO_CHUNK);
                let data = mem::read(emu, buf.wrapping_add(done as u32), want);
                let put = emu.fs.vfs.write(emu.plat.as_mut(), file, pos + done as u64, &data);
                done += put;
                if put < want {
                    set_pos(emu, h, pos + done as u64);
                    write_opt32(emu, pwritten, done as u32);
                    return fail(emu, c, ERROR_DISK_FULL, 0);
                }
            }
            set_pos(emu, h, pos + done as u64);
            write_opt32(emu, pwritten, done as u32);
            ApiResult::Ret(1)
        }
        Target::Serial(_) => {
            // Outgoing serial data (e.g. GPS configuration sentences) is accepted and discarded.
            write_opt32(emu, pwritten, n);
            ApiResult::Ret(1)
        }
        Target::Invalid => fail(emu, c, ERROR_INVALID_HANDLE, 0),
    }
}

/// New file pointer for SetFilePointer, or a Win32 error. Without lpDistanceToMoveHigh (`has_high` false) the
/// result must fit in 32 bits, else the call fails with ERROR_INVALID_PARAMETER and the pointer is unchanged.
pub fn seek_target(pos: u64, size: u64, dist: i64, method: u32, has_high: bool) -> Result<u64, u32> {
    let base = match method {
        FILE_BEGIN => 0i128,
        FILE_CURRENT => pos as i128,
        FILE_END => size as i128,
        _ => return Err(ERROR_INVALID_PARAMETER),
    };
    let new = base + dist as i128;
    if new < 0 {
        return Err(ERROR_NEGATIVE_SEEK);
    }
    if !has_high && new > u32::MAX as i128 {
        return Err(ERROR_INVALID_PARAMETER);
    }
    Ok(new as u64)
}

/// SetFilePointer(hFile, lDistanceToMove, lpDistanceToMoveHigh, dwMoveMethod)
fn set_file_pointer(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let h = c.arg(emu, 0);
    let low = c.arg(emu, 1);
    let high_ptr = c.arg(emu, 2);
    let method = c.arg(emu, 3);
    match classify(emu, h) {
        Target::File { file, pos, .. } => {
            let dist = if high_ptr != 0 {
                (((mem::r32(emu, high_ptr) as u64) << 32) | low as u64) as i64
            } else {
                low as i32 as i64
            };
            let size = emu.fs.vfs.size(emu.plat.as_mut(), file);
            match seek_target(pos, size, dist, method, high_ptr != 0) {
                Ok(new) => {
                    set_pos(emu, h, new);
                    write_opt32(emu, high_ptr, (new >> 32) as u32);
                    c.set_last_error(emu, ERROR_SUCCESS);
                    ApiResult::Ret(new as u32)
                }
                Err(e) => fail(emu, c, e, INVALID_SET_FILE_POINTER),
            }
        }
        Target::Serial(_) => {
            c.set_last_error(emu, ERROR_SUCCESS);
            ApiResult::Ret(0)
        }
        Target::Invalid => fail(emu, c, ERROR_INVALID_HANDLE, INVALID_SET_FILE_POINTER),
    }
}

/// GetFileSize(hFile, lpFileSizeHigh)
fn get_file_size(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let h = c.arg(emu, 0);
    let high_ptr = c.arg(emu, 1);
    match classify(emu, h) {
        Target::File { file, .. } => {
            let size = emu.fs.vfs.size(emu.plat.as_mut(), file);
            write_opt32(emu, high_ptr, (size >> 32) as u32);
            c.set_last_error(emu, ERROR_SUCCESS);
            ApiResult::Ret(size as u32)
        }
        _ => fail(emu, c, ERROR_INVALID_HANDLE, INVALID_FILE_SIZE),
    }
}

/// SetEndOfFile(hFile)
fn set_end_of_file(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let h = c.arg(emu, 0);
    match classify(emu, h) {
        Target::File { write: false, .. } => fail(emu, c, ERROR_ACCESS_DENIED, 0),
        Target::File { file, pos, .. } => {
            if emu.fs.vfs.truncate(emu.plat.as_mut(), file, pos) {
                ApiResult::Ret(1)
            } else {
                // Growing past the free space of the volume is the only way a truncate on a writable handle fails.
                fail(emu, c, ERROR_DISK_FULL, 0)
            }
        }
        _ => fail(emu, c, ERROR_INVALID_HANDLE, 0),
    }
}

/// FlushFileBuffers(hFile)
fn flush_file_buffers(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let h = c.arg(emu, 0);
    match classify(emu, h) {
        Target::File { file, .. } => {
            emu.fs.vfs.flush(emu.plat.as_mut(), file);
            ApiResult::Ret(1)
        }
        Target::Serial(_) => ApiResult::Ret(1),
        Target::Invalid => fail(emu, c, ERROR_INVALID_HANDLE, 0),
    }
}

/// GetFileTime(hFile, lpCreationTime, lpLastAccessTime, lpLastWriteTime)
fn get_file_time(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let h = c.arg(emu, 0);
    let ptrs = [c.arg(emu, 1), c.arg(emu, 2), c.arg(emu, 3)];
    let Target::File { file, .. } = classify(emu, h) else { return fail(emu, c, ERROR_INVALID_HANDLE, 0) };
    let Some(st) = emu.fs.vfs.token_stat(emu.plat.as_mut(), file) else {
        return fail(emu, c, ERROR_INVALID_HANDLE, 0);
    };
    for (p, ms) in ptrs.into_iter().zip([st.ctime_ms, st.atime_ms, st.mtime_ms]) {
        if p != 0 {
            mem::w64(emu, p, guest::ms_to_filetime(ms));
        }
    }
    ApiResult::Ret(1)
}

/// SetFileTime(hFile, lpCreationTime, lpLastAccessTime, lpLastWriteTime)
fn set_file_time(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let h = c.arg(emu, 0);
    let ptrs = [c.arg(emu, 1), c.arg(emu, 2), c.arg(emu, 3)];
    match classify(emu, h) {
        Target::File { write: false, .. } => fail(emu, c, ERROR_ACCESS_DENIED, 0),
        Target::File { file, .. } => {
            let mut t = [None; 3];
            for (slot, p) in t.iter_mut().zip(ptrs) {
                if p != 0 {
                    *slot = Some(guest::filetime_to_ms(mem::r64(emu, p)));
                }
            }
            let ok = emu.fs.vfs.token_set_times(emu.plat.as_mut(), file, t[0], t[1], t[2]);
            if ok { ApiResult::Ret(1) } else { fail(emu, c, ERROR_INVALID_HANDLE, 0) }
        }
        _ => fail(emu, c, ERROR_INVALID_HANDLE, 0),
    }
}

/// GetFileInformationByHandle(hFile, lpFileInformation)
fn get_file_information_by_handle(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let h = c.arg(emu, 0);
    let out = c.arg(emu, 1);
    let Target::File { file, path, .. } = classify(emu, h) else { return fail(emu, c, ERROR_INVALID_HANDLE, 0) };
    let Some(st) = emu.fs.vfs.token_stat(emu.plat.as_mut(), file) else {
        return fail(emu, c, ERROR_INVALID_HANDLE, 0);
    };
    if out == 0 {
        return fail(emu, c, ERROR_INVALID_PARAMETER, 0);
    }
    let bytes = guest::by_handle_info_bytes(&st, guest::path_id(&path));
    mem::write(emu, out, &bytes);
    ApiResult::Ret(1)
}
