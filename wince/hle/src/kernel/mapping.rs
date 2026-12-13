//! File mappings: mapping objects with a page cache shared by all their views, lazily paged views in
//! 0x40000000-0xEFFFFFFF, write-back of dirty pages, and LRU (clock) eviction of file-backed pages.
//! Also the kernel's page-fault entry point (`handle_fault`), which covers VM regions too.

use super::constants::*;
use super::{KernelObject, cpu, vm};
use crate::emu::Emu;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use wince_core::abi::*;

/// Where a mapping's pages come from. File mappings use `FileBacking`; tests plug in memory.
pub trait Backing {
    fn size(&mut self, emu: &mut Emu) -> u64;
    fn read(&mut self, emu: &mut Emu, pos: u64, buf: &mut [u8]) -> usize;
    fn write(&mut self, emu: &mut Emu, pos: u64, data: &[u8]) -> usize;
    fn close(&mut self, emu: &mut Emu);
}

/// A VFS file owned by the mapping.
pub struct FileBacking(pub crate::fs::VfsFile);

impl Backing for FileBacking {
    fn size(&mut self, emu: &mut Emu) -> u64 {
        crate::fs::file_size(emu, self.0)
    }
    fn read(&mut self, emu: &mut Emu, pos: u64, buf: &mut [u8]) -> usize {
        crate::fs::file_read(emu, self.0, pos, buf)
    }
    fn write(&mut self, emu: &mut Emu, pos: u64, data: &[u8]) -> usize {
        crate::fs::file_write(emu, self.0, pos, data)
    }
    fn close(&mut self, emu: &mut Emu) {
        crate::fs::file_close(emu, self.0);
    }
}

pub struct MPage {
    pub frame: u32,
    /// Guest pages currently mapping this frame.
    pub vaddrs: Vec<u32>,
}

pub struct Mapping {
    pub size: u64,
    pub writable: bool,
    /// None = anonymous (page-file backed): zero-filled and never evicted.
    pub backing: Option<Box<dyn Backing>>,
    pub pages: HashMap<u32, MPage>,
    pub handle_open: bool,
    pub views: u32,
    /// A CreateFileForMappingW handle the mapping took ownership of (closed with the mapping).
    pub owned_handle: Option<u32>,
}

pub struct View {
    pub base: u32,
    pub size: u32,
    pub map: u32,
    pub offset: u64,
    pub writable: bool,
}

#[derive(Default)]
pub struct MapState {
    pub maps: BTreeMap<u32, Mapping>,
    pub next_id: u32,
    pub views: BTreeMap<u32, View>,
    /// Clock order of resident file-backed pages (may contain stale entries).
    pub resident: VecDeque<(u32, u32)>,
    pub resident_count: usize,
    /// 0 = MAX_RESIDENT_MAPPED_PAGES.
    pub max_resident: usize,
    /// Handles returned by CreateFileForMappingW that no mapping owns yet.
    pub for_mapping: HashSet<u32>,
}

/// The object behind a mapping handle.
pub struct MappingHandle {
    pub id: u32,
}

impl KernelObject for MappingHandle {
    fn kind(&self) -> &'static str {
        "mapping"
    }
    fn on_close(self: Box<Self>, emu: &mut Emu) {
        if let Some(m) = emu.kernel.maps.maps.get_mut(&self.id) {
            m.handle_open = false;
        }
        destroy_if_unused(emu, self.id);
    }
}

pub fn create(
    emu: &mut Emu,
    backing: Option<Box<dyn Backing>>,
    size: u64,
    writable: bool,
    owned_handle: Option<u32>,
) -> u32 {
    let s = &mut emu.kernel.maps;
    s.next_id += 1;
    let id = s.next_id;
    let m = Mapping { size, writable, backing, pages: HashMap::new(), handle_open: true, views: 0, owned_handle };
    s.maps.insert(id, m);
    id
}

pub fn view_at(emu: &Emu, addr: u32) -> Option<&View> {
    let (_, v) = emu.kernel.maps.views.range(..=addr).next_back()?;
    (addr < v.base + v.size).then_some(v)
}

fn find_view_space(emu: &Emu, size: u32) -> Option<u32> {
    let mut start = VIEW_BASE;
    for v in emu.kernel.maps.views.values() {
        if v.base >= start && (v.base - start) >= size {
            return Some(start);
        }
        start = start.max(vm::round_up(v.base + v.size, ALLOC_GRANULARITY)?);
    }
    (start as u64 + size as u64 <= VIEW_END as u64).then_some(start)
}

