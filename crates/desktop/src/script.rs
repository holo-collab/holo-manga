//! A test script for the window, for trying the app on a machine nobody is sitting at:
//! `HOLO_SCRIPT=steps.txt holo-desktop`. One step a line; places are in the app's units
//! (they grow with the screen's scale), times in milliseconds:
//!
//! ```text
//! wait 3000
//! click 120 300
//! move 400 300        # puts the pointer there without clicking
//! scroll -5          # wheel turns at the pointer; minus goes down the page
//! drag 400 600 0 -300
//! type One Piece
//! key enter          # enter, esc, backspace, f10, f11; ctrl+ holds Ctrl (Cmd on a Mac)
//! down 120 300       # presses the button and holds it
//! up 120 300         # lets it go
//! freeze            # real time stops moving anything; only tick does
//! tick 50            # moves every motion on by exactly 50 ms (and holds time still between
//!                    # ticks), so a picture can be taken at an exact moment of a motion
//! toast Library updated      # raises a message
//! toast_action addons Needs an add-on   # a message with a button (addons, settings or undo)
//! shot library.png   # a picture of the window
//! quit
//! ```

#[derive(Clone, Debug, PartialEq)]
pub enum ScriptKey {
    Enter,
    Escape,
    Backspace,
    Delete,
    Right,
    Left,
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
    Space,
    F10,
    F11,
    /// A letter, number or sign key.
    Char(char),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Wait(u64),
    Click(f32, f32),
    Down(f32, f32),
    Up(f32, f32),
    /// From here on real time moves nothing; only `tick` does.
    Freeze,
    /// Moves the motion on by this many milliseconds exactly (time stands still otherwise).
    Tick(u64),
    Move(f32, f32),
    Scroll(f32),
    Drag(f32, f32, f32, f32),
    Type(String),
    /// A key, with Ctrl held or not.
    Key { ctrl: bool, key: ScriptKey },
    Shot(String),
    /// Raises a message, with a button when one is named (addons, settings, undo).
    Toast { text: String, action: Option<String> },
    Quit,
}

fn numbers(rest: &str, n: usize, what: &str) -> Result<Vec<f32>, String> {
    let v: Vec<f32> = rest.split_whitespace().filter_map(|w| w.parse().ok()).collect();
    if v.len() == n && rest.split_whitespace().count() == n { Ok(v) } else { Err(what.to_string()) }
}

