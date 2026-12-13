//! Auditor's adversarial tests: the places where a plausible implementation is subtly wrong.

use super::constants::*;
use super::path::{components, valid_names, wildcard_match};
use super::registry::Registry;
use super::serial::{read_plan, read_step, ReadPlan, ReadStep, Serial};
use super::vfs::Vfs;
use super::*;
use crate::emu::Config;
use crate::testing::{fake_emu_with, FakePlatform};

fn c(p: &str) -> Vec<String> {
    components(p)
}

fn mem_vfs() -> (Vfs, FakePlatform) {
    let mut v = Vfs::default();
    v.init_root(0.0);
    (v, FakePlatform::new())
}

#[test]
fn object_store_writes_are_bounded() {
    let (mut v, mut p) = mem_vfs();
    let f = v.create(&mut p, &c("\\Temp\\sparse.bin"), CREATE_NEW, true, 0).unwrap().file;
    // A write far past the end (e.g. after SetFilePointer to 4 GiB) must not try to allocate gigabytes (or wrap a
    // usize on wasm32): it reports nothing written, which WriteFile turns into ERROR_DISK_FULL.
    assert_eq!(v.write(&mut p, f, 0x1_0000_0000, b"x"), 0);
    assert_eq!(v.write(&mut p, f, OBJECT_STORE_SIZE, b"x"), 0);
    assert_eq!(v.size(&mut p, f), 0);
    // SetEndOfFile beyond the free space fails; within it, it extends with zeros.
    assert!(!v.truncate(&mut p, f, OBJECT_STORE_SIZE + 1));
    assert!(v.truncate(&mut p, f, 16));
    assert_eq!(v.size(&mut p, f), 16);
    // Rewriting existing bytes never needs free space, even when the store is full.
    assert!(v.truncate(&mut p, f, OBJECT_STORE_SIZE));
    assert_eq!(v.mem_free(), 0);
    assert_eq!(v.write(&mut p, f, 100, b"abc"), 3);
    assert_eq!(v.write(&mut p, f, OBJECT_STORE_SIZE - 1, b"yz"), 0);
    // Shrinking always works and frees space.
    assert!(v.truncate(&mut p, f, 10));
    assert_eq!(v.mem_free(), OBJECT_STORE_SIZE - 10);
    v.close(&mut p, f);
}

#[test]
fn illegal_names_are_rejected() {
    assert!(valid_names(&c("\\Storage Card\\Data\\map 01.dat")));
    assert!(valid_names(&c("\\한글 폴더\\파일.txt")));
    assert!(!valid_names(&c("\\Temp\\a*b")));
    assert!(!valid_names(&c("\\Temp\\what?")));
    assert!(!valid_names(&c("\\Temp\\a:b")));
    assert!(!valid_names(&c("\\Temp\\tab\there")));
    let (mut v, mut p) = mem_vfs();
    assert_eq!(v.create(&mut p, &c("\\Temp\\*.txt"), CREATE_ALWAYS, true, 0), Err(ERROR_INVALID_NAME));
    assert_eq!(v.create(&mut p, &c("\\Temp\\a|b"), OPEN_ALWAYS, true, 0), Err(ERROR_INVALID_NAME));
    assert_eq!(v.mkdir(&mut p, &c("\\Temp\\d?r")), Err(ERROR_INVALID_NAME));
    let f = v.create(&mut p, &c("\\Temp\\ok.txt"), CREATE_NEW, true, 0).unwrap().file;
    v.close(&mut p, f);
    assert_eq!(v.rename(&mut p, &c("\\Temp\\ok.txt"), &c("\\Temp\\<bad>")), Err(ERROR_INVALID_NAME));
    assert!(v.stat(&mut p, &c("\\Temp\\ok.txt")).is_some());
    // Nothing was created by the failed calls.
    let names: Vec<String> = v.list(&mut p, &c("\\Temp")).unwrap().into_iter().map(|(n, _)| n).collect();
    assert_eq!(names, ["ok.txt"]);
}

