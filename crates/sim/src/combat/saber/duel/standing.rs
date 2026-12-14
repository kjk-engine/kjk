//! Shared character-sheet duel helpers re-exported from [`sim_world::saber::duel`].

pub use sim_world::saber::duel::{
    block_chance, block_chance_with_rules, cap, cap_with_rules, may_start_special,
    may_start_special_with_rules, proficient, refill_wait, refill_wait_with_rules, special_cost,
    standing_window_ms as window_ms, standing_window_ms_with_rules as window_ms_with_rules,
};
