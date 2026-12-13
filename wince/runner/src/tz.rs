//! Host local-time offset without a date/time crate: GetTimeZoneInformation on Windows, the TZ-less UTC default
//! elsewhere (use --tz there).

#[cfg(windows)]
pub fn host_tz_offset_min() -> i32 {
    use crate::constants::*;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetTimeZoneInformation(tzi: *mut u8) -> u32;
    }
    // TIME_ZONE_INFORMATION is 172 bytes of LONG/WCHAR/SYSTEMTIME fields; u32 storage keeps it 4-aligned.
    let mut buf = [0u32; TZI_BYTES / 4];
    let r = unsafe { GetTimeZoneInformation(buf.as_mut_ptr() as *mut u8) };
    if r == TIME_ZONE_ID_INVALID {
        return 0;
    }
    let long_at = |off: usize| buf[off / 4] as i32;
    let bias = long_at(0)
        + match r {
            TIME_ZONE_ID_DAYLIGHT => long_at(TZI_DAYLIGHT_BIAS_OFFSET),
            TIME_ZONE_ID_STANDARD => long_at(TZI_STANDARD_BIAS_OFFSET),
            _ => 0,
        };
    // UTC = local + bias, so local - UTC = -bias.
    -bias
}

#[cfg(not(windows))]
pub fn host_tz_offset_min() -> i32 {
    0
}

#[cfg(test)]
mod tests {
    #[test]
    fn plausible() {
        let t = super::host_tz_offset_min();
        assert!((-14 * 60..=14 * 60).contains(&t), "{t}");
    }
}
