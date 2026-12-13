//! Host-side access to guest memory through the page table. Owner: kernel agent.
//!
//! Every function walks the core's PTEs. A non-present page calls `kernel::mapping::handle_fault(emu, addr, write)`
//! once (lazy file-backed pages); if the page is still absent, the access fails:
//! - plain accessors (`r32`, `w32`, `read`, ...) then return 0 / do nothing, log once, and set
//!   `emu.kernel.pending_fault = Some(addr)`. The kernel turns that into an access-violation crash after the API returns.
//! - `try_*` accessors return None and set nothing.
//! Writes set PTE_DIRTY. Unaligned accesses are allowed (byte-wise little-endian).
//! Strings: `wstr`/`write_wstr` are UTF-16LE; `astr`/`write_astr` use codepage 949 unless told otherwise.

use crate::emu::Emu;

pub fn r8(emu: &mut Emu, addr: u32) -> u32 {
    let _ = (emu, addr);
    todo!("mem::r8")
}
pub fn r16(emu: &mut Emu, addr: u32) -> u32 {
    let _ = (emu, addr);
    todo!("mem::r16")
}
pub fn r32(emu: &mut Emu, addr: u32) -> u32 {
    let _ = (emu, addr);
    todo!("mem::r32")
}
pub fn r64(emu: &mut Emu, addr: u32) -> u64 {
    let _ = (emu, addr);
    todo!("mem::r64")
}
pub fn w8(emu: &mut Emu, addr: u32, v: u32) {
    let _ = (emu, addr, v);
    todo!("mem::w8")
}
pub fn w16(emu: &mut Emu, addr: u32, v: u32) {
    let _ = (emu, addr, v);
    todo!("mem::w16")
}
pub fn w32(emu: &mut Emu, addr: u32, v: u32) {
    let _ = (emu, addr, v);
    todo!("mem::w32")
}
pub fn w64(emu: &mut Emu, addr: u32, v: u64) {
    let _ = (emu, addr, v);
    todo!("mem::w64")
}
pub fn try_r32(emu: &mut Emu, addr: u32) -> Option<u32> {
    let _ = (emu, addr);
    todo!("mem::try_r32")
}
/// Copies `len` bytes out of guest memory.
pub fn read(emu: &mut Emu, addr: u32, len: usize) -> Vec<u8> {
    let _ = (emu, addr, len);
    todo!("mem::read")
}
pub fn read_into(emu: &mut Emu, addr: u32, out: &mut [u8]) {
    let _ = (emu, addr, out);
    todo!("mem::read_into")
}
pub fn write(emu: &mut Emu, addr: u32, data: &[u8]) {
    let _ = (emu, addr, data);
    todo!("mem::write")
}
pub fn fill(emu: &mut Emu, addr: u32, len: usize, byte: u8) {
    let _ = (emu, addr, len, byte);
    todo!("mem::fill")
}
/// memmove semantics.
pub fn copy(emu: &mut Emu, dst: u32, src: u32, len: usize) {
    let _ = (emu, dst, src, len);
    todo!("mem::copy")
}
/// NUL-terminated UTF-16LE string, at most `max_chars` units if given.
pub fn wstr(emu: &mut Emu, addr: u32, max_chars: Option<usize>) -> String {
    let _ = (emu, addr, max_chars);
    todo!("mem::wstr")
}
/// Writes `s` as UTF-16LE plus NUL. With `max_chars` (buffer size in units, including the NUL) it truncates.
/// Returns the units written excluding the NUL.
pub fn write_wstr(emu: &mut Emu, addr: u32, s: &str, max_chars: Option<usize>) -> usize {
    let _ = (emu, addr, s, max_chars);
    todo!("mem::write_wstr")
}
/// NUL-terminated byte string decoded with `codepage` (0 = CP_ACP = 949).
pub fn astr(emu: &mut Emu, addr: u32, max_bytes: Option<usize>, codepage: u32) -> String {
    let _ = (emu, addr, max_bytes, codepage);
    todo!("mem::astr")
}
pub fn write_astr(emu: &mut Emu, addr: u32, s: &str, max_bytes: Option<usize>, codepage: u32) -> usize {
    let _ = (emu, addr, s, max_bytes, codepage);
    todo!("mem::write_astr")
}
/// True if every byte of [addr, addr+len) is present (and writable if `write`). Does not page anything in.
pub fn is_mapped(emu: &Emu, addr: u32, len: usize, write: bool) -> bool {
    let _ = (emu, addr, len, write);
    todo!("mem::is_mapped")
}
