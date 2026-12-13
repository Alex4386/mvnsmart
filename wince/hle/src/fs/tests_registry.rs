//! Registry tests: key handles, values, deletion, enumeration, buffer rules, persistence and seeding.

use super::constants::*;
use super::reg_api::{data_outcome, BufOutcome};
use super::reg_store::{self, utf16z};
use super::registry::Registry;
use super::*;
use crate::emu::{Config, RegSeed, RegSeedData};
use crate::testing::{fake_emu_with, FakePlatform};

#[test]
fn open_create_close() {
    let mut r = Registry::default();
    assert_eq!(r.open(HKEY_LOCAL_MACHINE, "Software\\Mio"), Err(ERROR_FILE_NOT_FOUND));
    let (h, d) = r.create(HKEY_LOCAL_MACHINE, "Software\\Mio\\Navi").unwrap();
    assert_eq!(d, REG_CREATED_NEW_KEY);
    assert!(h != 0 && !(HKEY_CLASSES_ROOT..=HKEY_USERS).contains(&h));
    let (h2, d) = r.create(HKEY_LOCAL_MACHINE, "SOFTWARE\\mio\\NAVI").unwrap();
    assert_eq!(d, REG_OPENED_EXISTING_KEY);
    assert_ne!(h, h2);
    let h3 = r.open(HKEY_LOCAL_MACHINE, "software\\MIO").unwrap();
    // Relative open from an opened key, and NULL/empty subkey reopens the same key.
    let h4 = r.open(h3, "Navi").unwrap();
    let h5 = r.open(h4, "").unwrap();
    r.set(h5, "x", REG_DWORD, &7u32.to_le_bytes()).unwrap();
    assert_eq!(r.query(h, "X").unwrap().data, 7u32.to_le_bytes());
    // Case is preserved in the stored name.
    assert_eq!(r.enum_key(HKEY_LOCAL_MACHINE, 0).unwrap(), "Software");
    for k in [h, h2, h3, h4, h5] {
        assert_eq!(r.close(k), Ok(()));
    }
    assert_eq!(r.close(h), Err(ERROR_INVALID_HANDLE));
    assert_eq!(r.close(HKEY_CURRENT_USER), Ok(()));
    assert_eq!(r.open(0x1234, "x"), Err(ERROR_INVALID_HANDLE));
}

#[test]
fn values_and_deletion() {
    let mut r = Registry::default();
    let (h, _) = r.create(HKEY_CURRENT_USER, "A").unwrap();
    assert_eq!(r.query(h, "missing"), Err(ERROR_FILE_NOT_FOUND));
    r.set(h, "", REG_SZ, &utf16z("default")).unwrap();
    r.set(h, "Name", REG_SZ, &utf16z("x")).unwrap();
    r.set(h, "name", REG_EXPAND_SZ, &utf16z("%y%")).unwrap();
    r.set(h, "Bin", REG_BINARY, &[1, 2, 3]).unwrap();
    r.set(h, "Multi", REG_MULTI_SZ, &reg_store::seed_value(&RegSeedData::MultiSz(vec!["a".into(), "b".into()])).1).unwrap();
    let v = r.query(h, "NAME").unwrap();
    assert_eq!((v.name.as_str(), v.ty), ("Name", REG_EXPAND_SZ));
    assert_eq!(r.query(h, "").unwrap().data, utf16z("default"));
    assert_eq!(r.query(h, "Multi").unwrap().data, vec![b'a', 0, 0, 0, b'b', 0, 0, 0, 0, 0]);
    let info = r.info(h).unwrap();
    assert_eq!(info.values, 4);
    assert_eq!(info.max_value_name_len, 5);
    assert_eq!(info.max_value_len, 16);
    assert_eq!(r.enum_value(h, 1).unwrap().name, "Name");
    assert_eq!(r.enum_value(h, 4), Err(ERROR_NO_MORE_ITEMS));
    assert_eq!(r.delete_value(h, "bin"), Ok(()));
    assert_eq!(r.delete_value(h, "bin"), Err(ERROR_FILE_NOT_FOUND));
    // Recursive delete, and handles to deleted keys.
    let (sub, _) = r.create(h, "B\\C\\D").unwrap();
    assert_eq!(r.info(h).unwrap().subkeys, 1);
    assert_eq!(r.delete_key(HKEY_CURRENT_USER, "a\\b"), Ok(()));
    assert_eq!(r.query(sub, "x"), Err(ERROR_KEY_DELETED));
    assert_eq!(r.delete_key(HKEY_CURRENT_USER, "a\\b"), Err(ERROR_FILE_NOT_FOUND));
    assert_eq!(r.delete_key(HKEY_CURRENT_USER, ""), Err(ERROR_ACCESS_DENIED));
    assert_eq!(r.enum_key(h, 0), Err(ERROR_NO_MORE_ITEMS));
}

