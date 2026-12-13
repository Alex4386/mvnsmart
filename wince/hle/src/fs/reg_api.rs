//! Reg* APIs over the in-memory registry. They return Win32 error codes directly (no SetLastError).

use super::constants::*;
use super::guest::{self, write_opt32};
use super::reg_store;
use crate::api::{ApiCall, ApiResult, ApiTable};
use crate::emu::Emu;
use crate::mem;

const DLL: &str = "coredll.dll";

pub fn register(t: &mut ApiTable) {
    t.def(DLL, "RegOpenKeyExW", reg_open_key_ex_w);
    t.def(DLL, "RegCreateKeyExW", reg_create_key_ex_w);
    t.def(DLL, "RegCloseKey", reg_close_key);
    t.def(DLL, "RegQueryValueExW", reg_query_value_ex_w);
    t.def(DLL, "RegSetValueExW", reg_set_value_ex_w);
    t.def(DLL, "RegDeleteKeyW", reg_delete_key_w);
    t.def(DLL, "RegDeleteValueW", reg_delete_value_w);
    t.def(DLL, "RegEnumKeyExW", reg_enum_key_ex_w);
    t.def(DLL, "RegEnumValueW", reg_enum_value_w);
    t.def(DLL, "RegQueryInfoKeyW", reg_query_info_key_w);
}

/// Persists the registry if it changed and (unless forced) the debounce interval has passed.
pub fn maybe_flush(emu: &mut Emu, force: bool) {
    if !emu.fs.registry.dirty {
        return;
    }
    let now = emu.plat.now_ms();
    if !force && now - emu.fs.registry.last_flush_ms < REGISTRY_FLUSH_DEBOUNCE_MS {
        return;
    }
    let snapshot = reg_store::serialize(&emu.fs.registry);
    emu.plat.storage_set(REGISTRY_STORAGE_KEY, &snapshot);
    emu.fs.registry.dirty = false;
    emu.fs.registry.last_flush_ms = now;
}

fn ret(emu: &mut Emu, code: u32) -> ApiResult {
    maybe_flush(emu, false);
    ApiResult::Ret(code)
}

/// How a "buffer + in/out size" output resolves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BufOutcome {
    pub code: u32,
    /// Copy the data into the buffer.
    pub copy: bool,
    /// Value to store in the size pointer (if any).
    pub size: u32,
}

/// RegQueryValueExW / RegEnumValueW data rules: a NULL data pointer queries the size; a short buffer gives
/// ERROR_MORE_DATA with the size needed; a data pointer without a size pointer is invalid.
pub fn data_outcome(len: u32, data_ptr: bool, size_ptr: bool, cap: u32) -> BufOutcome {
    if !size_ptr {
        let code = if data_ptr { ERROR_INVALID_PARAMETER } else { ERROR_SUCCESS };
        return BufOutcome { code, copy: false, size: len };
    }
    if !data_ptr {
        return BufOutcome { code: ERROR_SUCCESS, copy: false, size: len };
    }
    if cap < len {
        return BufOutcome { code: ERROR_MORE_DATA, copy: false, size: len };
    }
    BufOutcome { code: ERROR_SUCCESS, copy: true, size: len }
}

/// Writes a name into a buffer sized in characters (including the NUL). On success the size becomes the length
/// without the NUL; a short buffer gives ERROR_MORE_DATA.
fn write_name(emu: &mut Emu, name: &str, buf: u32, pcch: u32) -> u32 {
    if pcch == 0 {
        return ERROR_INVALID_PARAMETER;
    }
    let cap = mem::r32(emu, pcch) as usize;
    let len = name.encode_utf16().count();
    if buf == 0 || cap < len + 1 {
        return ERROR_MORE_DATA;
    }
    mem::write_wstr(emu, buf, name, Some(cap));
    mem::w32(emu, pcch, len as u32);
    ERROR_SUCCESS
}

