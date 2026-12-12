//! The site failure page drawn by the real screen code in both looks on a 360 dp phone and a
//! computer window: an empty answer, no connection, an extension that cannot load, a long site
//! name, the three dots' menu and the technical details. `ERR_SHOTS=/path/prefix` saves each as
//! `prefix-<name>.rgba`. The headline and the reason never run out of their room (nothing is
//! cut with an ellipsis) and there is one text button.

use manga_core::model::{Look, SourceInfo};
use manga_core::ui::modal_samples::{modal_sample, SampleSetup};
use manga_core::ui::{AppState, ErrButton, ModalKind};
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::jump_screen_tests::rest;

const SIZES: [(&str, f32, f32, f32, bool); 2] = [("phone360", 720.0, 1560.0, 2.0, false), ("desktop", 1280.0, 733.0, 1.0, true)];
const LOOKS: [(&str, Look); 2] = [("modern", Look::Modern), ("classic", Look::Classic)];

fn failed(s: SampleSetup, name: &str, raw: Option<&str>) -> AppState {
    let (db, mut st) = modal_sample(ModalKind::ExtMenu, s);
    st.close_modals_for_sample();
    st.open_source(SourceInfo { id: 9, name: name.into(), pkg_name: "p.dex".into(), lang: "de".into(), base_url: "https://mangadex.org".into(), supports_latest: true, ..Default::default() });
    st.on_source_feed_loaded(9, 1, Vec::new(), false, raw.map(String::from), &db);
    st
}

fn save(name: &str, px: &[u8]) {
    if let Ok(prefix) = std::env::var("ERR_SHOTS") {
        std::fs::write(format!("{prefix}-{name}.rgba"), px).unwrap();
    }
}

#[test]
fn the_failure_page_fits_its_room_in_both_looks() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    let cases: [(&str, &str, Option<&str>); 5] = [
        ("empty", "MangaDex", None),
        ("offline", "MangaDex", Some("Failed to connect to api.mangadex.org/139.255.196.196:443")),
        ("noload", "MangaDex", Some("java.lang.NoClassDefFoundError: kotlinx/serialization/json/okio/DecodeOkio")),
        ("blocked", "Kun Manga Online", Some("HTTP 403")),
        ("rate", "Hentai Sites Collection Extra Long", Some("HTTP 429")),
    ];
    for size in SIZES {
        for (tag, look) in LOOKS {
            let s = SampleSetup { look, frosted: true, width: size.1, height: size.2, density: size.3, desktop: size.4 };
            for (case, site, raw) in cases {
                let mut st = failed(s, site, raw);
                let d = st.density;
                let pal_em = 17.0 * d;
                let (head, why) = st.browse_error_words().unwrap();
                let e = st.browse_error_layout().unwrap();
                for (text, what) in [(&head, "headline"), (&why, "reason")] {
                    let w = r.measure(text, pal_em, 10000.0, manga_platform::fonts::Weight::Regular);
                    assert!(w <= e.title.w, "{} {tag} {case}: the {what} \"{text}\" is {w} wide in {}", size.0, e.title.w);
                }
                let buttons = st.browse_error_buttons();
                assert_eq!(buttons.len(), if raw.is_none() { 3 } else { 2 });
                assert_eq!(buttons.iter().any(|(_, k)| *k == ErrButton::AllSources), raw.is_none());
                let (px, _) = rest(&gl, &mut r, &mut pages, &mut st, false);
                save(&format!("{}-{tag}-{case}", size.0), &px);
                if case == "noload" || case == "empty" {
                    // The three dots' menu.
                    let b = buttons.iter().find(|(_, k)| *k == ErrButton::More).unwrap().0;
                    let (db, _) = (manga_core::db::MangaDb::open_in_memory().unwrap(), ());
                    st.on_touch(0, b.x + 5.0, b.y + 5.0, 1000, &db);
                    st.on_touch(2, b.x + 5.0, b.y + 5.0, 1040, &db);
                    assert!(st.cover_menu.is_some());
                    let (px, _) = rest(&gl, &mut r, &mut pages, &mut st, false);
                    save(&format!("{}-{tag}-{case}-menu", size.0), &px);
                    let line = st.cover_menu.clone().unwrap().layout.items.last().unwrap().0;
                    st.on_touch(0, line.x + 5.0, line.y + 5.0, 2000, &db);
                    st.on_touch(2, line.x + 5.0, line.y + 5.0, 2040, &db);
                    assert!(st.browse_error_details_open);
                    let (px, _) = rest(&gl, &mut r, &mut pages, &mut st, false);
                    save(&format!("{}-{tag}-{case}-details", size.0), &px);
                }
            }
        }
    }
}
