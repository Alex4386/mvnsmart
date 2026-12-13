//! wasm32: the "wce_host" imports (ARCHITECTURE.md, WASM ABI) and the Platform over them.
//! The imports are wrapped in `extern "C"` adapters with the `WcePlatform` callback signatures, so the wasm build
//! reuses `CPlatform` (chunked I/O, needed-length retries, stat/glyph decoding) instead of duplicating it.
//! On wasm32, pointers and usize are 32-bit, so every (ptr, len) maps 1:1 onto the import's i32 pair.

use crate::cplatform::{CPlatform, WcePlatform};
use std::ffi::{c_char, c_void};

#[link(wasm_import_module = "wce_host")]
unsafe extern "C" {
    // Rust-side names are prefixed so they can never collide with libm symbols (`log`) at link time;
    // `link_name` sets the import name.
    #[link_name = "log"]
    fn host_log(level: i32, src_ptr: *const c_char, src_len: usize, msg_ptr: *const c_char, msg_len: usize);
    #[link_name = "now_ms"]
    fn host_now_ms() -> f64;
    #[link_name = "wall_ms"]
    fn host_wall_ms() -> f64;
    #[link_name = "tz_offset_min"]
    fn host_tz_offset_min() -> i32;
    #[link_name = "fs_stat"]
    fn host_fs_stat(mount: u32, rel_ptr: *const c_char, rel_len: usize, out_ptr: *mut u8) -> i32;
    #[link_name = "fs_list"]
    fn host_fs_list(mount: u32, rel_ptr: *const c_char, rel_len: usize, out_ptr: *mut u8, out_cap: usize) -> i32;
    #[link_name = "fs_open"]
    fn host_fs_open(mount: u32, rel_ptr: *const c_char, rel_len: usize, flags: u32) -> i32;
    #[link_name = "fs_read"]
    fn host_fs_read(fd: i32, pos: f64, ptr: *mut u8, len: usize) -> i32;
    #[link_name = "fs_write"]
    fn host_fs_write(fd: i32, pos: f64, ptr: *const u8, len: usize) -> i32;
    #[link_name = "fs_size"]
    fn host_fs_size(fd: i32) -> f64;
    #[link_name = "fs_truncate"]
    fn host_fs_truncate(fd: i32, len: f64) -> i32;
    #[link_name = "fs_flush"]
    fn host_fs_flush(fd: i32);
    #[link_name = "fs_close"]
    fn host_fs_close(fd: i32);
    #[link_name = "fs_mkdir"]
    fn host_fs_mkdir(mount: u32, rel_ptr: *const c_char, rel_len: usize) -> i32;
    #[link_name = "fs_remove"]
    fn host_fs_remove(mount: u32, rel_ptr: *const c_char, rel_len: usize) -> i32;
    #[link_name = "fs_rmdir"]
    fn host_fs_rmdir(mount: u32, rel_ptr: *const c_char, rel_len: usize) -> i32;
    #[link_name = "fs_rename"]
    fn host_fs_rename(mount: u32, from_ptr: *const c_char, from_len: usize, to_ptr: *const c_char, to_len: usize) -> i32;
    #[link_name = "fs_set_times"]
    fn host_fs_set_times(mount: u32, rel_ptr: *const c_char, rel_len: usize, ctime: f64, atime: f64, mtime: f64) -> i32;
    #[link_name = "storage_get"]
    fn host_storage_get(key_ptr: *const c_char, key_len: usize, out_ptr: *mut u8, out_cap: usize) -> i32;
    #[link_name = "storage_set"]
    fn host_storage_set(key_ptr: *const c_char, key_len: usize, ptr: *const u8, len: usize);
    #[link_name = "present"]
    fn host_present(w: u32, h: u32, rgba_ptr: *const u8, rgba_len: usize, left: i32, top: i32, right: i32, bottom: i32);
    #[link_name = "audio_play"]
    fn host_audio_play(id: u32, wav_ptr: *const u8, wav_len: usize, looping: i32);
    #[link_name = "audio_stop"]
    fn host_audio_stop(id: i32);
    #[link_name = "audio_volume"]
    fn host_audio_volume(v: u32);
    #[link_name = "font_metrics"]
    fn host_font_metrics(face_ptr: *const c_char, face_len: usize, height: i32, weight: i32, italic: i32, out_ptr: *mut i32);
    #[link_name = "font_glyph"]
    fn host_font_glyph(
        face_ptr: *const c_char,
        face_len: usize,
        height: i32,
        weight: i32,
        italic: i32,
        ch: u32,
        out_ptr: *mut u8,
        out_cap: usize,
    ) -> i32;
    #[link_name = "emit"]
    fn host_emit(json_ptr: *const c_char, json_len: usize);
    #[link_name = "wave_open"]
    fn host_wave_open(id: u32, channels: u32, rate: u32);
    #[link_name = "wave_write"]
    fn host_wave_write(id: u32, pcm_ptr: *const u8, pcm_len: usize);
    #[link_name = "wave_reset"]
    fn host_wave_reset(id: u32);
    #[link_name = "wave_close"]
    fn host_wave_close(id: u32);
}