/// Maps a view. `size` 0 = to the end of the mapping. Errors are Win32 error codes.
pub fn map_view(emu: &mut Emu, id: u32, offset: u64, size: u32, writable: bool) -> Result<u32, u32> {
    let m = emu.kernel.maps.maps.get(&id).ok_or(ERROR_INVALID_HANDLE)?;
    if !offset.is_multiple_of(ALLOC_GRANULARITY as u64) {
        return Err(ERROR_MAPPED_ALIGNMENT);
    }
    if writable && !m.writable {
        return Err(ERROR_ACCESS_DENIED);
    }
    let len = if size == 0 { m.size.saturating_sub(offset) } else { size as u64 };
    if len == 0 || offset + len > m.size {
        return Err(ERROR_INVALID_PARAMETER);
    }
    let vsize =
        vm::round_up(u32::try_from(len).map_err(|_| ERROR_NOT_ENOUGH_MEMORY)?, PAGE).ok_or(ERROR_NOT_ENOUGH_MEMORY)?;
    let base = find_view_space(emu, vsize).ok_or(ERROR_NOT_ENOUGH_MEMORY)?;
    let mut p = base;
    while p < base + vsize {
        cpu::set_pte(emu, p, PTE_LAZY);
        p += PAGE;
    }
    emu.kernel.maps.views.insert(base, View { base, size: vsize, map: id, offset, writable });
    emu.kernel.maps.maps.get_mut(&id).expect("mapping").views += 1;
    Ok(base)
}

fn with_backing<R>(emu: &mut Emu, id: u32, f: impl FnOnce(&mut dyn Backing, &mut Emu) -> R) -> Option<R> {
    let mut b = emu.kernel.maps.maps.get_mut(&id)?.backing.take()?;
    let r = f(b.as_mut(), emu);
    if let Some(m) = emu.kernel.maps.maps.get_mut(&id) {
        m.backing = Some(b);
    }
    Some(r)
}

/// Writes one cached page back to the backing store and clears the dirty bits of every PTE mapping it.
fn write_back(emu: &mut Emu, id: u32, idx: u32) {
    let Some(m) = emu.kernel.maps.maps.get(&id) else { return };
    let Some(pg) = m.pages.get(&idx) else { return };
    let pos = idx as u64 * PAGE as u64;
    let n = (m.size.saturating_sub(pos)).min(PAGE as u64) as usize;
    let (frame, vaddrs) = (pg.frame, pg.vaddrs.clone());
    if m.backing.is_some() && m.writable && n > 0 {
        let data = cpu::host_bytes(emu, frame, n).to_vec();
        with_backing(emu, id, |b, e| b.write(e, pos, &data));
    }
    for v in vaddrs {
        let pte = cpu::pte(emu, v);
        cpu::set_pte(emu, v, pte & !PTE_DIRTY);
    }
}

fn page_dirty(emu: &Emu, pg: &MPage) -> bool {
    pg.vaddrs.iter().any(|&v| cpu::pte(emu, v) & PTE_DIRTY != 0)
}

/// Writes back the dirty pages of a view in [addr, addr+len) (len 0 = to the end of the view).
pub fn flush_view(emu: &mut Emu, addr: u32, len: u32) -> bool {
    let Some(v) = view_at(emu, addr) else { return false };
    let (base, vsize, id, offset) = (v.base, v.size, v.map, v.offset);
    let start = addr & !(PAGE - 1);
    let end = if len == 0 {
        base + vsize
    } else {
        vm::round_up(addr.saturating_add(len), PAGE).unwrap_or(u32::MAX).min(base + vsize)
    };
    let mut p = start;
    while p < end {
        let idx = ((offset + (p - base) as u64) / PAGE as u64) as u32;
        let dirty = emu.kernel.maps.maps.get(&id).and_then(|m| m.pages.get(&idx)).is_some_and(|pg| page_dirty(emu, pg));
        if dirty {
            write_back(emu, id, idx);
        }
        p += PAGE;
    }
    true
}

pub fn unmap_view(emu: &mut Emu, addr: u32) -> bool {
    let Some(base) = view_at(emu, addr).map(|v| v.base).filter(|&b| b == addr) else { return false };
    flush_view(emu, base, 0);
    let v = emu.kernel.maps.views.remove(&base).expect("view");
    let mut p = v.base;
    while p < v.base + v.size {
        let idx = ((v.offset + (p - v.base) as u64) / PAGE as u64) as u32;
        if let Some(pg) = emu.kernel.maps.maps.get_mut(&v.map).and_then(|m| m.pages.get_mut(&idx)) {
            pg.vaddrs.retain(|&x| x != p);
        }
        cpu::set_pte(emu, p, 0);
        p += PAGE;
    }
    if let Some(m) = emu.kernel.maps.maps.get_mut(&v.map) {
        m.views -= 1;
    }
    destroy_if_unused(emu, v.map);
    true
}

pub fn destroy_if_unused(emu: &mut Emu, id: u32) {
    let unused = emu.kernel.maps.maps.get(&id).is_some_and(|m| !m.handle_open && m.views == 0);
    if !unused {
        return;
    }
    let mut m = emu.kernel.maps.maps.remove(&id).expect("mapping");
    for (_, pg) in m.pages.drain() {
        cpu::free_frame(emu, pg.frame);
        if m.backing.is_some() {
            emu.kernel.maps.resident_count -= 1;
        }
    }
    emu.kernel.maps.resident.retain(|&(mid, _)| mid != id);
    if let Some(mut b) = m.backing.take() {
        b.close(emu);
    }
    if let Some(h) = m.owned_handle {
        super::handle_close(emu, h);
    }
}

