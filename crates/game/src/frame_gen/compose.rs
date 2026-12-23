//! Synchronous render-thread UI, deferred film noise, brightness gamma, and
//! debug pacing compositor (`fg_present_compose.wgsl`).
//!
//! Executes on the game queue BEFORE `ScreensCamera` can overwrite `screens`
//! on frame `N + 1`, writing immutable `slot.composed[0]` (interpolated) and
//! `slot.composed[1]` (real) textures for the paced presentation thread.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use bevy::prelude::*;

/// Per-frame UI snapshot published by `ui_composite::composite` when FG keeps
/// `SceneCamera` HUD-less.
#[derive(Clone)]
pub(crate) struct ComposeUiInputs {
    pub screens: wgpu::Texture,
    pub previous: wgpu::Texture,
    /// `[gamma, progress, direction, bare, tint_r, tint_g, tint_b, 0.0]`.
    pub settings: [f32; 8],
}

/// Shared render-world handoff from `ui_composite::composite` to `FgPresenter`.
#[derive(Resource, Clone, Default)]
pub(crate) struct FgComposeSnapshot(pub(crate) Arc<Mutex<Option<ComposeUiInputs>>>);

impl FgComposeSnapshot {
    pub(crate) fn set(&self, inputs: Option<ComposeUiInputs>) {
        *self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = inputs;
    }

    pub(crate) fn take(&self) -> Option<ComposeUiInputs> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
    }
}

/// Deferred `VideoEffectPass` procedural film noise `(strength, seed)` when FG
/// is active so random per-frame noise runs post-interpolation.
#[derive(Resource, Clone, Default)]
pub(crate) struct FgDeferredNoise(pub(crate) Arc<Mutex<Option<(f32, u32)>>>);

impl FgDeferredNoise {
    pub(crate) fn set(&self, noise: Option<(f32, u32)>) {
        *self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = noise;
    }

    pub(crate) fn take(&self) -> Option<(f32, u32)> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
    }
}

const UNIFORM_RING_SIZE: usize = 6;
const COMPOSE_BG_CACHE_CAP: usize = 24;

type ComposeBgKey = (wgpu::Texture, wgpu::Texture, wgpu::Texture, usize);

/// GPU pipeline cache for `fg_present_compose.wgsl`.
pub(crate) struct FgCompositor {
    layout: wgpu::BindGroupLayout,
    shader: wgpu::ShaderModule,
    pipeline_cache: Option<Arc<wgpu::PipelineCache>>,
    pipelines: HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,
    dummy_tex: wgpu::Texture,
    uniform_ring: Vec<wgpu::Buffer>,
    uniform_cursor: usize,
    bind_groups: Vec<(ComposeBgKey, wgpu::BindGroup)>,
    target_views: Vec<(wgpu::Texture, wgpu::TextureView)>,
}

