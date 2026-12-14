//! mem accessors, the heap allocator and heaps, and the VM APIs.

use super::util::*;
use crate::kernel::heap::HeapCore;
use crate::kernel::{self, constants::*, cpu};
use crate::mem;
use std::collections::BTreeMap;
use wince_core::abi::*;

#[test]
fn mem_cross_page_and_strings() {
    let mut t = setup(0.0);
    let e = &mut t.emu;
    map(e, 0x30000, 0x2000);
    mem::w32(e, 0x30FFE, 0xA1B2_C3D4);
    assert_eq!(mem::r32(e, 0x30FFE), 0xA1B2_C3D4);
    assert_eq!(mem::r16(e, 0x30FFF), 0xB2C3);
    mem::w64(e, 0x30FFC, 0x0102_0304_0506_0708);
    assert_eq!(mem::r64(e, 0x30FFC), 0x0102_0304_0506_0708);
    assert_ne!(cpu::pte(e, 0x31000) & PTE_DIRTY, 0);
    // memmove in both directions.
    let data: Vec<u8> = (0..64u8).collect();
    mem::write(e, 0x30FE0, &data);
    mem::copy(e, 0x30FE8, 0x30FE0, 64);
    assert_eq!(mem::read(e, 0x30FE8, 64), data);
    mem::copy(e, 0x30FE0, 0x30FE8, 64);
    assert_eq!(mem::read(e, 0x30FE0, 64), data);
    mem::fill(e, 0x30FF0, 32, 0xAA);
    assert!(mem::read(e, 0x30FF0, 32).iter().all(|&b| b == 0xAA));
    // Strings across the page boundary, odd addresses and truncation.
    assert_eq!(mem::write_wstr(e, 0x30FF7, "한글 text", None), 7);
    assert_eq!(mem::wstr(e, 0x30FF7, None), "한글 text");
    assert_eq!(mem::wstr(e, 0x30FF7, Some(2)), "한글");
    assert_eq!(mem::write_wstr(e, 0x30100, "abcdef", Some(4)), 3);
    assert_eq!(mem::wstr(e, 0x30100, None), "abc");
    assert_eq!(mem::write_astr(e, 0x30FFA, "hello world", None, 0), 11);
    assert_eq!(mem::astr(e, 0x30FFA, None, 0), "hello world");
    assert_eq!(mem::write_astr(e, 0x30200, "hello", Some(3), 0), 2);
    assert_eq!(mem::astr(e, 0x30200, None, 0), "he");
    assert!(e.kernel.pending_fault.is_none());
}

#[test]
fn mem_faults_set_pending_once() {
    let mut t = setup(0.0);
    let e = &mut t.emu;
    assert_eq!(mem::try_r32(e, 0x1234), None);
    assert!(e.kernel.pending_fault.is_none());
    assert_eq!(mem::r32(e, 0x1234), 0);
    assert_eq!(e.kernel.pending_fault, Some(0x1234));
    mem::w32(e, 0x5678, 1);
    assert_eq!(e.kernel.pending_fault, Some(0x1234));
    // Read-only pages reject writes; the KData page is read-only to everyone but the kernel.
    e.kernel.pending_fault = None;
    assert!(mem::is_mapped(e, KDATA_TID, 4, false));
    assert!(!mem::is_mapped(e, KDATA_TID, 4, true));
    mem::w32(e, KDATA_TID, 1);
    assert_eq!(e.kernel.pending_fault, Some(KDATA_TID));
    assert!(mem::is_mapped(e, 0, 0, true));
}

#[test]
fn heap_core_random_alloc_free_never_overlaps_and_coalesces() {
    let mut h = HeapCore::default();
    h.add_segment(0x10_0000, 0x10_0000);
    let mut live: BTreeMap<u32, u32> = BTreeMap::new();
    let mut seed = 0x1234_5678u32;
    let mut rnd = || {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        seed >> 8
    };
    for _ in 0..20_000 {
        if live.is_empty() || rnd() % 3 != 0 {
            let size = rnd() % 3000;
            if let Some(p) = h.alloc(size) {
                assert_eq!(p % 8, 0);
                assert!(p >= 0x10_0000 && p + size <= 0x20_0000);
                if let Some((&q, &qs)) = live.range(..=p).next_back() {
                    assert!(q + qs.max(1) <= p, "overlap {q:x}+{qs} vs {p:x}");
                }
                if let Some((&q, _)) = live.range(p + 1..).next() {
                    assert!(p + size.max(1) <= q);
                }
                assert_eq!(h.size(p), Some(size));
                live.insert(p, size);
            }
        } else {
            let k = *live.keys().nth(rnd() as usize % live.len()).unwrap();
            live.remove(&k);
            assert!(h.free(k).is_some());
            assert!(h.free(k).is_none(), "double free accepted");
        }
    }
    for k in live.keys().copied().collect::<Vec<_>>() {
        h.free(k);
    }
    assert_eq!(h.free_bytes(), 0x10_0000);
    // Fully coalesced: the whole segment is one block again.
    assert_eq!(h.alloc(0x10_0000), Some(0x10_0000));
}

