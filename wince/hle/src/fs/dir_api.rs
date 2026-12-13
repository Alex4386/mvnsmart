//! Path-based file APIs: attributes, FindFirstFileW/FindNextFileW/FindClose, directories, delete, copy, move,
//! store information, temp path.

use super::constants::*;
use super::guest::{self, fail};
use super::path::{self, wildcard_match};
use super::vfs::{Loc, Vfs};
use super::VfsStat;
use crate::api::{ApiCall, ApiResult, ApiTable};
use crate::emu::Emu;
use crate::kernel::{self, KernelObject};
use crate::mem;
use crate::platform::Platform;

const DLL: &str = "coredll.dll";

pub fn register(t: &mut ApiTable) {
    t.def(DLL, "GetFileAttributesW", get_file_attributes_w);
    t.def(DLL, "SetFileAttributesW", set_file_attributes_w);
    t.def(DLL, "FindFirstFileW", find_first_file_w);
    t.def(DLL, "FindNextFileW", find_next_file_w);
    t.def(DLL, "FindClose", find_close);
    t.def(DLL, "CreateDirectoryW", create_directory_w);
    t.def(DLL, "RemoveDirectoryW", remove_directory_w);
    t.def(DLL, "DeleteFileW", delete_file_w);
    t.def(DLL, "CopyFileW", copy_file_w);
    t.def(DLL, "MoveFileW", move_file_w);
    t.def(DLL, "GetStoreInformation", get_store_information);
    t.def(DLL, "GetDiskFreeSpaceExW", get_disk_free_space_ex_w);
    t.def(DLL, "GetTempPathW", get_temp_path_w);
}

/// A FindFirstFileW search: the matches, snapshotted when the search started.
pub struct FindHandle {
    pub dir: String,
    pub entries: Vec<(String, VfsStat)>,
    pub next: usize,
}

impl KernelObject for FindHandle {
    fn kind(&self) -> &'static str {
        "find"
    }
}

/// The entries a FindFirstFileW spec matches, in directory order.
pub fn find_matches(vfs: &mut Vfs, plat: &mut dyn Platform, spec: &str) -> Result<(String, Vec<(String, VfsStat)>), u32> {
    let (dir, pat) = path::split_find_spec(spec);
    let Some(list) = vfs.list(plat, &dir) else { return Err(ERROR_PATH_NOT_FOUND) };
    if pat.is_empty() {
        return Err(ERROR_FILE_NOT_FOUND);
    }
    let hits: Vec<(String, VfsStat)> = list.into_iter().filter(|(n, _)| wildcard_match(&pat, n)).collect();
    if hits.is_empty() {
        return Err(ERROR_FILE_NOT_FOUND);
    }
    Ok((path::join(&dir), hits))
}

fn oid_of(dir: &str, name: &str) -> u32 {
    guest::path_id(&format!("{}\\{}", dir.trim_end_matches('\\'), name))
}

/// GetFileAttributesW(lpFileName)
fn get_file_attributes_w(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let p = c.arg(emu, 0);
    let Some(raw) = guest::read_path(emu, p) else { return fail(emu, c, ERROR_INVALID_PARAMETER, INVALID_FILE_ATTRIBUTES) };
    let comps = path::components(&raw);
    let plat = emu.plat.as_mut();
    match emu.fs.vfs.stat(plat, &comps) {
        Some(st) => ApiResult::Ret(st.attributes),
        None => {
            let e = emu.fs.vfs.missing_error(plat, &comps);
            fail(emu, c, e, INVALID_FILE_ATTRIBUTES)
        }
    }
}

/// SetFileAttributesW(lpFileName, dwFileAttributes)
fn set_file_attributes_w(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let p = c.arg(emu, 0);
    let attrs = c.arg(emu, 1);
    let Some(raw) = guest::read_path(emu, p) else { return fail(emu, c, ERROR_INVALID_PARAMETER, 0) };
    let comps = path::components(&raw);
    match emu.fs.vfs.set_attrs(emu.plat.as_mut(), &comps, attrs) {
        Ok(()) => ApiResult::Ret(1),
        Err(e) => fail(emu, c, e, 0),
    }
}

/// FindFirstFileW(lpFileName, lpFindFileData)
fn find_first_file_w(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let p = c.arg(emu, 0);
    let out = c.arg(emu, 1);
    let Some(spec) = guest::read_path(emu, p) else { return fail(emu, c, ERROR_INVALID_PARAMETER, INVALID_HANDLE_VALUE) };
    match find_matches(&mut emu.fs.vfs, emu.plat.as_mut(), &spec) {
        Ok((dir, entries)) => {
            let (name, st) = &entries[0];
            let bytes = guest::find_data_bytes(name, st, oid_of(&dir, name));
            mem::write(emu, out, &bytes);
            let h = kernel::handle_alloc(emu, Box::new(FindHandle { dir, entries, next: 1 }));
            ApiResult::Ret(h)
        }
        Err(e) => fail(emu, c, e, INVALID_HANDLE_VALUE),
    }
}

/// FindNextFileW(hFindFile, lpFindFileData)
fn find_next_file_w(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let h = c.arg(emu, 0);
    let out = c.arg(emu, 1);
    if kernel::handle_kind(emu, h) != Some("find") {
        return fail(emu, c, ERROR_INVALID_HANDLE, 0);
    }
    let next = {
        let Some(f) = kernel::handle_get::<FindHandle>(emu, h) else { return fail(emu, c, ERROR_INVALID_HANDLE, 0) };
        let item = f.entries.get(f.next).cloned().map(|(n, st)| (oid_of(&f.dir, &n), n, st));
        if item.is_some() {
            f.next += 1;
        }
        item
    };
    match next {
        Some((oid, name, st)) => {
            let bytes = guest::find_data_bytes(&name, &st, oid);
            mem::write(emu, out, &bytes);
            ApiResult::Ret(1)
        }
        None => fail(emu, c, ERROR_NO_MORE_FILES, 0),
    }
}

