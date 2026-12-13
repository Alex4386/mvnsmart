//! VFS tests: paths, mounts, listing, the CreateFile disposition matrix, namespace operations, FindFirstFile.

use super::constants::*;
use super::dir_api::find_matches;
use super::path::{com_port_name, components, is_device_name, split_find_spec, wildcard_match};
use super::vfs::Vfs;
use super::*;
use crate::emu::Config;
use crate::testing::{fake_emu_with, FakePlatform};

fn c(p: &str) -> Vec<String> {
    components(p)
}

fn emu_with(p: FakePlatform) -> Emu {
    fake_emu_with(p, Config::default()).0
}

/// A Vfs over a FakePlatform with mount 0 at \Storage Card and mount 1 at \Storage Card\Maps.
fn setup() -> (Vfs, FakePlatform) {
    let mut p = FakePlatform::new();
    p.add_file(0, "Bin/App.exe", b"MZ app");
    p.add_file(0, "Data/a.txt", b"hello");
    p.add_file(1, "seoul.map", b"0123456789");
    let mut v = Vfs::default();
    v.init_root(0.0);
    assert!(v.add_mount("\\Storage Card", 0));
    assert!(v.add_mount("/storage card/Maps/", 1));
    (v, p)
}

#[test]
fn normalize_paths() {
    assert_eq!(normalize("\\Storage Card\\Bin\\..\\x"), "\\Storage Card\\x");
    assert_eq!(normalize("/a/./b//c/"), "\\a\\b\\c");
    assert_eq!(normalize("rel\\file.txt"), "\\rel\\file.txt");
    assert_eq!(normalize("\\..\\..\\x"), "\\x");
    assert_eq!(normalize(""), "\\");
    assert_eq!(normalize("\\"), "\\");
    assert_eq!(super::normalize("\\Windows\\"), "\\Windows");
}

#[test]
fn wildcards() {
    assert!(wildcard_match("*.*", "noext"));
    assert!(wildcard_match("*", "a.b.c"));
    assert!(wildcard_match("*.TXT", "readme.txt"));
    assert!(!wildcard_match("*.txt", "readme.txt.bak"));
    assert!(wildcard_match("a?c", "ABC"));
    assert!(!wildcard_match("a?c", "ac"));
    assert!(wildcard_match("map*", "map_seoul.dat"));
    assert!(wildcard_match("foo.*", "foo"));
    assert!(wildcard_match("foo.*", "foo.bar"));
    assert!(!wildcard_match("foo.*", "foobar"));
    assert!(wildcard_match("exact.dat", "EXACT.DAT"));
    assert!(wildcard_match("*a*b*", "xxaxxbxx"));
}

#[test]
fn find_spec_and_devices() {
    assert_eq!(split_find_spec("\\Storage Card\\*.map"), (c("\\Storage Card"), "*.map".to_string()));
    assert_eq!(split_find_spec("\\dir\\"), (c("\\dir"), String::new()));
    assert_eq!(split_find_spec("x"), (vec![], "x".to_string()));
    assert_eq!(com_port_name("COM1:").as_deref(), Some("COM1:"));
    assert_eq!(com_port_name("com7").as_deref(), Some("COM7:"));
    assert_eq!(com_port_name("\\$device\\COM2").as_deref(), Some("COM2:"));
    assert_eq!(com_port_name("COMMON.txt"), None);
    assert!(is_device_name("GPD0:"));
    assert!(!is_device_name("a.txt"));
}

