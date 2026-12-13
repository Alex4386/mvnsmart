//! Drives the C API and the CPlatform adapter through `extern "C"` callbacks over an in-memory host.

use std::collections::BTreeMap;
use std::ffi::{CString, c_char, c_void};
use std::ptr::{null, null_mut};
use wince_ffi::capi::*;
use wince_ffi::codec;
use wince_ffi::{CPlatform, WcePlatform};
use wince_hle::platform::*;

/// (width, height, rgba bytes, dirty rect)
type Present = (u32, u32, usize, (i32, i32, i32, i32));

#[derive(Default)]
struct Host {
    files: BTreeMap<(u32, String), Vec<u8>>,
    dirs: Vec<(u32, String)>,
    fds: BTreeMap<i32, (u32, String)>,
    next_fd: i32,
    storage: BTreeMap<String, Vec<u8>>,
    logs: Vec<(i32, String, String)>,
    events: Vec<String>,
    presents: Vec<Present>,
    glyph_calls: u32,
}

unsafe fn host<'a>(u: *mut c_void) -> &'a mut Host {
    unsafe { &mut *(u as *mut Host) }
}
unsafe fn st(p: *const c_char, l: usize) -> String {
    String::from_utf8(unsafe { std::slice::from_raw_parts(p as *const u8, l) }.to_vec()).unwrap()
}
unsafe fn out<'a>(p: *mut u8, cap: usize) -> &'a mut [u8] {
    if cap == 0 { &mut [] } else { unsafe { std::slice::from_raw_parts_mut(p, cap) } }
}

