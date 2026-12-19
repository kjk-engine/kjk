//! Impostors: a model baked from many directions into one picture, and drawn
//! far away as one card that shows the model as the camera sees it. This
//! follows Ryan Brucks' octahedral impostors
//! (https://shaderbits.com/blog/octahedral-impostors).
//!
//! An impostor kind is a file in a mod folder, `impostors/<kind>.toml`. It
//! names its source, which is either a model `.glb` in that mod folder or
//! meshes of a KOTOR room chosen by node name patterns, such as a trunk with
//! its `*_brnch*` cards. A room's meshes are read as kjk draws them, so a
//! mod's replacement of the room (`rooms/<room>.glb`, and the room parts in
//! `rooms/<room>/`) is what gets baked.
//!
//! `kjk bake-impostors` bakes a kind (`impostor_bake`) into three files next
//! to its kind file:
//! - `impostors/<kind>.color.png` holds the colour and the coverage of each
//!   view;
//! - `impostors/<kind>.normal.png` holds the surface direction of each view
//!   in its RGB and the depth toward the camera in its alpha;
//! - `impostors/<kind>.bake.toml` holds the bake's numbers and the
//!   fingerprint of its sources.
//!
//! The views are spread over the upper half of the sphere (hemi-octahedral):
//! `frames` by `frames` views, each `frame_px` pixels square. The view at
//! grid point (i, j) looks at the model from the direction `view_dir(i, j)`.
//! The card blends the three views nearest the camera's direction and uses
//! the depth to line them up.
//!
//! The fingerprint lists every file of the mods that the bake read: the kind
//! file, the model or the room's replacement files, and the textures' files
//! in the mods' `override/`. A bake whose fingerprint does not match the
//! files as they are now is stale. A stale bake is never drawn, and the log
//! names the kind and the command that bakes it again. The KOTOR install's
//! own files are not in the fingerprint, because they do not change.

use std::path::{Path, PathBuf};

use bevy::math::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

/// The version of the bake's output. Raise it with any change to how a view
/// is baked or laid out, so every older bake turns stale.
pub const FORMAT: &str = "kjk impostor 1";

/// The folder of the kinds and their bakes in a mod folder.
pub const FOLDER: &str = "impostors";

/// The views per side when the kind file gives none.
pub const FRAMES: u32 = 12;
/// The pixels of a view's side when the kind file gives none.
pub const FRAME_PX: u32 = 256;
/// The alpha under which a texel of a cut-out texture is a hole, when the
/// kind file gives none.
pub const ALPHA_CUT: f32 = 0.5;
/// How far from the pivot mesh (metres, across the ground) a room mesh may
/// stand and still belong to the kind, when the kind file gives none.
pub const REACH_M: f32 = 12.0;

/// An impostor kind, as its file describes it.
#[derive(Clone, Debug, PartialEq)]
pub struct Kind {
    /// The file's name without `.toml`, in lower case.
    pub name: String,
    pub source: Source,
    /// Views per side of the grid, from 2 to 32.
    pub frames: u32,
    /// The pixels of a view's side, a power of two from 16 to 1024.
    pub frame_px: u32,
    /// The alpha under which a texel of a cut-out texture is a hole.
    pub alpha_cut: f32,
    /// Whether the colour is the texture times the mesh's lightmap, as KOTOR
    /// lights a room mesh, or the texture's colour alone. It is the colour
    /// alone unless the kind file asks: a lightmap holds the light of the
    /// place the source stands in, and KOTOR's lightmap of a trunk under its
    /// canopy is near black, while the band stands in another light.
    pub lightmap: bool,
    /// The least light a lightmap gives (0 to 1). KOTOR leaves parts of some
    /// lightmaps black, such as a leaf card's corners, and a texel lit that
    /// way would show as a black shard in the band.
    pub lightmap_floor: f32,
}

