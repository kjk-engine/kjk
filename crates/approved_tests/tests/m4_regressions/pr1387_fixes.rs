//! Regression tests for the P0/P1 fixes applied during the PR #1387 takeover:
//! - zero-radius `BoxTree` slab intersection, ULP midpoint guard, and `bounds()`
//! - `Client::take_cell_notice` `SeatContacts` delivery, `Server::reserve` token checks,
//!   and per-`(cell, epoch)` contacts caching
//! - rotated portal velocity checks in `Universe::who_goes`
//! - `universe_host` storage term fencing, `.state` chain filtering, and living-cell
//!   active-budget accounting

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
fn net_server_reserve_rejects_zero_and_active_connection_tokens() {
    net::session::server::probes::reserve_rejects_zero_and_active_connection_tokens();
}

#[test]
fn net_contacts_cell_switch_same_epoch_and_disembark_invalidate_cache() {
    net::session::server::contacts_probes::cell_switch_same_epoch_and_disembark_invalidate_contacts_cache();
}

#[test]
fn sim_rotated_portal_accepts_forward_bolt_and_rejects_backward_bolt() {
    sim::band_probes::rotated_portal_accepts_forward_bolt_and_rejects_backward_bolt();
}

#[test]
fn sim_anchored_ship_rotated_portal_checks_bolt_in_local_frame() {
    sim::band_probes::anchored_ship_rotated_portal_checks_bolt_in_local_frame();
}

#[test]
fn universe_host_change_cells_reports_living_occupancy_against_max_active() {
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
