//! Hanging plants on walls and tree trunks: the rules file
//! (`flora/<area>.hanging.toml`), the surface measures and field cache
//! (`flora/<area>.hanging.field.bin`), and the placed bake
//! (`flora/<area>.hanging.bin`).
//!
//! Hanging plants are the top layer of the flora family. The system runs only
//! when a mod folder supplies `flora/<area>.hanging.toml` and its bake; an
//! area without them draws unchanged.

use std::path::{Path, PathBuf};

use bevy::math::Vec3;
use serde::Deserialize;

use crate::flora_rules::{Expr, Names};
use crate::wall_bake::Key;

/// The version of the field cache's format. Raise it with any change to the
/// measures' definitions or the sample layout so older caches rebuild.
pub const FIELD_FORMAT: &str = "kjk hanging field 3";
/// The version of the hanging bake's format. Raise it with any change to the
/// placed record layout so older bakes turn stale.
pub const BAKE_FORMAT: &str = "kjk hanging bake 3";

const FIELD_MAGIC: &[u8; 8] = b"KJKHFLD1";
const BAKE_MAGIC: &[u8; 8] = b"KJKHANG1";

/// The 15 surface measures every hanging rule expression can read, in the
/// order `FieldSample::measures` stores them.
pub const MEASURES: [&str; 15] = [
    "up", "floor", "drop", "lip", "top", "roof", "crease", "ledge", "sky", "shade", "water",
    "walk", "trunk", "height", "girth",
];

pub const M_UP: usize = 0;
pub const M_FLOOR: usize = 1;
pub const M_DROP: usize = 2;
pub const M_LIP: usize = 3;
pub const M_TOP: usize = 4;
pub const M_ROOF: usize = 5;
pub const M_CREASE: usize = 6;
pub const M_LEDGE: usize = 7;
pub const M_SKY: usize = 8;
pub const M_SHADE: usize = 9;
pub const M_WATER: usize = 10;
pub const M_WALK: usize = 11;
pub const M_TRUNK: usize = 12;
pub const M_HEIGHT: usize = 13;
pub const M_GIRTH: usize = 14;

/// Index of a measure name in `MEASURES`, case-insensitively.
pub fn measure_index(name: &str) -> Option<usize> {
    MEASURES
        .iter()
        .position(|m| m.eq_ignore_ascii_case(name.trim()))
}

/// Live debug view of the hanging plants' surface measure field or placed holds.
/// Always `Off` during normal play; kjk Studio's `hanging view <measure|holds|off>`
/// switches views in place without reloading the area.
#[derive(bevy::prelude::Resource, Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum HangingView {
    #[default]
    Off,
    /// Show one surface measure (`MEASURES` index) over host walls and trunks.
    Measure(usize),
    /// Show a 3D colour-coded marker pin at every placed hold (`Step 2`).
    Holds,
}

impl HangingView {
    pub fn parse(text: &str) -> Option<HangingView> {
        let t = text.trim();
        if t.eq_ignore_ascii_case("off") || t.eq_ignore_ascii_case("plants") {
            Some(HangingView::Off)
        } else if t.eq_ignore_ascii_case("holds") {
            Some(HangingView::Holds)
        } else {
            measure_index(t).map(HangingView::Measure)
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            HangingView::Off => "off",
            HangingView::Measure(i) => MEASURES.get(i).copied().unwrap_or("off"),
            HangingView::Holds => "holds",
        }
    }
}

/// The hanging rules file for `area` inside mod folder `root`, if present.
pub fn file_of(root: &Path, area: &str) -> Option<PathBuf> {
    let path = root
        .join("flora")
        .join(format!("{}.hanging.toml", area.to_ascii_lowercase()));
    path.is_file().then_some(path)
}

/// Path of the field cache for `area` inside mod folder `root`.
pub fn field_file_in(root: &Path, area: &str) -> PathBuf {
    root.join("flora")
        .join(format!("{}.hanging.field.bin", area.to_ascii_lowercase()))
}

/// Path of the hanging bake for `area` inside mod folder `root`.
pub fn bake_file_in(root: &Path, area: &str) -> PathBuf {
    root.join("flora")
        .join(format!("{}.hanging.bin", area.to_ascii_lowercase()))
}

/// Where a host's geometry comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HostSource {
    /// The reshaped rock wall triangles from `surface/shapes/<area>.bin` (or
    /// Studio's in-memory `WallShapes`).
    WallBake,
    /// Room meshes as drawn (including mod replacements), matched by node and
    /// texture patterns.
    Mesh,
}

/// One host surface group named in `flora/<area>.hanging.toml`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostSpec {
    pub name: String,
    pub from: HostSource,
    pub textures: Vec<String>,
    pub except_textures: Vec<String>,
    pub meshes: Vec<String>,
    pub except_meshes: Vec<String>,
    /// True for tree trunks and limbs (`trunk` measure = 1).
    pub is_trunk: bool,
}

impl HostSpec {
    /// Whether a room mesh with texture `texture` and node name `node` matches
    /// this `Mesh` host's patterns.
    pub fn matches_mesh(&self, texture: Option<&str>, node: &str) -> bool {
        let tex = texture.unwrap_or("");
        if !self.textures.is_empty() && !self.textures.iter().any(|p| glob_match(p, tex)) {
            return false;
        }
        if self.except_textures.iter().any(|p| glob_match(p, tex)) {
            return false;
        }
        if !self.meshes.is_empty() && !self.meshes.iter().any(|p| glob_match(p, node)) {
            return false;
        }
        if self.except_meshes.iter().any(|p| glob_match(p, node)) {
            return false;
        }
        true
    }
}

/// How a hanging kind is built and drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum KindShape {
    /// Code-grown strand of joints (vines, curtains, hanging roots, trunk lianas).
    Strand,
    /// Oriented 3D flora mesh (ferns in cracks, clinging ivy, moss cushions, fungi).
    #[default]
    Mesh,
    /// Oriented card (moss beards, rim spill).
    Card,
}