/// What a kind is baked from.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    /// A model `.glb` (`model_glb`), its path from the kind's mod folder.
    /// Its pivot is its origin, on the lowest point of its meshes.
    Model { path: String },
    /// Meshes of a room of a KOTOR module, as kjk draws them.
    Room {
        module: String,
        room: String,
        /// Patterns of node names (`*` for any text). A mesh is taken when
        /// it matches one of them and none of `except_meshes`.
        meshes: Vec<String>,
        except_meshes: Vec<String>,
        /// The pattern of the mesh whose foot is the pivot, such as the
        /// trunk. The first mesh that matches it. When it is not given, the
        /// first mesh that matches `meshes[0]`.
        pivot: Option<String>,
        /// How far from the pivot mesh (metres, across the ground) a mesh
        /// may stand. A room can hold several trees whose meshes share names.
        reach_m: f32,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KindToml {
    source: SourceToml,
    #[serde(default)]
    bake: BakeToml,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceToml {
    model: Option<String>,
    module: Option<String>,
    room: Option<String>,
    #[serde(default)]
    meshes: Vec<String>,
    #[serde(default)]
    except_meshes: Vec<String>,
    pivot: Option<String>,
    reach_m: Option<f32>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct BakeToml {
    frames: Option<u32>,
    frame_px: Option<u32>,
    alpha_cut: Option<f32>,
    lightmap: Option<bool>,
    lightmap_floor: Option<f32>,
}

impl Kind {
    /// The kind `name` from the text of its file.
    pub fn parse(name: &str, text: &str) -> Result<Kind, String> {
        let file: KindToml = toml::from_str(text).map_err(|e| e.message().to_string())?;
        let source = match (file.source.model, file.source.module, file.source.room) {
            (Some(path), None, None) => {
                if path.contains("..") || Path::new(&path).is_absolute() {
                    return Err(format!(
                        "the model `{path}` must be a path inside the mod folder"
                    ));
                }
                Source::Model { path }
            }
            (None, Some(module), Some(room)) => {
                if file.source.meshes.is_empty() {
                    return Err("a room source needs `meshes`".into());
                }
                Source::Room {
                    module: module.to_ascii_lowercase(),
                    room: room.to_ascii_lowercase(),
                    meshes: file.source.meshes,
                    except_meshes: file.source.except_meshes,
                    pivot: file.source.pivot,
                    reach_m: file.source.reach_m.unwrap_or(REACH_M),
                }
            }
            _ => {
                return Err(
                    "the source is either `model` or `module` with `room` and `meshes`".into(),
                );
            }
        };
        let frames = file.bake.frames.unwrap_or(FRAMES);
        if !(2..=32).contains(&frames) {
            return Err(format!("`frames` is {frames}, and must be from 2 to 32"));
        }
        let frame_px = file.bake.frame_px.unwrap_or(FRAME_PX);
        if !frame_px.is_power_of_two() || !(16..=1024).contains(&frame_px) {
            return Err(format!(
                "`frame_px` is {frame_px}, and must be a power of two from 16 to 1024"
            ));
        }
        let alpha_cut = file.bake.alpha_cut.unwrap_or(ALPHA_CUT);
        if !(0.0..1.0).contains(&alpha_cut) {
            return Err(format!(
                "`alpha_cut` is {alpha_cut}, and must be from 0 to 1"
            ));
        }
        Ok(Kind {
            name: name.to_ascii_lowercase(),
            source,
            frames,
            frame_px,
            alpha_cut,
            lightmap: file.bake.lightmap.unwrap_or(false),
            lightmap_floor: file.bake.lightmap_floor.unwrap_or(0.3).clamp(0.0, 1.0),
        })
    }

    /// Whether a room mesh of node `node` is one of the kind's meshes.
    pub fn takes_mesh(&self, node: &str) -> bool {
        let Source::Room {
            meshes,
            except_meshes,
            ..
        } = &self.source
        else {
            return false;
        };
        meshes.iter().any(|p| crate::hanging::glob_match(p, node))
            && !except_meshes
                .iter()
                .any(|p| crate::hanging::glob_match(p, node))
    }

    /// Whether a room mesh of node `node` is the kind's pivot mesh.
    pub fn is_pivot(&self, node: &str) -> bool {
        let Source::Room { meshes, pivot, .. } = &self.source else {
            return false;
        };
        let pattern = pivot.as_deref().or(meshes.first().map(String::as_str));
        pattern.is_some_and(|p| crate::hanging::glob_match(p, node))
    }
}

/// A kind's file as found in the mods.
#[derive(Clone, Debug)]
pub struct KindFile {
    /// The mod folder that holds it.
    pub root: PathBuf,
    pub text: String,
    pub kind: Kind,
}

/// The kind file of kind `name` in the latest of `mods` that has one.
pub fn find_kind<'a>(
    mods: impl DoubleEndedIterator<Item = &'a Path>,
    name: &str,
) -> Option<Result<KindFile, String>> {
    let name = name.to_ascii_lowercase();
    for root in mods.rev() {
        let file = kind_file_in(root, &name);
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        return Some(
            Kind::parse(&name, &text)
                .map(|kind| KindFile {
                    root: root.to_path_buf(),
                    text,
                    kind,
                })
                .map_err(|why| format!("{}: {why}", file.display())),
        );
    }
    None
}

pub fn kind_file_in(root: &Path, name: &str) -> PathBuf {
    root.join(FOLDER).join(format!("{name}.toml"))
}

pub fn color_file_in(root: &Path, name: &str) -> PathBuf {
    root.join(FOLDER).join(format!("{name}.color.png"))
}

pub fn normal_file_in(root: &Path, name: &str) -> PathBuf {
    root.join(FOLDER).join(format!("{name}.normal.png"))
}

pub fn bake_file_in(root: &Path, name: &str) -> PathBuf {
    root.join(FOLDER).join(format!("{name}.bake.toml"))
}

/// One file a bake read, and its print: a BLAKE3 hash of its bytes in hex,
/// or `none` for a file that was looked for and not there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Print {
    pub what: String,
    pub print: String,
}

/// The numbers of a bake, as `impostors/<kind>.bake.toml` holds them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BakeInfo {
    pub format: String,
    pub kind: String,
    pub frames: u32,
    pub frame_px: u32,
    /// The radius of the sphere the views were taken of (metres).
    pub radius_m: f32,
    /// The sphere's centre from the pivot (metres, Z up).
    pub centre_m: [f32; 3],
    /// The lowest and highest corners of the model from the pivot.
    pub low_m: [f32; 3],
    pub high_m: [f32; 3],
    /// Where the pivot stood in its source (game space of the source's
    /// area, or the model's own), for pictures of the source from the
    /// views' directions.
    #[serde(default)]
    pub source_pivot_m: [f32; 3],
    /// The textures the bake read, in lower case.
    pub textures: Vec<String>,
    pub sources: Vec<Print>,
}