pub fn parse(text: &str) -> Result<Vec<Step>, String> {
    let mut steps = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let line = line.split(" #").next().unwrap_or("").trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (word, rest) = line.split_once(' ').map(|(w, r)| (w, r.trim())).unwrap_or((line, ""));
        let step = match word {
            "wait" => numbers(rest, 1, "wait needs a time").map(|v| Step::Wait(v[0] as u64)),
            "click" => numbers(rest, 2, "click needs x and y").map(|v| Step::Click(v[0], v[1])),
            "down" => numbers(rest, 2, "down needs x and y").map(|v| Step::Down(v[0], v[1])),
            "up" => numbers(rest, 2, "up needs x and y").map(|v| Step::Up(v[0], v[1])),
            "freeze" => Ok(Step::Freeze),
            "tick" => numbers(rest, 1, "tick needs a time").map(|v| Step::Tick(v[0] as u64)),
            "move" => numbers(rest, 2, "move needs x and y").map(|v| Step::Move(v[0], v[1])),
            "scroll" => numbers(rest, 1, "scroll needs a number of turns").map(|v| Step::Scroll(v[0])),
            "drag" => numbers(rest, 4, "drag needs x, y and how far").map(|v| Step::Drag(v[0], v[1], v[2], v[3])),
            "type" => Ok(Step::Type(rest.to_string())),
            "key" => {
                let (ctrl, name) = match rest.strip_prefix("ctrl+") {
                    Some(n) => (true, n),
                    None => (false, rest),
                };
                let key = match name {
                    "enter" => Some(ScriptKey::Enter),
                    "esc" => Some(ScriptKey::Escape),
                    "backspace" => Some(ScriptKey::Backspace),
                    "delete" => Some(ScriptKey::Delete),
                    "right" => Some(ScriptKey::Right),
                    "left" => Some(ScriptKey::Left),
                    "up" => Some(ScriptKey::Up),
                    "down" => Some(ScriptKey::Down),
                    "pageup" => Some(ScriptKey::PageUp),
                    "pagedown" => Some(ScriptKey::PageDown),
                    "home" => Some(ScriptKey::Home),
                    "end" => Some(ScriptKey::End),
                    "space" => Some(ScriptKey::Space),
                    "f10" => Some(ScriptKey::F10),
                    "f11" => Some(ScriptKey::F11),
                    n if n.chars().count() == 1 => n.chars().next().map(ScriptKey::Char),
                    _ => None,
                };
                key.map(|key| Step::Key { ctrl, key }).ok_or_else(|| format!("unknown key {name:?}"))
            }
            "toast" if !rest.is_empty() => Ok(Step::Toast { text: rest.to_string(), action: None }),
            "toast" => Err("toast needs the words".to_string()),
            "toast_action" => match rest.split_once(' ') {
                Some((a @ ("addons" | "settings" | "undo"), text)) if !text.trim().is_empty() => Ok(Step::Toast { text: text.trim().to_string(), action: Some(a.to_string()) }),
                _ => Err("toast_action needs addons, settings or undo, then the words".to_string()),
            },
            "shot" if !rest.is_empty() => Ok(Step::Shot(rest.to_string())),
            "shot" => Err("shot needs a file name".to_string()),
            "quit" => Ok(Step::Quit),
            other => Err(format!("unknown step {other:?}")),
        };
        steps.push(step.map_err(|e| format!("line {}: {e}", i + 1))?);
    }
    Ok(steps)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_are_read_one_a_line_skipping_notes_and_blanks() {
        let keys = parse("key right\nkey left\nkey space\nkey f11\n").unwrap();
        assert_eq!(keys, vec![Step::Key { ctrl: false, key: ScriptKey::Right }, Step::Key { ctrl: false, key: ScriptKey::Left }, Step::Key { ctrl: false, key: ScriptKey::Space }, Step::Key { ctrl: false, key: ScriptKey::F11 }]);
        let s = parse("wait 300\n\n# a note\nclick 10 20.5\nmove 5 6\nscroll -3\ndrag 1 2 3 -4\ntype One Piece\nkey esc\nshot a b.png\nquit\n").unwrap();
        assert_eq!(
            s,
            vec![
                Step::Wait(300),
                Step::Click(10.0, 20.5),
                Step::Move(5.0, 6.0),
                Step::Scroll(-3.0),
                Step::Drag(1.0, 2.0, 3.0, -4.0),
                Step::Type("One Piece".into()),
                Step::Key { ctrl: false, key: ScriptKey::Escape },
                Step::Shot("a b.png".into()),
                Step::Quit,
            ]
        );
    }

    #[test]
    fn down_up_and_tick_are_steps() {
        assert_eq!(parse("down 1 2\nfreeze\ntick 50\nup 1 2\n").unwrap(), vec![Step::Down(1.0, 2.0), Step::Freeze, Step::Tick(50), Step::Up(1.0, 2.0)]);
        assert!(parse("tick").is_err());
    }

    #[test]
    fn keys_can_be_held_with_ctrl_and_include_the_editing_and_page_keys() {
        let k = |ctrl, key| Step::Key { ctrl, key };
        assert_eq!(
            parse("key ctrl+v\nkey ctrl+left\nkey ctrl+backspace\nkey pagedown\nkey pageup\nkey home\nkey end\nkey delete\nkey up\nkey down\nkey a\nkey ctrl+esc\nkey f10\n").unwrap(),
            vec![
                k(true, ScriptKey::Char('v')),
                k(true, ScriptKey::Left),
                k(true, ScriptKey::Backspace),
                k(false, ScriptKey::PageDown),
                k(false, ScriptKey::PageUp),
                k(false, ScriptKey::Home),
                k(false, ScriptKey::End),
                k(false, ScriptKey::Delete),
                k(false, ScriptKey::Up),
                k(false, ScriptKey::Down),
                k(false, ScriptKey::Char('a')),
                k(true, ScriptKey::Escape),
                k(false, ScriptKey::F10),
            ]
        );
        assert_eq!(parse("key ctrl+").unwrap_err(), "line 1: unknown key \"\"");
    }

    #[test]
    fn a_wrong_line_says_which_and_why() {
        assert_eq!(parse("wait 1\nclick 10").unwrap_err(), "line 2: click needs x and y");
        assert_eq!(parse("jump").unwrap_err(), "line 1: unknown step \"jump\"");
        assert_eq!(parse("key f5").unwrap_err(), "line 1: unknown key \"f5\"");
    }

    #[test]
    fn a_message_step_has_words_and_may_name_a_button() {
        assert_eq!(parse("toast Library updated").unwrap(), vec![Step::Toast { text: "Library updated".into(), action: None }]);
        assert_eq!(parse("toast_action addons Needs an add-on").unwrap(), vec![Step::Toast { text: "Needs an add-on".into(), action: Some("addons".into()) }]);
        assert!(parse("toast").is_err());
        assert!(parse("toast_action fly Hello").is_err());
    }
}
