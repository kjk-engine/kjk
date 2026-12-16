//! The main surface shader in a look-dev build, one built with the
//! `disk-shaders` feature (docs/MAIN-SHADER.md, "In a look-dev build").
//!
//! **Wide variants.** The main shader's soft switches
//! (`material::SOFT_SWITCHES`) only guard statements. In a look-dev build
//! each `@if` on a statement that names one becomes an ordinary `if` that
//! reads the switch from the material's uniform (`OdysseyParams::switches`),
//! through the rewrite in `shader_lookdev`. The materials' keys leave those
//! switches out (`OdysseyKey::widened`), so the scene draws with a few wide
//! variants, and an edit of a function compiles a few of them in place of
//! one per combination of switches. Players' builds keep one variant per
//! combination. `KJK_WIDE_SHADERS=off` draws a look-dev build with them too.
//!
//! **Numbers read from a table** (`numbers.rs`) and **spare slots**
//! (`spare.rs`) are the look-dev build's two other parts.
//!
//! Each app has its own look-dev state (`Lookdev`): the rewrite that its
//! shader cache's hook calls, its table of numbers and its spare slots. The
//! probes build many apps in one process, and none of them shares another's.

mod numbers;
mod spare;

use bevy::asset::{RenderAssetUsages, uuid_handle};
use bevy::prelude::*;
use bevy::render::storage::ShaderBuffer;
use bevy::shader::{Shader, ShaderDefVal};
use bevy::time::common_conditions::on_real_timer;
use shader_lookdev::{Lookdev as Settings, NumberTable, Rewriter, SoftSwitch};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use crate::material::SOFT_SWITCHES;
use spare::Spare;

/// The look-dev values (`odyssey_bindings::lookdev_values`, binding 47): the
/// spare values from 0, the spare switches from `SWITCHES_AT`, then
/// the numbers of the armed functions from `NUMBERS_AT` on. Its size never
/// changes, so a write keeps every bind group.
pub const VALUES: Handle<ShaderBuffer> = uuid_handle!("2c7f0a91-5b3e-4d68-a1c4-7e9d3f0b6a25");

/// How many spare values there may be, at the start of `VALUES`.
const SPARE_VALUES: usize = 32;

/// Where the spare switches are in `VALUES`, one value each: 1.0 when on
/// and 0.0 when off. A bit pattern packed into one `f32` would be a
/// subnormal number, which a graphics card may read as 0.
const SWITCHES_AT: usize = SPARE_VALUES;

/// How many spare switches there may be.
const SPARE_SWITCHES: usize = 16;

/// The spare textures, at bindings 48 to 51. They are sampled with the
/// material's linear, repeating `water_spectrum_sampler` (binding 25): a
/// sampler of their own would be Metal's 16th of the fragment stage in an
/// area with weather and water.
pub const SPARE_TEXTURES: [Handle<Image>; 4] = [
    uuid_handle!("6d1b8e44-0f6a-4c3e-9b27-51c0a7e2d913"),
    uuid_handle!("a3e95f02-7c41-4b8d-8e66-2f1d0b9c4a57"),
    uuid_handle!("0c84d7b3-9e25-4f1a-b6c3-7a5e2d18f069"),
    uuid_handle!("f52a1c6e-3b07-4d94-a8e1-6c9b0d3e7f28"),
];

/// `kjk::lookdev`, the module of the spare values and textures.
const SPARE_MODULE: Handle<Shader> = uuid_handle!("8e3c5a17-2d94-4b6f-a0c8-1f7e9b2d4c63");

/// Where the armed functions' numbers start in `VALUES`.
pub(crate) const NUMBERS_AT: usize = 64;

/// How many numbers `VALUES` holds.
const VALUES_LEN: usize = NUMBERS_AT + shader_lookdev::TABLE_LEN;

/// Whether the main shader draws with wide variants: on unless
/// `KJK_WIDE_SHADERS` is `off` or `0`.
pub(crate) fn wide() -> bool {
    static WIDE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *WIDE.get_or_init(|| {
        !matches!(
            std::env::var("KJK_WIDE_SHADERS").as_deref(),
            Ok("off" | "0")
        )
    })
}