impl BakeInfo {
    pub fn parse(text: &str) -> Result<BakeInfo, String> {
        toml::from_str(text).map_err(|e| e.message().to_string())
    }

    pub fn text(&self) -> Result<String, String> {
        let mut text = String::from(
            "# Written by `kjk bake-impostors`. Do not edit: a changed source makes the bake stale.\n",
        );
        text.push_str(&toml::to_string(self).map_err(|e| e.to_string())?);
        Ok(text)
    }
}

fn hash_file(path: &Path) -> String {
    match std::fs::read(path) {
        Ok(bytes) => blake3::hash(&bytes).to_hex().to_string(),
        Err(_) => "none".into(),
    }
}

/// The latest of `mods` that holds the file `rel`, and its path.
fn latest_with(mods: &[&Path], rel: &str) -> Option<PathBuf> {
    mods.iter()
        .rev()
        .map(|root| root.join(rel))
        .find(|path| path.is_file())
}

/// The files of the mods a bake of `kind` reads, with their prints. `mods`
/// are the profile's mod folders in load order. `textures` are the textures
/// the bake read, in lower case.
pub fn source_prints(kind: &KindFile, mods: &[&Path], textures: &[String]) -> Vec<Print> {
    let mut prints = vec![Print {
        what: format!("the kind file {FOLDER}/{}.toml", kind.kind.name),
        print: blake3::hash(kind.text.as_bytes()).to_hex().to_string(),
    }];
    match &kind.kind.source {
        Source::Model { path } => prints.push(Print {
            what: format!("the model {path}"),
            print: hash_file(&kind.root.join(path)),
        }),
        Source::Room { room, .. } => {
            let rel = format!("rooms/{room}.glb");
            prints.push(Print {
                print: latest_with(mods, &rel).map_or_else(|| "none".into(), |p| hash_file(&p)),
                what: format!("the room replacement {rel}"),
            });
            let mut parts = std::collections::BTreeMap::new();
            for root in mods {
                let Ok(entries) = std::fs::read_dir(root.join("rooms").join(room)) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let path = entry.path();
                    let is_glb = path
                        .extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("glb"));
                    if let (true, Some(name)) = (is_glb, path.file_name()) {
                        let name = name.to_string_lossy().to_ascii_lowercase();
                        parts.insert(name, path);
                    }
                }
            }
            for (name, path) in parts {
                prints.push(Print {
                    what: format!("the room part rooms/{room}/{name}"),
                    print: hash_file(&path),
                });
            }
        }
    }
    for texture in textures {
        let mut found = None;
        for ext in ["tpc", "tga", "dds", "png", "txi"] {
            let rel = format!("override/{texture}.{ext}");
            if let Some(path) = latest_with(mods, &rel) {
                found = Some((rel, path));
                break;
            }
        }
        prints.push(match found {
            Some((rel, path)) => Print {
                what: format!("the texture {rel}"),
                print: hash_file(&path),
            },
            None => Print {
                what: format!("the texture {texture}"),
                print: "game".into(),
            },
        });
    }
    prints
}

