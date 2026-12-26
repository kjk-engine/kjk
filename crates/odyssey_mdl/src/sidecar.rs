//! `.kjkmdl.toml` sidecar metadata codec built on `toml_edit`.
//!
//! Stores Odyssey-specific model metadata that glTF 2.0 does not carry natively:
//! model classification & supermodel chain, explicit node ordering & empty hook
//! preservation, mesh shader/material flags, dangly spring parameters & procedural
//! curved-rim config, animation event tables, and optional integrated `.tpc`
//! texture compilation targets.

use std::fmt::Write as _;

use fmt_odyssey::mdl_write::GameTarget;
use toml_edit::{Document, Item, Table, Value};

use crate::coord::{narrow, wide};
use crate::limits::MAX_NODES;
use crate::shapes::{self, Form, MAX_SHAPES, ShapeMeta, USUAL_SIDES};

/// What is wrong with a sidecar, and the line where kjk found it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SidecarError {
    pub line: Option<usize>,
    pub why: String,
}

impl SidecarError {
    /// The error `why` at the byte `at` of `text`.
    fn at(text: &str, at: Option<usize>, why: impl Into<String>) -> SidecarError {
        let before = |at: usize| text.as_bytes().iter().take(at).filter(|&&b| b == b'\n');
        SidecarError {
            line: at.map(|at| before(at).count() + 1),
            why: why.into(),
        }
    }
}

impl<T: Into<String>> From<T> for SidecarError {
    fn from(why: T) -> SidecarError {
        SidecarError {
            line: None,
            why: why.into(),
        }
    }
}

impl std::fmt::Display for SidecarError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.line {
            Some(line) => write!(f, "line {line}: {}", self.why),
            None => f.write_str(&self.why),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Sidecar {
    pub model: ModelMeta,
    pub lod: Option<LodMeta>,
    pub nodes: Vec<NodeMeta>,
    pub meshes: Vec<MeshMeta>,
    pub blades: Vec<BladeMeta>,
    pub points: Vec<PointMeta>,
    /// The shapes of a model that has no `.glb` (a mod's sidecar only).
    pub shapes: Vec<ShapeMeta>,
    pub animations: Vec<AnimMeta>,
    pub textures: Vec<TextureMeta>,
}

/// Optional `[lod]` overrides controlling `kjk mdl pack --lods`.
#[derive(Debug, Clone, Default)]
pub struct LodMeta {
    pub lod1_ratio: Option<f32>,
    pub lod2_ratio: Option<f32>,
    pub lod1_name: Option<String>,
    pub lod2_name: Option<String>,
    pub head_mode: Option<bool>,
    pub lod2_keep_dangly: Option<bool>,
    /// More bones whose vertices LOD simplification never removes, beside the face's own
    /// (`mesh_ops::FACIAL_LOCK_BONES`).
    pub lock_bones: Vec<String>,
}
/// One blade of a lightsaber's hilt (`[[blades]]`). A blade has no mesh in
/// the `.glb`. kjk draws it from its place, its direction, its length and
/// its texture.
#[derive(Debug, Clone)]
pub struct BladeMeta {
    /// The name of the blade's node in the model.
    pub name: String,
    /// Where the blade leaves the hilt, in metres.
    pub start: [f32; 3],
    /// Which way the blade points, with length 1.
    pub direction: [f32; 3],
    /// How long the blade is, in metres.
    pub length: f32,
    /// The texture that names the blade's colour, such as `w_lsabrered01`.
    pub texture: String,
}

/// A place on a model that the game finds by its name (`[[points]]`). A shot
/// leaves a blaster at the point `bullethook`.
#[derive(Debug, Clone)]
pub struct PointMeta {
    /// The name of the point's node in the model.
    pub name: String,
    /// Where it is, in metres.
    pub at: [f32; 3],
}

/// The most points one model may have.
pub const MAX_POINTS: usize = 64;
/// The most blades one hilt may have.
pub const MAX_BLADES: usize = 16;
/// The shortest and the longest blade, in metres.
pub const BLADE_LENGTHS: std::ops::RangeInclusive<f32> = 0.05..=10.0;

#[derive(Debug, Clone)]
pub struct ModelMeta {
    pub name: String,
    pub supermodel: Option<String>,
    pub classification: u8,
    pub subclassification: u8,
    pub affected_by_fog: bool,
    pub game: GameTarget,
    pub anim_scale: f32,
}

#[derive(Debug, Clone)]
pub struct NodeMeta {
    pub name: String,
    pub parent: Option<String>,
    pub number: u16,
    pub animated: bool,
    pub position: [f32; 3],
    /// KOTOR `(w, x, y, z)`.
    pub orientation: [f32; 4],
    /// When `true`, `--preserve-skeleton` applies this node's GLB/sidecar transform instead of
    /// inheriting the reference skeleton transform verbatim (while still preserving `animated`,
    /// hooks, lights, and reference animations).
    pub override_transform: bool,
    pub light: Option<LightMeta>,
}

#[derive(Debug, Clone)]
pub struct LightMeta {
    pub flare_radius: f32,
    pub priority: u32,
    pub ambient_only: bool,
    pub dynamic_type: u32,
    pub affect_dynamic: bool,
    pub shadow: bool,
    pub flare: bool,
    pub fading: bool,
    pub color: [f32; 3],
    pub radius: f32,
    pub multiplier: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeshKind {
    Trimesh,
    Skin,
    Dangly,
    Saber,
}

impl MeshKind {
    pub fn as_str(self) -> &'static str {
        match self {
            MeshKind::Trimesh => "trimesh",
            MeshKind::Skin => "skin",
            MeshKind::Dangly => "dangly",
            MeshKind::Saber => "saber",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "trimesh" | "mesh" => Ok(MeshKind::Trimesh),
            "skin" | "skinmesh" => Ok(MeshKind::Skin),
            "dangly" | "danglymesh" => Ok(MeshKind::Dangly),
            "saber" | "lightsaber" => Ok(MeshKind::Saber),
            other => Err(format!("unknown mesh kind {other:?}")),
        }
    }
}

/// How much of the light a mesh takes when its sidecar does not say: all of
/// it. Almost every mesh of the original games has this value for both
/// `ambient` and `diffuse`.
pub const FULL_LIGHT: [f32; 3] = [1.0; 3];

#[derive(Debug, Clone)]
pub struct MeshMeta {
    pub node: String,
    pub kind: MeshKind,
    /// Optional explicit parent node name override (honored even under `--preserve-skeleton`,
    /// preserving the node's exact world rest transform).
    pub reparent: Option<String>,
    pub bitmap: String,
    pub lightmap: String,
    pub render: bool,
    pub shadow: bool,
    pub lightmapped: bool,
    pub beaming: bool,
    pub background: bool,
    pub rotate_texture: bool,
    pub transparency_hint: u32,
    pub tangentspace: bool,
    pub diffuse: [f32; 3],
    pub ambient: [f32; 3],
    pub shininess: f32,
    pub alpha: f32,
    pub self_illum: [f32; 3],
    pub backface_offset: Option<f32>,
    /// The box of a lightsaber blade's mesh (`kind = "saber"`): its lowest
    /// corner and its highest corner. kjk reads the blade's length from it.
    pub blade_box: Option<[f32; 6]>,
    pub dangly: Option<DanglyMeta>,
}

#[derive(Debug, Clone)]
pub struct DanglyMeta {
    pub displacement: f32,
    pub tightness: f32,
    pub period: f32,
    pub curved_rim: Option<CurvedRimMeta>,
}

#[derive(Debug, Clone)]
pub struct CurvedRimMeta {
    /// Width axis (`"x"`, `"y"`, or `"z"`), typically `"x"` (front/back flaps) or `"y"` (side/thigh flaps).
    pub width_axis: char,
    /// Distance below the smoothed world-Z top rim held rigidly pinned (`0.0`, metres, default `0.012`).
    pub pin_rim_m: f32,
    /// Fraction of hanging span over which freedom ramps smoothly using C² quintic `smootherstep`.
    pub ramp_frac: f32,
    /// Maximum freedom fraction (`0.0..=1.0`, default `0.94`; maps to Odyssey constraint `255 * (1 - freedom)`).
    pub max_freedom: f32,
    /// Welded connected components with fewer than this many vertices stay rigidly pinned (`0.0`, default `20`).
    pub min_comp_verts: usize,
}

#[derive(Debug, Clone)]
pub struct AnimMeta {
    pub name: String,
    pub length: f32,
    pub transition: f32,
    pub root_name: String,
    pub events: Vec<(f32, String)>,
}

#[derive(Debug, Clone)]
pub struct TextureMeta {
    pub source: String,
    pub output: Option<String>,
    pub format: String,
    pub mipmaps: bool,
    pub normal_map: bool,
    pub txi: Option<String>,
    pub txi_file: Option<String>,
}

pub fn classification_name(code: u8) -> &'static str {
    match code {
        0 => "other",
        1 => "effect",
        2 => "tile",
        4 => "character",
        8 => "door",
        16 => "lightsaber",
        32 => "placeable",
        64 => "flyer",
        _ => "other",
    }
}

