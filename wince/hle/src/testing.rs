//! In-memory Platform for unit tests, shared by every module. Owner: frozen contract (append helpers only).

use crate::emu::{Config, Emu};
use crate::platform::*;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

/// Everything a FakePlatform records, shared so tests can inspect it after handing the platform to an Emu.
#[derive(Default)]
pub struct FakeLog {
    pub lines: Vec<(LogLevel, String, String)>,
    pub events: Vec<HostEvent>,
    pub presents: u32,
    pub last_frame: Vec<u8>,
    pub sounds: Vec<(u32, usize, bool)>,
    /// Every wave_* call, in order.
    pub wave: Vec<WaveCall>,
}

/// A Platform wave_* call recorded by FakePlatform.
#[derive(Clone, Debug, PartialEq)]
pub enum WaveCall {
    Open { id: u32, channels: u32, rate: u32 },
    Write { id: u32, samples: Vec<i16> },
    Reset(u32),
    Close(u32),
}

#[derive(Clone, Default)]
struct FakeNode {
    is_dir: bool,
    data: Vec<u8>,
}

/// Mount 0..n are in-memory trees: `files[(mount, "dir/file.txt")]`.
#[derive(Default)]
pub struct FakePlatform {
    pub log: Rc<RefCell<FakeLog>>,
    nodes: BTreeMap<(u32, String), FakeNode>,
    fds: BTreeMap<u32, (u32, String)>,
    next_fd: u32,
    pub storage: BTreeMap<String, Vec<u8>>,
    /// Advances by `tick_ms` on every now_ms() call.
    pub clock_ms: f64,
    pub tick_ms: f64,
}

impl FakePlatform {
    pub fn new() -> FakePlatform {
        FakePlatform { next_fd: 1, tick_ms: 0.0, ..Default::default() }
    }
    /// Adds a file (and its parent directories) to a mount.
    pub fn add_file(&mut self, mount: u32, rel: &str, data: &[u8]) {
        let mut acc = String::new();
        for part in rel.split('/').take(rel.split('/').count() - 1) {
            if !acc.is_empty() {
                acc.push('/');
            }
            acc.push_str(part);
            self.nodes.insert((mount, acc.clone()), FakeNode { is_dir: true, data: Vec::new() });
        }
        self.nodes.insert((mount, rel.to_string()), FakeNode { is_dir: false, data: data.to_vec() });
    }
    pub fn add_dir(&mut self, mount: u32, rel: &str) {
        self.nodes.insert((mount, rel.to_string()), FakeNode { is_dir: true, data: Vec::new() });
    }
    fn key(mount: u32, rel: &str) -> (u32, String) {
        (mount, rel.trim_matches('/').to_string())
    }
    fn stat_of(n: &FakeNode) -> HostStat {
        HostStat { is_dir: n.is_dir, size: n.data.len() as u64, ..Default::default() }
    }
}