#[test]
fn nested_mount_parents_are_reachable() {
    let mut p = FakePlatform::new();
    p.add_file(4, "Maps/world.map", b"MAP");
    let (mut emu, _) = fake_emu_with(p, Config::default());
    assert!(mount(&mut emu, "\\Media\\SD Card", 4));
    // The parent of the mount point is a directory, and listing walks down to the mount.
    let media = stat(&mut emu, "\\media").expect("parent of a mount point exists");
    assert!(media.is_dir);
    assert!(list(&mut emu, "\\").unwrap().iter().any(|e| e.name == "Media" && e.is_dir));
    let inner = list(&mut emu, "\\Media").unwrap();
    assert_eq!(inner.len(), 1);
    assert_eq!(inner[0].name, "SD Card");
    assert_eq!(stat(&mut emu, "\\Media\\SD Card").unwrap().attributes, FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_TEMPORARY);
    assert_eq!(read_all(&mut emu, "\\MEDIA\\sd card\\maps\\WORLD.MAP").unwrap(), b"MAP");
    // Duplicate mounts still fail and do not disturb anything.
    assert!(!mount(&mut emu, "\\media\\sd card", 9));
}

#[test]
fn stale_registry_handle_stays_deleted_after_recreate() {
    let mut r = Registry::default();
    let (parent, _) = r.create(HKEY_LOCAL_MACHINE, "Software\\Vendor").unwrap();
    let (child, _) = r.create(parent, "Settings\\Deep").unwrap();
    let (sibling, _) = r.create(parent, "Other").unwrap();
    r.set(child, "v", REG_DWORD, &1u32.to_le_bytes()).unwrap();
    assert_eq!(r.delete_key(parent, "SETTINGS"), Ok(()));
    // Re-creating the same path must not resurrect the old handle onto the new key.
    let (fresh, disp) = r.create(HKEY_LOCAL_MACHINE, "Software\\Vendor\\Settings\\Deep").unwrap();
    assert_eq!(disp, REG_CREATED_NEW_KEY);
    assert_eq!(r.query(child, "v"), Err(ERROR_KEY_DELETED));
    assert_eq!(r.set(child, "w", REG_DWORD, &[0; 4]), Err(ERROR_KEY_DELETED));
    assert_eq!(r.query(fresh, "v"), Err(ERROR_FILE_NOT_FOUND));
    // Handles outside the deleted subtree are unaffected; stale handles still close cleanly.
    assert!(r.set(sibling, "s", REG_DWORD, &[0; 4]).is_ok());
    assert!(r.set(parent, "p", REG_DWORD, &[0; 4]).is_ok());
    assert_eq!(r.close(child), Ok(()));
    assert_eq!(r.close(child), Err(ERROR_INVALID_HANDLE));
}

#[test]
fn comm_events_rxflag_and_rxchar() {
    let mut s = Serial::default();
    let gps = s.open("COM3:", Some("G".into()));
    let dead = s.open("COM9:", None);
    s.ports.get_mut(&gps).unwrap().dcb[DCB_OFF_EVTCHAR] = b'\n';
    s.ports.get_mut(&gps).unwrap().mask = EV_RXFLAG;
    s.ports.get_mut(&dead).unwrap().mask = EV_RXCHAR | EV_RXFLAG;
    assert_eq!(s.pending_events(gps), 0);
    s.push("G", b"$GPGGA,123");
    // Data without the event character: EV_RXFLAG does not fire, and EV_RXCHAR is not monitored.
    assert_eq!(s.pending_events(gps), 0);
    s.push("G", b"*4F\r\n");
    assert_eq!(s.pending_events(gps), EV_RXFLAG);
    s.ports.get_mut(&gps).unwrap().mask = EV_RXCHAR | EV_RXFLAG;
    assert_eq!(s.pending_events(gps), EV_RXCHAR | EV_RXFLAG);
    // Reading past the event character clears EV_RXFLAG; the rest still raises EV_RXCHAR.
    s.read(gps, 15);
    s.push("G", b"$GP");
    assert_eq!(s.pending_events(gps), EV_RXCHAR);
    s.read(gps, 100);
    assert_eq!(s.pending_events(gps), 0);
    // A non-GPS port never sees data, and a closed port has no events.
    assert_eq!(s.pending_events(dead), 0);
    s.close(gps);
    assert_eq!(s.pending_events(gps), 0);
}

