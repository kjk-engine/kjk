//! wgpu backend for the [`sp_fidelity`] port: an implementation of the SDK's
//!
//! Frame generation is unsupported because of unresolved motion artifacts.
//! Its code is retained for diagnostics; use standalone FSR2/FSR3 upscaling
//! for supported application integration.
//! backend function table, [`FfxInterface`], as AMD's DX12 and Vulkan backends
//! (`sdk/src/backends/{dx12,vk}`) implement `FfxInterface` for their APIs.
//!
//! Resources and pipelines come from the SDK's resource and pipeline
//! descriptions and shader blobs: pipeline layouts follow each blob's binding
//! tables (registers `tN`, `uN`, `bN`, `sN` at the port's WGSL binding
//! offsets), with each binding's type reflected from the port's WGSL for that
//! blob. GPU jobs are recorded into the caller's `wgpu::CommandEncoder`.
//!
//! Where the SDK's DX12 backend takes pointers, this backend takes ownership
//! for the duration of a scope:
//!
//! - `FfxCommandList`: [`FfxWgpuBackend::ffx_get_command_list_wgpu`] moves the
//!   caller's encoder into the backend and returns its handle (the analogue of
//!   `ffxGetCommandListDX12`); [`FfxWgpuBackend::ffx_take_command_list_wgpu`]
//!   returns the encoder with the executed jobs recorded.
//! - `FfxResource::resource`: [`FfxWgpuBackend::ffx_get_resource_wgpu`] (the
//!   analogue of `ffxGetResourceDX12`) returns a handle to the caller's texture
//!   that stays valid until the next `ffx_take_command_list_wgpu`.
//!
//! Platform workarounds live here and only here: the bounded indirect dispatch
//! grid (SDK-P10, `dispatch_grid.rs`), the missing forced-wave64 mode
//! (SDK-P6: the reported shader model stays below 6.6, so the SDK never
//! selects a wave64 permutation), `R32G32_FLOAT` UAVs allocated as
//! `Rgba32Float` (Metal has no read-write `Rg32Float` storage texture) and a
//! storage buffer backing a texture that a pipeline binds as a buffer (WGSL
//! texture atomics return nothing; see `FfxWgpuBackend::back_buffer_bindings`)
//! and the two-dispatch SPD hand-off (SDK-P14), plus a job that fails
//! before recording its new views or bind group when
//! wgpu rejects one, stopping the jobs after it (SDK-P28: wgpu would
//! invalidate the caller's whole encoder; see
//! [`FfxWgpuBackend::take_job_error`]), and the reduced resource sets of FSR2
//! and the FSR3 upscaler on a device without texture atomics, a browser's
//! among them (SDK-P38, `storage.rs`). Nothing else differs from the SDK.
use sp_fidelity::blob_accessors::ffx_get_permutation_blob_by_index;
use sp_fidelity::error::*;
#[cfg(feature = "frame-generation")]
use sp_fidelity::frameinterpolation::FfxFrameInterpolationPass;
use sp_fidelity::interface::*;
use sp_fidelity::shaders::*;
use sp_fidelity::types::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::num::NonZeroU32;
use std::rc::Rc;
use wgpu::util::DeviceExt;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod atomic_tests;
mod dispatch_grid;
#[cfg(all(test, feature = "frame-generation", not(target_arch = "wasm32")))]
mod outgoing_tests;
#[cfg(feature = "frame-generation")]
pub mod presentation;
pub mod readback;
mod reflections;
mod storage;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod storage_tests;

pub use storage::{ffx_sdk_texels_wgpu, ffx_texels_from_sdk_wgpu};

/// The wgpu features with which FSR upscaling and frame generation run as
/// the SDK allocates and dispatches them. FSR2 and FSR3 upscaling also run
/// with [`sdk_formats_required_features`] or [`core_required_features`]
/// alone, on a reduced resource set ([`features_for`]). The reflections denoiser runs with core WebGPU
/// features. [`optional_features`] adds the FP16 permutations.
///
/// Derived from the FSR2 WGSL (`fsr2/ffx_fsr2_callbacks.wgsl`) and the
/// resources `ffx_fsr2.cpp` creates:
///
/// - `SUBGROUP`: SPD's wave operations in the luminance pyramid.
/// - `TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES`: UAVs in formats outside
///   WebGPU's core storage set (`R16G16_FLOAT`, `R16_FLOAT`, `R8_UNORM`,
///   `R8G8_UNORM`, `R11G11B10_FLOAT`) and read-write UAVs (`R8_UNORM` new
///   locks, `R16_FLOAT` exposure mips, the `R32G32_FLOAT` auto exposure
///   allocated as `Rgba32Float`).
/// - `TEXTURE_ATOMIC`: `InterlockedMin`/`InterlockedMax` on the `R32_UINT`
///   reconstructed previous depth.
/// - `TEXTURE_FORMAT_16BIT_NORM`: the `R16_SNORM` Lanczos and maximum-bias
///   lookup textures.
/// - `FLOAT32_FILTERABLE`: linear sampling of 32-bit float application inputs
///   (`SampleInputColor`).
pub fn required_features() -> wgpu::Features {
    wgpu::Features::SUBGROUP | sdk_storage_features() | core_required_features()
}

/// The features FSR2 and FSR3 upscaling need on any device:
/// `FLOAT32_FILTERABLE`, as in [`required_features`]. With no more than
/// these, which a browser's WebGPU can grant, the backend runs them on the
/// core resource set ([`FfxWgpuResourceSet::Core`], README "Resource sets").
/// Frame generation needs [`required_features`].
pub fn core_required_features() -> wgpu::Features {
    wgpu::Features::FLOAT32_FILTERABLE
}

/// The features of the SDK-formats resource set
/// ([`FfxWgpuResourceSet::SdkFormats`]): [`core_required_features`] and
/// `TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES`, for the SDK's storage formats
/// and read-write accesses, which a browser's WebGPU grants with
/// `texture-formats-tier2` where its wgpu backend maps that feature.
pub fn sdk_formats_required_features() -> wgpu::Features {
    wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES | core_required_features()
}

/// The features to request for FSR2 and FSR3 upscaling from an adapter with
/// `available`, the first of these it has: [`required_features`], so the
/// SDK's resource set runs as the SDK dispatches it; those without `SUBGROUP`
/// (the SDK's set, SPD without wave operations);
/// [`sdk_formats_required_features`]; [`core_required_features`]. `None`
/// where it has none of them. Add [`optional_features`] the adapter has.
pub fn features_for(available: wgpu::Features) -> Option<wgpu::Features> {
    [
        required_features(),
        required_features() - wgpu::Features::SUBGROUP,
        sdk_formats_required_features(),
        core_required_features(),
    ]
    .into_iter()
    .find(|features| available.contains(*features))
}

/// The most storage textures one pass of FSR2 (`FfxEffect::Fsr2`: 5, in
/// accumulate) or of the FSR3 upscaler (`FfxEffect::Fsr3Upscaler`: 6, the
/// shading-change pyramid's mips) binds, on any resource set. A device
/// needs at least this `max_storage_textures_per_shader_stage`, where
/// WebGPU's default is 4. `None` for an effect this does not state it for.
pub fn storage_textures_per_stage(effect: FfxEffect) -> Option<u32> {
    match effect {
        FfxEffect::Fsr2 => Some(5),
        FfxEffect::Fsr3Upscaler => Some(6),
        _ => None,
    }
}

/// How the backend allocates and binds FSR2's and the FSR3 upscaler's
/// resources on a device ([`resource_set`]). Every set writes, pass for
/// pass, what the SDK's formats hold (README "Resource sets"; SDK-P38).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FfxWgpuResourceSet {
    /// The SDK's formats, read-write accesses and texture atomics: a device
    /// with `TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES`, `TEXTURE_ATOMIC` and
    /// `TEXTURE_FORMAT_16BIT_NORM`. SPD uses wave operations where the
    /// device also has `SUBGROUP`.
    Sdk,
    /// The SDK's storage formats and read-write accesses, the reconstructed
    /// depth's atomics in a storage buffer, and the `R16_SNORM` lookups as
    /// `R32Float`: a device with `TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES`
    /// but not the others, as a browser with `texture-formats-tier2` is.
    SdkFormats,
    /// WebGPU's core storage formats and accesses, the atomics in a storage
    /// buffer: any other device.
    Core,
}

/// The resource set the backend runs FSR2 and the FSR3 upscaler on for a
/// device with `features`.
pub fn resource_set(features: wgpu::Features) -> FfxWgpuResourceSet {
    if features.contains(sdk_storage_features()) {
        FfxWgpuResourceSet::Sdk
    } else if features.contains(wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES) {
        FfxWgpuResourceSet::SdkFormats
    } else {
        FfxWgpuResourceSet::Core
    }
}

/// The features of the SDK's storage formats and texture atomics.
fn sdk_storage_features() -> wgpu::Features {
    wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES
        | wgpu::Features::TEXTURE_ATOMIC
        | wgpu::Features::TEXTURE_FORMAT_16BIT_NORM
}

/// What the device lets FSR2 and FSR3 use, from its own features, as
/// `fp16Supported` is from `SHADER_F16`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Capabilities {
    set: FfxWgpuResourceSet,
    /// Subgroups on the SDK's resource set, for SPD's wave operations;
    /// otherwise the SDK's `FFX_SPD_NO_WAVE_OPERATIONS`, and no wave lanes
    /// reported (`get_device_capabilities`). The other sets are a browser's,
    /// whose compiler takes no subgroup built-in without an extension naga
    /// does not parse.
    wave_operations: bool,
    /// An upscaler's SPD pass runs as the SDK's one dispatch instead of two
    /// (`upscaler_spd`). Only `storage_tests` sets it, to show the hand-off
    /// one dispatch races on (sp-fidelity#5, SDK-P14).
    single_spd: bool,
}

impl Capabilities {
    fn of(features: wgpu::Features) -> Self {
        let set = resource_set(features);
        Self {
            set,
            wave_operations: set == FfxWgpuResourceSet::Sdk
                && features.contains(wgpu::Features::SUBGROUP),
            single_spd: false,
        }
    }

    /// The port's WGSL options for `effect`'s passes: FSR2's and FSR3's
    /// follow the device; every other effect keeps the SDK's source.
    fn wgsl(self, effect: FfxEffect) -> FfxWgslUpscalerOptions {
        if !matches!(effect, FfxEffect::Fsr2 | FfxEffect::Fsr3Upscaler) {
            return FfxWgslUpscalerOptions::default();
        }
        let sdk = self.set == FfxWgpuResourceSet::Sdk;
        FfxWgslUpscalerOptions {
            core_formats: self.set == FfxWgpuResourceSet::Core,
            buffer_atomics: !sdk,
            strict: !sdk,
            no_wave_operations: !self.wave_operations,
            spd_phase: None,
        }
    }
}

/// Whether `pass` of `effect` is an SPD pass, and whether the reduction above
/// mip 5 stores anything: FSR2's luminance pyramid and FSR3's luma pyramid
/// accumulate the exposure at the 1x1 mip (`SpdStore`); FSR3's shading-change
/// pyramid stores mips 0 to 5 only (`StorePyramid`), so its tail has nothing
/// to write.
fn upscaler_spd(effect: FfxEffect, pass: FfxPass) -> Option<bool> {
    use sp_fidelity::fsr2::FfxFsr2Pass;
    use sp_fidelity::fsr3upscaler::FfxFsr3UpscalerPass;
    match effect {
        FfxEffect::Fsr2 if pass == FfxFsr2Pass::ComputeLuminancePyramid as u32 => Some(true),
        FfxEffect::Fsr3Upscaler if pass == FfxFsr3UpscalerPass::LumaPyramid as u32 => Some(true),
        FfxEffect::Fsr3Upscaler if pass == FfxFsr3UpscalerPass::ShadingChangePyramid as u32 => {
            Some(false)
        }
        _ => None,
    }
}

/// Optional features: with `SHADER_F16` the backend reports `fp16Supported`,
/// and the SDK selects its FP16 permutations.
pub fn optional_features() -> wgpu::Features {
    wgpu::Features::SHADER_F16
}

/// A resource bound by a job, as seen by a [`FfxWgpuJobObserver`].
#[derive(Clone, Copy, Debug)]
pub enum FfxWgpuObject<'a> {
    Texture(&'a wgpu::Texture),
    Buffer(&'a wgpu::Buffer),
}

/// One resource of a job.
#[derive(Clone, Copy, Debug)]
pub struct FfxWgpuObservedResource<'a> {
    /// The SDK binding name (`"r_input_color"`), or `"cmdArgument"`, `"src"`,
    /// `"dst"` or `"target"` for indirect arguments, copies and clears.
    pub binding: &'a str,
    /// The name the resource was created or registered with.
    pub name: &'a str,
    /// Its SDK description, whose type and format the object's can differ
    /// from: an `R32G32_FLOAT` UAV is an `Rgba32Float` texture, and a
    /// texture a pipeline binds as a buffer is a buffer of its texels.
    pub description: FfxResourceDescription,
    pub object: FfxWgpuObject<'a>,
    /// The bound mip of a UAV texture; 0 otherwise.
    pub mip: u32,
    /// Whether the job may write the resource.
    pub writable: bool,
}

/// A job about to be recorded (`after == false`) or just recorded.
pub struct FfxWgpuJobObservation<'a> {
    pub device: &'a wgpu::Device,
    pub encoder: &'a mut wgpu::CommandEncoder,
    pub job: &'a FfxGpuJobDescription,
    /// The effect and pass of a compute job's pipeline.
    pub pass: Option<(FfxEffect, FfxPass)>,
    pub after: bool,
    pub resources: Vec<FfxWgpuObservedResource<'a>>,
}

/// Called around every GPU job in `execute_gpu_jobs`, for captures and
/// fidelity tests. It may record into the encoder.
pub type FfxWgpuJobObserver = Box<dyn FnMut(&mut FfxWgpuJobObservation<'_>)>;

/// Application presentation adapter for the SDK frame-generation configuration.
/// The application owns its surface, presentation timing, and callback scheduling.
#[cfg(feature = "frame-generation")]
pub type FfxWgpuFrameGenerationConfigurator =
    Box<dyn FnMut(&sp_fidelity::interface::FfxFrameGenerationConfig) -> Result<(), FfxErrorCode>>;

#[derive(Clone, Debug, PartialEq)]
enum Object {
    Texture(wgpu::Texture),
    Buffer(wgpu::Buffer),
}

impl Object {
    fn observed(&self) -> FfxWgpuObject<'_> {
        match self {
            Self::Texture(texture) => FfxWgpuObject::Texture(texture),
            Self::Buffer(buffer) => FfxWgpuObject::Buffer(buffer),
        }
    }

    /// The mip a UAV binding of `mip` views: a mip the texture lacks is its
    /// last, as AMD's Vulkan backend binds it (`executeGpuJobCompute`,
    /// `sdk/src/backends/vk/ffx_vk.cpp:3769-3771`). FSR2's luminance pyramid
    /// binds mips 4 and 5 of a texture that has them only from a 64-pixel
    /// maximum render size (`ffx_fsr2.cpp:669-678, 998-1004`).
    fn uav_mip(&self, mip: u32) -> u32 {
        match self {
            Self::Texture(texture) => mip.min(texture.mip_level_count().saturating_sub(1)),
            Self::Buffer(_) => mip,
        }
    }
}

/// What an `FfxResource::resource` handle refers to.
#[derive(Clone, Debug)]
struct Handle {
    object: Object,
    description: FfxResourceDescription,
    name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TextureBufferSync {
    /// Both `texture` and `buffer` hold the same latest texels.
    Clean,
    /// `buffer` was written by a buffer-backed pass or `clear_buffer`; `texture`
    /// must be synchronized via `to_texture` before any texture-bound access.
    BufferDirty,
    /// `texture` was written (or freshly created); `buffer` must be synchronized
    /// via `to_buffer` before any buffer-backed access.
    TextureDirty,
}

struct TextureBuffer {
    texture: wgpu::Texture,
    buffer: wgpu::Buffer,
    to_buffer: wgpu::BindGroup,
    to_texture: Option<wgpu::BindGroup>,
    sync: TextureBufferSync,
    last_used: u64,
}

struct TextureBufferPipelines {
    to_buffer: wgpu::ComputePipeline,
    to_texture: wgpu::ComputePipeline,
}

struct Resource {
    handle: Handle,
    state: FfxResourceStates,
    effect_context_id: u32,
    /// Registered by `fpRegisterResource`; released by `fpUnregisterResources`.
    dynamic: bool,
    /// The `FfxResource::resource` that `fpGetResource` returns.
    handle_id: usize,
    /// Row pitch of an upload buffer that initializes a texture.
    upload_row_pitch: Option<u32>,
    bytes: u64,
    /// Texels a texel of the description takes, side by side, a component
    /// each (`storage::Allocation`); one unless the core set allocated it so.
    columns: u32,
}

struct Pipeline {
    effect_context_id: u32,
    effect: FfxEffect,
    pass: FfxPass,
    pipeline: wgpu::ComputePipeline,
    #[cfg(feature = "frame-generation")]
    output_source: Option<String>,
    #[cfg(feature = "frame-generation")]
    spd_epilogue: Option<wgpu::ComputePipeline>,
    layout: wgpu::BindGroupLayout,
    /// Layout entries by WGSL binding.
    entries: HashMap<u32, wgpu::BindGroupLayoutEntry>,
    /// Constant buffer sizes by WGSL binding, from the WGSL declaration.
    constant_sizes: HashMap<u32, u64>,
    /// One uniform buffer per constant buffer binding, which each job's
    /// constants are copied into before it runs.
    constants: Vec<(u32, wgpu::Buffer)>,
    samplers: Vec<(u32, wgpu::Sampler)>,
    grid_group: Option<wgpu::BindGroup>,
    /// The groups of the latest jobs with what each binds, most recent
    /// first. FSR2's passes bind one of two resource sets, alternating by
    /// frame (`ffx_fsr2.cpp:1056-1069`), so two are kept.
    groups: RefCell<Vec<(Vec<JobBinding>, wgpu::BindGroup)>>,
}

/// Groups each pipeline keeps (`Pipeline::groups`). Sized for multi-mip
/// optical-flow pyramid passes and triple-buffered frame-generation swap slots
/// so steady-state frames avoid per-frame `VkImageView`/`VkDescriptorSet` churn.
const KEPT_GROUPS: usize = 16;

/// What a compute job binds at one WGSL binding and array index: a texture,
/// whole for an SRV or one mip for a UAV, or a buffer range.
#[derive(Debug, PartialEq)]
struct JobBinding {
    binding: u32,
    array_index: u32,
    object: Object,
    /// The UAV mip of a texture.
    mip: Option<u32>,
    offset: u64,
    size: Option<u64>,
}

/// A job's constant buffer in the upload buffer of `stage_constants`.
struct StagedConstants {
    /// Its WGSL binding.
    binding: u32,
    offset: u64,
    size: u64,
}

struct EffectContext {
    // Only this context may execute or abandon its dispatch when dynamic
    // registrations are retired and their internal indices become reusable.
    jobs: Vec<FfxGpuJobDescription>,
    effect: FfxEffect,
    dynamic: Vec<usize>,
}

/// The wgpu `FfxInterface`. Share it with the SDK components as an
/// [`FfxInterfaceRef`] (see [`ffx_get_interface_wgpu`]).
pub struct FfxWgpuBackend {
    device: wgpu::Device,
    queue: Option<wgpu::Queue>,
    pipeline_cache: Option<std::sync::Arc<wgpu::PipelineCache>>,
    /// Reusable constant staging buffer and bump cursor reset at each
    /// `ffx_take_command_list_wgpu`, avoiding per-frame `create_buffer_init`.
    constant_staging: Option<wgpu::Buffer>,
    constant_staging_cursor: u64,
    frame_epoch: u64,
    fp16: bool,
    capabilities: Capabilities,
    reflections: reflections::Formats,
    /// By `FfxResourceInternal::internalIndex`; index 0 is the null resource.
    resources: Vec<Option<Resource>>,
    free_dynamic: Vec<usize>,
    handles: HashMap<usize, Handle>,
    next_handle: usize,
    external_handles: Vec<usize>,
    contexts: Vec<Option<EffectContext>>,
    /// By `FfxPipelineState::pipeline - 1`.
    pipelines: Vec<Option<Pipeline>>,
    // Uploads created before dispatch may belong to a shared resource context
    // that never dispatches jobs of its own. Drain them before the next effect.
    initializations: Vec<(u32, FfxGpuJobDescription)>,
    /// By `FfxCommandList - 1`.
    command_lists: Vec<Option<wgpu::CommandEncoder>>,
    grid: dispatch_grid::DispatchGrid,
    /// By format and the texels a component takes (`storage::Allocation`).
    clears: HashMap<(wgpu::TextureFormat, u32), wgpu::ComputePipeline>,
    /// Cached bind groups for `execute_clear` (`(texture, columns, color_bits)`),
    /// avoiding per-frame texture view, uniform buffer, bind group, and error scope
    /// churn when clearing the same internal textures each frame.
    clear_groups: Vec<(wgpu::Texture, u32, [u32; 4], wgpu::BindGroup)>,
    /// The second dispatch of a split SPD pass (`upscaler_spd`), by the
    /// pass's `FfxPipelineState::pipeline`: an index into `pipelines`.
    spd_tails: HashMap<usize, usize>,
    texture_buffers: Vec<TextureBuffer>,
    #[cfg(feature = "frame-generation")]
    output_variants: HashMap<(usize, wgpu::TextureFormat), usize>,
    texture_buffer_pipelines: HashMap<wgpu::TextureFormat, TextureBufferPipelines>,
    observer: Option<FfxWgpuJobObserver>,
    pass_timestamps: Option<FfxWgpuPassTimestamps>,
    /// The first job that stopped `execute_gpu_jobs` since
    /// `take_job_error`, whose result the SDK's dispatch ignores.
    job_error: Option<FfxWgpuJobError>,
    #[cfg(feature = "frame-generation")]
    frame_generation_configurator: Option<FfxWgpuFrameGenerationConfigurator>,
}

/// Timestamp query pairs for logical compute jobs in `execute_gpu_jobs`, in
/// order from `first`; jobs beyond `count` pairs are untimed. A split SPD job's
/// pair spans both physical passes. The SDK's
/// backends have no pass timing; this lets the application time its dispatch.
pub struct FfxWgpuPassTimestamps {
    pub query_set: wgpu::QuerySet,
    /// Query index of the first pass's beginning.
    pub first: u32,
    /// Pairs available.
    pub count: u32,
    /// Pairs written so far.
    pub used: std::cell::Cell<u32>,
}

/// A GPU job that stopped `execute_gpu_jobs`, which
/// [`FfxWgpuBackend::take_job_error`] reports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FfxWgpuJobError {
    /// `FFX_ERROR_BACKEND_API_ERROR` where wgpu rejected one of the job's
    /// objects (SDK-P28); otherwise the code of the backend's own refusal,
    /// such as `FFX_ERROR_INVALID_ARGUMENT`.
    pub code: FfxErrorCode,
    /// wgpu's message for the object it rejected, or which job the backend
    /// refused.
    pub message: String,
}

