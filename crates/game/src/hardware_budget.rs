//! Cross-platform hardware budget tiers for world streaming and asset caches.
//!
//! Computes each limit independently from the resource that constrains it:
//! - RAM caps derive continuously from `MemAvailable` at startup (clamped by
//!   `MemTotal`) so 4 GiB, 8 GiB, 12 GiB, 16 GiB, 20 GiB, and 32+ GiB machines
//!   all receive sensible limits with no table gaps.
//! - Background loader thread counts derive from `available_parallelism()`
//!   (which respects Linux `taskset` CPU affinity and cgroup quotas), while
//!   leaving `P0Critical` foreground loading thread counts identical to
//!   `origin/main`.
//! - VRAM is intentionally decoupled from M1 CPU-side caches (and
//!   `shadows::detected_low_vram` is untouched).
//!
//! QA and users can override presets with `KJK_STREAM_TIER=potato|standard|high`
//! and `KJK_STREAM_PRELOAD=0|1`.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * MIB;

/// Low-memory safety floor: skip speculative preloads when live available RAM
/// drops below 1.5 GiB.
pub const DEFAULT_LOW_MEM_FLOOR_BYTES: u64 = 1536 * MIB;

/// User-facing / QA streaming tier preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamingTier {
    Potato,
    Standard,
    High,
}

impl StreamingTier {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "potato" | "low" => Some(Self::Potato),
            "standard" | "medium" | "mid" => Some(Self::Standard),
            "high" | "ultra" => Some(Self::High),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Potato => "potato",
            Self::Standard => "standard",
            Self::High => "high",
        }
    }
}

/// Process-wide streaming and asset-cache resource budgets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HardwareBudget {
    pub tier: StreamingTier,
    pub mem_total_bytes: u64,
    pub mem_available_bytes: u64,
    pub cores: usize,
    /// Byte cap for `session::AreaCache` (collision + nav LRU).
    pub area_cache_bytes: usize,
    /// Byte cap for `viewer::TEXTURES`.
    pub texture_lru_bytes: usize,
    /// Byte cap for `viewer::COMPANION_TEXTURES`.
    pub companion_texture_lru_bytes: usize,
    /// Byte cap for `viewer::PARSED_MODELS`.
    pub parsed_models_bytes: usize,
    /// Byte cap for `viewer::MODEL_IRS`.
    pub model_irs_bytes: usize,
    /// Byte cap for `viewer::MODEL_FX`.
    pub model_fx_bytes: usize,
    /// Maximum concurrent runnable threads across background (`P1..P3`) work.
    pub bg_workers: usize,
    /// Whether background preloads may also warm `PreparedRender` (textures/meshes).
    pub speculative_render: bool,
    /// Whether proximity door/trigger speculative preloading is enabled by default.
    pub speculative_exits: bool,
    /// Minimum live `MemAvailable` required before starting speculative work.
    pub low_mem_floor_bytes: u64,
    /// M2 dormant texture pool cap (strong handles kept after an area is left).
    /// Always gated to `0` on Potato, low-VRAM, integrated/unified, or unknown
    /// VRAM GPUs via [`GpuStreamingClass::effective_dormant_pool_bytes`].
    pub vram_pool_dormant_bytes: usize,
    /// M2 soft resident VRAM budget tracked by `CellVramLedger` (watermark 85%).
    pub vram_soft_budget_bytes: usize,
    /// M2 main-thread upload creation budget per frame when GPU load is idle (us).
    pub upload_budget_us_normal: u32,
    /// M2 render-thread upload byte budget per frame when GPU load is idle.
    pub upload_budget_bytes_normal: usize,
    /// M2 main-thread upload creation budget per frame under high GPU load or
    /// missing GPU timestamps (us).
    pub upload_budget_us_throttled: u32,
    /// M2 render-thread upload byte budget per frame under high GPU load or
    /// missing GPU timestamps.
    pub upload_budget_bytes_throttled: usize,
    /// M2 maximum new non-primary RT room BLAS chunks built per frame.
    pub rt_room_chunks_per_frame: usize,
    /// M3 maximum simultaneously resident render cells (1 lit primary + N-1
    /// hidden dormant cells): `1` Potato, `2` Standard, `3` High.
    pub max_resident_render_cells: usize,
    /// M4 maximum simultaneously active sim cells in `UniverseMode::MultiCell`
    /// (`H13`): `1` Potato (default safe cap; `2` when explicitly testing
    /// multi-cell via `max_active_cells_for(true)`), `3` Standard, `3` High.
    pub max_active_cells: u8,
}

