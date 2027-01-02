//! What the main surface shader, `odyssey.wesl`, is made of
//! (docs/MAIN-SHADER.md): its modules, its soft switches, its spare slots
//! and the settings of its look-dev rewrites. The game, its build script,
//! the approved tests and the probes read them here, so that each has one
//! home.
//!
//! This crate depends on nothing, so that a build script can use it. The
//! text rewrite that a look-dev build makes with these settings is the
//! crate `shader_lookdev`.

/// The file of the main shader's root module.
pub const ROOT_FILE: &str = "odyssey.wesl";

/// The main shader's root module, as WESL names it.
pub const ROOT: &str = "kjk::odyssey";

/// The file of the module that declares the main shader's bindings, which
/// the look-dev build's run-time tests read.
pub const HOME_FILE: &str = "odyssey_bindings.wesl";

/// The module of [`HOME_FILE`], as WESL names it.
pub const HOME: &str = "kjk::odyssey_bindings";

/// The modules of the main shader that the rendering hub holds, in
/// `crates/game_render/src`.
/// The root imports each one as `kjk::<file name without .wesl>`.
pub const MODULES: &[&str] = &[
    "ground_compose.wesl",
    "ground_stamps.wesl",
    "odyssey_ambient.wesl",
    "odyssey_bindings.wesl",
    "odyssey_brdf.wesl",
    "odyssey_built.wesl",
    "odyssey_casters.wesl",
    "odyssey_cloud_shade.wesl",
    "odyssey_contact_shadow.wesl",
    "odyssey_doorway.wesl",
    "odyssey_exterior_sun.wesl",
    "odyssey_fight_lights.wesl",
    "odyssey_fitted_lights.wesl",
    "odyssey_ground.wesl",
    "odyssey_helpers.wesl",
    "odyssey_hide.wesl",
    "odyssey_light_list.wesl",
    "odyssey_lightmap.wesl",
    "odyssey_material_maps.wesl",
    "odyssey_micro_shadow.wesl",
    "odyssey_overdraw.wesl",
    "odyssey_parallax.wesl",
    "odyssey_probes.wesl",
    "odyssey_ray_gi.wesl",
    "odyssey_ray_shadows.wesl",
    "odyssey_remaster_helpers.wesl",
    "odyssey_rock_wall.wesl",
    "odyssey_room_shadow.wesl",
    "odyssey_sand.wesl",
    "odyssey_shadows.wesl",
    "odyssey_sun_stencil.wesl",
    "odyssey_surround.wesl",
    "odyssey_water.wesl",
    "odyssey_water_fall.wesl",
    "odyssey_water_body.wesl",
    "odyssey_water_field.wesl",
    "odyssey_water_liquid.wesl",
    "odyssey_water_reflect.wesl",
    "odyssey_water_river.wesl",
    "odyssey_water_shore.wesl",
    "odyssey_water_wet.wesl",
    "odyssey_weather.wesl",
    "odyssey_wound.wesl",
    "sand_relief.wesl",
    "sand_switches.wesl",
];

/// Whether the file `file` holds the root or a module of the main shader.
pub fn is_main_shader_file(file: &str) -> bool {
    file == ROOT_FILE || MODULES.contains(&file)
}

/// Whether the module `module`, as WESL names it, is the root or a module
/// of the main shader.
pub fn is_main_shader_module(module: &str) -> bool {
    std::iter::once(ROOT_FILE)
        .chain(MODULES.iter().copied())
        .any(|file| module_path(file) == module)
}

/// The module that the file `file` holds, as WESL names it, such as
/// `kjk::odyssey_brdf` for `odyssey_brdf.wesl`.
pub fn module_path(file: &str) -> String {
    format!("kjk::{}", file.trim_end_matches(".wesl"))
}

/// The main shader's soft switches, in the order of their bits in
/// `OdysseyParams::switches`. A soft switch is a feature switch of a
/// material's key that only guards statements of the fragment shader. A
/// look-dev build tests them at run time, so that materials which differ
/// only by them share one wide variant. The game keeps the condition that
/// turns each one on beside its name (`material::SOFT_SWITCHES`), and the
/// compiler checks that the two lists name the same switches in the same
/// order ([`is_soft_switch`]).
///
/// `HAS_HEIGHT_MAP` is not one: it declares `uv` by a call of `parallax_uv`
/// on a name it declares before, which a run-time test cannot hold.
/// `ALPHA_TEST` is not one either. It guards a `discard`, which tested at
/// run time would stay in the shader of every opaque surface and turn off
/// the graphics card's early depth test there.
pub const SOFT_SWITCHES: [&str; 11] = [
    "HAS_LIGHTMAP_TEX",
    "HAS_DIR_LIGHTMAP_TEX",
    "HAS_PBR_RM_TEX",
    "SHADOWED_SURFACE",
    "PLAIN_UNLIT_SURFACE",
    "ROOM_SURFACE",
    "SLOT_TINT",
    "HAS_EMISSIVE_MAP",
    "HAS_PACKED_HEIGHT",
    "HAS_PAINT_COAT",
    "WET_SURFACE",
];