impl std::fmt::Display for FfxWgpuJobError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({:#x})", self.message, self.code)
    }
}

impl std::error::Error for FfxWgpuJobError {}

/// Why a job stopped: its code, and wgpu's message where wgpu rejected one
/// of its objects.
struct JobFailure {
    code: FfxErrorCode,
    rejection: Option<String>,
}

impl From<FfxErrorCode> for JobFailure {
    fn from(code: FfxErrorCode) -> Self {
        Self {
            code,
            rejection: None,
        }
    }
}

/// wgpu's validation and out-of-memory scopes around a job's object creation
/// (SDK-P28). wgpu reports an object it rejects when it is created, but the
/// error of recording it only at the encoder's `finish`, where it invalidates
/// the caller's whole encoder, so a job checks its new objects before
/// recording them. The fields drop in order, popping the inner scope first,
/// as wgpu requires.
///
/// Native wgpu resolves a pop at once. WebGPU resolves it after the call, so
/// a scope there could only take the error from the caller's own scopes and
/// uncaptured-error handler and drop it unread: none is pushed, and the
/// caller sees the error wgpu raised, with its message.
struct CreationScopes {
    out_of_memory: Option<wgpu::ErrorScopeGuard>,
    validation: Option<wgpu::ErrorScopeGuard>,
}

impl CreationScopes {
    fn push(device: &wgpu::Device) -> Self {
        let push =
            |filter| cfg!(not(target_arch = "wasm32")).then(|| device.push_error_scope(filter));
        let validation = push(wgpu::ErrorFilter::Validation);
        let out_of_memory = push(wgpu::ErrorFilter::OutOfMemory);
        Self {
            out_of_memory,
            validation,
        }
    }

    /// Fails with `FFX_ERROR_BACKEND_API_ERROR` and wgpu's message if wgpu
    /// rejected an object created inside the scopes.
    fn check(self) -> Result<(), JobFailure> {
        let Self {
            out_of_memory,
            validation,
        } = self;
        let out_of_memory = out_of_memory.and_then(|scope| resolved(scope.pop()));
        let validation = validation.and_then(|scope| resolved(scope.pop()));
        match validation.or(out_of_memory) {
            Some(error) => Err(JobFailure {
                code: FFX_ERROR_BACKEND_API_ERROR,
                rejection: Some(error.to_string()),
            }),
            None => Ok(()),
        }
    }
}

/// A popped scope's error, if its future is ready.
fn resolved(future: impl Future<Output = Option<wgpu::Error>>) -> Option<wgpu::Error> {
    let mut future = std::pin::pin!(future);
    match future
        .as_mut()
        .poll(&mut std::task::Context::from_waker(std::task::Waker::noop()))
    {
        std::task::Poll::Ready(error) => error,
        std::task::Poll::Pending => None,
    }
}

/// `ffxGetInterfaceDX12` for wgpu: a backend for `device`, and the same
/// backend as the components' `backendInterface`. Keep the concrete reference
/// for the command-list and resource functions.
pub fn ffx_get_interface_wgpu(
    device: &wgpu::Device,
) -> (Rc<RefCell<FfxWgpuBackend>>, FfxInterfaceRef) {
    let backend = Rc::new(RefCell::new(FfxWgpuBackend::new(device)));
    let interface: FfxInterfaceRef = backend.clone();
    (backend, interface)
}

/// As [`ffx_get_interface_wgpu`], with adapter format capabilities for the
/// reflections denoiser. Pass the adapter that created `device`.
pub fn ffx_get_interface_wgpu_with_adapter(
    device: &wgpu::Device,
    adapter: &wgpu::Adapter,
) -> (Rc<RefCell<FfxWgpuBackend>>, FfxInterfaceRef) {
    let (backend, interface) = ffx_get_interface_wgpu(device);
    backend.borrow_mut().reflections = reflections::Formats::for_adapter(device, adapter);
    (backend, interface)
}

impl FfxWgpuBackend {
    /// A backend for `device` using portable reflections storage formats.
    pub fn new(device: &wgpu::Device) -> Self {
        Self {
            device: device.clone(),
            queue: None,
            pipeline_cache: None,
            constant_staging: None,
            constant_staging_cursor: 0,
            frame_epoch: 0,
            reflections: reflections::Formats::default(),
            fp16: device.features().contains(wgpu::Features::SHADER_F16),
            capabilities: Capabilities::of(device.features()),
            resources: vec![None],
            free_dynamic: Vec::new(),
            handles: HashMap::new(),
            next_handle: 1,
            external_handles: Vec::new(),
            contexts: Vec::new(),
            pipelines: Vec::new(),
            initializations: Vec::new(),
            command_lists: Vec::new(),
            grid: dispatch_grid::DispatchGrid::new(device),
            clears: HashMap::new(),
            clear_groups: Vec::new(),
            spd_tails: HashMap::new(),
            texture_buffers: Vec::new(),
            #[cfg(feature = "frame-generation")]
            output_variants: HashMap::new(),
            texture_buffer_pipelines: HashMap::new(),
            observer: None,
            pass_timestamps: None,
            job_error: None,
            #[cfg(feature = "frame-generation")]
            frame_generation_configurator: None,
        }
    }

    /// Physical format for both caller-owned variance ping-pong textures.
    pub fn reflections_variance_format(&self) -> wgpu::TextureFormat {
        self.reflections.scalar
    }

    /// Report `fp16Supported` as `enabled` (and the device has `SHADER_F16`),
    /// as a device without 16-bit shader support would. Contexts created
    /// afterwards select FP32 permutations when `false`.
    pub fn set_fp16_supported(&mut self, enabled: bool) {
        self.fp16 = enabled && self.device.features().contains(wgpu::Features::SHADER_F16);
    }

    /// Sets the `wgpu::PipelineCache` used when compiling FidelityFX compute
    /// pipelines.
    pub fn set_pipeline_cache(&mut self, cache: Option<std::sync::Arc<wgpu::PipelineCache>>) {
        self.pipeline_cache = cache;
    }

    /// Attaches a `wgpu::Queue` so `stage_constants` reuses a persistent staging
    /// buffer via `queue.write_buffer` instead of allocating a new upload buffer
    /// on every dispatch.
    ///
    /// # Caller contract
    /// Each encoder returned by [`Self::ffx_take_command_list_wgpu`] must be
    /// submitted to `queue` before the next dispatch on this backend begins,
    /// because `ffx_take_command_list_wgpu` resets the staging cursor to 0 for
    /// the following command list.
    pub fn set_queue(&mut self, queue: wgpu::Queue) {
        self.queue = Some(queue);
    }

    /// `ffxGetCommandListDX12`: moves `encoder` into the backend and returns
    /// the `FfxCommandList` that dispatch descriptions carry.
    pub fn ffx_get_command_list_wgpu(&mut self, encoder: wgpu::CommandEncoder) -> FfxCommandList {
        if let Some(index) = self.command_lists.iter().position(Option::is_none) {
            self.command_lists[index] = Some(encoder);
            index + 1
        } else {
            self.command_lists.push(Some(encoder));
            self.command_lists.len()
        }
    }

    /// Returns the encoder of `command_list`, with every executed job recorded,
    /// and releases the handles of [`Self::ffx_get_resource_wgpu`].
    pub fn ffx_take_command_list_wgpu(
        &mut self,
        command_list: FfxCommandList,
    ) -> Option<wgpu::CommandEncoder> {
        let encoder = self
            .command_lists
            .get_mut(command_list.checked_sub(1)?)?
            .take()?;
        for handle in self.external_handles.drain(..) {
            self.handles.remove(&handle);
        }
        self.frame_epoch = self.frame_epoch.wrapping_add(1);
        self.constant_staging_cursor = 0;
        self.prune_texture_buffers();
        Some(encoder)
    }

    fn prune_texture_buffers(&mut self) {
        let epoch = self.frame_epoch;
        self.texture_buffers.retain(|backing| {
            epoch.saturating_sub(backing.last_used) <= 4
                || self
                    .handles
                    .values()
                    .any(|handle| handle.object == Object::Texture(backing.texture.clone()))
        });
    }

    /// `ffxGetResourceDX12`: an `FfxResource` for a caller texture, described
    /// by [`ffx_get_resource_description_wgpu`]. Valid until the next
    /// [`Self::ffx_take_command_list_wgpu`]. Each pass views the texture as its
    /// binding declares, e.g. as a cube for the environment map. Captures and
    /// copy sources need `COPY_SRC`; the output needs `COPY_DST`.
    pub fn ffx_get_resource_wgpu(
        &mut self,
        texture: &wgpu::Texture,
        name: &str,
        state: FfxResourceStates,
    ) -> FfxResource {
        let description = ffx_get_resource_description_wgpu(texture);
        self.external_resource(Object::Texture(texture.clone()), description, name, state)
    }