/// The look-dev state of one app.
#[derive(Resource)]
pub(crate) struct Lookdev {
    /// The rewrite of the main shader's text, which the app's shader cache
    /// calls through its hook (`set_hook`), with its table of numbers.
    rewriter: Arc<Rewriter>,
    /// The spare slots in force.
    spare: Spare,
    /// When `lookdev.toml` was written, as it was last read.
    read_at: Option<SystemTime>,
    /// The spare slots of the values (`SPARE_VALUES` values, then the
    /// spare switches' values), and whether they changed since
    /// `upload_values`.
    slots: Vec<f32>,
    slots_changed: bool,
}

/// The render world's share of the app's look-dev state: the rewrite that
/// its shader cache's hook calls.
#[derive(Resource)]
struct RenderRewriter(Arc<Rewriter>);

impl Lookdev {
    /// Called with the old and the new text of a shader file that changed,
    /// before the shader is replaced (`numbers::shader_edited`).
    pub(crate) fn shader_edited(&self, file: &str, old: &str, new: &str) {
        numbers::shader_edited(&self.rewriter, file, old, new);
    }

    /// The switches every variant of the main shader has on: the spare
    /// switches, which it tests at run time.
    fn root_defs(&self) -> Vec<ShaderDefVal> {
        self.spare
            .switches
            .iter()
            .map(|(name, _)| ShaderDefVal::Bool(name.clone().into(), true))
            .collect()
    }

    fn set_spare(&mut self, spare: Spare) {
        self.slots = spare::spare_slots(&spare);
        self.slots_changed = true;
        self.spare = spare;
    }
}

/// The rewrites of the main shader's text for a look-dev build: the soft
/// switches when `wide`, the spare switches, and the numbers of the armed
/// functions.
fn rewrites(wide: bool, spare: &Spare) -> Settings {
    let spare = spare
        .switches
        .iter()
        .enumerate()
        .map(|(bit, (name, _))| SoftSwitch {
            name: name.clone(),
            test: format!(
                "kjk::odyssey_bindings::lookdev_values[{}] != 0.0",
                SWITCHES_AT + bit
            ),
            when: Some("LOOKDEV".into()),
        });
    let soft: Vec<SoftSwitch> = SOFT_SWITCHES
        .iter()
        .enumerate()
        .map(|(bit, (name, _))| SoftSwitch {
            name: (*name).into(),
            test: format!(
                "(kjk::odyssey_bindings::params.switches & {}u) != 0u",
                1u32 << bit
            ),
            when: None,
        })
        .collect();
    Settings {
        root: "kjk::odyssey".into(),
        home: "kjk::odyssey_bindings".into(),
        soft: if wide { soft } else { Vec::new() }
            .into_iter()
            .chain(spare)
            .collect(),
        numbers: Some(NumberTable {
            array: "kjk::odyssey_bindings::lookdev_values".into(),
            first: NUMBERS_AT,
            when: "LOOKDEV".into(),
        }),
    }
}

/// Sets up the main shader's look-dev rewrites, before any of its variants
/// is linked, and the look-dev values with the functions armed before.
pub(crate) fn install(app: &mut App) {
    if wide() {
        info!(
            "look-dev: the main shader draws with wide variants, which test {} switches at run \
             time. KJK_WIDE_SHADERS=off draws one variant per combination, as players' builds do.",
            SOFT_SWITCHES.len()
        );
    } else {
        info!(
            "look-dev: KJK_WIDE_SHADERS=off, so the main shader draws one variant per combination of switches"
        );
    }
    let read_at = spare::spare_written();
    let spare = spare::read_spare_file().unwrap_or_else(Spare::default);
    let rewriter = Arc::new(Rewriter::new());
    rewriter.set(Some(rewrites(wide(), &spare)));
    numbers::rearm(&rewriter);
    if let Some(render_app) = app.get_sub_app_mut(bevy::render::RenderApp) {
        render_app
            .insert_resource(RenderRewriter(rewriter.clone()))
            .add_systems(bevy::render::RenderStartup, set_hook);
    }
    let zeros = vec![0u8; VALUES_LEN * 4];
    let _ = app
        .world_mut()
        .resource_mut::<Assets<ShaderBuffer>>()
        .insert(
            &VALUES,
            ShaderBuffer::new(zeros, RenderAssetUsages::default()),
        );
    {
        let mut images = app.world_mut().resource_mut::<Assets<Image>>();
        for (index, handle) in SPARE_TEXTURES.iter().enumerate() {
            let image = spare
                .textures
                .get(index)
                .and_then(|(name, path)| spare::spare_picture(name, path))
                .unwrap_or_else(spare::blank_picture);
            let _ = images.insert(handle, image);
        }
    }
    let _ = app
        .world_mut()
        .resource_mut::<Assets<Shader>>()
        .insert(&SPARE_MODULE, spare::module_shader(&spare));
    let mut lookdev = Lookdev {
        rewriter,
        spare: Spare::default(),
        read_at,
        slots: Vec::new(),
        slots_changed: false,
    };
    lookdev.set_spare(spare);
    app.insert_resource(lookdev);
    app.add_systems(
        Update,
        (
            spare::reload_spare.run_if(on_real_timer(Duration::from_millis(250))),
            upload_values,
        )
            .chain(),
    );
}

