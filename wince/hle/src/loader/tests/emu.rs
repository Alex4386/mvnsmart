//! Tests that map images into a fake Emu. They avoid every path that needs another module (fs search, kernel calls):
//! images are loaded from bytes and only import HLE DLLs.

use super::builder::*;
use crate::api::{ApiCall, ApiResult};
use crate::emu::{Config, Emu};
use crate::loader::constants::*;
use crate::loader::modules::{self, LoadCtx};
use crate::loader::{self as ld, ProcName, ResId, vm};
use crate::platform::LogLevel;
use crate::testing::{FakeLog, fake_emu};
use std::cell::RefCell;
use std::rc::Rc;
use wince_core::abi::{PTE_EXEC, PTE_PRESENT, PTE_TRAP, PTE_WRITE};

const PATH: &str = "\\Windows\\test.dll";

fn emu_with_dll() -> (Emu, Rc<RefCell<FakeLog>>, u32) {
    let (mut emu, log) = fake_emu(Config::default());
    let mut ctx = LoadCtx::default();
    let base = modules::load_image(&mut emu, &test_dll(), PATH, false, &mut ctx, true).unwrap();
    assert_eq!(ctx.order, vec![base]);
    (emu, log, base)
}

fn flags(emu: &Emu, addr: u32) -> u32 {
    emu.core.mem.pte(addr) & 0xFFF
}

#[test]
fn maps_dll_with_protections() {
    let (emu, log, base) = emu_with_dll();
    assert_eq!(base, DLL_REGION_START, "DLLs are always relocated into the DLL region");
    assert_eq!(flags(&emu, base) & (PTE_PRESENT | PTE_WRITE), PTE_PRESENT);
    assert_eq!(flags(&emu, base + 0x1000) & (PTE_PRESENT | PTE_WRITE | PTE_EXEC), PTE_PRESENT | PTE_EXEC);
    assert_eq!(flags(&emu, base + 0x2000) & (PTE_PRESENT | PTE_WRITE), PTE_PRESENT | PTE_WRITE);
    assert_eq!(flags(&emu, base + 0x5000), 0);
    assert_eq!(vm::peek32(&emu, base + 0x2000), Some(base + 0x1010));
    let m = ld::module(&emu, base).unwrap();
    assert_eq!((m.name.as_str(), m.path.as_str(), m.entry, m.size), ("test.dll", PATH, base + 0x1001, 0x5000));
    assert_eq!((m.resource_rva, m.resource_size), (0x3000, 0x220));
    assert!(log.borrow().lines.iter().any(|(l, _, m)| *l == LogLevel::Warn && m.contains("relocation type 7")));
}

#[test]
fn binds_hle_imports_to_thunks() {
    let (mut emu, log, base) = emu_with_dll();
    let llw = ld::thunk_for(&mut emu, "coredll.dll", "LoadLibraryW");
    assert_eq!(vm::peek32(&emu, base + 0x2300), Some(llw));
    let def = ld::api_for_thunk(&emu, llw).unwrap();
    assert_eq!((def.dll, def.name), ("coredll.dll", "LoadLibraryW"));
    let sleep = vm::peek32(&emu, base + 0x2304).unwrap();
    assert_eq!(sleep, ld::thunk_for(&mut emu, "COREDLL.DLL", "Sleep"));
    let bogus = vm::peek32(&emu, base + 0x2308).unwrap();
    let icc = vm::peek32(&emu, base + 0x2340).unwrap();
    assert_eq!(ld::describe_address(&emu, icc), "commctrl.dll!InitCommonControls");
    assert_eq!(ld::describe_address(&emu, bogus), format!("coredll.dll!#{BOGUS_ORDINAL}"));
    // The fallback logs once per export and returns 0.
    let def = ld::api_for_thunk(&emu, bogus).unwrap();
    let mut call = ApiCall { dll: def.dll, name: def.name, tid: 1, retry: 0, timed_out: false, sp: 0, regs: [0; 4] };
    for _ in 0..2 {
        assert!(matches!((def.func)(&mut emu, &mut call), ApiResult::Ret(0)));
    }
    let n = log.borrow().lines.iter().filter(|(_, _, m)| m == &format!("unimplemented coredll.dll!#{BOGUS_ORDINAL}")).count();
    assert_eq!(n, 1);
    // HLE pseudo-modules are referenced by the import and have stable handles.
    let cc = modules::find_loaded(&emu, "COMMCTRL").unwrap();
    assert_eq!(Some(cc), modules::hle_handle("commctrl.dll"));
    assert_eq!(ld::module(&emu, cc).unwrap().path, "\\Windows\\commctrl.dll");
    assert!(modules::find_loaded(&emu, "aygshell").is_none());
}

