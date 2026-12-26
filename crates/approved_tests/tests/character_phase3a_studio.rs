//! Phase 3A Studio probes (`--features rig`):
//! - Debug bone classification (body, head, rigid droid, disconnected subtrees)
//! - MPFB2 recipes, bipolar target expansion, CLI command routing, and `.mpfbm` real-time morph bank evaluation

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
