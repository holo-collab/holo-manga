//! Which of the shared app's requests the iPhone app answers. The shared state asks its host
//! for things (`AppCmd`); a request nobody answers is dropped with a log line, so a settings
//! row that leads to one would do nothing. `handled` is the list the tests check every visible
//! row against; `run_cmds` in app.rs asserts (in debug builds) that nothing on this list reaches
//! its drop-everything arm.

use manga_core::ui::AppCmd;

/// True when the iPhone app does what `cmd` asks (not a log line and nothing).
pub fn handled(cmd: &AppCmd) -> bool {
    use AppCmd::*;
    matches!(
        cmd,
        // The host's lists, pictures, downloads and extension work (host.rs).
        FetchSourceFeed { .. }
            | FetchSourceFilters { .. }
            | FetchMigrateMatch { .. }
            | FetchGlobalSearch { .. }
            | CancelGlobalSearch
            | CancelMigrateSearch
            | CancelReaderPages
            | StopLibraryFetch
            | FetchMangaDetails { .. }
            | FetchChapters { .. }
            | FetchPageList { .. }
            | FetchNovelChapter { .. }
            | LoadDownloadedPages { .. }
            | DownloadChapter { .. }
            | DownloadEpisode { .. }
            | LoadDownloadedEpisode { .. }
            | DeleteDownloadedChapter { .. }
            | CancelDownload { .. }
            | ClearAllDownloads
            | FetchPageImage { .. }
            | FetchCoverImage { .. }
            | SavePageImage { .. }
            | ExportVideoClip { .. }
            | ClearCoverCache
            | UpdateCachePolicy { .. }
            | ConfigureLanCache { .. }
            | RefreshCacheStatus
            | FetchRepoIndex { .. }
            | InstallExtension { .. }
            | RemoveExtension { .. }
            | ReloadExtensions
            | CheckExtensions
            | CheckAppUpdate { .. }
            | DownloadAppUpdate { .. }
            | CancelAppUpdate
            | RestartForAppUpdate
            | OpenSourceSettings { .. }
            | SetSourceSetting { .. }
            | FetchVideos { .. }
            | LoadHoster { .. }
            | ResolveVideo { .. }
            | FetchSubtitle { .. }
            // The app's own: typing lines, bars, clipboard, links, pickers, the player (app.rs).
            | ShowInlineSearch { .. }
            | ShowPromptInput { .. }
            | SearchBoxInk { .. }
            | SystemBars { .. }
            | SetKeepScreenOn(_)
            | CopyToClipboard { .. }
            | OpenInBrowser { .. }
            | OpenWebView { .. }
            | ScanQrCode
            | BleStartReceive { .. }
            | BleStartScan
            | BleConnectPeer { .. }
            | BleSendPackets { .. }
            | BleStop
            | PickLocalFolder
            | PickBackupToCreate { .. }
            | PickBackupToRestore { .. }
            | RestoreBackupFile { .. }
            | Haptic
            | PlayVideo { .. }
            | StopPlayer
            | PausePlayer
            | ResumePlayer
            | SeekPlayer { .. }
            | SetFileTrack { .. }
            | SetPlayerSpeed { .. }
            | SetVolume { .. }
            | PlayerScreen { .. }
            | PlayerOrientation { .. }
            | SharpenChapter { .. }
            | PlayerLookChanged
            | SetBrightness { .. }
            | ShowSelectableText { .. }
            // Automatic checks and backups, and the notifications about them (bg.rs).
            | LibraryUpdateProgress { .. }
            | LibraryUpdateDone { .. }
            | AutoUpdateFinished { .. }
            | ScheduleAutoUpdate { .. }
            | ScheduleAutoBackup { .. }
            | SyncAiringAlerts(_)
            | PickAutoBackupFolder
            // The private library's lock (privacy.rs).
            | EnrollPrivateBiometric { .. }
            | UnlockPrivateBiometric
            | ClearPrivateBiometric
            | SetSecureScreen(_)
            // The auto-update rows send it first; there is no secure lookup here, so it is taken and left.
            | SetSecureDns { .. }
            // Questions the shared state turns into the typing line itself (sync_prompt).
            | ShowTextPrompt { .. }
            | PromptPrivateSetup { .. }
            | PromptPrivateUnlock { .. }
            | PromptPrivateChangePwd { .. }
            | PromptTrackerSignIn { .. }
            // Tracking (tracking.rs) and translation (translator.rs).
            | Tracking(_)
            | ScheduleTrackingJob { .. }
            | Sync(_)
            | SetTranslateKey { .. }
            | CheckTranslateProvider
            | ListTranslateModels
            | TranslateChapter { .. }
            | CancelTranslate { .. }
            | TranslateNotice { .. }
            | TranslateNoticeGone { .. }
            | DownloadTranslatePack { .. }
            | DeleteTranslatePack
            | CancelAddon(manga_core::addons::Addon::TranslationPack)
    )
}
