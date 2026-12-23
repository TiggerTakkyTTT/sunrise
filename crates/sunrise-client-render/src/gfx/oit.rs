//! Improved transparency: vanilla 26.3's order-independent transparency
//! (`LevelRenderer.executeOit`). The translucent layer is drawn three times
//! against the opaque world's depth, without writing it, into targets the
//! next stage reads (`oit.wgsl` says what each holds), then a full-screen pass
//! composites the sum. With the option off none of this exists and the world
//! draws as before.

use super::oit_features::Features;
use glam::Mat4;

/// The depth bounds' clear: `LevelRenderer.DEPTH_BOUNDS_CLEAR_COLOR`.
const BOUNDS_CLEAR: wgpu::Color = wgpu::Color {
    r: -(f32::MAX as f64),
    g: 0.0,
    b: 0.0,
    a: 0.0,
};
const BOUNDS_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;
const COEFFICIENT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// The shader's bind group: `terrain.wgsl` holds groups 0 and 1.
const GROUP: u32 = 2;

/// `OitStage`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    DepthBounds,
    Transmittance,
    Accumulate,
}

impl Stage {
    /// `OitStage.values()`.
    pub const ALL: [Self; 3] = [Self::DepthBounds, Self::Transmittance, Self::Accumulate];
}

/// What the clouds' transmittance and accumulate passes sample (`CloudRenderer.renderOit`'s
/// `params`), and a pack's translucent world text in the same stages: the culled depth bounds and
/// the two transmittance targets, in that order; and which targets these are, a number made new
/// each time they are.
pub(crate) struct CloudSamples<'a> {
    pub generation: u64,
    pub views: [&'a wgpu::TextureView; 3],
}

/// A 2D float texture at `binding` and its matching sampler at `binding + 1`, both visible to
/// `visibility`.
pub(super) fn texture_sampler_layout(
    binding: u32,
    visibility: wgpu::ShaderStages,
    filterable: bool,
) -> [wgpu::BindGroupLayoutEntry; 2] {
    [
        wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: binding + 1,
            visibility,
            ty: wgpu::BindingType::Sampler(if filterable {
                wgpu::SamplerBindingType::Filtering
            } else {
                wgpu::SamplerBindingType::NonFiltering
            }),
            count: None,
        },
    ]
}

/// The layout of one stage sample (`OitRenderPassProvider.createTransmittancePass` /
/// `createAccumulatePass`): an unfilterable 2D float texture at `binding` and its
/// non-filtering sampler at `binding + 1`, both visible to `visibility`.
pub(super) fn sample_layout(
    binding: u32,
    visibility: wgpu::ShaderStages,
) -> [wgpu::BindGroupLayoutEntry; 2] {
    texture_sampler_layout(binding, visibility, false)
}

/// The group entries for `samplers` (`(binding, index into views)`): each view and `sampler`.
pub(super) fn sample_entries<'a>(
    samplers: &[(u32, usize)],
    views: &[&'a wgpu::TextureView; 3],
    sampler: &'a wgpu::Sampler,
) -> Vec<wgpu::BindGroupEntry<'a>> {
    (samplers.iter())
        .flat_map(|&(binding, i)| {
            [
                wgpu::BindGroupEntry {
                    binding,
                    resource: wgpu::BindingResource::TextureView(views[i]),
                },
                wgpu::BindGroupEntry {
                    binding: binding + 1,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ]
        })
        .collect()
}

/// What the device must support: max blending on 32-bit float targets.
///
/// `FLOAT32_BLENDABLE` is a Vulkan/WebGPU feature. wgpu's Metal adapter reports
/// it, but Metal's physical format features refuse blending on `Rgba32Float`.
/// Our device requests `TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES`, so
/// `create_render_pipeline` validates blend state against those physical
/// features and rejects OIT's depth-bounds pipeline at world load. Ask the
/// format, not just the feature bit.
pub fn features(adapter: &wgpu::Adapter) -> wgpu::Features {
    features_for(
        adapter.features(),
        adapter.get_texture_format_features(BOUNDS_FORMAT).flags,
    )
}

/// The feature bit alone is not enough: the depth-bounds target must actually
/// be blendable on this adapter. Kept separate so the decision is testable
/// without a GPU.
fn features_for(
    adapter_features: wgpu::Features,
    bounds_flags: wgpu::TextureFormatFeatureFlags,
) -> wgpu::Features {
    if bounds_flags.contains(wgpu::TextureFormatFeatureFlags::BLENDABLE) {
        adapter_features & wgpu::Features::FLOAT32_BLENDABLE
    } else {
        wgpu::Features::empty()
    }
}

pub fn supported(device: &wgpu::Device) -> bool {
    device
        .features()
        .contains(wgpu::Features::FLOAT32_BLENDABLE)
}

/// What a stage's pipelines write: `OIT_*_SNIPPET`'s colour targets.
pub(super) fn stage_targets(stage: Stage) -> Vec<Option<wgpu::ColorTargetState>> {
    let blend = |operation| wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::One,
        operation,
    };
    let target = |format, operation| {
        Some(wgpu::ColorTargetState {
            format,
            blend: Some(wgpu::BlendState {
                color: blend(operation),
                alpha: blend(operation),
            }),
            write_mask: wgpu::ColorWrites::ALL,
        })
    };
    let add = wgpu::BlendOperation::Add;
    match stage {
        Stage::DepthBounds => vec![target(BOUNDS_FORMAT, wgpu::BlendOperation::Max)],
        Stage::Transmittance => vec![
            target(COEFFICIENT_FORMAT, add),
            target(COEFFICIENT_FORMAT, add),
        ],
        Stage::Accumulate => vec![target(COEFFICIENT_FORMAT, add)],
    }
}

