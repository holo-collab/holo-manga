//! The test script (`--script=...`): touch steps the app feeds to itself.

#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Wait(u64),
    Tap(f32, f32),
    Tab(usize),
    Drag { from: (f32, f32), to: (f32, f32), ms: u64 },
}

pub fn parse(s: &str) -> Vec<Step> {
    let nums = |a: &str| a.split(',').filter_map(|n| n.trim().parse::<f32>().ok()).collect::<Vec<_>>();
    s.split(';')
        .filter_map(|part| {
            let (name, arg) = part.split_once(':')?;
            let n = nums(arg);
            Some(match (name.trim(), n.as_slice()) {
                ("wait", [ms]) => Step::Wait(*ms as u64),
                ("tap", [x, y]) => Step::Tap(*x, *y),
                ("tab", [i]) => Step::Tab(*i as usize),
                ("drag", [x1, y1, x2, y2, ms]) => Step::Drag { from: (*x1, *y1), to: (*x2, *y2), ms: *ms as u64 },
                _ => return None,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_are_read_in_order_and_bad_ones_skipped() {
        let s = parse("wait:100;tap:0.5,0.25;oops:1;tab:2;drag:0.1,0.2,0.3,0.4,500");
        assert_eq!(s, vec![Step::Wait(100), Step::Tap(0.5, 0.25), Step::Tab(2), Step::Drag { from: (0.1, 0.2), to: (0.3, 0.4), ms: 500 }]);
    }
}
