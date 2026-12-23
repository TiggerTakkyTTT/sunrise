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

    fn test_terrain_bind_group_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
        let mut entries = Vec::with_capacity(16);
        for binding in 0..16u32 {
            let ty = if binding == 0 {
                wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                }
            } else if binding == 2 || binding == 4 {
                wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)
            } else if binding == 15 {
                wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Depth,
                    multisampled: false,
                    view_dimension: wgpu::TextureViewDimension::D2,
                }
            } else if binding == 13 || binding == 14 {
                wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    multisampled: false,
                    view_dimension: wgpu::TextureViewDimension::D2,
                }
            } else {
                wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    multisampled: false,
                    view_dimension: if binding != 3 && binding != 12 {
                        wgpu::TextureViewDimension::D2Array
                    } else {
                        wgpu::TextureViewDimension::D2
                    },
                }
            };
            entries.push(wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty,
                count: None,
            });
        }
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("improved fog test terrain layout"),
            entries: &entries,
        })
    }

    fn test_globals_for_fog(
        improved_fog: bool,
        clouds_in_fog: bool,
        hdr_write_light: bool,
        fog_color: [f32; 4],
    ) -> crate::gfx::Globals {
        let mut globals: crate::gfx::Globals = bytemuck::Zeroable::zeroed();
        globals.view_proj = glam::Mat4::IDENTITY.to_cols_array_2d();
        globals.fog_color = fog_color;
        // Environmental fog starts at 0, ends at 1; render-distance fog starts at 0, ends at 1.
        // With spherical = cylindrical = 10.0, both fog_value and bg_fog_value are 1.0.
        globals.fog = [0.0, 1.0, 0.0, 1.0];
        globals.misc = [10.0, 1.0, 0.0, 0.0];
        globals.hdr_light = [
            0.0,
            0.0,
            f32::from(u8::from(hdr_write_light)),
            f32::from(u8::from(hdr_write_light)),
        ];
        // x: HDR peak, y: unused, z: world shows lifted (HDR lighting on), w: debug off (0.0).
        globals.hdr_settings = [4.0, 0.0, f32::from(u8::from(hdr_write_light)), 0.0];
        globals.hdr_gains = [1.0; 4];
        globals.sky_occluder = [
            0.0,
            0.0,
            f32::from(u8::from(improved_fog)),
            f32::from(u8::from(clouds_in_fog)),
        ];
        globals
    }

    fn f16_to_f32(bits: u16) -> f32 {
        let sign = u32::from(bits >> 15) << 31;
        let exp = u32::from((bits >> 10) & 0x1f);
        let frac = u32::from(bits & 0x03ff);
        let f = if exp == 0 {
            if frac == 0 {
                sign
            } else {
                let mut f = frac;
                let mut e = -14i32;
                while (f & 0x0400) == 0 {
                    f <<= 1;
                    e -= 1;
                }
                f &= 0x03ff;
                sign | (((e + 127) as u32) << 23) | (f << 13)
            }
        } else if exp == 31 {
            sign | (0xff << 23) | (frac << 13)
        } else {
            sign | ((exp + 112) << 23) | (frac << 13)
        };
        f32::from_bits(f)
    }

    /// Verifies all 4 `(improved_fog, improved_transparency)` combinations compile, validate,
    /// and execute cleanly on the GPU, producing the expected fog-background selection in each mode.
    #[test]
    fn all_four_improved_fog_and_oit_combinations_validate_and_run() {
        let _gpu = crate::gfx::test_gpu::lock();
        let Some((_, device, queue)) = crate::gfx::test_gpu::optional_device() else {
            return;
        };
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let layout = test_terrain_bind_group_layout(&device);

        const TEST_VS: &str = r#"
@vertex fn vs_fog_combo(@builtin(vertex_index) i: u32) -> TerrainWire {
    let p = vec2(f32((i << 1u) & 2u), f32(i & 2u));
    var o: TerrainOut;
    o.clip = vec4(p * 2.0 - 1.0, 0.5, 1.0);
    o.uv = vec2(0.5);
    o.height = 0.0;
    o.color = vec4(0.1, 0.1, 0.1, 1.0);
    o.scene = vec2(15.0);
    o.spherical = 10.0;
    o.cylindrical = 10.0;
    o.visibility = 1.0;
    o.emission = 0u;
    o.emissive_layer = 0xffffffffu;
    return to_wire(o);
}
"#;
        let terrain_src = crate::gfx::terrain_shader() + TEST_VS;
        let oit_terrain_src = crate::gfx::terrain_shader()
            + include_str!("../oit.wgsl")
            + include_str!("../oit_world.wgsl")
            + TEST_VS;
        for src in [&terrain_src, &oit_terrain_src] {
            let module = naga::front::wgsl::parse_str(src).expect("valid WGSL");
            naga::valid::Validator::new(
                naga::valid::ValidationFlags::all(),
                naga::valid::Capabilities::all(),
            )
            .validate(&module)
            .expect("naga validation");
        }

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("improved fog combo test"),
            source: wgpu::ShaderSource::Wgsl(terrain_src.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            ..Default::default()
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("improved fog combo pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_fog_combo"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_opaque"),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants: &[
                        ("SPRITE_ARRAYS", 1.0),
                        ("SPRITE_SPLIT", 1.0),
                        ("HDR_WRITE_LIGHT", 0.0),
                    ],
                    ..Default::default()
                },
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor::default());
        let make_1x1_array = |rgba: [u8; 4]| {
            let t = device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            queue.write_texture(
                t.as_image_copy(),
                &rgba,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4),
                    rows_per_image: Some(1),
                },
                wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
            );
            t.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                ..Default::default()
            })
        };
        let make_2d = |rgba: [u8; 4]| {
            let t = device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            queue.write_texture(
                t.as_image_copy(),
                &rgba,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4),
                    rows_per_image: Some(1),
                },
                wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
            );
            (t.create_view(&Default::default()), t)
        };
        let sprite = make_1x1_array([255, 255, 255, 255]);
        let (lightmap, _lm_tex) = make_2d([255, 255, 255, 255]);
        let (threshold, _th_tex) = make_2d([0, 0, 0, 0]);
        // Distinct colors: classic fog = green (0, 200, 0), sky = blue (0, 60, 220),
        // cloud (opaque premultiplied behind terrain) = red (220, 40, 0).
        let (sky_view, _sky_tex) = make_2d([0, 60, 220, 255]);
        let (cloud_view, _cloud_tex) = make_2d([220, 40, 0, 255]);
        let cloud_depth_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let cloud_depth_view = cloud_depth_tex.create_view(&Default::default());
        // Clear cloud_depth to 0.25 (behind terrain clip.z = 0.5 in reversed-Z).
        {
            let mut enc = device.create_command_encoder(&Default::default());
            let _ = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &cloud_depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.25),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            queue.submit([enc.finish()]);
        }

        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let target_view = target.create_view(&Default::default());
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 256,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: std::mem::size_of::<crate::gfx::Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let mut fog_state = ImprovedFog::new(&device, format);
        let (_, _) = fog_state.ensure_sky(&device, [1, 1]);
        let group = crate::gfx::terrain_group(
            &device,
            "combo test group",
            &layout,
            &uniform,
            &[
                sprite.clone(),
                sprite.clone(),
                sprite.clone(),
                sprite.clone(),
                sprite.clone(),
                sprite.clone(),
                sprite.clone(),
                sprite,
            ],
            &sampler,
            &lightmap,
            &sampler,
            &threshold,
            [&sky_view, &cloud_view, &cloud_depth_view],
        );

        let fog_color = [0.0, 200.0 / 255.0, 0.0, 1.0];
        let cases = [
            // (improved_fog, improved_transparency, expected_rgb)
            (false, false, [0u8, 200, 0]),
            (false, true, [0u8, 200, 0]),
            (true, false, [0u8, 60, 220]),
            (true, true, [220u8, 40, 0]),
        ];
        for (improved_fog, improved_transparency, expected) in cases {
            let g = test_globals_for_fog(
                improved_fog,
                improved_fog && improved_transparency,
                false,
                fog_color,
            );
            queue.write_buffer(&uniform, 0, bytemuck::bytes_of(&g));
            let mut enc = device.create_command_encoder(&Default::default());
            {
                let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: None,
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &target_view,
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                });
                pass.set_pipeline(&pipeline);
                pass.set_bind_group(0, &group, &[]);
                pass.draw(0..3, 0..1);
            }
            enc.copy_texture_to_buffer(
                target.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &readback,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(256),
                        rows_per_image: Some(1),
                    },
                },
                wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
            );
            queue.submit([enc.finish()]);
            let slice = readback.slice(..);
            let (tx, rx) = std::sync::mpsc::channel();
            slice.map_async(wgpu::MapMode::Read, move |r| {
                let _ = tx.send(r);
            });
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
            rx.recv().unwrap().unwrap();
            let px = {
                let data = slice.get_mapped_range().unwrap();
                [data[0], data[1], data[2]]
            };
            readback.unmap();
            for c in 0..3 {
                assert!(
                    px[c].abs_diff(expected[c]) <= 2,
                    "combo (improved_fog={improved_fog}, oit={improved_transparency}): got {px:?}, expected {expected:?}"
                );
            }
        }
    }

    /// Verifies `improved_fog_to_gamma` and `sample_improved_fog_background` preserve linear HDR
    /// light without double-gamma darkening when `HDR_WRITE_LIGHT && globals.hdr_light.w != 0.0`.
    #[test]
    fn improved_fog_preserves_hdr_light_without_double_gamma() {
        let _gpu = crate::gfx::test_gpu::lock();
        let Some((_, device, queue)) = crate::gfx::test_gpu::optional_device() else {
            return;
        };
        let hdr_format = wgpu::TextureFormat::Rgba16Float;
        let layout = test_terrain_bind_group_layout(&device);

        const TEST_VS: &str = r#"
@vertex fn vs_hdr_fog(@builtin(vertex_index) i: u32) -> TerrainWire {
    let p = vec2(f32((i << 1u) & 2u), f32(i & 2u));
    var o: TerrainOut;
    // Use globals.misc.z as terrain clip.z so we can test cloud-in-front vs cloud-behind.
    o.clip = vec4(p * 2.0 - 1.0, globals.misc.z, 1.0);
    o.uv = vec2(0.5);
    o.height = 0.0;
    o.color = vec4(0.1, 0.1, 0.1, 1.0);
    o.scene = vec2(15.0);
    o.spherical = 10.0;
    o.cylindrical = 10.0;
    o.visibility = 1.0;
    o.emission = 0u;
    o.emissive_layer = 0xffffffffu;
    return to_wire(o);
}
"#;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("improved fog hdr test"),
            source: wgpu::ShaderSource::Wgsl((crate::gfx::terrain_shader() + TEST_VS).into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            ..Default::default()
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("improved fog hdr pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_hdr_fog"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_opaque"),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants: &[
                        ("SPRITE_ARRAYS", 1.0),
                        ("SPRITE_SPLIT", 1.0),
                        ("HDR_WRITE_LIGHT", 1.0),
                    ],
                    ..Default::default()
                },
                targets: &[Some(wgpu::ColorTargetState {
                    format: hdr_format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor::default());
        let sprite_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            sprite_tex.as_image_copy(),
            &[255u8, 255, 255, 255],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4),
                rows_per_image: Some(1),
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        let sprite = sprite_tex.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let lm_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            lm_tex.as_image_copy(),
            &[255u8, 255, 255, 255],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4),
                rows_per_image: Some(1),
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        let lightmap = lm_tex.create_view(&Default::default());

        let make_hdr_target = |label| {
            let t = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: hdr_format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let v = t.create_view(&Default::default());
            (t, v)
        };
        let (_sky_tex, sky_view) = make_hdr_target("hdr sky");
        let (_cloud_tex, cloud_view) = make_hdr_target("hdr cloud");
        let (out_tex, out_view) = make_hdr_target("hdr out");
        let cloud_depth_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("hdr cloud depth"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let cloud_depth_view = cloud_depth_tex.create_view(&Default::default());

        // Sky stored in `hdr_written` gamma-2.2 extended range (including a lifted sun channel 1.8 > 1.0).
        let sky_hdr = [0.5_f32, 0.25, 1.8];
        // Cloud stored as premultiplied `hdr_written` gamma-2.2 color (alpha = 0.5).
        let cloud_hdr = [0.8_f32, 0.6, 0.2];
        let cloud_alpha = 0.5_f32;
        let cloud_hdr_premul = cloud_hdr.map(|g| g * cloud_alpha);

        {
            let mut enc = device.create_command_encoder(&Default::default());
            let _ = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &sky_view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: f64::from(sky_hdr[0]),
                            g: f64::from(sky_hdr[1]),
                            b: f64::from(sky_hdr[2]),
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            let _ = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &cloud_view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: f64::from(cloud_hdr_premul[0]),
                            g: f64::from(cloud_hdr_premul[1]),
                            b: f64::from(cloud_hdr_premul[2]),
                            a: f64::from(cloud_alpha),
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &cloud_depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.25),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            queue.submit([enc.finish()]);
        }

        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: std::mem::size_of::<crate::gfx::Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 256,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let group = crate::gfx::terrain_group(
            &device,
            "hdr fog test group",
            &layout,
            &uniform,
            &[
                sprite.clone(),
                sprite.clone(),
                sprite.clone(),
                sprite.clone(),
                sprite.clone(),
                sprite.clone(),
                sprite.clone(),
                sprite,
            ],
            &sampler,
            &lightmap,
            &sampler,
            &lightmap,
            [&sky_view, &cloud_view, &cloud_depth_view],
        );

        let run_case = |terrain_clip_z: f32| -> [f32; 3] {
            let mut g = test_globals_for_fog(true, true, true, [0.0, 0.0, 0.0, 1.0]);
            g.misc[2] = terrain_clip_z;
            queue.write_buffer(&uniform, 0, bytemuck::bytes_of(&g));
            let mut enc = device.create_command_encoder(&Default::default());
            {
                let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: None,
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &out_view,
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                });
                pass.set_pipeline(&pipeline);
                pass.set_bind_group(0, &group, &[]);
                pass.draw(0..3, 0..1);
            }
            enc.copy_texture_to_buffer(
                out_tex.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &readback,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(256),
                        rows_per_image: Some(1),
                    },
                },
                wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
            );
            queue.submit([enc.finish()]);
            let slice = readback.slice(..);
            let (tx, rx) = std::sync::mpsc::channel();
            slice.map_async(wgpu::MapMode::Read, move |r| {
                let _ = tx.send(r);
            });
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
            rx.recv().unwrap().unwrap();
            let rgb = {
                let data = slice.get_mapped_range().unwrap();
                let words: &[u16] = bytemuck::cast_slice(&data[..8]);
                [
                    f16_to_f32(words[0]),
                    f16_to_f32(words[1]),
                    f16_to_f32(words[2]),
                ]
            };
            readback.unmap();
            rgb
        };

        // Case 1: terrain_clip_z = 0.10 < cloud_depth = 0.25 (cloud in front -> sky only).
        // Must preserve `hdr_written` sky (including extended-range 1.8 > 1.0) without double-gamma.
        let sky_only = run_case(0.10);
        for c in 0..3 {
            assert!(
                (sky_only[c] - sky_hdr[c]).abs() < 0.015,
                "HDR sky channel {c}: got {}, expected {} (double-gamma would be {})",
                sky_only[c],
                sky_hdr[c],
                sky_hdr[c].powf(1.0 / 2.2)
            );
        }

        // Case 2: terrain_clip_z = 0.50 >= cloud_depth = 0.25 (cloud behind -> mix sky & unpremul cloud).
        let with_cloud = run_case(0.50);
        for c in 0..3 {
            let expected = sky_hdr[c] * (1.0 - cloud_alpha) + cloud_hdr[c] * cloud_alpha;
            assert!(
                (with_cloud[c] - expected).abs() < 0.015,
                "HDR sky+cloud channel {c}: got {}, expected {}",
                with_cloud[c],
                expected
            );
        }
    }

    /// Verifies visibility-buffer perspective depth reconstruction (`clip_z / clip_w`) in
    /// `visbuffer.wgsl` produces the exact same `clouds_behind` transition across a slanted
    /// perspective triangle as hardware rasterization.
    #[test]
    fn visbuffer_depth_reconstruction_clouds_behind_on_slanted_triangle() {
        let _gpu = crate::gfx::test_gpu::lock();
        let Some((_, device, queue)) = crate::gfx::test_gpu::optional_device() else {
            return;
        };
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let width = 16u32;
        let height = 4u32;
        let layout = test_terrain_bind_group_layout(&device);

        // A slanted triangle in reversed-Z clip space spanning the full viewport:
        // Left edge at view_z = -2.0 (w = 2.0, clip.z = 0.5 -> depth = 0.25)
        // Right edge at view_z = -10.0 (w = 10.0, clip.z = 0.5 -> depth = 0.05)
        // Cloud plane sits at depth = 0.12 (strictly between 0.25 and 0.05).
        // Using `vis_ndc`, `vis_rows`, `vis_bary` from `visbuffer.wgsl` with `clip_z / clip_w`
        // must match hardware rasterization bit-for-bit across every pixel.
        const SLANTED_TEST_WGSL: &str = r#"
fn slanted_clip(k: u32) -> vec4<f32> {
    if k == 0u { return vec4(-2.0, -2.0, 0.5, 2.0); }
    if k == 1u { return vec4(14.0, -10.0, 0.5, 10.0); }
    return vec4(-2.0, 10.0, 0.5, 2.0);
}

@vertex fn vs_hw_slanted(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return slanted_clip(i);
}

@fragment fn fs_hw_slanted(@builtin(position) clip: vec4<f32>) -> @location(0) vec4<f32> {
    return vec4(sample_improved_fog_background(clip), 1.0);
}

@vertex fn vs_vis_slanted(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let x = f32((i & 1u) << 2u) - 1.0;
    let y = f32((i & 2u) << 1u) - 1.0;
    return vec4(x, y, 0.0, 1.0);
}

@fragment fn fs_vis_slanted(@builtin(position) in_clip: vec4<f32>) -> @location(0) vec4<f32> {
    let v0 = slanted_clip(0u);
    let v1 = slanted_clip(1u);
    let v2 = slanted_clip(2u);
    let p = vis_ndc(in_clip.xy, vec2<f32>(16.0, 4.0));
    let rows = vis_rows(v0.xyw, v1.xyw, v2.xyw);
    let b = vis_bary(rows, p);
    let clip_z = b.x * v0.z + b.y * v1.z + b.z * v2.z;
    let clip_w = b.x * v0.w + b.y * v1.w + b.z * v2.w;
    let clip = vec4(in_clip.xy, clip_z / clip_w, 1.0);
    return vec4(sample_improved_fog_background(clip), 1.0);
}
"#;
        let source =
            crate::gfx::terrain_shader() + include_str!("../visbuffer.wgsl") + SLANTED_TEST_WGSL;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("visbuffer slanted clouds_behind test"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            ..Default::default()
        });
        let make_pipeline = |vs, fs| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(fs),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fs),
                    compilation_options: wgpu::PipelineCompilationOptions {
                        constants: &[
                            ("SPRITE_ARRAYS", 1.0),
                            ("SPRITE_SPLIT", 1.0),
                            ("HDR_WRITE_LIGHT", 0.0),
                        ],
                        ..Default::default()
                    },
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let hw_pipe = make_pipeline("vs_hw_slanted", "fs_hw_slanted");
        let vis_pipe = make_pipeline("vs_vis_slanted", "fs_vis_slanted");

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor::default());
        let sprite_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let sprite = sprite_tex.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let make_2d_sized = |w, h, color: wgpu::Color| {
            let t = device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let v = t.create_view(&Default::default());
            let mut enc = device.create_command_encoder(&Default::default());
            let _ = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &v,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(color),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            queue.submit([enc.finish()]);
            (t, v)
        };
        let (_lm_t, lightmap) = make_2d_sized(1, 1, wgpu::Color::WHITE);
        // Sky = blue (0, 0, 255), cloud = red (255, 0, 0, 255) at depth 0.12.
        let (_sky_t, sky_view) = make_2d_sized(width, height, wgpu::Color::BLUE);
        let (_cloud_t, cloud_view) = make_2d_sized(width, height, wgpu::Color::RED);
        let cloud_depth_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let cloud_depth_view = cloud_depth_tex.create_view(&Default::default());
        {
            let mut enc = device.create_command_encoder(&Default::default());
            let _ = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &cloud_depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.12),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            queue.submit([enc.finish()]);
        }

        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: std::mem::size_of::<crate::gfx::Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let g = test_globals_for_fog(true, true, false, [0.0, 0.0, 0.0, 1.0]);
        queue.write_buffer(&uniform, 0, bytemuck::bytes_of(&g));

        let group = crate::gfx::terrain_group(
            &device,
            "vis slanted test group",
            &layout,
            &uniform,
            &[
                sprite.clone(),
                sprite.clone(),
                sprite.clone(),
                sprite.clone(),
                sprite.clone(),
                sprite.clone(),
                sprite.clone(),
                sprite,
            ],
            &sampler,
            &lightmap,
            &sampler,
            &lightmap,
            [&sky_view, &cloud_view, &cloud_depth_view],
        );

        let render_row0 = |pipe: &wgpu::RenderPipeline| -> Vec<[u8; 4]> {
            let (out_t, out_v) = make_2d_sized(width, height, wgpu::Color::BLACK);
            let readback = device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: 256 * u64::from(height),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let mut enc = device.create_command_encoder(&Default::default());
            {
                let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: None,
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &out_v,
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                });
                pass.set_pipeline(pipe);
                pass.set_bind_group(0, &group, &[]);
                pass.draw(0..3, 0..1);
            }
            enc.copy_texture_to_buffer(
                out_t.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &readback,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(256),
                        rows_per_image: Some(height),
                    },
                },
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
            queue.submit([enc.finish()]);
            let slice = readback.slice(..);
            let (tx, rx) = std::sync::mpsc::channel();
            slice.map_async(wgpu::MapMode::Read, move |r| {
                let _ = tx.send(r);
            });
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
            rx.recv().unwrap().unwrap();
            let data = slice.get_mapped_range().unwrap();
            // Sample row 3 (bottom of viewport, covered across all x = 0..16 by the slanted triangle).
            let row = &data[3 * 256..3 * 256 + (width as usize) * 4];
            let pixels = row
                .chunks_exact(4)
                .map(|c| [c[0], c[1], c[2], c[3]])
                .collect();
            drop(data);
            readback.unmap();
            pixels
        };

        let hw_pixels = render_row0(&hw_pipe);
        let vis_pixels = render_row0(&vis_pipe);
        assert_eq!(
            vis_pixels, hw_pixels,
            "visbuffer clip_z/clip_w must match hardware rasterization for clouds_behind across slanted triangle"
        );
        // Near left side (depth ~0.25 >= 0.12) must see cloud behind (red);
        // far right side (depth ~0.05 < 0.12) must see sky only (blue).
        assert_eq!(
            vis_pixels[0],
            [255, 0, 0, 255],
            "near edge must blend cloud"
        );
        assert_eq!(
            vis_pixels[(width - 1) as usize],
            [0, 0, 255, 255],
            "far edge must blend sky only"
        );
    }
}
