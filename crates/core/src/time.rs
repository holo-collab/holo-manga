//! Shared wall-clock and local timezone offset helpers across all platforms.

use std::time::{SystemTime, UNIX_EPOCH};

/// Milliseconds since Unix epoch (`i64`).
pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Milliseconds since Unix epoch (`u64`).
pub fn now_ms_u64() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Local timezone offset from UTC in milliseconds (e.g. UTC+7 -> +25_200_000).
#[cfg(unix)]
pub fn local_utc_offset_ms() -> i64 {
    unsafe {
        let t: libc::time_t = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&t, &mut tm).is_null() {
            return 0;
        }
        tm.tm_gmtoff as i64 * 1000
    }
}

#[cfg(windows)]
pub fn local_utc_offset_ms() -> i64 {
    #[repr(C)]
    struct TimeZoneInformation {
        bias: i32,
        standard_name: [u16; 32],
        standard_date: [u16; 8],
        standard_bias: i32,
        daylight_name: [u16; 32],
        daylight_date: [u16; 8],
        daylight_bias: i32,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetTimeZoneInformation(info: *mut TimeZoneInformation) -> u32;
    }
    unsafe {
        let mut info: TimeZoneInformation = std::mem::zeroed();
        let mode = GetTimeZoneInformation(&mut info);
        offset_from_windows_bias(info.bias, info.standard_bias, info.daylight_bias, mode)
    }
}

#[cfg(not(any(unix, windows)))]
pub fn local_utc_offset_ms() -> i64 {
    0
}

/// Windows counts minutes to add to local time to reach UTC, with a summer change on top
/// when it answers 2 (daylight time) and a winter one when it answers 1.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub fn offset_from_windows_bias(bias: i32, standard: i32, daylight: i32, mode: u32) -> i64 {
    let extra = match mode {
        1 => standard,
        2 => daylight,
        _ => 0,
    };
    -((bias + extra) as i64) * 60_000
}
