//! Binary patches from the device profile ("patches"): bytes written into a module's image when it is loaded, after
//! its relocations and before any of its code runs, the way thpatch's binhacks patch a game in memory. Each patch
//! names its module by file name and its place by RVA, or by address at the module's preferred image base (the
//! addresses a disassembler shows). With `expect`, the patch is applied only when those bytes are there, so a patch
//! made for one build of a DLL does not corrupt another; the original files are never changed.

use serde_json::Value;

/// One patch of a module image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BinPatch {
    /// Lower-case file name, e.g. "app.exe" or "engine.dll".
    pub module: String,
    pub at: PatchAt,
    pub bytes: Vec<u8>,
    /// Bytes that must be at the place before patching (same length as `bytes`).
    pub expect: Option<Vec<u8>>,
    /// Shown in the log.
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatchAt {
    Rva(u32),
    /// Virtual address at the module's preferred image base.
    Addr(u32),
}

/// What happened to a patch on load.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Applied { rva: u32 },
    /// The place is outside the image.
    OutOfRange,
    /// `expect` did not match: the bytes found there.
    Mismatch { rva: u32, found: Vec<u8> },
}

impl BinPatch {
    fn rva(&self, image_base: u32) -> Option<u32> {
        match self.at {
            PatchAt::Rva(r) => Some(r),
            PatchAt::Addr(a) => a.checked_sub(image_base),
        }
    }

    /// Applies the patch to `img` (the module laid out at its RVAs). The image is unchanged unless it is `Applied`.
    pub fn apply(&self, img: &mut [u8], image_base: u32) -> Outcome {
        let Some(rva) = self.rva(image_base) else { return Outcome::OutOfRange };
        let start = rva as usize;
        let Some(end) = start.checked_add(self.bytes.len()).filter(|&e| e <= img.len()) else { return Outcome::OutOfRange };
        if let Some(exp) = &self.expect {
            if img[start..end] != exp[..] {
                return Outcome::Mismatch { rva, found: img[start..end].to_vec() };
            }
        }
        img[start..end].copy_from_slice(&self.bytes);
        Outcome::Applied { rva }
    }
}

/// "0a 1B,ff" -> [0x0a, 0x1b, 0xff]; spaces, ',', ':' and '-' are ignored. A JSON array of bytes also works.
fn bytes(v: &Value, what: &str) -> Result<Vec<u8>, String> {
    match v {
        Value::String(s) => {
            let digits: Vec<u8> = s.bytes().filter(|b| !matches!(b, b' ' | b'\t' | b'\r' | b'\n' | b',' | b':' | b'-')).collect();
            if !digits.len().is_multiple_of(2) {
                return Err(format!("\"{what}\" has an odd number of hex digits"));
            }
            digits
                .chunks(2)
                .map(|p| match ((p[0] as char).to_digit(16), (p[1] as char).to_digit(16)) {
                    (Some(h), Some(l)) => Ok((h * 16 + l) as u8),
                    _ => Err(format!("\"{what}\" is not hex")),
                })
                .collect()
        }
        Value::Array(a) => a
            .iter()
            .map(|x| x.as_u64().filter(|b| *b <= 0xFF).map(|b| b as u8).ok_or(format!("\"{what}\" bytes must be 0..255")))
            .collect(),
        _ => Err(format!("\"{what}\" must be a hex string or an array of bytes")),
    }
}

/// A u32 from a JSON number or a "0x..."/decimal string.
fn number(v: &Value, what: &str) -> Result<u32, String> {
    let bad = || format!("\"{what}\" must be a 32-bit number or a \"0x...\" string");
    match v {
        Value::Number(n) => n.as_u64().and_then(|u| u32::try_from(u).ok()).ok_or_else(bad),
        Value::String(s) => {
            let s = s.trim();
            match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
                Some(h) => u32::from_str_radix(h, 16).map_err(|_| bad()),
                None => s.parse::<u32>().map_err(|_| bad()),
            }
        }
        _ => Err(bad()),
    }
}