unsafe extern "C" fn t_log(u: *mut c_void, l: i32, sp: *const c_char, sl: usize, mp: *const c_char, ml: usize) {
    unsafe { host(u).logs.push((l, st(sp, sl), st(mp, ml))) }
}
unsafe extern "C" fn t_now(_: *mut c_void) -> f64 {
    1000.0
}
unsafe extern "C" fn t_tz(_: *mut c_void) -> i32 {
    540
}
unsafe extern "C" fn t_stat(u: *mut c_void, m: u32, p: *const c_char, l: usize, o: *mut u8) -> i32 {
    let h = unsafe { host(u) };
    let rel = unsafe { st(p, l) };
    let s = if let Some(d) = h.files.get(&(m, rel.clone())) {
        HostStat { size: d.len() as u64, mtime_ms: 77.0, ..Default::default() }
    } else if rel.is_empty() || h.dirs.contains(&(m, rel)) {
        HostStat { is_dir: true, ..Default::default() }
    } else {
        return 0;
    };
    assert_eq!(o as usize % 8, 0, "stat buffer must be 8-aligned");
    let dst = unsafe { out(o, 40) };
    dst.copy_from_slice(&codec::pack_stat(&s));
    1
}
unsafe extern "C" fn t_list(u: *mut c_void, m: u32, p: *const c_char, l: usize, o: *mut u8, cap: usize) -> i32 {
    let h = unsafe { host(u) };
    let rel = unsafe { st(p, l) };
    if !rel.is_empty() && !h.dirs.contains(&(m, rel.clone())) {
        return -1;
    }
    let prefix = if rel.is_empty() { String::new() } else { format!("{rel}/") };
    let entries: Vec<HostDirEntry> = h
        .files
        .iter()
        .filter(|((mm, f), _)| *mm == m && f.starts_with(&prefix) && !f[prefix.len()..].contains('/'))
        .map(|((_, f), d)| HostDirEntry { name: f[prefix.len()..].to_string(), stat: HostStat { size: d.len() as u64, ..Default::default() } })
        .collect();
    codec::write_needed(codec::host_list_json(&entries).as_bytes(), unsafe { out(o, cap) })
}
unsafe extern "C" fn t_open(u: *mut c_void, m: u32, p: *const c_char, l: usize, flags: u32) -> i32 {
    let h = unsafe { host(u) };
    let k = (m, unsafe { st(p, l) });
    match h.files.get_mut(&k) {
        Some(d) if flags & 4 != 0 => d.clear(),
        Some(_) => {}
        None if flags & 2 != 0 => {
            h.files.insert(k.clone(), Vec::new());
        }
        None => return -1,
    }
    h.next_fd += 1;
    h.fds.insert(h.next_fd, k);
    h.next_fd
}
unsafe extern "C" fn t_read(u: *mut c_void, fd: i32, pos: f64, b: *mut u8, len: usize) -> i32 {
    let h = unsafe { host(u) };
    let Some(k) = h.fds.get(&fd) else { return -1 };
    let d = &h.files[k];
    let pos = pos as usize;
    if pos >= d.len() {
        return 0;
    }
    let n = len.min(d.len() - pos);
    let dst = unsafe { out(b, len) };
    dst[..n].copy_from_slice(&d[pos..pos + n]);
    n as i32
}
unsafe extern "C" fn t_write(u: *mut c_void, fd: i32, pos: f64, b: *const u8, len: usize) -> i32 {
    let h = unsafe { host(u) };
    let Some(k) = h.fds.get(&fd).cloned() else { return -1 };
    let d = h.files.get_mut(&k).unwrap();
    let end = pos as usize + len;
    if d.len() < end {
        d.resize(end, 0);
    }
    d[pos as usize..end].copy_from_slice(unsafe { std::slice::from_raw_parts(b, len) });
    len as i32
}
unsafe extern "C" fn t_size(u: *mut c_void, fd: i32) -> f64 {
    let h = unsafe { host(u) };
    h.fds.get(&fd).map_or(0.0, |k| h.files[k].len() as f64)
}
unsafe extern "C" fn t_close(u: *mut c_void, fd: i32) {
    unsafe { host(u) }.fds.remove(&fd);
}
unsafe extern "C" fn t_sget(u: *mut c_void, k: *const c_char, kl: usize, o: *mut u8, cap: usize) -> i32 {
    let h = unsafe { host(u) };
    match h.storage.get(&unsafe { st(k, kl) }) {
        Some(v) => codec::write_needed(v, unsafe { out(o, cap) }),
        None => -1,
    }
}
unsafe extern "C" fn t_sset(u: *mut c_void, k: *const c_char, kl: usize, d: *const u8, l: usize) {
    let v = unsafe { std::slice::from_raw_parts(d, l) }.to_vec();
    unsafe { host(u).storage.insert(st(k, kl), v) };
}
unsafe extern "C" fn t_present(u: *mut c_void, w: u32, h: u32, _p: *const u8, l: usize, a: i32, b: i32, c: i32, d: i32) {
    unsafe { host(u) }.presents.push((w, h, l, (a, b, c, d)));
}
unsafe extern "C" fn t_metrics(_: *mut c_void, _f: *const c_char, _fl: usize, h: i32, _w: i32, _i: i32, o: *mut i32) {
    let o = unsafe { std::slice::from_raw_parts_mut(o, 5) };
    o.copy_from_slice(&[h - 3, 3, 1, h / 2, h]);
}
/// A full `h x h` box: needs more than the adapter's first guess for large fonts, exercising the retry.
unsafe extern "C" fn t_glyph(u: *mut c_void, _f: *const c_char, _fl: usize, h: i32, _w: i32, _i: i32, ch: u32, o: *mut u8, cap: usize) -> i32 {
    unsafe { host(u) }.glyph_calls += 1;
    if ch == 0x1F600 {
        return -1;
    }
    let side = (h * 3) as u32;
    let g = Glyph { width: side, height: side, alpha: vec![200; (side * side) as usize], left: 1, top: 2, advance: side as i32 };
    codec::write_needed(&codec::encode_glyph(&g), unsafe { out(o, cap) })
}
unsafe extern "C" fn t_emit(u: *mut c_void, p: *const c_char, l: usize) {
    unsafe { host(u).events.push(st(p, l)) };
}

