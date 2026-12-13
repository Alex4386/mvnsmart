//! Host DLLs: DLLs a device has that are not part of CE (OEM drivers and libraries in its ROM), supplied by the
//! device profile (Config::host_dlls) in one of two forms:
//! - Image: the real DLL file. It is placed in \Windows at startup and loads like any other DLL.
//! - Plugin: exports implemented by the embedder (JavaScript or WebAssembly functions in the browser host). The loader
//!   falls back to such a DLL when the name is not found on disk, as a pseudo-module whose exports are thunks that
//!   call `HostDlls::call` synchronously.

use crate::api::{ApiCall, ApiResult, ApiTable};
use crate::emu::Emu;
use crate::mem;
use crate::platform::LogLevel;

/// ERROR_PROC_NOT_FOUND: the host does not implement the export.
const ERROR_PROC_NOT_FOUND: u32 = 127;
/// Words passed to a plugin export: R0..R3 and the first stack words (the callee's arity is unknown).
pub const HOST_CALL_ARGS: usize = 8;
const LOG_SRC: &str = "hostdll";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostDll {
    /// Lower-case file name with an extension, e.g. "oem.dll".
    pub name: String,
    pub kind: HostDllKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostDllKind {
    /// The DLL file's bytes.
    Image(Vec<u8>),
    /// Names of the exports the embedder implements.
    Plugin(Vec<String>),
}

/// Guest memory, as seen by a plugin call. Both return false if any byte is unmapped (or not writable).
pub trait GuestMem {
    fn read(&mut self, addr: u32, out: &mut [u8]) -> bool;
    fn write(&mut self, addr: u32, data: &[u8]) -> bool;
}

/// What a plugin export returned: R0, and the thread's last error if the plugin set one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HostCallResult {
    pub ret: u32,
    pub last_error: Option<u32>,
}

/// Runs plugin exports (set with `Emu::set_host_dlls`). Separate from Platform so a call can use guest memory, which
/// may page in mapped files through the Platform, while it runs.
pub trait HostDlls {
    /// Runs export `name` of plugin DLL `dll` synchronously. None if the host does not implement it.
    fn call(&mut self, dll: &str, name: &str, args: &[u32; HOST_CALL_ARGS], mem: &mut dyn GuestMem) -> Option<HostCallResult>;
}

/// Normalizes a DLL file name: lower-case, ".dll" added when there is no extension. None if it is not a bare name.
pub fn normalize_name(name: &str) -> Option<String> {
    let n = name.trim().to_ascii_lowercase();
    if n.is_empty() || n.contains(['\\', '/', ':']) {
        return None;
    }
    Some(if n.contains('.') { n } else { format!("{n}.dll") })
}

fn intern(s: &str) -> &'static str {
    Box::leak(s.to_string().into_boxed_str())
}

/// Registers every plugin export; returns the interned names of the plugin DLLs (the loader's fallback list).
pub fn register(t: &mut ApiTable, dlls: &[HostDll]) -> Vec<&'static str> {
    let mut names = Vec::new();
    for d in dlls {
        let HostDllKind::Plugin(exports) = &d.kind else { continue };
        let dll = intern(&d.name);
        for e in exports {
            if t.get(dll, e).is_none() {
                t.def(dll, intern(e), call);
            }
        }
        names.push(dll);
    }
    names
}

/// Guest memory over the emulator (no fault side effects).
struct EmuMem<'a> {
    emu: &'a mut Emu,
}

impl GuestMem for EmuMem<'_> {
    fn read(&mut self, addr: u32, out: &mut [u8]) -> bool {
        if !mem::is_accessible(self.emu, addr, out.len(), false) {
            return false;
        }
        mem::read_into(self.emu, addr, out);
        true
    }
    fn write(&mut self, addr: u32, data: &[u8]) -> bool {
        if !mem::is_accessible(self.emu, addr, data.len(), true) {
            return false;
        }
        mem::write(self.emu, addr, data);
        true
    }
}

/// The handler of every plugin export.
fn call(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let mut args = [0u32; HOST_CALL_ARGS];
    for (i, a) in args.iter_mut().enumerate() {
        *a = c.arg(emu, i);
    }
    let r = match emu.host_dlls.take() {
        Some(mut host) => {
            let r = host.call(c.dll, c.name, &args, &mut EmuMem { emu });
            emu.host_dlls = Some(host);
            r
        }
        None => None,
    };
    match r {
        Some(r) => {
            if let Some(e) = r.last_error {
                c.set_last_error(emu, e);
            }
            ApiResult::Ret(r.ret)
        }
        None => {
            emu.log(LogLevel::Warn, LOG_SRC, &format!("{}!{} is not implemented by the host", c.dll, c.name));
            c.set_last_error(emu, ERROR_PROC_NOT_FOUND);
            ApiResult::Ret(0)
        }
    }
}

/// Puts the image-form host DLLs into \Windows (called once the file system exists).
pub fn install_images(emu: &mut Emu) {
    let images: Vec<(String, Vec<u8>)> = emu
        .cfg
        .host_dlls
        .iter()
        .filter_map(|d| match &d.kind {
            HostDllKind::Image(b) => Some((d.name.clone(), b.clone())),
            HostDllKind::Plugin(_) => None,
        })
        .collect();
    for (name, bytes) in images {
        if !crate::fs::write_windows_file(emu, &name, &bytes) {
            emu.log(LogLevel::Error, LOG_SRC, &format!("cannot place {name} in \\Windows"));
        }
    }
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 (padding optional, whitespace ignored).
pub fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for ch in s.bytes().filter(|b| !b.is_ascii_whitespace()) {
        if ch == b'=' {
            break;
        }
        let v = B64.iter().position(|&b| b == ch)? as u32;
        acc = acc << 6 | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

pub fn base64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |a, (i, &b)| a | (b as u32) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(B64[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}
