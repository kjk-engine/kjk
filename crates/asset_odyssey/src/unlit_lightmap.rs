//! Deterministic lightmap coordinates and atlas packing for room meshes that
//! ship without a lightmap.
//!
//! Both the baker (`kjk detail-bake`) and the runtime (`viewer`, `spawn`) call
//! this module on the same room meshes and obtain the exact same planar charts,
//! atlas dimensions, lightmap coordinates, and geometry digest. Because the
//! layout is deterministic, a bake folder ships only a small text manifest
//! (`unlit_maps.txt`) beside each room's baked `.klm` and `.dir.png` files, and
//! no extra geometry files.
//!
//! Each room entry in `unlit_maps.txt` carries a BLAKE3 digest of its eligible
//! triangles and generated lightmap coordinates. If a mod changes a room's
//! geometry, that room's digest no longer matches and the runtime leaves that
//! room on its existing fallback path without affecting the rest of the area.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt::Write as _;

use fmt_odyssey::DetFloat as _;
use fmt_odyssey::dxt;

use crate::lightmap::decode_rgba16f;
use crate::model::{IDENTITY, Matrix, MeshIr, ModelIr};
use crate::texture::{Blending, Encoding, TextureFacts, TextureIr};

/// The manifest file written beside a bake's lightmaps for synthesized unlit
/// room lightmaps.
pub const MANIFEST_FILE: &str = "unlit_maps.txt";

/// The manifest format version written and accepted by this build.
pub const MANIFEST_VERSION: u32 = 1;

/// The target world-space size of one texel on a synthesized unlit room
/// lightmap, in metres (8 texels per metre).
pub const UNLIT_TEXEL_M: f32 = 0.125;

/// Padding texels reserved around every chart on all four sides. Two texels
/// around each chart leave at least four texels between adjacent chart
/// interiors, preventing bleed across mip 0, mip 1, and seam dilation.
pub const GUTTER_PX: usize = 2;

/// The smallest interior width or height of a chart in texels.
pub const MIN_CHART_PX: usize = 2;

/// The largest interior width or height of a single chart in texels before
/// atlas downscaling.
pub const MAX_CHART_PX: usize = 512;

/// The minimum effective opacity coverage for a room mesh to count as solid
/// enough for a baked lightmap. Cutout foliage and translucent layers stay
/// below this threshold.
pub const LAYER_ALPHA: f32 = 0.9;

/// The brightest grey self-illumination a mesh may carry and still take baked
/// light instead of keeping its own glow. Brighter values mark lamps and
/// screens.
pub const DIM_GLOW: f32 = 0.5;

/// The largest difference between the RGB channels of a mesh's
/// self-illumination that still counts as neutral grey rather than a coloured
/// glow such as neon signs or kolto panels.
pub const GREY_SPREAD: f32 = 0.02;

/// The brightest self-illumination that is only a fill for a dark corner, even
/// when it has a slight tint. The violet floor grate `nar_tr03` of the Refugee
/// Landing Pad has 0.314. The dimmest lit window beside it, `nar_wnd2`, has
/// 0.35 and keeps its glow.
pub const FILL_GLOW: f32 = 0.32;

/// The largest difference between the RGB channels of a fill up to
/// `FILL_GLOW`. A stronger tint is a coloured light.
pub const FILL_SPREAD: f32 = 0.08;

/// Minimum cosine between a chart's seed triangle normal and any triangle
/// merged into that chart (about 45 degrees).
const SEED_NORMAL_DOT: f32 = 0.70;

/// Minimum cosine between two edge-adjacent triangles merged into the same
/// chart (about 37 degrees).
const NEIGHBOR_NORMAL_DOT: f32 = 0.80;

/// Minimum cosine between any triangle in a chart and the chart's final
/// area-weighted projection normal. If any triangle falls below this, the chart
/// uses its seed normal instead.
const PROJECTION_NORMAL_DOT: f32 = 0.50;

/// Quantization factor for welding shared edges across split vertices (0.1 mm).
const EDGE_QUANT_SCALE: f32 = 10_000.0;

/// Maximum difference along the chart normal before triangles are treated as
/// non-coplanar and tested for 2D projection overlap, in metres.
const COPLANAR_TOLERANCE_M: f32 = 0.05;

/// Candidate power-of-two atlas dimensions up to 1024x1024, ordered by area.
const PRIMARY_ATLAS_SIZES: [(usize, usize); 9] = [
    (64, 64),
    (128, 64),
    (128, 128),
    (256, 128),
    (256, 256),
    (512, 256),
    (512, 512),
    (1024, 512),
    (1024, 1024),
];

/// Fallback atlas dimensions used only when a room holds so many distinct
/// charts that they cannot fit in 1024x1024 even at the minimum chart size.
const FALLBACK_ATLAS_SIZES: [(usize, usize); 2] = [(2048, 1024), (2048, 2048)];

/// Number of `sqrt(2)` coarsening steps tried to fit a large room into
/// 1024x1024 before raising the atlas cap to 2048x2048.
const COARSEN_STEPS: usize = 16;

/// Largest width or height a manifest entry may declare.
const MAX_MANIFEST_SIDE: u32 = 4096;

/// Domain tag mixed into every per-room geometry digest.
const DIGEST_TAG: &str = "kjk-unlit-room-lightmap-v1";

