//! Drawing without a window, for stills and tests (`--still`, `--pictures`,
//! the hover and reaction tests): a graphics device of its own, a picture to
//! draw into, its pixels read back, and the measurements the reference stills
//! carry (test-references/manifest.json).

use crate::gpu::Gpu;

/// What headless pictures are drawn in (the walls draw in the screen's own
/// non-sRGB format, so the numbers are the same)
pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

#[derive(Clone)]
pub struct Headless {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    /// the adapter's name, for reports
    pub name: String,
    /// true when it is a software adapter (WARP, llvmpipe ...)
    pub software: bool,
}

impl Headless {
    /// A graphics device without a window. Direct3D 12 on Windows (as the
    /// walls use), the platform's own elsewhere; WGPU_BACKEND picks another.
    /// AFTERGLOW_GPU=software asks for the software adapter.
    pub fn new() -> Result<Headless, String> {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu::Backends::from_env().unwrap_or(if cfg!(windows) { wgpu::Backends::DX12 } else { wgpu::Backends::PRIMARY });
        let instance = wgpu::Instance::new(desc);
        let software = std::env::var("AFTERGLOW_GPU").is_ok_and(|v| v == "software");
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: software,
            apply_limit_buckets: false,
        }))
        .map_err(|e| format!("no graphics adapter: {e}"))?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { label: Some("afterglow headless"), ..Default::default() }))
            .map_err(|e| format!("the graphics device couldn't be made: {e}"))?;
        Ok(Headless::of(&adapter, &device, &queue))
    }

    /// A device made elsewhere (the walls'), shared
    pub fn of(adapter: &wgpu::Adapter, device: &wgpu::Device, queue: &wgpu::Queue) -> Headless {
        let info = adapter.get_info();
        Headless { device: device.clone(), queue: queue.clone(), name: format!("{} ({:?})", info.name, info.backend), software: info.device_type == wgpu::DeviceType::Cpu }
    }

    pub fn gpu(&self) -> Gpu<'_> {
        Gpu { device: &self.device, queue: &self.queue }
    }

    /// A picture `w` x `h` px to draw into and read back
    pub fn picture(&self, w: u32, h: u32) -> Picture {
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("headless picture"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        Picture { texture, view, w, h }
    }

    /// The picture's pixels, RGBA, row by row
    pub fn read(&self, p: &Picture) -> Vec<u8> {
        // rows in a buffer are padded to a multiple of 256 bytes
        let row = (p.w * 4).div_ceil(256) * 256;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("headless read"),
            size: (row * p.h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            p.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo { buffer: &buffer, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None } },
            wgpu::Extent3d { width: p.w, height: p.h, depth_or_array_layers: 1 },
        );
        self.queue.submit([encoder.finish()]);
        buffer.slice(..).map_async(wgpu::MapMode::Read, |r| r.expect("reading the picture back"));
        self.device.poll(wgpu::PollType::wait_indefinitely()).expect("waiting for the picture");
        let data = buffer.slice(..).get_mapped_range().expect("the picture's bytes");
        let mut pixels = Vec::with_capacity((p.w * p.h * 4) as usize);
        for y in 0..p.h {
            let start = (y * row) as usize;
            pixels.extend_from_slice(&data[start..start + (p.w * 4) as usize]);
        }
        pixels
    }

    /// Wait until the graphics card has done everything sent so far (keeps a
    /// long run of frames from piling up)
    pub fn settle(&self) {
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
    }
}

pub struct Picture {
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub w: u32,
    pub h: u32,
}

/// A picture's measurements, as the reference stills have them
#[derive(Clone, Debug)]
pub struct Measure {
    /// mean of (r + g + b) / 3 over every pixel, 0-255
    pub light: f64,
    /// boxes across and down (32 x 18, 18 x 32 on portrait)
    pub gw: usize,
    pub gh: usize,
    /// mean r, g, b of each box, row by row
    pub rgb: Vec<f64>,
}

