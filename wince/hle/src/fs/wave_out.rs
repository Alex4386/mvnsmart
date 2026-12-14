//! waveOut devices: the stream engine behind waveOutOpen/Write/Pause/Restart/Reset/BreakLoop/GetPosition.
//!
//! Each open device is a host stream (Platform::wave_*) of 16-bit PCM; compressed formats opened through the wave
//! mapper are decoded here. The emulator keeps the clock: a queued buffer is scheduled right after the previous one
//! (or now, after an underrun), sent to the host up to FEED_AHEAD_MS ahead of the clock (topped up on every tick, so
//! a buffer looping forever costs no more than that), and returned to the program (WHDR_DONE + WOM_DONE) when its
//! playing time has passed. Completion is checked on every emulator step (`tick`) and `next_wake_ms` wakes the host
//! for the next one. Pausing drops what the host holds and remembers how far each buffer got; restarting sends the
//! rest again from guest memory, where the program must keep prepared buffers until they are done.
//!
//! Notifications follow the fdwOpen callback type: CALLBACK_WINDOW posts MM_WOM_* to the window, CALLBACK_THREAD to
//! the thread, CALLBACK_EVENT sets the event, and CALLBACK_FUNCTION calls waveOutProc on the device's own driver
//! thread (as a CE audio driver does), so the program's threads keep running and its locks keep working.

use super::constants::*;
use super::wave_format::WaveFormat;
use crate::emu::Emu;
use crate::gwes;
use crate::kernel::{self, ThreadId};
use crate::mem;
use std::collections::{HashMap, VecDeque};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Notify {
    None,
    Window(u32),
    Thread(u32),
    Function(u32),
    Event(u32),
}

/// A buffer the program queued with waveOutWrite.
#[derive(Clone, Debug)]
struct Item {
    hdr: u32,
    data: u32,
    len: u32,
    /// Play count (dwLoops for a single-buffer BEGINLOOP|ENDLOOP, else 1).
    loops: u32,
    /// Sample frames in one pass over the buffer.
    frames: u64,
    /// Frames already played (before the last pause or break).
    played: u64,
    /// Host clock when the rest of the buffer starts playing; None while paused or not yet scheduled.
    start_ms: Option<f64>,
    /// Frames after `played` already sent to the host stream.
    sent: u64,
}

pub struct Device {
    pub fmt: WaveFormat,
    pub notify: Notify,
    pub instance: u32,
    /// Thread CALLBACK_FUNCTION callbacks run on.
    pub driver: Option<ThreadId>,
    pub stream: u32,
    queue: VecDeque<Item>,
    paused: bool,
    /// When the last scheduled buffer ends.
    last_end: f64,
    /// Frames of buffers returned since open or the last reset.
    done_frames: u64,
}

#[derive(Default)]
pub struct WaveOutState {
    pub devices: HashMap<u32, Device>,
    next_stream: u32,
}

impl Item {
    fn total(&self) -> u64 {
        self.frames * self.loops as u64
    }
    /// Frames played by `now`.
    fn played_at(&self, now: f64, rate: u32) -> u64 {
        let live = self.start_ms.map_or(0, |s| (((now - s).max(0.0)) * rate as f64 / 1000.0) as u64);
        (self.played + live).min(self.total())
    }
    fn end_ms(&self, rate: u32) -> Option<f64> {
        self.start_ms.map(|s| s + (self.total() - self.played) as f64 * 1000.0 / rate as f64)
    }
    fn unsent(&self) -> u64 {
        self.total() - self.played - self.sent
    }
    /// When the host runs out of what was sent for this item.
    fn sent_end_ms(&self, rate: u32) -> Option<f64> {
        self.start_ms.map(|s| s + self.sent as f64 * 1000.0 / rate as f64)
    }
}

impl Device {
    pub fn new(fmt: WaveFormat, notify: Notify, instance: u32, driver: Option<ThreadId>, stream: u32) -> Device {
        Device { fmt, notify, instance, driver, stream, queue: VecDeque::new(), paused: false, last_end: 0.0, done_frames: 0 }
    }
    pub fn busy(&self) -> bool {
        !self.queue.is_empty()
    }
    pub fn queued(&self, hdr: u32) -> bool {
        self.queue.iter().any(|i| i.hdr == hdr)
    }
}

pub fn alloc_stream(emu: &mut Emu) -> u32 {
    let s = &mut emu.fs.wave_out;
    s.next_stream = s.next_stream.wrapping_add(1).max(1);
    s.next_stream
}