/// Whether `name` is the soft switch of bit `bit` ([`SOFT_SWITCHES`]), for
/// a check made as the game compiles.
pub const fn is_soft_switch(bit: usize, name: &str) -> bool {
    if bit >= SOFT_SWITCHES.len() {
        return false;
    }
    let (a, b) = (SOFT_SWITCHES[bit].as_bytes(), name.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

/// The switches with which the depth prepass's fragment shader
/// (`odyssey_prepass.wesl`) reads the material. The game leaves the material
/// out of a prepass pipeline that has none of them
/// (`game_render::prepass_material`). Traced sand reads the ground's bindings
/// of the material as well, and keeps it through its own key
/// (`OdysseyMaterial::specialize`).
pub const PREPASS_MATERIAL_READS: [&str; 5] = [
    "MOTION_PROXY",
    "CUT_ZERO_ALPHA",
    "TWO_SIDED",
    "COMPUTE_SHADOW_RAYS",
    "DOORWAY",
];

/// How many spare values `lookdev.toml` may name. They are the first
/// values of the look-dev values (`odyssey_bindings::lookdev_values`,
/// binding 47).
pub const SPARE_VALUES: usize = 32;

/// Where the spare switches are in the look-dev values, one value each:
/// 1.0 when on and 0.0 when off. A bit pattern packed into one `f32` would
/// be a subnormal number, which a graphics card may read as 0.
pub const SWITCHES_AT: usize = SPARE_VALUES;

/// How many spare switches `lookdev.toml` may name.
pub const SPARE_SWITCHES: usize = 16;

/// How many spare textures `lookdev.toml` may name, at bindings 48 to 51.
pub const SPARE_TEXTURES: usize = 4;

/// Where the numbers of the armed functions start in the look-dev values.
pub const NUMBERS_AT: usize = 64;

/// How many numbers of armed functions the look-dev values hold.
pub const TABLE_LEN: usize = 16 * 1024;

/// How many values the look-dev values hold in all.
pub const VALUES_LEN: usize = NUMBERS_AT + TABLE_LEN;

/// The feature switch that every variant of the main pass has on in a
/// look-dev build, and that declares the look-dev bindings.
pub const LOOKDEV: &str = "LOOKDEV";

/// The feature switch of a variant whose soft switches stay decided when it
/// is linked, as in players' builds, while the others are wide.
pub const ONE_COMBINATION: &str = "ONE_COMBINATION";

/// The functions of the main shader that stay functions of their own in the
/// Metal text of a variant that traces no rays (docs/MAIN-SHADER.md, "On a
/// Mac"). Copied into their callers, they make Apple's shader compiler crash.
/// The hub's build script refuses a name that no module declares.
pub const KEPT_APART: [&str; 4] = [
    "near_casters",
    "combat_lights_fused",
    "room_shadow",
    "ground_surface_at",
];

/// Those of [`KEPT_APART`] that only some variants hold, so the log reports no
/// error where the first ones lack them. An area without a ground has no
/// `ground_surface_at`. A variant with `COMPUTE_SHADOW_RAYS` reads shadows that
/// are traced before the main pass, and one without `SHADOWED_SURFACE` takes
/// none, so neither has `near_casters` or `room_shadow`.
pub const KEPT_APART_IN_SOME: [&str; 3] = ["near_casters", "room_shadow", "ground_surface_at"];

/// Text that every variant of the main shader for a surface holds in Metal's
/// language, and no other shader: a call of the root's `finish_surface`.
pub const METAL_MARK: &str = " finish_surface(";

/// The names of the spare slots of the look-dev build (docs/MAIN-SHADER.md,
/// "Spare slots"): the module `kjk::lookdev` of the spare values and
/// textures, a spare switch (`LOOKDEV_` and a name), and the look-dev
/// bindings. The first `NAMED_ANYWHERE` may be in no shipped shader. The
/// bindings may be in [`HOME_FILE`] alone, which declares them.
const SPARE_SLOT_NAMES: [&str; 4] = [
    "kjk::lookdev",
    "LOOKDEV_",
    "lookdev_values",
    "lookdev_texture_",
];

/// How many of `SPARE_SLOT_NAMES` [`HOME_FILE`] may not hold either.
const NAMED_ANYWHERE: usize = 2;

/// The spare slots of the look-dev build that the shader file `file` names.
/// Comments count too. A shipped shader may name none of them.
pub fn spare_slots_in(file: &str, source: &str) -> Vec<&'static str> {
    SPARE_SLOT_NAMES
        .iter()
        .enumerate()
        .filter(|(index, _)| *index < NAMED_ANYWHERE || file != HOME_FILE)
        .map(|(_, name)| *name)
        .filter(|name| source.contains(name))
        .collect()
}

/// For a build script of a crate with shaders: refuses, in a players'
/// build, every `.wesl` file in the folder `folder` that names a spare slot
/// of the look-dev build ([`spare_slots_in`]), with the list of them. It
/// asks cargo to run the script again when the folder or one of its shaders
/// changes. The game's and the rendering hub's build scripts call it.
///
/// # Panics
///
/// When a shader names a spare slot, or when the folder or a shader in it
/// cannot be read.
pub fn refuse_spare_slots_in_folder(folder: &str) {
    // The folder too, so that a new shader file runs the check again.
    println!("cargo:rerun-if-changed={folder}");
    let mut found = Vec::new();
    let mut files: Vec<_> = std::fs::read_dir(folder)
        .unwrap_or_else(|error| panic!("the folder {folder} cannot be read: {error}"))
        .map(|entry| entry.expect("an entry of the shader folder").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "wesl"))
        .collect();
    files.sort();
    for path in files {
        println!("cargo:rerun-if-changed={}", path.display());
        let file = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or(String::new());
        let text = std::fs::read_to_string(&path).expect("a shader of the folder");
        let names = spare_slots_in(&file, &text);
        if !names.is_empty() {
            found.push(format!("{file} names {}", names.join(", ")));
        }
    }
    assert!(
        found.is_empty(),
        "a shipped shader names a spare slot of the look-dev build. Move what it keeps \
         into a real Rust field and binding before it ships (docs/MAIN-SHADER.md, \
         \"Spare slots\"): {}",
        found.join("; ")
    );
}

