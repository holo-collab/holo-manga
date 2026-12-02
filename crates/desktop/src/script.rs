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
//! key enter          # enter, esc, backspace
//! shot library.png   # a picture of the window
//! quit
//! ```

#[derive(Clone, Debug, PartialEq)]
pub enum ScriptKey {
    Enter,
    Escape,
    Backspace,
    Right,
    Left,
    Space,
    F11,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Wait(u64),
    Click(f32, f32),
    Move(f32, f32),
    Scroll(f32),
    Drag(f32, f32, f32, f32),
    Type(String),
    Key(ScriptKey),
    Shot(String),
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
            "move" => numbers(rest, 2, "move needs x and y").map(|v| Step::Move(v[0], v[1])),
            "scroll" => numbers(rest, 1, "scroll needs a number of turns").map(|v| Step::Scroll(v[0])),
            "drag" => numbers(rest, 4, "drag needs x, y and how far").map(|v| Step::Drag(v[0], v[1], v[2], v[3])),
            "type" => Ok(Step::Type(rest.to_string())),
            "key" => match rest {
                "enter" => Ok(Step::Key(ScriptKey::Enter)),
                "esc" => Ok(Step::Key(ScriptKey::Escape)),
                "backspace" => Ok(Step::Key(ScriptKey::Backspace)),
                "right" => Ok(Step::Key(ScriptKey::Right)),
                "left" => Ok(Step::Key(ScriptKey::Left)),
                "space" => Ok(Step::Key(ScriptKey::Space)),
                "f11" => Ok(Step::Key(ScriptKey::F11)),
                _ => Err("key is enter, esc or backspace".to_string()),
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
        assert_eq!(keys, vec![Step::Key(ScriptKey::Right), Step::Key(ScriptKey::Left), Step::Key(ScriptKey::Space), Step::Key(ScriptKey::F11)]);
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
                Step::Key(ScriptKey::Escape),
                Step::Shot("a b.png".into()),
                Step::Quit,
            ]
        );
    }

    #[test]
    fn a_wrong_line_says_which_and_why() {
        assert_eq!(parse("wait 1\nclick 10").unwrap_err(), "line 2: click needs x and y");
        assert_eq!(parse("jump").unwrap_err(), "line 1: unknown step \"jump\"");
        assert_eq!(parse("key f5").unwrap_err(), "line 1: key is enter, esc or backspace");
    }
}
