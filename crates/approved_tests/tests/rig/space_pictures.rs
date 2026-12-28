//! How `kjk space-pictures` judges films and sounds, with made-up ones and no game data.

#[test]
fn films_of_flights_are_judged() {
    let checks = kjk::probes::space_pictures();
    assert_eq!(checks.len(), 7);
    for (name, result) in checks {
        println!("{name}: {result:?}");
        assert!(result.is_ok(), "{name}: {result:?}");
    }
}
