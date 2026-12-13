//! Pure tests: parsing, image building, relocation, imports, exports, resources and protections.

use super::builder::*;
use crate::loader::constants::*;
use crate::loader::exports::*;
use crate::loader::modules::{dir_of, file_name, hle_dll, name_matches, with_dll_ext};
use crate::loader::resources::{self, ResError, SliceSource};
use crate::loader::{ProcName, ResId, pe};
use wince_core::abi::{PTE_EXEC, PTE_PRESENT, PTE_WRITE};

fn image_at(base: u32) -> (pe::PeFile, Vec<u8>, pe::RelocStats) {
    let f = test_dll();
    let p = pe::parse(&f).unwrap();
    let mut img = pe::build_image(&f, &p).unwrap();
    let st = pe::apply_relocations(&mut img, &p, base).unwrap();
    (p, img, st)
}

#[test]
fn parses_headers() {
    let p = pe::parse(&test_dll()).unwrap();
    assert_eq!(p.machine, IMAGE_FILE_MACHINE_THUMB);
    assert!(p.is_dll());
    assert!(p.relocatable());
    assert_eq!(p.image_base, TEST_BASE);
    assert_eq!(p.entry_rva, 0x1001);
    assert_eq!(p.size_of_image, 0x5000);
    assert_eq!(p.sections.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), [".text", ".data", ".rsrc", ".reloc"]);
    assert_eq!(p.dir(IMAGE_DIRECTORY_ENTRY_RESOURCE), pe::DataDir { rva: 0x3000, size: 0x220 });
    let exe = pe::parse(&test_exe()).unwrap();
    assert!(!exe.is_dll());
    assert!(!exe.relocatable());
}

#[test]
fn rejects_bad_images() {
    assert!(pe::parse(b"hello").is_err());
    let mut f = test_dll();
    f[0x84] = 0x4C; // machine 0x014C (i386)
    f[0x85] = 0x01;
    assert!(pe::parse(&f).unwrap_err().contains("machine"));
}

#[test]
fn builds_and_relocates() {
    let (_, img, st) = image_at(0x1000_0000);
    assert_eq!(img.len(), 0x5000);
    assert_eq!(&img[..2], b"MZ");
    assert_eq!(img[0x1005], 5);
    assert_eq!(img[0x1200], 0, "section tail is zero-filled");
    assert_eq!(pe::rd32(&img, 0x2000), Some(0x1000_1010));
    assert_eq!(pe::rd32(&img, 0x2004), Some(0x1000_2000));
    assert_eq!(pe::rd32(&img, 0x2008), Some(0x1234_5678));
    assert_eq!(st.applied, 2);
    assert_eq!(st.unsupported, vec![(7, 0x200C)]);
    let (_, same, st) = image_at(TEST_BASE);
    assert_eq!(pe::rd32(&same, 0x2000), Some(TEST_BASE + 0x1010));
    assert_eq!(st.applied, 0);
}

#[test]
fn high_and_low_relocations() {
    let f = test_dll();
    let mut p = pe::parse(&f).unwrap();
    let mut img = pe::build_image(&f, &p).unwrap();
    // Rewrite the reloc block: HIGH at 0x2000 (upper half of the pointer), LOW at 0x2008.
    let blk = [0x2000u32.to_le_bytes(), 12u32.to_le_bytes()].concat();
    img[0x4000..0x4008].copy_from_slice(&blk);
    img[0x4008..0x400A].copy_from_slice(&((IMAGE_REL_BASED_HIGH << 12) | 0x002).to_le_bytes());
    img[0x400A..0x400C].copy_from_slice(&((IMAGE_REL_BASED_LOW << 12) | 0x008).to_le_bytes());
    p.dirs[IMAGE_DIRECTORY_ENTRY_BASERELOC].size = 12;
    pe::apply_relocations(&mut img, &p, TEST_BASE + 0x0123_0010).unwrap();
    assert_eq!(pe::rd32(&img, 0x2000), Some(TEST_BASE + 0x1010 + 0x0123_0000));
    assert_eq!(pe::rd32(&img, 0x2008), Some(0x1234_5678 + 0x10));
}

#[test]
fn unrelocatable_image_cannot_move() {
    let f = test_exe();
    let p = pe::parse(&f).unwrap();
    let mut img = pe::build_image(&f, &p).unwrap();
    assert!(pe::apply_relocations(&mut img, &p, IMAGE_MIN_ADDR).is_ok());
    assert!(pe::apply_relocations(&mut img, &p, 0x1000_0000).unwrap_err().contains("no relocations"));
}

#[test]
fn parses_imports() {
    let (p, img, _) = image_at(TEST_BASE);
    let imps = parse_imports(&img, p.dir(IMAGE_DIRECTORY_ENTRY_IMPORT)).unwrap();
    assert_eq!(imps.len(), 2);
    assert_eq!(imps[0].dll, "COREDLL.dll");
    assert_eq!(
        imps[0].entries,
        vec![
            ImportEntry { iat_rva: 0x2300, what: ImportRef::Ordinal(ORD_LOADLIBRARYW) },
            ImportEntry { iat_rva: 0x2304, what: ImportRef::Name("Sleep".into()) },
            ImportEntry { iat_rva: 0x2308, what: ImportRef::Ordinal(BOGUS_ORDINAL) },
        ]
    );
    assert_eq!(imps[1].dll, "commctrl.dll");
    assert_eq!(imps[1].entries, vec![ImportEntry { iat_rva: 0x2340, what: ImportRef::Ordinal(ORD_INITCOMMONCONTROLS) }]);
}

