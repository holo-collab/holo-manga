//! Native `wgpu` / Vulkan implementation of Anime4K (`RESTORE_CNN_S` + `UPSCALE_CNN_X2_S`),
//! translating `holo_video_gl::anime4k::parse_hooks` GLSL passes directly into WGSL.

use holo_video_gl::anime4k::{HookPass, RESTORE_CNN_S, UPSCALE_CNN_X2_S, output_sizes, parse_hooks};
use std::collections::HashMap;

struct CompiledPass {
    pass: HookPass,
    pipeline: wgpu::RenderPipeline,
    bgl: wgpu::BindGroupLayout,
    u_buf: wgpu::Buffer,
}

struct TargetSlot {
    tex: wgpu::Texture,
    view: wgpu::TextureView,
    w: u32,
    h: u32,
}

impl TargetSlot {
    fn new(device: &wgpu::Device, label: &str, w: u32, h: u32) -> Self {
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        Self { tex, view, w: w.max(1), h: h.max(1) }
    }
}

struct Chain {
    passes: Vec<CompiledPass>,
    targets: Vec<TargetSlot>,
    size: (u32, u32),
}

fn translate_pass_to_wgsl(p: &HookPass) -> Result<String, String> {
    let mut wgsl = String::with_capacity(p.body.len() * 2 + 1024);
    wgsl.push_str(
        "struct VsOut {\n    @builtin(position) pos: vec4<f32>,\n    @location(0) uv: vec2<f32>,\n};\n\
         @vertex\n\
         fn vs(@builtin(vertex_index) vi: u32) -> VsOut {\n\
             let c = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));\n\
             return VsOut(vec4<f32>(c.x * 2.0 - 1.0, 1.0 - c.y * 2.0, 0.0, 1.0), c);\n\
         }\n",
    );

    // Uniforms: up to 4 bound textures -> pt[i], size[i]
    wgsl.push_str("struct Uniforms {\n");
    for i in 0..p.binds.len().max(1) {
        wgsl.push_str(&format!("    size_{i}: vec4<f32>,\n    pt_{i}: vec4<f32>,\n"));
    }
    wgsl.push_str("};\n");
    wgsl.push_str("@group(0) @binding(0) var<uniform> u: Uniforms;\n");
    wgsl.push_str("@group(0) @binding(1) var samp: sampler;\n");
    for (i, _) in p.binds.iter().enumerate() {
        let b_idx = 2 + i as u32;
        wgsl.push_str(&format!(
            "@group(0) @binding({b_idx}) var t_{i}: texture_2d<f32>;\n\
             fn tex_at_{i}(pos: vec2<f32>) -> vec4<f32> {{\n\
                 return textureSampleLevel(t_{i}, samp, pos, 0.0);\n\
             }}\n\
             fn tex_off_{i}(uv: vec2<f32>, off: vec2<f32>) -> vec4<f32> {{\n\
                 return textureSampleLevel(t_{i}, samp, uv + u.pt_{i}.xy * off, 0.0);\n\
             }}\n\
             fn tex_at_comp_{i}(pos: vec2<f32>, k: i32) -> f32 {{\n\
                 let v = textureSampleLevel(t_{i}, samp, pos, 0.0);\n\
                 switch k {{\n\
                     case 0: {{ return v.x; }}\n\
                     case 1: {{ return v.y; }}\n\
                     case 2: {{ return v.z; }}\n\
                     default: {{ return v.w; }}\n\
                 }}\n\
             }}\n"
        ));
    }

    let mut macro_fns = String::new();
    let mut code_lines = Vec::new();
    for raw in p.body.lines() {
        let t = raw.trim();
        if let Some(rest) = t.strip_prefix("#define ") {
            if let Some((sig, expr)) = rest.split_once(')') {
                let name = sig.split('(').next().unwrap_or("").trim();
                let body_expr = expr.trim();
                if name == "go_0" || name == "go_1" {
                    // Find which bound texture this macro references.
                    let idx = p
                        .binds
                        .iter()
                        .position(|b| body_expr.contains(&format!("{b}_texOff")))
                        .ok_or_else(|| format!("macro {name} in {} missing bind", p.desc))?;
                    let translated = if body_expr.contains(&format!("-({}_texOff", p.binds[idx])) {
                        format!("max(-tex_off_{idx}(uv, vec2<f32>(x_off, y_off)), vec4<f32>(0.0))")
                    } else if body_expr.contains("max(") {
                        format!("max(tex_off_{idx}(uv, vec2<f32>(x_off, y_off)), vec4<f32>(0.0))")
                    } else {
                        format!("tex_off_{idx}(uv, vec2<f32>(x_off, y_off))")
                    };
                    macro_fns.push_str(&format!(
                        "fn {name}(uv: vec2<f32>, x_off: f32, y_off: f32) -> vec4<f32> {{ return {translated}; }}\n"
                    ));
                    continue;
                }
            }
            return Err(format!("unsupported #define in {}: {t}", p.desc));
        }
        code_lines.push(raw);
    }

    let mut body = code_lines.join("\n");
    for (i, b) in p.binds.iter().enumerate() {
        body = body.replace(&format!("{b}_texOff("), &format!("tex_off_{i}(in.uv, "));
        body = body.replace(&format!("{b}_tex("), &format!("tex_at_{i}("));
        body = body.replace(&format!("{b}_pos"), "in.uv");
        body = body.replace(&format!("{b}_size"), &format!("u.size_{i}.xy"));
        body = body.replace(&format!("{b}_pt"), &format!("u.pt_{i}.xy"));
    }
    // Depth-to-Space dynamic component subscript `[i0.y * 2 + i0.x]` -> helper call
    for i in 0..p.binds.len() {
        let prefix = format!("tex_at_{i}(");
        while let Some(pos) = body.find(&prefix) {
            let arg_start = pos + prefix.len();
            let mut depth = 1usize;
            let mut close = None;
            for (rel, ch) in body[arg_start..].char_indices() {
                match ch {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            close = Some(arg_start + rel);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            if let Some(c) = close
                && body[c + 1..].starts_with("[i0.y * 2 + i0.x]")
            {
                let inner = body[arg_start..c].to_string();
                let before = &body[..pos];
                let after = &body[c + 1 + "[i0.y * 2 + i0.x]".len()..];
                body = format!("{before}tex_at_comp_{i}({inner}, i0.y * 2 + i0.x){after}");
                continue;
            }
            break;
        }
    }

    body = body.replace("vec4 hook()", "fn hook(in: VsOut) -> vec4<f32>");
    body = body.replace("vec4 result =", "var result: vec4<f32> =");
    body = body.replace("vec2 f0 =", "let f0 =");
    body = body.replace("ivec2 i0 =", "let i0 =");
    body = body.replace("float c0 =", "let c0: f32 =");
    body = body.replace("float c1 =", "let c1: f32 =");
    body = body.replace("float c2 =", "let c2: f32 =");
    body = body.replace("float c3 =", "let c3: f32 =");
    body = body.replace("mat4(", "mat4x4<f32>(");
    body = body.replace("vec4(", "vec4<f32>(");
    body = body.replace("ivec2(", "vec2<i32>(");
    body = body.replace("vec2(2.0)", "vec2<f32>(2.0, 2.0)");
    body = body.replace("vec2(0.5)", "vec2<f32>(0.5, 0.5)");
    body = body.replace("vec2(", "vec2<f32>(");
    body = body.replace("go_0(", "go_0(in.uv, ");
    body = body.replace("go_1(", "go_1(in.uv, ");

    wgsl.push_str(&macro_fns);
    wgsl.push_str(&body);
    wgsl.push_str("\n@fragment\nfn fs(in: VsOut) -> @location(0) vec4<f32> {\n    return hook(in);\n}\n");
    Ok(wgsl)
}

impl Chain {
    fn compile(device: &wgpu::Device, src: &str) -> Result<Self, String> {
        let passes_raw = parse_hooks(src)?;
        let mut compiled = Vec::with_capacity(passes_raw.len());
        for p in passes_raw {
            let wgsl = translate_pass_to_wgsl(&p)?;
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(&p.desc),
                source: wgpu::ShaderSource::Wgsl(wgsl.into()),
            });
            let mut entries = vec![
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ];
            for i in 0..p.binds.len() {
                entries.push(wgpu::BindGroupLayoutEntry {
                    binding: 2 + i as u32,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                });
            }
            let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(&p.desc),
                entries: &entries,
            });
            let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(&p.desc),
                bind_group_layouts: &[Some(&bgl)],
                immediate_size: 0,
            });
            let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(&p.desc),
                layout: Some(&pl),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("fs"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba16Float,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                multiview_mask: None,
                cache: None,
            });
            let u_size = (p.binds.len().max(1) * 32) as u64;
            let u_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(&p.desc),
                size: u_size,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            compiled.push(CompiledPass { pass: p, pipeline, bgl, u_buf });
        }
        Ok(Self {
            passes: compiled,
            targets: Vec::new(),
            size: (0, 0),
        })
    }

    fn ensure_targets(&mut self, device: &wgpu::Device, main_size: (u32, u32)) -> Result<(), String> {
        if self.size == main_size && self.targets.len() == self.passes.len() {
            return Ok(());
        }
        let hooks: Vec<HookPass> = self.passes.iter().map(|c| c.pass.clone()).collect();
        let sizes = output_sizes(&hooks, main_size)?;
        self.targets.clear();
        for (i, &(w, h)) in sizes.iter().enumerate() {
            self.targets.push(TargetSlot::new(device, &format!("a4k-t{i}"), w, h));
        }
        self.size = main_size;
        Ok(())
    }

    fn run(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        sampler: &wgpu::Sampler,
        encoder: &mut wgpu::CommandEncoder,
        main_view: &wgpu::TextureView,
        main_size: (u32, u32),
    ) -> Result<usize, String> {
        self.ensure_targets(device, main_size)?;
        let mut named: HashMap<&str, (&wgpu::TextureView, (u32, u32))> = HashMap::new();
        named.insert("MAIN", (main_view, main_size));
        let mut last_main = None;

        for (i, cp) in self.passes.iter().enumerate() {
            let mut u_bytes = Vec::with_capacity(cp.pass.binds.len().max(1) * 32);
            let mut entries = vec![
                wgpu::BindGroupEntry { binding: 0, resource: cp.u_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sampler) },
            ];
            for (bi, b) in cp.pass.binds.iter().enumerate() {
                let &(view, (bw, bh)) = named
                    .get(b.as_str())
                    .ok_or_else(|| format!("missing bound texture {b} in {}", cp.pass.desc))?;
                let fw = bw.max(1) as f32;
                let fh = bh.max(1) as f32;
                for v in [fw, fh, 0.0, 0.0, 1.0 / fw, 1.0 / fh, 0.0, 0.0] {
                    u_bytes.extend_from_slice(&v.to_le_bytes());
                }
                entries.push(wgpu::BindGroupEntry {
                    binding: 2 + bi as u32,
                    resource: wgpu::BindingResource::TextureView(view),
                });
            }
            if u_bytes.is_empty() {
                u_bytes.resize(32, 0);
            }
            queue.write_buffer(&cp.u_buf, 0, &u_bytes);
            let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(&cp.pass.desc),
                layout: &cp.bgl,
                entries: &entries,
            });
            let dst = &self.targets[i];
            {
                let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some(&cp.pass.desc),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &dst.view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                rp.set_pipeline(&cp.pipeline);
                rp.set_bind_group(0, &bg, &[]);
                rp.draw(0..3, 0..1);
            }
            named.insert(cp.pass.save.as_str(), (&dst.view, (dst.w, dst.h)));
            if cp.pass.save == "MAIN" {
                last_main = Some(i);
            }
        }
        last_main.ok_or_else(|| "Anime4K chain produced no MAIN output".to_string())
    }
}

