//! What every native renderer shares: the picture's measurements in character
//! cells, the glyph atlas, and `Layers`: a wallpaper drawn as a few full-screen
//! passes over cell-sized textures (what the web renderers do with WebGL2
//! framebuffers), driven by one block of numbers.

use wgpu::util::DeviceExt;

pub const FONT_BOLD: &[u8] = include_bytes!("../assets/JetBrainsMono-Bold.ttf");
/// The regular weight, for the few wallpapers whose web version draws with it (star trails)
pub const FONT_REGULAR: &[u8] = include_bytes!("../assets/JetBrainsMono-Regular.ttf");

/// The device and its queue, passed around together
pub struct Gpu<'a> {
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
}

/// How big a wallpaper's characters are: the screen's height / `rows`, kept
/// between `min` and `max` CSS px; a line is `line` times the font size.
#[derive(Clone, Copy, Debug)]
pub struct FontSize {
    pub rows: f32,
    pub min: f32,
    pub max: f32,
    pub line: f32,
}

impl FontSize {
    /// The size without its limits in a still, where the web scales the
    /// characters freely with the height (jellyfish, paws and sakura `STILL`)
    pub fn free_in_still(self, opts: &crate::scenes::Opts) -> FontSize {
        if opts.contains_key("still") { FontSize { min: 0.0, max: f32::INFINITY, ..self } } else { self }
    }
}

/// The picture's measurements, like the web renderers' `dims`. Sizes in CSS
/// px; the target itself is `w * dpr` by `h * dpr` device px.
#[derive(Clone, Copy, Debug)]
pub struct Dims {
    pub w: f32,
    pub h: f32,
    pub dpr: f32,
    pub font_px: f32,
    pub cw: f32,
    pub ch: f32,
    pub cols: u32,
    pub rows: u32,
    /// stretch the characters so a capital fills its row top to bottom (solid
    /// surfaces without scanlines: silicon)
    pub fill: bool,
}

/// A size in CSS px that is a whole number of device px (common.js wholePx)
pub fn whole_px(px: f32, dpr: f32) -> f32 {
    (px * dpr).round().max(1.0) / dpr
}

impl Dims {
    pub fn new(px_w: u32, px_h: u32, dpr: f32, size: FontSize) -> Dims {
        let (w, h) = (px_w as f32 / dpr, px_h as f32 / dpr);
        let font = fontdue::Font::from_bytes(FONT_BOLD, fontdue::FontSettings::default()).expect("the bundled font");
        let font_px = (h / size.rows).clamp(size.min, size.max);
        let cw = whole_px(font.metrics('M', font_px).advance_width, dpr);
        let ch = whole_px(font_px * size.line, dpr);
        Dims { w, h, dpr, font_px, cw, ch, cols: (w / cw).ceil() as u32, rows: (h / ch).ceil() as u32, fill: false }
    }
}

/// Chrome draws light text on black heavier than plain coverage, and dim text
/// thinner than bright text (its text contrast); the looks were tuned on that.
/// So the shaders raise a glyph's coverage to a power that goes from the first
/// number (black ink) to the second (white ink). `AFTERGLOW_INK=dim,bright`
/// overrides them while tuning.
pub static INK: std::sync::LazyLock<[f32; 2]> = std::sync::LazyLock::new(|| {
    let given: Vec<f32> = std::env::var("AFTERGLOW_INK").unwrap_or_default().split(',').filter_map(|v| v.parse().ok()).collect();
    if given.len() == 2 { [given[0], given[1]] } else { [1.3, 0.45] }
});

/// The glyph atlas: each character's coverage, one slot each, rasterised from
/// the bundled font at the device-pixel size. Returns its view and slot size.
pub fn build_atlas(gpu: &Gpu, d: &Dims, glyphs: &str) -> (wgpu::TextureView, (f32, f32)) {
    build_atlas_in(gpu, d, glyphs, FONT_BOLD)
}

