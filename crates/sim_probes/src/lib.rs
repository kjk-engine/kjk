//! The probes of `sim` (`kjk sim probes`), and the measures and timings of
//! `kjk sim`: checks, not the game. They are in a crate of their own, so an
//! edit of a probe compiles this crate and `kjk`, and not `sim` and the game
//! above it. For that, the game and the crates below it must not use this
//! crate. What their probes share with it is in `sim::probe` and
//! `sim::trace`. Only examples of those crates may use this one, as a
//! dev-dependency.
//!
//! The probes were written inside `sim`, and each one keeps the place that
//! it had there. Each module here imports what the module of `sim` with the
//! same name makes public, so `crate::…` and `super::…` work as they did.

pub(crate) use sim::*;
pub mod airlock_probes;
pub mod band_probes;
pub mod instance_probes;
pub mod measure;
pub mod reconcile_probes;
pub mod scaling;
pub mod timing;
pub use script::flee_probes;
pub use world::academy_surrender_probes;
pub use world::aim_probes;
pub use world::area_walk_probes;
pub use world::arena_probes;
pub use world::armour_force_probes;
pub use world::arrival_probes;
pub use world::bloom_shot_probes;
pub use world::bulk_probes;
pub use world::cantina_probes;
pub use world::cheats_probes;
pub use world::choice_probes;
pub use world::companion_talent_probes;
pub use world::coop_items;
pub use world::destroy_probes as destroys;
pub use world::doorway_probes;
pub use world::effects_probes;
pub use world::enemy_choice_probes;
pub use world::event_log_probes;
pub use world::facing_probes;
pub use world::feat_choice_probes;
pub use world::feats;
pub use world::floor_probes;
pub use world::force_points_probes;
pub use world::force_probes;
pub use world::galaxy;
pub use world::guest_probes;
pub use world::held_probes;
pub use world::hold_probes;
pub use world::interact_probes;
pub use world::jam_probes;
pub use world::made_waypoint_probes;
pub use world::medpac_hit_probes;
pub use world::mod_probes;
pub use world::own_item_probes;
pub use world::pace_probes;
pub use world::pair_probes;
pub use world::party_fights_probes;
pub use world::persuade_roll_probes;
pub use world::picks_probes;
pub use world::player_probes;
pub use world::power_cycle_probes;
pub use world::power_rows_probes;
pub use world::presentation_probes;
pub use world::push_probes;
pub use world::regen_probes;
pub use world::remote::probes as remote_probes;
pub use world::reputation_probes;
pub use world::routine_probes;
pub use world::rows_by_label_probes;
pub use world::scene_probes;
pub use world::scream_probes;
pub use world::screen_probes;
pub use world::spawner_probes;
pub use world::speaker_probes;
pub use world::special_choice_probes;
pub use world::step_down_probes;
pub use world::talk_end_probes;
pub use world::tsl_probes;
pub use world::tucked_probes;
pub use world::weapon_set_probes;
pub use world::workshop_probes;
pub use world::{battle_ring_probes, minds_probes, tactic_probes};
pub use world::{
    charting, containers, coop_talk, drivers, falls, item_uses, objects, party, remains, strikes,
    switch, uses,
};

pub mod combat {
    pub(crate) use sim::combat::*;
    pub mod balance_probes;
    pub mod bar_probes;
    pub mod bloom_probes;

    pub mod saber {
        pub(crate) use sim::combat::saber::*;

        pub mod duel {
            pub(crate) use sim::combat::saber::duel::*;
            pub mod tap;
        }
    }
}

pub mod flight {
    pub(crate) use sim::flight::*;
    pub(crate) use sim::{DecodeError, Recording};
    mod probes;
    pub use probes::probes;
}

pub mod inventory {
    pub(crate) use sim::inventory::*;
    pub mod probes;
}

pub mod minigame {
    pub(crate) use sim::minigame::*;
    pub mod probes;
    pub mod swoop_probes;
    pub mod tsl_probes;
}

pub mod motion {
    pub(crate) use sim::motion::*;
    pub(crate) use sim_world::motion::move_speed;
    pub mod body_probes;
    pub mod prop_step_probes;
    pub mod unbury_probes;
}

pub mod pazaak {
    pub(crate) use sim::pazaak::*;
    pub mod probes;
}

