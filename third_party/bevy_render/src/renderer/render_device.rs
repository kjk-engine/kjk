use super::RenderQueue;
use crate::render_resource::{
    BindGroup, BindGroupLayout, Buffer, ComputePipeline, RawMeshPipelineDescriptor,
    RawRenderPipelineDescriptor, RenderPipeline, Sampler, Texture,
};
use crate::renderer::wgpu_wrapper;
use bevy_ecs::resource::Resource;
use wgpu::{
    util::DeviceExt, BindGroupDescriptor, BindGroupEntry, BindGroupLayoutDescriptor,
    BindGroupLayoutEntry, BufferAsyncError, BufferBindingType, PollError, PollStatus,
};

use std::{
    sync::{Mutex, PoisonError, RwLock},
    time::{Duration, Instant},
};
use wgpu::ErrorFilter;

wgpu_wrapper! {
    #[derive(Clone)]
    struct WgpuDevice(wgpu::Device);
}

/// kjk: called whenever the driver refuses an allocation that the renderer
/// caught, so that the program frees memory (`set_allocation_refused`).
static ALLOCATION_REFUSED: RwLock<Option<fn()>> = RwLock::new(None);

/// kjk: sets what is called when the driver refuses an allocation that the
/// renderer caught (`RenderDevice::try_make`, and the textures of images),
/// or takes it away with `None`.
pub fn set_allocation_refused(hook: Option<fn()>) {
    *ALLOCATION_REFUSED
        .write()
        .unwrap_or_else(PoisonError::into_inner) = hook;
}

/// kjk: tells the program that the driver refused an allocation.
pub fn note_refusal() {
    let hook = *ALLOCATION_REFUSED
        .read()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some(hook) = hook {
        hook();
    }
}

/// kjk: the spare buffer (`RenderDevice::keep_spare`), and its size.
static SPARE: Mutex<Option<wgpu::Buffer>> = Mutex::new(None);
const SPARE_BYTES: u64 = 32 << 20;

/// kjk: frees the spare buffer, so that its memory can take a buffer the
/// driver refused. The graphics card never used the buffer, so its memory
/// is free at once.
pub fn free_spare() {
    if let Some(spare) = SPARE.lock().unwrap_or_else(PoisonError::into_inner).take() {
        spare.destroy();
    }
}

/// kjk: whether the spare buffer is kept (`RenderDevice::keep_spare`).
pub fn has_spare() -> bool {
    SPARE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .is_some()
}

/// kjk: true when the error scope caught an error, which for an
/// out-of-memory scope means the driver refused what was asked in it.
pub fn refused(scope: wgpu::ErrorScopeGuard) -> bool {
    matches!(
        bevy_tasks::futures::now_or_never(scope.pop()),
        Some(Some(_))
    )
}

/// This GPU device is responsible for the creation of most rendering and compute resources.
#[derive(Resource, Clone)]
pub struct RenderDevice {
    device: WgpuDevice,
}

impl From<wgpu::Device> for RenderDevice {
    fn from(device: wgpu::Device) -> Self {
        Self::new(device)
    }
}

impl RenderDevice {
    pub fn new(device: wgpu::Device) -> Self {
        Self {
            device: WgpuDevice::new(device),
        }
    }

    /// List all [`Features`](wgpu::Features) that may be used with this device.
    ///
    /// Functions may panic if you use unsupported features.
    #[inline]
    pub fn features(&self) -> wgpu::Features {
        self.device.features()
    }

    /// List all [`Limits`](wgpu::Limits) that were requested of this device.
    ///
    /// If any of these limits are exceeded, functions may panic.
    #[inline]
    pub fn limits(&self) -> wgpu::Limits {
        self.device.limits()
    }

