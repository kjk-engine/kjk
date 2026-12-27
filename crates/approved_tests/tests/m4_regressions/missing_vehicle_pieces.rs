//! Vehicles and ships do what they could not do before: run people over, lose their crews,
//! follow the orders from the vehicle screen, and visit star systems that a generator made.

/// A vehicle hurts the people whom it runs over, and only those. A slow one pushes them aside.
#[test]
fn vehicles_run_people_over() {
    crate::all_pass(vehicle_probes::run_over::probes());
}

/// Players and AI crews leave a ship that is out of action in its escape pods.
#[test]
fn crews_leave_in_escape_pods() {
    crate::all_pass(vehicle_probes::pods::probes());
}

/// Companions take the seat that a player chose for them, one ship of a squad gets an order of
/// its own, and a workshop changes the parts of a docked ship for credits.
#[test]
fn orders_from_the_vehicle_screen() {
    crate::all_pass(vehicle_probes::crew_orders::probes());
}

/// A ship jumps to a star system that a generator made and flies to the station there. A saved
/// game, a recording and a client have the same star systems.
#[test]
fn a_ship_visits_generated_systems() {
    crate::all_pass(vehicle_probes::charts::probes());
}
