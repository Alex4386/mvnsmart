//! Host file system for the runner: each --mount maps an id to a host directory; relative paths are validated so
//! the guest can never escape its mount.

use crate::constants::*;
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use wince_hle::platform::{HostDirEntry, HostStat, OpenMode};

#[derive(Default)]
pub struct HostFs {
    roots: Vec<PathBuf>,
    files: HashMap<u32, File>,
    next_fd: u32,
}

fn ms(t: std::io::Result<SystemTime>) -> f64 {
    t.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0.0, |d| d.as_secs_f64() * 1000.0)
}

fn from_ms(v: f64) -> Option<SystemTime> {
    (v.is_finite() && v >= 0.0).then(|| UNIX_EPOCH + Duration::from_secs_f64(v / 1000.0))
}

#[cfg(windows)]
fn host_attributes(m: &std::fs::Metadata) -> u32 {
    use std::os::windows::fs::MetadataExt;
    m.file_attributes() & (FILE_ATTRIBUTE_READONLY | FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM)
}

#[cfg(not(windows))]
fn host_attributes(m: &std::fs::Metadata) -> u32 {
    let _ = (FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_SYSTEM);
    if m.permissions().readonly() { FILE_ATTRIBUTE_READONLY } else { 0 }
}

/// One path segment is safe to append to a mount root.
fn valid_segment(seg: &str) -> bool {
    // Win32 strips trailing dots and spaces, so a segment of only those could become "." or "..".
    if seg.trim_end_matches(['.', ' ']).is_empty() {
        return false;
    }
    if seg.chars().any(|c| matches!(c, '\\' | ':' | '\0') || (c as u32) < 0x20) {
        return false;
    }
    !(cfg!(windows) && is_dos_device(seg))
}

/// "CON", "nul.txt", "COM1 ", ...: Windows opens a device for these in any directory.
pub fn is_dos_device(seg: &str) -> bool {
    let base = seg.split('.').next().unwrap_or("").trim_end_matches(' ').to_ascii_uppercase();
    if DOS_DEVICE_NAMES.contains(&base.as_str()) {
        return true;
    }
    let mut chars = base.chars();
    let prefix: String = chars.by_ref().take(3).collect();
    let rest: Vec<char> = chars.collect();
    DOS_PORT_PREFIXES.contains(&prefix.as_str())
        && rest.len() == 1
        && (rest[0].is_ascii_digit() || matches!(rest[0], '\u{B9}' | '\u{B2}' | '\u{B3}'))
}

/// Same file on disk (e.g. a case-only rename on a case-insensitive host).
fn same_file(a: &std::path::Path, b: &std::path::Path) -> bool {
    matches!((std::fs::canonicalize(a), std::fs::canonicalize(b)), (Ok(x), Ok(y)) if x == y)
}

/// Opens `p` (file or directory) only to change its times.
#[cfg(windows)]
fn open_for_times(p: &std::path::Path) -> std::io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    OpenOptions::new().access_mode(FILE_WRITE_ATTRIBUTES).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(p)
}

#[cfg(not(windows))]
fn open_for_times(p: &std::path::Path) -> std::io::Result<File> {
    OpenOptions::new().read(true).open(p)
}

pub fn stat_of(m: &std::fs::Metadata) -> HostStat {
    HostStat {
        is_dir: m.is_dir(),
        size: if m.is_dir() { 0 } else { m.len() },
        attributes: host_attributes(m),
        ctime_ms: ms(m.created()),
        mtime_ms: ms(m.modified()),
        atime_ms: ms(m.accessed()),
    }
}

impl HostFs {
    /// Adds a mount and returns its id.
    pub fn add_root(&mut self, dir: PathBuf) -> u32 {
        self.roots.push(dir);
        self.roots.len() as u32 - 1
    }

    /// Host path of `rel` under mount `mount`. Rejects empty segments, segments made only of dots and spaces ("..",
    /// ".. ", "..."), drive letters, streams, control characters and (on Windows) DOS device names.
    pub fn resolve(&self, mount: u32, rel: &str) -> Option<PathBuf> {
        let mut p = self.roots.get(mount as usize)?.clone();
        let rel = rel.trim_matches('/');
        if rel.is_empty() {
            return Some(p);
        }
        for seg in rel.split('/') {
            if !valid_segment(seg) {
                return None;
            }
            p.push(seg);
        }
        Some(p)
    }

    pub fn stat(&self, mount: u32, rel: &str) -> Option<HostStat> {
        std::fs::metadata(self.resolve(mount, rel)?).ok().map(|m| stat_of(&m))
    }