/// What eligibility checks need to know about a mesh's diffuse texture.
#[derive(Clone, Copy, Debug, Default)]
pub struct DiffuseInfo<'a> {
    pub facts: Option<&'a TextureFacts>,
    /// Effective opacity coverage in `[0.0, 1.0]` when already computed from
    /// texture pixels (`effective_coverage_of`). When `None`, eligibility uses
    /// `TextureFacts` alone.
    pub coverage: Option<f32>,
}

impl<'a> DiffuseInfo<'a> {
    /// Builds `DiffuseInfo` from a decoded diffuse `TextureIr`.
    pub fn from_texture(texture: &'a TextureIr) -> Self {
        Self {
            facts: Some(&texture.facts),
            coverage: Some(effective_coverage_of(texture)),
        }
    }
}

/// An interior rectangle reserved for one planar chart in the packed atlas, in
/// texels. The chart's `GUTTER_PX` border lies outside this rectangle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChartRect {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

/// Summary of one packed chart inside a [`RoomLayout`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnlitChart {
    pub part_index: usize,
    pub rect: ChartRect,
    pub triangles: usize,
}

/// One room line in `unlit_maps.txt`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManifestEntry {
    pub room: String,
    pub lightmap: String,
    pub width: u32,
    pub height: u32,
    pub digest: String,
    pub parts: Vec<usize>,
}

/// Unwelded geometry and lightmap coordinates for one eligible mesh of a room.
#[derive(Clone, Debug, PartialEq)]
pub struct UnlitPartLayout {
    pub part_index: usize,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uv1: Vec<[f32; 2]>,
    pub uv2: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
}

/// The complete deterministic layout of all eligible unlit meshes in one room.
#[derive(Clone, Debug, PartialEq)]
pub struct RoomLayout {
    pub manifest: ManifestEntry,
    pub charts: Vec<UnlitChart>,
    pub parts: Vec<UnlitPartLayout>,
}

impl RoomLayout {
    /// Builds a replacement `MeshIr` for one eligible part, preserving all
    /// material properties except setting the synthesized lightmap and clearing
    /// dim self-illumination.
    pub fn build_mesh(&self, part: &UnlitPartLayout, source: &MeshIr) -> MeshIr {
        let mut mesh = source.clone();
        mesh.positions = part.positions.clone();
        mesh.normals = part.normals.clone();
        mesh.uv1 = part.uv1.clone();
        mesh.uv2 = part.uv2.clone();
        mesh.indices = part.indices.clone();
        mesh.lightmap = Some(self.manifest.lightmap.clone());
        mesh.self_illum = [0.0; 3];
        mesh
    }

    /// Applies this layout in place onto a room's mesh slice.
    pub fn apply(&self, meshes: &mut [MeshIr]) {
        for part in &self.parts {
            if let Some(slot) = meshes.get_mut(part.part_index) {
                *slot = self.build_mesh(part, slot);
            }
        }
    }
}

/// Whether a room mesh with self-illumination `glow` should take baked light
/// rather than keeping its own look. Meshes that glow brightly or in colour,
/// switched-on lamps, and meshes faded by vertex alpha keep their own look.
pub fn takes_light_glow(glow: [f32; 3], switched: bool, vertex_alpha: bool) -> bool {
    if switched || vertex_alpha || glow.iter().any(|c| !c.is_finite()) {
        return false;
    }
    let most = glow[0].fmax(glow[1]).fmax(glow[2]);
    let least = glow[0].fmin(glow[1]).fmin(glow[2]);
    let spread = most - least;
    (most <= DIM_GLOW && spread <= GREY_SPREAD) || (most <= FILL_GLOW && spread <= FILL_SPREAD)
}

/// Whether light passes through a texture with `facts` everywhere, regardless
/// of its alpha channel.
fn passes_light(facts: &TextureFacts) -> bool {
    facts.blending == Blending::Additive || facts.water_alpha.is_some_and(|a| a < 1.0)
}

/// Whether the alpha channel of a texture with `facts` represents opacity
/// coverage rather than an environment-map or bump-map mask.
fn alpha_covers(facts: &TextureFacts) -> bool {
    facts.alpha && facts.envmap.is_none() && facts.bumpmap.is_none()
}

/// Effective opacity coverage of a texture with `facts` and raw mean alpha
/// `mean_alpha` in `[0.0, 1.0]`. Additive textures, translucent water, and
/// decals return `0.0`. Textures whose alpha is an envmap or bumpmap mask, or
/// that carry no alpha channel, return `1.0`.
pub fn effective_coverage(facts: &TextureFacts, mean_alpha: f32) -> f32 {
    if passes_light(facts) || facts.decal {
        0.0
    } else if alpha_covers(facts) {
        mean_alpha
    } else {
        1.0
    }
}