pub fn parse_classification(raw: &str) -> Result<u8, String> {
    if let Ok(n) = raw.trim().parse::<u8>() {
        return Ok(n);
    }
    match raw.trim().to_ascii_lowercase().as_str() {
        "other" => Ok(0),
        "effect" => Ok(1),
        "tile" => Ok(2),
        "character" => Ok(4),
        "door" => Ok(8),
        "lightsaber" | "saber" => Ok(16),
        "placeable" => Ok(32),
        "flyer" => Ok(64),
        other => Err(format!("unknown classification {other:?}")),
    }
}

pub fn parse_game(raw: &str) -> Result<GameTarget, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "k1" | "kotor1" => Ok(GameTarget::Kotor1),
        "tsl" | "k2" | "kotor2" => Ok(GameTarget::Kotor2),
        other => Err(format!(
            "unknown game target {other:?} (expected k1 or tsl)"
        )),
    }
}

pub fn game_str(game: GameTarget) -> &'static str {
    match game {
        GameTarget::Kotor1 => "k1",
        GameTarget::Kotor2 => "tsl",
    }
}

impl Sidecar {
    /// Serializes this sidecar into clean, readable TOML.
    pub fn to_toml(&self) -> String {
        let mut s = String::new();
        let _ = writeln!(s, "[model]");
        let _ = writeln!(s, "name = {}", quote(&self.model.name));
        if let Some(sup) = &self.model.supermodel {
            let _ = writeln!(s, "supermodel = {}", quote(sup));
        }
        let _ = writeln!(
            s,
            "classification = {}",
            quote(classification_name(self.model.classification))
        );
        if self.model.subclassification != 0 {
            let _ = writeln!(s, "subclassification = {}", self.model.subclassification);
        }
        let _ = writeln!(s, "affected_by_fog = {}", self.model.affected_by_fog);
        let _ = writeln!(s, "game = {}", quote(game_str(self.model.game)));
        let _ = writeln!(s, "anim_scale = {}", fmt_f32(self.model.anim_scale));

        if let Some(lod) = &self.lod {
            let _ = writeln!(s);
            let _ = writeln!(s, "[lod]");
            if let Some(r) = lod.lod1_ratio {
                let _ = writeln!(s, "lod1_ratio = {}", fmt_f32(r));
            }
            if let Some(r) = lod.lod2_ratio {
                let _ = writeln!(s, "lod2_ratio = {}", fmt_f32(r));
            }
            if let Some(n) = &lod.lod1_name {
                let _ = writeln!(s, "lod1_name = {}", quote(n));
            }
            if let Some(n) = &lod.lod2_name {
                let _ = writeln!(s, "lod2_name = {}", quote(n));
            }
            if let Some(h) = lod.head_mode {
                let _ = writeln!(s, "head_mode = {h}");
            }
            if let Some(k) = lod.lod2_keep_dangly {
                let _ = writeln!(s, "lod2_keep_dangly = {k}");
            }
            if !lod.lock_bones.is_empty() {
                let names: Vec<String> = lod.lock_bones.iter().map(|name| quote(name)).collect();
                let _ = writeln!(s, "lock_bones = [{}]", names.join(", "));
            }
        }

        for mesh in &self.meshes {
            let _ = writeln!(s);
            let _ = writeln!(s, "[[meshes]]");
            let _ = writeln!(s, "node = {}", quote(&mesh.node));
            let _ = writeln!(s, "kind = {}", quote(mesh.kind.as_str()));
            if let Some(reparent) = &mesh.reparent {
                let _ = writeln!(s, "reparent = {}", quote(reparent));
            }
            let _ = writeln!(s, "bitmap = {}", quote(&mesh.bitmap));
            if !mesh.lightmap.is_empty() {
                let _ = writeln!(s, "lightmap = {}", quote(&mesh.lightmap));
            }
            let _ = writeln!(s, "render = {}", mesh.render);
            let _ = writeln!(s, "shadow = {}", mesh.shadow);
            if mesh.lightmapped {
                let _ = writeln!(s, "lightmapped = true");
            }
            if mesh.beaming {
                let _ = writeln!(s, "beaming = true");
            }
            if mesh.background {
                let _ = writeln!(s, "background = true");
            }
            if mesh.rotate_texture {
                let _ = writeln!(s, "rotate_texture = true");
            }
            if mesh.transparency_hint != 0 {
                let _ = writeln!(s, "transparency_hint = {}", mesh.transparency_hint);
            }
            let _ = writeln!(s, "tangentspace = {}", mesh.tangentspace);
            let _ = writeln!(s, "diffuse = {}", fmt_arr(mesh.diffuse));
            let _ = writeln!(s, "ambient = {}", fmt_arr(mesh.ambient));
            let _ = writeln!(s, "shininess = {}", fmt_f32(mesh.shininess));
            if (mesh.alpha - 1.0).abs() > 1e-5 {
                let _ = writeln!(s, "alpha = {}", fmt_f32(mesh.alpha));
            }
            if mesh.self_illum.iter().any(|v| v.abs() > 1e-5) {
                let _ = writeln!(s, "self_illum = {}", fmt_arr(mesh.self_illum));
            }
            if let Some(corners) = mesh.blade_box {
                let _ = writeln!(s, "box = {}", fmt_arr(corners));
            }
            if let Some(off) = mesh.backface_offset {
                let _ = writeln!(s, "backface_offset = {}", fmt_f32(off));
            }
            if let Some(d) = &mesh.dangly {
                let _ = writeln!(
                    s,
                    "dangly = {{ displacement = {}, tightness = {}, period = {} }}",
                    fmt_f32(d.displacement),
                    fmt_f32(d.tightness),
                    fmt_f32(d.period)
                );
                if let Some(rim) = &d.curved_rim {
                    if rim.min_comp_verts == 20 {
                        let _ = writeln!(
                            s,
                            "dangly_curved_rim = {{ width_axis = {}, pin_rim_m = {}, ramp_frac = {}, max_freedom = {} }}",
                            quote(&rim.width_axis.to_string()),
                            fmt_f32(rim.pin_rim_m),
                            fmt_f32(rim.ramp_frac),
                            fmt_f32(rim.max_freedom)
                        );
                    } else {
                        let _ = writeln!(
                            s,
                            "dangly_curved_rim = {{ width_axis = {}, pin_rim_m = {}, ramp_frac = {}, max_freedom = {}, min_comp_verts = {} }}",
                            quote(&rim.width_axis.to_string()),
                            fmt_f32(rim.pin_rim_m),
                            fmt_f32(rim.ramp_frac),
                            fmt_f32(rim.max_freedom),
                            rim.min_comp_verts
                        );
                    }
                }
            }
        }

        for blade in &self.blades {
            let _ = writeln!(s);
            let _ = writeln!(s, "[[blades]]");
            let _ = writeln!(s, "name = {}", quote(&blade.name));
            let _ = writeln!(s, "start = {}", fmt_arr(blade.start));
            let _ = writeln!(s, "direction = {}", fmt_arr(blade.direction));
            let _ = writeln!(s, "length = {}", fmt_f32(blade.length));
            let _ = writeln!(s, "texture = {}", quote(&blade.texture));
        }

        for point in &self.points {
            let _ = writeln!(s);
            let _ = writeln!(s, "[[points]]");
            let _ = writeln!(s, "name = {}", quote(&point.name));
            let _ = writeln!(s, "at = {}", fmt_arr(point.at));
        }

        for node in &self.nodes {
            let _ = writeln!(s);
            let _ = writeln!(s, "[[nodes]]");
            let _ = writeln!(s, "name = {}", quote(&node.name));
            if let Some(parent) = &node.parent {
                let _ = writeln!(s, "parent = {}", quote(parent));
            }
            let _ = writeln!(s, "number = {}", node.number);
            let _ = writeln!(s, "animated = {}", node.animated);
            if node.override_transform {
                let _ = writeln!(s, "override_transform = true");
            }
            let _ = writeln!(s, "position = {}", fmt_arr(node.position));
            let _ = writeln!(s, "orientation = {}", fmt_arr(node.orientation));
            if let Some(l) = &node.light {
                let _ = writeln!(
                    s,
                    "light = {{ flare_radius = {}, priority = {}, ambient_only = {}, dynamic_type = {}, affect_dynamic = {}, shadow = {}, flare = {}, fading = {}, color = {}, radius = {}, multiplier = {} }}",
                    fmt_f32(l.flare_radius),
                    l.priority,
                    l.ambient_only,
                    l.dynamic_type,
                    l.affect_dynamic,
                    l.shadow,
                    l.flare,
                    l.fading,
                    fmt_arr(l.color),
                    fmt_f32(l.radius),
                    fmt_f32(l.multiplier),
                );
            }
        }

        for anim in &self.animations {
            let _ = writeln!(s);
            let _ = writeln!(s, "[[animations]]");
            let _ = writeln!(s, "name = {}", quote(&anim.name));
            let _ = writeln!(s, "length = {}", fmt_f32(anim.length));
            let _ = writeln!(s, "transition = {}", fmt_f32(anim.transition));
            let _ = writeln!(s, "root_name = {}", quote(&anim.root_name));
            if !anim.events.is_empty() {
                let _ = write!(s, "events = [");
                for (i, (time, ev)) in anim.events.iter().enumerate() {
                    if i > 0 {
                        let _ = write!(s, ", ");
                    }
                    let _ = write!(s, "{{ time = {}, name = {} }}", fmt_f32(*time), quote(ev));
                }
                let _ = writeln!(s, "]");
            }
        }

        for tex in &self.textures {
            let _ = writeln!(s);
            let _ = writeln!(s, "[[textures]]");
            let _ = writeln!(s, "source = {}", quote(&tex.source));
            if let Some(out) = &tex.output {
                let _ = writeln!(s, "output = {}", quote(out));
            }
            let _ = writeln!(s, "format = {}", quote(&tex.format));
            let _ = writeln!(s, "mipmaps = {}", tex.mipmaps);
            let _ = writeln!(s, "normal_map = {}", tex.normal_map);
            if let Some(txi) = &tex.txi {
                let _ = writeln!(s, "txi = {}", quote(txi));
            }
            if let Some(txi_file) = &tex.txi_file {
                let _ = writeln!(s, "txi_file = {}", quote(txi_file));
            }
        }

        s
    }