/// {"module": "x.dll", "rva" | "addr": n, "bytes": hex, "expect"?: hex, "name"?: text}
pub fn parse(v: &Value, index: usize) -> Result<BinPatch, String> {
    let module = v.get("module").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).ok_or(format!("patch {index}: needs a \"module\" file name"))?;
    let module = crate::loader::modules::file_name(module).to_ascii_lowercase();
    let name = v.get("name").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| format!("patch {index}"));
    let err = |e: String| format!("{name} ({module}): {e}");
    let at = match (v.get("rva"), v.get("addr")) {
        (Some(r), None) => PatchAt::Rva(number(r, "rva").map_err(err)?),
        (None, Some(a)) => PatchAt::Addr(number(a, "addr").map_err(err)?),
        _ => return Err(err("give one of \"rva\" or \"addr\"".into())),
    };
    let data = bytes(v.get("bytes").ok_or_else(|| err("needs \"bytes\"".into()))?, "bytes").map_err(err)?;
    if data.is_empty() {
        return Err(err("\"bytes\" is empty".into()));
    }
    let expect = match v.get("expect") {
        None | Some(Value::Null) => None,
        Some(e) => {
            let e = bytes(e, "expect").map_err(err)?;
            if e.len() != data.len() {
                return Err(err(format!("\"expect\" has {} bytes but \"bytes\" has {}", e.len(), data.len())));
            }
            Some(e)
        }
    };
    Ok(BinPatch { module, at, bytes: data, expect, name })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_rva_and_addr_forms() {
        let p = parse(&json!({"module": "\\Storage Card\\Bin\\Engine.DLL", "rva": "0x10", "bytes": "01 02", "expect": [3, 4], "name": "x"}), 0).unwrap();
        assert_eq!(p.module, "engine.dll");
        assert_eq!(p.at, PatchAt::Rva(0x10));
        assert_eq!(p.bytes, vec![1, 2]);
        assert_eq!(p.expect, Some(vec![3, 4]));
        let q = parse(&json!({"module": "app.exe", "addr": 0x10010, "bytes": "ff"}), 1).unwrap();
        assert_eq!(q.at, PatchAt::Addr(0x10010));
        assert_eq!(q.name, "patch 1");
    }

    #[test]
    fn rejects_bad_patches() {
        assert!(parse(&json!({"rva": 1, "bytes": "00"}), 0).is_err());
        assert!(parse(&json!({"module": "a.dll", "bytes": "00"}), 0).is_err());
        assert!(parse(&json!({"module": "a.dll", "rva": 1, "addr": 1, "bytes": "00"}), 0).is_err());
        assert!(parse(&json!({"module": "a.dll", "rva": 1, "bytes": "0"}), 0).is_err());
        assert!(parse(&json!({"module": "a.dll", "rva": 1, "bytes": "zz"}), 0).is_err());
        assert!(parse(&json!({"module": "a.dll", "rva": 1, "bytes": ""}), 0).is_err());
        assert!(parse(&json!({"module": "a.dll", "rva": 1, "bytes": "0011", "expect": "00"}), 0).is_err());
    }

    #[test]
    fn applies_only_where_expected() {
        let mut img = vec![0u8; 8];
        img[4] = 0xaa;
        let p = parse(&json!({"module": "a.dll", "addr": "0x10004", "bytes": "bb", "expect": "aa"}), 0).unwrap();
        assert_eq!(p.apply(&mut img, 0x10000), Outcome::Applied { rva: 4 });
        assert_eq!(img[4], 0xbb);
        // Applied again: the expected byte is gone, so nothing changes.
        assert_eq!(p.apply(&mut img, 0x10000), Outcome::Mismatch { rva: 4, found: vec![0xbb] });
        let far = parse(&json!({"module": "a.dll", "rva": 7, "bytes": "0102"}), 0).unwrap();
        assert_eq!(far.apply(&mut img, 0x10000), Outcome::OutOfRange);
        let below = parse(&json!({"module": "a.dll", "addr": 4, "bytes": "01"}), 0).unwrap();
        assert_eq!(below.apply(&mut img, 0x10000), Outcome::OutOfRange);
    }
}