/// What changed between the prints a bake was made from and the prints of
/// the files now, each said in a few words. Empty when nothing did.
pub fn changes(baked: &[Print], now: &[Print]) -> Vec<String> {
    let mut changes = Vec::new();
    for print in now {
        match baked.iter().find(|b| b.what == print.what) {
            None if print.print != "none" => changes.push(format!("{} is new", print.what)),
            Some(b) if b.print != print.print => {
                changes.push(if print.print == "none" {
                    format!("{} is gone", print.what)
                } else {
                    format!("{} changed", print.what)
                });
            }
            _ => {}
        }
    }
    for print in baked {
        if print.print != "none" && !now.iter().any(|n| n.what == print.what) {
            changes.push(format!("{} is gone", print.what));
        }
    }
    changes
}

/// The command that bakes kind `kind` again, for the log.
pub fn bake_again(area: &str, kind: &str) -> String {
    format!("kjk bake-impostors {area} --kind {kind} --profile PROFILE.toml")
}

/// A picture of 8-bit RGBA texels, rows from the top.
#[derive(Clone, Debug, Default)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Picture {
    /// The texel at `uv` (repeating), filtered between its four nearest,
    /// each channel from 0 to 1.
    pub fn sample(&self, uv: [f32; 2]) -> [f32; 4] {
        if self.width == 0 || self.height == 0 {
            return [1.0; 4];
        }
        let (w, h) = (self.width as f32, self.height as f32);
        let x = uv[0] * w - 0.5;
        let y = uv[1] * h - 0.5;
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let texel = |xi: f32, yi: f32| {
            let xi = (xi as i64).rem_euclid(self.width as i64) as usize;
            let yi = (yi as i64).rem_euclid(self.height as i64) as usize;
            let at = (yi * self.width as usize + xi) * 4;
            let p = &self.rgba[at..at + 4];
            [p[0], p[1], p[2], p[3]].map(|c| f32::from(c) / 255.0)
        };
        let (a, b, c, d) = (
            texel(x0, y0),
            texel(x0 + 1.0, y0),
            texel(x0, y0 + 1.0),
            texel(x0 + 1.0, y0 + 1.0),
        );
        std::array::from_fn(|i| {
            let top = a[i] + (b[i] - a[i]) * fx;
            let bottom = c[i] + (d[i] - c[i]) * fx;
            top + (bottom - top) * fy
        })
    }
}

/// One mesh to bake, in the kind's own space: metres from the pivot, Z up.
#[derive(Clone, Debug, Default)]
pub struct BakeMesh {
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub uv1: Vec<[f32; 2]>,
    pub uv2: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
    pub texture: Option<std::sync::Arc<Picture>>,
    pub lightmap: Option<std::sync::Arc<Picture>>,
    /// Whether the texture's alpha cuts holes (`Kind::alpha_cut`).
    pub cut_out: bool,
}

/// The direction of the view at the hemi-octahedral point `uv` (each from
/// -1 to 1): from the model toward the camera, Z up, never below the
/// horizon. The shader's `hemi_dir` is the same.
pub fn hemi_dir(uv: Vec2) -> Vec3 {
    let x = (uv.x + uv.y) * 0.5;
    let y = (uv.x - uv.y) * 0.5;
    let z = (1.0 - x.abs() - y.abs()).max(0.0);
    Vec3::new(x, y, z).normalize_or(Vec3::Z)
}

/// The hemi-octahedral point (each from -1 to 1) of direction `dir`, which
/// is first lifted to the horizon when it points below it. The shader's
/// `hemi_uv` is the same.
pub fn hemi_uv(dir: Vec3) -> Vec2 {
    let dir = Vec3::new(dir.x, dir.y, dir.z.max(0.0)).normalize_or(Vec3::Z);
    let sum = dir.x.abs() + dir.y.abs() + dir.z;
    let (x, y) = (dir.x / sum, dir.y / sum);
    Vec2::new(x + y, x - y)
}

/// The direction of view (i, j) of a grid of `frames` views per side.
pub fn view_dir(i: u32, j: u32, frames: u32) -> Vec3 {
    let step = 2.0 / (frames - 1) as f32;
    hemi_dir(Vec2::new(i as f32 * step - 1.0, j as f32 * step - 1.0))
}

/// The right and up of the picture a view along `dir` takes. The shader's
/// `frame_axes` is the same.
pub fn frame_axes(dir: Vec3) -> (Vec3, Vec3) {
    let right = Vec3::Z.cross(dir);
    let right = if right.length_squared() < 1e-8 {
        Vec3::X
    } else {
        right.normalize()
    };
    (right, dir.cross(right))
}

