//! File-mapping APIs: CreateFileForMappingW (CE), CreateFileMappingW, MapViewOfFile, UnmapViewOfFile,
//! FlushViewOfFile.

use super::constants::*;
use super::mapping::{self, Backing, FileBacking, MappingHandle};
use crate::api::{ApiCall, ApiResult, ApiTable};
use crate::emu::Emu;
use crate::fs::FileHandle;
use crate::mem;

pub fn register(t: &mut ApiTable) {
    const D: &str = "coredll.dll";
    t.def(D, "CreateFileForMappingW", create_file_for_mapping);
    t.def(D, "CreateFileMappingW", create_file_mapping);
    t.def(D, "MapViewOfFile", map_view_of_file);
    t.def(D, "UnmapViewOfFile", unmap_view_of_file);
    t.def(D, "FlushViewOfFile", flush_view_of_file);
}

/// CreateFileForMappingW(lpFileName, dwDesiredAccess, dwShareMode, lpsa, dwCreationDisposition, dwFlags, hTemplate)
fn create_file_for_mapping(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (name_ptr, access, disp) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 4));
    if disp != OPEN_EXISTING {
        // Creating files is CreateFileW's job; the semantics are identical.
        if let Some(def) = emu.api.get("coredll.dll", "CreateFileW") {
            let r = (def.func)(emu, c);
            if let ApiResult::Ret(h) = r
                && h != INVALID_HANDLE_VALUE
                && h != 0
            {
                emu.kernel.maps.for_mapping.insert(h);
            }
            return r;
        }
    }
    let path = mem::wstr(emu, name_ptr, Some(260));
    let write = access & GENERIC_WRITE != 0;
    let Some(file) = crate::fs::open_file(emu, &path, write) else {
        c.set_last_error(emu, ERROR_FILE_NOT_FOUND);
        return ApiResult::Ret(INVALID_HANDLE_VALUE);
    };
    let read = access & GENERIC_READ != 0 || !write;
    let h = super::handle_alloc(emu, Box::new(FileHandle { file, path, pos: 0, read, write }));
    emu.kernel.maps.for_mapping.insert(h);
    c.set_last_error(emu, ERROR_SUCCESS);
    ApiResult::Ret(h)
}

/// Creates a mapping object over a backing (None = anonymous) and returns its handle, or a Win32 error.
pub fn create_mapping(
    emu: &mut Emu,
    mut backing: Option<Box<dyn Backing>>,
    max: u64,
    writable: bool,
    owned: Option<u32>,
) -> Result<u32, u32> {
    let size = match backing.as_mut() {
        None => {
            if max == 0 {
                return Err(ERROR_INVALID_PARAMETER);
            }
            max
        }
        Some(b) => {
            let fsize = b.size(emu);
            if max == 0 {
                if fsize == 0 {
                    b.close(emu);
                    return Err(ERROR_FILE_INVALID);
                }
                fsize
            } else {
                if max > fsize {
                    if !writable {
                        b.close(emu);
                        return Err(ERROR_ACCESS_DENIED);
                    }
                    // The file grows to the mapping size.
                    b.write(emu, max - 1, &[0]);
                }
                max
            }
        }
    };
    let id = mapping::create(emu, backing, size, writable, owned);
    Ok(super::handle_alloc(emu, Box::new(MappingHandle { id })))
}

/// CreateFileMappingW(hFile, lpsa, flProtect, dwMaximumSizeHigh, dwMaximumSizeLow, lpName)
fn create_file_mapping(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (hfile, prot, hi, lo, name_ptr) = (c.arg(emu, 0), c.arg(emu, 2), c.arg(emu, 3), c.arg(emu, 4), c.arg(emu, 5));
    let name = if name_ptr != 0 { mem::wstr(emu, name_ptr, Some(260)) } else { String::new() };
    if !name.is_empty()
        && let Some(h) = emu.kernel.handles.by_name(&name)
    {
        if emu.kernel.handles.get(h).map(|o| o.kind()) != Some("mapping") {
            c.set_last_error(emu, ERROR_INVALID_HANDLE);
            return ApiResult::Ret(0);
        }
        emu.kernel.handles.add_ref(h);
        c.set_last_error(emu, ERROR_ALREADY_EXISTS);
        return ApiResult::Ret(h);
    }
    let writable = match prot & 0xFF {
        PAGE_READONLY | PAGE_WRITECOPY | PAGE_EXECUTE_READ => false,
        PAGE_READWRITE | PAGE_EXECUTE_READWRITE => true,
        _ => {
            c.set_last_error(emu, ERROR_INVALID_PARAMETER);
            return ApiResult::Ret(0);
        }
    };
    let max = (hi as u64) << 32 | lo as u64;
    let (backing, owned): (Option<Box<dyn Backing>>, Option<u32>) = if hfile == INVALID_HANDLE_VALUE {
        (None, None)
    } else {
        let Some(fh) = super::handle_get::<FileHandle>(emu, hfile) else {
            c.set_last_error(emu, ERROR_INVALID_HANDLE);
            return ApiResult::Ret(0);
        };
        if writable && !fh.write {
            c.set_last_error(emu, ERROR_ACCESS_DENIED);
            return ApiResult::Ret(0);
        }
        let path = fh.path.clone();
        // The mapping keeps its own open file so it survives CloseHandle(hFile).
        let Some(file) = crate::fs::open_file(emu, &path, writable) else {
            c.set_last_error(emu, ERROR_FILE_NOT_FOUND);
            return ApiResult::Ret(0);
        };
        let owned = emu.kernel.maps.for_mapping.remove(&hfile).then_some(hfile);
        (Some(Box::new(FileBacking(file))), owned)
    };
    match create_mapping(emu, backing, max, writable, owned) {
        Ok(h) => {
            if !name.is_empty() {
                emu.kernel.handles.set_name(h, &name);
            }
            c.set_last_error(emu, ERROR_SUCCESS);
            ApiResult::Ret(h)
        }
        Err(e) => {
            if let Some(h) = owned {
                emu.kernel.maps.for_mapping.insert(h);
            }
            c.set_last_error(emu, e);
            ApiResult::Ret(0)
        }
    }
}

/// MapViewOfFile(hMap, dwDesiredAccess, dwFileOffsetHigh, dwFileOffsetLow, dwNumberOfBytesToMap)
fn map_view_of_file(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, access, hi, lo, size) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2), c.arg(emu, 3), c.arg(emu, 4));
    let Some(id) = super::handle_get::<MappingHandle>(emu, h).map(|m| m.id) else {
        c.set_last_error(emu, ERROR_INVALID_HANDLE);
        return ApiResult::Ret(0);
    };
    let writable = access & FILE_MAP_WRITE != 0;
    match mapping::map_view(emu, id, (hi as u64) << 32 | lo as u64, size, writable) {
        Ok(a) => ApiResult::Ret(a),
        Err(e) => {
            c.set_last_error(emu, e);
            ApiResult::Ret(0)
        }
    }
}

fn unmap_view_of_file(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let a = c.arg(emu, 0);
    let ok = mapping::unmap_view(emu, a);
    if !ok {
        c.set_last_error(emu, ERROR_INVALID_ADDRESS);
    }
    ApiResult::bool(ok)
}

fn flush_view_of_file(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (a, n) = (c.arg(emu, 0), c.arg(emu, 1));
    let ok = mapping::flush_view(emu, a, n);
    if !ok {
        c.set_last_error(emu, ERROR_INVALID_ADDRESS);
    }
    ApiResult::bool(ok)
}
