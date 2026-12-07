use crate::trackers::ScoreFormat;

pub fn score_choices(f: ScoreFormat) -> Vec<String> {
    match f {
        ScoreFormat::Point100 => (0..=100).map(|i| i.to_string()).collect(),
        ScoreFormat::Point10Decimal => (0..=100).map(|i| format!("{}.{}", i / 10, i % 10)).collect(),
        ScoreFormat::Point10 | ScoreFormat::Mal10 => (0..=10).map(|i| i.to_string()).collect(),
        ScoreFormat::Point5 => (0..=5).map(|i| format!("{i} \u{2605}")).collect(),
        ScoreFormat::Point3 => ["No score", "Didn't like it", "It was okay", "Liked it"].map(String::from).to_vec(),
    }
}

/// The value kept for choice `i`, with Mihon's meaning (AniList's formats are stored out of 100).
pub fn score_from_choice(f: ScoreFormat, i: usize) -> f32 {
    let i = i as f32;
    match f {
        ScoreFormat::Point100 | ScoreFormat::Point10Decimal | ScoreFormat::Mal10 => i,
        ScoreFormat::Point10 => i * 10.0,
        ScoreFormat::Point5 => {
            if i == 0.0 { 0.0 } else { i * 20.0 - 10.0 }
        }
        ScoreFormat::Point3 => match i as usize {
            0 => 0.0,
            1 => 35.0,
            2 => 60.0,
            _ => 85.0,
        },
    }
}

/// The choice a kept value falls on.
pub fn score_choice_of(f: ScoreFormat, stored: f32) -> usize {
    let max = score_choices(f).len() - 1;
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
    };
    (i.max(0.0) as usize).min(max)
}

/// A kept value on a 0 to 100 scale.
pub fn score_to_100(f: ScoreFormat, stored: f32) -> u8 {
    let v = match f {
        ScoreFormat::Mal10 => stored * 10.0,
        _ => stored,
    };
    v.round().clamp(0.0, 100.0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [ScoreFormat; 6] = [
        ScoreFormat::Point100,
        ScoreFormat::Point10Decimal,
        ScoreFormat::Point10,
        ScoreFormat::Point5,
        ScoreFormat::Point3,
        ScoreFormat::Mal10,
    ];

    #[test]
    fn every_score_choice_round_trips() {
        for f in ALL {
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
        assert_eq!(score_choices(ScoreFormat::Point5)[0], "0 ★");
        assert_eq!(score_choices(ScoreFormat::Point5)[5], "5 ★");
        assert_eq!(score_choices(ScoreFormat::Point3), ["No score", "Didn't like it", "It was okay", "Liked it"]);
        assert_eq!(score_from_choice(ScoreFormat::Point10, 7), 70.0);
        assert_eq!(score_from_choice(ScoreFormat::Point5, 0), 0.0);
        assert_eq!(score_from_choice(ScoreFormat::Point3, 1), 35.0);
        assert_eq!(score_from_choice(ScoreFormat::Point3, 3), 85.0);
        assert_eq!(score_to_100(ScoreFormat::Point10, 70.0), 70);
    }
}
