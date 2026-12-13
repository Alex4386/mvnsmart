//! Serial ports. A port that carries GPS data reads one named stream (a bounded ring per GPS output device, see
//! crate::gps); each open handle has its own cursor, so every handle sees every byte pushed after it opened. Other
//! ports never receive data. Read timeouts follow COMMTIMEOUTS.

use super::constants::*;
use crate::kernel::ThreadId;
use std::collections::{HashMap, VecDeque};

#[derive(Default)]
pub struct GpsRing {
    buf: VecDeque<u8>,
    /// Absolute stream index of buf[0].
    base: u64,
}

impl GpsRing {
    pub fn push(&mut self, data: &[u8]) {
        self.buf.extend(data);
        if self.buf.len() > GPS_RING_CAPACITY {
            let drop = self.buf.len() - GPS_RING_CAPACITY;
            self.buf.drain(..drop);
            self.base += drop as u64;
        }
    }
    /// Absolute index one past the newest byte.
    pub fn end(&self) -> u64 {
        self.base + self.buf.len() as u64
    }
    pub fn available(&self, cursor: u64) -> u64 {
        self.end() - cursor.max(self.base).min(self.end())
    }
    /// Reads up to `max` bytes at `cursor`, advancing it. Returns the bytes and whether data was lost (overrun).
    pub fn read(&self, cursor: &mut u64, max: usize) -> (Vec<u8>, bool) {
        let overrun = *cursor < self.base;
        let start = (*cursor).max(self.base).min(self.end());
        let off = (start - self.base) as usize;
        let n = max.min(self.buf.len() - off);
        let out: Vec<u8> = self.buf.range(off..off + n).copied().collect();
        *cursor = start + n as u64;
        (out, overrun)
    }
    /// True if the unread bytes at `cursor` contain `byte` (without consuming them).
    pub fn contains(&self, cursor: u64, byte: u8) -> bool {
        let start = cursor.max(self.base).min(self.end());
        let off = (start - self.base) as usize;
        self.buf.range(off..).any(|&b| b == byte)
    }
}

pub struct SerialPort {
    pub name: String,
    /// The GPS stream this port reads (None = no data ever arrives).
    pub stream: Option<String>,
    pub cursor: u64,
    pub dcb: [u8; DCB_SIZE],
    /// ReadIntervalTimeout, ReadTotalTimeoutMultiplier, ReadTotalTimeoutConstant, WriteTotalTimeoutMultiplier,
    /// WriteTotalTimeoutConstant.
    pub timeouts: [u32; 5],
    pub mask: u32,
    /// Bumped by SetCommMask so a pending WaitCommEvent returns.
    pub mask_gen: u32,
    pub errors: u32,
    pub in_queue: u32,
    pub out_queue: u32,
}

pub fn default_dcb() -> [u8; DCB_SIZE] {
    let mut d = [0u8; DCB_SIZE];
    d[0..4].copy_from_slice(&(DCB_SIZE as u32).to_le_bytes());
    d[4..8].copy_from_slice(&CBR_4800.to_le_bytes());
    d[8..12].copy_from_slice(&DCB_FBINARY.to_le_bytes());
    d[DCB_OFF_BYTESIZE] = DEFAULT_BYTESIZE;
    d[DCB_OFF_PARITY] = NOPARITY;
    d[DCB_OFF_STOPBITS] = ONESTOPBIT;
    d[DCB_OFF_XONCHAR] = ASCII_XON;
    d[DCB_OFF_XOFFCHAR] = ASCII_XOFF;
    d
}

#[derive(Default)]
pub struct Serial {
    /// GPS streams by name.
    pub streams: HashMap<String, GpsRing>,
    pub ports: HashMap<u32, SerialPort>,
    next_id: u32,
    /// Start time of a blocked ReadFile per thread (for the remaining timeout on spurious wakes).
    pub pending_reads: HashMap<ThreadId, f64>,
    /// mask_gen captured by a blocked WaitCommEvent per thread.
    pub pending_waits: HashMap<ThreadId, u32>,
}

impl Serial {
    /// Appends bytes to a stream (created on first use).
    pub fn push(&mut self, stream: &str, data: &[u8]) {
        self.streams.entry(stream.to_string()).or_default().push(data);
    }

    fn ring(&self, p: &SerialPort) -> Option<&GpsRing> {
        p.stream.as_ref().and_then(|s| self.streams.get(s))
    }