#[test]
fn heap_core_resize_in_place() {
    let mut h = HeapCore::default();
    h.add_segment(0x1000, 0x1000);
    let a = h.alloc(16).unwrap();
    let b = h.alloc(16).unwrap();
    assert!(!h.resize_in_place(a, 40), "b is in the way");
    assert!(h.resize_in_place(b, 200));
    assert_eq!(h.size(b), Some(200));
    assert!(h.resize_in_place(b, 8));
    assert!(h.resize_in_place(a, 8));
    assert!(h.resize_in_place(a, 16));
}

#[test]
fn process_heap_alloc_zero_realloc_free() {
    let mut t = setup(0.0);
    let e = &mut t.emu;
    let p = kernel::heap_alloc(e, 100, true);
    assert_ne!(p, 0);
    assert_eq!(p % 8, 0);
    assert!(mem::read(e, p, 100).iter().all(|&b| b == 0));
    let data: Vec<u8> = (0..100).map(|i| i as u8).collect();
    mem::write(e, p, &data);
    let _blocker = kernel::heap_alloc(e, 8, false);
    let q = kernel::heap_realloc(e, p, 10_000);
    assert_ne!(q, 0);
    assert_eq!(mem::read(e, q, 100), data);
    assert_eq!(kernel::heap_size(e, q), 10_000);
    assert!(kernel::heap_free(e, q));
    assert!(!kernel::heap_free(e, q));
    assert!(t.log.borrow().lines.iter().any(|(_, s, m)| s == "heap" && m.contains("not a live block")));
    // Freed memory is reused and HEAP zeroing really zeroes it.
    let e = &mut t.emu;
    let r = kernel::heap_alloc(e, 10_000, false);
    mem::fill(e, r, 10_000, 0xCC);
    kernel::heap_free(e, r);
    let z = kernel::heap_alloc(e, 10_000, true);
    assert!(mem::read(e, z, 10_000).iter().all(|&b| b == 0));
}

#[test]
fn reused_heap_memory_holds_no_leftovers() {
    let mut t = setup(0.0);
    let e = &mut t.emu;
    // A freed block comes back zeroed even without HEAP_ZERO_MEMORY.
    let a = kernel::heap_alloc(e, 0x88, false);
    mem::fill(e, a, 0x88, 0xFD);
    assert!(kernel::heap_free(e, a));
    let b = kernel::heap_alloc(e, 0x88, false);
    assert_eq!(b, a, "best fit reuses the block");
    assert!(mem::read(e, b, 0x88).iter().all(|&x| x == 0));
    // So does the tail a shrinking realloc gives back.
    mem::fill(e, b, 0x88, 0xFD);
    assert_eq!(kernel::heap_realloc(e, b, 0x10), b);
    let c = kernel::heap_alloc(e, 0x70, false);
    assert_eq!(c, b + 0x10);
    assert!(mem::read(e, c, 0x70).iter().all(|&x| x == 0));
}

#[test]
fn large_blocks_get_their_own_segment() {
    let mut t = setup(0.0);
    let e = &mut t.emu;
    kernel::heap_alloc(e, 8, false);
    let before = e.kernel.vm.regions.len();
    let p = kernel::heap_alloc(e, 3 << 20, false);
    assert_ne!(p, 0);
    assert_eq!(e.kernel.vm.regions.len(), before + 1);
    mem::w32(e, p + (3 << 20) - 4, 7);
    assert!(kernel::heap_free(e, p));
    assert_eq!(e.kernel.vm.regions.len(), before);
}