/// Computes `effective_coverage` for a decoded `TextureIr` by averaging the
/// alpha channel of its largest mip up to 16 texels on a side.
pub fn effective_coverage_of(texture: &TextureIr) -> f32 {
    if passes_light(&texture.facts) || texture.facts.decal {
        return 0.0;
    }
    if !alpha_covers(&texture.facts) {
        return 1.0;
    }
    if texture.facts.all_transparent {
        return 0.0;
    }
    let size = |level: usize| {
        (
            (texture.width as usize >> level).max(1),
            (texture.height as usize >> level).max(1),
        )
    };
    let Some(level) = (0..texture.mips.len())
        .find(|&level| size(level).0.max(size(level).1) <= 16)
        .or_else(|| texture.mips.len().checked_sub(1))
    else {
        return texture.facts.alpha_mean.unwrap_or(1.0);
    };
    let (width, height) = size(level);
    let data = &texture.mips[level];
    let rgba = match texture.encoding {
        Encoding::Rgba8 => (data.len() >= width * height * 4).then(|| data.clone()),
        Encoding::Rgba16Float => decode_rgba16f(data, width, height),
        Encoding::Bc1 | Encoding::Bc1Holes => dxt::decode(data, width, height, false),
        Encoding::Bc3 | Encoding::Bc5 | Encoding::Bc7 => {
            crate::texture::level_rgba(texture.encoding, data, width, height)
        }
    };
    let Some(rgba) = rgba else {
        return texture.facts.alpha_mean.unwrap_or(1.0);
    };
    let texels = &rgba.as_chunks::<4>().0[..(width * height).min(rgba.len() / 4)];
    if texels.is_empty() {
        return texture.facts.alpha_mean.unwrap_or(1.0);
    }
    let alpha_sum: f32 = texels.iter().map(|[.., a]| f32::from(*a) / 255.0).sum();
    effective_coverage(&texture.facts, alpha_sum / texels.len() as f32)
}

/// Whether `name` is safe for a synthesized lightmap file name. It accepts
/// non-empty ASCII names up to 64 bytes made of letters, digits, `_`, and `-`.
pub fn safe_lightmap_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}

/// Chooses a deterministic lowercase lightmap name `<room_lower>_kjk_u<n>` that
/// does not collide with any name already present in `used_names`.
pub fn lightmap_name(room_lower: &str, used_names: &BTreeSet<String>) -> String {
    let mut prefix: String = room_lower
        .chars()
        .map(|c| match c {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '_' | '-' => c.to_ascii_lowercase(),
            _ => '_',
        })
        .collect();
    if prefix.is_empty() {
        prefix.push_str("room");
    }
    // Keep room for `_kjk_u` and a numeric suffix within the 64-byte cap.
    const MAX_PREFIX: usize = 48;
    prefix.truncate(MAX_PREFIX);
    for suffix in 0usize.. {
        let candidate = format!("{prefix}_kjk_u{suffix}");
        if !used_names.contains(&candidate) {
            return candidate;
        }
    }
    unreachable!("unbounded suffix range always finds an unused lightmap name")
}

/// Whether mesh `part` of room `ir` is eligible to receive a synthesized baked
/// lightmap.
///
/// Only opaque, static, textured room meshes without a lightmap qualify.
/// Referenced models, animated room objects, skinned or dangly meshes,
/// transparent or water surfaces, low-coverage cutouts, scrolling effects, and
/// intentionally glowing or switched meshes stay excluded.
pub fn eligible_mesh(
    ir: &ModelIr,
    part: &MeshIr,
    diffuse: DiffuseInfo<'_>,
    switched: bool,
) -> bool {
    if part.lightmap.is_some()
        || part.referenced
        || ir.in_room_object(part)
        || part.skin.is_some()
        || part.skinned
        || part.dangly.is_some()
        || part.texture.is_none()
        || part.positions.len() < 3
        || part.indices.len() < 3
    {
        return false;
    }
    if part.transparency_hint != 0
        || !part.alpha.is_finite()
        || part.alpha < 0.99
        || part.uv_scroll.is_some()
    {
        return false;
    }
    if let Some(facts) = diffuse.facts {
        if facts.blending == Blending::Additive
            || facts.decal
            || facts.water_alpha.is_some()
            || facts.all_transparent
            || facts.cycle.is_some()
            || facts.strip.is_some()
        {
            return false;
        }
        let coverage = diffuse.coverage.unwrap_or_else(|| {
            if !alpha_covers(facts) {
                1.0
            } else {
                facts.alpha_mean.unwrap_or(0.0)
            }
        });
        if coverage < LAYER_ALPHA {
            return false;
        }
    } else if let Some(coverage) = diffuse.coverage
        && coverage < LAYER_ALPHA
    {
        return false;
    }
    let own_glow = if diffuse.facts.is_some_and(|facts| facts.decal) {
        [1.0; 3]
    } else {
        part.self_illum
    };
    takes_light_glow(own_glow, switched, false)
}

/// Builds a deterministic lightmap layout for the specified eligible meshes of
/// one room, picking a collision-free name `<room>_kjk_u<n>`. Returns `None`
/// when none of the selected meshes contain a non-degenerate triangle or the
/// charts cannot fit within the maximum atlas size.
pub fn lay_out_room(
    room_name: &str,
    ir: &ModelIr,
    meshes: &[MeshIr],
    part_indices: &[usize],
    used_names: &BTreeSet<String>,
) -> Option<RoomLayout> {
    let room_lower = room_name.to_ascii_lowercase();
    let lm_name = lightmap_name(&room_lower, used_names);
    lay_out_room_with_name(&room_lower, ir, meshes, part_indices, &lm_name)
}

