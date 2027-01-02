//! What `kjk mod check` says about a capability that a later version of kjk will not have.

use record::engine::{ENGINE_INTERFACES, leaving, leaving_of};

#[test]
fn a_mod_is_warned_before_a_capability_goes_away() {
    let needs = ["kjk.store@1".to_string(), "kjk.space@1".to_string()];
    let told = leaving_of(&[("kjk.space@1", "0.40.0")], &needs);
    assert_eq!(told.len(), 1, "{told:?}");
    for word in ["`kjk.space@1`", "kjk 0.40.0", "`kjk.space`"] {
        assert!(told[0].contains(word), "{told:?}");
    }
    // No capability of this version has a successor yet.
    assert!(leaving(&ENGINE_INTERFACES.map(str::to_string)).is_empty());
}
