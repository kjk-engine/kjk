//! The falls of an area, found while it loads, and what the water system
//! draws for them: the sheets' numbers for the main shader
//! (`odyssey_water_fall.wesl`), the mist and spray at each fall's foot
//! (`kjk_game::gpu_particles`), and the denser air there (the fog grid's
//! pockets).
//!
//! A fall is one or more layers: meshes of a room that fall together, such
//! as the two sheets of Dxun's fall at the Jungle Landing (`dxn_waterfall`
//! and `dxn_watrfal2`), which scroll at their own speeds. A mesh is a layer
//! of a fall when its texture is named `fall` in the water map, or, for a
//! texture the map does not name, when its signals say so: it scrolls, it
//! stands steep, and its scroll runs down its own slope. A texture that
//! carries the water fields of a TXI is left to the rest of the water.
//!
//! Each fall's foot is where its lowest edge is. The finder looks straight
//! down from the foot for the water below it, a pool, and takes that
//! water's height as the place where the fall lands.
//!
//! Positions are in Bevy space (Y up), in metres.

use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, ShaderType, TextureDimension, TextureFormat};
use bevy::render::storage::ShaderBuffer;

pub use kjk_game::falls::{Fall, Falls, Layer, MAX_FALLS, WetZone, find};
use kjk_game::scene::game_to_bevy;
use kjk_game::viewer::LoadedScene;

/// How the falls look, from the `[fall]` table of the game-wide water map
/// (`water/materials.toml`) under the area's water file's
/// (`water/<area>.toml`). A missing number keeps its default.
#[derive(Clone, Debug, PartialEq)]
pub struct FallLook {
    /// How strongly the streaks bend the sheet's normal, and how wide one
    /// streak is (metres).
    pub streaks: f32,
    pub streak_width_m: f32,
    /// How much of gravity's pull speeds the water up as it falls (1 is
    /// free fall).
    pub gravity: f32,
    /// The share of the sheet's width at each side that tears apart.
    pub torn_edges: f32,
    /// How fast the fastest layer's water leaves the lip (metres a
    /// second). The other layers leave it slower, by the root of their
    /// original speed against the fastest's. From there the water speeds up
    /// as `gravity` pulls it, and each layer's texture runs at that speed.
    pub lip_speed: f32,
    /// How far the outer layers stand out from the core (metres), at the
    /// lip and at the foot, so the sheet has a thickness.
    pub body_out_m: [f32; 2],
    /// How far the crest bulges out over the lip (metres).
    pub crest_m: f32,
    /// How far the lumps of water that ride down the sheet move it out and
    /// in (metres, at the foot), and how big a lump is (metres).
    pub lumps_m: f32,
    pub lump_size_m: f32,
    /// The share of the outer layers' width that tears into ropes of water
    /// near the foot, from 0 (none) to 1.
    pub ropes: f32,
    /// How much the sheet's texture's light and dark are stretched about
    /// its mean, so its clumps and gaps show as it runs: 0 keeps them.
    pub sheet_contrast: f32,
    /// The share of the original texture, lit as the original draws it, that
    /// the sheet keeps over its own white water, from 0 to 1.
    pub sheet_original: f32,
    /// The fall's own body, drawn in place of each flat original layer
    /// (`kjk_game::falls::BodyShape`): its thickness at the lip and at the
    /// foot (metres), how much it spreads as it falls, how fast its water
    /// leaves the lip outward (metres a second) and how far out its arc
    /// reaches at most (metres), how far it reaches back over the water
    /// above the lip and sinks under the water below (metres), and the
    /// core's width and thickness against the outer layer's.
    pub body_depth_m: [f32; 2],
    pub body_spread: f32,
    pub arc_speed: f32,
    pub arc_most_m: f32,
    pub tongue_m: f32,
    pub sink_m: f32,
    pub core_width: f32,
    pub core_depth: f32,
    /// How high the water round the foot heaves (metres), how far from the
    /// landing line it heaves (metres), how big its domes are (metres), and
    /// how high its rings lift it (metres).
    pub heave_m: f32,
    pub heave_reach_m: f32,
    pub heave_cell_m: f32,
    pub ring_heave_m: f32,
    /// How far the core bends what is behind it, as a share of the screen.
    pub refraction: f32,
    /// The colour of the clear water in the sheet's core (linear), and how
    /// much of the scene behind the core hides.
    pub core_colour: Vec3,
    pub core_opacity: f32,
    /// How bright the white water is against the original texture's.
    pub foam_gain: f32,
    /// The brightness (from 0 to 1) the sheet's foam takes each layer's
    /// texture to have: a layer's texture brightness counts as this times
    /// its own over its texture's mean, so a dark texture foams as much as a
    /// bright one. 0 takes the texture as it is.
    pub foam_brightness: f32,
    /// How much of a sheet's texture shows as clear tinted water where it
    /// has no foam, as a share of the texture's own opacity. At 0 those
    /// parts of the outer layers are fully clear.
    pub sheet_body: f32,
    /// How glossy the water is, from 0 (matte) to 1.
    pub gloss: f32,
    /// The boiling foam round each foot: its reach (metres), its strength,
    /// and the size of its cells (metres).
    pub foot_foam_m: f32,
    pub foot_foam: f32,
    pub boil_m: f32,
    /// The rings that spread from each foot: their speed (metres a
    /// second), their wavelength and reach (metres), and their strength.
    pub ring_speed: f32,
    pub ring_wavelength_m: f32,
    pub ring_reach_m: f32,
    pub rings: f32,
    /// The mist at each foot: how many puffs per metre of the foot's width,
    /// their size at birth and death (metres), their opacity, how fast they
    /// rise (metres a second), how long they live and their colour.
    pub mist_per_m: f32,
    pub mist_size_m: [f32; 2],
    pub mist_opacity: f32,
    pub mist_rise: f32,
    pub mist_life_s: f32,
    pub mist_colour: Vec3,
    /// The share of the mist's and spray's colour they show whatever the
    /// light, as KOTOR's own mist is drawn unlit.
    pub mist_own_light: f32,
    /// The mist drawn where each replaced original emitter stood
    /// (`replace_emitters`): how many puffs each draws (0 draws none), how
    /// much larger than the original's its puffs are, and their opacity.
    /// The puffs live as long as the original's and rise at `mist_rise`.
    pub in_place_puffs: f32,
    pub in_place_size: f32,
    pub in_place_opacity: f32,
    /// The largest such a puff grows (metres), so puffs near the gorge's
    /// walls do not reach over them.
    pub in_place_most_m: f32,
    /// The largest such a puff grows as a share of its fall's width, so a
    /// narrow fall's puffs stay smaller. The smaller of the two caps holds.
    pub in_place_most_share: f32,
    /// How far across from the fall's middle that mist may be born, as a
    /// share of the fall's half width, before `in_place_inset_m`.
    pub in_place_reach: f32,
    /// How much higher (metres) the mist at an emitter by a fall's top
    /// stands than the original, and how much more opaque it is.
    pub in_place_top_lift_m: f32,
    pub in_place_top_gain: f32,
    /// How much nearer to the fall's middle (metres) the mist at the
    /// original emitters' places is held than 90% of its half width.
    pub in_place_inset_m: f32,
    /// Faint wisps that drift in the air in front of each foot: how many per
    /// metre of the foot's width (0 draws none), how far out from the
    /// landing line they stand (metres, nearest and furthest), their size at
    /// birth and death (metres), their opacity and how long they live.
    pub haze_per_m: f32,
    pub haze_out_m: [f32; 2],
    pub haze_size_m: [f32; 2],
    pub haze_opacity: f32,
    pub haze_life_s: f32,
    /// The spray at each foot: drops per metre of the foot's width, how
    /// fast they are thrown (metres a second), how big a drop is (metres),
    /// how opaque and how long it lives.
    pub spray_per_m: f32,
    pub spray_speed: f32,
    pub spray_size_m: f32,
    pub spray_opacity: f32,
    pub spray_life_s: f32,
    /// The white water thrown up where each fall lands: billows per metre of
    /// the foot's width (0 draws none), their size at birth and death
    /// (metres), their opacity, how fast they are thrown up (metres a
    /// second), how hard they fall back (metres a second squared), how long
    /// they live, and their colour (linear, under white light).
    pub churn_per_m: f32,
    pub churn_size_m: [f32; 2],
    pub churn_opacity: f32,
    pub churn_speed: f32,
    pub churn_gravity: f32,
    pub churn_life_s: f32,
    pub churn_colour: Vec3,
    /// How soft the white water's edges are, from 0 (crisp) to 1 (soft), so
    /// billows that overlap merge into one mass.
    pub churn_softness: f32,
    /// The mass of white water under the billows: billows per metre of the
    /// foot's width (0 draws none), their size at birth and death (metres),
    /// how fast they rise (metres a second) and how long they live.
    pub mass_per_m: f32,
    pub mass_size_m: [f32; 2],
    pub mass_rise: f32,
    pub mass_life_s: f32,
    /// The share of the white water's colour it shows whatever the light
    /// (`mist_own_light` for the mist).
    pub churn_own_light: f32,
    /// Streaks of water that peel off the sheet's front at the lip and off
    /// its sides lower down: streaks per metre of the fall's width (0 draws
    /// none), how wide a streak is (metres), its opacity, how long its
    /// streak lasts (seconds), and how fast it leaves the sheet (metres a
    /// second).
    pub peel_per_m: f32,
    pub peel_size_m: f32,
    pub peel_opacity: f32,
    pub peel_streak_s: f32,
    pub peel_out: f32,
    /// The share of that spray a fall throws when it lands on rock, with no
    /// pool below it. Such spray is also finer and stays nearer the impact:
    /// its drops are half as big, thrown at 60% of the speed, and spread
    /// 1.5 times as wide.
    pub spray_on_rock: f32,
    /// The denser air round each foot: its reach and height (metres), and
    /// the density it adds at its middle, per metre.
    pub air_radius_m: f32,
    pub air_height_m: f32,
    pub air_density: f32,
    /// The textures of the original emitters that the falls' mist takes
    /// the place of, and how near a fall's foot or top (metres) such an
    /// emitter must stand to be left out. Under Classic lighting every
    /// emitter stays.
    pub replace_emitters: Vec<String>,
    pub replace_reach_m: f32,
}

