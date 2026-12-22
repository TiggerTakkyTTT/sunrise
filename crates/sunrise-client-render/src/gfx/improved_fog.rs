//! Vanilla 26.4 Improved Fog (`#8117`): offscreen sky target, `blit_sky`
//! fullscreen pass, and dummy/live fog-background views for `terrain.wgsl`
//! (`@binding(13..=15)`).

/// Tiny fullscreen shader for `RenderPipelines.BLIT_SKY`: copies the offscreen
/// sky target into the main world target at the reversed-Z far plane (`z = 0.0`)
/// so only pixels uncovered by opaque geometry receive the sky.
const BLIT_SKY_WGSL: &str = r#"
@group(0) @binding(0) var sky_tex: texture_2d<f32>;

@vertex fn vs_blit_sky(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let x = f32((i & 1u) << 2u) - 1.0;
    let y = f32((i & 2u) << 1u) - 1.0;
    return vec4(x, y, 0.0, 1.0);
}

@fragment fn fs_blit_sky(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    return textureLoad(sky_tex, vec2<i32>(pos.xy), 0);
}
"#;

struct SkyTarget {
    size: [u32; 2],
    generation: u64,
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
    blit_group: wgpu::BindGroup,
}

/// Offscreen sky target, `blit_sky` pipeline, and cached terrain bind group for
/// Vanilla 26.4 Improved Fog (`improved_fog_sky`, `improved_fog_clouds`,
/// `improved_fog_clouds_depth`).
pub(crate) struct ImprovedFog {
    format: wgpu::TextureFormat,
    blit_layout: wgpu::BindGroupLayout,
    blit_pipeline: wgpu::RenderPipeline,
    _dummy_color: wgpu::Texture,
    dummy_color_view: wgpu::TextureView,
    _dummy_depth: wgpu::Texture,
    dummy_depth_view: wgpu::TextureView,
    sky: Option<SkyTarget>,
    made: u64,
    /// Cached terrain `@group(0)` binding the live sky + clouds targets, keyed
    /// by `(sky_generation, oit_targets_generation)` (0 when clouds-in-fog is off).
    cached_terrain_group: Option<(u64, u64, wgpu::BindGroup)>,
}

