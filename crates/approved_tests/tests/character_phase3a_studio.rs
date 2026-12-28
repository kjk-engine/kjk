//! Phase 3A Studio probes (`--features rig`):
//! - Debug bone classification (body, head, rigid droid, disconnected subtrees)
//! - MPFB2 recipes, bipolar target expansion, CLI command routing, and `.mpfbm` real-time morph bank evaluation
//! - The names, the search and the reels of the animations, the sets of lights, and the lines of `repro`

#[test]
fn bones_body_filters_origin_vfx_and_skin_carriers() {
    kjk_studio::character_probes::bones_body_filters_origin_vfx_and_skin_carriers();
}

#[test]
fn bones_head_skips_high_offset_skin_meshes_and_static_stubs() {
    kjk_studio::character_probes::bones_head_skips_high_offset_skin_meshes_and_static_stubs();
}

#[test]
fn bones_rigid_droid_uses_animated_and_mesh_hierarchy_without_origin_rays() {
    kjk_studio::character_probes::bones_rigid_droid_uses_animated_and_mesh_hierarchy_without_origin_rays();
}

#[test]
fn bones_disconnected_subtrees_skip_root_container() {
    kjk_studio::character_probes::bones_disconnected_subtrees_skip_root_container();
}

#[test]
fn default_recipes_enable_charcoal_athletic_underwear() {
    kjk_studio::mpfb_probes::default_recipes_enable_charcoal_athletic_underwear();
}

#[test]
fn race_normalizes_and_handles_all_zero() {
    kjk_studio::mpfb_probes::race_normalizes_and_handles_all_zero();
}

#[test]
fn worker_spec_expands_bipolar_targets_and_merges_custom() {
    kjk_studio::mpfb_probes::worker_spec_expands_bipolar_targets_and_merges_custom();
}

#[test]
fn mpfb_command_updates_macro_target_and_underwear() {
    kjk_studio::mpfb_probes::mpfb_command_updates_macro_target_and_underwear();
}

#[test]
fn morph_bank_roundtrip_and_sparse_evaluation() {
    kjk_studio::mpfb_probes::morph_bank_roundtrip_and_sparse_evaluation();
}

#[test]
fn morph_bank_piecewise_macro_weights_zero_at_baked_neutral() {
    kjk_studio::mpfb_probes::morph_bank_piecewise_macro_weights_zero_at_baked_neutral();
}

#[test]
fn morph_bank_bipolar_and_race_weights_prevent_double_apply() {
    kjk_studio::mpfb_probes::morph_bank_bipolar_and_race_weights_prevent_double_apply();
}

#[test]
fn morph_bank_rejects_bad_magic_or_truncated_bytes() {
    kjk_studio::mpfb_probes::morph_bank_rejects_bad_magic_or_truncated_bytes();
}

#[test]
fn height_scale_and_age_floor_behave_accurately() {
    kjk_studio::mpfb_probes::height_scale_and_age_floor_behave_accurately();
}

#[test]
fn decodes_core_kotor_combat_and_locomotion_names() {
    kjk_studio::anim_catalog_probes::decodes_core_kotor_combat_and_locomotion_names();
}

#[test]
fn natural_language_multi_token_search_and_ranking() {
    kjk_studio::anim_catalog_probes::natural_language_multi_token_search_and_ranking();
}

#[test]
fn action_reel_resolves_with_and_without_ja() {
    kjk_studio::anim_catalog_probes::action_reel_resolves_with_and_without_ja();
}

#[test]
fn each_light_set_is_found_by_its_name() {
    kjk_studio::light_sets_probes::each_light_set_is_found_by_its_name();
}

#[test]
fn a_file_adds_light_sets() {
    kjk_studio::light_sets_probes::a_file_adds_light_sets();
}

#[test]
fn exhaustive_mpfb_buttons_sliders_swatches_chest_fit_and_zero_blender() {
    kjk_studio::mpfb_live_probes::exhaustive_mpfb_buttons_sliders_swatches_chest_fit_and_zero_blender();
}

#[test]
fn the_blender_worker_leaves_mods_of_others_alone() {
    kjk_studio::mpfb_live_probes::the_blender_worker_leaves_mods_of_others_alone();
}

#[test]
fn benchmark_real_mhr_morph_banks_submillisecond() {
    kjk_studio::mpfb_live_probes::benchmark_real_mhr_morph_banks_submillisecond();
}

#[test]
fn morph_normal_mesh_rotates_interior_welds_uv_seams_and_preserves_boundaries() {
    kjk_studio::mpfb_live_probes::morph_normal_mesh_rotates_interior_welds_uv_seams_and_preserves_boundaries();
}

#[test]
fn repro_snapshot_is_compact_and_round_trips_all_fields() {
    kjk_studio::repro_probes::repro_snapshot_is_compact_and_round_trips_all_fields();
}

#[test]
fn default_character_repro_omits_default_macro_and_morph_blocks() {
    kjk_studio::repro_probes::default_character_repro_omits_default_macro_and_morph_blocks();
}
