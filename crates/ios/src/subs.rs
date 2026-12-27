//! Subtitle text for the player: the shared player keeps the chosen subtitle as one text document
//! (SubRip, WebVTT or ASS, or the one-line document made from a line the stream itself carries);
//! this reads the lines and times out of it so the app can show the line for the playing position.

#[derive(Clone, Debug, PartialEq)]
pub struct Cue {
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
}

/// `h:mm:ss.cc`, `hh:mm:ss,mmm` or `mm:ss.mmm` as milliseconds.
fn time_ms(s: &str) -> Option<i64> {
    let s = s.trim().replace(',', ".");
    let (whole, frac) = s.split_once('.').unwrap_or((s.as_str(), "0"));
    let parts: Vec<i64> = whole.split(':').map(|p| p.trim().parse::<i64>()).collect::<Result<_, _>>().ok()?;
    let secs = match parts.as_slice() {
        [m, s] => m * 60 + s,
        [h, m, s] => h * 3600 + m * 60 + s,
        _ => return None,
    };
    let digits: String = frac.chars().take_while(|c| c.is_ascii_digit()).take(3).collect();
    let ms = if digits.is_empty() { 0 } else { digits.parse::<i64>().ok()? * 10i64.pow(3 - digits.len() as u32) };
    Some(secs * 1000 + ms)
}

/// Takes out `<i>`-style tags, `{\an8}`-style overrides and ASS line breaks.
fn clean(t: &str) -> String {
    let mut out = String::new();
    let (mut tag, mut over) = (false, false);
    let mut chars = t.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '<' if !over => tag = true,
            '>' if tag => tag = false,
            '{' if !tag => over = true,
            '}' if over => over = false,
            '\\' if !tag && !over && matches!(chars.peek(), Some('N') | Some('n')) => {
                chars.next();
                out.push('\n');
            }
            _ if tag || over => {}
            _ => out.push(c),
        }
    }
    out.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&nbsp;", " ").trim().to_string()
}

pub fn parse(doc: &str) -> Vec<Cue> {
    let mut cues = Vec::new();
    let doc = doc.replace("\r\n", "\n").replace('\r', "\n");
    let doc = doc.trim_start_matches('\u{feff}');
    if doc.contains("[Events]") {
        // ASS / SSA: `Dialogue: layer,start,end,style,name,marginL,marginR,marginV,effect,text`
        for l in doc.lines() {
            let Some(rest) = l.strip_prefix("Dialogue:") else { continue };
            let f: Vec<&str> = rest.splitn(10, ',').collect();
            if f.len() < 10 {
                continue;
            }
            if let (Some(a), Some(b)) = (time_ms(f[1]), time_ms(f[2])) {
                let text = clean(f[9]);
                if !text.is_empty() {
                    cues.push(Cue { start_ms: a, end_ms: b, text });
                }
            }
        }
    } else {
        for block in doc.split("\n\n") {
            let lines: Vec<&str> = block.lines().collect();
            let Some(at) = lines.iter().position(|l| l.contains("-->")) else { continue };
            let Some((a, b)) = lines[at].split_once("-->") else { continue };
            // Settings after the end time (`align:start`) are not part of it.
            let b = b.trim().split_whitespace().next().unwrap_or("");
            if let (Some(a), Some(b)) = (time_ms(a), time_ms(b)) {
                let text = clean(&lines[at + 1..].join("\n"));
                if !text.is_empty() {
                    cues.push(Cue { start_ms: a, end_ms: b, text });
                }
            }
        }
    }
    cues.sort_by_key(|c| c.start_ms);
    cues
}

/// The lines on screen at `ms` (cues that overlap are shown together).
pub fn at(cues: &[Cue], ms: i64) -> String {
    cues.iter().filter(|c| c.start_ms <= ms && ms < c.end_ms).map(|c| c.text.as_str()).collect::<Vec<_>>().join("\n")
}

/// The next cue start or end strictly after `pos_ms`, so `AVPlayerLayer` can sleep with
/// `CADisplayLink` paused and wake only when a plain-text `.srt`/`.vtt` line changes.
pub fn next_change_ms(cues: &[Cue], pos_ms: i64) -> Option<i64> {
    let mut best: Option<i64> = None;
    for c in cues {
        for t in [c.start_ms, c.end_ms] {
            if t > pos_ms {
                best = Some(best.map_or(t, |b| b.min(t)));
            }
        }
    }
    best
}

/// Where the line's bottom edge goes (points from the top): just above the picture's bottom edge, and above
/// the seek bar while the controls are showing, so the line is never drawn over them.
pub fn caption_bottom(picture_bottom: f64, controls_showing: bool, bar_top: f64) -> f64 {
    if controls_showing { picture_bottom.min(bar_top - 8.0) } else { picture_bottom }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subrip_webvtt_and_ass_are_read() {
        let srt = "1\n00:00:01,000 --> 00:00:02,500\nHello <i>there</i>\n\n2\n00:00:03,000 --> 00:00:04,000\nBye\n";
        let c = parse(srt);
        assert_eq!((c.len(), c[0].start_ms, c[0].end_ms, c[0].text.as_str()), (2, 1000, 2500, "Hello there"));
        let vtt = "WEBVTT\n\n00:01.500 --> 00:03.000 align:start\nFirst\nsecond line\n\ncue2\n01:00:00.000 --> 01:00:01.000\nLate\n";
        let c = parse(vtt);
        assert_eq!((c[0].start_ms, c[0].end_ms, c[0].text.as_str()), (1500, 3000, "First\nsecond line"));
        assert_eq!(c[1].start_ms, 3_600_000, "an identifier line before the time is allowed");
        let ass = "[Script Info]\n\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\nDialogue: 0,0:00:05.00,0:00:07.50,Default,,0,0,0,,{\\an8}Up top\\Nsecond, with a comma\n";
        let c = parse(ass);
        assert_eq!((c[0].start_ms, c[0].end_ms, c[0].text.as_str()), (5000, 7500, "Up top\nsecond, with a comma"));
    }

    #[test]
    fn the_line_for_a_position_and_the_one_line_document_of_a_live_stream() {
        let c = parse("1\n00:00:01,000 --> 00:00:02,000\nA\n\n2\n00:00:01,500 --> 00:00:03,000\nB\n");
        assert_eq!(at(&c, 500), "");
        assert_eq!(at(&c, 1200), "A");
        assert_eq!(at(&c, 1700), "A\nB");
        assert_eq!(at(&c, 3000), "", "the end time is not inside");
        // What the shared player makes of a line the stream itself delivers: it lasts as long as the video.
        let live = parse("1\n00:00:00,000 --> 99:59:59,000\nENGLISH LINE ONE\n");
        assert_eq!(at(&live, 7_200_000), "ENGLISH LINE ONE");
        assert!(parse("").is_empty() && parse("nothing here").is_empty());
    }

    #[test]
    fn the_line_clears_the_controls_while_they_show() {
        assert_eq!(caption_bottom(380.0, false, 300.0), 380.0, "no controls: just above the picture's edge");
        assert_eq!(caption_bottom(380.0, true, 300.0), 292.0, "controls: above the seek bar");
        assert_eq!(caption_bottom(280.0, true, 300.0), 280.0, "a picture that ends higher stays where it is");
    }
}
