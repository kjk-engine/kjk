//! A texture's glow map (`<texture>_e`), height map (`<texture>_h`) and
//! paint coat (where its `<texture>_rm` map's alpha is under 1). Any
//! texture pack can ship them in the game's override folder, next to the
//! texture they belong to. They are drawn under Enhanced lighting only.
//!
//! A material whose texture has none of them is drawn as it always was,
//! and binds nothing more (`material::MapsBound`).
//!
//! How strong each one is comes from `MaterialLook`, in four layers: its
//! defaults, under the area's look file (`look_file`), under what the
//! texture's own companion maps' TXI set, under the area look file's table
//! for that one texture (`AreaMaps::look_of`).

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};

use asset_odyssey::texture::{Encoding, TextureIr, level_rgba};
use bevy::prelude::*;
use bevy::render::render_resource::ShaderType;

use crate::fine_surface::Family;

/// What a material with maps reads besides `OdysseyParams`
/// (`odyssey_bindings.wesl`'s `MapParams`).
#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
pub struct MapParams {
    /// x: how bright the glow map is, 0 without one. y: the height map's
    /// relief in metres, from its deepest to its highest parts. z: skin
    /// subsurface scattering strength (0 off). w: skin grazing velvet
    /// peach-fuzz sheen strength (0 off). Both z and w are masked per-texel
    /// by the `_rm` map's alpha (`1 - a`), same as `paint`.
    pub glow: Vec4,
    /// x: how deep, in metres, the black of the height map lies under the
    /// surface, 0 without a height map. y: how dark its raised parts make
    /// the parts under them, away from the main light. z, w: the distances
    /// in metres where the effect starts to fade and where it is gone.
    pub parallax: Vec4,
    /// The light the height map takes away: x how much its recesses and
    /// corners darken, y how dark the shadows its raised parts cast from the
    /// nearest lamps are, z how far in metres the darkening reaches, w how
    /// much of it dims the highlights and reflections.
    pub height_light: Vec4,
    /// The paint where the `_rm` map's alpha is under 1 (its share is 1 minus
    /// the alpha): x the clear coat's strength, y its roughness, z what is
    /// added to the roughness of the paint under it, w how bright the
    /// lights' highlights on the coat are. All 0 without a coat.
    pub paint: Vec4,
    /// What `prepare_height_aux` found: x the least depth in the height map,
    /// y the most (both as shares of `parallax.x`), z how many mips smaller
    /// the prepared map is than the height map. w is unused. The shader knows
    /// a prepared map is bound from `HAS_PACKED_HEIGHT`.
    pub height_bounds: Vec4,
    /// Real-time skin micro-relief & sebum oil dual-lobe specular parameters:
    /// x: `skin_micro_scale` (`1..=160`), y: `skin_micro_strength` (`0..=1.5`),
    /// z: `skin_oil_roughness` (`0.12..=0.65`), w: `skin_oil_strength` (`0..=1.5`).
    pub skin: Vec4,
    /// The skin's tone: xyz what the stored colour of the skin is multiplied
    /// by, w how much light passes through the thin parts that the `_rm`
    /// map's green marks (0 where the green is not a thickness).
    pub tone: Vec4,
    /// What the surface's kind reads (`SurfaceKind`). `odyssey_eye.wesl`,
    /// `odyssey_hair.wesl` and `odyssey_fine.wesl` say what each number is. On skin, x is how many
    /// metres high the white of the `_w` picture stands above its black, 0
    /// without such a picture, and w the same for the folds of a smile. y is how
    /// much of a film of water lies on the skin, and z how large a lamp's mirror
    /// image in it is, in radians. The x of `kind_b` is how red blood makes the
    /// skin.
    pub kind_a: Vec4,
    pub kind_b: Vec4,
    pub kind_c: Vec4,
    pub kind_d: Vec4,
}

/// What a surface is made of, where the main shader draws it in a way of its
/// own. Each kind is a pipeline of its own, so a surface without a kind pays
/// nothing for them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SurfaceKind {
    /// An ordinary surface, or skin.
    #[default]
    Plain,
    /// An eyeball with a clear cornea over a deep iris (`eye_shader`).
    Eye,
    /// The thin film of water along the lids, with the lid's shadow
    /// (`wet_shader`).
    WetLine,
    /// Hair on cards, brows and lashes (`hair_shader`).
    Hair,
    /// A garment or a weapon whose threads, grain and scratches are drawn
    /// from small repeating pictures (`fine_metres`, `fine_surface`).
    Fine,
}

impl SurfaceKind {
    pub const ALL: [SurfaceKind; 5] = [
        SurfaceKind::Plain,
        SurfaceKind::Eye,
        SurfaceKind::WetLine,
        SurfaceKind::Hair,
        SurfaceKind::Fine,
    ];

    /// The switch the main shader draws it under, which its pipeline's defs
    /// hold.
    pub fn def(self) -> Option<&'static str> {
        match self {
            SurfaceKind::Plain => None,
            SurfaceKind::Eye => Some("EYE_SURFACE"),
            SurfaceKind::WetLine => Some("WET_LINE"),
            SurfaceKind::Hair => Some("HAIR_SURFACE"),
            SurfaceKind::Fine => Some("FINE_SURFACE"),
        }
    }
}

/// A material's maps (`OdysseyMaterial::maps`).
#[derive(Clone, Debug, Default)]
pub struct MaterialMaps {
    pub params: MapParams,
    pub emissive: Option<Handle<Image>>,
    pub height: Option<Handle<Image>>,
    /// The height map's prepared companion (`prepare_height_aux`).
    pub height_aux: Option<Handle<Image>>,
    /// The relief of the wrinkles that a moving face makes, on skin
    /// (`face_rig::wrinkles`).
    pub wrinkles: Option<Handle<Image>>,
    /// Its `_rm` map has texels with an alpha under 1, which carry the
    /// paint coat, or its fine surface has a coat (`fine_coat`).
    pub coat: bool,
    /// What the surface is made of, from its texture's keys.
    pub kind: SurfaceKind,
    /// The texture's smaller levels cover as much as its first one
    /// (`TextureFacts::coverage`), so the shader does not thicken hair that is
    /// far away.
    pub keeps_coverage: bool,
}

/// How the maps are drawn. Each value is a key of the area's look file at
/// its top level, with the same name (`KEYS`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaterialLook {
    /// How bright a glow map is: its colour times this is added to the lit
    /// surface.
    pub emissive_strength: f32,
    /// How deep, in metres, the black of a height map lies under the
    /// surface. Grey 128 is the surface itself.
    pub parallax_depth: f32,
    /// How dark a raised part of a height map makes what lies under it,
    /// away from the main light, from 0 (no self-shadowing) to 1.
    pub parallax_shadow: f32,
    /// The distances, in metres, past which parallax starts to fade and is
    /// gone (`parallax_fade_near`, `parallax_fade_far`).
    pub parallax_fade: [f32; 2],
    /// How much the recesses and corners of a height map darken the light
    /// that reaches them, from 0 (none) to 1.
    pub height_occlusion: f32,
    /// How far that darkening reaches, in multiples of the map's relief.
    pub height_occlusion_reach: f32,
    /// How much of it also dims the highlights and reflections, from 0 to 1.
    pub height_occlusion_specular: f32,
    /// How dark the shadows are that the raised parts of a height map cast
    /// from the area's nearest lamps, from 0 (none) to 1.
    pub height_lamp_shadows: f32,
    /// How strong the clear coat over the paint is, from 0 (none) to 1.
    pub clear_coat: f32,
    /// The clear coat's roughness.
    pub clear_coat_roughness: f32,
    /// How much rougher the paint under the coat is.
    pub paint_roughen: f32,
    /// How bright the lights' highlights on the coat are.
    pub clear_coat_highlight: f32,
    /// Skin subsurface scattering wrap and warm terminator bleed, from 0 (off)
    /// to 1. Masked per-texel by `1 - rm.a` so eyes, teeth, brows and hair stay
    /// untouched.
    pub skin_sss: f32,
    /// Grazing velvet peach-fuzz rim sheen on skin, from 0 (off) to 1.
    pub skin_sheen: f32,
    /// UV tiling repeat for the procedural organic pore/micro-relief texture (`1..=160`).
    pub skin_micro_scale: f32,
    /// Strength of micro-pore normal perturbation and LEADR roughness widening (`0..=1.5`).
    pub skin_micro_strength: f32,
    /// Roughness of the secondary sebum oil specular lobe (`0.12..=0.65`).
    pub skin_oil_roughness: f32,
    /// Strength of the secondary sebum oil specular lobe (`0..=3`). Each whole
    /// number is 15 percent of the skin's highlight.
    pub skin_oil_strength: f32,
    /// How much of a film of water lies on the skin, from 0 (none) to 1, as on
    /// teeth, gums and the tongue. It mirrors the lamps and the room. The `_rm`
    /// map's green then holds how much of it each place has.
    pub skin_film: f32,
    /// How large a lamp's mirror image in that film is, in radians.
    pub skin_film_size: f32,
    /// When `> 0.5` on skin, repurposes `_rm.g` as the muscle-definition mask (`D`)
    /// and `_n.a` as the anatomical fold mask (`F`) modulated live by `maps.paint.yz`.
    pub skin_def_masks: f32,
    /// What the skin's stored colour is multiplied by, red, green and blue.
    /// The head's and the body's textures take the same numbers the same way.
    pub skin_tone: [f32; 3],
    /// How much light passes through thin skin, from 0 (none) to 1. The `_rm`
    /// map's green then holds how thin the skin is: 0 is thick, and 255 is as
    /// thin as the edge of an ear.
    pub skin_thin: f32,
    /// How deep the wrinkles of the `_w` picture get when the face moves. 1
    /// is the usual depth, 0 turns them off, and 3 is the most.
    pub wrinkles: f32,
    /// The same for the folds of a smile: beside the nose and the mouth, and
    /// around the eyes. Young people have these too. A number below 0 takes
    /// that of `wrinkles`.
    pub skin_folds: f32,
    /// How red the blood makes the cheeks and the nose, from 0 to 2. A third
    /// of it is there at rest, and a smile brings the rest. The `_w` picture's
    /// red says where, below the brows.
    pub skin_flush: f32,
    /// 1 draws the surface as an eye (`SurfaceKind::Eye`).
    pub eye_shader: f32,
    /// The iris's radius in the eye's texture.
    pub eye_iris_r: f32,
    /// The pupil's size, as a share of the iris's radius.
    pub eye_pupil: f32,
    /// How rough the cornea is.
    pub eye_rough: f32,
    /// How dark the ring around the iris is, from 0 to 1.
    pub eye_ring: f32,
    /// How deep the iris lies behind the cornea, 1 as in life.
    pub eye_depth: f32,
    /// How bright the side of the iris away from a lamp is, 1 as in life.
    pub eye_caustic: f32,
    /// How dark the lids make the eyeball near them, from 0 to 1.
    pub eye_occlusion: f32,
    /// How large a lamp's mirror image in the eye is, in radians.
    pub eye_light_size: f32,
    /// What the iris's stored colour is multiplied by.
    pub eye_tint: [f32; 3],
    /// The iris's colour in place of the texture's, which then gives only
    /// its light and dark. A negative number leaves the texture's colour.
    pub eye_color: [f32; 3],
    /// What the white of the eye's stored colour is multiplied by.
    pub sclera_tint: [f32; 3],
    /// How rough the white of the eye is. The `_rm` map's red is multiplied
    /// by it.
    pub sclera_rough: f32,
    /// 1 draws the surface as a film of water (`SurfaceKind::WetLine`).
    pub wet_shader: f32,
    /// How rough the film is.
    pub wet_rough: f32,
    /// How bright the film's highlights are.
    pub wet_strength: f32,
    /// How dark the shadow in the texture's alpha is, from 0 to 1.
    pub wet_shadow: f32,
    /// How large a lamp's mirror image in the film is, in radians.
    pub wet_light_size: f32,
    /// 1 draws the surface as hair (`SurfaceKind::Hair`).
    pub hair_shader: f32,
    /// What the hair's stored colour is multiplied by.
    pub hair_tint: [f32; 3],
    /// The hair's colour in place of the texture's, which then gives only
    /// its light and dark. A negative number leaves the texture's colour.
    pub hair_color: [f32; 3],
    /// How rough a strand is. The `_rm` map's red is multiplied by twice
    /// this, so 0.5 leaves the map as it is.
    pub hair_rough: f32,
    /// How far along the strands the highlight is shifted toward the root,
    /// in radians.
    pub hair_shift: f32,
    /// How strong the hair's highlights are.
    pub hair_shine: f32,
    /// How much light passes through the hair from behind.
    pub hair_through: f32,
    /// How dark the roots are, from 0 to 1.
    pub hair_root: f32,
    /// How much the strands differ from one another, from 0 to 1.
    pub hair_vary: f32,
    /// How dark the inside of the hair is where the `_rm` map's blue marks
    /// it, from 0 to 1.
    pub hair_inside: f32,
    /// 1 when the `_n` map's red and green hold the strands' direction.
    pub hair_flow: f32,
    /// 1 blends the strands' edges with what is behind them (brows, lashes
    /// and down), in place of cutting them out. Such hair writes no depth.
    pub hair_soft: f32,
    /// How many metres of the surface lie across the width of the texture.
    /// Above 0 it turns the fine surface on (`SurfaceKind::Fine`): the
    /// threads of cloth, the grain of leather, and the fine scratches of paint
    /// and metal. The `_rm` map's alpha then names what each texel is made of
    /// (`fine_surface::Family`).
    pub fine_metres: f32,
    /// How strong all of it is, 1 as in life.
    pub fine_strength: f32,
    /// How wide a thread of the fine cloth is, in millimetres.
    pub fine_weave_mm: f32,
    /// How wide a thread of the coarse cloth is, in millimetres.
    pub fine_coarse_mm: f32,
    /// How wide a grain of the leather is, in millimetres.
    pub fine_leather_mm: f32,
    /// How strong the scratches and the uneven surface of paint and metal
    /// are, on top of `fine_strength`.
    pub fine_scratches: f32,
    /// How strong the soft shine at the outline of cloth is.
    pub fine_shine: f32,
    /// How strong the clear coat over painted plates is, from 0 (none) to 1.
    /// The other keys of the clear coat shape it as they do elsewhere.
    pub fine_coat: f32,
    /// Above 0 the alpha of the colour texture holds how far a dot lies from
    /// the edge of the nearest panel gap, slot or screw. The value is the
    /// distance between black and white, in millimetres. Middle grey is the
    /// edge, darker lies inside the gap and brighter lies on the surface. The
    /// shader draws the gap from this distance, so it stays sharp however
    /// near the camera is.
    pub fine_gaps: f32,
}