    /// Parses a `.kjkmdl.toml` sidecar file.
    pub fn from_toml(text: &str) -> Result<Self, String> {
        let doc = parse_document(text).map_err(|e| format!("parsing sidecar TOML: {e}"))?;
        let model_tbl = doc
            .get("model")
            .and_then(Item::as_table)
            .ok_or("sidecar missing [model] table")?;
        let name = req_str(model_tbl, "name")?;
        Self::from_document(&doc, model_tbl, name).map_err(|e| e.to_string())
    }

    /// Parses the `.kjkmdl.toml` beside the model `stem` of a mod for `game`.
    /// The file's own name is the model's name and the mod's `mod.toml` names
    /// the game, so `[model]` can be left out. A key that kjk does not know is
    /// an error, because it is most often a typing mistake.
    pub fn for_mod(text: &str, stem: &str, game: GameTarget) -> Result<Self, SidecarError> {
        let doc = parse_document(text)?;
        check_keys(&doc)?;
        let mut none = Table::new();
        none.insert("classification", toml_edit::value("other"));
        let model_tbl = match doc.get("model") {
            Some(item) => item.as_table().ok_or("[model] must be a table")?,
            None => &none,
        };
        let name = opt_str(model_tbl, "name").unwrap_or_else(|| stem.to_string());
        if !name.eq_ignore_ascii_case(stem) {
            let why = format!(
                "[model].name is {name:?}, but the file's own name is the model's name. \
                 Take the name out, or name the file {name}.kjkmdl.toml"
            );
            return Err(at_key(&doc, model_tbl, "name", why));
        }
        let mut sidecar = Self::from_document(&doc, model_tbl, stem.to_string())?;
        if opt_str(model_tbl, "game").is_some() && sidecar.model.game != game {
            let why = format!(
                "[model].game is {:?}, but the mod is for {:?}. Take the game out",
                game_str(sidecar.model.game),
                game_str(game)
            );
            return Err(at_key(&doc, model_tbl, "game", why));
        }
        sidecar.model.game = game;
        if model_tbl.get("classification").is_none() {
            sidecar.model.classification = 0;
        }
        if !sidecar.textures.is_empty() {
            let why = "[[textures]] is not used in a mod. Put each picture into the mod's textures folder";
            return Err(at_key(&doc, doc.as_table(), "textures", why));
        }
        if let [first, others @ ..] = sidecar.blades.as_slice()
            && let Some(at) = others
                .iter()
                .position(|blade| blade.texture != first.texture)
        {
            let why = format!(
                "[[blades]] number {} has the texture {:?} and the first blade has {:?}. The game \
                 draws every blade of a hilt in one colour, so use the same texture for all of them",
                at + 2,
                others[at].texture,
                first.texture
            );
            return Err(at_blade(&doc, at + 1, "texture", why));
        }
        if let Some((at, why)) = misplaced_blade(&sidecar.blades) {
            return Err(at_blade(&doc, at, "direction", why));
        }
        Ok(sidecar)
    }

