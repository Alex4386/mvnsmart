//! Entry-point bodies shared by the native C API and the wasm exports. Arguments are already decoded into Rust
//! types; these functions translate them into `Emu` calls and integer results.

use crate::codec;
use crate::constants::*;
use wince_hle::platform::LogLevel;
use wince_hle::{Emu, InputEvent, PointerAction, StepResult};

const SRC: &str = "ffi";

/// Parses the config and creates the emulator. On a bad config the error is logged through `plat` and None returned.
pub fn new_emu(plat: Box<dyn wince_hle::Platform>, config_json: &[u8]) -> Option<Emu> {
    let mut plat = plat;
    match crate::config::parse_config(config_json) {
        Ok(cfg) => Some(Emu::new(plat, cfg)),
        Err(e) => {
            plat.log(LogLevel::Error, SRC, &e);
            None
        }
    }
}

/// Logs and returns None if `b` is not valid UTF-8.
pub fn text<'a>(emu: &mut Emu, what: &str, b: &'a [u8]) -> Option<&'a str> {
    match std::str::from_utf8(b) {
        Ok(s) => Some(s),
        Err(_) => {
            emu.log(LogLevel::Error, SRC, &format!("{what}: not valid UTF-8"));
            None
        }
    }
}

pub fn mount(emu: &mut Emu, ce_path: &[u8], host_mount: u32) -> i32 {
    match text(emu, "mount path", ce_path) {
        Some(p) if !p.is_empty() => emu.mount(p, host_mount) as i32,
        _ => 0,
    }
}

pub fn unmount(emu: &mut Emu, ce_path: &[u8]) -> i32 {
    match text(emu, "unmount path", ce_path) {
        Some(p) if !p.is_empty() => emu.unmount(p) as i32,
        _ => 0,
    }
}

/// 1 = started, 0 = failed (the reason is logged).
pub fn run(emu: &mut Emu, exe_path: &[u8], cmdline: &[u8]) -> i32 {
    let (Some(exe), Some(cmd)) = (text(emu, "exe path", exe_path), text(emu, "command line", cmdline)) else {
        return 0;
    };
    if exe.is_empty() {
        emu.log(LogLevel::Error, SRC, "run: empty exe path");
        return 0;
    }
    match emu.run_exe(exe, cmd) {
        Ok(()) => 1,
        Err(e) => {
            emu.log(LogLevel::Error, SRC, &format!("run {exe}: {e}"));
            0
        }
    }
}

pub fn clamp_budget(budget_ms: f64) -> f64 {
    if budget_ms.is_nan() || budget_ms < 0.0 { 0.0 } else { budget_ms.min(MAX_STEP_BUDGET_MS) }
}

pub fn step(emu: &mut Emu, budget_ms: f64) -> i32 {
    step_code(emu.step(clamp_budget(budget_ms)))
}

pub fn step_code(r: StepResult) -> i32 {
    match r {
        StepResult::Busy => STEP_BUSY,
        StepResult::Idle => STEP_IDLE,
        StepResult::Exited => STEP_EXITED,
    }
}

pub fn pointer_event(action: i32, x: i32, y: i32) -> Option<InputEvent> {
    let action = match action {
        POINTER_DOWN => PointerAction::Down,
        POINTER_MOVE => PointerAction::Move,
        POINTER_UP => PointerAction::Up,
        _ => return None,
    };
    Some(InputEvent::Pointer { action, x, y })
}

pub fn key_event(down: i32, vk: u32, ch: u32) -> Option<InputEvent> {
    if vk > 0xFF {
        return None;
    }
    let ch = if ch == 0 { None } else { char::from_u32(ch) };
    Some(InputEvent::Key { down: down != 0, vk, ch })
}

pub fn pointer(emu: &mut Emu, action: i32, x: i32, y: i32) {
    match pointer_event(action, x, y) {
        Some(ev) => emu.input(ev),
        None => emu.log(LogLevel::Warn, SRC, &format!("pointer: bad action {action}")),
    }
}

pub fn key(emu: &mut Emu, down: i32, vk: u32, ch: u32) {
    match key_event(down, vk, ch) {
        Some(ev) => emu.input(ev),
        None => emu.log(LogLevel::Warn, SRC, &format!("key: bad virtual key {vk:#x}")),
    }
}

pub fn push_gps(emu: &mut Emu, data: &[u8]) {
    if !data.is_empty() {
        emu.push_gps(data);
    }
}

/// A fix from scalar arguments: NaN = unknown, satellites < 0 = unknown, has_fix 0 = "no fix" at time_ms.
#[allow(clippy::too_many_arguments)]
pub fn set_gps_fix(emu: &mut Emu, has_fix: i32, time_ms: f64, lat: f64, lon: f64, alt: f64, speed: f64, heading: f64, accuracy: f64, satellites: i32) {
    let opt = |v: f64| v.is_finite().then_some(v);
    let time_ms = if time_ms.is_finite() { time_ms } else { emu.plat.now_ms() };
    let valid = has_fix != 0 && lat.is_finite() && lon.is_finite() && (-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon);
    let fix = if valid {
        wince_hle::gps::Fix {
            valid: true,
            time_ms,
            lat,
            lon,
            alt_m: opt(alt),
            speed_mps: opt(speed),
            heading_deg: opt(heading),
            accuracy_m: opt(accuracy),
            satellites: u32::try_from(satellites).ok(),
        }
    } else {
        wince_hle::gps::Fix::none(time_ms)
    };
    emu.set_gps_fix(fix);
}

/// JSON listing of a guest directory, None if it does not exist.
pub fn list_json(emu: &mut Emu, ce_path: &[u8]) -> Option<String> {
    let p = text(emu, "list path", ce_path)?;
    emu.list_dir(p).map(|v| codec::guest_list_json(&v))
}

pub fn list(emu: &mut Emu, ce_path: &[u8], out: &mut [u8]) -> i32 {
    match list_json(emu, ce_path) {
        Some(j) => codec::write_needed(j.as_bytes(), out),
        None => RESULT_INVALID,
    }
}

pub fn next_wake(emu: &mut Emu) -> f64 {
    let t = emu.next_wake_ms();
    if t.is_nan() { f64::INFINITY } else { t }
}
