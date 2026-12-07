#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Media {
    Manga,
    Anime,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Reading,
    Completed,
    OnHold,
    Dropped,
    Planned,
    Rereading,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignInKind {
    TokenInAddress,
    CodePkcePlain,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScoreFormat {
    Point100,
    Point10Decimal,
    Point10,
    Point5,
    Point3,
    Mal10,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Phone,
    Desktop,
}

pub struct TrackerInfo {
    pub id: i32,
    pub name: &'static str,
    pub media: &'static [Media],
    pub sign_in: SignInKind,
    pub dates: bool,
    pub private: bool,
    pub remove: bool,
    pub per_minute: u32,
    pub default_score: ScoreFormat,
}

pub const MYANIMELIST: i32 = 1;
pub const ANILIST: i32 = 2;

static BOTH: &[Media] = &[Media::Manga, Media::Anime];

static MAL: TrackerInfo = TrackerInfo {
    id: MYANIMELIST,
    name: "MyAnimeList",
    media: BOTH,
    sign_in: SignInKind::CodePkcePlain,
    dates: true,
    private: false,
    remove: true,
    per_minute: 30,
    default_score: ScoreFormat::Mal10,
};

static ANI: TrackerInfo = TrackerInfo {
    id: ANILIST,
    name: "AniList",
    media: BOTH,
    sign_in: SignInKind::TokenInAddress,
    dates: true,
    private: true,
    remove: true,
    per_minute: 25,
    default_score: ScoreFormat::Point10,
};

pub fn tracker(id: i32) -> Option<&'static TrackerInfo> {
    match id {
        MYANIMELIST => Some(&MAL),
        ANILIST => Some(&ANI),
        _ => None,
    }
}

/// Every tracker this build knows, in the order they are listed.
pub fn known() -> &'static [i32] {
    &[ANILIST, MYANIMELIST]
}

const ALL_STATUSES: &[Status] =
    &[Status::Reading, Status::Completed, Status::OnHold, Status::Dropped, Status::Planned, Status::Rereading];

pub fn statuses(id: i32) -> &'static [Status] {
    if tracker(id).is_some() { ALL_STATUSES } else { &[] }
}

/// Mihon's number for a status on that tracker, so links keep their meaning across Mihon.
pub fn status_code(id: i32, s: Status) -> Option<i32> {
    match id {
        ANILIST => Some(match s {
            Status::Reading => 1,
            Status::Completed => 2,
            Status::OnHold => 3,
            Status::Dropped => 4,
            Status::Planned => 5,
            Status::Rereading => 6,
        }),
        MYANIMELIST => Some(match s {
            Status::Reading => 1,
            Status::Completed => 2,
            Status::OnHold => 3,
            Status::Dropped => 4,
            Status::Planned => 6,
            Status::Rereading => 7,
        }),
        _ => None,
    }
}

pub fn status_of(id: i32, code: i32) -> Option<Status> {
    statuses(id).iter().copied().find(|&s| status_code(id, s) == Some(code))
}

pub fn status_word(s: Status, m: Media) -> &'static str {
    match (s, m) {
        (Status::Reading, Media::Manga) => "Reading",
        (Status::Reading, Media::Anime) => "Watching",
        (Status::Completed, _) => "Completed",
        (Status::OnHold, _) => "On hold",
        (Status::Dropped, _) => "Dropped",
        (Status::Planned, Media::Manga) => "Plan to read",
        (Status::Planned, Media::Anime) => "Plan to watch",
        (Status::Rereading, Media::Manga) => "Rereading",
        (Status::Rereading, Media::Anime) => "Rewatching",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mihon_ids_line_up() {
        assert_eq!((MYANIMELIST, ANILIST), (1, 2));
        assert_eq!(tracker(2).unwrap().name, "AniList");
        assert_eq!(tracker(1).unwrap().name, "MyAnimeList");
        assert_eq!(known(), &[ANILIST, MYANIMELIST]);
        assert!(tracker(3).is_none());
    }

    #[test]
    fn tracker_facts_are_as_decided() {
        let a = tracker(ANILIST).unwrap();
        assert_eq!((a.sign_in, a.dates, a.private, a.remove, a.per_minute, a.default_score), (SignInKind::TokenInAddress, true, true, true, 25, ScoreFormat::Point10));
        assert_eq!(a.media, &[Media::Manga, Media::Anime]);
        let m = tracker(MYANIMELIST).unwrap();
        assert_eq!((m.name, m.sign_in, m.dates, m.private, m.remove, m.per_minute, m.default_score), ("MyAnimeList", SignInKind::CodePkcePlain, true, false, true, 30, ScoreFormat::Mal10));
    }

    #[test]
    fn status_numbers_are_mihons() {
        assert_eq!(status_code(ANILIST, Status::Planned), Some(5));
        assert_eq!(status_code(ANILIST, Status::Rereading), Some(6));
        assert_eq!(status_code(MYANIMELIST, Status::Planned), Some(6));
        assert_eq!(status_code(MYANIMELIST, Status::Rereading), Some(7));
        assert_eq!(status_of(MYANIMELIST, 5), None);
        assert_eq!(status_of(ANILIST, 4), Some(Status::Dropped));
        assert_eq!(statuses(ANILIST).len(), 6);
        for &t in known() {
            for &s in statuses(t) {
                assert_eq!(status_of(t, status_code(t, s).unwrap()), Some(s));
            }
        }
    }

    #[test]
    fn anime_words_switch() {
        assert_eq!(status_word(Status::Reading, Media::Anime), "Watching");
        assert_eq!(status_word(Status::Planned, Media::Anime), "Plan to watch");
        assert_eq!(status_word(Status::Rereading, Media::Manga), "Rereading");
        assert_eq!(status_word(Status::Rereading, Media::Anime), "Rewatching");
        assert_eq!(status_word(Status::OnHold, Media::Manga), "On hold");
    }
}
