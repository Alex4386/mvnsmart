//! File mappings over an in-memory backing: demand paging, shared frames, write-back, eviction, anonymous and
//! named mappings, and guest code faulting pages in.

use super::util::*;
use crate::emu::Emu;
use crate::kernel::mapping::{Backing, MappingHandle};
use crate::kernel::mapping_api::create_mapping;
use crate::kernel::{self, constants::*, cpu};
use crate::mem;
use std::cell::RefCell;
use std::rc::Rc;
use wince_core::abi::*;

#[derive(Default)]
struct Store {
    data: Vec<u8>,
    reads: u32,
    closed: bool,
}

struct MemBacking(Rc<RefCell<Store>>);

impl Backing for MemBacking {
    fn size(&mut self, _emu: &mut Emu) -> u64 {
        self.0.borrow().data.len() as u64
    }
    fn read(&mut self, _emu: &mut Emu, pos: u64, buf: &mut [u8]) -> usize {
        let mut s = self.0.borrow_mut();
        s.reads += 1;
        let pos = pos as usize;
        let n = buf.len().min(s.data.len().saturating_sub(pos));
        buf[..n].copy_from_slice(&s.data[pos..pos + n]);
        n
    }
    fn write(&mut self, _emu: &mut Emu, pos: u64, data: &[u8]) -> usize {
        let mut s = self.0.borrow_mut();
        let end = pos as usize + data.len();
        if s.data.len() < end {
            s.data.resize(end, 0);
        }
        s.data[pos as usize..end].copy_from_slice(data);
        data.len()
    }
    fn close(&mut self, _emu: &mut Emu) {
        self.0.borrow_mut().closed = true;
    }
}

fn store(pages: u32) -> Rc<RefCell<Store>> {
    let data = (0..pages * PAGE).map(|i| (i / PAGE) as u8 ^ (i as u8)).collect();
    Rc::new(RefCell::new(Store { data, ..Default::default() }))
}

fn mapping(t: &mut T, s: &Rc<RefCell<Store>>, max: u64, writable: bool) -> u32 {
    create_mapping(&mut t.emu, Some(Box::new(MemBacking(s.clone()))), max, writable, None).expect("mapping")
}

fn view(t: &mut T, h: u32, access: u32, off: u32, size: u32) -> u32 {
    ret(api(&mut t.emu, "MapViewOfFile", &[h, access, 0, off, size]))
}

#[test]
fn views_page_in_lazily_and_share_frames() {
    let mut t = setup(0.0);
    host_thread(&mut t.emu);
    let s = store(40);
    let h = mapping(&mut t, &s, 0, true);
    assert_eq!(kernel::handle_kind(&t.emu, h), Some("mapping"));
    let v1 = view(&mut t, h, FILE_MAP_WRITE, 0, 0);
    assert!((VIEW_BASE..VIEW_END).contains(&v1));
    assert_eq!(cpu::pte(&t.emu, v1) & PTE_PRESENT, 0);
    assert_eq!(s.borrow().reads, 0);
    let e = &mut t.emu;
    assert_eq!(mem::r8(e, v1 + 3 * PAGE + 5), (3 ^ 5) as u32);
    assert_eq!(s.borrow().reads, 1);
    let v2 = view(&mut t, h, FILE_MAP_READ, 0x1_0000, PAGE * 2);
    let e = &mut t.emu;
    assert_eq!(mem::r8(e, v2 + 1), (16 ^ 1) as u32);
    mem::w32(e, v1 + 16 * PAGE + 8, 0xDEAD_BEEF);
    assert_eq!(mem::r32(e, v2 + 8), 0xDEAD_BEEF, "views share frames");
    assert_eq!(cpu::pte(e, v1 + 16 * PAGE) & PTE_FRAME_MASK, cpu::pte(e, v2) & PTE_FRAME_MASK);
    // Read-only view rejects writes.
    mem::w8(e, v2, 1);
    assert_eq!(e.kernel.pending_fault, Some(v2));
    e.kernel.pending_fault = None;
    // Bad offsets and access.
    assert_eq!(view(&mut t, h, FILE_MAP_READ, 0x1000, 0), 0);
    assert_eq!(kernel::last_error(&t.emu, kernel::current_thread(&t.emu)), ERROR_MAPPED_ALIGNMENT);
    assert_eq!(view(&mut t, h, FILE_MAP_READ, 0x10000, 40 * PAGE), 0);
}

