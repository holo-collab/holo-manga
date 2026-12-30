//! Draws the Statistics dashboard (`Screen::Statistics`) and its "See all" drill-down pages
//! (`Screen::StatisticsList`) in both Modern (Liquid Glass) and Classic looks.
//!
//! Every interactive rectangle comes directly from `st.statistics_layout()` /
//! `st.statistics_list_layout()`, so hits and visuals never disagree.

use manga_core::i18n::interpolate;
use manga_core::stats::{
    DailyMetric, StatsListKind, StatsMedia, StatsRange, StatsSort, civil_from_day_id,
    format_duration_s,
};
use manga_core::ui::glass_parts as gp;
use manga_core::ui::ui_parts::label_baseline;
use manga_core::ui::AppState;
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::fonts::Weight;
use manga_platform::render::Renderer;

use crate::palette::{Palette, palette};
use crate::parts::{draw_card, draw_cover_thumb};

const DOW_LABELS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const MONTHS_SHORT: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

fn is_dark(pal: &Palette) -> bool {
    ((pal.bg >> 16) & 0xFF) < 0x80
}

fn accent_col(pal: &Palette) -> Rgba {
    Rgba::hex(if pal.round { pal.main } else { pal.accent })
}

fn anime_col(pal: &Palette) -> Rgba {
    Rgba::hex(if is_dark(pal) { 0xF59E0B } else { 0xD97706 })
}

fn novel_col(pal: &Palette) -> Rgba {
    Rgba::hex(if is_dark(pal) { 0xA855F7 } else { 0x9333EA })
}

fn media_col(pal: &Palette, media: StatsMedia) -> Rgba {
    match media {
        StatsMedia::Anime => anime_col(pal),
        StatsMedia::Novel => novel_col(pal),
        StatsMedia::All | StatsMedia::Manga => accent_col(pal),
    }
}

fn kind_col(pal: &Palette, kind: i32) -> Rgba {
    match kind {
        1 => anime_col(pal),
        2 => novel_col(pal),
        _ => accent_col(pal),
    }
}

fn streak_col(pal: &Palette) -> Rgba {
    Rgba::hex(if is_dark(pal) { 0x22C55E } else { 0x16A34A })
}

fn track_col(pal: &Palette) -> Rgba {
    Rgba::hex(pal.track).with_alpha(pal.track_alpha.max(0.22))
}

fn draw_pill_toggle<T: Copy + PartialEq>(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    pal: &Palette,
    d: f32,
    items: &[(T, Rect, &str)],
    active: T,
    font_dp: f32,
) {
    let acc = accent_col(pal);
    let trk = track_col(pal);
    let ink = Rgba::hex(pal.text);
    let em = font_dp * d;
    for &(val, rect, label) in items {
        let on = val == active;
        let radius = rect.h * 0.5;
        if on {
            batch.rect(rect, acc, radius);
        } else {
            batch.rect(rect, trk, radius);
        }
        let tw = r.measure(label, em, rect.w - 8.0 * d, Weight::Bold);
        let tx = rect.x + ((rect.w - tw) * 0.5).max(4.0 * d);
        let col = if on {
            Rgba::hex(if is_dark(pal) { 0x0B1220 } else { 0xFFFFFF })
        } else if is_dark(pal) {
            ink.with_alpha(0.85)
        } else {
            ink.with_alpha(0.78)
        };
        r.text(gl, batch, label, tx, label_baseline(rect.y, rect.h, em), em, rect.w - 6.0 * d, col, Weight::Bold);
    }
}

fn draw_text_right(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    text: &str,
    right_x: f32,
    baseline: f32,
    em: f32,
    max_w: f32,
    col: Rgba,
    weight: Weight,
) {
    let w = r.measure(text, em, max_w, weight).min(max_w);
    r.text(gl, batch, text, (right_x - w).max(0.0), baseline, em, max_w, col, weight);
}

fn visible(rect: Rect, hb: f32, screen_h: f32) -> bool {
    rect.y + rect.h >= hb && rect.y <= screen_h
}