#[test]
fn thunks_are_stable_and_trap() {
    let (mut emu, _) = fake_emu(Config::default());
    let a = ld::thunk_for(&mut emu, "gwes.internal", "ButtonWndProc");
    let b = ld::thunk_for(&mut emu, "gwes.internal", "StaticWndProc");
    assert_eq!(b, a + THUNK_STRIDE);
    assert_eq!(ld::thunk_for(&mut emu, "gwes.internal", "ButtonWndProc"), a);
    assert!((THUNK_BASE..THUNK_LIMIT).contains(&a));
    assert_eq!(flags(&emu, a) & (PTE_PRESENT | PTE_TRAP | PTE_WRITE), PTE_PRESENT | PTE_TRAP);
    assert!(ld::api_for_thunk(&emu, a + 2).is_none());
    assert!(ld::api_for_thunk(&emu, a + 0x1000).is_none());
    assert_eq!(ld::describe_address(&emu, b), "gwes.internal!StaticWndProc");
}

#[test]
fn get_proc_address_guest_and_hle() {
    let (mut emu, _, base) = emu_with_dll();
    assert_eq!(ld::get_proc_address(&mut emu, base, ProcName::Name("Alpha")), base + 0x1001);
    assert_eq!(ld::get_proc_address(&mut emu, base, ProcName::Ordinal(2)), base + 0x1100);
    let llw = ld::thunk_for(&mut emu, "coredll.dll", "LoadLibraryW");
    assert_eq!(ld::get_proc_address(&mut emu, base, ProcName::Name("Beta")), llw, "forwarder to an HLE DLL");
    assert_eq!(ld::get_proc_address(&mut emu, base, ProcName::Name("Gamma")), 0);
    assert_eq!(ld::get_proc_address(&mut emu, base, ProcName::Ordinal(9)), 0);
    let core = modules::hle_handle("coredll.dll").unwrap();
    assert_eq!(ld::get_proc_address(&mut emu, core, ProcName::Name("LoadLibraryW")), llw);
    assert_eq!(ld::get_proc_address(&mut emu, core, ProcName::Ordinal(ORD_LOADLIBRARYW)), llw);
    assert_ne!(ld::get_proc_address(&mut emu, core, ProcName::Name("CreateFileW")), 0, "real coredll export");
    assert_eq!(ld::get_proc_address(&mut emu, core, ProcName::Name("NoSuchExport")), 0);
    assert_eq!(ld::get_proc_address(&mut emu, core, ProcName::Ordinal(BOGUS_ORDINAL)), 0);
    assert_eq!(ld::get_proc_address(&mut emu, 0x1234_0000, ProcName::Name("Alpha")), 0);
}

#[test]
fn finds_resources_in_guest_memory() {
    let (mut emu, _, base) = emu_with_dll();
    let (addr, size) = ld::find_resource(&mut emu, base, &ResId::Name("Custom".into()), &ResId::Name("thing".into())).unwrap();
    assert_eq!((addr, size), (base + 0x3200, 3));
    let (addr, size) = ld::find_resource(&mut emu, base, &ResId::Id(10), &ResId::Id(101)).unwrap();
    let mut b = vec![0u8; size as usize];
    assert!(vm::peek(&emu, addr, &mut b));
    assert_eq!(b, b"hello");
    assert!(ld::find_resource(&mut emu, base, &ResId::Id(10), &ResId::Id(7)).is_none());
    assert!(ld::find_resource(&mut emu, 0, &ResId::Id(10), &ResId::Id(101)).is_none(), "no exe loaded");
}

