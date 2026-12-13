//! HLE thunks: one 4-byte slot per (dll, export) in PTE_TRAP pages at THUNK_BASE, and the fallback for exports
//! nobody implements.

use super::constants::*;
use super::vm;
use crate::api::{ApiCall, ApiDef, ApiResult};
use crate::emu::Emu;
use crate::platform::LogLevel;
use std::collections::{HashMap, HashSet};
use wince_core::abi::{PAGE_MASK, PTE_EXEC, PTE_PRESENT, PTE_TRAP};

struct Thunk {
    dll: &'static str,
    name: &'static str,
    def: Option<ApiDef>,
}

#[derive(Default)]
pub struct ThunkTable {
    by_key: HashMap<(String, String), u32>,
    entries: Vec<Thunk>,
    /// "dll!name" of fallbacks that already logged.
    warned: HashSet<String>,
}

fn intern(s: &str) -> &'static str {
    Box::leak(s.to_string().into_boxed_str())
}

/// The thunk address of (dll, name). `dll` is matched case-insensitively ("COREDLL.dll" == "coredll.dll").
pub fn thunk_for(emu: &mut Emu, dll: &str, name: &str) -> u32 {
    let dll_lc = dll.to_ascii_lowercase();
    let key = (dll_lc, name.to_string());
    if let Some(&i) = emu.loader.thunks.by_key.get(&key) {
        return THUNK_BASE + i * THUNK_STRIDE;
    }
    let idx = emu.loader.thunks.entries.len() as u32;
    let addr = THUNK_BASE + idx * THUNK_STRIDE;
    if addr >= THUNK_LIMIT {
        emu.log(LogLevel::Error, LOG_SRC, &format!("thunk area exhausted at {}!{name}", key.0));
        return 0;
    }
    if addr & PAGE_MASK == 0 && !vm::map_page(emu, addr, PTE_PRESENT | PTE_EXEC | PTE_TRAP) {
        emu.log(LogLevel::Error, LOG_SRC, "out of memory mapping a thunk page");
        return 0;
    }
    let def = emu.api.get(&key.0, name);
    let (sdll, sname) = match def {
        Some(d) => (d.dll, d.name),
        None => (intern(&key.0), intern(name)),
    };
    emu.loader.thunks.entries.push(Thunk { dll: sdll, name: sname, def });
    emu.loader.thunks.by_key.insert(key, idx);
    addr
}

fn index_of(addr: u32) -> Option<usize> {
    if !(THUNK_BASE..THUNK_LIMIT).contains(&addr) || !(addr - THUNK_BASE).is_multiple_of(THUNK_STRIDE) {
        return None;
    }
    Some(((addr - THUNK_BASE) / THUNK_STRIDE) as usize)
}

/// (dll, name) behind a thunk address.
pub fn thunk_name(emu: &Emu, addr: u32) -> Option<(&'static str, &'static str)> {
    let t = emu.loader.thunks.entries.get(index_of(addr)?)?;
    Some((t.dll, t.name))
}

/// The ApiDef a thunk runs: the registered implementation or the "unimplemented" fallback.
pub fn api_for_thunk(emu: &Emu, addr: u32) -> Option<ApiDef> {
    let t = emu.loader.thunks.entries.get(index_of(addr)?)?;
    Some(t.def.or_else(|| emu.api.get(t.dll, t.name)).unwrap_or(ApiDef { dll: t.dll, name: t.name, func: unimplemented }))
}

/// Runs for an export with no HLE implementation: logs once per export and returns 0.
pub fn unimplemented(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let key = format!("{}!{}", c.dll, c.name);
    if emu.loader.thunks.warned.insert(key.clone()) {
        emu.log(LogLevel::Warn, LOG_SRC, &format!("unimplemented {key}"));
    }
    ApiResult::Ret(0)
}