fn table(h: &mut Host) -> WcePlatform {
    WcePlatform {
        user: h as *mut Host as *mut c_void,
        log: Some(t_log),
        now_ms: Some(t_now),
        wall_ms: Some(t_now),
        tz_offset_min: Some(t_tz),
        fs_stat: Some(t_stat),
        fs_list: Some(t_list),
        fs_open: Some(t_open),
        fs_read: Some(t_read),
        fs_write: Some(t_write),
        fs_size: Some(t_size),
        fs_truncate: None,
        fs_flush: None,
        fs_close: Some(t_close),
        fs_mkdir: None,
        fs_remove: None,
        fs_rmdir: None,
        fs_rename: None,
        fs_set_times: None,
        storage_get: Some(t_sget),
        storage_set: Some(t_sset),
        present: Some(t_present),
        audio_play: None,
        audio_stop: None,
        audio_volume: None,
        font_metrics: Some(t_metrics),
        font_glyph: Some(t_glyph),
        emit: Some(t_emit),
        wave_open: None,
        wave_write: None,
        wave_reset: None,
        wave_close: None,
    }
}

fn sample_host() -> Box<Host> {
    let mut h = Box::new(Host::default());
    h.dirs.push((0, "Bin".into()));
    h.files.insert((0, "Bin/a.txt".into()), b"hello world".to_vec());
    // Enough entries that the JSON exceeds the adapter's first 4 KiB buffer.
    for i in 0..200 {
        h.files.insert((0, format!("Bin/file_with_a_long_name_{i:04}.dat")), vec![0; i]);
    }
    h
}

#[test]
fn cplatform_files() {
    let mut h = sample_host();
    let mut p = CPlatform::new(table(&mut h));
    assert_eq!(p.tz_offset_min(), 540);
    assert_eq!(p.now_ms(), 1000.0);
    let s = p.fs_stat(0, "Bin/a.txt").unwrap();
    assert_eq!((s.is_dir, s.size, s.mtime_ms), (false, 11, 77.0));
    assert!(p.fs_stat(0, "Bin").unwrap().is_dir);
    assert!(p.fs_stat(0, "nope").is_none());
    let l = p.fs_list(0, "Bin").unwrap();
    assert_eq!(l.len(), 201);
    assert!(l.iter().any(|e| e.name == "a.txt" && e.stat.size == 11));
    assert!(p.fs_list(0, "missing").is_none());

    let fd = p.fs_open(0, "Bin/a.txt", OpenMode { write: true, create: false, truncate: false }).unwrap();
    let mut buf = [0u8; 32];
    assert_eq!(p.fs_read(fd, 6, &mut buf), 5);
    assert_eq!(&buf[..5], b"world");
    assert_eq!(p.fs_write(fd, 11, b"!!"), 2);
    assert_eq!(p.fs_size(fd), 13);
    // NULL callbacks degrade instead of crashing.
    assert!(!p.fs_truncate(fd, 0));
    p.fs_flush(fd);
    assert!(!p.fs_mkdir(0, "x"));
    assert!(!p.fs_rename(0, "a", "b"));
    p.fs_close(fd);
    assert_eq!(p.fs_read(fd, 0, &mut buf), 0);
    assert!(p.fs_open(0, "new.txt", OpenMode { write: true, create: false, truncate: false }).is_none());
    assert!(p.fs_open(0, "new.txt", OpenMode { write: true, create: true, truncate: true }).is_some());
    assert_eq!(h.files[&(0, "Bin/a.txt".to_string())], b"hello world!!");
}

