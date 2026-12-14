//! Module manager: DLL search, image placement and mapping, import binding, refcounts, DllMain, unloading.

use super::constants::*;
use super::exports::{ExportTarget, Exports, ImportDll, ImportRef, parse_exports, parse_imports, split_forwarder};
use super::{ModuleInfo, ProcName, pe, thunks, vm};
use crate::api::{self, HLE_DLLS};
use crate::emu::Emu;
use crate::platform::LogLevel;
use crate::{fs, kernel};

pub struct Module {
    pub info: ModuleInfo,
    pub refcount: u32,
    pub exports: Exports,
    /// Modules this one holds a reference on (static imports and forwarder targets), released on unload.
    pub deps: Vec<u32>,
    /// Imports not bound yet (Some until binding; data-file loads keep them).
    pub pending_imports: Option<Vec<ImportDll>>,
    /// DllMain(PROCESS_ATTACH) succeeded.
    pub attached: bool,
    /// False after DisableThreadLibraryCalls.
    pub thread_calls: bool,
    /// A DLL with an entry point (DllMain is called).
    pub call_entry: bool,
    pub hle: bool,
    /// Never unloaded (coredll).
    pub pinned: bool,
    /// Load sequence number (DLL_THREAD_* notification order).
    pub seq: u32,
}

/// A failed load: a Win32 error code and a message for the log.
#[derive(Debug)]
pub struct LoadErr {
    pub code: u32,
    pub msg: String,
}

impl LoadErr {
    fn new(code: u32, msg: impl Into<String>) -> LoadErr {
        LoadErr { code, msg: msg.into() }
    }
}

/// Modules newly loaded during one top-level load, in dependency (post) order.
#[derive(Default)]
pub struct LoadCtx {
    pub order: Vec<u32>,
}

pub fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// The directory part of a CE path ("" for files in the root).
pub fn dir_of(path: &str) -> &str {
    path.rfind(['\\', '/']).map_or("", |i| &path[..i])
}

/// Appends ".dll" when the file name has no extension (LoadLibrary's default extension). A trailing '.' means
/// "no extension" and is dropped instead.
pub fn with_dll_ext(name: &str) -> String {
    if let Some(stem) = name.strip_suffix('.') {
        return stem.to_string();
    }
    if file_name(name).contains('.') { name.to_string() } else { format!("{name}.dll") }
}

/// True if module file name `module` (lower-case, with extension) is what `query` names, with or without ".dll".
pub fn name_matches(module: &str, query: &str) -> bool {
    let q = file_name(query).to_lowercase();
    if let Some(stem) = q.strip_suffix('.') {
        // "foo." names exactly "foo": the trailing dot suppresses the default ".dll".
        return module == stem;
    }
    module == q || module.strip_suffix(".dll") == Some(q.as_str())
}

/// The HLE DLL `name` stands for, if any.
pub fn hle_dll(name: &str) -> Option<&'static str> {
    HLE_DLLS.iter().copied().find(|d| name_matches(d, name))
}

/// The host DLL (Config::host_dlls) `name` stands for, if any. Only a bare name or a path's file name counts.
pub fn host_dll(emu: &Emu, name: &str) -> Option<&'static str> {
    let file = file_name(&name.replace('/', "\\")).to_string();
    emu.loader.host_dlls.iter().copied().find(|d| name_matches(d, &file))
}

/// Fake HMODULE of an HLE or host DLL: built-in ones first, then Config::host_dlls in order.
fn pseudo_handle(emu: &Emu, dll: &str) -> Option<u32> {
    let i = HLE_DLLS.iter().position(|d| *d == dll).or_else(|| emu.loader.host_dlls.iter().position(|d| *d == dll).map(|j| HLE_DLLS.len() + j))?;
    Some(HLE_HANDLE_BASE + i as u32 * HLE_HANDLE_STRIDE)
}

pub fn hle_handle(dll: &str) -> Option<u32> {
    HLE_DLLS.iter().position(|d| *d == dll).map(|i| HLE_HANDLE_BASE + i as u32 * HLE_HANDLE_STRIDE)
}

fn next_seq(emu: &mut Emu) -> u32 {
    emu.loader.seq += 1;
    emu.loader.seq
}