/// A finished bake: two atlases of `frames` by `frames` views, each
/// `frame_px` square, rows from the top.
#[derive(Clone, Debug)]
pub struct Atlas {
    pub frames: u32,
    pub frame_px: u32,
    pub radius_m: f32,
    pub centre_m: Vec3,
    pub low_m: Vec3,
    pub high_m: Vec3,
    /// RGBA: the colour (as stored in the textures) and the coverage.
    pub color: Vec<u8>,
    /// RGBA: the surface direction (game space of the kind, each axis from
    /// -1 to 1 stored from 0 to 1) and the depth toward the camera (-1 at
    /// the far side of the sphere to 1 at the near side, stored 0 to 1).
    pub normal: Vec<u8>,
}

impl Atlas {
    pub fn side(&self) -> u32 {
        self.frames * self.frame_px
    }
}

/// Samples taken per pixel along each side, for the edges' smoothing.
const SUPER: u32 = 2;

/// One view's samples before they are averaged into pixels.
struct Samples {
    side: usize,
    depth: Vec<f32>,
    color: Vec<[f32; 3]>,
    normal: Vec<Vec3>,
}

/// Bakes `meshes` into an atlas of `frames` by `frames` views, each
/// `frame_px` pixels square, on all cores.
pub fn bake(
    meshes: &[BakeMesh],
    frames: u32,
    frame_px: u32,
    alpha_cut: f32,
) -> Result<Atlas, String> {
    let mut low = Vec3::splat(f32::MAX);
    let mut high = Vec3::splat(f32::MIN);
    for mesh in meshes {
        for &p in &mesh.positions {
            low = low.min(p);
            high = high.max(p);
        }
    }
    if low.x > high.x {
        return Err("the source has no triangles".into());
    }
    // The sphere sits on the pivot's vertical line, half way up the model,
    // so the trunk stays at the middle of every view.
    let centre = Vec3::new(0.0, 0.0, (low.z + high.z) * 0.5);
    let radius = meshes
        .iter()
        .flat_map(|m| m.positions.iter())
        .map(|p| p.distance(centre))
        .fold(0.0f32, f32::max)
        .max(0.01)
        * 1.01;
    let count = (frames * frames) as usize;
    let views = crate::wall_shape::on_all_cores(count, 1, |index| {
        let (i, j) = (index as u32 % frames, index as u32 / frames);
        view(
            meshes,
            view_dir(i, j, frames),
            centre,
            radius,
            frame_px,
            alpha_cut,
        )
    });
    let side = (frames * frame_px) as usize;
    let mut color = vec![0u8; side * side * 4];
    let mut normal = vec![0u8; side * side * 4];
    for (index, (c, n)) in views.into_iter().enumerate() {
        let (i, j) = (index % frames as usize, index / frames as usize);
        let px = frame_px as usize;
        for row in 0..px {
            let to = ((j * px + row) * side + i * px) * 4;
            let from = row * px * 4;
            color[to..to + px * 4].copy_from_slice(&c[from..from + px * 4]);
            normal[to..to + px * 4].copy_from_slice(&n[from..from + px * 4]);
        }
    }
    Ok(Atlas {
        frames,
        frame_px,
        radius_m: radius,
        centre_m: centre,
        low_m: low,
        high_m: high,
        color,
        normal,
    })
}

/// One view: its colour and its normal pictures, `frame_px` square.
fn view(
    meshes: &[BakeMesh],
    dir: Vec3,
    centre: Vec3,
    radius: f32,
    frame_px: u32,
    alpha_cut: f32,
) -> (Vec<u8>, Vec<u8>) {
    let side = (frame_px * SUPER) as usize;
    let mut samples = Samples {
        side,
        depth: vec![f32::MIN; side * side],
        color: vec![[0.0; 3]; side * side],
        normal: vec![Vec3::ZERO; side * side],
    };
    let (right, up) = frame_axes(dir);
    let to_screen = |p: Vec3| {
        let q = p - centre;
        Vec3::new(
            (q.dot(right) / radius * 0.5 + 0.5) * side as f32,
            (0.5 - q.dot(up) / radius * 0.5) * side as f32,
            q.dot(dir) / radius,
        )
    };
    for mesh in meshes {
        let screen: Vec<Vec3> = mesh.positions.iter().map(|&p| to_screen(p)).collect();
        for &[a, b, c] in mesh.indices.as_chunks::<3>().0 {
            let [a, b, c] = [a as usize, b as usize, c as usize];
            if a.max(b).max(c) >= screen.len() {
                continue;
            }
            raster(
                &mut samples,
                mesh,
                [a, b, c],
                [screen[a], screen[b], screen[c]],
                dir,
                alpha_cut,
            );
        }
    }
    resolve(&samples, frame_px)
}