impl Default for MaterialLook {
    /// The look of the maps in an area without a look file.
    fn default() -> MaterialLook {
        MaterialLook {
            emissive_strength: 1.0,
            parallax_depth: 0.04,
            parallax_shadow: 1.0,
            parallax_fade: [30.0, 70.0],
            height_occlusion: 1.0,
            height_occlusion_reach: 3.0,
            height_occlusion_specular: 1.0,
            height_lamp_shadows: 1.0,
            clear_coat: 1.0,
            clear_coat_roughness: 0.07,
            paint_roughen: 0.12,
            clear_coat_highlight: 1.0,
            skin_sss: 0.0,
            skin_sheen: 0.0,
            skin_micro_scale: 22.0,
            skin_micro_strength: 0.42,
            skin_oil_roughness: 0.28,
            skin_oil_strength: 0.45,
            skin_film: 0.0,
            skin_film_size: 0.12,
            skin_def_masks: 0.0,
            skin_tone: [1.0; 3],
            skin_thin: 0.0,
            wrinkles: 1.0,
            skin_folds: -1.0,
            skin_flush: 0.0,
            eye_shader: 0.0,
            eye_iris_r: 0.141,
            eye_pupil: 0.33,
            eye_rough: 0.04,
            eye_ring: 0.55,
            eye_depth: 1.0,
            eye_caustic: 1.0,
            eye_occlusion: 1.0,
            eye_light_size: 0.11,
            eye_tint: [1.0; 3],
            eye_color: UNSET_COLOUR,
            sclera_tint: [1.0; 3],
            sclera_rough: 1.0,
            wet_shader: 0.0,
            wet_rough: 0.08,
            wet_strength: 1.0,
            wet_shadow: 1.0,
            wet_light_size: 0.12,
            hair_shader: 0.0,
            hair_tint: [1.0; 3],
            hair_color: UNSET_COLOUR,
            hair_rough: 0.5,
            hair_shift: 0.09,
            hair_shine: 0.6,
            hair_through: 1.0,
            hair_root: 0.35,
            hair_vary: 0.7,
            hair_inside: 1.0,
            hair_flow: 0.0,
            hair_soft: 0.0,
            fine_metres: 0.0,
            fine_strength: 1.0,
            fine_weave_mm: 0.6,
            fine_coarse_mm: 1.6,
            fine_leather_mm: 1.4,
            fine_scratches: 1.0,
            fine_shine: 1.0,
            fine_coat: 0.0,
            fine_gaps: 0.0,
        }
    }
}

/// A colour key that no layer sets. The texture's own colour is kept.
const UNSET_COLOUR: [f32; 3] = [-1.0; 3];

/// The keys of `MaterialLook`, as a look file and a companion map's TXI
/// write them.
pub const KEYS: [&str; 66] = [
    "emissive_strength",
    "parallax_depth",
    "parallax_shadow",
    "parallax_fade_near",
    "parallax_fade_far",
    "height_occlusion",
    "height_occlusion_reach",
    "height_occlusion_specular",
    "height_lamp_shadows",
    "clear_coat",
    "clear_coat_roughness",
    "paint_roughen",
    "clear_coat_highlight",
    "skin_sss",
    "skin_sheen",
    "skin_micro_scale",
    "skin_micro_strength",
    "skin_oil_roughness",
    "skin_oil_strength",
    "skin_film",
    "skin_film_size",
    "skin_def_masks",
    "skin_tone",
    "skin_thin",
    "wrinkles",
    "skin_folds",
    "skin_flush",
    "eye_shader",
    "eye_iris_r",
    "eye_pupil",
    "eye_rough",
    "eye_ring",
    "eye_depth",
    "eye_caustic",
    "eye_occlusion",
    "eye_light_size",
    "eye_tint",
    "eye_color",
    "sclera_tint",
    "sclera_rough",
    "wet_shader",
    "wet_rough",
    "wet_strength",
    "wet_shadow",
    "wet_light_size",
    "hair_shader",
    "hair_tint",
    "hair_color",
    "hair_rough",
    "hair_shift",
    "hair_shine",
    "hair_through",
    "hair_root",
    "hair_vary",
    "hair_inside",
    "hair_flow",
    "hair_soft",
    "fine_metres",
    "fine_strength",
    "fine_weave_mm",
    "fine_coarse_mm",
    "fine_leather_mm",
    "fine_scratches",
    "fine_shine",
    "fine_coat",
    "fine_gaps",
];

/// The keys of `KEYS` that hold a colour: three numbers, red, green and
/// blue. A TXI writes them after the key (`eye_tint 0.8 0.9 1.0`), and a look
/// file writes an array (`eye_tint = [0.8, 0.9, 1.0]`).
pub const COLOUR_KEYS: [&str; 6] = [
    "skin_tone",
    "eye_tint",
    "eye_color",
    "sclera_tint",
    "hair_tint",
    "hair_color",
];

/// The names a colour key's three numbers are kept under in a `Tuning`.
fn channels(key: &str) -> [String; 3] {
    ["r", "g", "b"].map(|channel| format!("{key}.{channel}"))
}

/// Whether `key` is one of a surface kind's (`SurfaceKind`). These may also
/// stand in the texture's own TXI, as lashes and the wet line need no `_rm`
/// map.
fn is_kind_key(key: &str) -> bool {
    ["eye_", "sclera_", "wet_", "hair_"]
        .iter()
        .any(|start| key.starts_with(start))
        && KEYS.contains(&key)
}

/// Finds the brightness of the part of a texture with this number. The second
/// parameter counts it when nobody did before.
type Known<'a> = dyn Fn(u32, &dyn Fn() -> Option<f32>) -> Option<f32> + 'a;

/// Numbers that tune how one texture is drawn, as key (one of `KEYS`) and
/// value: what a companion map's TXI sets (`TextureFacts::tuning`), or a
/// `[texture.<name>]` table of the area's look file. A later key wins.
pub type Tuning = [(String, f32)];

/// The numbers `txi` sets for `MaterialLook`'s keys, in its order. A key
/// of `KEYS` without a finite number after it is reported and left out, and
/// so is a colour (`COLOUR_KEYS`) without three of them. The TXI's other
/// keys, such as `mipmap`, are the game's own and are left to it.
pub fn tuning_of(txi: &fmt_odyssey::txi::Txi) -> Vec<(String, f32)> {
    tuning_where(txi, |key| KEYS.contains(&key))
}

/// The numbers that a texture's own TXI sets for the keys of the surface
/// kinds (`is_kind_key`). Its other material keys count only in the TXI of
/// a companion map, as before.
pub fn own_tuning_of(txi: &fmt_odyssey::txi::Txi) -> Vec<(String, f32)> {
    tuning_where(txi, is_kind_key)
}

