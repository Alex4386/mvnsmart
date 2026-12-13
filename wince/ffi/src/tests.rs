//! Unit tests of the adapters: config JSON, stat packing, glyph/metrics decoding, list JSON, events and the
//! needed-length protocol. These do not touch the HLE modules.

use crate::codec::*;
use crate::config::parse_config;
use crate::constants::*;
use crate::ops;
use wince_hle::emu::RegSeedData;
use wince_hle::platform::*;
use wince_hle::{DirEntry, InputEvent, PointerAction};

#[test]
fn config_defaults_and_empty() {
    let c = parse_config(b"").unwrap();
    assert_eq!((c.screen_width, c.screen_height, c.trace_api), (320, 240, false));
    let c = parse_config(b"{}").unwrap();
    assert!(c.registry_seed.is_empty() && c.gps.outputs.is_empty() && !c.gps.api);
}

#[test]
fn config_full() {
    let j = br#"{"screenWidth":800,"screenHeight":480,"traceApi":true,"gpsPorts":["COM2:"],
      "registrySeed":[
        {"key":"HKEY_LOCAL_MACHINE\\SOFTWARE\\X","value":"S","type":"REG_SZ","data":"hello"},
        {"key":"HKEY_LOCAL_MACHINE\\SOFTWARE\\X","value":"D","type":"REG_DWORD","data":4294967295},
        {"key":"HKEY_LOCAL_MACHINE\\SOFTWARE\\X","value":"N","type":"REG_DWORD","data":-1},
        {"key":"HKEY_LOCAL_MACHINE\\SOFTWARE\\X","value":"H","type":"REG_DWORD","data":"0x10"},
        {"key":"HKEY_LOCAL_MACHINE\\SOFTWARE\\X","value":"B","type":"REG_BINARY","data":"0a 1B,ff"},
        {"key":"HKEY_LOCAL_MACHINE\\SOFTWARE\\X","value":"M","type":"REG_MULTI_SZ","data":["a","b"]}
      ]}"#;
    let c = parse_config(j).unwrap();
    assert_eq!((c.screen_width, c.screen_height, c.trace_api), (800, 480, true));
    assert_eq!(c.gps.outputs.iter().map(|o| o.device.as_str()).collect::<Vec<_>>(), ["COM2:"]);
    let d: Vec<RegSeedData> = c.registry_seed.iter().map(|s| s.data.clone()).collect();
    assert_eq!(
        d,
        vec![
            RegSeedData::Sz("hello".into()),
            RegSeedData::Dword(0xFFFF_FFFF),
            RegSeedData::Dword(0xFFFF_FFFF),
            RegSeedData::Dword(0x10),
            RegSeedData::Binary(vec![0x0a, 0x1b, 0xff]),
            RegSeedData::MultiSz(vec!["a".into(), "b".into()]),
        ]
    );
    assert_eq!(c.registry_seed[0].key, "HKEY_LOCAL_MACHINE\\SOFTWARE\\X");
    assert_eq!(c.registry_seed[0].value, "S");
}

