//! The graphics calls the renderer and the page drawing need, on OpenGL ES 3 (the phone).
//! `gpu_wgpu.rs` has the same functions on wgpu (Vulkan, DirectX 12, Metal) for desktop.

use glow::HasContext;
use manga_draw::Rect;
use manga_draw::batch::Instance;

/// What the drawing code is handed to reach the graphics chip.
pub type Gl = glow::Context;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    Rgba8,
    /// One byte a pixel (letter shapes).
    R8,
}

impl Format {
    fn gl(self) -> (u32, u32) {
        match self {
            Format::Rgba8 => (glow::RGBA8, glow::RGBA),
            Format::R8 => (glow::R8, glow::RED),
        }
    }
}

pub struct Texture(glow::Texture);

/// An empty texture, smoothed when scaled, edges clamped.
pub fn texture(gl: &Gl, format: Format, (w, h): (u32, u32)) -> Texture {
    let (internal, fmt) = format.gl();
    unsafe {
        let tex = gl.create_texture().expect("atlas texture");
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        for (k, v) in [
            (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
            (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
            (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
            (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
        ] {
            gl.tex_parameter_i32(glow::TEXTURE_2D, k, v as i32);
        }
        gl.tex_image_2d(
            glow::TEXTURE_2D, 0, internal as i32, w as i32, h as i32, 0, fmt,
            glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None),
        );
        Texture(tex)
    }
}

/// Copies tightly packed pixels into a rectangle of the texture.
#[allow(clippy::too_many_arguments)]
pub fn write(gl: &Gl, t: &Texture, format: Format, x: u32, y: u32, w: u32, h: u32, pixels: &[u8]) {
    unsafe {
        gl.bind_texture(glow::TEXTURE_2D, Some(t.0));
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
        gl.tex_sub_image_2d(
            glow::TEXTURE_2D, 0, x as i32, y as i32, w as i32, h as i32, format.gl().1,
            glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(Some(pixels)),
        );
    }
}

/// Makes the texture `new_h` tall, keeping its top `old_h` rows. When the copy cannot be made (the
/// framebuffer that reads the old texture is not complete, or the chip reports an error) the old
/// texture is left as it was and the reason comes back.
pub fn grow(gl: &Gl, t: &mut Texture, format: Format, w: u32, old_h: u32, new_h: u32) -> Result<(), String> {
    unsafe {
        while gl.get_error() != glow::NO_ERROR {}
        let old = t.0;
        let new = texture(gl, format, (w, new_h)).0;
        // Copy the old pixels across through a framebuffer that reads the old texture.
        let fbo = gl.create_framebuffer().expect("framebuffer");
        gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(fbo));
        gl.framebuffer_texture_2d(glow::READ_FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(old), 0);
        let status = gl.check_framebuffer_status(glow::READ_FRAMEBUFFER);
        let mut failed = if status != glow::FRAMEBUFFER_COMPLETE { Some(format!("framebuffer status {status:#x}")) } else { None };
        if failed.is_none() {
            gl.bind_texture(glow::TEXTURE_2D, Some(new));
            gl.copy_tex_sub_image_2d(glow::TEXTURE_2D, 0, 0, 0, 0, 0, w as i32, old_h as i32);
            let e = gl.get_error();
            if e != glow::NO_ERROR {
                failed = Some(format!("GL error {e:#x}"));
            }
        }
        gl.bind_framebuffer(glow::READ_FRAMEBUFFER, None);
        gl.delete_framebuffer(fbo);
        if let Some(why) = failed {
            gl.delete_texture(new);
            while gl.get_error() != glow::NO_ERROR {}
            return Err(why);
        }
        gl.delete_texture(old);
        t.0 = new;
        Ok(())
    }
}

/// The phone's fragment shader: the drawing code with the glass table written in.
fn fs_source() -> String {
    FS.replacen("precision highp float;\n", &format!("precision highp float;\n{}", manga_draw::glass::consts_glsl()), 1)
}

#[cfg(test)]
mod glass_source_tests {
    #[test]
    fn the_phones_shader_takes_its_glass_numbers_from_the_shared_table() {
        let src = super::fs_source();
        assert!(src.contains(&manga_draw::glass::consts_glsl()));
        // No glass number is written into the shader by hand: it reads each constant by name.
        for (name, _) in manga_draw::glass::TABLE {
            assert!(src.matches(name).count() >= 2, "{name} is declared but never used");
        }
    }
}

/// The most strips one capture blurs.
pub const MAX_REGIONS: usize = 4;

const VS: &str = r#"#version 300 es
layout(location = 0) in vec4 a_rect;
layout(location = 1) in vec4 a_color;
layout(location = 2) in vec4 a_uv;
layout(location = 3) in vec4 a_params;
layout(location = 4) in vec4 a_extra;
uniform vec2 u_screen;
out vec2 v_local;
out vec2 v_uv;
flat out vec4 v_color;
flat out vec4 v_params;
flat out vec4 v_extra;
flat out vec2 v_size;
flat out vec4 v_live;
void main() {
    vec2 c = vec2(float(gl_VertexID & 1), float(gl_VertexID >> 1));
    vec2 p = a_rect.xy + c * a_rect.zw;
    v_local = c * a_rect.zw;
    v_uv = mix(a_uv.xy, a_uv.zw, c);
    v_color = a_color;
    v_params = a_params;
    v_extra = a_extra;
    v_live = a_uv;
    v_size = a_rect.zw;
    gl_Position = vec4(p.x / u_screen.x * 2.0 - 1.0, 1.0 - p.y / u_screen.y * 2.0, 0.0, 1.0);
}"#;

const FS: &str = r#"#version 300 es
precision highp float;
in vec2 v_local;
in vec2 v_uv;
flat in vec4 v_color;
flat in vec4 v_params;
flat in vec4 v_extra;
flat in vec2 v_size;
flat in vec4 v_live;
uniform sampler2D u_icons;
uniform sampler2D u_glyphs;
uniform sampler2D u_backdrop;
uniform sampler2D u_grab;
uniform vec2 u_screen;
out vec4 o;

// Signed distance to a rounded rectangle centred on 0 (negative inside), in px.
float sd_round_rect(vec2 p, vec2 half_size, float r) {
    r = min(r, min(half_size.x, half_size.y));
    vec2 q = abs(p) - half_size + r;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
}

// The same with its own radius on the top corners and on the bottom ones (y runs down).
float sd_round_rect_tb(vec2 p, vec2 half_size, float top, float bottom) {
    float r = min(p.y > 0.0 ? bottom : top, min(half_size.x, half_size.y));
    vec2 q = abs(p) - half_size + r;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
}

vec3 sat(vec3 c, float s) {
    float l = dot(c, vec3(0.299, 0.587, 0.114));
    return mix(vec3(l), c, s);
}

// Real glass. v_params.x radius, v_color the tint (alpha its strength), v_uv's flat pair is not
// used: the live values ride in the instance's uv (thickness, materialise, press, dark) which the
// vertex stage interpolates to the same value across the quad. Its numbers are the table in
// manga_draw::glass; the mockup's shader is the reference.
vec4 glass(vec2 p, vec2 half_size) {
    float dens = max(v_extra.w, 0.01);
    float thick = v_live.x;
    float mat_ = v_live.y;
    // A tab mark (v_params.z of 2) is ONE shape from the flat capsule to the lens: its live
    // materialise is how much lens it is (0 the capsule, 1 the lens), its press slot carries how
    // strongly it is drawn at all, and the capsule's own look is in v_extra.xy (see below).
    bool mark = v_params.z > 1.5;
    float press = mark ? G_MARK_PRESS * mat_ : v_live.z;
    bool dark = v_live.w > 0.5;
    float rad = min(v_params.x, min(half_size.x, half_size.y));
    float d = sd_round_rect(p, half_size, rad);
    // The capsule's edge is a plain shape's (one pixel), the glass's a little wider.
    float inside = mark ? clamp(0.5 - d, 0.0, 1.0) : 1.0 - smoothstep(-0.75, 0.75, d);
    if (inside < 0.003) return vec4(0.0);
    vec2 n = normalize(vec2(
        sd_round_rect(p + vec2(1.0, 0.0), half_size, rad) - sd_round_rect(p - vec2(1.0, 0.0), half_size, rad),
        sd_round_rect(p + vec2(0.0, 1.0), half_size, rad) - sd_round_rect(p - vec2(0.0, 1.0), half_size, rad)) + vec2(0.00001));
    float h_dp = v_size.y / dens;
    float big = clamp(h_dp / G_BIG_H, 0.0, 1.0);
    // Large glass (not a lens) is near-opaque: see G_BIG_FROM in the shared table.
    float bigx = smoothstep(G_BIG_FROM, G_BIG_FULL, h_dp) * ((v_params.z > 0.5) ? 0.0 : 1.0);
    // The light theme's bars (the tab bar) frost wider too: the pale gaps between covers are near white, and through a
    // narrow blur they would stand out as bright bands against the coloured covers.
    float fx = max(bigx, G_LIGHT_FROST * smoothstep(G_LIGHT_FROST_FROM, G_LIGHT_FROST_FULL, h_dp) * ((v_params.z > 0.5) ? 0.0 : 1.0) * (dark ? 0.0 : 1.0));
    float bevel = clamp(G_BEVEL_FRAC * min(v_size.x, v_size.y) / dens, G_BEVEL_MIN, G_BEVEL_MAX) * thick * dens;
    float t = clamp(-d / bevel, 0.0, 1.0);
    float hh = sqrt(2.0 * t - t * t);
    float bend = (1.0 - hh) * (1.0 - hh);
    bool flat_ = v_extra.z > 0.5;
    vec3 g = v_color.rgb;
    float a_out = v_color.a;
    if (!flat_) {
        // The pictures are stored from the bottom row up: work top down, then flip.
        vec2 top = vec2(gl_FragCoord.x, u_screen.y - gl_FragCoord.y) - n * bend * G_BEND * thick * mat_ * dens;
        vec2 at = vec2(top.x, u_screen.y - top.y) / u_screen;
        vec3 sharp = texture(u_grab, at).rgb;
        vec3 soft = texture(u_backdrop, at).rgb;
        if (fx > 0.003) {
            // Large glass: the blurred page averaged again over a wide disc (inside the glass).
            vec3 wide = soft;
            float reach = G_BIG_FROST * dens;
            for (int k = 0; k < 16; k++) {
                float fk = float(k) + 0.5;
                float an = fk * 2.39996;
                vec2 q = clamp(p + vec2(cos(an), sin(an)) * reach * sqrt(fk / 16.0), -half_size, half_size) - p;
                wide += texture(u_backdrop, vec2(top.x + q.x, u_screen.y - (top.y + q.y)) / u_screen).rgb;
            }
            soft = mix(soft, wide / 17.0, fx);
        }
        // A lens (v_params.z) keeps what is under it readable: its own, smaller share of blur (v_params.y).
        g = mix(sharp, soft, mix((G_BLUR_MIX - G_BLUR_RIM * bend) * ((v_params.z > 0.5) ? v_params.y : 1.0), 1.0, fx));
        vec3 page_c = g;
        g = sat(g, G_SAT);
        float tint_k = mix(min(v_color.a * (1.0 + G_TINT_BIG * big), G_TINT_CAP), G_BIG_TINT, max(bigx, G_LIGHT_TINT_SHARE * fx)) * (1.0 - G_TINT_RIM * bend);
        if (mark) {
            // A tab mark is its resting capsule (the page under it, tinted by the capsule's own
            // colour at its own strength) where it is not a lens, and the lens as it becomes one:
            // the tint, the bend and the light edge all come in with its lens amount.
            vec3 rest_c = mix(page_c, v_color.rgb * (1.0 - v_extra.x), v_extra.y);
            g = mix(rest_c, mix(g, v_color.rgb, tint_k), mat_);
        } else {
            g = mix(g, v_color.rgb, tint_k * mat_);
        }
        a_out = 1.0;
    }
    // Glass at rest is flat inside, as in Apple's kit: its edge light reaches only G_RIM_REACH
    // in and is faint. A lens (lifted under a finger) keeps the wide light of its bevel.
    float rest = pow(1.0 - clamp(-d / (G_RIM_REACH * dens), 0.0, 1.0), G_RIM_POW) * G_RIM_REST;
    float rim = (v_params.z > 0.5) ? pow(1.0 - t, G_RIM_POW) : rest;
    float lit = dot(n, normalize(vec2(G_LIGHT_X, G_LIGHT_Y)));
    float theme = dark ? 1.0 : G_RIM_LIGHT_THEME;
    float light = rim * (G_RIM_BASE + (G_RIM_NEAR + G_RIM_TOWARD * max(lit, 0.0) + G_RIM_AWAY * max(-lit, 0.0)) * G_K) * theme * mat_;
    if (!dark) {
        light -= G_DARK_EDGE * pow(1.0 - t, G_DARK_EDGE_POW) * max(-lit, 0.0) * mat_;
    }
    vec2 touch = mark ? half_size : v_extra.xy;
    float glow = exp(-length(p + half_size - touch) / ((G_PRESS_REACH + G_PRESS_REACH_THICK * thick) * dens));
    light += press * (G_PRESS_BASE + G_PRESS_GLOW * glow * G_K);
    if (mark) {
        // The capsule at rest: the tint, darkened by v_extra.x toward black, at v_extra.y of its
        // strength. The lens: what is above. One continuous change between them, drawn at v_live.z.
        float lens = clamp(mat_, 0.0, 1.0);
        vec4 lens_pm = vec4(clamp(g + vec3(light), 0.0, 1.0), 1.0);
        vec4 rest_pm = vec4(v_color.rgb * (1.0 - v_extra.x) * v_extra.y, v_extra.y);
        return mix(rest_pm, lens_pm, lens) * (inside * v_live.z);
    }
    if (flat_) {
        // Premultiplied: the colour at its strength, the light added on top of it.
        float add = max(light, 0.0);
        return vec4(clamp(g * a_out + vec3(add), 0.0, 1.0), clamp(a_out + add, 0.0, 1.0)) * inside;
    }
    return vec4(clamp(g + vec3(light), 0.0, 1.0) * inside, inside);
}

void main() {
    vec2 half_size = v_size * 0.5;
    vec2 p = v_local - half_size;
    float kind = v_params.w;
    if (kind > 3.5) {                                   // real glass
        // A pane that is still forming holds back v_params.y of its body; a lens (v_params.z) never does.
        float body = (v_params.z > 0.5) ? 1.0 : 1.0 - clamp(v_params.y, 0.0, 1.0);
        o = glass(p, half_size) * body;
        return;
    }
    if (kind > 2.5) {                                   // frosted glass
        float m = clamp(0.5 - sd_round_rect(p, half_size, v_params.x), 0.0, 1.0);
        float wash = v_color.a;
        vec3 page = v_color.rgb / max(v_color.a, 0.0001);
        bool modern = v_extra.y > 0.0 && v_color.a > 0.01;
        // A fading frost (v_extra.y is where it starts to fade). Modern's header fade is the
        // mockup's: full strength to there, easing to nothing at the bottom edge, and at full
        // strength G_FADE_STRENGTH of the page becomes the blurred page mixed toward the page
        // colour, so covers stay visible but soft.
        if (v_extra.y > 0.0) {
            float t = v_local.y / v_size.y;
            if (v_color.a > 0.01) {
                m *= G_FADE_STRENGTH * v_color.a * (1.0 - smoothstep(v_extra.y, 1.0, t));
            } else {
                m *= clamp((1.0 - t) / (1.0 - v_extra.y), 0.0, 1.0);
            }
        }
        // The blurred copy covers the screen at a quarter of its size, rows from the bottom.
        vec4 back = texture(u_backdrop, gl_FragCoord.xy * 0.25 / vec2(textureSize(u_backdrop, 0)));
        if (modern) {
            o = vec4(mix(back.rgb, page, G_FADE_PAGE_MIX), 1.0) * m;
            return;
        }
        o = vec4(page * wash + back.rgb * (1.0 - wash), 1.0) * m;
        return;
    }
    if (kind > 1.5) {                                   // glyph
        o = v_color * texture(u_glyphs, v_uv / vec2(textureSize(u_glyphs, 0))).r;
        return;
    }
    if (kind > 0.5) {                                   // image
        vec4 c = texture(u_icons, v_uv) * v_color.a;
        if (v_extra.x > 0.0) {
            c *= clamp(0.5 - sd_round_rect(p, half_size, v_extra.x), 0.0, 1.0);
        }
        o = c;
        return;
    }
    float d = sd_round_rect(p, half_size, v_params.x);  // shape
    if (v_extra.w > 0.5) {                              // own radii: top in params.x, bottom in extra.z
        d = sd_round_rect_tb(p, half_size, v_params.x, v_extra.z);
    }
    float soft = v_params.z;
    float a = soft > 0.0 ? 1.0 - smoothstep(-soft, 0.0, d) : clamp(0.5 - d, 0.0, 1.0);
    if (v_params.y > 0.0) {
        a *= clamp(0.5 + d + v_params.y, 0.0, 1.0);
    }
    o = v_color * a;
}"#;

const BLUR_VS: &str = r#"#version 300 es
void main() {
    vec2 c = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
    gl_Position = vec4(c * 2.0 - 1.0, 0.0, 1.0);
}"#;

/// One direction of the frosted glass blur: nine smooth taps, never reaching past the region.
const BLUR_FS: &str = r#"#version 300 es
precision highp float;
uniform sampler2D u_src;
uniform vec2 u_step;     // texels between taps, along one axis
uniform vec4 u_region;   // x0, y0, x1, y1 in texels
uniform vec2 u_target;   // size of the picture drawn to, in texels
out vec4 o;
void main() {
    // Texels of the picture drawn to. The one read from may be twice as fine: each tap then
    // averages the four of its own that it covers.
    vec2 texel = 1.0 / u_target;
    vec2 lo = u_region.xy * texel + 0.5 * texel;
    vec2 hi = max(lo, u_region.zw * texel - 0.5 * texel);
    vec2 uv = gl_FragCoord.xy * texel;
    float w[5] = float[5](0.2042, 0.1802, 0.1238, 0.0663, 0.0276);
    vec4 sum = texture(u_src, clamp(uv, lo, hi)) * w[0];
    for (int k = 1; k < 5; k++) {
        vec2 off = u_step * texel * float(k);
        sum += (texture(u_src, clamp(uv + off, lo, hi)) + texture(u_src, clamp(uv - off, lo, hi))) * w[k];
    }
    o = sum;
}"#;

/// A quarter-size picture the frosted glass is made in, drawn to through its own framebuffer.
struct Target {
    tex: glow::Texture,
    fbo: glow::Framebuffer,
}

/// The pictures the frosted glass is made in: a half-size copy of the strips behind the glass,
/// then a half-blurred and the blurred quarter-size one. Made once, replaced only when the screen changes size.
struct Frost {
    /// The quarter-size pictures' size; the copy is twice that.
    size: (i32, i32),
    grab: Target,
    tmp: Target,
    out: Target,
}

/// Every shape, icon and letter in one instanced draw.
pub struct UiPass {
    program: glow::Program,
    vao: glow::VertexArray,
    vbo: glow::Buffer,
    u_screen: Option<glow::UniformLocation>,
    blur: glow::Program,
    u_src: Option<glow::UniformLocation>,
    u_step: Option<glow::UniformLocation>,
    u_region: Option<glow::UniformLocation>,
    u_target: Option<glow::UniformLocation>,
    blur_vao: glow::VertexArray,
    frost: Option<Frost>,
}

impl UiPass {
    pub fn new(gl: &Gl) -> UiPass {
        unsafe {
            let program = gl.create_program().expect("program");
            let fs = fs_source();
            for (kind, src) in [(glow::VERTEX_SHADER, VS), (glow::FRAGMENT_SHADER, fs.as_str())] {
                let sh = gl.create_shader(kind).expect("shader");
                gl.shader_source(sh, src);
                gl.compile_shader(sh);
                if !gl.get_shader_compile_status(sh) {
                    log::error!("shader: {}", gl.get_shader_info_log(sh));
                }
                gl.attach_shader(program, sh);
            }
            gl.link_program(program);
            if !gl.get_program_link_status(program) {
                log::error!("link: {}", gl.get_program_info_log(program));
            }
            gl.use_program(Some(program));
            gl.uniform_1_i32(gl.get_uniform_location(program, "u_icons").as_ref(), 0);
            gl.uniform_1_i32(gl.get_uniform_location(program, "u_glyphs").as_ref(), 1);
            gl.uniform_1_i32(gl.get_uniform_location(program, "u_backdrop").as_ref(), 2);
            gl.uniform_1_i32(gl.get_uniform_location(program, "u_grab").as_ref(), 3);

            let vao = gl.create_vertex_array().expect("vao");
            let vbo = gl.create_buffer().expect("vbo");
            gl.bind_vertex_array(Some(vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
            let stride = std::mem::size_of::<Instance>() as i32;
            for loc in 0..5u32 {
                gl.enable_vertex_attrib_array(loc);
                gl.vertex_attrib_pointer_f32(loc, 4, glow::FLOAT, false, stride, (loc * 16) as i32);
                gl.vertex_attrib_divisor(loc, 1);
            }
            let blur = compile_program(gl, BLUR_VS, BLUR_FS);
            UiPass {
                u_screen: gl.get_uniform_location(program, "u_screen"),
                u_src: gl.get_uniform_location(blur, "u_src"),
                u_step: gl.get_uniform_location(blur, "u_step"),
                u_region: gl.get_uniform_location(blur, "u_region"),
                u_target: gl.get_uniform_location(blur, "u_target"),
                blur_vao: gl.create_vertex_array().expect("blur vao"),
                blur,
                frost: None,
                program,
                vao,
                vbo,
            }
        }
    }

    fn target(gl: &Gl, (w, h): (i32, i32)) -> Target {
        unsafe {
            let tex = texture(gl, Format::Rgba8, (w as u32, h as u32)).0;
            let fbo = gl.create_framebuffer().expect("frost framebuffer");
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(tex), 0);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            Target { tex, fbo }
        }
    }

    /// Frosted glass: keeps a quarter-size blurred copy of what is on the screen so far, only
    /// in the strips `regions` (screen pixels, top row first) cover, for `Batch::frost`
    /// shapes drawn after this to show. `blur_px` is how far the blur reaches. The pictures
    /// are made once and made again only when the screen size changes.
    pub fn capture_backdrop(&mut self, gl: &Gl, screen: (i32, i32), regions: &[Rect], blur_px: f32) {
        let (sw, sh) = (screen.0.max(1), screen.1.max(1));
        let size = ((sw + 3) / 4, (sh + 3) / 4);
        if self.frost.as_ref().is_none_or(|f| f.size != size) {
            if let Some(old) = self.frost.take() {
                unsafe {
                    for t in [old.grab, old.tmp, old.out] {
                        gl.delete_framebuffer(t.fbo);
                        gl.delete_texture(t.tex);
                    }
                }
            }
            self.frost = Some(Frost { size, grab: Self::target(gl, (size.0 * 2, size.1 * 2)), tmp: Self::target(gl, size), out: Self::target(gl, size) });
        }
        let Some(f) = self.frost.as_ref() else { return };
        // Two passes of nine taps: a tap every `step` texels of the quarter-size copy.
        let step = (blur_px * 0.032).max(0.25);
        let pad = blur_px * 1.4;
        // In quarter-size texels, rows from the bottom (how the picture is stored); two
        // strips at most.
        let mut texels = [[0i32; 4]; MAX_REGIONS];
        let mut n = 0;
        for r in regions.iter().take(MAX_REGIONS) {
            let (x0, x1) = ((r.x - pad).max(0.0), (r.x + r.w + pad).min(sw as f32));
            let (y0, y1) = ((sh as f32 - (r.y + r.h) - pad).max(0.0), (sh as f32 - r.y + pad).min(sh as f32));
            let q = [(x0 / 4.0).floor() as i32, (y0 / 4.0).floor() as i32, ((x1 / 4.0).ceil() as i32).min(size.0), ((y1 / 4.0).ceil() as i32).min(size.1)];
            if q[2] > q[0] && q[3] > q[1] {
                texels[n] = q;
                n += 1;
            }
        }
        let texels = &texels[..n];
        unsafe {
            gl.disable(glow::BLEND);
            gl.disable(glow::SCISSOR_TEST);
            // The strips of the screen, shrunk to a quarter.
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, None);
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(f.grab.fbo));
            // Shrunk to half here (each new pixel averages four); the blur's taps average four more.
            for q in texels {
                gl.blit_framebuffer(q[0] * 4, q[1] * 4, q[2] * 4, q[3] * 4, q[0] * 2, q[1] * 2, q[2] * 2, q[3] * 2, glow::COLOR_BUFFER_BIT, glow::LINEAR);
            }
            // Blur across, then down, inside the same strips.
            gl.use_program(Some(self.blur));
            gl.bind_vertex_array(Some(self.blur_vao));
            gl.uniform_1_i32(self.u_src.as_ref(), 0);
            gl.uniform_2_f32(self.u_target.as_ref(), size.0 as f32, size.1 as f32);
            gl.active_texture(glow::TEXTURE0);
            gl.enable(glow::SCISSOR_TEST);
            gl.viewport(0, 0, size.0, size.1);
            for (from, to, dx, dy) in [(&f.grab, &f.tmp, step, 0.0), (&f.tmp, &f.out, 0.0, step)] {
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(to.fbo));
                gl.bind_texture(glow::TEXTURE_2D, Some(from.tex));
                gl.uniform_2_f32(self.u_step.as_ref(), dx, dy);
                for q in texels {
                    gl.scissor(q[0], q[1], q[2] - q[0], q[3] - q[1]);
                    gl.uniform_4_f32(self.u_region.as_ref(), q[0] as f32, q[1] as f32, q[2] as f32, q[3] as f32);
                    gl.draw_arrays(glow::TRIANGLES, 0, 3);
                }
            }
            gl.disable(glow::SCISSOR_TEST);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        }
    }

    /// `clear: false` draws over what's already there.
    pub fn draw(&mut self, gl: &Gl, icons: &Texture, glyphs: &Texture, items: &[Instance], screen: (i32, i32), clear: bool) {
        unsafe {
            gl.viewport(0, 0, screen.0, screen.1);
            if clear {
                gl.clear_color(0.0, 0.0, 0.0, 0.0);
                gl.clear(glow::COLOR_BUFFER_BIT);
            }
            if items.is_empty() {
                return;
            }
            gl.use_program(Some(self.program));
            gl.uniform_2_f32(self.u_screen.as_ref(), screen.0 as f32, screen.1 as f32);
            gl.bind_vertex_array(Some(self.vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.vbo));
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytemuck::cast_slice(items), glow::STREAM_DRAW);
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(icons.0));
            gl.active_texture(glow::TEXTURE1);
            gl.bind_texture(glow::TEXTURE_2D, Some(glyphs.0));
            if let Some(f) = self.frost.as_ref() {
                gl.active_texture(glow::TEXTURE2);
                gl.bind_texture(glow::TEXTURE_2D, Some(f.out.tex));
                gl.active_texture(glow::TEXTURE3);
                gl.bind_texture(glow::TEXTURE_2D, Some(f.grab.tex));
            }
            gl.enable(glow::BLEND);
            gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
            gl.draw_arrays_instanced(glow::TRIANGLE_STRIP, 0, 4, items.len() as i32);
        }
    }
}