impl Default for FallLook {
    fn default() -> FallLook {
        FallLook {
            streaks: 0.8,
            streak_width_m: 0.25,
            gravity: 0.6,
            torn_edges: 0.18,
            lip_speed: 3.0,
            body_out_m: [0.05, 0.45],
            crest_m: 0.2,
            lumps_m: 0.25,
            lump_size_m: 1.4,
            ropes: 0.6,
            sheet_contrast: 0.0,
            sheet_original: 0.0,
            body_depth_m: [0.3, 1.2],
            body_spread: 0.15,
            arc_speed: 1.0,
            arc_most_m: 1.2,
            tongue_m: 1.0,
            sink_m: 0.6,
            core_width: 0.85,
            core_depth: 0.5,
            heave_m: 0.15,
            heave_reach_m: 4.0,
            heave_cell_m: 0.9,
            ring_heave_m: 0.04,
            refraction: 0.02,
            core_colour: Vec3::new(0.035, 0.075, 0.07),
            core_opacity: 0.6,
            foam_brightness: 0.0,
            sheet_body: 0.0,
            foam_gain: 1.0,
            gloss: 0.6,
            foot_foam_m: 4.0,
            foot_foam: 1.0,
            boil_m: 0.6,
            ring_speed: 1.8,
            ring_wavelength_m: 0.7,
            ring_reach_m: 9.0,
            rings: 0.5,
            mist_per_m: 18.0,
            mist_size_m: [1.4, 4.0],
            mist_opacity: 0.2,
            mist_rise: 0.45,
            mist_life_s: 7.0,
            mist_colour: Vec3::new(0.55, 0.63, 0.65),
            mist_own_light: 0.7,
            in_place_puffs: 0.0,
            in_place_size: 1.0,
            in_place_opacity: 0.3,
            in_place_most_m: 100.0,
            in_place_most_share: 100.0,
            in_place_reach: 0.9,
            in_place_top_lift_m: 0.0,
            in_place_top_gain: 1.0,
            in_place_inset_m: 0.0,
            haze_per_m: 0.0,
            haze_out_m: [3.0, 8.0],
            haze_size_m: [3.0, 6.0],
            haze_opacity: 0.06,
            haze_life_s: 12.0,
            spray_per_m: 160.0,
            spray_speed: 4.0,
            spray_size_m: 0.02,
            spray_opacity: 0.45,
            spray_life_s: 1.3,
            spray_on_rock: 1.0,
            churn_per_m: 0.0,
            churn_size_m: [0.5, 1.6],
            churn_opacity: 0.92,
            churn_speed: 2.6,
            churn_gravity: 6.0,
            churn_life_s: 1.4,
            churn_colour: Vec3::new(0.82, 0.88, 0.88),
            churn_own_light: 0.3,
            churn_softness: 0.0,
            mass_per_m: 0.0,
            mass_size_m: [1.2, 2.4],
            mass_rise: 0.6,
            mass_life_s: 2.5,
            peel_per_m: 0.0,
            peel_size_m: 0.025,
            peel_opacity: 0.6,
            peel_streak_s: 0.05,
            peel_out: 0.6,
            air_radius_m: 9.0,
            air_height_m: 5.0,
            air_density: 0.03,
            replace_emitters: Vec::new(),
            replace_reach_m: 8.0,
        }
    }
}