pub mod script {
    pub(crate) use sim::math::flat_distance as flat;
    pub(crate) use sim::script::engine::{MOVE_TO_LOCATION_RANGE, chooser_casts};
    pub(crate) use sim::script::force::random_destination;
    pub(crate) use sim::script::minigame::answered_drift;
    pub(crate) use sim::script::pazaak::deal as deal_pazaak;
    pub(crate) use sim::script::*;
    pub mod dialogue_probes;
    pub mod flee_probes;
    pub use shapes::probes as shape_probes;

    pub mod shapes {
        pub(crate) use sim::script::shapes::*;
        mod probes;
        pub use probes::probes;
    }
}

pub mod stealth {
    pub(crate) use sim::stealth::*;
    mod probes;
    pub use crate::world::covert::probes::{
        Armed, Hilts, Keys, OpenerRun, Seen, armed_opener, armed_openers, keyed_run, sneak_holding,
        unlit_sabers, wind_up_openers,
    };
    pub use probes::{probes, untrained_probes};
}

pub mod target {
    pub(crate) use sim::math::DetFloat as _;
    pub(crate) use sim::target::*;
    pub(crate) use sim::world::Level;
    mod probes;
    pub use probes::{action_point_probes, cage_probes, drawn_probes, probes};
}

#[allow(
    clippy::disallowed_methods,
    reason = "checks and traces set up their own cases on one machine"
)]
pub mod trace {
    pub(crate) use sim::trace::*;
    pub mod deflection_probes;
    pub mod duel_probes;
    pub mod duelling_probes;
    pub mod saber_fall_probes;
    pub mod stance_probes;
    pub mod style_probes;
}

pub mod traps {
    pub(crate) use sim::traps::*;
    mod probes;
    pub use crate::world::traps::probes::{lay_while_running, walk_probes};
    pub use probes::probes;
}

pub mod visuals {
    pub(crate) use sim::visuals::*;
    mod probes;
    pub use probes::probes;
}

pub mod world {
    pub(crate) use sim::combat::COMBAT_MS;
    pub(crate) use sim::motion::AnimTable;
    pub(crate) use sim::world::scene::seat_bodies;
    pub(crate) use sim::world::*;
    pub(crate) use sim_world::muzzle::hand_muzzle;
    pub(crate) use sim_world::saber::parries_held;
    pub(crate) use sim_world::{
        Avatar, Away, BODY, Benched, Bolt, Clock, Fighting, Hit, Hits, Id, LEADER_SEAT, NextId,
        Object, Player, PlayerSheet, StepReason, Streams, body, played, sheet_of,
    };

