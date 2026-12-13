//! Adversarial tests added by the audit: semantics where a plausible implementation is subtly wrong.

use super::builder::*;
use crate::emu::Config;
use crate::loader::constants::*;
use crate::loader::modules::{self, LoadCtx, name_matches, with_dll_ext};
use crate::loader::resources::{self, SliceSource};
use crate::loader::{self as ld, ProcName, ResId, pe, vm};
use crate::platform::LogLevel;
use crate::testing::fake_emu;
use wince_core::abi::{PTE_EXEC, PTE_PRESENT, PTE_WRITE};

/// File offset of the .data section of `test_dll()` (headers 0x400 + .text raw 0x200).
const DATA_FILE_OFF: usize = 0x600;
/// File offset of IMAGE_FILE_HEADER.Characteristics in builder images (e_lfanew 0x80 + 4 + 18).
const CHARACTERISTICS_OFF: usize = 0x96;
/// RVA of the forwarder string "COREDLL.LoadLibraryW" in `test_dll()`.
const FORWARDER_RVA: usize = 0x2660;
const PATH: &str = "\\Windows\\test.dll";

fn put16(b: &mut [u8], o: usize, v: u16) {
    b[o..o + 2].copy_from_slice(&v.to_le_bytes());
}

/// test_dll() with export "Beta" forwarding to `target` instead of COREDLL.LoadLibraryW.
fn dll_with_forwarder(target: &str) -> Vec<u8> {
    let mut f = test_dll();
    let at = DATA_FILE_OFF + (FORWARDER_RVA - 0x2000);
    f[at..at + 0x20].fill(0);
    put_str(&mut f, at, target);
    f
}

#[test]
fn highadj_relocation_takes_two_slots() {
    let f = test_dll();
    let mut p = pe::parse(&f).unwrap();
    let mut img = pe::build_image(&f, &p).unwrap();
    // Block for page 0x2000: HIGHADJ on the high half of the dword at 0x2000 (whose low half 0x1010 follows in the
    // next slot), then a HIGHLOW at 0x2004, then padding.
    let lo = pe::rd16(&img, 0x2000).unwrap();
    assert_eq!(lo, 0x1010);
    put32(&mut img, 0x4000, 0x2000);
    put32(&mut img, 0x4004, 16);
    put16(&mut img, 0x4008, (IMAGE_REL_BASED_HIGHADJ << 12) | 0x002);
    put16(&mut img, 0x400A, lo);
    put16(&mut img, 0x400C, (IMAGE_REL_BASED_HIGHLOW << 12) | 0x004);
    put16(&mut img, 0x400E, IMAGE_REL_BASED_ABSOLUTE << 12);
    p.dirs[IMAGE_DIRECTORY_ENTRY_BASERELOC].size = 16;
    let before_2010 = pe::rd32(&img, 0x2010).unwrap();
    // A delta whose low half carries into the high half: 0x00101010 + 0xF000 = 0x00110010.
    let st = pe::apply_relocations(&mut img, &p, TEST_BASE + 0xF000).unwrap();
    assert!(st.unsupported.is_empty(), "{:?}", st.unsupported);
    assert_eq!(st.applied, 2);
    assert_eq!(pe::rd16(&img, 0x2002), Some(0x0011), "HIGHADJ rounds with the low half");
    assert_eq!(pe::rd16(&img, 0x2000), Some(0x1010), "HIGHADJ patches only the high half");
    assert_eq!(pe::rd32(&img, 0x2004), Some(TEST_BASE + 0x2000 + 0xF000), "the entry after the pair is still applied");
    assert_eq!(pe::rd32(&img, 0x2010), Some(before_2010), "the low-half slot is not a relocation of its own");
}

#[test]
fn malformed_relocation_blocks_terminate() {
    let f = test_dll();
    let p = pe::parse(&f).unwrap();
    let mut img = pe::build_image(&f, &p).unwrap();
    put32(&mut img, 0x4004, 0xFFFF_FFF8);
    // Terminates (the block is clipped to the directory) and still applies the entries inside the directory.
    let st = pe::apply_relocations(&mut img, &p, DLL_REGION_START).unwrap();
    assert_eq!(st.applied, 2);
    // A HIGHADJ whose second slot lies outside the block is an error, not a read of the next block.
    let mut img = pe::build_image(&f, &p).unwrap();
    put32(&mut img, 0x4004, 10);
    put16(&mut img, 0x4008, (IMAGE_REL_BASED_HIGHADJ << 12) | 0x002);
    assert!(pe::apply_relocations(&mut img, &p, DLL_REGION_START).unwrap_err().contains("HIGHADJ"));
}

