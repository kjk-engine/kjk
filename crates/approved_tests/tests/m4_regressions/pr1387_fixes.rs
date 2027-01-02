//! Regression tests for the P0/P1 fixes applied during the PR #1387 takeover:
//! - zero-radius `BoxTree` slab intersection, ULP midpoint guard, and `bounds()`
//! - `Client::take_cell_notice` `SeatContacts` delivery, `Server::reserve` token checks,
//!   and per-`(cell, epoch)` contacts caching
//! - rotated portal velocity checks in `Universe::who_goes`
//! - `universe_host` storage term fencing, `.state` chain filtering, and living-cell
//!   active-budget accounting

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use bevy_ecs::prelude::Schedule;
use sim::{EngineBuilder, EngineError, SimPlugin};

#[test]
fn box_tree_zero_radius_sweep_hits_flat_faces_without_tunneling() {
    collision::box_tree::probes::zero_radius_sweep_hits_flat_faces_without_tunneling();
}

#[test]
fn box_tree_zero_radius_sweep_edge_cases() {
    collision::box_tree::probes::zero_radius_sweep_edge_cases();
}

#[test]
fn box_tree_bake_terminates_at_large_coords_with_tiny_error() {
    collision::box_tree::probes::bake_terminates_at_large_coords_with_tiny_error();
}

#[test]
fn box_tree_bounds_matches_all_boxes() {
    collision::box_tree::probes::bounds_matches_all_boxes();
}

#[test]
fn net_cell_notice_delivers_seat_contacts_for_shown_and_other_cells() {
    net::session::client::cells::probes::cell_notice_delivers_seat_contacts_for_shown_and_other_cells();
}

#[test]
fn net_server_tells_a_player_who_was_sent_away_again() {
    net::session::server::probes::a_player_who_was_sent_away_is_told_again();
}

#[test]
fn net_client_follows_its_character_to_another_server() {
    net::session::server::probes::a_client_goes_to_the_other_server();
}

#[test]
fn net_server_reserve_rejects_zero_and_active_connection_tokens() {
    net::session::server::probes::reserve_rejects_zero_and_active_connection_tokens();
}

#[test]
fn net_contacts_cell_switch_same_epoch_and_disembark_invalidate_cache() {
    net::session::server::contacts_probes::cell_switch_same_epoch_and_disembark_invalidate_contacts_cache();
}

#[test]
fn sim_rotated_portal_accepts_forward_bolt_and_rejects_backward_bolt() {
    sim_probes::band_probes::rotated_portal_accepts_forward_bolt_and_rejects_backward_bolt();
}

#[test]
fn sim_anchored_ship_rotated_portal_checks_bolt_in_local_frame() {
    sim_probes::band_probes::anchored_ship_rotated_portal_checks_bolt_in_local_frame();
}

#[test]
fn sim_spinning_anchored_ship_portal_accounts_for_tangential_velocity() {
    sim_probes::band_probes::spinning_anchored_ship_portal_accounts_for_tangential_velocity();
}

#[test]
fn sim_world_history_undo_aligns_slots_after_mid_tick_fit_resize() {
    let id = sim::SimId(7);
    let body_at_10 = collision::Body {
        entity: id.0,
        min: [1.0, 2.0, 3.0],
        max: [2.0, 3.0, 4.0],
        contents: collision::Contents::BODY,
    };
    let body_at_74 = collision::Body {
        entity: id.0,
        min: [5.0, 6.0, 7.0],
        max: [6.0, 7.0, 8.0],
        contents: collision::Contents::BODY,
    };

    let mut history = sim::History::new(0);
    history.record(10, id, Some(body_at_10), true);
    // At initial len = 64, tick 74 shares slot 10 with tick 10.
    let undo = history.before(74);

    // Grow ring capacity mid-tick (1000 ms / 8 ms + 1 = 126 slots), then record tick 74.
    let mut book = rules::RuleBook::default();
    book.sabers.lag.rewind_ms = 1_000;
    history.fit(8, &book);
    history.record(74, id, Some(body_at_74), true);
    assert_eq!(history.body_at(74, id), Some(body_at_74));
    assert_eq!(history.body_at(10, id), Some(body_at_10));

    // Undoing tick 74 after the resize must clear slot 74 and keep tick 10 at slot 10.
    history.undo(undo);
    assert_eq!(history.body_at(74, id), None);
    assert_eq!(history.body_at(10, id), Some(body_at_10));

    // Pruning to slot 74 must drop `id` (slot 74 is cleanly None, not misaligned tick 10).
    history.prune_to_slot(74);
    assert_eq!(history.body_at(10, id), None);
}