/// Adapter class reported by the active render device (`RenderAdapterInfo`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GpuDeviceClass {
    Discrete,
    Integrated,
    Virtual,
    Cpu,
    #[default]
    Unknown,
}

/// GPU-side streaming capabilities resolved once the render adapter exists
/// (`ScenePlugin::finish`), cleanly decoupled from early CPU `HardwareBudget`.
#[derive(bevy::prelude::Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct GpuStreamingClass {
    pub device_class: GpuDeviceClass,
    pub dedicated_vram_bytes: Option<u64>,
    pub low_vram: bool,
    pub blocks_on_gpu: bool,
    pub max_texture_side: u32,
    pub stage_override: Option<bool>,
    pub sync_upload_forced: bool,
    pub dormant_pool_override_bytes: Option<usize>,
    pub soft_budget_override_bytes: Option<usize>,
}

impl Default for GpuStreamingClass {
    fn default() -> Self {
        // Conservative default before `ScenePlugin::finish` inspects the adapter:
        // unknown GPU / unknown VRAM -> no background staging, 0 dormant pool.
        Self {
            device_class: GpuDeviceClass::Unknown,
            dedicated_vram_bytes: None,
            low_vram: true,
            blocks_on_gpu: false,
            max_texture_side: 8192,
            stage_override: parse_bool_env("KJK_STREAM_GPU_STAGE"),
            sync_upload_forced: std::env::var("KJK_STREAM_UPLOAD")
                .is_ok_and(|v| v.trim().eq_ignore_ascii_case("sync")),
            dormant_pool_override_bytes: parse_mib_env("KJK_VRAM_POOL_MB"),
            soft_budget_override_bytes: parse_mib_env("KJK_VRAM_BUDGET_MB"),
        }
    }
}

impl GpuStreamingClass {
    /// Deterministic constructor for unit/probe verification across every
    /// hardware profile without needing a real GPU adapter.
    #[allow(clippy::too_many_arguments)]
    pub fn from_adapter(
        device_class: GpuDeviceClass,
        dedicated_vram_bytes: Option<u64>,
        low_vram_override: Option<bool>,
        blocks_on_gpu: bool,
        max_texture_side: u32,
        stage_override: Option<bool>,
        sync_upload_forced: bool,
        dormant_pool_override_bytes: Option<usize>,
        soft_budget_override_bytes: Option<usize>,
    ) -> Self {
        let low_vram = low_vram_override.unwrap_or(match device_class {
            GpuDeviceClass::Discrete => match dedicated_vram_bytes {
                Some(bytes) => bytes <= crate::shadows::LOW_VRAM_LIMIT_BYTES,
                None => true,
            },
            // Integrated / unified / virtual / CPU / unknown GPUs share RAM or
            // lack dedicated VRAM: always treat as low-VRAM by default.
            _ => true,
        });
        Self {
            device_class,
            dedicated_vram_bytes,
            low_vram,
            blocks_on_gpu,
            max_texture_side: max_texture_side.max(1024),
            stage_override,
            sync_upload_forced,
            dormant_pool_override_bytes,
            soft_budget_override_bytes,
        }
    }

