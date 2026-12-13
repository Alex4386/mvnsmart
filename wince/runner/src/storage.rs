//! The Platform key/value store, persisted as a flat JSON object `{"key": "hex bytes", ...}`.
//! (The runner has no JSON crate, so this file carries a tiny reader/writer for exactly that shape.)

use std::collections::BTreeMap;
use std::path::PathBuf;

pub struct Storage {
    path: PathBuf,
    map: BTreeMap<String, Vec<u8>>,
}

impl Storage {
    /// Loads `path` if it exists. A malformed file is reported and treated as empty (it is overwritten on the next
    /// set).
    pub fn open(path: PathBuf) -> Storage {
        let map = match std::fs::read_to_string(&path) {
            Ok(s) => parse(&s).unwrap_or_else(|e| {
                eprintln!("[warn] storage: ignoring {}: {e}", path.display());
                BTreeMap::new()
            }),
            Err(_) => BTreeMap::new(),
        };
        Storage { path, map }
    }

    pub fn get(&self, key: &str) -> Option<Vec<u8>> {
        self.map.get(key).cloned()
    }

    pub fn set(&mut self, key: &str, value: &[u8]) {
        self.map.insert(key.to_string(), value.to_vec());
        if let Some(dir) = self.path.parent().filter(|d| !d.as_os_str().is_empty()) {
            let _ = std::fs::create_dir_all(dir);
        }
        // Write a temporary file and rename it so a crash never leaves a truncated store.
        let tmp = self.path.with_extension("json.tmp");
        let ok = std::fs::write(&tmp, serialize(&self.map)).and_then(|_| std::fs::rename(&tmp, &self.path));
        if let Err(e) = ok {
            eprintln!("[warn] storage: cannot write {}: {e}", self.path.display());
        }
    }

    pub fn path(&self) -> &std::path::Path {
        &self.path
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(s: &str) -> Result<Vec<u8>, String> {
    if !s.len().is_multiple_of(2) {
        return Err("odd hex length".into());
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(s.get(i..i + 2).ok_or("bad hex")?, 16).map_err(|_| "bad hex".to_string()))
        .collect()
}

fn quote(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

pub fn serialize(m: &BTreeMap<String, Vec<u8>>) -> String {
    let body: Vec<String> = m.iter().map(|(k, v)| format!("  {}: \"{}\"", quote(k), hex(v))).collect();
    format!("{{\n{}\n}}\n", body.join(",\n"))
}

struct Reader<'a> {
    s: &'a [u8],
    p: usize,
}

impl Reader<'_> {
    fn ws(&mut self) {
        while self.p < self.s.len() && self.s[self.p].is_ascii_whitespace() {
            self.p += 1;
        }
    }
    fn eat(&mut self, c: u8) -> Result<(), String> {
        self.ws();
        if self.s.get(self.p) == Some(&c) {
            self.p += 1;
            Ok(())
        } else {
            Err(format!("expected '{}' at byte {}", c as char, self.p))
        }
    }
    fn hex4(&mut self) -> Result<u32, String> {
        let h = self.s.get(self.p..self.p + 4).ok_or("short \\u escape")?;
        self.p += 4;
        u32::from_str_radix(std::str::from_utf8(h).map_err(|_| "bad \\u escape")?, 16).map_err(|_| "bad \\u escape".into())
    }
    fn string(&mut self) -> Result<String, String> {
        self.eat(b'"')?;
        let mut out = Vec::new();
        loop {
            let c = *self.s.get(self.p).ok_or("unterminated string")?;
            self.p += 1;
            match c {
                b'"' => break,
                b'\\' => {
                    let e = *self.s.get(self.p).ok_or("bad escape")?;
                    self.p += 1;
                    let ch = match e {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'u' => {
                            let mut u = self.hex4()?;
                            if (0xD800..0xDC00).contains(&u) && self.s.get(self.p..self.p + 2) == Some(b"\\u") {
                                self.p += 2;
                                let lo = self.hex4()?;
                                u = 0x10000 + ((u - 0xD800) << 10) + (lo.wrapping_sub(0xDC00) & 0x3FF);
                            }
                            char::from_u32(u).unwrap_or('\u{FFFD}')
                        }
                        _ => return Err("bad escape".into()),
                    };
                    let mut b = [0u8; 4];
                    out.extend_from_slice(ch.encode_utf8(&mut b).as_bytes());
                }
                c => out.push(c),
            }
        }
        String::from_utf8(out).map_err(|_| "invalid UTF-8".into())
    }
}

pub fn parse(s: &str) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut r = Reader { s: s.as_bytes(), p: 0 };
    let mut m = BTreeMap::new();
    r.eat(b'{')?;
    r.ws();
    if r.s.get(r.p) == Some(&b'}') {
        r.p += 1;
    } else {
        loop {
            let k = r.string()?;
            r.eat(b':')?;
            r.ws();
            let v = r.string()?;
            m.insert(k, unhex(&v)?);
            r.ws();
            match r.s.get(r.p) {
                Some(b',') => r.p += 1,
                Some(b'}') => {
                    r.p += 1;
                    break;
                }
                _ => return Err(format!("expected ',' or '}}' at byte {}", r.p)),
            }
        }
    }
    r.ws();
    if r.p != r.s.len() {
        return Err("trailing data".into());
    }
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let mut m = BTreeMap::new();
        m.insert("registry/HKLM".to_string(), vec![0, 1, 0xff]);
        m.insert("q\"uo\\te\n한".to_string(), vec![]);
        let s = serialize(&m);
        assert_eq!(parse(&s).unwrap(), m);
        assert_eq!(parse("{}").unwrap(), BTreeMap::new());
        assert_eq!(parse(r#"{"é😀":"0a"}"#).unwrap()["é😀"], vec![10]);
        assert!(parse("{\"a\":\"0\"}").is_err());
        assert!(parse("{\"a\":\"00\"").is_err());
        assert!(parse("[]").is_err());
    }

    #[test]
    fn file() {
        let dir = std::env::temp_dir().join(format!("wince-run-storage-{}", std::process::id()));
        let path = dir.join("s.json");
        let mut s = Storage::open(path.clone());
        assert!(s.get("k").is_none());
        s.set("k", b"value");
        let s2 = Storage::open(path);
        assert_eq!(s2.get("k").unwrap(), b"value");
        let _ = std::fs::remove_dir_all(dir);
    }
}