    pub fn list(&self, mount: u32, rel: &str) -> Option<Vec<HostDirEntry>> {
        let rd = std::fs::read_dir(self.resolve(mount, rel)?).ok()?;
        let mut v: Vec<HostDirEntry> = rd
            .filter_map(|e| e.ok())
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                // Follow symlinks like stat does.
                let m = std::fs::metadata(e.path()).ok()?;
                Some(HostDirEntry { name, stat: stat_of(&m) })
            })
            .collect();
        v.sort_by(|a, b| a.name.cmp(&b.name));
        Some(v)
    }

    pub fn open(&mut self, mount: u32, rel: &str, mode: OpenMode) -> Option<u32> {
        let path = self.resolve(mount, rel)?;
        if path.is_dir() {
            return None;
        }
        let write = mode.write || mode.create || mode.truncate;
        let f = OpenOptions::new().read(true).write(write).create(mode.create).truncate(mode.truncate).open(&path).ok()?;
        self.next_fd = self.next_fd.wrapping_add(1).max(1);
        while self.files.contains_key(&self.next_fd) {
            self.next_fd = self.next_fd.wrapping_add(1).max(1);
        }
        self.files.insert(self.next_fd, f);
        Some(self.next_fd)
    }

    pub fn read(&mut self, fd: u32, pos: u64, buf: &mut [u8]) -> usize {
        let Some(f) = self.files.get_mut(&fd) else { return 0 };
        if f.seek(SeekFrom::Start(pos)).is_err() {
            return 0;
        }
        let mut done = 0;
        while done < buf.len() {
            match f.read(&mut buf[done..]) {
                Ok(0) => break,
                Ok(n) => done += n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        done
    }

    pub fn write(&mut self, fd: u32, pos: u64, data: &[u8]) -> usize {
        let Some(f) = self.files.get_mut(&fd) else { return 0 };
        if f.seek(SeekFrom::Start(pos)).is_err() {
            return 0;
        }
        let mut done = 0;
        while done < data.len() {
            match f.write(&data[done..]) {
                Ok(0) => break,
                Ok(n) => done += n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        done
    }

    pub fn size(&mut self, fd: u32) -> u64 {
        self.files.get(&fd).and_then(|f| f.metadata().ok()).map_or(0, |m| m.len())
    }

    pub fn truncate(&mut self, fd: u32, len: u64) -> bool {
        self.files.get(&fd).is_some_and(|f| f.set_len(len).is_ok())
    }

    pub fn flush(&mut self, fd: u32) {
        if let Some(f) = self.files.get_mut(&fd) {
            let _ = f.flush();
        }
    }

    pub fn close(&mut self, fd: u32) {
        self.files.remove(&fd);
    }

    pub fn mkdir(&self, mount: u32, rel: &str) -> bool {
        self.resolve(mount, rel).is_some_and(|p| std::fs::create_dir(p).is_ok())
    }

    pub fn remove(&self, mount: u32, rel: &str) -> bool {
        self.resolve(mount, rel).is_some_and(|p| p.is_file() && std::fs::remove_file(p).is_ok())
    }

    pub fn rmdir(&self, mount: u32, rel: &str) -> bool {
        self.resolve(mount, rel).is_some_and(|p| std::fs::remove_dir(p).is_ok())
    }

    /// Fails if the destination exists as a different file (MoveFile semantics); a case-only rename of the same
    /// file on a case-insensitive host is allowed. Works for files and directories.
    pub fn rename(&self, mount: u32, from: &str, to: &str) -> bool {
        let (Some(f), Some(t)) = (self.resolve(mount, from), self.resolve(mount, to)) else { return false };
        if !f.exists() || (t.exists() && !same_file(&f, &t)) {
            return false;
        }
        std::fs::rename(f, t).is_ok()
    }

    /// Works on read-only files and directories, like SetFileTime on a CE handle.
    pub fn set_times(&self, mount: u32, rel: &str, ctime: Option<f64>, atime: Option<f64>, mtime: Option<f64>) -> bool {
        let Some(p) = self.resolve(mount, rel) else { return false };
        let Ok(f) = open_for_times(&p) else { return false };
        let mut t = std::fs::FileTimes::new();
        if let Some(a) = atime.and_then(from_ms) {
            t = t.set_accessed(a);
        }
        if let Some(m) = mtime.and_then(from_ms) {
            t = t.set_modified(m);
        }
        #[cfg(windows)]
        if let Some(c) = ctime.and_then(from_ms) {
            use std::os::windows::fs::FileTimesExt;
            t = t.set_created(c);
        }
        #[cfg(not(windows))]
        let _ = ctime;
        f.set_times(t).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_roundtrip() {
        let dir = std::env::temp_dir().join(format!("wince-run-fs-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("Bin")).unwrap();
        let mut fs = HostFs::default();
        let m = fs.add_root(dir.clone());
        assert!(fs.resolve(m, "../x").is_none());
        assert!(fs.resolve(m, "a//b").is_none());
        assert!(fs.resolve(m, "C:/x").is_none());
        assert!(fs.resolve(7, "x").is_none());
        assert!(fs.stat(m, "").unwrap().is_dir);
        let w = OpenMode { write: true, create: true, truncate: true };
        let fd = fs.open(m, "Bin/a.txt", w).unwrap();
        assert_eq!(fs.write(fd, 0, b"hello"), 5);
        assert_eq!(fs.write(fd, 7, b"!"), 1);
        assert_eq!(fs.size(fd), 8);
        let mut b = [9u8; 16];
        assert_eq!(fs.read(fd, 3, &mut b), 5);
        assert_eq!(&b[..5], b"lo\0\0!");
        assert!(fs.truncate(fd, 2));
        fs.close(fd);
        assert_eq!(fs.stat(m, "Bin/a.txt").unwrap().size, 2);
        assert!(fs.open(m, "Bin", OpenMode { write: false, create: false, truncate: false }).is_none());
        assert!(fs.open(m, "none.txt", OpenMode { write: false, create: false, truncate: false }).is_none());
        let l = fs.list(m, "Bin").unwrap();
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].name, "a.txt");
        assert!(fs.set_times(m, "Bin/a.txt", None, None, Some(1_000_000_000_000.0)));
        assert!((fs.stat(m, "Bin/a.txt").unwrap().mtime_ms - 1e12).abs() < 1000.0);
        assert!(fs.mkdir(m, "D"));
        assert!(!fs.mkdir(m, "D"));
        assert!(fs.rename(m, "Bin/a.txt", "D/b.txt"));
        assert!(!fs.rename(m, "Bin/a.txt", "D/b.txt"));
        assert!(!fs.rmdir(m, "D"));
        assert!(!fs.remove(m, "D"));
        assert!(fs.remove(m, "D/b.txt"));
        assert!(fs.rmdir(m, "D"));
        assert!(fs.list(m, "D").is_none());
        let _ = std::fs::remove_dir_all(dir);
    }
}
