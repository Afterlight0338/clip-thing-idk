//! Headless egui -> wgpu texture -> RGBA bytes. Used by export and thumbnails. Owner: render agent.
//!
//! ```ignore
//! let mut off = Offscreen::new(1080, 1920)?;
//! let bg = off.ctx().load_texture("bg", color_image, Default::default());
//! let rgba = off.render(|ctx| {
//!     let p = ctx.layer_painter(egui::LayerId::background());
//!     render::draw(&p, ctx.content_rect(), &scene);
//! })?;
//! ```
use anyhow::Context as _;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

pub struct Offscreen {
    pub width: u32,
    pub height: u32,
    ctx: egui::Context,
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: egui_wgpu::Renderer,
    target: wgpu::Texture,
    view: wgpu::TextureView,
    readback: wgpu::Buffer,
    padded_row: u32,
    frame: u64,
}

impl Offscreen {
    pub fn new(width: u32, height: u32) -> anyhow::Result<Offscreen> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .context("no wgpu adapter")?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_limits: adapter.limits(),
            ..Default::default()
        }))?;
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("offscreen"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = target.create_view(&Default::default());
        let padded_row = (width * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: (padded_row * height) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let renderer = egui_wgpu::Renderer::new(&device, FORMAT, egui_wgpu::RendererOptions { dithering: false, ..Default::default() });
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::theme::fonts(&crate::settings::current().appearance));
        Ok(Offscreen { width, height, ctx, device, queue, renderer, target, view, readback, padded_row, frame: 0 })
    }

    /// Register textures here (`ctx().load_texture`) before painting with them.
    pub fn ctx(&self) -> &egui::Context { &self.ctx }

    /// Run one egui frame (the closure paints with `ctx`), return tightly packed RGBA8 pixels.
    /// Screen = `width x height` points at 1 pixel per point, so `ctx.content_rect()` is the frame.
    pub fn render(&mut self, mut paint: impl FnMut(&egui::Context)) -> anyhow::Result<Vec<u8>> {
        let mut out = vec![0u8; (self.width * self.height * 4) as usize];
        self.render_into(&mut out, |c| paint(c))?;
        Ok(out)
    }

    /// Same as `render` but writes into a caller-owned buffer (len = w*h*4) to avoid allocs.
    pub fn render_into(&mut self, out: &mut [u8], mut paint: impl FnMut(&egui::Context)) -> anyhow::Result<()> {
        let (w, h) = (self.width, self.height);
        self.frame += 1;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w as f32, h as f32))),
            time: Some(self.frame as f64 / 60.0),
            max_texture_side: Some(self.device.limits().max_texture_dimension_2d as usize),
            ..Default::default()
        };
        let mut full = self.ctx.run_ui(input, |ui| paint(ui.ctx()));
        let ppp = full.pixels_per_point;
        let prims = self.ctx.tessellate(full.shapes, ppp);
        for (id, delta) in full.textures_delta.set.drain() {
            for d in delta { self.renderer.update_texture(&self.device, &self.queue, id, &d); }
        }
        let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: [w, h], pixels_per_point: ppp };
        let mut enc = self.device.create_command_encoder(&Default::default());
        let cmd = self.renderer.update_buffers(&self.device, &self.queue, &mut enc, &prims, &screen);
        {
            let mut pass = enc
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("offscreen"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &self.view,
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                    })],
                    ..Default::default()
                })
                .forget_lifetime();
            self.renderer.render(&mut pass, &prims, &screen);
        }
        enc.copy_texture_to_buffer(
            self.target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &self.readback,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(self.padded_row), rows_per_image: None },
            },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        self.queue.submit(cmd.into_iter().chain([enc.finish()]));
        for id in full.textures_delta.free.drain() {
            self.renderer.free_texture(&id);
        }

        // ponytail: synchronous readback (one buffer). Double-buffer it if export fps needs it.
        let slice = self.readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| { let _ = tx.send(r); });
        self.device.poll(wgpu::PollType::wait_indefinitely())?;
        rx.recv()??;
        {
            let data = slice.get_mapped_range()?;
            let row = (w * 4) as usize;
            for (y, dst) in out.chunks_exact_mut(row).enumerate().take(h as usize) {
                let s = y * self.padded_row as usize;
                dst.copy_from_slice(&data[s..s + row]);
            }
        }
        self.readback.unmap();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Renders shapes + text + a registered texture; checks the pixels and writes a PNG.
    #[test]
    fn renders_pixels() {
        fn send<T: Send>() {}
        send::<Offscreen>(); // export renders on a worker thread
        let (w, h) = (360, 640);
        let mut off = Offscreen::new(w, h).unwrap();
        let img = egui::ColorImage::new([2, 2], vec![egui::Color32::RED, egui::Color32::GREEN, egui::Color32::BLUE, egui::Color32::WHITE]);
        let tex = off.ctx().load_texture("t", img, egui::TextureOptions::NEAREST);
        let px = off
            .render(|ctx| {
                let p = ctx.layer_painter(egui::LayerId::background());
                let r = ctx.content_rect();
                p.rect_filled(r, 0.0, egui::Color32::from_rgb(20, 20, 40));
                p.circle_filled(r.center(), 100.0, egui::Color32::from_rgb(255, 128, 0));
                p.image(tex.id(), egui::Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(80.0, 80.0)), egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
                p.text(egui::pos2(180.0, 600.0), egui::Align2::CENTER_CENTER, "offscreen", egui::FontId::proportional(32.0), egui::Color32::WHITE);
            })
            .unwrap();
        assert_eq!(px.len(), (w * h * 4) as usize);
        let at = |x: u32, y: u32| &px[((y * w + x) * 4) as usize..][..4];
        assert_eq!(at(180, 320), &[255, 128, 0, 255]);
        assert_eq!(at(5, 600), &[20, 20, 40, 255]);
        assert_eq!(at(20, 20)[0], 255); // red texel
        if let Ok(dir) = std::env::var("RENDER_OUT") {
            image::save_buffer(format!("{dir}/offscreen.png"), &px, w, h, image::ColorType::Rgba8).unwrap();
        }
    }
}
