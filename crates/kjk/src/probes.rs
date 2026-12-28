//! The view layers' checks the approved tests run, without a window
//! (`docs/TESTS.md`): `weather_in_scenes`,
//! `particle_limits` and `script_room_clips`; the playthrough's chase
//! (`harness_chase`); watching a pazaak match (`pazaak_watch_view`); and a
//! held node under a straightened spine (`held_node_straightened`); and a
//! companion drawn from what the party table keeps of it
//! (`kept_companion_drawn`); and a creature the scene cannot draw named
//! with the reason (`undrawn_creature_named`); and the rooms a fight's light reaches
//! (`fight_light_rooms`); and what the capsule shadows send the shader
//! (`capsule_shadows`); and the lights of stacked script effects
//! (`stacked_effect_lights`); and a character's look by its alignment
//! (`alignment_looks`); and the light probes' bake and lookups
//! (`light_probes`), which no approved test runs yet. The last are the
//! sets that `kjk lighting pack` takes into the lighting download
//! (`lighting_pack_sets`). The starting character of a Classic run is
//! checked by `classic_start`. The game and the combat mode that a run
//! needs for that start are checked by `classic_start_mode`.
//! Built with the `probes` feature, as the checks are.

pub use crate::alignment_look::probes::probes as alignment_looks;
pub use crate::cast::straighten_probes as straightened;
pub use crate::creation_probes::classic_start_mode_probes as classic_start_mode;
pub use crate::creation_probes::classic_start_probes as classic_start;
pub use crate::dangly::probes as dangly;
pub use crate::detail_bake::probes as detail_bake;
pub use crate::fight_rooms::probes::probes as fight_rooms;
pub use crate::kotor1_level_50_probes::probes as kotor1_level_50;
pub use crate::kotor2_feats_probes::probes as kotor2_feats;
pub use crate::kotor2_powers_probes::probes as kotor2_powers;
pub use crate::light_probes::probes::probes as light_probes;
pub use crate::lighting_pack::probes::probes as lighting_pack;
pub use crate::own_fx::probes as script_room_clips;
pub use crate::pazaak_view::probes as pazaak_watch;
pub use crate::playthrough::probes as chase;
pub use crate::power_registry_probes::probes as power_registry;
pub use crate::real_mods_probes::probes as real_mods;
pub use crate::rows_by_label_probes::probes as rows_by_label;
pub use crate::saber_styles_probes::probes as saber_styles;
pub use crate::scene::camera_room_probes::cut_probes as camera_cut_rooms;
pub use crate::scene::camera_room_probes::probes as camera_rooms;
pub use crate::script_feat_probes::probes as script_feats;
pub use crate::script_fx::probes::probes as stacked_effect_lights;
pub use crate::shadows::probes::probes as capsule_shadows;
pub use crate::sith_bleed_probes::probes as sith_bleed;
pub use crate::viewer::kept_probes::probes as kept_companion;
pub use crate::viewer::undrawn_probes::probes as undrawn_creature;
pub use crate::weather::probes as weather;

/// How many particles an emitter keeps, and how a door's keyed meshes are
/// drawn (`model_fx::limit_probes`, `fx_looks::probes`).
pub fn particle_limits() -> sim::probe::Checks {
    let mut checks = crate::model_fx::limit_probes();
    checks.extend(crate::fx_looks::probes::probes());
    checks
}

/// How the films of flights in space are judged (`kjk space-pictures`).
pub fn space_pictures() -> sim::probe::Checks {
    crate::space_pictures::probes()
}

/// A ship leaves the space stage and lands on it again (`net_host_space_probes`).
pub fn space_stage() -> sim::probe::Checks {
    crate::net_host_space_probes::probes()
}
