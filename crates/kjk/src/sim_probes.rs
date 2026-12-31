//! `kjk sim probes`: the sim's probe groups (the I31 co-op slices'), with
//! no window and no install (`speeds` reads K1's where there is one). Each
//! group's checks are printed and `facts.json` is written.

use std::process::ExitCode;

/// A group's name and what runs it.
type Group = (&'static str, fn() -> sim::probe::Checks);

/// The groups, in slice order.
const GROUPS: &[Group] = &[
    ("containers", ::sim_probes::containers::probes),
    ("drivers", ::sim_probes::drivers::probes),
    ("switch", ::sim_probes::switch::probes),
    ("coop talk", ::sim_probes::coop_talk::probes),
    ("coop items", ::sim_probes::coop_items::probes),
    ("scaling", ::sim_probes::scaling::probes),
    ("enemy scaling", ::sim_probes::combat::balance_probes::probes),
    ("encounter count", session::encounters::probes),
    ("made creatures", session::made_probes),
    ("speeds", speeds),
    ("creature_blades", creature_blades),
    ("k1 force costs", k1_force_costs),
    ("scene", ::sim_probes::scene_probes::all),
    ("cantina", ::sim_probes::cantina_probes::probes),
    ("dialog camera", crate::play_view::shot_probes),
    ("clip events", kjk_game::clip_events::probes),
    ("grunts", kjk_game::grunts::probes),
    ("sound pause", kjk_game::sound::pause_probes),
    ("room echo", kjk_game::sound::echo_probes),
    ("walls and distance", kjk_game::sound::wall_probes),
    ("doorways", kjk_game::sound::doorway_probes),
    ("own loops", kjk_game::sound::own_loop_probes),
    ("headphones", kjk_game::sound::headphone_probes),
    ("event clock", sim::combat::fighter::event_clock_probes),
    ("injection lands", sim::combat::items::injection_probes),
    ("battle music", kjk_game::battle_music::probes),
    ("destroyed placeables", kjk_game::going_view::probes),
    ("conversation music", kjk_game::ambience::talk_music_probes),
    ("menu music", kjk_game::ambience::menu_music_probes),
    ("menu figure", kjk_game::menu_figure_probes),
    ("sound groups", asset_odyssey::sound::group_probes),
    ("pad", kjk_game::pad::probes),
    ("input devices", kjk_game::input_devices::probes),
    #[cfg(feature = "combat-action")]
    ("aim assist", game_action_hud::aim_assist::probes),
    ("stim effect", kjk_game::stim_fx::probes),
    ("camera sizes", kjk_game::display::probes),
    ("sharpening", kjk_game::sharpen::probes),
    ("smoothing", kjk_game::temporal::probes),
    ("scene hold", kjk_game::scene_hold_probes),
    ("legacy blend", game_render::legacy_blend_probes),
    ("entity culling", game_render::entity_cull_probes),
    ("sky of a turret fight", game_render::sky_box_probes),
    ("first pose", game_render::first_pose_probes),
    ("tonemapping", kjk_game::rolloff::probes),
    ("gpu load check", kjk_game::load_check_probes),
    ("video memory", kjk_game::video_memory::probes),
    ("video memory authority", video_memory_authority_probes),
    (
        "background pipelines",
        kjk_game::pipelines::background_probes,
    ),
    ("fsr context", kjk_game::fsr_release_probes),
    ("klm lightmap", klm_lightmap_probes),
    ("fitted lights", game_render::fitted_lights::probes),
    ("light probes", kjk_game::light_probes::probes::probes),
    ("particle light", kjk_game::particle_light::probes),
    ("particle trim", kjk_game::model_fx::particle_trim_probes),
    ("ui material", kjk_game::ui_material::probes),
    ("view stand-ins", kjk_game::gui_scene::probes),
    (
        "catalogue commands",
        kjk_game::catalogue_view::command_probes,
    ),
    ("cut-out surfaces", game_render::material::cutout_probes),
    ("alpha mips", game_render::spawn::alpha_mip_probes),
    ("texture sort key", game_render::material::sort_key_probes),
    ("room objects", game_render::material::room_object_probes),
    ("scene visuals", game_render::spawn::visual_probes),
    ("draw order", game_render::material::draw_order_probes),
    ("transparency hints", game_render::material::hint_probes),
    ("skins and meshes", game_render::mesh_shapes_probes),
    ("pbr material", game_render::material::pbr_probes),
    ("phase5 visuals", game_render::material::phase5_probes),
    ("phase6 rt", phase6_rt_probes),
    (
        "ray tracing rooms",
        game_render::ray_structures::room_probes,
    ),
    ("background shaders", game_render::stuck_probes),
    ("worker thread", kjk_game::worker::probes),
    ("visual settings", kjk_game::visual_settings::probes),
    #[cfg(feature = "combat-action")]
    ("item_keys", game_action_hud::pick_view::probes),
    #[cfg(feature = "combat-action")]
    ("lock-on", game_action_hud::lock_on::probes),
    #[cfg(feature = "combat-action")]
    ("action_bar", game_action_hud::bar_view::probes::probes),
    ("reticle nodes", kjk_game::target_view::reticle_node_probes),
    #[cfg(feature = "combat-action")]
    ("power_wheel", game_action_hud::wheel_view::probes::probes),
    ("bindings", kjk_game::settings::binding_probes),
    ("hide interface", kjk_game::hide_probes),
    ("in-game screens", kjk_game::in_game_screens_probes),
    ("world beside a menu", kjk_game::world_rest_probes),
    ("console overlay", kjk_game::console_view::probes::probes),
    ("photo mode", kjk_game::photo_mode::probes),
    ("arena panel", kjk_game::arena::probes),
    ("reshade", kjk_game::reshade::probes),
    ("dlss5 readiness", kjk_game::exposure::probes),
    ("stance sets table", kjk_game::stance_sets::probes),
    ("flinch", kjk_game::acting::flinch_probes),
    ("animations of mods", kjk_game::mod_anim_probes::probes),
    ("kept on", kjk_game::acting::kept_probes),
    ("creature_attack", kjk_game::acting::attack_probes),
    ("baton swing view", kjk_game::acting::baton_swing_probes),
    ("unarmed swing view", kjk_game::acting::unarmed_swing_probes),
    ("damage numbers", kjk_game::floaty_view::damage_probes),
    (
        "status summary option",
        kjk_game::progress::summary_option_probes,
    ),
    (
        "status summary after a load",
        || kjk_game::progress::reload_probes(::sim_probes::coop_talk::fall_and_reload()),
    ),
    ("screen shake", kjk_game::script_fx::shake_probes),
    ("effect head node", kjk_game::script_fx::head_node_probes),
    ("effect aim", kjk_game::script_fx::aim_probes),
    ("beam source", kjk_game::script_fx::beam_source_probes),
    ("hologram templates", hologram_templates),
    ("line video effect", kjk_game::video_effect::line_probes),
    ("stunt events", crate::play_view::stunt_heard_probes),
    (
        "module resources",
        kjk_game::lifecycle::module_resolver_probes,
    ),
    ("conversation voice", kjk_game::dialogue_view::voice_probes),
    ("shown names", kjk_game::dialogue_view::name_probes),
    (
        "subtitle chunks",
        kjk_game::dialogue_view::subtitle_chunk_probes,
    ),
    ("bark range", kjk_game::bark_view::probes),
    ("transcript tokens", kjk_game::transcript::probes),
    ("dialogue check", crate::scene_check::probes),
    ("falls", ::sim_probes::falls::probes),
    ("arrivals", ::sim_probes::arrival_probes::probes),
    ("remote", ::sim_probes::remote_probes),
    ("arena", ::sim_probes::arena_probes::probes),
    ("cheats", ::sim_probes::cheats_probes::probes),
    ("party", ::sim_probes::party::probes),
    ("party choice", sim::script::party_choice::probes),
    ("lobby", session::lobby::probes),
    ("lobby host", kjk_game::lobby_host::probes),
    ("save copies", saves::copies::probes),
    ("world streaming m1", world_streaming_m1_probes),
    ("world streaming m2", game_render::m2_stream_probes::probes),
    ("world streaming m3", game_render::m3_stream_probes::probes),
    ("world streaming m4", kjk_game::m4_stream_probes::probes),
    ("save refusals", saves::refusal_probes),
    ("save safety", saves::safety_probes),
    ("save story", saves::story_probes),
    ("save bookmarks", saves::bookmark_probes),
    ("startup files", saves::startup_probes),
    ("checkpoint saves", saves::checkpoint_probes),
    ("settings file", kjk_game::settings::file_probes),
    ("seat tokens", kjk_game::seat_tokens::probes),
    ("own character", kjk_game::own_character::probes),
    ("leader key", || {
        kjk_game::leader_view::probes(::sim_probes::drivers::droid_take)
    }),
    ("flight", ::sim_probes::flight::probes),
    ("crash", kjk_game::crash::probes),
    ("shader bounds", kjk_game::shader_checks::probes),
    ("system shaders", kjk_game::shader_checks::system_probes),
    ("area builders", kjk_game::area_builds::probes),
    ("render facts", kjk_game::render_facts::probes),
    ("report performance", kjk_game::report_perf::probes),
    #[cfg(feature = "fsr")]
    ("frame gen pacing", kjk_game::frame_gen::pacing::probes),
    ("view cache", kjk_game::view_cache::probes),
    ("first person layers", kjk_game::first_person::probes),
    ("shadow cutouts", game_render::shadow_tiles::probes),
    ("room queries", kjk_game::room_query_probes),
    ("autosave", kjk_game::sim_host::autosave_probes),
    ("save thread", kjk_game::sim_host::save_thread_probes),
    ("solo reload", kjk_game::solo_reload_probes),
    (
        "perfect-block slow motion",
        kjk_game::sim_host::slow_motion_probes,
    ),
    ("look", kjk_game::sim_host::look_probes),
    ("scripted walk", kjk_game::scripted_walk::probes),
    ("loading hold", kjk_game::sim_host::loading_hold_probes),
    ("sim worker queue", kjk_game::sim_worker::queue_probes),
    ("view clock", kjk_game::sim_host::view_clock_probes),
    #[cfg(feature = "combat-action")]
    ("duel bars", game_action_hud::duel_view::probes),
    ("report", kjk_game::report::probes),
    ("report verbs", crate::report_verbs::probes),
    ("minigame", ::sim_probes::minigame::probes::probes),
    ("minigame tsl", ::sim_probes::minigame::tsl_probes::probes),
    ("minigame swoop", ::sim_probes::minigame::swoop_probes::probes),
    ("minigame tracks", session::minigame_probes),
    ("galaxy and end", ::sim_probes::galaxy::probes),
    ("pazaak", ::sim_probes::pazaak::probes::probes),
    ("pazaak view", crate::pazaak_view::probes),
    ("feats", ::sim_probes::feats::probes),
    ("feat list", kjk_game::character::feat_list_probes),
    (
        "upgrade requirements",
        kjk_game::character::upgrade_requirement_probes,
    ),
    ("muzzles", kjk_game::cast::muzzle_probes),
    ("grenade hand", kjk_game::cast::grenade_probes),
    ("gun ready", kjk_game::cast::ready_probes),
    ("destroys", ::sim_probes::destroys::probes),
    ("remains by tag", ::sim_probes::remains::wave_probes),
    ("floor items", ::sim_probes::floor_probes::probes),
    ("reputation", ::sim_probes::reputation_probes::probes),
    ("tsl", ::sim_probes::tsl_probes::probes),
    ("area walk", ::sim_probes::area_walk_probes::probes),
    ("tsl party", ::sim_probes::tsl_probes::party_probes),
    ("mod routines", ::sim_probes::routine_probes::probes),
    ("regeneration", ::sim_probes::regen_probes::probes),
    ("force points", ::sim_probes::force_points_probes::probes),
    ("min1hp damaged", ::sim_probes::held_probes::probes),
    ("duel rules", duel_rules_probes),
    ("grab", combat_action::grapples::grab_probes),
    ("grapples", crate::grapple_probes::probes),
    ("grapple contacts", kjk_game::grapple_view::probes),
    ("duelling", duelling_probes),
    ("targeted", ::sim_probes::trace::duelling_probes::targeted::probes),
    ("deflection", ::sim_probes::trace::deflection_probes::probes),
    ("saber falls", ::sim_probes::trace::saber_fall_probes::probes),
    ("stance sets", stance_sets_probes),
    ("weapon sets", ::sim_probes::weapon_set_probes::probes),
    ("aim", ::sim_probes::aim_probes::probes),
    ("bloom", bloom_probes),
    ("bloom shots", ::sim_probes::bloom_shot_probes::probes),
    ("camera kick", crate::play_view::kick_probes),
    ("shoulder camera", crate::play_view::shoulder_probes),
    ("firing motion", kjk_game::recoil::probes),
    ("bolt hits", kjk_game::bolt_hits::probes),
    ("first person tuning", kjk_game::fp_tune::probes),
    ("first person guns", kjk_game::fp_hands::probes),
    ("first person poses", kjk_game::fp_pose_probes::probes),
    ("part blends", kjk_game::aim_pose_probes::blend_probes),
    ("holster key", kjk_game::holster_view::probes),
    #[cfg(feature = "combat-action")]
    ("pistol grip key", game_action_hud::grip_view::probes),
    #[cfg(feature = "combat-action")]
    ("reticle view", game_action_hud::reticle_view::probes),
    ("disruptor beams", || {
        kjk_game::shot_fx::probes(::sim_probes::drivers::led_party())
    }),
    ("computer camera feeds", kjk_game::terminal::feed_probes),
    ("debug terminal menu", kjk_game::debug_terminal::probes),
    ("commands", commands::probes::probes),
    ("script rolls", console::probes::probes),
    #[cfg(feature = "combat-action")]
    (
        "block reticle view",
        game_action_hud::block_reticle_view::probes,
    ),
    ("equip numbers", kjk_game::character::probes),
    (
        "kept item lists",
        kjk_game::character::kept_item_probes::probes,
    ),
    (
        "target block point",
        kjk_game::target_view::menu_node_probes,
    ),
    (
        "interaction stepping",
        kjk_game::target_view::stepping_probes,
    ),
    #[cfg(feature = "combat-action")]
    ("hitmarkers", game_action_hud::hitmarker_view::probes),
    ("perfect block feedback", kjk_game::blade_fx::probes),
    ("airlock", ::sim_probes::airlock_probes::probes),
    ("seats", vehicle_probes::seats),
    ("hover", vehicle_probes::hover),
    ("wheels and legs", vehicle_probes::rolling::probes),
    ("mounts", vehicle_probes::mounts::probes),
    ("run over", vehicle_probes::run_over::probes),
    ("people and vehicles", vehicle_probes::on_foot::probes),
    ("vehicle orders", vehicle_probes::crew_orders::probes),
    ("dunes", || {
        vehicle_probes::dunes::probes(&kjk_game::discover())
    }),
    ("ships", vehicle_probes::ships),
    ("ships in air", vehicle_probes::air::probes),
    ("docks", vehicle_probes::docks::probes),
    ("baked shapes", vehicle_probes::baked::probes),
    ("fair hits", vehicle_probes::fair::probes),
    ("shields and armour", vehicle_probes::shields::probes),
    ("vehicle events", vehicle_probes::news::probes),
    ("part functions", vehicle_probes::hooks::probes),
    ("vehicles of mods", vehicle_probes::orders::probes),
    ("space objects", vehicle_probes::objects::probes),
    ("tow lines", vehicle_probes::tows::probes),
    ("components of mods", vehicle_probes::components::probes),
    ("seats and ports of factions", vehicle_probes::members::probes),
    ("locked seats", vehicle_probes::locks::probes),
    ("scripts and vehicles", vehicle_probes::scripts::probes),
    ("mods and AI pilots", vehicle_probes::plans::probes),
    ("mods and space", vehicle_probes::providers::probes),
    ("sensors", vehicle_probes::sensors::probes),
    ("missiles", vehicle_probes::missiles::probes),
    ("parts and power", vehicle_probes::parts::probes),
    ("vehicle editor", vehicle_probes::editor::probes),
    ("limits of records", vehicle_probes::limits::probes),
    ("voyage", vehicle_probes::voyage::probes),
    ("space cells", vehicle_probes::regions::probes),
    ("a crew in a fight", vehicle_probes::hawk::probes),
    ("docking as a group", vehicle_probes::boarding::probes),
    ("six pilots", vehicle_probes::squadron::probes),
    ("far ships", vehicle_probes::far_ships::probes),
    ("unknown ships", vehicle_probes::unknown_ships::probes),
    ("hosts of unknown ships", vehicle_probes::unknown_ships::host_probes),
    ("rooms in ships", vehicle_probes::rooms::probes),
    ("vehicle guns", vehicle_probes::guns::probes),
    ("vehicle pilots", vehicle_probes::pilots::probes),
    ("choices of pilots", vehicle_probes::choices::probes),
    ("simple detail", vehicle_probes::detail::probes),
    ("quick fights", vehicle_probes::matchups::probes),
    ("large battles", vehicle_probes::large_battles::probes),
    ("engine parts", vehicle_probes::engine_parts::probes),
    ("turrets", vehicle_probes::turrets::probes),
    (
        "fixed guns and droids",
        vehicle_probes::emplacements::probes,
    ),
    ("crews and repairs", vehicle_probes::repairs::probes),
    ("helm", vehicle_probes::helm::probes),
    ("travel", vehicle_probes::travel::probes),
    ("landing", vehicle_probes::landing::probes),
    ("duels between ships", vehicle_probes::duels::probes),
    ("decks", vehicle_probes::decks::probes),
    ("ramps", vehicle_probes::ramps::probes),
    ("ports into areas", vehicle_probes::ports::probes),
    ("areas inside of ships", vehicle_probes::ship_areas::probes),
    ("ships of the story", vehicle_probes::story_ships::probes),
    ("forced docks", vehicle_probes::forced::probes),
    ("escape pods", vehicle_probes::pods::probes),
    ("a raid", vehicle_probes::raid::probes),
    ("ships that are taken", vehicle_probes::captures::probes),
    ("six travellers", vehicle_probes::travellers::probes),
    ("two universes", vehicle_probes::handoffs::probes),
    ("money between universes", vehicle_probes::purses::probes),
    ("jumps between servers", vehicle_probes::journeys::probes),
    ("new players", vehicle_probes::newcomers::probes),
    ("sleeping players", vehicle_probes::guests::probes),
    ("saved universes", vehicle_probes::storage::probes),
    ("traffic", vehicle_probes::traffic::probes),
    (
        "traffic near a player",
        vehicle_probes::traffic::near_probes,
    ),
    ("raids near a player", vehicle_probes::traffic::war_probes),
    ("points of interest", vehicle_probes::places::probes),
    ("squads", vehicle_probes::squads::probes),
    ("ship fights", vehicle_probes::encounters::probes),
    ("vehicle keys", kjk_game::vehicle_use::probes),
    ("ports of pods", kjk_game::hatches::probes),
    ("ships outside of windows", kjk_game::ship_inside::probes::probes),
    ("hands and feet", kjk_game::limbs::probes::probes),
    ("vehicle systems", vehicle_systems),
    ("walls of pods", game_vehicles::look_probes::probes),
    ("riders", game_vehicles::rider_probes::probes),
    ("keys of vehicles nearby", game_vehicles::hint_probes::probes),
    ("pieces of ships", game_vehicles::piece_probes::probes),
    ("effects of parts", game_vehicles::trail_probes::probes),
    ("outside of ships", game_vehicles::outside::probes::probes),
    ("light in rooms", kjk_game::ship_rooms::probes),
    ("sunlight in rooms", kjk_game::exterior_sun::probes::probes),
    ("doorways into another cell", kjk_game::doorway_cut::probes::probes),
    ("materials at a doorway", game_render::doorway_view::probes::probes),
    ("sky behind a doorway", kjk_game::space_view_probes::probes),
    ("shutters of ships", kjk_game::ship_inside::window_probes::probes),
    ("day and night at ports", day_and_night),
    ("ship sounds", kjk_game::ship_sounds::probes::probes),
    ("hull shake", kjk_game::hull_shake::probes::probes),
    ("space pictures", crate::space_pictures::probes::probes),
    ("vehicles in KOTOR's mode", kjk_game::combat_modes::seat_probes),
    ("joystick", kjk_game::joystick::probes),
    ("vehicle network", vehicle_probes::network::probes),
    ("vehicle crew", vehicle_probes::crew::probes),
    ("star systems", vehicle_probes::systems::probes),
    ("generated systems", vehicle_probes::charts::probes),
    ("planets of the games", crate::space_probes::probes),
    ("stage in space", crate::space_probes::stages),
    ("landing places of the games", crate::space_probes::landings),
    ("ships of the games", crate::space_probes::insides),
    ("ports of the games", crate::space_probes::ports),
    ("free landing places", crate::space_probes::searches),
    ("view of a landing", kjk_game::landing_view_probes::probes),
    (
        "saves with flights",
        kjk_game::campaign_host::probes::probes,
    ),
    (
        "autosaves in flights",
        kjk_game::flight_autosave::probes::probes,
    ),
    ("bulks", ::sim_probes::bulk_probes::probes),
    ("instances", ::sim_probes::instance_probes::probes),
    ("tucked", ::sim_probes::tucked_probes::probes),
    ("jam", ::sim_probes::jam_probes::probes),
    ("push", ::sim_probes::push_probes::probes),
    ("flee", ::sim_probes::flee_probes::probes),
    ("facing", ::sim_probes::facing_probes::probes),
    ("made_waypoint", ::sim_probes::made_waypoint_probes::probes),
    ("step down", ::sim_probes::step_down_probes::probes),
    ("doorway", ::sim_probes::doorway_probes::probes),
    ("bulks in the games", bulks),
    ("dual pistols", ::sim_probes::pair_probes::probes),
    ("tsl effects", ::sim_probes::effects_probes::probes),
    ("paralyzed talker", ::sim_probes::uses::paralyzed_talker_probes),
    ("action point sight", ::sim_probes::uses::action_point_sight_probes),
    ("untrained skills", ::sim_probes::stealth::untrained_probes),
    ("tsl force", ::sim_probes::force_probes::probes),
    ("classic force", ::sim_probes::force_probes::classic::probes),
    ("classic force scripts", crate::classic_force_probes::probes),
    ("knocked down clips", kjk_game::gait_probes::fall_probes),
    ("force fixes", ::sim_probes::force_probes::fixes::probes),
    ("power shapes", ::sim_probes::force_probes::shapes::probes),
    ("force scream", ::sim_probes::scream_probes::probes),
    ("holds", ::sim_probes::hold_probes::probes),
    ("power and feat cycle", ::sim_probes::power_cycle_probes::probes),
    ("medpac hits", ::sim_probes::medpac_hit_probes::probes),
    ("power rows", ::sim_probes::power_rows_probes::probes),
    ("companion talents", ::sim_probes::companion_talent_probes::probes),
    ("enemy talents", ::sim_probes::companion_talent_probes::enemy_probes),
    ("companion choices", ::sim_probes::choice_probes::probes),
    ("enemy choices", ::sim_probes::enemy_choice_probes::probes),
    ("feat steering", ::sim_probes::picks_probes::steer_probes),
    ("feat choices", ::sim_probes::feat_choice_probes::probes),
    ("special choices", ::sim_probes::special_choice_probes::probes),
    ("armour bars powers", ::sim_probes::armour_force_probes::probes),
    ("ute encounters", ::sim_probes::spawner_probes::probes),
    (
        "ute encounters in the games",
        crate::ute_encounter_probes::probes,
    ),
    ("talk walks in the games", crate::talk_walk_probes::probes),
    (
        "seated characters in the games",
        crate::seated_probes::probes,
    ),
    ("influence", sim::script::influence::probes),
    ("presentation", ::sim_probes::presentation_probes::probes),
    ("sheath", ::sim_probes::strikes::sheath_probes),
    ("blade taken", ::sim_probes::strikes::blade_taken_probes),
    ("bystander", ::sim_probes::strikes::bystander_probes),
    ("fists", fist_probes),
    ("baton", baton_probes),
    ("minds", ::sim_probes::minds_probes),
    ("battle ring", ::sim_probes::battle_ring_probes),
    ("pace", ::sim_probes::pace_probes::probes),
    ("party fights", ::sim_probes::party_fights_probes::probes),
    ("downed switch", ::sim_probes::party_fights_probes::passing),
    ("body", ::sim_probes::motion::body_probes::probes),
    ("prop steps", ::sim_probes::motion::prop_step_probes::probes),
    ("heap flank", ::sim_probes::motion::prop_step_probes::heap_probes),
    ("unbury", ::sim_probes::motion::unbury_probes::probes),
    ("talk ends", ::sim_probes::talk_end_probes::probes),
    ("chained dialogue", ::sim_probes::talk_end_probes::chained_probes),
    ("speakers", ::sim_probes::speaker_probes::probes),
    ("persuade roll", ::sim_probes::persuade_roll_probes::probes),
    ("academy surrender", ::sim_probes::academy_surrender_probes::probes),
    ("harness chase", crate::playthrough::probes),
    ("harness walls", crate::playthrough::wall_probes),
    ("harness fallen", crate::playthrough::fallen_probes),
    ("harness quiet", crate::playthrough::quiet_probes),
    ("harness straggle", crate::playthrough::straggle_probes),
    ("harness draw", crate::playthrough::draw_probes),
    ("creation", crate::creation_probes::probes),
    ("item text", crate::item_text_probes::probes),
    ("workbench", ::sim_probes::workshop_probes::probes),
    ("own items", ::sim_probes::own_item_probes::probes),
    ("tsl workbench", crate::workbench_probes::probes),
    ("weapons view", crate::weapons::view_probes),
    ("hilt_stow", kjk_game::hilt_stow::probes),
    ("seat models", kjk_game::play::seat_probes),
    ("bodies in a joined game", || {
        kjk_game::play::joined_seat_probes(crate::builtin_combat_modes())
    }),
    ("held states", kjk_game::held_probes::probes),
    ("up again", kjk_game::rise_probes::probes),
    ("cloth turns", kjk_game::loose_turn_probes::probes),
    ("aim pose", kjk_game::aim_pose_probes::probes),
    ("foot plant", kjk_game::foot_plant_probes::probes),
    ("head look", kjk_game::head_look_probes::probes),
    ("transition snaps", kjk_game::transition_probes::probes),
    ("people behind doorways", kjk_game::doorway_probes::probes),
    ("mod apart", kjk_game::stage::mod_probes),
    ("clips", clips),
    ("sound sets", sound_sets),
    ("gathering", gathering),
    ("kotor2 powers", crate::kotor2_powers_probes::probes),
    ("kotor2 feats", crate::kotor2_feats_probes::probes),
    ("kotor1 level 50", crate::kotor1_level_50_probes::probes),
    ("script feats", crate::script_feat_probes::probes),
    ("rows by label", crate::rows_by_label_probes::probes),
    ("real mods", crate::real_mods_probes::probes),
    ("sith bleed", crate::sith_bleed_probes::probes),
    ("space stage", crate::net_host_space_probes::probes),
    (
        "areas of the space stage",
        crate::net_host_space_probes::areas,
    ),
    ("areas of a server", crate::server_areas_probes::probes),
    ("mod check", crate::mod_check_probes::probes),
    ("event log", ::sim_probes::event_log_probes::probes),
    ("mod events", crate::mod_event_probes::events),
    ("mod campaigns", crate::mod_event_probes::campaigns),
    ("mod factions", crate::mod_event_probes::factions),
    ("mod interactions", crate::mod_event_probes::interactions),
    ("mod screens", crate::mod_event_probes::screens),
    #[cfg(feature = "wasm-mods")]
    (
        "mod screens in the game",
        kjk_game::mod_screen_probes::probes,
    ),
    ("fifty mods", crate::mod_event_probes::fifty),
    ("mod vehicles", crate::mod_event_probes::vehicles),
    ("power registry", crate::power_registry_probes::probes),
    ("saber styles", crate::saber_styles_probes::probes),
];

/// Every system that draws vehicles, ships and space can start with the renderer of the game.
fn vehicle_systems() -> sim::probe::Checks {
    use kjk_game::system_probes::{can_start, finds_a_conflict, vehicles};
    vec![
        ("the systems of vehicles and space start", can_start(vehicles)),
        (
            "the systems that draw vehicles start",
            can_start(|app| crate::add_vehicle_views(app, crate::VehicleViews::default())),
        ),
        (
            "a project leaves out one of the views of vehicles",
            own_views(),
        ),
        ("a project adds a crate of its own", own_crate()),
        ("a skipped check fails with --need-games", skipped()),
        (
            "a system that asks for the same twice is found",
            finds_a_conflict(),
        ),
    ]
}

/// Both ways to say that a check was skipped count, and no other text does.
fn skipped() -> Result<String, String> {
    let texts = [
        "skipped: no K1 install",
        "the game is not installed: skipped",
        "3 boxes met, and 2 skipped ones",
    ];
    let passes = texts.map(|text| sim::probe::not_skipped(Ok(text.to_string())).is_ok());
    sim::probe::check(
        passes == [false, false, true],
        format!("whether the checks with the texts {texts:?} pass: {passes:?}"),
    )
}

/// The drawing, the lines on the screen and the cameras are three plugins. Without one of them the
/// others are still there.
fn own_views() -> Result<String, String> {
    use crate::VehicleViews;
    let none = VehicleViews {
        drawing: false,
        hud: false,
        cameras: false,
    };
    let count = |views| {
        kjk_game::system_probes::systems_of(|app| {
            crate::add_vehicle_views(app, views);
        })
    };
    let all = count(VehicleViews::default());
    let drawing = count(VehicleViews {
        drawing: true,
        ..none
    });
    let hud = count(VehicleViews { hud: true, ..none });
    let has_camera = |cameras| {
        let mut app = bevy::prelude::App::new();
        crate::add_vehicle_views(&mut app, VehicleViews { cameras, ..none });
        let world = app.world();
        world.contains_resource::<kjk_game::hud_api::VehicleCamera>()
    };
    let cameras = [true, false].map(has_camera);
    // The schedules of an empty app have systems of their own.
    let empty = count(none);
    let parts = [drawing, hud].map(|part| part.saturating_sub(empty));
    sim::probe::check(
        parts.iter().all(|part| *part > 0)
            && all == empty + parts[0] + parts[1]
            && cameras == [true, false],
        format!(
            "the drawing has {} systems and the lines on the screen {}. All together are {}. With and without the cameras: {cameras:?}",
            parts[0],
            parts[1],
            all - empty
        ),
    )
}

/// The game of a project has the crates of kjk and the ones of the project.
fn own_crate() -> Result<String, String> {
    use vehicle_probes::engine_parts::{dunes, has_dunes};
    let engine = crate::engine_with(&[dunes]).map_err(|why| why.to_string())?;
    let ids: Vec<&str> = engine.plugins().iter().map(|plugin| plugin.id).collect();
    let usual = has_dunes(crate::engine())?;
    sim::probe::check(
        has_dunes(&engine)? && !usual && ids.len() == crate::engine().plugins().len() + 1,
        format!("the crates are {ids:?}"),
    )
}

/// The sky and the light of the ports on planets, whose records need no files of a game.
fn day_and_night() -> sim::probe::Checks {
    let ports = kjk_game::installs::stage_ports_of(crate::engine());
    kjk_game::port_sky::probes::probes(ports)
}

/// The scripts' and conversations' clips (`session::clip_probes`), on K1's
/// and TSL's data where this machine has the installs.
fn clips() -> sim::probe::Checks {
    on_installs(session::clip_probes)
}

/// Every sound set's lines in its own voice
/// (`asset_odyssey::creature::sound_set_probes`), on the installs this
/// machine has.
fn sound_sets() -> sim::probe::Checks {
    on_installs(asset_odyssey::creature::sound_set_probes)
}

/// The `Hologram` byte read from creature templates
/// (`asset_odyssey::creature::CreatureLook::hologram`): TSL's medical
/// officer of 101PER's recorded logs (`n_commf001`) is a hologram, T3-M4
/// (`p_t3m4`) is not. Skipped without a TSL install.
fn hologram_templates() -> sim::probe::Checks {
    use sim::probe::check;
    let install = kjk_game::installs::open(&kjk_game::discover(), vfs::Game::Kotor2);
    let Ok(resolver) = install.and_then(|install| install.resolver(Some("101per"))) else {
        return vec![("hologram templates", Ok("no TSL install: skipped".into()))];
    };
    let source = crate::modules::ResolverSource(&resolver);
    let hologram = |template: &str| {
        asset_odyssey::creature::resolve(&source, template).map(|look| look.hologram)
    };
    let (officer, droid) = (hologram("n_commf001"), hologram("p_t3m4"));
    vec![
        (
            "a recorded log's officer is a hologram",
            check(officer == Ok(true), format!("{officer:?}")),
        ),
        (
            "T3-M4 is no hologram",
            check(droid == Ok(false), format!("{droid:?}")),
        ),
    ]
}

/// Creature models on JA's skeleton holding a blade
/// (`session::blade_probes`), on the installs this machine has.
fn creature_blades() -> sim::probe::Checks {
    on_installs(session::blade_probes)
}

/// K1's alignment costs (`session::force_cost_probes`), on K1's data where
/// this machine has the install.
fn k1_force_costs() -> sim::probe::Checks {
    on_installs(|k1, _| session::force_cost_probes(k1))
}

type Installed<'a> = Option<&'a dyn asset_odyssey::module::Source>;

/// `run` on K1's and TSL's data, each where this machine has the install.
fn on_installs(run: impl FnOnce(Installed, Installed) -> sim::probe::Checks) -> sim::probe::Checks {
    let k1 = kjk_game::k1_resolver();
    let tsl = kjk_game::installs::open(&kjk_game::discover(), vfs::Game::Kotor2)
        .and_then(|install| install.resolver(None))
        .ok();
    let [k1, tsl] = [&k1, &tsl].map(|found| found.as_ref().map(crate::modules::ResolverSource));
    fn source<'a>(found: &'a Option<crate::modules::ResolverSource<'_>>) -> Installed<'a> {
        found.as_ref().map(|source| source as _)
    }
    run(source(&k1), source(&tsl))
}

/// Bodies met where their models are drawn (`session::bulk_probes`), on
/// K1's data where this machine has the install.
fn bulks() -> sim::probe::Checks {
    let resolver = kjk_game::k1_resolver();
    let source = resolver.as_ref().map(crate::modules::ResolverSource);
    session::bulk_probes(
        source
            .as_ref()
            .map(|source| source as &dyn asset_odyssey::module::Source),
    )
}

/// The script library's gathering (`session::gather_probes`), on TSL's
/// 306NAR where this machine has the install.
fn gathering() -> sim::probe::Checks {
    let tsl = kjk_game::installs::open(&kjk_game::discover(), vfs::Game::Kotor2)
        .and_then(|install| install.resolver(Some("306nar")))
        .ok();
    let source = tsl.as_ref().map(crate::modules::ResolverSource);
    session::gather_probes(
        source
            .as_ref()
            .map(|source| source as &dyn asset_odyssey::module::Source),
    )
}

/// `.klm` linear HDR lightmap codec, padded mips, and `Encoding::Rgba16Float`.
fn klm_lightmap_probes() -> sim::probe::Checks {
    asset_odyssey::lightmap::probes()
        .into_iter()
        .map(|(name, passed)| {
            let result = if passed {
                Ok("ok".into())
            } else {
                Err("klm lightmap probe failed".into())
            };
            (name, result)
        })
        .collect()
}

/// Phase 6 real-time RT tier probes (DDGI, ReSTIR DI, and env-var feature bits).
fn phase6_rt_probes() -> sim::probe::Checks {
    let mut checks = game_render::material::phase6_probes();
    checks.extend(game_render::rt_gi::probes());
    checks.extend(game_render::rt_direct::probes());
    checks
}

/// Creatures' speeds and head arc (`session::speed_probes`), with K1's own
/// table where this machine has the install.
fn speeds() -> sim::probe::Checks {
    let resolver = kjk_game::k1_resolver();
    let source = resolver.as_ref().map(crate::modules::ResolverSource);
    session::speed_probes(
        source
            .as_ref()
            .map(|source| source as &dyn asset_odyssey::module::Source),
    )
}

/// The groups that look for something and check nothing. They run only when `only` names them.
const TOOLS: [&str; 1] = ["free landing places"];

/// Runs every group, or with `only` the groups and cases it names
/// (comma-separated); fails if any check fails, or if a name is the name
/// of no group and no case. With `needs_games` a skipped check fails too.
pub fn probes(only: Option<&str>, needs_games: bool) -> ExitCode {
    // The game's groups, then those of the rendering systems in crates of
    // their own that the program installed (`SystemCrate::probes`).
    let groups: Vec<&Group> = GROUPS
        .iter()
        .chain(
            kjk_game::systems::installed()
                .iter()
                .flat_map(|system| system.probes),
        )
        .collect();
    let wanted: Option<Vec<&str>> = only.map(|only| only.split(',').map(str::trim).collect());
    let picked = |name: &str| wanted.as_ref().is_none_or(|wanted| wanted.contains(&name));
    let groups_only = wanted.as_ref().is_some_and(|wanted| {
        !wanted.is_empty()
            && wanted
                .iter()
                .all(|name| groups.iter().any(|(g, _)| g == name))
    });
    let mut failed = 0;
    let mut facts = Vec::new();
    let mut ran = std::collections::BTreeSet::new();
    for (group, run) in groups {
        let whole = picked(group);
        if groups_only && !whole || wanted.is_none() && TOOLS.contains(group) {
            continue;
        }
        let cases: Vec<_> = run()
            .into_iter()
            .filter(|(name, _)| whole || picked(name))
            .collect();
        if cases.is_empty() {
            continue;
        }
        outln!("{group}:");
        ran.insert(*group);
        for (name, result) in cases {
            ran.insert(name);
            let result = match needs_games {
                true => sim::probe::not_skipped(result),
                false => result,
            };
            let (mark, detail) = match &result {
                Ok(detail) => ("ok  ", detail),
                Err(detail) => ("FAIL", detail),
            };
            outln!("  {mark} {name}: {detail}");
            failed += usize::from(result.is_err());
            facts.push(serde_json::json!({
                "group": group, "name": name, "pass": result.is_ok(), "detail": detail,
            }));
        }
    }
    if let Err(why) = sim::probe::all_fit(wanted.as_deref().unwrap_or(&[]), |name| ran.contains(name)) {
        outln!("  FAIL the names in --only: {why}");
        failed += 1;
    }
    outln!("sim probes: {} checks, {failed} failed", facts.len());
    crate::run_files::write_facts(serde_json::json!({
        "verb": "sim probes", "checks": facts, "failed": failed,
    }));
    if failed == 0 && !facts.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn bloom_probes() -> sim::probe::Checks {
    let mut checks = combat_action::fire::bloom_probes::probes();
    checks.extend(::sim_probes::combat::bloom_probes::probes());
    checks
}

fn duel_rules_probes() -> sim::probe::Checks {
    let mut checks = ::sim_probes::trace::duel_probes::probes();
    checks.extend(combat_action::sabers::probes::duel_probes());
    checks
}

fn duelling_probes() -> sim::probe::Checks {
    let mut checks = combat_action::mind::pace_probes::probes();
    checks.extend(::sim_probes::trace::duelling_probes::probes());
    checks.extend(combat_action::sabers::probes::duelling_probes());
    checks
}

fn stance_sets_probes() -> sim::probe::Checks {
    let mut checks = ::sim_probes::trace::stance_probes::probes();
    checks.extend(combat_action::sabers::probes::stance_probes());
    checks
}

fn fist_probes() -> sim::probe::Checks {
    let mut checks = ::sim_probes::strikes::fist_probes();
    let at = checks.len().saturating_sub(1);
    checks.insert(at, combat_action::strikes::doorway_punch_probe());
    checks
}

fn baton_probes() -> sim::probe::Checks {
    let mut checks = ::sim_probes::strikes::baton_probes();
    let at = checks.len().min(3);
    checks.insert(at, combat_action::strikes::baton_cadence_probe());
    checks
}

/// The video memory authority's probes, from the game crate and the
/// renderer.
fn video_memory_authority_probes() -> sim::probe::Checks {
    let mut checks = kjk_game::video_memory::authority_probes();
    checks.extend(game_render::vram_pressure::probes());
    checks
}

fn world_streaming_m1_probes() -> sim::probe::Checks {
    let mut checks = kjk_game::stream_probes::probes();
    checks.push((
        "spike 15: Bevy forget_scene_textures pruning, own_fx emitter retention & Studio opt-out (B3)",
        game_render::spawn::verify_pruning_invariants(),
    ));
    checks.push((
        "spike 16: post-strip standalone Spawner::sharing GPU reuse, cubemap/normal metadata & CellMember isolation",
        game_render::spawn::verify_post_strip_sharing_invariants(),
    ));
    checks
}