#[test]
fn resources_take_the_first_language() {
    const ROOT: u32 = 0x1000;
    const RT_STRING: u32 = 6;
    let mut b = vec![0u8; 0x1300];
    let r = ROOT as usize;
    // root: 1 id entry (RT_STRING) -> 0x18
    put16(&mut b, r + 14, 1);
    put32(&mut b, r + 16, RT_STRING);
    put32(&mut b, r + 20, IMAGE_RESOURCE_DATA_IS_DIRECTORY | 0x18);
    // names: 1 id entry (1) -> 0x30
    put16(&mut b, r + 0x18 + 14, 1);
    put32(&mut b, r + 0x28, 1);
    put32(&mut b, r + 0x2C, IMAGE_RESOURCE_DATA_IS_DIRECTORY | 0x30);
    // languages: 0x409 then 0x412
    put16(&mut b, r + 0x30 + 14, 2);
    put32(&mut b, r + 0x40, 0x409);
    put32(&mut b, r + 0x44, 0x60);
    put32(&mut b, r + 0x48, 0x412);
    put32(&mut b, r + 0x4C, 0x70);
    put32(&mut b, r + 0x60, 0x1100);
    put32(&mut b, r + 0x64, 4);
    put32(&mut b, r + 0x70, 0x1200);
    put32(&mut b, r + 0x74, 8);
    let e = resources::find(&mut SliceSource(&b), ROOT, &ResId::Id(RT_STRING as u16), &ResId::Id(1)).unwrap();
    assert_eq!((e.entry_rva, e.data_rva, e.size), (ROOT + 0x60, 0x1100, 4));
    // A string lookup never matches an id entry, even one whose value happens to be a valid name offset.
    assert!(resources::find(&mut SliceSource(&b), ROOT, &ResId::Name("#6x".into()), &ResId::Id(1)).is_err());
}

#[test]
fn shared_pages_get_the_union_of_protections() {
    let mut p = pe::parse(&test_dll()).unwrap();
    // .data starts in the middle of .text's page.
    p.sections[1].va = 0x1800;
    let prot = pe::page_protections(&p);
    assert_eq!(prot[1], PTE_PRESENT | PTE_EXEC | PTE_WRITE);
    assert_eq!(prot[2], PTE_PRESENT, ".data (0x700 bytes) now ends inside page 1; page 2 is a read-only gap");
    assert_eq!(prot[0], PTE_PRESENT, "headers stay read-only");
}

#[test]
fn a_dll_cannot_be_the_process_image() {
    let (mut emu, _) = fake_emu(Config::default());
    let mut ctx = LoadCtx::default();
    let err = modules::load_image(&mut emu, &test_dll(), "\\x\\test.exe", true, &mut ctx, true).unwrap_err();
    assert_eq!(err.code, ERROR_BAD_EXE_FORMAT);
    assert!(ld::main_module(&emu).is_none());
}

#[test]
fn placement_rules() {
    let (mut emu, _) = fake_emu(Config::default());
    let mut ctx = LoadCtx::default();
    // A relocatable exe whose preferred base is taken moves into the DLL region.
    assert!(vm::map_page(&mut emu, TEST_BASE, PTE_PRESENT));
    let mut f = test_dll();
    let ch = u16::from_le_bytes([f[CHARACTERISTICS_OFF], f[CHARACTERISTICS_OFF + 1]]) & !IMAGE_FILE_DLL;
    put16(&mut f, CHARACTERISTICS_OFF, ch);
    let exe = modules::load_image(&mut emu, &f, "\\x\\reloc.exe", true, &mut ctx, true).unwrap();
    assert_eq!(exe, DLL_REGION_START);
    assert_eq!(vm::peek32(&emu, exe + 0x2000), Some(exe + 0x1010), "relocated");
    // A non-relocatable image whose preferred base is taken cannot be loaded as a library either.
    let (mut emu, _) = fake_emu(Config::default());
    modules::load_image(&mut emu, &test_exe(), "\\x\\a.exe", true, &mut ctx, true).unwrap();
    let err = modules::load_image(&mut emu, &test_exe(), "\\x\\b.exe", false, &mut ctx, true).unwrap_err();
    assert!(err.msg.contains("preferred base"), "{}", err.msg);
}

#[test]
fn self_forwarder_loop_fails_without_pinning_the_module() {
    let (mut emu, log) = fake_emu(Config::default());
    let mut ctx = LoadCtx::default();
    let base = modules::load_image(&mut emu, &dll_with_forwarder("TEST.Beta"), PATH, false, &mut ctx, true).unwrap();
    assert_eq!(ld::get_proc_address(&mut emu, base, ProcName::Name("Beta")), 0);
    assert!(log.borrow().lines.iter().any(|(l, _, m)| *l == LogLevel::Error && m.contains("forwarder chain too long")));
    assert_eq!(emu.loader.modules[&base].refcount, 1, "references taken along the failed chain are dropped");
    assert!(ld::free_library(&mut emu, base));
    assert!(ld::module(&emu, base).is_none(), "one FreeLibrary unloads it");
}

