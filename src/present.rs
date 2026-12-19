use ratatui_wgpu::{PostProcessor, wgpu::*};
use rats_runtime::RasterLayer;
use std::sync::Arc;

/// Presents the composed cells pixel-for-pixel and preserves their sRGB values.
pub(crate) struct Present {
    pipeline: RenderPipeline,
    bindings: BindGroup,
    device: Device,
    image_pipeline: RenderPipeline,
    layers: Vec<RasterLayer>,
    cell: (u32, u32),
    images: Vec<(RasterLayer, BindGroup)>,
    pending: bool,
}

impl Present {
    pub(crate) fn set_layers(&mut self, layers: Vec<RasterLayer>, cell: (u32, u32)) {
        let same = self.layers.len() == layers.len()
            && self.layers.iter().zip(&layers).all(|(a, b)| {
                a.area == b.area
                    && a.dimensions() == b.dimensions()
                    && Arc::ptr_eq(a.rgba(), b.rgba())
            });
        if !same || self.cell != cell {
            self.layers = layers;
            self.cell = cell;
            self.pending = true;
        }
    }

    fn upload_layers(&mut self, queue: &Queue) {
        let old = std::mem::take(&mut self.images);
        let limit = self.device.limits().max_texture_dimension_2d;
        for layer in &self.layers {
            let (width, height) = layer.dimensions();
            if width > limit || height > limit {
                continue;
            }
            if let Some((_, bindings)) = old.iter().find(|(previous, _)| {
                previous.dimensions() == layer.dimensions()
                    && Arc::ptr_eq(previous.rgba(), layer.rgba())
            }) {
                self.images.push((layer.clone(), bindings.clone()));
                continue;
            }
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
                format: TextureFormat::Rgba8Unorm,
                usage: TextureUsages::COPY_DST | TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            queue.write_texture(
                texture.as_image_copy(),
                layer.rgba(),
                TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width * 4),
                    rows_per_image: Some(height),
                },
                size,
            );
            let view = texture.create_view(&TextureViewDescriptor::default());
            self.images.push((
                layer.clone(),
                Self::bind(&self.device, &self.image_pipeline, &view),
            ));
        }
        self.pending = false;
    }

    fn bind(device: &Device, pipeline: &RenderPipeline, text: &TextureView) -> BindGroup {
        device.create_bind_group(&BindGroupDescriptor {
            label: Some("rats cell texture"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[BindGroupEntry {
                binding: 0,
                resource: BindingResource::TextureView(text),
            }],
        })
    }
}

impl PostProcessor for Present {
    type UserData = ();

    fn compile(device: &Device, text: &TextureView, config: &SurfaceConfiguration, (): ()) -> Self {
        let shader = device.create_shader_module(include_wgsl!("present.wgsl"));
        let entry_point = if config.format.is_srgb() {
            "srgb_target"
        } else {
            "unorm_target"
        };
        let make_pipeline = |vertex, fragment, blend| {
            device.create_render_pipeline(&RenderPipelineDescriptor {
                label: Some("rats cell presentation"),
                layout: None,
                vertex: VertexState {
                    module: &shader,
                    entry_point: Some(vertex),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(FragmentState {
                    module: &shader,
                    entry_point: Some(fragment),
                    compilation_options: Default::default(),
                    targets: &[Some(ColorTargetState {
                        format: config.format,
                        blend,
                        write_mask: ColorWrites::ALL,
                    })],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let pipeline = make_pipeline("fullscreen", entry_point, None);
        let image_target = if config.format.is_srgb() {
            "image_srgb"
        } else {
            "image_unorm"
        };
        let image_pipeline = make_pipeline(
            "image_vertex",
            image_target,
            Some(BlendState::ALPHA_BLENDING),
        );
        let bindings = Self::bind(device, &pipeline, text);
        Self {
            pipeline,
            bindings,
            device: device.clone(),
            image_pipeline,
            layers: Vec::new(),
            cell: (0, 0),
            images: Vec::new(),
            pending: false,
        }
    }

    fn resize(&mut self, device: &Device, text: &TextureView, _: &SurfaceConfiguration) {
        self.bindings = Self::bind(device, &self.pipeline, text);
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
        pass.set_pipeline(&self.image_pipeline);
        for (layer, bindings) in &self.images {
            let area = layer.area;
            let x = u32::from(area.x) * self.cell.0;
            let y = u32::from(area.y) * self.cell.1;
            let w = u32::from(area.width) * self.cell.0;
            let h = u32::from(area.height) * self.cell.1;
            if w == 0 || h == 0 || x + w > config.width || y + h > config.height {
                continue;
            }
            pass.set_viewport(x as f32, y as f32, w as f32, h as f32, 0.0, 1.0);
            pass.set_bind_group(0, bindings, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}
