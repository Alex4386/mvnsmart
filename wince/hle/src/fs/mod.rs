//! Virtual file system over host mounts, Win32 file APIs, the registry, COM/GPS devices, audio APIs, ws2.
//! Owner: fs agent. The pub signatures in this file are the contract: keep them. Add submodules freely.

mod adpcm;
mod audio;
mod comm_api;
pub mod constants;
mod dir_api;
mod file_api;
mod guest;
mod memtree;
mod misc_api;
pub mod path;
mod reg_api;
mod reg_store;
pub mod registry;
pub mod serial;
mod stream_dev;
pub mod vfs;
mod vfs_io;
mod vfs_ops;
pub mod wave_format;
mod wave_out;
mod wave_out_api;

#[cfg(test)]
mod tests_api;
#[cfg(test)]
mod tests_audio;
#[cfg(test)]
mod tests_audit;
#[cfg(test)]
mod tests_registry;
#[cfg(test)]
mod tests_serial;
#[cfg(test)]
mod tests_vfs;

use crate::api::ApiTable;
use crate::emu::{DirEntry, Emu};
use crate::kernel::KernelObject;
use crate::platform::LogLevel;

#[derive(Default)]
pub struct FsState {
    vfs: vfs::Vfs,
    registry: registry::Registry,
    pub(crate) serial: serial::Serial,
    devices: stream_dev::Devices,
    audio: audio::AudioState,
    wave_out: wave_out::WaveOutState,
    /// Outstanding WSAStartup calls.
    wsa_starts: u32,
}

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

/// The KernelObject behind a CreateFileW("COMn:") handle (kind "serial").
pub struct SerialHandle {
    pub port: u32,
}

impl KernelObject for SerialHandle {
    fn kind(&self) -> &'static str {
        "serial"
    }
    fn on_close(self: Box<Self>, emu: &mut Emu) {
        emu.fs.serial.close(self.port);
    }
}

/// Creates the in-memory root (\Windows, \Temp, \My Documents, \Program Files) and loads or seeds the registry.
pub fn init(emu: &mut Emu) {
    let now = emu.plat.wall_ms();
    emu.fs.vfs.init_root(now);
    if let Some(snapshot) = emu.plat.storage_get(constants::REGISTRY_STORAGE_KEY)
        && !reg_store::deserialize(&mut emu.fs.registry, &snapshot)
    {
        emu.log(LogLevel::Warn, "fs", "stored registry snapshot is invalid; starting empty");
    }
    let seed = emu.cfg.registry_seed.clone();
    reg_store::apply_seed(&mut emu.fs.registry, &seed);
    emu.fs.registry.last_flush_ms = emu.plat.now_ms();
}

/// Returns waveOut buffers whose playing time has passed (call before each emulator step).
pub fn audio_tick(emu: &mut Emu, now_ms: f64) {
    wave_out::tick(emu, now_ms);
}

/// When the next waveOut buffer completes (Platform::now_ms clock); INFINITY if none is playing.
pub fn audio_next_wake_ms(emu: &Emu) -> f64 {
    wave_out::next_wake_ms(emu)
}

pub fn register(t: &mut ApiTable) {
    file_api::register(t);
    dir_api::register(t);
    reg_api::register(t);
    comm_api::register(t);
    audio::register(t);
    wave_out_api::register(t);
    misc_api::register(t);
    stream_dev::register(t);
}

/// "\\Storage Card\\Bin\\..\\x" -> "\\Storage Card\\x". Accepts '/' and relative paths (relative to the root).
pub fn normalize(path: &str) -> String {
    path::normalize(path)
}

pub fn mount(emu: &mut Emu, ce_path: &str, host_mount: u32) -> bool {
    if !emu.fs.vfs.add_mount(ce_path, host_mount) {
        return false;
    }
    let now = emu.plat.wall_ms();
    emu.fs.vfs.ensure_mount_parents(emu.plat.as_mut(), ce_path, now);
    true
}