#[test]
fn refcounts_and_unloads() {
    let (mut emu, _, base) = emu_with_dll();
    let mut ctx = LoadCtx::default();
    assert_eq!(modules::load_by_name(&mut emu, "TEST", None, &mut ctx, true).unwrap(), base);
    assert!(ctx.order.is_empty(), "already initialised");
    let cc = modules::hle_handle("commctrl.dll").unwrap();
    assert!(ld::free_library(&mut emu, base));
    assert!(ld::module(&emu, base).is_some());
    assert!(ld::free_library(&mut emu, base));
    assert!(ld::module(&emu, base).is_none());
    assert_eq!(flags(&emu, base + 0x1000), 0, "pages unmapped");
    assert!(ld::module(&emu, cc).is_none(), "the import reference on commctrl was dropped");
    let core = modules::hle_handle("coredll.dll").unwrap();
    assert!(ld::module(&emu, core).is_some(), "coredll is pinned");
    assert!(ld::free_library(&mut emu, core));
    assert!(ld::module(&emu, core).is_some());
    assert!(!ld::free_library(&mut emu, base));
    let mut ctx = LoadCtx::default();
    let again = modules::load_image(&mut emu, &test_dll(), PATH, false, &mut ctx, true).unwrap();
    assert_eq!(again, base, "the freed range is reused");
}

#[test]
fn places_exe_at_preferred_base() {
    let (mut emu, _) = fake_emu(Config::default());
    let mut ctx = LoadCtx::default();
    let exe = modules::load_image(&mut emu, &test_exe(), "\\Storage Card\\app.exe", true, &mut ctx, true).unwrap();
    assert_eq!(exe, IMAGE_MIN_ADDR);
    assert_eq!(ld::main_module(&emu).unwrap().entry, IMAGE_MIN_ADDR + 0x1000);
    assert!(ld::main_module(&emu).unwrap().is_exe);
    assert_eq!(ld::describe_address(&emu, exe + 0x1004), "app.exe+0x1004");
    assert_eq!(ld::describe_address(&emu, 0x5), "0x00000005");
    // The exe is not refcounted away.
    assert!(ld::free_library(&mut emu, exe));
    assert!(ld::main_module(&emu).is_some());
    // A second image wanting the same base without relocations cannot be placed.
    let err = modules::load_image(&mut emu, &test_exe(), "\\Storage Card\\b.exe", true, &mut ctx, true).unwrap_err();
    assert!(err.msg.contains("preferred base 0x00010000"), "{}", err.msg);
    // DLLs stack up 64 KiB-aligned in the DLL region.
    let d1 = modules::load_image(&mut emu, &test_dll(), "\\x\\one.dll", false, &mut ctx, true).unwrap();
    let d2 = modules::load_image(&mut emu, &test_dll(), "\\x\\two.dll", false, &mut ctx, true).unwrap();
    assert_eq!((d1, d2), (DLL_REGION_START, DLL_REGION_START + DLL_ALIGN));
}

#[test]
fn data_file_loads_defer_binding() {
    let (mut emu, _) = fake_emu(Config::default());
    let mut ctx = LoadCtx::default();
    let base = modules::load_image(&mut emu, &test_dll(), PATH, false, &mut ctx, false).unwrap();
    assert!(ctx.order.is_empty());
    assert_eq!(vm::peek32(&emu, base + 0x2300), Some(IMAGE_ORDINAL_FLAG32 | ORD_LOADLIBRARYW as u32), "IAT untouched");
    let h = modules::load_by_name(&mut emu, "test.dll", None, &mut ctx, true).unwrap();
    assert_eq!(h, base);
    assert_eq!(ctx.order, vec![base]);
    let llw = ld::thunk_for(&mut emu, "coredll.dll", "LoadLibraryW");
    assert_eq!(vm::peek32(&emu, base + 0x2300), Some(llw));
}