    /// A texture for a resource the SDK describes and the caller owns
    /// (FSR3's `ffxFsr3UpscalerGetSharedResourceDescriptions`), allocated as
    /// this backend allocates `effect`'s own: in the format of the device's
    /// resource set ([`resource_set`]), with the usages its passes need. Register it each frame with
    /// [`Self::ffx_get_described_resource_wgpu`]. The description's initial
    /// data is not uploaded.
    pub fn ffx_create_texture_wgpu(
        &self,
        effect: FfxEffect,
        description: &FfxCreateResourceDescription<'_>,
    ) -> Result<wgpu::Texture, FfxErrorCode> {
        if description.resource_description.r#type == FfxResourceType::Buffer {
            return Err(FFX_ERROR_INVALID_ARGUMENT);
        }
        match self.allocate(Some(effect), description)?.0 {
            Object::Texture(texture) => Ok(texture),
            Object::Buffer(_) => Err(FFX_ERROR_INVALID_ARGUMENT),
        }
    }

    /// As [`Self::ffx_get_resource_wgpu`], for a texture of
    /// [`Self::ffx_create_texture_wgpu`]: the resource keeps the SDK's
    /// `description`, which the texture's own format and size can differ
    /// from on the core resource set.
    pub fn ffx_get_described_resource_wgpu(
        &mut self,
        texture: &wgpu::Texture,
        description: FfxResourceDescription,
        name: &str,
        state: FfxResourceStates,
    ) -> FfxResource {
        self.external_resource(Object::Texture(texture.clone()), description, name, state)
    }

    /// Register a caller's buffer for this command list, with the same handle
    /// lifetime as [`Self::ffx_get_resource_wgpu`]. The SDK describes buffer
    /// sizes in 32-bit bytes. Give a structured buffer its element stride.
    pub fn ffx_get_buffer_resource_wgpu(
        &mut self,
        buffer: &wgpu::Buffer,
        stride: u32,
        name: &str,
        state: FfxResourceStates,
    ) -> Result<FfxResource, FfxErrorCode> {
        let mut usage = FFX_RESOURCE_USAGE_READ_ONLY;
        if buffer.usage().contains(wgpu::BufferUsages::STORAGE) {
            usage |= FFX_RESOURCE_USAGE_UAV;
        }
        if buffer.usage().contains(wgpu::BufferUsages::INDIRECT) {
            usage |= FFX_RESOURCE_USAGE_INDIRECT;
        }
        let description = FfxResourceDescription {
            r#type: FfxResourceType::Buffer,
            format: FfxSurfaceFormat::Unknown,
            width: u32::try_from(buffer.size()).map_err(|_| FFX_ERROR_OUT_OF_RANGE)?,
            height: stride,
            usage,
            ..Default::default()
        };
        Ok(self.external_resource(Object::Buffer(buffer.clone()), description, name, state))
    }

    fn external_resource(
        &mut self,
        object: Object,
        description: FfxResourceDescription,
        name: &str,
        state: FfxResourceStates,
    ) -> FfxResource {
        let handle = self.insert_handle(Handle {
            object,
            description,
            name: name.to_owned(),
        });
        self.external_handles.push(handle);
        FfxResource {
            resource: handle,
            description,
            state,
            name: name.to_owned(),
        }
    }

    /// Resolve a live external resource for a presentation callback. The clone
    /// retains the allocation, not a snapshot of its contents.
    pub fn ffx_texture_wgpu(&self, resource: &FfxResource) -> Option<wgpu::Texture> {
        match &self.handles.get(&resource.resource)?.object {
            Object::Texture(texture) => Some(texture.clone()),
            _ => None,
        }
    }

    /// Borrow the current command encoder to record a custom presentation
    /// callback. Resolve resource handles before borrowing this encoder.
    pub fn ffx_command_encoder_wgpu(
        &mut self,
        command_list: FfxCommandList,
    ) -> Option<&mut wgpu::CommandEncoder> {
        self.command_lists
            .get_mut(command_list.checked_sub(1)?)?
            .as_mut()
    }

    /// The first job that stopped `execute_gpu_jobs` since the last call, if
    /// any. A failed job records nothing invalid and the jobs after it are not
    /// executed (SDK-P28): a job whose new views or bind group wgpu rejects
    /// fails with `FFX_ERROR_BACKEND_API_ERROR` and wgpu's message before
    /// recording them. The SDK's dispatch (for example
    /// `ffxFsr2ContextDispatch`) ignores `fpExecuteGpuJobs`'s result, so check
    /// this after taking the command list back: the effect's output is
    /// undefined for the frame.
    pub fn take_job_error(&mut self) -> Option<FfxWgpuJobError> {
        self.job_error.take()
    }

    /// Observe every job that `execute_gpu_jobs` records, or stop with `None`.
    pub fn set_job_observer(&mut self, observer: Option<FfxWgpuJobObserver>) {
        self.observer = observer;
    }

    /// Connect `fpSwapChainConfigureFrameGeneration` to the application's
    /// presentation scheduler. wgpu surfaces do not expose the SDK's DXGI or
    /// Vulkan proxy-swapchain interface. Without an adapter configuration
    /// returns `FFX_ERROR_BACKEND_API_ERROR`.
    #[cfg(feature = "frame-generation")]
    pub fn set_frame_generation_configurator(
        &mut self,
        configurator: Option<FfxWgpuFrameGenerationConfigurator>,
    ) {
        self.frame_generation_configurator = configurator;
    }

    /// Time the compute passes that later dispatches record, or stop with
    /// `None`; returns the previous pool with its `used` count.
    pub fn set_pass_timestamps(
        &mut self,
        timestamps: Option<FfxWgpuPassTimestamps>,
    ) -> Option<FfxWgpuPassTimestamps> {
        std::mem::replace(&mut self.pass_timestamps, timestamps)
    }

    fn timestamp_writes(&self) -> Option<wgpu::ComputePassTimestampWrites<'_>> {
        let pool = self.pass_timestamps.as_ref()?;
        let used = pool.used.get();
        (used < pool.count).then(|| {
            pool.used.set(used + 1);
            let index = pool.first + used * 2;
            wgpu::ComputePassTimestampWrites {
                query_set: &pool.query_set,
                beginning_of_pass_write_index: Some(index),
                end_of_pass_write_index: Some(index + 1),
            }
        })
    }

    fn insert_handle(&mut self, handle: Handle) -> usize {
        let id = self.next_handle;
        self.next_handle += 1;
        self.handles.insert(id, handle);
        id
    }

    fn resource(&self, resource: FfxResourceInternal) -> Result<&Resource, FfxErrorCode> {
        usize::try_from(resource.internal_index)
            .ok()
            .and_then(|index| self.resources.get(index))
            .and_then(Option::as_ref)
            .ok_or(FFX_ERROR_INVALID_ARGUMENT)
    }

    fn insert_static(&mut self, resource: Resource) -> FfxResourceInternal {
        self.resources.push(Some(resource));
        FfxResourceInternal {
            internal_index: i32::try_from(self.resources.len() - 1).unwrap(),
        }
    }

    fn texture(&self, resource: FfxResourceInternal) -> Result<&wgpu::Texture, FfxErrorCode> {
        match &self.resource(resource)?.handle.object {
            Object::Texture(texture) => Ok(texture),
            Object::Buffer(_) => Err(FFX_ERROR_INVALID_ARGUMENT),
        }
    }

    fn pipeline(&self, state: &FfxPipelineState) -> Result<&Pipeline, FfxErrorCode> {
        state
            .pipeline
            .checked_sub(1)
            .and_then(|index| self.pipelines.get(index))
            .and_then(Option::as_ref)
            .ok_or(FFX_ERROR_INVALID_ARGUMENT)
    }

    /// The clear of a texture of `format`. With `columns` above one, each
    /// texel of the SDK's description is that many texels side by side, a
    /// component each (`storage::Allocation`), and takes the colour's.
    fn clear_pipeline(
        &mut self,
        format: wgpu::TextureFormat,
        columns: u32,
    ) -> Result<wgpu::ComputePipeline, FfxErrorCode> {
        if let Some(pipeline) = self.clears.get(&(format, columns)) {
            return Ok(pipeline.clone());
        }
        let storage = storage_format_name(format).ok_or(FFX_ERROR_INVALID_ARGUMENT)?;
        let value = match format {
            wgpu::TextureFormat::R32Uint | wgpu::TextureFormat::R8Uint => {
                "bitcast<vec4<u32>>(color)".to_owned()
            }
            wgpu::TextureFormat::Rg16Sint => "bitcast<vec4<i32>>(color)".to_owned(),
            _ if columns > 1 => format!("vec4<f32>(color[id.x % {columns}u])"),
            _ => "color".to_owned(),
        };
        let module = self
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("FFX_GPU_JOB_CLEAR_FLOAT"),
                source: wgpu::ShaderSource::Wgsl(
                    format!(
                        "@group(0) @binding(0) var cleared: texture_storage_2d<{storage}, write>;
@group(0) @binding(1) var<uniform> color: vec4<f32>;
@compute @workgroup_size(8, 8) fn main(@builtin(global_invocation_id) id: vec3<u32>) {{
    let size = textureDimensions(cleared);
    if (id.x < size.x && id.y < size.y) {{ textureStore(cleared, id.xy, {value}); }}
}}"
                    )
                    .into(),
                ),
            });
        let pipeline = self
            .device
            .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("FFX_GPU_JOB_CLEAR_FLOAT"),
                layout: None,
                module: &module,
                entry_point: Some("main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                cache: self.pipeline_cache.as_deref(),
            });
        self.clears.insert((format, columns), pipeline.clone());
        Ok(pipeline)
    }

    /// `ClearUnorderedAccessViewFloat` on the target's UAV (mip 0), as a
    /// storage write of `color`.
    fn execute_clear(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        clear: &FfxClearFloatJobDescription,
    ) -> Result<(), JobFailure> {
        if let Object::Buffer(buffer) = &self.resource(clear.target)?.handle.object {
            // A texture backed by a buffer (`back_buffer_bindings`): zero is
            // zero in every format; other colours would need the format's
            // conversion, which no SDK recipe clears such a texture with.
            if clear.color != [0.0; 4] {
                return Err(FFX_ERROR_INVALID_ARGUMENT.into());
            }
            encoder.clear_buffer(buffer, 0, None);
            return Ok(());
        }
        let texture = self.texture(clear.target)?.clone();
        // Fast path: if this texture already has a buffer backing and is cleared
        // to zero, clear its buffer directly and mark it BufferDirty instead of
        // running a clear compute pass followed by a `to_buffer` transfer pass.
        if clear.color == [0.0; 4]
            && let Some(backing) = self
                .texture_buffers
                .iter_mut()
                .find(|backing| backing.texture == texture)
        {
            encoder.clear_buffer(&backing.buffer, 0, None);
            backing.sync = TextureBufferSync::BufferDirty;
            backing.last_used = self.frame_epoch;
            return Ok(());
        }
        // Only zero is used for narrow integer formats by the SDK; their
        // nonzero ClearFloat conversion is not part of this backend contract.
        if matches!(
            texture.format(),
            wgpu::TextureFormat::R8Uint | wgpu::TextureFormat::Rg16Sint
        ) && clear.color != [0.0; 4]
        {
            return Err(FFX_ERROR_INVALID_ARGUMENT.into());
        }
        let columns = self.resource(clear.target)?.columns;
        let pipeline = self.clear_pipeline(texture.format(), columns)?;
        let color_bits = clear.color.map(f32::to_bits);
        let group = if let Some(pos) = self
            .clear_groups
            .iter()
            .position(|(t, c, bits, _)| *t == texture && *c == columns && *bits == color_bits)
        {
            self.clear_groups[pos].3.clone()
        } else {
            let scopes = CreationScopes::push(&self.device);
            let view = texture.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2),
                mip_level_count: Some(1),
                array_layer_count: Some(1),
                ..Default::default()
            });
            let color = self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("FfxClearFloatJobDescription::color"),
                    contents: bytemuck::cast_slice(&clear.color),
                    usage: wgpu::BufferUsages::UNIFORM,
                });
            let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("FFX_GPU_JOB_CLEAR_FLOAT"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: color.as_entire_binding(),
                    },
                ],
            });
            scopes.check()?;
            if self.clear_groups.len() >= 32 {
                self.clear_groups.remove(0);
            }
            self.clear_groups
                .push((texture.clone(), columns, color_bits, group.clone()));
            group
        };
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("FFX_GPU_JOB_CLEAR_FLOAT"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(texture.width().div_ceil(8), texture.height().div_ceil(8), 1);
        if let Some(backing) = self
            .texture_buffers
            .iter_mut()
            .find(|backing| backing.texture == texture)
        {
            backing.sync = TextureBufferSync::TextureDirty;
            backing.last_used = self.frame_epoch;
        }
        Ok(())
    }

    fn execute_copy(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        copy: &FfxCopyJobDescription,
    ) -> Result<(), FfxErrorCode> {
        let src_obj = self.resource(copy.src)?.handle.object.clone();
        let dst_obj = self.resource(copy.dst)?.handle.object.clone();
        let src_row_pitch = self.resource(copy.src)?.upload_row_pitch;
        if let Object::Texture(from) = &src_obj {
            self.ensure_texture_synced(encoder, from)?;
        }
        match (&src_obj, &dst_obj) {
            (Object::Buffer(from), Object::Buffer(to)) => {
                let size = if copy.size == 0 {
                    from.size() - u64::from(copy.src_offset)
                } else {
                    u64::from(copy.size)
                };
                encoder.copy_buffer_to_buffer(
                    from,
                    u64::from(copy.src_offset),
                    to,
                    u64::from(copy.dst_offset),
                    size,
                );
            }
            (Object::Buffer(from), Object::Texture(to)) => {
                let row_pitch = src_row_pitch.ok_or(FFX_ERROR_INVALID_ARGUMENT)?;
                encoder.copy_buffer_to_texture(
                    wgpu::TexelCopyBufferInfo {
                        buffer: from,
                        layout: wgpu::TexelCopyBufferLayout {
                            offset: u64::from(copy.src_offset),
                            bytes_per_row: Some(row_pitch),
                            rows_per_image: Some(to.height()),
                        },
                    },
                    to.as_image_copy(),
                    to.size(),
                );
            }
            (Object::Texture(from), Object::Texture(to)) => {
                // If the copy only overwrites part of `to`, flush any pending
                // buffer-side writes on `to` first so untouched texels are kept.
                if from.size() != to.size() {
                    self.ensure_texture_synced(encoder, to)?;
                }
                // The whole source subresource, which may be smaller than the
                // destination (SDK-P8).
                encoder.copy_texture_to_texture(
                    from.as_image_copy(),
                    to.as_image_copy(),
                    wgpu::Extent3d {
                        width: from.width(),
                        height: from.height(),
                        depth_or_array_layers: from.depth_or_array_layers(),
                    },
                );
            }
            (Object::Texture(_), Object::Buffer(_)) => return Err(FFX_ERROR_INVALID_ARGUMENT),
        }
        if let Object::Texture(to) = &dst_obj
            && let Some(backing) = self
                .texture_buffers
                .iter_mut()
                .find(|backing| backing.texture == *to)
        {
            backing.sync = TextureBufferSync::TextureDirty;
            backing.last_used = self.frame_epoch;
        }
        Ok(())
    }

    /// What `job` binds, in its pipeline's binding order.
    fn job_bindings(
        &self,
        pipeline: &Pipeline,
        job: &FfxComputeJobDescription,
    ) -> Result<Vec<JobBinding>, FfxErrorCode> {
        let state = &job.pipeline;
        let mut bindings = Vec::new();
        let mut bind = |binding: u32, array_index, object, mip, offset, size| {
            bindings.push(JobBinding {
                binding,
                array_index,
                object,
                mip,
                offset,
                size,
            });
        };
        for (binding, srv) in state.srv_texture_bindings.iter().zip(&job.srv_textures) {
            let wgsl = FFX_WGSL_BINDING_OFFSET_SRV + binding.slot_index;
            let object = self.texture_binding_object(pipeline, wgsl, srv.resource)?;
            bind(wgsl, binding.array_index, object, None, 0, None);
        }
        for (binding, uav) in state.uav_texture_bindings.iter().zip(&job.uav_textures) {
            let wgsl = FFX_WGSL_BINDING_OFFSET_UAV + binding.slot_index;
            let entry = pipeline
                .entries
                .get(&wgsl)
                .ok_or(FFX_ERROR_INVALID_ARGUMENT)?;
            let object = self.texture_binding_object(pipeline, wgsl, uav.resource)?;
            // Buffer bindings were prepared by `back_buffer_bindings`.
            let as_buffer = matches!(entry.ty, wgpu::BindingType::Buffer { .. });
            let mip = match (&object, as_buffer) {
                (Object::Buffer(_), true) => None,
                (Object::Texture(_), false) => {
                    #[cfg(feature = "frame-generation")]
                    use sp_fidelity::frameinterpolation::FfxFrameInterpolationPass as Pass;
                    // FI declares all twelve SPD mip UAVs. Preserve the requested
                    // mip here so absent, unused mips get distinct inert views.
                    #[cfg(not(feature = "frame-generation"))]
                    let fi_spd = false;
                    #[cfg(feature = "frame-generation")]
                    let fi_spd = pipeline.effect == FfxEffect::FrameInterpolation
                        && (pipeline.pass == Pass::InpaintingPyramid as u32
                            || pipeline.pass == Pass::GameVectorFieldInpaintingPyramid as u32);
                    // The reduced resource sets bind their mips write-only,
                    // and WebGPU rejects two writable views of one mip in a
                    // group, which the last mip standing in for an absent
                    // one would be: an absent mip gets its own inert view
                    // there too, and stores to it are discarded (SDK-P38).
                    Some(
                        if fi_spd || self.capabilities.set != FfxWgpuResourceSet::Sdk {
                            uav.mip
                        } else {
                            object.uav_mip(uav.mip)
                        },
                    )
                }
                _ => return Err(FFX_ERROR_INVALID_ARGUMENT),
            };
            bind(wgsl, binding.array_index, object, mip, 0, None);
        }
        let srv_buffers = state.srv_buffer_bindings.iter().zip(
            job.srv_buffers
                .iter()
                .map(|b| (b.resource, b.offset, b.size)),
        );
        let uav_buffers = state.uav_buffer_bindings.iter().zip(
            job.uav_buffers
                .iter()
                .map(|b| (b.resource, b.offset, b.size)),
        );
        for (offset, (binding, (resource, start, size))) in srv_buffers
            .map(|b| (FFX_WGSL_BINDING_OFFSET_SRV, b))
            .chain(uav_buffers.map(|b| (FFX_WGSL_BINDING_OFFSET_UAV, b)))
        {
            let object = self.resource(resource)?.handle.object.clone();
            if !matches!(object, Object::Buffer(_)) {
                return Err(FFX_ERROR_INVALID_ARGUMENT);
            }
            bind(
                offset + binding.slot_index,
                binding.array_index,
                object,
                None,
                u64::from(start),
                (size != 0).then_some(u64::from(size)),
            );
        }
        Ok(bindings)
    }

    /// A group of `pipeline` binding `bindings`, its constant buffers and its
    /// samplers.
    fn bind_group(
        &self,
        pipeline: &Pipeline,
        label: &str,
        bindings: &[JobBinding],
    ) -> Result<wgpu::BindGroup, FfxErrorCode> {
        let entry = |binding: u32| {
            pipeline
                .entries
                .get(&binding)
                .ok_or(FFX_ERROR_INVALID_ARGUMENT)
        };
        // Texture views by WGSL binding and array index, and buffers by WGSL
        // binding: SRV/UAV buffer ranges, textures backed by buffers and the
        // constants.
        let mut views: Vec<(u32, Vec<Option<wgpu::TextureView>>)> = Vec::new();
        let mut buffers: Vec<(u32, &wgpu::Buffer, u64, Option<u64>)> = Vec::new();
        for b in bindings {
            let texture = match &b.object {
                Object::Buffer(buffer) => {
                    buffers.push((b.binding, buffer, b.offset, b.size));
                    continue;
                }
                Object::Texture(texture) => texture,
            };
            let view = if b.mip.is_some_and(|mip| mip >= texture.mip_level_count()) {
                // SPD guards every absent mip by its dispatched mip count
                // (ffx_spd.h:496-511,538). Aliasing these unused views to the
                // last real mip mixes read/write usages forbidden by wgpu.
                self.device
                    .create_texture(&wgpu::TextureDescriptor {
                        label: Some("FidelityFX unused SPD mip"),
                        size: wgpu::Extent3d {
                            width: 1,
                            height: 1,
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: texture.format(),
                        usage: wgpu::TextureUsages::STORAGE_BINDING,
                        view_formats: &[],
                    })
                    .create_view(&wgpu::TextureViewDescriptor::default())
            } else if let Some(mip) = b.mip {
                texture.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_mip_level: mip,
                    mip_level_count: Some(1),
                    array_layer_count: Some(1),
                    ..Default::default()
                })
            } else {
                let wgpu::BindingType::Texture { view_dimension, .. } = entry(b.binding)?.ty else {
                    return Err(FFX_ERROR_INVALID_ARGUMENT);
                };
                texture.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(view_dimension),
                    aspect: if texture.format().is_depth_stencil_format() {
                        wgpu::TextureAspect::DepthOnly
                    } else {
                        wgpu::TextureAspect::All
                    },
                    ..Default::default()
                })
            };
            let count = entry(b.binding)?.count.map_or(1, NonZeroU32::get) as usize;
            let index = if let Some(index) = views.iter().position(|(w, _)| *w == b.binding) {
                index
            } else {
                views.push((b.binding, vec![None; count]));
                views.len() - 1
            };
            *views[index]
                .1
                .get_mut(b.array_index as usize)
                .ok_or(FFX_ERROR_INVALID_ARGUMENT)? = Some(view);
        }
        let views = views
            .into_iter()
            .map(|(binding, views)| {
                let views: Option<Vec<_>> = views.into_iter().collect();
                views
                    .map(|views| (binding, views))
                    .ok_or(FFX_ERROR_INVALID_ARGUMENT)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let view_refs: Vec<(u32, Vec<&wgpu::TextureView>)> = views
            .iter()
            .map(|(binding, views)| (*binding, views.iter().collect()))
            .collect();
        for (binding, buffer) in &pipeline.constants {
            buffers.push((*binding, buffer, 0, None));
        }

        let mut entries: Vec<wgpu::BindGroupEntry> = Vec::new();
        for (binding, views) in &view_refs {
            entries.push(wgpu::BindGroupEntry {
                binding: *binding,
                resource: if entry(*binding)?.count.is_some() {
                    wgpu::BindingResource::TextureViewArray(views)
                } else {
                    wgpu::BindingResource::TextureView(views[0])
                },
            });
        }
        for (binding, buffer, offset, size) in buffers {
            entries.push(wgpu::BindGroupEntry {
                binding,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer,
                    offset,
                    size: size.and_then(std::num::NonZeroU64::new),
                }),
            });
        }
        for (binding, sampler) in &pipeline.samplers {
            entries.push(wgpu::BindGroupEntry {
                binding: *binding,
                resource: wgpu::BindingResource::Sampler(sampler),
            });
        }
        Ok(self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(label),
            layout: &pipeline.layout,
            entries: &entries,
        }))
    }

    /// Every compute job's constant buffers in one upload buffer, as the
    /// SDK's DX12 backend copies them into its upload ring
    /// (`FallbackConstantAllocator` in `ffx_dx12.cpp`): each zero-padded or
    /// cut to its WGSL struct, which the shader reads no further than. Per
    /// job, each constant buffer's WGSL binding, offset and size; a job whose
    /// pipeline is invalid stages nothing and fails when it executes.
    fn stage_constants(
        &mut self,
        jobs: &[FfxGpuJobDescription],
    ) -> (Option<wgpu::Buffer>, Vec<Vec<StagedConstants>>) {
        let mut words: Vec<u32> = Vec::new();
        let mut ranges = Vec::with_capacity(jobs.len());
        let base_offset = if self.queue.is_some() {
            self.constant_staging_cursor
        } else {
            0
        };
        for job in jobs {
            let mut job_ranges = Vec::new();
            if let FfxGpuJobDescriptor::Compute(compute) = &job.descriptor
                && let Ok(pipeline) = self.pipeline(&compute.pipeline)
            {
                let cbs = compute.pipeline.constant_buffer_bindings.iter();
                for (binding, cb) in cbs.zip(&compute.cbs) {
                    let wgsl = FFX_WGSL_BINDING_OFFSET_CBV + binding.slot_index;
                    let Some(size) = pipeline.constant_sizes.get(&wgsl) else {
                        continue;
                    };
                    let start = words.len();
                    words.extend_from_slice(&cb.data[..cb.num_32bit_entries as usize]);
                    words.resize(start + size.div_ceil(4) as usize, 0);
                    job_ranges.push(StagedConstants {
                        binding: wgsl,
                        offset: base_offset + start as u64 * 4,
                        size: (words.len() - start) as u64 * 4,
                    });
                }
            }
            ranges.push(job_ranges);
        }
        if words.is_empty() {
            return (None, ranges);
        }
        let bytes: &[u8] = bytemuck::cast_slice(&words);
        let upload = if let Some(queue) = self.queue.as_ref() {
            let needed = base_offset + bytes.len() as u64;
            let need_realloc = self
                .constant_staging
                .as_ref()
                .is_none_or(|buf| buf.size() < needed);
            if need_realloc {
                let cap = needed.next_power_of_two().max(64 * 1024);
                let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("FfxConstantBuffer staging"),
                    size: cap,
                    usage: wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                self.constant_staging = Some(buf);
                // Reallocating mid-frame resets the active buffer; if cursor was
                // non-zero (multiple execute_gpu_jobs in one encoder), earlier
                // jobs already referenced the old buffer, which stays alive via
                // its clone in the encoder. Start at `base_offset` cleanly.
            }
            let buf = self.constant_staging.as_ref().unwrap();
            queue.write_buffer(buf, base_offset, bytes);
            self.constant_staging_cursor = needed.next_multiple_of(16);
            Some(buf.clone())
        } else {
            Some(
                self.device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("FfxConstantBuffer upload"),
                        contents: bytes,
                        usage: wgpu::BufferUsages::COPY_SRC,
                    }),
            )
        };
        (upload, ranges)
    }

    /// Records `job` with the constants `stage_constants` staged for it in
    /// `upload`. Its pipeline keeps the group it binds while later jobs bind
    /// the same resources (`Pipeline::groups`).
    fn execute_compute(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        job: &FfxComputeJobDescription,
        upload: Option<&wgpu::Buffer>,
        constants: &[StagedConstants],
        hoisted_constants: bool,
    ) -> Result<(), JobFailure> {
        #[cfg(feature = "frame-generation")]
        let output = self.output_format(job)?;
        #[cfg(not(feature = "frame-generation"))]
        let pipeline = self.pipeline(&job.pipeline)?;
        #[cfg(feature = "frame-generation")]
        let pipeline = if let Some(format) = output
            && let Some(index) = self.output_variants.get(&(job.pipeline.pipeline, format))
        {
            self.pipelines[*index]
                .as_ref()
                .ok_or(FFX_ERROR_INVALID_ARGUMENT)?
        } else {
            self.pipeline(&job.pipeline)?
        };
        let state = &job.pipeline;
        let bindings = self.job_bindings(pipeline, job)?;
        let group = self.kept_group(pipeline, &state.name, bindings)?;
        // A split SPD pass's second dispatch (`spd_tail_pipeline`), where the
        // job reduces beyond mip 5: SPD does nothing above it otherwise
        // (`SpdDownsample`, `mips <= 6`).
        let tail = match self.spd_tails.get(&job.pipeline.pipeline) {
            Some(index)
                if state
                    .constant_buffer_bindings
                    .iter()
                    .zip(&job.cbs)
                    .any(|(binding, cb)| binding.name == "cbSPD" && cb.data[0] > 6) =>
            {
                let tail = self.pipelines[*index]
                    .as_ref()
                    .ok_or(FFX_ERROR_INVALID_ARGUMENT)?;
                let bindings = self.job_bindings(tail, job)?;
                Some((
                    &tail.pipeline,
                    self.kept_group(tail, "FidelityFX SPD tail", bindings)?,
                ))
            }
            _ => None,
        };
        if !hoisted_constants {
            for binding in &state.constant_buffer_bindings {
                let wgsl = FFX_WGSL_BINDING_OFFSET_CBV + binding.slot_index;
                let staged = constants
                    .iter()
                    .find(|staged| staged.binding == wgsl)
                    .ok_or(FFX_ERROR_INVALID_ARGUMENT)?;
                let (_, buffer) = pipeline
                    .constants
                    .iter()
                    .find(|(constant, _)| *constant == wgsl)
                    .ok_or(FFX_ERROR_INVALID_ARGUMENT)?;
                let upload = upload.ok_or(FFX_ERROR_INVALID_ARGUMENT)?;
                encoder.copy_buffer_to_buffer(upload, staged.offset, buffer, 0, staged.size);
            }
        }

        if let Some(grid_group) = &pipeline.grid_group {
            let Object::Buffer(arguments) = &self.resource(job.cmd_argument)?.handle.object else {
                return Err(FFX_ERROR_INVALID_ARGUMENT.into());
            };
            self.grid
                .prepare(&self.device, encoder, arguments, job.cmd_argument_offset);
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some(&state.name),
                timestamp_writes: self.timestamp_writes(),
            });
            pass.set_pipeline(&pipeline.pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.set_bind_group(1, grid_group, &[]);
            pass.dispatch_workgroups_indirect(&self.grid.arguments, 0);
        } else {
            #[cfg(not(feature = "frame-generation"))]
            let epilogue: Option<&wgpu::ComputePipeline> = None;
            #[cfg(feature = "frame-generation")]
            let epilogue = pipeline.spd_epilogue.as_ref().filter(|_| {
                state
                    .constant_buffer_bindings
                    .iter()
                    .zip(&job.cbs)
                    .any(|(binding, cb)| binding.name == "cbInpaintingPyramid" && cb.data[0] > 6)
            });
            let mut timestamps = self.timestamp_writes();
            let epilogue_timestamps = if epilogue.is_some() || tail.is_some() {
                timestamps
                    .as_mut()
                    .map(|writes| wgpu::ComputePassTimestampWrites {
                        query_set: writes.query_set,
                        beginning_of_pass_write_index: None,
                        end_of_pass_write_index: writes.end_of_pass_write_index.take(),
                    })
            } else {
                None
            };
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some(&state.name),
                timestamp_writes: timestamps,
            });
            pass.set_pipeline(&pipeline.pipeline);
            pass.set_bind_group(0, &group, &[]);
            let [x, y, z] = job.dimensions;
            pass.dispatch_workgroups(x, y, z);
            drop(pass);
            if let Some(epilogue) = epilogue {
                // WGSL has no device-wide acquire/release equivalent for AMD's
                // globallycoherent mip-5 handoff. Separate passes publish all
                // tile writes before the unchanged SPD tail reads them.
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("FidelityFX SPD epilogue"),
                    timestamp_writes: epilogue_timestamps,
                });
                pass.set_pipeline(epilogue);
                pass.set_bind_group(0, &group, &[]);
                pass.dispatch_workgroups(1, 1, z);
            } else if let Some((tail, group)) = &tail {
                // The tiles' writes are complete before the one workgroup
                // that reduces them begins, as in the epilogue above.
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("FidelityFX SPD tail"),
                    timestamp_writes: epilogue_timestamps,
                });
                pass.set_pipeline(tail);
                pass.set_bind_group(0, group, &[]);
                pass.dispatch_workgroups(1, 1, z);
            }
        }
        Ok(())
    }

    #[cfg(feature = "frame-generation")]
    fn output_format(
        &self,
        job: &FfxComputeJobDescription,
    ) -> Result<Option<wgpu::TextureFormat>, FfxErrorCode> {
        if self.pipeline(&job.pipeline)?.output_source.is_none() {
            return Ok(None);
        }
        let resource = job
            .pipeline
            .uav_texture_bindings
            .iter()
            .zip(&job.uav_textures)
            .find(|(binding, _)| binding.name == "rw_output")
            .ok_or(FFX_ERROR_INVALID_ARGUMENT)?
            .1
            .resource;
        Ok(Some(self.texture(resource)?.format()))
    }

    #[cfg(feature = "frame-generation")]
    fn prepare_output_pipeline(
        &mut self,
        job: &FfxComputeJobDescription,
    ) -> Result<(), JobFailure> {
        let Some(format) = self.output_format(job)? else {
            return Ok(());
        };
        if format == wgpu::TextureFormat::Rgba16Float
            || self
                .output_variants
                .contains_key(&(job.pipeline.pipeline, format))
        {
            return Ok(());
        }
        let original = self.pipeline(&job.pipeline)?;
        let storage = storage_format_name(format).ok_or(FFX_ERROR_INVALID_ARGUMENT)?;
        let source = original.output_source.as_ref().unwrap().replace(
            "var rw_output: texture_storage_2d<rgba16float,",
            &format!("var rw_output: texture_storage_2d<{storage},"),
        );
        let reflection = Reflection::new(&source)?;
        let entries = original
            .entries
            .iter()
            .map(|(binding, entry)| {
                let mut entry = *entry;
                entry.ty = reflection.binding(*binding)?.0;
                Ok((*binding, entry))
            })
            .collect::<Result<HashMap<_, _>, FfxErrorCode>>()?;
        let mut layout_entries: Vec<_> = entries.values().copied().collect();
        layout_entries.sort_by_key(|entry| entry.binding);
        let scopes = CreationScopes::push(&self.device);
        let layout = self
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(&job.pipeline.name),
                entries: &layout_entries,
            });
        let pipeline_layout = self
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(&job.pipeline.name),
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            });
        let module = self
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(&job.pipeline.name),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            });
        let pipeline = self
            .device
            .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(&job.pipeline.name),
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some(FFX_WGSL_ENTRY_POINT),
                compilation_options: Default::default(),
                cache: self.pipeline_cache.as_deref(),
            });
        scopes.check()?;
        let variant = Pipeline {
            effect_context_id: original.effect_context_id,
            effect: original.effect,
            pass: original.pass,
            pipeline,
            layout,
            entries,
            output_source: None,
            spd_epilogue: None,
            constant_sizes: original.constant_sizes.clone(),
            constants: original.constants.clone(),
            samplers: original.samplers.clone(),
            grid_group: None,
            groups: RefCell::new(Vec::new()),
        };
        let index = self.pipelines.len();
        self.pipelines.push(Some(variant));
        self.output_variants
            .insert((job.pipeline.pipeline, format), index);
        Ok(())
    }

    /// The wgpu object of a resource `effect` creates, its size in bytes and
    /// the texels each of its description's takes (`Resource::columns`).
    fn allocate(
        &self,
        effect: Option<FfxEffect>,
        d: &FfxCreateResourceDescription,
    ) -> Result<(Object, u64, u32), FfxErrorCode> {
        let description = d.resource_description;
        let widen_spd = effect == Some(FfxEffect::Fsr3Upscaler)
            && d.id == sp_fidelity::fsr3upscaler::resources::FFX_FSR3UPSCALER_RESOURCE_IDENTIFIER_SPD_MIPS;
        let mut allocation = *d;
        // Optical flow's optional 1D allocations still have Texture2D HLSL
        // bindings (ffx_opticalflow_callbacks_hlsl.h:209,250-265). wgpu
        // requires matching dimensions; retain the SDK description above.
        if effect == Some(FfxEffect::OpticalFlow)
            && description.r#type == FfxResourceType::Texture1D
        {
            allocation.resource_description.r#type = FfxResourceType::Texture2D;
        }
        // An upscaler's resource on a set other than the SDK's.
        let core = effect
            .filter(|effect| {
                matches!(effect, FfxEffect::Fsr2 | FfxEffect::Fsr3Upscaler)
                    && description.r#type != FfxResourceType::Buffer
            })
            .and_then(|effect| storage::allocation(self.capabilities.set, effect, d));
        if let Some(core) = core {
            allocation.resource_description.width *= core.columns;
        }
        create_object(
            &self.device,
            &allocation,
            if effect == Some(FfxEffect::Denoiser) {
                self.reflections.storage_override(&description)
            } else if let Some(core) = core {
                Some(core.format)
            } else {
                widen_spd.then_some(wgpu::TextureFormat::Rgba16Float)
            },
            self.device
                .features()
                .contains(wgpu::Features::TEXTURE_ATOMIC),
        )
        .map(|(object, bytes)| (object, bytes, core.map_or(1, |core| core.columns)))
    }

    /// The port's WGSL for `blob`, as this device's capabilities select it.
    /// A device with every feature of `required_features` gets the SDK's
    /// source, unchanged but for the two dispatches of a split SPD pass
    /// (`spd_phase`).
    fn wgsl_source(
        &self,
        effect: FfxEffect,
        blob: &FfxShaderBlob,
        spd_phase: Option<FfxWgslSpdPhase>,
    ) -> Result<String, FfxErrorCode> {
        let options = FfxWgslUpscalerOptions {
            spd_phase,
            ..self.capabilities.wgsl(effect)
        };
        let source = if effect == FfxEffect::Denoiser {
            self.reflections.shader(blob, self.device.features())
        } else if options == FfxWgslUpscalerOptions::default() {
            ffx_get_wgsl_source(blob)
        } else {
            ffx_get_upscaler_wgsl_source(blob, options)
        }
        .ok_or(FFX_ERROR_BACKEND_API_ERROR)?;
        Ok(if options.core_formats {
            storage::declare(source)
        } else if effect == FfxEffect::Fsr3Upscaler {
            // Metal cannot read and write `Rg16Float` in one pass; the SPD
            // mips are allocated as `Rgba16Float` (`create_resource`). A
            // split SPD pass binds them write-only and read-only, and they
            // are its only `Rg16Float` UAVs.
            let access = if spd_phase.is_some() {
                ""
            } else {
                " read_write>"
            };
            source.replace(
                &format!("texture_storage_2d<rg16float,{access}"),
                &format!("texture_storage_2d<rgba16float,{access}"),
            )
        } else {
            source
        })
    }

    /// The second dispatch of the split SPD pass `tiles` was created for
    /// (`upscaler_spd`): the same blob assembled as SPD's tail, where the
    /// mip the tiles wrote is read-only. It binds what the pass's jobs bind,
    /// through its own layout, and shares the pass's constant buffers, which
    /// each job fills before its first dispatch.
    fn spd_tail_pipeline(
        &self,
        blob: &FfxShaderBlob,
        tiles: &Pipeline,
        description: &FfxPipelineDescription<'_>,
    ) -> Result<Pipeline, FfxErrorCode> {
        let source = self.wgsl_source(tiles.effect, blob, Some(FfxWgslSpdPhase::Tail))?;
        let reflection = Reflection::new(&source)?;
        let entries = tiles
            .entries
            .iter()
            .map(|(binding, entry)| {
                let mut entry = *entry;
                entry.ty = reflection.binding(*binding)?.0;
                Ok((*binding, entry))
            })
            .collect::<Result<HashMap<_, _>, FfxErrorCode>>()?;
        let mut layout_entries: Vec<_> = entries.values().copied().collect();
        layout_entries.sort_by_key(|entry| entry.binding);
        let label = Some("FidelityFX SPD tail");
        let layout = self
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label,
                entries: &layout_entries,
            });
        let pipeline_layout = self
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label,
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            });
        let module = self
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(description.name.as_str()),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            });
        let pipeline = self
            .device
            .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label,
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some(FFX_WGSL_ENTRY_POINT),
                compilation_options: Default::default(),
                cache: self.pipeline_cache.as_deref(),
            });
        Ok(Pipeline {
            effect_context_id: tiles.effect_context_id,
            effect: tiles.effect,
            pass: tiles.pass,
            pipeline,
            #[cfg(feature = "frame-generation")]
            output_source: None,
            #[cfg(feature = "frame-generation")]
            spd_epilogue: None,
            layout,
            entries,
            constant_sizes: tiles.constant_sizes.clone(),
            constants: tiles.constants.clone(),
            samplers: tiles.samplers.clone(),
            grid_group: None,
            groups: RefCell::new(Vec::new()),
        })
    }

    /// A group of `pipeline` for `bindings`: the one it kept from an earlier
    /// job that bound the same resources, or a new one, checked before it is
    /// recorded (SDK-P28).
    fn kept_group(
        &self,
        pipeline: &Pipeline,
        label: &str,
        bindings: Vec<JobBinding>,
    ) -> Result<wgpu::BindGroup, JobFailure> {
        let mut groups = pipeline.groups.borrow_mut();
        if let Some(index) = groups.iter().position(|(bound, _)| *bound == bindings) {
            let kept = groups.remove(index);
            groups.insert(0, kept);
        } else {
            let scopes = CreationScopes::push(&self.device);
            let group = self.bind_group(pipeline, label, &bindings)?;
            scopes.check()?;
            groups.insert(0, (bindings, group));
            groups.truncate(KEPT_GROUPS);
        }
        Ok(groups[0].1.clone())
    }

    fn texture_binding_object(
        &self,
        pipeline: &Pipeline,
        binding: u32,
        resource: FfxResourceInternal,
    ) -> Result<Object, FfxErrorCode> {
        let object = &self.resource(resource)?.handle.object;
        if pipeline
            .entries
            .get(&binding)
            .is_some_and(|entry| matches!(entry.ty, wgpu::BindingType::Buffer { .. }))
            && let Object::Texture(texture) = object
        {
            return self
                .texture_buffers
                .iter()
                .find(|backing| &backing.texture == texture)
                .map(|backing| Object::Buffer(backing.buffer.clone()))
                .ok_or(FFX_ERROR_INVALID_ARGUMENT);
        }
        Ok(object.clone())
    }

    fn buffer_texture_resources(
        &self,
        job: &FfxComputeJobDescription,
        writable_only: bool,
    ) -> Result<Vec<FfxResourceInternal>, FfxErrorCode> {
        let pipeline = self.pipeline(&job.pipeline)?;
        let mut resources = Vec::new();
        for (offset, bindings) in [
            (
                FFX_WGSL_BINDING_OFFSET_SRV,
                job.pipeline
                    .srv_texture_bindings
                    .iter()
                    .zip(&job.srv_textures)
                    .map(|(binding, resource)| (binding, resource.resource))
                    .collect::<Vec<_>>(),
            ),
            (
                FFX_WGSL_BINDING_OFFSET_UAV,
                job.pipeline
                    .uav_texture_bindings
                    .iter()
                    .zip(&job.uav_textures)
                    .map(|(binding, resource)| (binding, resource.resource))
                    .collect(),
            ),
        ] {
            if writable_only && offset == FFX_WGSL_BINDING_OFFSET_SRV {
                continue;
            }
            for (binding, resource) in bindings {
                if pipeline
                    .entries
                    .get(&(offset + binding.slot_index))
                    .is_some_and(|entry| matches!(entry.ty, wgpu::BindingType::Buffer { .. }))
                    && !resources.contains(&resource)
                {
                    resources.push(resource);
                }
            }
        }
        Ok(resources)
    }

    fn create_texture_buffer(&mut self, texture: &wgpu::Texture) -> Result<(), JobFailure> {
        if !matches!(
            texture.format(),
            wgpu::TextureFormat::R32Uint | wgpu::TextureFormat::Rg16Sint
        ) || texture.mip_level_count() != 1
            || texture.depth_or_array_layers() != 1
        {
            return Err(FFX_ERROR_INVALID_ARGUMENT.into());
        }
        if let Some(backing) = self
            .texture_buffers
            .iter_mut()
            .find(|backing| &backing.texture == texture)
        {
            backing.last_used = self.frame_epoch;
            return Ok(());
        }
        let scopes = CreationScopes::push(&self.device);
        let format = texture.format();
        let pipelines = self.texture_buffer_pipelines.entry(format).or_insert_with(|| {
            let make = |to_buffer| {
                let (image, assignment) = match (format, to_buffer) {
                    (wgpu::TextureFormat::R32Uint, true) => (
                        "texture_2d<u32>",
                        "texels[id.y * size.x + id.x] = textureLoad(image, id.xy, 0).x;",
                    ),
                    (wgpu::TextureFormat::R32Uint, false) => (
                        "texture_storage_2d<r32uint, write>",
                        "textureStore(image, id.xy, vec4<u32>(texels[id.y * size.x + id.x]));",
                    ),
                    (wgpu::TextureFormat::Rg16Sint, true) => (
                        "texture_2d<i32>",
                        "let value = bitcast<vec2<u32>>(textureLoad(image, id.xy, 0).xy); texels[id.y * size.x + id.x] = (value.x & 0xffffu) | (value.y << 16u);",
                    ),
                    (wgpu::TextureFormat::Rg16Sint, false) => (
                        "texture_storage_2d<rg16sint, write>",
                        "let value = texels[id.y * size.x + id.x]; textureStore(image, id.xy, vec4<i32>(bitcast<i32>(value << 16u) >> 16, bitcast<i32>(value) >> 16, 0, 0));",
                    ),
                    _ => unreachable!(),
                };
                let access = if to_buffer { "read_write" } else { "read" };
                let declarations = format!("@group(0) @binding(0) var image: {image};
@group(0) @binding(1) var<storage, {access}> texels: array<u32>;");
                let module = self.device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("FidelityFX packed integer texture transfer"),
                    source: wgpu::ShaderSource::Wgsl(format!("{declarations}
@compute @workgroup_size(8, 8) fn main(@builtin(global_invocation_id) id: vec3<u32>) {{
    let size = textureDimensions(image);
    if (id.x < size.x && id.y < size.y) {{ {assignment} }}
}}" ).into()),
                });
                self.device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some("FidelityFX packed integer texture transfer"),
                    layout: None,
                    module: &module,
                    entry_point: Some("main"),
                    compilation_options: Default::default(),
                    cache: self.pipeline_cache.as_deref(),
                })
            };
            TextureBufferPipelines { to_buffer: make(true), to_texture: make(false) }
        });
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("FidelityFX packed integer texels"),
            size: u64::from(texture.width()) * u64::from(texture.height()) * 4,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_SRC
                | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let view = texture.create_view(&Default::default());
        let group = |pipeline: &wgpu::ComputePipeline| {
            self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("FidelityFX packed integer texture transfer"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: buffer.as_entire_binding(),
                    },
                ],
            })
        };
        let backing = TextureBuffer {
            texture: texture.clone(),
            to_buffer: group(&pipelines.to_buffer),
            to_texture: texture
                .usage()
                .contains(wgpu::TextureUsages::STORAGE_BINDING)
                .then(|| group(&pipelines.to_texture)),
            buffer,
            sync: TextureBufferSync::TextureDirty,
            last_used: self.frame_epoch,
        };
        scopes.check()?;
        self.texture_buffers.push(backing);
        Ok(())
    }

    /// Flushes `buffer -> texture` lazily if `texture` has a dirty buffer backing.
    fn ensure_texture_synced(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        texture: &wgpu::Texture,
    ) -> Result<(), FfxErrorCode> {
        let dirty = self
            .texture_buffers
            .iter()
            .find(|backing| &backing.texture == texture)
            .is_some_and(|backing| backing.sync == TextureBufferSync::BufferDirty);
        if dirty {
            self.sync_texture_buffer(encoder, texture, false)?;
            if let Some(backing) = self
                .texture_buffers
                .iter_mut()
                .find(|backing| &backing.texture == texture)
            {
                backing.sync = TextureBufferSync::Clean;
                backing.last_used = self.frame_epoch;
            }
        }
        Ok(())
    }

    /// WGSL cannot return a texture atomic's previous value. SPD's private
    /// single-row counter remains permanently backed by a buffer. Shared and
    /// two-dimensional integer textures retain their handles and synchronize
    /// lazily: consecutive buffer-backed passes read/write the buffer directly
    /// with zero transfer passes, flushing `to_buffer` only when the texture
    /// was modified and `to_texture` only when a texture-bound pass reads it.
    fn back_buffer_bindings(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        job: &FfxComputeJobDescription,
    ) -> Result<(), JobFailure> {
        let pipeline = self.pipeline(&job.pipeline)?;
        let effect = pipeline.effect;
        let mut tex_reads: Vec<FfxResourceInternal> = Vec::new();
        let mut tex_writes: Vec<FfxResourceInternal> = Vec::new();
        let mut buf_reads: Vec<FfxResourceInternal> = Vec::new();
        let mut buf_writes: Vec<FfxResourceInternal> = Vec::new();
        for (binding, resource) in job
            .pipeline
            .srv_texture_bindings
            .iter()
            .zip(&job.srv_textures)
        {
            let is_buf = pipeline
                .entries
                .get(&(FFX_WGSL_BINDING_OFFSET_SRV + binding.slot_index))
                .is_some_and(|entry| matches!(entry.ty, wgpu::BindingType::Buffer { .. }));
            let list = if is_buf {
                &mut buf_reads
            } else {
                &mut tex_reads
            };
            if !list.contains(&resource.resource) {
                list.push(resource.resource);
            }
        }
        for (binding, resource) in job
            .pipeline
            .uav_texture_bindings
            .iter()
            .zip(&job.uav_textures)
        {
            let is_buf = pipeline
                .entries
                .get(&(FFX_WGSL_BINDING_OFFSET_UAV + binding.slot_index))
                .is_some_and(|entry| matches!(entry.ty, wgpu::BindingType::Buffer { .. }));
            let list = if is_buf {
                &mut buf_writes
            } else {
                &mut tex_writes
            };
            if !list.contains(&resource.resource) {
                list.push(resource.resource);
            }
        }

        // 1. Flush any dirty buffers before texture-bound reads/writes.
        for resource in tex_reads.iter().chain(&tex_writes) {
            if let Object::Texture(texture) = &self.resource(*resource)?.handle.object {
                let texture = texture.clone();
                self.ensure_texture_synced(encoder, &texture)?;
            }
        }
        for resource in &tex_writes {
            if let Object::Texture(texture) = &self.resource(*resource)?.handle.object {
                let texture = texture.clone();
                if let Some(backing) = self
                    .texture_buffers
                    .iter_mut()
                    .find(|backing| backing.texture == texture)
                {
                    backing.sync = TextureBufferSync::TextureDirty;
                    backing.last_used = self.frame_epoch;
                }
            }
        }

        // 2. Ensure buffer-backed resources exist and sync `to_buffer` only if TextureDirty.
        let mut all_buf = buf_reads;
        for resource in &buf_writes {
            if !all_buf.contains(resource) {
                all_buf.push(*resource);
            }
        }
        for resource in all_buf {
            let r = self.resource(resource)?;
            let Object::Texture(texture) = &r.handle.object else {
                continue;
            };
            let texture = texture.clone();
            if matches!(effect, FfxEffect::Fsr2 | FfxEffect::Fsr3Upscaler)
                && !r.dynamic
                && texture.height() == 1
            {
                if texture.mip_level_count() != 1 || texture.depth_or_array_layers() != 1 {
                    return Err(FFX_ERROR_INVALID_ARGUMENT.into());
                }
                let block = texture
                    .format()
                    .block_copy_size(None)
                    .ok_or(FFX_ERROR_INVALID_ARGUMENT)?;
                let size = u64::from(texture.width() * block).next_multiple_of(4);
                let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(&r.handle.name),
                    size,
                    usage: wgpu::BufferUsages::STORAGE
                        | wgpu::BufferUsages::COPY_SRC
                        | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                encoder.copy_texture_to_buffer(
                    texture.as_image_copy(),
                    wgpu::TexelCopyBufferInfo {
                        buffer: &buffer,
                        layout: Default::default(),
                    },
                    texture.size(),
                );
                let r = self.resources[resource.internal_index as usize]
                    .as_mut()
                    .unwrap();
                r.handle.object = Object::Buffer(buffer);
                r.bytes = size;
                if let Some(handle) = self.handles.get_mut(&r.handle_id) {
                    handle.object = r.handle.object.clone();
                }
            } else {
                self.create_texture_buffer(&texture)?;
                let need_to_buf = self
                    .texture_buffers
                    .iter()
                    .find(|backing| backing.texture == texture)
                    .is_some_and(|backing| backing.sync == TextureBufferSync::TextureDirty);
                if need_to_buf {
                    self.sync_texture_buffer(encoder, &texture, true)?;
                }
                if let Some(backing) = self
                    .texture_buffers
                    .iter_mut()
                    .find(|backing| backing.texture == texture)
                {
                    let tex_written = tex_writes.contains(&resource);
                    backing.sync = if buf_writes.contains(&resource) {
                        TextureBufferSync::BufferDirty
                    } else if tex_written {
                        TextureBufferSync::TextureDirty
                    } else if need_to_buf {
                        TextureBufferSync::Clean
                    } else {
                        backing.sync
                    };
                    backing.last_used = self.frame_epoch;
                }
            }
        }
        Ok(())
    }

    fn sync_texture_buffer(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        texture: &wgpu::Texture,
        to_buffer: bool,
    ) -> Result<(), FfxErrorCode> {
        let backing = self
            .texture_buffers
            .iter()
            .find(|backing| &backing.texture == texture)
            .unwrap();
        let pipelines = self
            .texture_buffer_pipelines
            .get(&texture.format())
            .unwrap();
        let group = if to_buffer {
            &backing.to_buffer
        } else {
            backing
                .to_texture
                .as_ref()
                .ok_or(FFX_ERROR_INVALID_ARGUMENT)?
        };
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("FidelityFX packed integer texture transfer"),
            timestamp_writes: None,
        });
        pass.set_pipeline(if to_buffer {
            &pipelines.to_buffer
        } else {
            &pipelines.to_texture
        });
        pass.set_bind_group(0, group, &[]);
        pass.dispatch_workgroups(texture.width().div_ceil(8), texture.height().div_ceil(8), 1);
        Ok(())
    }

    fn restore_buffer_bindings(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        job: &FfxComputeJobDescription,
    ) -> Result<(), FfxErrorCode> {
        for resource in self.buffer_texture_resources(job, true)? {
            if let Object::Texture(texture) = &self.resource(resource)?.handle.object {
                self.sync_texture_buffer(encoder, texture, false)?;
            }
        }
        Ok(())
    }

    fn observed_resources<'a>(
        &'a self,
        job: &'a FfxGpuJobDescription,
    ) -> Vec<FfxWgpuObservedResource<'a>> {
        let mut out = Vec::new();
        let mut add =
            |binding: &'a str, resource: FfxResourceInternal, mip: u32, writable, wgsl| {
                if let Ok(r) = self.resource(resource) {
                    out.push(FfxWgpuObservedResource {
                        binding,
                        name: &r.handle.name,
                        description: r.handle.description,
                        object: if let Some(wgsl) = wgsl
                            && let FfxGpuJobDescriptor::Compute(compute) = &job.descriptor
                            && let Ok(pipeline) = self.pipeline(&compute.pipeline)
                            && pipeline.entries.get(&wgsl).is_some_and(|entry| {
                                matches!(entry.ty, wgpu::BindingType::Buffer { .. })
                            })
                            && let Object::Texture(texture) = &r.handle.object
                            && let Some(backing) = self
                                .texture_buffers
                                .iter()
                                .find(|backing| &backing.texture == texture)
                        {
                            FfxWgpuObject::Buffer(&backing.buffer)
                        } else {
                            r.handle.object.observed()
                        },
                        mip: r.handle.object.uav_mip(mip),
                        writable,
                    });
                }
            };
        match &job.descriptor {
            FfxGpuJobDescriptor::Discard(_) | FfxGpuJobDescriptor::Barrier(_) => {}
            FfxGpuJobDescriptor::ClearFloat(clear) => add("target", clear.target, 0, true, None),
            FfxGpuJobDescriptor::Copy(copy) => {
                add("src", copy.src, 0, false, None);
                add("dst", copy.dst, 0, true, None);
            }
            FfxGpuJobDescriptor::Compute(compute) => {
                let state = &compute.pipeline;
                for (b, r) in state.srv_texture_bindings.iter().zip(&compute.srv_textures) {
                    add(
                        &b.name,
                        r.resource,
                        0,
                        false,
                        Some(FFX_WGSL_BINDING_OFFSET_SRV + b.slot_index),
                    );
                }
                for (b, r) in state.uav_texture_bindings.iter().zip(&compute.uav_textures) {
                    add(
                        &b.name,
                        r.resource,
                        r.mip,
                        true,
                        Some(FFX_WGSL_BINDING_OFFSET_UAV + b.slot_index),
                    );
                }
                for (b, r) in state.srv_buffer_bindings.iter().zip(&compute.srv_buffers) {
                    add(
                        &b.name,
                        r.resource,
                        0,
                        false,
                        Some(FFX_WGSL_BINDING_OFFSET_SRV + b.slot_index),
                    );
                }
                for (b, r) in state.uav_buffer_bindings.iter().zip(&compute.uav_buffers) {
                    add(
                        &b.name,
                        r.resource,
                        0,
                        true,
                        Some(FFX_WGSL_BINDING_OFFSET_UAV + b.slot_index),
                    );
                }
                if state.cmd_signature != 0 {
                    add("cmdArgument", compute.cmd_argument, 0, false, None);
                }
            }
        }
        out
    }

    fn observe(
        &self,
        observer: &mut Option<FfxWgpuJobObserver>,
        encoder: &mut wgpu::CommandEncoder,
        job: &FfxGpuJobDescription,
        after: bool,
    ) {
        let Some(observer) = observer else {
            return;
        };
        let pass = match &job.descriptor {
            FfxGpuJobDescriptor::Compute(compute) => self
                .pipeline(&compute.pipeline)
                .ok()
                .map(|p| (p.effect, p.pass)),
            _ => None,
        };
        observer(&mut FfxWgpuJobObservation {
            device: &self.device,
            encoder,
            job,
            pass,
            after,
            resources: self.observed_resources(job),
        });
    }
}

