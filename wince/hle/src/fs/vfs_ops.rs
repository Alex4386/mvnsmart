//! Namespace operations: directories, delete, rename/move, copy, attributes. Errors are Win32 error codes.

use super::constants::*;
use super::path::{self, eq_ci};
use super::vfs::{key_of, ms_now, Loc, Vfs};
use crate::platform::Platform;

/// Copy chunk size.
const COPY_CHUNK: usize = 64 * 1024;

impl Vfs {
    pub fn mkdir(&mut self, plat: &mut dyn Platform, comps: &[String]) -> Result<(), u32> {
        if !path::valid_names(comps) {
            return Err(ERROR_INVALID_NAME);
        }
        if comps.is_empty() || self.stat(plat, comps).is_some() {
            return Err(ERROR_ALREADY_EXISTS);
        }
        if !self.parent_is_dir(plat, comps) {
            return Err(ERROR_PATH_NOT_FOUND);
        }
        match self.resolve(plat, comps) {
            Loc::Mem(c) => {
                let parent = self.mem.lookup(&c[..c.len() - 1]).ok_or(ERROR_PATH_NOT_FOUND)?;
                let now = ms_now(plat);
                self.mem.create(parent, &c[c.len() - 1], true, now);
                Ok(())
            }
            Loc::Host { mount, rel, .. } => {
                if plat.fs_mkdir(mount, &rel) { Ok(()) } else { Err(ERROR_ACCESS_DENIED) }
            }
        }
    }

    pub fn rmdir(&mut self, plat: &mut dyn Platform, comps: &[String]) -> Result<(), u32> {
        let Some(st) = self.stat(plat, comps) else { return Err(self.missing_error(plat, comps)) };
        if !st.is_dir {
            return Err(ERROR_DIRECTORY);
        }
        if comps.is_empty() || self.is_mount_point(comps) {
            return Err(ERROR_ACCESS_DENIED);
        }
        if !self.list(plat, comps).unwrap_or_default().is_empty() {
            return Err(ERROR_DIR_NOT_EMPTY);
        }
        match self.resolve(plat, comps) {
            Loc::Mem(c) => {
                let id = self.mem.lookup(&c).ok_or(ERROR_FILE_NOT_FOUND)?;
                self.mem.unlink(id);
                Ok(())
            }
            Loc::Host { mount, rel, .. } => {
                if plat.fs_rmdir(mount, &rel) { Ok(()) } else { Err(ERROR_ACCESS_DENIED) }
            }
        }
    }

    pub fn delete_file(&mut self, plat: &mut dyn Platform, comps: &[String]) -> Result<(), u32> {
        let Some(st) = self.stat(plat, comps) else { return Err(self.missing_error(plat, comps)) };
        if st.is_dir || st.attributes & FILE_ATTRIBUTE_READONLY != 0 {
            return Err(ERROR_ACCESS_DENIED);
        }
        match self.resolve(plat, comps) {
            Loc::Mem(c) => {
                if self.open_mem_count(&c) > 0 {
                    return Err(ERROR_SHARING_VIOLATION);
                }
                let id = self.mem.lookup(&c).ok_or(ERROR_FILE_NOT_FOUND)?;
                self.mem.unlink(id);
                Ok(())
            }
            Loc::Host { mount, rel, .. } => {
                if plat.fs_remove(mount, &rel) {
                    self.host_attrs.remove(&key_of(comps));
                    Ok(())
                } else {
                    Err(ERROR_ACCESS_DENIED)
                }
            }
        }
    }

