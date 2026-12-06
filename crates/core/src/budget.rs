//! Work that arrives in bursts (covers for rows that scrolled in) is done a little each frame.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Takes items off the front of `queue` and hands them to `each` until `budget` has passed.
/// At least one item is always taken, so the queue always drains. Returns how many were done.
pub fn drain_within<T>(queue: &mut VecDeque<T>, budget: Duration, mut each: impl FnMut(T)) -> usize {
    let start = Instant::now();
    let mut done = 0;
    while let Some(item) = queue.pop_front() {
        each(item);
        done += 1;
        if start.elapsed() >= budget {
            break;
        }
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_burst_is_spread_over_frames_not_done_in_one() {
        let mut q: VecDeque<u32> = (0..40).collect();
        let mut frames = 0;
        while !q.is_empty() {
            let n = drain_within(&mut q, Duration::from_millis(3), |_| std::thread::sleep(Duration::from_millis(1)));
            assert!((1..=4).contains(&n), "a frame took {n} items");
            frames += 1;
        }
        assert!(frames >= 10, "40 slow items took only {frames} frames");
    }

    #[test]
    fn quick_items_all_go_in_one_frame_and_an_empty_queue_does_nothing() {
        let mut q: VecDeque<u32> = (0..5).collect();
        assert_eq!(drain_within(&mut q, Duration::from_millis(50), |_| {}), 5);
        assert_eq!(drain_within(&mut q, Duration::from_millis(50), |_| {}), 0);
    }

    #[test]
    fn a_zero_budget_still_moves_one_item() {
        let mut q: VecDeque<u32> = (0..3).collect();
        assert_eq!(drain_within(&mut q, Duration::ZERO, |_| {}), 1);
    }
}
