//! The values of the `display.msaa` setting, which the game reads
//! (`game::temporal`) and the graphics menu shows as an anti-aliasing
//! method and an upscaling tier (`screens::graphics`). Every value is one
//! method at one tier, and each method at each tier it has is one value.

/// The anti-aliasing methods, in the graphics menu's order. FSR comes
/// after TAA because both work on every graphics card, and DLAA and DLSS
/// need an NVIDIA one.
pub const OFF: usize = 0;
pub const MSAA_2X: usize = 1;
pub const MSAA_4X: usize = 2;
pub const TAA: usize = 3;
pub const FSR: usize = 4;
pub const DLAA: usize = 5;
pub const DLSS: usize = 6;
/// How many methods there are.
pub const METHODS: usize = 7;

/// The upscaling tiers: the window's size, then Quality, Balanced,
/// Performance and Ultra Performance. TAA and FSR have every tier, and
/// DLSS every tier but the window's size.
pub const NATIVE: usize = 0;
pub const TIERS: usize = 5;
const TIER_NAMES: [&str; TIERS] = [
    "",
    "_quality",
    "_balanced",
    "_performance",
    "_ultra_performance",
];

/// Every value of `display.msaa`, in the order the game offers them.
pub const VALUES: [&str; 18] = [
    "1",
    "2",
    "4",
    "taa",
    "taa_quality",
    "taa_balanced",
    "taa_performance",
    "taa_ultra_performance",
    "dlaa",
    "dlss_quality",
    "dlss_balanced",
    "dlss_performance",
    "dlss_ultra_performance",
    "fsr_native",
    "fsr_quality",
    "fsr_balanced",
    "fsr_performance",
    "fsr_ultra_performance",
];

/// The value a setting of `value` stands for: `off` is `1`, and anything
/// unknown is `4`.
pub fn normal(value: &str) -> &'static str {
    let value = value.trim();
    if value.eq_ignore_ascii_case("off") {
        return "1";
    }
    VALUES
        .iter()
        .find(|known| **known == value)
        .copied()
        .unwrap_or("4")
}

/// Whether `method` has upscaling tiers: TAA, FSR and DLSS.
pub fn tiered(method: usize) -> bool {
    matches!(method, TAA | FSR | DLSS)
}

/// The lowest tier `method` has. DLSS has no tier at the window's size.
pub fn lowest_tier(method: usize) -> usize {
    usize::from(method == DLSS)
}

/// The method and the tier `value` is (`normal`). A method with no tiers
/// has tier 0.
pub fn split(value: &str) -> (usize, usize) {
    let tier = |rest: &str| {
        TIER_NAMES
            .iter()
            .position(|tier| *tier == rest)
            .unwrap_or(NATIVE)
    };
    match normal(value) {
        "1" => (OFF, NATIVE),
        "2" => (MSAA_2X, NATIVE),
        "4" => (MSAA_4X, NATIVE),
        "dlaa" => (DLAA, NATIVE),
        "fsr_native" => (FSR, NATIVE),
        value => match (value.strip_prefix("taa"), value.strip_prefix("fsr")) {
            (Some(rest), _) => (TAA, tier(rest)),
            (_, Some(rest)) => (FSR, tier(rest)),
            _ => (DLSS, tier(value.strip_prefix("dlss").unwrap_or("")).max(1)),
        },
    }
}

/// The value for `method` at `tier`. DLSS at the window's size is DLSS at
/// Quality.
pub fn join(method: usize, tier: usize) -> String {
    let tier = tier.min(TIERS - 1);
    match method {
        OFF => "1".into(),
        MSAA_2X => "2".into(),
        MSAA_4X => "4".into(),
        TAA => format!("taa{}", TIER_NAMES[tier]),
        FSR if tier == NATIVE => "fsr_native".into(),
        FSR => format!("fsr{}", TIER_NAMES[tier]),
        DLAA => "dlaa".into(),
        _ => format!("dlss{}", TIER_NAMES[tier.max(1)]),
    }
}

/// Every value that does not come back the same after being split into a
/// method and a tier and joined again.
pub fn round_trip_faults() -> Vec<String> {
    VALUES
        .iter()
        .filter(|value| {
            let (method, tier) = split(value);
            join(method, tier) != **value
        })
        .map(|value| value.to_string())
        .collect()
}
