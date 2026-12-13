//! `EmulatorConfig` (wince/src/shared/protocol.ts) JSON -> `Config`. The same document is a device profile
//! (`wince-profile.json`): screen size, registry seed and GPS ports of a device.
//! Every field is optional; missing ones take `Config::default()` values.

use serde::Deserialize;
use serde_json::Value;
use crate::emu::{Config, RegSeed, RegSeedData};

/// Every field may be missing or null (a `Partial<EmulatorConfig>` from JS); both mean "default".
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct ConfigJson {
    screen_width: Option<u32>,
    screen_height: Option<u32>,
    registry_seed: Option<Vec<SeedJson>>,
    gps_ports: Option<Vec<String>>,
    trace_api: Option<bool>,
}

#[derive(Deserialize)]
struct SeedJson {
    key: String,
    /// Missing or null = the key's default (unnamed) value.
    #[serde(default)]
    value: Option<String>,
    #[serde(rename = "type")]
    ty: String,
    #[serde(default)]
    data: Value,
}

/// Parses the config. Empty or whitespace-only input gives the default config.
pub fn parse_config(json: &[u8]) -> Result<Config, String> {
    let mut cfg = Config::default();
    if json.iter().all(|b| b.is_ascii_whitespace()) {
        return Ok(cfg);
    }
    let v: Value = serde_json::from_slice(json).map_err(|e| format!("config: {e}"))?;
    if !v.is_object() {
        return Err("config: expected a JSON object".into());
    }
    let j: ConfigJson = serde_json::from_value(v).map_err(|e| format!("config: {e}"))?;
    if let Some(w) = j.screen_width {
        cfg.screen_width = w;
    }
    if let Some(h) = j.screen_height {
        cfg.screen_height = h;
    }
    if cfg.screen_width == 0 || cfg.screen_height == 0 || cfg.screen_width > 4096 || cfg.screen_height > 4096 {
        return Err(format!("config: bad screen size {}x{}", cfg.screen_width, cfg.screen_height));
    }
    cfg.gps_ports = j.gps_ports.unwrap_or_default();
    cfg.trace_api = j.trace_api.unwrap_or(false);
    for s in j.registry_seed.unwrap_or_default() {
        let value = s.value.unwrap_or_default();
        if s.key.is_empty() {
            return Err(format!("config: registrySeed value {value:?} has an empty key"));
        }
        let data = seed_data(&s.ty, &s.data).map_err(|e| format!("config: registrySeed {}\\{value}: {e}", s.key))?;
        cfg.registry_seed.push(RegSeed { key: s.key, value, data });
    }
    Ok(cfg)
}

fn seed_data(ty: &str, data: &Value) -> Result<RegSeedData, String> {
    match ty {
        "REG_SZ" => match data {
            Value::String(s) => Ok(RegSeedData::Sz(s.clone())),
            Value::Number(n) => Ok(RegSeedData::Sz(n.to_string())),
            _ => Err("REG_SZ data must be a string".into()),
        },
        "REG_DWORD" => dword(data).map(RegSeedData::Dword),
        "REG_BINARY" => match data {
            Value::String(s) => parse_hex(s).map(RegSeedData::Binary),
            Value::Array(a) => a
                .iter()
                .map(|v| v.as_u64().filter(|b| *b <= 0xFF).map(|b| b as u8).ok_or("REG_BINARY byte out of range".to_string()))
                .collect::<Result<Vec<u8>, String>>()
                .map(RegSeedData::Binary),
            _ => Err("REG_BINARY data must be a hex string".into()),
        },
        "REG_MULTI_SZ" => match data {
            Value::Array(a) => a
                .iter()
                .map(|v| v.as_str().map(str::to_string).ok_or("REG_MULTI_SZ items must be strings".to_string()))
                .collect::<Result<Vec<String>, String>>()
                .map(RegSeedData::MultiSz),
            Value::String(s) => Ok(RegSeedData::MultiSz(vec![s.clone()])),
            _ => Err("REG_MULTI_SZ data must be an array of strings".into()),
        },
        other => Err(format!("unknown type {other:?}")),
    }
}

/// A DWORD from a JSON number (0..=u32::MAX, or a negative i32 as two's complement) or a "0x..."/decimal string.
fn dword(data: &Value) -> Result<u32, String> {
    let bad = || "REG_DWORD data must be a 32-bit number".to_string();
    match data {
        Value::Number(n) => {
            if let Some(u) = n.as_u64() {
                u32::try_from(u).map_err(|_| bad())
            } else if let Some(i) = n.as_i64() {
                i32::try_from(i).map(|v| v as u32).map_err(|_| bad())
            } else {
                let f = n.as_f64().ok_or_else(bad)?;
                if f.fract() == 0.0 && (0.0..=u32::MAX as f64).contains(&f) { Ok(f as u32) } else { Err(bad()) }
            }
        }
        Value::String(s) => {
            let s = s.trim();
            let r = match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
                Some(h) => u32::from_str_radix(h, 16),
                None => s.parse::<u32>(),
            };
            r.map_err(|_| bad())
        }
        _ => Err(bad()),
    }
}

/// "0a 1B,ff" -> [0x0a, 0x1b, 0xff]. Whitespace, ',', ':' and '-' separate nothing and are ignored.
fn parse_hex(s: &str) -> Result<Vec<u8>, String> {
    let digits: Vec<u8> = s.bytes().filter(|b| !matches!(b, b' ' | b'\t' | b'\r' | b'\n' | b',' | b':' | b'-')).collect();
    if !digits.len().is_multiple_of(2) {
        return Err("REG_BINARY hex string has an odd number of digits".into());
    }
    digits
        .chunks(2)
        .map(|p| {
            let hi = (p[0] as char).to_digit(16);
            let lo = (p[1] as char).to_digit(16);
            match (hi, lo) {
                (Some(h), Some(l)) => Ok((h * 16 + l) as u8),
                _ => Err("REG_BINARY data is not hex".to_string()),
            }
        })
        .collect()
}
