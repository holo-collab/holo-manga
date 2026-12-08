use crate::trackers::ScoreFormat;

/// Kitsu's stored steps (its 2 to 20 scale) after the "not rated" choice.
fn kitsu_steps(f: ScoreFormat) -> Vec<f32> {
    match f {
        ScoreFormat::KitsuSimple => vec![2.0, 8.0, 14.0, 20.0],
        ScoreFormat::KitsuRegular => (1..=10).map(|i| (i * 2) as f32).collect(),
        _ => (2..=20).map(|i| i as f32).collect(),
    }
}

/// "1", "1.5", "10": a Kitsu advanced step shown on the site's 1 to 10 scale.
fn halves(stored: f32) -> String {
    let h = stored as i32;
    if h % 2 == 0 { (h / 2).to_string() } else { format!("{}.5", h / 2) }
}

/// The step of the stepped 0 to 100 scales (MangaBaka's account setting).
fn step_of(f: ScoreFormat) -> Option<u32> {
    match f {
        ScoreFormat::Step5 => Some(5),
        ScoreFormat::Step10 => Some(10),
        ScoreFormat::Step20 => Some(20),
        ScoreFormat::Step25 => Some(25),
        _ => None,
    }
}

pub fn score_choices(f: ScoreFormat) -> Vec<String> {
    match f {
        ScoreFormat::Point100 => (0..=100).map(|i| i.to_string()).collect(),
        ScoreFormat::Point10Decimal => (0..=100).map(|i| format!("{}.{}", i / 10, i % 10)).collect(),
        ScoreFormat::Point10 | ScoreFormat::Mal10 => (0..=10).map(|i| i.to_string()).collect(),
        ScoreFormat::Point5 => (0..=5).map(|i| format!("\u{2605} {i}")).collect(),
        ScoreFormat::Point3 => ["No score", "Didn't like it", "It was okay", "Liked it"].map(String::from).to_vec(),
        ScoreFormat::KitsuSimple => ["No score", "Awful", "Meh", "Good", "Great"].map(String::from).to_vec(),
        ScoreFormat::KitsuRegular => (0..=10).map(|i| format!("\u{2605} {}", halves(i as f32))).collect(),
        ScoreFormat::KitsuAdvanced => std::iter::once("0".to_string()).chain(kitsu_steps(f).into_iter().map(halves)).collect(),
        ScoreFormat::Decimal10 => std::iter::once("-".to_string()).chain((10..=100).map(|n| format!("{}.{}", n / 10, n % 10))).collect(),
        ScoreFormat::NoScore => Vec::new(),
        ScoreFormat::Step5 | ScoreFormat::Step10 | ScoreFormat::Step20 | ScoreFormat::Step25 => {
            let step = step_of(f).unwrap_or(5);
            (0..=100 / step).map(|i| (i * step).to_string()).collect()
        }
    }
}

/// The value kept for choice `i`, with Mihon's meaning (AniList's formats are stored out of 100).
pub fn score_from_choice(f: ScoreFormat, i: usize) -> f32 {
    let n = i as f32;
    match f {
        ScoreFormat::Point100 | ScoreFormat::Point10Decimal | ScoreFormat::Mal10 => n,
        ScoreFormat::Point10 => n * 10.0,
        ScoreFormat::Point5 => {
            if i == 0 { 0.0 } else { n * 20.0 - 10.0 }
        }
        ScoreFormat::Point3 => match i {
            0 => 0.0,
            1 => 35.0,
            2 => 60.0,
            _ => 85.0,
        },
        ScoreFormat::KitsuSimple | ScoreFormat::KitsuRegular | ScoreFormat::KitsuAdvanced => {
            if i == 0 { 0.0 } else { kitsu_steps(f).get(i - 1).copied().unwrap_or(0.0) }
        }
        ScoreFormat::Decimal10 => {
            if i == 0 { 0.0 } else { (i + 9) as f32 / 10.0 }
        }
        ScoreFormat::NoScore => 0.0,
        // The stored number is the value itself.
        ScoreFormat::Step5 | ScoreFormat::Step10 | ScoreFormat::Step20 | ScoreFormat::Step25 => n * step_of(f).unwrap_or(5) as f32,
    }
}