/// Evicts up to `want` resident file-backed pages (clock over PTE_ACCESSED; dirty pages are written back first).
pub fn reclaim(emu: &mut Emu, want: usize) -> usize {
    let mut freed = 0;
    let mut budget = emu.kernel.maps.resident.len() * 2 + 1;
    while freed < want && budget > 0 {
        budget -= 1;
        let Some((id, idx)) = emu.kernel.maps.resident.pop_front() else { break };
        let Some(pg) = emu.kernel.maps.maps.get(&id).and_then(|m| m.pages.get(&idx)) else { continue };
        let vaddrs = pg.vaddrs.clone();
        if vaddrs.iter().any(|&v| cpu::pte(emu, v) & PTE_ACCESSED != 0) {
            for v in vaddrs {
                let pte = cpu::pte(emu, v);
                cpu::set_pte(emu, v, pte & !PTE_ACCESSED);
            }
            emu.kernel.maps.resident.push_back((id, idx));
            continue;
        }
        if vaddrs.iter().any(|&v| cpu::pte(emu, v) & PTE_DIRTY != 0) {
            write_back(emu, id, idx);
        }
        let pg = emu.kernel.maps.maps.get_mut(&id).and_then(|m| m.pages.remove(&idx)).expect("page");
        for v in pg.vaddrs {
            cpu::set_pte(emu, v, PTE_LAZY);
        }
        cpu::free_frame(emu, pg.frame);
        emu.kernel.maps.resident_count -= 1;
        freed += 1;
    }
    freed
}

fn view_fault(emu: &mut Emu, addr: u32, write: bool) -> bool {
    let Some(v) = view_at(emu, addr) else { return false };
    let (base, id, offset, writable) = (v.base, v.map, v.offset, v.writable);
    if write && !writable {
        return false;
    }
    let page = addr & !(PAGE - 1);
    let pos = offset + (page - base) as u64;
    let Some(m) = emu.kernel.maps.maps.get(&id) else { return false };
    if pos >= m.size {
        return false;
    }
    let (file_backed, size) = (m.backing.is_some(), m.size);
    let idx = (pos / PAGE as u64) as u32;
    let flags = PTE_PRESENT | PTE_ACCESSED | if writable { PTE_WRITE } else { 0 } | if write { PTE_DIRTY } else { 0 };
    if let Some(pg) = emu.kernel.maps.maps.get_mut(&id).and_then(|m| m.pages.get_mut(&idx)) {
        if !pg.vaddrs.contains(&page) {
            pg.vaddrs.push(page);
        }
        let f = pg.frame;
        cpu::set_pte(emu, page, f | flags);
        return true;
    }
    let limit = match emu.kernel.maps.max_resident {
        0 => MAX_RESIDENT_MAPPED_PAGES,
        n => n,
    };
    if file_backed && emu.kernel.maps.resident_count >= limit {
        let over = emu.kernel.maps.resident_count + 1 - limit;
        reclaim(emu, over);
    }
    let frame = vm::alloc_frame(emu);
    if frame == 0 {
        return false;
    }
    if file_backed {
        let n = (size - pos).min(PAGE as u64) as usize;
        let mut buf = vec![0u8; PAGE as usize];
        with_backing(emu, id, |b, e| b.read(e, pos, &mut buf[..n]));
        cpu::host_bytes(emu, frame, PAGE as usize).copy_from_slice(&buf);
    }
    let Some(m) = emu.kernel.maps.maps.get_mut(&id) else {
        cpu::free_frame(emu, frame);
        return false;
    };
    m.pages.insert(idx, MPage { frame, vaddrs: vec![page] });
    if file_backed {
        emu.kernel.maps.resident.push_back((id, idx));
        emu.kernel.maps.resident_count += 1;
    }
    cpu::set_pte(emu, page, frame | flags);
    true
}

/// Called by `mem` and by the trap loop for a non-present page. Pages in lazy file-backed views (or anything
/// else the kernel can materialise). Returns true if the page is now present.
pub fn handle_fault(emu: &mut Emu, addr: u32, write: bool) -> bool {
    let pte = cpu::pte(emu, addr);
    if pte & PTE_PRESENT != 0 {
        // Present but the access is not allowed (e.g. a write to a read-only page).
        return !write || pte & PTE_WRITE != 0;
    }
    if (VIEW_BASE..VIEW_END).contains(&addr) {
        return view_fault(emu, addr, write);
    }
    if (USER_VM_BASE..USER_VM_END).contains(&addr) {
        return vm::fault(emu, addr) && (!write || cpu::pte(emu, addr) & PTE_WRITE != 0);
    }
    false
}

/// Writes back every dirty page of every view (process exit).
pub fn flush_all(emu: &mut Emu) {
    let views: Vec<u32> = emu.kernel.maps.views.keys().copied().collect();
    for v in views {
        flush_view(emu, v, 0);
    }
}