/// Turns on the spare switches in every variant of the main shader, once
/// its asset is loaded (`OdysseyMaterialPlugin`).
pub(crate) fn set_root_defs(app: &mut App) {
    let defs = app.world().resource::<Lookdev>().root_defs();
    if let Some(mut shader) = app
        .world_mut()
        .resource_mut::<Assets<Shader>>()
        .get_mut(&crate::material::SHADER)
    {
        shader.shader_defs = defs;
    }
}

/// Gives this app's shader cache the look-dev rewrites, before the
/// shaders are extracted. The hook is the cache's own, so another app in
/// the same process keeps its shaders as they are.
fn set_hook(
    cache: Res<bevy::render::render_resource::PipelineCache>,
    rewriter: Res<RenderRewriter>,
) {
    cache.set_shader_source_hook(Arc::new(Hook(rewriter.0.clone())));
}

/// The copied shader cache's hook (`bevy_shader::SourceHook`), which hands
/// each module of a link to the app's rewrite.
struct Hook(Arc<Rewriter>);

impl bevy::shader::SourceHook for Hook {
    fn rewrite(
        &self,
        root: &shader_lookdev::ModulePath,
        module: &shader_lookdev::ModulePath,
        source: &str,
        features: &shader_lookdev::Features,
    ) -> Result<Option<Arc<str>>, String> {
        self.0.rewrite(root, module, source, features)
    }

    fn compared(
        &self,
        module: &str,
        source: &str,
        node: &shader_lookdev::GlobalDeclarationNode,
        earlier: usize,
    ) -> Option<String> {
        self.0.compared(source, module, node, earlier)
    }
}

/// The module of the main shader that the file `file` holds, such as
/// `kjk::odyssey_rock_wall`, or `None` for another shader's file.
fn module_of(file: &str) -> Option<String> {
    let main = file == "odyssey.wesl" || crate::shader_checks::odyssey_modules().any(|m| m == file);
    main.then(|| format!("kjk::{}", file.trim_end_matches(".wesl")))
}

/// Writes the look-dev values to the graphics card when they changed: the
/// spare slots, and the table of the armed functions' numbers.
fn upload_values(
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    mut lookdev: ResMut<Lookdev>,
    mut table: Local<Vec<f32>>,
) {
    let numbers = lookdev.rewriter.take_table();
    let slots_changed = std::mem::take(&mut lookdev.slots_changed);
    if numbers.is_none() && !slots_changed {
        return;
    }
    if let Some(numbers) = numbers {
        *table = numbers;
    }
    let Some(mut buffer) = buffers.get_mut(&VALUES) else {
        return;
    };
    let mut values = vec![0.0f32; VALUES_LEN];
    values[..lookdev.slots.len()].copy_from_slice(&lookdev.slots);
    values[NUMBERS_AT..NUMBERS_AT + table.len()].copy_from_slice(&table);
    let bytes = values
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect();
    let _ = crate::shader_data::replace_bytes(&mut buffer, bytes);
}
