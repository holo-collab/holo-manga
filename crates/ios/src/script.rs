//! The test script (`--script=...`): touch steps the app feeds to itself.

#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Wait(u64),
    Tap(f32, f32),
    Tab(usize),
    Drag { from: (f32, f32), to: (f32, f32), ms: u64 },
    /// The steps below come from a script file (`--script-file=`), which acts by name.
    /// A touch on the thing with these words (or fixed name: `back`, `header:1`); `nth` picks among several.
    TapName { name: String, nth: Option<usize> },
    /// A touch at a place on the screen (fractions 0..1), for what has no words (the reader's tap zones).
    TapAt(f32, f32),
    LongName { name: String },
    Swipe { dir: Dir, area: Option<String> },
    /// Letters into the open typing line; `submit` presses its return key.
    Type { text: String, submit: bool },
    Back,
    /// Waits until the words are on screen (seconds, default 10) or fails.
    WaitFor { name: String, secs: u64 },
    /// Waits until nothing has changed on screen for a moment.
    WaitIdle,
    /// Waits until the words are gone from the screen (seconds, default 20) or fails ("Loading...").
    WaitGone { name: String, secs: u64 },
    Expect(String),
    ExpectNo(String),
    Shot(String),
    /// Writes what is on screen (every name a script can use) to a file in Documents.
    Dump(String),
    /// Restores the backup file with this name from Documents (the system picker is outside the app).
    RestoreFile(String),
    /// A line in the result file.
    Note(String),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Dir {
    Up,
    Down,
    Left,
    Right,
}

/// Splits `word "a b" c` into words, keeping quoted parts together.
fn words(line: &str) -> Vec<String> {
    let (mut out, mut cur, mut quoted, mut any) = (Vec::new(), String::new(), false, false);
    for c in line.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            c => cur.push(c),
        }
    }
    if any || !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// A script file: one step a line, `#` starts a note, names in double quotes.
/// `wait 500` (ms) · `tap "Settings"` · `tap-nth "Ch.1" 2` · `long-press "Ch.1"` · `swipe up [in "Library"]` ·
/// `type "One Piece"` / `type-submit "One Piece"` · `back` · `wait-for "Browse" [secs]` · `wait-idle` ·
/// `expect "x"` · `expect-no "x"` · `shot name` · `dump name` · `restore-file name.zip` · `note words`.
pub fn parse_file(text: &str) -> Result<Vec<Step>, String> {
    let mut out = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let w = words(line);
        let err = |m: &str| format!("line {}: {m}", i + 1);
        let arg = |n: usize| w.get(n).cloned().ok_or_else(|| err(&format!("{} needs more words", w[0])));
        out.push(match w[0].as_str() {
            "wait" => Step::Wait(arg(1)?.parse().map_err(|_| err("wait needs milliseconds"))?),
            "tap" => Step::TapName { name: arg(1)?, nth: None },
            "tap-at" => Step::TapAt(arg(1)?.parse().map_err(|_| err("tap-at needs x and y as fractions"))?, arg(2)?.parse().map_err(|_| err("tap-at needs x and y as fractions"))?),
            "tap-nth" => Step::TapName { name: arg(1)?, nth: Some(arg(2)?.parse().map_err(|_| err("tap-nth needs a number from 0"))?) },
            "long-press" => Step::LongName { name: arg(1)? },
            "swipe" => {
                let dir = match arg(1)?.as_str() {
                    "up" => Dir::Up,
                    "down" => Dir::Down,
                    "left" => Dir::Left,
                    "right" => Dir::Right,
                    _ => return Err(err("swipe needs up, down, left or right")),
                };
                let area = if w.get(2).map(String::as_str) == Some("in") { Some(arg(3)?) } else { None };
                Step::Swipe { dir, area }
            }
            "type" => Step::Type { text: arg(1)?, submit: false },
            "type-submit" => Step::Type { text: arg(1)?, submit: true },
            "back" => Step::Back,
            "wait-for" => Step::WaitFor { name: arg(1)?, secs: w.get(2).and_then(|s| s.parse().ok()).unwrap_or(10) },
            "wait-idle" => Step::WaitIdle,
            "wait-gone" => Step::WaitGone { name: arg(1)?, secs: w.get(2).and_then(|s| s.parse().ok()).unwrap_or(20) },
            "expect" => Step::Expect(arg(1)?),
            "expect-no" => Step::ExpectNo(arg(1)?),
            "shot" => Step::Shot(arg(1)?),
            "dump" => Step::Dump(arg(1)?),
            "restore-file" => Step::RestoreFile(arg(1)?),
            "note" => Step::Note(line.strip_prefix("note").unwrap_or("").trim().to_string()),
            other => return Err(err(&format!("unknown step {other:?}"))),
        });
    }
    Ok(out)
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
    fn a_script_file_acts_by_name_with_quoted_words() {
        let s = parse_file("# a note\ntap \"Add to library\"\ntap-nth Ch.1 1\nswipe up in \"Library\"\ntype-submit \"One Piece\"\nwait-for Browse 20\nback\nexpect-no \"Retry\"").unwrap();
        assert_eq!(
            s,
            vec![
                Step::TapName { name: "Add to library".into(), nth: None },
                Step::TapName { name: "Ch.1".into(), nth: Some(1) },
                Step::Swipe { dir: Dir::Up, area: Some("Library".into()) },
                Step::Type { text: "One Piece".into(), submit: true },
                Step::WaitFor { name: "Browse".into(), secs: 20 },
                Step::Back,
                Step::ExpectNo("Retry".into()),
            ]
        );
        assert!(parse_file("tap").unwrap_err().contains("line 1"));
        assert!(parse_file("dance").unwrap_err().contains("unknown"));
    }

    #[test]
    fn steps_are_read_in_order_and_bad_ones_skipped() {
        let s = parse("wait:100;tap:0.5,0.25;oops:1;tab:2;drag:0.1,0.2,0.3,0.4,500");
        assert_eq!(s, vec![Step::Wait(100), Step::Tap(0.5, 0.25), Step::Tab(2), Step::Drag { from: (0.1, 0.2), to: (0.3, 0.4), ms: 500 }]);
    }
}
