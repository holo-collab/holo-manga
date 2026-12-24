//! The HDR window. The app draws as it always does, into a picture of its own (the canvas)
//! with a see-through hole where the video goes; `present` then copies that picture into
//! the window's HDR10 picture, the app's colours at the screen's normal white and the HDR
//! video showing through the hole.

use super::Gl;
use manga_draw::Rect;

/// HDR10 words as the player hands them over: 10-bit red, green, blue (BT.2020 colours,
/// PQ brightness) from the lowest bits up, then 2 bits of alpha.
const HDR10: wgpu::TextureFormat = wgpu::TextureFormat::Rgb10a2Unorm;

/// One HDR video frame on the card.
pub struct HdrFrame {
    tex: wgpu::Texture,
    view: wgpu::TextureView,
    pub w: u32,
    pub h: u32,
}

impl HdrFrame {
    pub fn new(gl: &Gl, w: u32, h: u32) -> HdrFrame {
        let g = gl.as_wgpu().expect("HdrFrame requires wgpu backend");
        let tex = g.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("hdr video"),
            size: wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR10,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = tex.create_view(&Default::default());
        HdrFrame { tex, view, w, h }
    }

    /// Puts a new frame in: four bytes a pixel, top row first.
    pub fn write(&self, gl: &Gl, words: &[u8]) {
        if words.len() < (self.w * self.h * 4) as usize {
            return;
        }
        let g = gl.as_wgpu().expect("HdrFrame requires wgpu backend");
        g.queue.write_texture(
            self.tex.as_image_copy(),
            &words[..(self.w * self.h * 4) as usize],
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(self.w * 4), rows_per_image: Some(self.h) },
            wgpu::Extent3d { width: self.w, height: self.h, depth_or_array_layers: 1 },
        );
    }
}

const PRESENT_WGSL: &str = r#"
struct Params { rect: vec4<f32>, info: vec4<f32> };
@group(0) @binding(0) var canvas: texture_2d<f32>;
@group(0) @binding(1) var video: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;
@group(0) @binding(3) var<uniform> p: Params;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let c = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(c.x * 2.0 - 1.0, 1.0 - c.y * 2.0, 0.0, 1.0);
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    return select(pow((c + 0.055) / 1.055, vec3<f32>(2.4)), c / 12.92, c <= vec3<f32>(0.04045));
}

const M1: f32 = 0.1593017578125;
const M2: f32 = 78.84375;
const C1: f32 = 0.8359375;
const C2: f32 = 18.8515625;
const C3: f32 = 18.6875;

fn pq_to_nits(e: vec3<f32>) -> vec3<f32> {
    let q = pow(clamp(e, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / M2));
    return 10000.0 * pow(max(q - C1, vec3<f32>(0.0)) / (C2 - C3 * q), vec3<f32>(1.0 / M1));
}

fn nits_to_pq(n: vec3<f32>) -> vec3<f32> {
    let y = pow(clamp(n / 10000.0, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(M1));
    return pow((C1 + C2 * y) / (1.0 + C3 * y), vec3<f32>(M2));
}

// sRGB's (BT.709's) colours in BT.2020's, by columns.
const TO_2020 = mat3x3<f32>(
    vec3<f32>(0.6274, 0.0691, 0.0164),
    vec3<f32>(0.3293, 0.9195, 0.0880),
    vec3<f32>(0.0433, 0.0114, 0.8956),
);

@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    // The canvas holds premultiplied colours: its alpha is how much of the app covers
    // the pixel, the rest being the hole.
    let ui = textureLoad(canvas, vec2<i32>(pos.xy), 0);
    var light = vec3<f32>(0.0);
    if (ui.a > 0.0) {
        light = TO_2020 * srgb_to_linear(clamp(ui.rgb / ui.a, vec3<f32>(0.0), vec3<f32>(1.0))) * (ui.a * p.info.x);
    }
    if (p.info.y > 0.5 && ui.a < 1.0) {
        let uv = (pos.xy - p.rect.xy) / p.rect.zw;
        if (all(uv >= vec2<f32>(0.0)) && all(uv <= vec2<f32>(1.0))) {
            light += pq_to_nits(textureSampleLevel(video, samp, uv, 0.0).rgb) * (1.0 - ui.a);
        }
    }
    return vec4<f32>(nits_to_pq(light), 1.0);
}
"#;

/// Copies the app's picture and the HDR video into an HDR10 window.
pub struct HdrOut {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    params: wgpu::Buffer,
    canvas: Option<(wgpu::TextureView, (u32, u32))>,
    /// Stands in for the video when none shows.
    none: HdrFrame,
}

impl HdrOut {
    /// For a window whose pictures are `format` (10-bit, HDR10).
    pub fn new(gl: &Gl, format: wgpu::TextureFormat) -> HdrOut {
        let g = gl.as_wgpu().expect("HdrOut requires wgpu backend");
        let tex = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = g.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("hdr present"),
            entries: &[
                tex(0),
                tex(1),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
            ],
        });
        let pipeline = super::pipeline(&g.device, PRESENT_WGSL, &[Some(&layout)], &[], 0, format, None, false);
        let params = g.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("hdr present"),
            size: 32,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        HdrOut { pipeline, layout, params, canvas: None, none: HdrFrame::new(gl, 1, 1) }
    }

    /// The picture the app draws into this frame (`Gl::finish` onto it), `size` big.
    pub fn canvas(&mut self, gl: &Gl, size: (u32, u32)) -> wgpu::TextureView {
        let g = gl.as_wgpu().expect("HdrOut requires wgpu backend");
        if self.canvas.as_ref().is_none_or(|(_, s)| *s != size) {
            let tex = g.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("hdr canvas"),
                size: wgpu::Extent3d { width: size.0.max(1), height: size.1.max(1), depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: g.format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            self.canvas = Some((tex.create_view(&Default::default()), size));
        }
        self.canvas.as_ref().unwrap().0.clone()
    }

    /// Copies the canvas into `target`, the app's white at `sdr_white` nits and `video`
    /// in its place where the app left the hole.
    pub fn present(&mut self, gl: &Gl, target: &wgpu::TextureView, size: (u32, u32), video: Option<(&HdrFrame, Rect)>, sdr_white: f32) {
        let canvas = self.canvas(gl, size);
        let (frame, r) = match video {
            Some((f, r)) if r.w > 0.0 && r.h > 0.0 => (f, r),
            _ => (&self.none, Rect::new(0.0, 0.0, 1.0, 1.0)),
        };
        let has = if std::ptr::eq(frame, &self.none) { 0.0 } else { 1.0 };
        let g = gl.as_wgpu().expect("HdrOut requires wgpu backend");
        g.queue.write_buffer(&self.params, 0, bytemuck::cast_slice(&[r.x, r.y, r.w, r.h, sdr_white, has, 0.0, 0.0]));
        let bind = g.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&canvas) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&frame.view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(gl.smooth_sampler()) },
                wgpu::BindGroupEntry { binding: 3, resource: self.params.as_entire_binding() },
            ],
        });
        let mut enc = g.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("hdr present"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &bind, &[]);
            pass.draw(0..3, 0..1);
        }
        g.queue.submit([enc.finish()]);
    }
}