/// RegOpenKeyExW(hKey, lpSubKey, ulOptions, samDesired, phkResult)
fn reg_open_key_ex_w(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let hkey = c.arg(emu, 0);
    let sub_ptr = c.arg(emu, 1);
    let out = c.arg(emu, 4);
    if out == 0 {
        return ret(emu, ERROR_INVALID_PARAMETER);
    }
    let sub = guest::read_opt_str(emu, sub_ptr);
    match emu.fs.registry.open(hkey, &sub) {
        Ok(h) => {
            mem::w32(emu, out, h);
            ret(emu, ERROR_SUCCESS)
        }
        Err(e) => {
            mem::w32(emu, out, 0);
            ret(emu, e)
        }
    }
}

/// RegCreateKeyExW(hKey, lpSubKey, Reserved, lpClass, dwOptions, samDesired, lpSecurityAttributes, phkResult,
/// lpdwDisposition)
fn reg_create_key_ex_w(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let hkey = c.arg(emu, 0);
    let sub_ptr = c.arg(emu, 1);
    let out = c.arg(emu, 7);
    let pdisp = c.arg(emu, 8);
    if out == 0 {
        return ret(emu, ERROR_INVALID_PARAMETER);
    }
    let sub = guest::read_opt_str(emu, sub_ptr);
    match emu.fs.registry.create(hkey, &sub) {
        Ok((h, disp)) => {
            mem::w32(emu, out, h);
            write_opt32(emu, pdisp, disp);
            ret(emu, ERROR_SUCCESS)
        }
        Err(e) => ret(emu, e),
    }
}

/// RegCloseKey(hKey)
fn reg_close_key(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let hkey = c.arg(emu, 0);
    let code = match emu.fs.registry.close(hkey) {
        Ok(()) => ERROR_SUCCESS,
        Err(e) => e,
    };
    ret(emu, code)
}

/// RegQueryValueExW(hKey, lpValueName, lpReserved, lpType, lpData, lpcbData)
fn reg_query_value_ex_w(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let hkey = c.arg(emu, 0);
    let name_ptr = c.arg(emu, 1);
    let ptype = c.arg(emu, 3);
    let pdata = c.arg(emu, 4);
    let pcb = c.arg(emu, 5);
    let name = guest::read_opt_str(emu, name_ptr);
    let (ty, data) = match emu.fs.registry.query(hkey, &name) {
        Ok(v) => (v.ty, v.data.clone()),
        Err(e) => return ret(emu, e),
    };
    let cap = if pcb != 0 { mem::r32(emu, pcb) } else { 0 };
    let o = data_outcome(data.len() as u32, pdata != 0, pcb != 0, cap);
    if o.code == ERROR_INVALID_PARAMETER {
        return ret(emu, o.code);
    }
    write_opt32(emu, ptype, ty);
    write_opt32(emu, pcb, o.size);
    if o.copy {
        mem::write(emu, pdata, &data);
    }
    ret(emu, o.code)
}

/// RegSetValueExW(hKey, lpValueName, Reserved, dwType, lpData, cbData)
fn reg_set_value_ex_w(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let hkey = c.arg(emu, 0);
    let name_ptr = c.arg(emu, 1);
    let ty = c.arg(emu, 3);
    let pdata = c.arg(emu, 4);
    let cb = c.arg(emu, 5);
    if pdata == 0 && cb != 0 {
        return ret(emu, ERROR_INVALID_PARAMETER);
    }
    let name = guest::read_opt_str(emu, name_ptr);
    let data = if cb == 0 { Vec::new() } else { mem::read(emu, pdata, cb as usize) };
    let code = match emu.fs.registry.set(hkey, &name, ty, &data) {
        Ok(()) => ERROR_SUCCESS,
        Err(e) => e,
    };
    ret(emu, code)
}

/// RegDeleteKeyW(hKey, lpSubKey)
fn reg_delete_key_w(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let hkey = c.arg(emu, 0);
    let sub_ptr = c.arg(emu, 1);
    let sub = guest::read_opt_str(emu, sub_ptr);
    let code = match emu.fs.registry.delete_key(hkey, &sub) {
        Ok(()) => ERROR_SUCCESS,
        Err(e) => e,
    };
    ret(emu, code)
}