/// Whether `source`, the text of a shader that is not [`HOME_FILE`], names
/// a spare slot of the look-dev build, as [`spare_slots_in`] finds them. A
/// `const fn`, so that a shader's text built into the program can be
/// checked while its crate compiles.
pub const fn names_spare_slot(source: &str) -> bool {
    let text = source.as_bytes();
    let mut n = 0;
    while n < SPARE_SLOT_NAMES.len() {
        let name = SPARE_SLOT_NAMES[n].as_bytes();
        let mut at = 0;
        while at + name.len() <= text.len() {
            let mut k = 0;
            while k < name.len() && text[at + k] == name[k] {
                k += 1;
            }
            if k == name.len() {
                return true;
            }
            at += 1;
        }
        n += 1;
    }
    false
}

/// The settings of the text rewrite that a look-dev build makes in each
/// module of a link of the main shader (`shader_lookdev`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Lookdev {
    /// The module path of the shader whose links are rewritten, such as
    /// `kjk::odyssey`.
    pub root: String,
    /// The module that holds what the run-time tests read, such as
    /// `kjk::odyssey_bindings`. Inside it, a test reads its names without
    /// the module's path.
    pub home: String,
    /// The soft switches.
    pub soft: Vec<SoftSwitch>,
    /// Where the armed functions read their numbers, or `None` to keep
    /// every number in the text.
    pub numbers: Option<NumberTable>,
}

/// Where the shader reads the numbers of the armed functions.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct NumberTable {
    /// The WGSL array the numbers are read from, such as
    /// `kjk::odyssey_bindings::lookdev_values`.
    pub array: String,
    /// The index in that array of the table's first number.
    pub first: usize,
    /// How many numbers the table holds.
    pub len: usize,
    /// The feature switch a variant has on when it declares the array.
    /// Variants without it keep their numbers in the text.
    pub when: String,
}

/// A soft switch and its run-time test.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SoftSwitch {
    /// The switch's name, as `@if` names it.
    pub name: String,
    /// A WGSL expression of type `bool` that is true when the switch is on,
    /// such as `(kjk::odyssey_bindings::params.switches & 4u) != 0u`.
    pub test: String,
    /// A feature switch the variant must have on to read `test`. In a
    /// variant without it, the switch is off: its test is `false`.
    pub when: Option<String>,
}

/// The settings of the main shader's look-dev rewrite: the soft switches
/// when `wide` (`KJK_WIDE_SHADERS` is not `off`), then the spare switches
/// that `lookdev.toml` names, in its order, and the table of the armed
/// functions' numbers. A soft switch reads its bit of the material's
/// uniform. A spare switch reads its value in the look-dev values, which
/// only a variant with [`LOOKDEV`] declares.
pub fn lookdev<'a>(wide: bool, spare_switches: impl IntoIterator<Item = &'a str>) -> Lookdev {
    let soft = SOFT_SWITCHES
        .iter()
        .enumerate()
        .filter(|_| wide)
        .map(|(bit, name)| SoftSwitch {
            name: (*name).into(),
            test: format!("({HOME}::params.switches & {}u) != 0u", 1u32 << bit),
            when: None,
        });
    let spare = spare_switches
        .into_iter()
        .take(SPARE_SWITCHES)
        .enumerate()
        .map(|(index, name)| SoftSwitch {
            name: name.into(),
            test: format!("{HOME}::lookdev_values[{}] != 0.0", SWITCHES_AT + index),
            when: Some(LOOKDEV.into()),
        });
    Lookdev {
        root: ROOT.into(),
        home: HOME.into(),
        soft: soft.chain(spare).collect(),
        numbers: Some(NumberTable {
            array: format!("{HOME}::lookdev_values"),
            first: NUMBERS_AT,
            len: TABLE_LEN,
            when: LOOKDEV.into(),
        }),
    }
}
