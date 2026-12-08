//! The gap between a sub-page's header buttons and its first thing (a card, a label), measured on
//! pictures drawn by the real screen code on a 390 dp wide page at 2x (780 by 1688), and whether
//! the buttons' shadows are cut by what is under them. `SUBPAGE_SHOTS=/path/prefix` saves each
//! page as raw RGBA (`prefix-<name>.rgba`); `SUBPAGE_TABLE=1` prints the table.
//! `VK_DRIVER_FILES=... cargo test -p manga-ui --features wgpu subpage_gap -- --nocapture`.

use manga_core::model::{Category, Look};
use manga_core::ui::{AppState, Screen, SettingsSection};
use manga_draw::batch::Batch;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;
use crate::settings_screen_tests::base;

const D: f32 = 2.0;
const W: u32 = 780;
const H: u32 = 1688;

fn shot(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) -> Vec<u8> {
    let mut batch = Batch::new();
    let mut px = Vec::new();
    for _ in 0..40 {
        draw_app(gl, r, pages, &mut batch, st);
        px = gl.capture((W, H));
        if !r.wants_redraw() {
            break;
        }
    }
    px
}

fn rgb(px: &[u8], x: u32, y: u32) -> [i32; 3] {
    let i = ((y * W + x) * 4) as usize;
    [px[i] as i32, px[i + 1] as i32, px[i + 2] as i32]
}

fn dev(a: [i32; 3], b: [i32; 3]) -> i32 {
    (0..3).map(|k| (a[k] - b[k]).abs()).max().unwrap()
}

/// The pages that have the round header: their name, and how to put the state on them.
fn pages() -> Vec<(String, Box<dyn Fn(&mut AppState)>)> {
    let mut v: Vec<(String, Box<dyn Fn(&mut AppState)>)> = Vec::new();
    v.push(("categories".into(), Box::new(|st| {
        st.categories = ["Reading", "Plan to read", "Finished", "On hold"].iter().enumerate().map(|(i, n)| Category { id: 11 + i as i64, name: (*n).into(), sort_order: i as i32 }).collect();
        st.screen = Screen::Categories;
    })));
    v.push(("settings".into(), Box::new(|st| st.screen = Screen::Settings)));
    for sec in SettingsSection::HUB {
        v.push((format!("settings-{sec:?}").to_lowercase(), Box::new(move |st| st.screen = Screen::SettingsSub(sec))));
    }
    v.push(("downloads".into(), Box::new(|st| st.screen = Screen::Downloads)));
    v.push(("addons".into(), Box::new(|st| st.screen = Screen::Addons)));
    v.push(("translations".into(), Box::new(|st| st.screen = Screen::Translations)));
    v.push(("translate-languages".into(), Box::new(|st| st.screen = Screen::TranslateLanguages)));
    v.push(("translate-models".into(), Box::new(|st| st.screen = Screen::TranslateModels)));
    v.push(("languages".into(), Box::new(|st| st.screen = Screen::Languages)));
    v.push(("repos".into(), Box::new(|st| st.screen = Screen::Extensions)));
    // The Extensions page (Browse's Extensions tab, which a phone opens with a Back button) as it shows with a list added: no paste card, so the first
    // thing is a summary row (everything installed), the updates row, or the library's missing row.
    let ext = |name: &str, inst: i64, code: i64| manga_core::model::RepoExtension { name: name.into(), pkg: format!("p.{name}"), lang: "en".into(), code, version: format!("1.4.{code}"), installed_code: inst, repo_base_url: "https://r.example".into(), ..Default::default() };
    let with_list = move |st: &mut AppState, exts: Vec<manga_core::model::RepoExtension>| {
        st.repos = vec![manga_core::model::ExtensionRepo { url: "https://r.example/index.min.json".into(), ..Default::default() }];
        st.repo_extensions = exts;
        st.ext_lang_filter = "ALL".into();
        st.screen = Screen::Main(manga_core::ui::MainTab::Browse);
        st.browse_subtab = manga_core::ui::BrowseSubTab::Extensions;
    };
    v.push(("ext-no-list".into(), Box::new(|st| {
        st.screen = Screen::Main(manga_core::ui::MainTab::Browse);
        st.browse_subtab = manga_core::ui::BrowseSubTab::Extensions;
    })));
    v.push(("ext-summary".into(), Box::new(move |st| with_list(st, vec![ext("Asura", 5, 5), ext("Bato", 3, 3), ext("Dex", 0, 9)]))));
    v.push(("ext-updates".into(), Box::new(move |st| with_list(st, vec![ext("Asura", 5, 7), ext("Bato", 3, 3), ext("Dex", 0, 9)]))));
    v.push(("ext-no-installed".into(), Box::new(move |st| with_list(st, vec![ext("Asura", 0, 5), ext("Dex", 0, 9)]))));
    v.push(("migrate-list".into(), Box::new(|st| st.screen = Screen::MigrateList)));
    v.push(("update-errors".into(), Box::new(|st| st.screen = Screen::UpdateErrors)));
    v
}