/// Takes a reference on an HLE or host DLL (creating its pseudo-module) and returns its fake HMODULE.
pub fn ensure_hle(emu: &mut Emu, dll: &'static str, pinned: bool) -> u32 {
    let h = pseudo_handle(emu, dll).expect("HLE or host DLL");
    if let Some(m) = emu.loader.modules.get_mut(&h) {
        m.refcount += 1;
        m.pinned |= pinned;
        return h;
    }
    let seq = next_seq(emu);
    let info = ModuleInfo {
        base: h,
        size: 0,
        name: dll.to_string(),
        path: format!("{WINDOWS_DIR}\\{dll}"),
        entry: 0,
        is_exe: false,
        resource_rva: 0,
        resource_size: 0,
    };
    let m = Module {
        info,
        refcount: 1,
        exports: Exports::default(),
        deps: Vec::new(),
        pending_imports: None,
        attached: false,
        thread_calls: false,
        call_entry: false,
        hle: true,
        pinned,
        seq,
    };
    emu.loader.modules.insert(h, m);
    h
}

/// A loaded module whose file name matches `name` (with or without ".dll").
pub fn find_loaded(emu: &Emu, name: &str) -> Option<u32> {
    emu.loader.modules.values().find(|m| name_matches(&m.info.name, name)).map(|m| m.info.base)
}

/// The module whose mapped image contains `addr`.
pub fn module_at(emu: &Emu, addr: u32) -> Option<&Module> {
    let (_, m) = emu.loader.modules.range(..=addr).next_back()?;
    (!m.hle && addr < m.info.base.wrapping_add(m.info.size)).then_some(m)
}

/// Finds `path` case-insensitively; returns it with the file name's on-disk spelling.
fn find_file(emu: &mut Emu, path: &str) -> Option<String> {
    let (dir, name) = (dir_of(path), file_name(path));
    if let Some(entries) = fs::list(emu, if dir.is_empty() { "\\" } else { dir }) {
        let lname = name.to_lowercase();
        if let Some(e) = entries.iter().find(|e| !e.is_dir && e.name.to_lowercase() == lname) {
            return Some(format!("{dir}\\{}", e.name));
        }
    }
    fs::stat(emu, path).filter(|s| !s.is_dir).map(|_| path.to_string())
}

/// DLL search: an explicit path as given; a bare name in the exe's directory, the importer's directory,
/// \Windows, then the root.
pub fn search(emu: &mut Emu, name: &str, importer_dir: Option<&str>) -> Option<String> {
    let name = with_dll_ext(&name.replace('/', "\\"));
    if name.contains('\\') {
        let p = fs::normalize(&name);
        return find_file(emu, &p);
    }
    let mut dirs: Vec<String> = Vec::new();
    if let Some(exe) = emu.loader.exe.and_then(|b| emu.loader.modules.get(&b)) {
        dirs.push(dir_of(&exe.info.path).to_string());
    }
    if let Some(d) = importer_dir {
        dirs.push(d.to_string());
    }
    dirs.push(WINDOWS_DIR.to_string());
    dirs.push(String::new());
    let mut seen: Vec<String> = Vec::new();
    for d in dirs {
        let key = d.to_lowercase();
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        if let Some(p) = find_file(emu, &format!("{d}\\{name}")) {
            return Some(p);
        }
    }
    None
}

/// First 64 KiB-aligned free range of `size` bytes in the DLL region.
fn alloc_dll_base(emu: &Emu, size: u32) -> Option<u32> {
    let mut c = DLL_REGION_START;
    while c as u64 + size as u64 <= DLL_REGION_END as u64 {
        match vm::first_used(emu, c, size) {
            None => return Some(c),
            Some(p) => c = pe::align_up(p + 1, DLL_ALIGN),
        }
    }
    None
}

fn choose_base(emu: &Emu, pe: &pe::PeFile, is_exe: bool) -> Result<u32, String> {
    let size = pe.mapped_size();
    let b = pe.image_base;
    let preferred_ok =
        b >= IMAGE_MIN_ADDR && b & (DLL_ALIGN - 1) == 0 && (b as u64 + size as u64) <= 0xF000_0000 && vm::is_free(emu, b, size);
    if is_exe && preferred_ok && b as u64 + size as u64 <= DLL_REGION_START as u64 {
        return Ok(b);
    }
    if pe.relocatable() {
        return alloc_dll_base(emu, size).ok_or_else(|| format!("no free 0x{size:X}-byte range in the DLL region"));
    }
    if preferred_ok {
        return Ok(b);
    }
    Err(format!("cannot place the image at its preferred base 0x{b:08X} (size 0x{size:X}): the range is unavailable and the image has no relocations"))
}

