//! Adversarial C API tests (auditor): callbacks that call back into the API for the emulator that is running them,
//! and a host whose read/write/open callbacks misbehave.

use std::ffi::{CString, c_char, c_void};
use std::ptr::null_mut;
use wince_ffi::capi::*;
use wince_ffi::{CPlatform, WcePlatform};
use wince_hle::platform::{OpenMode, Platform};

#[derive(Default)]
struct Host {
    emu: usize,
    other: usize,
    inner_step: Vec<i32>,
    inner_list: Vec<i32>,
    inner_mount: Vec<i32>,
    inner_other_step: Vec<i32>,
    free_inside: bool,
    logs: u32,
}

unsafe extern "C" fn r_log(u: *mut c_void, _l: i32, _sp: *const c_char, _sl: usize, _mp: *const c_char, _ml: usize) {
    let h = unsafe { &mut *(u as *mut Host) };
    h.logs += 1;
    let e = h.emu as *mut WceEmu;
    if e.is_null() {
        return;
    }
    let p = CString::new("\\x").unwrap();
    unsafe {
        // Every one of these targets the emulator whose call is running this callback.
        h.inner_step.push(wce_emu_step(e, 1.0));
        h.inner_list.push(wce_emu_list(e, p.as_ptr(), null_mut(), 0));
        h.inner_mount.push(wce_emu_mount(e, p.as_ptr(), 0));
        wce_emu_pointer(e, 0, 1, 1);
        wce_emu_key(e, 1, 0x41, 0);
        wce_emu_push_gps(e, b"$GP".as_ptr(), 3);
        wce_emu_stop(e);
        assert_eq!(wce_emu_next_wake(e), f64::INFINITY);
        // A different emulator stays usable from inside the callback.
        let o = h.other as *mut WceEmu;
        if !o.is_null() {
            let bad = CString::new(vec![b'\\', 0xC3]).unwrap();
            h.inner_other_step.push(wce_emu_mount(o, bad.as_ptr(), 0));
        }
        if h.free_inside {
            wce_emu_free(e);
            wce_emu_free(e); // a second free while busy is still deferred, not a double free
        }
    }
}

fn table(h: &mut Host) -> WcePlatform {
    let mut t: WcePlatform = unsafe { std::mem::zeroed() };
    t.user = h as *mut Host as *mut c_void;
    t.log = Some(r_log);
    t
}

/// Invalid UTF-8 in a path makes the emulator log, which runs the callback inside wce_emu_mount.
#[test]
fn reentrant_calls_on_the_running_emulator_fail_cleanly() {
    let mut h = Box::new(Host::default());
    let t = table(&mut h);
    let bad = CString::new(vec![b'\\', 0xFF, b'x']).unwrap();
    unsafe {
        let e = wce_emu_new(&t, std::ptr::null());
        let o = wce_emu_new(&t, std::ptr::null());
        assert!(!e.is_null() && !o.is_null());
        h.other = o as usize;
        h.emu = e as usize;
        assert_eq!(wce_emu_mount(e, bad.as_ptr(), 0), 0);
        // The re-entrant calls were refused instead of aliasing the running emulator (or hitting the HLE).
        // The call on the other emulator ran: it logged, which re-entered this callback once more (where `e` and
        // now `o` were both busy), and then failed on its own bad path.
        assert_eq!(h.inner_step, vec![-1, -1]);
        assert_eq!(h.inner_list, vec![-1, -1]);
        assert_eq!(h.inner_mount, vec![0, 0]);
        assert_eq!(h.inner_other_step, vec![0, 0]);
        assert_eq!(h.logs, 2);
        // After the outer call returns, the emulator is usable again.
        h.emu = 0;
        assert_eq!(wce_emu_unmount(e, bad.as_ptr()), 0);
        assert_eq!(h.logs, 3);

        // wce_emu_free from inside a callback is deferred until the outer call returns (no use-after-free).
        h.other = 0;
        h.free_inside = true;
        h.emu = e as usize;
        assert_eq!(wce_emu_unmount(e, bad.as_ptr()), 0);
        assert_eq!(h.inner_step.len(), 3);
        // `e` is gone now; `o` is still valid.
        h.emu = 0;
        wce_emu_free(o);
    }
}

// ── A misbehaving file host ──

unsafe extern "C" fn m_open(_: *mut c_void, _m: u32, _p: *const c_char, _l: usize, flags: u32) -> i32 {
    // Write opens report an error code other than -1.
    if flags & 1 != 0 { -5 } else { 7 }
}
/// Claims to have read more than asked on the first call, then reports an error.
unsafe extern "C" fn m_read(_: *mut c_void, _fd: i32, pos: f64, b: *mut u8, len: usize) -> i32 {
    if pos == 0.0 {
        unsafe { std::ptr::write_bytes(b, 0xAB, len) };
        (len + 100) as i32
    } else {
        -1
    }
}
/// Writes half of every request.
unsafe extern "C" fn m_write(_: *mut c_void, _fd: i32, _pos: f64, _b: *const u8, len: usize) -> i32 {
    (len / 2) as i32
}
unsafe extern "C" fn m_size(_: *mut c_void, _fd: i32) -> f64 {
    f64::NAN
}

#[test]
fn misbehaving_file_host_is_contained() {
    let mut t: WcePlatform = unsafe { std::mem::zeroed() };
    t.fs_open = Some(m_open);
    t.fs_read = Some(m_read);
    t.fs_write = Some(m_write);
    t.fs_size = Some(m_size);
    let mut p = CPlatform::new(t);
    assert_eq!(p.fs_open(0, "a", OpenMode { write: true, create: false, truncate: false }), None, "negative fd = fail");
    let fd = p.fs_open(0, "a", OpenMode { write: false, create: false, truncate: false }).unwrap();
    assert_eq!(fd, 7);
    let mut buf = [0u8; 16];
    assert_eq!(p.fs_read(fd, 0, &mut buf), 16, "an over-reported count is clamped to the buffer");
    assert_eq!(p.fs_read(fd, 5, &mut buf), 0, "a negative count is 0 bytes");
    assert_eq!(p.fs_write(fd, 0, &[1; 10]), 5, "a short write is reported, not retried forever");
    assert_eq!(p.fs_size(fd), 0);
    // A descriptor that does not fit the callbacks' int32 is refused instead of being truncated.
    assert_eq!(p.fs_read(u32::MAX, 0, &mut buf), 0);
    assert_eq!(p.fs_read(fd, u64::MAX, &mut buf), 0, "position near u64::MAX does not overflow");
    // Missing callbacks: no clock source panics, wall time is plausible.
    assert!(p.now_ms() >= 0.0);
    assert!(p.wall_ms() > 1.5e12);
    assert_eq!(p.tz_offset_min(), 0);
    assert!(p.storage_get("k").is_none());
    assert!(p.font_glyph(&wince_hle::platform::FontSpec { face: "".into(), height: 0, weight: 0, italic: false }, 'a').is_none());
    let m = p.font_metrics(&wince_hle::platform::FontSpec { face: "".into(), height: -4, weight: 0, italic: false });
    assert!(m.ascent + m.descent >= 1);
}