/// Builds a deterministic lightmap layout for the specified eligible meshes of
/// one room using the given `lightmap_name`.
pub fn lay_out_room_with_name(
    room_name: &str,
    ir: &ModelIr,
    meshes: &[MeshIr],
    part_indices: &[usize],
    lightmap_name: &str,
) -> Option<RoomLayout> {
    let room_lower = room_name.to_ascii_lowercase();
    let lm_lower = lightmap_name.to_ascii_lowercase();
    if room_lower.is_empty() || !safe_lightmap_name(&lm_lower) {
        return None;
    }

    let mut ordered_parts: Vec<usize> = part_indices
        .iter()
        .copied()
        .filter(|&idx| idx < meshes.len())
        .collect();
    ordered_parts.sort_unstable();
    ordered_parts.dedup();
    if ordered_parts.is_empty() {
        return None;
    }

    let mut part_data = Vec::new();
    let mut raw_charts = Vec::new();
    for part_index in ordered_parts {
        let mesh = &meshes[part_index];
        let extracted = extract_part(ir, part_index, mesh);
        if extracted.triangles.is_empty() {
            continue;
        }
        let charts = build_planar_charts(&extracted);
        if charts.is_empty() {
            continue;
        }
        let local_part = part_data.len();
        for mut chart in charts {
            chart.local_part = local_part;
            raw_charts.push(chart);
        }
        part_data.push(extracted);
    }
    if raw_charts.is_empty() {
        return None;
    }

    let packed = pack_charts(&raw_charts)?;
    let (atlas_w, atlas_h) = (packed.atlas_w, packed.atlas_h);

    let mut rects_by_chart = vec![
        ChartRect {
            x: 0,
            y: 0,
            w: 0,
            h: 0,
        };
        raw_charts.len()
    ];
    for placement in &packed.placements {
        rects_by_chart[placement.chart_idx] = placement.rect;
    }

    let mut charts_per_part: Vec<Vec<usize>> = vec![Vec::new(); part_data.len()];
    for (chart_idx, chart) in raw_charts.iter().enumerate() {
        charts_per_part[chart.local_part].push(chart_idx);
    }

    let mut out_parts = Vec::with_capacity(part_data.len());
    let mut active_indices = Vec::with_capacity(part_data.len());
    for (local_part, extracted) in part_data.iter().enumerate() {
        let mesh = &meshes[extracted.part_index];
        let has_normals = mesh.normals.len() == mesh.positions.len();
        let has_uv1 = mesh.uv1.len() == mesh.positions.len();

        let mut positions = Vec::new();
        let mut normals = Vec::new();
        let mut uv1 = Vec::new();
        let mut uv2 = Vec::new();
        let mut indices = Vec::new();

        for &chart_idx in &charts_per_part[local_part] {
            let chart = &raw_charts[chart_idx];
            let rect = rects_by_chart[chart_idx];
            let mut vertex_map: BTreeMap<u32, u32> = BTreeMap::new();

            for &tri_idx in &chart.tri_indices {
                let tri = &extracted.triangles[tri_idx];
                for corner in 0..3 {
                    let old_idx = tri.src_indices[corner];
                    let new_idx = *vertex_map.entry(old_idx).or_insert_with(|| {
                        let next = positions.len() as u32;
                        let src = old_idx as usize;
                        positions.push(mesh.positions[src]);
                        if has_normals {
                            normals.push(mesh.normals[src]);
                        }
                        if has_uv1 {
                            uv1.push(mesh.uv1[src]);
                        }
                        uv2.push(chart.project_uv2(
                            tri.world_corners[corner],
                            rect,
                            atlas_w,
                            atlas_h,
                        ));
                        next
                    });
                    indices.push(new_idx);
                }
            }
        }

        active_indices.push(extracted.part_index);
        out_parts.push(UnlitPartLayout {
            part_index: extracted.part_index,
            positions,
            normals,
            uv1,
            uv2,
            indices,
        });
    }

    let out_charts: Vec<UnlitChart> = packed
        .placements
        .iter()
        .map(|placement| {
            let chart = &raw_charts[placement.chart_idx];
            UnlitChart {
                part_index: part_data[chart.local_part].part_index,
                rect: placement.rect,
                triangles: chart.tri_indices.len(),
            }
        })
        .collect();

    let digest = room_digest(
        &room_lower,
        atlas_w as u32,
        atlas_h as u32,
        &part_data,
        &out_parts,
    );

    Some(RoomLayout {
        manifest: ManifestEntry {
            room: room_lower,
            lightmap: lm_lower,
            width: atlas_w as u32,
            height: atlas_h as u32,
            digest,
            parts: active_indices,
        },
        charts: out_charts,
        parts: out_parts,
    })
}

/// Formats `entries` into the text of `unlit_maps.txt`. Entries are sorted by
/// room name so the output is independent of iteration order.
pub fn write_manifest(entries: &[ManifestEntry]) -> String {
    let mut sorted: Vec<&ManifestEntry> = entries.iter().collect();
    sorted.sort_by(|a, b| a.room.cmp(&b.room));

    let mut out = String::new();
    let _ = writeln!(out, "# kjk unlit room lightmaps v{MANIFEST_VERSION}");
    let _ = writeln!(out, "version {MANIFEST_VERSION}");
    for entry in sorted {
        let parts: Vec<String> = entry.parts.iter().map(usize::to_string).collect();
        let _ = writeln!(
            out,
            "{} {} {} {} {} {}",
            entry.room.to_ascii_lowercase(),
            entry.lightmap.to_ascii_lowercase(),
            entry.width,
            entry.height,
            entry.digest.to_ascii_lowercase(),
            parts.join(",")
        );
    }
    out
}

