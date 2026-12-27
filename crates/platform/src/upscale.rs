//! FSR and NIS for video frames, run on the graphics chip by the app itself (see
//! upscale.wgsl). mpv's own versions need its newer renderer, which an embedded mpv often
//! doesn't use (and Apple's OpenGL can't run them at all), so the player hands over frames
//! at the video's size and they're enlarged here, the same on every computer.

use super::{Gl, PageTile};

/// Which upscaler enlarges the video.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Upscaler {
    /// AMD FidelityFX Super Resolution 1: enlarges up to 2x per side, then sharpens.
    Fsr,
    /// Qualcomm Snapdragon Game Super Resolution 1.0: single-pass edge-adaptive mobile upscaler.
    Gsr,
    /// NVIDIA Image Scaling: enlarges and sharpens in one step.
    Nis,
    /// Apple's MetalFX spatial upscaler, up to 4x per side (Macs); FSR elsewhere.
    MetalFx,
    /// Apple's VideoToolbox AI low-latency super-resolution (macOS 26+ / iOS 26+); falls back to MetalFX / FSR.
    AppleAi,
}

impl Upscaler {
    /// Maps a persisted `player_upscaler` setting string to a GPU upscaler mode.
    pub fn from_setting(key: &str) -> Option<Self> {
        match key {
            "fsr" => Some(Self::Fsr),
            "gsr" => Some(Self::Gsr),
            "nis" => Some(Self::Nis),
            "metalfx" => Some(Self::MetalFx),
            "apple_ai" => Some(Self::AppleAi),
            _ => None,
        }
    }
}

/// FSR's sharpening in stops (0 sharpest), the mpv version's default.
const FSR_SHARPNESS_STOPS: f32 = 0.2;
/// NIS's sharpness slider, 0 to 1, the mpv version's default.
const NIS_SHARPNESS: f32 = 0.25;
/// FSR enlarges at most this much per side, as AMD advises; plain smoothing does the rest.
const FSR_MAX_SCALE: u32 = 2;
/// MetalFX takes up to this much per side in one go (checked on an M2).
const METALFX_MAX_SCALE: u32 = 4;

/// NIS's sharpening strength and limit for a slider value: (min, range, min, range).
fn nis_strength(slider: f32) -> [f32; 4] {
    let s = slider.clamp(0.0, 1.0) - 0.5;
    let (max_scale, min_scale, limit_scale) = if s >= 0.0 { (1.25, 1.25, 1.25) } else { (1.75, 1.0, 1.0) };
    let strength_min = (0.4 + s * min_scale * 1.2f32).max(0.0);
    let strength_max = 1.6 + s * max_scale * 1.8;
    let limit_min = (0.14 + s * limit_scale * 0.32f32).max(0.1);
    let limit_max = 0.5 + s * limit_scale * 0.6;
    [strength_min, strength_max - strength_min, limit_min, limit_max - limit_min]
}

struct Target {
    tex: wgpu::Texture,
    size: (u32, u32),
}

/// The upscaler's pipelines and pictures, kept from frame to frame.
pub struct VideoUpscale {
    layout: wgpu::BindGroupLayout,
    easu: wgpu::RenderPipeline,
    rcas: wgpu::RenderPipeline,
    gsr: wgpu::RenderPipeline,
    nis: wgpu::RenderPipeline,
    nis_luma: wgpu::RenderPipeline,
    nis_edges: wgpu::RenderPipeline,
    params: wgpu::Buffer,
    coef: wgpu::Buffer,
    mid: Option<Target>,
    /// NIS: brightness and edge weights at the input's size.
    luma: Option<Target>,
    edges: Option<Target>,
    out: Option<(Target, PageTile)>,
    #[cfg(any(target_os = "macos", all(target_os = "ios", not(target_abi = "sim"))))]
    mfx: Option<super::MetalFx>,
    #[cfg(any(target_os = "macos", all(target_os = "ios", not(target_abi = "sim"))))]
    apple_ai: Option<super::AppleAiVideo>,
}

/// The picture formats: colour; NIS's brightness; NIS's edge weights.
const COLOUR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const LUMA: wgpu::TextureFormat = wgpu::TextureFormat::R16Float;
const EDGES: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

