//! Ships that change hands after a fight aboard.

/// Players put an enemy ship out of action or break into it, beat its crew, take the controls and
/// fly away with it. The crew can also win, the owner can come back, and the enemy can come aboard
/// the ship of the players.
#[test]
fn players_and_enemies_take_ships() {
    crate::all_pass(vehicle_probes::captures::probes());
}