impl FallLook {
    /// The look with `table`'s numbers over it.
    fn over(mut self, table: &toml_edit::Table) -> FallLook {
        let n = |key: &str, into: &mut f32| {
            if let Some(v) = kjk_game::look_file::number(table, key) {
                *into = v;
            }
        };
        let v3 = |key: &str, into: &mut Vec3| {
            if let Some(v) = kjk_game::look_file::vec3(table, key) {
                *into = Vec3::from_array(v);
            }
        };
        n("streaks", &mut self.streaks);
        n("streak_width_m", &mut self.streak_width_m);
        n("gravity", &mut self.gravity);
        n("torn_edges", &mut self.torn_edges);
        n("lip_speed", &mut self.lip_speed);
        n("body_out_lip_m", &mut self.body_out_m[0]);
        n("body_out_foot_m", &mut self.body_out_m[1]);
        n("crest_m", &mut self.crest_m);
        n("lumps_m", &mut self.lumps_m);
        n("lump_size_m", &mut self.lump_size_m);
        n("ropes", &mut self.ropes);
        n("sheet_contrast", &mut self.sheet_contrast);
        n("sheet_original", &mut self.sheet_original);
        n("body_depth_lip_m", &mut self.body_depth_m[0]);
        n("body_depth_foot_m", &mut self.body_depth_m[1]);
        n("body_spread", &mut self.body_spread);
        n("arc_speed", &mut self.arc_speed);
        n("arc_most_m", &mut self.arc_most_m);
        n("tongue_m", &mut self.tongue_m);
        n("sink_m", &mut self.sink_m);
        n("core_width", &mut self.core_width);
        n("core_depth", &mut self.core_depth);
        n("heave_m", &mut self.heave_m);
        n("heave_reach_m", &mut self.heave_reach_m);
        n("heave_cell_m", &mut self.heave_cell_m);
        n("ring_heave_m", &mut self.ring_heave_m);
        n("refraction", &mut self.refraction);
        v3("core_colour", &mut self.core_colour);
        n("core_opacity", &mut self.core_opacity);
        n("foam_gain", &mut self.foam_gain);
        n("foam_brightness", &mut self.foam_brightness);
        n("sheet_body", &mut self.sheet_body);
        n("gloss", &mut self.gloss);
        n("foot_foam_m", &mut self.foot_foam_m);
        n("foot_foam", &mut self.foot_foam);
        n("boil_m", &mut self.boil_m);
        n("ring_speed", &mut self.ring_speed);
        n("ring_wavelength_m", &mut self.ring_wavelength_m);
        n("ring_reach_m", &mut self.ring_reach_m);
        n("rings", &mut self.rings);
        n("mist_per_m", &mut self.mist_per_m);
        n("mist_size_m", &mut self.mist_size_m[0]);
        n("mist_size_end_m", &mut self.mist_size_m[1]);
        n("mist_opacity", &mut self.mist_opacity);
        n("mist_rise", &mut self.mist_rise);
        n("mist_life_s", &mut self.mist_life_s);
        v3("mist_colour", &mut self.mist_colour);
        n("mist_own_light", &mut self.mist_own_light);
        n("in_place_puffs", &mut self.in_place_puffs);
        n("in_place_size", &mut self.in_place_size);
        n("in_place_opacity", &mut self.in_place_opacity);
        n("in_place_most_m", &mut self.in_place_most_m);
        n("in_place_most_share", &mut self.in_place_most_share);
        n("in_place_reach", &mut self.in_place_reach);
        n("in_place_top_lift_m", &mut self.in_place_top_lift_m);
        n("in_place_top_gain", &mut self.in_place_top_gain);
        n("in_place_inset_m", &mut self.in_place_inset_m);
        n("haze_per_m", &mut self.haze_per_m);
        n("haze_near_m", &mut self.haze_out_m[0]);
        n("haze_far_m", &mut self.haze_out_m[1]);
        n("haze_size_m", &mut self.haze_size_m[0]);
        n("haze_size_end_m", &mut self.haze_size_m[1]);
        n("haze_opacity", &mut self.haze_opacity);
        n("haze_life_s", &mut self.haze_life_s);
        n("spray_per_m", &mut self.spray_per_m);
        n("spray_speed", &mut self.spray_speed);
        n("spray_size_m", &mut self.spray_size_m);
        n("spray_opacity", &mut self.spray_opacity);
        n("spray_life_s", &mut self.spray_life_s);
        n("spray_on_rock", &mut self.spray_on_rock);
        n("churn_per_m", &mut self.churn_per_m);
        n("churn_size_m", &mut self.churn_size_m[0]);
        n("churn_size_end_m", &mut self.churn_size_m[1]);
        n("churn_opacity", &mut self.churn_opacity);
        n("churn_speed", &mut self.churn_speed);
        n("churn_gravity", &mut self.churn_gravity);
        n("churn_life_s", &mut self.churn_life_s);
        v3("churn_colour", &mut self.churn_colour);
        n("churn_own_light", &mut self.churn_own_light);
        n("churn_softness", &mut self.churn_softness);
        n("mass_per_m", &mut self.mass_per_m);
        n("mass_size_m", &mut self.mass_size_m[0]);
        n("mass_size_end_m", &mut self.mass_size_m[1]);
        n("mass_rise", &mut self.mass_rise);
        n("mass_life_s", &mut self.mass_life_s);
        n("peel_per_m", &mut self.peel_per_m);
        n("peel_size_m", &mut self.peel_size_m);
        n("peel_opacity", &mut self.peel_opacity);
        n("peel_streak_s", &mut self.peel_streak_s);
        n("peel_out", &mut self.peel_out);
        n("air_radius_m", &mut self.air_radius_m);
        n("air_height_m", &mut self.air_height_m);
        n("air_density", &mut self.air_density);
        n("replace_reach_m", &mut self.replace_reach_m);
        if let Some(list) = table.get("replace_emitters").and_then(|v| v.as_array()) {
            self.replace_emitters = list
                .iter()
                .filter_map(|v| v.as_str())
                .map(str::to_ascii_lowercase)
                .collect();
        }
        self
    }
}

/// What the water map and the area's water file say of the falls: the
/// textures each names, by role, and the `[fall]` tables.
#[derive(Clone, Debug, Default)]
pub struct WaterMap {
    /// Texture (lower case) to whether its role is `fall`.
    roles: std::collections::BTreeMap<String, bool>,
    pub look: FallLook,
}

impl WaterMap {
    /// The map of the latest mod that has a `water/materials.toml`, with
    /// the area's `water/<area>.toml` of the latest mod that has one over
    /// it. None when no mod has a water map, which leaves the water system
    /// off.
    pub fn read<'a>(
        mods: impl DoubleEndedIterator<Item = &'a std::path::Path> + Clone,
        area: &str,
    ) -> Option<WaterMap> {
        let parse = |path: std::path::PathBuf| -> Option<toml_edit::DocumentMut> {
            let text = std::fs::read_to_string(&path).ok()?;
            match text.parse::<toml_edit::DocumentMut>() {
                Ok(doc) => Some(doc),
                Err(why) => {
                    warn!("water falls: {} does not parse: {why}", path.display());
                    None
                }
            }
        };
        let game_wide = mods
            .clone()
            .rev()
            .map(|root| root.join("water").join("materials.toml"))
            .find(|path| path.is_file())?;
        let mut map = WaterMap::default();
        let mut docs = vec![parse(game_wide)];
        if let Some(own) = mods
            .rev()
            .map(|root| root.join("water").join(format!("{area}.toml")))
            .find(|path| path.is_file())
        {
            docs.push(parse(own));
        }
        for doc in docs.into_iter().flatten() {
            if let Some(textures) = doc.get("texture").and_then(|t| t.as_table()) {
                for (name, entry) in textures.iter() {
                    let role = entry
                        .as_table()
                        .and_then(|t| t.get("role"))
                        .and_then(|r| r.as_str());
                    if let Some(role) = role {
                        map.roles.insert(name.to_ascii_lowercase(), role == "fall");
                    }
                }
            }
            if let Some(fall) = doc.get("fall").and_then(|t| t.as_table()) {
                map.look = map.look.clone().over(fall);
            }
        }
        Some(map)
    }

    pub fn role(&self, texture: &str) -> Option<bool> {
        self.roles.get(&texture.to_ascii_lowercase()).copied()
    }
}