impl FfxInterface for FfxWgpuBackend {
    #[cfg(feature = "frame-generation")]
    fn swap_chain_configure_frame_generation(
        &mut self,
        config: &sp_fidelity::interface::FfxFrameGenerationConfig,
    ) -> Result<(), FfxErrorCode> {
        self.frame_generation_configurator
            .as_mut()
            .ok_or(FFX_ERROR_BACKEND_API_ERROR)?(config)
    }

    fn device(&self) -> FfxDevice {
        1
    }

    fn get_sdk_version(&mut self) -> FfxVersionNumber {
        ffx_sdk_make_version(
            FFX_SDK_VERSION_MAJOR,
            FFX_SDK_VERSION_MINOR,
            FFX_SDK_VERSION_PATCH,
        )
    }

    fn get_effect_gpu_memory_usage(
        &mut self,
        effect_context_id: u32,
    ) -> Result<FfxEffectMemoryUsage, FfxErrorCode> {
        let mut usage = FfxEffectMemoryUsage::default();
        for resource in self.resources.iter().flatten() {
            if resource.effect_context_id == effect_context_id && !resource.dynamic {
                usage.total_usage_in_bytes += resource.bytes;
                if resource.handle.description.flags & FFX_RESOURCE_FLAGS_ALIASABLE != 0 {
                    usage.aliasable_usage_in_bytes += resource.bytes;
                }
            }
        }
        Ok(usage)
    }