#[test]
fn universe_host_change_cells_reports_living_occupancy_against_max_active() {
    approved_tests::init_stage_plugins();
    universe_host::host::probes::change_cells_reports_living_occupancy_against_max_active();
}

#[test]
fn universe_host_rig_cells_accounts_for_living_cells_and_max_active_budget() {
    universe_host::probes::rig::probe_rig_cells_accounts_for_living_cells_and_max_active_budget();
}

#[test]
fn universe_host_storage_fencing_holds_after_two_or_more_term_changes() {
    universe_host::storage::probes::fencing_holds_after_two_or_more_term_changes();
}

#[test]
fn universe_host_storage_stale_older_term_state_does_not_hijack_recovery() {
    universe_host::storage::probes::stale_older_term_state_with_higher_number_does_not_hijack_recovery();
}

#[test]
fn universe_host_storage_write_state_refuses_when_superseded() {
    universe_host::storage::probes::write_state_refuses_when_superseded_without_clobbering_newer_term();
}

#[test]
fn universe_host_follows_the_clock_of_its_server() {
    approved_tests::init_stage_plugins();
    universe_host::host::probes::a_host_follows_the_clock_of_its_server();
}

#[test]
fn universe_host_directory_gives_a_universe_to_one_process() {
    universe_host::directory::probes::a_universe_has_one_process();
}

#[test]
fn universe_host_directory_messages_survive_the_wire() {
    universe_host::directory::probes::the_messages_are_read_again();
}

#[test]
fn universe_host_processes_find_each_other_through_the_directory() {
    universe_host::directory::probes::processes_find_each_other();
}

#[test]
fn kjk_server_settings_say_what_is_wrong() {
    kjk_server::probes::settings_say_what_is_wrong();
}

/// Two universes of a server and three players, who connect over UDP. A ship goes to the other
/// universe, and everybody comes back after the server stopped.
#[test]
fn kjk_server_crew_flies_to_another_universe() {
    let folder = std::env::temp_dir().join(format!("kjk-server-test-{}", std::process::id()));
    let done = kjk_server::probes::a_crew_flies_to_another_server(&folder);
    let _ = std::fs::remove_dir_all(&folder);
    println!("{}", done.expect("the crew flies"));
}

/// The program of a project puts a ship into the universe that it runs, hears of it, hides it from
/// the player and reads the universe. The recordings replay without the program.
#[test]
fn kjk_server_program_of_a_project_changes_its_universe() {
    let folder = std::env::temp_dir().join(format!("kjk-program-test-{}", std::process::id()));
    let done = kjk_server::probes::programs::a_program_changes_its_universe(&folder);
    let _ = std::fs::remove_dir_all(&folder);
    println!("{}", done.expect("the program changes its universe"));
}

/// How many ticks the crate of the project below has seen.
static SEEN: AtomicU32 = AtomicU32::new(0);

struct Dunes;

impl SimPlugin for Dunes {
    fn register_systems(&self, schedule: &mut Schedule) {
        schedule.add_systems(|| {
            SEEN.fetch_add(1, Ordering::Relaxed);
        });
    }
}

/// The crate of a project outside of kjk. It has a version, a star system and a system that runs
/// in each tick.
fn dunes(engine: &mut EngineBuilder) -> Result<(), EngineError> {
    vehicle_fixtures::engine_parts::dunes(engine)?;
    engine.stages(Arc::new(Dunes));
    Ok(())
}

/// The server of a project runs the systems of the project's own crate, has its records, and
/// refuses a game without the crate.
#[test]
fn kjk_server_has_the_crate_of_a_project() {
    use vehicle_fixtures::engine_parts::{DUNES, LONE};
    let folder = std::env::temp_dir().join(format!("kjk-crate-test-{}", std::process::id()));
    let done = kjk_server::probes::programs::a_server_has_the_crate_of_a_project(
        &folder, dunes, DUNES, LONE,
    );
    let _ = std::fs::remove_dir_all(&folder);
    println!("{}", done.expect("the server has the crate"));
    let seen = SEEN.load(Ordering::Relaxed);
    assert!(seen > 0, "the system of the crate did not run");
}