    /// The sidecar of a model that has no `.kjkmdl.toml`: a model that does
    /// not move, with the mesh and the material names of its `.glb`.
    pub fn plain(name: &str, game: GameTarget) -> Self {
        Sidecar {
            model: ModelMeta {
                name: name.to_string(),
                supermodel: None,
                classification: 0,
                subclassification: 0,
                affected_by_fog: true,
                game,
                anim_scale: 1.0,
            },
            lod: None,
            nodes: Vec::new(),
            meshes: Vec::new(),
            blades: Vec::new(),
            points: Vec::new(),
            shapes: Vec::new(),
            animations: Vec::new(),
            textures: Vec::new(),
        }
    }

    fn from_document(
        doc: &Document<&str>,
        model_tbl: &Table,
        name: String,
    ) -> Result<Self, SidecarError> {
        let supermodel = opt_str(model_tbl, "supermodel")
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("null"));
        let classification = match model_tbl.get("classification") {
            Some(Item::Value(Value::String(s))) => parse_classification(s.value())?,
            Some(Item::Value(Value::Integer(i))) => u8::try_from(*i.value())
                .map_err(|_| "classification out of u8 range".to_string())?,
            None => 4, // Character default
            _ => return Err("invalid [model].classification".into()),
        };
        let subclassification = opt_i64(model_tbl, "subclassification").unwrap_or(0) as u8;
        let affected_by_fog = opt_bool(model_tbl, "affected_by_fog").unwrap_or(true);
        let game = match opt_str(model_tbl, "game") {
            Some(g) => parse_game(&g)?,
            None => GameTarget::Kotor1,
        };
        let anim_scale = opt_f32(model_tbl, "anim_scale").unwrap_or(1.0);
        let model = ModelMeta {
            name,
            supermodel,
            classification,
            subclassification,
            affected_by_fog,
            game,
            anim_scale,
        };

        let lod = (doc.get("lod").and_then(Item::as_table)).map(parse_lod_table);

        Ok(Sidecar {
            model,
            lod,
            nodes: tables(doc, "nodes", MAX_NODES, |tbl, _| parse_node_table(tbl))?,
            meshes: tables(doc, "meshes", MAX_NODES, |tbl, _| parse_mesh_table(tbl))?,
            blades: tables(doc, "blades", MAX_BLADES, parse_blade_table)?,
            points: tables(doc, "points", MAX_POINTS, |tbl, _| parse_point_table(tbl))?,
            shapes: tables(doc, "shapes", MAX_SHAPES, parse_shape_table)?,
            animations: tables(doc, "animations", MAX_NODES, |tbl, _| parse_anim_table(tbl))?,
            textures: tables(doc, "textures", MAX_NODES, |tbl, _| {
                parse_texture_table(tbl)
            })?,
        })
    }
}

