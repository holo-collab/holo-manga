//! The plain rules of the waiting list: how long to wait after a failure, how a chapter number
//! becomes a progress number, and (Task 6) what to send.

use crate::entry::{ListEntry, Write};
use crate::link::TrackLink;
use crate::store::{Field, Wish};
use crate::trackers::{Status, status_of};

pub const RETRY_WAITS_MS: [i64; 5] = [60_000, 300_000, 1_800_000, 7_200_000, 21_600_000];
pub const STUCK_AFTER_MS: i64 = 14 * 24 * 3_600_000;
pub const LOG_KEEP: usize = 1_000;

/// How long to wait after the `tries`-th failure: one minute, five, thirty, two hours, then six hours every time.
pub fn retry_wait_ms(tries: u32) -> i64 {
    let i = (tries.max(1) as usize - 1).min(RETRY_WAITS_MS.len() - 1);
    RETRY_WAITS_MS[i]
}

/// The progress number to send for a chapter or episode number, or None when it should not
/// move progress (no number, or no more than the offset).
pub fn progress_for(number: f32, offset: i32) -> Option<i32> {
    if !number.is_finite() || number < 0.0 {
        return None;
    }
    let p = number.floor() as i32 - offset;
    (p > 0).then_some(p)
}

/// What to do for one title on one site.
#[derive(Clone, Debug, PartialEq)]
pub enum Plan {
    Send(Write),
    Add(Write),
    Nothing(&'static str),
}

/// What to send for the wishes of one title on one site, given the list's own entry (None when
/// the list has none). The list's progress is never lowered unless the number was typed by hand.
/// A status wish carries the site's own status number (the one a `TrackLink` keeps), a score wish the
/// site's own score, a date wish a moment in milliseconds (0 clears) and a private wish 0 or 1.
/// An add wish carries the progress to start with (0 for none).
pub fn plan(wishes: &[Wish], link: &TrackLink, list: Option<&ListEntry>, now_ms: i64) -> Plan {
    let have = list.is_some();
    let base = list.cloned().unwrap_or_default();
    let mut w = Write::default();
    let (mut ahead, mut same) = (false, false);

    // What the wishes ask for.
    let mut cand: Option<(i32, bool)> = None;
    let (mut status, mut score, mut start, mut finish, mut private) = (None, None, None, None, None);
    let mut first_read = 0i64;
    let take = |v: i32, hand: bool, cand: &mut Option<(i32, bool)>| {
        *cand = Some(match *cand {
            None => (v, hand),
            Some(_) if hand => (v, true),
            Some((cv, true)) => (cv, true),
            Some((cv, false)) => (cv.max(v), false),
        });
    };
    for x in wishes {
        if x.first_read_ms != 0 && (first_read == 0 || x.first_read_ms < first_read) {
            first_read = x.first_read_ms;
        }
        match x.field {
            Field::Progress => take(x.value as i32, x.by_hand, &mut cand),
            Field::Add if x.value >= 1.0 => take(x.value as i32, false, &mut cand),
            Field::Add | Field::Remove => {}
            Field::Status => status = status_of(x.tracker, x.value as i32),
            Field::Score => score = Some(x.value as f32),
            Field::Start => start = Some(x.value as i64),
            Field::Finish => finish = Some(x.value as i64),
            Field::Private => private = Some(x.value != 0.0),
        }
    }

    // Progress, and what follows from it. More read here than the site knows chapters of is
    // capped at the site's total (a number typed by hand is sent as typed).
    let total = if base.total > 0 { base.total } else { link.total_chapters.max(0) };
    let mut forward = None;
    if let Some((p, hand)) = cand.filter(|(p, _)| *p > 0) {
        let p = if !hand && total > 0 { p.min(total) } else { p };
        if !have || p > base.progress {
            w.progress = Some(p);
            forward = Some(p);
        } else if hand && p < base.progress {
            w.progress = Some(p);
        } else if hand {
            same = true;
        } else {
            ahead = true;
        }
    }
    if let (Some(p), None) = (forward, status) {
        let cur = if have { base.status } else { None };
        let from_start = matches!(cur, None | Some(Status::Planned) | Some(Status::Considering));
        // On hold and Dropped are the person's own choice: reading on does not undo them.
        let chosen = matches!(cur, Some(Status::OnHold | Status::Dropped));
        if total > 0 && p >= total {
            if cur != Some(Status::Completed) && !chosen {
                w.status = Some(Status::Completed);
                if base.finish_ms == 0 && finish.is_none() {
                    w.finish_ms = Some(now_ms);
                }
                if from_start && base.start_ms == 0 && start.is_none() {
                    w.start_ms = Some(if first_read != 0 { first_read } else { now_ms });
                }
            }
        } else if from_start {
            w.status = Some(Status::Reading);
            if base.start_ms == 0 && start.is_none() {
                w.start_ms = Some(if first_read != 0 { first_read } else { now_ms });
            }
        }
    }

    // Fields that change only from their own wishes.
    let mut field = |differs: bool| {
        if !differs {
            same = true;
        }
        differs
    };
    if let Some(s) = status {
        if field(!have || base.status != Some(s)) {
            w.status = Some(s);
        }
    }
    if let Some(v) = score {
        if field(v != base.score) {
            w.score = Some(v);
        }
    }
    if let Some(v) = start {
        if field(v != base.start_ms) {
            w.start_ms = Some(v);
        }
    }
    if let Some(v) = finish {
        if field(v != base.finish_ms) {
            w.finish_ms = Some(v);
        }
    }
    if let Some(v) = private {
        if field(v != base.private) {
            w.private = Some(v);
        }
    }

    if !have {
        if w.status.is_none() {
            w.status = Some(Status::Planned);
        }
        return Plan::Add(w);
    }
    if w == Write::default() {
        return Plan::Nothing(if ahead {
            "the list is already further"
        } else if same {
            "the list already has this"
        } else {
            "nothing to change"
        });
    }
    Plan::Send(w)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trackers::{ANILIST, MYANIMELIST, Media, status_code};

    const NOW: i64 = 1_741_800_000_000;

    fn w(field: Field, value: f64) -> Wish {
        Wish { manga_id: 1, tracker: ANILIST, media: Media::Manga, field, value, by_hand: false, title: "T".into(), not_before_ms: 0, first_read_ms: 0, tz_offset_ms: 0 }
    }
    fn link(total: i32) -> TrackLink {
        TrackLink { tracker_id: ANILIST, remote_id: 1001, total_chapters: total, ..Default::default() }
    }
    fn entry(progress: i32, status: Status, total: i32) -> ListEntry {
        ListEntry { entry_id: 5, progress, total, status: Some(status), ..Default::default() }
    }
    fn send(p: Plan) -> Write {
        match p {
            Plan::Send(w) => w,
            other => panic!("wanted a send, got {other:?}"),
        }
    }

    #[test]
    fn a_list_ahead_is_never_lowered_by_the_app() {
        let l = entry(50, Status::Reading, 120);
        assert_eq!(plan(&[w(Field::Progress, 42.0)], &link(120), Some(&l), NOW), Plan::Nothing("the list is already further"));
        assert_eq!(plan(&[w(Field::Progress, 50.0)], &link(120), Some(&l), NOW), Plan::Nothing("the list is already further"));
    }

    #[test]
    fn a_typed_lower_number_is_sent_and_leaves_the_status_alone() {
        let l = entry(50, Status::Reading, 120);
        let mut typed = w(Field::Progress, 42.0);
        typed.by_hand = true;
        assert_eq!(send(plan(&[typed.clone()], &link(120), Some(&l), NOW)), Write { progress: Some(42), ..Default::default() });
        let same = entry(42, Status::Reading, 120);
        assert_eq!(plan(&[typed], &link(120), Some(&same), NOW), Plan::Nothing("the list already has this"));
    }

    #[test]
    fn first_progress_starts_reading_and_the_start_date() {
        let l = entry(0, Status::Planned, 120);
        let mut p = w(Field::Progress, 1.0);
        p.first_read_ms = NOW - 5 * 86_400_000;
        let out = send(plan(&[p], &link(120), Some(&l), NOW));
        assert_eq!((out.progress, out.status, out.start_ms), (Some(1), Some(Status::Reading), Some(NOW - 5 * 86_400_000)));
        assert_eq!(out.finish_ms, None);
        // no first-read time: today
        let out = send(plan(&[w(Field::Progress, 1.0)], &link(120), Some(&l), NOW));
        assert_eq!(out.start_ms, Some(NOW));
        // a start date already there stays
        let mut dated = entry(0, Status::Planned, 120);
        dated.start_ms = 77;
        assert_eq!(send(plan(&[w(Field::Progress, 1.0)], &link(120), Some(&dated), NOW)).start_ms, None);
    }

    #[test]
    fn reading_on_does_not_touch_the_status() {
        let l = entry(10, Status::Reading, 120);
        let out = send(plan(&[w(Field::Progress, 11.0)], &link(120), Some(&l), NOW));
        assert_eq!(out, Write { progress: Some(11), ..Default::default() });
        let held = entry(10, Status::OnHold, 120);
        assert_eq!(send(plan(&[w(Field::Progress, 11.0)], &link(120), Some(&held), NOW)).status, None);
    }

    #[test]
    fn reaching_the_total_completes_and_sets_the_finish_date() {
        let l = entry(100, Status::Reading, 120);
        let out = send(plan(&[w(Field::Progress, 120.0)], &link(120), Some(&l), NOW));
        assert_eq!((out.status, out.finish_ms), (Some(Status::Completed), Some(NOW)));
        let re = entry(60, Status::Rereading, 120);
        assert_eq!(send(plan(&[w(Field::Progress, 120.0)], &link(120), Some(&re), NOW)).status, Some(Status::Completed));
        let mut done = entry(100, Status::Reading, 120);
        done.finish_ms = 99;
        assert_eq!(send(plan(&[w(Field::Progress, 120.0)], &link(120), Some(&done), NOW)).finish_ms, None);
        // the link's total is used when the list gives none
        let unknown = entry(100, Status::Reading, 0);
        assert_eq!(send(plan(&[w(Field::Progress, 120.0)], &link(120), Some(&unknown), NOW)).status, Some(Status::Completed));
        // no total known anywhere: never complete
        assert_eq!(send(plan(&[w(Field::Progress, 120.0)], &link(0), Some(&unknown), NOW)).status, None);
    }

    #[test]
    fn the_first_progress_on_considering_starts_reading() {
        let l = entry(0, Status::Considering, 120);
        let out = send(plan(&[w(Field::Progress, 1.0)], &link(120), Some(&l), NOW));
        assert_eq!((out.progress, out.status, out.start_ms), (Some(1), Some(Status::Reading), Some(NOW)));
        // Reading on from Considering to the end completes it and dates the start too.
        let out = send(plan(&[w(Field::Progress, 120.0)], &link(120), Some(&l), NOW));
        assert_eq!((out.status, out.finish_ms, out.start_ms), (Some(Status::Completed), Some(NOW), Some(NOW)));
    }

    #[test]
    fn a_film_is_one_episode() {
        let mut film = w(Field::Progress, 1.0);
        film.media = Media::Anime;
        let l = entry(0, Status::Planned, 1);
        let out = send(plan(&[film], &link(1), Some(&l), NOW));
        assert_eq!(out.status, Some(Status::Completed));
        assert_eq!(out.start_ms, Some(NOW));
        assert_eq!(out.finish_ms, Some(NOW));
    }

    #[test]
    fn status_score_dates_and_private_change_only_from_their_own_wishes() {
        let l = entry(10, Status::Reading, 120);
        let code = status_code(ANILIST, Status::OnHold).unwrap() as f64;
        let out = send(plan(
            &[w(Field::Status, code), w(Field::Score, 85.0), w(Field::Start, 1_000.0), w(Field::Finish, 0.0), w(Field::Private, 1.0)],
            &link(120),
            Some(&l),
            NOW,
        ));
        assert_eq!(
            out,
            Write { progress: None, status: Some(Status::OnHold), score: Some(85.0), start_ms: Some(1_000), finish_ms: None, private: Some(true) }
        );
        // a typed status beats the automatic one
        let l = entry(0, Status::Planned, 120);
        let code = status_code(ANILIST, Status::Dropped).unwrap() as f64;
        let out = send(plan(&[w(Field::Progress, 1.0), w(Field::Status, code)], &link(120), Some(&l), NOW));
        assert_eq!(out.status, Some(Status::Dropped));
        // the same as the list: nothing
        assert_eq!(plan(&[w(Field::Score, 0.0)], &link(120), Some(&l), NOW), Plan::Nothing("the list already has this"));
    }

    #[test]
    fn a_missing_entry_is_added() {
        let out = plan(&[w(Field::Add, 0.0)], &link(120), None, NOW);
        assert_eq!(out, Plan::Add(Write { status: Some(Status::Planned), ..Default::default() }));
        let out = plan(&[w(Field::Add, 7.0)], &link(120), None, NOW);
        match out {
            Plan::Add(x) => assert_eq!((x.progress, x.status, x.start_ms), (Some(7), Some(Status::Reading), Some(NOW))),
            o => panic!("{o:?}"),
        }
        // progress on an entry that is gone adds it again, at the number read (nothing to compare with)
        match plan(&[w(Field::Progress, 3.0)], &link(120), None, NOW) {
            Plan::Add(x) => assert_eq!((x.progress, x.status), (Some(3), Some(Status::Reading))),
            o => panic!("{o:?}"),
        }
        // an add for an entry that exists pushes local progress only if higher
        let l = entry(40, Status::Reading, 120);
        assert_eq!(plan(&[w(Field::Add, 7.0)], &link(120), Some(&l), NOW), Plan::Nothing("the list is already further"));
        assert_eq!(plan(&[w(Field::Add, 0.0)], &link(120), Some(&l), NOW), Plan::Nothing("nothing to change"));
        assert_eq!(send(plan(&[w(Field::Add, 45.0)], &link(120), Some(&l), NOW)).progress, Some(45));
    }

    #[test]
    fn the_other_site_reads_the_same_rules() {
        let mut p = w(Field::Progress, 1.0);
        p.tracker = MYANIMELIST;
        let l = entry(0, Status::Planned, 120);
        assert_eq!(send(plan(&[p], &TrackLink { tracker_id: MYANIMELIST, total_chapters: 120, ..Default::default() }, Some(&l), NOW)).status, Some(Status::Reading));
    }

    #[test]
    fn chapter_numbers_become_progress() {
        assert_eq!(progress_for(42.0, 0), Some(42));
        assert_eq!(progress_for(12.5, 0), Some(12));
        assert_eq!(progress_for(-1.0, 0), None);
        assert_eq!(progress_for(13.0, 12), Some(1));
        assert_eq!(progress_for(12.0, 12), None);
    }

    #[test]
    fn a_number_that_is_not_a_number_moves_nothing() {
        assert_eq!(progress_for(f32::NAN, 0), None);
        assert_eq!(progress_for(0.5, 0), None);
    }

    #[test]
    fn waits_follow_the_table_and_stay_at_six_hours() {
        let got: Vec<i64> = (1..=7).map(retry_wait_ms).collect();
        assert_eq!(got, vec![60_000, 300_000, 1_800_000, 7_200_000, 21_600_000, 21_600_000, 21_600_000]);
        assert_eq!(retry_wait_ms(0), 60_000);
    }
}
