//! Checks on layouts, fonts and screens built here (no game data):
//! `kjk gui probes` prints them; the approved test `gui_layouts` needs
//! every one to pass.

mod bark;
mod block_reticle;
mod chargen;
mod clicks;
mod components;
mod console;
mod debug_character;
mod dialog;
mod draw;
mod dup_binds;
mod floaty;
mod formats;
mod galaxy;
mod gun_binds;
mod hitmarker;
mod hud;
mod interaction_reticle;
mod layout_files;
mod lobby;
mod map_page;
mod menus;
mod minimap;
mod own_fields;
mod pad_hunt;
mod pad_hunt5;
mod pad_hunt6;
mod pad_hunt7;
mod pad_hunt8;
mod pad_pending;
mod pad_presets;
mod pad_sections;
mod pad_settings;
mod paint;
mod party;
mod pazaak;
mod portraits;
mod reticle;
mod sizing;
mod stack;
mod status_summary;
mod text;
mod transition;
mod tree;
mod virtual_screen;
mod vm_screens;
mod wheel;

/// A probe's result.
#[derive(Debug, Clone)]
pub struct Check {
    pub name: &'static str,
    pub ok: bool,
    pub detail: String,
}

fn check(name: &'static str, result: Result<String, String>) -> Check {
    Check {
        name,
        ok: result.is_ok(),
        detail: result.unwrap_or_else(|why| why),
    }
}

