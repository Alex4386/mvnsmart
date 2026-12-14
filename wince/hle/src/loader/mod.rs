//! PE loader, module manager and HLE thunks. Owner: loader agent (also owns src/api/).
//! The pub signatures in this file are the contract: keep them. Add submodules freely (pe.rs, reloc.rs, imports.rs, ...).

mod apis;
pub mod constants;
pub mod exports;
pub mod modules;
pub mod pe;
pub mod resources;
mod thunks;
pub mod vm;

#[cfg(test)]
mod tests;

use crate::api::{ApiDef, ApiTable};
use crate::emu::Emu;
use crate::platform::LogLevel;
use crate::{kernel, mem};
use constants::*;
use modules::{LoadCtx, Module};
use std::collections::BTreeMap;

#[derive(Default)]
pub struct LoaderState {
    /// Every module by HMODULE (guest images at their base, HLE DLLs at fake handles).
    modules: BTreeMap<u32, Module>,
    exe: Option<u32>,
    thunks: thunks::ThunkTable,
    seq: u32,
    /// Names of the plugin-form Config::host_dlls, in order (their pseudo-modules follow the HLE DLLs' handles).
    pub(crate) host_dlls: Vec<&'static str>,
    /// DLLs an image imports that could not be found (lower case, in order): their imports are bound to stubs that
    /// return 0, so a crash report names them.
    pub(crate) missing_dlls: Vec<String>,
}

