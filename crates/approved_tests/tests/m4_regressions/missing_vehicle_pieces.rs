//! Vehicles and ships do what they could not do before: run people over, and lose their crews.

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