/// Fills the whole screen with black.
pub fn clear(gl: &Gl, screen: (i32, i32)) {
    unsafe {
        gl.viewport(0, 0, screen.0, screen.1);
        gl.clear_color(0.0, 0.0, 0.0, 1.0);
        gl.clear(glow::COLOR_BUFFER_BIT);
    }
}

/// The largest texture side the chip takes (at least 2048).
pub fn max_texture_size(gl: &Gl) -> u32 {
    unsafe { gl.get_parameter_i32(glow::MAX_TEXTURE_SIZE).max(2048) as u32 }
}

/// One stacked piece of a manga page, with smaller copies for drawing it shrunk.
pub struct PageTile(glow::Texture);

/// Uploads `rows` rows of tightly packed RGBA, `w` wide.
pub fn page_tile(gl: &Gl, w: u32, rows: u32, rgba: &[u8]) -> PageTile {
    unsafe {
        let tex = gl.create_texture().expect("page tex");
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR_MIPMAP_LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
        gl.tex_image_2d(
            glow::TEXTURE_2D, 0, glow::RGBA8 as i32, w as i32, rows as i32, 0, glow::RGBA,
            glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(Some(rgba)),
        );
        gl.generate_mipmap(glow::TEXTURE_2D);
        gl.bind_texture(glow::TEXTURE_2D, None);
        PageTile(tex)
    }
}

