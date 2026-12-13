//! Open VFS files (VfsFile tokens): opening with every CreateFile disposition, and positioned I/O.

use super::constants::*;
use super::vfs::{host_to_vfs, key_of, mem_stat, ms_now, Loc, OpenFile, Vfs};
use super::{VfsFile, VfsStat};
use crate::platform::{OpenMode, Platform};

/// The result of a successful `Vfs::create`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Created {
    pub file: VfsFile,
    /// The file existed before (CreateFileW then sets ERROR_ALREADY_EXISTS for CREATE_ALWAYS/OPEN_ALWAYS).
    pub existed: bool,
}

impl Vfs {
    fn add_token(&mut self, of: OpenFile) -> VfsFile {
        self.next_token = self.next_token.wrapping_add(1).max(1);
        while self.open.contains_key(&self.next_token) {
            self.next_token = self.next_token.wrapping_add(1).max(1);
        }
        if let OpenFile::Mem { node } = of {
            self.mem.open_ref(node);
        }
        self.open.insert(self.next_token, of);
        VfsFile(self.next_token)
    }

    /// Opens an existing regular file.
    pub fn open_existing(&mut self, plat: &mut dyn Platform, comps: &[String], write: bool) -> Result<VfsFile, u32> {
        self.create(plat, comps, OPEN_EXISTING, write, 0).map(|c| c.file)
    }

    /// CreateFileW's disposition matrix. `write` = GENERIC_WRITE requested. `attrs` = dwFlagsAndAttributes.
    pub fn create(&mut self, plat: &mut dyn Platform, comps: &[String], disposition: u32, write: bool, attrs: u32) -> Result<Created, u32> {
        if !(CREATE_NEW..=TRUNCATE_EXISTING).contains(&disposition) {
            return Err(ERROR_INVALID_PARAMETER);
        }
        if disposition == TRUNCATE_EXISTING && !write {
            return Err(ERROR_INVALID_PARAMETER);
        }
        if comps.is_empty() {
            return Err(ERROR_ACCESS_DENIED);
        }
        if !super::path::valid_names(comps) {
            return Err(ERROR_INVALID_NAME);
        }
        let truncating = matches!(disposition, CREATE_ALWAYS | TRUNCATE_EXISTING);
        let new_attrs = (attrs & SETTABLE_ATTRIBUTES) | FILE_ATTRIBUTE_ARCHIVE;
        match self.stat(plat, comps) {
            Some(st) if st.is_dir => Err(ERROR_ACCESS_DENIED),
            Some(st) => {
                if disposition == CREATE_NEW {
                    return Err(ERROR_FILE_EXISTS);
                }
                if (write || truncating) && st.attributes & FILE_ATTRIBUTE_READONLY != 0 {
                    return Err(ERROR_ACCESS_DENIED);
                }
                let f = self.open_loc(plat, comps, write || truncating, false, truncating)?;
                if disposition == CREATE_ALWAYS {
                    self.set_attrs_unchecked(plat, comps, new_attrs);
                }
                Ok(Created { file: f, existed: true })
            }
            None => {
                if !self.parent_is_dir(plat, comps) {
                    return Err(ERROR_PATH_NOT_FOUND);
                }
                if matches!(disposition, OPEN_EXISTING | TRUNCATE_EXISTING) {
                    return Err(ERROR_FILE_NOT_FOUND);
                }
                let f = self.open_loc(plat, comps, true, true, true)?;
                self.set_attrs_unchecked(plat, comps, new_attrs);
                Ok(Created { file: f, existed: false })
            }
        }
    }

    fn open_loc(&mut self, plat: &mut dyn Platform, comps: &[String], write: bool, create: bool, truncate: bool) -> Result<VfsFile, u32> {
        match self.resolve(plat, comps) {
            Loc::Mem(c) => {
                let id = match self.mem.lookup(&c) {
                    Some(id) => id,
                    None if create => {
                        let parent = self.mem.lookup(&c[..c.len() - 1]).ok_or(ERROR_PATH_NOT_FOUND)?;
                        let now = ms_now(plat);
                        self.mem.create(parent, &c[c.len() - 1], false, now)
                    }
                    None => return Err(ERROR_FILE_NOT_FOUND),
                };
                if truncate {
                    let now = ms_now(plat);
                    let n = self.mem.get_mut(id).unwrap();
                    n.data.clear();
                    n.mtime_ms = now;
                }
                Ok(self.add_token(OpenFile::Mem { node: id }))
            }
            Loc::Host { mount, rel, at_root } => {
                if at_root {
                    return Err(ERROR_ACCESS_DENIED);
                }
                let fd = plat.fs_open(mount, &rel, OpenMode { write, create, truncate }).ok_or(ERROR_ACCESS_DENIED)?;
                Ok(self.add_token(OpenFile::Host { mount, rel, fd, key: key_of(comps) }))
            }
        }
    }

    pub fn read(&mut self, plat: &mut dyn Platform, f: VfsFile, pos: u64, buf: &mut [u8]) -> usize {
        match self.open.get(&f.0) {
            Some(OpenFile::Host { fd, .. }) => {
                let fd = *fd;
                let mut done = 0;
                while done < buf.len() {
                    let n = plat.fs_read(fd, pos + done as u64, &mut buf[done..]);
                    if n == 0 {
                        break;
                    }
                    done += n;
                }
                done
            }
            Some(OpenFile::Mem { node }) => {
                let Some(n) = self.mem.get(*node) else { return 0 };
                if pos >= n.data.len() as u64 {
                    return 0;
                }
                let p = pos as usize;
                let cnt = buf.len().min(n.data.len() - p);
                buf[..cnt].copy_from_slice(&n.data[p..p + cnt]);
                cnt
            }
            None => 0,
        }
    }

