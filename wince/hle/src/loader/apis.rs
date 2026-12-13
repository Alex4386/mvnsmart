//! The loader's coredll exports: module and resource APIs.

use super::constants::*;
use super::{ProcName, modules, vm};
use crate::api::{ApiCall, ApiResult, ApiTable};
use crate::emu::Emu;
use crate::mem;

const COREDLL: &str = "coredll.dll";

pub fn register(t: &mut ApiTable) {
    t.def(COREDLL, "LoadLibraryW", load_library_w);
    t.def(COREDLL, "LoadLibraryExW", load_library_ex_w);
    t.def(COREDLL, "FreeLibrary", free_library);
    t.def(COREDLL, "GetProcAddressW", get_proc_address_w);
    t.def(COREDLL, "GetProcAddressA", get_proc_address_a);
    t.def(COREDLL, "GetModuleHandleW", get_module_handle_w);
    t.def(COREDLL, "GetModuleFileNameW", get_module_file_name_w);
    t.def(COREDLL, "DisableThreadLibraryCalls", disable_thread_library_calls);
    t.def(COREDLL, "FindResourceW", find_resource_w);
    // Ordinal 531: the undecorated name CE kept for FindResourceW (CE has no ANSI resource APIs).
    t.def(COREDLL, "FindResource", find_resource_w);
    t.def(COREDLL, "LoadResource", load_resource);
    t.def(COREDLL, "SizeofResource", sizeof_resource);
}

fn fail(emu: &mut Emu, c: &ApiCall, code: u32) -> ApiResult {
    c.set_last_error(emu, code);
    ApiResult::Ret(0)
}

fn load(emu: &mut Emu, c: &mut ApiCall, flags: u32) -> ApiResult {
    let p = c.arg(emu, 0);
    if p == 0 {
        return fail(emu, c, ERROR_INVALID_PARAMETER);
    }
    let path = mem::wstr(emu, p, None);
    match super::load_library_ex(emu, &path, flags) {
        Ok(h) => ApiResult::Ret(h),
        Err(code) => fail(emu, c, code),
    }
}

/// HMODULE LoadLibraryW(LPCWSTR lpLibFileName)
fn load_library_w(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    load(emu, c, 0)
}

/// HMODULE LoadLibraryExW(LPCWSTR lpLibFileName, HANDLE hFile, DWORD dwFlags); hFile is reserved and must be NULL.
fn load_library_ex_w(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    if c.arg(emu, 1) != 0 {
        return fail(emu, c, ERROR_INVALID_PARAMETER);
    }
    let flags = c.arg(emu, 2);
    load(emu, c, flags)
}

/// BOOL FreeLibrary(HMODULE hLibModule)
fn free_library(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let h = c.arg(emu, 0);
    if super::free_library(emu, h) { ApiResult::Ret(1) } else { fail(emu, c, ERROR_INVALID_HANDLE) }
}

fn proc_address(emu: &mut Emu, c: &ApiCall, name: Result<String, u16>) -> ApiResult {
    let h = c.arg(emu, 0);
    let h = if h == 0 { emu.loader.exe.unwrap_or(0) } else { h };
    if !emu.loader.modules.contains_key(&h) {
        return fail(emu, c, ERROR_INVALID_HANDLE);
    }
    let p = match &name {
        Ok(n) => ProcName::Name(n),
        Err(o) => ProcName::Ordinal(*o),
    };
    match super::get_proc_address(emu, h, p) {
        0 => fail(emu, c, ERROR_PROC_NOT_FOUND),
        a => ApiResult::Ret(a),
    }
}

/// FARPROC GetProcAddressW(HMODULE hModule, LPCWSTR lpProcName); a value below 0x10000 is an ordinal.
fn get_proc_address_w(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let p = c.arg(emu, 1);
    let name = if p < 0x10000 { Err(p as u16) } else { Ok(mem::wstr(emu, p, None)) };
    proc_address(emu, c, name)
}

/// FARPROC GetProcAddressA(HMODULE hModule, LPCSTR lpProcName)
fn get_proc_address_a(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let p = c.arg(emu, 1);
    let name = if p < 0x10000 { Err(p as u16) } else { Ok(mem::astr(emu, p, None, 0)) };
    proc_address(emu, c, name)
}