    /// Detects the GPU streaming class from Bevy's `RenderAdapterInfo` and
    /// environment overrides. The card's memory comes from the video memory
    /// authority (`video_memory::dedicated_vram_bytes`): the size of its
    /// largest Vulkan heap, capped by `KJK_VIDEO_MEMORY_MIB`, so that a
    /// capped run classifies its card as a card of that size would be.
    pub fn detect(
        adapter: Option<&bevy::render::renderer::RenderAdapterInfo>,
        device: Option<&bevy::render::renderer::RenderDevice>,
        blocks_on_gpu: bool,
        max_texture_side: u32,
    ) -> Self {
        let (device_class, dedicated_vram_bytes) = match adapter {
            Some(info) => {
                let class = match info.device_type {
                    wgpu::DeviceType::DiscreteGpu => GpuDeviceClass::Discrete,
                    wgpu::DeviceType::IntegratedGpu => GpuDeviceClass::Integrated,
                    wgpu::DeviceType::VirtualGpu => GpuDeviceClass::Virtual,
                    wgpu::DeviceType::Cpu => GpuDeviceClass::Cpu,
                    wgpu::DeviceType::Other => GpuDeviceClass::Unknown,
                };
                let vram = crate::video_memory::dedicated_vram_bytes(
                    device.map(|device| device.wgpu_device()),
                    info,
                );
                (class, vram)
            }
            None => (GpuDeviceClass::Unknown, None),
        };
        Self::from_adapter(
            device_class,
            dedicated_vram_bytes,
            crate::shadows::low_vram_env_override(),
            blocks_on_gpu,
            max_texture_side,
            parse_bool_env("KJK_STREAM_GPU_STAGE"),
            std::env::var("KJK_STREAM_UPLOAD").is_ok_and(|v| v.trim().eq_ignore_ascii_case("sync")),
            parse_mib_env("KJK_VRAM_POOL_MB"),
            parse_mib_env("KJK_VRAM_BUDGET_MB"),
        )
    }

    /// Whether early background texture staging (`CellUploadQueue`) is safe
    /// and enabled on this machine.
    pub fn allows_background_staging(&self, budget: &HardwareBudget) -> bool {
        if self.sync_upload_forced || !self.blocks_on_gpu {
            return false;
        }
        if let Some(forced) = self.stage_override {
            return forced;
        }
        // Note: `self.low_vram` already enforces `dedicated_vram_bytes > LOW_VRAM_LIMIT_BYTES`
        // AND treats unknown VRAM (`None`) as `low_vram = true` unless explicitly overridden
        // via `KJK_LOW_VRAM=0` (`L3`: consistent with `effective_dormant_pool_bytes`).
        budget.speculative_render
            && budget.tier != StreamingTier::Potato
            && self.device_class == GpuDeviceClass::Discrete
            && !self.low_vram
    }

    /// Effective byte cap for dormant (unpinned) strong texture handles in
    /// `AssetTexturePool`. Always `0` on Potato, low-VRAM, integrated/unified,
    /// or unknown-VRAM machines unless explicitly overridden for QA.
    pub fn effective_dormant_pool_bytes(&self, budget: &HardwareBudget) -> usize {
        if let Some(forced) = self.dormant_pool_override_bytes {
            return forced;
        }
        if budget.tier == StreamingTier::Potato
            || self.low_vram
            || self.device_class != GpuDeviceClass::Discrete
            || !self.blocks_on_gpu
        {
            return 0;
        }
        budget.vram_pool_dormant_bytes
    }

    /// Effective soft resident VRAM budget for `CellVramLedger` watermark
    /// checks. The cell streamer reads it only while the video memory
    /// authority has no budget (`video_memory::active`). With a budget, the
    /// authority's own room decides.
    pub fn effective_soft_vram_budget(&self, budget: &HardwareBudget) -> usize {
        if let Some(forced) = self.soft_budget_override_bytes {
            return forced;
        }
        let base = if self.low_vram || self.device_class != GpuDeviceClass::Discrete {
            512 * MIB as usize
        } else {
            budget.vram_soft_budget_bytes
        };
        match self.dedicated_vram_bytes {
            Some(vram) => {
                let half_vram = ((vram / 2).max(256 * MIB)) as usize;
                base.min(half_vram)
            }
            None => base,
        }
    }
}