#[test]
fn serial_read_timeout_end_to_end() {
    // GPS reader with a 1 s total timeout for 512 bytes and a 50 ms interval: returns as soon as a sentence is in.
    let mut s = Serial::default();
    let h = s.open("COM1:", Some("G".into()));
    let plan = read_plan(&[50, 0, 1000, 0, 0], 512);
    assert_eq!(read_step(plan, s.available(h).unwrap(), false, 0.0), ReadStep::Block { min_bytes: 1, timeout_ms: Some(1000) });
    s.push("G", b"$GPRMC\r\n");
    assert_eq!(read_step(plan, s.available(h).unwrap(), false, 300.0), ReadStep::Return);
    assert_eq!(s.read(h, 512), b"$GPRMC\r\n");
    // MAXDWORD/MAXDWORD/constant: block for at most the constant; an elapsed retry never re-blocks for the full time.
    let plan = read_plan(&[MAXDWORD, MAXDWORD, 200, 0, 0], 64);
    assert_eq!(plan, ReadPlan::Wait { min_bytes: 1, timeout_ms: Some(200) });
    assert_eq!(read_step(plan, 0, false, 199.2), ReadStep::Block { min_bytes: 1, timeout_ms: Some(1) });
    assert_eq!(read_step(plan, 0, false, 200.0), ReadStep::Return);
    // Total timeout only (no interval): waits for all n bytes even when some are already there.
    let plan = read_plan(&[0, 1, 10, 0, 0], 20);
    assert_eq!(plan, ReadPlan::Wait { min_bytes: 20, timeout_ms: Some(30) });
    assert_eq!(read_step(plan, 19, false, 5.0), ReadStep::Block { min_bytes: 20, timeout_ms: Some(25) });
    assert_eq!(read_step(plan, 19, true, 30.0), ReadStep::Return);
}

#[test]
fn wildcard_corner_cases() {
    // '*' must backtrack correctly.
    assert!(wildcard_match("*ab*ab", "xabyabab"));
    assert!(!wildcard_match("*ab*ab", "xabyaba"));
    assert!(wildcard_match("a*", "a"));
    assert!(wildcard_match("*.*", ".hidden"));
    assert!(wildcard_match("*.map", "서울.MAP"));
    assert!(!wildcard_match("?", ""));
    assert!(wildcard_match("??.dat", "ab.dat"));
    assert!(!wildcard_match("??.dat", "abc.dat"));
}

#[test]
fn find_skips_nothing_and_sees_new_mounts() {
    let (mut v, mut p) = mem_vfs();
    for n in ["b.txt", "A.TXT", "c.bin"] {
        let f = v.create(&mut p, &c(&format!("\\Temp\\{n}")), CREATE_NEW, true, 0).unwrap().file;
        v.close(&mut p, f);
    }
    let (_, hits) = super::dir_api::find_matches(&mut v, &mut p, "\\temp\\*.txt").unwrap();
    let mut names: Vec<&str> = hits.iter().map(|(n, _)| n.as_str()).collect();
    names.sort();
    assert_eq!(names, ["A.TXT", "b.txt"]);
    assert!(v.add_mount("\\Temp\\Card", 2));
    let (_, hits) = super::dir_api::find_matches(&mut v, &mut p, "\\Temp\\*").unwrap();
    let card = hits.iter().find(|(n, _)| n == "Card").expect("mount point listed by FindFirstFile");
    assert_eq!(card.1.attributes, FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_TEMPORARY);
}