fn parse_lod_table(tbl: &Table) -> LodMeta {
    let names = tbl.get("lock_bones").and_then(Item::as_array);
    LodMeta {
        lod1_ratio: opt_f32(tbl, "lod1_ratio"),
        lod2_ratio: opt_f32(tbl, "lod2_ratio"),
        lod1_name: opt_str(tbl, "lod1_name").filter(|s| !s.is_empty()),
        lod2_name: opt_str(tbl, "lod2_name").filter(|s| !s.is_empty()),
        head_mode: opt_bool(tbl, "head_mode"),
        lod2_keep_dangly: opt_bool(tbl, "lod2_keep_dangly"),
        lock_bones: (names.iter().flat_map(|names| names.iter()))
            .filter_map(|name| Some(name.as_str()?.to_string()))
            .collect(),
    }
}

fn parse_document(text: &str) -> Result<Document<&str>, SidecarError> {
    Document::parse(text).map_err(|error| {
        let at = error.span().map(|span| span.start);
        SidecarError::at(text, at, error.message().trim())
    })
}

/// The error `why` on the line of the key `key` of `table`.
fn at_key(doc: &Document<&str>, table: &Table, key: &str, why: impl Into<String>) -> SidecarError {
    let of_key = table.key(key).and_then(|key| key.span());
    let of_value = || table.get(key).and_then(Item::span);
    let at = of_key.or_else(of_value).map(|span| span.start);
    SidecarError::at(doc.raw(), at, why)
}

/// The error `why` about the key `key` of the blade at the place `at`.
fn at_blade(doc: &Document<&str>, at: usize, key: &str, why: String) -> SidecarError {
    let blades = doc.get("blades").and_then(Item::as_array_of_tables);
    match blades.and_then(|blades| blades.get(at)) {
        Some(table) => at_key(doc, table, key, why),
        None => why.into(),
    }
}

/// The first blade that the game would not draw where the sidecar says, and
/// why. The game lights one main blade above the hand and one below it. A
/// main blade points at most 45 degrees away from the hilt's own line, which
/// is the Z axis. Every other blade is a side blade.
fn misplaced_blade(blades: &[BladeMeta]) -> Option<(usize, String)> {
    const EXAMPLE: &str = "A side blade points more than 45 degrees away from the Z axis, such as \
                           [0.0, 1.0, 0.0]";
    let is_main = |blade: &BladeMeta| blade.direction[2].abs() >= std::f32::consts::FRAC_1_SQRT_2;
    if !blades.is_empty() && !blades.iter().any(is_main) {
        let why = "no blade of the hilt is a main blade. The game lights a hilt only when one of \
                   its blades points along the Z axis or at most 45 degrees away from it. Leave \
                   direction out for a blade that points straight up";
        return Some((0, why.into()));
    }
    // The number of the main blade above the hand and of the one below it.
    let mut mains = [None; 2];
    for (at, blade) in blades
        .iter()
        .enumerate()
        .filter(|(_, blade)| is_main(blade))
    {
        let number = at + 1;
        let [.., up] = blade.direction;
        let below = blade.start[2] + up * blade.length / 2.0 < 0.0;
        if below != (up < 0.0) {
            let why = format!(
                "[[blades]] number {number} points through the hand. A main blade that starts \
                 above the hand points up, and one that starts below it points down"
            );
            return Some((at, why));
        }
        if let Some(first) = mains[usize::from(below)].replace(number) {
            let side = if below { "below" } else { "above" };
            let why = format!(
                "[[blades]] number {number} and number {first} are both main blades {side} the \
                 hand, and the game draws only one there. {EXAMPLE}"
            );
            return Some((at, why));
        }
    }
    None
}

/// The tables of a sidecar and the keys of each.
const KEYS: &[(&str, &[&str])] = &[
    (
        "model",
        &[
            "name",
            "supermodel",
            "classification",
            "subclassification",
            "affected_by_fog",
            "game",
            "anim_scale",
        ],
    ),
    (
        "lod",
        &[
            "lod1_ratio",
            "lod2_ratio",
            "lod1_name",
            "lod2_name",
            "head_mode",
            "lod2_keep_dangly",
            "lock_bones",
        ],
    ),
    (
        "meshes",
        &[
            "node",
            "kind",
            "reparent",
            "bitmap",
            "lightmap",
            "render",
            "shadow",
            "lightmapped",
            "beaming",
            "background",
            "rotate_texture",
            "transparency_hint",
            "tangentspace",
            "diffuse",
            "ambient",
            "shininess",
            "alpha",
            "self_illum",
            "box",
            "backface_offset",
            "dangly",
            "dangly_curved_rim",
        ],
    ),
    (
        "blades",
        &["name", "start", "direction", "length", "texture"],
    ),
    ("points", &["name", "at"]),
    (
        "shapes",
        &[
            "name",
            "kind",
            "texture",
            "repeat",
            "from",
            "to",
            "radius",
            "end_radius",
            "sides",
            "center",
            "size",
            "turn",
        ],
    ),
    (
        "nodes",
        &[
            "name",
            "parent",
            "number",
            "animated",
            "override_transform",
            "position",
            "orientation",
            "light",
        ],
    ),
    (
        "animations",
        &["name", "length", "transition", "root_name", "events"],
    ),
    (
        "textures",
        &[
            "source",
            "output",
            "format",
            "mipmaps",
            "normal_map",
            "txi",
            "txi_file",
        ],
    ),
];

/// Refuses a table or a key that a sidecar does not have.
fn check_keys(doc: &Document<&str>) -> Result<(), SidecarError> {
    let top = doc.as_table();
    for (table, item) in doc.iter() {
        let Some((_, known)) = KEYS.iter().find(|(name, _)| *name == table) else {
            let names: Vec<&str> = KEYS.iter().map(|(name, _)| *name).collect();
            let why = format!(
                "unknown table {table:?}. A sidecar has {}",
                names.join(", ")
            );
            return Err(at_key(doc, top, table, why));
        };
        let tables: Vec<&Table> = match item {
            Item::Table(one) => vec![one],
            Item::ArrayOfTables(many) => many.iter().collect(),
            _ => {
                return Err(at_key(
                    doc,
                    top,
                    table,
                    format!("{table:?} must be a table"),
                ));
            }
        };
        let one_only = matches!(table, "model" | "lod");
        if one_only != matches!(item, Item::Table(_)) {
            let (open, close) = if one_only { ("[", "]") } else { ("[[", "]]") };
            let why = format!("write the table as {open}{table}{close}");
            return Err(at_key(doc, top, table, why));
        }
        let keys = (tables.iter()).flat_map(|one| one.iter().map(move |(key, _)| (one, key)));
        if let Some((one, key)) = keys.into_iter().find(|(_, key)| !known.contains(key)) {
            let why = format!(
                "unknown key {key:?} in [{table}]. The keys are {}",
                known.join(", ")
            );
            return Err(at_key(doc, one, key, why));
        }
    }
    Ok(())
}

