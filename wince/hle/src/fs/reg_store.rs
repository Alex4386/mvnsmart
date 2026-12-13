//! Registry persistence (a compact binary snapshot in Platform storage) and seeding from the config.
//!
//! Format: magic "WCEREG1\0", then the four roots, each a key record:
//! key = str name, u32 nvalues, nvalues x (str name, u32 type, u32 len, bytes), u32 nsubkeys, nsubkeys x key.
//! str = u32 byte length + UTF-8. All integers little-endian.

use super::constants::*;
use super::registry::{RegKey, RegValue, Registry};
use crate::emu::{RegSeed, RegSeedData};

const MAGIC: &[u8; 8] = b"WCEREG1\0";
/// Guards against corrupt snapshots recursing forever.
const MAX_DEPTH: u32 = 64;

pub fn serialize(reg: &Registry) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    for root in &reg.roots {
        write_key(&mut out, root);
    }
    out
}

fn put_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn put_str(out: &mut Vec<u8>, s: &str) {
    put_u32(out, s.len() as u32);
    out.extend_from_slice(s.as_bytes());
}

fn write_key(out: &mut Vec<u8>, k: &RegKey) {
    put_str(out, &k.name);
    put_u32(out, k.values.len() as u32);
    for v in &k.values {
        put_str(out, &v.name);
        put_u32(out, v.ty);
        put_u32(out, v.data.len() as u32);
        out.extend_from_slice(&v.data);
    }
    put_u32(out, k.subkeys.len() as u32);
    for s in k.subkeys.values() {
        write_key(out, s);
    }
}

struct Reader<'a> {
    b: &'a [u8],
    p: usize,
}

impl Reader<'_> {
    fn bytes(&mut self, n: usize) -> Option<&[u8]> {
        let end = self.p.checked_add(n)?;
        let s = self.b.get(self.p..end)?;
        self.p = end;
        Some(s)
    }
    fn u32(&mut self) -> Option<u32> {
        self.bytes(4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }
    fn str(&mut self) -> Option<String> {
        let n = self.u32()? as usize;
        String::from_utf8(self.bytes(n)?.to_vec()).ok()
    }
    fn key(&mut self, depth: u32) -> Option<RegKey> {
        if depth > MAX_DEPTH {
            return None;
        }
        let mut k = RegKey::named(&self.str()?);
        let nv = self.u32()?;
        for _ in 0..nv {
            let name = self.str()?;
            let ty = self.u32()?;
            let len = self.u32()? as usize;
            let data = self.bytes(len)?.to_vec();
            k.values.push(RegValue { name, ty, data });
        }
        let ns = self.u32()?;
        for _ in 0..ns {
            let s = self.key(depth + 1)?;
            k.subkeys.insert(s.name.to_lowercase(), s);
        }
        Some(k)
    }
}

/// Restores the roots from a snapshot. Returns false (leaving `reg` untouched) if it is not a valid snapshot.
pub fn deserialize(reg: &mut Registry, data: &[u8]) -> bool {
    if data.len() < MAGIC.len() || &data[..MAGIC.len()] != MAGIC {
        return false;
    }
    let mut r = Reader { b: data, p: MAGIC.len() };
    let mut roots = Vec::with_capacity(4);
    for _ in 0..4 {
        match r.key(0) {
            Some(k) => roots.push(k),
            None => return false,
        }
    }
    for (i, mut k) in roots.into_iter().enumerate() {
        k.name = reg.roots[i].name.clone();
        reg.roots[i] = k;
    }
    true
}

pub fn utf16z(s: &str) -> Vec<u8> {
    let mut v: Vec<u8> = s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    v.extend_from_slice(&[0, 0]);
    v
}

/// Converts a seed value into (REG_* type, data bytes) as RegSetValueExW would store it.
pub fn seed_value(d: &RegSeedData) -> (u32, Vec<u8>) {
    match d {
        RegSeedData::Sz(s) => (REG_SZ, utf16z(s)),
        RegSeedData::Dword(v) => (REG_DWORD, v.to_le_bytes().to_vec()),
        RegSeedData::Binary(b) => (REG_BINARY, b.clone()),
        RegSeedData::MultiSz(list) => {
            let mut v = Vec::new();
            for s in list {
                v.extend(utf16z(s));
            }
            v.extend_from_slice(&[0, 0]);
            (REG_MULTI_SZ, v)
        }
    }
}

/// Applies the config seed. Values already present (restored from storage) keep the stored data, so settings the
/// program changed survive a restart; missing ones are created.
pub fn apply_seed(reg: &mut Registry, seed: &[RegSeed]) {
    for s in seed {
        if reg.get_path(&s.key, &s.value).is_none() {
            let (ty, data) = seed_value(&s.data);
            reg.set_path(&s.key, &s.value, ty, &data);
        }
    }
}
