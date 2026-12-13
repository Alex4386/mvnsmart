//! The VFS: a mount table over the in-memory object store. Path resolution, stat and listing live here;
//! open files are in vfs_io.rs and namespace operations in vfs_ops.rs. Functions take the Platform explicitly so
//! they can be unit-tested without an Emu.

use super::constants::*;
use super::memtree::{MemNode, MemTree};
use super::path::{self, eq_ci, has_prefix};
use super::VfsStat;
use crate::platform::{HostStat, Platform};
use std::collections::HashMap;

pub struct Mount {
    /// Normalised mount point components (never empty).
    pub comps: Vec<String>,
    pub host: u32,
}

/// Where a path lives.
#[derive(Clone, Debug, PartialEq)]
pub enum Loc {
    Mem(Vec<String>),
    /// `rel` is the host-relative path ('/'-separated, "" = mount root), already case-resolved where it exists.
    Host { mount: u32, rel: String, at_root: bool },
}

pub(super) enum OpenFile {
    Host { mount: u32, rel: String, fd: u32, key: String },
    Mem { node: usize },
}

#[derive(Default)]
pub struct Vfs {
    pub mem: MemTree,
    pub mounts: Vec<Mount>,
    pub(super) open: HashMap<u32, OpenFile>,
    pub(super) next_token: u32,
    /// SetFileAttributesW results for host files (hosts cannot store them), keyed by `path::key`.
    pub(super) host_attrs: HashMap<String, u32>,
}

pub fn ms_now(plat: &mut dyn Platform) -> f64 {
    plat.wall_ms()
}

impl Vfs {
    /// Creates the standard root directories.
    pub fn init_root(&mut self, now_ms: f64) {
        for d in ROOT_DIRS {
            if self.mem.child(super::memtree::ROOT, d).is_none() {
                self.mem.create(super::memtree::ROOT, d, true, now_ms);
            }
        }
    }

    pub fn add_mount(&mut self, ce_path: &str, host: u32) -> bool {
        let comps = path::components(ce_path);
        if comps.is_empty() || self.mounts.iter().any(|m| m.comps.len() == comps.len() && has_prefix(&m.comps, &comps)) {
            return false;
        }
        self.mounts.push(Mount { comps, host });
        true
    }

    /// Creates the in-memory directories above a mount point ("\\A" for "\\A\\Card") so the mount is reachable by
    /// listing and its parent resolves as a directory.
    pub fn ensure_mount_parents(&mut self, plat: &mut dyn Platform, ce_path: &str, now_ms: f64) {
        let comps = path::components(ce_path);
        for i in 1..comps.len() {
            let Loc::Mem(c) = self.resolve(plat, &comps[..i]) else { return };
            if self.mem.lookup(&c).is_some() {
                continue;
            }
            let Some(parent) = self.mem.lookup(&c[..i - 1]) else { return };
            if !self.mem.get(parent).is_some_and(|n| n.is_dir) {
                return;
            }
            self.mem.create(parent, &c[i - 1], true, now_ms);
        }
    }

    pub fn remove_mount(&mut self, ce_path: &str) -> bool {
        let comps = path::components(ce_path);
        let before = self.mounts.len();
        self.mounts.retain(|m| !(m.comps.len() == comps.len() && has_prefix(&m.comps, &comps)));
        self.mounts.len() != before
    }

    /// The mount with the longest prefix of `comps`.
    fn mount_for(&self, comps: &[String]) -> Option<&Mount> {
        self.mounts.iter().filter(|m| has_prefix(comps, &m.comps)).max_by_key(|m| m.comps.len())
    }

    pub fn is_mount_point(&self, comps: &[String]) -> bool {
        self.mounts.iter().any(|m| m.comps.len() == comps.len() && has_prefix(comps, &m.comps))
    }

    pub fn resolve(&self, plat: &mut dyn Platform, comps: &[String]) -> Loc {
        match self.mount_for(comps) {
            Some(m) => {
                let rest = &comps[m.comps.len()..];
                Loc::Host { mount: m.host, rel: host_resolve(plat, m.host, rest), at_root: rest.is_empty() }
            }
            None => Loc::Mem(comps.to_vec()),
        }
    }

    pub fn stat(&mut self, plat: &mut dyn Platform, comps: &[String]) -> Option<VfsStat> {
        match self.resolve(plat, comps) {
            Loc::Mem(c) => self.mem.lookup(&c).map(|id| mem_stat(self.mem.get(id).unwrap())),
            Loc::Host { mount, rel, at_root } => {
                if at_root {
                    let hs = plat.fs_stat(mount, "").unwrap_or(HostStat { is_dir: true, ..Default::default() });
                    let mut st = host_to_vfs(&hs, None);
                    st.attributes = FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_TEMPORARY;
                    return Some(st);
                }
                let hs = plat.fs_stat(mount, &rel)?;
                Some(host_to_vfs(&hs, self.host_attrs.get(&key_of(comps)).copied()))
            }
        }
    }