/// Parses, places, relocates and maps an image, registers it (refcount 1) and, with `resolve`, binds its imports.
pub fn load_image(emu: &mut Emu, bytes: &[u8], path: &str, is_exe: bool, ctx: &mut LoadCtx, resolve: bool) -> Result<u32, LoadErr> {
    let name = file_name(path).to_lowercase();
    let bad = |e: String| LoadErr::new(ERROR_BAD_EXE_FORMAT, format!("{name}: {e}"));
    let pe = pe::parse(bytes).map_err(bad)?;
    if is_exe && pe.is_dll() {
        return Err(bad("is a DLL, not an executable".into()));
    }
    let mut img = pe::build_image(bytes, &pe).map_err(bad)?;
    let base = choose_base(emu, &pe, is_exe).map_err(|e| LoadErr::new(ERROR_MOD_NOT_FOUND, format!("{name}: {e}")))?;
    let st = pe::apply_relocations(&mut img, &pe, base).map_err(bad)?;
    for (ty, rva) in st.unsupported.iter().take(16) {
        emu.log(LogLevel::Warn, LOG_SRC, &format!("{name}: unsupported relocation type {ty} at rva 0x{rva:X} ignored"));
    }
    apply_patches(emu, &name, &mut img, pe.image_base);
    let exports = parse_exports(&img, pe.dir(IMAGE_DIRECTORY_ENTRY_EXPORT));
    let imports = parse_imports(&img, pe.dir(IMAGE_DIRECTORY_ENTRY_IMPORT)).map_err(bad)?;
    let prot = pe::page_protections(&pe);
    vm::map_image(emu, base, &img, &prot).map_err(|e| LoadErr::new(ERROR_MOD_NOT_FOUND, format!("{name}: {e}")))?;
    drop(img);
    let res = pe.dir(IMAGE_DIRECTORY_ENTRY_RESOURCE);
    let info = ModuleInfo {
        base,
        size: pe.mapped_size(),
        name: name.clone(),
        path: path.to_string(),
        entry: if pe.entry_rva != 0 { base.wrapping_add(pe.entry_rva) } else { 0 },
        is_exe,
        resource_rva: res.rva,
        resource_size: res.size,
    };
    let seq = next_seq(emu);
    let call_entry = !is_exe && pe.is_dll() && pe.entry_rva != 0;
    let m = Module {
        info,
        refcount: 1,
        exports,
        deps: Vec::new(),
        pending_imports: Some(imports),
        attached: false,
        thread_calls: true,
        call_entry,
        hle: false,
        pinned: false,
        seq,
    };
    emu.loader.modules.insert(base, m);
    if is_exe {
        emu.loader.exe = Some(base);
    }
    emu.log(LogLevel::Info, LOG_SRC, &format!("loaded {path} at 0x{base:08X} (0x{:X} bytes)", pe.mapped_size()));
    if resolve {
        bind_imports(emu, base, ctx);
        ctx.order.push(base);
    }
    Ok(base)
}

/// Applies the profile's binary patches for this module to its relocated image, logging each outcome.
fn apply_patches(emu: &mut Emu, name: &str, img: &mut [u8], image_base: u32) {
    use crate::patch::Outcome;
    let mut log = Vec::new();
    for p in emu.cfg.patches.iter().filter(|p| p.module == name) {
        log.push(match p.apply(img, image_base) {
            Outcome::Applied { rva } => (LogLevel::Info, format!("{name}: patch \"{}\" applied at rva 0x{rva:X} ({} bytes)", p.name, p.bytes.len())),
            Outcome::OutOfRange => (LogLevel::Warn, format!("{name}: patch \"{}\" is outside the image: skipped", p.name)),
            Outcome::Mismatch { rva, found } => {
                let hex: String = found.iter().map(|b| format!("{b:02x}")).collect();
                (LogLevel::Warn, format!("{name}: patch \"{}\" skipped: expected bytes not found at rva 0x{rva:X} (found {hex})", p.name))
            }
        });
    }
    for (level, text) in log {
        emu.log(level, LOG_SRC, &text);
    }
}

