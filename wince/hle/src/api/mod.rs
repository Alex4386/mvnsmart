//! HLE call plumbing shared by every module: the API table, the per-call context and results.
//! Owner: loader agent (may add helpers; must not change the signatures below).

pub mod ordinals;
pub mod ordinals_mangled;

use crate::emu::Emu;

/// Export name for (dll, ordinal): `ordinals::ordinal_name`, then the C++-mangled exports (operator new/delete,
/// type_info, ...) that the generated table lacks. Use this instead of `ordinals::ordinal_name`.
pub fn export_name(dll: &str, ordinal: u16) -> Option<&'static str> {
    ordinals::ordinal_name(dll, ordinal).or_else(|| {
        let (_, t) = ordinals_mangled::MANGLED_ORDINAL_TABLES.iter().find(|(d, _)| d.eq_ignore_ascii_case(dll))?;
        t.binary_search_by_key(&ordinal, |e| e.0).ok().map(|i| t[i].1)
    })
}

/// True if `name` is a known export of HLE DLL `dll` (lower-case with ".dll") in the ordinal tables.
pub fn is_known_export(dll: &str, name: &str) -> bool {
    ordinals::ORDINAL_TABLES
        .iter()
        .chain(ordinals_mangled::MANGLED_ORDINAL_TABLES)
        .any(|(d, t)| d.eq_ignore_ascii_case(dll) && t.iter().any(|(_, n)| *n == name))
}
use crate::kernel::ThreadId;
use std::collections::HashMap;

/// An HLE implementation. Read arguments with `c.arg(emu, i)`.
pub type ApiFn = fn(&mut Emu, &mut ApiCall) -> ApiResult;

/// A predicate the scheduler polls while a thread is blocked. Capture plain data (handles, ids) only.
pub type WaitPred = Box<dyn Fn(&Emu) -> bool>;

pub struct WaitSpec {
    /// Wake when this returns true. None = wake only on timeout.
    pub until: Option<WaitPred>,
    /// Wake after this many ms even if `until` is still false. None = no timeout.
    pub timeout_ms: Option<u32>,
}

pub enum ApiResult {
    /// R0 = value.
    Ret(u32),
    /// R0 = lo, R1 = hi (doubles, __int64).
    Ret64(u32, u32),
    /// void: R0 = 0.
    Void,
    /// Suspend the thread; the trap re-executes when it wakes, with `retry + 1` and `timed_out` set.
    /// Implementations must therefore be idempotent until they commit.
    Block(WaitSpec),
    /// The implementation already set PC and registers (longjmp, ExitThread, ...).
    NoReturn,
}

impl ApiResult {
    pub fn bool(b: bool) -> ApiResult {
        ApiResult::Ret(b as u32)
    }
    pub fn f64(v: f64) -> ApiResult {
        let b = v.to_bits();
        ApiResult::Ret64(b as u32, (b >> 32) as u32)
    }
    pub fn f32(v: f32) -> ApiResult {
        ApiResult::Ret(v.to_bits())
    }
}

/// Context of one HLE invocation.
pub struct ApiCall {
    pub dll: &'static str,
    pub name: &'static str,
    pub tid: ThreadId,
    /// 0 on the first invocation, +1 on each re-invocation after Block.
    pub retry: u32,
    /// The re-invocation happened because the WaitSpec timeout elapsed.
    pub timed_out: bool,
    /// SP at the time of the call (stack arguments start here).
    pub sp: u32,
    /// R0..R3 at the time of the call.
    pub regs: [u32; 4],
}

impl ApiCall {
    /// i-th 32-bit argument word: R0..R3, then [SP + 4*(i-4)].
    pub fn arg(&self, emu: &mut Emu, i: usize) -> u32 {
        if i < 4 { self.regs[i] } else { crate::mem::r32(emu, self.sp.wrapping_add(4 * (i as u32 - 4))) }
    }
    pub fn arg_i(&self, emu: &mut Emu, i: usize) -> i32 {
        self.arg(emu, i) as i32
    }
    /// A double in words i (low) and i+1 (high). WinCE ARM does not align doubles to an even word.
    pub fn arg_f64(&self, emu: &mut Emu, i: usize) -> f64 {
        let lo = self.arg(emu, i) as u64;
        let hi = self.arg(emu, i + 1) as u64;
        f64::from_bits(lo | (hi << 32))
    }
    pub fn arg_f32(&self, emu: &mut Emu, i: usize) -> f32 {
        f32::from_bits(self.arg(emu, i))
    }
    pub fn set_last_error(&self, emu: &mut Emu, code: u32) {
        crate::kernel::set_last_error(emu, self.tid, code);
    }
}

#[derive(Clone, Copy)]
pub struct ApiDef {
    pub dll: &'static str,
    pub name: &'static str,
    pub func: ApiFn,
}

/// All HLE exports, keyed by (lower-case dll with ".dll", export name).
#[derive(Default)]
pub struct ApiTable {
    map: HashMap<(&'static str, &'static str), ApiDef>,
}

impl ApiTable {
    /// Registers an export. Panics on duplicates: every API has exactly one owner (docs/api-owners.md).
    pub fn def(&mut self, dll: &'static str, name: &'static str, func: ApiFn) {
        let prev = self.map.insert((dll, name), ApiDef { dll, name, func });
        assert!(prev.is_none(), "duplicate HLE definition {dll}!{name}");
    }
    pub fn get(&self, dll: &str, name: &str) -> Option<ApiDef> {
        self.map.get(&(dll, name)).copied().or_else(|| {
            // Keys are &'static str; fall back to a scan for borrowed lookups.
            self.map.values().find(|d| d.dll == dll && d.name == name).copied()
        })
    }
    pub fn len(&self) -> usize {
        self.map.len()
    }
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
    pub fn iter(&self) -> impl Iterator<Item = &ApiDef> {
        self.map.values()
    }
}

/// DLLs implemented in HLE: no guest image is loaded for them.
pub const HLE_DLLS: &[&str] = &["coredll.dll", "commctrl.dll", "ws2.dll", "winsock.dll", "aygshell.dll", "gpsapi.dll"];

/// Registers every module's APIs. Called once by `Emu::new`.
pub fn register_all(t: &mut ApiTable) {
    crate::loader::register(t);
    crate::kernel::register(t);
    crate::fs::register(t);
    crate::gwes::user::register(t);
    crate::gwes::gdi::register(t);
    crate::crt::register(t);
    crate::gps::register(t);
}
