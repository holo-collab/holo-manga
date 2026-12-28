#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Media {
    Manga,
    Anime,
    Novel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Reading,
    Completed,
    OnHold,
    Dropped,
    Planned,
    Rereading,
    /// MangaBaka's seventh status.
    Considering,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignInKind {
    TokenInAddress,
    CodePkcePlain,
    /// A name and password typed in the app, sent once (Kitsu, MangaUpdates).
    Password,
    /// A one-time code swapped for a token with the app's client secret (Shikimori, Bangumi).
    CodeSecret,
    Reference,
    CodePkceS256,
    /// No sign-in: a switch, with requests sent through an installed extension.
    Extension,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScoreFormat {
    Point100,
    Point10Decimal,
    Point10,
    Point5,
    Point3,
    Mal10,
    /// Kitsu's three rating systems; the stored number is always on its 2 to 20 scale.
    KitsuSimple,
    KitsuRegular,
    KitsuAdvanced,
    /// MangaUpdates: 1.0 to 10.0 by tenths, stored as the decimal itself.
    Decimal10,
    /// The site keeps no scores.
    NoScore,
    /// A 0 to 100 scale that moves in steps of 5, 10, 20 or 25 (MangaBaka, by the account's setting).
    Step5,
    Step10,
    Step20,
    Step25,
}

impl ScoreFormat {
    /// Every format. Saved formats are read by name through this list.
    pub const ALL: &'static [ScoreFormat] = &[
        ScoreFormat::Point100,
        ScoreFormat::Point10Decimal,
        ScoreFormat::Point10,
        ScoreFormat::Point5,
        ScoreFormat::Point3,
        ScoreFormat::Mal10,
        ScoreFormat::KitsuSimple,
        ScoreFormat::KitsuRegular,
        ScoreFormat::KitsuAdvanced,
        ScoreFormat::Decimal10,
        ScoreFormat::NoScore,
        ScoreFormat::Step5,
        ScoreFormat::Step10,
        ScoreFormat::Step20,
        ScoreFormat::Step25,
    ];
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
    /// A name the site asks for in place of ours (Bangumi); None keeps `Holo Manga/<version>`.
    pub user_agent: Option<&'static str>,
    /// The extension package a self-hosted tracker works through.
    pub extension_pkg: Option<&'static str>,
}

pub const MYANIMELIST: i32 = 1;
pub const ANILIST: i32 = 2;
pub const KITSU: i32 = 3;
pub const SHIKIMORI: i32 = 4;
pub const BANGUMI: i32 = 5;
pub const KOMGA: i32 = 6;
pub const MANGAUPDATES: i32 = 7;
pub const KAVITA: i32 = 8;
pub const SUWAYOMI: i32 = 9;
pub const HIKKA: i32 = 10;
pub const MANGABAKA: i32 = 11;
pub const COMICK: i32 = 12;

static ALL_MEDIA: &[Media] = &[Media::Manga, Media::Anime, Media::Novel];
static BOOK_MEDIA: &[Media] = &[Media::Manga, Media::Novel];
static MANGA_ONLY: &[Media] = &[Media::Manga];

static MAL: TrackerInfo = TrackerInfo {
    id: MYANIMELIST,
    name: "MyAnimeList",
    media: ALL_MEDIA,
    sign_in: SignInKind::CodePkcePlain,
    dates: true,
    private: false,
    remove: true,
    per_minute: 30,
    default_score: ScoreFormat::Mal10,
    user_agent: None,
    extension_pkg: None,
};

static ANI: TrackerInfo = TrackerInfo {
    id: ANILIST,
    name: "AniList",
    media: ALL_MEDIA,
    sign_in: SignInKind::TokenInAddress,
    dates: true,
    private: true,
    remove: true,
    per_minute: 25,
    default_score: ScoreFormat::Point10,
    user_agent: None,
    extension_pkg: None,
};

static KIT: TrackerInfo = TrackerInfo {
    id: KITSU,
    name: "Kitsu",
    media: ALL_MEDIA,
    sign_in: SignInKind::Password,
    dates: true,
    private: true,
    remove: true,
    per_minute: 30,
    default_score: ScoreFormat::KitsuAdvanced,
    user_agent: None,
    extension_pkg: None,
};