/// Draws one triangle into `samples`, nearest wins.
fn raster(
    samples: &mut Samples,
    mesh: &BakeMesh,
    corners: [usize; 3],
    s: [Vec3; 3],
    dir: Vec3,
    alpha_cut: f32,
) {
    let area = (s[1].x - s[0].x) * (s[2].y - s[0].y) - (s[2].x - s[0].x) * (s[1].y - s[0].y);
    if area.abs() < 1e-9 {
        return;
    }
    let side = samples.side as f32;
    let min_x = s
        .iter()
        .map(|p| p.x)
        .fold(f32::MAX, f32::min)
        .floor()
        .max(0.0) as usize;
    let max_x = s
        .iter()
        .map(|p| p.x)
        .fold(f32::MIN, f32::max)
        .ceil()
        .min(side) as usize;
    let min_y = s
        .iter()
        .map(|p| p.y)
        .fold(f32::MAX, f32::min)
        .floor()
        .max(0.0) as usize;
    let max_y = s
        .iter()
        .map(|p| p.y)
        .fold(f32::MIN, f32::max)
        .ceil()
        .min(side) as usize;
    let attr = |list: &[[f32; 2]], w: [f32; 3]| {
        if list.len() <= corners.iter().copied().max().unwrap_or(0) {
            return None;
        }
        let [a, b, c] = corners.map(|i| list[i]);
        Some([
            a[0] * w[0] + b[0] * w[1] + c[0] * w[2],
            a[1] * w[0] + b[1] * w[1] + c[1] * w[2],
        ])
    };
    for y in min_y..max_y {
        for x in min_x..max_x {
            let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
            let edge = |a: Vec3, b: Vec3| (b.x - a.x) * (p.y - a.y) - (p.x - a.x) * (b.y - a.y);
            let w0 = edge(s[1], s[2]) / area;
            let w1 = edge(s[2], s[0]) / area;
            let w2 = edge(s[0], s[1]) / area;
            if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                continue;
            }
            let w = [w0, w1, w2];
            let depth = s[0].z * w0 + s[1].z * w1 + s[2].z * w2;
            let at = y * samples.side + x;
            if depth <= samples.depth[at] {
                continue;
            }
            let mut texel = [1.0f32; 4];
            if let (Some(texture), Some(uv)) = (&mesh.texture, attr(&mesh.uv1, w)) {
                texel = texture.sample(uv);
            }
            if mesh.cut_out && texel[3] < alpha_cut {
                continue;
            }
            let mut rgb = [texel[0], texel[1], texel[2]];
            if let (Some(lightmap), Some(uv)) = (&mesh.lightmap, attr(&mesh.uv2, w)) {
                let light = lightmap.sample(uv);
                rgb = std::array::from_fn(|i| (rgb[i] * light[i]).min(1.0));
            }
            let mut normal = if mesh.normals.len() > corners.iter().copied().max().unwrap_or(0) {
                let [a, b, c] = corners.map(|i| mesh.normals[i]);
                (a * w0 + b * w1 + c * w2).normalize_or(dir)
            } else {
                dir
            };
            // A card is seen from both sides, so it faces the camera.
            if normal.dot(dir) < 0.0 {
                normal = -normal;
            }
            samples.depth[at] = depth;
            samples.color[at] = rgb;
            samples.normal[at] = normal;
        }
    }
}