#[test]
fn dirty_pages_are_written_back_on_flush_and_unmap() {
    let mut t = setup(0.0);
    host_thread(&mut t.emu);
    let s = store(4);
    let h = mapping(&mut t, &s, 0, true);
    let v = view(&mut t, h, FILE_MAP_ALL_ACCESS, 0, 0);
    let e = &mut t.emu;
    mem::w32(e, v + 4, 0x1122_3344);
    assert_ne!(s.borrow().data[4], 0x44);
    assert_eq!(ret(api(e, "FlushViewOfFile", &[v, 0])), 1);
    assert_eq!(&s.borrow().data[4..8], &[0x44, 0x33, 0x22, 0x11]);
    assert_eq!(cpu::pte(e, v) & PTE_DIRTY, 0);
    mem::w8(e, v + 3 * PAGE, 0x77);
    // Closing the mapping handle keeps the mapping alive while a view exists.
    assert_eq!(ret(api(e, "CloseHandle", &[h])), 1);
    assert!(!s.borrow().closed);
    assert_eq!(mem::r8(e, v + 3 * PAGE), 0x77);
    assert_eq!(ret(api(e, "UnmapViewOfFile", &[v])), 1);
    assert_eq!(s.borrow().data[3 * PAGE as usize], 0x77);
    assert!(s.borrow().closed);
    assert_eq!(cpu::pte(e, v), 0);
    assert_eq!(ret(api(e, "UnmapViewOfFile", &[v])), 0);
}

#[test]
fn clean_pages_are_evicted_lru() {
    let mut t = setup(0.0);
    host_thread(&mut t.emu);
    t.emu.kernel.maps.max_resident = 4;
    let s = store(16);
    let h = mapping(&mut t, &s, 0, false);
    let v = view(&mut t, h, FILE_MAP_READ, 0, 0);
    let e = &mut t.emu;
    let frames = cpu::frames_in_use(e);
    for round in 0..3 {
        for p in 0..16 {
            assert_eq!(mem::r8(e, v + p * PAGE + 7), (p ^ 7), "round {round} page {p}");
        }
    }
    assert!(e.kernel.maps.resident_count <= 4);
    assert!(cpu::frames_in_use(e) <= frames + 4);
    let present = (0..16).filter(|p| cpu::pte(e, v + p * PAGE) & PTE_PRESENT != 0).count();
    assert!(present <= 4);
    assert!(s.borrow().reads >= 48 - 4);
}

#[test]
fn dirty_pages_survive_eviction_and_process_exit() {
    let mut t = setup(0.0);
    host_thread(&mut t.emu);
    t.emu.kernel.maps.max_resident = 2;
    let s = store(8);
    let h = mapping(&mut t, &s, 0, true);
    let v = view(&mut t, h, FILE_MAP_WRITE, 0, 0);
    let ro = view(&mut t, h, FILE_MAP_READ, 0, 0);
    let e = &mut t.emu;
    mem::w32(e, v + 8, 0xCAFE_F00D);
    // Touch every other page twice so page 0 is the least recently used and gets evicted.
    for _ in 0..2 {
        for p in 1..8 {
            mem::r8(e, v + p * PAGE);
        }
    }
    assert_eq!(cpu::pte(e, v) & PTE_PRESENT, 0, "page 0 was evicted");
    assert_eq!(&s.borrow().data[8..12], &0xCAFE_F00Du32.to_le_bytes(), "written back before eviction");
    // Paged in again from the backing store, through the read-only alias too.
    assert_eq!(mem::r32(e, ro + 8), 0xCAFE_F00D);
    assert_eq!(mem::r32(e, v + 8), 0xCAFE_F00D);
    mem::w8(e, v + 7 * PAGE, 0x99);
    kernel::exit_process(e, 0);
    assert_eq!(s.borrow().data[7 * PAGE as usize], 0x99, "flushed at process exit");
}