pub struct Anime4kWgpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    sampler: wgpu::Sampler,
    restore: Chain,
    upscale: Chain,
    out_idx: usize,
    use_upscale: bool,
}

impl Anime4kWgpu {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Result<Self, String> {
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("a4k-linear"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let restore = Chain::compile(&device, RESTORE_CNN_S)?;
        let upscale = Chain::compile(&device, UPSCALE_CNN_X2_S)?;
        Ok(Self {
            device,
            queue,
            sampler,
            restore,
            upscale,
            out_idx: 0,
            use_upscale: false,
        })
    }

    pub fn run(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        src_view: &wgpu::TextureView,
        src_size: (u32, u32),
        dst_size: (u32, u32),
    ) -> Result<(u32, u32), String> {
        let restore_idx = self.restore.run(&self.device, &self.queue, &self.sampler, encoder, src_view, src_size)?;
        let want_x2 = (dst_size.0 as f32) > (src_size.0 as f32) * 1.2 && (dst_size.1 as f32) > (src_size.1 as f32) * 1.2;
        if want_x2 {
            // Re-run upscale referencing restore's final MAIN target.
            let mid_size = (self.restore.targets[restore_idx].w, self.restore.targets[restore_idx].h);
            let mid_view = &self.restore.targets[restore_idx].view;
            let up_idx = self.upscale.run(&self.device, &self.queue, &self.sampler, encoder, mid_view, mid_size)?;
            self.out_idx = up_idx;
            self.use_upscale = true;
            let t = &self.upscale.targets[up_idx];
            Ok((t.w, t.h))
        } else {
            self.out_idx = restore_idx;
            self.use_upscale = false;
            let t = &self.restore.targets[restore_idx];
            Ok((t.w, t.h))
        }
    }

    pub fn output_view(&self) -> &wgpu::TextureView {
        if self.use_upscale {
            &self.upscale.targets[self.out_idx].view
        } else {
            &self.restore.targets[self.out_idx].view
        }
    }

    pub fn output_texture(&self) -> &wgpu::Texture {
        if self.use_upscale {
            &self.upscale.targets[self.out_idx].tex
        } else {
            &self.restore.targets[self.out_idx].tex
        }
    }
}
