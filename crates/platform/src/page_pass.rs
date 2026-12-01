//! Multi-slot LRU GPU texture pass for full-resolution manga pages & webtoon strips.
//! Supports smooth 120Hz paged RTL/LTR, dual-page spreads, and continuous vertical webtoon strips
//! with pinch-to-zoom and automatic VRAM budgeting.

use std::collections::HashMap;

use glow::HasContext;
use manga_draw::Rect;
use manga_draw::tiles::tile_rows;

const MAX_CACHED_PAGES: usize = 16;
/// Graphics memory pages may use; long strips are big, so count bytes too.
const MAX_CACHED_BYTES: usize = 384 << 20;
/// Tallest piece of a page in one texture. Long webtoon strips are cut into
/// stacked pieces this tall (or the chip's limit, if lower) and drawn together.
const TILE_ROWS: u32 = 4096;

const PAGE_VS: &str = r#"#version 300 es
uniform vec4 u_rect;
uniform vec2 u_screen;
out mediump vec2 v_uv;
void main() {
    vec2 c = vec2(float(gl_VertexID & 1), float(gl_VertexID >> 1));
    v_uv = c;
    vec2 p = u_rect.xy + c * u_rect.zw;
    gl_Position = vec4(p.x / u_screen.x * 2.0 - 1.0, 1.0 - p.y / u_screen.y * 2.0, 0.0, 1.0);
}"#;

const PAGE_FS: &str = r#"#version 300 es
precision mediump float;
in mediump vec2 v_uv;
uniform sampler2D u_tex;
uniform float u_alpha;
out mediump vec4 o;
void main() {
    vec4 c = texture(u_tex, v_uv);
    float a = c.a * u_alpha;
    o = vec4(c.rgb * a, a);
}"#;

struct PageTex {
    /// Stacked pieces, top to bottom: texture, first row, rows.
    tiles: Vec<(glow::Texture, u32, u32)>,
    w: u32,
    h: u32,
    last_used: u64,
}

impl PageTex {
    fn bytes(&self) -> usize {
        self.w as usize * self.h as usize * 4
    }
}

pub struct PagePass {
    program: glow::Program,
    vao: glow::VertexArray,
    u_rect: Option<glow::UniformLocation>,
    u_screen: Option<glow::UniformLocation>,
    u_tex: Option<glow::UniformLocation>,
    u_alpha: Option<glow::UniformLocation>,
    pages: HashMap<String, PageTex>,
    tick: u64,
    tile_rows: u32,
}

impl PagePass {
    pub fn new(gl: &glow::Context) -> Self {
        unsafe {
            let program = compile_program(gl, PAGE_VS, PAGE_FS);
            let vao = gl.create_vertex_array().expect("page vao");
            let u_rect = gl.get_uniform_location(program, "u_rect");
            let u_screen = gl.get_uniform_location(program, "u_screen");
            let u_tex = gl.get_uniform_location(program, "u_tex");
            let u_alpha = gl.get_uniform_location(program, "u_alpha");
            let max_tex = gl.get_parameter_i32(glow::MAX_TEXTURE_SIZE).max(2048) as u32;
            Self {
                program,
                vao,
                u_rect,
                u_screen,
                u_tex,
                u_alpha,
                pages: HashMap::new(),
                tick: 0,
                tile_rows: TILE_ROWS.min(max_tex),
            }
        }
    }

    pub fn has(&self, key: &str) -> bool {
        self.pages.contains_key(key)
    }

    pub fn size(&self, key: &str) -> Option<(u32, u32)> {
        self.pages.get(key).map(|p| (p.w, p.h))
    }

