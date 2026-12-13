//! Guest page mapping for images and thunks, straight through the core's page table and frame allocator.
//!
//! The loader writes image pages before (or regardless of) their final protection, so it bypasses `crate::mem`
//! (which honours PTE_WRITE). Every core access goes through the `core_*` shims below so the loader adapts to
//! the core's API in one place.

use super::resources::ResSource;
use crate::emu::Emu;
use wince_core::abi::{PAGE_MASK, PAGE_SIZE, PTE_FRAME_MASK, PTE_PRESENT};

fn core_pte(emu: &Emu, addr: u32) -> u32 {
    emu.core.pte(addr)
}
fn core_set_pte(emu: &mut Emu, addr: u32, v: u32) {
    emu.core.set_pte(addr, v);
}
fn core_alloc_frame(emu: &mut Emu) -> u32 {
    emu.core.alloc_frame()
}
fn core_free_frame(emu: &mut Emu, off: u32) {
    emu.core.free_frame(off);
}
/// Forgets cached translations after PTE changes.
fn core_invalidate(emu: &mut Emu) {
    emu.core.invalidate(0, u32::MAX);
}
/// Host bytes of a frame.
fn core_frame(emu: &mut Emu, frame: u32) -> &mut [u8] {
    emu.core.host_slice(frame, PAGE_SIZE as usize)
}
/// Read-only host pointer to a frame (valid for PAGE_SIZE bytes).
fn core_frame_ptr(emu: &Emu, frame: u32) -> *const u8 {
    emu.core.host_ptr(frame)
}

/// True if no page of [addr, addr+size) has a PTE.
pub fn is_free(emu: &Emu, addr: u32, size: u32) -> bool {
    first_used(emu, addr, size).is_none()
}

/// The first page with a PTE in [addr, addr+size).
pub fn first_used(emu: &Emu, addr: u32, size: u32) -> Option<u32> {
    let mut p = addr & !PAGE_MASK;
    let end = addr as u64 + size as u64;
    while (p as u64) < end {
        if core_pte(emu, p) != 0 {
            return Some(p);
        }
        p = p.checked_add(PAGE_SIZE)?;
    }
    None
}

/// Maps `img` (page multiple) at `base` with per-page PTE flags. Unmaps everything again on OOM.
pub fn map_image(emu: &mut Emu, base: u32, img: &[u8], prot: &[u32]) -> Result<(), String> {
    let pages = img.len().div_ceil(PAGE_SIZE as usize);
    for i in 0..pages {
        let frame = core_alloc_frame(emu);
        if frame == 0 {
            unmap(emu, base, (i as u32) * PAGE_SIZE);
            return Err("out of guest memory while mapping an image".into());
        }
        let src = &img[i * PAGE_SIZE as usize..((i + 1) * PAGE_SIZE as usize).min(img.len())];
        let dst = core_frame(emu, frame);
        dst[..src.len()].copy_from_slice(src);
        dst[src.len()..].fill(0);
        let flags = prot.get(i).copied().unwrap_or(PTE_PRESENT) | PTE_PRESENT;
        core_set_pte(emu, base + i as u32 * PAGE_SIZE, frame | (flags & !PTE_FRAME_MASK));
    }
    core_invalidate(emu);
    Ok(())
}

/// Maps one zero page with the given flags (thunk pages). False on OOM.
pub fn map_page(emu: &mut Emu, addr: u32, flags: u32) -> bool {
    let frame = core_alloc_frame(emu);
    if frame == 0 {
        return false;
    }
    core_frame(emu, frame).fill(0);
    core_set_pte(emu, addr & !PAGE_MASK, frame | ((flags | PTE_PRESENT) & !PTE_FRAME_MASK));
    core_invalidate(emu);
    true
}

/// Frees the frames of [base, base+size) and clears their PTEs.
pub fn unmap(emu: &mut Emu, base: u32, size: u32) {
    let mut p = base & !PAGE_MASK;
    let end = base as u64 + size as u64;
    while (p as u64) < end {
        let pte = core_pte(emu, p);
        if pte & PTE_PRESENT != 0 {
            core_free_frame(emu, pte & PTE_FRAME_MASK);
        }
        core_set_pte(emu, p, 0);
        match p.checked_add(PAGE_SIZE) {
            Some(n) => p = n,
            None => break,
        }
    }
    core_invalidate(emu);
}

/// Reads guest bytes through present PTEs, ignoring protection. False if a page is absent.
pub fn peek(emu: &Emu, addr: u32, out: &mut [u8]) -> bool {
    let mut done = 0usize;
    while done < out.len() {
        let a = addr.wrapping_add(done as u32);
        let pte = core_pte(emu, a);
        if pte & PTE_PRESENT == 0 {
            return false;
        }
        let off = (a & PAGE_MASK) as usize;
        let n = (PAGE_SIZE as usize - off).min(out.len() - done);
        let host = core_frame_ptr(emu, pte & PTE_FRAME_MASK);
        // SAFETY: a present PTE names a whole frame inside the core's arena; we read within that frame.
        unsafe { core::ptr::copy_nonoverlapping(host.add(off), out[done..].as_mut_ptr(), n) };
        done += n;
    }
    true
}

pub fn peek32(emu: &Emu, addr: u32) -> Option<u32> {
    let mut b = [0u8; 4];
    peek(emu, addr, &mut b).then(|| u32::from_le_bytes(b))
}

/// Writes guest bytes through present PTEs, ignoring write protection (import binding). False if a page is absent.
pub fn poke(emu: &mut Emu, addr: u32, data: &[u8]) -> bool {
    let mut done = 0usize;
    while done < data.len() {
        let a = addr.wrapping_add(done as u32);
        let pte = core_pte(emu, a);
        if pte & PTE_PRESENT == 0 {
            return false;
        }
        let off = (a & PAGE_MASK) as usize;
        let n = (PAGE_SIZE as usize - off).min(data.len() - done);
        core_frame(emu, pte & PTE_FRAME_MASK)[off..off + n].copy_from_slice(&data[done..done + n]);
        done += n;
    }
    true
}

pub fn poke32(emu: &mut Emu, addr: u32, v: u32) -> bool {
    poke(emu, addr, &v.to_le_bytes())
}

/// A mapped image seen through guest memory, addressed by RVA.
pub struct GuestSource<'a> {
    pub emu: &'a Emu,
    pub base: u32,
}

impl ResSource for GuestSource<'_> {
    fn r16(&mut self, rva: u32) -> Option<u16> {
        let mut b = [0u8; 2];
        peek(self.emu, self.base.wrapping_add(rva), &mut b).then(|| u16::from_le_bytes(b))
    }
    fn r32(&mut self, rva: u32) -> Option<u32> {
        peek32(self.emu, self.base.wrapping_add(rva))
    }
}