static MU: TrackerInfo = TrackerInfo {
    id: MANGAUPDATES,
    name: "MangaUpdates",
    media: BOOK_MEDIA,
    sign_in: SignInKind::Password,
    dates: false,
    private: false,
    remove: true,
    per_minute: 30,
    default_score: ScoreFormat::Decimal10,
    user_agent: None,
    extension_pkg: None,
};

static SHIKI: TrackerInfo = TrackerInfo {
    id: SHIKIMORI,
    name: "Shikimori",
    media: ALL_MEDIA,
    sign_in: SignInKind::CodeSecret,
    dates: false,
    private: false,
    remove: true,
    per_minute: 30,
    default_score: ScoreFormat::Mal10,
    user_agent: None,
    extension_pkg: None,
};

#[cfg(target_os = "android")]
const BANGUMI_AGENT: &str = concat!("holo-collab/HoloManga/", env!("CARGO_PKG_VERSION"), " (Android) (https://github.com/holo-collab/holo-manga)");
#[cfg(target_os = "windows")]
const BANGUMI_AGENT: &str = concat!("holo-collab/HoloManga/", env!("CARGO_PKG_VERSION"), " (Windows) (https://github.com/holo-collab/holo-manga)");
#[cfg(target_os = "macos")]
const BANGUMI_AGENT: &str = concat!("holo-collab/HoloManga/", env!("CARGO_PKG_VERSION"), " (macOS) (https://github.com/holo-collab/holo-manga)");
#[cfg(not(any(target_os = "android", target_os = "windows", target_os = "macos")))]
const BANGUMI_AGENT: &str = concat!("holo-collab/HoloManga/", env!("CARGO_PKG_VERSION"), " (Linux) (https://github.com/holo-collab/holo-manga)");

/// Bangumi asks apps to name themselves; the shape is Mihon's, the project page is assumed.
static BGM: TrackerInfo = TrackerInfo {
    id: BANGUMI,
    name: "Bangumi",
    media: ALL_MEDIA,
    sign_in: SignInKind::CodeSecret,
    dates: false,
    private: true,
    remove: false,
    per_minute: 30,
    default_score: ScoreFormat::Mal10,
    user_agent: Some(BANGUMI_AGENT),
    extension_pkg: None,
};

/// The three self-hosted servers. No sign-in (a switch), progress only, manga only. They are
/// read and written through the extension that reads the title, at the common pace.
static KOM: TrackerInfo = TrackerInfo {
    id: KOMGA,
    name: "Komga",
    media: MANGA_ONLY,
    sign_in: SignInKind::Extension,
    dates: false,
    private: false,
    remove: false,
    per_minute: 30,
    default_score: ScoreFormat::NoScore,
    user_agent: None,
    extension_pkg: Some("eu.kanade.tachiyomi.extension.all.komga"),
};

static KAV: TrackerInfo = TrackerInfo {
    id: KAVITA,
    name: "Kavita",
    media: MANGA_ONLY,
    sign_in: SignInKind::Extension,
    dates: false,
    private: false,
    remove: false,
    per_minute: 30,
    default_score: ScoreFormat::NoScore,
    user_agent: None,
    extension_pkg: Some("eu.kanade.tachiyomi.extension.all.kavita"),
};

static SUWA: TrackerInfo = TrackerInfo {
    id: SUWAYOMI,
    name: "Suwayomi",
    media: MANGA_ONLY,
    sign_in: SignInKind::Extension,
    dates: false,
    private: false,
    remove: false,
    per_minute: 30,
    default_score: ScoreFormat::NoScore,
    user_agent: None,
    extension_pkg: Some("eu.kanade.tachiyomi.extension.all.tachidesk"),
};

/// Hikka: a reference and the app's secret, no renewal token. Manga only in Mihon.
static HIK: TrackerInfo = TrackerInfo {
    id: HIKKA,
    name: "Hikka",
    media: MANGA_ONLY,
    sign_in: SignInKind::Reference,
    dates: true,
    private: false,
    remove: true,
    per_minute: 30,
    default_score: ScoreFormat::Mal10,
    user_agent: None,
    extension_pkg: None,
};