    fn create_backend_context(
        &mut self,
        effect: FfxEffect,
        _bindless_config: Option<&FfxEffectBindlessConfig>,
    ) -> Result<u32, FfxErrorCode> {
        let index = if let Some(index) = self.contexts.iter().position(Option::is_none) {
            self.contexts[index] = Some(EffectContext {
                jobs: Vec::new(),
                effect,
                dynamic: Vec::new(),
            });
            index
        } else {
            self.contexts.push(Some(EffectContext {
                jobs: Vec::new(),
                effect,
                dynamic: Vec::new(),
            }));
            self.contexts.len() - 1
        };
        u32::try_from(index).map_err(|_| FFX_ERROR_OUT_OF_RANGE)
    }

    fn get_device_capabilities(&mut self) -> Result<FfxDeviceCapabilities, FfxErrorCode> {
        let info = self.device.adapter_info();
        Ok(FfxDeviceCapabilities {
            // SDK-P6: wgpu cannot force a subgroup size, so do not report the
            // SM6.6 with which the SDK selects wave64 permutations.
            maximum_supported_shader_model: FfxShaderModel::ShaderModel6_2,
            // A device without subgroups has no wave operations and so no
            // wave lanes, whatever its adapter reports (a browser's reports
            // the widest range allowed): the SDK then takes the permutations
            // of hardware without 64-wide waves, which sample no Lanczos LUT.
            wave_lane_count_min: if self.capabilities.wave_operations {
                info.subgroup_min_size
            } else {
                0
            },
            wave_lane_count_max: if self.capabilities.wave_operations {
                info.subgroup_max_size
            } else {
                0
            },
            fp16_supported: self.fp16,
            ..Default::default()
        })
    }

    fn destroy_backend_context(&mut self, effect_context_id: u32) -> Result<(), FfxErrorCode> {
        let context = self
            .contexts
            .get_mut(effect_context_id as usize)
            .and_then(Option::take)
            .ok_or(FFX_ERROR_INVALID_ARGUMENT)?;
        self.initializations
            .retain(|(owner, _)| *owner != effect_context_id);
        for index in context.dynamic {
            self.resources[index] = None;
            self.free_dynamic.push(index);
        }
        // Resources the effect did not destroy.
        for slot in &mut self.resources {
            if slot
                .as_ref()
                .is_some_and(|r| r.effect_context_id == effect_context_id)
                && let Some(resource) = slot.take()
            {
                self.handles.remove(&resource.handle_id);
            }
        }
        // Immediately release buffer backings whose textures no longer belong
        // to any live handle (e.g., on resize or when disabling frame gen).
        self.texture_buffers.retain(|backing| {
            self.handles
                .values()
                .any(|handle| handle.object == Object::Texture(backing.texture.clone()))
        });
        self.clear_groups.clear();
        Ok(())
    }

    fn create_resource(
        &mut self,
        create_resource_description: &FfxCreateResourceDescription,
        effect_context_id: u32,
    ) -> Result<FfxResourceInternal, FfxErrorCode> {
        let d = create_resource_description;
        let description = d.resource_description;
        let effect = self
            .contexts
            .get(effect_context_id as usize)
            .and_then(Option::as_ref)
            .map(|context| context.effect);
        let (object, bytes, columns) = self.allocate(effect, d)?;
        let handle = Handle {
            object,
            description,
            name: d.name.to_owned(),
        };
        let handle_id = self.insert_handle(handle.clone());
        let resource = self.insert_static(Resource {
            handle,
            state: d.initial_state,
            effect_context_id,
            dynamic: false,
            handle_id,
            upload_row_pitch: None,
            bytes,
            columns,
        });

        // Initial data: an upload resource at the next index (which
        // ffxSafeReleaseCopyResource releases) and a scheduled copy job.
        let init = d.init_data;
        let data = match init.r#type {
            FfxResourceInitDataType::Buffer => init.buffer[..init.size].to_vec(),
            FfxResourceInitDataType::Value => vec![init.value; init.size],
            FfxResourceInitDataType::Invalid | FfxResourceInitDataType::Uninitialized => {
                return Ok(resource);
            }
        };
        let (contents, row_pitch) = match &self.resource(resource)?.handle.object {
            Object::Buffer(buffer) => {
                let mut contents = data;
                contents.resize(usize::try_from(buffer.size()).unwrap(), 0);
                (contents, None)
            }
            Object::Texture(texture) => {
                let data =
                    storage::ffx_texels_from_sdk_wgpu(description.format, texture.format(), &data);
                let block = texture.format().block_copy_size(None).unwrap_or(0);
                let row = (texture.width() * block) as usize;
                let pitch =
                    (texture.width() * block).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
                let rows = (texture.height() * texture.depth_or_array_layers()) as usize;
                let mut contents = vec![0; pitch as usize * rows];
                for (y, source) in data.chunks(row).take(rows).enumerate() {
                    let start = y * pitch as usize;
                    contents[start..start + source.len()].copy_from_slice(source);
                }
                (contents, Some(pitch))
            }
        };
        let name = format!("{} upload", d.name);
        let upload = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(&name),
                contents: &contents,
                usage: wgpu::BufferUsages::COPY_SRC,
            });
        let upload = Handle {
            object: Object::Buffer(upload),
            description,
            name,
        };
        let upload_handle_id = self.insert_handle(upload.clone());
        let src = self.insert_static(Resource {
            handle: upload,
            state: FFX_RESOURCE_STATE_COPY_SRC,
            effect_context_id,
            dynamic: false,
            handle_id: upload_handle_id,
            upload_row_pitch: row_pitch,
            bytes: contents.len() as u64,
            columns: 1,
        });
        self.initializations.push((
            effect_context_id,
            FfxGpuJobDescription {
                job_label: "Resource initialization".into(),
                descriptor: FfxGpuJobDescriptor::Copy(FfxCopyJobDescription {
                    src,
                    src_offset: 0,
                    dst: resource,
                    dst_offset: 0,
                    size: 0,
                }),
            },
        ));
        Ok(resource)
    }

    fn register_resource(
        &mut self,
        in_resource: &FfxResource,
        effect_context_id: u32,
    ) -> Result<FfxResourceInternal, FfxErrorCode> {
        if in_resource.resource == 0 {
            return Ok(FfxResourceInternal { internal_index: 0 });
        }
        let handle = self
            .handles
            .get(&in_resource.resource)
            .ok_or(FFX_ERROR_INVALID_ARGUMENT)?;
        let resource = Resource {
            handle: Handle {
                object: handle.object.clone(),
                description: in_resource.description,
                name: if in_resource.name.is_empty() {
                    handle.name.clone()
                } else {
                    in_resource.name.clone()
                },
            },
            state: in_resource.state,
            effect_context_id,
            dynamic: true,
            handle_id: in_resource.resource,
            upload_row_pitch: None,
            bytes: 0,
            columns: 1,
        };
        let context = self
            .contexts
            .get_mut(effect_context_id as usize)
            .and_then(Option::as_mut)
            .ok_or(FFX_ERROR_INVALID_ARGUMENT)?;
        let index = if let Some(index) = self.free_dynamic.pop() {
            self.resources[index] = Some(resource);
            index
        } else {
            self.resources.push(Some(resource));
            self.resources.len() - 1
        };
        context.dynamic.push(index);
        Ok(FfxResourceInternal {
            internal_index: i32::try_from(index).map_err(|_| FFX_ERROR_OUT_OF_RANGE)?,
        })
    }

    fn get_resource(&mut self, resource: FfxResourceInternal) -> FfxResource {
        match self.resource(resource) {
            Ok(r) => FfxResource {
                resource: r.handle_id,
                description: r.handle.description,
                state: r.state,
                name: r.handle.name.clone(),
            },
            Err(_) => FfxResource::default(),
        }
    }

    fn unregister_resources(
        &mut self,
        _command_list: FfxCommandList,
        effect_context_id: u32,
    ) -> Result<(), FfxErrorCode> {
        let context = self
            .contexts
            .get_mut(effect_context_id as usize)
            .and_then(Option::as_mut)
            .ok_or(FFX_ERROR_INVALID_ARGUMENT)?;
        context.jobs.clear();
        for index in context.dynamic.drain(..) {
            self.resources[index] = None;
            self.free_dynamic.push(index);
        }
        Ok(())
    }

    fn get_resource_description(
        &mut self,
        resource: FfxResourceInternal,
    ) -> FfxResourceDescription {
        self.resource(resource)
            .map(|r| r.handle.description)
            .unwrap_or_default()
    }

    fn destroy_resource(
        &mut self,
        resource: FfxResourceInternal,
        _effect_context_id: u32,
    ) -> Result<(), FfxErrorCode> {
        if let Some(slot) = usize::try_from(resource.internal_index)
            .ok()
            .and_then(|index| self.resources.get_mut(index))
            && slot.as_ref().is_some_and(|r| !r.dynamic)
            && let Some(r) = slot.take()
        {
            self.handles.remove(&r.handle_id);
            if let Object::Texture(texture) = &r.handle.object {
                self.texture_buffers
                    .retain(|backing| backing.texture != *texture);
            }
        }
        // Immediately release buffer backings whose textures no longer belong
        // to any live handle (e.g., on resize or when disabling frame gen).
        self.texture_buffers.retain(|backing| {
            self.handles
                .values()
                .any(|handle| handle.object == Object::Texture(backing.texture.clone()))
        });
        self.clear_groups.clear();
        Ok(())
    }

    fn stage_constant_buffer_data_func(
        &mut self,
        data: &[u32],
        constant_buffer: &mut FfxConstantBuffer,
    ) -> Result<(), FfxErrorCode> {
        constant_buffer.data = data.to_vec();
        constant_buffer.num_32bit_entries =
            u32::try_from(data.len()).map_err(|_| FFX_ERROR_INVALID_SIZE)?;
        Ok(())
    }

    fn create_pipeline(
        &mut self,
        effect: FfxEffect,
        pass: FfxPass,
        permutation_options: u32,
        pipeline_description: &FfxPipelineDescription<'_>,
        effect_context_id: u32,
    ) -> Result<FfxPipelineState, FfxErrorCode> {
        let blob = self.get_permutation_blob_by_index(
            effect,
            pass,
            pipeline_description.stage,
            permutation_options,
        )?;
        if blob.permutation.wave64 {
            // SDK-P6: not selected, because the backend reports SM6.2.
            return Err(FFX_ERROR_BACKEND_API_ERROR);
        }
        // SPD runs as two dispatches, each its own module
        // (`spd_tail_pipeline`), where its tail stores something, since in
        // one dispatch the tail reads mip 5 while other workgroups write it
        // (sp-fidelity#5, SDK-P14); and on the reduced sets, whose WGSL a
        // browser compiles and rejects in one dispatch, where SPD's barriers
        // follow its exit on the atomic counter outside uniform control flow.
        // FSR3's shading-change pyramid stores nothing above mip 5, so on the
        // SDK's set it keeps AMD's one dispatch.
        let split_upscaler_spd = upscaler_spd(effect, pass).filter(|&tail_stores| {
            !self.capabilities.single_spd
                && (tail_stores || self.capabilities.set != FfxWgpuResourceSet::Sdk)
        });
        let source = self.wgsl_source(
            effect,
            &blob,
            split_upscaler_spd.map(|_| FfxWgslSpdPhase::Tiles),
        )?;
        let reflection = Reflection::new(&source)?;

        let tables: [(&[FfxShaderBlobBinding], u32); 6] = [
            (blob.bound_constant_buffers, FFX_WGSL_BINDING_OFFSET_CBV),
            (blob.bound_srv_textures, FFX_WGSL_BINDING_OFFSET_SRV),
            (blob.bound_uav_textures, FFX_WGSL_BINDING_OFFSET_UAV),
            (blob.bound_srv_buffers, FFX_WGSL_BINDING_OFFSET_SRV),
            (blob.bound_uav_buffers, FFX_WGSL_BINDING_OFFSET_UAV),
            (blob.bound_samplers, FFX_WGSL_BINDING_OFFSET_SAMPLER),
        ];
        let mut entries = HashMap::new();
        let mut constant_sizes = HashMap::new();
        for (table, offset) in tables {
            for b in table {
                let binding = offset + b.binding;
                let (ty, count, size) = reflection.binding(binding)?;
                if count.map_or(1, NonZeroU32::get) != b.count {
                    return Err(FFX_ERROR_BACKEND_API_ERROR);
                }
                if let Some(size) = size {
                    constant_sizes.insert(binding, size);
                }
                entries.insert(
                    binding,
                    wgpu::BindGroupLayoutEntry {
                        binding,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty,
                        count,
                    },
                );
            }
        }
        let label = Some(pipeline_description.name.as_str());
        let mut layout_entries: Vec<_> = entries.values().copied().collect();
        layout_entries.sort_by_key(|e| e.binding);
        let layout = self
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label,
                entries: &layout_entries,
            });
        let indirect = pipeline_description.indirect_workload != 0;
        let mut groups = vec![Some(&layout)];
        if indirect {
            groups.push(Some(&self.grid.layout));
        }
        let pipeline_layout = self
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label,
                bind_group_layouts: &groups,
                immediate_size: 0,
            });
        #[cfg(feature = "frame-generation")]
        let output_source = (effect == FfxEffect::FrameInterpolation
            && source.contains("var rw_output:"))
        .then(|| source.clone());
        let module = self
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label,
                source: wgpu::ShaderSource::Wgsl(
                    if indirect {
                        dispatch_grid::wgsl_entry(&source)
                    } else {
                        source
                    }
                    .into(),
                ),
            });
        #[cfg(not(feature = "frame-generation"))]
        let split_spd = false;
        #[cfg(feature = "frame-generation")]
        let split_spd = effect == FfxEffect::FrameInterpolation
            && (pass == FfxFrameInterpolationPass::InpaintingPyramid as u32
                || pass == FfxFrameInterpolationPass::GameVectorFieldInpaintingPyramid as u32);
        let pipeline = self
            .device
            .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label,
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some(FFX_WGSL_ENTRY_POINT),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants: if split_spd { &[("spdPhase", 1.0)] } else { &[] },
                    ..Default::default()
                },
                cache: self.pipeline_cache.as_deref(),
            });
        #[cfg(feature = "frame-generation")]
        let spd_epilogue = split_spd.then(|| {
            self.device
                .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some("FidelityFX SPD epilogue"),
                    layout: Some(&pipeline_layout),
                    module: &module,
                    entry_point: Some(FFX_WGSL_ENTRY_POINT),
                    compilation_options: wgpu::PipelineCompilationOptions {
                        constants: &[("spdPhase", 2.0)],
                        ..Default::default()
                    },
                    cache: self.pipeline_cache.as_deref(),
                })
        });
        // Static samplers: register sN is the description's Nth sampler.
        let samplers = blob
            .bound_samplers
            .iter()
            .map(|b| {
                let description = pipeline_description
                    .samplers
                    .get(b.binding as usize)
                    .ok_or(FFX_ERROR_INVALID_ARGUMENT)?;
                Ok((
                    FFX_WGSL_BINDING_OFFSET_SAMPLER + b.binding,
                    self.device.create_sampler(&sampler(description)?),
                ))
            })
            .collect::<Result<Vec<_>, FfxErrorCode>>()?;
        let grid_group = indirect.then(|| {
            self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("SDK-P10 dispatch grid"),
                layout: &self.grid.layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.grid.arguments.as_entire_binding(),
                }],
            })
        });
        let constants = blob
            .bound_constant_buffers
            .iter()
            .map(|b| {
                let binding = FFX_WGSL_BINDING_OFFSET_CBV + b.binding;
                let size = constant_sizes
                    .get(&binding)
                    .ok_or(FFX_ERROR_BACKEND_API_ERROR)?;
                let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(b.name),
                    size: size.div_ceil(4) * 4,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                Ok((binding, buffer))
            })
            .collect::<Result<Vec<_>, FfxErrorCode>>()?;
        let record = Pipeline {
            effect_context_id,
            effect,
            pass,
            pipeline,
            #[cfg(feature = "frame-generation")]
            output_source,
            #[cfg(feature = "frame-generation")]
            spd_epilogue,
            layout,
            entries,
            constant_sizes,
            constants,
            samplers,
            grid_group,
            groups: RefCell::new(Vec::new()),
        };
        let tail = if split_upscaler_spd == Some(true) {
            Some(self.spd_tail_pipeline(&blob, &record, pipeline_description)?)
        } else {
            None
        };
        let handle = if let Some(index) = self.pipelines.iter().position(Option::is_none) {
            self.pipelines[index] = Some(record);
            index + 1
        } else {
            self.pipelines.push(Some(record));
            self.pipelines.len()
        };
        if let Some(tail) = tail {
            let index = if let Some(index) = self.pipelines.iter().position(Option::is_none) {
                self.pipelines[index] = Some(tail);
                index
            } else {
                self.pipelines.push(Some(tail));
                self.pipelines.len() - 1
            };
            self.spd_tails.insert(handle, index);
        }
        // One binding per register and array index, as the DX12 backend
        // expands the blob's binding counts.
        let expand = |table: &[FfxShaderBlobBinding]| {
            table
                .iter()
                .flat_map(|b| {
                    (0..b.count).map(|array_index| FfxResourceBinding {
                        slot_index: b.binding,
                        array_index,
                        resource_identifier: 0,
                        name: b.name.into(),
                    })
                })
                .collect::<Vec<_>>()
        };
        Ok(FfxPipelineState {
            root_signature: handle,
            pass_id: pass,
            cmd_signature: if indirect { handle } else { 0 },
            pipeline: handle,
            uav_texture_bindings: expand(blob.bound_uav_textures),
            srv_texture_bindings: expand(blob.bound_srv_textures),
            srv_buffer_bindings: expand(blob.bound_srv_buffers),
            uav_buffer_bindings: expand(blob.bound_uav_buffers),
            constant_buffer_bindings: expand(blob.bound_constant_buffers),
            name: pipeline_description.name.clone(),
            ..Default::default()
        })
    }

    fn get_permutation_blob_by_index(
        &self,
        effect_id: FfxEffect,
        pass_id: FfxPass,
        bind_stage: FfxBindStage,
        permutation_options: u32,
    ) -> Result<FfxShaderBlob, FfxErrorCode> {
        ffx_get_permutation_blob_by_index(effect_id, pass_id, bind_stage, permutation_options)
    }

    fn destroy_pipeline(
        &mut self,
        pipeline: &mut FfxPipelineState,
        _effect_context_id: u32,
    ) -> Result<(), FfxErrorCode> {
        if let Some(slot) = pipeline
            .pipeline
            .checked_sub(1)
            .and_then(|index| self.pipelines.get_mut(index))
        {
            *slot = None;
        }
        if let Some(tail) = self.spd_tails.remove(&pipeline.pipeline) {
            self.pipelines[tail] = None;
        }
        #[cfg(feature = "frame-generation")]
        self.output_variants.retain(|(original, _), variant| {
            if *original == pipeline.pipeline {
                self.pipelines[*variant] = None;
                false
            } else {
                true
            }
        });
        pipeline.pipeline = 0;
        pipeline.root_signature = 0;
        pipeline.cmd_signature = 0;
        Ok(())
    }

    fn schedule_gpu_job(&mut self, job: &FfxGpuJobDescription) -> Result<(), FfxErrorCode> {
        let owner = match &job.descriptor {
            FfxGpuJobDescriptor::Compute(compute) => {
                self.pipeline(&compute.pipeline)?.effect_context_id
            }
            FfxGpuJobDescriptor::ClearFloat(clear) => {
                self.resource(clear.target)?.effect_context_id
            }
            FfxGpuJobDescriptor::Copy(copy) => self.resource(copy.dst)?.effect_context_id,
            FfxGpuJobDescriptor::Barrier(barrier) => {
                self.resource(barrier.resource)?.effect_context_id
            }
            FfxGpuJobDescriptor::Discard(discard) => {
                self.resource(discard.target)?.effect_context_id
            }
        };
        let context = self
            .contexts
            .get_mut(owner as usize)
            .and_then(Option::as_mut)
            .ok_or(FFX_ERROR_INVALID_ARGUMENT)?;
        context.jobs.push(job.clone());
        Ok(())
    }

    fn execute_gpu_jobs(
        &mut self,
        command_list: FfxCommandList,
        effect_context_id: u32,
    ) -> Result<(), FfxErrorCode> {
        let context = self
            .contexts
            .get_mut(effect_context_id as usize)
            .and_then(Option::as_mut)
            .ok_or(FFX_ERROR_INVALID_ARGUMENT)?;
        let frame_jobs = std::mem::take(&mut context.jobs);
        let slot = command_list
            .checked_sub(1)
            .filter(|index| self.command_lists.get(*index).is_some_and(Option::is_some))
            .ok_or(FFX_ERROR_INVALID_ARGUMENT)?;
        let mut encoder = self.command_lists[slot].take().unwrap();
        let mut observer = self.observer.take();
        let jobs = if self.initializations.is_empty() {
            frame_jobs
        } else {
            self.initializations
                .drain(..)
                .map(|(_, job)| job)
                .chain(frame_jobs)
                .collect()
        };
        let (upload, constants) = self.stage_constants(&jobs);
        // When every compute job in this batch uses a distinct pipeline, copy
        // all constant buffers up front in a single blit pass before the compute
        // passes so Metal/Vulkan do not alternate blit and compute encoders
        // between every pass.
        let mut seen_pipelines: Vec<usize> = Vec::with_capacity(jobs.len());
        let mut can_hoist = upload.is_some();
        if can_hoist {
            for job in &jobs {
                if let FfxGpuJobDescriptor::Compute(compute) = &job.descriptor {
                    if seen_pipelines.contains(&compute.pipeline.pipeline)
                        || self.pipeline(&compute.pipeline).is_err()
                    {
                        can_hoist = false;
                        break;
                    }
                    seen_pipelines.push(compute.pipeline.pipeline);
                }
            }
        }
        if can_hoist && let Some(upload_buf) = upload.as_ref() {
            for (job, job_constants) in jobs.iter().zip(&constants) {
                let FfxGpuJobDescriptor::Compute(compute) = &job.descriptor else {
                    continue;
                };
                if let Ok(pipeline) = self.pipeline(&compute.pipeline) {
                    for binding in &compute.pipeline.constant_buffer_bindings {
                        let wgsl = FFX_WGSL_BINDING_OFFSET_CBV + binding.slot_index;
                        if let (Some(staged), Some((_, buffer))) = (
                            job_constants.iter().find(|s| s.binding == wgsl),
                            pipeline.constants.iter().find(|(c, _)| *c == wgsl),
                        ) {
                            encoder.copy_buffer_to_buffer(
                                upload_buf,
                                staged.offset,
                                buffer,
                                0,
                                staged.size,
                            );
                        }
                    }
                }
            }
        }
        // The first failing job stops the rest (SDK-P28), so the encoder
        // holds nothing it could not record.
        let mut failure = None;
        for (job, constants) in jobs.iter().zip(&constants) {
            #[cfg(feature = "frame-generation")]
            if let FfxGpuJobDescriptor::Compute(compute) = &job.descriptor
                && let Err(error) = self.prepare_output_pipeline(compute)
            {
                failure = Some((job, error));
                break;
            }
            if let FfxGpuJobDescriptor::Compute(compute) = &job.descriptor
                && let Err(error) = self.back_buffer_bindings(&mut encoder, compute)
            {
                failure = Some((job, error));
                break;
            }
            self.observe(&mut observer, &mut encoder, job, false);
            let result = match &job.descriptor {
                // wgpu tracks transitions between the separate compute passes.
                // Discard only makes previous contents undefined in the SDK;
                // this backend does not alias allocations, so no command is needed.
                FfxGpuJobDescriptor::Barrier(_) | FfxGpuJobDescriptor::Discard(_) => Ok(()),
                FfxGpuJobDescriptor::ClearFloat(clear) => self.execute_clear(&mut encoder, clear),
                FfxGpuJobDescriptor::Copy(copy) => self
                    .execute_copy(&mut encoder, copy)
                    .map_err(JobFailure::from),
                FfxGpuJobDescriptor::Compute(compute) => self.execute_compute(
                    &mut encoder,
                    compute,
                    upload.as_ref(),
                    constants,
                    can_hoist,
                ),
            };
            if let Err(error) = result {
                failure = Some((job, error));
                break;
            }
            if observer.is_some()
                && let FfxGpuJobDescriptor::Compute(compute) = &job.descriptor
                && let Err(error) = self.restore_buffer_bindings(&mut encoder, compute)
            {
                failure = Some((job, JobFailure::from(error)));
                break;
            }
            self.observe(&mut observer, &mut encoder, job, true);
        }
        self.observer = observer;
        self.command_lists[slot] = Some(encoder);
        let Some((job, failure)) = failure else {
            return Ok(());
        };
        self.job_error.get_or_insert_with(|| FfxWgpuJobError {
            code: failure.code,
            message: failure
                .rejection
                .unwrap_or_else(|| format!("the backend refused job '{}'", job.job_label)),
        });
        Err(failure.code)
    }
}