fn tuning_where(txi: &fmt_odyssey::txi::Txi, wanted: impl Fn(&str) -> bool) -> Vec<(String, f32)> {
    let number = |value: Option<&String>| {
        value
            .and_then(|value| value.parse::<f32>().ok())
            .filter(|v| v.is_finite())
    };
    let mut tuning = Vec::new();
    for (key, values) in txi.settings.iter().filter(|(key, _)| wanted(key)) {
        if COLOUR_KEYS.contains(&key.as_str()) {
            let three = [0, 1, 2].map(|at| number(values.get(at)));
            let [Some(r), Some(g), Some(b)] = three else {
                warn!("TXI: {key} is not three numbers, it is left out");
                continue;
            };
            tuning.extend(channels(key).into_iter().zip([r, g, b]));
        } else if let Some(value) = number(values.first()) {
            tuning.push((key.clone(), value));
        } else {
            warn!("TXI: {key} is not a number, it is left out");
        }
    }
    tuning
}

/// The value the last entry of `tuning` for `key` sets.
fn tuned(tuning: &Tuning, key: &str) -> Option<f32> {
    (tuning.iter().rev())
        .find(|(name, _)| name == key)
        .map(|(_, value)| *value)
}

impl MaterialLook {
    /// The values `table` sets, over the defaults.
    pub fn from_table(table: &toml_edit::Table) -> MaterialLook {
        MaterialLook::default().with(
            |key| crate::look_file::number(table, key),
            |key| crate::look_file::vec3(table, key),
        )
    }

    /// This look with the values `tuning` sets over it.
    pub fn tuned(&self, tuning: &Tuning) -> MaterialLook {
        self.with(
            |key| tuned(tuning, key),
            |key| {
                let [r, g, b] = channels(key).map(|channel| tuned(tuning, &channel));
                Some([r?, g?, b?])
            },
        )
    }

    /// This look with the values `value` gives over it, and the colours
    /// `colour` gives (`COLOUR_KEYS`), each kept in its range. The fade's far
    /// end is kept past its near end only where it is drawn
    /// (`MaterialLook::fade`), so a later layer that lowers the near end does
    /// not keep an earlier layer's far end.
    fn with(
        &self,
        value: impl Fn(&str) -> Option<f32>,
        colour: impl Fn(&str) -> Option<[f32; 3]>,
    ) -> MaterialLook {
        let base = *self;
        let get = |key: &str, default: f32| {
            debug_assert!(KEYS.contains(&key), "{key} is missing from KEYS");
            value(key).unwrap_or(default)
        };
        let colour = |key: &str, default: [f32; 3]| {
            debug_assert!(COLOUR_KEYS.contains(&key), "{key} is not in COLOUR_KEYS");
            colour(key).map_or(default, |rgb| rgb.map(|v| v.clamp(0.0, 4.0)))
        };
        let unit = |key: &str, default: f32| get(key, default).clamp(0.0, 1.0);
        MaterialLook {
            emissive_strength: get("emissive_strength", base.emissive_strength).max(0.0),
            parallax_depth: get("parallax_depth", base.parallax_depth).max(0.0),
            parallax_shadow: unit("parallax_shadow", base.parallax_shadow),
            parallax_fade: [
                get("parallax_fade_near", base.parallax_fade[0]).max(0.0),
                get("parallax_fade_far", base.parallax_fade[1]).max(0.0),
            ],
            height_occlusion: unit("height_occlusion", base.height_occlusion),
            height_occlusion_reach: get("height_occlusion_reach", base.height_occlusion_reach)
                .clamp(0.1, 20.0),
            height_occlusion_specular: unit(
                "height_occlusion_specular",
                base.height_occlusion_specular,
            ),
            height_lamp_shadows: unit("height_lamp_shadows", base.height_lamp_shadows),
            clear_coat: unit("clear_coat", base.clear_coat),
            clear_coat_roughness: unit("clear_coat_roughness", base.clear_coat_roughness),
            paint_roughen: unit("paint_roughen", base.paint_roughen),
            clear_coat_highlight: get("clear_coat_highlight", base.clear_coat_highlight).max(0.0),
            skin_sss: unit("skin_sss", base.skin_sss),
            skin_sheen: unit("skin_sheen", base.skin_sheen),
            skin_micro_scale: get("skin_micro_scale", base.skin_micro_scale).clamp(1.0, 160.0),
            skin_micro_strength: get("skin_micro_strength", base.skin_micro_strength)
                .clamp(0.0, 1.5),
            skin_oil_roughness: get("skin_oil_roughness", base.skin_oil_roughness)
                .clamp(0.12, 0.65),
            skin_oil_strength: get("skin_oil_strength", base.skin_oil_strength).clamp(0.0, 3.0),
            skin_film: unit("skin_film", base.skin_film),
            skin_film_size: get("skin_film_size", base.skin_film_size).clamp(0.02, 0.5),
            skin_def_masks: unit("skin_def_masks", base.skin_def_masks),
            skin_tone: colour("skin_tone", base.skin_tone),
            skin_thin: unit("skin_thin", base.skin_thin),
            wrinkles: get("wrinkles", base.wrinkles).clamp(0.0, 3.0),
            skin_folds: get("skin_folds", base.skin_folds).clamp(-1.0, 3.0),
            skin_flush: get("skin_flush", base.skin_flush).clamp(0.0, 2.0),
            eye_shader: unit("eye_shader", base.eye_shader),
            eye_iris_r: get("eye_iris_r", base.eye_iris_r).clamp(0.05, 0.3),
            eye_pupil: get("eye_pupil", base.eye_pupil).clamp(0.12, 0.8),
            eye_rough: get("eye_rough", base.eye_rough).clamp(0.01, 0.5),
            eye_ring: unit("eye_ring", base.eye_ring),
            eye_depth: get("eye_depth", base.eye_depth).clamp(0.0, 2.0),
            eye_caustic: get("eye_caustic", base.eye_caustic).clamp(0.0, 2.0),
            eye_occlusion: unit("eye_occlusion", base.eye_occlusion),
            eye_light_size: get("eye_light_size", base.eye_light_size).clamp(0.02, 0.5),
            eye_tint: colour("eye_tint", base.eye_tint),
            eye_color: colour("eye_color", base.eye_color),
            sclera_tint: colour("sclera_tint", base.sclera_tint),
            sclera_rough: get("sclera_rough", base.sclera_rough).clamp(0.1, 2.5),
            wet_shader: unit("wet_shader", base.wet_shader),
            wet_rough: get("wet_rough", base.wet_rough).clamp(0.02, 0.6),
            wet_strength: get("wet_strength", base.wet_strength).clamp(0.0, 4.0),
            wet_shadow: unit("wet_shadow", base.wet_shadow),
            wet_light_size: get("wet_light_size", base.wet_light_size).clamp(0.02, 0.5),
            hair_shader: unit("hair_shader", base.hair_shader),
            hair_tint: colour("hair_tint", base.hair_tint),
            hair_color: colour("hair_color", base.hair_color),
            hair_rough: get("hair_rough", base.hair_rough).clamp(0.1, 1.0),
            hair_shift: get("hair_shift", base.hair_shift).clamp(-0.4, 0.4),
            hair_shine: get("hair_shine", base.hair_shine).clamp(0.0, 4.0),
            hair_through: get("hair_through", base.hair_through).clamp(0.0, 4.0),
            hair_root: unit("hair_root", base.hair_root),
            hair_vary: unit("hair_vary", base.hair_vary),
            hair_inside: unit("hair_inside", base.hair_inside),
            hair_flow: unit("hair_flow", base.hair_flow),
            hair_soft: unit("hair_soft", base.hair_soft),
            fine_metres: get("fine_metres", base.fine_metres).clamp(0.0, 100.0),
            fine_strength: get("fine_strength", base.fine_strength).clamp(0.0, 2.0),
            fine_weave_mm: get("fine_weave_mm", base.fine_weave_mm).clamp(0.2, 10.0),
            fine_coarse_mm: get("fine_coarse_mm", base.fine_coarse_mm).clamp(0.2, 20.0),
            fine_leather_mm: get("fine_leather_mm", base.fine_leather_mm).clamp(0.2, 20.0),
            fine_scratches: get("fine_scratches", base.fine_scratches).clamp(0.0, 2.0),
            fine_shine: get("fine_shine", base.fine_shine).clamp(0.0, 3.0),
            fine_coat: unit("fine_coat", base.fine_coat),
            fine_gaps: get("fine_gaps", base.fine_gaps).clamp(0.0, 20.0),
        }
    }

    /// What the surface is made of. A texture that asks for more than one
    /// kind is an eye before it is hair, hair before it is water, and skin
    /// before it is a garment.
    pub fn kind(&self) -> SurfaceKind {
        if self.eye_shader > 0.5 {
            SurfaceKind::Eye
        } else if self.hair_shader > 0.5 {
            SurfaceKind::Hair
        } else if self.wet_shader > 0.5 {
            SurfaceKind::WetLine
        } else if self.fine_metres > 0.0 && self.skin_sss <= 0.0 && self.skin_sheen <= 0.0 {
            SurfaceKind::Fine
        } else {
            SurfaceKind::Plain
        }
    }

    /// Whether the alpha of the colour texture holds the distance to panel
    /// gaps (`fine_gaps`), and not what shines through.
    pub fn has_gaps_in_alpha(&self) -> bool {
        self.kind() == SurfaceKind::Fine && self.fine_gaps > 0.0
    }

    /// Whether it is living skin, which light goes into.
    pub fn is_flesh(&self) -> bool {
        self.kind() == SurfaceKind::Plain && (self.skin_sss > 0.0 || self.skin_sheen > 0.0)
    }

    /// Sets what the surface's kind reads in `params` (`MapParams::kind_a`
    /// to `kind_d`). `diffuse` is the surface's texture, which a colour that
    /// takes the texture's place is weighed against.
    /// `known` finds the brightness of a part of that texture, and counts it
    /// when nobody did before.
    fn set_kind(&self, params: &mut MapParams, diffuse: Option<&TextureIr>, known: &Known) {
        let tint = |tint: [f32; 3], colour: [f32; 3], bright: &dyn Fn() -> Option<f32>| {
            if colour[0] < 0.0 {
                return Vec3::from_array(tint).extend(0.0);
            }
            let bright = bright().unwrap_or(0.35).max(0.02);
            (Vec3::from_array(colour) * Vec3::from_array(tint)).extend(bright)
        };
        match self.kind() {
            SurfaceKind::Plain => {}
            SurfaceKind::Eye => {
                let (inner, outer) = (self.eye_iris_r * 0.42, self.eye_iris_r * 0.92);
                params.kind_a = Vec4::new(
                    self.eye_iris_r,
                    self.eye_pupil,
                    self.eye_rough,
                    self.eye_ring,
                );
                let bright = || {
                    mean_brightness(diffuse?, |uv| {
                        let from = uv.distance(Vec2::splat(0.5));
                        from > inner && from < outer
                    })
                };
                params.kind_b = tint(self.eye_tint, self.eye_color, &|| {
                    known(self.eye_iris_r.to_bits(), &bright)
                });
                params.kind_c = Vec3::from_array(self.sclera_tint).extend(self.sclera_rough);
                params.kind_d = Vec4::new(
                    self.eye_caustic,
                    self.eye_occlusion,
                    self.eye_depth,
                    self.eye_light_size,
                );
            }
            SurfaceKind::WetLine => {
                params.kind_a = Vec4::new(
                    self.wet_rough,
                    self.wet_strength,
                    self.wet_shadow,
                    self.wet_light_size,
                );
            }
            SurfaceKind::Hair => {
                params.kind_a = Vec4::new(
                    self.hair_shift,
                    self.hair_shine,
                    self.hair_through,
                    self.hair_vary,
                );
                params.kind_b = tint(self.hair_tint, self.hair_color, &|| {
                    known(0, &|| mean_brightness(diffuse?, |_| true))
                });
                params.kind_c = Vec4::new(
                    self.hair_root,
                    self.hair_rough,
                    if self.hair_flow > 0.5 { 1.0 } else { 0.0 },
                    self.hair_inside,
                );
            }
            SurfaceKind::Fine => self.set_fine(params, diffuse),
        }
    }

