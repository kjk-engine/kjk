//! A server of several universes can stop at any moment. Nobody loses a ship or a character
//! then, and nothing is there twice. The example `endurance` of `kjk_server` found what these
//! checks look for.

/// Of two servers, the one that a ship leaves or the one that it comes to stops: before the
/// save that knows it, before and after the answer, and before the players know where they
/// belong.
#[test]
fn a_server_that_stops_loses_no_ship_and_no_player() {
    crate::all_pass(vehicle_probes::servers::stops());
}