/// Parses the text of `unlit_maps.txt`. Returns `None` if the version header
/// is missing or unsupported, if any non-comment line is malformed, or if two
/// lines declare the same room or lightmap name.
pub fn parse_manifest(text: &str) -> Option<Vec<ManifestEntry>> {
    let mut version_ok = false;
    let mut entries = Vec::new();
    let mut seen_rooms = BTreeSet::new();
    let mut seen_maps = BTreeSet::new();

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let words: Vec<&str> = line.split_whitespace().collect();
        if !version_ok {
            if let ["version", number] = words.as_slice()
                && number.parse::<u32>().ok() == Some(MANIFEST_VERSION)
            {
                version_ok = true;
                continue;
            }
            return None;
        }
        let [room, lightmap, width, height, digest, parts_text] = words.as_slice() else {
            return None;
        };
        let room = room.to_ascii_lowercase();
        let lightmap = lightmap.to_ascii_lowercase();
        if room.is_empty() || !safe_lightmap_name(&lightmap) {
            return None;
        }
        let width: u32 = width.parse().ok()?;
        let height: u32 = height.parse().ok()?;
        if width == 0 || height == 0 || width > MAX_MANIFEST_SIDE || height > MAX_MANIFEST_SIDE {
            return None;
        }
        let digest = digest.to_ascii_lowercase();
        if digest.len() != 32 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let mut parts = Vec::new();
        for token in parts_text.split(',') {
            let idx: usize = token.parse().ok()?;
            if parts.last().is_some_and(|&prev| idx <= prev) {
                return None;
            }
            parts.push(idx);
        }
        if parts.is_empty() {
            return None;
        }
        if !seen_rooms.insert(room.clone()) || !seen_maps.insert(lightmap.clone()) {
            return None;
        }
        entries.push(ManifestEntry {
            room,
            lightmap,
            width,
            height,
            digest,
            parts,
        });
    }

    version_ok.then_some(entries)
}

// ---------------------------------------------------------------------------
// Internal geometry, planar chart unwrapping, shelf packing, and digest.

struct ExtractedTri {
    src_indices: [u32; 3],
    world_corners: [[f32; 3]; 3],
    quantized: [[i64; 3]; 3],
    normal: [f32; 3],
    area2: f32,
    centroid: [f32; 3],
}

struct ExtractedPart {
    part_index: usize,
    triangles: Vec<ExtractedTri>,
}

struct RawChart {
    local_part: usize,
    first_tri: usize,
    tri_indices: Vec<usize>,
    tangent: [f32; 3],
    bitangent: [f32; 3],
    min_u: f32,
    min_v: f32,
    width_m: f32,
    height_m: f32,
}

impl RawChart {
    fn texel_size(&self, texel_m: f32) -> (usize, usize) {
        let w = ((self.width_m / texel_m).ceil() as usize + 1).clamp(MIN_CHART_PX, MAX_CHART_PX);
        let h = ((self.height_m / texel_m).ceil() as usize + 1).clamp(MIN_CHART_PX, MAX_CHART_PX);
        (w, h)
    }

    fn project_uv2(
        &self,
        world_pos: [f32; 3],
        rect: ChartRect,
        atlas_w: usize,
        atlas_h: usize,
    ) -> [f32; 2] {
        let lu = dot3(world_pos, self.tangent) - self.min_u;
        let lv = dot3(world_pos, self.bitangent) - self.min_v;
        let tu = if self.width_m > 1e-8 {
            (lu / self.width_m).clamp(0.0, 1.0)
        } else {
            0.5
        };
        let tv = if self.height_m > 1e-8 {
            (lv / self.height_m).clamp(0.0, 1.0)
        } else {
            0.5
        };
        let u_min = rect.x as f32 + 0.5;
        let u_max = (rect.x + rect.w) as f32 - 0.5;
        let v_min = rect.y as f32 + 0.5;
        let v_max = (rect.y + rect.h) as f32 - 0.5;
        let u_px = (u_min + tu * (rect.w - 1) as f32).clamp(u_min, u_max);
        let v_px = (v_min + tv * (rect.h - 1) as f32).clamp(v_min, v_max);
        [u_px / atlas_w as f32, v_px / atlas_h as f32]
    }
}

struct PackedChart {
    chart_idx: usize,
    rect: ChartRect,
}

struct PackedAtlas {
    atlas_w: usize,
    atlas_h: usize,
    placements: Vec<PackedChart>,
}

fn extract_part(ir: &ModelIr, part_index: usize, mesh: &MeshIr) -> ExtractedPart {
    let world = ir.nodes.get(mesh.node).map_or(IDENTITY, |node| node.world);
    let mut triangles = Vec::new();
    for &[a, b, c] in mesh.indices.as_chunks::<3>().0 {
        let (Some(&pa), Some(&pb), Some(&pc)) = (
            mesh.positions.get(a as usize),
            mesh.positions.get(b as usize),
            mesh.positions.get(c as usize),
        ) else {
            continue;
        };
        let wa = transform_point(&world, pa);
        let wb = transform_point(&world, pb);
        let wc = transform_point(&world, pc);
        if wa.iter().chain(&wb).chain(&wc).any(|v| !v.is_finite()) {
            continue;
        }
        let front = cross3(sub3(wb, wa), sub3(wc, wa));
        let area2 = len3(front);
        if !area2.is_finite() || area2 < 1e-8 {
            continue;
        }
        let normal = [front[0] / area2, front[1] / area2, front[2] / area2];
        let centroid = [
            (wa[0] + wb[0] + wc[0]) / 3.0,
            (wa[1] + wb[1] + wc[1]) / 3.0,
            (wa[2] + wb[2] + wc[2]) / 3.0,
        ];
        triangles.push(ExtractedTri {
            src_indices: [a, b, c],
            world_corners: [wa, wb, wc],
            quantized: [quantize_pos(wa), quantize_pos(wb), quantize_pos(wc)],
            normal,
            area2,
            centroid,
        });
    }
    ExtractedPart {
        part_index,
        triangles,
    }
}