#[test]
fn anonymous_named_mappings() {
    let mut t = setup(0.0);
    host_thread(&mut t.emu);
    let e = &mut t.emu;
    map(e, 0x9000, 0x1000);
    mem::write_wstr(e, 0x9000, "shared", None);
    let h1 = ret(api(e, "CreateFileMappingW", &[INVALID_HANDLE_VALUE, 0, PAGE_READWRITE, 0, 0x2000, 0x9000]));
    assert_ne!(h1, 0);
    let me = kernel::current_thread(e);
    assert_eq!(kernel::last_error(e, me), 0);
    let h2 = ret(api(e, "CreateFileMappingW", &[INVALID_HANDLE_VALUE, 0, PAGE_READWRITE, 0, 0x2000, 0x9000]));
    assert_eq!(h1, h2);
    assert_eq!(kernel::last_error(e, me), ERROR_ALREADY_EXISTS);
    let a = ret(api(e, "MapViewOfFile", &[h1, FILE_MAP_WRITE, 0, 0, 0]));
    let b = ret(api(e, "MapViewOfFile", &[h2, FILE_MAP_READ, 0, 0, 0]));
    assert_ne!(a, b);
    assert_eq!(mem::r32(e, a + 0x1FFC), 0);
    mem::w32(e, a + 0x1FFC, 42);
    assert_eq!(mem::r32(e, b + 0x1FFC), 42);
    // An event cannot take a mapping's name.
    assert_eq!(ret(api(e, "CreateEventW", &[0, 0, 0, 0x9000])), 0);
    assert_eq!(ret(api(e, "CreateFileMappingW", &[INVALID_HANDLE_VALUE, 0, PAGE_READWRITE, 0, 0, 0])), 0);
    let id = kernel::handle_get::<MappingHandle>(e, h1).map(|m| m.id).unwrap();
    api(e, "CloseHandle", &[h1]);
    api(e, "CloseHandle", &[h2]);
    api(e, "UnmapViewOfFile", &[a]);
    assert!(e.kernel.maps.maps.contains_key(&id));
    api(e, "UnmapViewOfFile", &[b]);
    assert!(!e.kernel.maps.maps.contains_key(&id));
}

#[test]
fn read_only_mapping_refuses_write_views_and_growth() {
    let mut t = setup(0.0);
    host_thread(&mut t.emu);
    let s = store(2);
    let h = mapping(&mut t, &s, 0, false);
    assert_eq!(view(&mut t, h, FILE_MAP_WRITE, 0, 0), 0);
    assert_eq!(kernel::last_error(&t.emu, kernel::current_thread(&t.emu)), ERROR_ACCESS_DENIED);
    let r = create_mapping(&mut t.emu, Some(Box::new(MemBacking(s.clone()))), 3 * PAGE as u64, false, None);
    assert_eq!(r, Err(ERROR_ACCESS_DENIED));
    let empty = Rc::new(RefCell::new(Store::default()));
    let r = create_mapping(&mut t.emu, Some(Box::new(MemBacking(empty))), 0, false, None);
    assert_eq!(r, Err(ERROR_FILE_INVALID));
    // A writable mapping larger than the file grows it.
    let g = mapping(&mut t, &s, 3 * PAGE as u64, true);
    assert_ne!(g, 0);
    assert_eq!(s.borrow().data.len(), 3 * PAGE as usize);
}

#[test]
fn guest_code_faults_mapped_pages_in() {
    let mut t = setup(0.0);
    host_thread(&mut t.emu);
    let s = store(8);
    s.borrow_mut().data[5 * PAGE as usize..5 * PAGE as usize + 4].copy_from_slice(&0x0000_1234u32.to_le_bytes());
    let h = mapping(&mut t, &s, 0, false);
    let v = view(&mut t, h, FILE_MAP_READ, 0, 0);
    let mut t2 = t;
    let code = Asm::new(CODE_BASE + 0x4000).li(1, v + 5 * PAGE).ldr(0, 1, 0).bx_lr().install(&mut t2.emu);
    // The host thread is the main thread; run the reader on it through call_guest.
    assert_eq!(kernel::call_guest(&mut t2.emu, code, &[]), 0x1234);
}
