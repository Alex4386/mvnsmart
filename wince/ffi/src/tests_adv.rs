//! Adversarial unit tests (auditor): inputs a plausible host or embedder sends that a naive adapter mishandles.

use crate::codec::*;
use crate::config::parse_config;
use crate::constants::*;
use wince_hle::emu::RegSeedData;
use wince_hle::platform::*;

/// protocol.ts sends `Partial<EmulatorConfig>` for setConfig, and JS code commonly writes `null` for "unset".
#[test]
fn config_accepts_nulls_as_defaults() {
    let c = parse_config(br#"{"screenWidth":null,"screenHeight":272,"registrySeed":null,"gpsPorts":null,"traceApi":null}"#)
        .unwrap();
    assert_eq!((c.screen_width, c.screen_height, c.trace_api), (320, 272, false));
    assert!(c.registry_seed.is_empty() && c.gps.outputs.is_empty());
    // A seed without a value name (or with null) sets the key's default value.
    let c = parse_config(br#"{"registrySeed":[{"key":"HKEY_CURRENT_USER\\X","value":null,"type":"REG_SZ","data":"d"}]}"#)
        .unwrap();
    assert_eq!(c.registry_seed[0].value, "");
    assert_eq!(c.registry_seed[0].data, RegSeedData::Sz("d".into()));
    // Unknown fields (future protocol additions) are ignored.
    assert!(parse_config(br#"{"somethingNew":1}"#).is_ok());
}

#[test]
fn config_rejects_bad_seeds() {
    assert!(parse_config(br#"{"registrySeed":[{"key":"","value":"v","type":"REG_SZ","data":"x"}]}"#).is_err());
    assert!(parse_config(br#"{"registrySeed":[{"value":"v","type":"REG_SZ","data":"x"}]}"#).is_err());
    assert!(parse_config(br#"{"registrySeed":[{"key":"K","value":"v","data":"x"}]}"#).is_err(), "type is required");
    // Lower-case type names are not part of the protocol.
    assert!(parse_config(br#"{"registrySeed":[{"key":"K","value":"v","type":"reg_sz","data":"x"}]}"#).is_err());
    assert!(parse_config(br#"{"screenWidth":4097}"#).is_err());
    assert!(parse_config(br#"{"screenWidth":480.5}"#).is_err());
    assert!(parse_config("\u{FEFF}{}".as_bytes()).is_err(), "a BOM is not JSON");
    assert!(parse_config(b"\xff\xfe").is_err());
    // REG_DWORD edge values.
    let dw = |d: &str| {
        let j = format!(r#"{{"registrySeed":[{{"key":"K","value":"v","type":"REG_DWORD","data":{d}}}]}}"#);
        parse_config(j.as_bytes()).map(|c| c.registry_seed[0].data.clone())
    };
    assert_eq!(dw("-2147483648").unwrap(), RegSeedData::Dword(0x8000_0000));
    assert!(dw("-2147483649").is_err());
    assert_eq!(dw("1e3").unwrap(), RegSeedData::Dword(1000));
    assert_eq!(dw("\"0XFFFFFFFF\"").unwrap(), RegSeedData::Dword(u32::MAX));
    assert!(dw("\"0x100000000\"").is_err());
    assert!(dw("true").is_err());
    assert!(dw("null").is_err());
}

/// JSON.stringify(NaN) and serde_json's NaN both give `null`; a host listing with an unknown time must not make the
/// whole directory look missing.
#[test]
fn host_list_tolerates_nulls_and_bad_entries() {
    let j = br#"[{"name":"Map","isDir":true,"size":null,"attributes":null,"ctime":null,"mtime":null,"atime":null},
                {"name":"a.dat","size":12},{"name":5},{"size":3},"junk",
                {"name":"x/y"},{"name":"..\\up"},{"name":"nul\u0000"},{"name":".."}]"#;
    let v = parse_host_list(j).unwrap();
    let names: Vec<&str> = v.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["Map", "a.dat"]);
    assert!(v[0].stat.is_dir);
    assert_eq!((v[0].stat.size, v[0].stat.mtime_ms), (0, 0.0));
    assert_eq!(v[1].stat.size, 12);
    assert!(parse_host_list(b"").is_none());
    assert!(parse_host_list(b"null").is_none());
    assert_eq!(parse_host_list(b"[]").unwrap(), vec![]);
    // A NaN time written by host_list_json reads back as 0.
    let e = HostDirEntry { name: "t".into(), stat: HostStat { mtime_ms: f64::NAN, ..Default::default() } };
    assert_eq!(parse_host_list(host_list_json(&[e]).as_bytes()).unwrap()[0].stat.mtime_ms, 0.0);
}

/// A host returning an absurd needed length must not make the emulator allocate gigabytes (abort on OOM).
#[test]
fn needed_length_rejects_absurd_claims() {
    let mut calls = 0;
    assert!(call_needed(16, |_| {
        calls += 1;
        i32::MAX as i64
    })
    .is_none());
    assert_eq!(calls, 1, "gives up without allocating");
    assert!(call_needed(16, |_| MAX_NEEDED_BYTES as i64 + 1).is_none());
    // Exactly the capacity fits; zero is an empty answer.
    assert_eq!(call_needed(4, |b| write_needed(b"abcd", b) as i64).unwrap(), b"abcd");
    assert_eq!(call_needed(4, |_| 0).unwrap(), Vec::<u8>::new());
    // Shrinking answers are fine on the retry.
    let mut n = 0;
    let r = call_needed(2, |b| {
        n += 1;
        if n == 1 { 10 } else { write_needed(b"xyz", b) as i64 }
    });
    assert_eq!(r.unwrap(), b"xyz");
}

/// The glyph header must agree with the bytes actually returned.
#[test]
fn glyph_header_lies() {
    let g = Glyph { width: 4, height: 4, alpha: vec![1; 16], left: 0, top: 0, advance: 4 };
    let mut b = encode_glyph(&g);
    // Header claims a 1000x1000 bitmap, but only 16 alpha bytes follow.
    b[0..4].copy_from_slice(&1000i32.to_le_bytes());
    b[4..8].copy_from_slice(&1000i32.to_le_bytes());
    assert!(decode_glyph(&b).is_none());
    // Width * height overflowing i32 math.
    b[0..4].copy_from_slice(&i32::MAX.to_le_bytes());
    b[4..8].copy_from_slice(&i32::MAX.to_le_bytes());
    assert!(decode_glyph(&b).is_none());
    // A zero-width glyph with a height is an empty bitmap, not an error.
    b[0..4].copy_from_slice(&0i32.to_le_bytes());
    b[4..8].copy_from_slice(&9i32.to_le_bytes());
    assert_eq!(decode_glyph(&b).unwrap().alpha.len(), 0);
}

/// The field order of WcePlatform must match wince.h (examples/c/smoke.c checks the same offsets from C).
#[test]
fn platform_field_offsets() {
    use crate::WcePlatform;
    use std::mem::offset_of;
    let w = std::mem::size_of::<usize>();
    assert_eq!(offset_of!(WcePlatform, user), 0);
    assert_eq!(offset_of!(WcePlatform, log), w);
    assert_eq!(offset_of!(WcePlatform, fs_stat), 5 * w);
    assert_eq!(offset_of!(WcePlatform, fs_set_times), 18 * w);
    assert_eq!(offset_of!(WcePlatform, storage_get), 19 * w);
    assert_eq!(offset_of!(WcePlatform, present), 21 * w);
    assert_eq!(offset_of!(WcePlatform, font_glyph), 26 * w);
    assert_eq!(offset_of!(WcePlatform, emit), 27 * w);
    assert_eq!(offset_of!(WcePlatform, wave_open), 28 * w);
    assert_eq!(offset_of!(WcePlatform, wave_close), 31 * w);
}

/// Stat values a JS host can produce: sizes as doubles beyond 2^53, fractional, negative zero, infinities.
#[test]
fn stat_edge_values() {
    let mut b = [0u8; STAT_BYTES];
    b[0..4].copy_from_slice(&0x8000_0000u32.to_le_bytes());
    b[8..16].copy_from_slice(&1.2e9f64.to_le_bytes());
    b[16..24].copy_from_slice(&f64::INFINITY.to_le_bytes());
    b[24..32].copy_from_slice(&(-0.0f64).to_le_bytes());
    b[32..40].copy_from_slice(&(-1.0e12f64).to_le_bytes());
    let s = unpack_stat(&b);
    assert!(s.is_dir, "any non-zero is_dir is a directory");
    assert_eq!(s.size, 1_200_000_000, "1.2 GB map files survive the f64 round trip");
    assert_eq!(s.ctime_ms, 0.0);
    assert_eq!(s.atime_ms, -1.0e12, "pre-1970 times are valid");
    assert_eq!(f64_to_u64(2.9), 2);
    assert_eq!(f64_to_u64(-0.0), 0);
}