#[test]
fn root_and_mount_listing() {
    let (mut v, mut p) = setup();
    let root = v.list(&mut p, &[]).unwrap();
    let names: Vec<&str> = root.iter().map(|(n, _)| n.as_str()).collect();
    for d in ROOT_DIRS {
        assert!(names.contains(d), "{d} missing");
    }
    let sc = root.iter().find(|(n, _)| n == "Storage Card").unwrap();
    assert!(sc.1.is_dir);
    assert_eq!(sc.1.attributes, FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_TEMPORARY);
    // The nested mount shows up inside the outer mount's listing.
    let inner = v.list(&mut p, &c("\\storage card")).unwrap();
    assert!(inner.iter().any(|(n, s)| n == "Maps" && s.attributes & FILE_ATTRIBUTE_TEMPORARY != 0));
    assert!(inner.iter().any(|(n, s)| n == "Bin" && s.is_dir));
    // Not a directory / missing.
    assert!(v.list(&mut p, &c("\\Storage Card\\Data\\a.txt")).is_none());
    assert!(v.list(&mut p, &c("\\nope")).is_none());
    // Duplicate mount fails; unmount works.
    assert!(!v.add_mount("\\STORAGE CARD", 3));
    assert!(v.remove_mount("\\storage card\\maps"));
    assert!(!v.remove_mount("\\storage card\\maps"));
}

#[test]
fn longest_prefix_and_case_insensitive_host() {
    let (mut v, mut p) = setup();
    let s = v.stat(&mut p, &c("\\Storage Card\\Maps\\SEOUL.MAP")).unwrap();
    assert_eq!(s.size, 10);
    assert!(!s.is_dir);
    assert_eq!(s.attributes, FILE_ATTRIBUTE_ARCHIVE);
    let s = v.stat(&mut p, &c("\\storage card\\bin\\app.EXE")).unwrap();
    assert_eq!(s.size, 6);
    assert!(v.stat(&mut p, &c("\\Storage Card\\seoul.map")).is_none());
    assert_eq!(v.missing_error(&mut p, &c("\\Storage Card\\x.bin")), ERROR_FILE_NOT_FOUND);
    assert_eq!(v.missing_error(&mut p, &c("\\Storage Card\\nodir\\x.bin")), ERROR_PATH_NOT_FOUND);
    let f = v.open_existing(&mut p, &c("\\STORAGE CARD\\maps\\Seoul.map"), false).unwrap();
    let mut buf = [0u8; 4];
    assert_eq!(v.read(&mut p, f, 3, &mut buf), 4);
    assert_eq!(&buf, b"3456");
    assert_eq!(v.size(&mut p, f), 10);
    v.close(&mut p, f);
}