impl ImprovedFog {
    pub(crate) fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let blit_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Improved fog blit sky layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Improved fog blit sky"),
            bind_group_layouts: &[Some(&blit_layout)],
            ..Default::default()
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Improved fog blit sky"),
            source: wgpu::ShaderSource::Wgsl(BLIT_SKY_WGSL.into()),
        });
        let blit_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Improved fog blit sky"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_blit_sky"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_blit_sky"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let one = wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        };
        let dummy_color = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Improved fog dummy color"),
            size: one,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let dummy_color_view = dummy_color.create_view(&Default::default());
        let dummy_depth = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Improved fog dummy depth"),
            size: one,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let dummy_depth_view = dummy_depth.create_view(&Default::default());
        Self {
            format,
            blit_layout,
            blit_pipeline,
            _dummy_color: dummy_color,
            dummy_color_view,
            _dummy_depth: dummy_depth,
            dummy_depth_view,
            sky: None,
            made: 0,
            cached_terrain_group: None,
        }
    }

    /// The 1x1 dummy `(sky, clouds_color, clouds_depth)` views for terrain bind
    /// groups that do not sample the live Improved Fog targets.
    pub(crate) fn dummy_views(&self) -> [&wgpu::TextureView; 3] {
        [
            &self.dummy_color_view,
            &self.dummy_color_view,
            &self.dummy_depth_view,
        ]
    }

    /// Invalidates the cached live terrain bind group (called when sprites,
    /// lightmap, or emission thresholds are rebuilt).
    pub(crate) fn invalidate_terrain_group(&mut self) {
        self.cached_terrain_group = None;
    }

    /// Ensures the offscreen sky color target matches `size` and returns its
    /// render-attachment view and generation.
    pub(crate) fn ensure_sky(
        &mut self,
        device: &wgpu::Device,
        size: [u32; 2],
    ) -> (&wgpu::TextureView, u64) {
        let size = [size[0].max(1), size[1].max(1)];
        let needs_new = self.sky.as_ref().is_none_or(|s| s.size != size);
        if needs_new {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("Improved fog sky"),
                size: wgpu::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let view = texture.create_view(&Default::default());
            let blit_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Improved fog blit sky"),
                layout: &self.blit_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                }],
            });
            self.made += 1;
            self.sky = Some(SkyTarget {
                size,
                generation: self.made,
                _texture: texture,
                view,
                blit_group,
            });
            self.cached_terrain_group = None;
        }
        let sky = self.sky.as_ref().expect("sky target created");
        (&sky.view, sky.generation)
    }

    /// Ensures the cached live terrain `@group(0)` matches the current sky and
    /// optional OIT clouds targets.
    pub(crate) fn ensure_terrain_group(
        &mut self,
        oit_gen: u64,
        clouds: Option<(&wgpu::TextureView, &wgpu::TextureView)>,
        build: impl FnOnce([&wgpu::TextureView; 3]) -> wgpu::BindGroup,
    ) {
        let Some(sky) = self.sky.as_ref() else {
            return;
        };
        let key = (sky.generation, oit_gen);
        if self
            .cached_terrain_group
            .as_ref()
            .is_some_and(|(s, o, _)| (*s, *o) == key)
        {
            return;
        }
        let (clouds_color, clouds_depth) = clouds
            .filter(|_| oit_gen != 0)
            .unwrap_or((&self.dummy_color_view, &self.dummy_depth_view));
        let group = build([&sky.view, clouds_color, clouds_depth]);
        self.cached_terrain_group = Some((key.0, key.1, group));
    }

    /// The live terrain `@group(0)` binding the offscreen sky (and clouds when
    /// OIT is active), if prepared.
    pub(crate) fn terrain_group(&self) -> Option<&wgpu::BindGroup> {
        self.cached_terrain_group.as_ref().map(|(_, _, g)| g)
    }

    /// `LevelRenderer.blitSky`: draws the offscreen sky texture into the main
    /// pass at `z = 0.0` (only pixels uncovered by opaque geometry pass).
    pub(crate) fn blit_sky(&self, pass: &mut wgpu::RenderPass<'_>) {
        let Some(sky) = self.sky.as_ref() else {
            return;
        };
        pass.set_pipeline(&self.blit_pipeline);
        pass.set_bind_group(0, &sky.blit_group, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blit_sky_shader_validates() {
        let module = naga::front::wgsl::parse_str(BLIT_SKY_WGSL).expect("valid WGSL");
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .expect("naga validation");
        assert!(module.entry_points.iter().any(|e| e.name == "vs_blit_sky"));
        assert!(module.entry_points.iter().any(|e| e.name == "fs_blit_sky"));
    }

    #[test]
    fn terrain_and_visbuffer_shaders_validate_with_improved_fog() {
        for source in [
            crate::gfx::terrain_shader(),
            crate::gfx::terrain_shader() + include_str!("../visbuffer.wgsl"),
        ] {
            let module = naga::front::wgsl::parse_str(&source).expect("valid WGSL");
            naga::valid::Validator::new(
                naga::valid::ValidationFlags::all(),
                naga::valid::Capabilities::all(),
            )
            .validate(&module)
            .expect("naga validation");
        }
    }

    #[test]
    fn blit_sky_respects_opaque_depth_and_copies_uncovered_sky() {
        let _gpu = crate::gfx::test_gpu::lock();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&Default::default())) else {
            return;
        };
        let Ok((device, queue)) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
        else {
            return;
        };
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let mut fog = ImprovedFog::new(&device, format);
        let size = [4, 2];
        let (sky_view, sky_gen) = fog.ensure_sky(&device, size);
        assert_eq!(sky_gen, 1);

        let main_color = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("test main color"),
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let main_color_view = main_color.create_view(&Default::default());
        let main_depth = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("test main depth"),
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let main_depth_view = main_depth.create_view(&Default::default());

        let mut encoder = device.create_command_encoder(&Default::default());
        // 1. Fill offscreen sky target with distinct sky color (64, 128, 255, 255).
        {
            let _sky_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("test sky clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: sky_view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 64.0 / 255.0,
                            g: 128.0 / 255.0,
                            b: 1.0,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
        }
        // 2. Main pass with opaque left half (depth = 0.5, green) and uncovered right half (depth = 0.0).
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("test main"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &main_color_view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.0,
                            g: 1.0,
                            b: 0.0,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &main_depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            // Blit sky at z = 0.0 across all uncovered pixels (depth == 0.0).
            fog.blit_sky(&mut pass);
        }
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("test readback"),
            size: 256 * size[1] as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            main_color.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(256),
                    rows_per_image: Some(size[1]),
                },
            },
            wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
        );
        queue.submit([encoder.finish()]);
        let slice = readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv().unwrap().unwrap();
        let data = slice.get_mapped_range().unwrap();
        // Every uncovered pixel must have received the sky color (64, 128, 255, 255).
        assert_eq!(&data[0..4], &[64, 128, 255, 255]);
        drop(data);
        readback.unmap();

        // 3. Now verify opaque depth (0.5 > 0.0) blocks blit_sky completely.
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("test main opaque"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &main_color_view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.0,
                            g: 1.0,
                            b: 0.0,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &main_depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.5),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            fog.blit_sky(&mut pass);
        }
        encoder.copy_texture_to_buffer(
            main_color.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(256),
                    rows_per_image: Some(size[1]),
                },
            },
            wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
        );
        queue.submit([encoder.finish()]);
        let slice = readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv().unwrap().unwrap();
        let data = slice.get_mapped_range().unwrap();
        // Opaque depth (0.5) must prevent blit_sky (z = 0.0) from overwriting green.
        assert_eq!(&data[0..4], &[0, 255, 0, 255]);
    }
}
