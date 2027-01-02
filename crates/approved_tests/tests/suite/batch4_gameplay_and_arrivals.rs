//! Regression checks for party arrivals and the alignment that companions
//! follow, which `kjk sim probes` also runs.

type Checks = Vec<(&'static str, Result<String, String>)>;

/// A suite's name and what runs its probes.
type Suite = (&'static str, fn() -> Checks);

#[test]
fn arrivals_and_companion_alignment() {
    approved_tests::init_stage_plugins();
    let suites: [Suite; 2] = [
        ("arrivals", sim_probes::arrival_probes::probes),
        ("influence", sim::script::influence::probes),
    ];
    let mut failed = Vec::new();
    for (suite, probes) in suites {
        let checks = probes();
        assert!(!checks.is_empty(), "{suite} probes went missing");
        for (name, result) in checks {
            println!("{suite}: {name}: {result:?}");
            if result.is_err() {
                failed.push(name);
            }
        }
    }
    assert!(failed.is_empty(), "failed: {failed:?}");
}