fn expect(what: &str, ok: bool) -> Result<(), String> {
    if ok { Ok(()) } else { Err(what.to_string()) }
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

pub fn all() -> Vec<Check> {
    let mut checks = formats::layouts();
    checks.extend(formats::fonts());
    checks.extend(formats::exe_cursor());
    checks.extend(layout_files::all());
    checks.extend(own_fields::all());
    checks.extend(draw::rasters());
    checks.extend(paint::all());
    checks.extend(paint::toggle_pictures());
    checks.extend(paint::scroll_bar_look());
    checks.extend(paint::question_bar());
    checks.extend(paint::list_frame_leaves_bar());
    checks.extend(paint::target_column_frames());
    checks.extend(paint::whole_lines());
    checks.extend(paint::row_over_frame());
    checks.extend(paint::shorter_words_inside_frame());
    checks.extend(tree::all());
    checks.extend(stack::all());
    checks.extend(stack::mod_layouts());
    checks.extend(stack::menu_widths());
    checks.extend(stack::physical_borders());
    checks.extend(stack::picture_pieces());
    checks.extend(stack::popups());
    checks.extend(stack::popup_message_bar());
    checks.extend(sizing::all());
    checks.extend(text::all());
    checks.extend(menus::all());
    checks.extend(menus::join());
    checks.extend(menus::new_or_load());
    checks.extend(menus::campaign());
    checks.extend(menus::saves());
    checks.extend(menus::save_cheats());
    checks.extend(menus::save_groups());
    checks.extend(menus::save_groups_pad());
    checks.extend(menus::save_party());
    checks.extend(menus::save_mouse_hints());
    checks.extend(menus::hint_colour());
    checks.extend(menus::save_shots());
    checks.extend(menus::item_rows_shorter());
    checks.extend(chargen::all());
    checks.extend(clicks::all());
    checks.extend(virtual_screen::all());
    checks.extend(vm_screens::all());
    checks.extend(hud::all());
    checks.extend(reticle::all());
    checks.extend(interaction_reticle::all());
    checks.extend(interaction_reticle::arrow());
    checks.extend(interaction_reticle::arrow_clear());
    checks.extend(block_reticle::all());
    checks.extend(hitmarker::all());
    checks.extend(minimap::all());
    checks.extend(map_page::all());
    checks.extend(bark::all());
    checks.extend(transition::all());
    checks.extend(floaty::all());
    checks.extend(status_summary::all());
    checks.extend(dialog::all());
    checks.extend(console::all());
    checks.extend(debug_character::all());
    checks.extend(galaxy::all());
    checks.extend(party::all());
    checks.extend(party::first_focus());
    checks.extend(portraits::all());
    checks.extend(lobby::all());
    checks.extend(pazaak::all());
    checks.extend(menus::in_game());
    checks.extend(menus::pad_on_pages());
    checks.extend(menus::review());
    checks.extend(menus::options());
    checks.extend(menus::key_rebinding());
    checks.extend(menus::key_holds());
    checks.extend(menus::key_modifier_moved());
    checks.extend(menus::key_modifier_unbound());
    checks.extend(menus::key_discard());
    checks.extend(menus::key_rows_stay());
    checks.extend(menus::key_shared_pad());
    checks.extend(menus::key_confirm_twice());
    checks.extend(pad_presets::menu());
    checks.extend(pad_presets::screen());
    checks.extend(pad_presets::callouts());
    checks.extend(pad_presets::bar_setup_words());
    checks.extend(pad_presets::diagram_plan());
    checks.extend(pad_presets::set_callouts());
    checks.extend(pad_presets::custom());
    checks.extend(pad_presets::edit());
    checks.extend(pad_presets::controller_type());
    checks.extend(pad_settings::settings_tab());
    checks.extend(pad_presets::unsaved());
    checks.extend(pad_presets::twins());
    checks.extend(pad_presets::saved_then_back());
    checks.extend(pad_presets::panel());
    checks.extend(pad_presets::entry());
    checks.extend(pad_presets::focus());
    checks.extend(pad_presets::mods());
    checks.extend(pad_presets::modified());
    checks.extend(pad_presets::picker());
    checks.extend(pad_presets::tabs_remembered());
    checks.extend(pad_presets::show_links());
    checks.extend(pad_presets::save_box_round());
    checks.extend(pad_presets::descriptions());
    checks.extend(pad_presets::wheel_through());
    checks.extend(pad_presets::lock_and_interactions_through());
    checks.extend(pad_presets::mod_takes_through());
    checks.extend(pad_presets::through_note_lit());
    checks.extend(pad_presets::moments_give_way());
    checks.extend(pad_presets::wheel_steps());
    checks.extend(pad_presets::spectating_faint());
    checks.extend(pad_presets::wheel_hint());
    checks.extend(pad_presets::modifier_words());
    checks.extend(pad_presets::questions_start_on_no());
    checks.extend(pad_presets::rename());
    checks.extend(pad_presets::rename_keyboard());
    checks.extend(pad_presets::delete_asks());
    checks.extend(pad_presets::picker_unbound_clash());
    checks.extend(pad_pending::pending_edits());
    checks.extend(pad_pending::pending_asks());
    checks.extend(pad_pending::unapplied());
    checks.extend(pad_pending::colours());
    checks.extend(pad_pending::wheel_steps_match_default());
    checks.extend(pad_pending::row_colours());
    checks.extend(pad_pending::callout_sides());
    checks.extend(pad_pending::preset_active());
    checks.extend(pad_pending::picker_rows());
    checks.extend(pad_pending::bindings_save());
    checks.extend(pad_pending::y_hold());
    checks.extend(pad_sections::sections());
    checks.extend(pad_sections::pager());
    checks.extend(pad_sections::picker_keeps_preset());
    checks.extend(pad_hunt::hold_covered());
    checks.extend(pad_hunt::mouse_sensitivity_read());
    checks.extend(pad_hunt::dropdown_click_outside());
    checks.extend(pad_hunt::picker_rule());
    checks.extend(pad_hunt::dropdown_hints());
    checks.extend(pad_hunt::hold_hinted());
    checks.extend(pad_hunt::hover_hidden());
    checks.extend(pad_hunt::picker_y_from_page());
    checks.extend(pad_hunt::hold_end_told());
    checks.extend(pad_hunt::connected());
    checks.extend(pad_hunt::save_flow());
    checks.extend(pad_hunt::alt_preset());
    checks.extend(pad_hunt::pager_pressed());
    checks.extend(pad_hunt5::look_speed_read());
    checks.extend(pad_hunt5::save_note_button());
    checks.extend(pad_hunt5::picker_rules_alike());
    checks.extend(pad_hunt5::matches_room());
    checks.extend(pad_hunt5::bindings_foot());
    checks.extend(pad_hunt5::dropdown_long_y());
    checks.extend(pad_hunt5::dropdown_cut());
    checks.extend(pad_hunt5::callouts_apart());
    checks.extend(pad_hunt5::dropdown_wheel());
    checks.extend(pad_hunt5::checks_read());
    checks.extend(pad_hunt5::default_greyed());
    checks.extend(pad_hunt5::settings_back());
    checks.extend(pad_hunt5::dropdown_fill());
    checks.extend(pad_hunt5::rows_alike());
    checks.extend(pad_hunt5::rows_even());
    checks.extend(pad_hunt5::question_wide());
    checks.extend(pad_hunt5::foot_both_ways());
    checks.extend(pad_hunt5::foot_fits());
    checks.extend(pad_hunt5::save_new_words());
    checks.extend(pad_hunt5::kbm_buttons());
    checks.extend(pad_hunt5::kbm_leave());
    checks.extend(pad_hunt5::kbm_save_discard());
    checks.extend(pad_hunt5::kbm_row_even());
    checks.extend(pad_hunt6::section_cut_space());
    checks.extend(pad_hunt6::aside_pictures_sized());
    checks.extend(pad_hunt6::aside_bracket_closes());
    checks.extend(pad_hunt6::row_stop_closes());
    checks.extend(pad_hunt6::inherited_hint_shorter());
    checks.extend(pad_hunt6::security_note_honest());
    checks.extend(pad_hunt6::panel_long_hold());
    checks.extend(pad_hunt6::long_hold_entry());
    checks.extend(pad_hunt6::under_block_more());
    checks.extend(pad_hunt6::swap_never_unbinds());
    checks.extend(pad_hunt6::bar_setup_heads());
    checks.extend(pad_hunt6::picker_second_set());
    checks.extend(pad_hunt6::set_moved_labels());
    checks.extend(pad_hunt7::set_lines_whole());
    checks.extend(pad_hunt7::picker_set_off_faces());
    checks.extend(pad_hunt7::picker_cap_one());
    checks.extend(pad_hunt7::hud_tags_lit());
    checks.extend(pad_hunt7::extras_placed());
    checks.extend(pad_hunt7::aside_room_even());
    checks.extend(pad_hunt7::set_slots_wait_in_words());
    checks.extend(pad_hunt7::setup_no_slots());
    checks.extend(pad_hunt7::set_none_words());
    checks.extend(pad_hunt7::switch_side_clicks());
    checks.extend(pad_hunt7::ask_result_lines());
    checks.extend(pad_hunt7::shipped_description_noted());
    checks.extend(pad_hunt7::bound_apart_lit());
    checks.extend(pad_hunt8::second_set_no_face());
    checks.extend(pad_hunt8::quick_load_long_words());
    checks.extend(pad_hunt8::hud_lit_moved_modifier());
    checks.extend(pad_hunt8::boxes_chord_pictures());
    checks.extend(pad_hunt8::gun_view_asks());
    checks.extend(pad_hunt8::ask_no_swap_gap());
    checks.extend(pad_hunt8::quit_menu_cancels());
    checks.extend(pad_hunt8::modified_description_returns());
    checks.extend(gun_binds::switch());
    checks.extend(gun_binds::bindings_views());
    checks.extend(gun_binds::callout_lines());
    checks.extend(gun_binds::callout_gun_prefixes());
    checks.extend(gun_binds::gun_callouts_whole());
    checks.extend(gun_binds::picker_same());
    checks.extend(gun_binds::wash());
    checks.extend(dup_binds::settings());
    checks.extend(dup_binds::rows_and_question());
    checks.extend(dup_binds::commas_rows());
    checks.extend(dup_binds::commas_add());
    checks.extend(dup_binds::underline_focus_only());
    checks.extend(dup_binds::gun_note_click());
    checks.extend(dup_binds::picker_adds());
    checks.extend(dup_binds::ask_hold());
    checks.extend(menus::key_chords());
    checks.extend(menus::key_unbind());
    checks.extend(menus::key_shared_button());
    checks.extend(menus::unbound_clash());
    checks.extend(menus::key_names());
    checks.extend(menus::pad_menus());
    checks.extend(menus::pad_saves());
    checks.extend(menus::mouse_keyboard());
    checks.extend(menus::bar_bumper_click());
    for (name, probe) in crate::icons::MADE.iter().filter_map(|family| family.probe) {
        checks.push(check(name, probe()));
    }
    checks.extend(components::slider());
    checks.extend(menus::display_options());
    checks.extend(menus::graphics_flow());
    checks.extend(menus::graphics_keeps_tab());
    checks.extend(menus::graphics_sliders_on_line());
    checks.extend(menus::graphics_stray_input());
    checks.extend(menus::graphics_in_conversation());
    checks.extend(menus::graphics_words_shown());
    checks.extend(menus::graphics_datapad_grid());
    checks.extend(menus::graphics_arrow_reach());
    checks.extend(menus::graphics_staged_display());
    checks.push(check(
        "datapad_cache",
        crate::components::datapad::cache_probe(),
    ));
    checks.extend(menus::datapad_one_body());
    checks.extend(menus::interface_options());
    checks.extend(menus::camera_options());
    checks.extend(menus::reticle_options());
    checks.extend(menus::saber_options());
    checks.extend(menus::option_list_rows());
    checks.extend(menus::feedback_options());
    checks.extend(hud::feedback_options());
    checks.extend(menus::pages());
    checks.extend(menus::skill_bonuses());
    checks.extend(menus::equip_dresses_members());
    checks.extend(menus::equip_swaps_sets());
    checks.extend(menus::equip_droid_slots());
    checks.extend(menus::equip_headgear_eye());
    checks.extend(menus::character_stance());
    checks.extend(menus::character_ai_style());
    checks.extend(menus::character_turn());
    checks.extend(menus::character_stance_tip());
    checks.extend(menus::abilities_bar_top());
    checks.extend(menus::abilities_filter_keeps_focus());
    checks.extend(menus::pad_skips_tab_bar());
    checks.extend(menus::character_member_switch());
    checks.extend(menus::equip_lists_as_kotor());
    checks.extend(menus::equip_tells_off_hand());
    checks.extend(menus::equip_locks_slots());
    checks.extend(menus::equip_lists_open_at_top());
    checks.extend(menus::equip_back_key_returns_to_slots());
    checks.extend(hud::feat_slot());
    checks.extend(hud::small_set_rims());
    checks.extend(hud::small_art_fits());
    checks.extend(hud::solo_button());
    checks.extend(hud::target_cycle());
    checks.extend(hud::unknown_tags());
    checks.extend(hud::one_top_banner());
    checks.extend(hud::duel());
    checks.extend(hud::wide_windows());
    checks.extend(hud::floating_block());
    checks.extend(hud::effect_icons_stack());
    checks.extend(hud::action_bar());
    checks.extend(hud::action_label_spot());
    checks.extend(wheel::all());
    checks.extend(menus::inventory_uses_items());
    checks.extend(menus::bar_setup());
    checks
}