/// Reads the tables `[[key]]`, of which there may be `most`, with `parse`. It
/// gets each table and the table's number in the file, counted from 1. The
/// error names that number and the line of the table.
fn tables<T>(
    doc: &Document<&str>,
    key: &str,
    most: usize,
    parse: impl Fn(&Table, usize) -> Result<T, String>,
) -> Result<Vec<T>, SidecarError> {
    let Some(tables) = doc.get(key).and_then(Item::as_array_of_tables) else {
        return Ok(Vec::new());
    };
    if tables.len() > most {
        let found = tables.len();
        let why = format!("the file has {found} [[{key}]] tables. kjk reads at most {most}");
        return Err(why.into());
    }
    (tables.iter().zip(1..))
        .map(|(table, number)| {
            parse(table, number).map_err(|why| {
                let at = table.span().map(|span| span.start);
                let why = format!("[[{key}]] number {number}: {why}");
                SidecarError::at(doc.raw(), at, why)
            })
        })
        .collect()
}

/// Reads one `[[shapes]]` table, the `number`th of the file.
fn parse_shape_table(tbl: &Table, number: usize) -> Result<ShapeMeta, String> {
    let place = |key: &str| {
        opt_f32_arr(tbl, key)?.ok_or_else(|| {
            format!("{key} is missing. It is a place in metres, such as [0.0, 0.0, 0.1]")
        })
    };
    let size = |key: &str| {
        opt_number(tbl, key)?.ok_or_else(|| format!("{key} is missing. It is a size in metres"))
    };
    let sides = || match tbl.get("sides") {
        None => Ok(USUAL_SIDES),
        Some(item) => (item.as_integer())
            .and_then(|sides| u32::try_from(sides).ok())
            .ok_or_else(|| "sides must be a whole number".to_string()),
    };
    let kind = opt_str(tbl, "kind").ok_or("kind is missing. It is cylinder, box or ball")?;
    let (form, own_keys): (Form, &[&str]) = match kind.trim().to_ascii_lowercase().as_str() {
        "cylinder" => {
            let radius = size("radius")?;
            let form = Form::Cylinder {
                from: place("from")?,
                to: place("to")?,
                radius,
                end_radius: opt_number(tbl, "end_radius")?.unwrap_or(radius),
                sides: sides()?,
            };
            (form, &["from", "to", "radius", "end_radius", "sides"])
        }
        "box" => {
            let form = Form::Box {
                center: place("center")?,
                size: opt_f32_arr(tbl, "size")?
                    .ok_or("size is missing. It is the box's width, depth and height in metres")?,
                turn: opt_f32_arr(tbl, "turn")?.unwrap_or([0.0; 3]),
            };
            (form, &["center", "size", "turn"])
        }
        "ball" => {
            let form = Form::Ball {
                center: place("center")?,
                radius: size("radius")?,
                sides: sides()?,
            };
            (form, &["center", "radius", "sides"])
        }
        other => {
            return Err(format!(
                "kjk has no shape {other:?}. The kinds are cylinder, box and ball"
            ));
        }
    };
    const EVERY: [&str; 4] = ["name", "kind", "texture", "repeat"];
    let known = |key: &str| EVERY.contains(&key) || own_keys.contains(&key);
    if let Some((key, _)) = tbl.iter().find(|(key, _)| !known(key)) {
        return Err(format!(
            "a {kind} does not use {key:?}. It uses {}",
            own_keys.join(", ")
        ));
    }
    shapes::check(&form)?;
    let texture = opt_str(tbl, "texture")
        .filter(|name| !name.trim().is_empty())
        .ok_or("texture is missing. It is the name of a picture without its ending")?;
    Ok(ShapeMeta {
        name: opt_str(tbl, "name").unwrap_or_else(|| format!("shape_{number}")),
        form,
        texture: texture.trim().to_ascii_lowercase(),
        repeat: opt_f32_arr(tbl, "repeat")?.unwrap_or([1.0; 2]),
    })
}

/// Reads one `[[blades]]` table, the `number`th of the file.
fn parse_blade_table(tbl: &Table, number: usize) -> Result<BladeMeta, String> {
    let start = opt_f32_arr(tbl, "start")?
        .ok_or("start is missing. It is the place where the blade leaves the hilt")?;
    let toward = opt_f32_arr(tbl, "direction")?.unwrap_or([0.0, 0.0, 1.0]);
    let toward = wide(toward);
    if toward.length() < 1e-3 {
        return Err("direction must point somewhere, such as [0.0, 0.0, 1.0]".into());
    }
    let length = opt_number(tbl, "length")?
        .ok_or("length is missing. It is the blade's length in metres")?;
    if !BLADE_LENGTHS.contains(&length) {
        return Err(format!(
            "length is {length}. It must be between {} and {} metres",
            BLADE_LENGTHS.start(),
            BLADE_LENGTHS.end()
        ));
    }
    let texture = opt_str(tbl, "texture")
        .filter(|name| !name.trim().is_empty())
        .ok_or("texture is missing. It names the blade's colour, such as \"w_lsabreblue01\"")?;
    Ok(BladeMeta {
        name: opt_str(tbl, "name").unwrap_or_else(|| format!("blade_{number}")),
        start,
        direction: narrow(toward.normalize()),
        length,
        texture: texture.trim().to_ascii_lowercase(),
    })
}

fn parse_point_table(tbl: &Table) -> Result<PointMeta, String> {
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let name = opt_str(tbl, "name")
        .filter(|name| (1..=31).contains(&name.len()) && name.chars().all(plain))
        .ok_or("name must have 1 to 31 letters, digits or underscores, such as \"bullethook\"")?;
    let at = opt_f32_arr(tbl, "at")?
        .ok_or("at is missing. It is a place in metres, such as [0.0, 0.25, 0.06]")?;
    Ok(PointMeta { name, at })
}