/// Light and the 32 x 18 grid, the way tools/references.html at the tag v0.1.25 measures (box
/// edges at floor(i * w / gw))
pub fn measure(pixels: &[u8], w: u32, h: u32) -> Measure {
    let (w, h) = (w as usize, h as usize);
    let (gw, gh) = if h > w { (18, 32) } else { (32, 18) };
    let mut sums = vec![0.0f64; gw * gh * 3];
    let mut counts = vec![0usize; gw * gh];
    let mut total = 0.0f64;
    let bx: Vec<usize> = (0..w).map(|x| x * gw / w).collect();
    for y in 0..h {
        let by = y * gh / h;
        let line = &pixels[y * w * 4..(y + 1) * w * 4];
        for x in 0..w {
            let p = &line[x * 4..x * 4 + 3];
            let k = by * gw + bx[x];
            sums[k * 3] += p[0] as f64;
            sums[k * 3 + 1] += p[1] as f64;
            sums[k * 3 + 2] += p[2] as f64;
            counts[k] += 1;
            total += (p[0] as f64 + p[1] as f64 + p[2] as f64) / 3.0;
        }
    }
    let rgb = sums.iter().enumerate().map(|(i, s)| s / counts[i / 3].max(1) as f64).collect();
    Measure { light: total / (w * h) as f64, gw, gh, rgb }
}

/// Write RGBA pixels to a PNG
pub fn save_png(path: &std::path::Path, w: u32, h: u32, pixels: &[u8]) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), w, h);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().and_then(|mut wr| wr.write_image_data(pixels)).map_err(|e| format!("{}: {e}", path.display()))
}

/// Read a PNG as RGBA pixels: (w, h, pixels)
pub fn load_png(path: &std::path::Path) -> Result<(u32, u32, Vec<u8>), String> {
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|e| format!("{}: {e}", path.display()))?;
    let mut buf = vec![0; reader.output_buffer_size().ok_or("PNG too big")?];
    let info = reader.next_frame(&mut buf).map_err(|e| format!("{}: {e}", path.display()))?;
    buf.truncate(info.buffer_size());
    let (w, h) = (info.width, info.height);
    let pixels = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => buf.chunks(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        png::ColorType::Grayscale => buf.iter().flat_map(|&v| [v, v, v, 255]).collect(),
        png::ColorType::GrayscaleAlpha => buf.chunks(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        other => return Err(format!("{}: colour type {other:?}", path.display())),
    };
    Ok((w, h, pixels))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_light_and_boxes() {
        // 64 x 36: the left half white, the right half black
        let (w, h) = (64u32, 36u32);
        let mut px = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w / 2 {
                let i = ((y * w + x) * 4) as usize;
                px[i..i + 4].copy_from_slice(&[255, 255, 255, 255]);
            }
        }
        let m = measure(&px, w, h);
        assert!((m.light - 127.5).abs() < 1e-9);
        assert_eq!((m.gw, m.gh), (32, 18));
        assert_eq!(m.rgb[0], 255.0);
        assert_eq!(m.rgb[31 * 3], 0.0);
        // portrait: 18 x 32 boxes
        assert_eq!(measure(&vec![0u8; 36 * 64 * 4], 36, 64).gw, 18);
    }
}

/// One frame of a wallpaper at scene time `t`, as the web's still mode draws
/// it (`still=1`: a wallpaper that fades in shows its whole picture at once),
/// `px_w` x `px_h` px at display scale `dpr`, with the reactions in `apps` at
/// reaction time `now`. Returns RGBA pixels.
pub fn still(h: &Headless, scene: &crate::scenes::Scene, opts: &crate::scenes::Opts, px_w: u32, px_h: u32, dpr: f32, t: f64, apps: &crate::apps::Apps, now: f64) -> Vec<u8> {
    let mut opts = opts.clone();
    opts.insert("still".into(), "1".into());
    let gpu = h.gpu();
    let mut painter = (scene.make)(&gpu, crate::scenes::Target { format: FORMAT, px_w, px_h, dpr }, &opts);
    let picture = h.picture(px_w, px_h);
    painter.paint(&gpu, &picture.view, &crate::scenes::Look { t, now, apps, cursor: None });
    h.read(&picture)
}