/// `n` frames of an item starting at frame `from` of its whole run (all passes), as 16-bit PCM read from guest memory.
fn pcm_range(emu: &mut Emu, fmt: &WaveFormat, it: &Item, from: u64, n: u64) -> Vec<u8> {
    if it.frames == 0 || n == 0 {
        return Vec::new();
    }
    let data = mem::read(emu, it.data, it.len as usize);
    let ch = fmt.channels as usize;
    let mut pcm = fmt.decode(&data);
    pcm.truncate(it.frames as usize * ch);
    let mut out = Vec::with_capacity(n as usize * ch * 2);
    let (mut at, end) = (from, from + n);
    while at < end {
        let off = (at % it.frames) as usize;
        let take = ((it.frames as usize - off) as u64).min(end - at) as usize;
        for s in &pcm[off * ch..(off + take) * ch] {
            out.extend_from_slice(&s.to_le_bytes());
        }
        at += take as u64;
    }
    out
}

/// Sends the host what the scheduled items play until `now + FEED_AHEAD_MS`, in queue order.
fn feed(emu: &mut Emu, h: u32, now: f64) {
    let Some(d) = emu.fs.wave_out.devices.get(&h) else { return };
    if d.paused {
        return;
    }
    let (fmt, stream) = (d.fmt.clone(), d.stream);
    let horizon = now + FEED_AHEAD_MS;
    let mut i = 0;
    loop {
        let d = emu.fs.wave_out.devices.get_mut(&h).unwrap();
        let Some(it) = d.queue.get_mut(i) else { return };
        let Some(sent_end) = it.sent_end_ms(fmt.rate) else { return };
        if it.unsent() == 0 {
            i += 1;
            continue;
        }
        if sent_end >= horizon {
            return;
        }
        let want = ((horizon - sent_end) * fmt.rate as f64 / 1000.0).ceil() as u64;
        let n = want.clamp(1, it.unsent());
        let from = it.played + it.sent;
        it.sent += n;
        let it = it.clone();
        let pcm = pcm_range(emu, &fmt, &it, from, n);
        if !pcm.is_empty() {
            emu.plat.wave_write(stream, &pcm);
        }
    }
}

/// Schedules every unscheduled item of a playing device after what is already scheduled and feeds the host.
fn schedule(emu: &mut Emu, h: u32, now: f64) {
    let Some(d) = emu.fs.wave_out.devices.get_mut(&h) else { return };
    if d.paused {
        return;
    }
    let rate = d.fmt.rate;
    let mut last_end = d.last_end.max(now);
    for it in d.queue.iter_mut() {
        if it.start_ms.is_some() {
            last_end = last_end.max(it.end_ms(rate).unwrap_or(now));
            continue;
        }
        it.start_ms = Some(last_end);
        it.sent = 0;
        last_end += (it.total() - it.played) as f64 * 1000.0 / rate as f64;
    }
    d.last_end = last_end;
    feed(emu, h, now);
}

/// Queues a written header (already validated and flagged WHDR_INQUEUE).
pub fn enqueue(emu: &mut Emu, h: u32, hdr: u32, data: u32, len: u32, loops: u32, now: f64) {
    let Some(d) = emu.fs.wave_out.devices.get_mut(&h) else { return };
    let frames = d.fmt.frames_in(len as usize) as u64;
    d.queue.push_back(Item { hdr, data, len, loops: loops.max(1), frames, played: 0, start_ms: None, sent: 0 });
    schedule(emu, h, now);
}

/// Stops the host stream and folds the time played so far into each item (pause, break loop).
fn halt(emu: &mut Emu, h: u32, now: f64) {
    let Some(d) = emu.fs.wave_out.devices.get_mut(&h) else { return };
    let rate = d.fmt.rate;
    for it in d.queue.iter_mut() {
        it.played = it.played_at(now, rate);
        it.start_ms = None;
        it.sent = 0;
    }
    d.last_end = now;
    let stream = d.stream;
    emu.plat.wave_reset(stream);
}

pub fn pause(emu: &mut Emu, h: u32, now: f64) {
    if emu.fs.wave_out.devices.get(&h).is_some_and(|d| !d.paused) {
        halt(emu, h, now);
        emu.fs.wave_out.devices.get_mut(&h).unwrap().paused = true;
    }
}

pub fn restart(emu: &mut Emu, h: u32, now: f64) {
    if let Some(d) = emu.fs.wave_out.devices.get_mut(&h) {
        d.paused = false;
        schedule(emu, h, now);
    }
}

