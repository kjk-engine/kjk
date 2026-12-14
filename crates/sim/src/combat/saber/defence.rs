//! Blocking with the blade and bolt deflection rules, re-exported from
//! [`sim_world::saber::defence`].

pub use sim_world::saber::defence::{
    Against, BoltFate, Guard, blade_arc_check, blade_in_arc, blade_in_arc_with_rules, bolt,
    bolt_level, bolt_level_now, bolt_level_roll, bolt_level_roll_with_rules, bolt_level_with_rules,
    bolt_with_rules, bolts_turned_lately, bolts_turned_lately_with_rules, can_block,
    can_block_blade_with_rules, can_block_with_rules, can_turn_bolt, can_turn_bolt_with_rules,
    cooldown, cooldown_with_rules, creature_stray, creature_stray_with_rules, in_arc,
    in_arc_with_rules, overwhelm_percent, overwhelm_percent_with_rules, parry_for,
    parry_for_with_rules, ready,
};