/// Loads (or references) a module by name or path. Already-loaded modules match by file name.
pub fn load_by_name(emu: &mut Emu, name: &str, importer_dir: Option<&str>, ctx: &mut LoadCtx, resolve: bool) -> Result<u32, LoadErr> {
    // gpsapi.dll exists only on devices with the GPS Intermediate Driver (Config::gps.api).
    if let Some(dll) = hle_dll(name).filter(|d| *d != GPSAPI_DLL || emu.cfg.gps.api) {
        return Ok(ensure_hle(emu, dll, false));
    }
    if let Some(h) = find_loaded(emu, name) {
        let m = emu.loader.modules.get_mut(&h).expect("found");
        if !m.info.is_exe {
            m.refcount += 1;
        }
        if resolve && m.pending_imports.is_some() {
            bind_imports(emu, h, ctx);
            ctx.order.push(h);
        }
        return Ok(h);
    }
    let Some(path) = search(emu, name, importer_dir) else {
        // Not on disk: a DLL the embedder implements (an OEM DLL of the device), if configured.
        if let Some(dll) = host_dll(emu, name) {
            return Ok(ensure_hle(emu, dll, false));
        }
        return Err(LoadErr::new(ERROR_MOD_NOT_FOUND, format!("{name} not found")));
    };
    let bytes = fs::read_all(emu, &path).ok_or_else(|| LoadErr::new(ERROR_MOD_NOT_FOUND, format!("cannot read {path}")))?;
    load_image(emu, &bytes, &path, false, ctx, resolve)
}

/// The export name an import stands for, for thunks of HLE or missing DLLs.
pub fn fallback_name(dll: &str, what: &ImportRef) -> String {
    match what {
        ImportRef::Name(n) => n.clone(),
        ImportRef::Ordinal(o) => api::export_name(dll, *o).map_or_else(|| format!("#{o}"), str::to_string),
    }
}

/// True if an HLE DLL really exports `name` (registered, or listed in its ordinal table).
fn hle_exports(emu: &Emu, dll: &str, name: &str) -> bool {
    emu.api.get(dll, name).is_some() || api::is_known_export(dll, name)
}

/// Resolves an export of module `h`. For HLE DLLs, `strict` limits the answer to real exports (GetProcAddress);
/// otherwise every name gets a thunk (imports). Forwarder targets are loaded and recorded in `deps`.
pub fn resolve_export(emu: &mut Emu, h: u32, what: ProcName, ctx: &mut LoadCtx, deps: &mut Vec<u32>, depth: u32, strict: bool) -> Option<u32> {
    let m = emu.loader.modules.get(&h)?;
    if m.hle {
        let dll = m.info.name.clone();
        let name = match what {
            ProcName::Name(n) => n.to_string(),
            ProcName::Ordinal(o) => match api::export_name(&dll, o) {
                Some(n) => n.to_string(),
                None if strict => return None,
                None => format!("#{o}"),
            },
        };
        if strict && !hle_exports(emu, &dll, &name) {
            return None;
        }
        return Some(thunks::thunk_for(emu, &dll, &name));
    }
    match m.exports.lookup(what)?.clone() {
        ExportTarget::Rva(r) => Some(h.wrapping_add(r)),
        ExportTarget::Forward(s) => {
            let dir = dir_of(&m.info.path).to_string();
            let mname = m.info.name.clone();
            let (dll, target) = split_forwarder(&s)?;
            if depth >= MAX_FORWARD_DEPTH {
                emu.log(LogLevel::Error, LOG_SRC, &format!("{mname}: forwarder chain too long at {s}"));
                return None;
            }
            let t = match load_by_name(emu, &dll, Some(&dir), ctx, true) {
                Ok(t) => t,
                Err(e) => {
                    emu.log(LogLevel::Error, LOG_SRC, &format!("{mname}: forwarder {s}: {}", e.msg));
                    return None;
                }
            };
            deps.push(t);
            resolve_export(emu, t, target.as_proc(), ctx, deps, depth + 1, strict)
        }
    }
}