#[test]
fn disposition_matrix() {
    let (mut v, mut p) = setup();
    for base in ["\\Temp", "\\Storage Card\\Data"] {
        let file = c(&format!("{base}\\new.bin"));
        // OPEN_EXISTING / TRUNCATE_EXISTING on a missing file.
        assert_eq!(v.create(&mut p, &file, OPEN_EXISTING, false, 0), Err(ERROR_FILE_NOT_FOUND));
        assert_eq!(v.create(&mut p, &file, TRUNCATE_EXISTING, true, 0), Err(ERROR_FILE_NOT_FOUND));
        // CREATE_NEW creates.
        let cr = v.create(&mut p, &file, CREATE_NEW, true, 0).unwrap();
        assert!(!cr.existed);
        assert_eq!(v.write(&mut p, cr.file, 0, b"abcdef"), 6);
        v.close(&mut p, cr.file);
        assert_eq!(v.create(&mut p, &file, CREATE_NEW, true, 0), Err(ERROR_FILE_EXISTS));
        // OPEN_ALWAYS keeps contents and reports existence.
        let cr = v.create(&mut p, &file, OPEN_ALWAYS, false, 0).unwrap();
        assert!(cr.existed);
        assert_eq!(v.size(&mut p, cr.file), 6);
        v.close(&mut p, cr.file);
        // TRUNCATE_EXISTING needs write access, then empties.
        assert_eq!(v.create(&mut p, &file, TRUNCATE_EXISTING, false, 0), Err(ERROR_INVALID_PARAMETER));
        let cr = v.create(&mut p, &file, TRUNCATE_EXISTING, true, 0).unwrap();
        assert_eq!(v.size(&mut p, cr.file), 0);
        v.write(&mut p, cr.file, 0, b"xyz");
        v.close(&mut p, cr.file);
        // CREATE_ALWAYS truncates an existing file.
        let cr = v.create(&mut p, &file, CREATE_ALWAYS, true, 0).unwrap();
        assert!(cr.existed);
        assert_eq!(v.size(&mut p, cr.file), 0);
        v.close(&mut p, cr.file);
        // OPEN_ALWAYS on a missing file creates it.
        let other = c(&format!("{base}\\other.bin"));
        let cr = v.create(&mut p, &other, OPEN_ALWAYS, true, 0).unwrap();
        assert!(!cr.existed);
        v.close(&mut p, cr.file);
        // Missing directory, directories, bad disposition.
        let deep = c(&format!("{base}\\nodir\\f.bin"));
        assert_eq!(v.create(&mut p, &deep, CREATE_ALWAYS, true, 0), Err(ERROR_PATH_NOT_FOUND));
        assert_eq!(v.create(&mut p, &c(base), OPEN_EXISTING, false, 0), Err(ERROR_ACCESS_DENIED));
        assert_eq!(v.create(&mut p, &file, 0, false, 0), Err(ERROR_INVALID_PARAMETER));
        assert_eq!(v.create(&mut p, &file, 6, false, 0), Err(ERROR_INVALID_PARAMETER));
        // Read-only files refuse write opens.
        v.set_attrs(&mut p, &file, FILE_ATTRIBUTE_READONLY).unwrap();
        assert_eq!(v.stat(&mut p, &file).unwrap().attributes, FILE_ATTRIBUTE_READONLY);
        assert_eq!(v.create(&mut p, &file, OPEN_EXISTING, true, 0), Err(ERROR_ACCESS_DENIED));
        assert_eq!(v.delete_file(&mut p, &file), Err(ERROR_ACCESS_DENIED));
        assert!(v.create(&mut p, &file, OPEN_EXISTING, false, 0).is_ok());
        v.set_attrs(&mut p, &file, FILE_ATTRIBUTE_NORMAL).unwrap();
        assert_eq!(v.stat(&mut p, &file).unwrap().attributes, FILE_ATTRIBUTE_NORMAL);
    }
    assert_eq!(v.create(&mut p, &[], OPEN_EXISTING, false, 0), Err(ERROR_ACCESS_DENIED));
}