impl VideoUpscale {
    pub fn new(gl: &Gl) -> VideoUpscale {
        let g = gl.as_wgpu().expect("VideoUpscale requires wgpu backend");
        let d = &g.device;
        let uniform = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        };
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("upscale"),
            entries: &[super::texture_entry(0), super::sampler_entry(1), uniform(2), uniform(3), super::texture_entry(4), super::texture_entry(5)],
        });
        let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("upscale"),
            source: wgpu::ShaderSource::Wgsl(include_str!("upscale.wgsl").into()),
        });
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let pipe = |fs: &str, format: wgpu::TextureFormat| {
            d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(fs),
                layout: Some(&pl),
                vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let (easu, rcas, gsr, nis) = (pipe("easu", COLOUR), pipe("rcas", COLOUR), pipe("gsr", COLOUR), pipe("nis", COLOUR));
        let (nis_luma, nis_edges) = (pipe("nis_luma", LUMA), pipe("nis_edges", EDGES));
        let params = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("upscale params"),
            size: 32,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut coef: Vec<f32> = Vec::with_capacity(1024);
        for table in [&crate::nis_coef::SCALER, &crate::nis_coef::USM] {
            coef.extend(table.iter().flatten());
        }
        let coef_buf = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("nis filters"),
            size: (coef.len() * 4) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        g.queue.write_buffer(&coef_buf, 0, bytemuck::cast_slice(&coef));
        VideoUpscale { layout, easu, rcas, gsr, nis, nis_luma, nis_edges, params,
            coef: coef_buf,
            mid: None,
            luma: None,
            edges: None,
            out: None,
            #[cfg(any(target_os = "macos", all(target_os = "ios", not(target_abi = "sim"))))]
            mfx: None,
            #[cfg(any(target_os = "macos", all(target_os = "ios", not(target_abi = "sim"))))]
            apple_ai: None,
        }
    }

    /// Enlarges the frame `src` (`size`) towards `to` with `how` and returns the picture
    /// to draw (FSR stops at twice the size, MetalFX at four times; drawing it at `to` does
    /// the rest). The work is sent to the chip now, ahead of the frame that draws it.
    pub fn run(&mut self, gl: &Gl, src: &PageTile, size: (u32, u32), to: (u32, u32), how: Upscaler) -> &PageTile {
        #[cfg(any(target_os = "macos", all(target_os = "ios", not(target_abi = "sim"))))]
        let ai_pick = if how == Upscaler::AppleAi { super::apple_sr::pick_scale(size, to) } else { None };
        #[cfg(not(any(target_os = "macos", all(target_os = "ios", not(target_abi = "sim")))))]
        let ai_pick: Option<(f32, (u32, u32))> = None;

        let out_size = match how {
            Upscaler::AppleAi if ai_pick.is_some() => ai_pick.unwrap().1,
            Upscaler::MetalFx | Upscaler::AppleAi if cfg!(any(target_os = "macos", all(target_os = "ios", not(target_abi = "sim")))) => {
                (to.0.min(size.0 * METALFX_MAX_SCALE).max(1), to.1.min(size.1 * METALFX_MAX_SCALE).max(1))
            }
            Upscaler::Fsr | Upscaler::Gsr | Upscaler::MetalFx | Upscaler::AppleAi => (to.0.min(size.0 * FSR_MAX_SCALE).max(1), to.1.min(size.1 * FSR_MAX_SCALE).max(1)),
            Upscaler::Nis => (to.0.max(1), to.1.max(1)),
        };
        let nis = nis_strength(NIS_SHARPNESS);
        let g = gl.as_wgpu().expect("VideoUpscale requires wgpu backend");
        let params = [out_size.0 as f32, out_size.1 as f32, (-FSR_SHARPNESS_STOPS).exp2(), 0.0, nis[0], nis[1], nis[2], nis[3]];
        g.queue.write_buffer(&self.params, 0, bytemuck::cast_slice(&params));
        if self.out.as_ref().is_none_or(|(t, _)| t.size != out_size) {
            let tex = target(gl, out_size, COLOUR, "upscaled frame");
            // Cleared once through wgpu, so it counts as holding a picture: otherwise wgpu
            // would wipe what MetalFX writes outside its sight before the first draw.
            let mut enc = g.device.create_command_encoder(&Default::default());
            enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("clear upscaled frame"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &tex.create_view(&Default::default()),
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            g.queue.submit([enc.finish()]);
            let tile = PageTile::from_texture(gl, tex.clone());
            self.out = Some((Target { tex, size: out_size }, tile));
        }
        let Some(src_tex) = src.texture() else { return &self.out.as_ref().unwrap().1 };
        #[cfg(any(target_os = "macos", all(target_os = "ios", not(target_abi = "sim"))))]
        if let Some((sf, _)) = ai_pick {
            if self.apple_ai.as_ref().is_none_or(|m| m.from != size || (m.scale - sf).abs() > 1e-4 || m.to != out_size) {
                self.apple_ai = super::AppleAiVideo::new(gl, size, sf);
            }
            if let Some(m) = &mut self.apple_ai
                && m.run(gl, src_tex, &self.out.as_ref().unwrap().0.tex)
            {
                return &self.out.as_ref().unwrap().1;
            }
        }
        #[cfg(any(target_os = "macos", all(target_os = "ios", not(target_abi = "sim"))))]
        if matches!(how, Upscaler::MetalFx | Upscaler::AppleAi) {
            if self.mfx.as_ref().is_none_or(|m| (m.from, m.to) != (size, out_size)) {
                self.mfx = super::MetalFx::new(gl, size, out_size);
            }
            if let Some(m) = &self.mfx
                && m.run(gl, src_tex, &self.out.as_ref().unwrap().0.tex)
            {
                return &self.out.as_ref().unwrap().1;
            }
        }
        let src_view = src_tex.create_view(&Default::default());
        let out_view = self.out.as_ref().unwrap().0.tex.create_view(&Default::default());
        let mut enc = g.device.create_command_encoder(&Default::default());
        match how {
            Upscaler::Nis => {
                let luma = keep(&mut self.luma, gl, size, LUMA, "nis brightness");
                let edges = keep(&mut self.edges, gl, size, EDGES, "nis edges");
                self.pass(gl, &mut enc, &self.nis_luma, [&src_view, &src_view, &src_view], &luma);
                self.pass(gl, &mut enc, &self.nis_edges, [&src_view, &luma, &src_view], &edges);
                self.pass(gl, &mut enc, &self.nis, [&src_view, &luma, &edges], &out_view);
            }
            Upscaler::Gsr => {
                // Single-pass edge-adaptive mobile upscaler: zero intermediate texture.
                self.pass(gl, &mut enc, &self.gsr, [&src_view, &src_view, &src_view], &out_view);
            }
            // MetalFX / AppleAi land here away from Apple hardware or when neither session could start.
            Upscaler::Fsr | Upscaler::MetalFx | Upscaler::AppleAi => {
                let mid = keep(&mut self.mid, gl, out_size, COLOUR, "fsr enlarged");
                self.pass(gl, &mut enc, &self.easu, [&src_view, &src_view, &src_view], &mid);
                self.pass(gl, &mut enc, &self.rcas, [&mid, &mid, &mid], &out_view);
            }
        }
        g.queue.submit([enc.finish()]);
        &self.out.as_ref().unwrap().1
    }

    /// The picture made by the last [VideoUpscale::run].
    pub fn last(&self) -> Option<&PageTile> {
        self.out.as_ref().map(|(_, t)| t)
    }

    /// One step: reads `from` (the picture, then NIS's brightness and edges) into `to`.
    fn pass(&self, gl: &Gl, enc: &mut wgpu::CommandEncoder, pipe: &wgpu::RenderPipeline, from: [&wgpu::TextureView; 3], to: &wgpu::TextureView) {
        let g = gl.as_wgpu().expect("VideoUpscale requires wgpu backend");
        let bind = g.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(from[0]) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(gl.smooth_sampler()) },
                wgpu::BindGroupEntry { binding: 2, resource: self.params.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: self.coef.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(from[1]) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(from[2]) },
            ],
        });
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: to,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipe);
        pass.set_bind_group(0, &bind, &[]);
        pass.draw(0..3, 0..1);
    }
}