fn parse_mesh_table(tbl: &Table) -> Result<MeshMeta, String> {
    let node = req_str(tbl, "node")?;
    let kind = match opt_str(tbl, "kind") {
        Some(k) => MeshKind::parse(&k)?,
        None => MeshKind::Trimesh,
    };
    let reparent = opt_str(tbl, "reparent").filter(|s| !s.is_empty());
    let bitmap = opt_str(tbl, "bitmap").unwrap_or(String::new());
    let lightmap = opt_str(tbl, "lightmap").unwrap_or(String::new());
    let render = opt_bool(tbl, "render").unwrap_or(true);
    let shadow = opt_bool(tbl, "shadow").unwrap_or(true);
    let lightmapped = opt_bool(tbl, "lightmapped")
        .unwrap_or(!lightmap.is_empty() && !lightmap.eq_ignore_ascii_case("null"));
    let beaming = opt_bool(tbl, "beaming").unwrap_or(false);
    let background = opt_bool(tbl, "background").unwrap_or(false);
    let rotate_texture = opt_bool(tbl, "rotate_texture").unwrap_or(false);
    let transparency_hint = opt_i64(tbl, "transparency_hint").unwrap_or(0) as u32;
    let tangentspace = opt_bool(tbl, "tangentspace").unwrap_or(false);
    let diffuse = opt_f32_arr(tbl, "diffuse")?.unwrap_or(FULL_LIGHT);
    let ambient = opt_f32_arr(tbl, "ambient")?.unwrap_or(FULL_LIGHT);
    let shininess = opt_f32(tbl, "shininess").unwrap_or(0.0);
    let alpha = opt_f32(tbl, "alpha").unwrap_or(1.0);
    let self_illum = opt_f32_arr(tbl, "self_illum")?.unwrap_or([0.0, 0.0, 0.0]);
    let backface_offset = opt_f32(tbl, "backface_offset");
    let blade_box = opt_f32_arr(tbl, "box")?;

    let curved_rim = match tbl.get("dangly_curved_rim") {
        Some(Item::Value(Value::InlineTable(it))) => Some(parse_curved_rim_inline(it)?),
        Some(Item::Table(sub)) => Some(CurvedRimMeta {
            width_axis: opt_str(sub, "width_axis")
                .and_then(|s| s.chars().next())
                .unwrap_or('x')
                .to_ascii_lowercase(),
            pin_rim_m: opt_f32(sub, "pin_rim_m").unwrap_or(0.012),
            ramp_frac: opt_f32(sub, "ramp_frac").unwrap_or(0.25),
            max_freedom: opt_f32(sub, "max_freedom").unwrap_or(0.94),
            min_comp_verts: opt_i64(sub, "min_comp_verts")
                .and_then(|v| usize::try_from(v).ok())
                .unwrap_or(20),
        }),
        _ => None,
    };

    let dangly = match tbl.get("dangly") {
        Some(Item::Value(Value::InlineTable(it))) => {
            let rim = curved_rim.or_else(|| {
                it.get("curved_rim")
                    .and_then(Value::as_inline_table)
                    .and_then(|sub| parse_curved_rim_inline(sub).ok())
            });
            let (def_tight, def_period) = if rim.is_some() {
                (3.0, 8.0)
            } else {
                (1.0, 1.0)
            };
            Some(DanglyMeta {
                displacement: inline_f32(it, "displacement").unwrap_or(0.03),
                tightness: inline_f32(it, "tightness").unwrap_or(def_tight),
                period: inline_f32(it, "period").unwrap_or(def_period),
                curved_rim: rim,
            })
        }
        Some(Item::Table(sub)) => {
            let (def_tight, def_period) = if curved_rim.is_some() {
                (3.0, 8.0)
            } else {
                (1.0, 1.0)
            };
            Some(DanglyMeta {
                displacement: opt_f32(sub, "displacement").unwrap_or(0.03),
                tightness: opt_f32(sub, "tightness").unwrap_or(def_tight),
                period: opt_f32(sub, "period").unwrap_or(def_period),
                curved_rim,
            })
        }
        None if kind == MeshKind::Dangly => {
            let (def_tight, def_period) = if curved_rim.is_some() {
                (3.0, 8.0)
            } else {
                (1.0, 1.0)
            };
            Some(DanglyMeta {
                displacement: 0.03,
                tightness: def_tight,
                period: def_period,
                curved_rim,
            })
        }
        _ => None,
    };

    Ok(MeshMeta {
        node,
        kind,
        reparent,
        bitmap,
        lightmap,
        render,
        shadow,
        lightmapped,
        beaming,
        background,
        rotate_texture,
        transparency_hint,
        tangentspace,
        diffuse,
        ambient,
        shininess,
        alpha,
        self_illum,
        backface_offset,
        blade_box,
        dangly,
    })
}

fn parse_curved_rim_inline(it: &toml_edit::InlineTable) -> Result<CurvedRimMeta, String> {
    let width_axis = it
        .get("width_axis")
        .and_then(Value::as_str)
        .and_then(|s| s.chars().next())
        .unwrap_or('x')
        .to_ascii_lowercase();
    Ok(CurvedRimMeta {
        width_axis,
        pin_rim_m: inline_f32(it, "pin_rim_m").unwrap_or(0.012),
        ramp_frac: inline_f32(it, "ramp_frac").unwrap_or(0.25),
        max_freedom: inline_f32(it, "max_freedom").unwrap_or(0.94),
        min_comp_verts: inline_i64(it, "min_comp_verts")
            .and_then(|v| usize::try_from(v).ok())
            .unwrap_or(20),
    })
}