/// Segments one mesh's triangles into planar connected charts using quantized
/// shared-edge adjacency and deterministic BFS flood-fill.
fn build_planar_charts(part: &ExtractedPart) -> Vec<RawChart> {
    let tris = &part.triangles;
    let n = tris.len();
    let mut edge_map: BTreeMap<([i64; 3], [i64; 3]), Vec<usize>> = BTreeMap::new();
    for (ti, tri) in tris.iter().enumerate() {
        for edge in 0..3 {
            let qa = tri.quantized[edge];
            let qb = tri.quantized[(edge + 1) % 3];
            let key = if qa <= qb { (qa, qb) } else { (qb, qa) };
            edge_map.entry(key).or_default().push(ti);
        }
    }

    let mut adjacency: Vec<Vec<usize>> = vec![Vec::new(); n];
    for owners in edge_map.values() {
        if owners.len() < 2 {
            continue;
        }
        for (i, &t0) in owners.iter().enumerate() {
            for &t1 in &owners[i + 1..] {
                if t0 != t1 && dot3(tris[t0].normal, tris[t1].normal) >= NEIGHBOR_NORMAL_DOT {
                    adjacency[t0].push(t1);
                    adjacency[t1].push(t0);
                }
            }
        }
    }
    for neighbors in &mut adjacency {
        neighbors.sort_unstable();
        neighbors.dedup();
    }

    let mut visited = vec![false; n];
    let mut charts = Vec::new();
    let mut queue = VecDeque::new();

    for seed in 0..n {
        if visited[seed] {
            continue;
        }
        visited[seed] = true;
        let seed_normal = tris[seed].normal;
        let (seed_t, seed_b) = chart_basis(seed_normal);
        let seed_proj = project_tri_2d(&tris[seed], seed_t, seed_b);
        let seed_h = dot3(tris[seed].centroid, seed_normal);

        let mut chart_tris = vec![seed];
        let mut projected = vec![seed_proj];
        let mut min_h = seed_h;
        let mut max_h = seed_h;
        queue.push_back(seed);

        while let Some(current) = queue.pop_front() {
            let cur_normal = tris[current].normal;
            for &neighbor in &adjacency[current] {
                if visited[neighbor] {
                    continue;
                }
                let cand = &tris[neighbor];
                if dot3(seed_normal, cand.normal) < SEED_NORMAL_DOT
                    || dot3(cur_normal, cand.normal) < NEIGHBOR_NORMAL_DOT
                {
                    continue;
                }
                let cand_proj = project_tri_2d(cand, seed_t, seed_b);
                if signed_area_2d(cand_proj) <= 1e-10 {
                    continue;
                }
                let cand_h = dot3(cand.centroid, seed_normal);
                let non_coplanar = (max_h.fmax(cand_h) - min_h.fmin(cand_h)) > COPLANAR_TOLERANCE_M;
                if (non_coplanar || projected.len() <= 256)
                    && projected
                        .iter()
                        .any(|&existing| tris_overlap_2d(existing, cand_proj))
                {
                    continue;
                }
                visited[neighbor] = true;
                min_h = min_h.fmin(cand_h);
                max_h = max_h.fmax(cand_h);
                chart_tris.push(neighbor);
                projected.push(cand_proj);
                queue.push_back(neighbor);
            }
        }

        chart_tris.sort_unstable();
        let (tangent, bitangent) = choose_chart_basis(tris, &chart_tris, seed_normal);
        let (mut min_u, mut max_u) = (f32::INFINITY, f32::NEG_INFINITY);
        let (mut min_v, mut max_v) = (f32::INFINITY, f32::NEG_INFINITY);
        for &ti in &chart_tris {
            for corner in tris[ti].world_corners {
                let u = dot3(corner, tangent);
                let v = dot3(corner, bitangent);
                min_u = min_u.fmin(u);
                max_u = max_u.fmax(u);
                min_v = min_v.fmin(v);
                max_v = max_v.fmax(v);
            }
        }
        charts.push(RawChart {
            local_part: 0,
            first_tri: chart_tris[0],
            tri_indices: chart_tris,
            tangent,
            bitangent,
            min_u,
            min_v,
            width_m: (max_u - min_u).fmax(0.0),
            height_m: (max_v - min_v).fmax(0.0),
        });
    }

    charts
}

