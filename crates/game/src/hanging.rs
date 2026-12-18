//! Hanging plants on walls and tree trunks: the rules file
//! (`flora/<area>.hanging.toml`), the surface measures and field cache
//! (`flora/<area>.hanging.field.bin`), and the helpers shared between the
//! offline bake (`hanging_bake`) and the runtime.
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
pub const FIELD_FORMAT: &str = "kjk hanging field 1";

const FIELD_MAGIC: &[u8; 8] = b"KJKHFLD1";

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

/// Live debug view of the hanging plants' surface measure field.
/// Always `Off` during normal play; kjk Studio's `hanging view <measure|off>`
/// switches measures in place without reloading the area.
#[derive(bevy::prelude::Resource, Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum HangingView {
    #[default]
    Off,
    /// Show one surface measure (`MEASURES` index) over host walls and trunks.
    Measure(usize),
}

impl HangingView {
    pub fn parse(text: &str) -> Option<HangingView> {
        let t = text.trim();
        if t.eq_ignore_ascii_case("off") || t.eq_ignore_ascii_case("plants") {
            Some(HangingView::Off)
        } else {
            measure_index(t).map(HangingView::Measure)
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            HangingView::Off => "off",
            HangingView::Measure(i) => MEASURES.get(i).copied().unwrap_or("off"),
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
        if !self.textures.is_empty()
            && !self.textures.iter().any(|p| glob_match(p, tex))
        {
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
    pub names: Names,
    /// Raw TOML text (of the resolved target file when `same_as` is used),
    /// hashed into the bake key.
    pub text: String,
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

impl HangingRules {
    /// Reads and parses `file` (following one `same_as` link inside `root`).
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
        let sample_density = parsed.sample_density.unwrap_or(12.0).clamp(1.0, 64.0);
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
        Ok(HangingRules {
            file: current,
            sample_density,
            hosts,
            vars,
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

        let mut payload = Vec::with_capacity(self.samples.len() * 64);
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
            .ok_or("field cache is cut short")?;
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
        let s = &decoded.samples[0];
        assert_eq!(s.position, field.samples[0].position);
        assert_eq!(s.measures, field.samples[0].measures);
    }
}