/// The samples averaged into pixels, and the empty pixels' colour, surface
/// direction and depth filled in from their covered neighbours, so the
/// card's filtering never brings in black at the model's outline.
fn resolve(samples: &Samples, frame_px: u32) -> (Vec<u8>, Vec<u8>) {
    let px = frame_px as usize;
    let mut cover = vec![0.0f32; px * px];
    let mut rgb = vec![[0.0f32; 3]; px * px];
    let mut normal = vec![Vec3::ZERO; px * px];
    let mut depth = vec![f32::MIN; px * px];
    for y in 0..px {
        for x in 0..px {
            let mut hits = 0u32;
            let at = y * px + x;
            for sy in 0..SUPER as usize {
                for sx in 0..SUPER as usize {
                    let s = (y * SUPER as usize + sy) * samples.side + x * SUPER as usize + sx;
                    if samples.depth[s] == f32::MIN {
                        continue;
                    }
                    hits += 1;
                    for (c, v) in rgb[at].iter_mut().zip(samples.color[s]) {
                        *c += v;
                    }
                    normal[at] += samples.normal[s];
                    depth[at] = depth[at].max(samples.depth[s]);
                }
            }
            if hits > 0 {
                cover[at] = hits as f32 / (SUPER * SUPER) as f32;
                rgb[at] = rgb[at].map(|c| c / hits as f32);
                normal[at] = normal[at].normalize_or(Vec3::Z);
            }
        }
    }
    let mut known: Vec<bool> = cover.iter().map(|&c| c > 0.0).collect();
    for _ in 0..8 {
        let was = known.clone();
        let mut grown = false;
        for y in 0..px {
            for x in 0..px {
                let at = y * px + x;
                if was[at] {
                    continue;
                }
                let (mut sum, mut n, mut d, mut hits) = ([0.0f32; 3], Vec3::ZERO, 0.0f32, 0u32);
                for (dx, dy) in [
                    (-1i32, 0i32),
                    (1, 0),
                    (0, -1),
                    (0, 1),
                    (-1, -1),
                    (1, -1),
                    (-1, 1),
                    (1, 1),
                ] {
                    let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                    if nx < 0 || ny < 0 || nx >= px as i32 || ny >= px as i32 {
                        continue;
                    }
                    let near = ny as usize * px + nx as usize;
                    if was[near] {
                        for (s, v) in sum.iter_mut().zip(rgb[near]) {
                            *s += v;
                        }
                        n += normal[near];
                        d += depth[near];
                        hits += 1;
                    }
                }
                if hits > 0 {
                    rgb[at] = sum.map(|s| s / hits as f32);
                    normal[at] = n.normalize_or(Vec3::Z);
                    depth[at] = d / hits as f32;
                    known[at] = true;
                    grown = true;
                }
            }
        }
        if !grown {
            break;
        }
    }
    let covered: Vec<usize> = (0..px * px).filter(|&i| known[i]).collect();
    let (mean_rgb, mean_n) = if covered.is_empty() {
        ([0.0; 3], Vec3::Z)
    } else {
        let mut sum = [0.0f32; 3];
        let mut n = Vec3::ZERO;
        for &i in &covered {
            for (s, v) in sum.iter_mut().zip(rgb[i]) {
                *s += v;
            }
            n += normal[i];
        }
        (
            sum.map(|s| s / covered.len() as f32),
            n.normalize_or(Vec3::Z),
        )
    };
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    let mut color_out = vec![0u8; px * px * 4];
    let mut normal_out = vec![0u8; px * px * 4];
    for i in 0..px * px {
        let (c, n, d) = if known[i] {
            (rgb[i], normal[i], depth[i])
        } else {
            (mean_rgb, mean_n, 0.0)
        };
        color_out[i * 4..i * 4 + 4].copy_from_slice(&[
            byte(c[0]),
            byte(c[1]),
            byte(c[2]),
            byte(cover[i]),
        ]);
        normal_out[i * 4..i * 4 + 4].copy_from_slice(&[
            byte(n.x * 0.5 + 0.5),
            byte(n.y * 0.5 + 0.5),
            byte(n.z * 0.5 + 0.5),
            byte(d * 0.5 + 0.5),
        ]);
    }
    (color_out, normal_out)
}

/// A loaded bake of a kind, ready to draw.
#[derive(Clone, Debug)]
pub struct Loaded {
    pub info: BakeInfo,
    pub color: Picture,
    pub normal: Picture,
}

/// Reads the bake of the kind `kind` from the mod folder that holds its
/// kind file, when it is there and fresh. `mods` are the profile's mod
/// folders in load order and `area` the area that draws it, for the log's
/// command. The error says why the kind is not drawn and how to bake it.
pub fn load(kind: &KindFile, mods: &[&Path], area: &str) -> Result<Loaded, String> {
    let name = &kind.kind.name;
    let again = bake_again(area, name);
    let bake_file = bake_file_in(&kind.root, name);
    let text = std::fs::read_to_string(&bake_file)
        .map_err(|_| format!("the kind {name} has no bake; run `{again}`"))?;
    let info = BakeInfo::parse(&text)
        .map_err(|why| format!("{}: {why}; run `{again}`", bake_file.display()))?;
    if info.format != FORMAT {
        return Err(format!(
            "the bake of {name} is of the format `{}`, not `{FORMAT}`; run `{again}`",
            info.format
        ));
    }
    let now = source_prints(kind, mods, &info.textures);
    let changed = changes(&info.sources, &now);
    if !changed.is_empty() {
        return Err(format!(
            "the bake of {name} is stale ({}), so it is not drawn; run `{again}`",
            changed.join(", ")
        ));
    }
    let read = |path: PathBuf| -> Result<Picture, String> {
        let image = image::open(&path)
            .map_err(|e| format!("{}: {e}; run `{again}`", path.display()))?
            .to_rgba8();
        Ok(Picture {
            width: image.width(),
            height: image.height(),
            rgba: image.into_raw(),
        })
    };
    let color = read(color_file_in(&kind.root, name))?;
    let normal = read(normal_file_in(&kind.root, name))?;
    let side = info.frames * info.frame_px;
    if color.width != side || color.height != side || normal.width != side || normal.height != side
    {
        return Err(format!(
            "the pictures of {name} are not {side} pixels square; run `{again}`"
        ));
    }
    Ok(Loaded {
        info,
        color,
        normal,
    })
}