/// The choice a kept value falls on.
pub fn score_choice_of(f: ScoreFormat, stored: f32) -> usize {
    let Some(max) = score_choices(f).len().checked_sub(1) else { return 0 };
    let i = match f {
        ScoreFormat::Point100 | ScoreFormat::Point10Decimal | ScoreFormat::Mal10 => stored.round(),
        ScoreFormat::Point10 => (stored / 10.0).round(),
        ScoreFormat::Point5 => {
            if stored <= 0.0 { 0.0 } else { ((stored + 10.0) / 20.0).round() }
        }
        ScoreFormat::Point3 => {
            if stored <= 0.0 {
                0.0
            } else if stored <= 35.0 {
                1.0
            } else if stored <= 60.0 {
                2.0
            } else {
                3.0
            }
        }
        // The last step not above the kept value (what Kitsu's own site shows).
        ScoreFormat::KitsuSimple | ScoreFormat::KitsuRegular | ScoreFormat::KitsuAdvanced => kitsu_steps(f).iter().filter(|s| **s <= stored).count() as f32,
        ScoreFormat::Decimal10 => {
            let tenths = (stored * 10.0).round();
            if tenths < 10.0 { 0.0 } else { tenths - 9.0 }
        }
        ScoreFormat::NoScore => 0.0,
        ScoreFormat::Step5 | ScoreFormat::Step10 | ScoreFormat::Step20 | ScoreFormat::Step25 => (stored / step_of(f).unwrap_or(5) as f32).round(),
    };
    (i.max(0.0) as usize).min(max)
}

