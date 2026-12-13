//! Platform-agnostic encoders/decoders for the host ABI shared by the C API and the wasm imports:
//! the 40-byte stat struct, glyph and metrics buffers, directory-listing JSON, event JSON and the
//! "needed-length" buffer protocol. Everything here validates external data and never panics.

use crate::constants::{GLYPH_HEADER_BYTES, MAX_NEEDED_BYTES, METRICS_WORDS, MAX_NEEDED_RETRIES, STAT_BYTES};
use serde::{Deserialize, Serialize};
use wince_hle::platform::{FontMetrics, Glyph, HostDirEntry, HostEvent, HostStat, ProcessState};
use wince_hle::DirEntry;

// ── Stat struct: u32 is_dir, u32 attributes, f64 size, f64 ctime, f64 mtime, f64 atime (little-endian) ──

pub fn pack_stat(s: &HostStat) -> [u8; STAT_BYTES] {
    let mut out = [0u8; STAT_BYTES];
    out[0..4].copy_from_slice(&(s.is_dir as u32).to_le_bytes());
    out[4..8].copy_from_slice(&s.attributes.to_le_bytes());
    out[8..16].copy_from_slice(&(s.size as f64).to_le_bytes());
    out[16..24].copy_from_slice(&s.ctime_ms.to_le_bytes());
    out[24..32].copy_from_slice(&s.mtime_ms.to_le_bytes());
    out[32..40].copy_from_slice(&s.atime_ms.to_le_bytes());
    out
}

pub fn unpack_stat(b: &[u8; STAT_BYTES]) -> HostStat {
    let u32_at = |o: usize| u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
    let f64_at = |o: usize| {
        let mut w = [0u8; 8];
        w.copy_from_slice(&b[o..o + 8]);
        f64::from_le_bytes(w)
    };
    HostStat {
        is_dir: u32_at(0) != 0,
        attributes: u32_at(4),
        size: f64_to_u64(f64_at(8)),
        ctime_ms: finite_or_zero(f64_at(16)),
        mtime_ms: finite_or_zero(f64_at(24)),
        atime_ms: finite_or_zero(f64_at(32)),
    }
}

/// Host sizes arrive as doubles. NaN/negative -> 0, too large -> u64::MAX (saturating cast).
pub fn f64_to_u64(v: f64) -> u64 {
    if v.is_nan() || v <= 0.0 { 0 } else { v as u64 }
}

fn finite_or_zero(v: f64) -> f64 {
    if v.is_finite() { v } else { 0.0 }
}

// ── Fonts ──

pub fn decode_metrics(w: &[i32; METRICS_WORDS]) -> FontMetrics {
    FontMetrics { ascent: w[0], descent: w[1], internal_leading: w[2], avg_char_width: w[3], max_char_width: w[4] }
}

pub fn encode_metrics(m: &FontMetrics) -> [i32; METRICS_WORDS] {
    [m.ascent, m.descent, m.internal_leading, m.avg_char_width, m.max_char_width]
}

fn le_i32(b: &[u8], o: usize) -> i32 {
    i32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

/// Bytes a glyph of `w` x `h` needs: the 20-byte header plus `w*h` alpha bytes. None on overflow.
pub fn glyph_needed(w: u32, h: u32) -> Option<usize> {
    (w as usize).checked_mul(h as usize)?.checked_add(GLYPH_HEADER_BYTES)
}

/// Decodes `header (width, height, left, top, advance as i32) + alpha`. None if malformed.
pub fn decode_glyph(b: &[u8]) -> Option<Glyph> {
    if b.len() < GLYPH_HEADER_BYTES {
        return None;
    }
    let (w, h) = (le_i32(b, 0), le_i32(b, 4));
    if w < 0 || h < 0 {
        return None;
    }
    let need = glyph_needed(w as u32, h as u32)?;
    if b.len() < need {
        return None;
    }
    Some(Glyph {
        width: w as u32,
        height: h as u32,
        left: le_i32(b, 8),
        top: le_i32(b, 12),
        advance: le_i32(b, 16),
        alpha: b[GLYPH_HEADER_BYTES..need].to_vec(),
    })
}

pub fn encode_glyph(g: &Glyph) -> Vec<u8> {
    let n = (g.width as usize * g.height as usize).min(g.alpha.len());
    let mut out = Vec::with_capacity(GLYPH_HEADER_BYTES + n);
    for v in [g.width as i32, g.height as i32, g.left, g.top, g.advance] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&g.alpha[..n]);
    out.resize(GLYPH_HEADER_BYTES + g.width as usize * g.height as usize, 0);
    out
}

// ── Directory listings ──

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct HostListEntry {
    name: String,
    #[serde(default, deserialize_with = "null_default")]
    is_dir: bool,
    #[serde(default, deserialize_with = "null_default")]
    size: f64,
    #[serde(default, deserialize_with = "null_default")]
    attributes: u32,
    #[serde(default, deserialize_with = "null_default")]
    ctime: f64,
    #[serde(default, deserialize_with = "null_default")]
    mtime: f64,
    #[serde(default, deserialize_with = "null_default")]
    atime: f64,
}

/// `null` (what JSON.stringify and serde_json write for NaN, or a host's "unknown time") reads as the default.
fn null_default<'de, D: serde::Deserializer<'de>, T: Deserialize<'de> + Default>(d: D) -> Result<T, D::Error> {
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