fn parse_node_table(tbl: &Table) -> Result<NodeMeta, String> {
    let name = req_str(tbl, "name")?;
    let parent = opt_str(tbl, "parent").filter(|s| !s.is_empty());
    let number = opt_i64(tbl, "number").unwrap_or(0) as u16;
    let animated = opt_bool(tbl, "animated").unwrap_or(true);
    let position = opt_f32_arr(tbl, "position")?.unwrap_or([0.0, 0.0, 0.0]);
    let orientation = opt_f32_arr(tbl, "orientation")?.unwrap_or([1.0, 0.0, 0.0, 0.0]);
    let override_transform = opt_bool(tbl, "override_transform").unwrap_or(false);
    let light = match tbl.get("light") {
        Some(Item::Value(Value::InlineTable(it))) => Some(LightMeta {
            flare_radius: inline_f32(it, "flare_radius").unwrap_or(0.0),
            priority: inline_i64(it, "priority").unwrap_or(5) as u32,
            ambient_only: inline_bool(it, "ambient_only").unwrap_or(false),
            dynamic_type: inline_i64(it, "dynamic_type").unwrap_or(0) as u32,
            affect_dynamic: inline_bool(it, "affect_dynamic").unwrap_or(true),
            shadow: inline_bool(it, "shadow").unwrap_or(false),
            flare: inline_bool(it, "flare").unwrap_or(false),
            fading: inline_bool(it, "fading").unwrap_or(false),
            color: inline_f32_arr3(it, "color").unwrap_or([1.0, 1.0, 1.0]),
            radius: inline_f32(it, "radius").unwrap_or(0.0),
            multiplier: inline_f32(it, "multiplier").unwrap_or(1.0),
        }),
        _ => None,
    };
    Ok(NodeMeta {
        name,
        parent,
        number,
        animated,
        position,
        orientation,
        override_transform,
        light,
    })
}

fn parse_anim_table(tbl: &Table) -> Result<AnimMeta, String> {
    let name = req_str(tbl, "name")?;
    let length = opt_f32(tbl, "length").unwrap_or(0.0);
    let transition = opt_f32(tbl, "transition").unwrap_or(0.25);
    let root_name = opt_str(tbl, "root_name").unwrap_or(String::new());
    let mut events = Vec::new();
    if let Some(Item::Value(Value::Array(arr))) = tbl.get("events") {
        for item in arr.iter() {
            if let Some(it) = item.as_inline_table() {
                let time = inline_f32(it, "time").unwrap_or(0.0);
                let ev_name = it
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                if !ev_name.is_empty() {
                    events.push((time, ev_name));
                }
            }
        }
    }
    Ok(AnimMeta {
        name,
        length,
        transition,
        root_name,
        events,
    })
}

fn parse_texture_table(tbl: &Table) -> Result<TextureMeta, String> {
    let source = req_str(tbl, "source")?;
    let output = opt_str(tbl, "output");
    let format = opt_str(tbl, "format").unwrap_or_else(|| "dxt5".into());
    let mipmaps = opt_bool(tbl, "mipmaps").unwrap_or(true);
    let normal_map = opt_bool(tbl, "normal_map").unwrap_or(false);
    let txi = opt_str(tbl, "txi");
    let txi_file = opt_str(tbl, "txi_file");
    Ok(TextureMeta {
        source,
        output,
        format,
        mipmaps,
        normal_map,
        txi,
        txi_file,
    })
}

fn req_str(tbl: &Table, key: &str) -> Result<String, String> {
    opt_str(tbl, key).ok_or_else(|| format!("missing required string key {key:?}"))
}

fn opt_str(tbl: &Table, key: &str) -> Option<String> {
    tbl.get(key)?.as_str().map(str::to_string)
}

fn opt_bool(tbl: &Table, key: &str) -> Option<bool> {
    tbl.get(key)?.as_bool()
}

fn opt_i64(tbl: &Table, key: &str) -> Option<i64> {
    tbl.get(key)?.as_integer()
}

fn opt_f32(tbl: &Table, key: &str) -> Option<f32> {
    let val = tbl.get(key)?.as_value()?;
    value_as_f32(val)
}

/// The number `key` of `tbl`, when it is there. A value that is no number is
/// an error.
fn opt_number(tbl: &Table, key: &str) -> Result<Option<f32>, String> {
    let read = |item: &Item| {
        (item.as_value())
            .and_then(value_as_f32)
            .ok_or_else(|| format!("{key} must be a number"))
    };
    tbl.get(key).map(read).transpose()
}

/// `val` as a number. TOML also has `nan` and `inf`, which are no use in a
/// model.
fn value_as_f32(val: &Value) -> Option<f32> {
    val.as_float()
        .map(|f| f as f32)
        .or_else(|| val.as_integer().map(|i| i as f32))
        .filter(|v| v.is_finite())
}

fn opt_f32_arr<const N: usize>(tbl: &Table, key: &str) -> Result<Option<[f32; N]>, String> {
    let Some(item) = tbl.get(key) else {
        return Ok(None);
    };
    let arr = item
        .as_array()
        .ok_or_else(|| format!("{key:?} must be a {N}-element array"))?;
    if arr.len() != N {
        return Err(format!("{key:?} must have {N} elements, got {}", arr.len()));
    }
    let mut out = [0.0f32; N];
    for (i, v) in arr.iter().enumerate() {
        out[i] = value_as_f32(v).ok_or_else(|| format!("{key:?}[{i}] must be a number"))?;
    }
    Ok(Some(out))
}

fn inline_f32(it: &toml_edit::InlineTable, key: &str) -> Option<f32> {
    value_as_f32(it.get(key)?)
}

fn inline_i64(it: &toml_edit::InlineTable, key: &str) -> Option<i64> {
    it.get(key)?.as_integer()
}

fn inline_bool(it: &toml_edit::InlineTable, key: &str) -> Option<bool> {
    it.get(key)?.as_bool()
}

fn inline_f32_arr3(it: &toml_edit::InlineTable, key: &str) -> Option<[f32; 3]> {
    let arr = it.get(key)?.as_array()?;
    if arr.len() != 3 {
        return None;
    }
    Some([
        value_as_f32(arr.get(0)?)?,
        value_as_f32(arr.get(1)?)?,
        value_as_f32(arr.get(2)?)?,
    ])
}

fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn fmt_f32(v: f32) -> String {
    if v == 0.0 {
        return "0.0".into();
    }
    let s = format!("{v:.6}");
    let trimmed = s.trim_end_matches('0');
    if trimmed.ends_with('.') {
        format!("{trimmed}0")
    } else {
        trimmed.to_string()
    }
}

fn fmt_arr<const N: usize>(a: [f32; N]) -> String {
    format!("[{}]", a.map(fmt_f32).join(", "))
}