#[test]
fn self_forwarder_by_ordinal_resolves_without_pinning() {
    let (mut emu, _) = fake_emu(Config::default());
    let mut ctx = LoadCtx::default();
    let base = modules::load_image(&mut emu, &dll_with_forwarder("test.#1"), PATH, false, &mut ctx, true).unwrap();
    assert_eq!(ld::get_proc_address(&mut emu, base, ProcName::Name("Beta")), base + 0x1001);
    assert!(!emu.loader.modules[&base].deps.contains(&base));
    assert!(ld::free_library(&mut emu, base));
    assert!(ld::module(&emu, base).is_none());
}

#[test]
fn repeated_get_proc_address_of_a_forwarder_does_not_leak() {
    let (mut emu, _) = fake_emu(Config::default());
    let mut ctx = LoadCtx::default();
    let base = modules::load_image(&mut emu, &test_dll(), PATH, false, &mut ctx, true).unwrap();
    let core = modules::hle_handle("coredll.dll").unwrap();
    let rc = emu.loader.modules[&core].refcount;
    let deps = emu.loader.modules[&base].deps.len();
    for _ in 0..50 {
        assert_ne!(ld::get_proc_address(&mut emu, base, ProcName::Name("Beta")), 0);
    }
    assert_eq!(emu.loader.modules[&core].refcount, rc);
    assert_eq!(emu.loader.modules[&base].deps.len(), deps);
}

#[test]
fn mangled_coredll_exports_resolve_by_ordinal() {
    let (mut emu, _) = fake_emu(Config::default());
    let core = modules::hle_handle("coredll.dll").unwrap();
    let new = ld::get_proc_address(&mut emu, core, ProcName::Ordinal(1095));
    assert_ne!(new, 0);
    assert_eq!(ld::describe_address(&emu, new), "coredll.dll!??2@YAPAXI@Z");
    assert_eq!(ld::get_proc_address(&mut emu, 0, ProcName::Name("x")), 0, "no exe: NULL module finds nothing");
}

#[test]
fn owned_apis_are_registered() {
    let (emu, _) = fake_emu(Config::default());
    for name in [
        "DisableThreadLibraryCalls",
        "FindResourceW",
        "FindResource",
        "FreeLibrary",
        "GetModuleFileNameW",
        "GetModuleHandleW",
        "GetProcAddressW",
        "GetProcAddressA",
        "LoadLibraryW",
        "LoadLibraryExW",
        "LoadResource",
        "SizeofResource",
    ] {
        assert!(emu.api.get("coredll.dll", name).is_some(), "{name} not registered");
        assert!(crate::api::is_known_export("coredll.dll", name), "{name} is not a coredll export");
    }
}

#[test]
fn trailing_dot_means_no_extension() {
    assert_eq!(with_dll_ext("foo."), "foo");
    assert_eq!(with_dll_ext("\\dir\\foo."), "\\dir\\foo");
    assert!(name_matches("foo", "FOO."));
    assert!(!name_matches("foo.dll", "foo."));
}

#[test]
fn profile_patches_change_the_loaded_image_where_the_expected_bytes_are() {
    let cfg = crate::config_json::parse_config(
        br#"{"patches": [
            {"module": "TEST.DLL", "rva": "0x1004", "expect": "04 05 06 07", "bytes": "aa bb cc dd", "name": "by rva"},
            {"module": "test.dll", "addr": "0x101010", "bytes": [1, 2, 3, 4], "name": "by preferred address"},
            {"module": "test.dll", "rva": "0x1020", "expect": "ffffffff", "bytes": "00000000", "name": "other build"},
            {"module": "other.dll", "rva": "0x1000", "bytes": "00", "name": "not this module"}
        ]}"#,
    )
    .unwrap();
    assert_eq!(TEST_BASE + 0x1010, 0x10_1010, "the second patch targets rva 0x1010 at the preferred base");
    let (mut emu, log) = fake_emu(cfg);
    let mut ctx = LoadCtx::default();
    let base = modules::load_image(&mut emu, &test_dll(), PATH, false, &mut ctx, true).unwrap();
    assert_eq!(vm::peek32(&emu, base + 0x1004), Some(0xddcc_bbaa));
    assert_eq!(vm::peek32(&emu, base + 0x1010), Some(0x0403_0201));
    assert_eq!(vm::peek32(&emu, base + 0x1020), Some(0x2322_2120), "a patch whose expected bytes differ is skipped");
    assert_eq!(vm::peek32(&emu, base + 0x1000), Some(0x0302_0100));
    let lines = &log.borrow().lines;
    assert!(lines.iter().any(|(l, _, m)| *l == LogLevel::Warn && m.contains("\"other build\" skipped") && m.contains("20212223")));
    assert_eq!(lines.iter().filter(|(_, _, m)| m.contains("applied")).count(), 2);
}