    /// Sets what a fine surface reads: how often each picture repeats across
    /// the texture, how steep its relief is, and how strong its light and
    /// dark are, each in the order of `Family::ALL`.
    fn set_fine(&self, params: &mut MapParams, diffuse: Option<&TextureIr>) {
        // The texels are square, so a texture that is half as high as it is
        // wide covers half as many metres that way.
        let high = diffuse
            .filter(|ir| ir.width > 0 && ir.height > 0)
            .map_or(1.0, |ir| ir.height as f32 / ir.width as f32);
        let gaps = self.fine_gaps / 1000.0;
        params.kind_a = Vec4::new(high, self.fine_shine, self.fine_strength, gaps);
        let each = |of: &dyn Fn(Family) -> f32| Vec4::from_array(Family::ALL.map(of));
        params.kind_b = each(&|family| {
            let one = match family {
                Family::Hard => 1.0,
                Family::Leather => self.fine_leather_mm,
                Family::FineCloth => self.fine_weave_mm,
                Family::CoarseCloth => self.fine_coarse_mm,
            };
            self.fine_metres * 1000.0 / (family.across() * one)
        });
        let strong = |family| {
            self.fine_strength
                * if family == Family::Hard {
                    self.fine_scratches
                } else {
                    1.0
                }
        };
        params.kind_c = each(&|family| family.steepest() * strong(family));
        params.kind_d = each(&|family| family.shade() * strong(family));
    }

    /// Where the relief starts and ends fading, in metres: the far end is
    /// at least 1 m past the near end.
    pub fn fade(&self) -> [f32; 2] {
        let [near, far] = self.parallax_fade;
        [near, far.max(near + 1.0)]
    }

    /// How far, in metres, the occlusion of a height map whose relief is
    /// `relief` metres reaches: `height_occlusion_reach` times the relief,
    /// from OCCLUSION_REACH_LEAST to OCCLUSION_REACH_MOST.
    pub fn occlusion_reach(&self, relief: f32) -> f32 {
        (relief * self.height_occlusion_reach).clamp(OCCLUSION_REACH_LEAST, OCCLUSION_REACH_MOST)
    }

    /// The paint coat's values (`MapParams::paint`).
    pub fn paint(&self) -> Vec4 {
        Vec4::new(
            self.clear_coat,
            self.clear_coat_roughness,
            self.paint_roughen,
            self.clear_coat_highlight,
        )
    }

    /// The skin micro-detail and oil lobe values (`MapParams::skin`).
    pub fn skin(&self) -> Vec4 {
        Vec4::new(
            self.skin_micro_scale,
            self.skin_micro_strength,
            self.skin_oil_roughness,
            self.skin_oil_strength,
        )
    }
}

/// The suffixes of a texture's companion maps: its normal map, its
/// roughness and metalness map, its glow map, its height map and, for skin,
/// the relief of the wrinkles that a moving face makes.
pub const COMPANION_SUFFIXES: [&str; 5] = ["_n", "_rm", "_e", "_h", "_w"];

/// How far (metres) the white of a `_w` picture stands above its black where
/// `MaterialLook::wrinkles` is 1. The skin at rest is halfway between them.
pub const WRINKLE_RELIEF: f32 = 0.0012;

/// The companion maps of `texture` that `viewer::textures` loads with it
/// when a mod's override folder holds them (`Resolver::mod_only_texture`):
/// each one's file name, such as `<texture>_h`, and the key it is kept
/// under in the area's textures (`companion_key`).
pub fn companions(texture: &str) -> [(String, String); 5] {
    let lower = texture.to_ascii_lowercase();
    let owner = maps_of(&lower);
    COMPANION_SUFFIXES.map(|suffix| (format!("{owner}{suffix}"), companion_key(owner, suffix)))
}

/// The texture whose companion maps `texture` uses. The underwear of the hero
/// bodies comes in five colours, such as `mpfbm_undw_olive`. All of them have
/// the maps of `mpfbm_undw`.
fn maps_of(texture: &str) -> &str {
    const UNDERWEAR: &str = "_undw";
    match texture.find("_undw_") {
        Some(at) if texture.starts_with("mpfb") => &texture[..at + UNDERWEAR.len()],
        _ => texture,
    }
}

/// The key a companion map of `texture` is kept under in an area's
/// textures: `<texture>.kjk_h` for its height map. No texture's name holds
/// `.kjk`, so a texture the game draws under the companion map's own name,
/// such as Darth Bandon's head `n_darthband01_h`, is never taken for it.
pub fn companion_key(texture: &str, suffix: &str) -> String {
    format!("{}.kjk{suffix}", maps_of(&texture.to_ascii_lowercase()))
}

/// The maps of one area's materials, kept by its `Spawner`.
#[derive(Debug, Default)]
pub struct AreaMaps {
    pub look: MaterialLook,
    /// The `[texture.<name>]` tables of the area's look file, by the
    /// texture's name in lower case.
    pub textures: HashMap<String, Vec<(String, f32)>>,
    /// The area's prepared height maps (`prepare_height_aux`), by the
    /// height map's name.
    pub prepared: HashMap<String, (Handle<Image>, PreparedHeight)>,
    /// The height maps that are one height everywhere, which are not drawn.
    pub flat: std::collections::HashSet<String>,
    counted: std::cell::RefCell<Counted>,
}

/// What the maps ask of the texels of a texture. To read all texels of a
/// large texture takes milliseconds, so the thread that reads a character
/// does it before the frame that spawns the character (`AreaMaps::count`).
#[derive(Debug, Clone, Default)]
pub struct Counted {
    /// Whether each `_rm` map asked about has a paint coat (`rm_has_coat`).
    coats: HashMap<String, bool>,
    /// How bright each texture is whose brightness a colour is weighed
    /// against (`mean_brightness`). The second part of the key holds the bits
    /// of the radius of the iris for an eye, and 0 for any other surface.
    bright: HashMap<(String, u32), Option<f32>>,
}

impl AreaMaps {
    /// The maps of an area whose look file is `look`, with its height maps
    /// prepared (`prepare_height_aux`). `add` makes an image of a prepared
    /// map.
    pub fn of_area(
        look: Option<&toml_edit::Table>,
        models: &[crate::viewer::Placed],
        textures: &BTreeMap<String, TextureIr>,
        mut add: impl FnMut(&TextureIr) -> Handle<Image>,
    ) -> AreaMaps {
        let mut maps = AreaMaps::default();
        if let Some(table) = look {
            maps.look = MaterialLook::from_table(table);
            maps.textures = texture_tables(table);
        }
        let start = std::time::Instant::now();
        for (texture, per_metre) in height_uv_scales(models, textures) {
            let height = companion_key(&texture, "_h");
            let Some(ir) = textures.get(&height) else {
                continue;
            };
            let look = maps.look_of(&texture, textures);
            if look.parallax_depth <= 0.0 {
                continue;
            }
            match prepare_height_aux(ir, &look, per_metre) {
                HeightPrep::Packed(aux, prepared) => {
                    maps.prepared.insert(height, (add(&aux), prepared));
                }
                HeightPrep::Flat => {
                    maps.flat.insert(height);
                }
                HeightPrep::Unpacked => {}
            }
        }
        if !maps.prepared.is_empty() {
            info!(
                "prepared {} height maps in {:.1} ms",
                maps.prepared.len(),
                start.elapsed().as_secs_f64() * 1000.0
            );
        }
        maps
    }

    /// The same look and prepared height maps, for another spawner in the
    /// same area.
    pub fn share(&self) -> AreaMaps {
        AreaMaps {
            look: self.look,
            textures: self.textures.clone(),
            prepared: self.prepared.clone(),
            flat: self.flat.clone(),
            counted: Default::default(),
        }
    }

    /// Reads the texels of `textures` that the materials of `ir` ask about.
    pub fn count(
        &self,
        ir: &asset_odyssey::model::ModelIr,
        textures: &BTreeMap<String, TextureIr>,
    ) {
        for texture in ir.meshes.iter().filter_map(|part| part.texture.as_deref()) {
            let with_rm = textures.contains_key(&companion_key(texture, "_rm"));
            let there = |name: &str| textures.contains_key(name).then(Handle::default);
            self.of(texture, with_rm, false, there, textures);
        }
    }

    /// What was counted for these maps, for `know`.
    pub fn counted(&self) -> Counted {
        self.counted.borrow().clone()
    }

    /// Takes over what another thread counted for the same textures.
    pub fn know(&mut self, counted: Counted) {
        self.counted = counted.into();
    }

    /// How the maps of `texture` are drawn: the area's look, under what the
    /// texture's own TXI sets for its kind (`own_tuning_of`), under what its
    /// companion maps' TXI set (`TextureFacts::tuning`, in the order of
    /// `COMPANION_SUFFIXES`), under the area look file's table for it. A
    /// texture that neither tunes takes the area's look as it is.
    pub fn look_of(&self, texture: &str, irs: &BTreeMap<String, TextureIr>) -> MaterialLook {
        let lower = texture.to_ascii_lowercase();
        let mut look = self.look;
        if let Some(ir) = irs.get(&lower)
            && !ir.facts.tuning.is_empty()
        {
            look = look.tuned(&ir.facts.tuning);
        }
        for suffix in COMPANION_SUFFIXES {
            if let Some(ir) = irs.get(&companion_key(&lower, suffix))
                && !ir.facts.tuning.is_empty()
            {
                look = look.tuned(&ir.facts.tuning);
            }
        }
        match self.textures.get(&lower) {
            Some(tuning) => look.tuned(tuning),
            None => look,
        }
    }