/// MangaBaka: code plus S256 check value; scores 0 to 100 in the account's steps.
static BAKA: TrackerInfo = TrackerInfo {
    id: MANGABAKA,
    name: "MangaBaka",
    media: BOOK_MEDIA,
    sign_in: SignInKind::CodePkceS256,
    dates: true,
    private: true,
    remove: true,
    per_minute: 30,
    default_score: ScoreFormat::Point100,
    user_agent: None,
    extension_pkg: None,
};

/// Comick: code plus S256 check value; 55 requests a minute (Mihon's own pace).
static COMIC: TrackerInfo = TrackerInfo {
    id: COMICK,
    name: "Comick",
    media: MANGA_ONLY,
    sign_in: SignInKind::CodePkceS256,
    dates: false,
    private: false,
    remove: true,
    per_minute: 55,
    default_score: ScoreFormat::Mal10,
    user_agent: None,
    extension_pkg: None,
};

pub fn tracker(id: i32) -> Option<&'static TrackerInfo> {
    match id {
        MYANIMELIST => Some(&MAL),
        ANILIST => Some(&ANI),
        KITSU => Some(&KIT),
        MANGAUPDATES => Some(&MU),
        SHIKIMORI => Some(&SHIKI),
        BANGUMI => Some(&BGM),
        KOMGA => Some(&KOM),
        KAVITA => Some(&KAV),
        SUWAYOMI => Some(&SUWA),
        HIKKA => Some(&HIK),
        MANGABAKA => Some(&BAKA),
        COMICK => Some(&COMIC),
        _ => None,
    }
}

/// A tracker that works through an extension instead of a sign-in.
pub fn self_hosted(id: i32) -> bool {
    tracker(id).is_some_and(|t| t.sign_in == SignInKind::Extension)
}

/// Every tracker this build knows, in the order they are listed (the three servers, then the three newest sites).
pub fn known() -> &'static [i32] {
    #[cfg(feature = "appstore")]
    {
        &[ANILIST, MYANIMELIST, KITSU, MANGAUPDATES, SHIKIMORI, BANGUMI, KOMGA, KAVITA, SUWAYOMI, HIKKA, MANGABAKA]
    }
    #[cfg(not(feature = "appstore"))]
    {
        &[ANILIST, MYANIMELIST, KITSU, MANGAUPDATES, SHIKIMORI, BANGUMI, KOMGA, KAVITA, SUWAYOMI, HIKKA, MANGABAKA, COMICK]
    }
}

const ALL_STATUSES: &[Status] =
    &[Status::Reading, Status::Completed, Status::OnHold, Status::Dropped, Status::Planned, Status::Rereading];
/// MangaBaka lists seven, in Mihon's order.
const BAKA_STATUSES: &[Status] =
    &[Status::Reading, Status::Completed, Status::OnHold, Status::Dropped, Status::Planned, Status::Rereading, Status::Considering];
const SELF_HOSTED_STATUSES: &[Status] = &[Status::Planned, Status::Reading, Status::Completed];
const FIVE_STATUSES: &[Status] = &[Status::Reading, Status::Completed, Status::OnHold, Status::Dropped, Status::Planned];

/// The statuses a tracker offers, in the order Mihon lists them.
pub fn statuses(id: i32) -> &'static [Status] {
    match id {
        MYANIMELIST | ANILIST | SHIKIMORI | HIKKA => ALL_STATUSES,
        KITSU | BANGUMI | MANGAUPDATES | COMICK => FIVE_STATUSES,
        MANGABAKA => BAKA_STATUSES,
        KOMGA | KAVITA | SUWAYOMI => SELF_HOSTED_STATUSES,
        _ => &[],
    }
}

