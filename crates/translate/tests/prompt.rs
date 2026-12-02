//! The words sent to the service, and reading what comes back.

use holo_translate::mask::Mask;
use holo_translate::page::{PageText, TextBox};
use holo_translate::prompt;
use holo_translate::sorter::Kind;
use std::collections::BTreeMap;

fn tb(n: usize, kind: Kind, box_: [usize; 4], text: &str) -> TextBox {
    TextBox { n, kind, box_, text: text.into(), bubble: None }
}

fn want(pairs: &[((usize, usize), &str)]) -> BTreeMap<(usize, usize), String> {
    pairs.iter().map(|(k, v)| (*k, v.to_string())).collect()
}

#[test]
fn system_names_the_language() {
    let s = prompt::system("Brazilian Portuguese");
    assert!(s.contains("natural Brazilian Portuguese"));
    assert!(!s.contains("{language}"));
}

#[test]
fn user_text_lists_each_box_once() {
    let a = PageText {
        boxes: vec![
            tb(1, Kind::TextInBubble, [0, 0, 200, 100], "그게 부모님한테"),
            tb(2, Kind::TextOnArt, [0, 200, 100, 260], "아직"),
        ],
        bubbles: vec![],
        ink: Mask::new(1, 1),
    };
    let b = PageText { boxes: vec![tb(1, Kind::TextInBubble, [0, 0, 120, 300], "但是")], bubbles: vec![], ink: Mask::new(1, 1) };
    let t = prompt::user_text(&[(3, &a), (4, &b)]);
    let lines: Vec<&str> = t.lines().collect();
    assert_eq!(lines[0], "Page 3");
    assert!(lines[1].starts_with("3-1  [balloon, room for about ") && lines[1].ends_with("]  그게 부모님한테"), "{}", lines[1]);
    assert!(lines[2].starts_with("3-2  [on the artwork, room for about "), "{}", lines[2]);
    assert_eq!(lines[3], "Page 4");
    assert!(lines[4].starts_with("4-1  [balloon,") && lines[4].ends_with("但是"));
    assert_eq!(lines.len(), 5);
}

#[test]
fn plain_list_is_read() {
    let got = prompt::parse("3-1 Ugh\n4-6 Thank you, honey...\nnotes: the wife is Chisako\n");
    assert_eq!(got, want(&[((3, 1), "Ugh"), ((4, 6), "Thank you, honey...")]));
    assert_eq!(prompt::notes("3-1 Ugh\nnotes: the wife is Chisako\n").as_deref(), Some("the wife is Chisako"));
}

#[test]
fn missing_and_repeated_boxes() {
    let got = prompt::parse("1-1 Hi\n1-1 Again\n1-3 Bye\nnotes: x");
    assert_eq!(got, want(&[((1, 1), "Hi"), ((1, 3), "Bye")]));
}

#[test]
fn wrapped_in_a_code_fence() {
    let got = prompt::parse("```\n1-1 Hello\n1-2 There\n```");
    assert_eq!(got, want(&[((1, 1), "Hello"), ((1, 2), "There")]));
}

#[test]
fn a_sentence_before_and_after() {
    let got = prompt::parse("Sure! Here is the translation:\n1-1 Hello\nI translated every box.");
    assert_eq!(got, want(&[((1, 1), "Hello")]));
}

#[test]
fn said_twice_first_answer_wins() {
    let got = prompt::parse("1-1 Hello\n1-2 Bye\n\n1-1 Hello again\n1-2 Bye again");
    assert_eq!(got, want(&[((1, 1), "Hello"), ((1, 2), "Bye")]));
}

#[test]
fn sound_effects_and_labels_are_not_drawn() {
    let got = prompt::parse("2-1 SFX: click\n2-2 balloon: Who are you?\n2-3 [on the artwork, room for about 9 characters] Hey\n2-4 [balloon] Yo");
    assert_eq!(got, want(&[((2, 2), "Who are you?"), ((2, 3), "Hey"), ((2, 4), "Yo")]));
}

#[test]
fn commentary_is_dropped() {
    let got = prompt::parse("1-1 The OCR text here is garbled and untranslatable\n1-2 Fine");
    assert_eq!(got, want(&[((1, 2), "Fine")]));
}

#[test]
fn nothing_usable_is_empty() {
    assert!(prompt::parse("I cannot help with that.").is_empty());
    assert!(prompt::parse("").is_empty());
}

#[test]
fn colon_or_dot_after_the_number_is_accepted() {
    let got = prompt::parse("1-1: Hello\n1-2. There\n1-3 Fine");
    assert_eq!(got, want(&[((1, 1), "Hello"), ((1, 2), "There"), ((1, 3), "Fine")]));
}

#[test]
fn seeing_instructions_say_the_pictures_are_the_original() {
    let s = prompt::system_seeing("English");
    assert!(s.starts_with(&prompt::system("English")), "the usual rules come first");
    assert!(s.contains("picture"));
}

fn page_with_two_boxes() -> (image::RgbImage, PageText) {
    let im = image::RgbImage::from_pixel(800, 1200, image::Rgb([255, 255, 255]));
    let t = PageText {
        boxes: vec![
            tb(1, Kind::TextInBubble, [100, 100, 300, 400], "いや"),
            tb(2, Kind::TextOnArt, [500, 0, 790, 1200], "とても長い"),
            tb(3, Kind::TextInBubble, [10, 10, 40, 40], "  "),
        ],
        bubbles: vec![],
        ink: Mask::new(800, 1200),
    };
    (im, t)
}

#[test]
fn each_box_with_text_gets_a_labelled_picture() {
    let (im, t) = page_with_two_boxes();
    let pics = prompt::pictures(&[(4, &t, &im)]);
    let labels: Vec<&str> = pics.iter().map(|p| p.label.as_str()).collect();
    assert_eq!(labels, ["4-1", "4-2"], "an empty box is not sent, as in the words");
    for p in &pics {
        assert_eq!(&p.jpeg[..2], &[0xFF, 0xD8], "a JPEG");
    }
    let first = image::load_from_memory(&pics[0].jpeg).unwrap();
    assert!(first.width() > 200 && first.height() > 300, "the box with a margin round it: {}x{}", first.width(), first.height());
}

#[test]
fn a_big_box_is_shrunk() {
    let (im, t) = page_with_two_boxes();
    let pics = prompt::pictures(&[(1, &t, &im)]);
    let tall = image::load_from_memory(&pics[1].jpeg).unwrap();
    assert!(tall.width().max(tall.height()) <= prompt::PICTURE_SIDE, "{}x{}", tall.width(), tall.height());
}