/// One kind of hanging or wall-clinging plant (`[[kinds]]`).
#[derive(Clone, Debug)]
pub struct HangingKind {
    pub name: String,
    pub shape: KindShape,
    /// Marker and map colour (linear RGB).
    pub map: [f32; 3],
    /// Base stem or plant colour (sRGB `0..1`, used for bare strands before
    /// bark/leaf textures are attached).
    pub color: [f32; 3],
    /// Outward offset along the host normal in metres (negative sinks the root
    /// into the rock).
    pub standoff_m: f32,
    /// Stem radius (for strands) or foot radius (for cushions and fungi), in metres.
    pub radius_m: f32,
    /// Min and max strand length in metres (for `Strand`).
    pub length_m: [f32; 2],
    /// Min and max instance scale (for `Mesh` and `Card`).
    pub scale: [f32; 2],
    /// How the plant's up axis blends from the host normal (`0.0`) toward
    /// world `+Z` (`1.0`) or world `-Z` hanging straight down (`-1.0`).
    pub lean: f32,
    pub mesh: Option<String>,
    pub picture: Option<String>,
    pub normal_map: Option<String>,
    pub roughness_map: Option<String>,
    /// Optional tileable bark texture for a strand stem (`V` along length).
    pub stem_picture: Option<String>,
    pub stem_normal_map: Option<String>,
    pub stem_roughness_map: Option<String>,
    /// Spacing (metres) between leaf clusters along a strand (`0.0` = bare).
    pub leaf_spacing_m: f32,
    /// Min and max scale multiplier for leaf clusters attached to a strand.
    pub leaf_scale: [f32; 2],
    /// Fraction along the strand (`0..1`) where leaf clusters start.
    pub leaf_start: f32,
    /// Relative keep density at the dangling tip (`0..1`, `1.0` = uniform).
    pub leaf_tip_density: f32,
    /// Share (`0..1`) of strands left bare as thin tendrils for variety.
    pub leaf_bare_share: f32,
    /// Optional sRGB colour tint multiplied onto leaf textures.
    pub leaf_tint: [f32; 3],
    /// Backlit translucency strength (`0..1.5`, matching flora `Shading::back`).
    pub leaf_back: f32,
    /// Wet leaf specular/grazing sheen strength (`0..1.5`, matching flora `Shading::sheen`).
    pub leaf_sheen: f32,
    /// For a climber on a trunk: how far its path leans from straight up toward
    /// the trunk's horizontal tangent, in degrees. `0` climbs straight up; a
    /// positive value winds anticlockwise seen from above, a negative one clockwise.
    pub spiral_deg: f32,
    /// For a climber on rock: how strongly its main stem turns toward the
    /// recessed side of the rock (cracks, joints, the seam under a ledge),
    /// `0..1`. `0` lets it wander; `1` follows every groove it finds.
    pub crack_seek: f32,
    /// For a climber on rock: its main stem's girth against the kind's
    /// `radius_m`. Side shoots keep about half of `radius_m`, so a value of 2
    /// gives a woody runner with slender shoots.
    pub main_girth: f32,
}

/// One placement rule layer (`[[layers]]`).
#[derive(Clone, Debug)]
pub struct HangingLayer {
    pub name: String,
    pub kind: usize,
    /// Optional host index filter (`None` matches any host).
    pub host: Option<usize>,
    /// 3D rule expression returning placement probability weight in `0..1`.
    pub when: Expr,
    /// Target holds per square metre where `when == 1.0`.
    pub density: f32,
    /// Minimum 3D distance between placed holds of this layer, in metres.
    pub spacing_m: f32,
    /// Minimum wall-bake `contact` (default `0.45` keeps rock plants above the
    /// foot's soil bank).
    pub min_contact: f32,
    /// Minimum height above walkable ground when within `0.25 m` horizontally
    /// of the walkmesh, in metres.
    pub clearance_m: f32,
    pub seed: u32,
}