/// `ProjMat[2][2]` and `ProjMat[3][2]`: a device depth `d` is `y / (d + x)`
/// blocks along the view axis (`oit_linear_depth`).
fn projection_terms(projection: &Mat4) -> [f32; 2] {
    [projection.z_axis.z, projection.w_axis.z]
}

struct Targets {
    size: [u32; 2],
    /// Which targets these are ([`CloudSamples::generation`]).
    generation: u64,
    bounds: wgpu::Texture,
    culled: wgpu::Texture,
    views: Views,
    /// The uniform alone, with the culled bounds, with those and the
    /// coefficients, for the cull with the unculled bounds, and the composite.
    alone: wgpu::BindGroup,
    sampled: wgpu::BindGroup,
    accumulate: wgpu::BindGroup,
    cull: wgpu::BindGroup,
    composite: wgpu::BindGroup,
    /// The depth the terrain's stages test against while a water mask is
    /// drawn (a copy of the world's, plus the masks).
    terrain_depth: Option<Depth>,
    /// Vanilla 26.4 offscreen cloud color/depth target (`LevelRenderer.targets.clouds`),
    /// rendered with the classic cloud pipeline and composited into OIT via `blit_clouds`.
    _clouds_color: wgpu::Texture,
    clouds_color_view: wgpu::TextureView,
    clouds_depth: Depth,
    clouds_blit_group: wgpu::BindGroup,
}

struct Depth {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
}

impl Depth {
    fn new(device: &wgpu::Device, label: &str, size: [u32; 2]) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: extent(size),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        Self {
            view: texture.create_view(&Default::default()),
            texture,
        }
    }
}

fn extent(size: [u32; 2]) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width: size[0].max(1),
        height: size[1].max(1),
        depth_or_array_layers: 1,
    }
}

/// What the translucent layer's other drawers add to a frame: each draws with
/// a pipeline per stage where it has one.
#[derive(Default)]
pub struct Extras<'a> {
    /// `executeOitWaterMask`: the boats' water patches, depth only.
    pub water_mask: Option<&'a dyn Fn(&mut wgpu::RenderPass<'_>)>,
    /// Vanilla 26.4 `LevelRenderer.blitClouds`: whether the offscreen cloud
    /// color/depth target has clouds to composite into each OIT stage.
    pub blit_clouds: bool,
    /// "Features, World Border, Weather": draws what the entity, weather and
    /// border shaders put after the opaque world, with `Oit::features`'s
    /// pipelines of the stage.
    pub features: Option<&'a mut dyn FnMut(&mut wgpu::RenderPass<'_>, Stage)>,
}

struct Views {
    bounds: wgpu::TextureView,
    culled: wgpu::TextureView,
    coefficients: [wgpu::TextureView; 2],
    accumulated: wgpu::TextureView,
}

pub struct Oit {
    format: wgpu::TextureFormat,
    uniform: wgpu::Buffer,
    /// Layouts of the groups at `GROUP`: the uniform; with the bounds; with the
    /// coefficients; and with the accumulation too.
    layouts: [wgpu::BindGroupLayout; 4],
    clouds_blit_layout: wgpu::BindGroupLayout,
    /// One per `Stage`.
    terrain: [wgpu::RenderPipeline; 3],
    /// The terrain's flat section draws (`Flat`), where the device has them.
    flat: Option<[wgpu::RenderPipeline; 3]>,
    features: Features,
    /// Vanilla 26.4 `RenderPipelines.blitClouds(stage)`: one full-screen pipeline per `Stage`.
    blit_clouds: [wgpu::RenderPipeline; 3],
    cull: wgpu::RenderPipeline,
    composite: wgpu::RenderPipeline,
    targets: Option<Targets>,
    /// Targets made so far.
    made: u64,
}

