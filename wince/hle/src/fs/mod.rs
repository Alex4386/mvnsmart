//! Virtual file system over host mounts, Win32 file APIs, the registry, COM/GPS devices, audio APIs, ws2.
//! Owner: fs agent. The pub signatures in this file are the contract: keep them. Add submodules freely.

use crate::api::ApiTable;
use crate::emu::{DirEntry, Emu};
use crate::kernel::KernelObject;

#[derive(Default)]
pub struct FsState {}

/// Metadata of a VFS path.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VfsStat {
    pub is_dir: bool,
    pub size: u64,
    /// FILE_ATTRIBUTE_*
    pub attributes: u32,
    /// ms since the Unix epoch.
    pub ctime_ms: f64,
    pub mtime_ms: f64,
    pub atime_ms: f64,
}

/// An open VFS file: a cheap copyable token. Read and write it through `file_*`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VfsFile(pub u32);

/// The KernelObject behind every CreateFileW / CreateFileForMappingW handle on a regular file (kind "file").
/// The kernel's file mappings downcast handles to this type.
pub struct FileHandle {
    pub file: VfsFile,
    pub path: String,
    /// Win32 file pointer.
    pub pos: u64,
    pub read: bool,
    pub write: bool,
}

impl KernelObject for FileHandle {
    fn kind(&self) -> &'static str {
        "file"
    }
    fn on_close(self: Box<Self>, emu: &mut Emu) {
        file_close(emu, self.file);
    }
}

/// Creates the in-memory root (\Windows, \Temp, \My Documents, \Program Files) and loads or seeds the registry.
pub fn init(emu: &mut Emu) {
    let _ = emu;
}

pub fn register(t: &mut ApiTable) {
    let _ = t;
}

/// "\\Storage Card\\Bin\\..\\x" -> "\\Storage Card\\x". Accepts '/' and relative paths (relative to the root).
pub fn normalize(path: &str) -> String {
    let _ = path;
    todo!("fs::normalize")
}

pub fn mount(emu: &mut Emu, ce_path: &str, host_mount: u32) -> bool {
    let _ = (emu, ce_path, host_mount);
    todo!("fs::mount")
}

pub fn unmount(emu: &mut Emu, ce_path: &str) -> bool {
    let _ = (emu, ce_path);
    todo!("fs::unmount")
}

pub fn stat(emu: &mut Emu, ce_path: &str) -> Option<VfsStat> {
    let _ = (emu, ce_path);
    todo!("fs::stat")
}

pub fn list(emu: &mut Emu, ce_path: &str) -> Option<Vec<DirEntry>> {
    let _ = (emu, ce_path);
    todo!("fs::list")
}

/// Opens an existing regular file (for the loader, file mappings, CRT stdio, bitmap loading, ...).
pub fn open_file(emu: &mut Emu, ce_path: &str, write: bool) -> Option<VfsFile> {
    let _ = (emu, ce_path, write);
    todo!("fs::open_file")
}

pub fn file_read(emu: &mut Emu, f: VfsFile, pos: u64, buf: &mut [u8]) -> usize {
    let _ = (emu, f, pos, buf);
    todo!("fs::file_read")
}

pub fn file_write(emu: &mut Emu, f: VfsFile, pos: u64, data: &[u8]) -> usize {
    let _ = (emu, f, pos, data);
    todo!("fs::file_write")
}

pub fn file_size(emu: &mut Emu, f: VfsFile) -> u64 {
    let _ = (emu, f);
    todo!("fs::file_size")
}

pub fn file_close(emu: &mut Emu, f: VfsFile) {
    let _ = (emu, f);
    todo!("fs::file_close")
}

/// Reads a whole (small) file.
pub fn read_all(emu: &mut Emu, ce_path: &str) -> Option<Vec<u8>> {
    let _ = (emu, ce_path);
    todo!("fs::read_all")
}

/// Appends NMEA bytes to the GPS serial stream (every open GPS port sees them).
pub fn push_gps_data(emu: &mut Emu, data: &[u8]) {
    let _ = (emu, data);
    todo!("fs::push_gps_data")
}

/// Registry value (type, data) under a full key path like "HKEY_LOCAL_MACHINE\\SOFTWARE\\X".
pub fn registry_get(emu: &mut Emu, key: &str, name: &str) -> Option<(u32, Vec<u8>)> {
    let _ = (emu, key, name);
    todo!("fs::registry_get")
}

pub fn registry_set(emu: &mut Emu, key: &str, name: &str, ty: u32, data: &[u8]) {
    let _ = (emu, key, name, ty, data);
    todo!("fs::registry_set")
}
