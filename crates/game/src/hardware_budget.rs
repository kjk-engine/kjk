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
            },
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
                && (b.bg_workers != 1 || b.speculative_exits || b.speculative_render)
            {
                return Err(format!(
                    "Potato tier invariant failed for {gib}GiB/{cores}c: {b:?}"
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