/// A `w` x `h` picture for video frames: no smaller copies, written by `write_frame`.
pub fn frame_tile(gl: &Gl, w: u32, h: u32) -> PageTile {
    unsafe {
        let tex = gl.create_texture().expect("frame tex");
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
        gl.tex_storage_2d(glow::TEXTURE_2D, 1, glow::RGBA8, w as i32, h as i32);
        gl.bind_texture(glow::TEXTURE_2D, None);
        PageTile(tex)
    }
}

/// Replaces a frame tile's picture with tightly packed RGBA of its size.
pub fn write_frame(gl: &Gl, t: &PageTile, w: u32, h: u32, rgba: &[u8]) {
    unsafe {
        gl.bind_texture(glow::TEXTURE_2D, Some(t.0));
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
        gl.tex_sub_image_2d(glow::TEXTURE_2D, 0, 0, 0, w as i32, h as i32, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(Some(rgba)));
        gl.bind_texture(glow::TEXTURE_2D, None);
    }
}

pub fn delete_tile(gl: &Gl, t: PageTile) {
    unsafe { gl.delete_texture(t.0) };
}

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

/// Draws page pieces into rectangles.
pub struct PageDraw {
    program: glow::Program,
    vao: glow::VertexArray,
    u_rect: Option<glow::UniformLocation>,
    u_screen: Option<glow::UniformLocation>,
    u_tex: Option<glow::UniformLocation>,
    u_alpha: Option<glow::UniformLocation>,
}