    /// The maps of a material whose diffuse texture is `texture`: its glow
    /// map and height map, found by `handle`, and its paint coat when it has
    /// a `_rm` map (`with_rm`) whose texture `irs` holds. Its height map is
    /// left out unless `relief` allows it. A surface of a kind of its own
    /// (`SurfaceKind`) takes neither a paint coat nor a height map. Only the
    /// painted plates of a fine surface can have a coat (`fine_coat`). None when
    /// it has no kind and none of the maps, or when `look` turns all of them
    /// off.
    pub fn of(
        &self,
        texture: &str,
        with_rm: bool,
        relief: bool,
        handle: impl Fn(&str) -> Option<Handle<Image>>,
        irs: &BTreeMap<String, TextureIr>,
    ) -> Option<MaterialMaps> {
        let look = &self.look_of(texture, irs);
        let [_, rm, glow, height, folds] =
            COMPANION_SUFFIXES.map(|suffix| companion_key(texture, suffix));
        let emissive = handle(glow.as_str()).filter(|_| look.emissive_strength > 0.0);
        let kind = look.kind();
        let plain = kind == SurfaceKind::Plain;
        let height_map = handle(height.as_str()).filter(|_| {
            plain && relief && look.parallax_depth > 0.0 && !self.flat.contains(&height)
        });
        let fine_coat = with_rm && kind == SurfaceKind::Fine && look.fine_coat > 0.0;
        let coat = with_rm
            && plain
            && (look.clear_coat > 0.0 || look.skin_sss > 0.0 || look.skin_sheen > 0.0)
            && *(self.counted.borrow_mut().coats)
                .entry(rm.clone())
                .or_insert_with(|| irs.get(&rm).is_some_and(rm_has_coat))
            || fine_coat;
        if emissive.is_none() && height_map.is_none() && !coat && plain {
            return None;
        }
        let mut params = MapParams::default();
        let diffuse = irs.get(&texture.to_ascii_lowercase());
        look.set_kind(&mut params, diffuse, &|part, count| {
            let mut counted = self.counted.borrow_mut();
            let key = (texture.to_ascii_lowercase(), part);
            *counted.bright.entry(key).or_insert_with(count)
        });
        if emissive.is_some() {
            params.glow.x = look.emissive_strength;
        }
        let mut height_aux = None;
        let mut wrinkles = None;
        if height_map.is_some() {
            let prepared = self.prepared.get(&height);
            let relief = prepared.map_or_else(
                || irs.get(&height).and_then(height_relief).unwrap_or(0.25) * look.parallax_depth,
                |(_, prepared)| prepared.relief,
            );
            let reach = look.occlusion_reach(relief);
            params.glow.y = relief;
            params.parallax = Vec4::new(
                look.parallax_depth,
                look.parallax_shadow,
                look.fade()[0],
                look.fade()[1],
            );
            params.height_light = Vec4::new(
                look.height_occlusion,
                look.height_lamp_shadows,
                reach,
                look.height_occlusion_specular,
            );
            if let Some((aux, prepared)) = prepared {
                height_aux = Some(aux.clone());
                params.height_bounds = Vec4::new(
                    prepared.min_depth,
                    prepared.max_depth,
                    prepared.aux_mip_offset,
                    0.0,
                );
            }
        }
        if fine_coat {
            params.paint = look.paint().with_x(look.fine_coat);
        } else if coat {
            if look.skin_sss > 0.0 || look.skin_sheen > 0.0 {
                // Living skin replaces the default `clear_coat = 1.0` car-paint
                // layer with the dual-lobe sebum oil specular model so skin never
                // receives waxy varnish or mirror SSR.
                // When `skin_def_masks > 0.5`, `paint.yzw` carries live `(k_D, k_F, 1.0)`
                // while `paint.x` stays `0.0` (clearcoat off).
                params.paint = if look.skin_def_masks > 0.5 {
                    Vec4::new(0.0, 0.72, 0.95, 1.0)
                } else {
                    Vec4::ZERO
                };
                params.glow.z = look.skin_sss;
                params.glow.w = look.skin_sheen;
                params.skin = look.skin();
                // With the body's masks the green is a muscle mask, not a
                // thickness.
                let thin = if look.skin_def_masks > 0.5 {
                    0.0
                } else {
                    look.skin_thin
                };
                params.tone = Vec3::from_array(look.skin_tone).extend(thin);
                let smiles = if look.skin_folds < 0.0 {
                    look.wrinkles
                } else {
                    look.skin_folds
                };
                wrinkles = handle(folds.as_str())
                    .filter(|_| look.wrinkles.max(smiles).max(look.skin_flush) > 0.0);
                if wrinkles.is_some() {
                    params.kind_a.x = look.wrinkles * WRINKLE_RELIEF;
                    params.kind_a.w = smiles * WRINKLE_RELIEF;
                    params.kind_b = Vec4::new(look.skin_flush, 0.0, 0.0, 0.0);
                }
                params.kind_a.y = look.skin_film;
                params.kind_a.z = look.skin_film_size;
            } else {
                params.paint = look.paint();
            }
        }
        Some(MaterialMaps {
            params,
            emissive,
            height: height_map,
            height_aux,
            wrinkles,
            coat,
            kind,
            keeps_coverage: diffuse.is_some_and(|ir| ir.facts.coverage.is_some()),
        })
    }
}

/// The `[texture.<name>]` tables of a look file's `table`: each texture's
/// numbers for `MaterialLook`'s keys, by its name in lower case. A key
/// that is not one of `KEYS` is reported and left out.
fn texture_tables(table: &toml_edit::Table) -> HashMap<String, Vec<(String, f32)>> {
    let Some(textures) = table.get("texture").and_then(toml_edit::Item::as_table) else {
        return HashMap::new();
    };
    (textures.iter())
        .filter_map(|(name, item)| {
            let Some(own) = item.as_table() else {
                warn!("look file: texture.{name} is not a table, it is left out");
                return None;
            };
            let mut tuning = Vec::new();
            for (key, _) in own.iter() {
                if COLOUR_KEYS.contains(&key) {
                    if let Some(rgb) = crate::look_file::vec3(own, key) {
                        tuning.extend(channels(key).into_iter().zip(rgb));
                    }
                } else if KEYS.contains(&key) {
                    if let Some(value) = crate::look_file::number(own, key) {
                        tuning.push((key.to_string(), value));
                    }
                } else {
                    warn!("look file: texture.{name}.{key} is not a material key");
                }
            }
            Some((name.to_ascii_lowercase(), tuning))
        })
        .collect()
}

/// The least and the most reach of a height map's occlusion, in metres
/// (`MaterialLook::height_occlusion_reach`).
pub const OCCLUSION_REACH_LEAST: f32 = 0.08;
pub const OCCLUSION_REACH_MOST: f32 = 0.8;

/// The RGBA bytes of the first mip of `ir` at most 256 texels wide, or
/// `None` when the texture is stored as neither plain RGBA nor BC7.
fn small_rgba(ir: &TextureIr) -> Option<Cow<'_, [u8]>> {
    if ir.cube {
        return None;
    }
    if ir.encoding == Encoding::Bc7 {
        return ir.small_rgba(256).map(|(rgba, ..)| Cow::Owned(rgba));
    }
    if ir.encoding != Encoding::Rgba8 {
        return None;
    }
    let level = (0..ir.mips.len())
        .find(|&level| (ir.width >> level) <= 256)
        .unwrap_or(ir.mips.len().checked_sub(1)?);
    ir.mips
        .get(level)
        .map(Vec::as_slice)
        .filter(|m| m.len() >= 4)
        .map(Cow::Borrowed)
}

/// The mean brightness, from 0 to 1, of the stored colour of `ir` where
/// `counts` holds, given a place in the texture. A texel counts as much as
/// its alpha covers. None when nothing counts. It reads a small level, which
/// is enough for a mean.
pub fn mean_brightness(ir: &TextureIr, counts: impl Fn(Vec2) -> bool) -> Option<f32> {
    if ir.cube {
        return None;
    }
    let level = (0..ir.mips.len())
        .find(|&level| (ir.width >> level) <= 512)
        .unwrap_or(ir.mips.len().checked_sub(1)?);
    let bytes = ir.mips.get(level)?;
    let wide = (ir.width >> level).max(1);
    let mut sums = Vec2::ZERO;
    let mut add = |place: Vec2, rgb: [f32; 3], alpha: f32| {
        if counts(place) {
            let bright = (0.299 * rgb[0] + 0.587 * rgb[1] + 0.114 * rgb[2]) / 255.0;
            sums += Vec2::new(bright * alpha, alpha);
        }
    };
    let high = (ir.height >> level).max(1);
    let size = Vec2::new(wide as f32, high as f32);
    let unpacked;
    let texels = match ir.encoding {
        Encoding::Rgba8 => Some(bytes),
        Encoding::Bc7 => {
            unpacked = level_rgba(ir.encoding, bytes, wide as usize, high as usize)?;
            Some(&unpacked)
        }
        _ => None,
    };
    if let Some(texels) = texels {
        for (at, texel) in texels.as_chunks::<4>().0.iter().enumerate() {
            let at = at as u32;
            let place = Vec2::new((at % wide) as f32 + 0.5, (at / wide) as f32 + 0.5) / size;
            add(
                place,
                [texel[0], texel[1], texel[2]].map(f32::from),
                f32::from(texel[3]) / 255.0,
            );
        }
    } else {
        let (colour, block_size) = bc_layout(ir.encoding)?;
        let across = wide.div_ceil(4);
        for (at, block) in bytes.chunks_exact(block_size).enumerate() {
            let at = at as u32;
            let place = Vec2::new((at % across) as f32 + 0.5, (at / across) as f32 + 0.5) * 4.0;
            // The middle of a block's two end colours is near its mean.
            let ends = [colour, colour + 2].map(|from| {
                let packed = u16::from_le_bytes([block[from], block[from + 1]]);
                [
                    f32::from(packed >> 11) * 255.0 / 31.0,
                    f32::from((packed >> 5) & 63) * 255.0 / 63.0,
                    f32::from(packed & 31) * 255.0 / 31.0,
                ]
            });
            let alpha = match ir.encoding {
                Encoding::Bc3 => (f32::from(block[0]) + f32::from(block[1])) / 510.0,
                _ => 1.0,
            };
            let mean = [0, 1, 2].map(|c| (ends[0][c] + ends[1][c]) * 0.5);
            add(place / size, mean, alpha);
        }
    }
    (sums.y > 1e-3).then(|| sums.x / sums.y)
}

/// Readies a single `_rm` map for the shader (`settle_rm_maps`), and caches
/// its paint-coat flag on `TextureFacts::rm_has_coat` while pixels are present.
pub fn settle_rm_map(name: &str, ir: &mut TextureIr) {
    if name.ends_with(".kjk_rm") && !ir.is_cube() {
        if rm_without_cavity(ir) {
            // The blue of BC7 blocks cannot be set in place.
            if ir.encoding == Encoding::Bc7 {
                warn!(
                    "{name}: the blue of this BC7 map is 0 everywhere, so it is unpacked and \
                     takes four times the memory. Set its blue to 255 before compiling it."
                );
                *ir = ir.decoded();
            }
            open_cavity(ir);
        }
        if ir.has_pixels() {
            ir.facts.rm_has_coat = Some(rm_has_coat_from_pixels(ir));
        }
    }
}

