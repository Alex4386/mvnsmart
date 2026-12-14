//! `EmulatorConfig` (wince/src/shared/protocol.ts) JSON -> `Config`. The same document is a device profile
//! (`wince-profile.json`): screen size, registry seed, GPS outputs and host DLLs of a device.
//! Every field is optional; missing ones take `Config::default()` values.

use serde::Deserialize;
use serde_json::Value;
use crate::emu::{Config, RegSeed, RegSeedData};
use crate::gps::{self, nmea::Sentence, GpsConfig, Output, Protocol};
use crate::host_dll::{self, HostDll, HostDllKind};

/// Every field may be missing or null (a `Partial<EmulatorConfig>` from JS); both mean "default".
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct ConfigJson {
    screen_width: Option<u32>,
    screen_height: Option<u32>,
    registry_seed: Option<Vec<SeedJson>>,
    /// Legacy: COM ports that carry NMEA. Ignored when gpsOutputs is given.
    gps_ports: Option<Vec<String>>,
    gps_outputs: Option<Vec<OutputJson>>,
    gps_api: Option<bool>,
    trace_api: Option<bool>,
    /// OEM DLLs of the device: {"name", "image": base64} or a plugin {"name", "exports": {...} | [...]}. Other fields
    /// (plugin code and data) are the host's business.
    host_dlls: Option<Vec<Value>>,
    /// Binary patches of module images: {"module", "rva" | "addr", "bytes", "expect"?, "name"?} (patch.rs).
    patches: Option<Vec<Value>>,
    /// SPI_GETOEMINFO string (device model).
    oem_info: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OutputJson {
    device: String,
    /// "nmea" (default), "sirf" or "ubx".
    #[serde(default)]
    protocol: Option<String>,
    /// NMEA only: sentence types to send ("RMC", "GGA", "GSA", "GSV", "VTG", "ZDA"); missing = all.
    #[serde(default)]
    sentences: Option<Vec<String>>,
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
    cfg.gps = gps_config(j.gps_outputs, j.gps_ports.unwrap_or_default(), j.gps_api.unwrap_or(false))?;
    cfg.trace_api = j.trace_api.unwrap_or(false);
    if let Some(o) = j.oem_info.filter(|o| !o.trim().is_empty()) {
        cfg.oem_info = o;
    }
    for d in j.host_dlls.unwrap_or_default() {
        let dll = parse_host_dll(&d).map_err(|e| format!("config: hostDlls: {e}"))?;
        if cfg.host_dlls.iter().any(|h| h.name == dll.name) {
            return Err(format!("config: hostDlls: {} is listed twice", dll.name));
        }
        cfg.host_dlls.push(dll);
    }
    for (i, p) in j.patches.unwrap_or_default().iter().enumerate() {
        cfg.patches.push(crate::patch::parse(p, i).map_err(|e| format!("config: patches: {e}"))?);
    }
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

fn gps_config(outputs: Option<Vec<OutputJson>>, ports: Vec<String>, api: bool) -> Result<GpsConfig, String> {
    let device = |d: &str| gps::normalize_device(d).ok_or_else(|| format!("config: GPS device {d:?} is not a device name like \"COM2:\" or \"GPD0:\""));
    let mut out: Vec<Output> = Vec::new();
    match outputs {
        Some(list) => {
            for o in list {
                let dev = device(&o.device)?;
                let protocol = match o.protocol.as_deref().map(str::to_ascii_lowercase).as_deref() {
                    None | Some("nmea") => Protocol::Nmea {
                        sentences: o
                            .sentences
                            .unwrap_or_default()
                            .iter()
                            .map(|s| Sentence::parse(s).ok_or_else(|| format!("config: unknown NMEA sentence {s:?}")))
                            .collect::<Result<_, _>>()?,
                    },
                    Some("sirf") => Protocol::Sirf,
                    Some("ubx") => Protocol::Ubx,
                    Some(p) => return Err(format!("config: unknown GPS protocol {p:?} (nmea, sirf or ubx)")),
                };
                if out.iter().any(|x| x.device == dev) {
                    return Err(format!("config: GPS device {dev} is listed twice"));
                }
                out.push(Output { device: dev, protocol });
            }
        }
        None => {
            for p in ports {
                out.push(Output { device: device(&p)?, protocol: Protocol::Nmea { sentences: Vec::new() } });
            }
        }
    }
    Ok(GpsConfig { outputs: out, api })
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

/// {"name": "x.dll", "image": base64} (the DLL file) or {"name": "x.dll", "exports": {"Fn": ...} | ["Fn", ...]} (a
/// plugin: only the export names matter here). {"name", "wasm": base64} is a WebAssembly plugin: the browser host
/// lists its exports; elsewhere it is a DLL without exports.
fn parse_host_dll(v: &Value) -> Result<HostDll, String> {
    let raw = v.get("name").and_then(Value::as_str).ok_or("every entry needs a \"name\"")?;
    let name = host_dll::normalize_name(raw).ok_or(format!("{raw:?} is not a DLL file name like \"oem.dll\""))?;
    if crate::loader::modules::hle_dll(&name).is_some() {
        return Err(format!("{name} is built into the emulator"));
    }
    let kind = match (v.get("image"), v.get("exports")) {
        (None, None) if v.get("wasm").is_some_and(Value::is_string) => HostDllKind::Plugin(Vec::new()),
        (Some(img), None) => {
            let bytes = img.as_str().and_then(host_dll::base64_decode).ok_or(format!("{name}: \"image\" must be base64"))?;
            if !bytes.starts_with(b"MZ") {
                return Err(format!("{name}: \"image\" is not a DLL (no MZ header)"));
            }
            HostDllKind::Image(bytes)
        }
        (None, Some(ex)) => {
            let names: Vec<String> = match ex {
                Value::Object(m) => m.keys().cloned().collect(),
                Value::Array(a) => a.iter().map(|x| x.as_str().map(str::to_string).ok_or(format!("{name}: \"exports\" must list names"))).collect::<Result<_, _>>()?,
                _ => return Err(format!("{name}: \"exports\" must be an object or an array of names")),
            };
            if let Some(bad) = names.iter().find(|n| n.is_empty() || n.chars().any(char::is_control)) {
                return Err(format!("{name}: bad export name {bad:?}"));
            }
            HostDllKind::Plugin(names)
        }
        _ => return Err(format!("{name}: give one of \"image\", \"exports\" or \"wasm\" (a \"path\" is read by the native runner)")),
    };
    Ok(HostDll { name, kind })
}