/// Chooses the chart's projection basis from its area-weighted normal, falling
/// back to `seed_normal` if the average normal would flatten or flip any
/// triangle or introduce 2D self-overlap.
fn choose_chart_basis(
    tris: &[ExtractedTri],
    chart_tris: &[usize],
    seed_normal: [f32; 3],
) -> ([f32; 3], [f32; 3]) {
    let mut sum = [0.0f32; 3];
    for &ti in chart_tris {
        let tri = &tris[ti];
        sum[0] += tri.normal[0] * tri.area2;
        sum[1] += tri.normal[1] * tri.area2;
        sum[2] += tri.normal[2] * tri.area2;
    }
    let avg_len = len3(sum);
    if avg_len > 1e-8 {
        let avg = [sum[0] / avg_len, sum[1] / avg_len, sum[2] / avg_len];
        let normals_ok = chart_tris
            .iter()
            .all(|&ti| dot3(tris[ti].normal, avg) >= PROJECTION_NORMAL_DOT);
        if normals_ok {
            let (t, b) = chart_basis(avg);
            let mut projs = Vec::with_capacity(chart_tris.len());
            let mut valid = true;
            let mut min_h = f32::INFINITY;
            let mut max_h = f32::NEG_INFINITY;
            for &ti in chart_tris {
                let h = dot3(tris[ti].centroid, avg);
                min_h = min_h.fmin(h);
                max_h = max_h.fmax(h);
                let p = project_tri_2d(&tris[ti], t, b);
                if signed_area_2d(p) <= 1e-10 {
                    valid = false;
                    break;
                }
                projs.push(p);
            }
            if valid && (max_h - min_h) > COPLANAR_TOLERANCE_M {
                'overlap: for (i, &p0) in projs.iter().enumerate() {
                    for &p1 in &projs[i + 1..] {
                        if tris_overlap_2d(p0, p1) {
                            valid = false;
                            break 'overlap;
                        }
                    }
                }
            }
            if valid {
                return (t, b);
            }
        }
    }
    chart_basis(seed_normal)
}

/// Packs `charts` with `GUTTER_PX` border padding into the smallest power-of-two
/// atlas up to 1024x1024, coarsening `texel_m` by `sqrt(2)` steps when needed
/// and falling back to 2048x2048 only for rooms with very high chart counts.
fn pack_charts(charts: &[RawChart]) -> Option<PackedAtlas> {
    let mut texel_m = UNLIT_TEXEL_M;
    for step in 0..=COARSEN_STEPS {
        if let Some(packed) = try_pack_at_density(charts, texel_m, &PRIMARY_ATLAS_SIZES) {
            return Some(packed);
        }
        if step < COARSEN_STEPS {
            texel_m *= std::f32::consts::SQRT_2;
        }
    }
    try_pack_at_density(charts, texel_m, &FALLBACK_ATLAS_SIZES)
}

fn try_pack_at_density(
    charts: &[RawChart],
    texel_m: f32,
    candidates: &[(usize, usize)],
) -> Option<PackedAtlas> {
    let pad = 2 * GUTTER_PX;
    let mut items: Vec<(usize, usize, usize, usize, usize)> = charts
        .iter()
        .enumerate()
        .map(|(idx, chart)| {
            let (w, h) = chart.texel_size(texel_m);
            (idx, w, h, chart.local_part, chart.first_tri)
        })
        .collect();
    items.sort_by(|a, b| {
        b.2.cmp(&a.2)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| a.3.cmp(&b.3))
            .then_with(|| a.4.cmp(&b.4))
    });

    let total_slot_area: usize = items
        .iter()
        .map(|&(_, w, h, _, _)| (w + pad).saturating_mul(h + pad))
        .fold(0usize, usize::saturating_add);
    let max_slot_w = items.iter().map(|&(_, w, _, _, _)| w + pad).max()?;
    let max_slot_h = items.iter().map(|&(_, _, h, _, _)| h + pad).max()?;

    for &(atlas_w, atlas_h) in candidates {
        if max_slot_w > atlas_w || max_slot_h > atlas_h || total_slot_area > atlas_w * atlas_h {
            continue;
        }
        if let Some(placements) = shelf_pack(&items, atlas_w, atlas_h) {
            return Some(PackedAtlas {
                atlas_w,
                atlas_h,
                placements,
            });
        }
    }
    None
}

struct Shelf {
    y: usize,
    height: usize,
    cursor_x: usize,
}

/// Deterministic best-height-fit shelf packer. Every placed chart keeps a
/// `GUTTER_PX` margin inside its reserved slot on all four sides.
fn shelf_pack(
    items: &[(usize, usize, usize, usize, usize)],
    atlas_w: usize,
    atlas_h: usize,
) -> Option<Vec<PackedChart>> {
    let pad = 2 * GUTTER_PX;
    let mut shelves: Vec<Shelf> = Vec::new();
    let mut next_y = 0usize;
    let mut placements = Vec::with_capacity(items.len());

    for &(chart_idx, w, h, _, _) in items {
        let slot_w = w + pad;
        let slot_h = h + pad;
        if slot_w > atlas_w || slot_h > atlas_h {
            return None;
        }
        let best_shelf = shelves
            .iter()
            .enumerate()
            .filter(|(_, shelf)| shelf.height >= slot_h && shelf.cursor_x + slot_w <= atlas_w)
            .min_by_key(|(idx, shelf)| (shelf.height, *idx))
            .map(|(idx, _)| idx);

        let (slot_x, slot_y) = match best_shelf {
            Some(idx) => {
                let shelf = &mut shelves[idx];
                let x = shelf.cursor_x;
                shelf.cursor_x += slot_w;
                (x, shelf.y)
            }
            None => {
                if next_y + slot_h > atlas_h {
                    return None;
                }
                let y = next_y;
                next_y += slot_h;
                shelves.push(Shelf {
                    y,
                    height: slot_h,
                    cursor_x: slot_w,
                });
                (0, y)
            }
        };

        placements.push(PackedChart {
            chart_idx,
            rect: ChartRect {
                x: slot_x + GUTTER_PX,
                y: slot_y + GUTTER_PX,
                w,
                h,
            },
        });
    }

    Some(placements)
}