/// `GetFfxResourceDescriptionDX12` for a wgpu texture.
pub fn ffx_get_resource_description_wgpu(texture: &wgpu::Texture) -> FfxResourceDescription {
    let usage = texture.usage();
    let mut ffx_usage = FFX_RESOURCE_USAGE_READ_ONLY;
    if usage.contains(wgpu::TextureUsages::STORAGE_BINDING) {
        ffx_usage |= FFX_RESOURCE_USAGE_UAV;
    }
    if usage.contains(wgpu::TextureUsages::RENDER_ATTACHMENT) {
        ffx_usage |= if texture.format().is_depth_stencil_format() {
            FFX_RESOURCE_USAGE_DEPTHTARGET
        } else {
            FFX_RESOURCE_USAGE_RENDERTARGET
        };
    }
    FfxResourceDescription {
        r#type: match texture.dimension() {
            wgpu::TextureDimension::D1 => FfxResourceType::Texture1D,
            wgpu::TextureDimension::D2 => FfxResourceType::Texture2D,
            wgpu::TextureDimension::D3 => FfxResourceType::Texture3D,
        },
        format: surface_format(texture.format()),
        width: texture.width(),
        height: texture.height(),
        depth: texture.depth_or_array_layers(),
        mip_count: texture.mip_level_count(),
        flags: FFX_RESOURCE_FLAGS_NONE,
        usage: ffx_usage,
    }
}

/// The wgpu object for a resource description, and its size in bytes.
fn create_object(
    device: &wgpu::Device,
    d: &FfxCreateResourceDescription,
    format_override: Option<wgpu::TextureFormat>,
    texture_atomics: bool,
) -> Result<(Object, u64), FfxErrorCode> {
    let description = d.resource_description;
    if description.r#type == FfxResourceType::Buffer {
        // `width` is the buffer size; storage buffers are whole words.
        let size = u64::from(description.width.max(1)).next_multiple_of(4);
        let mut usage = wgpu::BufferUsages::STORAGE
            | wgpu::BufferUsages::COPY_SRC
            | wgpu::BufferUsages::COPY_DST;
        if description.usage & FFX_RESOURCE_USAGE_INDIRECT != 0 {
            usage |= wgpu::BufferUsages::INDIRECT;
        }
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(d.name),
            size,
            usage,
            mapped_at_creation: false,
        });
        return Ok((Object::Buffer(buffer), size));
    }
    let format = format_override
        .map(Ok)
        .unwrap_or_else(|| storage_texture_format(&description))?;
    let (dimension, layers) = match description.r#type {
        FfxResourceType::Texture1D => (wgpu::TextureDimension::D1, 1),
        FfxResourceType::Texture2D => (wgpu::TextureDimension::D2, 1),
        FfxResourceType::TextureCube => (wgpu::TextureDimension::D2, 6),
        FfxResourceType::Texture3D => (wgpu::TextureDimension::D3, description.depth.max(1)),
        FfxResourceType::Buffer => unreachable!(),
    };
    let size = wgpu::Extent3d {
        width: description.width,
        height: description.height,
        depth_or_array_layers: layers,
    };
    let mip_level_count = if description.mip_count == 0 {
        size.max_mips(dimension)
    } else {
        description.mip_count
    };
    let mut usage = wgpu::TextureUsages::TEXTURE_BINDING
        | wgpu::TextureUsages::COPY_SRC
        | wgpu::TextureUsages::COPY_DST;
    if description.usage & FFX_RESOURCE_USAGE_UAV != 0 {
        usage |= wgpu::TextureUsages::STORAGE_BINDING;
        // The SDK's `Interlocked*` on 32-bit integer UAVs (FSR2's
        // reconstructed depth) are WGSL texture atomics, which wgpu's Metal
        // backend only performs on a texture created for them. Without
        // texture atomics a pass takes them on the texture's words in a
        // buffer (`back_buffer_bindings`), and WebGPU has no such usage.
        if texture_atomics
            && matches!(
                format,
                wgpu::TextureFormat::R32Uint | wgpu::TextureFormat::R32Sint
            )
        {
            usage |= wgpu::TextureUsages::STORAGE_ATOMIC;
        }
    }
    if description.usage & (FFX_RESOURCE_USAGE_RENDERTARGET | FFX_RESOURCE_USAGE_DEPTHTARGET) != 0 {
        usage |= wgpu::TextureUsages::RENDER_ATTACHMENT;
    }
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(d.name),
        size,
        mip_level_count,
        sample_count: 1,
        dimension,
        format,
        usage,
        view_formats: &[],
    });
    let block = u64::from(format.block_copy_size(None).unwrap_or(0));
    let bytes = (0..mip_level_count)
        .map(|mip| {
            let level = size.mip_level_size(mip, dimension);
            u64::from(level.width)
                * u64::from(level.height)
                * u64::from(level.depth_or_array_layers)
                * block
        })
        .sum();
    Ok((Object::Texture(texture), bytes))
}

/// Binding types of the port's WGSL, reflected with naga.
struct Reflection {
    module: naga::Module,
    /// Textures that the entry point samples with a filtering sampler.
    filtered: Vec<naga::Handle<naga::GlobalVariable>>,
}

impl Reflection {
    fn new(source: &str) -> Result<Self, FfxErrorCode> {
        let module =
            naga::front::wgsl::parse_str(source).map_err(|_| FFX_ERROR_BACKEND_API_ERROR)?;
        let info = naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .map_err(|_| FFX_ERROR_BACKEND_API_ERROR)?;
        let entry = module
            .entry_points
            .iter()
            .position(|e| e.name == FFX_WGSL_ENTRY_POINT)
            .ok_or(FFX_ERROR_BACKEND_API_ERROR)?;
        let filtered = info
            .get_entry_point(entry)
            .sampling_set
            .iter()
            .filter(|key| {
                !matches!(
                    module.types[module.global_variables[key.sampler].ty].inner,
                    naga::TypeInner::Sampler { comparison: true }
                )
            })
            .map(|key| key.image)
            .collect();
        Ok(Self { module, filtered })
    }

    /// The layout type, array count and (for a uniform) size of group 0's
    /// `binding`.
    fn binding(
        &self,
        binding: u32,
    ) -> Result<(wgpu::BindingType, Option<NonZeroU32>, Option<u64>), FfxErrorCode> {
        let (handle, global) = self
            .module
            .global_variables
            .iter()
            .find(|(_, g)| {
                g.binding
                    .as_ref()
                    .is_some_and(|b| b.group == 0 && b.binding == binding)
            })
            .ok_or(FFX_ERROR_BACKEND_API_ERROR)?;
        let mut ty = &self.module.types[global.ty].inner;
        let mut count = None;
        if let naga::TypeInner::BindingArray { base, size } = ty {
            let naga::ArraySize::Constant(size) = size else {
                return Err(FFX_ERROR_BACKEND_API_ERROR);
            };
            count = Some(*size);
            ty = &self.module.types[*base].inner;
        }
        let buffer = |ty| wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let binding_type = match (global.space, ty) {
            (naga::AddressSpace::Uniform, _) => {
                let size = u64::from(ty.size(self.module.to_ctx()));
                return Ok((buffer(wgpu::BufferBindingType::Uniform), count, Some(size)));
            }
            (naga::AddressSpace::Storage { access }, _) => {
                buffer(wgpu::BufferBindingType::Storage {
                    read_only: !access.contains(naga::StorageAccess::STORE),
                })
            }
            (_, naga::TypeInner::Sampler { comparison }) => {
                wgpu::BindingType::Sampler(if *comparison {
                    wgpu::SamplerBindingType::Comparison
                } else {
                    wgpu::SamplerBindingType::Filtering
                })
            }
            (
                _,
                naga::TypeInner::Image {
                    dim,
                    arrayed,
                    class,
                },
            ) => {
                let view_dimension = match (dim, arrayed) {
                    (naga::ImageDimension::D1, _) => wgpu::TextureViewDimension::D1,
                    (naga::ImageDimension::D2, false) => wgpu::TextureViewDimension::D2,
                    (naga::ImageDimension::D2, true) => wgpu::TextureViewDimension::D2Array,
                    (naga::ImageDimension::D3, _) => wgpu::TextureViewDimension::D3,
                    (naga::ImageDimension::Cube, false) => wgpu::TextureViewDimension::Cube,
                    (naga::ImageDimension::Cube, true) => wgpu::TextureViewDimension::CubeArray,
                };
                match class {
                    naga::ImageClass::Sampled { kind, multi } => wgpu::BindingType::Texture {
                        sample_type: match kind {
                            naga::ScalarKind::Uint => wgpu::TextureSampleType::Uint,
                            naga::ScalarKind::Sint => wgpu::TextureSampleType::Sint,
                            _ => wgpu::TextureSampleType::Float {
                                filterable: self.filtered.contains(&handle),
                            },
                        },
                        view_dimension,
                        multisampled: *multi,
                    },
                    naga::ImageClass::Depth { multi } => wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension,
                        multisampled: *multi,
                    },
                    naga::ImageClass::Storage { format, access } => {
                        let load = access.contains(naga::StorageAccess::LOAD);
                        let store = access.contains(naga::StorageAccess::STORE);
                        let atomic = access.contains(naga::StorageAccess::ATOMIC);
                        wgpu::BindingType::StorageTexture {
                            access: match (atomic, load, store) {
                                (true, _, _) => wgpu::StorageTextureAccess::Atomic,
                                (false, true, true) => wgpu::StorageTextureAccess::ReadWrite,
                                (false, false, true) => wgpu::StorageTextureAccess::WriteOnly,
                                _ => wgpu::StorageTextureAccess::ReadOnly,
                            },
                            format: wgpu_naga_bridge::map_storage_format_from_naga(*format),
                            view_dimension,
                        }
                    }
                    naga::ImageClass::External => return Err(FFX_ERROR_BACKEND_API_ERROR),
                }
            }
            _ => return Err(FFX_ERROR_BACKEND_API_ERROR),
        };
        Ok((binding_type, count, None))
    }
}

fn sampler(
    description: &FfxSamplerDescription,
) -> Result<wgpu::SamplerDescriptor<'static>, FfxErrorCode> {
    let address = |mode| match mode {
        FfxAddressMode::Wrap => Ok(wgpu::AddressMode::Repeat),
        FfxAddressMode::Mirror => Ok(wgpu::AddressMode::MirrorRepeat),
        FfxAddressMode::Clamp => Ok(wgpu::AddressMode::ClampToEdge),
        FfxAddressMode::Border => Ok(wgpu::AddressMode::ClampToBorder),
        FfxAddressMode::MirrorOnce => Err(FFX_ERROR_INVALID_ENUM),
    };
    let (filter, mipmap_filter) = match description.filter {
        FfxFilterType::MinMagMipPoint => {
            (wgpu::FilterMode::Nearest, wgpu::MipmapFilterMode::Nearest)
        }
        FfxFilterType::MinMagMipLinear => {
            (wgpu::FilterMode::Linear, wgpu::MipmapFilterMode::Linear)
        }
        FfxFilterType::MinMagLinearMipPoint => {
            (wgpu::FilterMode::Linear, wgpu::MipmapFilterMode::Nearest)
        }
    };
    Ok(wgpu::SamplerDescriptor {
        label: Some("FfxSamplerDescription"),
        address_mode_u: address(description.address_mode_u)?,
        address_mode_v: address(description.address_mode_v)?,
        address_mode_w: address(description.address_mode_w)?,
        mag_filter: filter,
        min_filter: filter,
        mipmap_filter,
        ..Default::default()
    })
}

/// The WGSL storage format of a clear target.
fn storage_format_name(format: wgpu::TextureFormat) -> Option<&'static str> {
    use wgpu::TextureFormat as T;
    Some(match format {
        T::R32Uint => "r32uint",
        T::R8Uint => "r8uint",
        T::Rg16Sint => "rg16sint",
        T::Rgba32Float => "rgba32float",
        T::Rgba16Float => "rgba16float",
        T::Rg32Float => "rg32float",
        T::Rg16Float => "rg16float",
        T::R32Float => "r32float",
        T::R16Float => "r16float",
        T::Rg11b10Ufloat => "rg11b10ufloat",
        T::Rgb10a2Unorm => "rgb10a2unorm",
        T::Rgba8Unorm => "rgba8unorm",
        T::Rgba8Snorm => "rgba8snorm",
        T::Bgra8Unorm => "bgra8unorm",
        T::Rg8Unorm => "rg8unorm",
        T::R8Unorm => "r8unorm",
        T::R16Unorm => "r16unorm",
        T::R16Snorm => "r16snorm",
        _ => return None,
    })
}

/// The wgpu format of a texture the effect creates: an `R32G32_FLOAT` UAV is
/// `Rgba32Float`, whose `.xy` the port reads and writes, because Metal has no
/// read-write `Rg32Float` storage texture and FSR2 reads and writes
/// `FSR2_AutoExposure` (`ffx_fsr2_callbacks_hlsl.h:467`, `:898`, `:907`).
/// SRV readers of the texture use its `.xy` as well.
fn storage_texture_format(
    description: &FfxResourceDescription,
) -> Result<wgpu::TextureFormat, FfxErrorCode> {
    if description.format == FfxSurfaceFormat::R32G32Float
        && description.usage & FFX_RESOURCE_USAGE_UAV != 0
    {
        return Ok(wgpu::TextureFormat::Rgba32Float);
    }
    texture_format(description.format).ok_or(FFX_ERROR_INVALID_ENUM)
}

/// `FfxSurfaceFormat` to wgpu. The typeless formats and `Unknown` have no
/// wgpu equivalent.
fn texture_format(format: FfxSurfaceFormat) -> Option<wgpu::TextureFormat> {
    use FfxSurfaceFormat as F;
    use wgpu::TextureFormat as T;
    Some(match format {
        F::R32G32B32A32Uint => T::Rgba32Uint,
        F::R32G32B32A32Float => T::Rgba32Float,
        F::R16G16B16A16Float => T::Rgba16Float,
        F::R32G32Float => T::Rg32Float,
        F::R8Uint => T::R8Uint,
        F::R32Uint => T::R32Uint,
        F::R8G8B8A8Unorm => T::Rgba8Unorm,
        F::R8G8B8A8Snorm => T::Rgba8Snorm,
        F::R8G8B8A8Srgb => T::Rgba8UnormSrgb,
        F::B8G8R8A8Unorm => T::Bgra8Unorm,
        F::B8G8R8A8Srgb => T::Bgra8UnormSrgb,
        F::R11G11B10Float => T::Rg11b10Ufloat,
        F::R10G10B10A2Unorm => T::Rgb10a2Unorm,
        F::R16G16Float => T::Rg16Float,
        F::R16G16Uint => T::Rg16Uint,
        F::R16G16Sint => T::Rg16Sint,
        F::R16Float => T::R16Float,
        F::R16Uint => T::R16Uint,
        F::R16Unorm => T::R16Unorm,
        F::R16Snorm => T::R16Snorm,
        F::R8Unorm => T::R8Unorm,
        F::R8G8Unorm => T::Rg8Unorm,
        F::R8G8Uint => T::Rg8Uint,
        F::R32Float => T::R32Float,
        F::R9G9B9E5Sharedexp => T::Rgb9e5Ufloat,
        _ => return None,
    })
}