/// Readies the area's `_rm` maps for the shader. A `_rm` map's blue is the
/// cavity: 0 is a fully closed recess and 255 open surface. A map whose blue
/// is 0 everywhere holds no cavity at all, so its blue is set to 255, and
/// it leaves the light whole.
pub fn settle_rm_maps(textures: &mut BTreeMap<String, TextureIr>) {
    for (name, ir) in textures.iter_mut() {
        settle_rm_map(name, ir);
    }
}

/// The bits of a BC1 or BC3 colour endpoint's blue: the low 5 bits of its
/// first byte (the endpoint is RGB 5:6:5, stored little-endian).
const BC_BLUE: u8 = 0x1f;

/// The offsets in a block of its colour endpoints, and the block's size.
fn bc_layout(encoding: Encoding) -> Option<(usize, usize)> {
    match encoding {
        Encoding::Bc1 | Encoding::Bc1Holes => Some((0, 8)),
        Encoding::Bc3 => Some((8, 16)),
        Encoding::Rgba8 | Encoding::Rgba16Float | Encoding::Bc5 | Encoding::Bc7 => None,
    }
}

/// Whether a `_rm` map's blue is 0 at every texel of its largest level.
fn rm_without_cavity(ir: &TextureIr) -> bool {
    let Some(top) = ir.mips.first() else {
        return false;
    };
    match ir.encoding {
        Encoding::Rgba8 => top.as_chunks::<4>().0.iter().all(|texel| texel[2] == 0),
        Encoding::Rgba16Float | Encoding::Bc5 => false,
        Encoding::Bc7 => fmt_odyssey::dxt::bc7_without_blue(top),
        encoding => {
            let Some((colour, size)) = bc_layout(encoding) else {
                return false;
            };
            top.chunks_exact(size)
                .all(|block| block[colour] & BC_BLUE == 0 && block[colour + 2] & BC_BLUE == 0)
        }
    }
}

/// Sets the blue of every texel of every level to 255. In a BC1 or BC3
/// block, both colour endpoints' blue becomes the most, which every texel
/// mixed from them takes. The endpoints keep their order, since both gain
/// the same low bits.
fn open_cavity(ir: &mut TextureIr) {
    let encoding = ir.encoding;
    for level in &mut ir.mips {
        match encoding {
            Encoding::Rgba8 => level
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .for_each(|texel| texel[2] = 255),
            Encoding::Rgba16Float => {}
            encoding => {
                if let Some((colour, size)) = bc_layout(encoding) {
                    for block in level.chunks_exact_mut(size) {
                        block[colour] |= BC_BLUE;
                        block[colour + 2] |= BC_BLUE;
                    }
                }
            }
        }
    }
}

/// Whether a `_rm` map has texels whose alpha is under 1, which carry the
/// paint coat (`MapParams::paint`). A BC1 map has no such alpha.
///
/// Uses the cached value in `TextureFacts::rm_has_coat` when available so
/// post-strip metadata queries remain accurate.
pub fn rm_has_coat(ir: &TextureIr) -> bool {
    if let Some(cached) = ir.facts.rm_has_coat {
        return cached;
    }
    rm_has_coat_from_pixels(ir)
}

fn rm_has_coat_from_pixels(ir: &TextureIr) -> bool {
    let Some(top) = ir.mips.first() else {
        return false;
    };
    match ir.encoding {
        Encoding::Rgba8 => top.as_chunks::<4>().0.iter().any(|texel| texel[3] < 255),
        Encoding::Bc3 => top
            .as_chunks::<16>()
            .0
            .iter()
            .any(|block| bc3_alpha_under_one(block)),
        Encoding::Bc7 => fmt_odyssey::dxt::bc7_see_through(top),
        Encoding::Bc1 | Encoding::Bc1Holes | Encoding::Bc5 | Encoding::Rgba16Float => false,
    }
}

/// Whether any texel of a BC3 block has an alpha under 255.
fn bc3_alpha_under_one(block: &[u8]) -> bool {
    let (a0, a1) = (block[0], block[1]);
    let bits = block[2..8]
        .iter()
        .rev()
        .fold(0u64, |bits, &byte| (bits << 8) | u64::from(byte));
    (0..16).any(|texel| {
        let index = (bits >> (3 * texel)) & 7;
        let alpha = match index {
            0 => a0,
            1 => a1,
            // With a0 at or under a1, index 6 is 0 and index 7 is 255.
            6 if a0 <= a1 => 0,
            7 if a0 <= a1 => 255,
            // Every other index mixes a0 and a1, so it is 255 only where
            // both are.
            _ => {
                if a0 == 255 && a1 == 255 {
                    255
                } else {
                    0
                }
            }
        };
        alpha < 255
    })
}

/// A height map's relief: from its deepest to its highest parts, as a share
/// of the depth that `MaterialLook::parallax_depth` gives its black (the surface
/// is at 128 of 255). The lowest and the highest 1% of its texels are left
/// out, so that a few specks do not count.
pub fn height_relief(ir: &TextureIr) -> Option<f32> {
    let rgba = small_rgba(ir)?;
    let mut counts = [0u32; 256];
    for texel in rgba.as_chunks::<4>().0 {
        counts[usize::from(texel[0])] += 1;
    }
    let total: u32 = counts.iter().sum();
    let edge = total / 100;
    let mut seen = 0;
    let low = counts
        .iter()
        .position(|&n| {
            seen += n;
            seen > edge
        })
        .unwrap_or(0);
    seen = 0;
    let high = 255
        - counts
            .iter()
            .rev()
            .position(|&n| {
                seen += n;
                seen > edge
            })
            .unwrap_or(0);
    Some(high.saturating_sub(low) as f32 / 128.0)
}

/// Depth bounds and relief derived from a height map at area load time.
#[derive(Clone, Copy, Debug)]
pub struct PreparedHeight {
    /// Relief in metres (`height_relief(ir) * parallax_depth`).
    pub relief: f32,
    /// Minimum depth in the map (`clamp((128 - max_h) / 128, -0.25, 1.0)`).
    pub min_depth: f32,
    /// Maximum depth in the map (`clamp((128 - min_h) / 128, -0.25, 1.0)`).
    pub max_depth: f32,
    /// Mip shift between `height_texture` and `height_aux` (`log2(h_w / aux_w)`).
    pub aux_mip_offset: f32,
}

const HEIGHT_PARALLAX_RAISE: f32 = 0.25;
const HEIGHT_AO_GRAIN: f32 = 0.2;
const HEIGHT_AO_GRAIN_LEAST: f32 = 0.001;
const HEIGHT_AO_C22: f32 = 0.923_879_5;
const HEIGHT_AO_S22: f32 = 0.382_683_43;
const HEIGHT_AO_DIRS: [[f32; 2]; 8] = [
    [HEIGHT_AO_C22, HEIGHT_AO_S22],
    [HEIGHT_AO_S22, HEIGHT_AO_C22],
    [-HEIGHT_AO_S22, HEIGHT_AO_C22],
    [-HEIGHT_AO_C22, HEIGHT_AO_S22],
    [-HEIGHT_AO_C22, -HEIGHT_AO_S22],
    [-HEIGHT_AO_S22, -HEIGHT_AO_C22],
    [HEIGHT_AO_S22, -HEIGHT_AO_C22],
    [HEIGHT_AO_C22, -HEIGHT_AO_S22],
];

#[inline]
fn height_depth_from_f32(h: f32) -> f32 {
    ((128.0 - h) / 128.0).clamp(-HEIGHT_PARALLAX_RAISE, 1.0)
}

#[inline]
fn height_depth_from_u8(h: u8) -> f32 {
    height_depth_from_f32(f32::from(h))
}

fn weighted_median(samples: &mut [(f32, f32)]) -> Option<f32> {
    if samples.is_empty() {
        return None;
    }
    samples.sort_by(|a, b| a.1.total_cmp(&b.1));
    let total: f32 = samples.iter().map(|(a, _)| *a).sum();
    if total <= 0.0 {
        return None;
    }
    let half = total * 0.5;
    let mut acc = 0.0;
    for &(area, val) in samples.iter() {
        acc += area;
        if acc >= half {
            return Some(val);
        }
    }
    samples.last().map(|&(_, val)| val)
}

/// Computes the area-weighted median UV-per-metre scale `[u_per_m, v_per_m]`
/// for every diffuse texture that has a height map (`companion_key`) in
/// `textures`.
pub fn height_uv_scales(
    models: &[crate::viewer::Placed],
    textures: &std::collections::BTreeMap<String, TextureIr>,
) -> HashMap<String, [f32; 2]> {
    let height_bases: std::collections::HashSet<&str> = textures
        .keys()
        .filter_map(|k| k.strip_suffix(".kjk_h"))
        .collect();
    if height_bases.is_empty() {
        return HashMap::new();
    }
    let mut u_samples: HashMap<String, Vec<(f32, f32)>> = HashMap::new();
    let mut v_samples: HashMap<String, Vec<(f32, f32)>> = HashMap::new();
    for placed in models {
        let frame = crate::scene::placement(placed);
        for mesh in placed.ir.meshes.iter().chain(placed.ir.folded.iter()) {
            let Some(tex) = mesh.texture.as_deref() else {
                continue;
            };
            let lower = tex.to_ascii_lowercase();
            if !height_bases.contains(lower.as_str()) {
                continue;
            }
            if mesh.uv1.len() != mesh.positions.len() || mesh.node >= placed.ir.nodes.len() {
                continue;
            }
            let world = frame * crate::scene::to_mat4(&placed.ir.nodes[mesh.node].world);
            let us = u_samples.entry(lower.clone()).or_default();
            let vs = v_samples.entry(lower).or_default();
            for tri in mesh.indices.as_chunks::<3>().0 {
                let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
                if i0 >= mesh.positions.len()
                    || i1 >= mesh.positions.len()
                    || i2 >= mesh.positions.len()
                {
                    continue;
                }
                let p0 = world.transform_point3(Vec3::from_array(mesh.positions[i0]));
                let p1 = world.transform_point3(Vec3::from_array(mesh.positions[i1]));
                let p2 = world.transform_point3(Vec3::from_array(mesh.positions[i2]));
                let dp1 = p1 - p0;
                let dp2 = p2 - p0;
                let face = dp1.cross(dp2);
                let area2 = face.length();
                if area2 <= 1e-8 {
                    continue;
                }
                let n = face / area2;
                let dp2perp = n.cross(dp2);
                let dp1perp = dp1.cross(n);
                let det = dp1.dot(dp2perp);
                if det.abs() <= 1e-10 {
                    continue;
                }
                let uv0 = mesh.uv1[i0];
                let duv1 = [mesh.uv1[i1][0] - uv0[0], mesh.uv1[i1][1] - uv0[1]];
                let duv2 = [mesh.uv1[i2][0] - uv0[0], mesh.uv1[i2][1] - uv0[1]];
                let inv_det = 1.0 / det;
                let grad_u = (dp2perp * duv1[0] + dp1perp * duv2[0]) * inv_det;
                let grad_v = (dp2perp * duv1[1] + dp1perp * duv2[1]) * inv_det;
                let lu = grad_u.length();
                let lv = grad_v.length();
                let area = area2 * 0.5;
                if lu.is_finite() && lu > 1e-6 && lv.is_finite() && lv > 1e-6 {
                    us.push((area, lu));
                    vs.push((area, lv));
                }
            }
        }
    }
    let mut scales = HashMap::new();
    for (tex, mut us) in u_samples {
        let Some(mut vs) = v_samples.remove(&tex) else {
            continue;
        };
        if let (Some(u), Some(v)) = (weighted_median(&mut us), weighted_median(&mut vs)) {
            scales.insert(tex, [u, v]);
        }
    }
    scales
}