#[test]
fn namespace_operations() {
    let (mut v, mut p) = setup();
    // mkdir / rmdir
    assert_eq!(v.mkdir(&mut p, &c("\\Temp\\d")), Ok(()));
    assert_eq!(v.mkdir(&mut p, &c("\\temp\\D")), Err(ERROR_ALREADY_EXISTS));
    assert_eq!(v.mkdir(&mut p, &c("\\x\\y")), Err(ERROR_PATH_NOT_FOUND));
    let f = v.create(&mut p, &c("\\Temp\\d\\f.txt"), CREATE_NEW, true, 0).unwrap().file;
    v.write(&mut p, f, 0, b"data");
    assert_eq!(v.delete_file(&mut p, &c("\\Temp\\d\\f.txt")), Err(ERROR_SHARING_VIOLATION));
    v.close(&mut p, f);
    assert_eq!(v.rmdir(&mut p, &c("\\Temp\\d")), Err(ERROR_DIR_NOT_EMPTY));
    assert_eq!(v.rmdir(&mut p, &c("\\Temp\\d\\f.txt")), Err(ERROR_DIRECTORY));
    assert_eq!(v.rmdir(&mut p, &c("\\Storage Card")), Err(ERROR_ACCESS_DENIED));
    // copy within mem and across to a host mount
    assert_eq!(v.copy_file(&mut p, &c("\\Temp\\d\\f.txt"), &c("\\Temp\\g.txt"), true), Ok(()));
    assert_eq!(v.copy_file(&mut p, &c("\\Temp\\d\\f.txt"), &c("\\Temp\\g.txt"), true), Err(ERROR_FILE_EXISTS));
    assert_eq!(v.copy_file(&mut p, &c("\\Temp\\d\\f.txt"), &c("\\Temp\\g.txt"), false), Ok(()));
    assert_eq!(v.copy_file(&mut p, &c("\\Temp\\nope"), &c("\\Temp\\h"), false), Err(ERROR_FILE_NOT_FOUND));
    assert_eq!(v.copy_file(&mut p, &c("\\Temp\\g.txt"), &c("\\Storage Card\\g.txt"), false), Ok(()));
    assert_eq!(v.stat(&mut p, &c("\\Storage Card\\G.TXT")).unwrap().size, 4);
    // move: rename in place, across volumes, onto existing
    assert_eq!(v.rename(&mut p, &c("\\Temp\\g.txt"), &c("\\Temp\\d\\f.txt")), Err(ERROR_ALREADY_EXISTS));
    assert_eq!(v.rename(&mut p, &c("\\Temp\\g.txt"), &c("\\My Documents\\moved.txt")), Ok(()));
    assert!(v.stat(&mut p, &c("\\Temp\\g.txt")).is_none());
    assert_eq!(v.rename(&mut p, &c("\\My Documents\\moved.txt"), &c("\\Storage Card\\Data\\m.txt")), Ok(()));
    assert!(v.stat(&mut p, &c("\\My Documents\\moved.txt")).is_none());
    assert_eq!(v.stat(&mut p, &c("\\Storage Card\\Data\\m.txt")).unwrap().size, 4);
    assert_eq!(v.rename(&mut p, &c("\\Storage Card\\Data\\m.txt"), &c("\\Storage Card\\Bin\\m2.txt")), Ok(()));
    assert_eq!(v.rename(&mut p, &c("\\Temp\\d"), &c("\\Storage Card\\d")), Err(ERROR_NOT_SAME_DEVICE));
    assert_eq!(v.rename(&mut p, &c("\\Temp"), &c("\\Temp\\d\\inner")), Err(ERROR_ACCESS_DENIED));
    assert_eq!(v.rename(&mut p, &c("\\Temp\\d"), &c("\\Windows\\d2")), Ok(()));
    assert!(v.stat(&mut p, &c("\\Windows\\d2\\f.txt")).is_some());
    // delete
    assert_eq!(v.delete_file(&mut p, &c("\\Windows\\d2\\f.txt")), Ok(()));
    assert_eq!(v.delete_file(&mut p, &c("\\Windows\\d2\\f.txt")), Err(ERROR_FILE_NOT_FOUND));
    assert_eq!(v.delete_file(&mut p, &c("\\Windows\\d2")), Err(ERROR_ACCESS_DENIED));
    assert_eq!(v.rmdir(&mut p, &c("\\Windows\\d2")), Ok(()));
    assert_eq!(v.delete_file(&mut p, &c("\\Storage Card\\Bin\\m2.txt")), Ok(()));
}

#[test]
fn find_matches_and_layout() {
    let (mut v, mut p) = setup();
    let (dir, hits) = find_matches(&mut v, &mut p, "\\Storage Card\\*.*").unwrap();
    assert_eq!(dir, "\\Storage Card");
    let names: Vec<&str> = hits.iter().map(|(n, _)| n.as_str()).collect();
    assert!(names.contains(&"Bin") && names.contains(&"Data") && names.contains(&"Maps"));
    let (_, hits) = find_matches(&mut v, &mut p, "/storage card/data/*.TXT").unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].0, "a.txt");
    let (_, hits) = find_matches(&mut v, &mut p, "\\storage card").unwrap();
    assert_eq!(hits[0].0, "Storage Card");
    assert_eq!(find_matches(&mut v, &mut p, "\\Storage Card\\*.zzz").unwrap_err(), ERROR_FILE_NOT_FOUND);
    assert_eq!(find_matches(&mut v, &mut p, "\\nodir\\*.*").unwrap_err(), ERROR_PATH_NOT_FOUND);
    assert_eq!(find_matches(&mut v, &mut p, "\\Windows\\").unwrap_err(), ERROR_FILE_NOT_FOUND);

    let st = VfsStat { is_dir: false, size: 0x1_0000_0005, attributes: FILE_ATTRIBUTE_ARCHIVE, ctime_ms: 0.0, mtime_ms: 1000.0, atime_ms: 0.0 };
    let b = super::guest::find_data_bytes("ab", &st, 0x1234);
    assert_eq!(b.len(), 560);
    assert_eq!(FIND_DATA_SIZE, 560);
    assert_eq!(u32::from_le_bytes(b[0..4].try_into().unwrap()), FILE_ATTRIBUTE_ARCHIVE);
    assert_eq!(u64::from_le_bytes(b[4..12].try_into().unwrap()), 116_444_736_000_000_000);
    assert_eq!(u64::from_le_bytes(b[20..28].try_into().unwrap()), 116_444_736_010_000_000);
    assert_eq!(u32::from_le_bytes(b[28..32].try_into().unwrap()), 1);
    assert_eq!(u32::from_le_bytes(b[32..36].try_into().unwrap()), 5);
    assert_eq!(u32::from_le_bytes(b[36..40].try_into().unwrap()), 0x1234);
    assert_eq!(&b[40..46], &[b'a', 0, b'b', 0, 0, 0]);
}

