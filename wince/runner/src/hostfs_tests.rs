//! Adversarial tests of the runner's host file system: mount escapes, host device names, MoveFile and
//! SetFileTime edge cases.

use crate::hostfs::HostFs;
use std::path::PathBuf;
use wince_hle::platform::OpenMode;

const RO: OpenMode = OpenMode { write: false, create: false, truncate: false };

fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("wince-run-adv-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("root/sub")).unwrap();
    std::fs::write(d.join("secret.txt"), b"outside").unwrap();
    d
}

/// Segments made only of dots and spaces are never valid names (Win32 strips trailing dots/spaces, which can turn
/// ".. " into ".."), so they are rejected before they reach the host.
#[test]
fn no_escape_through_trailing_dots_or_spaces() {
    let d = tmp("esc");
    let mut fs = HostFs::default();
    let m = fs.add_root(d.join("root"));
    for bad in [".. ", "..  ", "... ", ". .", "sub/.. /..", ".. /secret.txt", "../secret.txt", "...", "sub/. "] {
        assert!(fs.resolve(m, bad).is_none(), "{bad:?} must be rejected");
    }
    assert!(fs.stat(m, ".. /secret.txt").is_none());
    assert!(fs.list(m, ".. ").is_none());
    assert!(fs.open(m, ".. /secret.txt", RO).is_none());
    // Ordinary names with dots still work.
    assert!(fs.resolve(m, "sub/.hidden").is_some());
    assert!(fs.resolve(m, "a..b").is_some());
    let _ = std::fs::remove_dir_all(d);
}

/// DOS device names map to devices on Windows hosts (CON would block reading the console).
#[cfg(windows)]
#[test]
fn no_dos_devices() {
    let d = tmp("dev");
    let mut fs = HostFs::default();
    let m = fs.add_root(d.join("root"));
    // Without the check, opening root\CON reads the console and root\NUL succeeds on the null device.
    for bad in ["CON", "nul", "sub/NUL", "aux.txt", "COM1", "lpt3.log", "CONIN$", "conout$", "PRN ", "Con .x"] {
        assert!(fs.resolve(m, bad).is_none(), "{bad:?} must be rejected");
        assert!(fs.open(m, bad, RO).is_none());
    }
    // Names that merely start like a device are fine.
    assert!(fs.resolve(m, "CONFIG.SYS").is_some());
    assert!(fs.resolve(m, "COM10").is_some());
    assert!(fs.resolve(m, "nully").is_some());
    let _ = std::fs::remove_dir_all(d);
}

/// MoveFile that changes only the case of a name renames it: the destination "exists" only as the same file.
#[test]
fn rename_case_only() {
    let d = tmp("case");
    let mut fs = HostFs::default();
    let m = fs.add_root(d.join("root"));
    std::fs::write(d.join("root/a.txt"), b"x").unwrap();
    std::fs::write(d.join("root/b.txt"), b"y").unwrap();
    assert!(!fs.rename(m, "a.txt", "b.txt"), "an existing different file must not be overwritten");
    assert_eq!(std::fs::read(d.join("root/b.txt")).unwrap(), b"y");
    assert!(fs.rename(m, "a.txt", "A.TXT"));
    let names: Vec<String> = fs.list(m, "").unwrap().into_iter().map(|e| e.name).collect();
    assert!(names.contains(&"A.TXT".to_string()), "{names:?}");
    assert!(!fs.rename(m, "missing", "x"));
    // Directories move too.
    assert!(fs.rename(m, "sub", "sub2"));
    assert!(fs.stat(m, "sub2").unwrap().is_dir);
    let _ = std::fs::remove_dir_all(d);
}

/// SetFileTime works on read-only files and on directories.
#[test]
fn set_times_readonly_and_dirs() {
    let d = tmp("times");
    let mut fs = HostFs::default();
    let m = fs.add_root(d.join("root"));
    let f = d.join("root/ro.txt");
    std::fs::write(&f, b"x").unwrap();
    let mut perm = std::fs::metadata(&f).unwrap().permissions();
    perm.set_readonly(true);
    std::fs::set_permissions(&f, perm.clone()).unwrap();
    assert!(fs.set_times(m, "ro.txt", None, None, Some(1_000_000_000_000.0)));
    assert!((fs.stat(m, "ro.txt").unwrap().mtime_ms - 1e12).abs() < 1000.0);
    assert!(fs.set_times(m, "sub", None, None, Some(1_100_000_000_000.0)));
    assert!((fs.stat(m, "sub").unwrap().mtime_ms - 1.1e12).abs() < 1000.0);
    assert!(!fs.set_times(m, "missing", None, None, Some(1.0)));
    #[allow(clippy::permissions_set_readonly_false)]
    perm.set_readonly(false);
    let _ = std::fs::set_permissions(&f, perm);
    let _ = std::fs::remove_dir_all(d);
}

/// A file opened read-only is not writable; two descriptors on one file are distinct.
#[test]
fn open_modes() {
    let d = tmp("modes");
    let mut fs = HostFs::default();
    let m = fs.add_root(d.join("root"));
    std::fs::write(d.join("root/f.bin"), b"abc").unwrap();
    let fd = fs.open(m, "f.bin", RO).unwrap();
    assert_eq!(fs.write(fd, 0, b"zz"), 0);
    let mut b = [0u8; 8];
    assert_eq!(fs.read(fd, 1, &mut b), 2);
    assert_eq!(fs.read(fd, 100, &mut b), 0);
    fs.close(fd);
    assert_eq!(std::fs::read(d.join("root/f.bin")).unwrap(), b"abc");
    let a = fs.open(m, "f.bin", RO).unwrap();
    let c = fs.open(m, "f.bin", OpenMode { write: true, create: false, truncate: false }).unwrap();
    assert_ne!(a, c);
    assert_eq!(fs.write(c, 3, b"d"), 1);
    assert_eq!(fs.size(a), 4);
    fs.close(a);
    fs.close(c);
    let _ = std::fs::remove_dir_all(d);
}