#[test]
fn config_errors() {
    assert!(parse_config(b"{").is_err());
    assert!(parse_config(b"[]").is_err());
    assert!(parse_config(br#"{"screenWidth":0}"#).is_err());
    assert!(parse_config(br#"{"screenWidth":-5}"#).is_err());
    let bad = |ty: &str, data: &str| {
        let j = format!(r#"{{"registrySeed":[{{"key":"K","value":"v","type":"{ty}","data":{data}}}]}}"#);
        parse_config(j.as_bytes()).is_err()
    };
    assert!(bad("REG_DWORD", "4294967296"));
    assert!(bad("REG_DWORD", "1.5"));
    assert!(bad("REG_DWORD", "\"zz\""));
    assert!(bad("REG_BINARY", "\"abc\""));
    assert!(bad("REG_BINARY", "\"gg\""));
    assert!(bad("REG_MULTI_SZ", "[1]"));
    assert!(bad("REG_QWORD", "1"));
    assert!(bad("REG_SZ", "[]"));
}

#[test]
fn stat_roundtrip() {
    let s = HostStat { is_dir: false, size: 1_234_567_890_123, attributes: 0x21, ctime_ms: 1.5, mtime_ms: 2.5, atime_ms: 3.5 };
    let b = pack_stat(&s);
    assert_eq!(b.len(), 40);
    assert_eq!(&b[0..4], &[0, 0, 0, 0]);
    assert_eq!(&b[4..8], &[0x21, 0, 0, 0]);
    assert_eq!(f64::from_le_bytes(b[8..16].try_into().unwrap()), 1_234_567_890_123.0);
    assert_eq!(unpack_stat(&b), s);
    let d = HostStat { is_dir: true, ..Default::default() };
    assert_eq!(unpack_stat(&pack_stat(&d)), d);
}

#[test]
fn stat_sanitizes() {
    let mut b = [0u8; STAT_BYTES];
    b[0] = 7;
    b[8..16].copy_from_slice(&(-5.0f64).to_le_bytes());
    b[16..24].copy_from_slice(&f64::NAN.to_le_bytes());
    let s = unpack_stat(&b);
    assert!(s.is_dir);
    assert_eq!(s.size, 0);
    assert_eq!(s.ctime_ms, 0.0);
    assert_eq!(f64_to_u64(f64::INFINITY), u64::MAX);
}

#[test]
fn glyph_header() {
    let g = Glyph { width: 3, height: 2, alpha: vec![1, 2, 3, 4, 5, 6], left: -1, top: 4, advance: 5 };
    let b = encode_glyph(&g);
    assert_eq!(b.len(), 26);
    assert_eq!(glyph_needed(3, 2), Some(26));
    assert_eq!(&b[8..12], &(-1i32).to_le_bytes());
    assert_eq!(decode_glyph(&b), Some(g));
    // Truncated alpha, short header, negative size.
    assert_eq!(decode_glyph(&b[..25]), None);
    assert_eq!(decode_glyph(&b[..10]), None);
    let mut neg = b.clone();
    neg[0..4].copy_from_slice(&(-3i32).to_le_bytes());
    assert_eq!(decode_glyph(&neg), None);
    // Trailing bytes are ignored.
    let mut long = b.clone();
    long.extend_from_slice(&[9, 9]);
    assert_eq!(decode_glyph(&long).unwrap().alpha.len(), 6);
    // Empty glyph (space).
    let sp = Glyph { width: 0, height: 0, alpha: vec![], left: 0, top: 0, advance: 4 };
    assert_eq!(decode_glyph(&encode_glyph(&sp)), Some(sp));
}

#[test]
fn metrics_words() {
    let m = FontMetrics { ascent: 13, descent: 3, internal_leading: 2, avg_char_width: 7, max_char_width: 16 };
    assert_eq!(decode_metrics(&encode_metrics(&m)), m);
}

#[test]
fn host_list_parse() {
    let j = br#"[{"name":"Bin","isDir":true,"size":0,"attributes":16,"ctime":1,"mtime":2,"atime":3},
                {"name":"a.txt","isDir":false,"size":5},{"name":"."},{"name":""}]"#;
    let v = parse_host_list(j).unwrap();
    assert_eq!(v.len(), 2);
    assert_eq!(v[0].name, "Bin");
    assert!(v[0].stat.is_dir);
    assert_eq!((v[0].stat.attributes, v[0].stat.mtime_ms), (16, 2.0));
    assert_eq!(v[1].stat.size, 5);
    assert_eq!(parse_host_list(host_list_json(&v).as_bytes()).unwrap(), v);
    assert!(parse_host_list(b"{}").is_none());
    // An entry without a name is skipped; the rest of the listing survives.
    assert_eq!(parse_host_list(b"[{\"isDir\":true},{\"name\":\"x\"}]").unwrap().len(), 1);
}

#[test]
fn guest_list() {
    let v = vec![DirEntry { name: "지도.dat".into(), is_dir: false, size: 1 << 33, mtime_ms: 5.0 }];
    let j: serde_json::Value = serde_json::from_str(&guest_list_json(&v)).unwrap();
    assert_eq!(j, serde_json::json!([{ "name": "지도.dat", "isDir": false, "size": 8589934592.0, "mtime": 5.0 }]));
}

#[test]
fn events() {
    let st = HostEvent::State { state: ProcessState::Crashed, detail: "x".into() };
    let j: serde_json::Value = serde_json::from_str(&event_json(&st)).unwrap();
    assert_eq!(j, serde_json::json!({"type":"state","state":"crashed","detail":"x"}));
    let cr = HostEvent::Crash { reason: "AV".into(), pc: 0x10000, regs: [7; 17], backtrace: vec!["a".into()] };
    let j: serde_json::Value = serde_json::from_str(&event_json(&cr)).unwrap();
    assert_eq!(j["regs"].as_array().unwrap().len(), 17);
    assert_eq!(j["pc"], 0x10000);
    let s = HostEvent::Stats { mips: f64::NAN, frames: 3, api_calls: 9 };
    let j: serde_json::Value = serde_json::from_str(&event_json(&s)).unwrap();
    assert_eq!(j, serde_json::json!({"type":"stats","mips":0.0,"frames":3,"apiCalls":9}));
}

#[test]
fn needed_length_retry() {
    let data = vec![42u8; 100];
    let mut calls = 0;
    let r = call_needed(16, |buf| {
        calls += 1;
        write_needed(&data, buf) as i64
    });
    assert_eq!(r.unwrap(), data);
    assert_eq!(calls, 2);
    // Fits first time.
    let mut calls = 0;
    let r = call_needed(200, |buf| {
        calls += 1;
        write_needed(b"abc", buf) as i64
    });
    assert_eq!((r.unwrap(), calls), (b"abc".to_vec(), 1));
    // Missing.
    assert!(call_needed(8, |_| -1).is_none());
    // An answer that keeps growing gives up instead of looping forever.
    let mut n = 10;
    assert!(call_needed(1, |_| {
        n *= 2;
        n
    })
    .is_none());
}

#[test]
fn write_needed_nul() {
    let mut out = [0xAAu8; 5];
    assert_eq!(write_needed(b"abcd", &mut out), 4);
    assert_eq!(out, *b"abcd\0");
    let mut out = [0xAAu8; 4];
    assert_eq!(write_needed(b"abcd", &mut out), 4);
    assert_eq!(out, *b"abcd");
    let mut out = [0xAAu8; 3];
    assert_eq!(write_needed(b"abcd", &mut out), 4);
    assert_eq!(out, [0xAA; 3]);
    assert_eq!(write_needed(b"", &mut []), 0);
}

#[test]
fn platform_table_layout() {
    // wince.h: `void *user` plus 27 function pointers.
    assert_eq!(std::mem::size_of::<crate::WcePlatform>(), 32 * std::mem::size_of::<usize>());
    assert_eq!(std::mem::align_of::<crate::WcePlatform>(), std::mem::align_of::<usize>());
}

#[test]
fn input_decoding() {
    assert_eq!(ops::pointer_event(POINTER_DOWN, 1, 2), Some(InputEvent::Pointer { action: PointerAction::Down, x: 1, y: 2 }));
    assert_eq!(ops::pointer_event(POINTER_UP, 1, 2), Some(InputEvent::Pointer { action: PointerAction::Up, x: 1, y: 2 }));
    assert_eq!(ops::pointer_event(9, 1, 2), None);
    assert_eq!(ops::key_event(1, 0x41, 'a' as u32), Some(InputEvent::Key { down: true, vk: 0x41, ch: Some('a') }));
    assert_eq!(ops::key_event(0, 0x41, 0), Some(InputEvent::Key { down: false, vk: 0x41, ch: None }));
    assert_eq!(ops::key_event(1, 0x41, 0xD800), Some(InputEvent::Key { down: true, vk: 0x41, ch: None }));
    assert_eq!(ops::key_event(1, 0x1000, 0), None);
    assert_eq!(ops::clamp_budget(f64::NAN), 0.0);
    assert_eq!(ops::clamp_budget(-1.0), 0.0);
    assert_eq!(ops::clamp_budget(1e12), MAX_STEP_BUDGET_MS);
}