impl HardwareBudget {
    /// Returns the process-wide detected (or env-overridden) budget.
    pub fn current() -> &'static HardwareBudget {
        static BUDGET: OnceLock<HardwareBudget> = OnceLock::new();
        BUDGET.get_or_init(detect)
    }

    /// Computes budgets purely from observed system resources and optional
    /// environment overrides. Deterministic and unit-testable at every boundary.
    pub fn from_system(
        mem_total_bytes: u64,
        mem_available_bytes: u64,
        cores: usize,
        tier_override: Option<StreamingTier>,
        preload_override: Option<bool>,
    ) -> HardwareBudget {
        let cores = cores.max(1);
        let mem_total = mem_total_bytes.max(1);
        // Some containers/VMs report available == 0; fall back to half of total.
        let mem_avail = if mem_available_bytes > 0 {
            mem_available_bytes.min(mem_total)
        } else {
            mem_total / 2
        };

        if let Some(tier) = tier_override {
            return Self::preset(tier, mem_total, mem_avail, cores, preload_override);
        }

        // Continuous RAM scaling from MemAvailable, clamped by MemTotal.
        let area_from_avail = (mem_avail / 100).saturating_mul(3);
        let area_from_total = (mem_total / 100).saturating_mul(4);
        let area_cache_bytes = area_from_avail
            .min(area_from_total)
            .clamp(96 * MIB, 512 * MIB) as usize;

        // Keep at least 192 MiB per texture LRU (matching the Potato preset
        // floor, N3) so A <-> B revisits of a large area never thrash decoded
        // textures on real 8 GiB machines.
        let tex_from_avail = (mem_avail / 100).saturating_mul(4);
        let tex_from_total = (mem_total / 100).saturating_mul(5);
        let tex_cap = tex_from_avail
            .min(tex_from_total)
            .clamp(192 * MIB, 384 * MIB) as usize;

        // Model/FX cache floors never dip below the Potato preset (N3).
        let (parsed_models_bytes, model_irs_bytes, model_fx_bytes) = if mem_total <= 8 * GIB {
            (48 * MIB as usize, 96 * MIB as usize, 24 * MIB as usize)
        } else if mem_total <= 20 * GIB {
            (96 * MIB as usize, 192 * MIB as usize, 48 * MIB as usize)
        } else {
            (192 * MIB as usize, 384 * MIB as usize, 64 * MIB as usize)
        };

        let tier = if cores <= 4 || mem_total <= 8 * GIB || mem_avail < 3 * GIB {
            StreamingTier::Potato
        } else if cores <= 8 || mem_total < 24 * GIB || mem_avail < 8 * GIB {
            StreamingTier::Standard
        } else {
            StreamingTier::High
        };

        // Background thread budget: Potato is strictly capped at 1 worker even
        // on 8-core / 8 GiB laptops (N2).
        let bg_workers = if tier == StreamingTier::Potato {
            1
        } else {
            match cores {
                0..=4 => 1,
                5..=8 => 2,
                9..=12 => 3,
                _ => 4,
            }
        };

        // Speculative preloading and background scene builds are disabled by
        // default on Potato tier (including 8 GiB / 8-core machines, N2).
        let default_speculative =
            tier != StreamingTier::Potato && mem_avail >= 2560 * MIB && cores >= 5;
        let speculative_exits = preload_override.unwrap_or(default_speculative);
        let speculative_render = speculative_exits
            && tier != StreamingTier::Potato
            && mem_avail >= 2560 * MIB
            && cores >= 5;

        let (
            vram_pool_dormant_bytes,
            vram_soft_budget_bytes,
            upload_us,
            upload_bytes,
            max_resident_render_cells,
            max_active_cells,
        ) = match tier {
            StreamingTier::Potato => (0, 512 * MIB as usize, 750, 4 * MIB as usize, 1, 1),
            StreamingTier::Standard => (
                192 * MIB as usize,
                1536 * MIB as usize,
                1500,
                8 * MIB as usize,
                2,
                3,
            ),
            StreamingTier::High => (
                512 * MIB as usize,
                2560 * MIB as usize,
                1500,
                8 * MIB as usize,
                3,
                3,
            ),
        };

        HardwareBudget {
            tier,
            mem_total_bytes: mem_total,
            mem_available_bytes: mem_avail,
            cores,
            area_cache_bytes,
            texture_lru_bytes: tex_cap,
            companion_texture_lru_bytes: tex_cap,
            parsed_models_bytes,
            model_irs_bytes,
            model_fx_bytes,
            bg_workers,
            speculative_render,
            speculative_exits,
            low_mem_floor_bytes: DEFAULT_LOW_MEM_FLOOR_BYTES,
            vram_pool_dormant_bytes,
            vram_soft_budget_bytes,
            upload_budget_us_normal: upload_us,
            upload_budget_bytes_normal: upload_bytes,
            upload_budget_us_throttled: 500,
            upload_budget_bytes_throttled: 2 * MIB as usize,
            rt_room_chunks_per_frame: 1,
            max_resident_render_cells,
            max_active_cells,
        }
    }

    /// Explicit preset envelope for `KJK_STREAM_TIER=potato|standard|high`.
    pub fn preset(
        tier: StreamingTier,
        mem_total_bytes: u64,
        mem_available_bytes: u64,
        cores: usize,
        preload_override: Option<bool>,
    ) -> HardwareBudget {
        let cores = cores.max(1);
        match tier {
            StreamingTier::Potato => HardwareBudget {
                tier,
                mem_total_bytes,
                mem_available_bytes,
                cores,
                area_cache_bytes: 96 * MIB as usize,
                texture_lru_bytes: 192 * MIB as usize,
                companion_texture_lru_bytes: 192 * MIB as usize,
                parsed_models_bytes: 48 * MIB as usize,
                model_irs_bytes: 96 * MIB as usize,
                model_fx_bytes: 24 * MIB as usize,
                bg_workers: 1,
                speculative_render: false,
                speculative_exits: preload_override.unwrap_or(false),
                low_mem_floor_bytes: DEFAULT_LOW_MEM_FLOOR_BYTES,
                vram_pool_dormant_bytes: 0,
                vram_soft_budget_bytes: 512 * MIB as usize,
                upload_budget_us_normal: 750,
                upload_budget_bytes_normal: 4 * MIB as usize,
                upload_budget_us_throttled: 500,
                upload_budget_bytes_throttled: 2 * MIB as usize,
                rt_room_chunks_per_frame: 1,
                max_resident_render_cells: 1,
                max_active_cells: 1,
            },
            StreamingTier::Standard => HardwareBudget {
                tier,
                mem_total_bytes,
                mem_available_bytes,
                cores,
                area_cache_bytes: 256 * MIB as usize,
                texture_lru_bytes: 256 * MIB as usize,
                companion_texture_lru_bytes: 256 * MIB as usize,
                parsed_models_bytes: 96 * MIB as usize,
                model_irs_bytes: 192 * MIB as usize,
                model_fx_bytes: 48 * MIB as usize,
                bg_workers: cores.clamp(1, 2),
                speculative_render: preload_override.unwrap_or(true),
                speculative_exits: preload_override.unwrap_or(true),
                low_mem_floor_bytes: DEFAULT_LOW_MEM_FLOOR_BYTES,
                vram_pool_dormant_bytes: 192 * MIB as usize,
                vram_soft_budget_bytes: 1536 * MIB as usize,
                upload_budget_us_normal: 1500,
                upload_budget_bytes_normal: 8 * MIB as usize,
                upload_budget_us_throttled: 500,
                upload_budget_bytes_throttled: 2 * MIB as usize,
                rt_room_chunks_per_frame: 1,
                max_resident_render_cells: 2,
                max_active_cells: 3,
            },
            StreamingTier::High => HardwareBudget {
                tier,
                mem_total_bytes,
                mem_available_bytes,
                cores,
                area_cache_bytes: 512 * MIB as usize,
                texture_lru_bytes: 384 * MIB as usize,
                companion_texture_lru_bytes: 384 * MIB as usize,
                parsed_models_bytes: 192 * MIB as usize,
                model_irs_bytes: 384 * MIB as usize,
                model_fx_bytes: 64 * MIB as usize,
                bg_workers: cores.clamp(1, 4),
                speculative_render: preload_override.unwrap_or(true),
                speculative_exits: preload_override.unwrap_or(true),
                low_mem_floor_bytes: DEFAULT_LOW_MEM_FLOOR_BYTES,
                vram_pool_dormant_bytes: 512 * MIB as usize,
                vram_soft_budget_bytes: 2560 * MIB as usize,
                upload_budget_us_normal: 1500,
                upload_budget_bytes_normal: 8 * MIB as usize,
                upload_budget_us_throttled: 500,
                upload_budget_bytes_throttled: 2 * MIB as usize,
                rt_room_chunks_per_frame: 1,
                max_resident_render_cells: 3,
                max_active_cells: 3,
            },
        }
    }

    /// Effective M4 active-cell cap (`H13`):
    /// - `Potato` defaults to `1` so classic single-cell hardware pays zero
    ///   dual-cell overhead, and allows `2` when explicitly running an opt-in
    ///   multi-cell world/test profile (`multi_cell_explicit = true`).
    /// - `Standard` and `High` cap at `3`.
    pub const fn max_active_cells_for(&self, multi_cell_explicit: bool) -> u8 {
        match self.tier {
            StreamingTier::Potato => {
                if multi_cell_explicit {
                    2
                } else {
                    1
                }
            }
            StreamingTier::Standard | StreamingTier::High => 3,
        }
    }

    /// Whether live available system memory is currently above the safety floor
    /// required to launch or continue speculative preloading.
    pub fn has_memory_headroom(&self) -> bool {
        live_mem_available_bytes() >= self.low_mem_floor_bytes
    }
}