/// Case-insensitive glob match supporting `*` wildcards.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<u8> = pattern.bytes().map(|b| b.to_ascii_lowercase()).collect();
    let t: Vec<u8> = text.bytes().map(|b| b.to_ascii_lowercase()).collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star_p, mut star_t) = (None, 0usize);
    while ti < t.len() {
        if pi < p.len() && p[pi] == t[ti] {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == b'*' {
            star_p = Some(pi);
            star_t = ti;
            pi += 1;
        } else if let Some(sp) = star_p {
            pi = sp + 1;
            star_t += 1;
            ti = star_t;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == b'*' {
        pi += 1;
    }
    pi == p.len()
}

/// A parsed `flora/<area>.hanging.toml`.
#[derive(Clone, Debug)]
pub struct HangingRules {
    pub file: PathBuf,
    pub sample_density: f32,
    pub hosts: Vec<HostSpec>,
    pub vars: Vec<(String, Expr)>,
    pub kinds: Vec<HangingKind>,
    pub layers: Vec<HangingLayer>,
    /// Areas kept clear: no hold is placed in them and no strand grows into them.
    pub clears: Vec<ClearZone>,
    pub names: Names,
    /// Raw TOML text (of the resolved target file when `same_as` is used),
    /// hashed into the bake key.
    pub text: String,
}

/// A sphere that a person keeps clear of hanging plants (`[[clear]]`).
#[derive(Clone, Copy, Debug)]
pub struct ClearZone {
    pub at: Vec3,
    pub radius_m: f32,
}

impl ClearZone {
    pub fn holds(&self, p: Vec3) -> bool {
        p.distance_squared(self.at) < self.radius_m * self.radius_m
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClearToml {
    /// A name for the person who reads the file; kjk does not use it.
    #[allow(dead_code)]
    name: Option<String>,
    at: [f32; 3],
    radius_m: f32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HangingFileToml {
    same_as: Option<String>,
    sample_density: Option<f32>,
    #[serde(default)]
    hosts: Vec<HostToml>,
    #[serde(default)]
    vars: Vec<String>,
    #[serde(default)]
    kinds: Vec<KindToml>,
    #[serde(default)]
    layers: Vec<LayerToml>,
    #[serde(default)]
    clear: Vec<ClearToml>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HostToml {
    name: String,
    from: HostSource,
    #[serde(default)]
    textures: Vec<String>,
    #[serde(default)]
    except_textures: Vec<String>,
    #[serde(default)]
    meshes: Vec<String>,
    #[serde(default)]
    except_meshes: Vec<String>,
    trunk: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KindToml {
    name: String,
    #[serde(default)]
    shape: KindShape,
    map: Option<[f32; 3]>,
    color: Option<[f32; 3]>,
    standoff_m: Option<f32>,
    sink_m: Option<f32>,
    radius_m: Option<f32>,
    length_m: Option<[f32; 2]>,
    scale: Option<[f32; 2]>,
    lean: Option<f32>,
    mesh: Option<String>,
    picture: Option<String>,
    normal_map: Option<String>,
    roughness_map: Option<String>,
    stem_picture: Option<String>,
    stem_normal_map: Option<String>,
    stem_roughness_map: Option<String>,
    leaf_spacing_m: Option<f32>,
    leaf_scale: Option<[f32; 2]>,
    leaf_start: Option<f32>,
    leaf_tip_density: Option<f32>,
    leaf_bare_share: Option<f32>,
    leaf_tint: Option<[f32; 3]>,
    leaf_back: Option<f32>,
    leaf_sheen: Option<f32>,
    spiral_deg: Option<f32>,
    crack_seek: Option<f32>,
    main_girth: Option<f32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LayerToml {
    name: String,
    kind: String,
    host: Option<String>,
    when: String,
    density: Option<f32>,
    spacing_m: Option<f32>,
    min_contact: Option<f32>,
    clearance_m: Option<f32>,
    seed: Option<u32>,
}

impl HangingRules {
    /// Reads and parses `file` (following up to four `same_as` links inside `root`).
    pub fn read(root: &Path, file: &Path) -> Result<HangingRules, String> {
        let mut current = file.to_path_buf();
        let mut hops = 0;
        let (parsed, text) = loop {
            let text = std::fs::read_to_string(&current)
                .map_err(|e| format!("{}: {e}", current.display()))?;
            let parsed: HangingFileToml = toml::from_str(&text)
                .map_err(|e| format!("{}: {e}", current.display()))?;
            if let Some(other) = &parsed.same_as {
                hops += 1;
                if hops > 4 {
                    return Err(format!("{}: `same_as` chain is too deep", file.display()));
                }
                current = file_of(root, other).ok_or_else(|| {
                    format!(
                        "{}: `same_as = \"{other}\"` has no flora/{}.hanging.toml",
                        current.display(),
                        other.to_ascii_lowercase()
                    )
                })?;
                continue;
            }
            break (parsed, text);
        };
        if parsed.hosts.is_empty() {
            return Err(format!(
                "{}: at least one [[hosts]] table is required",
                current.display()
            ));
        }
        let sample_density = parsed.sample_density.unwrap_or(10.0).clamp(1.0, 64.0);
        let hosts: Vec<HostSpec> = parsed
            .hosts
            .into_iter()
            .map(|h| {
                let is_trunk = h.trunk.unwrap_or_else(|| {
                    h.from == HostSource::Mesh
                        && (h.name.to_ascii_lowercase().contains("trunk")
                            || h.meshes
                                .iter()
                                .any(|m| m.to_ascii_lowercase().contains("tree")))
                });
                HostSpec {
                    name: h.name,
                    from: h.from,
                    textures: h.textures,
                    except_textures: h.except_textures,
                    meshes: h.meshes,
                    except_meshes: h.except_meshes,
                    is_trunk,
                }
            })
            .collect();
        let mut names = Names::from_measures(&MEASURES);
        let mut vars = Vec::with_capacity(parsed.vars.len());
        for line in &parsed.vars {
            let (name, body) = line
                .split_once('=')
                .ok_or_else(|| format!("var `{line}`: expected `name = expression`"))?;
            let name = name.trim();
            if name.is_empty() {
                return Err(format!("var `{line}`: missing name before `=`"));
            }
            let expr = Expr::parse(body.trim(), &names)
                .map_err(|e| format!("var `{name}`: {e}"))?;
            names.define(name);
            vars.push((name.to_string(), expr));
        }

        let kinds: Vec<HangingKind> = parsed
            .kinds
            .into_iter()
            .map(|k| {
                let radius_m = k.radius_m.unwrap_or(0.012).clamp(0.002, 1.0);
                let standoff_m = match (k.standoff_m, k.sink_m) {
                    (Some(s), _) => s,
                    (None, Some(sink)) => -sink.abs(),
                    (None, None) => match k.shape {
                        KindShape::Strand => radius_m + 0.01,
                        KindShape::Mesh | KindShape::Card => 0.01,
                    },
                };
                let length_m = k.length_m.unwrap_or([1.5, 4.5]);
                let length_m = [length_m[0].max(0.1), length_m[1].max(length_m[0].max(0.1))];
                let scale = k.scale.unwrap_or([0.85, 1.15]);
                let scale = [scale[0].max(0.05), scale[1].max(scale[0].max(0.05))];
                let lean = k
                    .lean
                    .unwrap_or(match k.shape {
                        KindShape::Strand => -1.0,
                        KindShape::Mesh | KindShape::Card => 0.0,
                    })
                    .clamp(-1.0, 1.0);
                let default_color = if k.name.to_ascii_lowercase().contains("root") {
                    [0.26, 0.20, 0.13]
                } else {
                    [0.19, 0.27, 0.13]
                };
                HangingKind {
                    name: k.name,
                    shape: k.shape,
                    map: k.map.unwrap_or([0.2, 0.85, 0.3]),
                    color: k.color.unwrap_or(default_color),
                    standoff_m,
                    radius_m,
                    length_m,
                    scale,
                    lean,
                    mesh: k.mesh,
                    picture: k.picture,
                    normal_map: k.normal_map,
                    roughness_map: k.roughness_map,
                    stem_picture: k.stem_picture,
                    stem_normal_map: k.stem_normal_map,
                    stem_roughness_map: k.stem_roughness_map,
                    leaf_spacing_m: k.leaf_spacing_m.unwrap_or(0.0).max(0.0),
                    leaf_scale: {
                        let ls = k.leaf_scale.unwrap_or([0.85, 1.30]);
                        let lo = ls[0].max(0.1);
                        [lo, ls[1].max(lo)]
                    },
                    leaf_start: k.leaf_start.unwrap_or(0.03).clamp(0.0, 0.9),
                    leaf_tip_density: k.leaf_tip_density.unwrap_or(0.45).clamp(0.0, 1.0),
                    leaf_bare_share: k.leaf_bare_share.unwrap_or(0.14).clamp(0.0, 1.0),
                    leaf_tint: k.leaf_tint.unwrap_or([1.0, 1.0, 1.0]),
                    leaf_back: k.leaf_back.unwrap_or(0.55).clamp(0.0, 2.0),
                    leaf_sheen: k.leaf_sheen.unwrap_or(0.60).clamp(0.0, 2.0),
                    spiral_deg: k.spiral_deg.unwrap_or(0.0).clamp(-85.0, 85.0),
                    crack_seek: k.crack_seek.unwrap_or(0.0).clamp(0.0, 1.0),
                    main_girth: k.main_girth.unwrap_or(1.0).clamp(0.5, 4.0),
                }
            })
            .collect();

        let mut layers = Vec::with_capacity(parsed.layers.len());
        for (idx, l) in parsed.layers.into_iter().enumerate() {
            let kind = kinds
                .iter()
                .position(|k| k.name == l.kind)
                .ok_or_else(|| format!("layer `{}`: unknown kind `{}`", l.name, l.kind))?;
            let host = match &l.host {
                Some(hname) => Some(
                    hosts
                        .iter()
                        .position(|h| h.name == *hname)
                        .ok_or_else(|| format!("layer `{}`: unknown host `{hname}`", l.name))?,
                ),
                None => None,
            };
            let when = Expr::parse(l.when.trim(), &names)
                .map_err(|e| format!("layer `{}` `when`: {e}", l.name))?;
            let default_clearance = match kinds[kind].shape {
                KindShape::Strand => 2.3,
                KindShape::Mesh | KindShape::Card => 0.0,
            };
            layers.push(HangingLayer {
                name: l.name,
                kind,
                host,
                when,
                density: l.density.unwrap_or(1.0).clamp(0.0, 50.0),
                spacing_m: l.spacing_m.unwrap_or(0.35).clamp(0.05, 20.0),
                min_contact: l.min_contact.unwrap_or(0.45).clamp(0.0, 1.0),
                clearance_m: l.clearance_m.unwrap_or(default_clearance).clamp(0.0, 10.0),
                seed: l.seed.unwrap_or(idx as u32 + 1),
            });
        }

        let clears = parsed
            .clear
            .iter()
            .map(|c| ClearZone {
                at: Vec3::from_array(c.at),
                radius_m: c.radius_m.clamp(0.05, 50.0),
            })
            .collect();
        Ok(HangingRules {
            file: current,
            sample_density,
            hosts,
            vars,
            kinds,
            layers,
            clears,
            names,
            text,
        })
    }

    /// Evaluates the rules' `vars` into a full slot array starting with
    /// `measures`.
    pub fn eval_vars(&self, measures: &[f32; MEASURES.len()], at: Vec3) -> Vec<f32> {
        let mut slots = Vec::with_capacity(MEASURES.len() + self.vars.len());
        slots.extend_from_slice(measures);
        for (_, expr) in &self.vars {
            let val = expr.eval_3d(&slots, at);
            slots.push(val);
        }
        slots
    }

    /// BLAKE3 hash of the host selectors and sampling density, used to key the
    /// field cache so rule-only edits reuse the cached field.
    pub fn field_hosts_key(&self) -> Key {
        let mut h = blake3::Hasher::new();
        h.update(FIELD_FORMAT.as_bytes());
        h.update(&self.sample_density.to_bits().to_le_bytes());
        h.update(&(self.hosts.len() as u32).to_le_bytes());
        for host in &self.hosts {
            put_str(&mut h, &host.name);
            h.update(&[match host.from {
                HostSource::WallBake => 1,
                HostSource::Mesh => 2,
            }]);
            h.update(&[u8::from(host.is_trunk)]);
            for list in [
                &host.textures,
                &host.except_textures,
                &host.meshes,
                &host.except_meshes,
            ] {
                h.update(&(list.len() as u32).to_le_bytes());
                for s in list {
                    put_str(&mut h, &s.to_ascii_lowercase());
                }
            }
        }
        *h.finalize().as_bytes()
    }

    /// BLAKE3 hash of the rules file text and bake format version.
    pub fn bake_rules_key(&self) -> Key {
        let mut h = blake3::Hasher::new();
        h.update(BAKE_FORMAT.as_bytes());
        h.update(self.text.as_bytes());
        *h.finalize().as_bytes()
    }
}

fn put_str(h: &mut blake3::Hasher, s: &str) {
    h.update(&(s.len() as u32).to_le_bytes());
    h.update(s.as_bytes());
}

/// Inputs that determine whether a cached surface field (`Field`) is still
/// valid for an area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FieldKey {
    /// Wall bake's area key plus every shaped mesh key read, or zeroes when no
    /// wall-bake host is used.
    pub wall_shapes: Key,
    /// Floor bake's area key, or zeroes when the area has no floor bake.
    pub floor_shapes: Key,
    /// Hash of the hosts config and `sample_density` (`HangingRules::field_hosts_key`).
    pub hosts: Key,
    /// Hash of all room meshes in game space.
    pub rooms: Key,
}

/// Inputs that determine whether a hanging bake (`HangingBake`) is still valid
/// for an area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BakeKey {
    pub wall_shapes: Key,
    pub floor_shapes: Key,
    pub rules: Key,
    pub rooms: Key,
}

impl BakeKey {
    /// The parts of `self` that differ from `other`, in plain words.
    pub fn changes(&self, other: &BakeKey) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.wall_shapes != other.wall_shapes {
            out.push("the wall shape bake");
        }
        if self.floor_shapes != other.floor_shapes {
            out.push("the floor shape bake");
        }
        if self.rules != other.rules {
            out.push("the hanging rules file");
        }
        if self.rooms != other.rooms {
            out.push("the area's room meshes");
        }
        out
    }
}

/// One sampled point on a host rock wall or tree trunk, with its 15 measures.
#[derive(Clone, Copy, Debug)]
pub struct FieldSample {
    /// Point on the shaped host triangle, in game space (Z up).
    pub position: [f32; 3],
    /// Unit surface normal of the shaped host triangle, in game space.
    pub normal: [f32; 3],
    /// Wall bake contact value (0 on floor, 0.5 at top of soil bank, 1 on bare
    /// rock). 1.0 on non-wall hosts.
    pub contact: f32,
    /// Host index in `HangingRules::hosts`.
    pub host: u16,
    /// Room index in `Field::rooms`.
    pub room: u16,
    /// Lightmap index in `Field::lightmaps`, or `u16::MAX` when unlightmapped.
    pub lightmap: u16,
    /// Lightmap UV2 of the host triangle at this point.
    pub uv2: [f32; 2],
    /// The 15 surface measures (`MEASURES`).
    pub measures: [f32; MEASURES.len()],
}

/// Cached surface samples and measures for one area
/// (`flora/<area>.hanging.field.bin`).
#[derive(Clone, Debug)]
pub struct Field {
    pub key: FieldKey,
    pub took_ms: u64,
    pub rooms: Vec<String>,
    pub lightmaps: Vec<String>,
    pub samples: Vec<FieldSample>,
}

/// One placed hold on a shaped wall or tree trunk, produced by `kjk bake-hanging`.
#[derive(Clone, Copy, Debug)]
pub struct PlacedHold {
    /// Exact foot point on the shaped host triangle (before `standoff_m`), game space.
    pub position: [f32; 3],
    /// Unit normal of the shaped host triangle, game space.
    pub normal: [f32; 3],
    /// Plant's chosen up axis (blended from `normal` toward `+Z` or `-Z` by `lean`).
    pub up: [f32; 3],
    /// Planned outward offset along `normal` (negative = sink into rock), in metres.
    pub standoff_m: f32,
    /// Instance scale (for meshes/cards) or width multiplier (for strands).
    pub scale: f32,
    /// Strand target length in metres (for strands).
    pub length_m: f32,
    /// Random turn about `up`, in radians.
    pub yaw: f32,
    /// Index into `HangingRules::kinds`.
    pub kind: u16,
    /// Index into `HangingRules::hosts`.
    pub host: u16,
    /// Room index in `HangingBake::rooms`.
    pub room: u16,
    /// Lightmap index in `HangingBake::lightmaps`, or `u16::MAX` if unlightmapped.
    pub lightmap: u16,
    /// Lightmap UV2 at the hold.
    pub uv2: [f32; 2],
    /// Sky visibility at the hold (`0..1`), used to shelter wind sway.
    pub sky: f32,
    /// Verified distance from `position` to the shaped host triangle, in metres.
    pub surface_gap_m: f32,
    /// Deterministic per-hold seed.
    pub seed: u32,
}

/// One joint along a grown hanging strand (`Step 3`).
#[derive(Clone, Copy, Debug)]
pub struct StrandJoint {
    /// Joint position in game space (Z up).
    pub position: [f32; 3],
    /// Outward rock normal at or near this joint (used for lighting and sway
    /// wall-clamping so a strand never swings into the rock).
    pub normal: [f32; 3],
    /// Fraction along the strand (`0.0` at the hold, `1.0` at the tip).
    pub along: f32,
    /// `1.0` when resting against the rock (held still in wind), `0.0` when
    /// hanging free.
    pub touching: f32,
}

/// One grown strand from a `KindShape::Strand` hold.
#[derive(Clone, Copy, Debug)]
pub struct PlacedStrand {
    /// Index into `HangingBake::holds`.
    pub hold: u32,
    /// First joint index in `HangingBake::joints`.
    pub first_joint: u32,
    /// Number of joints in `HangingBake::joints` (`>= 2`).
    pub joint_count: u16,
    /// Stem base radius in metres (after `hold.scale`).
    pub radius_m: f32,
    /// Total grown length in metres.
    pub length_m: f32,
    /// Index into `HangingRules::kinds`.
    pub kind: u16,
    /// Room index in `HangingBake::rooms`.
    pub room: u16,
    /// Lightmap index in `HangingBake::lightmaps`, or `u16::MAX` if unlightmapped.
    pub lightmap: u16,
    /// Lightmap UV2 at the hold.
    pub uv2: [f32; 2],
    /// Sky visibility at the hold (`0..1`).
    pub sky: f32,
    /// Deterministic per-strand seed.
    pub seed: u32,
    /// Tight culling sphere center in game space.
    pub center: [f32; 3],
    /// Tight culling sphere radius in metres.
    pub bound_radius: f32,
}

/// Baked hanging plant holds and grown strands for one area
/// (`flora/<area>.hanging.bin`).
#[derive(Clone, Debug)]
pub struct HangingBake {
    pub key: BakeKey,
    pub took_ms: u64,
    pub rooms: Vec<String>,
    pub lightmaps: Vec<String>,
    pub kind_names: Vec<String>,
    pub holds: Vec<PlacedHold>,
    pub strands: Vec<PlacedStrand>,
    pub joints: Vec<StrandJoint>,
    /// Largest `surface_gap_m` across every placed hold, in metres.
    pub max_gap_m: f32,
}

/// An area's validated hanging rules and bake, loaded with `LoadedScene`.
#[derive(Clone)]
pub struct LoadedHanging {
    pub rules: HangingRules,
    pub bake: HangingBake,
    pub note: String,
}

impl Field {
    /// Encodes `self` into a compact deflate-compressed binary blob.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = FIELD_MAGIC.to_vec();
        write_bytes(&mut out, FIELD_FORMAT.as_bytes());
        out.extend_from_slice(&self.key.wall_shapes);
        out.extend_from_slice(&self.key.floor_shapes);
        out.extend_from_slice(&self.key.hosts);
        out.extend_from_slice(&self.key.rooms);
        out.extend_from_slice(&self.took_ms.to_le_bytes());

        let mut payload = Vec::with_capacity(self.samples.len() * 102);
        payload.extend_from_slice(&(self.rooms.len() as u32).to_le_bytes());
        for room in &self.rooms {
            write_bytes(&mut payload, room.as_bytes());
        }
        payload.extend_from_slice(&(self.lightmaps.len() as u32).to_le_bytes());
        for lm in &self.lightmaps {
            write_bytes(&mut payload, lm.as_bytes());
        }
        payload.extend_from_slice(&(self.samples.len() as u32).to_le_bytes());
        for s in &self.samples {
            for v in s.position {
                payload.extend_from_slice(&v.to_le_bytes());
            }
            for v in s.normal {
                payload.extend_from_slice(&v.to_le_bytes());
            }
            payload.extend_from_slice(&s.contact.to_le_bytes());
            payload.extend_from_slice(&s.host.to_le_bytes());
            payload.extend_from_slice(&s.room.to_le_bytes());
            payload.extend_from_slice(&s.lightmap.to_le_bytes());
            for v in s.uv2 {
                payload.extend_from_slice(&v.to_le_bytes());
            }
            for v in s.measures {
                payload.extend_from_slice(&v.to_le_bytes());
            }
        }
        let compressed = miniz_oxide::deflate::compress_to_vec(&payload, 6);
        write_bytes(&mut out, &compressed);
        out
    }

    /// Decodes a field cache written by `Field::encode`.
    pub fn decode(bytes: &[u8]) -> Result<Field, String> {
        let body = bytes
            .strip_prefix(FIELD_MAGIC)
            .ok_or("not a hanging field cache")?;
        let mut r = Reader { bytes: body, at: 0 };
        let format = String::from_utf8_lossy(r.bytes()?).into_owned();
        if format != FIELD_FORMAT {
            return Err(format!(
                "made by another field format (`{format}`; expected `{FIELD_FORMAT}`)"
            ));
        }
        let key = FieldKey {
            wall_shapes: r.key()?,
            floor_shapes: r.key()?,
            hosts: r.key()?,
            rooms: r.key()?,
        };
        let took_ms = r.u64()?;
        let compressed = r.bytes()?;
        let raw = miniz_oxide::inflate::decompress_to_vec(compressed)
            .map_err(|e| format!("field cache does not decompress: {e:?}"))?;
        let mut p = Reader { bytes: &raw, at: 0 };
        let room_count = p.u32()? as usize;
        let mut rooms = Vec::with_capacity(room_count);
        for _ in 0..room_count {
            rooms.push(String::from_utf8_lossy(p.bytes()?).into_owned());
        }
        let lm_count = p.u32()? as usize;
        let mut lightmaps = Vec::with_capacity(lm_count);
        for _ in 0..lm_count {
            lightmaps.push(String::from_utf8_lossy(p.bytes()?).into_owned());
        }
        let sample_count = p.u32()? as usize;
        let mut samples = Vec::with_capacity(sample_count);
        for _ in 0..sample_count {
            let position = [p.f32()?, p.f32()?, p.f32()?];
            let normal = [p.f32()?, p.f32()?, p.f32()?];
            let contact = p.f32()?;
            let host = p.u16()?;
            let room = p.u16()?;
            let lightmap = p.u16()?;
            let uv2 = [p.f32()?, p.f32()?];
            let mut measures = [0.0f32; MEASURES.len()];
            for slot in &mut measures {
                *slot = p.f32()?;
            }
            samples.push(FieldSample {
                position,
                normal,
                contact,
                host,
                room,
                lightmap,
                uv2,
                measures,
            });
        }
        Ok(Field {
            key,
            took_ms,
            rooms,
            lightmaps,
            samples,
        })
    }
}

impl HangingBake {
    /// Encodes `self` into a deflate-compressed binary bake file.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = BAKE_MAGIC.to_vec();
        write_bytes(&mut out, BAKE_FORMAT.as_bytes());
        out.extend_from_slice(&self.key.wall_shapes);
        out.extend_from_slice(&self.key.floor_shapes);
        out.extend_from_slice(&self.key.rules);
        out.extend_from_slice(&self.key.rooms);
        out.extend_from_slice(&self.took_ms.to_le_bytes());
        out.extend_from_slice(&self.max_gap_m.to_le_bytes());

        let mut payload = Vec::with_capacity(
            self.holds.len() * 80 + self.strands.len() * 56 + self.joints.len() * 32 + 256,
        );
        payload.extend_from_slice(&(self.rooms.len() as u32).to_le_bytes());
        for room in &self.rooms {
            write_bytes(&mut payload, room.as_bytes());
        }
        payload.extend_from_slice(&(self.lightmaps.len() as u32).to_le_bytes());
        for lm in &self.lightmaps {
            write_bytes(&mut payload, lm.as_bytes());
        }
        payload.extend_from_slice(&(self.kind_names.len() as u32).to_le_bytes());
        for name in &self.kind_names {
            write_bytes(&mut payload, name.as_bytes());
        }
        payload.extend_from_slice(&(self.holds.len() as u32).to_le_bytes());
        for h in &self.holds {
            for v in h.position {
                payload.extend_from_slice(&v.to_le_bytes());
            }
            for v in h.normal {
                payload.extend_from_slice(&v.to_le_bytes());
            }
            for v in h.up {
                payload.extend_from_slice(&v.to_le_bytes());
            }
            payload.extend_from_slice(&h.standoff_m.to_le_bytes());
            payload.extend_from_slice(&h.scale.to_le_bytes());
            payload.extend_from_slice(&h.length_m.to_le_bytes());
            payload.extend_from_slice(&h.yaw.to_le_bytes());
            payload.extend_from_slice(&h.kind.to_le_bytes());
            payload.extend_from_slice(&h.host.to_le_bytes());
            payload.extend_from_slice(&h.room.to_le_bytes());
            payload.extend_from_slice(&h.lightmap.to_le_bytes());
            for v in h.uv2 {
                payload.extend_from_slice(&v.to_le_bytes());
            }
            payload.extend_from_slice(&h.sky.to_le_bytes());
            payload.extend_from_slice(&h.surface_gap_m.to_le_bytes());
            payload.extend_from_slice(&h.seed.to_le_bytes());
        }
        payload.extend_from_slice(&(self.strands.len() as u32).to_le_bytes());
        for s in &self.strands {
            payload.extend_from_slice(&s.hold.to_le_bytes());
            payload.extend_from_slice(&s.first_joint.to_le_bytes());
            payload.extend_from_slice(&s.joint_count.to_le_bytes());
            payload.extend_from_slice(&s.radius_m.to_le_bytes());
            payload.extend_from_slice(&s.length_m.to_le_bytes());
            payload.extend_from_slice(&s.kind.to_le_bytes());
            payload.extend_from_slice(&s.room.to_le_bytes());
            payload.extend_from_slice(&s.lightmap.to_le_bytes());
            for v in s.uv2 {
                payload.extend_from_slice(&v.to_le_bytes());
            }
            payload.extend_from_slice(&s.sky.to_le_bytes());
            payload.extend_from_slice(&s.seed.to_le_bytes());
            for v in s.center {
                payload.extend_from_slice(&v.to_le_bytes());
            }
            payload.extend_from_slice(&s.bound_radius.to_le_bytes());
        }
        payload.extend_from_slice(&(self.joints.len() as u32).to_le_bytes());
        for j in &self.joints {
            for v in j.position {
                payload.extend_from_slice(&v.to_le_bytes());
            }
            for v in j.normal {
                payload.extend_from_slice(&v.to_le_bytes());
            }
            payload.extend_from_slice(&j.along.to_le_bytes());
            payload.extend_from_slice(&j.touching.to_le_bytes());
        }
        let compressed = miniz_oxide::deflate::compress_to_vec(&payload, 6);
        write_bytes(&mut out, &compressed);
        out
    }

    /// Decodes a hanging bake written by `HangingBake::encode`.
    pub fn decode(bytes: &[u8]) -> Result<HangingBake, String> {
        let body = bytes
            .strip_prefix(BAKE_MAGIC)
            .ok_or("not a hanging plants bake")?;
        let mut r = Reader { bytes: body, at: 0 };
        let format = String::from_utf8_lossy(r.bytes()?).into_owned();
        if format != BAKE_FORMAT {
            return Err(format!(
                "made by another hanging bake format (`{format}`; expected `{BAKE_FORMAT}`)"
            ));
        }
        let key = BakeKey {
            wall_shapes: r.key()?,
            floor_shapes: r.key()?,
            rules: r.key()?,
            rooms: r.key()?,
        };
        let took_ms = r.u64()?;
        let max_gap_m = r.f32()?;
        let compressed = r.bytes()?;
        let raw = miniz_oxide::inflate::decompress_to_vec(compressed)
            .map_err(|e| format!("hanging bake does not decompress: {e:?}"))?;
        let mut p = Reader { bytes: &raw, at: 0 };
        let room_count = p.u32()? as usize;
        let mut rooms = Vec::with_capacity(room_count);
        for _ in 0..room_count {
            rooms.push(String::from_utf8_lossy(p.bytes()?).into_owned());
        }
        let lm_count = p.u32()? as usize;
        let mut lightmaps = Vec::with_capacity(lm_count);
        for _ in 0..lm_count {
            lightmaps.push(String::from_utf8_lossy(p.bytes()?).into_owned());
        }
        let kind_count = p.u32()? as usize;
        let mut kind_names = Vec::with_capacity(kind_count);
        for _ in 0..kind_count {
            kind_names.push(String::from_utf8_lossy(p.bytes()?).into_owned());
        }
        let hold_count = p.u32()? as usize;
        let mut holds = Vec::with_capacity(hold_count);
        for _ in 0..hold_count {
            let position = [p.f32()?, p.f32()?, p.f32()?];
            let normal = [p.f32()?, p.f32()?, p.f32()?];
            let up = [p.f32()?, p.f32()?, p.f32()?];
            let standoff_m = p.f32()?;
            let scale = p.f32()?;
            let length_m = p.f32()?;
            let yaw = p.f32()?;
            let kind = p.u16()?;
            let host = p.u16()?;
            let room = p.u16()?;
            let lightmap = p.u16()?;
            let uv2 = [p.f32()?, p.f32()?];
            let sky = p.f32()?;
            let surface_gap_m = p.f32()?;
            let seed = p.u32()?;
            holds.push(PlacedHold {
                position,
                normal,
                up,
                standoff_m,
                scale,
                length_m,
                yaw,
                kind,
                host,
                room,
                lightmap,
                uv2,
                sky,
                surface_gap_m,
                seed,
            });
        }
        let strand_count = p.u32()? as usize;
        let mut strands = Vec::with_capacity(strand_count);
        for _ in 0..strand_count {
            let hold = p.u32()?;
            let first_joint = p.u32()?;
            let joint_count = p.u16()?;
            let radius_m = p.f32()?;
            let length_m = p.f32()?;
            let kind = p.u16()?;
            let room = p.u16()?;
            let lightmap = p.u16()?;
            let uv2 = [p.f32()?, p.f32()?];
            let sky = p.f32()?;
            let seed = p.u32()?;
            let center = [p.f32()?, p.f32()?, p.f32()?];
            let bound_radius = p.f32()?;
            strands.push(PlacedStrand {
                hold,
                first_joint,
                joint_count,
                radius_m,
                length_m,
                kind,
                room,
                lightmap,
                uv2,
                sky,
                seed,
                center,
                bound_radius,
            });
        }
        let joint_count = p.u32()? as usize;
        let mut joints = Vec::with_capacity(joint_count);
        for _ in 0..joint_count {
            let position = [p.f32()?, p.f32()?, p.f32()?];
            let normal = [p.f32()?, p.f32()?, p.f32()?];
            let along = p.f32()?;
            let touching = p.f32()?;
            joints.push(StrandJoint {
                position,
                normal,
                along,
                touching,
            });
        }
        Ok(HangingBake {
            key,
            took_ms,
            rooms,
            lightmaps,
            kind_names,
            holds,
            strands,
            joints,
            max_gap_m,
        })
    }
}

fn write_bytes(w: &mut Vec<u8>, data: &[u8]) {
    w.extend_from_slice(&(data.len() as u32).to_le_bytes());
    w.extend_from_slice(data);
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self
            .at
            .checked_add(n)
            .filter(|&end| end <= self.bytes.len())
            .ok_or("hanging binary is cut short")?;
        let slice = &self.bytes[self.at..end];
        self.at = end;
        Ok(slice)
    }

    fn u16(&mut self) -> Result<u16, String> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }

    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    fn u64(&mut self) -> Result<u64, String> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }

    fn f32(&mut self) -> Result<f32, String> {
        Ok(f32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    fn key(&mut self) -> Result<Key, String> {
        Ok(self.take(32)?.try_into().unwrap())
    }

    fn bytes(&mut self) -> Result<&'a [u8], String> {
        let n = self.u32()? as usize;
        self.take(n)
    }
}

/// One named `o` object variant loaded from a Z-up true-metres flora OBJ.
/// Triangle corners are unrolled (3 corners per triangle), with top-down
/// WebGPU UVs (`v = 1.0 - obj_vt_v`) and `sway` equal to the corner's distance
/// from the origin `(0, 0, 0)` in metres.
#[derive(Clone, Debug)]
pub struct ObjVariant {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub sway: Vec<f32>,
    /// Each corner's point in the file.
    pub points: Vec<usize>,
}

/// Reads all `o` variants from a Z-up true-metres OBJ file.
pub fn load_obj_variants(path: &Path) -> Option<Vec<ObjVariant>> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut pts: Vec<Vec3> = Vec::new();
    let mut vts: Vec<[f32; 2]> = Vec::new();
    let mut vns: Vec<Vec3> = Vec::new();
    let mut variants: Vec<ObjVariant> = Vec::new();

    for line in text.lines() {
        let mut it = line.split_whitespace();
        match it.next() {
            Some("o") => {
                variants.push(ObjVariant {
                    positions: Vec::new(),
                    normals: Vec::new(),
                    uvs: Vec::new(),
                    sway: Vec::new(),
                    points: Vec::new(),
                });
            }
            Some("v") => {
                let x = it.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
                let y = it.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
                let z = it.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
                pts.push(Vec3::new(x, y, z));
            }
            Some("vt") => {
                let u = it.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
                let v = it.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
                // Convert OBJ bottom-up V to top-down PNG / WebGPU V.
                vts.push([u, 1.0 - v]);
            }
            Some("vn") => {
                let x = it.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
                let y = it.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
                let z = it.next().and_then(|s| s.parse().ok()).unwrap_or(1.0);
                vns.push(Vec3::new(x, y, z).normalize_or(Vec3::Z));
            }
            Some("f") => {
                let corners: Vec<(Vec3, [f32; 2], Option<Vec3>, usize)> = it
                    .filter_map(|w| {
                        let mut parts = w.split('/');
                        let parse_idx = |part: Option<&str>, len: usize| -> Option<usize> {
                            let raw = part?.parse::<isize>().ok()?;
                            if raw > 0 {
                                let idx = (raw - 1) as usize;
                                (idx < len).then_some(idx)
                            } else if raw < 0 {
                                let idx = len as isize + raw;
                                (idx >= 0 && (idx as usize) < len).then_some(idx as usize)
                            } else {
                                None
                            }
                        };
                        let vi = parse_idx(parts.next(), pts.len())?;
                        let uv = parse_idx(parts.next(), vts.len())
                            .map_or([0.0, 0.0], |i| vts[i]);
                        let vn = parse_idx(parts.next(), vns.len()).map(|i| vns[i]);
                        Some((pts[vi], uv, vn, vi))
                    })
                    .collect();
                if corners.len() < 3 {
                    continue;
                }
                if variants.is_empty() {
                    variants.push(ObjVariant {
                        positions: Vec::new(),
                        normals: Vec::new(),
                        uvs: Vec::new(),
                        sway: Vec::new(),
                        points: Vec::new(),
                    });
                }
                let v = variants.last_mut().expect("non-empty");
                for k in 1..(corners.len() - 1) {
                    let tri = [corners[0], corners[k], corners[k + 1]];
                    let face_n = (tri[1].0 - tri[0].0)
                        .cross(tri[2].0 - tri[0].0)
                        .normalize_or(Vec3::Z);
                    for (p, uv, vn, point) in tri {
                        v.positions.push(p.to_array());
                        v.normals.push(vn.unwrap_or(face_n).to_array());
                        v.uvs.push(uv);
                        v.sway.push(p.length());
                        v.points.push(point);
                    }
                }
            }
            _ => {}
        }
    }
    variants.retain(|v| !v.positions.is_empty());
    (!variants.is_empty()).then_some(variants)
}