pub fn unmount(emu: &mut Emu, ce_path: &str) -> bool {
    emu.fs.vfs.remove_mount(ce_path)
}

pub fn stat(emu: &mut Emu, ce_path: &str) -> Option<VfsStat> {
    let comps = path::components(ce_path);
    emu.fs.vfs.stat(emu.plat.as_mut(), &comps)
}

pub fn list(emu: &mut Emu, ce_path: &str) -> Option<Vec<DirEntry>> {
    let comps = path::components(ce_path);
    let entries = emu.fs.vfs.list(emu.plat.as_mut(), &comps)?;
    Some(
        entries
            .into_iter()
            .map(|(name, st)| DirEntry { name, is_dir: st.is_dir, size: st.size, mtime_ms: st.mtime_ms })
            .collect(),
    )
}

/// Opens an existing regular file (for the loader, file mappings, CRT stdio, bitmap loading, ...).
pub fn open_file(emu: &mut Emu, ce_path: &str, write: bool) -> Option<VfsFile> {
    let comps = path::components(ce_path);
    emu.fs.vfs.open_existing(emu.plat.as_mut(), &comps, write).ok()
}

pub fn file_read(emu: &mut Emu, f: VfsFile, pos: u64, buf: &mut [u8]) -> usize {
    emu.fs.vfs.read(emu.plat.as_mut(), f, pos, buf)
}

pub fn file_write(emu: &mut Emu, f: VfsFile, pos: u64, data: &[u8]) -> usize {
    emu.fs.vfs.write(emu.plat.as_mut(), f, pos, data)
}

pub fn file_size(emu: &mut Emu, f: VfsFile) -> u64 {
    emu.fs.vfs.size(emu.plat.as_mut(), f)
}

/// Creates (or replaces) \Windows\<name> with `data`. False on failure.
pub fn write_windows_file(emu: &mut Emu, name: &str, data: &[u8]) -> bool {
    let comps = vec!["Windows".to_string(), name.to_string()];
    let Ok(cr) = emu.fs.vfs.create(emu.plat.as_mut(), &comps, constants::CREATE_ALWAYS, true, constants::FILE_ATTRIBUTE_NORMAL) else {
        return false;
    };
    let n = emu.fs.vfs.write(emu.plat.as_mut(), cr.file, 0, data);
    emu.fs.vfs.close(emu.plat.as_mut(), cr.file);
    n == data.len()
}

pub fn file_close(emu: &mut Emu, f: VfsFile) {
    emu.fs.vfs.close(emu.plat.as_mut(), f)
}

/// Reads a whole (small) file.
pub fn read_all(emu: &mut Emu, ce_path: &str) -> Option<Vec<u8>> {
    let f = open_file(emu, ce_path, false)?;
    let size = file_size(emu, f);
    let mut buf = vec![0u8; size as usize];
    let n = file_read(emu, f, 0, &mut buf);
    buf.truncate(n);
    file_close(emu, f);
    Some(buf)
}

/// Appends bytes to a GPS serial stream (every open port reading it sees them). See crate::gps.
pub fn serial_push(emu: &mut Emu, stream: &str, data: &[u8]) {
    emu.fs.serial.push(stream, data);
    // The host pushes GPS data periodically: a convenient point to persist pending registry changes.
    reg_api::maybe_flush(emu, false);
}

/// Registry value (type, data) under a full key path like "HKEY_LOCAL_MACHINE\\SOFTWARE\\X".
pub fn registry_get(emu: &mut Emu, key: &str, name: &str) -> Option<(u32, Vec<u8>)> {
    emu.fs.registry.get_path(key, name)
}

pub fn registry_set(emu: &mut Emu, key: &str, name: &str, ty: u32, data: &[u8]) {
    emu.fs.registry.set_path(key, name, ty, data);
    reg_api::maybe_flush(emu, false);
}

/// Writes the registry to Platform storage now if it changed. Integration may call this once per `Emu::step`.
pub fn flush_registry(emu: &mut Emu) {
    reg_api::maybe_flush(emu, true);
}
