//! The rooms inside of ships that fly.

/// Players stand up while their ship flies, walk about in it and sit down again, and a saved
/// game goes on in the same way. When a game has too few cells for all ships, the next ship
/// gets a room as soon as one is free.
#[test]
fn a_ship_that_flies_has_a_room() {
    crate::all_pass(vehicle_probes::rooms::probes());
}