type U = *mut c_void;
type S = *const c_char;

unsafe extern "C" fn a_log(_: U, l: i32, sp: S, sl: usize, mp: S, ml: usize) {
    unsafe { host_log(l, sp, sl, mp, ml) }
}
unsafe extern "C" fn a_now(_: U) -> f64 {
    unsafe { host_now_ms() }
}
unsafe extern "C" fn a_wall(_: U) -> f64 {
    unsafe { host_wall_ms() }
}
unsafe extern "C" fn a_tz(_: U) -> i32 {
    unsafe { host_tz_offset_min() }
}
unsafe extern "C" fn a_stat(_: U, m: u32, p: S, l: usize, o: *mut u8) -> i32 {
    unsafe { host_fs_stat(m, p, l, o) }
}
unsafe extern "C" fn a_list(_: U, m: u32, p: S, l: usize, o: *mut u8, c: usize) -> i32 {
    unsafe { host_fs_list(m, p, l, o, c) }
}
unsafe extern "C" fn a_open(_: U, m: u32, p: S, l: usize, f: u32) -> i32 {
    unsafe { host_fs_open(m, p, l, f) }
}
unsafe extern "C" fn a_read(_: U, fd: i32, pos: f64, b: *mut u8, l: usize) -> i32 {
    unsafe { host_fs_read(fd, pos, b, l) }
}
unsafe extern "C" fn a_write(_: U, fd: i32, pos: f64, b: *const u8, l: usize) -> i32 {
    unsafe { host_fs_write(fd, pos, b, l) }
}
unsafe extern "C" fn a_size(_: U, fd: i32) -> f64 {
    unsafe { host_fs_size(fd) }
}
unsafe extern "C" fn a_truncate(_: U, fd: i32, l: f64) -> i32 {
    unsafe { host_fs_truncate(fd, l) }
}
unsafe extern "C" fn a_flush(_: U, fd: i32) {
    unsafe { host_fs_flush(fd) }
}
unsafe extern "C" fn a_close(_: U, fd: i32) {
    unsafe { host_fs_close(fd) }
}
unsafe extern "C" fn a_mkdir(_: U, m: u32, p: S, l: usize) -> i32 {
    unsafe { host_fs_mkdir(m, p, l) }
}
unsafe extern "C" fn a_remove(_: U, m: u32, p: S, l: usize) -> i32 {
    unsafe { host_fs_remove(m, p, l) }
}
unsafe extern "C" fn a_rmdir(_: U, m: u32, p: S, l: usize) -> i32 {
    unsafe { host_fs_rmdir(m, p, l) }
}
unsafe extern "C" fn a_rename(_: U, m: u32, fp: S, fl: usize, tp: S, tl: usize) -> i32 {
    unsafe { host_fs_rename(m, fp, fl, tp, tl) }
}
unsafe extern "C" fn a_set_times(_: U, m: u32, p: S, l: usize, c: f64, a: f64, w: f64) -> i32 {
    unsafe { host_fs_set_times(m, p, l, c, a, w) }
}
unsafe extern "C" fn a_sget(_: U, k: S, kl: usize, o: *mut u8, c: usize) -> i32 {
    unsafe { host_storage_get(k, kl, o, c) }
}
unsafe extern "C" fn a_sset(_: U, k: S, kl: usize, d: *const u8, l: usize) {
    unsafe { host_storage_set(k, kl, d, l) }
}
unsafe extern "C" fn a_present(_: U, w: u32, h: u32, p: *const u8, l: usize, x0: i32, y0: i32, x1: i32, y1: i32) {
    unsafe { host_present(w, h, p, l, x0, y0, x1, y1) }
}
unsafe extern "C" fn a_play(_: U, id: u32, p: *const u8, l: usize, lp: i32) {
    unsafe { host_audio_play(id, p, l, lp) }
}
unsafe extern "C" fn a_stop(_: U, id: i32) {
    unsafe { host_audio_stop(id) }
}
unsafe extern "C" fn a_volume(_: U, v: u32) {
    unsafe { host_audio_volume(v) }
}
unsafe extern "C" fn a_metrics(_: U, f: S, fl: usize, h: i32, w: i32, i: i32, o: *mut i32) {
    unsafe { host_font_metrics(f, fl, h, w, i, o) }
}
unsafe extern "C" fn a_glyph(_: U, f: S, fl: usize, h: i32, w: i32, i: i32, ch: u32, o: *mut u8, c: usize) -> i32 {
    unsafe { host_font_glyph(f, fl, h, w, i, ch, o, c) }
}
unsafe extern "C" fn a_emit(_: U, p: S, l: usize) {
    unsafe { host_emit(p, l) }
}
unsafe extern "C" fn a_wave_open(_: U, id: u32, ch: u32, rate: u32) {
    unsafe { host_wave_open(id, ch, rate) }
}
unsafe extern "C" fn a_wave_write(_: U, id: u32, p: *const u8, l: usize) {
    unsafe { host_wave_write(id, p, l) }
}
unsafe extern "C" fn a_wave_reset(_: U, id: u32) {
    unsafe { host_wave_reset(id) }
}
unsafe extern "C" fn a_wave_close(_: U, id: u32) {
    unsafe { host_wave_close(id) }
}