/// RegDeleteValueW(hKey, lpValueName)
fn reg_delete_value_w(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let hkey = c.arg(emu, 0);
    let name_ptr = c.arg(emu, 1);
    let name = guest::read_opt_str(emu, name_ptr);
    let code = match emu.fs.registry.delete_value(hkey, &name) {
        Ok(()) => ERROR_SUCCESS,
        Err(e) => e,
    };
    ret(emu, code)
}

/// RegEnumKeyExW(hKey, dwIndex, lpName, lpcName, lpReserved, lpClass, lpcClass, lpftLastWriteTime)
fn reg_enum_key_ex_w(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let hkey = c.arg(emu, 0);
    let index = c.arg(emu, 1);
    let pname = c.arg(emu, 2);
    let pcch = c.arg(emu, 3);
    let pclass = c.arg(emu, 5);
    let pcclass = c.arg(emu, 6);
    let pft = c.arg(emu, 7);
    let name = match emu.fs.registry.enum_key(hkey, index) {
        Ok(n) => n.to_string(),
        Err(e) => return ret(emu, e),
    };
    let code = write_name(emu, &name, pname, pcch);
    if code != ERROR_SUCCESS {
        return ret(emu, code);
    }
    // Keys have no class string.
    if pcclass != 0 {
        if pclass != 0 && mem::r32(emu, pcclass) > 0 {
            mem::w16(emu, pclass, 0);
        }
        mem::w32(emu, pcclass, 0);
    }
    if pft != 0 {
        mem::w64(emu, pft, 0);
    }
    ret(emu, ERROR_SUCCESS)
}

/// RegEnumValueW(hKey, dwIndex, lpValueName, lpcchValueName, lpReserved, lpType, lpData, lpcbData)
fn reg_enum_value_w(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let hkey = c.arg(emu, 0);
    let index = c.arg(emu, 1);
    let pname = c.arg(emu, 2);
    let pcch = c.arg(emu, 3);
    let ptype = c.arg(emu, 5);
    let pdata = c.arg(emu, 6);
    let pcb = c.arg(emu, 7);
    let (name, ty, data) = match emu.fs.registry.enum_value(hkey, index) {
        Ok(v) => (v.name.clone(), v.ty, v.data.clone()),
        Err(e) => return ret(emu, e),
    };
    let code = write_name(emu, &name, pname, pcch);
    if code != ERROR_SUCCESS {
        return ret(emu, code);
    }
    let cap = if pcb != 0 { mem::r32(emu, pcb) } else { 0 };
    let o = data_outcome(data.len() as u32, pdata != 0, pcb != 0, cap);
    if o.code == ERROR_INVALID_PARAMETER {
        return ret(emu, o.code);
    }
    write_opt32(emu, ptype, ty);
    write_opt32(emu, pcb, o.size);
    if o.copy {
        mem::write(emu, pdata, &data);
    }
    ret(emu, o.code)
}

/// RegQueryInfoKeyW(hKey, lpClass, lpcClass, lpReserved, lpcSubKeys, lpcMaxSubKeyLen, lpcMaxClassLen, lpcValues,
/// lpcMaxValueNameLen, lpcMaxValueLen, lpcbSecurityDescriptor, lpftLastWriteTime)
fn reg_query_info_key_w(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let hkey = c.arg(emu, 0);
    let args: Vec<u32> = (0..12).map(|i| c.arg(emu, i)).collect();
    let info = match emu.fs.registry.info(hkey) {
        Ok(i) => i,
        Err(e) => return ret(emu, e),
    };
    let (pclass, pcclass) = (args[1], args[2]);
    if pcclass != 0 {
        if pclass != 0 && mem::r32(emu, pcclass) > 0 {
            mem::w16(emu, pclass, 0);
        }
        mem::w32(emu, pcclass, 0);
    }
    write_opt32(emu, args[4], info.subkeys);
    write_opt32(emu, args[5], info.max_subkey_len);
    write_opt32(emu, args[6], 0);
    write_opt32(emu, args[7], info.values);
    write_opt32(emu, args[8], info.max_value_name_len);
    write_opt32(emu, args[9], info.max_value_len);
    write_opt32(emu, args[10], 0);
    if args[11] != 0 {
        mem::w64(emu, args[11], 0);
    }
    ret(emu, ERROR_SUCCESS)
}
