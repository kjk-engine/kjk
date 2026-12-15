//! The rules of a flora file (`game::flora_rules`): their arithmetic, the
//! measures and values their names read, and the mistakes they can hold.
//!
//! Moved 2026-12-15 from the unit tests inside the game, awaiting approval.
//! Built only with `--features rig`, as it reads the game's library.

use glam::Vec2;
use kjk_game::flora_rules::{Expr, Names};

fn value(text: &str, slots: &[f32]) -> f32 {
    Expr::parse(text, &Names::new())
        .unwrap()
        .eval(slots, Vec2::ZERO)
}

#[test]
fn arithmetic_keeps_its_order() {
    assert_eq!(value("1 + 2 * 3", &[]), 7.0);
    assert_eq!(value("(1 + 2) * 3", &[]), 9.0);
    assert_eq!(value("1 - 2 - 3", &[]), -4.0);
    assert_eq!(value("-2 * 3", &[]), -6.0);
    assert_eq!(value("max(0.7 * 1, 0.2, 0.9)", &[]), 0.9);
}

#[test]
fn names_read_the_measures_and_the_values_defined() {
    let mut names = Names::new();
    let wet = names.define("wet");
    let expr = Expr::parse("1 - smooth(1.5, 6, water) + wet", &names).unwrap();
    let mut slots = vec![0.0; names.len()];
    slots[0] = 10.0;
    slots[wet] = 0.25;
    assert_eq!(expr.eval(&slots, Vec2::ZERO), 0.25);
}

#[test]
fn mistakes_are_named() {
    assert!(Expr::parse("wetness * 2", &Names::new()).is_err());
    assert!(Expr::parse("smooth(1, 2)", &Names::new()).is_err());
    assert!(Expr::parse("(1 + 2", &Names::new()).is_err());
    assert!(Expr::parse("1 $ 2", &Names::new()).is_err());
}