/// An area's falls and their look, made while it loads.
pub struct AreaFalls {
    pub falls: Falls,
    pub look: FallLook,
    /// The original emitters the falls' mist replaces.
    pub replaced: Vec<Replaced>,
    /// Optional seamless tiling waterfall clump texture (`water/fall_clumps.png`).
    pub clumps_image: Option<Image>,
    /// Optional seamless tiling waterfall micro-detail texture (`water/fall_micro.png`).
    pub micro_image: Option<Image>,
}

/// An original emitter the falls' mist replaces, and what the falls draw
/// in its place: the model's place in `LoadedScene::models`, the emitter's
/// node name, where it stands (Bevy space, metres), the ways of its area's
/// sides (its node's x and y), their lengths (metres), its particles' size at birth and death
/// (metres), how long they live (seconds) and how fast they leave it
/// (metres a second).
#[derive(Clone, Debug, PartialEq)]
pub struct Replaced {
    pub model: usize,
    pub node: String,
    pub at: Vec3,
    pub sides: [Vec3; 2],
    pub area_m: [f32; 2],
    pub size_m: [f32; 2],
    pub life_s: f32,
    pub speed: f32,
}

/// The original emitters left out under Enhanced lighting, because another
/// system draws its own in their place, by that system's name: the falls
/// (`AreaFalls::replaced`) and the fires (`game_fires`).
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct ReplacedEmitters(
    std::collections::BTreeMap<&'static str, std::collections::BTreeSet<(usize, String)>>,
);

impl ReplacedEmitters {
    /// Puts `emitters` in place of the ones `owner` left out before.
    pub fn set(
        &mut self,
        owner: &'static str,
        emitters: std::collections::BTreeSet<(usize, String)>,
    ) {
        if emitters.is_empty() {
            self.0.remove(owner);
        } else {
            self.0.insert(owner, emitters);
        }
    }

    pub fn hides(&self, model: usize, node: &str) -> bool {
        !self.0.is_empty() && {
            let emitter = (model, node.to_string());
            self.0.values().any(|owned| owned.contains(&emitter))
        }
    }
}

/// The emitters of `scene`'s rooms whose texture is one of `look`'s
/// `replace_emitters` and that stand within its reach of a fall's foot or
/// top. The textures of other emitters that stand that near are logged, for
/// whoever writes the list.
fn replaced(scene: &LoadedScene, falls: &Falls, look: &FallLook) -> Vec<Replaced> {
    let mut others = std::collections::BTreeSet::new();
    let to_bevy = game_to_bevy();
    let reach = look.replace_reach_m;
    let mut out = Vec::new();
    for own in &scene.own_fx {
        let Some(placed) = scene.models.get(own.model) else {
            continue;
        };
        let frame = kjk_game::scene::placement(placed);
        for emitter in &own.fx.emitters {
            let listed =
                (look.replace_emitters.iter()).any(|t| emitter.texture.eq_ignore_ascii_case(t));
            let Some(node) = kjk_game::model_fx::emitter_node(&placed.ir, &emitter.node) else {
                continue;
            };
            let Some(node_ir) = placed.ir.nodes.get(node) else {
                continue;
            };
            let node_frame = frame * kjk_game::scene::to_mat4(&node_ir.world);
            let at = to_bevy * node_frame.transform_point3(Vec3::ZERO);
            let axis =
                |local: Vec3| (to_bevy * node_frame.transform_vector3(local)).normalize_or_zero();
            let near = falls.falls.iter().any(|fall| {
                at.distance(fall.landing()) < reach + fall.half_width
                    || at.distance(fall.top) < reach + fall.half_width
            });
            if near && !listed {
                others.insert(emitter.texture.to_ascii_lowercase());
            }
            if near && listed {
                use fmt_odyssey::mdl::emitter_controller as emit;
                let rest = |kind: u32, default: f32| emitter.at_rest(kind).unwrap_or(default);
                out.push(Replaced {
                    model: own.model,
                    node: emitter.node.clone(),
                    at,
                    sides: [axis(Vec3::X), axis(Vec3::Y)],
                    area_m: [
                        rest(emit::X_SIZE, 0.0) * 0.01,
                        rest(emit::Y_SIZE, 0.0) * 0.01,
                    ],
                    size_m: [rest(emit::SIZE_START, 1.0), rest(emit::SIZE_END, 1.0)],
                    life_s: rest(emit::LIFE_EXP, 1.0),
                    speed: rest(emit::VELOCITY, 0.0),
                });
            }
        }
    }
    if !others.is_empty() {
        info!("water falls: other emitters near the falls, by texture: {others:?}");
    }
    out
}

/// The falls' builder, run while an area loads (`area_builds`). It finds
/// nothing in an area whose mods have no water map.
pub const AREA_BUILDER: kjk_game::area_builds::AreaBuilder = kjk_game::area_builds::AreaBuilder {
    name: "water falls",
    after: &[],
    build: |scene, _| Some(std::sync::Arc::new(prebuild(scene)?)),
};

fn prebuild(scene: &LoadedScene) -> Option<AreaFalls> {
    if scene.rooms.is_empty() {
        return None;
    }
    let area = scene.area_data.area().to_string();
    let map = WaterMap::read(
        scene.area_data.mod_dirs().collect::<Vec<_>>().into_iter(),
        &area,
    )?;
    let started = std::time::Instant::now();
    let falls = find(scene, |texture| map.role(texture));
    info!(
        "water falls: {} falls in {area} in {:.0} ms",
        falls.falls.len(),
        started.elapsed().as_secs_f64() * 1000.0
    );
    for fall in &falls.falls {
        info!(
            "water falls: top {:.1} {:.1} {:.1}, foot {:.1} {:.1} {:.1}, pool {:?}, {:.1} m wide, across {:.2?}, out {:.2?}, layers {:?}",
            fall.top.x,
            fall.top.y,
            fall.top.z,
            fall.foot.x,
            fall.foot.y,
            fall.foot.z,
            fall.pool_y,
            fall.half_width * 2.0,
            fall.across,
            fall.out,
            fall.layers
                .iter()
                .map(|l| format!(
                    "{} {:.1} m/s, brightness {:?}",
                    l.texture, l.speed, l.brightness
                ))
                .collect::<Vec<_>>()
        );
    }
    let replaced = replaced(scene, &falls, &map.look);
    if !replaced.is_empty() {
        info!(
            "water falls: the falls' mist replaces {} of the original emitters: {:?}",
            replaced.len(),
            replaced
                .iter()
                .map(|r| format!(
                    "{} at {:.1} {:.1} {:.1}, sides {:.2?} {:.2?}, area {:.1}x{:.1} m, size {:.1}-{:.1} m, life {:.1} s, speed {:.2} m/s",
                    r.node, r.at.x, r.at.y, r.at.z, r.sides[0], r.sides[1], r.area_m[0], r.area_m[1], r.size_m[0], r.size_m[1], r.life_s, r.speed
                ))
                .collect::<Vec<_>>()
        );
    }
    let mod_dirs: Vec<_> = scene.area_data.mod_dirs().collect();
    let clumps_image = load_fall_texture(mod_dirs.iter().copied(), "fall_clumps.png");
    let micro_image = load_fall_texture(mod_dirs.iter().copied(), "fall_micro.png");
    (!falls.is_empty()).then_some(AreaFalls {
        falls,
        look: map.look,
        replaced,
        clumps_image,
        micro_image,
    })
}

