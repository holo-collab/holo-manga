//! Settings key-value load & save for `MangaDb`.

use rusqlite::params;

use crate::db::MangaDb;
use crate::model::{
    AppSettings, GiveWay, GlassQuality, LibraryDisplay, LibrarySort, Look, MediaKind, PlayerOneHand, ReaderMode, SmoothMethod, ThemeMode,
};

fn parse_csv_strings(v: &str) -> Vec<String> {
    v.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect()
}

fn parse_csv_i64(v: &str) -> Vec<i64> {
    v.split(',').filter_map(|s| s.trim().parse().ok()).collect()
}

fn join_i64(ids: &[i64]) -> String {
    let mut out = String::new();
    for (i, id) in ids.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        use std::fmt::Write;
        let _ = write!(out, "{id}");
    }
    out
}

fn bool_str(b: bool) -> &'static str {
    if b { "1" } else { "0" }
}

impl MangaDb {
    pub fn load_settings(&self) -> AppSettings {
        let mut s = AppSettings::default();
        // A database that never saved a look is new (Modern, with the guide) or old (Classic).
        if self.get_setting("look").is_none() && self.is_fresh() {
            s.look = Look::Modern;
            s.setup_done = false;
            s.setup_langs_seeded = false;
        }
        let (mut old_anime4k, mut saw_upscaler) = (false, false);
        if let Ok(mut stmt) = self.conn().prepare("SELECT key, value FROM settings") {
            if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))) {
                for (k, v) in rows.flatten() {
                    match k.as_str() {
                        "look" => s.look = Look::from_str(&v),
                        "app_language" if crate::i18n::LANGUAGES.iter().any(|(code, _)| *code == v) => s.app_language = v,
                        "theme_mode" => s.theme_mode = ThemeMode::from_str(&v),
                        "frosted_glass" => s.frosted_glass = v == "1",
                        "glass_chosen" => s.glass_chosen = v == "1",
                        "glass_quality" => s.glass_quality = GlassQuality::from_str(&v),
                        "auto_glass_gpu" => s.auto_glass_gpu = v,
                        "auto_glass_tier" => s.auto_glass_tier = v,
                        "big_screen" => s.big_screen = v == "1",
                        "big_screen_chosen" => s.big_screen_chosen = v == "1",
                        "reduce_motion" => s.reduce_motion = v == "1",
                        "reduce_chosen" => s.reduce_chosen = v == "1",
                        "setup_done" => s.setup_done = v == "1",
                        "setup_page" => s.setup_page = v.parse().unwrap_or(0),
                        "setup_langs_seeded" => s.setup_langs_seeded = v == "1",
                        "new_look_note_seen" => s.new_look_note_seen = v == "1",
                        "default_reader_mode" => s.default_reader_mode = ReaderMode::from_str(&v),
                        "show_nsfw_sources" => s.show_nsfw_sources = v == "1",
                        "all_ages_pkgs" => s.all_ages_pkgs = v.split(',').filter(|p| !p.is_empty()).map(str::to_string).collect(),
                        "cloudflare_hosts" => {
                            s.cloudflare_hosts = v
                                .split(',')
                                .filter_map(|pair| {
                                    let (k, ts) = pair.split_once('=')?;
                                    let k = k.trim();
                                    let ts = ts.trim().parse::<i64>().ok()?;
                                    (!k.is_empty() && ts > 0).then(|| (k.to_string(), ts))
                                })
                                .collect();
                        }
                        "source_langs" => s.source_langs = parse_csv_strings(&v),
                        "source_langs_before_all" => s.source_langs_before_all = parse_csv_strings(&v),
                        "local_dir" => s.local_dir = v,
                        "library_columns" => {
                            if let Ok(n) = v.parse::<u32>() {
                                s.library_columns = n.clamp(2, 5);
                            }
                        }
                        "library_sort" => s.library_sort = LibrarySort::from_str(&v),
                        "library_sort_asc" => s.library_sort_asc = v == "1",
                        "library_display" => s.library_display = LibraryDisplay::from_str(&v),
                        "show_unread_badges" => s.show_unread_badges = v == "1",
                        "ui_scale" => s.ui_scale = v.parse().unwrap_or(0.0),
                        "show_category_tabs" => s.show_category_tabs = v == "1",
                        "incognito_mode" => s.incognito_mode = v == "1",
                        "tracking_after_reading" => s.tracking_after_reading = v == "1",
                        "tracking_after_mark_read" => s.tracking_after_mark_read = v == "1",
                        "tracking_backup_sign_ins" => s.tracking_backup_sign_ins = v == "1",
                        "tracking_pull_progress" => s.tracking_pull_progress = v == "1",
                        "third_party_metadata" => s.third_party_metadata = v == "1",
                        "third_party_airing" => s.third_party_airing = v == "1",
                        "airing_alert_mins" => s.airing_alert_mins = v.parse().unwrap_or(30),
                        "third_party_discovery" => s.third_party_discovery = v == "1",
                        "downloaded_only" => s.downloaded_only = v == "1",
                        "keep_screen_on" => s.keep_screen_on = v == "1",
                        "auto_dual_page" => s.auto_dual_page = v == "1",
                        "auto_webtoon" => s.auto_webtoon = v == "1",
                        "dedup_chapters" => s.dedup_chapters = v == "1",
                        "media_kind" => s.media_kind = MediaKind::from_i32(v.parse().unwrap_or(0)),
                        "update_skip_completed" => s.update_skip_completed = v == "1",
                        "update_skip_not_started" => s.update_skip_not_started = v == "1",
                        "update_skip_unread" => s.update_skip_unread = v == "1",
                        "auto_update_hours" => s.auto_update_hours = v.parse().unwrap_or(0),
                        "auto_update_wifi_only" => s.auto_update_wifi_only = v == "1",
                        "auto_update_charging" => s.auto_update_charging = v == "1",
                        "secure_dns_mode" => s.secure_dns_mode = v.parse::<u8>().map_or(1, |x| x.min(2)),
                        "secure_dns_provider" => s.secure_dns_provider = v.parse::<u8>().map_or(0, |x| x.min(2)),
                        "last_auto_update" => s.last_auto_update = v.parse().unwrap_or(0),
                        "auto_update_cycle_ms" => s.auto_update_cycle_ms = v.parse().unwrap_or(0),
                        "manual_sync_resume_ms" => s.manual_sync_resume_ms = v.parse().unwrap_or(0),
                        "manual_sync_resume_anime" => s.manual_sync_resume_anime = v == "1",
                        "last_checked_manga" => s.last_checked_manga = v.parse().unwrap_or(0),
                        "last_checked_anime" => s.last_checked_anime = v.parse().unwrap_or(0),
                        "auto_backup_hours" => s.auto_backup_hours = v.parse().unwrap_or(0),
                        "auto_backup_keep" => s.auto_backup_keep = v.parse().unwrap_or(5),
                        "auto_backup_folder" => s.auto_backup_folder = v,
                        "last_auto_backup" => s.last_auto_backup = v.parse().unwrap_or(0),
                        "player_quality" => s.player_quality = v,
                        "player_skip_s" => s.player_skip_s = v.parse().unwrap_or(10).clamp(1, 120),
                        "player_watched_pct" => s.player_watched_pct = v.parse().unwrap_or(90).clamp(50, 100),
                        "player_subs_on" => s.player_subs_on = v == "1",
                        "player_autoplay_next" => s.player_autoplay_next = v != "0",
                        "player_rtx_hdr" => s.player_rtx_hdr = v == "1",
                        "player_one_hand" => s.player_one_hand = PlayerOneHand::from_str(&v),
                        "player_smooth" => {
                            // "1" is the old on/off switch.
                            s.player_smooth = match v.as_str() {
                                "1" | "2" => 2,
                                n @ ("3" | "4" | "5") => n.parse().unwrap_or(2),
                                _ => 0,
                            }
                        }
                        "player_smooth_method" => s.player_smooth_method = SmoothMethod::from_key(&v),
                        "player_gives_way" => s.player_gives_way = GiveWay::from_key(&v),
                        "player_upscaler" => {
                            s.player_upscaler = v;
                            saw_upscaler = true;
                        }
                        // Before there was a choice, Anime4K was an on/off switch.
                        "player_anime4k" => old_anime4k = v == "1",
                        "npu_upscale" => s.npu_upscale = v == "1",
                        "npu_model_realesrgan" => s.npu_model_realesrgan = v == "1",
                        "sharpen_rtx" => s.sharpen_rtx = v == "1",
                        "sharpen_apple" => s.sharpen_apple = v == "1",
                        "download_sharpen" => s.download_sharpen = v == "1",
                        "translate_language" => s.translate_language = v,
                        "translate_from" => {
                            s.translate_from = v
                                .split(',')
                                .filter_map(|p| p.split_once(':'))
                                .filter_map(|(id, c)| Some((id.parse::<i64>().ok()?, c.to_string())))
                                .filter(|(_, c)| matches!(c.as_str(), "ja" | "ko" | "zh" | "latin"))
                                .collect()
                        }
                        "translate_sources" => s.translate_sources = v,
                        "torrentio_store_gb" => s.torrentio_store_gb = v.parse().unwrap_or(0),
                        "torrentio_up_kbps" => s.torrentio_up_kbps = v.parse().unwrap_or(500),
                        "torrentio_mobile_data" => s.torrentio_mobile_data = v == "1",
                        "torrentio_link" => s.torrentio_link = v,
                        "addon_source" => s.addon_source = v,
                        "addon_keys" => s.addon_keys = v,
                        "torrentio_notice_seen" => s.torrentio_notice_seen = v == "1",
                        "torrentio_show_langs" => s.torrentio_show_langs = v,
                        "torrentio_sound_lang" => s.torrentio_sound_lang = v,
                        "torrentio_sub_lang" => s.torrentio_sub_lang = v,
                        "translate_kind" => s.translate_kind = v,
                        "translate_address" => s.translate_address = v,
                        "translate_model" => s.translate_model = v,
                        "translate_checked" => s.translate_checked = v == "1",
                        "translate_pages" => s.translate_pages = v.parse().unwrap_or(4).clamp(1, 16),
                        "translate_pictures" => s.translate_pictures = v == "1",
                        "translate_effort" => s.translate_effort = v,
                        "show_translated" => s.show_translated = v == "1",
                        "reader_hint_seen" => s.reader_hint_seen = v == "1",
                        "select_tip_seen" => s.select_tip_seen = v == "1",
                        "recent_sources" => s.recent_sources = parse_csv_i64(&v),
                        "pinned_sources" => s.pinned_sources = parse_csv_i64(&v),
                        "migrate_sources" => s.migrate_sources = parse_csv_i64(&v),
                        "migrate_anime_sources" => s.migrate_anime_sources = parse_csv_i64(&v),
                        "app_update_prerelease" => s.app_update_prerelease = v == "1",
                        "app_update_last_check" => s.app_update_last_check = v.parse().unwrap_or(0),
                        "sync_url" => s.sync_url = v,
                        "sync_lan_url" => s.sync_lan_url = v,
                        "sync_auto" => s.sync_auto = v != "0",
                        "sync_include_private" => s.sync_include_private = v == "1",
                        "sync_last_ok_ms" => s.sync_last_ok_ms = v.parse().unwrap_or(0),
                        "sync_last_err" => s.sync_last_err = v,
                        "cache_pool_mb" => s.cache_pool_mb = v.parse().unwrap_or(crate::disk_cache::DEFAULT_CACHE_POOL_MB),
                        "cache_ttl_days" => s.cache_ttl_days = v.parse().unwrap_or(crate::disk_cache::DEFAULT_CACHE_TTL_DAYS),
                        "lan_cache_share" => s.lan_cache_share = v == "1",
                        "lan_cache_use" => s.lan_cache_use = v != "0",
                        "lan_cache_peer" => s.lan_cache_peer = v,
                        "cloud_cache_enabled" => s.cloud_cache_enabled = v == "1",
                        "hls_cache_enabled" => s.hls_cache_enabled = v == "1",
                        "desktop_server_enabled" => s.desktop_server_enabled = v == "1",
                        "novel_mode" if matches!(v.as_str(), "scroll" | "paged") => s.novel_mode = v,
                        "novel_theme" if matches!(v.as_str(), "auto" | "light" | "sepia" | "dark" | "amoled") => s.novel_theme = v,
                        "novel_font" if matches!(v.as_str(), "serif" | "sans") => s.novel_font = v,
                        "novel_font_size_sp" => s.novel_font_size_sp = v.parse::<f32>().unwrap_or(18.0).clamp(12.0, 32.0),
                        "novel_line_height" => s.novel_line_height = v.parse::<f32>().unwrap_or(1.6).clamp(1.2, 2.2),
                        "novel_margin_dp" => s.novel_margin_dp = v.parse::<f32>().unwrap_or(20.0).clamp(8.0, 64.0),
                        "novel_para_spacing_em" => s.novel_para_spacing_em = v.parse::<f32>().unwrap_or(0.75).clamp(0.2, 2.0),
                        _ => {}
                    }
                }
            }
        }
        crate::disk_cache::set_cache_policy_from_settings(s.cache_pool_mb, s.cache_ttl_days);
        if !s.sync_url.trim().is_empty() {
            self.set_sync_active(true);
        }
        if old_anime4k && !saw_upscaler {
            s.player_upscaler = "anime4k".into();
        }
        // Glass is part of Modern's look: on until the user sets the switch themselves.
        if !s.glass_chosen {
            s.frosted_glass = true;
        }
        s
    }

    pub fn save_settings(&self, s: &AppSettings) -> rusqlite::Result<()> {
        // One transaction: each row on its own was a commit (and a flush to storage) of its own,
        // about eighty of them, on the drawing thread.
        self.with_tx(|| {
            let mut stmt = self
                .conn()
                .prepare_cached("INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)")?;
            let mut put = |k: &str, v: &str| stmt.execute(params![k, v]).map(|_| ());

            put("look", s.look.as_str())?;
            put("app_language", &s.app_language)?;
            put("theme_mode", s.theme_mode.as_str())?;
            put("frosted_glass", bool_str(s.frosted_glass))?;
            put("glass_chosen", bool_str(s.glass_chosen))?;
            put("glass_quality", s.glass_quality.as_str())?;
            put("auto_glass_gpu", &s.auto_glass_gpu)?;
            put("auto_glass_tier", &s.auto_glass_tier)?;
            put("big_screen", bool_str(s.big_screen))?;
            put("big_screen_chosen", bool_str(s.big_screen_chosen))?;
            put("reduce_motion", bool_str(s.reduce_motion))?;
            put("reduce_chosen", bool_str(s.reduce_chosen))?;
            put("setup_done", bool_str(s.setup_done))?;
            put("setup_page", &s.setup_page.to_string())?;
            put("setup_langs_seeded", bool_str(s.setup_langs_seeded))?;
            put("new_look_note_seen", bool_str(s.new_look_note_seen))?;
            put("default_reader_mode", s.default_reader_mode.as_str())?;
            put("show_nsfw_sources", bool_str(s.show_nsfw_sources))?;
            put("source_langs", &s.source_langs.join(","))?;
            put("source_langs_before_all", &s.source_langs_before_all.join(","))?;
            put("local_dir", &s.local_dir)?;
            put("library_columns", &s.library_columns.to_string())?;
            put("library_sort", s.library_sort.as_str())?;
            put("library_sort_asc", bool_str(s.library_sort_asc))?;
            put("library_display", s.library_display.as_str())?;
            put("show_unread_badges", bool_str(s.show_unread_badges))?;
            put("ui_scale", &s.ui_scale.to_string())?;
            put("all_ages_pkgs", &s.all_ages_pkgs.join(","))?;
            let mut cf_pairs: Vec<(&String, &i64)> = s.cloudflare_hosts.iter().collect();
            cf_pairs.sort_by(|a, b| a.0.cmp(b.0));
            let cf_csv = cf_pairs
                .into_iter()
                .map(|(k, ts)| format!("{k}={ts}"))
                .collect::<Vec<_>>()
                .join(",");
            put("cloudflare_hosts", &cf_csv)?;
            put("show_category_tabs", bool_str(s.show_category_tabs))?;
            put("incognito_mode", bool_str(s.incognito_mode))?;
            put("tracking_after_reading", bool_str(s.tracking_after_reading))?;
            put("tracking_after_mark_read", bool_str(s.tracking_after_mark_read))?;
            put("tracking_backup_sign_ins", bool_str(s.tracking_backup_sign_ins))?;
            put("tracking_pull_progress", bool_str(s.tracking_pull_progress))?;
            put("third_party_metadata", bool_str(s.third_party_metadata))?;
            put("third_party_airing", bool_str(s.third_party_airing))?;
            put("airing_alert_mins", &s.airing_alert_mins.to_string())?;
            put("third_party_discovery", bool_str(s.third_party_discovery))?;
            put("downloaded_only", bool_str(s.downloaded_only))?;
            put("keep_screen_on", bool_str(s.keep_screen_on))?;
            put("auto_dual_page", bool_str(s.auto_dual_page))?;
            put("auto_webtoon", bool_str(s.auto_webtoon))?;
            put("dedup_chapters", bool_str(s.dedup_chapters))?;
            put("media_kind", &s.media_kind.as_i32().to_string())?;
            put("update_skip_completed", bool_str(s.update_skip_completed))?;
            put("update_skip_not_started", bool_str(s.update_skip_not_started))?;
            put("update_skip_unread", bool_str(s.update_skip_unread))?;
            put("auto_update_hours", &s.auto_update_hours.to_string())?;
            put("auto_update_wifi_only", bool_str(s.auto_update_wifi_only))?;
            put("auto_update_charging", bool_str(s.auto_update_charging))?;
            put("secure_dns_mode", &s.secure_dns_mode.to_string())?;
            put("secure_dns_provider", &s.secure_dns_provider.to_string())?;
            put("last_auto_update", &s.last_auto_update.to_string())?;
            put("auto_update_cycle_ms", &s.auto_update_cycle_ms.to_string())?;
            put("manual_sync_resume_ms", &s.manual_sync_resume_ms.to_string())?;
            put("manual_sync_resume_anime", bool_str(s.manual_sync_resume_anime))?;
            put("last_checked_manga", &s.last_checked_manga.to_string())?;
            put("last_checked_anime", &s.last_checked_anime.to_string())?;
            put("auto_backup_hours", &s.auto_backup_hours.to_string())?;
            put("auto_backup_keep", &s.auto_backup_keep.to_string())?;
            put("auto_backup_folder", &s.auto_backup_folder)?;
            put("last_auto_backup", &s.last_auto_backup.to_string())?;
            put("player_quality", &s.player_quality)?;
            put("player_skip_s", &s.player_skip_s.to_string())?;
            put("player_watched_pct", &s.player_watched_pct.to_string())?;
            put("player_subs_on", bool_str(s.player_subs_on))?;
            put("player_autoplay_next", bool_str(s.player_autoplay_next))?;
            put("player_upscaler", &s.player_upscaler)?;
            put("player_smooth", &s.player_smooth.to_string())?;
            put("player_smooth_method", s.player_smooth_method.key())?;
            put("player_gives_way", s.player_gives_way.key())?;
            put("player_rtx_hdr", bool_str(s.player_rtx_hdr))?;
            put("player_one_hand", s.player_one_hand.as_str())?;
            put("npu_upscale", bool_str(s.npu_upscale))?;
            put("npu_model_realesrgan", bool_str(s.npu_model_realesrgan))?;
            put("sharpen_rtx", bool_str(s.sharpen_rtx))?;
            put("sharpen_apple", bool_str(s.sharpen_apple))?;
            put("download_sharpen", bool_str(s.download_sharpen))?;
            put("translate_language", &s.translate_language)?;
            put(
                "translate_from",
                &s.translate_from.iter().map(|(id, c)| format!("{id}:{c}")).collect::<Vec<_>>().join(","),
            )?;
            put("translate_sources", &s.translate_sources)?;
            put("torrentio_store_gb", &s.torrentio_store_gb.to_string())?;
            put("torrentio_up_kbps", &s.torrentio_up_kbps.to_string())?;
            put("torrentio_mobile_data", bool_str(s.torrentio_mobile_data))?;
            put("torrentio_link", &s.torrentio_link)?;
            put("addon_source", &s.addon_source)?;
            put("addon_keys", &s.addon_keys)?;
            put("torrentio_notice_seen", bool_str(s.torrentio_notice_seen))?;
            put("torrentio_show_langs", &s.torrentio_show_langs)?;
            put("torrentio_sound_lang", &s.torrentio_sound_lang)?;
            put("torrentio_sub_lang", &s.torrentio_sub_lang)?;
            put("translate_kind", &s.translate_kind)?;
            put("translate_address", &s.translate_address)?;
            put("translate_model", &s.translate_model)?;
            put("translate_checked", bool_str(s.translate_checked))?;
            put("translate_pages", &s.translate_pages.to_string())?;
            put("translate_pictures", bool_str(s.translate_pictures))?;
            put("translate_effort", &s.translate_effort)?;
            put("show_translated", bool_str(s.show_translated))?;
            put("reader_hint_seen", bool_str(s.reader_hint_seen))?;
            put("select_tip_seen", bool_str(s.select_tip_seen))?;
            put("recent_sources", &join_i64(&s.recent_sources))?;
            put("pinned_sources", &join_i64(&s.pinned_sources))?;
            put("migrate_sources", &join_i64(&s.migrate_sources))?;
            put("migrate_anime_sources", &join_i64(&s.migrate_anime_sources))?;
            put("app_update_prerelease", bool_str(s.app_update_prerelease))?;
            put("app_update_last_check", &s.app_update_last_check.to_string())?;
            put("sync_url", &s.sync_url)?;
            put("sync_lan_url", &s.sync_lan_url)?;
            put("sync_auto", bool_str(s.sync_auto))?;
            put("sync_include_private", bool_str(s.sync_include_private))?;
            put("sync_last_ok_ms", &s.sync_last_ok_ms.to_string())?;
            put("sync_last_err", &s.sync_last_err)?;
            put("cache_pool_mb", &s.cache_pool_mb.to_string())?;
            put("cache_ttl_days", &s.cache_ttl_days.to_string())?;
            put("lan_cache_share", bool_str(s.lan_cache_share))?;
            put("lan_cache_use", bool_str(s.lan_cache_use))?;
            put("lan_cache_peer", &s.lan_cache_peer)?;
            put("cloud_cache_enabled", bool_str(s.cloud_cache_enabled))?;
            put("hls_cache_enabled", bool_str(s.hls_cache_enabled))?;
            put("desktop_server_enabled", bool_str(s.desktop_server_enabled))?;
            put("novel_mode", &s.novel_mode)?;
            put("novel_theme", &s.novel_theme)?;
            put("novel_font", &s.novel_font)?;
            put("novel_font_size_sp", &s.novel_font_size_sp.clamp(12.0, 32.0).to_string())?;
            put("novel_line_height", &s.novel_line_height.clamp(1.2, 2.2).to_string())?;
            put("novel_margin_dp", &s.novel_margin_dp.clamp(8.0, 64.0).to_string())?;
            put("novel_para_spacing_em", &s.novel_para_spacing_em.clamp(0.2, 2.0).to_string())?;

            crate::disk_cache::set_cache_policy_from_settings(s.cache_pool_mb, s.cache_ttl_days);
            self.set_sync_active(!s.sync_url.trim().is_empty());
            Ok(())
        })
    }
}