/// Optional atomic override for live available memory (bytes, 0 = disabled),
/// used by Spike 8 low-memory chaos tests.
static TEST_MEM_AVAILABLE_OVERRIDE: AtomicU64 = AtomicU64::new(0);

/// Sets (or clears with `None`) a synthetic `live_mem_available_bytes()` value
/// for tests and probes.
pub fn set_test_mem_available_override(bytes: Option<u64>) {
    TEST_MEM_AVAILABLE_OVERRIDE.store(bytes.unwrap_or(0), Ordering::Relaxed);
}

/// Queries live available system RAM across Windows, macOS, and Linux.
///
/// Reuses one `sysinfo::System` and caches the sample for 1.5 seconds so
/// per-frame checks (`PreloadController::tick`) never allocate or call OS
/// memory queries on the main thread every frame (M5).
pub fn live_mem_available_bytes() -> u64 {
    let test_override = TEST_MEM_AVAILABLE_OVERRIDE.load(Ordering::Relaxed);
    if test_override > 0 {
        return test_override;
    }
    static ENV_OVERRIDE: OnceLock<Option<u64>> = OnceLock::new();
    if let Some(bytes) = *ENV_OVERRIDE.get_or_init(|| {
        std::env::var("KJK_TEST_MEM_AVAIL_MIB")
            .ok()
            .and_then(|raw| raw.trim().parse::<u64>().ok())
            .map(|mib| mib.saturating_mul(MIB))
    }) {
        return bytes;
    }
    const SAMPLE_TTL: Duration = Duration::from_millis(1500);
    struct MemSampler {
        sys: sysinfo::System,
        last_at: Instant,
        last_bytes: u64,
    }
    static SAMPLER: OnceLock<Mutex<MemSampler>> = OnceLock::new();
    let lock = SAMPLER.get_or_init(|| {
        let mut sys = sysinfo::System::new_with_specifics(
            sysinfo::RefreshKind::nothing()
                .with_memory(sysinfo::MemoryRefreshKind::nothing().with_ram()),
        );
        sys.refresh_memory_specifics(sysinfo::MemoryRefreshKind::nothing().with_ram());
        let avail = sys.available_memory();
        let bytes = if avail > 0 { avail } else { sys.free_memory() };
        Mutex::new(MemSampler {
            sys,
            last_at: Instant::now(),
            last_bytes: bytes,
        })
    });
    let mut guard = lock
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if guard.last_at.elapsed() >= SAMPLE_TTL {
        guard
            .sys
            .refresh_memory_specifics(sysinfo::MemoryRefreshKind::nothing().with_ram());
        let avail = guard.sys.available_memory();
        guard.last_bytes = if avail > 0 {
            avail
        } else {
            guard.sys.free_memory()
        };
        guard.last_at = Instant::now();
    }
    guard.last_bytes
}