/// HMODULE GetModuleHandleW(LPCWSTR lpModuleName); NULL = the exe.
fn get_module_handle_w(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let p = c.arg(emu, 0);
    if p == 0 {
        return ApiResult::Ret(emu.loader.exe.unwrap_or(0));
    }
    let name = mem::wstr(emu, p, None);
    match modules::find_loaded(emu, &name) {
        Some(h) => ApiResult::Ret(h),
        None => fail(emu, c, ERROR_MOD_NOT_FOUND),
    }
}

/// DWORD GetModuleFileNameW(HMODULE hModule, LPWSTR lpFilename, DWORD nSize). Copies at most nSize-1 characters
/// plus a NUL and returns the characters copied; a truncated copy also sets ERROR_INSUFFICIENT_BUFFER.
fn get_module_file_name_w(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, buf, size) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2));
    let h = if h == 0 { emu.loader.exe.unwrap_or(0) } else { h };
    let Some(path) = emu.loader.modules.get(&h).map(|m| m.info.path.clone()) else {
        return fail(emu, c, ERROR_INVALID_HANDLE);
    };
    if size == 0 || buf == 0 {
        return fail(emu, c, ERROR_INSUFFICIENT_BUFFER);
    }
    let n = mem::write_wstr(emu, buf, &path, Some(size as usize));
    if path.encode_utf16().count() >= size as usize {
        c.set_last_error(emu, ERROR_INSUFFICIENT_BUFFER);
    }
    ApiResult::Ret(n as u32)
}

/// BOOL DisableThreadLibraryCalls(HMODULE hLibModule)
fn disable_thread_library_calls(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let h = c.arg(emu, 0);
    match emu.loader.modules.get_mut(&h) {
        Some(m) if !m.hle => {
            m.thread_calls = false;
            ApiResult::Ret(1)
        }
        _ => fail(emu, c, ERROR_INVALID_HANDLE),
    }
}

/// HRSRC FindResourceW(HMODULE hModule, LPCWSTR lpName, LPCWSTR lpType). The HRSRC is the guest address of the
/// IMAGE_RESOURCE_DATA_ENTRY.
fn find_resource_w(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let h = c.arg(emu, 0);
    let (name_arg, ty_arg) = (c.arg(emu, 1), c.arg(emu, 2));
    let name = super::read_res_id(emu, name_arg);
    let ty = super::read_res_id(emu, ty_arg);
    match super::find_resource_entry(emu, h, &ty, &name) {
        Ok((base, e)) => ApiResult::Ret(base.wrapping_add(e.entry_rva)),
        Err(code) => fail(emu, c, code),
    }
}

/// The (module base, IMAGE_RESOURCE_DATA_ENTRY fields) an HRSRC refers to, if it lies in a resource directory.
fn res_entry(emu: &Emu, hres: u32) -> Option<(u32, u32, u32)> {
    let m = modules::module_at(emu, hres)?;
    let (lo, hi) = (m.info.base + m.info.resource_rva, m.info.base + m.info.resource_rva + m.info.resource_size);
    if m.info.resource_rva == 0 || hres < lo || hres.checked_add(8)? > hi {
        return None;
    }
    Some((m.info.base, vm::peek32(emu, hres)?, vm::peek32(emu, hres + 4)?))
}

/// HGLOBAL LoadResource(HMODULE hModule, HRSRC hResInfo): the address of the resource data.
fn load_resource(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let hres = c.arg(emu, 1);
    match res_entry(emu, hres) {
        Some((base, data_rva, _)) => ApiResult::Ret(base.wrapping_add(data_rva)),
        None => fail(emu, c, ERROR_INVALID_HANDLE),
    }
}

/// DWORD SizeofResource(HMODULE hModule, HRSRC hResInfo)
fn sizeof_resource(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let hres = c.arg(emu, 1);
    match res_entry(emu, hres) {
        Some((_, _, size)) => ApiResult::Ret(size),
        None => fail(emu, c, ERROR_INVALID_HANDLE),
    }
}