    /// MoveFileW: renames a file or directory; moves files (not directories) across volumes.
    pub fn rename(&mut self, plat: &mut dyn Platform, from: &[String], to: &[String]) -> Result<(), u32> {
        let Some(st) = self.stat(plat, from) else { return Err(self.missing_error(plat, from)) };
        if from.is_empty() || to.is_empty() || self.is_mount_point(from) || self.is_mount_point(to) {
            return Err(ERROR_ACCESS_DENIED);
        }
        if !path::valid_names(to) {
            return Err(ERROR_INVALID_NAME);
        }
        let same_name = from.len() == to.len() && from.iter().zip(to).all(|(a, b)| eq_ci(a, b));
        if !same_name && self.stat(plat, to).is_some() {
            return Err(ERROR_ALREADY_EXISTS);
        }
        if !self.parent_is_dir(plat, to) {
            return Err(ERROR_PATH_NOT_FOUND);
        }
        match (self.resolve(plat, from), self.resolve(plat, to)) {
            (Loc::Mem(f), Loc::Mem(t)) => {
                let id = self.mem.lookup(&f).ok_or(ERROR_FILE_NOT_FOUND)?;
                let parent = self.mem.lookup(&t[..t.len() - 1]).ok_or(ERROR_PATH_NOT_FOUND)?;
                if st.is_dir && self.mem.is_ancestor(id, parent) {
                    return Err(ERROR_ACCESS_DENIED);
                }
                self.mem.relink(id, parent, &t[t.len() - 1]);
                Ok(())
            }
            (Loc::Host { mount: m1, rel: r1, .. }, Loc::Host { mount: m2, rel: r2, .. }) if m1 == m2 => {
                if !plat.fs_rename(m1, &r1, &r2) {
                    return Err(ERROR_ACCESS_DENIED);
                }
                if let Some(a) = self.host_attrs.remove(&key_of(from)) {
                    self.host_attrs.insert(key_of(to), a);
                }
                Ok(())
            }
            _ if st.is_dir => Err(ERROR_NOT_SAME_DEVICE),
            _ => {
                self.copy_file(plat, from, to, true)?;
                self.delete_file(plat, from).inspect_err(|_| {
                    // Undo the copy so the move is all-or-nothing.
                    let _ = self.delete_file(plat, to);
                })
            }
        }
    }

    /// CopyFileW. Copies contents, attributes and the last-write time.
    pub fn copy_file(&mut self, plat: &mut dyn Platform, from: &[String], to: &[String], fail_if_exists: bool) -> Result<(), u32> {
        let Some(st) = self.stat(plat, from) else { return Err(self.missing_error(plat, from)) };
        if st.is_dir {
            return Err(ERROR_ACCESS_DENIED);
        }
        if from.len() == to.len() && from.iter().zip(to).all(|(a, b)| eq_ci(a, b)) {
            return Err(ERROR_SHARING_VIOLATION);
        }
        let disposition = if fail_if_exists { CREATE_NEW } else { CREATE_ALWAYS };
        let src = self.open_existing(plat, from, false)?;
        let dst = match self.create(plat, to, disposition, true, 0) {
            Ok(c) => c.file,
            Err(e) => {
                self.close(plat, src);
                return Err(e);
            }
        };
        let mut buf = vec![0u8; COPY_CHUNK];
        let mut pos = 0u64;
        let mut result = Ok(());
        loop {
            let n = self.read(plat, src, pos, &mut buf);
            if n == 0 {
                break;
            }
            if self.write(plat, dst, pos, &buf[..n]) != n {
                result = Err(ERROR_DISK_FULL);
                break;
            }
            pos += n as u64;
        }
        self.token_set_times(plat, dst, None, None, Some(st.mtime_ms));
        self.close(plat, src);
        self.close(plat, dst);
        if result.is_ok() {
            self.set_attrs_unchecked(plat, to, st.attributes);
        }
        result
    }

    /// SetFileAttributesW.
    pub fn set_attrs(&mut self, plat: &mut dyn Platform, comps: &[String], attrs: u32) -> Result<(), u32> {
        if self.stat(plat, comps).is_none() {
            return Err(self.missing_error(plat, comps));
        }
        self.set_attrs_unchecked(plat, comps, attrs);
        Ok(())
    }

    pub(super) fn set_attrs_unchecked(&mut self, plat: &mut dyn Platform, comps: &[String], attrs: u32) {
        let a = attrs & SETTABLE_ATTRIBUTES;
        match self.resolve(plat, comps) {
            Loc::Mem(c) => {
                if let Some(n) = self.mem.lookup(&c).and_then(|id| self.mem.get_mut(id)) {
                    n.attrs = a;
                }
            }
            Loc::Host { at_root: true, .. } => {}
            Loc::Host { .. } => {
                self.host_attrs.insert(key_of(comps), a);
            }
        }
    }
}
