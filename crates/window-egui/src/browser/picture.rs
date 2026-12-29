//! What Chromium drew of a page, as a texture of egui's device.
use eframe::{egui, egui_wgpu::RenderState, wgpu};
use std::{fs::File, os::unix::fs::FileExt};

#[derive(Default)]
pub struct Picture {
    shown: Option<(wgpu::Texture, egui::TextureId, RenderState)>,
    pub size: [i32; 2],
}

impl Picture {
    pub fn id(&self) -> Option<egui::TextureId> {
        self.shown.as_ref().map(|(_, id, _)| *id)
    }

    /// Takes in the picture of `size` pixels in `file`; whether it did.
    pub fn draw(
        &mut self,
        gpu: &RenderState,
        size: [i32; 2],
        file: &File,
        room: &mut Vec<u8>,
    ) -> bool {
        let Some(len) = tsumugi_cef::pictures::bytes(size) else {
            return false;
        };
        let most = gpu.device.limits().max_texture_dimension_2d;
        if !tsumugi_cef::pictures::valid(file, len) || size.iter().any(|n| *n as u32 > most) {
            return false;
        }
        room.resize(len as usize, 0);
        if file.read_exact_at(room, 0).is_err() {
            return false;
        }
        let extent = wgpu::Extent3d {
            width: size[0] as u32,
            height: size[1] as u32,
            depth_or_array_layers: 1,
        };
        if self.size != size || self.shown.is_none() {
            self.make(gpu, extent);
            self.size = size;
        }
        let Some((texture, ..)) = &self.shown else {
            return false;
        };
        gpu.queue.write_texture(
            texture.as_image_copy(),
            room,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(extent.width * 4),
                rows_per_image: None,
            },
            extent,
        );
        true
    }

    fn make(&mut self, gpu: &RenderState, size: wgpu::Extent3d) {
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("page"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Bgra8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let mut painter = gpu.renderer.write();
        let filter = wgpu::FilterMode::Linear;
        let id = match self.id() {
            Some(id) => {
                painter.update_egui_texture_from_wgpu_texture(&gpu.device, &view, filter, id);
                id
            }
            None => painter.register_native_texture(&gpu.device, &view, filter),
        };
        self.shown = Some((texture, id, gpu.clone()));
    }
}

impl Drop for Picture {
    fn drop(&mut self) {
        if let Some((_, id, gpu)) = &self.shown {
            gpu.renderer.write().free_texture(id);
        }
    }
}