    pub fn write(&mut self, plat: &mut dyn Platform, f: VfsFile, pos: u64, data: &[u8]) -> usize {
        match self.open.get(&f.0) {
            Some(OpenFile::Host { fd, .. }) => plat.fs_write(*fd, pos, data),
            Some(OpenFile::Mem { node }) => {
                let node = *node;
                let now = ms_now(plat);
                let old_len = self.mem.get(node).map_or(0, |n| n.data.len() as u64);
                // The object store is bounded: growing a file past the free space writes nothing (disk full), and
                // never reaches a usize overflow on wasm32.
                let end = pos.saturating_add(data.len() as u64);
                if end > old_len && end - old_len > self.mem_free() {
                    return 0;
                }
                let Some(n) = self.mem.get_mut(node) else { return 0 };
                let (start, end) = (pos as usize, end as usize);
                if n.data.len() < end {
                    n.data.resize(end, 0);
                }
                n.data[start..end].copy_from_slice(data);
                n.mtime_ms = now;
                n.attrs |= FILE_ATTRIBUTE_ARCHIVE;
                data.len()
            }
            None => 0,
        }
    }

    pub fn size(&mut self, plat: &mut dyn Platform, f: VfsFile) -> u64 {
        match self.open.get(&f.0) {
            Some(OpenFile::Host { fd, .. }) => plat.fs_size(*fd),
            Some(OpenFile::Mem { node }) => self.mem.get(*node).map_or(0, |n| n.data.len() as u64),
            None => 0,
        }
    }

    pub fn truncate(&mut self, plat: &mut dyn Platform, f: VfsFile, len: u64) -> bool {
        match self.open.get(&f.0) {
            Some(OpenFile::Host { fd, .. }) => plat.fs_truncate(*fd, len),
            Some(OpenFile::Mem { node }) => {
                let node = *node;
                let now = ms_now(plat);
                let old_len = self.mem.get(node).map_or(0, |n| n.data.len() as u64);
                if len > old_len && len - old_len > self.mem_free() {
                    return false;
                }
                match self.mem.get_mut(node) {
                    Some(n) => {
                        n.data.resize(len as usize, 0);
                        n.mtime_ms = now;
                        true
                    }
                    None => false,
                }
            }
            None => false,
        }
    }

    pub fn flush(&mut self, plat: &mut dyn Platform, f: VfsFile) {
        if let Some(OpenFile::Host { fd, .. }) = self.open.get(&f.0) {
            plat.fs_flush(*fd);
        }
    }

    pub fn close(&mut self, plat: &mut dyn Platform, f: VfsFile) {
        match self.open.remove(&f.0) {
            Some(OpenFile::Host { fd, .. }) => plat.fs_close(fd),
            Some(OpenFile::Mem { node }) => self.mem.close_ref(node),
            None => {}
        }
    }

    /// Free bytes in the in-memory object store.
    pub fn mem_free(&self) -> u64 {
        OBJECT_STORE_SIZE.saturating_sub(self.mem.used_bytes())
    }

    pub fn is_open(&self, f: VfsFile) -> bool {
        self.open.contains_key(&f.0)
    }

    /// Metadata of an open file (size from the open file itself).
    pub fn token_stat(&mut self, plat: &mut dyn Platform, f: VfsFile) -> Option<VfsStat> {
        match self.open.get(&f.0)? {
            OpenFile::Host { mount, rel, fd, key } => {
                let (mount, rel, fd) = (*mount, rel.clone(), *fd);
                let ov = self.host_attrs.get(key).copied();
                let mut st = plat.fs_stat(mount, &rel).map(|h| host_to_vfs(&h, ov)).unwrap_or_else(|| VfsStat {
                    attributes: super::vfs::file_attrs(ov.unwrap_or(FILE_ATTRIBUTE_ARCHIVE)),
                    ..Default::default()
                });
                st.size = plat.fs_size(fd);
                Some(st)
            }
            OpenFile::Mem { node } => self.mem.get(*node).map(mem_stat),
        }
    }

    /// SetFileTime on an open file. None = leave unchanged.
    pub fn token_set_times(&mut self, plat: &mut dyn Platform, f: VfsFile, c: Option<f64>, a: Option<f64>, m: Option<f64>) -> bool {
        match self.open.get(&f.0) {
            Some(OpenFile::Host { mount, rel, .. }) => {
                let (mount, rel) = (*mount, rel.clone());
                plat.fs_set_times(mount, &rel, c, a, m);
                // Hosts may not support it; CE still reports success.
                true
            }
            Some(OpenFile::Mem { node }) => match self.mem.get_mut(*node) {
                Some(n) => {
                    if let Some(v) = c {
                        n.ctime_ms = v;
                    }
                    if let Some(v) = a {
                        n.atime_ms = v;
                    }
                    if let Some(v) = m {
                        n.mtime_ms = v;
                    }
                    true
                }
                None => false,
            },
            None => false,
        }
    }

    /// The mem node an open token refers to (for delete/sharing checks).
    pub(super) fn open_mem_count(&self, comps: &[String]) -> u32 {
        self.mem.lookup(comps).and_then(|id| self.mem.get(id)).map_or(0, |n| n.open)
    }
}