/// Where a glyph's ink is centred in its atlas slot, in device px (for a
/// character drawn centred on a point instead of on the grid)
pub fn ink_centre(d: &Dims, chr: char, font: &[u8]) -> (f32, f32) {
    let font = fontdue::Font::from_bytes(font, fontdue::FontSettings::default()).expect("the bundled font");
    let px = d.font_px * d.dpr;
    let lm = font.horizontal_line_metrics(px).expect("line metrics");
    let baseline = (px * lm.ascent / (lm.ascent - lm.descent)).round();
    let m = font.metrics(chr, px);
    (m.xmin as f32 + m.width as f32 / 2.0, baseline - m.ymin as f32 - m.height as f32 / 2.0)
}

/// The glyph atlas's pixels, made on the CPU: each character's coverage
/// (0..255) side by side in slots of `slot_w` by `slot_h` device px. The GPU
/// atlas is this sent to the graphics card; the CPU renderer reads it as it is.
pub struct AtlasPixels {
    pub px: Vec<u8>,
    /// the whole atlas: its width (the slots side by side) and height (one slot)
    pub w: usize,
    pub h: usize,
    pub slot_w: usize,
    pub slot_h: usize,
}

/// The same atlas in another of the bundled fonts
pub fn build_atlas_in(gpu: &Gpu, d: &Dims, glyphs: &str, font: &[u8]) -> (wgpu::TextureView, (f32, f32)) {
    upload_atlas(gpu, atlas_pixels(d, glyphs, font))
}