impl PageDraw {
    pub fn new(gl: &Gl) -> PageDraw {
        unsafe {
            let program = compile_program(gl, PAGE_VS, PAGE_FS);
            let vao = gl.create_vertex_array().expect("page vao");
            PageDraw {
                u_rect: gl.get_uniform_location(program, "u_rect"),
                u_screen: gl.get_uniform_location(program, "u_screen"),
                u_tex: gl.get_uniform_location(program, "u_tex"),
                u_alpha: gl.get_uniform_location(program, "u_alpha"),
                program,
                vao,
            }
        }
    }

    pub fn draw(&mut self, gl: &Gl, screen: (u32, u32), tiles: &[(&PageTile, Rect)], alpha: f32) {
        unsafe {
            gl.enable(glow::BLEND);
            gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
            gl.use_program(Some(self.program));
            gl.bind_vertex_array(Some(self.vao));
            gl.active_texture(glow::TEXTURE0);
            gl.uniform_1_i32(self.u_tex.as_ref(), 0);
            gl.uniform_2_f32(self.u_screen.as_ref(), screen.0 as f32, screen.1 as f32);
            gl.uniform_1_f32(self.u_alpha.as_ref(), alpha.clamp(0.0, 1.0));
            for (tile, r) in tiles {
                gl.bind_texture(glow::TEXTURE_2D, Some(tile.0));
                gl.uniform_4_f32(self.u_rect.as_ref(), r.x, r.y, r.w, r.h);
                gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
            }
            gl.bind_texture(glow::TEXTURE_2D, None);
            gl.bind_vertex_array(None);
            gl.use_program(None);
        }
    }
}

unsafe fn compile_program(gl: &Gl, vs_src: &str, fs_src: &str) -> glow::Program {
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