#[test]
fn local_and_heap_apis() {
    let mut t = setup(0.0);
    host_thread(&mut t.emu);
    let e = &mut t.emu;
    let p = ret(api(e, "LocalAlloc", &[LMEM_ZEROINIT, 32]));
    assert_eq!(ret(api(e, "LocalSize", &[p])), 32);
    mem::fill(e, p, 32, 0xFF);
    let q = ret(api(e, "LocalReAlloc", &[p, 64, LMEM_MOVEABLE | LMEM_ZEROINIT]));
    assert_eq!(mem::r32(e, q + 28), u32::MAX);
    assert_eq!(mem::r32(e, q + 32), 0);
    assert_eq!(ret(api(e, "LocalFree", &[q])), 0);
    assert_eq!(ret(api(e, "LocalFree", &[q])), q);
    let h = ret(api(e, "HeapCreate", &[0, 0, 0]));
    assert_ne!(h, 0);
    let a = ret(api(e, "HeapAlloc", &[h, HEAP_ZERO_MEMORY, 40]));
    assert_eq!(ret(api(e, "HeapSize", &[h, 0, a])), 40);
    let b = ret(api(e, "HeapReAlloc", &[h, HEAP_REALLOC_IN_PLACE_ONLY, a, 24]));
    assert_eq!(a, b);
    assert_eq!(ret(api(e, "HeapFree", &[h, 0, b])), 1);
    assert_eq!(ret(api(e, "HeapDestroy", &[h])), 1);
    let ph = ret(api(e, "GetProcessHeap", &[]));
    assert_eq!(ret(api(e, "HeapDestroy", &[ph])), 0);
}

#[test]
fn virtual_alloc_reserve_commit_query_protect_free() {
    let mut t = setup(0.0);
    host_thread(&mut t.emu);
    let e = &mut t.emu;
    let base = ret(api(e, "VirtualAlloc", &[0, 0x5000, MEM_RESERVE, PAGE_READWRITE]));
    assert_ne!(base, 0);
    assert_eq!(base % ALLOC_GRANULARITY, 0);
    assert_eq!(mem::try_r32(e, base), None);
    assert_eq!(ret(api(e, "VirtualAlloc", &[base + 0x1000, 0x1000, MEM_COMMIT, PAGE_READWRITE])), base + 0x1000);
    mem::w32(e, base + 0x1000, 0x55);
    let q = |e: &mut crate::emu::Emu, a: u32| {
        assert_eq!(ret(api(e, "VirtualQuery", &[a, 0xF100, 28])), 28);
        (0..7).map(|i| mem::r32(e, 0xF100 + 4 * i)).collect::<Vec<u32>>()
    };
    assert_eq!(q(e, base), vec![base, base, PAGE_READWRITE, 0x1000, MEM_RESERVE, 0, MEM_PRIVATE]);
    assert_eq!(
        q(e, base + 0x1004),
        vec![base + 0x1000, base, PAGE_READWRITE, 0x1000, MEM_COMMIT, PAGE_READWRITE, MEM_PRIVATE]
    );
    assert_eq!(ret(api(e, "VirtualProtect", &[base + 0x1000, 4, PAGE_READONLY, 0xF200])), 1);
    assert_eq!(mem::r32(e, 0xF200), PAGE_READWRITE);
    assert_eq!(mem::r32(e, base + 0x1000), 0x55);
    assert!(!mem::is_mapped(e, base + 0x1000, 4, true));
    assert_eq!(ret(api(e, "VirtualFree", &[base + 0x1000, 0x1000, MEM_DECOMMIT])), 1);
    assert_eq!(q(e, base + 0x1000)[4], MEM_RESERVE);
    assert_eq!(ret(api(e, "VirtualFree", &[base + 0x1000, 0, MEM_RELEASE])), 0);
    assert_eq!(ret(api(e, "VirtualFree", &[base, 0, MEM_RELEASE])), 1);
    assert_eq!(q(e, base)[4], MEM_FREE);
    assert_eq!(cpu::pte(e, base), 0);
}

#[test]
fn auto_commit_and_guard_pages() {
    let mut t = setup(0.0);
    host_thread(&mut t.emu);
    let e = &mut t.emu;
    map(e, 0xF000, 0x1000);
    let frames = cpu::frames_in_use(e);
    let base = ret(api(e, "VirtualAlloc", &[0, 0x10_0000, MEM_RESERVE | MEM_AUTO_COMMIT, PAGE_READWRITE]));
    assert_eq!(cpu::frames_in_use(e), frames);
    mem::w32(e, base + 0x8_0000, 9);
    assert_eq!(cpu::frames_in_use(e), frames + 1);
    assert_eq!(mem::r32(e, base + 0x8_0000), 9);
    let g = ret(api(e, "VirtualAlloc", &[0, 0x1000, MEM_COMMIT, PAGE_READWRITE | PAGE_GUARD]));
    assert_eq!(mem::try_r32(e, g), Some(0), "the first touch clears the guard");
    assert!(mem::is_mapped(e, g, 4, true));
    assert_eq!(ret(api(e, "IsBadReadPtr", &[g, 4])), 0);
    assert_eq!(ret(api(e, "IsBadReadPtr", &[0, 4])), 1);
    assert_eq!(ret(api(e, "IsBadWritePtr", &[KDATA_TID, 4])), 1);
    assert_eq!(ret(api(e, "IsBadReadPtr", &[0, 0])), 0);
}