/// A kept value on a 0 to 100 scale.
pub fn score_to_100(f: ScoreFormat, stored: f32) -> u8 {
    let v = match f {
        ScoreFormat::Mal10 | ScoreFormat::Decimal10 => stored * 10.0,
        ScoreFormat::KitsuSimple | ScoreFormat::KitsuRegular | ScoreFormat::KitsuAdvanced => stored * 5.0,
        ScoreFormat::NoScore => 0.0,
        _ => stored,
    };
    v.round().clamp(0.0, 100.0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step_scores_keep_the_hundred_scale() {
        assert_eq!(score_choices(ScoreFormat::Step25), ["0", "25", "50", "75", "100"]);
        assert_eq!(score_from_choice(ScoreFormat::Step20, 3), 60.0);
        let five = score_choices(ScoreFormat::Step5);
        assert_eq!((five.len(), five[1].as_str(), five[20].as_str()), (21, "5", "100"));
        assert_eq!(score_choices(ScoreFormat::Step10).len(), 11);
        assert_eq!(score_choices(ScoreFormat::Step20), ["0", "20", "40", "60", "80", "100"]);
        // The stored number is the value itself, and a value between steps lands on the nearest one.
        assert_eq!(score_from_choice(ScoreFormat::Step5, 17), 85.0);
        assert_eq!(score_choice_of(ScoreFormat::Step20, 60.0), 3);
        assert_eq!(score_choice_of(ScoreFormat::Step25, 55.0), 2);
        assert_eq!(score_choice_of(ScoreFormat::Step10, 1000.0), 10);
        assert_eq!(score_to_100(ScoreFormat::Step20, 60.0), 60);
    }

    #[test]
    fn every_score_choice_round_trips() {
        for &f in ScoreFormat::ALL.iter().filter(|f| **f != ScoreFormat::NoScore) {
            let n = score_choices(f).len();
            assert!(n >= 4, "{f:?} has choices");
            for i in 0..n {
                assert_eq!(score_choice_of(f, score_from_choice(f, i)), i, "{f:?} choice {i}");
            }
        }
    }

    #[test]
    fn five_stars_and_three_faces_store_as_mihon_does() {
        assert_eq!(score_from_choice(ScoreFormat::Point5, 3), 50.0);
        assert_eq!(score_from_choice(ScoreFormat::Point3, 2), 60.0);
        assert_eq!(score_choices(ScoreFormat::Point10Decimal)[85], "8.5");
        assert_eq!(score_to_100(ScoreFormat::Mal10, 7.0), 70);
    }

    #[test]
    fn choice_lists_have_the_decided_words() {
        assert_eq!(score_choices(ScoreFormat::Point100).len(), 101);
        assert_eq!(score_choices(ScoreFormat::Point10Decimal).len(), 101);
        assert_eq!(score_choices(ScoreFormat::Point10Decimal)[0], "0.0");
        assert_eq!(score_choices(ScoreFormat::Point10Decimal)[100], "10.0");
        assert_eq!(score_choices(ScoreFormat::Point10), (0..=10).map(|i| i.to_string()).collect::<Vec<_>>());
        assert_eq!(score_choices(ScoreFormat::Point5)[0], "★ 0");
        assert_eq!(score_choices(ScoreFormat::Point5)[5], "★ 5");
        assert_eq!(score_choices(ScoreFormat::Point3), ["No score", "Didn't like it", "It was okay", "Liked it"]);
        assert_eq!(score_from_choice(ScoreFormat::Point10, 7), 70.0);
        assert_eq!(score_from_choice(ScoreFormat::Point5, 0), 0.0);
        assert_eq!(score_from_choice(ScoreFormat::Point3, 1), 35.0);
        assert_eq!(score_from_choice(ScoreFormat::Point3, 3), 85.0);
        assert_eq!(score_to_100(ScoreFormat::Point10, 70.0), 70);
    }

    #[test]
    fn kitsu_scores_are_kept_on_its_twenty_scale() {
        assert_eq!(score_from_choice(ScoreFormat::KitsuRegular, 3), 6.0);
        assert_eq!(score_from_choice(ScoreFormat::KitsuAdvanced, 1), 2.0);
        assert_eq!(score_from_choice(ScoreFormat::KitsuAdvanced, 19), 20.0);
        assert_eq!(score_choices(ScoreFormat::KitsuSimple), ["No score", "Awful", "Meh", "Good", "Great"]);
        assert_eq!(score_from_choice(ScoreFormat::KitsuSimple, 2), 8.0);
        assert_eq!(score_choice_of(ScoreFormat::KitsuSimple, 13.0), 2);
        assert_eq!(score_to_100(ScoreFormat::KitsuAdvanced, 17.0), 85);
    }

    #[test]
    fn kitsu_regular_and_advanced_have_the_decided_words() {
        let r = score_choices(ScoreFormat::KitsuRegular);
        assert_eq!((r.len(), r[0].as_str(), r[1].as_str(), r[3].as_str(), r[10].as_str()), (11, "\u{2605} 0", "\u{2605} 0.5", "\u{2605} 1.5", "\u{2605} 5"));
        let a = score_choices(ScoreFormat::KitsuAdvanced);
        assert_eq!((a.len(), a[0].as_str(), a[1].as_str(), a[2].as_str(), a[19].as_str()), (20, "0", "1", "1.5", "10"));
        // A stored value between steps shows the last step not above it; nothing stored shows the first.
        assert_eq!(score_choice_of(ScoreFormat::KitsuAdvanced, 17.0), 16);
        assert_eq!(score_choice_of(ScoreFormat::KitsuRegular, 5.0), 2);
        assert_eq!(score_choice_of(ScoreFormat::KitsuRegular, 0.0), 0);
        assert_eq!(score_choice_of(ScoreFormat::KitsuAdvanced, 1.0), 0);
        assert_eq!(score_to_100(ScoreFormat::KitsuSimple, 20.0), 100);
    }

    #[test]
    fn mangaupdates_score_is_a_decimal_from_one_to_ten() {
        let c = score_choices(ScoreFormat::Decimal10);
        assert_eq!((c[0].as_str(), c[1].as_str(), c.last().unwrap().as_str(), c.len()), ("-", "1.0", "10.0", 92));
        assert_eq!(score_from_choice(ScoreFormat::Decimal10, 2), 1.1);
        assert_eq!(score_from_choice(ScoreFormat::Decimal10, 0), 0.0);
        assert_eq!(score_choice_of(ScoreFormat::Decimal10, 8.5), 76);
        assert_eq!(score_choices(ScoreFormat::Decimal10)[76], "8.5");
        assert_eq!(score_to_100(ScoreFormat::Decimal10, 8.5), 85);
    }

    #[test]
    fn no_score_has_no_choices() {
        assert!(score_choices(ScoreFormat::NoScore).is_empty());
        assert_eq!(score_choice_of(ScoreFormat::NoScore, 5.0), 0);
        assert_eq!(score_from_choice(ScoreFormat::NoScore, 0), 0.0);
    }

    #[test]
    fn mal_style_ten_scores_are_times_ten_to_a_hundred() {
        assert_eq!(score_to_100(ScoreFormat::Mal10, 7.0), 70);
    }

    #[test]
    fn a_star_always_comes_first() {
        // Every form of every site: a star leads the word, never trails it.
        let mut with_star = 0;
        for &f in ScoreFormat::ALL {
            for c in score_choices(f) {
                if c.contains('\u{2605}') {
                    with_star += 1;
                    assert!(c.starts_with("\u{2605} "), "{f:?}: {c:?}");
                }
            }
        }
        assert!(with_star > 0);
    }
}