#[test]
fn enumeration_order() {
    let mut r = Registry::default();
    for k in ["zeta", "Alpha", "mid"] {
        r.create(HKEY_USERS, k).unwrap();
    }
    let names: Vec<String> = (0..3).map(|i| r.enum_key(HKEY_USERS, i).unwrap().to_string()).collect();
    assert_eq!(names, ["Alpha", "mid", "zeta"]);
    let info = r.info(HKEY_USERS).unwrap();
    assert_eq!((info.subkeys, info.max_subkey_len), (3, 5));
}

#[test]
fn buffer_rules() {
    // Size query: NULL data pointer.
    assert_eq!(data_outcome(10, false, true, 0), BufOutcome { code: ERROR_SUCCESS, copy: false, size: 10 });
    // Short buffer.
    assert_eq!(data_outcome(10, true, true, 9), BufOutcome { code: ERROR_MORE_DATA, copy: false, size: 10 });
    // Exact fit.
    assert_eq!(data_outcome(10, true, true, 10), BufOutcome { code: ERROR_SUCCESS, copy: true, size: 10 });
    // Data without a size pointer.
    assert_eq!(data_outcome(10, true, false, 0).code, ERROR_INVALID_PARAMETER);
    // Type-only query.
    assert_eq!(data_outcome(10, false, false, 0).code, ERROR_SUCCESS);
}

#[test]
fn paths_and_snapshot_roundtrip() {
    let mut r = Registry::default();
    assert!(r.set_path("HKEY_LOCAL_MACHINE\\Software\\X", "v", REG_DWORD, &[1, 0, 0, 0]));
    assert!(r.set_path("HKCU\\Y\\Z", "s", REG_SZ, &utf16z("k")));
    assert!(!r.set_path("HKEY_NOPE\\Y", "s", REG_SZ, &[]));
    assert_eq!(r.get_path("hklm\\software\\x", "V"), Some((REG_DWORD, vec![1, 0, 0, 0])));
    assert!(r.dirty);
    let snap = reg_store::serialize(&r);
    let mut r2 = Registry::default();
    assert!(reg_store::deserialize(&mut r2, &snap));
    assert_eq!(r2.roots, r.roots);
    assert!(!reg_store::deserialize(&mut r2, b"garbage"));
    assert!(!reg_store::deserialize(&mut r2, &snap[..snap.len() - 3]));
    assert_eq!(r2.get_path("HKEY_CURRENT_USER\\Y\\Z", "s"), Some((REG_SZ, utf16z("k"))));
}

#[test]
fn seed_persist_reload() {
    let seed = vec![
        RegSeed { key: "HKEY_LOCAL_MACHINE\\Software\\App".into(), value: "Lang".into(), data: RegSeedData::Sz("ko".into()) },
        RegSeed { key: "HKEY_LOCAL_MACHINE\\Software\\App".into(), value: "Vol".into(), data: RegSeedData::Dword(3) },
    ];
    let cfg = Config { registry_seed: seed.clone(), ..Config::default() };
    let p = FakePlatform::new();
    let (mut emu, _) = fake_emu_with(p, cfg.clone());
    assert_eq!(registry_get(&mut emu, "HKEY_LOCAL_MACHINE\\Software\\App", "Lang"), Some((REG_SZ, utf16z("ko"))));
    // A program change persists and wins over the seed on the next boot.
    registry_set(&mut emu, "HKEY_LOCAL_MACHINE\\Software\\App", "Vol", REG_DWORD, &9u32.to_le_bytes());
    flush_registry(&mut emu);
    assert!(!emu.fs.registry.dirty);
    let mut p2 = FakePlatform::new();
    let stored = emu.plat.storage_get(REGISTRY_STORAGE_KEY).expect("registry persisted");
    p2.storage.insert(REGISTRY_STORAGE_KEY.to_string(), stored);
    let (mut emu2, _) = fake_emu_with(p2, cfg);
    assert_eq!(registry_get(&mut emu2, "HKLM\\Software\\App", "Vol"), Some((REG_DWORD, 9u32.to_le_bytes().to_vec())));
    assert_eq!(registry_get(&mut emu2, "HKLM\\Software\\App", "Lang"), Some((REG_SZ, utf16z("ko"))));
}

#[test]
fn flush_is_debounced() {
    let mut p = FakePlatform::new();
    p.tick_ms = 0.0;
    let (mut emu, _) = fake_emu_with(p, Config::default());
    registry_set(&mut emu, "HKCU\\A", "x", REG_DWORD, &[0; 4]);
    // Clock has not advanced since init: nothing written yet.
    assert!(emu.plat.storage_get(REGISTRY_STORAGE_KEY).is_none());
    assert!(emu.fs.registry.dirty);
    serial_push(&mut emu, "COM1:", b"");
    assert!(emu.plat.storage_get(REGISTRY_STORAGE_KEY).is_none());
    flush_registry(&mut emu);
    assert!(emu.plat.storage_get(REGISTRY_STORAGE_KEY).is_some());
}