/// The area's falls and their look for the main shader
/// (`odyssey_water_fall.wesl`'s `FallList`).
pub const FALL_LIST: Handle<ShaderBuffer> =
    bevy::asset::uuid_handle!("b4a7e1d2-6c39-4f85-9a0e-2d71c8f3e594");

/// Seamless tiling waterfall clump density, head, relief and grain map
/// (`water/fall_clumps.png` from the latest mod that provides it).
pub const FALL_CLUMPS: Handle<Image> =
    bevy::asset::uuid_handle!("c7e2a419-8b3d-4f12-9a6e-5d81b4c2e701");

/// Seamless tiling waterfall lacy foam, micro-spray and normal map
/// (`water/fall_micro.png` from the latest mod that provides it).
pub const FALL_MICRO: Handle<Image> =
    bevy::asset::uuid_handle!("d9f3b528-1c4e-4a23-8b7f-6e92c5d3f802");

fn fall_texture_sampler() -> ImageSampler {
    ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        address_mode_w: ImageAddressMode::Repeat,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        anisotropy_clamp: 8,
        ..default()
    })
}

fn fallback_fall_image(rgba: [u8; 4]) -> Image {
    let mut image = Image::new_uninit(
        Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::default(),
    );
    image.data = Some(rgba.to_vec());
    image.sampler = fall_texture_sampler();
    image
}

/// Loads `water/<filename>` from the latest mod in `mods` that provides it and
/// builds a full box-filtered mip chain for alias-free sampling at any distance.
fn load_fall_texture<'a>(
    mods: impl DoubleEndedIterator<Item = &'a std::path::Path>,
    filename: &str,
) -> Option<Image> {
    let path = mods
        .rev()
        .map(|root| root.join("water").join(filename))
        .find(|p| p.is_file())?;
    let dyn_img = match image::open(&path) {
        Ok(img) => img,
        Err(why) => {
            warn!("water falls: {} failed to load: {why}", path.display());
            return None;
        }
    };
    let rgba = dyn_img.to_rgba8();
    let (w, h) = rgba.dimensions();
    if w == 0 || h == 0 {
        return None;
    }
    let mut mips = Vec::new();
    let mut cur_w = w as usize;
    let mut cur_h = h as usize;
    let mut cur = rgba.into_raw();
    let mut mip_count = 1u32;
    mips.extend_from_slice(&cur);
    while cur_w > 1 || cur_h > 1 {
        let next_w = (cur_w / 2).max(1);
        let next_h = (cur_h / 2).max(1);
        let mut next = vec![0u8; next_w * next_h * 4];
        for y in 0..next_h {
            let sy0 = (y * 2) % cur_h;
            let sy1 = (y * 2 + 1) % cur_h;
            for x in 0..next_w {
                let sx0 = (x * 2) % cur_w;
                let sx1 = (x * 2 + 1) % cur_w;
                let i00 = (sy0 * cur_w + sx0) * 4;
                let i10 = (sy0 * cur_w + sx1) * 4;
                let i01 = (sy1 * cur_w + sx0) * 4;
                let i11 = (sy1 * cur_w + sx1) * 4;
                let dst = (y * next_w + x) * 4;
                for c in 0..4 {
                    let sum = cur[i00 + c] as u32
                        + cur[i10 + c] as u32
                        + cur[i01 + c] as u32
                        + cur[i11 + c] as u32;
                    next[dst + c] = ((sum + 2) / 4) as u8;
                }
            }
        }
        mips.extend_from_slice(&next);
        cur = next;
        cur_w = next_w;
        cur_h = next_h;
        mip_count += 1;
    }
    let mut image = Image::new_uninit(
        Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::default(),
    );
    image.data = Some(mips);
    image.texture_descriptor.mip_level_count = mip_count;
    image.sampler = fall_texture_sampler();
    info!(
        "water falls: loaded {} ({}x{}, {} mips)",
        path.display(),
        w,
        h,
        mip_count
    );
    Some(image)
}

#[derive(Clone, Copy, Debug, Default, ShaderType)]
struct GpuFall {
    /// xyz the middle of the top edge, w the fall's height.
    top: Vec4,
    /// xyz the middle of the foot, w the height it lands at.
    foot: Vec4,
    /// xyz the way across, w half the width.
    across: Vec4,
    /// xyz the way it faces, w how far out from the foot its water lands
    /// (`landing_out`).
    out: Vec4,
    /// Each layer's speed down the sheet (metres a second).
    speeds: Vec4,
    /// What each layer's texture brightness is multiplied by for its foam
    /// (`FallLook::foam_brightness`).
    gains: Vec4,
    /// By how much each layer's texture V falls per metre down the sheet
    /// (`Layer::flow_v`).
    flow: Vec4,
    /// Each layer's speed at the lip (metres a second).
    lips: Vec4,
}

#[derive(Clone, Debug, Default, ShaderType)]
struct GpuFallList {
    /// x the falls' count.
    counts: UVec4,
    /// x streaks, y streak width, z gravity, w torn edges.
    sheet: Vec4,
    /// x refraction, y core opacity, z foam gain, w gloss.
    body: Vec4,
    /// rgb the core's colour.
    core: Vec4,
    /// x the foam's reach, y its strength, z the boil's size.
    feet: Vec4,
    /// x the rings' speed, y wavelength, z reach, w strength.
    rings: Vec4,
    /// x and y how far the outer layers stand out at the lip and the foot,
    /// z the lumps' reach, w their size.
    bend: Vec4,
    /// x the crest's bulge, y the ropes, z the sheet's contrast, w the share
    /// of the original texture it keeps.
    crest: Vec4,
    /// x the heave's height, y its reach, z its domes' size, w the rings'.
    heave: Vec4,
    falls: [GpuFall; MAX_FALLS],
}

