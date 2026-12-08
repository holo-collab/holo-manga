//! What the status bar does: its writing follows the app's look, and in the reader it is light
//! on the black page and goes away with the reader's own bars.

/// `(light writing, hidden)` for the screen the person is on.
pub fn status(reader_open: bool, reader_bars_shown: bool, app_dark: bool) -> (bool, bool) {
    if reader_open {
        // The reader's page is always black, whatever the look is.
        return (true, !reader_bars_shown);
    }
    (app_dark, false)
}

#[cfg(test)]
mod tests {
    use super::status;

    #[test]
    fn the_writing_follows_the_look_outside_the_reader() {
        assert_eq!(status(false, false, true), (true, false));
        assert_eq!(status(false, false, false), (false, false));
        // The reader's bars say nothing outside the reader.
        assert_eq!(status(false, true, false), (false, false));
    }

    #[test]
    fn the_reader_is_light_on_black_and_hides_the_bar_with_its_own_bars() {
        for dark in [false, true] {
            assert_eq!(status(true, true, dark), (true, false), "bars shown");
            assert_eq!(status(true, false, dark), (true, true), "bars hidden");
        }
    }
}
