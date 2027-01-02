//! The approved tests that need no feature of this crate, built as one
//! test binary. A file in this folder is built only when it is declared
//! here, which `cargo xtask publish-check` checks.

#[path = "../classic_mock/mod.rs"]
mod classic_mock;
mod fsr_context;
#[path = "../vanilla_gff/mod.rs"]
mod vanilla_gff;

mod batch2_classic_combat_and_recovery;
mod batch4_gameplay_and_arrivals;
mod companion_maps;
mod death_clip_throws;
mod dialogue_voices;
mod experiments_list;
mod lip_shapes;
mod loose_cloth;
mod main_shader_soft_switches;
mod mod_manager_check;
mod mod_manager_export;
mod mod_manager_m1;
mod mod_manager_m2;
mod mod_manager_m4;
mod mod_manager_m4_coop;
#[cfg(feature = "rig")]
mod mod_manager_m5_content;
#[cfg(feature = "rig")]
mod mod_manager_m5_find;
mod mod_manager_m5_folders;
#[cfg(feature = "rig")]
mod mod_manager_m5_guide;
#[cfg(feature = "rig")]
mod mod_manager_m5_limits;
mod mod_manager_m5_models;
#[cfg(feature = "rig")]
mod mod_manager_m5_preview;
#[cfg(feature = "rig")]
mod mod_manager_m5_safety;
#[cfg(feature = "rig")]
mod mod_manager_m5_templates;
#[cfg(feature = "rig")]
mod mod_manager_m5_tools;
#[cfg(feature = "rig")]
mod mod_manager_m5_try;
#[cfg(feature = "rig")]
mod mod_manager_m6_agent;
mod mod_manager_m6_commands;
#[cfg(feature = "rig")]
mod mod_manager_m6_files;
mod mod_manager_m6_issues;
mod mod_manager_m6_look;
mod mod_manager_m6_patch;
mod mod_manager_m6_pipe;
#[cfg(feature = "rig")]
mod mod_manager_m6_play;
#[cfg(feature = "rig")]
mod mod_manager_m6_problems;
#[cfg(feature = "rig")]
mod mod_manager_m6_promises;
#[cfg(feature = "rig")]
mod mod_manager_m6_rules;
#[cfg(feature = "rig")]
mod mod_manager_m6_small;
#[cfg(feature = "rig")]
mod mod_manager_m6_studio;
mod mod_ui_surfaces_radial_wheel;
mod old_capabilities;
mod optional_ja;
mod perf_job_areas;
mod phase0_rulebook_staging;
mod phase1_compiler_and_erf;
mod phase1_format_writers;
mod phase1_profile_tslpatch;
mod phase1_record_db;
mod phase1_save_remap;
mod phase1_sdk_cli;
mod phase1_virtual_patcher;
mod phase2a1_areas;
mod phase2a1_sim_core;
mod phase2a1_stages;
mod phase2a2_combat_hooks;
mod phase2a2_enemy_tactics;
mod phase2a2_mod_loader;
mod phase2a2_power_shapes;
mod phase2a2_saber_styles;
mod phase2a3_mod_abi_layout;
mod phase2a3_mod_profiles;
mod phase2b_bandwidth;
mod phase2b_cell_ids;
mod phase2b_components;
mod phase2b_equivalence;
mod phase2b_mod_inputs;
mod phase3_handshake;
mod phase3_net_notices;
mod phase3_ui_data_bus;
mod phase3_ui_tokens_vfs;
mod phase4_component_sync;
mod phase4_interop_events;
mod phase4_kjkmod_security;
mod phase4_net_mod_sync;
mod phase4_save_lifecycle;
mod phase4_sdk_and_tokens;
mod phase5_1_stage_replace_pause;
mod phase5_2_sim_abi_v7;
mod phase5_3_view_abi_v3_ui;
mod phase5_4_odyssey_anim_nav;
mod phase5_5_classic_rtwp_slice;
mod phase5_6_k1_tsl_parity;
mod phase5_7_coop_ai_runtime;
mod phase5_8_parity_animation;
mod phase5_8_parity_combat;
mod phase5_8_parity_pauses;
mod phase5_8_parity_render;
mod phase5_8_parity_targeting;
mod phase5_9a_realtime_regressions;
mod phase5_9b_mode_capabilities;
mod phase5_9c_client_mode_reset;
mod phase5_9c_mode_save_load;
mod phase5_9c_mode_switch;
mod phase5_9c_route_blocks;
mod phase5_9d_coop_classic;
mod phase5_9e_kotor_hud_model;
mod phase5_9f_mod_state_lifetime;
mod phase5_9g_force_rules;
mod phase5_9h_combat_rules;
mod phase5_9i_selection_ranges;
mod planar_dismemberment;
mod planar_dismemberment_pieces;
mod prepass_material_reads;
mod replay_corpus;
mod sample_projects;
mod sample_trials;
mod shader_lookdev_rewrite;
#[cfg(feature = "rig")]
mod shading_files;
mod sim_inputs_boundary;
mod sim_inputs_golden;
mod store_cache_recovery;
mod studio_bake_serve;
mod studio_editor;
mod studio_formats_and_ja;
mod studio_level_data;
mod studio_lobby_sync;
mod studio_nav_links;
mod studio_new_maps;
mod studio_release;
mod studio_sdk_core;
mod unlit_room_lightmaps;
mod vanilla_save_import;
mod vanilla_save_reader;
mod vehicle_checks_list;
mod vehicle_hud_layout;