fn gpu_list(area: Option<&AreaFalls>) -> GpuFallList {
    let mut list = GpuFallList::default();
    let Some(area) = area else {
        return list;
    };
    let look = &area.look;
    list.counts.x = area.falls.falls.len().min(MAX_FALLS) as u32;
    list.counts.y = u32::from(area.clumps_image.is_some() && area.micro_image.is_some());
    list.sheet = Vec4::new(
        look.streaks,
        look.streak_width_m,
        look.gravity,
        look.torn_edges,
    );
    list.body = Vec4::new(
        look.refraction,
        look.core_opacity,
        look.foam_gain,
        look.gloss,
    );
    list.core = look.core_colour.extend(look.sheet_body);
    list.feet = Vec4::new(look.foot_foam_m, look.foot_foam, look.boil_m, 0.0);
    list.rings = Vec4::new(
        look.ring_speed,
        look.ring_wavelength_m,
        look.ring_reach_m,
        look.rings,
    );
    list.bend = Vec4::new(
        look.body_out_m[0],
        look.body_out_m[1],
        look.lumps_m,
        look.lump_size_m,
    );
    list.crest = Vec4::new(
        look.crest_m,
        look.ropes,
        look.sheet_contrast,
        look.sheet_original,
    );
    list.heave = Vec4::new(
        look.heave_m,
        look.heave_reach_m,
        look.heave_cell_m,
        look.ring_heave_m,
    );
    for (gpu, fall) in list.falls.iter_mut().zip(&area.falls.falls) {
        let mut speeds = [0.0; 4];
        let mut gains = [1.0; 4];
        let mut flow = [0.0; 4];
        let mut lips = [0.0; 4];
        let fastest = fall.layers.first().map_or(1.0, |l| l.speed.max(0.01));
        for (n, layer) in fall.layers.iter().enumerate().take(4) {
            flow[n] = layer.flow_v;
            lips[n] = look.lip_speed * (layer.speed / fastest).clamp(0.05, 1.0).sqrt();
        }
        for ((s, gain), layer) in speeds.iter_mut().zip(gains.iter_mut()).zip(&fall.layers) {
            *s = layer.speed;
            if look.foam_brightness > 0.0 {
                *gain = layer.brightness.map_or(1.0, |b| {
                    (look.foam_brightness / b.max(0.05)).clamp(0.25, 4.0)
                });
            }
        }
        *gpu = GpuFall {
            top: fall.top.extend(fall.height()),
            foot: fall.foot.extend(fall.landing().y),
            across: fall.across.extend(fall.half_width),
            out: fall.out.extend(landing_out(fall, look)),
            speeds: Vec4::from_array(speeds),
            gains: Vec4::from_array(gains),
            flow: Vec4::from_array(flow),
            lips: Vec4::from_array(lips),
        };
    }
    list
}

