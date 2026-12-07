//! The plain rules of the waiting list: how long to wait after a failure, how a chapter number
//! becomes a progress number, and (Task 6) what to send.

use crate::entry::{ListEntry, Write};
use crate::link::TrackLink;
use crate::store::Wish;

pub const RETRY_WAITS_MS: [i64; 5] = [60_000, 300_000, 1_800_000, 7_200_000, 21_600_000];
pub const STUCK_AFTER_MS: i64 = 14 * 24 * 3_600_000;
pub const LOG_KEEP: usize = 1_000;

/// How long to wait after the `tries`-th failure: one minute, five, thirty, two hours, then six hours every time.
pub fn retry_wait_ms(tries: u32) -> i64 {
    let i = (tries.max(1) as usize - 1).min(RETRY_WAITS_MS.len() - 1);
    RETRY_WAITS_MS[i]
}

/// The progress number to send for a chapter or episode number, or None when it should not
/// move progress (no number, or no more than the offset).
pub fn progress_for(number: f32, offset: i32) -> Option<i32> {
    if !number.is_finite() || number < 0.0 {
        return None;
    }
    let p = number.floor() as i32 - offset;
    (p > 0).then_some(p)
}

/// What to do for one title on one site.
#[derive(Clone, Debug, PartialEq)]
pub enum Plan {
    Send(Write),
    Add(Write),
    Nothing(&'static str),
}

/// What to send for the wishes of one title and the list's own entry. Body in Task 6.
pub fn plan(_wishes: &[Wish], _link: &TrackLink, _list: Option<&ListEntry>, _now_ms: i64) -> Plan {
    Plan::Nothing("not yet")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chapter_numbers_become_progress() {
        assert_eq!(progress_for(42.0, 0), Some(42));
        assert_eq!(progress_for(12.5, 0), Some(12));
        assert_eq!(progress_for(-1.0, 0), None);
        assert_eq!(progress_for(13.0, 12), Some(1));
        assert_eq!(progress_for(12.0, 12), None);
    }

    #[test]
    fn a_number_that_is_not_a_number_moves_nothing() {
        assert_eq!(progress_for(f32::NAN, 0), None);
        assert_eq!(progress_for(0.5, 0), None);
    }

    #[test]
    fn waits_follow_the_table_and_stay_at_six_hours() {
        let got: Vec<i64> = (1..=7).map(retry_wait_ms).collect();
        assert_eq!(got, vec![60_000, 300_000, 1_800_000, 7_200_000, 21_600_000, 21_600_000, 21_600_000]);
        assert_eq!(retry_wait_ms(0), 60_000);
    }
}
