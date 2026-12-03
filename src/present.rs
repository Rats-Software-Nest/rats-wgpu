use ratatui_wgpu::{PostProcessor, wgpu::*};

/// Presents the composed cells pixel-for-pixel and preserves their sRGB values.
pub(crate) struct Present {
    pipeline: RenderPipeline,
    bindings: BindGroup,
}

impl Present {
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
                entry_point: Some(entry_point),
                compilation_options: Default::default(),
                targets: &[Some(config.format.into())],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let bindings = Self::bind(device, &pipeline, text);
        Self { pipeline, bindings }
    }

    fn resize(&mut self, device: &Device, text: &TextureView, _: &SurfaceConfiguration) {
        self.bindings = Self::bind(device, &self.pipeline, text);
    }

    fn process(
        &mut self,
        encoder: &mut CommandEncoder,
        _: &Queue,
        _: &TextureView,
        _: &SurfaceConfiguration,
        surface: &TextureView,
    ) {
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
    }
}