    #[allow(
        clippy::disallowed_methods,
        reason = "checks and traces set up their own cases on one machine"
    )]
    pub mod arena_probes;

    #[allow(
        clippy::disallowed_methods,
        reason = "checks and traces set up their own cases on one machine"
    )]
    pub mod cheats_probes;
    pub mod coop_items;
    pub mod destroy_probes;
    pub mod feats;
    pub mod galaxy;
    pub use minds::{battle_ring_probes, probes as minds_probes, tactic_probes};
    pub mod academy_surrender_probes;

    #[allow(
        clippy::disallowed_methods,
        reason = "checks and traces set up their own cases on one machine"
    )]
    pub mod aim_probes;
    pub mod area_walk_probes;
    pub mod armour_force_probes;
    pub mod arrival_probes;

    #[allow(
        clippy::disallowed_methods,
        reason = "checks and traces set up their own cases on one machine"
    )]
    pub mod bloom_shot_probes;
    pub mod bulk_probes;
    pub mod choice_probes;
    pub mod companion_talent_probes;
    pub mod effects_probes;
    pub mod enemy_choice_probes;
    pub mod event_log_probes;
    pub mod feat_choice_probes;
    pub mod floor_probes;
    pub mod force_points_probes;
    pub mod force_probes;
    pub mod group_probes;
    pub mod guest_probes;
    pub mod held_probes;
    pub mod hold_probes;
    pub mod interact_probes;
    pub mod medpac_hit_probes;
    pub mod mod_probes;
    pub mod own_item_probes;
    pub mod pace_probes;
    pub mod pair_probes;
    pub mod party_fights_probes;
    pub mod persuade_roll_probes;
    pub mod picks_probes;
    pub mod player_probes;
    pub mod power_cycle_probes;
    pub mod power_rows_probes;
    pub mod presentation_probes;
    pub mod regen_probes;
    pub mod reputation_probes;
    pub mod routine_probes;
    pub mod rows_by_label_probes;
    pub mod scream_probes;
    pub mod screen_probes;
    pub mod speaker_probes;
    pub mod special_choice_probes;
    pub mod talk_end_probes;
    pub mod tsl_probes;
    pub mod weapon_set_probes;
    pub mod workshop_probes;
    pub use scene::probes as scene_probes;
    pub mod cantina_probes;
    pub mod doorway_probes;
    pub mod facing_probes;
    pub mod jam_probes;
    pub mod made_waypoint_probes;
    pub mod push_probes;
    pub mod spawner_probes;
    pub mod step_down_probes;
    pub mod tucked_probes;

    pub mod charting {
        mod probes;
        pub use probes::probes;
    }

    pub mod containers {
        pub(crate) use sim::world::containers::*;
        pub(crate) mod probes;
        pub(super) use probes::container;
        pub(crate) use probes::plain;
        pub use probes::probes;
    }

    pub mod coop_talk {
        pub(crate) use sim::combat::fighter::FighterSimExt as _;
        pub(crate) use sim::world::coop_talk::*;
        mod probes;
        pub use probes::{fall_and_reload, probes};
    }

    pub mod covert {
        pub(crate) mod probes;
    }

    pub mod drivers {
        pub(crate) use bevy_ecs::prelude::{Mut, With};
        pub(crate) use sim::world::drivers::*;

        #[allow(
            clippy::disallowed_methods,
            reason = "checks and traces set up their own cases on one machine"
        )]
        pub(in crate::world) mod probes;
        pub use probes::{droid_take, led_party, probes};
    }

    pub mod falls {
        pub(crate) use sim::combat::fighter::FighterSimExt as _;
        pub(crate) use sim::world::falls::*;
        mod probes;
        pub use probes::probes;
    }

    pub mod item_uses {
        mod probes;
        pub use probes::activated::probes as activated_probes;
        pub use probes::hands_locked_probes;
        pub use probes::probes;
    }

    pub mod minds {
        pub(crate) use sim::world::minds::choices::probe_choice;
        pub(crate) use sim::world::minds::*;
        mod probes;
        pub use probes::{battle_ring_probes, probes, tactic_probes};
    }

    pub mod objects {
        pub(crate) use sim::world::objects::*;
        mod probes;
        pub use probes::probes;
    }

    pub mod party {
        pub(crate) use sim::world::party::*;
        mod probes;
        pub use probes::probes;
    }

    pub mod remains {
        pub(crate) use sim::module::{ObjectData, ObjectKind};
        pub(crate) use sim::world::remains::*;
        mod probes;
        pub use probes::{probes, wave_probes};
    }

    pub mod remote {
        pub(crate) use sim::world::remote::*;
        mod probes;
        pub use probes::probes;
    }

    pub mod scene {
        pub(crate) use sim::world::scene::*;

        #[allow(
            clippy::disallowed_methods,
            reason = "checks and traces set up their own cases on one machine"
        )]
        pub mod probes;
    }

    pub mod slide {
        pub(crate) use sim::world::slide::*;
        pub(super) mod probes;
    }

    pub mod strikes {
        pub(crate) use sim_world::combat::strikes::{
            BatonSwing, baton_swing, beast_in_arc_with_rules, player_punch_apart_m,
            player_punch_reach_m, punch_timing_of, strike_reach,
        };
        pub(crate) use sim_world::humanoid_space;
        mod probes;
        pub use probes::{
            baton_probes, blade_taken_probes, bystander_probes, dual_wield_baton_probes,
            fist_probes, hold_probes, probes, sheath_probes,
        };
    }

    pub mod switch {
        pub(crate) use sim::world::switch::*;

        #[allow(
            clippy::disallowed_methods,
            reason = "checks and traces set up their own cases on one machine"
        )]
        mod probes;
        pub use probes::probes;
    }

    pub mod traps {
        pub(crate) use sim::world::traps::*;
        pub(crate) mod probes;
    }

    pub mod uses {
        pub(crate) use sim::world::uses::*;

        #[allow(
            clippy::disallowed_methods,
            reason = "checks and traces set up their own cases on one machine"
        )]
        pub(crate) mod probes;
        pub use probes::{
            Choosing, Walked, action_point_sight_probes, companion_door_walk_during_held_probes,
            door_opening_blocks_probes, key_required_unlock_action_probes, paralyzed_talker_probes,
            probes, script_probes, security_walk_probes, walk_and_choose_from, walk_probes,
        };
    }
}
