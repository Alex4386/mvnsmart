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

/// First chunk (in units) read when scanning a guest string; chunks grow 4x up to the rest of the page.
const STR_CHUNK: usize = 64;

/// Units that can be read at `addr` without crossing into the next page, capped by `chunk` and `left`.
/// Strings are read a page-bounded chunk at a time, so scanning never touches a page past the terminator (the
/// faulting behaviour of a byte-wise scan), while costing one memory call per chunk instead of one per unit.
pub fn str_chunk_units(addr: u32, unit: usize, chunk: usize, left: usize) -> usize {
    use wince_core::abi::{PAGE_MASK, PAGE_SIZE};
    (((PAGE_SIZE - (addr & PAGE_MASK)) as usize) / unit).min(chunk).min(left)
}

/// Bytes of the NUL-terminated narrow string at `addr` (without the NUL), at most `max` bytes.
pub fn astr_bytes(emu: &mut Emu, addr: u32, max: Option<usize>) -> Vec<u8> {
    let max = max.unwrap_or(MAX_GUEST_STR).min(MAX_GUEST_STR);
    let mut v = Vec::new();
    let mut a = addr;
    let mut chunk = STR_CHUNK;
    while v.len() < max {
        let k = str_chunk_units(a, 1, chunk, max - v.len());
        let b = mem::read(emu, a, k);
        if emu.kernel.pending_fault.is_some() {
            break;
        }
        if let Some(z) = b.iter().position(|&x| x == 0) {
            v.extend_from_slice(&b[..z]);
            break;
        }
        v.extend_from_slice(&b);
        a = a.wrapping_add(k as u32);
        chunk = (chunk * 4).min(wince_core::abi::PAGE_SIZE as usize);
    }
    v
}

/// Units of the NUL-terminated UTF-16 string at `addr` (without the NUL), at most `max` units.
pub fn wstr_units(emu: &mut Emu, addr: u32, max: Option<usize>) -> Vec<u16> {
    let max = max.unwrap_or(MAX_GUEST_STR).min(MAX_GUEST_STR);
    let mut v = Vec::new();
    let mut a = addr;
    let mut chunk = STR_CHUNK;
    while v.len() < max {
        let k = str_chunk_units(a, 2, chunk, max - v.len());
        if k == 0 {
            // An odd address with one byte left in the page: this unit straddles two pages.
            let u = mem::r16(emu, a) as u16;
            if u == 0 || emu.kernel.pending_fault.is_some() {
                break;
            }
            v.push(u);
            a = a.wrapping_add(2);
            continue;
        }
        let b = mem::read(emu, a, 2 * k);
        if emu.kernel.pending_fault.is_some() {
            break;
        }
        let units = b.as_chunks::<2>().0.iter().map(|p| u16::from_le_bytes(*p));
        let before = v.len();
        v.extend(units.take_while(|&u| u != 0));
        if v.len() - before < k {
            break;
        }
        a = a.wrapping_add(2 * k as u32);
        chunk = (chunk * 4).min(wince_core::abi::PAGE_SIZE as usize);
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
