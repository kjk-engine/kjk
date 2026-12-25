//! The numbers that make one creature's or one area's surfaces look like
//! themselves, for shaders that many of them share.
//!
//! A shader holds the method, such as how wet leaves shine. A mod holds the
//! numbers that suit its own creature or area, such as an olive tint. Each
//! table below names those numbers, and its defaults favour no creature and
//! no area. A new number that was tuned for one of them goes into a table
//! here and never into a shader.
//!
//! An area's numbers are in `shading/<area>.toml`. `shading/common.toml` holds
//! the ones that a mod gives every area, and the area's file goes over it. A
//! later mod goes over an earlier one, key by key.
//!
//! ```toml
//! [walls]
//! stain = [0.5, 0.47, 0.43]
//!
//! [hanging]
//! leaf_grey = 0.17
//! ```
//!
//! A creature's numbers are in the TXI of its skin texture, one on a line,
//! with `kjkhide_` before the name:
//!
//! ```text
//! kjkskin 1
//! kjkfolds 1
//! kjkhide_oil 0.92 0.96 0.78
//! ```

use bevy::math::Vec4;
use bevy::render::render_resource::ShaderType;
use record::ModSource;

/// A table of numbers that a shader reads, each up to four of them.
pub trait Shading: Default + Copy + PartialEq {
    /// Its table in a shading file.
    const TABLE: &'static str;

    /// The number `key`, and how many parts it has.
    fn slot(&mut self, key: &str) -> Option<(&mut Vec4, usize)>;

    /// Sets the number `key`, or says why it cannot.
    fn set(&mut self, key: &str, values: &[f32]) -> Result<(), String> {
        let (slot, parts) = self
            .slot(key)
            .ok_or_else(|| format!("[{}] has no number `{key}`", Self::TABLE))?;
        if values.len() != parts || values.iter().any(|v| !v.is_finite()) {
            return Err(format!("[{}] `{key}` takes {parts} numbers", Self::TABLE));
        }
        for (i, value) in values.iter().enumerate() {
            slot[i] = *value;
        }
        Ok(())
    }
}

