const DAY_MS: i64 = 86_400_000;

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// The calendar day of a moment, in the person's own time zone.
pub fn ymd(ms: i64, tz_offset_ms: i64) -> (i32, u32, u32) {
    let (y, m, d) = civil_from_days((ms + tz_offset_ms).div_euclid(DAY_MS));
    (y as i32, m as u32, d as u32)
}

/// The moment a local day begins.
pub fn from_ymd(y: i32, m: u32, d: u32, tz_offset_ms: i64) -> i64 {
    days_from_civil(y as i64, m as i64, d as i64) * DAY_MS - tz_offset_ms
}

/// "2025-03-12" as typed, or None when it is not a real day.
pub fn parse_typed(s: &str, tz_offset_ms: i64) -> Option<i64> {
    let b = s.trim().as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let num = |r: std::ops::Range<usize>| -> Option<u32> {
        let t = &b[r];
        if t.iter().all(u8::is_ascii_digit) { std::str::from_utf8(t).ok()?.parse().ok() } else { None }
    };
    let (y, m, d) = (num(0..4)? as i32, num(5..7)?, num(8..10)?);
    let ms = from_ymd(y, m, d, tz_offset_ms);
    (ymd(ms, tz_offset_ms) == (y, m, d)).then_some(ms)
}

/// "12 Mar 2025".
pub fn shown(ms: i64, tz_offset_ms: i64) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let (y, m, d) = ymd(ms, tz_offset_ms);
    format!("{d} {} {y}", MONTHS[(m - 1) as usize])
}

#[cfg(test)]
mod tests {
    use super::*;
    const H: i64 = 3_600_000;

    #[test]
    fn dates_go_both_ways_in_local_time() {
        let tz = 7 * H;
        let ms = from_ymd(2025, 3, 12, tz);
        assert_eq!(ymd(ms, tz), (2025, 3, 12));
        assert_eq!(shown(ms, tz), "12 Mar 2025");
        assert_eq!(parse_typed("2025-03-12", tz), Some(ms));
        assert_eq!(parse_typed("12/03/2025", tz), None);
        assert_eq!(parse_typed("2025-02-30", tz), None);
        assert_eq!(parse_typed("2025-13-01", tz), None);
        // local midnight in +7 is 17:00 UTC the day before
        assert_eq!(ms, from_ymd(2025, 3, 12, 0) - 7 * H);
        assert_eq!(from_ymd(1970, 1, 1, 0), 0);
        assert_eq!(ymd(0, 0), (1970, 1, 1));
        assert_eq!(ymd(from_ymd(2024, 2, 29, 0), 0), (2024, 2, 29));
        assert_eq!(ymd(from_ymd(1969, 12, 31, 0), 0), (1969, 12, 31));
    }

    #[test]
    fn a_time_just_after_local_midnight_is_that_local_day() {
        let utc_1730 = from_ymd(2025, 3, 11, 0) + 17 * H + 30 * 60_000;
        assert_eq!(ymd(utc_1730, 7 * H), (2025, 3, 12));
        let utc_0300 = from_ymd(2025, 3, 12, 0) + 3 * H;
        assert_eq!(ymd(utc_0300, -5 * H), (2025, 3, 11));
    }
}