impl Oit {
    /// `terrain`: the terrain bind group layout that `vs_terrain` reads,
    /// `flat` the flat draws' second group, `features` the entity, weather
    /// and world border layouts,
    /// `sprites` the terrain's override constants, `format` the world target's.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        device: &wgpu::Device,
        terrain: &wgpu::BindGroupLayout,
        flat: Option<&wgpu::BindGroupLayout>,
        features: [&wgpu::BindGroupLayout; 3],
        sprites: [f64; 2],
        format: wgpu::TextureFormat,
    ) -> Self {
        let instance = wgpu::vertex_attr_array![5=>Float32x4];
        let buffers = [
            Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<super::TerrainVertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &super::TERRAIN_ATTRIBUTES,
            }),
            Some(wgpu::VertexBufferLayout {
                array_stride: 16,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &instance,
            }),
        ];
        let buffers = &buffers[..];
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Improved transparency"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let entry = |binding: u32, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        let texture = |binding| {
            entry(
                binding,
                wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
            )
        };
        let depth_texture = |binding| {
            entry(
                binding,
                wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Depth,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
            )
        };
        let params = entry(
            0,
            wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
        );
        let layout = |label, entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries,
            })
        };
        let layouts = [
            layout("Improved transparency", &[params]),
            layout("Improved transparency bounds", &[params, texture(1)]),
            layout(
                "Improved transparency coefficients",
                &[params, texture(1), texture(2), texture(3)],
            ),
            layout(
                "Improved transparency composite",
                &[params, texture(1), texture(2), texture(3), texture(4)],
            ),
        ];
        let clouds_blit_layout = layout(
            "Improved transparency blit clouds",
            &[texture(0), depth_texture(1)],
        );
        let pipeline_layout = |first: Option<&wgpu::BindGroupLayout>, group: usize| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Improved transparency"),
                bind_group_layouts: &[first, None, Some(&layouts[group])],
                ..Default::default()
            })
        };
        let constants = [
            ("SPRITE_ARRAYS", sprites[0]),
            ("SPRITE_SPLIT", sprites[1]),
            (
                "HDR_WRITE_LIGHT",
                f64::from(u8::from(format == super::LINEAR_FRAME)),
            ),
        ];
        let add = wgpu::BlendOperation::Add;
        let depth = |write| {
            Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(write),
                depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
                stencil: Default::default(),
                bias: Default::default(),
            })
        };
        // Compile terrain, full-screen (cull/composite/blit_clouds), and feature pipelines in
        // parallel across CPU threads to minimize runtime toggle latency.
        let (terrain_pipelines, flat_pipelines, cull, composite, blit_clouds, features) =
            std::thread::scope(|scope| {
                let terrain_handle = scope.spawn(|| {
                    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                        label: Some("Sunrise improved transparency"),
                        source: wgpu::ShaderSource::Wgsl(
                            (super::terrain_shader()
                                + include_str!("../oit.wgsl")
                                + include_str!("../oit_world.wgsl"))
                            .into(),
                        ),
                    });
                    let pipeline = |label,
                                    layout: &wgpu::PipelineLayout,
                                    vertex: &str,
                                    fragment: &str,
                                    buffers: &[Option<wgpu::VertexBufferLayout<'_>>],
                                    targets: &[Option<wgpu::ColorTargetState>],
                                    depth_stencil| {
                        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                            label: Some(label),
                            layout: Some(layout),
                            vertex: wgpu::VertexState {
                                module: &shader,
                                entry_point: Some(vertex),
                                compilation_options: wgpu::PipelineCompilationOptions {
                                    constants: &constants,
                                    ..Default::default()
                                },
                                buffers,
                            },
                            primitive: wgpu::PrimitiveState {
                                cull_mode: vertex
                                    .starts_with("vs_terrain")
                                    .then_some(wgpu::Face::Back),
                                ..Default::default()
                            },
                            depth_stencil,
                            multisample: Default::default(),
                            fragment: Some(wgpu::FragmentState {
                                module: &shader,
                                entry_point: Some(fragment),
                                compilation_options: wgpu::PipelineCompilationOptions {
                                    constants: &constants,
                                    ..Default::default()
                                },
                                targets,
                            }),
                            multiview_mask: None,
                            cache: None,
                        })
                    };
                    let terrain_pipeline = |label, fragment, stage| {
                        pipeline(
                            label,
                            &pipeline_layout(Some(terrain), stage as usize),
                            "vs_terrain",
                            fragment,
                            buffers,
                            &stage_targets(stage),
                            depth(false),
                        )
                    };
                    let terrain_pipelines = [
                        terrain_pipeline("OIT depth bounds", "fs_oit_bounds", Stage::DepthBounds),
                        terrain_pipeline(
                            "OIT transmittance",
                            "fs_oit_transmittance",
                            Stage::Transmittance,
                        ),
                        terrain_pipeline("OIT accumulate", "fs_oit_accumulate", Stage::Accumulate),
                    ];
                    let flat_pipelines = flat.map(|draw| {
                        let flat_buffers = &buffers[..1];
                        [
                            (
                                "OIT depth bounds (flat)",
                                "fs_oit_bounds",
                                Stage::DepthBounds,
                            ),
                            (
                                "OIT transmittance (flat)",
                                "fs_oit_transmittance",
                                Stage::Transmittance,
                            ),
                            (
                                "OIT accumulate (flat)",
                                "fs_oit_accumulate",
                                Stage::Accumulate,
                            ),
                        ]
                        .map(|(label, fragment, stage)| {
                            let layout =
                                device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                                    label: Some("Improved transparency flat terrain"),
                                    bind_group_layouts: &[
                                        Some(terrain),
                                        Some(draw),
                                        Some(&layouts[stage as usize]),
                                    ],
                                    ..Default::default()
                                });
                            pipeline(
                                label,
                                &layout,
                                "vs_terrain_flat",
                                fragment,
                                flat_buffers,
                                &stage_targets(stage),
                                depth(false),
                            )
                        })
                    });
                    (terrain_pipelines, flat_pipelines)
                });
                let fullscreen_handle = scope.spawn(|| {
                    let fs_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                        label: Some("Sunrise improved transparency full-screen"),
                        source: wgpu::ShaderSource::Wgsl(
                            (include_str!("../oit.wgsl").to_owned()
                                + include_str!("../oit_fullscreen.wgsl"))
                            .into(),
                        ),
                    });
                    let fs_pipeline = |label,
                                       layout: &wgpu::PipelineLayout,
                                       fragment: &str,
                                       targets: &[Option<wgpu::ColorTargetState>],
                                       depth_stencil| {
                        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                            label: Some(label),
                            layout: Some(layout),
                            vertex: wgpu::VertexState {
                                module: &fs_shader,
                                entry_point: Some("vs_oit_fullscreen"),
                                compilation_options: Default::default(),
                                buffers: &[],
                            },
                            primitive: Default::default(),
                            depth_stencil,
                            multisample: Default::default(),
                            fragment: Some(wgpu::FragmentState {
                                module: &fs_shader,
                                entry_point: Some(fragment),
                                compilation_options: Default::default(),
                                targets,
                            }),
                            multiview_mask: None,
                            cache: None,
                        })
                    };
                    let replace = |format| {
                        Some(wgpu::ColorTargetState {
                            format,
                            blend: None,
                            write_mask: wgpu::ColorWrites::ALL,
                        })
                    };
                    let cull = fs_pipeline(
                        "OIT cull depth bounds",
                        &pipeline_layout(None, 1),
                        "fs_oit_cull",
                        &[replace(BOUNDS_FORMAT)],
                        depth(true),
                    );
                    let premultiplied = wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::One,
                        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                        operation: add,
                    };
                    let composite = fs_pipeline(
                        "OIT composite",
                        &pipeline_layout(None, 3),
                        "fs_oit_composite",
                        &[Some(wgpu::ColorTargetState {
                            format,
                            blend: Some(wgpu::BlendState {
                                color: premultiplied,
                                alpha: premultiplied,
                            }),
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                        Some(wgpu::DepthStencilState {
                            format: wgpu::TextureFormat::Depth32Float,
                            depth_write_enabled: Some(true),
                            depth_compare: Some(wgpu::CompareFunction::Always),
                            stencil: Default::default(),
                            bias: Default::default(),
                        }),
                    );
                    let blit_stage = |label, fragment, stage: Stage| {
                        fs_pipeline(
                            label,
                            &pipeline_layout(Some(&clouds_blit_layout), stage as usize),
                            fragment,
                            &stage_targets(stage),
                            depth(false),
                        )
                    };
                    let blit_clouds = [
                        blit_stage(
                            "OIT blit clouds depth bounds",
                            "fs_oit_blit_clouds_bounds",
                            Stage::DepthBounds,
                        ),
                        blit_stage(
                            "OIT blit clouds transmittance",
                            "fs_oit_blit_clouds_transmittance",
                            Stage::Transmittance,
                        ),
                        blit_stage(
                            "OIT blit clouds accumulate",
                            "fs_oit_blit_clouds_accumulate",
                            Stage::Accumulate,
                        ),
                    ];
                    (cull, composite, blit_clouds)
                });
                let features = Features::new(
                    device,
                    &layouts,
                    features[0],
                    features[1],
                    features[2],
                    format,
                );
                let (terrain_pipelines, flat_pipelines) =
                    terrain_handle.join().expect("OIT terrain pipelines");
                let (cull, composite, blit_clouds) =
                    fullscreen_handle.join().expect("OIT fullscreen pipelines");
                (
                    terrain_pipelines,
                    flat_pipelines,
                    cull,
                    composite,
                    blit_clouds,
                    features,
                )
            });
        Self {
            format,
            uniform,
            layouts,
            clouds_blit_layout,
            terrain: terrain_pipelines,
            flat: flat_pipelines,
            features,
            blit_clouds,
            cull,
            composite,
            targets: None,
            made: 0,
        }
    }

    /// The pipeline the terrain's translucent layer draws with in `stage`.
    pub fn terrain(&self, stage: Stage) -> &wgpu::RenderPipeline {
        &self.terrain[stage as usize]
    }

    /// The pipeline the terrain's translucent layer draws with in `stage`
    /// as flat section draws, where they run.
    pub fn flat(&self, stage: Stage) -> Option<&wgpu::RenderPipeline> {
        self.flat.as_ref().map(|f| &f[stage as usize])
    }

    pub fn features(&self) -> &Features {
        &self.features
    }

    /// Whether the 26.4 `blit_clouds` composition pipelines are active.
    #[cfg(test)]
    pub fn has_blit_clouds(&self) -> bool {
        self.blit_clouds.len() == 3
    }

    /// The offscreen cloud color and depth targets (`LevelRenderer.targets.clouds`) once
    /// [`Oit::prepare`] has sized the targets.
    pub fn clouds_target(&self) -> Option<(&wgpu::TextureView, &wgpu::TextureView)> {
        let t = self.targets.as_ref()?;
        Some((&t.clouds_color_view, &t.clouds_depth.view))
    }

    /// Generation of the current OIT targets (increments whenever targets are reallocated).
    pub fn targets_generation(&self) -> Option<u64> {
        self.targets.as_ref().map(|t| t.generation)
    }

    /// What a pack's translucent world text (`OIT_TEXT`) and mod OIT pipelines sample, once
    /// [`Oit::prepare`] made the targets.
    pub(super) fn cloud_samples(&self) -> Option<CloudSamples<'_>> {
        let t = self.targets.as_ref()?;
        let [c0, c1] = &t.views.coefficients;
        Some(CloudSamples {
            generation: t.generation,
            views: [&t.views.culled, c0, c1],
        })
    }

    pub(super) fn stage_layouts(&self) -> &[wgpu::BindGroupLayout; 4] {
        &self.layouts
    }

    /// Sizes the targets to the world's and writes this frame's projection.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        size: [u32; 2],
        projection: &Mat4,
        wants_mask: bool,
    ) {
        queue.write_buffer(
            &self.uniform,
            0,
            bytemuck::cast_slice(&[projection_terms(projection), [0.0; 2]].concat()),
        );
        if let Some(t) = self.targets.as_mut().filter(|t| t.size == size) {
            if wants_mask && t.terrain_depth.is_none() {
                t.terrain_depth = Some(Depth::new(device, "OIT terrain depth", size));
            }
            return;
        }
        let make = |label, format, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: extent(size),
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let attachment =
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        let bounds = make(
            "OIT depth bounds",
            BOUNDS_FORMAT,
            attachment | wgpu::TextureUsages::COPY_SRC,
        );
        let culled = make(
            "OIT culled depth bounds",
            BOUNDS_FORMAT,
            attachment | wgpu::TextureUsages::COPY_DST,
        );
        let coefficients =
            [0, 1].map(|_| make("OIT transmittance", COEFFICIENT_FORMAT, attachment));
        let accumulated = make("OIT accumulate", COEFFICIENT_FORMAT, attachment);
        let clouds_color = make("OIT clouds color", self.format, attachment);
        let clouds_color_view = clouds_color.create_view(&Default::default());
        let clouds_depth = Depth::new(device, "OIT clouds depth", size);
        let clouds_blit_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Improved transparency blit clouds"),
            layout: &self.clouds_blit_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&clouds_color_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&clouds_depth.view),
                },
            ],
        });
        let views = Views {
            bounds: bounds.create_view(&Default::default()),
            culled: culled.create_view(&Default::default()),
            coefficients: coefficients.map(|t| t.create_view(&Default::default())),
            accumulated: accumulated.create_view(&Default::default()),
        };
        let group = |layout: &wgpu::BindGroupLayout, views: &[&wgpu::TextureView]| {
            let mut entries = vec![wgpu::BindGroupEntry {
                binding: 0,
                resource: self.uniform.as_entire_binding(),
            }];
            entries.extend(views.iter().enumerate().map(|(i, v)| wgpu::BindGroupEntry {
                binding: i as u32 + 1,
                resource: wgpu::BindingResource::TextureView(v),
            }));
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Improved transparency"),
                layout,
                entries: &entries,
            })
        };
        let [c0, c1] = &views.coefficients;
        self.made += 1;
        self.targets = Some(Targets {
            size,
            generation: self.made,
            alone: group(&self.layouts[0], &[]),
            sampled: group(&self.layouts[1], &[&views.culled]),
            accumulate: group(&self.layouts[2], &[&views.culled, c0, c1]),
            cull: group(&self.layouts[1], &[&views.bounds]),
            composite: group(
                &self.layouts[3],
                &[&views.bounds, c0, c1, &views.accumulated],
            ),
            terrain_depth: wants_mask.then(|| Depth::new(device, "OIT terrain depth", size)),
            _clouds_color: clouds_color,
            clouds_color_view,
            clouds_depth,
            clouds_blit_group,
            bounds,
            culled,
            views,
        });
    }

    /// `LevelRenderer.executeOit`: `draw` records the terrain's translucent
    /// layer into each stage's pass with that stage's pipeline, `extras` the
    /// water masks and clouds, then the composite goes over `color`. `depth`
    /// is the opaque world's: the stages only read it; the cull and the
    /// composite write it.
    pub fn run(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        draw: &dyn Fn(&mut wgpu::RenderPass<'_>, Stage),
        extras: &mut Extras<'_>,
        mut timing: Option<&mut super::pack_timing::PassTiming>,
    ) {
        let Some(t) = &self.targets else { return };
        let attachment = |view, load| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load,
                    store: wgpu::StoreOp::Store,
                },
            })
        };
        let clear = wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT);
        let load = wgpu::LoadOp::Load;
        let read_only = |view| {
            Some(wgpu::RenderPassDepthStencilAttachment {
                view,
                depth_ops: None,
                stencil_ops: None,
            })
        };
        let water_mask = extras.water_mask.zip(t.terrain_depth.as_ref());
        if let Some((mask, _)) = water_mask {
            self.execute_water_mask(encoder, t, color, depth, mask, timing.as_deref_mut());
        }
        let terrain_depth = water_mask.map_or(depth, |(_, d)| &d.view);
        let [c0, c1] = &t.views.coefficients;
        for (stage, label, group, first, then) in [
            (
                Stage::DepthBounds,
                "OIT depth bounds",
                &t.alone,
                vec![attachment(
                    &t.views.bounds,
                    wgpu::LoadOp::Clear(BOUNDS_CLEAR),
                )],
                // Vanilla 26.4 `LevelRenderer.executeOit`: `blitClouds` runs before
                // `OIT_DEPTH_BOUNDS_CULL`, joining `bounds` directly.
                vec![attachment(&t.views.bounds, load)],
            ),
            (
                Stage::Transmittance,
                "OIT transmittance",
                &t.sampled,
                vec![attachment(c0, clear), attachment(c1, clear)],
                vec![attachment(c0, load), attachment(c1, load)],
            ),
            (
                Stage::Accumulate,
                "OIT accumulate",
                &t.accumulate,
                vec![attachment(&t.views.accumulated, clear)],
                vec![attachment(&t.views.accumulated, load)],
            ),
        ] {
            {
                let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some(label),
                    timestamp_writes: timing.as_deref_mut().and_then(|t| t.writes(label)),
                    color_attachments: &first,
                    depth_stencil_attachment: read_only(terrain_depth),
                    ..Default::default()
                });
                let pixels = super::pixel_count(terrain_depth);
                let mut pass =
                    super::pack_timing::counted(timing.as_deref_mut(), pass, pixels, label);
                pass.set_bind_group(GROUP, group, &[]);
                draw(&mut pass, stage);
            }
            if let Some(features) = extras.features.as_deref_mut() {
                // Over the world's own depth, even where a water mask patched
                // the terrain's: the masks only hide water.
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some(label),
                    timestamp_writes: timing.as_deref_mut().and_then(|t| t.writes("OIT features")),
                    color_attachments: &then,
                    depth_stencil_attachment: read_only(depth),
                    ..Default::default()
                });
                pass.set_bind_group(GROUP, group, &[]);
                features(&mut pass, stage);
            }
            if extras.blit_clouds {
                self.execute_blit_clouds(
                    encoder,
                    t,
                    stage,
                    depth,
                    (label, group, &then),
                    timing.as_deref_mut(),
                );
            }
            if stage == Stage::DepthBounds {
                self.execute_depth_bounds_cull(encoder, t, depth, timing.as_deref_mut());
            }
            if stage == Stage::DepthBounds
                && let Some((mask, _)) = water_mask
            {
                self.execute_water_mask(encoder, t, color, depth, mask, timing.as_deref_mut());
            }
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("OIT composite"),
            timestamp_writes: timing.and_then(|t| t.writes("OIT composite")),
            color_attachments: &[attachment(color, wgpu::LoadOp::Load)],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_pipeline(&self.composite);
        pass.set_bind_group(GROUP, &t.composite, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Vanilla 26.4 `LevelRenderer.blitClouds`: composites the offscreen cloud color/depth
    /// target into the active OIT stage, depth-tested against the opaque world depth.
    fn execute_blit_clouds(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        t: &Targets,
        stage: Stage,
        depth: &wgpu::TextureView,
        (label, group, targets): (
            &str,
            &wgpu::BindGroup,
            &[Option<wgpu::RenderPassColorAttachment<'_>>],
        ),
        timing: Option<&mut super::pack_timing::PassTiming>,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(label),
            timestamp_writes: timing.and_then(|t| t.writes("OIT blit clouds")),
            color_attachments: targets,
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: None,
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_pipeline(&self.blit_clouds[stage as usize]);
        pass.set_bind_group(0, &t.clouds_blit_group, &[]);
        pass.set_bind_group(GROUP, group, &[]);
        pass.draw(0..3, 0..1);
    }

    /// `LevelRenderer.executeOitWaterMask`: the terrain's depth is the world's
    /// again, with the boats' water patches on top.
    fn execute_water_mask(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        t: &Targets,
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        mask: &dyn Fn(&mut wgpu::RenderPass<'_>),
        timing: Option<&mut super::pack_timing::PassTiming>,
    ) {
        let Some(terrain) = &t.terrain_depth else {
            return;
        };
        encoder.copy_texture_to_texture(
            depth.texture().as_image_copy(),
            terrain.texture.as_image_copy(),
            extent(t.size),
        );
        // The mask pipeline writes depth only but has a colour target.
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("OIT water mask"),
            timestamp_writes: timing.and_then(|t| t.writes("OIT water mask")),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &terrain.view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        mask(&mut pass);
    }

    /// `LevelRenderer.executeDepthBoundsCull`: the bounds are copied, then where
    /// the nearest fully opaque see-through fragment is in front of the world,
    /// the far bound stops there and its depth replaces the world's.
    fn execute_depth_bounds_cull(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        t: &Targets,
        depth: &wgpu::TextureView,
        timing: Option<&mut super::pack_timing::PassTiming>,
    ) {
        encoder.copy_texture_to_texture(
            t.bounds.as_image_copy(),
            t.culled.as_image_copy(),
            wgpu::Extent3d {
                width: t.size[0].max(1),
                height: t.size[1].max(1),
                depth_or_array_layers: 1,
            },
        );
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("OIT cull depth bounds"),
            timestamp_writes: timing.and_then(|t| t.writes("OIT cull depth bounds")),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &t.views.culled,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_pipeline(&self.cull);
        pass.set_bind_group(GROUP, &t.cull, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Metal reports `FLOAT32_BLENDABLE` but its physical `Rgba32Float`
    /// features are not `BLENDABLE`. Requesting the feature there made OIT
    /// build an invalid depth-bounds pipeline at world load
    /// (`crash-2026-11-12_22.06.31-client.txt`).
    #[test]
    fn a_reported_feature_does_not_enable_oit_without_blendable_bounds() {
        let reported = wgpu::Features::FLOAT32_BLENDABLE;
        assert_eq!(
            features_for(reported, wgpu::TextureFormatFeatureFlags::empty()),
            wgpu::Features::empty()
        );
        assert_eq!(
            features_for(reported, wgpu::TextureFormatFeatureFlags::BLENDABLE),
            wgpu::Features::FLOAT32_BLENDABLE
        );
    }

    #[test]
    fn blendable_bounds_without_the_feature_request_nothing() {
        assert_eq!(
            features_for(
                wgpu::Features::empty(),
                wgpu::TextureFormatFeatureFlags::BLENDABLE
            ),
            wgpu::Features::empty()
        );
    }

    fn validate(source: &str, entries: &[&str]) {
        let module = naga::front::wgsl::parse_str(source).unwrap();
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .unwrap();
        for entry in entries {
            assert!(
                module.entry_points.iter().any(|e| e.name == *entry),
                "{entry}"
            );
        }
    }

    #[test]
    fn the_terrain_shader_validates() {
        validate(
            &(crate::gfx::terrain_shader()
                + include_str!("../oit.wgsl")
                + include_str!("../oit_world.wgsl")),
            &["fs_oit_bounds", "fs_oit_transmittance", "fs_oit_accumulate"],
        );
    }

    #[test]
    fn the_fullscreen_shader_validates() {
        validate(
            &(include_str!("../oit.wgsl").to_owned() + include_str!("../oit_fullscreen.wgsl")),
            &[
                "vs_oit_fullscreen",
                "fs_oit_cull",
                "fs_oit_composite",
                "fs_oit_blit_clouds_bounds",
                "fs_oit_blit_clouds_transmittance",
                "fs_oit_blit_clouds_accumulate",
            ],
        );
    }

    #[test]
    fn the_cloud_shader_validates() {
        validate(
            &(super::super::entity_shader()
                + include_str!("../oit.wgsl")
                + include_str!("../oit_clouds.wgsl")),
            &[
                "fs_oit_cloud_bounds",
                "fs_oit_cloud_transmittance",
                "fs_oit_cloud_accumulate",
            ],
        );
        validate(
            include_str!("../clouds_gpu.wgsl"),
            &[
                "cloud_count",
                "cloud_scan",
                "cloud_emit",
                "cloud_expand_pack",
            ],
        );
        validate(
            &(super::super::entity_shader() + include_str!("../clouds_gpu_draw.wgsl")),
            &[
                "vs_cloud_gpu_plain",
                "vs_cloud_gpu_oit",
                "fs_cloud_plain",
                "fs_hdr_cloud_mark_plain",
            ],
        );
        validate(
            &(super::super::entity_shader()
                + include_str!("../oit.wgsl")
                + include_str!("../oit_clouds.wgsl")
                + include_str!("../clouds_gpu_draw.wgsl")),
            &[
                "vs_cloud_gpu_oit",
                "fs_oit_cloud_bounds",
                "fs_oit_cloud_transmittance",
                "fs_oit_cloud_accumulate",
            ],
        );
    }

    #[test]
    fn the_feature_shaders_validate() {
        let stages = |name: &str| {
            ["bounds", "transmittance", "accumulate"].map(|s| format!("fs_oit_{name}_{s}"))
        };
        let entity = ["entity", "shadow", "weather", "swirl"]
            .map(stages)
            .concat();
        validate(
            &(super::super::entity_shader()
                + include_str!("../oit.wgsl")
                + include_str!("../oit_features.wgsl")),
            &entity.iter().map(String::as_str).collect::<Vec<_>>(),
        );
        let border = stages("border");
        validate(
            &(super::super::border_shader()
                + include_str!("../oit.wgsl")
                + include_str!("../oit_border.wgsl")),
            &border.iter().map(String::as_str).collect::<Vec<_>>(),
        );
    }

    #[test]
    fn a_device_depth_gives_the_distance_along_the_view_axis() {
        // The world's reversed-Z projection: near plane at depth 1.
        let projection = super::super::world_projection(70.0, 16.0 / 9.0, 512.0);
        let [x, y] = projection_terms(&projection);
        for distance in [0.1_f32, 1.0, 7.5, 64.0, 500.0] {
            let clip = projection * glam::Vec4::new(0.0, 0.0, -distance, 1.0);
            let device = clip.z / clip.w;
            let linear = y / (device + x);
            assert!(
                (linear - distance).abs() < distance * 2e-3,
                "{distance}: {linear}"
            );
        }
    }

    fn test_oit_layouts(device: &wgpu::Device) -> [wgpu::BindGroupLayout; 4] {
        let uniform = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let sampler = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        };
        let tex_2d = |binding, filterable| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable },
                multisampled: false,
                view_dimension: wgpu::TextureViewDimension::D2,
            },
            count: None,
        };
        let tex_array = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                multisampled: false,
                view_dimension: wgpu::TextureViewDimension::D2Array,
            },
            count: None,
        };
        let depth_2d = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Depth,
                multisampled: false,
                view_dimension: wgpu::TextureViewDimension::D2,
            },
            count: None,
        };

        let terrain = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("test oit terrain"),
            entries: &[
                uniform(0),
                tex_array(1),
                sampler(2),
                tex_2d(3, true),
                sampler(4),
                tex_array(5),
                tex_array(6),
                tex_array(7),
                tex_array(8),
                tex_array(9),
                tex_array(10),
                tex_array(11),
                tex_2d(12, true),
                tex_2d(13, false),
                tex_2d(14, false),
                depth_2d(15),
            ],
        });
        let entity = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("test oit entity"),
            entries: &[
                uniform(0),
                tex_2d(1, true),
                sampler(2),
                tex_2d(3, true),
                sampler(4),
                tex_2d(5, true),
                sampler(6),
                tex_2d(7, true),
            ],
        });
        let weather = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("test oit weather"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let border = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("test oit border"),
            entries: &[uniform(0), tex_2d(1, true), sampler(2), uniform(3)],
        });
        [terrain, entity, weather, border]
    }

    /// Measures `Oit::new` cold-enable wall-clock latency on the local GPU (Apple Metal / Vulkan),
    /// verifying parallel pipeline compilation eliminates the prior 15–30 s stall (`#8185`).
    #[test]
    fn oit_cold_enable_completes_rapidly() {
        let _gpu = crate::gfx::test_gpu::lock();
        let Some((device, _queue)) = crate::gfx::test_gpu::oit_device() else {
            return;
        };
        let [terrain, entity, weather, border] = test_oit_layouts(&device);
        let start = std::time::Instant::now();
        let oit = Oit::new(
            &device,
            &terrain,
            None,
            [&entity, &weather, &border],
            [1.0, 1.0],
            wgpu::TextureFormat::Rgba8Unorm,
        );
        let elapsed = start.elapsed();
        eprintln!(
            "Oit::new cold-enable elapsed: {:.1} ms",
            elapsed.as_secs_f64() * 1000.0
        );
        assert!(oit.has_blit_clouds());
        assert!(
            elapsed < std::time::Duration::from_secs(5),
            "Oit::new cold-enable took {:.2}s (expected < 5s without 15-30s Metal stall)",
            elapsed.as_secs_f64()
        );
    }

    /// Verifies 26.4 `blit_clouds` composes an ordinary custom `clouds.fsh`/`clouds.vsh` resource
    /// pack (with no `OIT_*` shader code) through OIT's depth-bounds, transmittance bins, and
    /// accumulate stages, respecting opaque world depth (`#8185`).
    #[test]
    fn blit_clouds_composes_ordinary_custom_cloud_pack_with_depth_bins() {
        let _gpu = crate::gfx::test_gpu::lock();
        let Some((device, queue)) = crate::gfx::test_gpu::oit_device() else {
            return;
        };
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let [terrain, entity, weather, border] = test_oit_layouts(&device);
        let mut oit = Oit::new(
            &device,
            &terrain,
            None,
            [&entity, &weather, &border],
            [1.0, 1.0],
            format,
        );
        let size = [4u32, 4u32];
        let projection = super::super::world_projection(70.0, 1.0, 256.0);
        oit.prepare(&device, &queue, size, &projection, false);

        // Ordinary custom resource pack `clouds.vsh`/`clouds.fsh` (NO `OIT_*` code):
        // draws a semi-transparent magenta cloud (1.0, 0.0, 1.0, 0.5) at reversed-Z depth 0.5.
        const CUSTOM_VSH: &str = "#version 330\n\
            layout(std140) uniform CloudInfo {\n\
                vec4 CloudColor;\n\
                vec3 CloudOffset;\n\
                vec3 CellSize;\n\
            };\n\
            uniform isamplerBuffer CloudFaces;\n\
            void main() {\n\
                if (gl_VertexIndex >= 4) {\n\
                    gl_Position = vec4(2.0, 2.0, 2.0, 1.0);\n\
                    return;\n\
                }\n\
                int corner = gl_VertexIndex % 4;\n\
                vec2 xy = vec2(corner == 1 || corner == 2 ? -1.0 : 1.0, corner >= 2 ? 1.0 : -1.0);\n\
                gl_Position = vec4(xy, 0.5, 1.0);\n\
            }\n";
        const CUSTOM_FSH: &str = "#version 330\n\
            layout(location = 0) out vec4 fragColor;\n\
            void main() {\n\
                fragColor = vec4(1.0, 0.0, 1.0, 0.5);\n\
            }\n";

        let program = crate::core_shader::translate_core_with(
            CUSTOM_VSH,
            CUSTOM_FSH,
            &[],
            &|_| None,
            &crate::gfx::core_clouds::GLUE,
            &|b| b == "CloudInfo" || b == "CloudFaces",
        )
        .expect("ordinary custom clouds shader translates");
        let mut core_clouds =
            crate::gfx::core_clouds::CoreClouds::new(&device, format, (Some(&program), None))
                .expect("classic CoreClouds pipeline");
        assert!(core_clouds.classic());

        let cloud_tex = (1u32, 1u32, vec![true]);
        let input = crate::clouds::Input {
            texture: &cloud_tex,
            uv: [0.0; 2],
            camera: glam::DVec3::new(0.0, f64::from(crate::clouds::CLOUD_HEIGHT) + 2.0, -3.96),
            time: 0,
            partial_tick: 0.0,
            range: 1,
            fast: true,
            color: [1.0, 1.0, 1.0, 1.0],
            height: crate::clouds::CLOUD_HEIGHT,
        };
        let vanilla_block = [0u8; 1024];
        let mut uploads = crate::gfx::upload::Uploads::new(&device);
        let mut prep_enc = device.create_command_encoder(&Default::default());
        let quads = core_clouds
            .prepare(&device, &mut uploads, &mut prep_enc, &vanilla_block, &input)
            .expect("prepare cloud faces");
        assert!(quads > 0);
        uploads.finish(&prep_enc);
        queue.submit([prep_enc.finish()]);
        let indices = crate::gfx::Renderer::quad_indices(&device, quads.max(1));

        let world_color = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("test oit world color"),
            size: extent(size),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let world_color_view = world_color.create_view(&Default::default());
        let world_depth = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("test oit world depth"),
            size: extent(size),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let world_depth_view = world_depth.create_view(&Default::default());
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 256 * u64::from(size[1]),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let run_and_sample = |oit: &Oit, bg_color: wgpu::Color, opaque_depth: f32| -> [u8; 4] {
            let mut enc = device.create_command_encoder(&Default::default());
            // 1. Render custom cloud pack into OIT offscreen cloud target.
            let (clouds_color, clouds_depth) = oit.clouds_target().expect("clouds target");
            {
                let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("test offscreen custom clouds"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: clouds_color,
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: clouds_depth,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(0.0),
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    ..Default::default()
                });
                core_clouds.draw(&mut pass, false, &indices);
            }
            // 2. Clear world color & opaque depth.
            {
                let _ = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("test world clear"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &world_color_view,
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(bg_color),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &world_depth_view,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(opaque_depth),
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    ..Default::default()
                });
            }
            // 3. Execute OIT with `blit_clouds: true`.
            let mut extras = Extras {
                water_mask: None,
                blit_clouds: true,
                features: None,
            };
            oit.run(
                &mut enc,
                &world_color_view,
                &world_depth_view,
                &|_, _| {},
                &mut extras,
                None,
            );
            enc.copy_texture_to_buffer(
                world_color.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &readback,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(256),
                        rows_per_image: Some(size[1]),
                    },
                },
                extent(size),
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
                [data[0], data[1], data[2], data[3]]
            };
            readback.unmap();
            px
        };

        // Case 1: Unoccluded (opaque depth = 0.0 < cloud depth = 0.5) over pure blue (0, 0, 255).
        // Semi-transparent magenta (255, 0, 255, 0.5) composited over blue -> (~128, 0, 255, 255).
        let unoccluded = run_and_sample(&oit, wgpu::Color::BLUE, 0.0);
        assert!(
            unoccluded[0].abs_diff(128) <= 6
                && unoccluded[1] <= 3
                && unoccluded[2].abs_diff(255) <= 3,
            "unoccluded custom cloud pack via blit_clouds: got {unoccluded:?}, expected ~[128, 0, 255, 255]"
        );

        // Case 2: Occluded (opaque depth = 0.8 > cloud depth = 0.5) over pure green (0, 255, 0).
        // Cloud is behind opaque geometry -> world pixel stays pure green (0, 255, 0, 255).
        let occluded = run_and_sample(&oit, wgpu::Color::GREEN, 0.8);
        assert_eq!(
            occluded,
            [0, 255, 0, 255],
            "occluded custom cloud pack must not overwrite nearer opaque geometry"
        );
    }
}