/// Separable 3×3 extrema dilation (`is_max == true` for max, `false` for min)
/// of a single-channel `w × h` plane.
fn dilate_extrema_3x3(src: &[u8], w: usize, h: usize, clamp_edge: bool, is_max: bool) -> Vec<u8> {
    let combine = |a: u8, b: u8| if is_max { a.max(b) } else { a.min(b) };
    let mut horiz = vec![0u8; w * h];
    let idx = |v: isize, len: usize| -> usize {
        if clamp_edge {
            v.clamp(0, len as isize - 1) as usize
        } else {
            v.rem_euclid(len as isize) as usize
        }
    };
    let horiz_rows = |dst: &mut [u8], y_start: usize| {
        for (dy, row_out) in dst.chunks_exact_mut(w).enumerate() {
            let y = y_start + dy;
            let row_in = &src[y * w..(y + 1) * w];
            if w == 1 {
                row_out[0] = row_in[0];
                continue;
            }
            let left0 = row_in[idx(-1, w)];
            row_out[0] = combine(combine(left0, row_in[0]), row_in[1]);
            for x in 1..w - 1 {
                row_out[x] = combine(combine(row_in[x - 1], row_in[x]), row_in[x + 1]);
            }
            let right_last = row_in[idx(w as isize, w)];
            row_out[w - 1] = combine(combine(row_in[w - 2], row_in[w - 1]), right_last);
        }
    };
    let mut out = vec![0u8; w * h];
    let vert_rows = |dst: &mut [u8], horiz_ref: &[u8], y_start: usize| {
        for (dy, row_out) in dst.chunks_exact_mut(w).enumerate() {
            let y = y_start + dy;
            let ym = idx(y as isize - 1, h);
            let yp = idx(y as isize + 1, h);
            let r_m = &horiz_ref[ym * w..(ym + 1) * w];
            let r_0 = &horiz_ref[y * w..(y + 1) * w];
            let r_p = &horiz_ref[yp * w..(yp + 1) * w];
            for x in 0..w {
                row_out[x] = combine(combine(r_m[x], r_0[x]), r_p[x]);
            }
        }
    };
    let default_threads = if w * h >= 1_048_576 {
        std::thread::available_parallelism()
            .map(std::num::NonZeroUsize::get)
            .unwrap_or(1)
            .min(h)
    } else {
        1
    };
    let (threads, _permits) = rules::task_budget::acquire_workers(default_threads);
    if threads <= 1 {
        horiz_rows(&mut horiz, 0);
        vert_rows(&mut out, &horiz, 0);
    } else {
        let rows_per = h.div_ceil(threads);
        std::thread::scope(|s| {
            for (t, chunk) in horiz.chunks_mut(rows_per * w).enumerate() {
                let y0 = t * rows_per;
                s.spawn(move || horiz_rows(chunk, y0));
            }
        });
        let horiz_ref = horiz.as_slice();
        std::thread::scope(|s| {
            for (t, chunk) in out.chunks_mut(rows_per * w).enumerate() {
                let y0 = t * rows_per;
                s.spawn(move || vert_rows(chunk, horiz_ref, y0));
            }
        });
    }
    out
}

fn downsample_extrema_2x2(
    src: &[u8],
    pw: usize,
    ph: usize,
    w: usize,
    h: usize,
    is_max: bool,
) -> Vec<u8> {
    let combine = |a: u8, b: u8| if is_max { a.max(b) } else { a.min(b) };
    let mut dst = vec![0u8; w * h];
    for y in 0..h {
        let y0 = (2 * y).min(ph - 1) * pw;
        let y1 = (2 * y + 1).min(ph - 1) * pw;
        let out_row = &mut dst[y * w..(y + 1) * w];
        for (x, out) in out_row.iter_mut().enumerate() {
            let x0 = (2 * x).min(pw - 1);
            let x1 = (2 * x + 1).min(pw - 1);
            *out = combine(
                combine(src[y0 + x0], src[y0 + x1]),
                combine(src[y1 + x0], src[y1 + x1]),
            );
        }
    }
    dst
}

#[inline]
fn sample_plane_bilinear(
    plane: &[u8],
    w: usize,
    h: usize,
    u: f32,
    v: f32,
    clamp_edge: bool,
) -> f32 {
    let fx = u * w as f32 - 0.5;
    let fy = v * h as f32 - 0.5;
    let x0 = fx.floor() as i32;
    let y0 = fy.floor() as i32;
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;
    let (ix0, ix1) = if clamp_edge {
        let max_x = w as i32 - 1;
        (
            x0.clamp(0, max_x) as usize,
            (x0 + 1).clamp(0, max_x) as usize,
        )
    } else if w.is_power_of_two() {
        let mask = w - 1;
        ((x0 as usize) & mask, ((x0 + 1) as usize) & mask)
    } else {
        let wi = w as i32;
        (x0.rem_euclid(wi) as usize, (x0 + 1).rem_euclid(wi) as usize)
    };
    let (iy0, iy1) = if clamp_edge {
        let max_y = h as i32 - 1;
        (
            y0.clamp(0, max_y) as usize,
            (y0 + 1).clamp(0, max_y) as usize,
        )
    } else if h.is_power_of_two() {
        let mask = h - 1;
        ((y0 as usize) & mask, ((y0 + 1) as usize) & mask)
    } else {
        let hi = h as i32;
        (y0.rem_euclid(hi) as usize, (y0 + 1).rem_euclid(hi) as usize)
    };
    let r0 = iy0 * w;
    let r1 = iy1 * w;
    let c00 = f32::from(plane[r0 + ix0]);
    let c10 = f32::from(plane[r0 + ix1]);
    let c01 = f32::from(plane[r1 + ix0]);
    let c11 = f32::from(plane[r1 + ix1]);
    let top = c00 + (c10 - c00) * tx;
    let bot = c01 + (c11 - c01) * tx;
    top + (bot - top) * ty
}

fn downsample_avg_2x2(src: &[u8], pw: usize, ph: usize, w: usize, h: usize) -> Vec<u8> {
    let mut dst = vec![0u8; w * h];
    for y in 0..h {
        let y0 = (2 * y).min(ph - 1) * pw;
        let y1 = (2 * y + 1).min(ph - 1) * pw;
        let out_row = &mut dst[y * w..(y + 1) * w];
        for (x, out) in out_row.iter_mut().enumerate() {
            let x0 = (2 * x).min(pw - 1);
            let x1 = (2 * x + 1).min(pw - 1);
            let sum = u16::from(src[y0 + x0])
                + u16::from(src[y0 + x1])
                + u16::from(src[y1 + x0])
                + u16::from(src[y1 + x1]);
            *out = ((sum + 2) >> 2) as u8;
        }
    }
    dst
}

/// What `prepare_height_aux` made of a height map.
pub enum HeightPrep {
    /// Its prepared companion, and what was found while making it.
    Packed(Box<TextureIr>, PreparedHeight),
    /// The height map is one height everywhere, so it shows no relief and
    /// is not drawn.
    Flat,
    /// It is not stored as plain RGBA, so the shader reads it alone.
    Unpacked,
}

/// Maximum side of a load-time auxiliary height texture (`height_aux`).
/// Keeps 8192×8192 height maps at 4096×4096 (sub-pixel crisp at close range,
/// 4× smaller VRAM and load-time cost) while 2048×2048 maps stay 1:1.
const HEIGHT_AUX_MAX_SIDE: usize = 4096;