#[test]
fn parses_exports() {
    let (p, img, _) = image_at(TEST_BASE);
    let ex = parse_exports(&img, p.dir(IMAGE_DIRECTORY_ENTRY_EXPORT));
    assert_eq!(ex.dll_name, "test.dll");
    assert_eq!(ex.ordinal_base, 1);
    assert_eq!(ex.lookup(ProcName::Name("Alpha")), Some(&ExportTarget::Rva(0x1001)));
    assert_eq!(ex.lookup(ProcName::Ordinal(2)), Some(&ExportTarget::Rva(0x1100)));
    assert_eq!(ex.lookup(ProcName::Name("Beta")), Some(&ExportTarget::Forward("COREDLL.LoadLibraryW".into())));
    assert_eq!(ex.lookup(ProcName::Ordinal(3)), ex.lookup(ProcName::Name("Beta")));
    assert_eq!(ex.lookup(ProcName::Name("alpha")), None, "export names are case-sensitive");
    assert_eq!(ex.lookup(ProcName::Ordinal(0)), None);
    assert_eq!(ex.lookup(ProcName::Ordinal(4)), None);
    assert_eq!(split_forwarder("COREDLL.LoadLibraryW"), Some(("coredll.dll".into(), ImportRef::Name("LoadLibraryW".into()))));
    assert_eq!(split_forwarder("x.#12"), Some(("x.dll".into(), ImportRef::Ordinal(12))));
    assert_eq!(split_forwarder("nodot"), None);
}

#[test]
fn finds_resources() {
    let (p, img, _) = image_at(TEST_BASE);
    let root = p.dir(IMAGE_DIRECTORY_ENTRY_RESOURCE).rva;
    let mut src = SliceSource(&img);
    let e = resources::find(&mut src, root, &ResId::Name("custom".into()), &ResId::Name("THING".into())).unwrap();
    assert_eq!((e.entry_rva, e.data_rva, e.size), (0x30D0, 0x3200, 3));
    assert_eq!(&img[0x3200..0x3203], b"abc");
    let e = resources::find(&mut src, root, &ResId::Id(10), &ResId::Id(101)).unwrap();
    assert_eq!((e.data_rva, e.size), (0x3210, 5));
    assert_eq!(resources::find(&mut src, root, &ResId::Id(3), &ResId::Id(101)), Err(ResError::TypeNotFound));
    assert_eq!(resources::find(&mut src, root, &ResId::Id(10), &ResId::Id(102)), Err(ResError::NameNotFound));
    assert_eq!(resources::find(&mut src, root, &ResId::Id(10), &ResId::Name("101".into())), Err(ResError::NameNotFound));
    assert_eq!(resources::find(&mut src, 0, &ResId::Id(10), &ResId::Id(101)), Err(ResError::NoResources));
    assert_eq!(resources::parse_res_name("#123"), ResId::Id(123));
    assert_eq!(resources::parse_res_name("#x"), ResId::Name("#x".into()));
    assert_eq!(resources::parse_res_name("MAINMENU"), ResId::Name("MAINMENU".into()));
}

#[test]
fn page_protections_follow_sections() {
    let p = pe::parse(&test_dll()).unwrap();
    let prot = pe::page_protections(&p);
    assert_eq!(prot, vec![PTE_PRESENT, PTE_PRESENT | PTE_EXEC, PTE_PRESENT | PTE_WRITE, PTE_PRESENT, PTE_PRESENT]);
}

#[test]
fn export_names_include_mangled() {
    use crate::api::{export_name, is_known_export};
    assert_eq!(export_name("coredll.dll", 528), Some("LoadLibraryW"));
    assert_eq!(export_name("COREDLL.DLL", 1095), Some("??2@YAPAXI@Z"));
    assert_eq!(export_name("coredll.dll", 1094), Some("??3@YAXPAX@Z"));
    assert_eq!(export_name("commctrl.dll", 50), Some("?DPA_Create@@YAPAU_DPA@@H@Z"));
    assert_eq!(export_name("coredll.dll", BOGUS_ORDINAL), None);
    assert!(is_known_export("coredll.dll", "??2@YAPAXI@Z"));
    assert!(is_known_export("coredll.dll", "CreateFileW"));
    assert!(!is_known_export("coredll.dll", "NoSuchExport"));
}

#[test]
fn name_helpers() {
    assert_eq!(file_name("\\Storage Card\\Bin\\PluginA.dll"), "PluginA.dll");
    assert_eq!(dir_of("\\Storage Card\\Bin\\PluginA.dll"), "\\Storage Card\\Bin");
    assert_eq!(dir_of("\\x.dll"), "");
    assert_eq!(with_dll_ext("foo"), "foo.dll");
    assert_eq!(with_dll_ext("foo.exe"), "foo.exe");
    assert_eq!(with_dll_ext("dir.x\\foo"), "dir.x\\foo.dll");
    assert!(name_matches("plugina.dll", "PluginA"));
    assert!(name_matches("plugina.dll", "\\Storage Card\\Bin\\PLUGINA.DLL"));
    assert!(!name_matches("plugina.dll", "disp"));
    assert_eq!(hle_dll("COREDLL"), Some("coredll.dll"));
    assert_eq!(hle_dll("\\Windows\\Commctrl.dll"), Some("commctrl.dll"));
    assert_eq!(hle_dll("mfcce400.dll"), None);
}