/// Writes an atlas and its numbers into the mod folder `root`.
pub fn write(
    root: &Path,
    kind: &str,
    atlas: &Atlas,
    info: &BakeInfo,
) -> Result<Vec<PathBuf>, String> {
    let folder = root.join(FOLDER);
    std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let side = atlas.side();
    let mut written = Vec::new();
    for (path, bytes) in [
        (color_file_in(root, kind), &atlas.color),
        (normal_file_in(root, kind), &atlas.normal),
    ] {
        let fresh = path.with_extension("png.new");
        image::save_buffer_with_format(
            &fresh,
            bytes,
            side,
            side,
            image::ColorType::Rgba8,
            image::ImageFormat::Png,
        )
        .map_err(|e| format!("{}: {e}", fresh.display()))?;
        std::fs::rename(&fresh, &path).map_err(|e| format!("{}: {e}", path.display()))?;
        written.push(path);
    }
    let path = bake_file_in(root, kind);
    let fresh = path.with_extension("toml.new");
    std::fs::write(&fresh, info.text()?).map_err(|e| format!("{}: {e}", fresh.display()))?;
    std::fs::rename(&fresh, &path).map_err(|e| format!("{}: {e}", path.display()))?;
    written.push(path);
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hemi_round_trip() {
        for i in 0..9 {
            for j in 0..9 {
                let uv = Vec2::new(i as f32 / 4.0 - 1.0, j as f32 / 4.0 - 1.0);
                let back = hemi_uv(hemi_dir(uv));
                assert!(back.distance(uv) < 1e-4, "{uv} came back as {back}");
            }
        }
        assert!(hemi_dir(Vec2::ZERO).distance(Vec3::Z) < 1e-6);
    }

    #[test]
    fn a_square_bakes_into_the_view_that_faces_it() {
        let quad = BakeMesh {
            positions: vec![
                Vec3::new(-1.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 2.0),
                Vec3::new(-1.0, 0.0, 2.0),
            ],
            normals: vec![Vec3::NEG_Y; 4],
            uv1: vec![[0.0; 2]; 4],
            indices: vec![0, 1, 2, 0, 2, 3],
            ..Default::default()
        };
        let atlas = bake(&[quad], 3, 16, ALPHA_CUT).unwrap();
        assert_eq!(atlas.side(), 48);
        // The middle view looks straight down, onto the square's edge.
        let at = |x: usize, y: usize| atlas.color[(y * 48 + x) * 4 + 3];
        assert_eq!(at(24, 24), 0);
        // The view from -Y at the horizon sees the square whole.
        let (i, j) = (0..3u32)
            .flat_map(|i| (0..3u32).map(move |j| (i, j)))
            .min_by(|a, b| {
                let d = |(i, j)| view_dir(i, j, 3).distance(Vec3::NEG_Y);
                d(*a).total_cmp(&d(*b))
            })
            .unwrap();
        assert!(view_dir(i, j, 3).distance(Vec3::NEG_Y) < 1e-4);
        let (x, y) = (i as usize * 16 + 8, j as usize * 16 + 8);
        assert_eq!(at(x, y), 255);
        let n = atlas.normal[(y * 48 + x) * 4 + 1];
        assert!(n < 10, "the square's normal faces -Y, got {n}");
    }

    #[test]
    fn a_changed_source_is_named() {
        let a = vec![Print {
            what: "the kind file".into(),
            print: "1".into(),
        }];
        let b = vec![
            Print {
                what: "the kind file".into(),
                print: "2".into(),
            },
            Print {
                what: "the room part rooms/r/trunks.glb".into(),
                print: "3".into(),
            },
        ];
        let changed = changes(&a, &b);
        assert_eq!(
            changed,
            vec![
                "the kind file changed",
                "the room part rooms/r/trunks.glb is new"
            ]
        );
        assert!(changes(&b, &b).is_empty());
    }
}
