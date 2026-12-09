//! Names for the things on screen, for the test script (`tap "Settings"`, `tap "back"`): the
//! host collects the words the page drew (with their places) and this finds the one a script
//! means. Buttons without words get fixed names from the same rectangles the taps use.

use super::*;

/// One thing a script can name: its words (or fixed name) and its box, in pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Shown {
    pub fn centre(&self) -> (f32, f32) {
        (self.x + self.w * 0.5, self.y + self.h * 0.5)
    }
}

fn norm(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// What is on screen, one name per line (what a failed lookup prints).
pub fn listing(shown: &[Shown]) -> String {
    let mut out = String::new();
    for (i, s) in shown.iter().enumerate() {
        out.push_str(&format!("  {i}: {:?} at {:.0},{:.0} {:.0}x{:.0}\n", s.text, s.x, s.y, s.w, s.h));
    }
    out
}

/// The thing a script names. Whole words first (ignoring case and spacing), then words that
/// only contain the name. Several matches are an error unless `nth` (from 0, in drawing
/// order) says which; no match is an error that lists everything there is.
pub fn find<'a>(shown: &'a [Shown], name: &str, nth: Option<usize>) -> Result<&'a Shown, String> {
    let want = norm(name);
    let exact: Vec<&Shown> = shown.iter().filter(|s| norm(&s.text) == want).collect();
    let hits = if exact.is_empty() { shown.iter().filter(|s| norm(&s.text).contains(&want)).collect() } else { exact };
    match (hits.len(), nth) {
        (0, _) => Err(format!("nothing on screen is named {name:?}; on screen:\n{}", listing(shown))),
        (1, None) => Ok(hits[0]),
        (n, Some(i)) if i < n => Ok(hits[i]),
        (n, Some(i)) => Err(format!("{name:?} has {n} matches, no number {i}:\n{}", listing(&hits.iter().map(|s| (*s).clone()).collect::<Vec<_>>()))),
        (n, None) => Err(format!("{name:?} matches {n} things (use tap-nth):\n{}", listing(&hits.iter().map(|s| (*s).clone()).collect::<Vec<_>>()))),
    }
}

impl AppState {
    /// The fixed names of the controls that have no words: `back`, and `header:1`, `header:2`
    /// ... for the header's trailing boxes in their documented order (see `header_spec`).
    /// From the same rectangles the taps use.
    pub fn script_targets(&self) -> Vec<Shown> {
        let mut v = Vec::new();
        let mut add = |name: String, r: Rect| v.push(Shown { text: name, x: r.x, y: r.y, w: r.w, h: r.h });
        if let Some(r) = self.back_rect() {
            add("back".to_string(), r);
        }
        if self.header_spec().is_some() {
            let h = self.header_rects();
            for i in 0..h.n_boxes {
                add(format!("header:{}", i + 1), h.boxes[i]);
            }
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(t: &str, x: f32) -> Shown {
        Shown { text: t.to_string(), x, y: 10.0, w: 40.0, h: 20.0 }
    }

    #[test]
    fn a_name_finds_its_words_ignoring_case_and_spacing() {
        let on = vec![s("Library", 0.0), s("Updates", 50.0), s("More  Settings", 100.0)];
        assert_eq!(find(&on, "library", None).unwrap().x, 0.0);
        assert_eq!(find(&on, " More Settings ", None).unwrap().x, 100.0);
        assert_eq!(find(&on, "library", None).unwrap().centre(), (20.0, 20.0));
    }

    #[test]
    fn whole_words_beat_words_that_only_contain_the_name() {
        let on = vec![s("Download all 8", 0.0), s("Download", 50.0)];
        assert_eq!(find(&on, "Download", None).unwrap().x, 50.0);
        assert_eq!(find(&on, "all 8", None).unwrap().x, 0.0);
    }

    #[test]
    fn two_matches_fail_loudly_unless_a_number_is_given() {
        let on = vec![s("Ch.1", 0.0), s("Ch.1", 50.0), s("Ch.2", 100.0)];
        let e = find(&on, "Ch.1", None).unwrap_err();
        assert!(e.contains("matches 2 things") && e.contains("tap-nth"), "{e}");
        assert_eq!(find(&on, "Ch.1", Some(1)).unwrap().x, 50.0);
        assert!(find(&on, "Ch.1", Some(2)).unwrap_err().contains("no number 2"));
    }

    #[test]
    fn nothing_found_lists_what_is_there() {
        let on = vec![s("Library", 0.0), s("Browse", 50.0)];
        let e = find(&on, "History", None).unwrap_err();
        assert!(e.contains("\"Library\"") && e.contains("\"Browse\""), "{e}");
    }
}