/// FindClose(hFindFile)
fn find_close(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let h = c.arg(emu, 0);
    if kernel::handle_kind(emu, h) != Some("find") || !kernel::handle_close(emu, h) {
        return fail(emu, c, ERROR_INVALID_HANDLE, 0);
    }
    ApiResult::Ret(1)
}

/// Runs a one-path VFS operation and maps the result to BOOL + last error.
fn path_op(emu: &mut Emu, c: &ApiCall, arg: usize, op: fn(&mut Vfs, &mut dyn Platform, &[String]) -> Result<(), u32>) -> ApiResult {
    let p = c.arg(emu, arg);
    let Some(raw) = guest::read_path(emu, p) else { return fail(emu, c, ERROR_INVALID_PARAMETER, 0) };
    if raw.is_empty() {
        return fail(emu, c, ERROR_PATH_NOT_FOUND, 0);
    }
    let comps = path::components(&raw);
    match op(&mut emu.fs.vfs, emu.plat.as_mut(), &comps) {
        Ok(()) => ApiResult::Ret(1),
        Err(e) => fail(emu, c, e, 0),
    }
}

/// CreateDirectoryW(lpPathName, lpSecurityAttributes)
fn create_directory_w(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    path_op(emu, c, 0, Vfs::mkdir)
}

/// RemoveDirectoryW(lpPathName)
fn remove_directory_w(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    path_op(emu, c, 0, Vfs::rmdir)
}

/// DeleteFileW(lpFileName)
fn delete_file_w(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    path_op(emu, c, 0, Vfs::delete_file)
}

fn two_paths(emu: &mut Emu, c: &ApiCall) -> Option<(Vec<String>, Vec<String>)> {
    let (a, b) = (c.arg(emu, 0), c.arg(emu, 1));
    let from = guest::read_path(emu, a)?;
    let to = guest::read_path(emu, b)?;
    Some((path::components(&from), path::components(&to)))
}

/// CopyFileW(lpExistingFileName, lpNewFileName, bFailIfExists)
fn copy_file_w(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let fail_if_exists = c.arg(emu, 2) != 0;
    let Some((from, to)) = two_paths(emu, c) else { return fail(emu, c, ERROR_INVALID_PARAMETER, 0) };
    match emu.fs.vfs.copy_file(emu.plat.as_mut(), &from, &to, fail_if_exists) {
        Ok(()) => ApiResult::Ret(1),
        Err(e) => fail(emu, c, e, 0),
    }
}

/// MoveFileW(lpExistingFileName, lpNewFileName)
fn move_file_w(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let Some((from, to)) = two_paths(emu, c) else { return fail(emu, c, ERROR_INVALID_PARAMETER, 0) };
    match emu.fs.vfs.rename(emu.plat.as_mut(), &from, &to) {
        Ok(()) => ApiResult::Ret(1),
        Err(e) => fail(emu, c, e, 0),
    }
}

/// (total, free) bytes of the volume holding `comps`.
pub fn volume_space(vfs: &mut Vfs, plat: &mut dyn Platform, comps: &[String]) -> (u64, u64) {
    match vfs.resolve(plat, comps) {
        Loc::Mem(_) => (OBJECT_STORE_SIZE, OBJECT_STORE_SIZE.saturating_sub(vfs.mem.used_bytes())),
        Loc::Host { .. } => (HOST_VOLUME_TOTAL, HOST_VOLUME_FREE),
    }
}

/// GetStoreInformation(LPSTORE_INFORMATION lpsi): { DWORD dwStoreSize; DWORD dwFreeSize; }
fn get_store_information(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let out = c.arg(emu, 0);
    if out == 0 {
        return fail(emu, c, ERROR_INVALID_PARAMETER, 0);
    }
    let (total, free) = volume_space(&mut emu.fs.vfs, emu.plat.as_mut(), &[]);
    mem::w32(emu, out, total as u32);
    mem::w32(emu, out + 4, free as u32);
    ApiResult::Ret(1)
}

/// GetDiskFreeSpaceExW(lpDirectoryName, lpFreeBytesAvailableToCaller, lpTotalNumberOfBytes, lpTotalNumberOfFreeBytes)
fn get_disk_free_space_ex_w(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let p = c.arg(emu, 0);
    let outs = [c.arg(emu, 1), c.arg(emu, 2), c.arg(emu, 3)];
    let comps = path::components(&guest::read_opt_str(emu, p));
    let plat = emu.plat.as_mut();
    if !emu.fs.vfs.stat(plat, &comps).is_some_and(|s| s.is_dir) {
        return fail(emu, c, ERROR_PATH_NOT_FOUND, 0);
    }
    let (total, free) = volume_space(&mut emu.fs.vfs, plat, &comps);
    for (ptr, v) in outs.into_iter().zip([free, total, free]) {
        if ptr != 0 {
            mem::w64(emu, ptr, v);
        }
    }
    ApiResult::Ret(1)
}

/// GetTempPathW(nBufferLength, lpBuffer): length without the NUL, or the size needed (with the NUL) if too small.
fn get_temp_path_w(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let cap = c.arg(emu, 0) as usize;
    let buf = c.arg(emu, 1);
    let len = TEMP_PATH.encode_utf16().count();
    if buf == 0 || cap <= len {
        return ApiResult::Ret(len as u32 + 1);
    }
    mem::write_wstr(emu, buf, TEMP_PATH, Some(cap));
    ApiResult::Ret(len as u32)
}