/// A host entry name the guest can use as one path component: not empty, not "." / "..", and free of path
/// separators and NUL (a name like "a/b" would otherwise alias another path inside the mount).
fn usable_name(n: &str) -> bool {
    !n.is_empty() && n != "." && n != ".." && !n.contains(['/', '\\', '\0'])
}

/// Parses the host's fs_list JSON `[{"name","isDir","size","attributes","ctime","mtime","atime"}]`. None if it is
/// not a JSON array; malformed entries and entries with unusable names are skipped.
pub fn parse_host_list(json: &[u8]) -> Option<Vec<HostDirEntry>> {
    let v: Vec<serde_json::Value> = serde_json::from_slice(json).ok()?;
    Some(
        v.into_iter()
            .filter_map(|e| serde_json::from_value::<HostListEntry>(e).ok())
            .filter(|e| usable_name(&e.name))
            .map(|e| HostDirEntry {
                name: e.name,
                stat: HostStat {
                    is_dir: e.is_dir,
                    size: f64_to_u64(e.size),
                    attributes: e.attributes,
                    ctime_ms: finite_or_zero(e.ctime),
                    mtime_ms: finite_or_zero(e.mtime),
                    atime_ms: finite_or_zero(e.atime),
                },
            })
            .collect(),
    )
}

/// The inverse of `parse_host_list` (used by hosts written in Rust and by tests).
pub fn host_list_json(entries: &[HostDirEntry]) -> String {
    let v: Vec<HostListEntry> = entries
        .iter()
        .map(|e| HostListEntry {
            name: e.name.clone(),
            is_dir: e.stat.is_dir,
            size: e.stat.size as f64,
            attributes: e.stat.attributes,
            ctime: e.stat.ctime_ms,
            mtime: e.stat.mtime_ms,
            atime: e.stat.atime_ms,
        })
        .collect();
    serde_json::to_string(&v).unwrap_or_else(|_| "[]".to_string())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GuestListEntry<'a> {
    name: &'a str,
    is_dir: bool,
    size: f64,
    mtime: f64,
}

/// JSON for wce_emu_list: `[{"name","isDir","size","mtime"}]` (protocol.ts DirEntry).
pub fn guest_list_json(entries: &[DirEntry]) -> String {
    let v: Vec<GuestListEntry> = entries
        .iter()
        .map(|e| GuestListEntry {
            name: &e.name,
            is_dir: e.is_dir,
            size: e.size as f64,
            mtime: if e.mtime_ms.is_finite() { e.mtime_ms } else { 0.0 },
        })
        .collect();
    serde_json::to_string(&v).unwrap_or_else(|_| "[]".to_string())
}

// ── Events ──

fn state_name(s: ProcessState) -> &'static str {
    match s {
        ProcessState::Idle => "idle",
        ProcessState::Running => "running",
        ProcessState::Exited => "exited",
        ProcessState::Crashed => "crashed",
    }
}

/// `{"type":"state",...}`, `{"type":"crash",...}` or `{"type":"stats",...}`.
pub fn event_json(ev: &HostEvent) -> String {
    let v = match ev {
        HostEvent::State { state, detail } => {
            serde_json::json!({ "type": "state", "state": state_name(*state), "detail": detail })
        }
        HostEvent::Crash { reason, pc, regs, backtrace } => serde_json::json!({
            "type": "crash", "reason": reason, "pc": pc, "regs": regs.to_vec(), "backtrace": backtrace,
        }),
        HostEvent::Stats { mips, frames, api_calls } => {
            let mips = if mips.is_finite() { *mips } else { 0.0 };
            serde_json::json!({ "type": "stats", "mips": mips, "frames": frames, "apiCalls": api_calls })
        }
    };
    v.to_string()
}

// ── Needed-length protocol ──

/// Calls `f(buf)` which returns -1 (missing) or the number of bytes the full answer needs. If that exceeds the
/// buffer, grows it and calls again (the answer may change between calls, so this retries a few times).
/// A claim above `MAX_NEEDED_BYTES` is treated as a host error (None) rather than allocated.
pub fn call_needed(initial_cap: usize, mut f: impl FnMut(&mut [u8]) -> i64) -> Option<Vec<u8>> {
    let mut buf = vec![0u8; initial_cap];
    for _ in 0..MAX_NEEDED_RETRIES {
        let r = f(&mut buf);
        if r < 0 {
            return None;
        }
        let need = usize::try_from(r).ok().filter(|n| *n <= MAX_NEEDED_BYTES)?;
        if need <= buf.len() {
            buf.truncate(need);
            return Some(buf);
        }
        buf = vec![0u8; need];
    }
    None
}

/// Writes `data` into `out` if it fits and returns the needed length (clamped to i32::MAX).
/// When there is room for one more byte, a NUL terminator follows the data (convenient for C callers).
pub fn write_needed(data: &[u8], out: &mut [u8]) -> i32 {
    if data.len() <= out.len() {
        out[..data.len()].copy_from_slice(data);
        if data.len() < out.len() {
            out[data.len()] = 0;
        }
    }
    i32::try_from(data.len()).unwrap_or(i32::MAX)
}

/// Bytes -> UTF-8 with replacement characters for invalid sequences.
pub fn utf8_lossy(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}
