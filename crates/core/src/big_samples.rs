//! A state for every big-screen screen and state, for the measuring picture test
//! (`crates/ui/src/big_spacing_tests.rs`) and the highlight walk (`big_walk_tests.rs`). The
//! `match` in `big_sample` is exhaustive: a new `BigKind` does not compile until it has a
//! place here. A page's own file builds its samples (`grid_sample`, `updates_sample`, ...)
//! and answers `None` for a kind it has not built yet; the tests list those and skip them.
//! Samples hold made-up titles only.

use super::modal_samples::{base, SampleSetup};
use super::*;

/// Every screen, panel and state of big-screen mode that has a sample.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BigKind {
    GridManga,
    GridAnime,
    GridEmpty,
    /// A library of one title.
    GridOne,
    /// A grid whose first titles are long, one of them in Japanese.
    GridLongTitle,
    Updates,
    UpdatesEmpty,
    Browse,
    BrowseNoSites,
    Site,
    SiteLoading,
    SiteFailed,
    SiteEmpty,
    /// A site's page after a search: the words on their own line above the covers.
    SiteSearched,
    Title,
    TitleAnime,
    TitleLoading,
    TitleFailed,
    /// A title whose list of chapters came back empty.
    TitleNoChapters,
    VersionsLoading,
    VersionsList,
    VersionsFailed,
    /// The side menu over the manga home, the anime home, Updates and Browse; and over the
    /// manga home with the Torrentio add-on not downloaded.
    Menu,
    MenuAnime,
    MenuUpdates,
    MenuBrowse,
    MenuNoAddon,
    /// A manga title's options on the home, an anime title's, a title from the add-on, a
    /// chapter's, a site's and a description's.
    Options,
    OptionsAnime,
    OptionsAddon,
    OptionsChapter,
    OptionsSite,
    OptionsDescription,
    Search,
    /// Words typed in the box, the keyboard open and Shift on.
    SearchTyped,
    /// The keyboard on its symbols layout.
    SearchSymbols,
    /// The keyboard for a dialog's password field (the field shows dots).
    SearchPassword,
    SearchResults,
    SearchLoading,
    SearchEmpty,
    /// The home page with a message over its foot.
    Message,
}

impl BigKind {
    pub const ALL: [BigKind; 41] = [
        BigKind::GridManga,
        BigKind::GridAnime,
        BigKind::GridEmpty,
        BigKind::GridOne,
        BigKind::GridLongTitle,
        BigKind::Updates,
        BigKind::UpdatesEmpty,
        BigKind::Browse,
        BigKind::BrowseNoSites,
        BigKind::Site,
        BigKind::SiteLoading,
        BigKind::SiteFailed,
        BigKind::SiteEmpty,
        BigKind::SiteSearched,
        BigKind::Title,
        BigKind::TitleAnime,
        BigKind::TitleLoading,
        BigKind::TitleFailed,
        BigKind::TitleNoChapters,
        BigKind::VersionsLoading,
        BigKind::VersionsList,
        BigKind::VersionsFailed,
        BigKind::Menu,
        BigKind::MenuAnime,
        BigKind::MenuUpdates,
        BigKind::MenuBrowse,
        BigKind::MenuNoAddon,
        BigKind::Options,
        BigKind::OptionsAnime,
        BigKind::OptionsAddon,
        BigKind::OptionsChapter,
        BigKind::OptionsSite,
        BigKind::OptionsDescription,
        BigKind::Search,
        BigKind::SearchTyped,
        BigKind::SearchSymbols,
        BigKind::SearchPassword,
        BigKind::SearchResults,
        BigKind::SearchLoading,
        BigKind::SearchEmpty,
        BigKind::Message,
    ];
}

/// True when every kind above has a sample; the join task sets it, and from then on the
/// measuring test fails on a kind without one.
pub const ALL_BUILT: bool = true;

/// The setup every big-screen sample uses: a computer window `w` by `h`, Modern saved (the
/// mode shows Classic itself), glass on, and the size kept pages are drawn at for that height.
pub fn big_setup(w: f32, h: f32) -> SampleSetup {
    SampleSetup {
        look: Look::Modern,
        frosted: true,
        width: w,
        height: h,
        density: (h / 800.0).max(0.5) * KEPT_DP_AT_800,
        desktop: true,
    }
}

/// The state for `kind`, or `None` when it is not built yet.
pub fn big_sample(kind: BigKind, s: SampleSetup) -> Option<(MangaDb, AppState)> {
    use BigKind::*;
    let built = match kind {
        GridManga | GridAnime | GridEmpty | GridOne | GridLongTitle => big_grid::grid_sample(kind, s),
        Updates | UpdatesEmpty => big_updates::updates_sample(kind, s),
        Browse | BrowseNoSites | Site | SiteLoading | SiteFailed | SiteEmpty | SiteSearched => big_browse::browse_sample(kind, s),
        Title | TitleAnime | TitleLoading | TitleFailed | TitleNoChapters | VersionsLoading | VersionsList | VersionsFailed => big_title::title_sample(kind, s),
        Menu | MenuAnime | MenuUpdates | MenuBrowse | MenuNoAddon | Options | OptionsAnime | OptionsAddon | OptionsChapter | OptionsSite | OptionsDescription => big_menu::menu_sample(kind, s),
        Search | SearchTyped | SearchSymbols | SearchPassword | SearchResults | SearchLoading | SearchEmpty => big_search::search_sample(kind, s),
        Message => Some(message_sample(s)),
    };
    built.map(|(db, mut st)| {
        // What every sample shares: the mode on, the clock and the status icons showing.
        st.settings.big_screen = true;
        st.big.on = true;
        st.tz_offset_ms = 0;
        st.big.status = BigStatus { battery: Some(82), wifi: Some(true) };
        (db, st)
    })
}

/// The empty home page with the note a first controller press leaves.
fn message_sample(s: SampleSetup) -> (MangaDb, AppState) {
    let (db, mut st) = base(s);
    st.settings.big_screen = true;
    st.big.on = true;
    st.screen = Screen::Main(MainTab::Library);
    st.toast(BIG_ON_NOTE);
    (db, st)
}

/// A title page with a long name and a long, multi-paragraph description full of markup, for
/// the layout measuring tests: manga or anime, in the library or not.
pub fn title_layout_sample(s: SampleSetup, anime: bool, in_library: bool) -> (MangaDb, AppState) {
    big_title::long_title_sample(s, anime, in_library)
}