/// Builds a companion auxiliary height texture (`height_aux_texture`, binding
/// 35) at area load time, leaving the height map (`height_texture`, binding
/// 34) untouched:
/// - `R`: precomputed `parallax_occlusion().x` (`sky^3`) at `per_metre`.
/// - `G`: precomputed `parallax_occlusion().y` (`sky_near^3`) at `per_metre`.
/// - `B`: 3×3 dilated conservative max-height mip pyramid (`>= max_q h(q)`).
/// - `A`: 3×3 dilated conservative min-height mip pyramid (`<= min_q h(q)`).
pub fn prepare_height_aux(ir: &TextureIr, look: &MaterialLook, per_metre: [f32; 2]) -> HeightPrep {
    if ir.cube || ir.encoding != Encoding::Rgba8 || ir.mips.is_empty() || look.parallax_depth <= 0.0
    {
        return HeightPrep::Unpacked;
    }
    let w0 = ir.width as usize;
    let h0 = ir.height as usize;
    if w0 == 0 || h0 == 0 || ir.mips[0].len() != w0 * h0 * 4 {
        return HeightPrep::Unpacked;
    }
    let relief = height_relief(ir).unwrap_or(0.25) * look.parallax_depth;
    let clamp_edge = ir.facts.clamp;

    // Extract single-channel height mips and exact mip-0 min/max.
    let mut h_mips: Vec<(usize, usize, Vec<u8>)> = Vec::with_capacity(ir.mips.len());
    let mut min_h = 255u8;
    let mut max_h = 0u8;
    for (level, mip) in ir.mips.iter().enumerate() {
        let w = (w0 >> level).max(1);
        let h = (h0 >> level).max(1);
        if mip.len() != w * h * 4 {
            return HeightPrep::Unpacked;
        }
        let mut plane = Vec::with_capacity(w * h);
        if level == 0 {
            for texel in mip.as_chunks::<4>().0 {
                let r = texel[0];
                min_h = min_h.min(r);
                max_h = max_h.max(r);
                plane.push(r);
            }
        } else {
            for texel in mip.as_chunks::<4>().0 {
                plane.push(texel[0]);
            }
        }
        h_mips.push((w, h, plane));
    }
    let min_depth = height_depth_from_u8(max_h);
    let max_depth = height_depth_from_u8(min_h);
    if max_depth <= min_depth {
        return HeightPrep::Flat;
    }
    // A height map stored with fewer mips than a full chain (`mipmap 0` in
    // its TXI, or a TPC that stores few) gets the rest here. So the
    // prepared map is still at most HEIGHT_AUX_MAX_SIDE wide, and its
    // pyramid still ends at one texel.
    loop {
        let (w, h, ref plane) = h_mips[h_mips.len() - 1];
        if w == 1 && h == 1 {
            break;
        }
        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        let smaller = downsample_avg_2x2(plane, w, h, nw, nh);
        h_mips.push((nw, nh, smaller));
    }

    // Build full raw max/min pyramids from height mip 0, then slice from `base_shift`
    // so level 0 of `height_aux` conservatively bounds every underlying height mip-0 texel.
    let mut base_shift = 0usize;
    while base_shift + 1 < h_mips.len()
        && h_mips[base_shift].0.max(h_mips[base_shift].1) > HEIGHT_AUX_MAX_SIDE
    {
        base_shift += 1;
    }
    // Level 0 of both pyramids is the height map's own first mip, which is
    // read in place and not copied.
    let mut raw_max: Vec<Vec<u8>> = vec![Vec::new()];
    let mut raw_min: Vec<Vec<u8>> = vec![Vec::new()];
    for level in 1..h_mips.len() {
        let (pw, ph, _) = h_mips[level - 1];
        let (w, h, _) = h_mips[level];
        let (above_max, above_min) = if level == 1 {
            (h_mips[0].2.as_slice(), h_mips[0].2.as_slice())
        } else {
            (raw_max[level - 1].as_slice(), raw_min[level - 1].as_slice())
        };
        let max = downsample_extrema_2x2(above_max, pw, ph, w, h, true);
        let min = downsample_extrema_2x2(above_min, pw, ph, w, h, false);
        raw_max.push(max);
        raw_min.push(min);
    }
    fn level_of<'a>(first: &'a [u8], pyramid: &'a [Vec<u8>], level: usize) -> &'a [u8] {
        if level == 0 {
            first
        } else {
            pyramid[level].as_slice()
        }
    }
    let aux_dims: Vec<(usize, usize)> = h_mips[base_shift..]
        .iter()
        .map(|&(w, h, _)| (w, h))
        .collect();
    let aux_levels = aux_dims.len();
    let (aw0, ah0) = aux_dims[0];

    let b_mips: Vec<Vec<u8>> = (0..aux_levels)
        .map(|i| {
            let (w, h) = aux_dims[i];
            dilate_extrema_3x3(
                level_of(&h_mips[0].2, &raw_max, base_shift + i),
                w,
                h,
                clamp_edge,
                true,
            )
        })
        .collect();
    let a_mips: Vec<Vec<u8>> = (0..aux_levels)
        .map(|i| {
            let (w, h) = aux_dims[i];
            dilate_extrema_3x3(
                level_of(&h_mips[0].2, &raw_min, base_shift + i),
                w,
                h,
                clamp_edge,
                false,
            )
        })
        .collect();

    // Precompute `parallax_occlusion()` (`sky^3`, `sky_near^3`) into R & G at `(aw0, ah0)`.
    let mut r0 = vec![255u8; aw0 * ah0];
    let mut g0 = vec![255u8; aw0 * ah0];
    if look.height_occlusion > 0.001 {
        let reach = look.occlusion_reach(relief);
        let depth = look.parallax_depth;
        let grain = (relief * HEIGHT_AO_GRAIN).max(HEIGHT_AO_GRAIN_LEAST);
        let max_mip = h_mips.len() - 1;

        #[derive(Clone, Copy)]
        struct AoTap {
            du: f32,
            dv: f32,
            lo: usize,
            hi: usize,
            frac: f32,
            inv_dist: f32,
            weight: f32,
        }
        let step_t: [f32; 4] = [0.25, 0.5, 0.75, 1.0];
        let step_w: [f32; 4] = [0.96875, 0.875, 0.71875, 0.5];
        let mut taps = [[AoTap {
            du: 0.0,
            dv: 0.0,
            lo: 0,
            hi: 0,
            frac: 0.0,
            inv_dist: 0.0,
            weight: 0.0,
        }; 4]; 8];
        for (wi, &[cx, cy]) in HEIGHT_AO_DIRS.iter().enumerate() {
            let dir_u = cx * per_metre[0];
            let dir_v = cy * per_metre[1];
            let dir_px = (dir_u * w0 as f32).hypot(dir_v * h0 as f32);
            for (ki, (&t, &wt)) in step_t.iter().zip(step_w.iter()).enumerate() {
                let dist = reach * t * t;
                let gap = reach * 0.5 * t;
                let texels = (dir_px * gap).max(1.0);
                let level = (texels.log2() - 1.0).clamp(0.0, max_mip as f32);
                let lo = (level.floor() as usize).min(max_mip);
                let hi = (lo + 1).min(max_mip);
                taps[wi][ki] = AoTap {
                    du: dir_u * dist,
                    dv: dir_v * dist,
                    lo,
                    hi,
                    frac: level - lo as f32,
                    inv_dist: 1.0 / dist,
                    weight: wt,
                };
            }
        }

        // Conservative local early-out mip in `b_mips` covering `reach` in aux-texels.
        let ao_radius_aux = reach * (per_metre[0] * aw0 as f32).max(per_metre[1] * ah0 as f32);
        let mut l_ao = 0usize;
        while l_ao + 1 < aux_levels && 0.5 * ((1usize << l_ao) as f32) < ao_radius_aux {
            l_ao += 1;
        }
        let (w_ao, h_ao) = aux_dims[l_ao];
        let b_ao = b_mips[l_ao].as_slice();
        let h_mips_ref = h_mips.as_slice();
        let h_here_plane = h_mips_ref[base_shift].2.as_slice();
        let inv_aw0 = 1.0 / aw0 as f32;
        let inv_ah0 = 1.0 / ah0 as f32;

        let compute_rows = |r_slice: &mut [u8], g_slice: &mut [u8], y_start: usize| {
            let row_count = r_slice.len() / aw0;
            for dy in 0..row_count {
                let py = y_start + dy;
                let v = (py as f32 + 0.5) * inv_ah0;
                let ay = (py >> l_ao).min(h_ao - 1) * w_ao;
                let row_off = py * aw0;
                let out_off = dy * aw0;
                for px in 0..aw0 {
                    let here = height_depth_from_u8(h_here_plane[row_off + px]);
                    let local_max = b_ao[ay + (px >> l_ao).min(w_ao - 1)];
                    if (here - height_depth_from_u8(local_max)) * depth <= grain {
                        continue;
                    }
                    let u = (px as f32 + 0.5) * inv_aw0;
                    let mut open = 0.0f32;
                    let mut open_near = 0.0f32;
                    for dir_taps in &taps {
                        let mut closed = 0.0f32;
                        let mut closed_near = 0.0f32;
                        for (ki, tap) in dir_taps.iter().enumerate() {
                            let su = u + tap.du;
                            let sv = v + tap.dv;
                            let (lw, lh, ref lbuf) = h_mips_ref[tap.lo];
                            let mut h_val = sample_plane_bilinear(lbuf, lw, lh, su, sv, clamp_edge);
                            if tap.frac > 0.01 && tap.hi != tap.lo {
                                let (hw, hh, ref hbuf) = h_mips_ref[tap.hi];
                                let h_hi = sample_plane_bilinear(hbuf, hw, hh, su, sv, clamp_edge);
                                h_val += (h_hi - h_val) * tap.frac;
                            }
                            let there = height_depth_from_f32(h_val);
                            let rise = (here - there) * depth - grain;
                            if rise > 0.0 {
                                let slope = rise * tap.inv_dist;
                                let sine = slope / (1.0 + slope * slope).sqrt();
                                closed = closed.max(sine * tap.weight);
                                if ki < 2 {
                                    closed_near = closed_near.max(sine);
                                }
                            }
                        }
                        open += 1.0 - closed;
                        open_near += 1.0 - closed_near;
                    }
                    let sky = open * 0.125;
                    let sky_near = open_near * 0.125;
                    r_slice[out_off + px] =
                        ((sky * sky * sky) * 255.0).round().clamp(0.0, 255.0) as u8;
                    g_slice[out_off + px] = ((sky_near * sky_near * sky_near) * 255.0)
                        .round()
                        .clamp(0.0, 255.0) as u8;
                }
            }
        };

        let default_threads = if aw0 * ah0 >= 262_144 {
            std::thread::available_parallelism()
                .map(std::num::NonZeroUsize::get)
                .unwrap_or(1)
                .min(ah0)
        } else {
            1
        };
        let (threads, _permits) = rules::task_budget::acquire_workers(default_threads);
        if threads <= 1 {
            compute_rows(&mut r0, &mut g0, 0);
        } else {
            let rows_per = ah0.div_ceil(threads);
            std::thread::scope(|s| {
                for (t, (rc, gc)) in r0
                    .chunks_mut(rows_per * aw0)
                    .zip(g0.chunks_mut(rows_per * aw0))
                    .enumerate()
                {
                    let y0 = t * rows_per;
                    s.spawn(move || compute_rows(rc, gc, y0));
                }
            });
        }
    }

    // Build mip chains for R (sky AO) and G (near AO).
    let mut r_mips: Vec<Vec<u8>> = Vec::with_capacity(aux_levels);
    let mut g_mips: Vec<Vec<u8>> = Vec::with_capacity(aux_levels);
    r_mips.push(r0);
    g_mips.push(g0);
    for i in 1..aux_levels {
        let (pw, ph) = aux_dims[i - 1];
        let (w, h) = aux_dims[i];
        r_mips.push(downsample_avg_2x2(&r_mips[i - 1], pw, ph, w, h));
        g_mips.push(downsample_avg_2x2(&g_mips[i - 1], pw, ph, w, h));
    }

    // Interleave (R=sky_occ, G=near_occ, B=dilated_max, A=dilated_min).
    let mut out_mips: Vec<Vec<u8>> = Vec::with_capacity(aux_levels);
    for i in 0..aux_levels {
        let r = r_mips[i].as_slice();
        let g = g_mips[i].as_slice();
        let b = b_mips[i].as_slice();
        let a = a_mips[i].as_slice();
        let n = r.len();
        let mut rgba = vec![0u8; n * 4];
        for k in 0..n {
            let o = k * 4;
            rgba[o] = r[k];
            rgba[o + 1] = g[k];
            rgba[o + 2] = b[k];
            rgba[o + 3] = a[k];
        }
        out_mips.push(rgba);
    }

    let aux_ir = TextureIr {
        width: aw0 as u32,
        height: ah0 as u32,
        encoding: Encoding::Rgba8,
        mips: out_mips,
        cube: false,
        frames: 1,
        facts: ir.facts.clone(),
        faces: Vec::new(),
        frame_mips: Vec::new(),
    };
    HeightPrep::Packed(
        Box::new(aux_ir),
        PreparedHeight {
            relief,
            min_depth,
            max_depth,
            aux_mip_offset: base_shift as f32,
        },
    )
}