impl LoaderState {
    pub fn missing_dlls(&self) -> &[String] {
        &self.missing_dlls
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ModuleInfo {
    /// HMODULE == HINSTANCE == image base.
    pub base: u32,
    pub size: u32,
    /// Lower-case file name, e.g. "plugina.dll".
    pub name: String,
    /// Full CE path it was loaded from.
    pub path: String,
    pub entry: u32,
    pub is_exe: bool,
    pub resource_rva: u32,
    pub resource_size: u32,
}

/// A resource type or name: MAKEINTRESOURCE id or a string.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResId {
    Id(u16),
    Name(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcName<'a> {
    Name(&'a str),
    Ordinal(u16),
}

/// coredll is always loaded: it gets its (pinned) pseudo-module here.
pub fn init(emu: &mut Emu) {
    modules::ensure_hle(emu, "coredll.dll", true);
}

/// Registers the loader's coredll APIs (docs/api-owners.md, "kernel/loader").
pub fn register(t: &mut ApiTable) {
    apis::register(t);
}

/// Loads the exe and its static dependencies, runs DllMain(PROCESS_ATTACH) in dependency order on the (suspended)
/// main thread, then resumes it. The exe entry gets (hInstance, 0, lpCmdLine, SW_SHOW) in R0..R3. Returns hInstance.
pub fn load_process(emu: &mut Emu, exe_path: &str, cmdline: &str) -> Result<u32, String> {
    if let Some(b) = emu.loader.exe {
        return Err(format!("a process is already loaded (exe at 0x{b:08X})"));
    }
    let path = crate::fs::normalize(exe_path);
    let bytes = crate::fs::read_all(emu, &path).ok_or_else(|| format!("cannot read {path}"))?;
    let mut ctx = LoadCtx::default();
    let base = modules::load_image(emu, &bytes, &path, true, &mut ctx, true).map_err(|e| e.msg)?;
    let entry = emu.loader.modules[&base].info.entry;
    if entry == 0 {
        return Err(format!("{path} has no entry point"));
    }
    let units = cmdline.encode_utf16().count() as u32 + 1;
    let cmd = kernel::heap_alloc(emu, units * 2, true);
    if cmd == 0 {
        return Err("out of memory for the command line".into());
    }
    mem::write_wstr(emu, cmd, cmdline, None);
    let tid = kernel::create_thread(emu, entry, &[base, 0, cmd, SW_SHOW], MAIN_STACK_SIZE, true);
    if let Err(bad) = modules::run_attach(emu, &ctx.order) {
        let name = emu.loader.modules.get(&bad).map_or_else(String::new, |m| m.info.name.clone());
        return Err(format!("DllMain of {name} failed during process initialisation"));
    }
    kernel::resume_thread(emu, tid);
    Ok(base)
}

/// LoadLibraryExW core: flags DONT_RESOLVE_DLL_REFERENCES / LOAD_LIBRARY_AS_DATAFILE map without binding or DllMain.
/// Err is a Win32 error code.
pub fn load_library_ex(emu: &mut Emu, path: &str, flags: u32) -> Result<u32, u32> {
    if path.is_empty() {
        return Err(ERROR_INVALID_PARAMETER);
    }
    let resolve = flags & (DONT_RESOLVE_DLL_REFERENCES | LOAD_LIBRARY_AS_DATAFILE) == 0;
    let mut ctx = LoadCtx::default();
    let h = match modules::load_by_name(emu, path, None, &mut ctx, resolve) {
        Ok(h) => h,
        Err(e) => {
            // Probing for a DLL that is not there (optional resource DLLs, drivers that live in a device's ROM) is
            // ordinary; a DLL that exists but cannot be loaded (bad image, missing dependency) is worth a warning.
            let absent = e.code == ERROR_MOD_NOT_FOUND && modules::search(emu, path, None).is_none();
            let level = if absent { LogLevel::Info } else { LogLevel::Warn };
            emu.log(level, LOG_SRC, &format!("LoadLibrary({path}) failed: {}", e.msg));
            return Err(e.code);
        }
    };
    if let Err(bad) = modules::run_attach(emu, &ctx.order) {
        let name = emu.loader.modules.get(&bad).map_or_else(String::new, |m| m.info.name.clone());
        emu.log(LogLevel::Warn, LOG_SRC, &format!("LoadLibrary({path}): DllMain of {name} returned FALSE"));
        modules::release(emu, h);
        return Err(ERROR_DLL_INIT_FAILED);
    }
    Ok(h)
}

/// LoadLibraryW semantics (search order, refcount, DllMain on the calling thread). Returns the HMODULE or None.
pub fn load_library(emu: &mut Emu, path: &str) -> Option<u32> {
    load_library_ex(emu, path, 0).ok()
}

pub fn free_library(emu: &mut Emu, hmod: u32) -> bool {
    modules::release(emu, hmod)
}

/// Address to call (guest code or an HLE thunk); 0 if absent.
pub fn get_proc_address(emu: &mut Emu, hmod: u32, proc_name: ProcName) -> u32 {
    let h = if hmod == 0 { emu.loader.exe.unwrap_or(0) } else { hmod };
    let mut ctx = LoadCtx::default();
    let mut deps = Vec::new();
    let r = modules::resolve_export(emu, h, proc_name, &mut ctx, &mut deps, 0, true).unwrap_or(0);
    if modules::run_attach(emu, &ctx.order).is_err() {
        emu.log(LogLevel::Warn, LOG_SRC, "GetProcAddress: DllMain of a forwarder target failed");
    }
    if r == 0 {
        // A failed lookup keeps nothing it loaded along a forwarder chain.
        for d in deps {
            modules::release(emu, d);
        }
    } else {
        modules::adopt_deps(emu, h, deps);
    }
    r
}

/// Stable thunk address for an HLE export (e.g. ("coredll.dll", "DefWindowProcW") or ("gwes.internal", "ButtonWndProc")).
/// The export must be registered in the ApiTable; calling the thunk runs it.
pub fn thunk_for(emu: &mut Emu, dll: &str, name: &str) -> u32 {
    thunks::thunk_for(emu, dll, name)
}

/// The HLE export a thunk address stands for (used by the kernel trap handler).
pub fn api_for_thunk(emu: &Emu, addr: u32) -> Option<ApiDef> {
    thunks::api_for_thunk(emu, addr)
}

/// The resource entry for FindResourceW: hmod 0 = the exe.
fn find_resource_entry(emu: &Emu, hmod: u32, ty: &ResId, name: &ResId) -> Result<(u32, resources::ResEntry), u32> {
    let h = if hmod == 0 { emu.loader.exe.unwrap_or(0) } else { hmod };
    let m = emu.loader.modules.get(&h).ok_or(ERROR_INVALID_HANDLE)?;
    if m.hle || m.info.resource_rva == 0 {
        return Err(ERROR_RESOURCE_DATA_NOT_FOUND);
    }
    let rva = m.info.resource_rva;
    let mut src = vm::GuestSource { emu, base: h };
    resources::find(&mut src, rva, ty, name).map(|e| (h, e)).map_err(|e| e.code())
}

/// FindResource: hmod 0 = the exe. Walks type -> name -> first language. Returns (data guest address, size).
pub fn find_resource(emu: &mut Emu, hmod: u32, ty: &ResId, name: &ResId) -> Option<(u32, u32)> {
    let (h, e) = find_resource_entry(emu, hmod, ty, name).ok()?;
    Some((h.wrapping_add(e.data_rva), e.size))
}

/// Reads a resource id argument the way FindResourceW does: < 0x10000 = id, else a guest wide string ("#123" = id 123).
pub fn read_res_id(emu: &mut Emu, arg: u32) -> ResId {
    if arg < 0x10000 {
        return ResId::Id(arg as u16);
    }
    let s = mem::wstr(emu, arg, None);
    resources::parse_res_name(&s)
}

pub fn module(emu: &Emu, hmod: u32) -> Option<&ModuleInfo> {
    emu.loader.modules.get(&hmod).map(|m| &m.info)
}

pub fn main_module(emu: &Emu) -> Option<&ModuleInfo> {
    module(emu, emu.loader.exe?)
}

/// "plugina.dll+0x1234", "coredll.dll!CreateFileW" for thunks, else "0x...".
pub fn describe_address(emu: &Emu, addr: u32) -> String {
    if let Some((dll, name)) = thunks::thunk_name(emu, addr) {
        return format!("{dll}!{name}");
    }
    if let Some(m) = modules::module_at(emu, addr) {
        return format!("{}+0x{:X}", m.info.name, addr - m.info.base);
    }
    format!("0x{addr:08X}")
}

/// (DllMain, HMODULE) of every attached DLL that wants DLL_THREAD_ATTACH/DETACH notifications, in load order.
/// For the kernel's thread creation and exit.
pub fn thread_notify_targets(emu: &Emu) -> Vec<(u32, u32)> {
    let mut v: Vec<&Module> = emu.loader.modules.values().filter(|m| m.attached && m.thread_calls && m.call_entry).collect();
    v.sort_by_key(|m| m.seq);
    v.iter().map(|m| (m.info.entry, m.info.base)).collect()
}

/// Every loaded module (guest images and referenced HLE DLLs), in load order.
pub fn modules_list(emu: &Emu) -> Vec<ModuleInfo> {
    let mut v: Vec<&Module> = emu.loader.modules.values().collect();
    v.sort_by_key(|m| m.seq);
    v.iter().map(|m| m.info.clone()).collect()
}
