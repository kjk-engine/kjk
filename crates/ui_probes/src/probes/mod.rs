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
mod floaty;
mod formats;
mod galaxy;
mod hitmarker;
mod hud;
mod interaction_reticle;
mod item_stamp;
mod layout_files;
mod lobby;
mod map_page;
mod menus;
mod minimap;
mod mod_screen;
mod own_fields;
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
mod vehicle;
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
    checks.extend(menus::bring());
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
    checks.extend(mod_screen::all());
    checks.extend(vehicle::all());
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
    checks.extend(menus::key_chords());
    checks.extend(menus::key_unbind());
    checks.extend(menus::key_shared_button());
    checks.extend(menus::key_names());
    checks.extend(menus::pad_menus());
    checks.extend(menus::pad_saves());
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
    checks.extend(hud::solo_button());
    checks.extend(hud::target_cycle());
    checks.extend(hud::unknown_tags());
    checks.extend(hud::one_top_banner());
    checks.extend(hud::duel());
    checks.extend(hud::wide_windows());
    checks.extend(hud::floating_block());
    checks.extend(hud::effect_icons_stack());
    checks.extend(hud::action_bar());
    checks.extend(wheel::all());
    checks.extend(menus::inventory_uses_items());
    checks.extend(menus::inventory_describes_rows());
    checks.extend(menus::equip_describes_rows());
    checks.extend(menus::pages_without_a_member());
    checks.extend(item_stamp::all());
    checks.extend(menus::bar_setup());
    checks
}