#[test]
fn emu_level_contract() {
    let mut p = FakePlatform::new();
    p.add_file(7, "Bin/App.exe", b"MZ....");
    let mut emu = emu_with(p);
    assert!(mount(&mut emu, "\\Storage Card", 7));
    assert!(stat(&mut emu, "\\Windows").unwrap().is_dir);
    let l = list(&mut emu, "\\").unwrap();
    assert!(l.iter().any(|e| e.name == "Storage Card" && e.is_dir));
    assert_eq!(read_all(&mut emu, "\\storage card\\bin\\app.exe").unwrap(), b"MZ....");
    assert!(read_all(&mut emu, "\\storage card\\bin\\none.exe").is_none());
    assert!(open_file(&mut emu, "\\Windows", false).is_none());
    let f = open_file(&mut emu, "\\Storage Card\\Bin\\App.exe", true).unwrap();
    assert_eq!(file_write(&mut emu, f, 6, b"!!"), 2);
    assert_eq!(file_size(&mut emu, f), 8);
    let mut b = [0u8; 8];
    assert_eq!(file_read(&mut emu, f, 0, &mut b), 8);
    assert_eq!(&b, b"MZ....!!");
    file_close(&mut emu, f);
    assert!(unmount(&mut emu, "\\Storage Card"));
    assert!(stat(&mut emu, "\\Storage Card").is_none());
}

#[test]
fn deleted_open_file_survives_until_close() {
    let (mut v, mut p) = setup();
    let f = v.create(&mut p, &c("\\Temp\\x"), CREATE_NEW, true, 0).unwrap().file;
    v.write(&mut p, f, 0, b"1234");
    let id = v.mem.lookup(&c("\\Temp\\x")).unwrap();
    v.mem.unlink(id);
    assert!(v.stat(&mut p, &c("\\Temp\\x")).is_none());
    assert_eq!(v.size(&mut p, f), 4);
    v.close(&mut p, f);
    assert!(!v.is_open(f));
}

#[test]
fn store_usage() {
    let (mut v, mut p) = setup();
    let (total, free) = super::dir_api::volume_space(&mut v, &mut p, &[]);
    assert_eq!(total, OBJECT_STORE_SIZE);
    assert_eq!(free, OBJECT_STORE_SIZE);
    let f = v.create(&mut p, &c("\\Temp\\big"), CREATE_NEW, true, 0).unwrap().file;
    v.write(&mut p, f, 0, &[0u8; 1000]);
    let (_, free) = super::dir_api::volume_space(&mut v, &mut p, &[]);
    assert_eq!(free, OBJECT_STORE_SIZE - 1000);
    let (total, _) = super::dir_api::volume_space(&mut v, &mut p, &c("\\Storage Card\\Bin"));
    assert_eq!(total, HOST_VOLUME_TOTAL);
}
