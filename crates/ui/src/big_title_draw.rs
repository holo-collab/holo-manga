//! Big-screen mode: this part's drawing (filled in by its own task).
#![allow(dead_code, unused_variables)]

use manga_core::ui::AppState;
use manga_draw::batch::Batch;
use manga_platform::render::Renderer;

pub(crate) fn draw(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {}

/// The version list layer over the title page.
pub(crate) fn draw_versions(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {}