fn parse_bool_env(name: &str) -> Option<bool> {
    let raw = std::env::var(name).ok()?;
    match raw.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "on" | "yes" => Some(true),
        "0" | "false" | "off" | "no" => Some(false),
        _ => None,
    }
}

fn parse_mib_env(name: &str) -> Option<usize> {
    let raw = std::env::var(name).ok()?;
    raw.trim()
        .parse::<u64>()
        .ok()
        .map(|mib| (mib.saturating_mul(MIB)) as usize)
}

fn detect() -> HardwareBudget {
    let mut sys = sysinfo::System::new_with_specifics(
        sysinfo::RefreshKind::nothing()
            .with_memory(sysinfo::MemoryRefreshKind::nothing().with_ram()),
    );
    sys.refresh_memory_specifics(sysinfo::MemoryRefreshKind::nothing().with_ram());
    let mem_total = sys.total_memory();
    let mem_avail = {
        let a = sys.available_memory();
        if a > 0 { a } else { sys.free_memory() }
    };
    let cores = std::thread::available_parallelism()
        .map(std::num::NonZeroUsize::get)
        .unwrap_or(2);
    let tier_override = std::env::var("KJK_STREAM_TIER")
        .ok()
        .and_then(|v| StreamingTier::parse(&v));
    let preload_override = parse_bool_env("KJK_STREAM_PRELOAD");
    HardwareBudget::from_system(mem_total, mem_avail, cores, tier_override, preload_override)
}

