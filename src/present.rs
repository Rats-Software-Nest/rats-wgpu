use ratatui_wgpu::{PostProcessor, wgpu::*};
use rats_runtime::{Projection, RasterLayer};

use crate::decoration::BarImage;

/// Presents the composed cells pixel-for-pixel and preserves their sRGB values,
/// then draws the application's raster layers on top. With the rats title bar,
/// the cells start below it and the bar is drawn over the top rows.
pub(crate) struct Present {
    pipeline: RenderPipeline,
    bindings: BindGroup,
    origin: Buffer,
    offset: u32,
    bar: Option<Bar>,
    bar_image: Option<BarImage>,
    device: Device,
    image_pipeline: RenderPipeline,
    sampler: Sampler,
    layers: Vec<RasterLayer>,
    cell: (u32, u32),
    images: Vec<Image>,
    pending: bool,
}

/// The title bar texture and its quad.
struct Bar {
    height: u32,
    quad: Buffer,
    bindings: BindGroup,
}

/// A layer already uploaded to the GPU.
struct Image {
    layer: RasterLayer,
    texture: TextureView,
    quad: Buffer,
    bindings: BindGroup,
}

impl Present {
    /// Replaces the layers drawn over the cells. Unchanged layers keep their
    /// textures; the next frame is forced when anything changed, which is
    /// reported in the return value.
    pub(crate) fn set_layers(&mut self, layers: Vec<RasterLayer>, cell: (u32, u32)) -> bool {
        let same = self.layers.len() == layers.len()
            && self
                .layers
                .iter()
                .zip(&layers)
                .all(|(a, b)| a.same_layout(b));
        if !same || self.cell != cell {
            self.layers = layers;
            self.cell = cell;
            self.pending = true;
        }
        !same
    }

    /// Moves the cells down by `offset` physical pixels, the title bar height.
    pub(crate) fn set_offset(&mut self, offset: u32) {
        self.offset = offset;
        self.pending = true;
    }

    /// Replaces the title bar image; it is uploaded on the next frame.
    pub(crate) fn set_bar(&mut self, image: BarImage) {
        self.bar_image = Some(image);
        self.pending = true;
    }

    fn upload_bar(&mut self, queue: &Queue) {
        let Some(image) = self.bar_image.take() else {
            return;
        };
        let texture = self.upload_rgba(queue, (image.width, image.height), &image.rgba, u32::MAX);
        let quad = self.quad_buffer();
        let bindings = self.layer_bindings(&texture, &quad);
        self.bar = Some(Bar {
            height: image.height,
            quad,
            bindings,
        });
    }