/// wgpu to `FfxSurfaceFormat`; `Unknown` where the SDK has no equivalent.
fn surface_format(format: wgpu::TextureFormat) -> FfxSurfaceFormat {
    use FfxSurfaceFormat as F;
    use wgpu::TextureFormat as T;
    match format {
        T::Rgba32Uint => F::R32G32B32A32Uint,
        T::Rgba32Float => F::R32G32B32A32Float,
        T::Rgba16Float => F::R16G16B16A16Float,
        T::Rg32Float => F::R32G32Float,
        T::R8Uint => F::R8Uint,
        T::R32Uint => F::R32Uint,
        T::Rgba8Unorm => F::R8G8B8A8Unorm,
        T::Rgba8Snorm => F::R8G8B8A8Snorm,
        T::Rgba8UnormSrgb => F::R8G8B8A8Srgb,
        T::Bgra8Unorm => F::B8G8R8A8Unorm,
        T::Bgra8UnormSrgb => F::B8G8R8A8Srgb,
        T::Rg11b10Ufloat => F::R11G11B10Float,
        T::Rgb10a2Unorm => F::R10G10B10A2Unorm,
        T::Rg16Float => F::R16G16Float,
        T::Rg16Uint => F::R16G16Uint,
        T::Rg16Sint => F::R16G16Sint,
        T::R16Float => F::R16Float,
        T::R16Uint => F::R16Uint,
        T::R16Unorm => F::R16Unorm,
        T::R16Snorm => F::R16Snorm,
        T::R8Unorm => F::R8Unorm,
        T::Rg8Unorm => F::R8G8Unorm,
        T::Rg8Uint => F::R8G8Uint,
        T::R32Float | T::Depth32Float => F::R32Float,
        T::Rgb9e5Ufloat => F::R9G9B9E5Sharedexp,
        _ => F::Unknown,
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    /// A device with the required features, or `None` after printing why.
    /// `SP_FIDELITY_REQUIRE_GPU` turns the skip into a failure.
    pub(crate) fn device() -> Option<(wgpu::Device, wgpu::Queue)> {
        device_with_adapter().map(|(_, device, queue)| (device, queue))
    }

    pub(super) fn device_with_adapter() -> Option<(wgpu::Adapter, wgpu::Device, wgpu::Queue)> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let result = pollster::block_on(instance.request_adapter(&Default::default()))
            .map_err(|e| e.to_string())
            .and_then(|adapter| {
                pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                    required_features: required_features(),
                    required_limits: adapter.limits(),
                    ..Default::default()
                }))
                .map(|(device, queue)| (adapter, device, queue))
                .map_err(|e| e.to_string())
            });
        match result {
            Ok(device) => Some(device),
            Err(error) => {
                let required = std::env::var("SP_FIDELITY_REQUIRE_GPU")
                    .is_ok_and(|v| !v.is_empty() && v != "0");
                assert!(
                    !required,
                    "GPU test cannot run but SP_FIDELITY_REQUIRE_GPU is set: {error}"
                );
                eprintln!("skipping GPU test: {error}");
                None
            }
        }
    }

    #[test]
    fn failed_dispatch_cannot_clear_a_recycled_registration_or_consume_another_effects_job() {
        let Some((device, queue)) = device() else {
            return;
        };
        let (backend, _) = ffx_get_interface_wgpu(&device);
        let mut backend = backend.borrow_mut();
        let failed = backend
            .create_backend_context(FfxEffect::Denoiser, None)
            .unwrap();
        let other = backend
            .create_backend_context(FfxEffect::Fsr2, None)
            .unwrap();
        let buffer = || {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents: &[19, 23, 29, 31],
                usage: wgpu::BufferUsages::COPY_DST
                    | wgpu::BufferUsages::COPY_SRC
                    | wgpu::BufferUsages::STORAGE,
            })
        };
        let clear_job = |target| FfxGpuJobDescription {
            job_label: "clear".into(),
            descriptor: FfxGpuJobDescriptor::ClearFloat(FfxClearFloatJobDescription {
                target,
                color: [0.0; 4],
            }),
        };
        for invalid_list in [false, true] {
            let list = backend
                .ffx_get_command_list_wgpu(device.create_command_encoder(&Default::default()));
            let good_target = buffer();
            let good_handle = backend
                .ffx_get_buffer_resource_wgpu(
                    &good_target,
                    4,
                    "other effect",
                    FFX_RESOURCE_STATE_UNORDERED_ACCESS,
                )
                .unwrap();
            let good = backend.register_resource(&good_handle, other).unwrap();
            backend.schedule_gpu_job(&clear_job(good)).unwrap();

            let failed_target = buffer();
            let handle = backend
                .ffx_get_buffer_resource_wgpu(
                    &failed_target,
                    4,
                    "failed dispatch",
                    FFX_RESOURCE_STATE_UNORDERED_ACCESS,
                )
                .unwrap();
            let resource = backend.register_resource(&handle, failed).unwrap();
            backend.schedule_gpu_job(&clear_job(resource)).unwrap();
            if invalid_list {
                assert!(backend.execute_gpu_jobs(0, failed).is_err());
            } else {
                // A later registration fails after the SDK has queued its first-frame clears.
                let expired = FfxResource {
                    resource: usize::MAX,
                    ..Default::default()
                };
                assert!(backend.register_resource(&expired, failed).is_err());
            }
            backend.unregister_resources(list, failed).unwrap();

            let protected = buffer();
            let handle = backend
                .ffx_get_buffer_resource_wgpu(
                    &protected,
                    4,
                    "subsequent registration",
                    FFX_RESOURCE_STATE_UNORDERED_ACCESS,
                )
                .unwrap();
            backend.register_resource(&handle, other).unwrap();
            backend.execute_gpu_jobs(list, other).unwrap();
            backend.unregister_resources(list, other).unwrap();

            // A valid retry still executes its own work.
            let retry = backend
                .ffx_get_buffer_resource_wgpu(
                    &failed_target,
                    4,
                    "retry",
                    FFX_RESOURCE_STATE_UNORDERED_ACCESS,
                )
                .unwrap();
            let resource = backend.register_resource(&retry, failed).unwrap();
            backend.schedule_gpu_job(&clear_job(resource)).unwrap();
            backend.execute_gpu_jobs(list, failed).unwrap();
            backend.unregister_resources(list, failed).unwrap();

            let mut encoder = backend.ffx_take_command_list_wgpu(list).unwrap();
            let readbacks = [&protected, &good_target, &failed_target]
                .map(|buffer| readback::Readback::buffer(&device, &mut encoder, buffer));
            queue.submit([encoder.finish()]);
            let bytes = readback::Readback::read_all(&device, readbacks.into());
            assert_eq!(bytes[0], [19, 23, 29, 31]);
            assert_eq!(bytes[1], [0; 4]);
            assert_eq!(bytes[2], [0; 4]);
        }
    }

    #[test]
    fn clear_float_job_writes_its_color_to_each_cleared_sdk_format() {
        // Defect: a skipped, mis-targeted or format-mangled ClearFloat job. The
        // SDK clears these UAV formats; the colour is exactly representable in
        // each, and differs from wgpu's zero initialization.
        let Some((device, queue)) = device() else {
            return;
        };
        let color = [0.25f32, 0.5, 0.75, 1.];
        let (backend, _) = ffx_get_interface_wgpu(&device);
        let mut backend = backend.borrow_mut();
        let context = backend
            .create_backend_context(FfxEffect::Fsr2, None)
            .unwrap();
        let formats = [
            (FfxSurfaceFormat::R16G16B16A16Float, &color[..]),
            (FfxSurfaceFormat::R16Float, &color[..1]),
            (FfxSurfaceFormat::R11G11B10Float, &color[..3]),
        ];
        for (format, _) in formats {
            let target = backend
                .create_resource(
                    &FfxCreateResourceDescription {
                        heap_type: FfxHeapType::Default,
                        resource_description: FfxResourceDescription {
                            r#type: FfxResourceType::Texture2D,
                            format,
                            width: 13,
                            height: 9,
                            depth: 1,
                            mip_count: 1,
                            flags: FFX_RESOURCE_FLAGS_NONE,
                            usage: FFX_RESOURCE_USAGE_UAV,
                        },
                        initial_state: FFX_RESOURCE_STATE_UNORDERED_ACCESS,
                        name: "cleared",
                        id: 0,
                        init_data: FfxResourceInitData::default(),
                    },
                    context,
                )
                .unwrap();
            backend
                .schedule_gpu_job(&FfxGpuJobDescription {
                    job_label: "Zero initialize resource".into(),
                    descriptor: FfxGpuJobDescriptor::ClearFloat(FfxClearFloatJobDescription {
                        color,
                        target,
                    }),
                })
                .unwrap();
        }
        let readbacks = Rc::new(RefCell::new(Vec::new()));
        let sink = readbacks.clone();
        backend.set_job_observer(Some(Box::new(move |o: &mut FfxWgpuJobObservation<'_>| {
            if let (true, Some(FfxWgpuObject::Texture(texture))) =
                (o.after, o.resources.first().map(|r| r.object))
            {
                sink.borrow_mut()
                    .push(readback::Readback::texture(o.device, o.encoder, texture, 0));
            }
        })));
        let command_list =
            backend.ffx_get_command_list_wgpu(device.create_command_encoder(&Default::default()));
        backend.execute_gpu_jobs(command_list, context).unwrap();
        let encoder = backend.ffx_take_command_list_wgpu(command_list).unwrap();
        queue.submit([encoder.finish()]);
        let bytes = readback::Readback::read_all(&device, readbacks.take());
        assert_eq!(bytes.len(), formats.len());
        // Unsigned small floats with a 5-bit exponent (no infinities occur).
        let small = |value: u32, mantissa_bits: u32| {
            let exponent = i32::try_from(value >> mantissa_bits).unwrap();
            let mantissa =
                (value & ((1 << mantissa_bits) - 1)) as f32 / (1 << mantissa_bits) as f32;
            if exponent == 0 {
                mantissa * 2f32.powi(-14)
            } else {
                (1. + mantissa) * 2f32.powi(exponent - 15)
            }
        };
        let half = |bits: u16| small(u32::from(bits), 10);
        for ((format, expected), texels) in formats.iter().zip(bytes) {
            let decoded: Vec<Vec<f32>> = match format {
                FfxSurfaceFormat::R11G11B10Float => texels
                    .chunks_exact(4)
                    .map(|c| {
                        let v = u32::from_le_bytes(c.try_into().unwrap());
                        vec![
                            small(v & 0x7ff, 6),
                            small(v >> 11 & 0x7ff, 6),
                            small(v >> 22, 5),
                        ]
                    })
                    .collect(),
                _ => texels
                    .chunks_exact(2 * expected.len())
                    .map(|c| {
                        c.chunks_exact(2)
                            .map(|h| half(u16::from_le_bytes([h[0], h[1]])))
                            .collect()
                    })
                    .collect(),
            };
            assert_eq!(decoded.len(), 13 * 9, "{format:?}");
            assert!(
                decoded.iter().all(|texel| texel == expected),
                "{format:?} was not cleared to {expected:?}: {:?}",
                decoded[0]
            );
        }
    }

    #[test]
    fn buffer_backing_and_rgba_allocation_keep_initial_data() {
        // Defects: a buffer backing that drops the texture's contents (the SPD
        // counter's initial data), or an R32G32_FLOAT UAV whose initial
        // texels land at RGBA32Float's stride unwidened. Expected: the bytes
        // given to create_resource, in the resources the luminance pyramid
        // binds just before it runs.
        let Some((device, queue)) = device() else {
            return;
        };
        let (backend, _) = ffx_get_interface_wgpu(&device);
        let mut backend = backend.borrow_mut();
        let context = backend
            .create_backend_context(FfxEffect::Fsr2, None)
            .unwrap();
        let counter_data = 0x0102_0304u32.to_le_bytes();
        let exposure_data: Vec<u8> = [1.5f32, -2.25, 3.0, 0.125]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let mut create = |name, format, width, height, mip_count, usage, init_data| {
            backend
                .create_resource(
                    &FfxCreateResourceDescription {
                        heap_type: FfxHeapType::Default,
                        resource_description: FfxResourceDescription {
                            r#type: FfxResourceType::Texture2D,
                            format,
                            width,
                            height,
                            depth: 1,
                            mip_count,
                            flags: FFX_RESOURCE_FLAGS_NONE,
                            usage,
                        },
                        initial_state: FFX_RESOURCE_STATE_UNORDERED_ACCESS,
                        name,
                        id: 0,
                        init_data,
                    },
                    context,
                )
                .unwrap()
        };
        let uninitialized = FfxResourceInitData {
            r#type: FfxResourceInitDataType::Uninitialized,
            ..Default::default()
        };
        let color = create(
            "color",
            FfxSurfaceFormat::R16G16B16A16Float,
            128,
            64,
            1,
            FFX_RESOURCE_USAGE_READ_ONLY,
            uninitialized,
        );
        let counter = create(
            "counter",
            FfxSurfaceFormat::R32Uint,
            1,
            1,
            1,
            FFX_RESOURCE_USAGE_UAV,
            FfxResourceInitData::ffx_resource_init_buffer(4, &counter_data),
        );
        let mips = create(
            "mips",
            FfxSurfaceFormat::R16Float,
            64,
            32,
            0,
            FFX_RESOURCE_USAGE_UAV,
            uninitialized,
        );
        let exposure = create(
            "exposure",
            FfxSurfaceFormat::R32G32Float,
            2,
            1,
            1,
            FFX_RESOURCE_USAGE_UAV,
            FfxResourceInitData::ffx_resource_init_buffer(16, &exposure_data),
        );
        let samplers = [
            FfxFilterType::MinMagMipPoint,
            FfxFilterType::MinMagMipLinear,
        ]
        .map(|filter| FfxSamplerDescription {
            filter,
            address_mode_u: FfxAddressMode::Clamp,
            address_mode_v: FfxAddressMode::Clamp,
            address_mode_w: FfxAddressMode::Clamp,
            stage: FFX_BIND_COMPUTE_SHADER_STAGE,
        });
        let root_constants = [31, 6].map(|size| FfxRootConstantDescription {
            size,
            stage: FFX_BIND_COMPUTE_SHADER_STAGE,
        });
        let pipeline = backend
            .create_pipeline(
                FfxEffect::Fsr2,
                sp_fidelity::fsr2::FfxFsr2Pass::ComputeLuminancePyramid as u32,
                0,
                &FfxPipelineDescription {
                    context_flags: 0,
                    samplers: &samplers,
                    root_constants: &root_constants,
                    name: "FSR2-LUM_PYRAMID".into(),
                    stage: FFX_BIND_COMPUTE_SHADER_STAGE,
                    indirect_workload: 0,
                    backbuffer_format: FfxSurfaceFormat::Unknown,
                },
                context,
            )
            .unwrap();
        let resource = |name: &str| match name {
            "r_input_color_jittered" => (color, 0),
            "rw_spd_global_atomic" => (counter, 0),
            "rw_img_mip_shading_change" => (mips, 4),
            "rw_img_mip_5" => (mips, 5),
            _ => (exposure, 0),
        };
        let compute = FfxComputeJobDescription {
            // No groups: only the bound resources matter here.
            dimensions: [0, 1, 1],
            srv_textures: pipeline
                .srv_texture_bindings
                .iter()
                .map(|b| FfxTextureSRV {
                    resource: resource(&b.name).0,
                })
                .collect(),
            uav_textures: pipeline
                .uav_texture_bindings
                .iter()
                .map(|b| FfxTextureUAV {
                    resource: resource(&b.name).0,
                    mip: resource(&b.name).1,
                })
                .collect(),
            cbs: [31, 6]
                .map(|words| FfxConstantBuffer {
                    num_32bit_entries: words,
                    data: vec![0; words as usize],
                })
                .to_vec(),
            pipeline,
            ..Default::default()
        };
        backend
            .schedule_gpu_job(&FfxGpuJobDescription {
                job_label: "FSR2-LUM_PYRAMID".into(),
                descriptor: FfxGpuJobDescriptor::Compute(Box::new(compute)),
            })
            .unwrap();
        let readbacks = Rc::new(RefCell::new(Vec::new()));
        let sink = readbacks.clone();
        backend.set_job_observer(Some(Box::new(move |o: &mut FfxWgpuJobObservation<'_>| {
            if o.after || !matches!(o.job.descriptor, FfxGpuJobDescriptor::Compute(_)) {
                return;
            }
            for r in &o.resources {
                let readback = match (r.name, r.object) {
                    ("counter", FfxWgpuObject::Buffer(buffer)) => {
                        readback::Readback::buffer(o.device, o.encoder, buffer)
                    }
                    ("exposure", FfxWgpuObject::Texture(texture)) => {
                        readback::Readback::texture(o.device, o.encoder, texture, 0)
                    }
                    _ => continue,
                };
                sink.borrow_mut().push((r.name.to_owned(), readback));
            }
        })));
        let command_list =
            backend.ffx_get_command_list_wgpu(device.create_command_encoder(&Default::default()));
        backend.execute_gpu_jobs(command_list, context).unwrap();
        let encoder = backend.ffx_take_command_list_wgpu(command_list).unwrap();
        queue.submit([encoder.finish()]);
        let (names, pending): (Vec<_>, Vec<_>) = readbacks.take().into_iter().unzip();
        let bytes: HashMap<_, _> = names
            .into_iter()
            .zip(readback::Readback::read_all(&device, pending))
            .collect();
        assert_eq!(
            bytes.get("counter"),
            Some(&counter_data.to_vec()),
            "buffer backing"
        );
        let widened: Vec<u8> = exposure_data
            .chunks(8)
            .flat_map(|texel| texel.iter().copied().chain([0; 8]))
            .collect();
        assert_eq!(
            bytes.get("exposure"),
            Some(&widened),
            "RGBA32Float allocation"
        );
    }

    #[test]
    fn each_job_binds_its_own_resources_and_constants() {
        // Defects: a job runs with a group its pipeline made for another job
        // (another output, or an earlier frame's inputs), or with another
        // job's constants, including when two frames share one submission.
        // Expected: the generate-reactive pass's output for each job's own
        // inputs and scale, max(|color - opaque|) * scale with
        // FFX_FSR2_AUTOREACTIVEFLAGS_USE_COMPONENTS_MAX
        // (`ffx_fsr2_autogen_reactive_pass.wgsl`), as R8Unorm codes.
        let Some((device, queue)) = device() else {
            return;
        };
        let (backend, _) = ffx_get_interface_wgpu(&device);
        let mut backend = backend.borrow_mut();
        let context = backend
            .create_backend_context(FfxEffect::Fsr2, None)
            .unwrap();
        // Binary16 RGBA texels: black; a red of 0.25; a green of 0.5.
        let texels = |rgba: [u16; 4]| -> Vec<u8> {
            rgba.iter()
                .flat_map(|c| c.to_le_bytes())
                .cycle()
                .take(8 * 8 * 8)
                .collect()
        };
        let black = texels([0, 0, 0, 0x3c00]);
        let red = texels([0x3400, 0, 0, 0x3c00]);
        let green = texels([0, 0x3800, 0, 0x3c00]);
        let mut create = |name, format, usage, init_data| {
            backend
                .create_resource(
                    &FfxCreateResourceDescription {
                        heap_type: FfxHeapType::Default,
                        resource_description: FfxResourceDescription {
                            r#type: FfxResourceType::Texture2D,
                            format,
                            width: 8,
                            height: 8,
                            depth: 1,
                            mip_count: 1,
                            flags: FFX_RESOURCE_FLAGS_NONE,
                            usage,
                        },
                        initial_state: FFX_RESOURCE_STATE_COMPUTE_READ,
                        name,
                        id: 0,
                        init_data,
                    },
                    context,
                )
                .unwrap()
        };
        fn input(data: &[u8]) -> FfxResourceInitData<'_> {
            FfxResourceInitData::ffx_resource_init_buffer(data.len(), data)
        }
        let opaque = create(
            "opaque",
            FfxSurfaceFormat::R16G16B16A16Float,
            FFX_RESOURCE_USAGE_READ_ONLY,
            input(&black),
        );
        let red = create(
            "red",
            FfxSurfaceFormat::R16G16B16A16Float,
            FFX_RESOURCE_USAGE_READ_ONLY,
            input(&red),
        );
        let green = create(
            "green",
            FfxSurfaceFormat::R16G16B16A16Float,
            FFX_RESOURCE_USAGE_READ_ONLY,
            input(&green),
        );
        let uninitialized = FfxResourceInitData {
            r#type: FfxResourceInitDataType::Uninitialized,
            ..Default::default()
        };
        let outputs = ["x", "y"].map(|name| {
            create(
                name,
                FfxSurfaceFormat::R8Unorm,
                FFX_RESOURCE_USAGE_UAV,
                uninitialized,
            )
        });
        let samplers = [
            FfxFilterType::MinMagMipPoint,
            FfxFilterType::MinMagMipLinear,
        ]
        .map(|filter| FfxSamplerDescription {
            filter,
            address_mode_u: FfxAddressMode::Clamp,
            address_mode_v: FfxAddressMode::Clamp,
            address_mode_w: FfxAddressMode::Clamp,
            stage: FFX_BIND_COMPUTE_SHADER_STAGE,
        });
        let root_constants = [31, 6].map(|size| FfxRootConstantDescription {
            size,
            stage: FFX_BIND_COMPUTE_SHADER_STAGE,
        });
        let pipeline = backend
            .create_pipeline(
                FfxEffect::Fsr2,
                sp_fidelity::fsr2::FfxFsr2Pass::GenerateReactive as u32,
                0,
                &FfxPipelineDescription {
                    context_flags: 0,
                    samplers: &samplers,
                    root_constants: &root_constants,
                    name: "FSR2-GEN_REACTIVE".into(),
                    stage: FFX_BIND_COMPUTE_SHADER_STAGE,
                    indirect_workload: 0,
                    backbuffer_format: FfxSurfaceFormat::Unknown,
                },
                context,
            )
            .unwrap();
        let use_components_max =
            sp_fidelity::fsr2::resources::FFX_FSR2_AUTOREACTIVEFLAGS_USE_COMPONENTS_MAX;
        let job = |color, output, scale: f32| {
            let compute = FfxComputeJobDescription {
                dimensions: [1, 1, 1],
                srv_textures: pipeline
                    .srv_texture_bindings
                    .iter()
                    .map(|b| FfxTextureSRV {
                        resource: if b.name == "r_input_opaque_only" {
                            opaque
                        } else {
                            color
                        },
                    })
                    .collect(),
                uav_textures: vec![
                    FfxTextureUAV {
                        resource: output,
                        mip: 0,
                    };
                    pipeline.uav_texture_bindings.len()
                ],
                cbs: pipeline
                    .constant_buffer_bindings
                    .iter()
                    .map(|b| {
                        let data = if b.name == "cbGenerateReactive" {
                            vec![scale.to_bits(), 0, 0, use_components_max]
                        } else {
                            vec![0; 64]
                        };
                        FfxConstantBuffer {
                            num_32bit_entries: data.len() as u32,
                            data,
                        }
                    })
                    .collect(),
                pipeline: pipeline.clone(),
                ..Default::default()
            };
            FfxGpuJobDescription {
                job_label: "FSR2-GEN_REACTIVE".into(),
                descriptor: FfxGpuJobDescriptor::Compute(Box::new(compute)),
            }
        };
        let readbacks = Rc::new(RefCell::new(Vec::new()));
        let sink = readbacks.clone();
        backend.set_job_observer(Some(Box::new(move |o: &mut FfxWgpuJobObservation<'_>| {
            if !o.after || !matches!(o.job.descriptor, FfxGpuJobDescriptor::Compute(_)) {
                return;
            }
            for r in &o.resources {
                if let (true, FfxWgpuObject::Texture(texture)) = (r.writable, r.object) {
                    sink.borrow_mut()
                        .push(readback::Readback::texture(o.device, o.encoder, texture, 0));
                }
            }
        })));
        // Two frames into one encoder, the second swapping inputs and scales.
        let [x, y] = outputs;
        let mut encoder = device.create_command_encoder(&Default::default());
        for frame in [
            [(red, x, 1.), (green, y, 0.8)],
            [(green, x, 0.3), (red, y, 2.4)],
        ] {
            for (color, output, scale) in frame {
                backend
                    .schedule_gpu_job(&job(color, output, scale))
                    .unwrap();
            }
            let command_list = backend.ffx_get_command_list_wgpu(encoder);
            backend.execute_gpu_jobs(command_list, context).unwrap();
            encoder = backend.ffx_take_command_list_wgpu(command_list).unwrap();
        }
        queue.submit([encoder.finish()]);
        let codes: Vec<Vec<u8>> = readback::Readback::read_all(&device, readbacks.take());
        // 0.25 x 1, 0.5 x 0.8, 0.5 x 0.3 and 0.25 x 2.4 as R8Unorm codes.
        let expected = [0.25f32, 0.4, 0.15, 0.6].map(|v| (v * 255.).round() as i32);
        assert_eq!(codes.len(), expected.len());
        for (job, (texels, expected)) in codes.iter().zip(expected).enumerate() {
            assert_eq!(texels.len(), 64);
            assert!(
                texels
                    .iter()
                    .all(|&code| (i32::from(code) - expected).abs() <= 1),
                "job {job}: {texels:?}, expected {expected}"
            );
        }
    }

    #[test]
    fn standalone_fsr3_upscaling_builds_its_gpu_pipelines() {
        // The oracle enables frame generation, so it cannot catch an upscaling
        // shader accidentally hidden behind that feature. Exercise the public
        // context through the real WGSL and GPU compilers in either build.
        use sp_fidelity::fsr3upscaler::*;
        let Some((device, _queue)) = device() else {
            return;
        };
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let (_backend, interface) = ffx_get_interface_wgpu(&device);
        let mut context = FfxFsr3UpscalerContext::default();
        ffx_fsr3_upscaler_context_create(
            &mut context,
            &FfxFsr3UpscalerContextDescription {
                flags: FFX_FSR3UPSCALER_ENABLE_HIGH_DYNAMIC_RANGE,
                max_render_size: FfxDimensions2D {
                    width: 128,
                    height: 72,
                },
                max_upscale_size: FfxDimensions2D {
                    width: 192,
                    height: 108,
                },
                fp_message: None,
                backend_interface: interface,
            },
        )
        .unwrap();
        ffx_fsr3_upscaler_context_destroy(&mut context).unwrap();
        assert!(pollster::block_on(scope.pop()).is_none());
    }

    #[test]
    fn fsr2_runs_below_a_64_pixel_maximum_render_size() {
        // Defect: a UAV view of a mip the texture lacks. FSR2's luminance
        // pyramid binds FSR2_ExposureMips (half the maximum render size, full
        // chain) at mips 4 and 5 whatever its size (ffx_fsr2.cpp:669-678,
        // 998-1004); below 64 pixels the texture lacks mip 5, and below 32
        // mip 4 too. Expected: wgpu's validation accepts the context and a
        // frame at each size.
        use sp_fidelity::fsr2::*;
        let Some((device, queue)) = device() else {
            return;
        };
        for size in [2, 31, 32, 63] {
            let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
            let (backend, interface) = ffx_get_interface_wgpu(&device);
            let extent = FfxDimensions2D {
                width: size,
                height: size,
            };
            let mut context = FfxFsr2Context::default();
            ffx_fsr2_context_create(
                &mut context,
                &FfxFsr2ContextDescription {
                    flags: 0,
                    max_render_size: extent,
                    display_size: extent,
                    fp_message: None,
                    backend_interface: interface,
                },
            )
            .unwrap();
            let texture = |format, usage| {
                device.create_texture(&wgpu::TextureDescriptor {
                    label: None,
                    size: wgpu::Extent3d {
                        width: size,
                        height: size,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                })
            };
            let read = wgpu::TextureUsages::TEXTURE_BINDING;
            let color = texture(wgpu::TextureFormat::Rgba16Float, read);
            let depth = texture(wgpu::TextureFormat::R32Float, read);
            let motion = texture(wgpu::TextureFormat::Rg16Float, read);
            let output = texture(
                wgpu::TextureFormat::Rgba16Float,
                wgpu::TextureUsages::STORAGE_BINDING,
            );
            let mut description = FfxFsr2DispatchDescription {
                motion_vector_scale: FfxFloatCoords2D {
                    x: size as f32,
                    y: size as f32,
                },
                render_size: extent,
                frame_time_delta: 16.6,
                pre_exposure: 1.,
                reset: true,
                camera_near: 0.1,
                camera_far: 100.,
                camera_fov_angle_vertical: 1.,
                view_space_to_meters_factor: 1.,
                ..Default::default()
            };
            {
                let mut backend = backend.borrow_mut();
                let state = FFX_RESOURCE_STATE_COMPUTE_READ;
                description.command_list = backend
                    .ffx_get_command_list_wgpu(device.create_command_encoder(&Default::default()));
                description.color = backend.ffx_get_resource_wgpu(&color, "color", state);
                description.depth = backend.ffx_get_resource_wgpu(&depth, "depth", state);
                description.motion_vectors =
                    backend.ffx_get_resource_wgpu(&motion, "motion", state);
                description.output = backend.ffx_get_resource_wgpu(
                    &output,
                    "output",
                    FFX_RESOURCE_STATE_UNORDERED_ACCESS,
                );
            }
            ffx_fsr2_context_dispatch(&mut context, &description).unwrap();
            let encoder = backend
                .borrow_mut()
                .ffx_take_command_list_wgpu(description.command_list)
                .unwrap();
            queue.submit([encoder.finish()]);
            ffx_fsr2_context_destroy(&mut context).unwrap();
            if let Some(error) = pollster::block_on(scope.pop()) {
                panic!("{size}x{size}: {error}");
            }
        }
    }

    #[test]
    fn a_clear_job_wgpu_rejects_fails_before_it_records() {
        // Defect: a job whose view or bind group wgpu rejects is recorded
        // anyway, which wgpu reports only when the caller finishes the
        // encoder, invalidating the caller's whole encoder, while execution
        // reports success (SDK-P28); or the report loses wgpu's reason.
        // Forced by clearing a destroyed texture after a valid clear.
        // Expected, from wgpu's validation and the texels: execution fails
        // with FFX_ERROR_BACKEND_API_ERROR, `take_job_error` reports it once
        // with wgpu's message, which names the destroyed texture by its
        // label, the encoder finishes and runs without a validation error,
        // and the clear before the failure landed (0.25, 0.5, 0.75, 1 as IEEE
        // binary16: 3400, 3800, 3a00, 3c00).
        let Some((device, queue)) = device() else {
            return;
        };
        let (backend, _) = ffx_get_interface_wgpu(&device);
        let mut backend = backend.borrow_mut();
        let context = backend
            .create_backend_context(FfxEffect::Fsr2, None)
            .unwrap();
        let [kept, rejected] = ["kept", "destroyed clear target"].map(|name| {
            backend
                .create_resource(
                    &FfxCreateResourceDescription {
                        heap_type: FfxHeapType::Default,
                        resource_description: FfxResourceDescription {
                            r#type: FfxResourceType::Texture2D,
                            format: FfxSurfaceFormat::R16G16B16A16Float,
                            width: 13,
                            height: 9,
                            depth: 1,
                            mip_count: 1,
                            flags: FFX_RESOURCE_FLAGS_NONE,
                            usage: FFX_RESOURCE_USAGE_UAV,
                        },
                        initial_state: FFX_RESOURCE_STATE_UNORDERED_ACCESS,
                        name,
                        id: 0,
                        init_data: FfxResourceInitData::default(),
                    },
                    context,
                )
                .unwrap()
        });
        backend.texture(rejected).unwrap().destroy();
        for target in [kept, rejected] {
            backend
                .schedule_gpu_job(&FfxGpuJobDescription {
                    job_label: "Clear".into(),
                    descriptor: FfxGpuJobDescriptor::ClearFloat(FfxClearFloatJobDescription {
                        color: [0.25, 0.5, 0.75, 1.],
                        target,
                    }),
                })
                .unwrap();
        }
        let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let command_list =
            backend.ffx_get_command_list_wgpu(device.create_command_encoder(&Default::default()));
        assert_eq!(
            backend.execute_gpu_jobs(command_list, context),
            Err(FFX_ERROR_BACKEND_API_ERROR)
        );
        let error = backend.take_job_error().unwrap();
        assert_eq!(error.code, FFX_ERROR_BACKEND_API_ERROR);
        assert!(error.message.contains("destroyed clear target"), "{error}");
        assert_eq!(backend.take_job_error(), None);
        let mut encoder = backend.ffx_take_command_list_wgpu(command_list).unwrap();
        let readback =
            readback::Readback::texture(&device, &mut encoder, backend.texture(kept).unwrap(), 0);
        queue.submit([encoder.finish()]);
        let texels = readback::Readback::read_all(&device, vec![readback]).remove(0);
        if let Some(error) = pollster::block_on(validation.pop()) {
            panic!("{error}");
        }
        let cleared = [0x00, 0x34, 0x00, 0x38, 0x00, 0x3a, 0x00, 0x3c];
        assert_eq!(texels.len(), 13 * 9 * 8);
        assert!(texels.chunks_exact(8).all(|texel| texel == cleared));
    }

    #[test]
    fn an_fsr2_dispatch_whose_output_wgpu_rejects_leaves_the_encoder_valid() {
        // Defect: as for a clear job, for FSR2's compute jobs (SDK-P28): the
        // pass that writes the application's output binds a view wgpu
        // rejects, forced by destroying the output before the dispatch.
        // `ffxFsr2ContextDispatch` ignores `fpExecuteGpuJobs`'s result
        // (`ffx_fsr2.cpp:1321`), so `take_job_error` is how the application
        // learns. Expected, from wgpu's validation: the job error is
        // FFX_ERROR_BACKEND_API_ERROR with wgpu's message, which names the
        // destroyed output by its label, and the encoder finishes and runs
        // without a validation error.
        use sp_fidelity::fsr2::*;
        let Some((device, queue)) = device() else {
            return;
        };
        let size = 64;
        let extent = FfxDimensions2D {
            width: size,
            height: size,
        };
        let (backend, interface) = ffx_get_interface_wgpu(&device);
        let mut context = FfxFsr2Context::default();
        ffx_fsr2_context_create(
            &mut context,
            &FfxFsr2ContextDescription {
                flags: 0,
                max_render_size: extent,
                display_size: extent,
                fp_message: None,
                backend_interface: interface,
            },
        )
        .unwrap();
        let texture = |label, format, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: size,
                    height: size,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let read = wgpu::TextureUsages::TEXTURE_BINDING;
        let color = texture("color", wgpu::TextureFormat::Rgba16Float, read);
        let depth = texture("depth", wgpu::TextureFormat::R32Float, read);
        let motion = texture("motion", wgpu::TextureFormat::Rg16Float, read);
        let output = texture(
            "destroyed output",
            wgpu::TextureFormat::Rgba16Float,
            wgpu::TextureUsages::STORAGE_BINDING,
        );
        output.destroy();
        let mut description = FfxFsr2DispatchDescription {
            motion_vector_scale: FfxFloatCoords2D {
                x: size as f32,
                y: size as f32,
            },
            render_size: extent,
            frame_time_delta: 16.6,
            pre_exposure: 1.,
            reset: true,
            camera_near: 0.1,
            camera_far: 100.,
            camera_fov_angle_vertical: 1.,
            view_space_to_meters_factor: 1.,
            ..Default::default()
        };
        let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
        {
            let mut backend = backend.borrow_mut();
            let state = FFX_RESOURCE_STATE_COMPUTE_READ;
            description.command_list = backend
                .ffx_get_command_list_wgpu(device.create_command_encoder(&Default::default()));
            description.color = backend.ffx_get_resource_wgpu(&color, "color", state);
            description.depth = backend.ffx_get_resource_wgpu(&depth, "depth", state);
            description.motion_vectors = backend.ffx_get_resource_wgpu(&motion, "motion", state);
            description.output = backend.ffx_get_resource_wgpu(
                &output,
                "output",
                FFX_RESOURCE_STATE_UNORDERED_ACCESS,
            );
        }
        ffx_fsr2_context_dispatch(&mut context, &description).unwrap();
        let mut backend = backend.borrow_mut();
        let encoder = backend
            .ffx_take_command_list_wgpu(description.command_list)
            .unwrap();
        let error = backend.take_job_error().unwrap();
        assert_eq!(error.code, FFX_ERROR_BACKEND_API_ERROR);
        assert!(error.message.contains("destroyed output"), "{error}");
        drop(backend);
        queue.submit([encoder.finish()]);
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        if let Some(error) = pollster::block_on(validation.pop()) {
            panic!("{error}");
        }
        ffx_fsr2_context_destroy(&mut context).unwrap();
    }

    #[test]
    fn fsr2_upscales_a_uniform_frame_to_the_same_value_at_every_texel() {
        // Defect: a border tap outside the render size enters the
        // accumulate pass's rectification box as a zero sample (SDK-P35:
        // ffx_fsr2_upsample.h:326 and 436), so the history clamped into that
        // box darkens a corner texel on some jitter phases (by 13 % at the
        // bottom-left corner on phase 7 at native resolution). Expected,
        // independently of the shader: a frame of one grey, at rest, with
        // nothing reactive, comes out as that grey at every texel on every
        // phase, within the two binary16 stores it passes through (the
        // history and the output).
        use sp_fidelity::fsr2::*;
        let quality =
            ffx_fsr2_get_render_resolution_from_quality_mode(37, 23, FfxFsr2QualityMode::Quality)
                .unwrap();
        for (display, render) in [
            ((37, 23), (37, 23)),
            ((64, 64), (64, 64)),
            ((37, 23), quality),
        ] {
            if !fsr2_stays_in_range(display, render, [0., 0.], false) {
                return;
            }
        }
    }

    #[test]
    fn fsr2_upscales_a_uniform_frame_with_off_screen_history_to_the_same_value_at_every_texel() {
        // Defect: a new sample at the frame's edge (its history off screen,
        // or a reset) is written as the frame's Lanczos upsample, and where
        // the taps off the render area leave on-screen weights summing to
        // FSR2_EPSILON or less, the SDK writes that colour unnormalised
        // (SDK-P36: ffx_fsr2_upsample.h:447 and ffx_fsr2_accumulate.h:271):
        // at Ultra Performance, negative where the negative lobe outweighs
        // the rest. Expected, independently of the shader: a frame of one
        // grey moving 6 display pixels a frame to the right, nothing
        // reactive, comes out as that grey at every texel on every phase,
        // within the two binary16 stores it passes through.
        use sp_fidelity::fsr2::*;
        for quality in [
            FfxFsr2QualityMode::UltraPerformance,
            FfxFsr2QualityMode::Performance,
        ] {
            let render = ffx_fsr2_get_render_resolution_from_quality_mode(37, 23, quality).unwrap();
            if !fsr2_stays_in_range((37, 23), render, [-6. / 37., 0.], false) {
                return;
            }
        }
    }

    #[test]
    fn fsr2_keeps_a_band_meeting_the_frame_s_edges_within_the_frame_s_range() {
        // Defect: a tap off the render area loads zero (`ClampLoad` with a
        // zero offset clamps nothing) and widens the accumulate pass's
        // deringing bounds (SDK-P37: ffx_fsr2_upsample.h:326, the
        // rectification box's aabbMin), so at the frame's left and right
        // edges the Lanczos upsample's undershoot beside a brighter band is
        // not clamped: the grey there drops by up to 16 % at native
        // resolution. Expected, independently of the shader: a grey frame
        // with a brighter band of rows across its full width, at rest,
        // nothing reactive, stays within its range, the grey to the band's,
        // at every texel on every phase, within the two binary16 stores it
        // passes through.
        use sp_fidelity::fsr2::*;
        let quality =
            ffx_fsr2_get_render_resolution_from_quality_mode(37, 23, FfxFsr2QualityMode::Quality)
                .unwrap();
        for render in [(37, 23), quality] {
            if !fsr2_stays_in_range((37, 23), render, [0., 0.], true) {
                return;
            }
        }
    }

    /// Runs FSR2 through the backend on a frame of one grey, with a brighter
    /// band of rows across its full width (its middle third) if `band`,
    /// moving by `motion` (UV a frame, previous minus current), infinitely
    /// far, over every jitter phase from a reset, and asserts every output
    /// texel lies within the frame's range (the grey, or the grey to the
    /// band's) widened by the two binary16 stores it passes through (the
    /// history and the output). False when no adapter is available.
    fn fsr2_stays_in_range(
        display: (u32, u32),
        render: (u32, u32),
        motion: [f32; 2],
        band: bool,
    ) -> bool {
        use sp_fidelity::fsr2::*;
        let Some((device, queue)) = device() else {
            return false;
        };
        // The grey, the band's, and the band's render rows.
        const GREY: f32 = 0.25;
        const BAND: f32 = 1.;
        let rows = render.1 / 3..render.1 * 2 / 3;
        let (low, high) = (
            GREY * (1. - 2. / 2048.),
            if band { BAND } else { GREY } * (1. + 2. / 2048.),
        );
        let display = FfxDimensions2D {
            width: display.0,
            height: display.1,
        };
        let render = FfxDimensions2D {
            width: render.0,
            height: render.1,
        };
        let (backend, interface) = ffx_get_interface_wgpu(&device);
        let mut context = FfxFsr2Context::default();
        ffx_fsr2_context_create(
            &mut context,
            &FfxFsr2ContextDescription {
                flags: FFX_FSR2_ENABLE_HIGH_DYNAMIC_RANGE
                    | FFX_FSR2_ENABLE_DEPTH_INVERTED
                    | FFX_FSR2_ENABLE_DEPTH_INFINITE,
                max_render_size: display,
                display_size: display,
                fp_message: None,
                backend_interface: interface,
            },
        )
        .unwrap();
        let texture = |size: FfxDimensions2D, format: wgpu::TextureFormat, usage, data: &[u8]| {
            device.create_texture_with_data(
                &queue,
                &wgpu::TextureDescriptor {
                    label: None,
                    size: wgpu::Extent3d {
                        width: size.width,
                        height: size.height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                },
                wgpu::util::TextureDataOrder::LayerMajor,
                data,
            )
        };
        let texels = |size: FfxDimensions2D| (size.width * size.height) as usize;
        let read = wgpu::TextureUsages::TEXTURE_BINDING;
        let colors: Vec<f32> = (0..render.height)
            .flat_map(|y| {
                let v = if band && rows.contains(&y) {
                    BAND
                } else {
                    GREY
                };
                [v, v, v, 1.].repeat(render.width as usize)
            })
            .collect();
        let color = texture(
            render,
            wgpu::TextureFormat::Rgba32Float,
            read,
            bytemuck::cast_slice(&colors),
        );
        // Infinitely far, reversed-Z.
        let depth = texture(
            render,
            wgpu::TextureFormat::R32Float,
            read,
            &[0; 4].repeat(texels(render)),
        );
        let motion = texture(
            render,
            wgpu::TextureFormat::Rg32Float,
            read,
            bytemuck::cast_slice(&motion.repeat(texels(render))),
        );
        let output = texture(
            display,
            wgpu::TextureFormat::Rgba16Float,
            wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC,
            &[0; 8].repeat(texels(display)),
        );
        let phases = ffx_fsr2_get_jitter_phase_count(
            i32::try_from(render.width).unwrap(),
            i32::try_from(display.width).unwrap(),
        );
        for frame in 0..phases + 1 {
            let (x, y) = ffx_fsr2_get_jitter_offset(frame, phases).unwrap();
            let mut description = FfxFsr2DispatchDescription {
                jitter_offset: FfxFloatCoords2D { x, y },
                motion_vector_scale: FfxFloatCoords2D {
                    x: render.width as f32,
                    y: render.height as f32,
                },
                render_size: render,
                frame_time_delta: 16.6,
                pre_exposure: 1.,
                reset: frame == 0,
                camera_near: f32::MAX,
                camera_far: 0.1,
                camera_fov_angle_vertical: 1.,
                view_space_to_meters_factor: 1.,
                ..Default::default()
            };
            {
                let mut backend = backend.borrow_mut();
                let state = FFX_RESOURCE_STATE_COMPUTE_READ;
                description.command_list = backend
                    .ffx_get_command_list_wgpu(device.create_command_encoder(&Default::default()));
                description.color = backend.ffx_get_resource_wgpu(&color, "color", state);
                description.depth = backend.ffx_get_resource_wgpu(&depth, "depth", state);
                description.motion_vectors =
                    backend.ffx_get_resource_wgpu(&motion, "motion", state);
                description.output = backend.ffx_get_resource_wgpu(
                    &output,
                    "output",
                    FFX_RESOURCE_STATE_UNORDERED_ACCESS,
                );
            }
            ffx_fsr2_context_dispatch(&mut context, &description).unwrap();
            let mut encoder = backend
                .borrow_mut()
                .ffx_take_command_list_wgpu(description.command_list)
                .unwrap();
            let readback = readback::Readback::texture(&device, &mut encoder, &output, 0);
            queue.submit([encoder.finish()]);
            let texels = readback::Readback::read_all(&device, vec![readback]).remove(0);
            for (i, texel) in texels.chunks_exact(8).enumerate() {
                for channel in texel[..6].chunks_exact(2) {
                    let value = half_to_f32(u16::from_le_bytes([channel[0], channel[1]]));
                    assert!(
                        (low..=high).contains(&value),
                        "{}x{} from {}x{}, jitter phase {frame} ({x}, {y}): texel ({}, {}) is {value}",
                        display.width,
                        display.height,
                        render.width,
                        render.height,
                        i as u32 % display.width,
                        i as u32 / display.width,
                    );
                }
            }
        }
        ffx_fsr2_context_destroy(&mut context).unwrap();
        true
    }

    /// An IEEE binary16 value.
    fn half_to_f32(bits: u16) -> f32 {
        let exponent = i32::from((bits >> 10) & 0x1f);
        let fraction = f32::from(bits & 0x3ff);
        let magnitude = match exponent {
            0 => fraction * 2f32.powi(-24),
            0x1f if fraction == 0. => f32::INFINITY,
            0x1f => f32::NAN,
            _ => (1. + fraction / 1024.) * 2f32.powi(exponent - 15),
        };
        if bits & 0x8000 == 0 {
            magnitude
        } else {
            -magnitude
        }
    }
}