/// The mist and spray at each fall's foot.
fn emitters(area: &AreaFalls) -> Vec<kjk_game::gpu_particles::Emitter> {
    use kjk_game::gpu_particles::{Emitter, Kind};
    let look = &area.look;
    let mut out = Vec::new();
    for fall in &area.falls.falls {
        let landing = fall.landing();
        let half = fall.across * (fall.half_width * 0.85);
        let width = fall.half_width * 2.0;
        // The foot lies a little in front of the rock, where the sheet's
        // water lands.
        let at = landing + fall.out * landing_out(fall, look);
        out.push(Emitter {
            kind: Kind::Mist,
            from: at - half + Vec3::Y * 0.3,
            to: at + half + Vec3::Y * 0.3,
            radius: 1.2,
            count: (look.mist_per_m * width).round() as u32,
            life_s: look.mist_life_s,
            velocity: fall.out * 0.5 + Vec3::Y * look.mist_rise,
            spread: Vec3::new(0.35, 0.15, 0.35),
            gravity: 0.0,
            drag: 0.25,
            wind: 0.6,
            size_m: look.mist_size_m,
            opacity: look.mist_opacity,
            fade: [0.15, 0.45],
            colour: look.mist_colour,
            forward: 0.6,
            own_light: look.mist_own_light,
            streak_s: 0.0,
        });
        // Billowing side-bank mist clouds where wide falls churn against the
        // canyon corners (e.g. Dantooine Grove's foot mist clouds).
        if look.mist_opacity >= 0.06 && look.mist_per_m > 0.0 {
            for side in [-1.0f32, 1.0] {
                let bank = at + fall.across * (side * fall.half_width * 0.86) + fall.out * 0.9 + Vec3::Y * 0.5;
                out.push(Emitter {
                    kind: Kind::Mist,
                    from: bank - fall.across * (side * 1.3),
                    to: bank + fall.across * (side * 0.35),
                    radius: 1.6,
                    count: (look.mist_per_m * 3.8).round().max(1.0) as u32,
                    life_s: look.mist_life_s * 0.9,
                    velocity: fall.out * 0.75 + fall.across * (side * 0.25) + Vec3::Y * (look.mist_rise * 1.2),
                    spread: Vec3::new(0.45, 0.22, 0.45),
                    gravity: 0.0,
                    drag: 0.28,
                    wind: 0.6,
                    size_m: [look.mist_size_m[0] * 1.15, look.mist_size_m[1] * 1.15],
                    opacity: look.mist_opacity * 1.15,
                    fade: [0.18, 0.45],
                    colour: look.mist_colour,
                    forward: 0.55,
                    own_light: look.mist_own_light,
                    streak_s: 0.0,
                });
            }
        }
        if look.haze_per_m > 0.0 {
            let [near, far] = look.haze_out_m;
            let middle = at + fall.out * ((near + far) * 0.5) + Vec3::Y * 1.5;
            out.push(Emitter {
                kind: Kind::Mist,
                from: middle - half,
                to: middle + half,
                radius: ((far - near) * 0.5).max(0.5),
                count: (look.haze_per_m * width).round() as u32,
                life_s: look.haze_life_s,
                velocity: fall.out * 0.15 + Vec3::Y * 0.08,
                spread: Vec3::new(0.2, 0.05, 0.2),
                gravity: 0.0,
                drag: 0.4,
                wind: 0.9,
                size_m: look.haze_size_m,
                opacity: look.haze_opacity,
                fade: [0.3, 0.5],
                colour: look.mist_colour,
                forward: 0.4,
                own_light: look.mist_own_light,
                streak_s: 0.0,
            });
        }
        let on_rock = fall.pool_y.is_none();
        let (share, size, speed, spread) = if on_rock {
            (look.spray_on_rock.max(0.0), 0.7, 0.75, 1.35)
        } else {
            (1.0, 1.0, 1.0, 1.0)
        };
        let spray_speed = look.spray_speed * speed;
        let impact = at + fall.out * 0.35;
        out.push(Emitter {
            kind: Kind::Spray,
            from: impact - half + Vec3::Y * 0.15,
            to: impact + half + Vec3::Y * 0.15,
            radius: 0.7,
            count: (look.spray_per_m * width * share).round() as u32,
            life_s: look.spray_life_s,
            velocity: fall.out * (spray_speed * 0.65) + Vec3::Y * (spray_speed * 0.8),
            spread: Vec3::splat(spray_speed * 0.5 * spread),
            gravity: 9.8,
            drag: 0.85,
            wind: 0.3,
            size_m: [look.spray_size_m * size, look.spray_size_m * size * 0.7],
            opacity: look.spray_opacity,
            fade: [0.04, 0.55],
            colour: look.churn_colour * 1.15,
            forward: 0.8,
            own_light: look.mist_own_light,
            streak_s: 0.0,
        });
        if look.churn_per_m > 0.0 {
            let churn_share = if on_rock { 0.85 } else { 1.0 };
            let churn_speed = look.churn_speed * if on_rock { 0.82 } else { 1.0 };
            out.push(Emitter {
                kind: Kind::Churn,
                from: impact - half + Vec3::Y * 0.05,
                to: impact + half + Vec3::Y * 0.05,
                radius: 0.9,
                count: (look.churn_per_m * width * churn_share).round() as u32,
                life_s: look.churn_life_s,
                velocity: fall.out * (churn_speed * 0.55) + Vec3::Y * (churn_speed * 0.9),
                spread: Vec3::new(1.0, 0.55, 1.0) * (churn_speed * 0.52 * spread),
                gravity: look.churn_gravity,
                drag: 0.85,
                wind: 0.2,
                size_m: look.churn_size_m.map(|m| m * size.max(0.8)),
                opacity: look.churn_opacity,
                fade: [0.06, 0.45],
                colour: look.churn_colour,
                forward: 0.55,
                own_light: look.churn_own_light,
                streak_s: look.churn_softness,
            });
        }
        if look.mass_per_m > 0.0 {
            // The mass of white water where the fall lands, under the
            // billows: large, soft, slow billows that overlap into one body.
            out.push(Emitter {
                kind: Kind::Churn,
                from: at - half * 1.05 - Vec3::Y * 0.1,
                to: at + half * 1.05 - Vec3::Y * 0.1,
                radius: (look.body_depth_m[1] * 0.6).max(0.5),
                count: (look.mass_per_m * width * share).round() as u32,
                life_s: look.mass_life_s,
                velocity: fall.out * (look.mass_rise * 0.6) + Vec3::Y * look.mass_rise,
                spread: Vec3::new(0.5, 0.25, 0.5),
                gravity: look.mass_rise * 0.8,
                drag: 1.2,
                wind: 0.05,
                size_m: look.mass_size_m.map(|m| m * size.max(0.7)),
                opacity: look.churn_opacity,
                fade: [0.12, 0.7],
                colour: look.churn_colour,
                forward: 0.3,
                own_light: look.churn_own_light,
                streak_s: 1.0,
            });
        }
        if look.peel_per_m > 0.0 {
            out.extend(peeling(fall, look));
        }
    }
    if look.in_place_puffs >= 1.0 {
        for original in &area.replaced {
            let Some(fall) = (area.falls.falls.iter()).min_by(|a, b| {
                let da = a
                    .landing()
                    .distance(original.at)
                    .min(a.top.distance(original.at));
                let db = b
                    .landing()
                    .distance(original.at)
                    .min(b.top.distance(original.at));
                da.total_cmp(&db)
            }) else {
                continue;
            };
            let [long, short] = if original.area_m[0] >= original.area_m[1] {
                [
                    (original.sides[0], original.area_m[0]),
                    (original.sides[1], original.area_m[1]),
                ]
            } else {
                [
                    (original.sides[1], original.area_m[1]),
                    (original.sides[0], original.area_m[0]),
                ]
            };
            let half = long.0 * (long.1 * 0.5);
            let most = (look.in_place_most_m)
                .min(look.in_place_most_share * fall.half_width * 2.0)
                .max(0.1);
            let size = (original.size_m).map(|m| (m.max(0.1) * look.in_place_size).min(most));
            // The mist stays inside the gorge: no puff is born further across
            // than 90% of the fall's half width from its middle, at its foot
            // or its top, whichever the emitter stands nearer.
            let by_top =
                (original.at.y - fall.top.y).abs() < (original.at.y - fall.landing().y).abs();
            let middle = if by_top { fall.top } else { fall.landing() };
            let (lift, gain) = if by_top {
                (Vec3::Y * look.in_place_top_lift_m, look.in_place_top_gain)
            } else {
                (Vec3::ZERO, 1.0)
            };
            let inside = |p: Vec3| {
                let a = (p - middle).dot(fall.across);
                let reach =
                    (fall.half_width * look.in_place_reach - look.in_place_inset_m).max(0.0);
                p - fall.across * (a - a.clamp(-reach, reach))
            };
            out.push(Emitter {
                kind: Kind::Mist,
                from: inside(original.at - half) + lift,
                to: inside(original.at + half) + lift,
                radius: (short.1 * 0.5).max(size[0] * 0.3),
                count: look.in_place_puffs.round() as u32,
                life_s: original.life_s.max(1.0),
                velocity: fall.out * (original.speed * 0.5) + Vec3::Y * look.mist_rise,
                spread: Vec3::new(0.3, 0.12, 0.3),
                gravity: 0.0,
                drag: 0.25,
                wind: 0.7,
                size_m: size,
                opacity: look.in_place_opacity * gain,
                fade: [0.2, 0.5],
                colour: look.mist_colour,
                forward: 0.5,
                own_light: look.mist_own_light,
                streak_s: 0.0,
            });
        }
    }
    out
}

/// How far out from fall `fall`'s foot (metres) its water lands: the middle
/// of its body's foot, which its arc carries out from the cliff
/// (`kjk_game::falls::body_mesh`).
pub fn landing_out(fall: &Fall, look: &FallLook) -> f32 {
    let t = (2.0 * fall.height() / 9.81).sqrt();
    let most = look.arc_most_m.max(0.01);
    let arc = most * (1.0 - (-look.arc_speed * t / most).exp());
    (arc + look.body_depth_m[1] * 0.5).max(0.6)
}

/// The shape of each fall's own body (`kjk_game::falls::body_mesh`).
pub fn body_shape(look: &FallLook) -> kjk_game::falls::BodyShape {
    kjk_game::falls::BodyShape {
        depth_m: look.body_depth_m,
        spread: look.body_spread,
        arc_speed: look.arc_speed,
        arc_most_m: look.arc_most_m,
        tongue_m: look.tongue_m,
        sink_m: look.sink_m,
        core_width: look.core_width,
        core_depth: look.core_depth,
    }
}

/// How far from the middle of fall `fall`'s landing line (metres) the
/// water round its foot heaves (`spawn::Spawner::refined_for_falls`).
pub fn foot_reach(fall: &Fall, look: &FallLook) -> f32 {
    fall.half_width + look.heave_reach_m * 2.0
}