/// Mihon's number for a status on that tracker, so links keep their meaning across Mihon.
/// A number of 0 is a real status on MangaUpdates (its Reading list), never "not set".
pub fn status_code(id: i32, s: Status) -> Option<i32> {
    match id {
        ANILIST | SHIKIMORI => Some(match s {
            Status::Reading => 1,
            Status::Completed => 2,
            Status::OnHold => 3,
            Status::Dropped => 4,
            Status::Planned => 5,
            Status::Rereading => 6,
            Status::Considering => return None,
        }),
        MYANIMELIST => Some(match s {
            Status::Reading => 1,
            Status::Completed => 2,
            Status::OnHold => 3,
            Status::Dropped => 4,
            Status::Planned => 6,
            Status::Rereading => 7,
            Status::Considering => return None,
        }),
        KITSU => match s {
            Status::Reading => Some(1),
            Status::Completed => Some(2),
            Status::OnHold => Some(3),
            Status::Dropped => Some(4),
            Status::Planned => Some(5),
            Status::Rereading | Status::Considering => None,
        },
        BANGUMI => match s {
            Status::Planned => Some(1),
            Status::Completed => Some(2),
            Status::Reading => Some(3),
            Status::OnHold => Some(4),
            Status::Dropped => Some(5),
            Status::Rereading | Status::Considering => None,
        },
        MANGAUPDATES => match s {
            Status::Reading => Some(0),
            Status::Planned => Some(1),
            Status::Completed => Some(2),
            Status::Dropped => Some(3),
            Status::OnHold => Some(4),
            Status::Rereading | Status::Considering => None,
        },
        // Unread 1, Reading 2, Completed 3 (Mihon's numbers for the three self-hosted sites).
        KOMGA | KAVITA | SUWAYOMI => match s {
            Status::Planned => Some(1),
            Status::Reading => Some(2),
            Status::Completed => Some(3),
            _ => None,
        },
        // Hikka's numbers start at 0: Reading is a real status there.
        HIKKA => match s {
            Status::Reading => Some(0),
            Status::Completed => Some(1),
            Status::OnHold => Some(2),
            Status::Dropped => Some(3),
            Status::Planned => Some(4),
            Status::Rereading => Some(5),
            Status::Considering => None,
        },
        MANGABAKA => Some(match s {
            Status::Reading => 1,
            Status::Completed => 2,
            Status::OnHold => 3,
            Status::Dropped => 4,
            Status::Planned => 5,
            Status::Rereading => 6,
            Status::Considering => 7,
        }),
        COMICK => match s {
            Status::Reading => Some(1),
            Status::Completed => Some(2),
            Status::OnHold => Some(3),
            Status::Dropped => Some(4),
            Status::Planned => Some(5),
            Status::Rereading | Status::Considering => None,
        },
        _ => None,
    }
}

pub fn status_of(id: i32, code: i32) -> Option<Status> {
    statuses(id).iter().copied().find(|&s| status_code(id, s) == Some(code))
}

pub fn status_word(s: Status, m: Media) -> &'static str {
    match (s, m) {
        (Status::Reading, Media::Manga | Media::Novel) => "Reading",
        (Status::Reading, Media::Anime) => "Watching",
        (Status::Completed, _) => "Completed",
        (Status::OnHold, _) => "On hold",
        (Status::Dropped, _) => "Dropped",
        (Status::Planned, Media::Manga | Media::Novel) => "Plan to read",
        (Status::Planned, Media::Anime) => "Plan to watch",
        (Status::Rereading, Media::Manga | Media::Novel) => "Rereading",
        (Status::Rereading, Media::Anime) => "Rewatching",
        (Status::Considering, _) => "Considering",
    }
}

