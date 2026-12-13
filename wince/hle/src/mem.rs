//! Host-side access to guest memory through the page table. Owner: kernel agent.
//!
//! Every function walks the core's PTEs. A non-present page calls `kernel::mapping::handle_fault(emu, addr, write)`
//! once (lazy file-backed pages); if the page is still absent, the access fails:
//! - plain accessors (`r32`, `w32`, `read`, ...) then return 0 / do nothing, log once, and set
//!   `emu.kernel.pending_fault = Some(addr)`. The kernel turns that into an access-violation crash after the API returns.
//! - `try_*` accessors return None and set nothing.
//!
//! Writes set PTE_DIRTY. Unaligned accesses are allowed (byte-wise little-endian).
//! Strings: `wstr`/`write_wstr` are UTF-16LE; `astr`/`write_astr` use codepage 949 unless told otherwise.

use crate::emu::Emu;
use crate::kernel::cpu;
use crate::platform::LogLevel;
use wince_core::abi::*;

/// Longest string the readers will scan for a terminator.
const MAX_STRING: usize = 1 << 20;

/// Host pointer to the start of the page containing `addr`, paging it in if needed. None if inaccessible.
fn page(emu: &mut Emu, addr: u32, write: bool) -> Option<*mut u8> {
    let need = if write { PTE_PRESENT | PTE_WRITE } else { PTE_PRESENT };
    let mut pte = cpu::pte(emu, addr);
    if pte & PTE_PRESENT == 0 {
        if !crate::kernel::mapping::handle_fault(emu, addr, write) {
            return None;
        }
        pte = cpu::pte(emu, addr);
    }
    if pte & need != need {
        return None;
    }
    let bits = if write { PTE_ACCESSED | PTE_DIRTY } else { PTE_ACCESSED };
    if pte & bits != bits {
        cpu::set_pte(emu, addr, pte | bits);
    }
    Some(cpu::host_ptr(emu, pte & PTE_FRAME_MASK))
}

fn fault(emu: &mut Emu, addr: u32, write: bool) {
    if emu.kernel.pending_fault.is_none() {
        emu.kernel.pending_fault = Some(addr);
        let what = if write { "write to" } else { "read from" };
        emu.log(LogLevel::Warn, "mem", &format!("HLE {what} inaccessible guest address 0x{addr:08x}"));
    }
}

/// Copies guest bytes into `out`. Returns the address of the first inaccessible byte on failure.
fn try_read_into(emu: &mut Emu, addr: u32, out: &mut [u8]) -> Result<(), u32> {
    let mut done = 0usize;
    while done < out.len() {
        let a = addr.wrapping_add(done as u32);
        let off = (a & PAGE_MASK) as usize;
        let n = (PAGE_SIZE as usize - off).min(out.len() - done);
        let p = page(emu, a, false).ok_or(a)?;
        // SAFETY: p points at a whole frame; [off, off + n) is inside it.
        unsafe { core::ptr::copy_nonoverlapping(p.add(off), out[done..].as_mut_ptr(), n) };
        done += n;
    }
    Ok(())
}

fn try_write(emu: &mut Emu, addr: u32, data: &[u8]) -> Result<(), u32> {
    let mut done = 0usize;
    while done < data.len() {
        let a = addr.wrapping_add(done as u32);
        let off = (a & PAGE_MASK) as usize;
        let n = (PAGE_SIZE as usize - off).min(data.len() - done);
        let p = page(emu, a, true).ok_or(a)?;
        // SAFETY: as above.
        unsafe { core::ptr::copy_nonoverlapping(data[done..].as_ptr(), p.add(off), n) };
        done += n;
    }
    Ok(())
}

fn rn<const N: usize>(emu: &mut Emu, addr: u32) -> [u8; N] {
    let mut b = [0u8; N];
    // Fast path: inside one page.
    if (addr & PAGE_MASK) as usize + N <= PAGE_SIZE as usize {
        match page(emu, addr, false) {
            Some(p) => unsafe { core::ptr::copy_nonoverlapping(p.add((addr & PAGE_MASK) as usize), b.as_mut_ptr(), N) },
            None => fault(emu, addr, false),
        }
        return b;
    }
    if let Err(a) = try_read_into(emu, addr, &mut b) {
        fault(emu, a, false);
        return [0u8; N];
    }
    b
}

fn wn(emu: &mut Emu, addr: u32, b: &[u8]) {
    if (addr & PAGE_MASK) as usize + b.len() <= PAGE_SIZE as usize {
        match page(emu, addr, true) {
            Some(p) => unsafe {
                core::ptr::copy_nonoverlapping(b.as_ptr(), p.add((addr & PAGE_MASK) as usize), b.len())
            },
            None => fault(emu, addr, true),
        }
        return;
    }
    if let Err(a) = try_write(emu, addr, b) {
        fault(emu, a, true);
    }
}