macro_rules! shading {
    ($(#[$doc:meta])* $name:ident, $table:literal, { $($(#[$field_doc:meta])* $field:ident: [$($value:expr),+],)+ }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, ShaderType)]
        pub struct $name {
            $($(#[$field_doc])* pub $field: Vec4,)+
        }

        impl Default for $name {
            fn default() -> $name {
                $name {
                    $($field: {
                        let mut all = Vec4::ZERO;
                        for (i, value) in [$($value),+].into_iter().enumerate() {
                            all[i] = value;
                        }
                        all
                    },)+
                }
            }
        }

        impl Shading for $name {
            const TABLE: &'static str = $table;

            fn slot(&mut self, key: &str) -> Option<(&mut Vec4, usize)> {
                match key {
                    $(stringify!($field) => Some((&mut self.$field, [$($value),+].len())),)+
                    _ => None,
                }
            }
        }
    };
}

shading! {
    /// A creature's hide (`HideLook` in `odyssey_hide.wesl`).
    HideLook, "hide", {
        /// The colour of the light that comes out through thin skin.
        glow: [0.36, 0.36, 0.36],
        /// The colour of the light that comes out of dark, thick hide.
        glow_dark: [0.045, 0.045, 0.045],
        /// The colour of the light that comes out of the thinnest flesh.
        glow_thin: [0.70, 0.36, 0.25],
        /// What the oil on pale hide leaves of a mirrored light.
        oil: [0.94, 0.94, 0.94],
        /// The same on dark hide.
        oil_dark: [0.62, 0.62, 0.62],
        /// Which paint counts as dark hide: the brightness under which it is
        /// fully dark and over which it is pale, then the redness where flesh
        /// starts and where it is no hide at all. By default none is dark.
        dark: [-2.0, -1.0, 1.10, 1.45],
        /// The redness where the wet flesh of a mouth starts and where it is
        /// full. By default no flesh is a mouth.
        mouth: [10.0, 11.0],
        /// The spit in a mouth: how strongly it mirrors the strongest light of
        /// the room, how strongly the room, and how far its beads turn to a lamp.
        spit: [4.0, 0.7, 1.35],
        /// The pores: the metres that their picture covers, how steep they
        /// are, how much duller and how much darker they are than the skin.
        pores: [0.30, 0.50, 0.10, 0.10],
        /// How the pores' depth varies over the body: the least and the most
        /// from place to place, then the least and the most from pore to pore.
        pore_depth: [1.0, 1.0, 1.0, 1.0],
        /// How much of a pore the light in the skin still shows, and by how
        /// many metres the pores' places are bent.
        pore_place: [0.55, 0.0],
        /// How many metres light travels in the hide, the metres of the
        /// smallest shape that the oil follows, and how much of the paint's
        /// fine contrast stays.
        soft: [0.0055, 0.007, 0.48],
        /// How much of a wrinkle red, green and blue still show.
        sharp: [0.47, 0.47, 0.47],
        /// How strongly the skin, its oil, its moisture and its slime mirror.
        mirror: [0.04, 0.04, 0.04, 0.03],
        /// How rough thin and thick moisture are, then thin and thick slime.
        rough: [0.40, 0.27, 0.36, 0.23],
        /// How fast red, green and blue fade in a closed crease, and how much
        /// light its floor keeps.
        crease: [1.0, 1.0, 1.0, 0.30],
        /// How much a crease darkens red, green and blue of the paint.
        crease_paint: [0.13, 0.13, 0.13],
        /// The same on the lids and the eyes.
        lid_crease: [0.90, 0.90, 0.90],
        /// How much a stretched and a squeezed wrinkle change, and the least
        /// and the most that is left of one.
        squeeze: [2.0, 5.0, 0.6, 2.0],
    }
}

shading! {
    /// Rock walls and bark (`WallLook` in `odyssey_rock_wall.wesl`).
    WallLook, "walls", {
        /// The soil at a wall's foot where the area has no ground file, linear.
        foot_soil: [0.013, 0.013, 0.013],
        /// What the streaks of old rain leave of the rock's colour.
        stain: [0.47, 0.47, 0.47],
        /// The colour of lichen on rock, as a share of the rock's brightness.
        lichen: [1.65, 1.65, 1.65],
        /// How much of each colour the wet edge round a root takes away.
        root_wet: [0.155, 0.155, 0.155],
        /// The colour of the light that bounces in the bark's cracks.
        bark_crack: [1.0, 1.0, 1.0],
        /// The colour of moss on bark, and how much of its picture's own colour
        /// it keeps.
        bark_moss: [1.0, 1.0, 1.0, 1.0],
        /// The colour of the crusts on bark.
        bark_lichen: [0.95, 0.95, 0.95],
        /// The colour that ochre and olive bark is brought to.
        bark_plain: [1.0, 1.0, 1.0],
        /// How far ochre bark is brought to it, how far olive bark, and the most.
        bark_plain_share: [0.0, 0.0, 0.0],
        /// The colour of the bark's outer plates, and how far they take it.
        bark_caps: [1.0, 1.0, 1.0, 0.0],
        /// How bright the outer plates are.
        bark_caps_light: [1.0],
        /// The colour of the plates' sides, and how far they take it.
        bark_mid: [1.0, 1.0, 1.0, 0.0],
        /// What the damp at a trunk's foot leaves of the bark's colour.
        bark_foot_wet: [0.59, 0.59, 0.59],
        /// The colour of the light along the rim of moss.
        bark_sheen: [0.38, 0.38, 0.38],
        /// The colour of the sky that wet bark mirrors in the open.
        bark_sky: [1.0, 1.0, 1.0],
        /// The colour of what it mirrors in the shade.
        bark_shade: [1.0, 1.0, 1.0],
        /// How damp moss colours the sky's light.
        bark_moss_sky: [0.68, 0.68, 0.68],
        /// How the crusts colour the sky's light.
        bark_lichen_sky: [0.88, 0.88, 0.88],
    }
}

shading! {
    /// Hanging plants (`HangLook` in `grass.wesl`).
    HangLook, "hanging", {
        /// The colour of the lichen on stems, and how much of it shows.
        stem_fleck: [1.7, 1.7, 1.7, 0.0],
        /// The colour of the moss on stems, and how much of it shows.
        stem_moss: [0.08, 0.08, 0.08, 0.0],
        /// The colour of the stems' shine.
        stem_shine: [0.85, 0.85, 0.85],
        /// The leaves' colours vary between these two.
        leaf_cool: [1.0, 1.0, 1.0],
        leaf_warm: [1.0, 1.0, 1.0],
        /// The colour of young leaves at the strands' tips.
        leaf_young: [1.0, 1.0, 1.0],
        /// The colour of old leaves, and how far they take it.
        leaf_old: [1.0, 1.0, 1.0, 0.0],
        /// The colour of the leaves' undersides.
        leaf_under: [0.92, 0.92, 0.92],
        /// The colour of the light that comes through a leaf.
        leaf_through: [0.80, 0.80, 0.80],
        /// How bright the leaves are on free strands, on their host and under
        /// open sky, and how much of it a long strand keeps at its end.
        leaf_bright: [1.0, 1.0, 1.0, 1.0],
        /// The colour of the leaves' wet shine.
        leaf_shine: [0.91, 0.91, 0.91],
        /// The same where the light picture is one of KOTOR's own.
        leaf_shine_plain: [0.92, 0.92, 0.92],
        /// How much greyer the leaves are than their picture.
        leaf_grey: [0.0],
    }
}

shading! {
    /// The sand of the ground (`SandLook` in `ground_compose.wesl`). A ground file's
    /// `[sand]` table holds its shape and its mean colour.
    SandLook, "sand", {
        /// How the darkest mineral grains change the sand's colour.
        mineral_dark: [-0.65, -0.65, -0.65],
        /// How the lightest mineral grains change it.
        mineral_light: [0.69, 0.69, 0.69],
        /// How much lighter the sorted sand of a crest is.
        crest_wash: [0.040, 0.040, 0.040],
        /// How much darker sorted sand is everywhere.
        sorted_base: [0.007, 0.007, 0.007],
        /// How much lighter the ripples' tops are.
        ripple_salt: [0.20, 0.20, 0.20],
        /// How much lighter sand is that has slipped.
        slip_salt: [0.135, 0.135, 0.135],
        /// How much the shaded side of a ripple takes away.
        lee: [0.31, 0.31, 0.31],
        /// How much a trough takes away.
        hollow: [0.07, 0.07, 0.07],
        /// How much a fresh boot print takes away.
        print_fresh: [0.165, 0.165, 0.165],
        /// How much trodden ground takes away.
        print_trod: [0.127, 0.127, 0.127],
        /// How much lighter far sand is.
        far_glow: [0.145, 0.145, 0.145],
        /// How much far drifts and sorted fields differ from the rest.
        far_drift: [0.21, 0.21, 0.21],
        /// How much lighter the sorted grains on a crest are.
        crest_sorted: [0.022, 0.022, 0.022],
        /// How much the coarse grains in a trough take away.
        lag: [0.038, 0.038, 0.038],
        /// How much light turned faces lose to the sand around them.
        shelter: [0.074, 0.074, 0.074],
        /// How much lighter the drift behind an obstacle is.
        wake: [0.88, 0.88, 0.88],
        /// How much the wind-cut hollows differ from the rest.
        swale: [0.064, 0.064, 0.064],
        /// How much lighter the fans of fine grains on slopes are.
        fan: [0.137, 0.137, 0.137],
        /// How much the ripples of the hills differ from the rest.
        rib: [0.24, 0.24, 0.24],
        /// How much lighter than its mean the sand may get.
        brightest: [1.14, 1.14, 1.14],
        /// The colour that all of the sand is multiplied by.
        tone: [0.985, 0.985, 0.985],
    }
}

shading! {
    /// Sand that flies in a gust (`FlyingSandLook` in `crest_sand.wesl` and
    /// `sand_rush.wesl`).
    FlyingSandLook, "flying_sand", {
        /// The colour of the sand that flies off the dunes' crests, as a picture stores it.
        colour: [0.68, 0.68, 0.68],
        /// How much lighter the smoke of a crest is than that colour.
        crest: [1.75, 1.75, 1.75],
        /// The colour of that smoke before the sky.
        crest_sky: [0.90, 0.90, 0.90],
        /// How much lighter the sand that runs over the ground is than that colour.
        rush: [1.60, 1.60, 1.60],
        /// The colour of a lit grain seen from low down.
        grain_low: [0.87, 0.87, 0.87],
        /// The colour of a lit grain seen from above.
        grain_high: [0.93, 0.93, 0.93],
        /// The colour of a grain's shaded side.
        grain_dark: [0.42, 0.42, 0.42],
        /// How much light stays in the flying sand's shadow.
        shade: [0.086, 0.086, 0.086],
        /// The colour of the thin veil.
        veil: [1.0, 1.0, 1.0],
        /// The colour of the dense veil.
        veil_dense: [0.92, 0.92, 0.92],
        /// The colour of the veil before the sky.
        veil_sky: [0.83, 0.83, 0.83],
        /// The colour of a surge's foot at the ground.
        foot_low: [0.47, 0.47, 0.47],
        /// The colour of the foot's top.
        foot_high: [1.48, 1.48, 1.48],
    }
}

/// The hide's numbers from its texture's TXI (`TextureFacts::hide`), and what
/// is wrong with those that were left out.
pub fn hide_look(settings: &[(String, Vec<f32>)]) -> (HideLook, Vec<String>) {
    let mut look = HideLook::default();
    let wrong = (settings.iter())
        .filter_map(|(key, values)| look.set(key, values).err())
        .collect();
    (look, wrong)
}

/// The shading files' texts for `area` in `mods`, in the order in which they
/// go over one another, each with where it is.
pub(crate) fn texts(mods: &[ModSource], area: &str) -> Vec<(String, Result<String, String>)> {
    let mut found = Vec::new();
    for name in ["common", area] {
        let wanted = format!("shading/{name}.toml");
        for source in mods {
            let Ok(names) = source.list_subdir("shading", "toml") else {
                continue;
            };
            let Some(path) = (names.into_iter()).find(|n| n.eq_ignore_ascii_case(&wanted)) else {
                continue;
            };
            let file = crate::level_data::ModFileRef {
                source: source.clone(),
                path,
            };
            let text = file.read().and_then(|bytes| {
                String::from_utf8(bytes).map_err(|_| "it is not UTF-8 text".into())
            });
            found.push((file.label(), text));
        }
    }
    found
}

/// The table `T` from `texts`, and what is wrong with the numbers that were
/// left out.
pub fn read<T: Shading>(texts: &[(String, Result<String, String>)]) -> (T, Vec<String>) {
    let mut look = T::default();
    let mut wrong = Vec::new();
    for (label, text) in texts {
        let table = (text.clone())
            .and_then(|text| toml::from_str::<toml::Table>(&text).map_err(|e| e.to_string()));
        let table = match table {
            Ok(table) => table,
            Err(why) => {
                wrong.push(format!("{label}: {why}"));
                continue;
            }
        };
        let Some(numbers) = table.get(T::TABLE) else {
            continue;
        };
        let Some(numbers) = numbers.as_table() else {
            wrong.push(format!("{label}: `{}` is not a table", T::TABLE));
            continue;
        };
        for (key, value) in numbers {
            let number = |v: &toml::Value| {
                v.as_float()
                    .or_else(|| v.as_integer().map(|i| i as f64))
                    .map_or(f32::NAN, |v| v as f32)
            };
            let values: Vec<f32> = match value {
                toml::Value::Array(values) => values.iter().map(number).collect(),
                one => vec![number(one)],
            };
            if let Err(why) = look.set(key, &values) {
                wrong.push(format!("{label}: {why}"));
            }
        }
    }
    (look, wrong)
}