    /// Creates a [`ShaderModule`](wgpu::ShaderModule) from either SPIR-V or WGSL source code.
    ///
    /// # Safety
    ///
    /// Creates a shader module with user-customizable runtime checks which allows shaders to
    /// perform operations which can lead to undefined behavior like indexing out of bounds,
    /// To avoid UB, ensure any unchecked shaders are sound!
    /// This method should never be called for user-supplied shaders.
    #[inline]
    pub unsafe fn create_shader_module(
        &self,
        desc: wgpu::ShaderModuleDescriptor,
    ) -> wgpu::ShaderModule {
        #[cfg(feature = "spirv_shader_passthrough")]
        match &desc.source {
            wgpu::ShaderSource::SpirV(source)
                if self
                    .features()
                    .contains(wgpu::Features::PASSTHROUGH_SHADERS) =>
            {
                // SAFETY:
                // This call passes binary data to the backend as-is and can potentially result in a driver crash or bogus behavior.
                // No attempt is made to ensure that data is valid SPIR-V.
                unsafe {
                    self.device.create_shader_module_passthrough(
                        wgpu::ShaderModuleDescriptorPassthrough {
                            label: desc.label,
                            spirv: Some(source.clone()),
                            ..Default::default()
                        },
                    )
                }
            }
            // SAFETY:
            //
            // This call passes binary data to the backend as-is and can potentially result in a driver crash or bogus behavior.
            // No attempt is made to ensure that data is valid SPIR-V.
            _ => unsafe {
                self.device
                    .create_shader_module_trusted(desc, wgpu::ShaderRuntimeChecks::unchecked())
            },
        }
        #[cfg(not(feature = "spirv_shader_passthrough"))]
        // SAFETY: the caller is responsible for upholding the safety requirements
        unsafe {
            self.device
                .create_shader_module_trusted(desc, wgpu::ShaderRuntimeChecks::unchecked())
        }
    }

    /// Creates and validates a [`ShaderModule`](wgpu::ShaderModule) from either SPIR-V or WGSL source code.
    ///
    /// See [`ValidateShader`](bevy_shader::ValidateShader) for more information on the tradeoffs involved with shader validation.
    #[inline]
    pub fn create_and_validate_shader_module(
        &self,
        desc: wgpu::ShaderModuleDescriptor,
    ) -> wgpu::ShaderModule {
        #[cfg(feature = "spirv_shader_passthrough")]
        match &desc.source {
            wgpu::ShaderSource::SpirV(_source) => panic!("no safety checks are performed for spirv shaders. use `create_shader_module` instead"),
            _ => self.device.create_shader_module(desc),
        }
        #[cfg(not(feature = "spirv_shader_passthrough"))]
        self.device.create_shader_module(desc)
    }

    /// Check for resource cleanups and mapping callbacks.
    ///
    /// Return `true` if the queue is empty, or `false` if there are more queue
    /// submissions still in flight. (Note that, unless access to the [`wgpu::Queue`] is
    /// coordinated somehow, this information could be out of date by the time
    /// the caller receives it. `Queue`s can be shared between threads, so
    /// other threads could submit new work at any time.)
    ///
    /// no-op on the web, device is automatically polled.
    #[inline]
    pub fn poll(&self, maintain: wgpu::PollType) -> Result<PollStatus, PollError> {
        self.device.poll(maintain)
    }

    /// Creates an empty [`CommandEncoder`](wgpu::CommandEncoder).
    #[inline]
    pub fn create_command_encoder(
        &self,
        desc: &wgpu::CommandEncoderDescriptor,
    ) -> wgpu::CommandEncoder {
        self.device.create_command_encoder(desc)
    }

