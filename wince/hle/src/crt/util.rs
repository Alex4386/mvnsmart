//! Shared helpers of the crt module: registration, guest strings, CPU registers.

use super::constants::MAX_GUEST_STR;
use crate::api::{ApiFn, ApiTable};
use crate::emu::Emu;
use crate::mem;
use wince_core::abi::{CPSR_T, ST_CPSR, ST_R0};

pub const DLL: &str = "coredll.dll";

pub fn def(t: &mut ApiTable, name: &'static str, f: ApiFn) {
    t.def(DLL, name, f);
}

/// Bytes of the NUL-terminated narrow string at `addr` (without the NUL), at most `max` bytes.
pub fn astr_bytes(emu: &mut Emu, addr: u32, max: Option<usize>) -> Vec<u8> {
    let max = max.unwrap_or(MAX_GUEST_STR).min(MAX_GUEST_STR);
    let mut v = Vec::new();
    let mut a = addr;
    while v.len() < max {
        let b = mem::r8(emu, a) as u8;
        if b == 0 || emu.kernel.pending_fault.is_some() {
            break;
        }
        v.push(b);
        a = a.wrapping_add(1);
    }
    v
}

/// Units of the NUL-terminated UTF-16 string at `addr` (without the NUL), at most `max` units.
pub fn wstr_units(emu: &mut Emu, addr: u32, max: Option<usize>) -> Vec<u16> {
    let max = max.unwrap_or(MAX_GUEST_STR).min(MAX_GUEST_STR);
    let mut v = Vec::new();
    let mut a = addr;
    while v.len() < max {
        let u = mem::r16(emu, a) as u16;
        if u == 0 || emu.kernel.pending_fault.is_some() {
            break;
        }
        v.push(u);
        a = a.wrapping_add(2);
    }
    v
}

pub fn write_units(emu: &mut Emu, addr: u32, units: &[u16]) {
    let bytes: Vec<u8> = units.iter().flat_map(|u| u.to_le_bytes()).collect();
    mem::write(emu, addr, &bytes);
}

// ── CPU registers ──
// The core keeps the canonical register file in its shared state block (loaded by `run`); `Core::r` mirrors it
// between runs. We read the state block and write both so the change survives whichever copy the kernel resumes from.

pub fn reg(emu: &Emu, i: usize) -> u32 {
    emu.core.mem.state_get(ST_R0 + i)
}

pub fn set_reg(emu: &mut Emu, i: usize, v: u32) {
    emu.core.r[i] = v;
    emu.core.mem.state_set(ST_R0 + i, v);
}

/// Jumps to `target` on return from the HLE call: bit 0 selects Thumb (BX semantics).
pub fn branch_exchange(emu: &mut Emu, target: u32) {
    let thumb = target & 1 != 0;
    let cpsr = emu.core.mem.state_get(ST_CPSR);
    let cpsr = if thumb { cpsr | CPSR_T } else { cpsr & !CPSR_T };
    emu.core.mem.state_set(ST_CPSR, cpsr);
    emu.core.set_cpsr(cpsr);
    set_reg(emu, 15, target & !1);
}