    pub fn open(&mut self, name: &str, stream: Option<String>) -> u32 {
        self.next_id = self.next_id.wrapping_add(1).max(1);
        let id = self.next_id;
        let port = SerialPort {
            name: name.to_string(),
            cursor: stream.as_ref().and_then(|s| self.streams.get(s)).map_or(0, GpsRing::end),
            stream,
            dcb: default_dcb(),
            timeouts: [0; 5],
            mask: 0,
            mask_gen: 0,
            errors: 0,
            in_queue: 0,
            out_queue: 0,
        };
        self.ports.insert(id, port);
        id
    }

    pub fn close(&mut self, id: u32) {
        self.ports.remove(&id);
    }

    /// Bytes waiting for a port; None if the port is closed.
    pub fn available(&self, id: u32) -> Option<u64> {
        let p = self.ports.get(&id)?;
        Some(self.ring(p).map_or(0, |r| r.available(p.cursor)))
    }

    /// The monitored receive events pending on a port: EV_RXCHAR when unread data is buffered, EV_RXFLAG when it
    /// contains the DCB's EvtChar. Returns 0 for a closed port.
    pub fn pending_events(&self, id: u32) -> u32 {
        let Some(p) = self.ports.get(&id) else { return 0 };
        let Some(ring) = self.ring(p).filter(|r| r.available(p.cursor) > 0) else { return 0 };
        let mut ev = p.mask & EV_RXCHAR;
        if p.mask & EV_RXFLAG != 0 && ring.contains(p.cursor, p.dcb[DCB_OFF_EVTCHAR]) {
            ev |= EV_RXFLAG;
        }
        ev
    }

    pub fn read(&mut self, id: u32, max: usize) -> Vec<u8> {
        let Some(p) = self.ports.get_mut(&id) else { return Vec::new() };
        let Some(ring) = p.stream.as_ref().and_then(|s| self.streams.get(s)) else { return Vec::new() };
        let (data, overrun) = ring.read(&mut p.cursor, max);
        if overrun {
            p.errors |= CE_RXOVER;
        }
        data
    }

    /// PURGE_RXCLEAR: discard everything received so far.
    pub fn purge_rx(&mut self, id: u32) {
        let Some(p) = self.ports.get(&id) else { return };
        let end = self.ring(p).map_or(p.cursor, GpsRing::end);
        if let Some(p) = self.ports.get_mut(&id) {
            p.cursor = end;
        }
    }
}

/// What a serial ReadFile of `n` bytes waits for, from COMMTIMEOUTS.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadPlan {
    /// Return at once with whatever is buffered.
    Immediate,
    /// Wait until `min_bytes` are buffered or `timeout_ms` elapses (None = no timeout).
    Wait { min_bytes: u32, timeout_ms: Option<u32> },
}

pub fn read_plan(t: &[u32; 5], n: u32) -> ReadPlan {
    let [interval, mult, constant, _, _] = *t;
    if n == 0 || (interval == MAXDWORD && mult == 0 && constant == 0) {
        return ReadPlan::Immediate;
    }
    if interval == MAXDWORD && mult == MAXDWORD && constant != 0 && constant != MAXDWORD {
        // Return as soon as any byte is there, or after `constant` ms.
        return ReadPlan::Wait { min_bytes: 1, timeout_ms: Some(constant) };
    }
    let timeout_ms = if mult == 0 && constant == 0 { None } else { Some(mult.saturating_mul(n).saturating_add(constant)) };
    // A finite interval timeout ends the read once data stops flowing. GPS data arrives in whole pushes, so
    // "some bytes are buffered" is when the interval timer would expire.
    let min_bytes = if interval == 0 || interval == MAXDWORD { n } else { 1 };
    ReadPlan::Wait { min_bytes, timeout_ms }
}

/// Decision for one (re-)invocation of a serial ReadFile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadStep {
    /// Read min(available, n) bytes now and return.
    Return,
    /// Block until `min_bytes` are available, for at most `timeout_ms`.
    Block { min_bytes: u32, timeout_ms: Option<u32> },
}

pub fn read_step(plan: ReadPlan, available: u64, timed_out: bool, elapsed_ms: f64) -> ReadStep {
    match plan {
        ReadPlan::Immediate => ReadStep::Return,
        ReadPlan::Wait { min_bytes, timeout_ms } => {
            if timed_out || available >= min_bytes as u64 {
                return ReadStep::Return;
            }
            match timeout_ms {
                None => ReadStep::Block { min_bytes, timeout_ms: None },
                Some(t) => {
                    let left = t as f64 - elapsed_ms.max(0.0);
                    if left <= 0.0 {
                        ReadStep::Return
                    } else {
                        ReadStep::Block { min_bytes, timeout_ms: Some(left.ceil() as u32) }
                    }
                }
            }
        }
    }
}