impl FgCompositor {
    pub(crate) fn new(
        device: &wgpu::Device,
        pipeline_cache: Option<Arc<wgpu::PipelineCache>>,
    ) -> Self {
        let tex_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fg_present_compose"),
            entries: &[
                tex_entry(0),
                tex_entry(1),
                tex_entry(2),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("fg_present_compose"),
            source: wgpu::ShaderSource::Wgsl(
                crate::shader_checks::shader_source!("frame_gen/", "fg_present_compose.wgsl")
                    .into(),
            ),
        });
        let dummy_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("fg_compose_dummy"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let uniform_ring = (0..UNIFORM_RING_SIZE)
            .map(|_| {
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("fg_present_compose_uniform"),
                    size: 48,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                })
            })
            .collect();
        Self {
            layout,
            shader,
            pipeline_cache,
            pipelines: HashMap::new(),
            dummy_tex,
            uniform_ring,
            uniform_cursor: 0,
            bind_groups: Vec::with_capacity(COMPOSE_BG_CACHE_CAP),
            target_views: Vec::with_capacity(12),
        }
    }

    pub(crate) fn clear_caches(&mut self) {
        self.bind_groups.clear();
        self.target_views.clear();
    }

    fn pipeline_for(
        &mut self,
        device: &wgpu::Device,
        linear_format: wgpu::TextureFormat,
    ) -> &wgpu::RenderPipeline {
        self.pipelines.entry(linear_format).or_insert_with(|| {
            let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("fg_present_compose"),
                bind_group_layouts: &[Some(&self.layout)],
                immediate_size: 0,
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("fg_present_compose"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &self.shader,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &self.shader,
                    entry_point: Some("fs"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: linear_format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: self.pipeline_cache.as_deref(),
            })
        })
    }

    /// Encodes `fg_present_compose` from `scene` (+ optional `ui`, deferred
    /// `noise`, and debug pacing bar) into `target`. Both `scene` and `target`
    /// are accessed through their non-sRGB linear view alias so encoded values
    /// are never double-gamma-converted.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn encode(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        scene: &wgpu::Texture,
        ui: Option<&ComposeUiInputs>,
        noise: Option<(f32, u32)>,
        target: &wgpu::Texture,
        pacing_debug_index: Option<u32>,
    ) {
        if ui.is_none()
            && noise.is_none()
            && pacing_debug_index.is_none()
            && scene.format().remove_srgb_suffix() == target.format().remove_srgb_suffix()
            && scene.size() == target.size()
            && scene.usage().contains(wgpu::TextureUsages::COPY_SRC)
            && target.usage().contains(wgpu::TextureUsages::COPY_DST)
        {
            encoder.copy_texture_to_texture(
                scene.as_image_copy(),
                target.as_image_copy(),
                scene.size(),
            );
            return;
        }

        let target_linear = target.format().remove_srgb_suffix();
        let scene_linear = scene.format().remove_srgb_suffix();
        let (screens_tex, prev_tex, settings, has_ui) = match ui {
            Some(ui) => (&ui.screens, &ui.previous, ui.settings, 1u32),
            None => (
                &self.dummy_tex,
                &self.dummy_tex,
                [1.0, -1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0],
                0u32,
            ),
        };
        let (noise_strength, noise_seed) = noise.unwrap_or((0.0, 0));
        let (pacing_flag, debug_idx) = match pacing_debug_index {
            Some(idx) => (1u32, idx),
            None => (0u32, 0u32),
        };

        let mut words = [0u32; 12];
        words[0] = settings[0].to_bits();
        words[1] = settings[1].to_bits();
        words[2] = settings[2].to_bits();
        words[3] = settings[3].to_bits();
        words[4] = settings[4].to_bits();
        words[5] = settings[5].to_bits();
        words[6] = settings[6].to_bits();
        words[7] = noise_strength.to_bits();
        words[8] = noise_seed;
        words[9] = has_ui;
        words[10] = pacing_flag;
        words[11] = debug_idx;

        let mut bytes = [0u8; 48];
        for (i, w) in words.iter().enumerate() {
            bytes[i * 4..(i + 1) * 4].copy_from_slice(&w.to_le_bytes());
        }
        let uniform_idx = self.uniform_cursor;
        self.uniform_cursor = (self.uniform_cursor + 1) % self.uniform_ring.len();
        queue.write_buffer(&self.uniform_ring[uniform_idx], 0, &bytes);

        let key = (
            scene.clone(),
            screens_tex.clone(),
            prev_tex.clone(),
            uniform_idx,
        );
        let bg_idx = if let Some(pos) = self.bind_groups.iter().position(|(k, _)| *k == key) {
            pos
        } else {
            let scene_view = scene.create_view(&wgpu::TextureViewDescriptor {
                format: Some(scene_linear),
                ..Default::default()
            });
            let screens_view = screens_tex.create_view(&Default::default());
            let prev_view = prev_tex.create_view(&Default::default());
            let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("fg_present_compose"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&scene_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&screens_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&prev_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: self.uniform_ring[uniform_idx].as_entire_binding(),
                    },
                ],
            });
            if self.bind_groups.len() >= COMPOSE_BG_CACHE_CAP {
                self.bind_groups.remove(0);
            }
            self.bind_groups.push((key, bg));
            self.bind_groups.len() - 1
        };

        let tv_idx = if let Some(pos) = self.target_views.iter().position(|(t, _)| t == target) {
            pos
        } else {
            let view = target.create_view(&wgpu::TextureViewDescriptor {
                format: Some(target_linear),
                ..Default::default()
            });
            if self.target_views.len() >= 12 {
                self.target_views.remove(0);
            }
            self.target_views.push((target.clone(), view));
            self.target_views.len() - 1
        };

        let _ = self.pipeline_for(device, target_linear);
        let pipeline = &self.pipelines[&target_linear];
        let bind_group = &self.bind_groups[bg_idx].1;
        let target_view = &self.target_views[tv_idx].1;
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("fg_present_compose"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
}