/// The streaks that peel off fall `fall`'s sheet: off its front at the lip,
/// leaving it a little faster than the sheet, and off each side lower down,
/// at the speed the water has there.
fn peeling(fall: &Fall, look: &FallLook) -> Vec<kjk_game::gpu_particles::Emitter> {
    use kjk_game::gpu_particles::{Emitter, Kind};
    let height = fall.height();
    let width = fall.half_width * 2.0;
    let g = 9.81 * look.gravity;
    let v0 = look.lip_speed.max(0.3);
    let fall_s = ((v0 * v0 + 2.0 * g * height).sqrt() - v0) / g.max(0.1);
    let streak =
        |from: Vec3, to: Vec3, count: f32, velocity: Vec3, spread: Vec3, life_s: f32| Emitter {
            kind: Kind::Spray,
            from,
            to,
            radius: 0.15,
            count: count.round().max(1.0) as u32,
            life_s,
            velocity,
            spread,
            gravity: g,
            drag: 0.1,
            wind: 0.15,
            size_m: [look.peel_size_m, look.peel_size_m * 0.8],
            opacity: look.peel_opacity,
            fade: [0.08, 0.75],
            colour: look.churn_colour * 1.1,
            forward: 0.6,
            own_light: look.churn_own_light,
            streak_s: look.peel_streak_s,
        };
    let half = fall.across * (fall.half_width * 0.76);
    let mut out = vec![streak(
        fall.top - half,
        fall.top + half,
        look.peel_per_m * width,
        fall.out * look.peel_out + Vec3::Y * -(v0 * 0.3),
        Vec3::new(0.25, 0.2, 0.25) * look.peel_out,
        fall_s * 1.05,
    )];
    // Fine sparkling droplets peeling off the outer breaking water ropes along
    // both sides, curving gently outward and falling under gravity.
    let reach = landing_out(fall, look);
    let middle_at = |share: f32| {
        fall.top + (fall.landing() - fall.top) * share + fall.out * (reach * share.sqrt())
    };
    let speed_mid = (v0 * v0 + 2.0 * g * height * 0.45).sqrt();
    for side in [-1.0f32, 1.0] {
        let edge = fall.across * (side * fall.half_width * 0.74);
        out.push(streak(
            middle_at(0.18) + edge,
            middle_at(0.76) + edge,
            look.peel_per_m * height * 0.34,
            Vec3::Y * -speed_mid
                + fall.across * (side * look.peel_out * 0.20)
                + fall.out * (look.peel_out * 0.45),
            Vec3::new(0.24, 0.55, 0.24) * look.peel_out,
            (fall_s * 0.34).max(0.26),
        ));
    }
    // Breaking droplets and fine spray bursts detaching from the front face
    // across the lower half as falling water fronts shatter near the foot.
    let speed_low = (v0 * v0 + 2.0 * g * height * 0.62).sqrt();
    for (share_y, count_k, life_k, streak_k) in [
        (0.48f32, 1.1f32, 0.52f32, 0.85f32),
        (0.70, 1.45, 0.34, 0.72),
        (0.84, 1.65, 0.24, 0.58),
    ] {
        let row_mid = middle_at(share_y) + fall.out * (look.body_depth_m[1] * 0.42 * share_y);
        let row_half = fall.across * (fall.half_width * 0.76);
        out.push(Emitter {
            kind: Kind::Spray,
            from: row_mid - row_half,
            to: row_mid + row_half,
            radius: 0.45,
            count: (look.peel_per_m * width * count_k).round().max(1.0) as u32,
            life_s: (fall_s * life_k).max(0.22),
            velocity: Vec3::Y * -(speed_low * 0.85) + fall.out * (look.peel_out * 1.18),
            spread: Vec3::new(0.95, 1.4, 0.95) * look.peel_out,
            gravity: g * 1.35,
            drag: 0.25,
            wind: 0.22,
            size_m: [look.peel_size_m * 1.25, look.peel_size_m * 0.75],
            opacity: (look.peel_opacity * 1.05).min(0.85),
            fade: [0.12, 0.65],
            colour: look.churn_colour * 1.15,
            forward: 0.7,
            own_light: look.churn_own_light,
            streak_s: look.peel_streak_s * streak_k,
        });
    }
    out
}

fn pockets(area: &AreaFalls) -> Vec<crate::weather_air::Pocket> {
    let look = &area.look;
    area.falls
        .falls
        .iter()
        .map(|fall| crate::weather_air::Pocket {
            at: fall.landing() + fall.out * 1.5 - Vec3::Y * 0.5,
            radius: look.air_radius_m.max(fall.half_width * 1.5),
            height: look.air_height_m,
            density: look.air_density,
        })
        .collect()
}

/// Puts the falls of the area drawn now on the graphics card, and their
/// emitters and pockets in place, under Enhanced lighting.
fn follow_scene(
    scene: Option<Res<kjk_game::scene::SceneContent>>,
    lighting: Option<Res<kjk_game::rolloff::LightingMode>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    mut images: ResMut<Assets<Image>>,
    mut emitters_now: ResMut<kjk_game::gpu_particles::Emitters>,
    mut added: ResMut<crate::weather_air::AddedPockets>,
    mut replaced_now: ResMut<ReplacedEmitters>,
) {
    let enhanced = lighting.is_some_and(|l| l.enhanced());
    let area = scene
        .as_deref()
        .and_then(|scene| scene.0.builds.get::<AreaFalls>())
        .filter(|_| enhanced);
    if let Some(mut buffer) = buffers.get_mut(&FALL_LIST) {
        kjk_game::shader_data::set(&mut buffer, &gpu_list(area));
    }
    if let Some(area) = area {
        if let Some(img) = &area.clumps_image {
            let _ = images.insert(&FALL_CLUMPS, img.clone());
        }
        if let Some(img) = &area.micro_image {
            let _ = images.insert(&FALL_MICRO, img.clone());
        }
    }
    if let (Some(area), Some(scene)) = (area, scene.as_deref()) {
        info!(
            "water falls: {} falls drawn, area ambient {:?}",
            area.falls.falls.len(),
            scene.0.ambient
        );
    }
    emitters_now.set("water falls", area.map_or_else(Vec::new, emitters));
    replaced_now.set(
        "water falls",
        area.map_or_else(std::collections::BTreeSet::new, |area| {
            (area.replaced.iter())
                .map(|r| (r.model, r.node.clone()))
                .collect()
        }),
    );
    match area {
        Some(area) => {
            added.0.insert("water falls", pockets(area));
        }
        None => {
            added.0.remove("water falls");
        }
    }
}

/// Whether the scene or the lighting mode changed this frame.
fn scene_or_lighting_changed(
    scene: Option<Res<kjk_game::scene::SceneContent>>,
    lighting: Option<Res<kjk_game::rolloff::LightingMode>>,
) -> bool {
    scene.is_some_and(|s| s.is_changed()) || lighting.is_some_and(|l| l.is_changed())
}

pub struct WaterFallsPlugin;

impl Plugin for WaterFallsPlugin {
    fn build(&self, app: &mut App) {
        let _ = app
            .world_mut()
            .resource_mut::<Assets<ShaderBuffer>>()
            .insert(
                &FALL_LIST,
                kjk_game::shader_data::buffer_of(&gpu_list(None)),
            );
        {
            let mut images = app.world_mut().resource_mut::<Assets<Image>>();
            let _ = images.insert(&FALL_CLUMPS, fallback_fall_image([140, 80, 128, 128]));
            let _ = images.insert(&FALL_MICRO, fallback_fall_image([128, 96, 128, 128]));
        }
        app.init_resource::<kjk_game::gpu_particles::Emitters>()
            .init_resource::<crate::weather_air::AddedPockets>()
            .init_resource::<ReplacedEmitters>()
            .add_systems(
                Update,
                follow_scene
                    .after(crate::spawn::spawn_scene)
                    .run_if(scene_or_lighting_changed),
            );
    }
}