pub fn r8(emu: &mut Emu, addr: u32) -> u32 {
    rn::<1>(emu, addr)[0] as u32
}
pub fn r16(emu: &mut Emu, addr: u32) -> u32 {
    u16::from_le_bytes(rn::<2>(emu, addr)) as u32
}
pub fn r32(emu: &mut Emu, addr: u32) -> u32 {
    u32::from_le_bytes(rn::<4>(emu, addr))
}
pub fn r64(emu: &mut Emu, addr: u32) -> u64 {
    u64::from_le_bytes(rn::<8>(emu, addr))
}
pub fn w8(emu: &mut Emu, addr: u32, v: u32) {
    wn(emu, addr, &[v as u8]);
}
pub fn w16(emu: &mut Emu, addr: u32, v: u32) {
    wn(emu, addr, &(v as u16).to_le_bytes());
}
pub fn w32(emu: &mut Emu, addr: u32, v: u32) {
    wn(emu, addr, &v.to_le_bytes());
}
pub fn w64(emu: &mut Emu, addr: u32, v: u64) {
    wn(emu, addr, &v.to_le_bytes());
}
pub fn try_r32(emu: &mut Emu, addr: u32) -> Option<u32> {
    let mut b = [0u8; 4];
    try_read_into(emu, addr, &mut b).ok()?;
    Some(u32::from_le_bytes(b))
}
/// Copies `len` bytes out of guest memory.
pub fn read(emu: &mut Emu, addr: u32, len: usize) -> Vec<u8> {
    let mut v = vec![0u8; len];
    read_into(emu, addr, &mut v);
    v
}
pub fn read_into(emu: &mut Emu, addr: u32, out: &mut [u8]) {
    if let Err(a) = try_read_into(emu, addr, out) {
        out.fill(0);
        fault(emu, a, false);
    }
}
pub fn write(emu: &mut Emu, addr: u32, data: &[u8]) {
    if let Err(a) = try_write(emu, addr, data) {
        fault(emu, a, true);
    }
}
pub fn fill(emu: &mut Emu, addr: u32, len: usize, byte: u8) {
    let mut done = 0usize;
    while done < len {
        let a = addr.wrapping_add(done as u32);
        let off = (a & PAGE_MASK) as usize;
        let n = (PAGE_SIZE as usize - off).min(len - done);
        match page(emu, a, true) {
            // SAFETY: inside one frame.
            Some(p) => unsafe { core::ptr::write_bytes(p.add(off), byte, n) },
            None => return fault(emu, a, true),
        }
        done += n;
    }
}
/// memmove semantics.
pub fn copy(emu: &mut Emu, dst: u32, src: u32, len: usize) {
    if len == 0 || dst == src {
        return;
    }
    // Chunked through a bounce buffer; copy backwards when the ranges overlap with dst above src.
    const CHUNK: usize = 64 * 1024;
    let mut buf = vec![0u8; len.min(CHUNK)];
    let backwards = dst > src && (dst - src) < len as u32;
    let mut pos = 0usize;
    while pos < len {
        let n = (len - pos).min(CHUNK);
        let off = if backwards { len - pos - n } else { pos };
        let b = &mut buf[..n];
        if let Err(a) = try_read_into(emu, src.wrapping_add(off as u32), b) {
            return fault(emu, a, false);
        }
        if let Err(a) = try_write(emu, dst.wrapping_add(off as u32), b) {
            return fault(emu, a, true);
        }
        pos += n;
    }
}
/// NUL-terminated UTF-16LE string, at most `max_chars` units if given.
pub fn wstr(emu: &mut Emu, addr: u32, max_chars: Option<usize>) -> String {
    let limit = max_chars.unwrap_or(MAX_STRING).min(MAX_STRING);
    let mut units: Vec<u16> = Vec::new();
    let mut a = addr;
    'outer: while units.len() < limit {
        let Some(p) = page(emu, a, false) else {
            fault(emu, a, false);
            break;
        };
        let mut off = (a & PAGE_MASK) as usize;
        while off + 2 <= PAGE_SIZE as usize && units.len() < limit {
            // SAFETY: inside one frame.
            let u = unsafe { u16::from_le_bytes([*p.add(off), *p.add(off + 1)]) };
            if u == 0 {
                break 'outer;
            }
            units.push(u);
            off += 2;
            a = a.wrapping_add(2);
        }
        if off + 2 > PAGE_SIZE as usize && off < PAGE_SIZE as usize && units.len() < limit {
            // Odd address: a unit straddles the page boundary.
            let b = rn::<2>(emu, a);
            let u = u16::from_le_bytes(b);
            if u == 0 || emu.kernel.pending_fault.is_some() {
                break;
            }
            units.push(u);
            a = a.wrapping_add(2);
        }
    }
    String::from_utf16_lossy(&units)
}
/// Writes `s` as UTF-16LE plus NUL. With `max_chars` (buffer size in units, including the NUL) it truncates.
/// Returns the units written excluding the NUL.
pub fn write_wstr(emu: &mut Emu, addr: u32, s: &str, max_chars: Option<usize>) -> usize {
    let mut units: Vec<u16> = s.encode_utf16().collect();
    if let Some(m) = max_chars {
        if m == 0 {
            return 0;
        }
        units.truncate(m - 1);
    }
    let n = units.len();
    units.push(0);
    let bytes: Vec<u8> = units.iter().flat_map(|u| u.to_le_bytes()).collect();
    write(emu, addr, &bytes);
    n
}
/// NUL-terminated byte string decoded with `codepage` (0 = CP_ACP = 949).
pub fn astr(emu: &mut Emu, addr: u32, max_bytes: Option<usize>, codepage: u32) -> String {
    let limit = max_bytes.unwrap_or(MAX_STRING).min(MAX_STRING);
    let mut bytes: Vec<u8> = Vec::new();
    let mut a = addr;
    'outer: while bytes.len() < limit {
        let Some(p) = page(emu, a, false) else {
            fault(emu, a, false);
            break;
        };
        let off = (a & PAGE_MASK) as usize;
        let n = (PAGE_SIZE as usize - off).min(limit - bytes.len());
        // SAFETY: inside one frame.
        let chunk = unsafe { core::slice::from_raw_parts(p.add(off), n) };
        for &b in chunk {
            if b == 0 {
                break 'outer;
            }
            bytes.push(b);
        }
        a = a.wrapping_add(n as u32);
    }
    if bytes.is_ascii() {
        // Every supported codepage is an ASCII superset.
        return String::from_utf8(bytes).unwrap_or_default();
    }
    crate::crt::codepage::decode(&bytes, codepage)
}
pub fn write_astr(emu: &mut Emu, addr: u32, s: &str, max_bytes: Option<usize>, codepage: u32) -> usize {
    let mut bytes = if s.is_ascii() { s.as_bytes().to_vec() } else { crate::crt::codepage::encode(s, codepage) };
    if let Some(m) = max_bytes {
        if m == 0 {
            return 0;
        }
        if bytes.len() > m - 1 {
            // Do not split a double-byte character.
            let mut cut = 0usize;
            let mut i = 0usize;
            while i < m - 1 {
                let w = if bytes[i] >= 0x80 && crate::crt::codepage::is_lead_byte(bytes[i], codepage) { 2 } else { 1 };
                if i + w > m - 1 {
                    break;
                }
                i += w;
                cut = i;
            }
            bytes.truncate(cut);
        }
    }
    let n = bytes.len();
    bytes.push(0);
    write(emu, addr, &bytes);
    n
}
/// True if every byte of [addr, addr+len) can be accessed (and written if `write`), paging it in as needed. Unlike
/// read/write it reports no fault.
pub fn is_accessible(emu: &mut Emu, addr: u32, len: usize, write: bool) -> bool {
    if len == 0 {
        return true;
    }
    let Some(last) = (len as u64).checked_sub(1).and_then(|l| addr.checked_add(u32::try_from(l).ok()?)) else { return false };
    let mut p = addr & !PAGE_MASK;
    loop {
        if page(emu, p, write).is_none() {
            return false;
        }
        match p.checked_add(PAGE_SIZE) {
            Some(n) if n <= last => p = n,
            _ => return true,
        }
    }
}

/// True if every byte of [addr, addr+len) is present (and writable if `write`). Does not page anything in.
pub fn is_mapped(emu: &Emu, addr: u32, len: usize, write: bool) -> bool {
    if len == 0 {
        return true;
    }
    if len as u64 > u32::MAX as u64 {
        return false;
    }
    let Some(last) = addr.checked_add(len as u32 - 1) else { return false };
    let need = if write { PTE_PRESENT | PTE_WRITE } else { PTE_PRESENT };
    let mut p = addr & !PAGE_MASK;
    loop {
        if cpu::pte(emu, p) & need != need {
            return false;
        }
        if p >= last & !PAGE_MASK {
            return true;
        }
        p += PAGE_SIZE;
    }
}