impl Platform for FakePlatform {
    fn log(&mut self, level: LogLevel, source: &str, msg: &str) {
        self.log.borrow_mut().lines.push((level, source.to_string(), msg.to_string()));
    }
    fn now_ms(&mut self) -> f64 {
        self.clock_ms += self.tick_ms;
        self.clock_ms
    }
    fn wall_ms(&mut self) -> f64 {
        1_700_000_000_000.0 + self.clock_ms
    }
    fn tz_offset_min(&mut self) -> i32 {
        540
    }
    fn fs_stat(&mut self, mount: u32, rel: &str) -> Option<HostStat> {
        let k = Self::key(mount, rel);
        if k.1.is_empty() {
            return Some(HostStat { is_dir: true, ..Default::default() });
        }
        self.nodes.get(&k).map(Self::stat_of)
    }
    fn fs_list(&mut self, mount: u32, rel: &str) -> Option<Vec<HostDirEntry>> {
        let (m, dir) = Self::key(mount, rel);
        if !dir.is_empty() && !self.nodes.get(&(m, dir.clone())).is_some_and(|n| n.is_dir) {
            return None;
        }
        let prefix = if dir.is_empty() { String::new() } else { format!("{dir}/") };
        Some(
            self.nodes
                .iter()
                .filter(|((mm, p), _)| *mm == m && p.starts_with(&prefix) && !p[prefix.len()..].is_empty() && !p[prefix.len()..].contains('/'))
                .map(|((_, p), n)| HostDirEntry { name: p[prefix.len()..].to_string(), stat: Self::stat_of(n) })
                .collect(),
        )
    }
    fn fs_open(&mut self, mount: u32, rel: &str, mode: OpenMode) -> Option<u32> {
        let k = Self::key(mount, rel);
        match self.nodes.get_mut(&k) {
            Some(n) if n.is_dir => return None,
            Some(n) => {
                if mode.truncate {
                    n.data.clear();
                }
            }
            None if mode.create => {
                self.nodes.insert(k.clone(), FakeNode::default());
            }
            None => return None,
        }
        let fd = self.next_fd;
        self.next_fd += 1;
        self.fds.insert(fd, k);
        Some(fd)
    }
    fn fs_read(&mut self, fd: u32, pos: u64, buf: &mut [u8]) -> usize {
        let Some(k) = self.fds.get(&fd) else { return 0 };
        let data = &self.nodes[k].data;
        let pos = pos as usize;
        if pos >= data.len() {
            return 0;
        }
        let n = buf.len().min(data.len() - pos);
        buf[..n].copy_from_slice(&data[pos..pos + n]);
        n
    }
    fn fs_write(&mut self, fd: u32, pos: u64, src: &[u8]) -> usize {
        let Some(k) = self.fds.get(&fd).cloned() else { return 0 };
        let data = &mut self.nodes.get_mut(&k).unwrap().data;
        let end = pos as usize + src.len();
        if data.len() < end {
            data.resize(end, 0);
        }
        data[pos as usize..end].copy_from_slice(src);
        src.len()
    }
    fn fs_size(&mut self, fd: u32) -> u64 {
        self.fds.get(&fd).map_or(0, |k| self.nodes[k].data.len() as u64)
    }
    fn fs_truncate(&mut self, fd: u32, len: u64) -> bool {
        let Some(k) = self.fds.get(&fd).cloned() else { return false };
        self.nodes.get_mut(&k).unwrap().data.resize(len as usize, 0);
        true
    }
    fn fs_flush(&mut self, _fd: u32) {}
    fn fs_close(&mut self, fd: u32) {
        self.fds.remove(&fd);
    }
    fn fs_mkdir(&mut self, mount: u32, rel: &str) -> bool {
        let k = Self::key(mount, rel);
        if self.nodes.contains_key(&k) {
            return false;
        }
        self.nodes.insert(k, FakeNode { is_dir: true, data: Vec::new() });
        true
    }
    fn fs_remove(&mut self, mount: u32, rel: &str) -> bool {
        let k = Self::key(mount, rel);
        matches!(self.nodes.get(&k), Some(n) if !n.is_dir) && self.nodes.remove(&k).is_some()
    }
    fn fs_rmdir(&mut self, mount: u32, rel: &str) -> bool {
        let k = Self::key(mount, rel);
        let empty = self.fs_list(mount, rel).is_some_and(|l| l.is_empty());
        empty && self.nodes.remove(&k).is_some()
    }
    fn fs_rename(&mut self, mount: u32, from: &str, to: &str) -> bool {
        let (f, t) = (Self::key(mount, from), Self::key(mount, to));
        if self.nodes.contains_key(&t) {
            return false;
        }
        match self.nodes.remove(&f) {
            Some(n) => {
                self.nodes.insert(t, n);
                true
            }
            None => false,
        }
    }
    fn fs_set_times(&mut self, _m: u32, _r: &str, _c: Option<f64>, _a: Option<f64>, _w: Option<f64>) -> bool {
        true
    }
    fn storage_get(&mut self, key: &str) -> Option<Vec<u8>> {
        self.storage.get(key).cloned()
    }
    fn storage_set(&mut self, key: &str, value: &[u8]) {
        self.storage.insert(key.to_string(), value.to_vec());
    }
    fn present(&mut self, _w: u32, _h: u32, rgba: &[u8], _dirty: (i32, i32, i32, i32)) {
        let mut l = self.log.borrow_mut();
        l.presents += 1;
        l.last_frame = rgba.to_vec();
    }
    fn audio_play(&mut self, id: u32, wav: &[u8], looping: bool) {
        self.log.borrow_mut().sounds.push((id, wav.len(), looping));
    }
    fn audio_stop(&mut self, _id: Option<u32>) {}
    fn audio_volume(&mut self, _v: u32) {}
    fn wave_open(&mut self, id: u32, channels: u32, rate: u32) {
        self.log.borrow_mut().wave.push(WaveCall::Open { id, channels, rate });
    }
    fn wave_write(&mut self, id: u32, pcm: &[u8]) {
        let samples = pcm.chunks_exact(2).map(|s| i16::from_le_bytes([s[0], s[1]])).collect();
        self.log.borrow_mut().wave.push(WaveCall::Write { id, samples });
    }
    fn wave_reset(&mut self, id: u32) {
        self.log.borrow_mut().wave.push(WaveCall::Reset(id));
    }
    fn wave_close(&mut self, id: u32) {
        self.log.borrow_mut().wave.push(WaveCall::Close(id));
    }
    fn font_metrics(&mut self, font: &FontSpec) -> FontMetrics {
        let h = font.height.max(1);
        FontMetrics { ascent: h * 4 / 5, descent: h - h * 4 / 5, internal_leading: 0, avg_char_width: h / 2, max_char_width: h }
    }
    /// Solid boxes, half the cell wide.
    fn font_glyph(&mut self, font: &FontSpec, _ch: char) -> Option<Glyph> {
        let h = font.height.max(1) as u32;
        let w = (h / 2).max(1);
        Some(Glyph { width: w, height: h, alpha: vec![255; (w * h) as usize], left: 0, top: 0, advance: w as i32 })
    }
    fn emit(&mut self, event: HostEvent) {
        self.log.borrow_mut().events.push(event);
    }
}

/// An Emu over a FakePlatform, plus a handle to what the platform records.
pub fn fake_emu(cfg: Config) -> (Emu, Rc<RefCell<FakeLog>>, ) {
    fake_emu_with(FakePlatform::new(), cfg)
}

pub fn fake_emu_with(p: FakePlatform, cfg: Config) -> (Emu, Rc<RefCell<FakeLog>>) {
    let log = p.log.clone();
    (Emu::new(Box::new(p), cfg), log)
}