    pub fn upload_rgba(&mut self, gl: &glow::Context, key: String, w: u32, h: u32, rgba: &[u8]) {
        if w == 0 || h == 0 || rgba.len() < (w * h * 4) as usize {
            return;
        }
        self.tick += 1;
        if let Some(old) = self.pages.remove(&key) {
            Self::delete(gl, old);
        }
        // Make room: at most MAX_CACHED_PAGES pages and MAX_CACHED_BYTES, oldest out first.
        let need = w as usize * h as usize * 4;
        while !self.pages.is_empty()
            && (self.pages.len() >= MAX_CACHED_PAGES
                || self.pages.values().map(PageTex::bytes).sum::<usize>() + need > MAX_CACHED_BYTES)
        {
            let Some(oldest) = self.pages.iter().min_by_key(|(_, p)| p.last_used).map(|(k, _)| k.clone()) else {
                break;
            };
            if let Some(evicted) = self.pages.remove(&oldest) {
                Self::delete(gl, evicted);
            }
        }

        let row_bytes = w as usize * 4;
        let tiles = tile_rows(h, self.tile_rows)
            .into_iter()
            .map(|(y0, rows)| unsafe {
                let tex = gl.create_texture().expect("page tex");
                gl.bind_texture(glow::TEXTURE_2D, Some(tex));
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR_MIPMAP_LINEAR as i32);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
                gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
                let from = y0 as usize * row_bytes;
                let to = from + rows as usize * row_bytes;
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    glow::RGBA8 as i32,
                    w as i32,
                    rows as i32,
                    0,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(Some(&rgba[from..to])),
                );
                gl.generate_mipmap(glow::TEXTURE_2D);
                gl.bind_texture(glow::TEXTURE_2D, None);
                (tex, y0, rows)
            })
            .collect();
        self.pages.insert(key, PageTex { tiles, w, h, last_used: self.tick });
    }

    fn delete(gl: &glow::Context, p: PageTex) {
        for (tex, _, _) in p.tiles {
            unsafe { gl.delete_texture(tex) };
        }
    }

    pub fn clear_all(&mut self, gl: &glow::Context) {
        for (_, p) in self.pages.drain() {
            Self::delete(gl, p);
        }
    }

    pub fn draw(&mut self, gl: &glow::Context, screen: (u32, u32), key: &str, dst: Rect, alpha: f32) -> bool {
        if dst.w <= 0.0 || dst.h <= 0.0 || alpha <= 0.0 {
            return false;
        }
        self.tick += 1;
        let Some(entry) = self.pages.get_mut(key) else {
            return false;
        };
        entry.last_used = self.tick;
        let page_h = entry.h.max(1) as f32;
        unsafe {
            gl.enable(glow::BLEND);
            gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
            gl.use_program(Some(self.program));
            gl.bind_vertex_array(Some(self.vao));
            gl.active_texture(glow::TEXTURE0);
            gl.uniform_1_i32(self.u_tex.as_ref(), 0);
            gl.uniform_2_f32(self.u_screen.as_ref(), screen.0 as f32, screen.1 as f32);
            gl.uniform_1_f32(self.u_alpha.as_ref(), alpha.clamp(0.0, 1.0));
            let sh = screen.1 as f32;
            for &(tex, y0, rows) in &entry.tiles {
                // Each piece in its own slice of the page's rectangle; skip ones off screen.
                let ty = dst.y + dst.h * (y0 as f32 / page_h);
                let th = dst.h * (rows as f32 / page_h);
                if ty + th < 0.0 || ty > sh {
                    continue;
                }
                gl.bind_texture(glow::TEXTURE_2D, Some(tex));
                gl.uniform_4_f32(self.u_rect.as_ref(), dst.x, ty, dst.w, th);
                gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
            }
            gl.bind_texture(glow::TEXTURE_2D, None);
            gl.bind_vertex_array(None);
            gl.use_program(None);
        }
        true
    }
}

unsafe fn compile_program(gl: &glow::Context, vs_src: &str, fs_src: &str) -> glow::Program {
    unsafe {
        let vs = gl.create_shader(glow::VERTEX_SHADER).expect("vs");
        gl.shader_source(vs, vs_src);
        gl.compile_shader(vs);
        assert!(gl.get_shader_compile_status(vs), "PagePass VS: {}", gl.get_shader_info_log(vs));

        let fs = gl.create_shader(glow::FRAGMENT_SHADER).expect("fs");
        gl.shader_source(fs, fs_src);
        gl.compile_shader(fs);
        assert!(gl.get_shader_compile_status(fs), "PagePass FS: {}", gl.get_shader_info_log(fs));

        let prog = gl.create_program().expect("prog");
        gl.attach_shader(prog, vs);
        gl.attach_shader(prog, fs);
        gl.link_program(prog);
        assert!(gl.get_program_link_status(prog), "PagePass link: {}", gl.get_program_info_log(prog));
        gl.delete_shader(vs);
        gl.delete_shader(fs);
        prog
    }
}