/// An atlas made on the CPU, on the graphics card: its view and slot size
pub fn upload_atlas(gpu: &Gpu, atlas: AtlasPixels) -> (wgpu::TextureView, (f32, f32)) {
    let AtlasPixels { px: pixels, w: aw, h: ah, slot_w, slot_h } = atlas;
    let texture = gpu.device.create_texture_with_data(
        gpu.queue,
        &wgpu::TextureDescriptor {
            label: Some("glyph atlas"),
            size: wgpu::Extent3d { width: aw as u32, height: ah as u32, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        &pixels,
    );
    (texture.create_view(&Default::default()), (slot_w as f32, slot_h as f32))
}

/// Rasterise `glyphs` from `font` at the device-pixel size into slots (see AtlasPixels)
pub fn atlas_pixels(d: &Dims, glyphs: &str, font: &[u8]) -> AtlasPixels {
    atlas_pixels_around(d, glyphs, font, 0)
}

/// The same with `pad` device px of room round each slot, for characters
/// drawn on their own: a canvas never cuts off what reaches above or beside
/// a character's cell. A slot then starts `pad` px above and left of its cell.
pub fn atlas_pixels_around(d: &Dims, glyphs: &str, font: &[u8], pad: usize) -> AtlasPixels {
    let font_bytes = font;
    let font = fontdue::Font::from_bytes(font, fontdue::FontSettings::default()).expect("the bundled font");
    let px = d.font_px * d.dpr;
    let slot_w = (d.cw * d.dpr).ceil() as usize + 1 + 2 * pad;
    let slot_h = (d.ch * d.dpr).ceil() as usize + 1 + 2 * pad;
    let n = glyphs.chars().count().max(1);
    let (aw, ah) = (slot_w * n, slot_h);
    let mut pixels = vec![0u8; aw * ah];
    // a canvas draws text with textBaseline "top": the em box's top at y = 0
    let lm = font.horizontal_line_metrics(px).expect("line metrics");
    let baseline = (px * lm.ascent / (lm.ascent - lm.descent)).round() as i32 + pad as i32;
    // filled rows: where '#' has its ink, top and bottom, is stretched over the whole row
    let (hash, _) = font.rasterize('#', px);
    // (the outline's own height, not its bitmap's: that one is rounded out to whole pixels)
    let stretch = d.ch * d.dpr / hash.bounds.height.max(1.0);
    for (slot, chr) in glyphs.chars().enumerate() {
        // the shading blocks are not in the bundled font: drawn here as a quarter, half and three quarters of the cell
        if let Some(shade) = "░▒▓".chars().position(|c| c == chr) {
            let (w, h) = ((d.cw * d.dpr).round() as usize, (d.ch * d.dpr).round() as usize);
            for y in 0..h.min(slot_h) {
                for x in 0..w.min(slot_w) {
                    let on = match shade {
                        0 => x % 2 == 0 && y % 2 == 0,
                        1 => (x + y) % 2 == 0,
                        _ => !(x % 2 == 1 && y % 2 == 1),
                    };
                    pixels[(y + pad) * aw + slot * slot_w + x + pad] = if on { 255 } else { 0 };
                }
            }
            continue;
        }
        // the big round dot is not in the bundled font either (a browser takes it
        // from another font): drawn here as a disc, centred where '•' has its ink
        if chr == '●' {
            let m = font.metrics('•', px);
            let (cx, cy) = (m.xmin as f32 + m.width as f32 / 2.0 + pad as f32, (baseline - m.ymin - m.height as i32) as f32 + m.height as f32 / 2.0);
            let r = 0.22 * px;
            for y in 0..slot_h {
                for x in 0..slot_w {
                    let d = (x as f32 + 0.5 - cx).hypot(y as f32 + 0.5 - cy);
                    let v = (r + 0.5 - d).clamp(0.0, 1.0);
                    pixels[y * aw + slot * slot_w + x] = (v * 255.0).round() as u8;
                }
            }
            continue;
        }
        if d.fill {
            // A canvas stretches the outline and then fills it, so its edges
            // stay sharp. Stretching the bitmap instead (reading between its
            // rows) blurred them, and the ink power then made the picture 4-6%
            // darker than the web's (silicon with crt=0). So: rasterise the glyph
            // `stretch` times larger, which is the stretched outline but also
            // `stretch` times too wide, and give each slot pixel the share of
            // each big pixel that falls in it (x / stretch across, y moved so
            // the top of '#' lands on the slot's top).
            let big = px * stretch;
            let (m, bitmap) = font.rasterize(chr, big);
            let (hb, _) = font.rasterize('#', big);
            let base = big * lm.ascent / (lm.ascent - lm.descent);
            let ink_top = base - hb.bounds.ymin - hb.bounds.height;
            // the bitmap's top row, in slot rows
            let top = base - (m.ymin + m.height as i32) as f32 - ink_top + pad as f32;
            let mut sum = vec![0f32; slot_w * slot_h];
            for y in 0..m.height {
                let (y0, y1) = (top + y as f32, top + y as f32 + 1.0);
                for x in 0..m.width {
                    let v = bitmap[y * m.width + x] as f32;
                    if v == 0.0 {
                        continue;
                    }
                    let (x0, x1) = ((m.xmin + x as i32) as f32 / stretch + pad as f32, (m.xmin + x as i32 + 1) as f32 / stretch + pad as f32);
                    // the slot pixels this big pixel overlaps, and by how much (in slot pixels)
                    for sy in (y0.floor().max(0.0) as usize)..(y1.ceil().max(0.0) as usize).min(slot_h) {
                        let oy = y1.min(sy as f32 + 1.0) - y0.max(sy as f32);
                        for sx in (x0.floor().max(0.0) as usize)..(x1.ceil().max(0.0) as usize).min(slot_w) {
                            let ox = x1.min(sx as f32 + 1.0) - x0.max(sx as f32);
                            if ox > 0.0 && oy > 0.0 {
                                sum[sy * slot_w + sx] += v * ox * oy;
                            }
                        }
                    }
                }
            }
            for (i, v) in sum.iter().enumerate() {
                pixels[(i / slot_w) * aw + slot * slot_w + i % slot_w] = v.round().min(255.0) as u8;
            }
            continue;
        }
        // (left, top, width, height, coverage): where the bitmap sits in the slot
        let (left, top, bw, bh, bitmap) = match crate::ink::correction(font_bytes, px, chr) {
            // its ink evened out against Chrome's, glyph by glyph (ink.rs): shifted, then curved
            Some(fix) => {
                // a cell shows only its first cw x ch pixels: shift only if that keeps as much ink in sight
                let (cell_w, cell_h) = ((d.cw * d.dpr).round() as i32, (d.ch * d.dpr).round() as i32);
                let seen = |(l, t, w, _, b): &(i32, i32, usize, usize, Vec<u8>)| -> f32 {
                    let (mut all, mut shown) = (0.0, 0.0);
                    for (i, &v) in b.iter().enumerate() {
                        let (x, y) = (l + (i % w) as i32, baseline - pad as i32 + t + (i / w) as i32);
                        all += v as f32;
                        if x >= 0 && x < cell_w && y >= 0 && y < cell_h {
                            shown += v as f32;
                        }
                    }
                    if all > 0.0 { shown / all } else { 1.0 }
                };
                let moved = crate::ink::shifted(&font, chr, px, fix.dx);
                let plain = crate::ink::shifted(&font, chr, px, 0);
                let ((l, t, w, h, b), k, g) = if fix.dx == 0 || seen(&moved) >= seen(&plain) - 0.001 { (moved, fix.k, fix.g) } else { (plain, fix.k0, fix.g0) };
                (l + pad as i32, baseline + t, w, h, b.iter().map(|&v| crate::ink::apply(v, k, g)).collect())
            }
            None => {
                let (m, b) = font.rasterize(chr, px);
                (m.xmin + pad as i32, baseline - m.ymin - m.height as i32, m.width, m.height, b)
            }
        };
        for y in 0..bh {
            for x in 0..bw {
                let (ax, ay) = (x as i32 + left, y as i32 + top);
                if ax >= 0 && (ax as usize) < slot_w && ay >= 0 && (ay as usize) < slot_h {
                    pixels[ay as usize * aw + slot * slot_w + ax as usize] = bitmap[y * bw + x];
                }
            }
        }
    }
    AtlasPixels { px: pixels, w: aw, h: ah, slot_w, slot_h }
}

/// A texture of floats holding data for a shader (not drawn into)
pub fn data_texture(gpu: &Gpu, w: u32, h: u32, format: wgpu::TextureFormat, bytes: &[u8]) -> wgpu::Texture {
    gpu.device.create_texture_with_data(
        gpu.queue,
        &wgpu::TextureDescriptor {
            label: Some("data"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        bytes,
    )
}

pub const HALF: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
pub const FULL: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;

/// One full-screen pass of a `Layers` picture
pub struct PassSpec {
    /// its fragment shader's entry point
    pub entry: &'static str,
    /// reads the block of numbers (binding 0)
    pub uniform: bool,
    /// the textures it draws into; none: the screen
    pub out: &'static [usize],
    /// (binding, texture) it reads
    pub ins: &'static [(u32, usize)],
    /// the glyph atlas's binding
    pub atlas: Option<u32>,
    /// a blending (linear) sampler's binding
    pub sampler: Option<u32>,
}

/// A texture a `Layers` picture draws into: its size (None: one texel per character cell) and format
#[derive(Clone, Copy)]
pub struct TexSpec {
    pub size: Option<(u32, u32)>,
    pub format: wgpu::TextureFormat,
}
pub const CELLS: TexSpec = TexSpec { size: None, format: HALF };

/// The shader's block of numbers starts with 12 floats (cell, res, t, flash, n,
/// dpr, atlas slot, ink powers); `x_len` vec4 of the wallpaper's own follow.
pub struct Layers {
    pub dims: Dims,
    uniforms: wgpu::Buffer,
    block: Vec<f32>,
    atlas_slot: (f32, f32),
    views: Vec<wgpu::TextureView>,
    passes: Vec<(wgpu::RenderPipeline, wgpu::BindGroup, &'static [usize])>,
}

pub fn shader(gpu: &Gpu, label: &str, parts: &[&str]) -> wgpu::ShaderModule {
    gpu.device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some(label), source: wgpu::ShaderSource::Wgsl(parts.join("\n").into()) })
}

impl Layers {
    /// `parts`: the shader's pieces, joined. `made`: textures the passes draw
    /// into, numbered from 0; `extra`: textures made elsewhere (data), numbered after them.
    #[allow(clippy::too_many_arguments)]
    pub fn new(gpu: &Gpu, target: wgpu::TextureFormat, dims: Dims, label: &str, parts: &[&str], glyphs: &str, made: &[TexSpec], extra: Vec<wgpu::TextureView>, passes: &[PassSpec], x_len: usize) -> Layers {
        let module = shader(gpu, label, parts);
        let mut views: Vec<wgpu::TextureView> = made
            .iter()
            .map(|spec| {
                let (width, height) = spec.size.unwrap_or((dims.cols, dims.rows));
                gpu.device
                    .create_texture(&wgpu::TextureDescriptor {
                        label: Some(label),
                        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: spec.format,
                        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                    })
                    .create_view(&Default::default())
            })
            .collect();
        let formats: Vec<wgpu::TextureFormat> = made.iter().map(|s| s.format).collect();
        views.extend(extra);
        let floats = 12 + 4 * x_len;
        let uniforms = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("uniforms"),
            size: (floats * 4) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let (atlas_view, atlas_slot) = build_atlas(gpu, &dims, glyphs);
        let sampler = gpu.device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let made_passes = passes
            .iter()
            .map(|p| {
                let targets: Vec<Option<wgpu::ColorTargetState>> = if p.out.is_empty() { vec![Some(target.into())] } else { p.out.iter().map(|&i| Some(formats[i].into())).collect() };
                let pipeline = gpu.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(p.entry),
                    layout: None, // worked out from the bindings each pass uses
                    vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
                    fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some(p.entry), compilation_options: Default::default(), targets: &targets }),
                    primitive: Default::default(),
                    depth_stencil: None,
                    multisample: Default::default(),
                    multiview_mask: None,
                    cache: None,
                });
                let mut entries = Vec::new();
                if p.uniform {
                    entries.push(wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() });
                }
                for &(binding, i) in p.ins {
                    entries.push(wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::TextureView(&views[i]) });
                }
                if let Some(binding) = p.atlas {
                    entries.push(wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::TextureView(&atlas_view) });
                }
                if let Some(binding) = p.sampler {
                    entries.push(wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::Sampler(&sampler) });
                }
                let bind = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some(p.entry), layout: &pipeline.get_bind_group_layout(0), entries: &entries });
                (pipeline, bind, p.out)
            })
            .collect();
        Layers { dims, uniforms, block: vec![0.0; floats], atlas_slot, views, passes: made_passes }
    }

    /// Draw one frame into `target`: the clock `t`, the flash, a count `n`
    /// (what it counts is the wallpaper's business) and the wallpaper's numbers.
    pub fn draw(&mut self, gpu: &Gpu, target: &wgpu::TextureView, t: f32, flash: f32, n: f32, x: &[[f32; 4]]) {
        let d = &self.dims;
        self.block[0..12].copy_from_slice(&[d.cw, d.ch, d.w, d.h, t, flash, n, d.dpr, self.atlas_slot.0, self.atlas_slot.1, INK[0], INK[1]]);
        let flat: &[f32] = bytemuck::cast_slice(x);
        let len = flat.len().min(self.block.len() - 12);
        self.block[12..12 + len].copy_from_slice(&flat[..len]);
        gpu.queue.write_buffer(&self.uniforms, 0, bytemuck::cast_slice(&self.block));
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        for (pipeline, bind, out) in &self.passes {
            let attach = |view| {
                Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })
            };
            let attachments: Vec<Option<wgpu::RenderPassColorAttachment>> = if out.is_empty() { vec![attach(target)] } else { out.iter().map(|&i| attach(&self.views[i])).collect() };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &attachments,
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, bind, &[]);
            pass.draw(0..3, 0..1);
        }
        gpu.queue.submit([encoder.finish()]);
    }
}