pub(crate) fn draw_statistics(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
) {
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    st.max_scroll = st.statistics_max_scroll();
    st.scroll_y = st.scroll_y.clamp(0.0, st.max_scroll);
    let lay = st.statistics_layout();
    let snap = st.stats_ui.snapshot.clone();
    let filter = st.stats_ui.filter;
    let daily_metric = st.stats_ui.daily_metric;
    let acc = accent_col(pal);
    let ani = anime_col(pal);
    let nov = novel_col(pal);
    let active_col = media_col(pal, filter.media);
    let stk = streak_col(pal);
    let trk = track_col(pal);
    let ink = Rgba::hex(pal.text);
    let sub = Rgba::hex(pal.sub);

    // 1. Media switcher segmented control (All | Manga | Anime | Novels) — Liquid Glass sliding lens in Modern
    {
        let first = lay.media_pills[0].1;
        let last = lay.media_pills[3].1;
        let whole = Rect::new(first.x, first.y, (last.x + last.w) - first.x, first.h);
        if visible(whole, hb, st.height) {
            let active_idx = match filter.media {
                StatsMedia::All => 0,
                StatsMedia::Manga => 1,
                StatsMedia::Anime => 2,
                StatsMedia::Novel => 3,
            };
            let labels = [st.tr("All"), st.tr("Manga"), st.tr("Anime"), st.tr("Novels")];
            if pal.round {
                let (drag_place, drag_held) = st.seg_drag_state(manga_core::ui::SegDragKind::StatsMedia);
                crate::glass::draw_segmented_interactive_n(
                    gl,
                    r,
                    batch,
                    pal,
                    d,
                    whole,
                    &labels,
                    Some(drag_place.unwrap_or(active_idx as f32)),
                    1.0,
                    drag_held,
                    Some((crate::draw_ui::bar_glass(st), crate::draw_ui::bg(st))),
                );
            } else {
                let opts = [
                    lay.media_pills[0].1,
                    lay.media_pills[1].1,
                    lay.media_pills[2].1,
                    lay.media_pills[3].1,
                ];
                crate::parts::draw_segmented(gl, r, batch, pal, d, &opts, &labels, active_idx);
            }
        }
    }

    // 2. Range pills (7D | 30D | Year | All)
    if visible(lay.range_pills[0].1, hb, st.height) {
        let items = [
            (StatsRange::Days7, lay.range_pills[0].1, st.tr("7D")),
            (StatsRange::Days30, lay.range_pills[1].1, st.tr("30D")),
            (StatsRange::Year, lay.range_pills[2].1, st.tr("Year")),
            (StatsRange::AllTime, lay.range_pills[3].1, st.tr("All")),
        ];
        draw_pill_toggle(gl, r, batch, pal, d, &items, filter.range, 12.0);
    }

    // 2b. Per-device filter pills (when synced across 2+ devices)
    if !lay.device_pills.is_empty() {
        let mut items: Vec<(Option<i64>, Rect, &str)> = Vec::with_capacity(lay.device_pills.len());
        for &(opt_id, rc) in &lay.device_pills {
            if !visible(rc, hb, st.height) {
                continue;
            }
            let lbl = match opt_id {
                None => st.tr("All devices"),
                Some(did) => snap
                    .devices
                    .iter()
                    .find(|dev| dev.dev_id == did)
                    .map(|dev| dev.name.as_str())
                    .unwrap_or("Device"),
            };
            items.push((opt_id, rc, lbl));
        }
        if !items.is_empty() {
            draw_pill_toggle(gl, r, batch, pal, d, &items, filter.dev_id, 11.5);
        }
    }

    // 3. Four Overview Hero Cards
    let hero_data: [(&str, String, String, Rgba); 4] = match filter.media {
        StatsMedia::Novel => [
            (
                st.tr("Reading time"),
                format_duration_s(snap.novel_time_s),
                interpolate(st.tr("{n} ch"), &[("n", &snap.novel_chapters_read.to_string())]),
                nov,
            ),
            (
                st.tr("Chapters"),
                snap.novel_chapters_read.to_string(),
                st.tr("Novels").to_string(),
                nov,
            ),
            (
                st.tr("Daily avg"),
                format_duration_s(snap.daily_avg_s),
                match snap.avg_min_per_chapter {
                    Some(mpc) => format!("{mpc:.1} m/ch"),
                    None => format!("{:.1} ch/d", snap.daily_avg_units),
                },
                ink,
            ),
            (
                st.tr("Streak"),
                format!("{}d", snap.current_streak),
                interpolate(
                    st.tr("Best {best}d · {days}d"),
                    &[
                        ("best", &snap.longest_streak.to_string()),
                        ("days", &snap.active_days.to_string()),
                    ],
                ),
                stk,
            ),
        ],
        _ => {
            let total_read_s = snap.read_time_s + snap.novel_time_s;
            let read_note = if filter.media == StatsMedia::All && snap.novel_time_s > 0 && snap.read_time_s > 0 {
                format!(
                    "{} M · {} LN",
                    format_duration_s(snap.read_time_s),
                    format_duration_s(snap.novel_time_s)
                )
            } else if snap.pages_read > 0 {
                interpolate(st.tr("{n} pages"), &[("n", &snap.pages_read.to_string())])
            } else {
                interpolate(
                    st.tr("{n} ch"),
                    &[("n", &(snap.chapters_read + snap.novel_chapters_read).to_string())],
                )
            };
            let completed_note = if snap.novel_chapters_read > 0 {
                format!(
                    "{} ch · {} ep · {} ln",
                    snap.chapters_read, snap.episodes_watched, snap.novel_chapters_read
                )
            } else {
                format!("{} ch · {} ep", snap.chapters_read, snap.episodes_watched)
            };
            [
                (
                    st.tr("Reading time"),
                    format_duration_s(total_read_s),
                    read_note,
                    acc,
                ),
                (
                    st.tr("Watch time"),
                    format_duration_s(snap.watch_time_s),
                    interpolate(st.tr("{n} ep"), &[("n", &snap.episodes_watched.to_string())]),
                    ani,
                ),
                (
                    st.tr("Completed"),
                    (snap.chapters_read + snap.episodes_watched + snap.novel_chapters_read).to_string(),
                    completed_note,
                    ink,
                ),
                (
                    st.tr("Streak"),
                    format!("{}d", snap.current_streak),
                    interpolate(
                        st.tr("Best {best}d · {days}d"),
                        &[
                            ("best", &snap.longest_streak.to_string()),
                            ("days", &snap.active_days.to_string()),
                        ],
                    ),
                    stk,
                ),
            ]
        }
    };
    for (i, card) in lay.overview_cards.iter().enumerate() {
        if !visible(*card, hb, st.height) {
            continue;
        }
        draw_card(batch, pal, d, *card);
        let (lbl, ref val, ref note, val_col) = hero_data[i];
        let pad = 18.0 * d;
        let tw = (card.w - 2.0 * pad).max(16.0 * d);
        r.text(gl, batch, lbl, card.x + pad, label_baseline(card.y + 14.0 * d, 18.0 * d, 12.0 * d), 12.0 * d, tw, sub, Weight::Medium);
        r.text(gl, batch, val, card.x + pad, label_baseline(card.y + 36.0 * d, 28.0 * d, 22.0 * d), 22.0 * d, tw, val_col, Weight::Bold);
        r.text(gl, batch, note, card.x + pad, label_baseline(card.y + 68.0 * d, 16.0 * d, 11.5 * d), 11.5 * d, tw, sub, Weight::Regular);
    }

    // 4. Daily Activity Stacked Bar Chart Card
    if visible(lay.daily_card, hb, st.height) {
        let c = lay.daily_card;
        draw_card(batch, pal, d, c);
        let pad = 16.0 * d;
        r.text(gl, batch, st.tr("Daily activity"), c.x + pad, label_baseline(c.y + 16.0 * d, 24.0 * d, 15.0 * d), 15.0 * d, c.w - 160.0 * d, ink, Weight::Bold);

        let dm_items = [
            (DailyMetric::Time, lay.daily_metric_pills[0].1, st.tr("Time")),
            (DailyMetric::Units, lay.daily_metric_pills[1].1, st.tr("Ch/Ep")),
        ];
        draw_pill_toggle(gl, r, batch, pal, d, &dm_items, daily_metric, 11.0);

        // Selected bar detail OR average/best summary
        let subline = if let Some(bar) = st.stats_ui.selected_bar.and_then(|i| snap.daily_bars.get(i)) {
            if filter.media == StatsMedia::Novel {
                format!(
                    "{} · {} · {} ch",
                    bar.detail_label,
                    format_duration_s(bar.total_s()),
                    bar.novel_units
                )
            } else if bar.novel_units > 0 || bar.novel_s > 0 {
                format!(
                    "{} · {} · {} ch · {} ep · {} ln",
                    bar.detail_label,
                    format_duration_s(bar.total_s()),
                    bar.manga_units,
                    bar.anime_units,
                    bar.novel_units
                )
            } else {
                format!(
                    "{} · {} · {} ch · {} ep",
                    bar.detail_label,
                    format_duration_s(bar.total_s()),
                    bar.manga_units,
                    bar.anime_units
                )
            }
        } else {
            let avg = match daily_metric {
                DailyMetric::Time => format!("{}/d", format_duration_s(snap.daily_avg_s)),
                DailyMetric::Units => format!("{:.1}/d", snap.daily_avg_units),
            };
            let best = snap
                .best_day
                .as_ref()
                .map(|b| match daily_metric {
                    DailyMetric::Time => format_duration_s(b.total_s()),
                    DailyMetric::Units => b.total_units().to_string(),
                })
                .unwrap_or_else(|| "—".into());
            interpolate(st.tr("Avg {avg} · Best {best}"), &[("avg", &avg), ("best", &best)])
        };
        r.text(gl, batch, &subline, c.x + pad, label_baseline(c.y + 44.0 * d, 18.0 * d, 11.5 * d), 11.5 * d, c.w - 2.0 * pad, sub, Weight::Regular);

        let plot = lay.daily_plot;
        let max_val = snap
            .daily_bars
            .iter()
            .map(|b| match daily_metric {
                DailyMetric::Time => b.total_s(),
                DailyMetric::Units => b.total_units(),
            })
            .max()
            .unwrap_or(0)
            .max(1) as f32;

        // Baseline & average line
        batch.rect(Rect::new(plot.x, plot.y + plot.h - 1.0 * d, plot.w, 1.0 * d), trk, 0.0);
        let avg_v = match daily_metric {
            DailyMetric::Time => snap.daily_avg_s as f32,
            DailyMetric::Units => snap.daily_avg_units,
        };
        if avg_v > 0.0 && max_val > 0.0 {
            let avg_y = plot.y + plot.h - (avg_v / max_val).clamp(0.0, 1.0) * (plot.h - 8.0 * d);
            batch.rect(Rect::new(plot.x, avg_y, plot.w, 1.0 * d), acc.with_alpha(0.35), 0.0);
        }

        let n = snap.daily_bars.len();
        let label_step = if n <= 12 { 1 } else if n <= 24 { 2 } else { 5 };
        for (i, (bar, rc)) in snap.daily_bars.iter().zip(lay.daily_bars.iter()).enumerate() {
            let (m_val, n_val, a_val) = match daily_metric {
                DailyMetric::Time => (bar.manga_s as f32, bar.novel_s as f32, bar.anime_s as f32),
                DailyMetric::Units => (bar.manga_units as f32, bar.novel_units as f32, bar.anime_units as f32),
            };
            let tot = m_val + n_val + a_val;
            let sel = st.stats_ui.selected_bar == Some(i);
            if sel {
                batch.rect(
                    Rect::new(rc.x - 2.0 * d, rc.y, rc.w + 4.0 * d, rc.h),
                    active_col.with_alpha(0.14),
                    4.0 * d,
                );
            }
            if tot > 0.0 {
                let total_h = ((tot / max_val) * (plot.h - 6.0 * d)).max(3.0 * d);
                let m_h = total_h * (m_val / tot);
                let n_h = total_h * (n_val / tot);
                let a_h = (total_h - m_h - n_h).max(0.0);
                let rad = (rc.w * 0.35).min(4.0 * d);
                let mut cur_y = plot.y + plot.h;
                if m_h > 0.5 {
                    cur_y -= m_h;
                    batch.rect(Rect::new(rc.x, cur_y, rc.w, m_h), acc, rad);
                }
                if n_h > 0.5 {
                    cur_y -= n_h;
                    batch.rect(Rect::new(rc.x, cur_y, rc.w, n_h), nov, rad);
                }
                if a_h > 0.5 {
                    cur_y -= a_h;
                    batch.rect(Rect::new(rc.x, cur_y, rc.w, a_h), ani, rad);
                }
            } else {
                batch.rect(Rect::new(rc.x, plot.y + plot.h - 2.0 * d, rc.w, 2.0 * d), trk, 1.0 * d);
            }
            if i % label_step == 0 || i + 1 == n {
                let em = 10.0 * d;
                let tw = r.measure(&bar.label, em, 36.0 * d, Weight::Regular);
                let lx = (rc.x + (rc.w - tw) * 0.5).clamp(plot.x, plot.x + plot.w - tw);
                r.text(gl, batch, &bar.label, lx, label_baseline(plot.y + plot.h + 4.0 * d, 14.0 * d, em), em, 36.0 * d, if sel { ink } else { sub }, if sel { Weight::Bold } else { Weight::Regular });
            }
        }

        // Bottom legend dots (Manga / Anime / Novels)
        let ly = c.y + c.h - 28.0 * d;
        batch.rect(Rect::new(c.x + pad, ly + 3.0 * d, 8.0 * d, 8.0 * d), acc, 4.0 * d);
        r.text(gl, batch, st.tr("Manga"), c.x + pad + 12.0 * d, label_baseline(ly, 14.0 * d, 10.5 * d), 10.5 * d, 64.0 * d, sub, Weight::Regular);
        batch.rect(Rect::new(c.x + pad + 68.0 * d, ly + 3.0 * d, 8.0 * d, 8.0 * d), ani, 4.0 * d);
        r.text(gl, batch, st.tr("Anime"), c.x + pad + 80.0 * d, label_baseline(ly, 14.0 * d, 10.5 * d), 10.5 * d, 64.0 * d, sub, Weight::Regular);
        batch.rect(Rect::new(c.x + pad + 134.0 * d, ly + 3.0 * d, 8.0 * d, 8.0 * d), nov, 4.0 * d);
        r.text(gl, batch, st.tr("Novels"), c.x + pad + 146.0 * d, label_baseline(ly, 14.0 * d, 10.5 * d), 10.5 * d, 68.0 * d, sub, Weight::Regular);
    }

    // 5. Activity Heatmap Card (18 weeks x 7 days)
    if visible(lay.heatmap_card, hb, st.height) {
        let c = lay.heatmap_card;
        draw_card(batch, pal, d, c);
        let pad = 16.0 * d;
        r.text(gl, batch, st.tr("Activity heatmap"), c.x + pad, label_baseline(c.y + 16.0 * d, 22.0 * d, 15.0 * d), 15.0 * d, c.w * 0.55, ink, Weight::Bold);

        let hm_note = if let Some(cell) = st.stats_ui.selected_heatmap.and_then(|i| snap.heatmap.get(i)) {
            let (y, m, day) = civil_from_day_id(cell.day_id);
            format!(
                "{} {}, {} · {} · {}",
                MONTHS_SHORT[(m - 1) as usize],
                day,
                y,
                format_duration_s(cell.dur_s),
                cell.units
            )
        } else {
            st.tr("Last 18 weeks").to_string()
        };
        draw_text_right(gl, r, batch, &hm_note, c.x + c.w - pad, label_baseline(c.y + 17.0 * d, 20.0 * d, 11.5 * d), 11.5 * d, c.w * 0.55, sub, Weight::Regular);

        let levels = [
            trk,
            active_col.with_alpha(0.28),
            active_col.with_alpha(0.52),
            active_col.with_alpha(0.76),
            active_col,
        ];
        for (i, (cell, rc)) in snap.heatmap.iter().zip(lay.heatmap_cells.iter()).enumerate() {
            if cell.future {
                batch.rect(*rc, trk.with_alpha(0.10), 2.5 * d);
                continue;
            }
            let col = levels[cell.level.min(4) as usize];
            if st.stats_ui.selected_heatmap == Some(i) {
                batch.rect(Rect::new(rc.x - 1.5 * d, rc.y - 1.5 * d, rc.w + 3.0 * d, rc.h + 3.0 * d), ink, 3.5 * d);
            }
            batch.rect(*rc, col, 2.5 * d);
        }

        // Bottom Less ... More legend
        let ly = c.y + c.h - 26.0 * d;
        let sq = 10.0 * d;
        let right = c.x + c.w - pad;
        draw_text_right(gl, r, batch, st.tr("More"), right, label_baseline(ly, 14.0 * d, 10.0 * d), 10.0 * d, 40.0 * d, sub, Weight::Regular);
        let mut sx = right - 34.0 * d - 5.0 * (sq + 3.0 * d);
        draw_text_right(gl, r, batch, st.tr("Less"), sx - 4.0 * d, label_baseline(ly, 14.0 * d, 10.0 * d), 10.0 * d, 40.0 * d, sub, Weight::Regular);
        for col in levels {
            batch.rect(Rect::new(sx, ly + 2.0 * d, sq, sq), col, 2.0 * d);
            sx += sq + 3.0 * d;
        }
    }

    // 6. Most Time Spent / Top Titles Card
    if visible(lay.titles_card, hb, st.height) {
        let c = lay.titles_card;
        draw_card(batch, pal, d, c);
        let pad = 16.0 * d;
        let heading = match filter.sort {
            StatsSort::Time => st.tr("Most time spent"),
            StatsSort::Count => st.tr("Most completed"),
        };
        let max_head_w = (lay.titles_sort_pills[0].1.x - (c.x + pad) - 8.0 * d).max(40.0 * d);
        r.text(gl, batch, heading, c.x + pad, label_baseline(c.y + 16.0 * d, 24.0 * d, 15.0 * d), 15.0 * d, max_head_w, ink, Weight::Bold);

        let sort_items = [
            (StatsSort::Time, lay.titles_sort_pills[0].1, st.tr("Time")),
            (StatsSort::Count, lay.titles_sort_pills[1].1, st.tr("Count")),
        ];
        draw_pill_toggle(gl, r, batch, pal, d, &sort_items, filter.sort, 11.0);

        if let Some(sa) = lay.titles_see_all {
            draw_text_right(gl, r, batch, st.tr("See all"), sa.x + sa.w, label_baseline(sa.y, sa.h, 12.0 * d), 12.0 * d, sa.w, acc, Weight::Bold);
        }

        if lay.title_rows.is_empty() {
            r.text(
                gl,
                batch,
                st.tr("Start reading or watching to see your top titles here."),
                c.x + pad,
                label_baseline(c.y + 52.0 * d, 24.0 * d, 12.5 * d),
                12.5 * d,
                c.w - 2.0 * pad,
                sub,
                Weight::Regular,
            );
        } else {
            let max_metric = snap
                .top_titles
                .first()
                .map(|t| match filter.sort {
                    StatsSort::Time => t.dur_s.max(1) as f32,
                    StatsSort::Count => t.units_done.max(1) as f32,
                })
                .unwrap_or(1.0);
            for (idx, row_rc) in &lay.title_rows {
                let Some(t) = snap.top_titles.get(*idx) else { continue };
                draw_title_stat_row(gl, r, batch, st, pal, *idx + 1, t, *row_rc, filter.sort, max_metric);
            }
        }
    }

    // 7. Library & Tracker Snapshot Card
    if visible(lay.library_card, hb, st.height) {
        let c = lay.library_card;
        draw_card(batch, pal, d, c);
        let pad = 16.0 * d;
        r.text(gl, batch, st.tr("Library & tracking"), c.x + pad, label_baseline(c.y + 16.0 * d, 22.0 * d, 15.0 * d), 15.0 * d, c.w - 2.0 * pad, ink, Weight::Bold);
        let lib = &snap.library;
        let mean_str = match lib.mean_score {
            Some(sc) => format!("{sc:.1} / 10"),
            None => "—".into(),
        };
        let cells: [(&str, String); 6] = [
            (st.tr("In library"), lib.in_library.to_string()),
            (st.tr("Completed"), lib.completed.to_string()),
            (st.tr("Started"), lib.started.to_string()),
            (st.tr("Unread"), lib.unread.to_string()),
            (st.tr("Downloaded"), lib.downloaded_chapters.to_string()),
            (
                if lib.scored_count > 0 { st.tr("Mean score") } else { st.tr("Tracked") },
                if lib.scored_count > 0 {
                    format!("{} ({})", mean_str, lib.tracked_titles)
                } else {
                    lib.tracked_titles.to_string()
                },
            ),
        ];
        let cols = 3usize;
        let cell_w = (c.w - 2.0 * pad) / cols as f32;
        let cell_h = 52.0 * d;
        let gy = c.y + 48.0 * d;
        for (i, (lbl, val)) in cells.iter().enumerate() {
            let cx = c.x + pad + (i % cols) as f32 * cell_w;
            let cy = gy + (i / cols) as f32 * cell_h;
            r.text(gl, batch, lbl, cx, label_baseline(cy, 16.0 * d, 11.0 * d), 11.0 * d, cell_w - 6.0 * d, sub, Weight::Regular);
            r.text(gl, batch, val, cx, label_baseline(cy + 16.0 * d, 24.0 * d, 16.5 * d), 16.5 * d, cell_w - 6.0 * d, ink, Weight::Bold);
        }
    }

    // 8. Top Genres Card
    if visible(lay.genres_card, hb, st.height) {
        draw_breakdown_card(
            gl,
            r,
            batch,
            st,
            pal,
            lay.genres_card,
            st.tr("Top genres"),
            lay.genres_see_all,
            &lay.genre_rows,
            &snap.top_genres,
            filter.sort,
            acc,
        );
    }

    // 9. Top Sources Card
    if visible(lay.sources_card, hb, st.height) {
        draw_breakdown_card(
            gl,
            r,
            batch,
            st,
            pal,
            lay.sources_card,
            st.tr("Top sources"),
            lay.sources_see_all,
            &lay.source_rows,
            &snap.top_sources,
            filter.sort,
            ani,
        );
    }

    // 9b. By Device Breakdown Card
    if let Some(dev_card) = lay.devices_card {
        if visible(dev_card, hb, st.height) {
            draw_devices_card(
                gl,
                r,
                batch,
                st,
                pal,
                dev_card,
                &lay.device_rows,
                &snap.devices,
                filter.dev_id,
            );
        }
    }

    // 10. Reading & Watching Habits Card
    if visible(lay.habits_card, hb, st.height) {
        let c = lay.habits_card;
        draw_card(batch, pal, d, c);
        let pad = 16.0 * d;
        r.text(gl, batch, st.tr("Habits & pace"), c.x + pad, label_baseline(c.y + 16.0 * d, 22.0 * d, 15.0 * d), 15.0 * d, c.w * 0.5, ink, Weight::Bold);

        let pace = match (snap.avg_pages_per_min, snap.avg_min_per_chapter) {
            (Some(ppm), Some(mpc)) => format!("{ppm:.1} pg/m · {mpc:.1} m/ch"),
            (Some(ppm), None) => format!("{ppm:.1} pg/m"),
            (None, Some(mpc)) => format!("{mpc:.1} m/ch"),
            (None, None) => String::new(),
        };
        if !pace.is_empty() {
            draw_text_right(gl, r, batch, &pace, c.x + c.w - pad, label_baseline(c.y + 17.0 * d, 20.0 * d, 11.5 * d), 11.5 * d, c.w * 0.55, acc, Weight::Bold);
        }

        // Time of day (24h)
        let peak_h = snap
            .hourly_s
            .iter()
            .enumerate()
            .max_by_key(|&(_, &v)| v)
            .filter(|&(_, &v)| v > 0)
            .map(|(h, _)| format!("{h:02}:00"));
        let h_label = match peak_h {
            Some(p) => interpolate(st.tr("Time of day · Peak {hour}"), &[("hour", &p)]),
            None => st.tr("Time of day").to_string(),
        };
        r.text(gl, batch, &h_label, c.x + pad, label_baseline(c.y + 44.0 * d, 16.0 * d, 11.5 * d), 11.5 * d, c.w - 2.0 * pad, sub, Weight::Medium);

        let hp = lay.hourly_plot;
        let h_max = snap.hourly_s.iter().copied().max().unwrap_or(0).max(1) as f32;
        let slot_w = hp.w / 24.0;
        let bw = (slot_w - 2.0 * d).max(2.0 * d);
        for (h, &v) in snap.hourly_s.iter().enumerate() {
            let bx = hp.x + h as f32 * slot_w + (slot_w - bw) * 0.5;
            let bh = if v > 0 { ((v as f32 / h_max) * (hp.h - 14.0 * d)).max(3.0 * d) } else { 2.0 * d };
            let col = if v > 0 { active_col } else { trk };
            batch.rect(Rect::new(bx, hp.y + hp.h - 14.0 * d - bh, bw, bh), col, 2.0 * d);
            if matches!(h, 0 | 6 | 12 | 18 | 23) {
                let lbl = format!("{h:02}");
                r.text(gl, batch, &lbl, bx, label_baseline(hp.y + hp.h - 12.0 * d, 12.0 * d, 9.5 * d), 9.5 * d, 24.0 * d, sub, Weight::Regular);
            }
        }

        // Day of week (Mon..Sun)
        let peak_d = snap
            .dow_s
            .iter()
            .enumerate()
            .max_by_key(|&(_, &v)| v)
            .filter(|&(_, &v)| v > 0)
            .map(|(di, _)| DOW_LABELS[di]);
        let d_label = match peak_d {
            Some(p) => interpolate(st.tr("Day of week · Most on {day}"), &[("day", p)]),
            None => st.tr("Day of week").to_string(),
        };
        r.text(gl, batch, &d_label, c.x + pad, label_baseline(c.y + 140.0 * d, 16.0 * d, 11.5 * d), 11.5 * d, c.w - 2.0 * pad, sub, Weight::Medium);

        let dp = lay.dow_plot;
        let d_max = snap.dow_s.iter().copied().max().unwrap_or(0).max(1) as f32;
        let dslot = dp.w / 7.0;
        let dbw = (dslot * 0.52).clamp(8.0 * d, 28.0 * d);
        for (di, &v) in snap.dow_s.iter().enumerate() {
            let bx = dp.x + di as f32 * dslot + (dslot - dbw) * 0.5;
            let bh = if v > 0 { ((v as f32 / d_max) * (dp.h - 16.0 * d)).max(3.0 * d) } else { 2.0 * d };
            let col = if v > 0 { stk } else { trk };
            batch.rect(Rect::new(bx, dp.y + dp.h - 16.0 * d - bh, dbw, bh), col, 3.0 * d);
            let lbl = DOW_LABELS[di];
            let tw = r.measure(lbl, 10.0 * d, dslot, Weight::Regular);
            r.text(gl, batch, lbl, dp.x + di as f32 * dslot + (dslot - tw) * 0.5, label_baseline(dp.y + dp.h - 14.0 * d, 14.0 * d, 10.0 * d), 10.0 * d, dslot, sub, Weight::Regular);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_title_stat_row(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    pal: &Palette,
    rank: usize,
    t: &manga_core::stats::TitleStat,
    rc: Rect,
    sort: StatsSort,
    max_metric: f32,
) {
    let d = st.density;
    let ink = Rgba::hex(pal.text);
    let sub = Rgba::hex(pal.sub);
    let trk = track_col(pal);
    let bar_col = kind_col(pal, t.kind);

    // Rank
    let rk = format!("{rank}");
    r.text(gl, batch, &rk, rc.x + 2.0 * d, label_baseline(rc.y, rc.h, 12.5 * d), 12.5 * d, 20.0 * d, sub, Weight::Bold);

    // Cover thumbnail
    let th = (rc.h - 10.0 * d).max(28.0 * d);
    let tw = th * 0.70;
    let thumb = Rect::new(rc.x + 24.0 * d, rc.y + (rc.h - th) * 0.5, tw, th);
    let key = format!("cov:{}:{}", t.source_id, t.url);
    if !draw_cover_thumb(r, batch, pal, thumb, gp::INNER_R_DP * d * 0.7, &key) && !t.thumbnail_url.is_empty() {
        st.request_cover_if_needed(t.source_id, &key, &t.thumbnail_url);
    }

    let text_x = thumb.x + thumb.w + 10.0 * d;
    let right_x = rc.x + rc.w - 4.0 * d;
    let val_str = match sort {
        StatsSort::Time => format_duration_s(t.dur_s),
        StatsSort::Count => {
            if t.kind == 1 {
                format!("{} ep", t.units_done)
            } else {
                format!("{} ch", t.units_done)
            }
        }
    };
    let val_w = r.measure(&val_str, 12.5 * d, 88.0 * d, Weight::Bold);
    let title_w = (right_x - text_x - val_w - 8.0 * d).max(40.0 * d);
    r.text(gl, batch, &t.title, text_x, label_baseline(rc.y + 6.0 * d, 18.0 * d, 13.0 * d), 13.0 * d, title_w, ink, Weight::Medium);
    draw_text_right(gl, r, batch, &val_str, right_x, label_baseline(rc.y + 6.0 * d, 18.0 * d, 12.5 * d), 12.5 * d, 92.0 * d, bar_col, Weight::Bold);

    let secondary = match sort {
        StatsSort::Time => {
            if t.kind == 1 {
                format!("{} ep", t.units_done)
            } else {
                format!("{} ch", t.units_done)
            }
        }
        StatsSort::Count => format_duration_s(t.dur_s),
    };
    r.text(gl, batch, &secondary, text_x, label_baseline(rc.y + 24.0 * d, 14.0 * d, 10.5 * d), 10.5 * d, right_x - text_x, sub, Weight::Regular);

    // Proportional horizontal progress bar
    let bar_y = rc.y + rc.h - 10.0 * d;
    let bar_w = (right_x - text_x).max(20.0 * d);
    let bar_h = 4.5 * d;
    let cur = match sort {
        StatsSort::Time => t.dur_s as f32,
        StatsSort::Count => t.units_done as f32,
    };
    let frac = (cur / max_metric.max(1.0)).clamp(0.0, 1.0);
    batch.rect(Rect::new(text_x, bar_y, bar_w, bar_h), trk, bar_h * 0.5);
    if frac > 0.0 {
        batch.rect(Rect::new(text_x, bar_y, (bar_w * frac).max(bar_h), bar_h), bar_col, bar_h * 0.5);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_breakdown_card(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &AppState,
    pal: &Palette,
    card: Rect,
    title: &str,
    see_all: Option<Rect>,
    rows: &[(usize, Rect)],
    data: &[manga_core::stats::BreakdownStat],
    sort: StatsSort,
    bar_col: Rgba,
) {
    let d = st.density;
    let pad = 16.0 * d;
    let ink = Rgba::hex(pal.text);
    let sub = Rgba::hex(pal.sub);
    let acc = accent_col(pal);
    draw_card(batch, pal, d, card);
    r.text(gl, batch, title, card.x + pad, label_baseline(card.y + 16.0 * d, 22.0 * d, 15.0 * d), 15.0 * d, card.w - 96.0 * d, ink, Weight::Bold);
    if let Some(sa) = see_all {
        draw_text_right(gl, r, batch, st.tr("See all"), sa.x + sa.w, label_baseline(sa.y, sa.h, 12.0 * d), 12.0 * d, sa.w, acc, Weight::Bold);
    }
    if rows.is_empty() {
        r.text(gl, batch, st.tr("No data yet"), card.x + pad, label_baseline(card.y + 50.0 * d, 20.0 * d, 12.5 * d), 12.5 * d, card.w - 2.0 * pad, sub, Weight::Regular);
        return;
    }
    let max_v = data
        .first()
        .map(|b| match sort {
            StatsSort::Time => b.dur_s.max(1) as f32,
            StatsSort::Count => b.count.max(1) as f32,
        })
        .unwrap_or(1.0);
    for &(idx, rc) in rows {
        let Some(item) = data.get(idx) else { continue };
        draw_breakdown_row(gl, r, batch, pal, d, item, rc, sort, max_v, bar_col);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_breakdown_row(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    pal: &Palette,
    d: f32,
    item: &manga_core::stats::BreakdownStat,
    rc: Rect,
    sort: StatsSort,
    max_v: f32,
    bar_col: Rgba,
) {
    let ink = Rgba::hex(pal.text);
    let sub = Rgba::hex(pal.sub);
    let trk = track_col(pal);
    let val_str = match sort {
        StatsSort::Time => format_duration_s(item.dur_s),
        StatsSort::Count => item.count.to_string(),
    };
    let vw = r.measure(&val_str, 12.0 * d, 84.0 * d, Weight::Bold);
    let nw = (rc.w - vw - 8.0 * d).max(40.0 * d);
    r.text(gl, batch, &item.name, rc.x, label_baseline(rc.y + 2.0 * d, 18.0 * d, 12.5 * d), 12.5 * d, nw, ink, Weight::Medium);
    draw_text_right(gl, r, batch, &val_str, rc.x + rc.w, label_baseline(rc.y + 2.0 * d, 18.0 * d, 12.0 * d), 12.0 * d, 88.0 * d, sub, Weight::Bold);

    let bar_h = 4.5 * d;
    let bar_y = rc.y + rc.h - bar_h - 4.0 * d;
    let cur = match sort {
        StatsSort::Time => item.dur_s as f32,
        StatsSort::Count => item.count as f32,
    };
    let frac = (cur / max_v.max(1.0)).clamp(0.0, 1.0);
    batch.rect(Rect::new(rc.x, bar_y, rc.w, bar_h), trk, bar_h * 0.5);
    if frac > 0.0 {
        batch.rect(Rect::new(rc.x, bar_y, (rc.w * frac).max(bar_h), bar_h), bar_col, bar_h * 0.5);
    }
}

/// Draws the "By device" card with stacked Manga + Anime time bars and tap-to-filter selection.
#[allow(clippy::too_many_arguments)]
fn draw_devices_card(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &AppState,
    pal: &Palette,
    card: Rect,
    rows: &[(i64, Rect)],
    devices: &[manga_core::stats::DeviceStat],
    active_dev: Option<i64>,
) {
    let d = st.density;
    let pad = 16.0 * d;
    let ink = Rgba::hex(pal.text);
    let sub = Rgba::hex(pal.sub);
    let acc = accent_col(pal);
    let ani = anime_col(pal);
    let trk = track_col(pal);

    draw_card(batch, pal, d, card);
    r.text(
        gl,
        batch,
        st.tr("By device"),
        card.x + pad,
        label_baseline(card.y + 16.0 * d, 22.0 * d, 15.0 * d),
        15.0 * d,
        card.w * 0.55,
        ink,
        Weight::Bold,
    );
    if devices.len() > 1 {
        let hint = if active_dev.is_some() {
            st.tr("Filtered")
        } else {
            st.tr("Tap to filter")
        };
        draw_text_right(
            gl,
            r,
            batch,
            hint,
            card.x + card.w - pad,
            label_baseline(card.y + 17.0 * d, 20.0 * d, 11.5 * d),
            11.5 * d,
            card.w * 0.45,
            if active_dev.is_some() { acc } else { sub },
            if active_dev.is_some() { Weight::Bold } else { Weight::Regular },
        );
    }

    let total_s: i64 = devices.iter().map(|dv| dv.dur_s).sum::<i64>().max(1);
    let max_s: f32 = devices.iter().map(|dv| dv.dur_s).max().unwrap_or(1).max(1) as f32;

    for &(dev_id, rc) in rows {
        let Some(dev) = devices.iter().find(|dv| dv.dev_id == dev_id) else {
            continue;
        };
        let selected = active_dev == Some(dev_id);
        let rad = if pal.round { 8.0 * d } else { 0.0 };
        if selected {
            batch.rect(rc, acc.with_alpha(0.12), rad);
            batch.outline(rc, acc.with_alpha(0.55), rad, 1.0 * d);
        }
        let ix = rc.x + 6.0 * d;
        let iw = (rc.w - 12.0 * d).max(20.0 * d);
        let pct = ((dev.dur_s as f64 / total_s as f64) * 100.0).round() as i64;
        let val_str = format!("{} · {}%", format_duration_s(dev.dur_s), pct);
        let vw = r.measure(&val_str, 11.5 * d, 110.0 * d, Weight::Bold);
        let name_label = if dev.is_this_device {
            format!("{} · {}", dev.name, st.tr("This device"))
        } else {
            dev.name.clone()
        };
        let nw = (iw - vw - 8.0 * d).max(40.0 * d);
        r.text(
            gl,
            batch,
            &name_label,
            ix,
            label_baseline(rc.y + 5.0 * d, 18.0 * d, 12.5 * d),
            12.5 * d,
            nw,
            if selected { acc } else { ink },
            if selected { Weight::Bold } else { Weight::Medium },
        );
        draw_text_right(
            gl,
            r,
            batch,
            &val_str,
            ix + iw,
            label_baseline(rc.y + 5.0 * d, 18.0 * d, 11.5 * d),
            11.5 * d,
            114.0 * d,
            if selected { acc } else { sub },
            Weight::Bold,
        );

        let bar_h = 5.0 * d;
        let bar_y = rc.y + rc.h - bar_h - 8.0 * d;
        batch.rect(Rect::new(ix, bar_y, iw, bar_h), trk, bar_h * 0.5);
        let tot_frac = (dev.dur_s as f32 / max_s).clamp(0.0, 1.0);
        if tot_frac > 0.0 && dev.dur_s > 0 {
            let nov = novel_col(pal);
            let filled_w = (iw * tot_frac).max(bar_h);
            let m_w = filled_w * (dev.manga_s as f32 / dev.dur_s as f32).clamp(0.0, 1.0);
            let n_w = filled_w * (dev.novel_s as f32 / dev.dur_s as f32).clamp(0.0, 1.0);
            let a_w = (filled_w - m_w - n_w).max(0.0);
            let mut cur_x = ix;
            if m_w > 0.5 {
                let w = m_w.max(bar_h * 0.7).min(iw);
                batch.rect(Rect::new(cur_x, bar_y, w, bar_h), acc, bar_h * 0.5);
                cur_x += m_w;
            }
            if n_w > 0.5 {
                let rem = (ix + iw - cur_x).max(0.0);
                let w = n_w.max(bar_h * 0.7).min(rem);
                if w > 0.5 {
                    batch.rect(Rect::new(cur_x, bar_y, w, bar_h), nov, bar_h * 0.5);
                }
                cur_x += n_w;
            }
            if a_w > 0.5 {
                let rem = (ix + iw - cur_x).max(0.0);
                let w = a_w.max(bar_h * 0.7).min(rem);
                if w > 0.5 {
                    batch.rect(Rect::new(cur_x, bar_y, w, bar_h), ani, bar_h * 0.5);
                }
            }
        }
    }
}

/// Draws the "See all" drill-down page for Titles, Genres, or Sources.
pub(crate) fn draw_statistics_list(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    kind: StatsListKind,
) {
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    st.max_scroll = st.statistics_max_scroll();
    st.scroll_y = st.scroll_y.clamp(0.0, st.max_scroll);
    let lay = st.statistics_list_layout(kind);
    let snap = st.stats_ui.snapshot.clone();
    let sort = st.stats_ui.filter.sort;
    let acc = accent_col(pal);
    let ani = anime_col(pal);

    if visible(lay.sort_pills[0].1, hb, st.height) {
        let items = [
            (StatsSort::Time, lay.sort_pills[0].1, st.tr("By time")),
            (StatsSort::Count, lay.sort_pills[1].1, st.tr("By count")),
        ];
        draw_pill_toggle(gl, r, batch, pal, d, &items, sort, 12.0);
    }

    match kind {
        StatsListKind::Titles => {
            let max_v = snap
                .top_titles
                .first()
                .map(|t| match sort {
                    StatsSort::Time => t.dur_s.max(1) as f32,
                    StatsSort::Count => t.units_done.max(1) as f32,
                })
                .unwrap_or(1.0);
            for (idx, rc) in lay.rows {
                if !visible(rc, hb, st.height) {
                    continue;
                }
                let Some(t) = snap.top_titles.get(idx) else { continue };
                draw_card(batch, pal, d, rc);
                let inner = Rect::new(rc.x + 8.0 * d, rc.y, rc.w - 16.0 * d, rc.h);
                draw_title_stat_row(gl, r, batch, st, pal, idx + 1, t, inner, sort, max_v);
            }
        }
        StatsListKind::Genres => {
            let max_v = snap
                .top_genres
                .first()
                .map(|b| match sort {
                    StatsSort::Time => b.dur_s.max(1) as f32,
                    StatsSort::Count => b.count.max(1) as f32,
                })
                .unwrap_or(1.0);
            for (idx, rc) in lay.rows {
                if !visible(rc, hb, st.height) {
                    continue;
                }
                let Some(item) = snap.top_genres.get(idx) else { continue };
                draw_card(batch, pal, d, rc);
                let inner = Rect::new(rc.x + 12.0 * d, rc.y + 4.0 * d, rc.w - 24.0 * d, rc.h - 8.0 * d);
                draw_breakdown_row(gl, r, batch, pal, d, item, inner, sort, max_v, acc);
            }
        }
        StatsListKind::Sources => {
            let max_v = snap
                .top_sources
                .first()
                .map(|b| match sort {
                    StatsSort::Time => b.dur_s.max(1) as f32,
                    StatsSort::Count => b.count.max(1) as f32,
                })
                .unwrap_or(1.0);
            for (idx, rc) in lay.rows {
                if !visible(rc, hb, st.height) {
                    continue;
                }
                let Some(item) = snap.top_sources.get(idx) else { continue };
                draw_card(batch, pal, d, rc);
                let inner = Rect::new(rc.x + 12.0 * d, rc.y + 4.0 * d, rc.w - 24.0 * d, rc.h - 8.0 * d);
                draw_breakdown_row(gl, r, batch, pal, d, item, inner, sort, max_v, ani);
            }
        }
    }
}
