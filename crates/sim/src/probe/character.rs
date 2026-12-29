//! A class made by hand, and characters that a player could make of it. The checks of the player
//! character use them (`sim_probes::player_probes`), and so do those of characters that players
//! bring along (`sim_probes::guest_probes`, `universe_host`).

use crate::creation::Creation;
use crate::input::Seat;
use crate::levels::{Choices, Class, Classes, Needs, SKILLS};
use crate::persona::{FEMALE, Persona};

/// The feat the class grants at level 1, those it may pick (recommended
/// first), and the one that needs `PICKED` first.
pub const GRANTED: u16 = 5;
pub const RECOMMENDED: u16 = 10;
pub const PICKED: u16 = 11;
pub const NEEDS_PICKED: u16 = 12;
/// The feat TSL's creation grants a player besides (`Class::pc_granted`).
pub const PC_GRANTED: u16 = 13;
/// The made character's persona's appearance and portrait.
pub const APPEARANCE: u16 = 95;
pub const PORTRAIT: u16 = 2;

/// One class: a d8, 4 skill points, the first four skills its own, a feat
/// granted and one picked at level 1, and a feat TSL's creation grants a
/// player that the class could also pick.
pub fn classes() -> Classes {
    let class = Class {
        hit_die: 8,
        skill_points: 4,
        bab: (0..20).collect(),
        saves: vec![[1, 2, 0]; 20],
        defence: vec![0; 20],
        feat_picks: vec![1; 20],
        power_picks: vec![0; 20],
        granted: vec![(1, GRANTED)],
        pc_granted: vec![PC_GRANTED],
        feats: vec![RECOMMENDED, PICKED, NEEDS_PICKED, PC_GRANTED],
        class_skills: std::array::from_fn(|skill| skill < 4),
        skill_order: (0..SKILLS as u8).collect(),
        ..Class::default()
    };
    let needs = Needs {
        feats: [Some(PICKED), None],
        ..Needs::default()
    };
    Classes {
        classes: vec![class.clone(), class],
        levels: vec![0, 1000, 3000, 6000],
        needs: [(NEEDS_PICKED, needs)].into(),
        ..Classes::default()
    }
}

pub fn persona(seat: Seat) -> Persona {
    Persona {
        seat,
        appearance: APPEARANCE,
        gender: FEMALE,
        portrait: PORTRAIT,
        name: "Mira".into(),
    }
}

/// STR 10, DEX 14, CON 14, INT 12, WIS 10, CHA 10 (22 points), 4 ranks in
/// each of the first two skills (8 of 12 points: (4 / 2 + 1) × 4, leaving 4 unspent), `feats`.
pub fn made(feats: Vec<u16>) -> Creation {
    let mut skills = [0; SKILLS];
    skills[..2].fill(4);
    Creation {
        persona: persona(Seat(0)),
        abilities: [10, 14, 14, 12, 10, 10],
        choices: Choices {
            class: 0,
            ability: None,
            skills,
            feats,
            powers: Vec::new(),
        },
    }
}

/// A character that a player could make of the class, with this name.
pub fn character(name: &str) -> Creation {
    let mut creation = made(vec![PICKED]);
    creation.persona.name = name.into();
    creation
}