/// The wasm Platform: CPlatform over the import adapters.
pub type WasmPlatform = CPlatform;

pub fn wasm_platform() -> WasmPlatform {
    CPlatform::new(WcePlatform {
        user: std::ptr::null_mut(),
        log: Some(a_log),
        now_ms: Some(a_now),
        wall_ms: Some(a_wall),
        tz_offset_min: Some(a_tz),
        fs_stat: Some(a_stat),
        fs_list: Some(a_list),
        fs_open: Some(a_open),
        fs_read: Some(a_read),
        fs_write: Some(a_write),
        fs_size: Some(a_size),
        fs_truncate: Some(a_truncate),
        fs_flush: Some(a_flush),
        fs_close: Some(a_close),
        fs_mkdir: Some(a_mkdir),
        fs_remove: Some(a_remove),
        fs_rmdir: Some(a_rmdir),
        fs_rename: Some(a_rename),
        fs_set_times: Some(a_set_times),
        storage_get: Some(a_sget),
        storage_set: Some(a_sset),
        present: Some(a_present),
        audio_play: Some(a_play),
        audio_stop: Some(a_stop),
        audio_volume: Some(a_volume),
        font_metrics: Some(a_metrics),
        font_glyph: Some(a_glyph),
        emit: Some(a_emit),
        wave_open: Some(a_wave_open),
        wave_write: Some(a_wave_write),
        wave_reset: Some(a_wave_reset),
        wave_close: Some(a_wave_close),
    })
}