/// A view of the working picture in `slot`, made anew when the size changes.
fn keep(slot: &mut Option<Target>, gl: &Gl, size: (u32, u32), format: wgpu::TextureFormat, label: &str) -> wgpu::TextureView {
    if slot.as_ref().is_none_or(|t| t.size != size) {
        *slot = Some(Target { tex: target(gl, size, format, label), size });
    }
    slot.as_ref().unwrap().tex.create_view(&Default::default())
}

fn target(gl: &Gl, (w, h): (u32, u32), format: wgpu::TextureFormat, label: &str) -> wgpu::Texture {
    gl.as_wgpu().expect("VideoUpscale requires wgpu backend").device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        // MetalFX writes its colour output as a shader does.
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::RENDER_ATTACHMENT
            | if format == COLOUR { wgpu::TextureUsages::STORAGE_BINDING } else { wgpu::TextureUsages::empty() },
        view_formats: &[],
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn nis_strength_matches_the_mpv_version_at_its_default() {
        let [smin, srange, lmin, lrange] = super::nis_strength(0.25);
        assert!((smin - 0.1).abs() < 1e-6 && (srange - 0.7125).abs() < 1e-6, "{smin} {srange}");
        assert!((lmin - 0.1).abs() < 1e-6 && (lrange - 0.25).abs() < 1e-6, "{lmin} {lrange}");
    }
}