#[test]
fn cplatform_storage_fonts_events() {
    let mut h = sample_host();
    let mut p = CPlatform::new(table(&mut h));
    assert!(p.storage_get("reg").is_none());
    let big = vec![7u8; 10_000];
    p.storage_set("reg", &big);
    assert_eq!(p.storage_get("reg").unwrap(), big);
    p.storage_set("empty", &[]);
    assert_eq!(p.storage_get("empty").unwrap(), Vec::<u8>::new());

    let f = FontSpec { face: "굴림".into(), height: 16, weight: 700, italic: false };
    let m = p.font_metrics(&f);
    assert_eq!((m.ascent, m.descent, m.internal_leading, m.avg_char_width, m.max_char_width), (13, 3, 1, 8, 16));
    let g = p.font_glyph(&f, '가').unwrap();
    assert_eq!((g.width, g.height, g.left, g.top, g.advance, g.alpha.len()), (48, 48, 1, 2, 48, 48 * 48));
    assert!(p.font_glyph(&f, '\u{1F600}').is_none());

    p.present(2, 1, &[0; 8], (0, 0, 2, 1));
    p.emit(HostEvent::State { state: ProcessState::Running, detail: "go".into() });
    p.log(LogLevel::Warn, "test", "hi");
    p.audio_play(1, &[1, 2], true); // NULL callback: ignored
    assert_eq!(h.glyph_calls, 3, "one retry for the oversized glyph, one call for the missing one");
    assert_eq!(h.presents, vec![(2, 1, 8, (0, 0, 2, 1))]);
    assert_eq!(h.events, vec![r#"{"detail":"go","state":"running","type":"state"}"#.to_string()]);
    assert_eq!(h.logs, vec![(2, "test".into(), "hi".into())]);
}

#[test]
fn capi_new_and_free() {
    let mut h = sample_host();
    let t = table(&mut h);
    unsafe {
        assert!(wce_emu_new(null(), null()).is_null());
        let cfg = CString::new(r#"{"screenWidth":480,"screenHeight":272,"registrySeed":[],"gpsPorts":[],"traceApi":false}"#).unwrap();
        let e = wce_emu_new(&t, cfg.as_ptr());
        assert!(!e.is_null());
        wce_emu_free(e);
        let e = wce_emu_new(&t, null());
        assert!(!e.is_null());
        wce_emu_free(e);
        let bad = CString::new("{not json").unwrap();
        assert!(wce_emu_new(&t, bad.as_ptr()).is_null());
        // NULL handles are tolerated everywhere.
        wce_emu_free(null_mut());
        assert_eq!(wce_emu_step(null_mut(), 10.0), -1);
        assert_eq!(wce_emu_list(null_mut(), null(), null_mut(), 0), -1);
        assert_eq!(wce_emu_run(null_mut(), null(), null()), 0);
        assert_eq!(wce_emu_next_wake(null_mut()), f64::INFINITY);
        wce_emu_pointer(null_mut(), 0, 1, 2);
        wce_emu_key(null_mut(), 1, 0x41, 0);
        wce_emu_push_gps(null_mut(), null(), 0);
        wce_emu_stop(null_mut());
    }
    assert_eq!(h.logs.len(), 1);
    assert_eq!(h.logs[0].0, 3);
    assert!(h.logs[0].2.starts_with("config:"));
}

/// End to end through the C API. Ignored until the HLE modules (fs, loader, kernel, gwes) are merged: in the module
/// worktree they are still `todo!()`. Run with `cargo test -p wince-ffi -- --ignored` after integration.
#[test]
#[ignore = "needs the merged HLE modules (fs/loader/kernel are todo!() in the ffi worktree)"]
fn capi_end_to_end() {
    let mut h = sample_host();
    let t = table(&mut h);
    unsafe {
        let e = wce_emu_new(&t, null());
        assert!(!e.is_null());
        let sc = CString::new("\\Storage Card").unwrap();
        assert_eq!(wce_emu_mount(e, sc.as_ptr(), 0), 1);
        let p = CString::new("\\Storage Card\\Bin").unwrap();
        let need = wce_emu_list(e, p.as_ptr(), null_mut(), 0);
        assert!(need > 0);
        let mut buf = vec![0u8; need as usize + 1];
        assert_eq!(wce_emu_list(e, p.as_ptr(), buf.as_mut_ptr() as *mut c_char, buf.len()), need);
        let v: serde_json::Value = serde_json::from_slice(&buf[..need as usize]).unwrap();
        assert!(v.as_array().unwrap().iter().any(|x| x["name"] == "a.txt" && x["size"] == 11.0));
        let missing = CString::new("\\Storage Card\\nope").unwrap();
        assert_eq!(wce_emu_list(e, missing.as_ptr(), null_mut(), 0), -1);
        let exe = CString::new("\\Storage Card\\Bin\\a.txt").unwrap();
        assert_eq!(wce_emu_run(e, exe.as_ptr(), null()), 0, "not a PE image");
        assert_eq!(wce_emu_step(e, 5.0), 2);
        assert_eq!(wce_emu_unmount(e, sc.as_ptr()), 1);
        wce_emu_free(e);
    }
}