/// A player with the game's own network client flies to the other universe of a server. A game
/// with other records is told so, and does not join.
#[test]
fn kjk_server_lets_the_game_play() {
    let folder = std::env::temp_dir().join(format!("kjk-server-game-{}", std::process::id()));
    let done = kjk_server::game_probes::the_game_plays_on_a_server(&folder);
    let _ = std::fs::remove_dir_all(&folder);
    println!("{}", done.expect("the player flies"));
}

/// A player stands in the area inside of the Ebon Hawk while the ship flies to the other universe of a
/// server. The area goes along, and the player walks on in it.
#[test]
fn kjk_server_takes_the_area_of_a_ship_along() {
    let folder = std::env::temp_dir().join(format!("kjk-server-areas-{}", std::process::id()));
    let done = kjk_server::game_probes::an_area_flies_along(&folder);
    let _ = std::fs::remove_dir_all(&folder);
    println!("{}", done.expect("the area goes along"));
}

/// A player lands on a planet that a generator made. The port is the same one in the game and on the
/// server, and the ship is still there after the server has started again.
#[test]
fn kjk_server_has_ports_in_generated_systems() {
    let folder = std::env::temp_dir().join(format!("kjk-server-made-{}", std::process::id()));
    let done = kjk_server::game_probes::a_ship_lands_in_a_generated_system(&folder);
    let _ = std::fs::remove_dir_all(&folder);
    println!("{}", done.expect("the player lands"));
}

/// The settings of a server name three mods. A player with the same mods plays there, and players
/// with other ones are refused. Wrong mods are named before the server starts.
#[test]
fn kjk_server_has_the_mods_of_its_settings() {
    let folder = std::env::temp_dir().join(format!("kjk-server-mods-{}", std::process::id()));
    let done = kjk_server::game_probes::a_server_has_the_mods_of_its_settings(&folder);
    let _ = std::fs::remove_dir_all(&folder);
    println!("{}", done.expect("the server has the mods"));
}

/// Two friends play the sample project Wayfarers on a server without a window. They are at
/// different places, and both go on there after the server has started again.
#[test]
fn kjk_server_runs_a_sample_for_friends() {
    let folder = std::env::temp_dir().join(format!("kjk-server-friends-{}", std::process::id()));
    let done = kjk_server::game_probes::friends_play_a_sample_project(&folder);
    let _ = std::fs::remove_dir_all(&folder);
    println!("{}", done.expect("the friends play"));
}

#[test]
fn net_places_in_the_galaxy_come_back_from_their_bytes() {
    net::session::places::probes::places_come_back();
}

#[test]
fn net_places_in_the_galaxy_are_told_again_only_after_a_large_step() {
    net::session::places::probes::small_steps_are_no_news();
}

/// The program `kjk-server` runs on a computer without a screen, because no crate that it
/// needs, directly or through others, draws pictures, opens a window or plays sounds. `Cargo.lock`
/// has the crates that each crate needs.
#[test]
fn kjk_server_needs_no_crate_for_pictures_or_sounds() {
    const FOREIGN: [&str; 9] = [
        "audio",
        "bevy",
        "bevy_audio",
        "bevy_render",
        "cpal",
        "game",
        "main_shader",
        "wgpu",
        "winit",
    ];
    let lock = std::fs::read_to_string(approved_tests::workspace().join("Cargo.lock"))
        .expect("the workspace has a Cargo.lock");
    // Two versions of a crate count as one crate with the needs of both.
    let mut needs: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for package in lock.split("[[package]]").skip(1) {
        let name = package
            .lines()
            .find_map(|line| line.strip_prefix("name = "));
        let name = name.expect("a package has a name").trim_matches('"');
        let of = needs.entry(name).or_default();
        let list = package.split_once("dependencies = [");
        for line in list.map_or("", |(_, list)| list).lines() {
            // The number of a version can follow the name.
            let quoted = line.trim().strip_prefix('"');
            of.extend(quoted.and_then(|name| name.split(['"', ' ']).next()));
        }
    }
    let mut known = BTreeSet::from(["kjk_server"]);
    let mut open = vec!["kjk_server"];
    while let Some(name) = open.pop() {
        let more = needs
            .get(name)
            .unwrap_or_else(|| panic!("`{name}` is in the file"));
        open.extend(more.iter().copied().filter(|name| known.insert(*name)));
    }
    let foreign: Vec<&&str> = FOREIGN
        .iter()
        .filter(|name| known.contains(*name))
        .collect();
    assert!(known.contains("universe_host"), "{known:?}");
    assert!(foreign.is_empty(), "the server needs {foreign:?}");
}