#[test]
fn contiguous_pages_and_host_slice() {
    let mut t = setup(0.0);
    let e = &mut t.emu;
    let a = kernel::alloc_pages(e, 0x3000, PTE_WRITE, true);
    assert_ne!(a, 0);
    kernel::host_slice(e, a + 0x1FFE, 4).unwrap().copy_from_slice(&[1, 2, 3, 4]);
    assert_eq!(mem::r32(e, a + 0x1FFE), 0x0403_0201);
    assert!(kernel::host_slice(e, a + 0x2FFF, 2).is_none());
    let b = kernel::alloc_pages(e, 0x1000, 0, false);
    assert!(kernel::host_slice(e, b, 4).is_none());
    assert!(!mem::is_mapped(e, b, 4, true));
    kernel::free_pages(e, a);
    assert_eq!(cpu::pte(e, a), 0);
}

#[test]
fn global_memory_status_reports_64mb() {
    let mut t = setup(0.0);
    host_thread(&mut t.emu);
    let e = &mut t.emu;
    map(e, 0xF000, 0x1000);
    api(e, "GlobalMemoryStatus", &[0xF000]);
    assert_eq!(mem::r32(e, 0xF000), MEMORYSTATUS_SIZE);
    assert_eq!(mem::r32(e, 0xF008), 64 << 20);
    let avail = mem::r32(e, 0xF00C);
    assert!(avail > 0 && avail <= 64 << 20);
    assert!(mem::r32(e, 0xF01C) <= mem::r32(e, 0xF018));
}

#[test]
fn get_system_info_describes_an_arm_device() {
    let mut t = setup(0.0);
    host_thread(&mut t.emu);
    let e = &mut t.emu;
    map(e, 0xA000, 0x1000);
    api(e, "GetSystemInfo", &[0xA000]);
    assert_eq!(mem::r16(e, 0xA000), PROCESSOR_ARCHITECTURE_ARM as u32);
    assert_eq!(mem::r32(e, 0xA004), PAGE);
    assert_eq!(mem::r32(e, 0xA014), 1, "one processor");
    assert_eq!(mem::r32(e, 0xA018), PROCESSOR_ARM920);
    assert_eq!(mem::r32(e, 0xA01C), ALLOC_GRANULARITY);
}

#[test]
fn get_user_kdata_reads_the_kdata_page() {
    let mut t = setup(0.0);
    let a = host_thread(&mut t.emu);
    let e = &mut t.emu;
    // GetCurrentThreadId() on CE 6 = __GetUserKData(SYSHANDLE_OFFSET + 4 * SH_CURTHREAD).
    assert_eq!(ret(api(e, "__GetUserKData", &[KDATA_TID - KDATA_TLS])), a);
    assert_eq!(ret(api(e, "__GetUserKData", &[KDATA_PID - KDATA_TLS])), mem::r32(e, KDATA_PID));
    assert_eq!(ret(api(e, "__GetUserKData", &[0x1000])), 0, "outside the page");
}

#[test]
fn eh_vector_iterators_call_each_element() {
    let mut t = setup(0.0);
    host_thread(&mut t.emu);
    // ctor/dtor: [r0] = [0xB100] += 1; [0xB104 + 4 * order] = r0 (the element address)
    let mut a = Asm::new(CODE_BASE);
    a.li(12, 0xB100).ldr(1, 12, 0).add_imm(1, 1, 1).str(1, 12, 0).str(1, 0, 0).bx_lr();
    let ctor = a.install(&mut t.emu);
    let e = &mut t.emu;
    map(e, 0xB000, 0x1000);
    api(e, "??_L@YAXPAXIHP6AX0@Z1@Z", &[0xB000, 8, 3, ctor, 0]);
    assert_eq!(mem::r32(e, 0xB100), 3);
    assert_eq!([mem::r32(e, 0xB000), mem::r32(e, 0xB008), mem::r32(e, 0xB010)], [1, 2, 3], "in order");
    api(e, "??_M@YAXPAXIHP6AX0@Z@Z", &[0xB000, 8, 3, ctor]);
    assert_eq!([mem::r32(e, 0xB000), mem::r32(e, 0xB008), mem::r32(e, 0xB010)], [6, 5, 4], "last first");
}
