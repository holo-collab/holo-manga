use holo_translate::font::{Font, LANGUAGES};

/// Every letter a language uses must be in the font its pages are lettered
/// with; a missing one is dropped from the page.
#[test]
fn each_language_is_lettered_in_a_font_that_has_its_letters() {
    for (name, letters) in LANGUAGES {
        let font = Font::for_language(name).unwrap();
        let missing: String = letters.chars().chain('a'..='z').chain('A'..='Z').filter(|c| !font.has(*c)).collect();
        assert!(missing.is_empty(), "{name} in {}: missing {missing:?}", font.name());
    }
}

#[test]
fn comic_neue_stays_where_it_has_the_letters() {
    assert_eq!(Font::for_language("English").unwrap().name(), "Comic Neue");
    assert_eq!(Font::for_language("Spanish").unwrap().name(), "Comic Neue");
    assert_eq!(Font::for_language("Vietnamese").unwrap().name(), "Pangolin");
    assert_eq!(Font::for_language("Russian").unwrap().name(), "Pangolin");
}

#[test]
fn a_language_not_in_the_list_gets_the_usual_font() {
    assert_eq!(Font::for_language("Klingon").unwrap().name(), "Comic Neue");
}

#[test]
fn the_list_starts_with_english_and_indonesian() {
    let names: Vec<&str> = LANGUAGES.iter().map(|l| l.0).collect();
    assert_eq!(&names[..2], &["English", "Indonesian"]);
    for want in ["Spanish", "Vietnamese", "Turkish", "Russian", "Polish", "Filipino"] {
        assert!(names.contains(&want), "{want} missing");
    }
}