/// Decodes a PNG into a top-down RGBA8 `TextureIr` with full mip chain.
pub fn load_picture_rgba(
    path: &Path,
    alpha: bool,
    clamp: bool,
) -> Option<asset_odyssey::texture::TextureIr> {
    let img = image::open(path).ok()?.into_rgba8();
    let (width, height) = img.dimensions();
    let mips = asset_odyssey::texture::made_mips(img.into_raw(), width as usize, height as usize);
    Some(asset_odyssey::texture::TextureIr {
        width,
        height,
        encoding: asset_odyssey::texture::Encoding::Rgba8,
        mips,
        cube: false,
        frames: 1,
        facts: asset_odyssey::texture::TextureFacts {
            alpha,
            clamp,
            ..Default::default()
        },
        faces: Vec::new(),
        frame_mips: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glob_matches_wildcards_case_insensitively() {
        assert!(glob_match("*tree*", "BigTree_01"));
        assert!(glob_match("dxn_brnch*", "DXN_BRNCH1"));
        assert!(!glob_match("*tree*", "dxn_clif3"));
        assert!(glob_match("dxn_clif3", "DXN_CLIF3"));
    }

    #[test]
    fn field_round_trips_losslessly() {
        let mut measures = [0.0f32; MEASURES.len()];
        for (i, m) in measures.iter_mut().enumerate() {
            *m = i as f32 * 0.125;
        }
        let field = Field {
            key: FieldKey {
                wall_shapes: [1; 32],
                floor_shapes: [2; 32],
                hosts: [3; 32],
                rooms: [4; 32],
            },
            took_ms: 420,
            rooms: vec!["m40aa_01a".into()],
            lightmaps: vec!["m40aa_01a_lm0".into()],
            samples: vec![FieldSample {
                position: [12.5, -4.25, 3.0],
                normal: [0.0, 1.0, 0.0],
                contact: 0.85,
                host: 0,
                room: 0,
                lightmap: 0,
                uv2: [0.25, 0.75],
                measures,
            }],
        };
        let decoded = Field::decode(&field.encode()).expect("field decodes");
        assert_eq!(decoded.key, field.key);
        assert_eq!(decoded.rooms, field.rooms);
        assert_eq!(decoded.lightmaps, field.lightmaps);
        assert_eq!(decoded.samples.len(), 1);
        assert_eq!(decoded.samples[0].position, field.samples[0].position);
        assert_eq!(decoded.samples[0].measures, field.samples[0].measures);
    }

    #[test]
    fn bake_round_trips_losslessly() {
        let bake = HangingBake {
            key: BakeKey {
                wall_shapes: [1; 32],
                floor_shapes: [2; 32],
                rules: [3; 32],
                rooms: [4; 32],
            },
            took_ms: 85,
            rooms: vec!["402dxny".into()],
            lightmaps: vec!["402dxny_lm0".into()],
            kind_names: vec!["curtain-vine".into()],
            holds: vec![PlacedHold {
                position: [1.0, 2.0, 3.0],
                normal: [0.0, 1.0, 0.0],
                up: [0.0, 0.0, -1.0],
                standoff_m: 0.022,
                scale: 1.0,
                length_m: 3.5,
                yaw: 1.25,
                kind: 0,
                host: 0,
                room: 0,
                lightmap: 0,
                uv2: [0.4, 0.6],
                sky: 0.35,
                surface_gap_m: 0.0002,
                seed: 42,
            }],
            strands: vec![PlacedStrand {
                hold: 0,
                first_joint: 0,
                joint_count: 2,
                radius_m: 0.012,
                length_m: 1.5,
                kind: 0,
                room: 0,
                lightmap: 0,
                uv2: [0.4, 0.6],
                sky: 0.35,
                seed: 42,
                center: [1.0, 2.0, 2.25],
                bound_radius: 0.8,
            }],
            joints: vec![
                StrandJoint {
                    position: [1.0, 2.0, 3.0],
                    normal: [0.0, 1.0, 0.0],
                    along: 0.0,
                    touching: 1.0,
                },
                StrandJoint {
                    position: [1.0, 2.0, 1.5],
                    normal: [0.0, 1.0, 0.0],
                    along: 1.0,
                    touching: 0.0,
                },
            ],
            max_gap_m: 0.0002,
        };
        let decoded = HangingBake::decode(&bake.encode()).expect("bake decodes");
        assert_eq!(decoded.key, bake.key);
        assert_eq!(decoded.holds.len(), 1);
        assert_eq!(decoded.strands.len(), 1);
        assert_eq!(decoded.joints.len(), 2);
        assert_eq!(decoded.holds[0].position, bake.holds[0].position);
        assert_eq!(decoded.max_gap_m, bake.max_gap_m);
    }
}