    /// Error for a path that does not exist: ERROR_FILE_NOT_FOUND if its directory exists, else ERROR_PATH_NOT_FOUND.
    pub fn missing_error(&mut self, plat: &mut dyn Platform, comps: &[String]) -> u32 {
        if self.parent_is_dir(plat, comps) { ERROR_FILE_NOT_FOUND } else { ERROR_PATH_NOT_FOUND }
    }

    pub fn parent_is_dir(&mut self, plat: &mut dyn Platform, comps: &[String]) -> bool {
        if comps.is_empty() {
            return true;
        }
        let parent = &comps[..comps.len() - 1];
        parent.is_empty() || self.stat(plat, parent).is_some_and(|s| s.is_dir)
    }

    /// Lists a directory: the backing store's entries plus the mount points directly inside it.
    pub fn list(&mut self, plat: &mut dyn Platform, comps: &[String]) -> Option<Vec<(String, VfsStat)>> {
        let mut out: Vec<(String, VfsStat)> = match self.resolve(plat, comps) {
            Loc::Mem(c) => {
                let id = self.mem.lookup(&c)?;
                let n = self.mem.get(id)?;
                if !n.is_dir {
                    return None;
                }
                n.children.iter().filter_map(|&ch| self.mem.get(ch)).map(|ch| (ch.name.clone(), mem_stat(ch))).collect()
            }
            Loc::Host { mount, rel, at_root } => {
                if !at_root && !plat.fs_stat(mount, &rel).is_some_and(|s| s.is_dir) {
                    return None;
                }
                let entries = plat.fs_list(mount, &rel)?;
                entries
                    .into_iter()
                    .map(|e| {
                        let mut c = comps.to_vec();
                        c.push(e.name.clone());
                        let ov = self.host_attrs.get(&key_of(&c)).copied();
                        (e.name, host_to_vfs(&e.stat, ov))
                    })
                    .collect()
            }
        };
        let mount_names: Vec<String> = self
            .mounts
            .iter()
            .filter(|m| m.comps.len() == comps.len() + 1 && has_prefix(&m.comps, comps))
            .map(|m| m.comps[comps.len()].clone())
            .collect();
        for name in mount_names {
            out.retain(|(n, _)| !eq_ci(n, &name));
            let mut c = comps.to_vec();
            c.push(name.clone());
            if let Some(st) = self.stat(plat, &c) {
                out.push((name, st));
            }
        }
        Some(out)
    }
}

/// Lower-case key of a path given as components.
pub fn key_of(comps: &[String]) -> String {
    path::join(comps).to_lowercase()
}

pub fn file_attrs(settable: u32) -> u32 {
    let a = settable & SETTABLE_ATTRIBUTES;
    if a == 0 { FILE_ATTRIBUTE_NORMAL } else { a }
}

pub fn mem_stat(n: &MemNode) -> VfsStat {
    VfsStat {
        is_dir: n.is_dir,
        size: if n.is_dir { 0 } else { n.data.len() as u64 },
        attributes: if n.is_dir { FILE_ATTRIBUTE_DIRECTORY | (n.attrs & SETTABLE_ATTRIBUTES) } else { file_attrs(n.attrs) },
        ctime_ms: n.ctime_ms,
        mtime_ms: n.mtime_ms,
        atime_ms: n.atime_ms,
    }
}

pub fn host_to_vfs(h: &HostStat, overlay: Option<u32>) -> VfsStat {
    let base = overlay.unwrap_or(h.attributes | if h.is_dir { 0 } else { FILE_ATTRIBUTE_ARCHIVE });
    VfsStat {
        is_dir: h.is_dir,
        size: if h.is_dir { 0 } else { h.size },
        attributes: if h.is_dir { FILE_ATTRIBUTE_DIRECTORY | (base & SETTABLE_ATTRIBUTES) } else { file_attrs(base) },
        ctime_ms: h.ctime_ms,
        mtime_ms: h.mtime_ms,
        atime_ms: h.atime_ms,
    }
}

/// Maps CE components below a mount to a host-relative path. Hosts may be case-sensitive, so components that do
/// not match exactly are looked up case-insensitively in their parent's listing; unknown ones are kept as given.
pub fn host_resolve(plat: &mut dyn Platform, mount: u32, rest: &[String]) -> String {
    let direct = rest.join("/");
    if rest.is_empty() || plat.fs_stat(mount, &direct).is_some() {
        return direct;
    }
    let mut resolved: Vec<String> = Vec::with_capacity(rest.len());
    let mut exists = true;
    for c in rest {
        let mut cand = resolved.clone();
        cand.push(c.clone());
        if exists && plat.fs_stat(mount, &cand.join("/")).is_none() {
            let found = plat
                .fs_list(mount, &resolved.join("/"))
                .and_then(|l| l.into_iter().find(|e| eq_ci(&e.name, c)).map(|e| e.name));
            match found {
                Some(name) => {
                    resolved.push(name);
                    continue;
                }
                None => exists = false,
            }
        }
        resolved.push(c.clone());
    }
    resolved.join("/")
}