/// Self-check of `HardwareBudget` tiering & override invariants (invoked by M1 probes).
#[cfg(feature = "probes")]
pub fn verify_invariants() -> Result<(), String> {
    for &gib in &[2u64, 4, 8, 12, 16, 20, 24, 32, 64] {
        for &cores in &[1usize, 2, 4, 5, 8, 9, 12, 16] {
            let total = gib * GIB;
            let avail = (total * 3) / 4;
            let b = HardwareBudget::from_system(total, avail, cores, None, None);
            if b.area_cache_bytes < 96 * MIB as usize
                || b.area_cache_bytes > 512 * MIB as usize
                || b.texture_lru_bytes < 192 * MIB as usize
                || b.texture_lru_bytes > 384 * MIB as usize
                || b.parsed_models_bytes < 48 * MIB as usize
                || b.model_irs_bytes < 96 * MIB as usize
                || b.model_fx_bytes < 24 * MIB as usize
                || !(1..=4).contains(&b.bg_workers)
            {
                return Err(format!("budget out of range for {gib}GiB/{cores}c"));
            }
            if b.tier == StreamingTier::Potato
                && (b.bg_workers != 1
                    || b.speculative_exits
                    || b.speculative_render
                    || b.max_active_cells != 1)
            {
                return Err(format!(
                    "Potato tier invariant failed for {gib}GiB/{cores}c: {b:?}"
                ));
            }
            if b.max_active_cells < 1 || b.max_active_cells > 3 {
                return Err(format!(
                    "max_active_cells out of range for {gib}GiB/{cores}c: {}",
                    b.max_active_cells
                ));
            }
            if cores <= 4
                && (b.bg_workers != 1 || b.tier != StreamingTier::Potato || b.speculative_render)
            {
                return Err(format!(
                    "<=4 core potato invariant failed for {gib}GiB/{cores}c"
                ));
            }
        }
    }
    // N2/N3: 8 GiB / 8-core machine must classify as Potato with 1 bg worker,
    // speculative preloads off, and full Potato cache floors.
    let laptop_8g = HardwareBudget::from_system(8 * GIB, 6 * GIB, 8, None, None);
    if laptop_8g.tier != StreamingTier::Potato
        || laptop_8g.bg_workers != 1
        || laptop_8g.speculative_exits
        || laptop_8g.speculative_render
        || laptop_8g.texture_lru_bytes < 192 * MIB as usize
        || laptop_8g.parsed_models_bytes < 48 * MIB as usize
        || laptop_8g.model_irs_bytes < 96 * MIB as usize
        || laptop_8g.model_fx_bytes < 24 * MIB as usize
    {
        return Err(format!("8GiB/8c Potato invariant failed: {laptop_8g:?}"));
    }
    let deck = HardwareBudget::from_system(16 * GIB, 12 * GIB, 8, None, None);
    if deck.tier != StreamingTier::Standard || deck.bg_workers != 2 || !deck.speculative_render {
        return Err("16GiB/8c Standard invariant failed".into());
    }
    let low_ram = HardwareBudget::from_system(16 * GIB, 2 * GIB, 8, None, None);
    if low_ram.tier != StreamingTier::Potato
        || low_ram.speculative_render
        || low_ram.speculative_exits
    {
        return Err("low-RAM Potato downgrade invariant failed".into());
    }
    let preset =
        HardwareBudget::from_system(32 * GIB, 24 * GIB, 16, Some(StreamingTier::Potato), None);
    let forced_off = HardwareBudget::from_system(32 * GIB, 24 * GIB, 16, None, Some(false));
    if preset.tier != StreamingTier::Potato
        || preset.bg_workers != 1
        || forced_off.speculative_exits
        || forced_off.speculative_render
    {
        return Err("preset/preload override invariant failed".into());
    }
    Ok(())
}