/// (gap in dp from the buttons' bottom to the first non-page pixel under them, how many page
/// levels of shadow the first row above it still has in the Back button's column, the same one
/// row inside it).
pub(crate) fn measure(st: &AppState, px: &[u8]) -> Option<(f32, i32, i32)> {
    let d = D;
    let cy = manga_core::ui::glass_parts::header_cy(st.top_ins, d);
    let bottom = (cy + 22.0 * d).ceil() as u32;
    let bgc = rgb(px, 4, bottom + 2);
    // The first row, in the middle columns (no capsule shadow there), that is not the page.
    let (x0, x1) = ((100.0 * d) as u32, W - (130.0 * d) as u32);
    let mut top = None;
    'rows: for y in bottom + 1..H / 2 {
        for x in (x0..x1).step_by(3) {
            if dev(rgb(px, x, y), bgc) > 6 {
                top = Some(y);
                break 'rows;
            }
        }
    }
    let top = top?;
    let xb = (16.0 * d + 22.0 * d) as u32;
    Some(((top as f32 - (cy + 22.0 * d)) / d, dev(rgb(px, xb, top - 1), bgc), dev(rgb(px, xb, top + 1), bgc)))
}

#[test]
fn subpage_gap() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pg = PagePass::new(&gl);
    let mut rows = Vec::new();
    for dark in [false, true] {
        for (name, set) in pages() {
            let (_db, mut st) = base(dark, Look::Modern);
            set(&mut st);
            let px = shot(&gl, &mut r, &mut pg, &mut st);
            let tag = format!("{name}-{}", if dark { "dark" } else { "light" });
            if let Ok(prefix) = std::env::var("SUBPAGE_SHOTS") {
                std::fs::write(format!("{prefix}-{tag}.rgba"), &px).unwrap();
            }
            let m = measure(&st, &px);
            if std::env::var("SUBPAGE_TABLE").is_ok() {
                match m {
                    Some((gap, above, below)) => eprintln!("| {tag} | {gap:.1} | {above} | {below} |"),
                    None => eprintln!("| {tag} | none | | |"),
                }
            }
            rows.push((tag, m));
        }
    }
    // Every page that starts with a card has the same gap under the header's buttons (16 dp, the
    // header row's 5 spare and the page's 11), and the buttons' shadow is gone before the card.
    let card_first = |n: &str| !(n.starts_with("settings-appearance") || n.starts_with("settings-tracking") || ["downloads", "translations", "migrate-list", "update-errors"].iter().any(|p| n.starts_with(p)));
    for (tag, m) in rows.iter().filter(|(t, _)| card_first(t)) {
        let (gap, above, _) = m.unwrap_or_else(|| panic!("{tag}: no card found"));
        assert!((gap - 16.0).abs() < 0.6, "{tag}: the gap is {gap} dp");
        assert!(above <= 3, "{tag}: the shadow is still {above} levels strong where the card begins");
    }
}