/// waveOutBreakLoop: the looping buffer finishes its current pass and playback goes on with the next buffer.
pub fn break_loop(emu: &mut Emu, h: u32, now: f64) {
    let Some(d) = emu.fs.wave_out.devices.get(&h) else { return };
    let rate = d.fmt.rate;
    let Some(head) = d.queue.front() else { return };
    if head.loops <= 1 {
        return;
    }
    let played = head.played_at(now, rate);
    let pass_end = (played / head.frames.max(1) + 1).min(head.loops as u64);
    let paused = d.paused;
    halt(emu, h, now);
    let d = emu.fs.wave_out.devices.get_mut(&h).unwrap();
    let head = d.queue.front_mut().unwrap();
    head.loops = pass_end as u32;
    if !paused {
        schedule(emu, h, now);
    }
}

/// Marks a header done and tells the program.
fn complete(emu: &mut Emu, h: u32, hdr: u32) {
    let flags = mem::r32(emu, hdr + WAVEHDR_FLAGS);
    mem::w32(emu, hdr + WAVEHDR_FLAGS, (flags | WHDR_DONE) & !WHDR_INQUEUE);
    notify(emu, h, MM_WOM_DONE, hdr);
}

/// waveOutReset: stops playback, returns every queued buffer (marked done) and resets the position.
pub fn reset(emu: &mut Emu, h: u32, now: f64) {
    let Some(d) = emu.fs.wave_out.devices.get_mut(&h) else { return };
    let items: Vec<u32> = d.queue.drain(..).map(|i| i.hdr).collect();
    d.done_frames = 0;
    d.last_end = now;
    let stream = d.stream;
    emu.plat.wave_reset(stream);
    for hdr in items {
        complete(emu, h, hdr);
    }
}

/// Returns every buffer whose playing time has passed. Notifications may call back into the program, which may write
/// more buffers or reset the device: the queue is looked up again after each one.
fn retire(emu: &mut Emu, h: u32, now: f64) {
    loop {
        let Some(d) = emu.fs.wave_out.devices.get_mut(&h) else { return };
        let rate = d.fmt.rate;
        let due = !d.paused && d.queue.front().and_then(|i| i.end_ms(rate)).is_some_and(|e| e <= now);
        if !due {
            return;
        }
        let it = d.queue.pop_front().unwrap();
        d.done_frames += it.total();
        complete(emu, h, it.hdr);
    }
}

/// Called before every emulator step.
pub fn tick(emu: &mut Emu, now: f64) {
    if emu.fs.wave_out.devices.is_empty() {
        return;
    }
    let mut handles: Vec<u32> = emu.fs.wave_out.devices.keys().copied().collect();
    handles.sort_unstable();
    for h in handles {
        retire(emu, h, now);
        feed(emu, h, now);
    }
}

/// When the next buffer completes or the host needs more PCM (host clock); INFINITY if none is playing.
pub fn next_wake_ms(emu: &Emu) -> f64 {
    let mut wake = f64::INFINITY;
    for d in emu.fs.wave_out.devices.values().filter(|d| !d.paused) {
        let rate = d.fmt.rate;
        if let Some(e) = d.queue.front().and_then(|i| i.end_ms(rate)) {
            wake = wake.min(e);
        }
        if let Some(e) = d.queue.iter().find(|i| i.unsent() > 0).and_then(|i| i.sent_end_ms(rate)) {
            wake = wake.min(e - FEED_AHEAD_MS / 2.0);
        }
    }
    wake
}

/// Frames played since open or the last reset.
pub fn position_frames(emu: &Emu, h: u32, now: f64) -> Option<u64> {
    let d = emu.fs.wave_out.devices.get(&h)?;
    let live: u64 = d.queue.iter().map(|i| if d.paused { i.played } else { i.played_at(now, d.fmt.rate) }).sum();
    Some(d.done_frames + live)
}

/// Sends a WOM_* notification the way the device was opened for.
pub fn notify(emu: &mut Emu, h: u32, msg: u32, param1: u32) {
    let Some(d) = emu.fs.wave_out.devices.get(&h) else { return };
    let (n, instance, driver) = (d.notify, d.instance, d.driver);
    match n {
        Notify::None => {}
        Notify::Window(hwnd) => {
            gwes::user::post_message(emu, hwnd, msg, h, param1);
        }
        Notify::Thread(tid) => gwes::user::post_thread_message(emu, tid, msg, h, param1),
        Notify::Event(ev) => {
            kernel::set_event(emu, ev);
        }
        Notify::Function(proc_) => {
            if let Some(tid) = driver {
                kernel::call_guest_on(emu, tid, proc_, &[h, msg, instance, param1, 0]);
            }
        }
    }
}