    fn quad_buffer(&self) -> Buffer {
        self.device.create_buffer(&BufferDescriptor {
            label: Some("rats raster quad"),
            size: QUAD_BYTES,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    fn layer_bindings(&self, texture: &TextureView, quad: &Buffer) -> BindGroup {
        self.device.create_bind_group(&BindGroupDescriptor {
            label: Some("rats raster layer"),
            layout: &self.image_pipeline.get_bind_group_layout(0),
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: BindingResource::TextureView(texture),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: BindingResource::Sampler(&self.sampler),
                },
                BindGroupEntry {
                    binding: 2,
                    resource: quad.as_entire_binding(),
                },
            ],
        })
    }

    fn upload_layers(&mut self, queue: &Queue) {
        let old = std::mem::take(&mut self.images);
        let limit = self.device.limits().max_texture_dimension_2d;
        for layer in &self.layers {
            let texture = match old.iter().find(|image| image.layer.shares_pixels(layer)) {
                Some(image) => image.texture.clone(),
                None => self.upload(queue, layer, limit),
            };
            let quad = self.quad_buffer();
            let bindings = self.layer_bindings(&texture, &quad);
            self.images.push(Image {
                layer: layer.clone(),
                texture,
                quad,
                bindings,
            });
        }
        self.pending = false;
    }

    fn upload(&self, queue: &Queue, layer: &RasterLayer, limit: u32) -> TextureView {
        self.upload_rgba(queue, layer.dimensions(), layer.rgba(), limit)
    }

    fn upload_rgba(
        &self,
        queue: &Queue,
        dimensions: (u32, u32),
        rgba: &[u8],
        limit: u32,
    ) -> TextureView {
        let limit = limit.min(self.device.limits().max_texture_dimension_2d);
        let (width, height, pixels) = fit_texture(dimensions, rgba, limit);
        let size = Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let texture = self.device.create_texture(&TextureDescriptor {
            label: Some("rats raster layer"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba8UnormSrgb,
            usage: TextureUsages::COPY_DST | TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        queue.write_texture(
            texture.as_image_copy(),
            &pixels,
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            size,
        );
        texture.create_view(&TextureViewDescriptor::default())
    }

    fn bind(
        device: &Device,
        pipeline: &RenderPipeline,
        text: &TextureView,
        origin: &Buffer,
    ) -> BindGroup {
        device.create_bind_group(&BindGroupDescriptor {
            label: Some("rats cell texture"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: BindingResource::TextureView(text),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: origin.as_entire_binding(),
                },
            ],
        })
    }
}

const QUAD_BYTES: u64 = 32;
const ORIGIN_BYTES: u64 = 16;

fn quad_bytes(quad: [f32; 8]) -> Vec<u8> {
    quad.iter().flat_map(|value| value.to_ne_bytes()).collect()
}

/// Clip-space corners and texture region for one projected layer. The
/// projection is relative to the cell area, which starts `offset` pixels down.
fn quad_data(projection: &Projection, surface: (u32, u32), offset: u32) -> [f32; 8] {
    let (width, height) = (f64::from(surface.0), f64::from(surface.1));
    let mut d = projection.destination;
    d.y += f64::from(offset);
    let s = projection.source;
    [
        (d.x / width * 2.0 - 1.0) as f32,
        (1.0 - d.y / height * 2.0) as f32,
        ((d.x + d.width) / width * 2.0 - 1.0) as f32,
        (1.0 - (d.y + d.height) / height * 2.0) as f32,
        s.x as f32,
        s.y as f32,
        (s.x + s.width) as f32,
        (s.y + s.height) as f32,
    ]
}

/// Downsamples images larger than the GPU limit with a box filter instead of
/// dropping them. Images within the limit are borrowed as they are.
fn fit_texture(
    (width, height): (u32, u32),
    rgba: &[u8],
    limit: u32,
) -> (u32, u32, std::borrow::Cow<'_, [u8]>) {
    let limit = limit.max(1);
    if width <= limit && height <= limit {
        return (width, height, rgba.into());
    }
    let factor = width.max(height).div_ceil(limit);
    let (w, h) = (width.div_ceil(factor), height.div_ceil(factor));
    let mut out = vec![0u8; w as usize * h as usize * 4];
    for y in 0..h {
        for x in 0..w {
            let mut sum = [0u32; 4];
            let mut count = 0;
            for sy in y * factor..((y + 1) * factor).min(height) {
                for sx in x * factor..((x + 1) * factor).min(width) {
                    let i = (sy as usize * width as usize + sx as usize) * 4;
                    for (total, value) in sum.iter_mut().zip(&rgba[i..i + 4]) {
                        *total += u32::from(*value);
                    }
                    count += 1;
                }
            }
            let o = (y as usize * w as usize + x as usize) * 4;
            for (target, total) in out[o..o + 4].iter_mut().zip(sum) {
                *target = ((total + count / 2) / count) as u8;
            }
        }
    }
    (w, h, out.into())
}

impl PostProcessor for Present {
    type UserData = ();

    fn compile(device: &Device, text: &TextureView, config: &SurfaceConfiguration, (): ()) -> Self {
        let target = |blend| {
            [Some(ColorTargetState {
                format: config.format,
                blend,
                write_mask: ColorWrites::ALL,
            })]
        };
        let srgb = config.format.is_srgb();
        let shader = device.create_shader_module(include_wgsl!("present.wgsl"));
        let pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("rats cell presentation"),
            layout: None,
            vertex: VertexState {
                module: &shader,
                entry_point: Some("fullscreen"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(FragmentState {
                module: &shader,
                entry_point: Some(if srgb { "srgb_target" } else { "unorm_target" }),
                compilation_options: Default::default(),
                targets: &target(None),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let images = device.create_shader_module(include_wgsl!("image.wgsl"));
        let image_pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("rats raster layers"),
            layout: None,
            vertex: VertexState {
                module: &images,
                entry_point: Some("quad_vertex"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(FragmentState {
                module: &images,
                entry_point: Some(if srgb { "image_srgb" } else { "image_unorm" }),
                compilation_options: Default::default(),
                targets: &target(Some(BlendState::ALPHA_BLENDING)),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&SamplerDescriptor {
            label: Some("rats raster sampler"),
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..Default::default()
        });
        let origin = device.create_buffer(&BufferDescriptor {
            label: Some("rats cell origin"),
            size: ORIGIN_BYTES,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bindings = Self::bind(device, &pipeline, text, &origin);
        Self {
            pipeline,
            bindings,
            origin,
            offset: 0,
            bar: None,
            bar_image: None,
            device: device.clone(),
            image_pipeline,
            sampler,
            layers: Vec::new(),
            cell: (0, 0),
            images: Vec::new(),
            pending: false,
        }
    }

    fn resize(&mut self, device: &Device, text: &TextureView, _: &SurfaceConfiguration) {
        self.bindings = Self::bind(device, &self.pipeline, text, &self.origin);
    }

    fn needs_update(&self) -> bool {
        self.pending
    }

    fn process(
        &mut self,
        encoder: &mut CommandEncoder,
        queue: &Queue,
        _: &TextureView,
        config: &SurfaceConfiguration,
        surface: &TextureView,
    ) {
        if self.pending {
            self.upload_layers(queue);
            self.upload_bar(queue);
        }
        let offset = self.offset.min(config.height);
        let origin: Vec<u8> = [0.0f32, offset as f32, 0.0, 0.0]
            .iter()
            .flat_map(|value| value.to_ne_bytes())
            .collect();
        queue.write_buffer(&self.origin, 0, &origin);
        // Projections depend on the surface size, so they are refreshed every frame.
        let size = (config.width, config.height);
        let cells = (config.width, config.height - offset);
        let mut visible = Vec::with_capacity(self.images.len() + 1);
        for image in &self.images {
            if let Some(projection) = image.layer.project(self.cell, cells) {
                queue.write_buffer(
                    &image.quad,
                    0,
                    &quad_bytes(quad_data(&projection, size, offset)),
                );
                visible.push(&image.bindings);
            }
        }
        if let Some(bar) = &self.bar
            && offset > 0
        {
            let bottom = 1.0 - bar.height.min(config.height) as f32 / config.height as f32 * 2.0;
            let quad = [-1.0, 1.0, 1.0, bottom, 0.0, 0.0, 1.0, 1.0];
            queue.write_buffer(&bar.quad, 0, &quad_bytes(quad));
            visible.push(&bar.bindings);
        }
        let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
            label: Some("rats present cells"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: surface,
                depth_slice: None,
                resolve_target: None,
                ops: Operations {
                    load: LoadOp::Clear(Color::BLACK),
                    store: StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bindings, &[]);
        pass.draw(0..3, 0..1);
        if !visible.is_empty() {
            pass.set_pipeline(&self.image_pipeline);
            for bindings in visible {
                pass.set_bind_group(0, bindings, &[]);
                pass.draw(0..6, 0..1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::layout::Rect;
    use std::sync::Arc;

    #[test]
    fn quads_map_pixels_to_clip_space() {
        let layer = RasterLayer::new(Rect::new(0, 0, 10, 5), 1, 1, Arc::from(vec![0; 4])).unwrap();
        let projection = layer.project((10, 20), (200, 100)).unwrap();
        // 100x100 px no canto superior esquerdo de 200x100.
        assert_eq!(
            quad_data(&projection, (200, 100), 0),
            [-1.0, 1.0, 0.0, -1.0, 0.0, 0.0, 1.0, 1.0]
        );
    }

    #[test]
    fn quads_start_below_the_title_bar() {
        let layer = RasterLayer::new(Rect::new(0, 0, 10, 5), 1, 1, Arc::from(vec![0; 4])).unwrap();
        let projection = layer.project((10, 10), (200, 150)).unwrap();
        // 100x50 px logo abaixo de uma barra de 50 px numa janela 200x200.
        assert_eq!(
            quad_data(&projection, (200, 200), 50),
            [-1.0, 0.5, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0]
        );
    }

    #[test]
    fn large_images_are_downsampled_not_dropped() {
        let rgba: Vec<u8> = [[0, 0, 0, 255], [255, 255, 255, 255]]
            .into_iter()
            .cycle()
            .take(4 * 2)
            .flatten()
            .collect();
        let (w, h, pixels) = fit_texture((4, 2), &rgba, 2);
        assert_eq!((w, h), (2, 1));
        assert_eq!(&pixels[..], [128, 128, 128, 255, 128, 128, 128, 255]);
        let (w, h, pixels) = fit_texture((4, 2), &rgba, 4);
        assert_eq!((w, h), (4, 2));
        assert!(matches!(pixels, std::borrow::Cow::Borrowed(_)));
    }
}

#[cfg(test)]
mod shaders {
    fn validate(source: &str) {
        let module = naga::front::wgsl::parse_str(source).expect("WGSL válido");
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .expect("shader validado");
    }

    #[test]
    fn shaders_parse_and_validate() {
        validate(include_str!("present.wgsl"));
        validate(include_str!("image.wgsl"));
    }
}
