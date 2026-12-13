//! PE loader, module manager and HLE thunks. Owner: loader agent (also owns src/api/).
//! The pub signatures in this file are the contract: keep them. Add submodules freely (pe.rs, reloc.rs, imports.rs, ...).

use crate::api::{ApiDef, ApiTable};
use crate::emu::Emu;

#[derive(Default)]
pub struct LoaderState {}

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

pub fn init(emu: &mut Emu) {
    let _ = emu;
}

/// Registers the loader's coredll APIs (docs/api-ownership.md, "kernel/loader").
pub fn register(t: &mut ApiTable) {
    let _ = t;
}

/// Loads the exe and its static dependencies, runs DllMain(PROCESS_ATTACH) in dependency order on the (suspended)
/// main thread, then resumes it. The exe entry gets (hInstance, 0, lpCmdLine, SW_SHOW) in R0..R3. Returns hInstance.
pub fn load_process(emu: &mut Emu, exe_path: &str, cmdline: &str) -> Result<u32, String> {
    let _ = (emu, exe_path, cmdline);
    todo!("loader::load_process")
}

/// LoadLibraryW semantics (search order, refcount, DllMain on the calling thread). Returns the HMODULE or None.
pub fn load_library(emu: &mut Emu, path: &str) -> Option<u32> {
    let _ = (emu, path);
    todo!("loader::load_library")
}

pub fn free_library(emu: &mut Emu, hmod: u32) -> bool {
    let _ = (emu, hmod);
    todo!("loader::free_library")
}

/// Address to call (guest code or an HLE thunk); 0 if absent.
pub fn get_proc_address(emu: &mut Emu, hmod: u32, proc_name: ProcName) -> u32 {
    let _ = (emu, hmod, proc_name);
    todo!("loader::get_proc_address")
}

/// Stable thunk address for an HLE export (e.g. ("coredll.dll", "DefWindowProcW") or ("gwes.internal", "ButtonWndProc")).
/// The export must be registered in the ApiTable; calling the thunk runs it.
pub fn thunk_for(emu: &mut Emu, dll: &str, name: &str) -> u32 {
    let _ = (emu, dll, name);
    todo!("loader::thunk_for")
}

/// The HLE export a thunk address stands for (used by the kernel trap handler).
pub fn api_for_thunk(emu: &Emu, addr: u32) -> Option<ApiDef> {
    let _ = (emu, addr);
    todo!("loader::api_for_thunk")
}

/// FindResource: hmod 0 = the exe. Walks type -> name -> first language. Returns (data guest address, size).
pub fn find_resource(emu: &mut Emu, hmod: u32, ty: &ResId, name: &ResId) -> Option<(u32, u32)> {
    let _ = (emu, hmod, ty, name);
    todo!("loader::find_resource")
}

/// Reads a resource id argument the way FindResourceW does: < 0x10000 = id, else a guest wide string ("#123" = id 123).
pub fn read_res_id(emu: &mut Emu, arg: u32) -> ResId {
    let _ = (emu, arg);
    todo!("loader::read_res_id")
}

pub fn module(emu: &Emu, hmod: u32) -> Option<&ModuleInfo> {
    let _ = (emu, hmod);
    todo!("loader::module")
}

pub fn main_module(emu: &Emu) -> Option<&ModuleInfo> {
    let _ = emu;
    todo!("loader::main_module")
}

/// "plugina.dll+0x1234", "coredll.dll!CreateFileW" for thunks, else "0x...".
pub fn describe_address(emu: &Emu, addr: u32) -> String {
    let _ = (emu, addr);
    todo!("loader::describe_address")
}
