//! FILETIME / SYSTEMTIME conversions and the time APIs.

use super::util::*;
use crate::kernel::constants::*;
use crate::kernel::time::*;
use crate::mem;

fn st(year: u16, month: u16, day: u16, hour: u16, minute: u16, second: u16, millis: u16) -> SystemTime {
    SystemTime { year, month, day_of_week: 0, day, hour, minute, second, millis }
}

#[test]
fn filetime_systemtime_conversions() {
    let s = filetime_to_systemtime(0).unwrap();
    assert_eq!((s.year, s.month, s.day, s.day_of_week), (1601, 1, 1, 1), "1601-01-01 was a Monday");
    let s = filetime_to_systemtime(FILETIME_UNIX_EPOCH).unwrap();
    assert_eq!((s.year, s.month, s.day, s.hour, s.day_of_week), (1970, 1, 1, 0, 4));
    let leap = st(2024, 2, 29, 12, 34, 56, 789);
    let ft = systemtime_to_filetime(&leap).unwrap();
    let back = filetime_to_systemtime(ft).unwrap();
    assert_eq!(back, SystemTime { day_of_week: 4, ..leap });
    assert_eq!(systemtime_to_filetime(&st(2023, 2, 29, 0, 0, 0, 0)), None);
    assert!(systemtime_to_filetime(&st(2000, 2, 29, 0, 0, 0, 0)).is_some());
    assert_eq!(systemtime_to_filetime(&st(1900, 2, 29, 0, 0, 0, 0)), None);
    assert_eq!(systemtime_to_filetime(&st(2024, 13, 1, 0, 0, 0, 0)), None);
    assert_eq!(systemtime_to_filetime(&st(2024, 1, 1, 24, 0, 0, 0)), None);
    assert_eq!(filetime_to_systemtime(u64::MAX), None);
    assert_eq!(unix_ms_to_filetime(0.0), FILETIME_UNIX_EPOCH);
    assert_eq!(filetime_to_unix_ms(FILETIME_UNIX_EPOCH + 10_000), 1.0);
}

fn read_st(t: &mut T, p: u32) -> SystemTime {
    read_systemtime(&mut t.emu, p)
}

#[test]
fn system_local_time_and_time_zone() {
    let mut t = setup(0.0);
    host_thread(&mut t.emu);
    map(&mut t.emu, 0x9000, 0x1000);
    // FakePlatform wall clock: 1_700_000_000_000 ms = 2023-11-14 22:13:20 UTC; tz +540.
    api(&mut t.emu, "GetSystemTime", &[0x9000]);
    assert_eq!(read_st(&mut t, 0x9000), SystemTime { day_of_week: 2, ..st(2023, 11, 14, 22, 13, 20, 0) });
    api(&mut t.emu, "GetLocalTime", &[0x9000]);
    assert_eq!(read_st(&mut t, 0x9000), SystemTime { day_of_week: 3, ..st(2023, 11, 15, 7, 13, 20, 0) });
    write_systemtime(&mut t.emu, 0x9100, &st(2030, 6, 1, 8, 0, 0, 0));
    assert_eq!(ret(api(&mut t.emu, "SetSystemTime", &[0x9100])), 1);
    api(&mut t.emu, "GetSystemTime", &[0x9000]);
    let now = read_st(&mut t, 0x9000);
    assert_eq!((now.year, now.month, now.day, now.hour), (2030, 6, 1, 8));
    assert_eq!(ret(api(&mut t.emu, "GetTimeZoneInformation", &[0x9200])), TIME_ZONE_ID_UNKNOWN);
    assert_eq!(mem::r32(&mut t.emu, 0x9200) as i32, -540);
    assert_eq!(mem::wstr(&mut t.emu, 0x9200 + TZI_STANDARD_NAME, None), "GMT+09:00");
    // FILETIME <-> local FILETIME and SYSTEMTIME round trips through the APIs.
    write_systemtime(&mut t.emu, 0x9300, &st(2024, 1, 1, 0, 0, 0, 0));
    assert_eq!(ret(api(&mut t.emu, "SystemTimeToFileTime", &[0x9300, 0x9400])), 1);
    assert_eq!(ret(api(&mut t.emu, "FileTimeToLocalFileTime", &[0x9400, 0x9408])), 1);
    assert_eq!(ret(api(&mut t.emu, "FileTimeToSystemTime", &[0x9408, 0x9500])), 1);
    assert_eq!(read_st(&mut t, 0x9500).hour, 9);
    assert_eq!(ret(api(&mut t.emu, "LocalFileTimeToFileTime", &[0x9408, 0x9410])), 1);
    assert_eq!(mem::r64(&mut t.emu, 0x9410), mem::r64(&mut t.emu, 0x9400));
}

#[test]
fn performance_counter_counts_microseconds() {
    // The fake clock moves 1 ms per reading.
    let mut t = setup(1.0);
    host_thread(&mut t.emu);
    map(&mut t.emu, 0x9000, 0x1000);
    assert_eq!(ret(api(&mut t.emu, "QueryPerformanceFrequency", &[0x9000])), 1);
    assert_eq!(mem::r64(&mut t.emu, 0x9000), PERF_COUNTER_HZ);
    assert_eq!(ret(api(&mut t.emu, "QueryPerformanceCounter", &[0x9008])), 1);
    assert_eq!(ret(api(&mut t.emu, "QueryPerformanceCounter", &[0x9010])), 1);
    let (a, b) = (mem::r64(&mut t.emu, 0x9008), mem::r64(&mut t.emu, 0x9010));
    assert_eq!(b - a, 1000, "1 ms = 1000 counts");
    assert_eq!(ret(api(&mut t.emu, "QueryPerformanceCounter", &[0])), 0);
}