/// The word a site uses for a status where its meaning differs from the common word.
pub fn status_word_on(tracker: i32, s: Status, m: Media) -> &'static str {
    match (tracker, s) {
        (MANGAUPDATES, Status::Planned) => "Wish list",
        (MANGAUPDATES, Status::Dropped) => "Unfinished",
        (KOMGA | KAVITA | SUWAYOMI, Status::Planned) => "Unread",
        _ => status_word(s, m),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn novel_media_supported_on_all_seven_trackers() {
        for id in [MYANIMELIST, ANILIST, KITSU, SHIKIMORI, BANGUMI, MANGAUPDATES, MANGABAKA] {
            let info = tracker(id).expect("tracker exists");
            assert!(info.media.contains(&Media::Novel), "{} should support Media::Novel", info.name);
        }
        assert_eq!(status_word(Status::Reading, Media::Novel), "Reading");
        assert_eq!(status_word(Status::Planned, Media::Novel), "Plan to read");
        assert_eq!(status_word(Status::Rereading, Media::Novel), "Rereading");
        let tok = crate::secret::Token::new("t".to_string());
        use crate::api::Api;
        let ani = crate::anilist::AniList.search("Frieren", Media::Novel, &tok);
        assert!(ani.body.unwrap().contains("format_in: [NOVEL]"));
        let shiki = crate::shikimori::Shikimori.search("Frieren", Media::Novel, &tok);
        assert!(shiki.body.unwrap().contains("light_novel,novel"));
        let mal = crate::myanimelist::MyAnimeList.search("Frieren", Media::Novel, &tok);
        assert!(mal.url.contains("/manga?"));
        let mu = crate::mangaupdates::MangaUpdates.search("Frieren", Media::Novel, &tok);
        assert!(mu.body.unwrap().contains("\"Novel\""));
    }

    #[test]
    fn mihon_ids_line_up() {
        assert_eq!((MYANIMELIST, ANILIST), (1, 2));
        assert_eq!(tracker(2).unwrap().name, "AniList");
        assert_eq!(tracker(1).unwrap().name, "MyAnimeList");
        #[cfg(not(feature = "appstore"))]
        assert_eq!(known(), &[ANILIST, MYANIMELIST, KITSU, MANGAUPDATES, SHIKIMORI, BANGUMI, KOMGA, KAVITA, SUWAYOMI, HIKKA, MANGABAKA, COMICK]);
        #[cfg(feature = "appstore")]
        assert_eq!(known(), &[ANILIST, MYANIMELIST, KITSU, MANGAUPDATES, SHIKIMORI, BANGUMI, KOMGA, KAVITA, SUWAYOMI, HIKKA, MANGABAKA]);
        assert!(tracker(99).is_none());
    }

    #[test]
    fn tracker_facts_are_as_decided() {
        let a = tracker(ANILIST).unwrap();
        assert_eq!((a.sign_in, a.dates, a.private, a.remove, a.per_minute, a.default_score), (SignInKind::TokenInAddress, true, true, true, 25, ScoreFormat::Point10));
        assert_eq!(a.media, &[Media::Manga, Media::Anime, Media::Novel]);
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
    fn stage_three_facts_are_mihons() {
        let k = tracker(KITSU).unwrap();
        assert_eq!((k.name, k.media, k.sign_in, k.dates, k.private, k.remove, k.per_minute), ("Kitsu", &[Media::Manga, Media::Anime, Media::Novel][..], SignInKind::Password, true, true, true, 30));
        assert_eq!(k.default_score, ScoreFormat::KitsuAdvanced);
        let m = tracker(MANGAUPDATES).unwrap();
        assert_eq!((m.name, m.media, m.sign_in, m.dates, m.private, m.remove), ("MangaUpdates", &[Media::Manga, Media::Novel][..], SignInKind::Password, false, false, true));
        assert_eq!(m.default_score, ScoreFormat::Decimal10);
        let s = tracker(SHIKIMORI).unwrap();
        assert_eq!((s.name, s.media, s.sign_in, s.dates, s.private, s.remove), ("Shikimori", &[Media::Manga, Media::Anime, Media::Novel][..], SignInKind::CodeSecret, false, false, true));
        let b = tracker(BANGUMI).unwrap();
        assert_eq!((b.name, b.media, b.sign_in, b.dates, b.private, b.remove), ("Bangumi", &[Media::Manga, Media::Anime, Media::Novel][..], SignInKind::CodeSecret, false, true, false));
        assert!(b.user_agent.unwrap().starts_with("holo-collab/HoloManga/"));
        for t in [KITSU, MANGAUPDATES, SHIKIMORI, BANGUMI] {
            let i = tracker(t).unwrap();
            assert_eq!((i.per_minute, i.extension_pkg), (30, None));
            assert_eq!(i.user_agent.is_some(), t == BANGUMI, "only Bangumi names itself");
        }
        for t in [ANILIST, MYANIMELIST] {
            assert_eq!((tracker(t).unwrap().user_agent, tracker(t).unwrap().extension_pkg), (None, None));
        }
    }

    #[test]
    fn stage_three_status_numbers_are_mihons() {
        assert_eq!(status_code(KITSU, Status::Planned), Some(5));
        assert!(!statuses(KITSU).contains(&Status::Rereading));
        assert_eq!(status_code(SHIKIMORI, Status::Rereading), Some(6));
        assert_eq!(status_code(BANGUMI, Status::Reading), Some(3));
        assert_eq!(status_code(BANGUMI, Status::Planned), Some(1));
        assert_eq!(status_code(MANGAUPDATES, Status::Dropped), Some(3));
        assert_eq!(status_code(MANGAUPDATES, Status::OnHold), Some(4));
        // Mihon's list order.
        assert_eq!(statuses(MANGAUPDATES), &[Status::Reading, Status::Completed, Status::OnHold, Status::Dropped, Status::Planned]);
        assert_eq!(statuses(SHIKIMORI).len(), 6);
        for t in [KITSU, MANGAUPDATES, SHIKIMORI, BANGUMI] {
            for &s in statuses(t) {
                assert_eq!(status_of(t, status_code(t, s).unwrap()), Some(s), "{t} {s:?}");
            }
        }
    }

    #[test]
    fn status_zero_is_reading_on_mangaupdates_and_hikka() {
        assert_eq!(status_of(MANGAUPDATES, 0), Some(Status::Reading));
        assert_eq!(status_of(HIKKA, 0), Some(Status::Reading));
        assert_eq!(status_code(HIKKA, Status::Reading), Some(0));
        assert_eq!(status_of(ANILIST, 0), None);
    }

    #[test]
    fn considering_is_mangabakas_seventh() {
        assert_eq!(status_code(MANGABAKA, Status::Considering), Some(7));
        assert_eq!(status_of(MANGABAKA, 7), Some(Status::Considering));
        assert_eq!(status_of(ANILIST, 7), None);
        assert_eq!(status_of(MYANIMELIST, 7), Some(Status::Rereading), "7 is another status there");
        assert_eq!(status_word(Status::Considering, Media::Manga), "Considering");
        assert_eq!(status_word_on(MANGABAKA, Status::Considering, Media::Manga), "Considering");
        assert_eq!(statuses(MANGABAKA).len(), 7);
        assert_eq!(statuses(MANGABAKA).last(), Some(&Status::Considering));
        for t in [ANILIST, MYANIMELIST, KITSU, MANGAUPDATES, SHIKIMORI, BANGUMI, HIKKA, COMICK] {
            assert!(!statuses(t).contains(&Status::Considering), "{t}");
        }
    }

    #[test]
    fn stage_five_status_numbers_are_mihons() {
        // Hikka: 0 to 5, Reading first.
        for (s, n) in [(Status::Reading, 0), (Status::Completed, 1), (Status::OnHold, 2), (Status::Dropped, 3), (Status::Planned, 4), (Status::Rereading, 5)] {
            assert_eq!(status_code(HIKKA, s), Some(n), "{s:?}");
        }
        assert_eq!(statuses(HIKKA).len(), 6);
        // MangaBaka: 1 to 7.
        for (s, n) in [(Status::Reading, 1), (Status::Completed, 2), (Status::OnHold, 3), (Status::Dropped, 4), (Status::Planned, 5), (Status::Rereading, 6), (Status::Considering, 7)] {
            assert_eq!(status_code(MANGABAKA, s), Some(n), "{s:?}");
        }
        // Comick: 1 to 5, no rereading.
        for (s, n) in [(Status::Reading, 1), (Status::Completed, 2), (Status::OnHold, 3), (Status::Dropped, 4), (Status::Planned, 5)] {
            assert_eq!(status_code(COMICK, s), Some(n), "{s:?}");
        }
        assert_eq!(status_code(COMICK, Status::Rereading), None);
        assert_eq!(statuses(COMICK).len(), 5);
        for t in [HIKKA, MANGABAKA, COMICK] {
            for &s in statuses(t) {
                assert_eq!(status_of(t, status_code(t, s).unwrap()), Some(s), "{t} {s:?}");
            }
        }
    }

    #[test]
    fn stage_five_facts_are_as_decided() {
        let h = tracker(HIKKA).unwrap();
        assert_eq!((h.name, h.media, h.sign_in, h.dates, h.private, h.remove, h.default_score, h.per_minute), ("Hikka", &[Media::Manga][..], SignInKind::Reference, true, false, true, ScoreFormat::Mal10, 30));
        let b = tracker(MANGABAKA).unwrap();
        assert_eq!((b.name, b.media, b.sign_in, b.dates, b.private, b.remove, b.default_score, b.per_minute), ("MangaBaka", &[Media::Manga, Media::Novel][..], SignInKind::CodePkceS256, true, true, true, ScoreFormat::Point100, 30));
        let c = tracker(COMICK).unwrap();
        assert_eq!((c.name, c.media, c.sign_in, c.dates, c.private, c.remove, c.default_score, c.per_minute), ("Comick", &[Media::Manga][..], SignInKind::CodePkceS256, false, false, true, ScoreFormat::Mal10, 55));
        for t in [HIKKA, MANGABAKA, COMICK] {
            let i = tracker(t).unwrap();
            assert_eq!((i.user_agent, i.extension_pkg), (None, None));
            assert!(!self_hosted(t));
        }
    }

    #[test]
    fn the_three_stage_five_sites_are_known_after_the_servers() {
        let sites: &[i32] = if cfg!(feature = "appstore") { &[HIKKA, MANGABAKA] } else { &[HIKKA, MANGABAKA, COMICK] };
        for &t in sites {
            assert!(known().contains(&t), "{t}");
            assert!(!self_hosted(t), "{t}");
        }
        assert!(ScoreFormat::ALL.contains(&ScoreFormat::Step25));
    }

    #[test]
    fn site_words_where_the_site_differs() {
        assert_eq!(status_word_on(MANGAUPDATES, Status::Planned, Media::Manga), "Wish list");
        assert_eq!(status_word_on(MANGAUPDATES, Status::Dropped, Media::Manga), "Unfinished");
        assert_eq!(status_word_on(KITSU, Status::Planned, Media::Anime), "Plan to watch");
        assert_eq!(status_word_on(KOMGA, Status::Planned, Media::Manga), "Unread");
        assert_eq!(status_word_on(ANILIST, Status::Dropped, Media::Manga), "Dropped");
    }

    #[test]
    fn the_three_self_hosted_sites_keep_progress_only() {
        for (t, name, pkg) in [
            (KOMGA, "Komga", "eu.kanade.tachiyomi.extension.all.komga"),
            (KAVITA, "Kavita", "eu.kanade.tachiyomi.extension.all.kavita"),
            (SUWAYOMI, "Suwayomi", "eu.kanade.tachiyomi.extension.all.tachidesk"),
        ] {
            let i = tracker(t).unwrap();
            assert_eq!((i.name, i.media, i.sign_in, i.dates, i.private, i.remove), (name, &[Media::Manga][..], SignInKind::Extension, false, false, false));
            assert_eq!((i.per_minute, i.default_score, i.extension_pkg, i.user_agent), (30, ScoreFormat::NoScore, Some(pkg), None));
            assert!(self_hosted(t));
            assert_eq!(statuses(t), &[Status::Planned, Status::Reading, Status::Completed]);
            assert_eq!((status_code(t, Status::Planned), status_code(t, Status::Reading), status_code(t, Status::Completed)), (Some(1), Some(2), Some(3)));
            assert_eq!(status_code(t, Status::Dropped), None);
            assert_eq!(status_of(t, 1), Some(Status::Planned));
            assert_eq!(status_word_on(t, Status::Planned, Media::Manga), "Unread");
            assert!(known().contains(&t), "the three servers are listed, after the six sites");
        }
    }

    #[test]
    fn twelve_trackers_are_known_in_their_order() {
        #[cfg(not(feature = "appstore"))]
        assert_eq!(known(), &[ANILIST, MYANIMELIST, KITSU, MANGAUPDATES, SHIKIMORI, BANGUMI, KOMGA, KAVITA, SUWAYOMI, HIKKA, MANGABAKA, COMICK]);
        #[cfg(feature = "appstore")]
        assert_eq!(known(), &[ANILIST, MYANIMELIST, KITSU, MANGAUPDATES, SHIKIMORI, BANGUMI, KOMGA, KAVITA, SUWAYOMI, HIKKA, MANGABAKA]);
        assert!(!self_hosted(KITSU) && self_hosted(KOMGA));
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