    /// Creates an empty [`RenderBundleEncoder`](wgpu::RenderBundleEncoder).
    #[inline]
    pub fn create_render_bundle_encoder(
        &self,
        desc: &wgpu::RenderBundleEncoderDescriptor,
    ) -> wgpu::RenderBundleEncoder<'_> {
        self.device.create_render_bundle_encoder(desc)
    }

    /// Creates a new [`BindGroup`](wgpu::BindGroup).
    #[inline]
    pub fn create_bind_group<'a>(
        &self,
        label: impl Into<wgpu::Label<'a>>,
        layout: &'a BindGroupLayout,
        entries: &'a [BindGroupEntry<'a>],
    ) -> BindGroup {
        let wgpu_bind_group = self.device.create_bind_group(&BindGroupDescriptor {
            label: label.into(),
            layout,
            entries,
        });
        BindGroup::from(wgpu_bind_group)
    }

    /// Creates a [`BindGroupLayout`](wgpu::BindGroupLayout).
    #[inline]
    pub fn create_bind_group_layout<'a>(
        &self,
        label: impl Into<wgpu::Label<'a>>,
        entries: &'a [BindGroupLayoutEntry],
    ) -> BindGroupLayout {
        BindGroupLayout::from(
            self.device
                .create_bind_group_layout(&BindGroupLayoutDescriptor {
                    label: label.into(),
                    entries,
                }),
        )
    }

    /// Creates a [`PipelineLayout`](wgpu::PipelineLayout).
    #[inline]
    pub fn create_pipeline_layout(
        &self,
        desc: &wgpu::PipelineLayoutDescriptor,
    ) -> wgpu::PipelineLayout {
        self.device.create_pipeline_layout(desc)
    }

    /// Creates a [`RenderPipeline`].
    #[inline]
    pub fn create_render_pipeline(&self, desc: &RawRenderPipelineDescriptor) -> RenderPipeline {
        let wgpu_render_pipeline = self.device.create_render_pipeline(desc);
        RenderPipeline::from(wgpu_render_pipeline)
    }

    /// Creates a [`ComputePipeline`].
    #[inline]
    pub fn create_compute_pipeline(
        &self,
        desc: &wgpu::ComputePipelineDescriptor,
    ) -> ComputePipeline {
        let wgpu_compute_pipeline = self.device.create_compute_pipeline(desc);
        ComputePipeline::from(wgpu_compute_pipeline)
    }

    /// Creates a [`RenderPipeline`] from a [`RawMeshPipelineDescriptor`].
    #[inline]
    pub fn create_mesh_pipeline(&self, desc: &RawMeshPipelineDescriptor) -> RenderPipeline {
        let wgpu_mesh_pipeline = self.device.create_mesh_pipeline(desc);
        RenderPipeline::from(wgpu_mesh_pipeline)
    }

    /// Creates a [`Buffer`].
    pub fn create_buffer(&self, desc: &wgpu::BufferDescriptor) -> Buffer {
        let wgpu_buffer = self.device.create_buffer(desc);
        Buffer::from(wgpu_buffer)
    }

    /// Creates a [`Buffer`] and initializes it with the specified data.
    pub fn create_buffer_with_data(&self, desc: &wgpu::util::BufferInitDescriptor) -> Buffer {
        let wgpu_buffer = self.device.create_buffer_init(desc);
        Buffer::from(wgpu_buffer)
    }

    /// kjk: what `make` makes, or `None` when the driver has no memory for
    /// it. `make` runs inside an out-of-memory error scope, so a refusal
    /// never reaches the program as an error, and the invalid object a
    /// refusal leaves is never handed out. After a refusal the program is
    /// told once (`set_allocation_refused`), the graphics card finishes the
    /// frames it was given so that resources dropped meanwhile are freed
    /// (`settle`), and `make` is tried once more.
    pub fn try_make<T>(&self, make: impl FnMut() -> T) -> Option<T> {
        self.try_make_freeing(make, || {})
    }

    /// kjk: [`Self::try_make`], with `free` called before the second try.
    fn try_make_freeing<T>(&self, mut make: impl FnMut() -> T, free: impl FnOnce()) -> Option<T> {
        let mut attempt = || {
            let scope = self.device.push_error_scope(ErrorFilter::OutOfMemory);
            let made = make();
            (!refused(scope)).then_some(made)
        };
        if let Some(made) = attempt() {
            return Some(made);
        }
        note_refusal();
        free();
        self.settle();
        attempt()
    }

    /// kjk: [`Self::create_buffer`], or `None` when the driver has no memory
    /// for the buffer (`try_make`).
    pub fn try_create_buffer(&self, desc: &wgpu::BufferDescriptor) -> Option<Buffer> {
        self.try_make(|| self.device.create_buffer(desc))
            .map(Buffer::from)
    }

    /// kjk: [`Self::create_buffer`] for a buffer whose users count on its
    /// whole size, such as the buffers that Bevy's buffer vectors grow. When
    /// the driver refuses it, the spare buffer is freed (`keep_spare`) and
    /// the buffer is tried once more. When that is refused too, the buffer is
    /// made as Bevy makes it, and the refusal reaches the render error
    /// handler, as it does on an unchanged renderer. A buffer smaller than
    /// its users count on is never handed out, so no draw or copy can reach
    /// past its end (issue 1310).
    pub fn create_buffer_freeing(&self, desc: &wgpu::BufferDescriptor) -> Buffer {
        self.try_make_freeing(|| self.device.create_buffer(desc), free_spare)
            .map(Buffer::from)
            .unwrap_or_else(|| self.create_buffer(desc))
    }

    /// kjk: [`Self::create_buffer_with_data`], with the spare buffer freed
    /// on a refusal, as [`Self::create_buffer_freeing`] does.
    pub fn create_buffer_with_data_freeing(
        &self,
        desc: &wgpu::util::BufferInitDescriptor,
    ) -> Buffer {
        self.buffer_with_data(desc, free_spare)
            .unwrap_or_else(|| self.create_buffer_with_data(desc))
    }

    /// kjk: makes the spare buffer when there is none. Its 32 MiB are kept
    /// only so that they can be freed at once when the driver refuses a
    /// buffer that must be made at its size (`create_buffer_freeing`). The
    /// program calls this while memory is not short. A refusal of the spare
    /// buffer itself is not counted.
    pub fn keep_spare(&self) {
        let mut spare = SPARE.lock().unwrap_or_else(PoisonError::into_inner);
        if spare.is_some() {
            return;
        }
        let scope = self.device.push_error_scope(ErrorFilter::OutOfMemory);
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("kjk spare memory"),
            size: SPARE_BYTES,
            usage: wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        if !refused(scope) {
            *spare = Some(buffer);
        }
    }

    /// kjk: [`Self::create_texture`], or `None` when the driver has no
    /// memory for the texture (`try_make`).
    pub fn try_create_texture(&self, desc: &wgpu::TextureDescriptor) -> Option<Texture> {
        self.try_make(|| self.device.create_texture(desc))
            .map(Texture::from)
    }

    /// kjk: [`Self::create_buffer_with_data`], or `None` when the driver has
    /// no memory for the buffer. The buffer is made mapped, as wgpu's
    /// `create_buffer_init` makes it, and its data is written only once it
    /// was made: the mapping of a refused buffer would panic.
    pub fn try_create_buffer_with_data(
        &self,
        desc: &wgpu::util::BufferInitDescriptor,
    ) -> Option<Buffer> {
        self.buffer_with_data(desc, || {})
    }

    /// kjk: [`Self::try_create_buffer_with_data`], with `free` called before
    /// the second try.
    fn buffer_with_data(
        &self,
        desc: &wgpu::util::BufferInitDescriptor,
        free: impl FnOnce(),
    ) -> Option<Buffer> {
        let len = desc.contents.len() as u64;
        let align = wgpu::COPY_BUFFER_ALIGNMENT;
        let mapped = wgpu::BufferDescriptor {
            label: desc.label,
            size: if len == 0 {
                0
            } else {
                len.next_multiple_of(align).max(align)
            },
            usage: desc.usage,
            mapped_at_creation: len > 0,
        };
        let buffer =
            Buffer::from(self.try_make_freeing(|| self.device.create_buffer(&mapped), free)?);
        if len > 0 {
            let Ok(mut view) = buffer.slice(..).get_mapped_range_mut() else {
                return None;
            };
            view.slice(..desc.contents.len())
                .copy_from_slice(desc.contents);
            drop(view);
            buffer.unmap();
        }
        Some(buffer)
    }

    /// kjk: lets the graphics card finish the frames it was given, for at
    /// most 500 ms and at most once every 8 ms, so that the memory of the
    /// resources dropped meanwhile is free before an allocation is tried
    /// again.
    pub fn settle(&self) {
        static SETTLED: Mutex<Option<Instant>> = Mutex::new(None);
        let mut settled = SETTLED.lock().unwrap_or_else(PoisonError::into_inner);
        if settled.is_some_and(|at| at.elapsed() < Duration::from_millis(8)) {
            return;
        }
        let _ = self.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_millis(500)),
        });
        *settled = Some(Instant::now());
    }

    /// Creates a new [`Texture`] and initializes it with the specified data.
    ///
    /// `desc` specifies the general format of the texture.
    /// `data` is the raw data.
    pub fn create_texture_with_data(
        &self,
        render_queue: &RenderQueue,
        desc: &wgpu::TextureDescriptor,
        order: wgpu::util::TextureDataOrder,
        data: &[u8],
    ) -> Texture {
        let wgpu_texture = self
            .device
            .create_texture_with_data(render_queue, desc, order, data);
        Texture::from(wgpu_texture)
    }

    /// Creates a new [`Texture`].
    ///
    /// `desc` specifies the general format of the texture.
    pub fn create_texture(&self, desc: &wgpu::TextureDescriptor) -> Texture {
        let wgpu_texture = self.device.create_texture(desc);
        Texture::from(wgpu_texture)
    }

    /// Creates a new [`Sampler`].
    ///
    /// `desc` specifies the behavior of the sampler.
    pub fn create_sampler(&self, desc: &wgpu::SamplerDescriptor) -> Sampler {
        let wgpu_sampler = self.device.create_sampler(desc);
        Sampler::from(wgpu_sampler)
    }

    /// Initializes [`Surface`](wgpu::Surface) for presentation.
    ///
    /// # Panics
    ///
    /// - A old [`SurfaceTexture`](wgpu::SurfaceTexture) is still alive referencing an old surface.
    /// - Texture format requested is unsupported on the surface.
    pub fn configure_surface(&self, surface: &wgpu::Surface, config: &wgpu::SurfaceConfiguration) {
        surface.configure(&self.device, config);
    }

    /// Returns the wgpu [`Device`](wgpu::Device).
    pub fn wgpu_device(&self) -> &wgpu::Device {
        &self.device
    }

    pub fn map_buffer(
        &self,
        buffer: &wgpu::BufferSlice,
        map_mode: wgpu::MapMode,
        callback: impl FnOnce(Result<(), BufferAsyncError>) + Send + 'static,
    ) {
        buffer.map_async(map_mode, callback);
    }

    // Rounds up `row_bytes` to be a multiple of [`wgpu::COPY_BYTES_PER_ROW_ALIGNMENT`].
    pub const fn align_copy_bytes_per_row(row_bytes: usize) -> usize {
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as usize;

        // If row_bytes is aligned calculate a value just under the next aligned value.
        // Otherwise calculate a value greater than the next aligned value.
        let over_aligned = row_bytes + align - 1;

        // Round the number *down* to the nearest aligned value.
        (over_aligned / align) * align
    }

    pub fn get_supported_read_only_binding_type(
        &self,
        buffers_per_shader_stage: u32,
    ) -> BufferBindingType {
        if self.limits().max_storage_buffers_per_shader_stage >= buffers_per_shader_stage {
            BufferBindingType::Storage { read_only: true }
        } else {
            BufferBindingType::Uniform
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn align_copy_bytes_per_row() {
        // Test for https://github.com/bevyengine/bevy/issues/16992
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as usize;

        assert_eq!(RenderDevice::align_copy_bytes_per_row(0), 0);
        assert_eq!(RenderDevice::align_copy_bytes_per_row(1), align);
        assert_eq!(RenderDevice::align_copy_bytes_per_row(align + 1), align * 2);
        assert_eq!(RenderDevice::align_copy_bytes_per_row(align), align);
    }
}