/// Binds the pending imports of module `base`, loading its dependencies depth-first.
pub fn bind_imports(emu: &mut Emu, base: u32, ctx: &mut LoadCtx) {
    let Some(m) = emu.loader.modules.get_mut(&base) else { return };
    let Some(imports) = m.pending_imports.take() else { return };
    let dir = dir_of(&m.info.path).to_string();
    let mname = m.info.name.clone();
    let mut deps = Vec::new();
    for imp in imports {
        let dll_lc = with_dll_ext(&imp.dll.to_lowercase());
        let h = match load_by_name(emu, &imp.dll, Some(&dir), ctx, true) {
            Ok(h) => {
                deps.push(h);
                Some(h)
            }
            Err(e) => {
                emu.log(LogLevel::Error, LOG_SRC, &format!("{mname}: cannot load {}: {}; its imports are bound to stubs", imp.dll, e.msg));
                if !emu.loader.missing_dlls.contains(&dll_lc) {
                    emu.loader.missing_dlls.push(dll_lc.clone());
                }
                None
            }
        };
        for e in &imp.entries {
            let addr = h.and_then(|h| resolve_export(emu, h, e.what.as_proc(), ctx, &mut deps, 0, false));
            let addr = match addr {
                Some(a) => a,
                None => {
                    let n = fallback_name(&dll_lc, &e.what);
                    if h.is_some() {
                        emu.log(LogLevel::Error, LOG_SRC, &format!("{mname}: unresolved import {dll_lc}!{n}"));
                    }
                    thunks::thunk_for(emu, &dll_lc, &n)
                }
            };
            if !vm::poke32(emu, base.wrapping_add(e.iat_rva), addr) {
                emu.log(LogLevel::Error, LOG_SRC, &format!("{mname}: IAT slot at rva 0x{:X} is not mapped", e.iat_rva));
            }
        }
    }
    adopt_deps(emu, base, deps);
}

/// Records the references in `deps`, taken on behalf of module `h`, in its dependency list. A reference on `h`
/// itself (a self-import or self-forwarder) or a second one on a module `h` already depends on is dropped again:
/// the first would keep `h` loaded forever, the second would make the list grow on every GetProcAddress.
pub fn adopt_deps(emu: &mut Emu, h: u32, deps: Vec<u32>) {
    for d in deps {
        let keep = d != h && emu.loader.modules.get(&h).is_some_and(|m| !m.deps.contains(&d));
        if keep {
            if let Some(m) = emu.loader.modules.get_mut(&h) {
                m.deps.push(d);
            }
        } else {
            release(emu, d);
        }
    }
}

/// Calls DllMain(PROCESS_ATTACH) of each module in `order` that has not been attached. Err(base) on the first
/// that returns FALSE (it is marked attached so unloading sends it PROCESS_DETACH, as Windows does).
pub fn run_attach(emu: &mut Emu, order: &[u32]) -> Result<(), u32> {
    for &h in order {
        let Some(m) = emu.loader.modules.get_mut(&h) else { continue };
        if !m.call_entry || m.attached || m.pending_imports.is_some() {
            continue;
        }
        m.attached = true;
        let entry = m.info.entry;
        if kernel::call_guest(emu, entry, &[h, DLL_PROCESS_ATTACH, 0]) == 0 {
            return Err(h);
        }
    }
    Ok(())
}

/// Drops one reference; unloads (DllMain(PROCESS_DETACH), unmap, release dependencies) at zero.
/// The exe and pinned modules are never unloaded. False if `h` is not a module.
pub fn release(emu: &mut Emu, h: u32) -> bool {
    let Some(m) = emu.loader.modules.get_mut(&h) else { return false };
    if m.info.is_exe || (m.pinned && m.refcount <= 1) {
        return true;
    }
    m.refcount = m.refcount.saturating_sub(1);
    if m.refcount > 0 {
        return true;
    }
    if m.attached {
        m.attached = false;
        let entry = m.info.entry;
        kernel::call_guest(emu, entry, &[h, DLL_PROCESS_DETACH, 0]);
    }
    let Some(m) = emu.loader.modules.remove(&h) else { return true };
    if !m.hle {
        vm::unmap(emu, h, m.info.size);
        emu.log(LogLevel::Info, LOG_SRC, &format!("unloaded {}", m.info.path));
    }
    for d in m.deps {
        release(emu, d);
    }
    true
}