/// Computes a deterministic 128-bit hexadecimal BLAKE3 digest over the room's
/// eligible triangle world positions, part indices, atlas dimensions, and
/// generated lightmap coordinates.
fn room_digest(
    room_lower: &str,
    width: u32,
    height: u32,
    extracted: &[ExtractedPart],
    parts: &[UnlitPartLayout],
) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(&(DIGEST_TAG.len() as u64).to_le_bytes());
    hasher.update(DIGEST_TAG.as_bytes());
    hasher.update(&(room_lower.len() as u64).to_le_bytes());
    hasher.update(room_lower.as_bytes());
    hasher.update(&width.to_le_bytes());
    hasher.update(&height.to_le_bytes());
    hasher.update(&(extracted.len() as u64).to_le_bytes());
    for (src, built) in extracted.iter().zip(parts) {
        hasher.update(&(src.part_index as u64).to_le_bytes());
        hasher.update(&(src.triangles.len() as u64).to_le_bytes());
        for tri in &src.triangles {
            for corner in tri.world_corners {
                for coord in corner {
                    hasher.update(&canonical_bits(coord).to_le_bytes());
                }
            }
        }
        hasher.update(&(built.indices.len() as u64).to_le_bytes());
        for &idx in &built.indices {
            let uv = built.uv2[idx as usize];
            hasher.update(&canonical_bits(uv[0]).to_le_bytes());
            hasher.update(&canonical_bits(uv[1]).to_le_bytes());
        }
    }
    hasher.finalize().to_hex()[..32].to_string()
}

fn canonical_bits(value: f32) -> u32 {
    if value == 0.0 { 0 } else { value.to_bits() }
}

fn transform_point(m: &Matrix, p: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|row| m[row][0] * p[0] + m[row][1] * p[1] + m[row][2] * p[2] + m[row][3])
}

fn quantize_pos(p: [f32; 3]) -> [i64; 3] {
    p.map(|v| (v * EDGE_QUANT_SCALE).clamp(-1e12, 1e12).round() as i64)
}

fn sub3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn len3(v: [f32; 3]) -> f32 {
    dot3(v, v).sqrt()
}

fn normalize3(v: [f32; 3]) -> [f32; 3] {
    let len = len3(v);
    if len > 1e-12 {
        [v[0] / len, v[1] / len, v[2] / len]
    } else {
        [0.0, 0.0, 1.0]
    }
}

/// Deterministic right-handed orthonormal basis `(T, B)` orthogonal to `normal`,
/// satisfying `T x B = normal`. Ties between equal axis magnitudes break X < Y < Z.
fn chart_basis(normal: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let n = normalize3(normal);
    let ax = n[0].abs();
    let ay = n[1].abs();
    let az = n[2].abs();
    let up = if ax <= ay && ax <= az {
        [1.0, 0.0, 0.0]
    } else if ay <= az {
        [0.0, 1.0, 0.0]
    } else {
        [0.0, 0.0, 1.0]
    };
    let d = dot3(up, n);
    let t = normalize3([up[0] - d * n[0], up[1] - d * n[1], up[2] - d * n[2]]);
    let b = normalize3(cross3(n, t));
    (t, b)
}

fn project_tri_2d(tri: &ExtractedTri, t: [f32; 3], b: [f32; 3]) -> [[f32; 2]; 3] {
    tri.world_corners
        .map(|corner| [dot3(corner, t), dot3(corner, b)])
}

fn signed_area_2d(tri: [[f32; 2]; 3]) -> f32 {
    (tri[1][0] - tri[0][0]) * (tri[2][1] - tri[0][1])
        - (tri[2][0] - tri[0][0]) * (tri[1][1] - tri[0][1])
}

/// Whether two counter-clockwise 2D triangles strictly overlap in their
/// interiors. Touching along a shared edge or vertex returns `false`.
fn tris_overlap_2d(a: [[f32; 2]; 3], b: [[f32; 2]; 3]) -> bool {
    let bounds = |tri: [[f32; 2]; 3]| {
        (
            tri[0][0].fmin(tri[1][0]).fmin(tri[2][0]),
            tri[0][0].fmax(tri[1][0]).fmax(tri[2][0]),
            tri[0][1].fmin(tri[1][1]).fmin(tri[2][1]),
            tri[0][1].fmax(tri[1][1]).fmax(tri[2][1]),
        )
    };
    let (a_min_x, a_max_x, a_min_y, a_max_y) = bounds(a);
    let (b_min_x, b_max_x, b_min_y, b_max_y) = bounds(b);
    const AABB_EPS: f32 = 1e-5;
    if a_max_x <= b_min_x + AABB_EPS
        || b_max_x <= a_min_x + AABB_EPS
        || a_max_y <= b_min_y + AABB_EPS
        || b_max_y <= a_min_y + AABB_EPS
    {
        return false;
    }

    let separated_by = |poly: [[f32; 2]; 3], other: [[f32; 2]; 3]| -> bool {
        for edge in 0..3 {
            let p = poly[edge];
            let q = poly[(edge + 1) % 3];
            let dx = q[0] - p[0];
            let dy = q[1] - p[1];
            let edge_len = (dx * dx + dy * dy).sqrt();
            let eps = 1e-5 * edge_len + 1e-9;
            if other
                .iter()
                .all(|pt| dx * (pt[1] - p[1]) - dy * (pt[0] - p[0]) <= eps)
            {
                return true;
            }
        }
        false
    };

    !separated_by(a, b) && !separated_by(b, a)
}
