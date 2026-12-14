//! Time: GetTickCount, system/local time (an adjustable offset over Platform::wall_ms), time zone, and the
//! FILETIME (100 ns since 1601-01-01) / SYSTEMTIME conversions.

use super::constants::*;
use crate::api::{ApiCall, ApiResult, ApiTable};
use crate::emu::Emu;
use crate::mem;

#[derive(Default)]
pub struct TimeState {
    /// Added to Platform::wall_ms by SetSystemTime.
    pub offset_ms: f64,
}

/// SYSTEMTIME fields.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SystemTime {
    pub year: u16,
    pub month: u16,
    pub day_of_week: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
    pub millis: u16,
}

/// Days from 1970-01-01 to y-m-d (proleptic Gregorian; H. Hinnant's algorithm).
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn days_in_month(y: i64, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        _ => 28,
    }
}

/// FILETIME -> SYSTEMTIME. None if the value is out of range (> 0x7FFFFFFFFFFFFFFF).
pub fn filetime_to_systemtime(ft: u64) -> Option<SystemTime> {
    if ft > i64::MAX as u64 {
        return None;
    }
    let ms_total = ft / FILETIME_PER_MS;
    let days = (ms_total / 86_400_000) as i64;
    let ms_day = ms_total % 86_400_000;
    let unix_days = days + days_from_civil(1601, 1, 1);
    let (y, m, d) = civil_from_days(unix_days);
    Some(SystemTime {
        year: y as u16,
        month: m as u16,
        // 1601-01-01 was a Monday.
        day_of_week: ((days + 1) % 7) as u16,
        day: d as u16,
        hour: (ms_day / 3_600_000) as u16,
        minute: (ms_day / 60_000 % 60) as u16,
        second: (ms_day / 1000 % 60) as u16,
        millis: (ms_day % 1000) as u16,
    })
}

/// SYSTEMTIME -> FILETIME. None for invalid fields (wDayOfWeek is ignored).
pub fn systemtime_to_filetime(st: &SystemTime) -> Option<u64> {
    let y = st.year as i64;
    if !(1601..=30827).contains(&y) || !(1..=12).contains(&st.month) {
        return None;
    }
    if st.day == 0 || st.day as u32 > days_in_month(y, st.month as u32) {
        return None;
    }
    if st.hour > 23 || st.minute > 59 || st.second > 59 || st.millis > 999 {
        return None;
    }
    let days = days_from_civil(y, st.month as u32, st.day as u32) - days_from_civil(1601, 1, 1);
    let ms = days as u64 * 86_400_000
        + st.hour as u64 * 3_600_000
        + st.minute as u64 * 60_000
        + st.second as u64 * 1000
        + st.millis as u64;
    Some(ms * FILETIME_PER_MS)
}

pub fn unix_ms_to_filetime(ms: f64) -> u64 {
    let ms = ms.max(-(FILETIME_UNIX_EPOCH as f64 / FILETIME_PER_MS as f64));
    ((ms as i64 as i128) * FILETIME_PER_MS as i128 + FILETIME_UNIX_EPOCH as i128).max(0) as u64
}

pub fn filetime_to_unix_ms(ft: u64) -> f64 {
    (ft as i128 - FILETIME_UNIX_EPOCH as i128) as f64 / FILETIME_PER_MS as f64
}

pub fn read_systemtime(emu: &mut Emu, p: u32) -> SystemTime {
    let f = |emu: &mut Emu, o: u32| mem::r16(emu, p + o) as u16;
    SystemTime {
        year: f(emu, 0),
        month: f(emu, 2),
        day_of_week: f(emu, 4),
        day: f(emu, 6),
        hour: f(emu, 8),
        minute: f(emu, 10),
        second: f(emu, 12),
        millis: f(emu, 14),
    }
}

pub fn write_systemtime(emu: &mut Emu, p: u32, st: &SystemTime) {
    let v = [st.year, st.month, st.day_of_week, st.day, st.hour, st.minute, st.second, st.millis];
    let bytes: Vec<u8> = v.iter().flat_map(|x| x.to_le_bytes()).collect();
    mem::write(emu, p, &bytes);
}

/// Current UTC as FILETIME.
pub fn system_filetime(emu: &mut Emu) -> u64 {
    let ms = emu.plat.wall_ms() + emu.kernel.time.offset_ms;
    unix_ms_to_filetime(ms)
}

fn tz_ticks(emu: &mut Emu) -> i64 {
    emu.plat.tz_offset_min() as i64 * 60 * 1000 * FILETIME_PER_MS as i64
}

pub fn register(t: &mut ApiTable) {
    const D: &str = "coredll.dll";
    t.def(D, "GetTickCount", get_tick_count);
    t.def(D, "QueryPerformanceCounter", query_performance_counter);
    t.def(D, "QueryPerformanceFrequency", query_performance_frequency);
    t.def(D, "GetSystemTime", get_system_time);
    t.def(D, "GetLocalTime", get_local_time);
    t.def(D, "SetSystemTime", set_system_time);
    t.def(D, "GetTimeZoneInformation", get_time_zone_information);
    t.def(D, "FileTimeToSystemTime", file_time_to_system_time);
    t.def(D, "SystemTimeToFileTime", system_time_to_file_time);
    t.def(D, "FileTimeToLocalFileTime", file_time_to_local_file_time);
    t.def(D, "LocalFileTimeToFileTime", local_file_time_to_file_time);
}

fn get_tick_count(emu: &mut Emu, _c: &mut ApiCall) -> ApiResult {
    ApiResult::Ret(super::tick_count(emu))
}

fn write_large_integer(emu: &mut Emu, c: &mut ApiCall, v: u64) -> ApiResult {
    let p = c.arg(emu, 0);
    if p == 0 {
        c.set_last_error(emu, ERROR_INVALID_PARAMETER);
        return ApiResult::Ret(0);
    }
    mem::write(emu, p, &v.to_le_bytes());
    ApiResult::Ret(1)
}

/// QueryPerformanceCounter(lpPerformanceCount): microseconds since boot.
fn query_performance_counter(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let us = ((super::sched::now(emu) - emu.kernel.sched.boot_ms).max(0.0) * (PERF_COUNTER_HZ / 1000) as f64) as u64;
    write_large_integer(emu, c, us)
}

fn query_performance_frequency(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    write_large_integer(emu, c, PERF_COUNTER_HZ)
}

fn get_system_time(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let p = c.arg(emu, 0);
    let ft = system_filetime(emu);
    let st = filetime_to_systemtime(ft).unwrap_or_default();
    write_systemtime(emu, p, &st);
    ApiResult::Void
}

fn get_local_time(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let p = c.arg(emu, 0);
    let ft = (system_filetime(emu) as i64 + tz_ticks(emu)).max(0) as u64;
    let st = filetime_to_systemtime(ft).unwrap_or_default();
    write_systemtime(emu, p, &st);
    ApiResult::Void
}

fn set_system_time(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let p = c.arg(emu, 0);
    let st = read_systemtime(emu, p);
    let Some(ft) = systemtime_to_filetime(&st) else {
        c.set_last_error(emu, ERROR_INVALID_PARAMETER);
        return ApiResult::Ret(0);
    };
    let wall = emu.plat.wall_ms();
    emu.kernel.time.offset_ms = filetime_to_unix_ms(ft) - wall;
    ApiResult::Ret(1)
}

fn get_time_zone_information(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let p = c.arg(emu, 0);
    let off = emu.plat.tz_offset_min();
    mem::fill(emu, p, TZI_SIZE as usize, 0);
    // UTC = local time + Bias.
    mem::w32(emu, p, (-off) as u32);
    let sign = if off < 0 { '-' } else { '+' };
    let name = format!("GMT{sign}{:02}:{:02}", off.unsigned_abs() / 60, off.unsigned_abs() % 60);
    mem::write_wstr(emu, p + TZI_STANDARD_NAME, &name, Some(TZ_NAME_CHARS));
    mem::write_wstr(emu, p + TZI_DAYLIGHT_NAME, &name, Some(TZ_NAME_CHARS));
    ApiResult::Ret(TIME_ZONE_ID_UNKNOWN)
}

fn file_time_to_system_time(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (pft, pst) = (c.arg(emu, 0), c.arg(emu, 1));
    let ft = mem::r64(emu, pft);
    match filetime_to_systemtime(ft) {
        Some(st) => {
            write_systemtime(emu, pst, &st);
            ApiResult::Ret(1)
        }
        None => {
            c.set_last_error(emu, ERROR_INVALID_PARAMETER);
            ApiResult::Ret(0)
        }
    }
}

fn system_time_to_file_time(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (pst, pft) = (c.arg(emu, 0), c.arg(emu, 1));
    let st = read_systemtime(emu, pst);
    match systemtime_to_filetime(&st) {
        Some(ft) => {
            mem::w64(emu, pft, ft);
            ApiResult::Ret(1)
        }
        None => {
            c.set_last_error(emu, ERROR_INVALID_PARAMETER);
            ApiResult::Ret(0)
        }
    }
}

fn shift_filetime(emu: &mut Emu, c: &mut ApiCall, sign: i64) -> ApiResult {
    let (src, dst) = (c.arg(emu, 0), c.arg(emu, 1));
    let ft = mem::r64(emu, src) as i64;
    let d = tz_ticks(emu) * sign;
    match ft.checked_add(d).filter(|v| *v >= 0) {
        Some(v) => {
            mem::w64(emu, dst, v as u64);
            ApiResult::Ret(1)
        }
        None => {
            c.set_last_error(emu, ERROR_INVALID_PARAMETER);
            ApiResult::Ret(0)
        }
    }
}

fn file_time_to_local_file_time(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    shift_filetime(emu, c, 1)
}

fn local_file_time_to_file_time(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    shift_filetime(emu, c, -1)
}
