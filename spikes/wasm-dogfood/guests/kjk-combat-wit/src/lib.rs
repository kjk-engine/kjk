use kjk_abi::{
    ActorCombat as AbiActorCombat, DamageEvent as AbiDamageEvent, step_combat_effects_slice,
};

wit_bindgen::generate!({
    world: "combat-core",
    path: "../../wit/combat.wit",
});

use crate::kjk::combat::types;

struct CombatGuest;

impl Guest for CombatGuest {
    fn step_batch(
        actors_in: Vec<types::ActorCombat>,
        now_ms: u64,
        tick: u32,
    ) -> (Vec<types::ActorCombat>, Vec<types::DamageEvent>) {
        let mut actors: Vec<AbiActorCombat> = actors_in.into_iter().map(from_wit).collect();
        let mut events = vec![
            AbiDamageEvent {
                attacker_id: 0,
                target_id: 0,
                raw_centi: 0,
                final_centi: 0,
                damage_type: 0,
                is_force: 0,
                bypass_guards: 0,
                cancelled: 0,
            };
            actors.len().saturating_mul(2).max(1)
        ];

        let emitted = step_combat_effects_slice(
            &mut actors,
            now_ms,
            tick,
            &mut events,
            kjk::combat::host_trig::sin_cos_deg,
            kjk::combat::host_trig::atan2_deg,
        );

        let out_actors = actors.into_iter().map(to_wit).collect();
        let out_events = events.into_iter().take(emitted).map(event_to_wit).collect();
        (out_actors, out_events)
    }
}

fn from_wit(w: types::ActorCombat) -> AbiActorCombat {
    AbiActorCombat {
        id: w.id,
        target_idx: w.target_idx,
        x: w.x,
        y: w.y,
        vx: w.vx,
        vy: w.vy,
        yaw_deg: w.yaw_deg,
        move_scale: w.move_scale,
        hp: w.hp,
        fp: w.fp,
        max_hp: w.max_hp,
        effective_max_hp: w.effective_max_hp,
        party: w.party,
        race: w.race,
        level: w.level,
        flags: w.actor_flags,
        base_abilities: [
            w.base_abilities.s,
            w.base_abilities.d,
            w.base_abilities.c,
            w.base_abilities.i,
            w.base_abilities.w,
            w.base_abilities.ch,
        ],
        base_saves: [w.base_saves.fort, w.base_saves.refl, w.base_saves.will],
        base_defence: w.base_defence,
        base_attack: w.base_attack,
        bab: w.bab,
        force_focus_tier: w.force_focus_tier,
        guards_immunity: [
            w.guards_immunity.t0,
            w.guards_immunity.t1,
            w.guards_immunity.t2,
            w.guards_immunity.t3,
            w.guards_immunity.t4,
            w.guards_immunity.t5,
            w.guards_immunity.t6,
            w.guards_immunity.t7,
            w.guards_immunity.t8,
            w.guards_immunity.t9,
            w.guards_immunity.t10,
            w.guards_immunity.t11,
            w.guards_immunity.t12,
        ],
        guards_resist: [
            w.guards_resist.t0,
            w.guards_resist.t1,
            w.guards_resist.t2,
            w.guards_resist.t3,
            w.guards_resist.t4,
            w.guards_resist.t5,
            w.guards_resist.t6,
            w.guards_resist.t7,
            w.guards_resist.t8,
            w.guards_resist.t9,
            w.guards_resist.t10,
            w.guards_resist.t11,
            w.guards_resist.t12,
        ],
        speed_level: w.speed_level,
        protect_level: w.protect_level,
        absorb_level: w.absorb_level,
        valor_level: w.valor_level,
        resist_level: w.resist_level,
        slow_level: w.slow_level,
        sapped_lost: w.sapped_lost,
        poison_immune: w.poison_immune,
        whirlwind_active: w.whirlwind_active,
        weapon_dice: w.weapon_dice,
        weapon_die: w.weapon_die,
        weapon_bonus: w.weapon_bonus,
        weapon_crit_mult: w.weapon_crit_mult,
        weapon_damage_types: w.weapon_damage_types,
        weapon_cadence_ms: w.weapon_cadence_ms,
        speed_until: w.speed_until,
        protect_until: w.protect_until,
        absorb_until: w.absorb_until,
        valor_until: w.valor_until,
        resist_until: w.resist_until,
        slow_until: w.slow_until,
        sapped_next_ms: w.sapped_next_ms,
        held_until: w.held_until,
        attack_cd_ms: w.attack_cd_ms,
        effective_defence: w.effective_defence,
        effective_attack: w.effective_attack,
        effective_saves: [
            w.effective_saves.fort,
            w.effective_saves.refl,
            w.effective_saves.will,
        ],
        effective_extra_attacks: w.effective_extra_attacks,
        last_damage_centi: w.last_damage_centi,
        last_damage_type: w.last_damage_type,
        _pad: [0; 5],
    }
}

fn to_wit(a: AbiActorCombat) -> types::ActorCombat {
    types::ActorCombat {
        id: a.id,
        target_idx: a.target_idx,
        x: a.x,
        y: a.y,
        vx: a.vx,
        vy: a.vy,
        yaw_deg: a.yaw_deg,
        move_scale: a.move_scale,
        hp: a.hp,
        fp: a.fp,
        max_hp: a.max_hp,
        effective_max_hp: a.effective_max_hp,
        party: a.party,
        race: a.race,
        level: a.level,
        actor_flags: a.flags,
        base_abilities: types::Abilities6 {
            s: a.base_abilities[0],
            d: a.base_abilities[1],
            c: a.base_abilities[2],
            i: a.base_abilities[3],
            w: a.base_abilities[4],
            ch: a.base_abilities[5],
        },
        base_saves: types::Saves3 {
            fort: a.base_saves[0],
            refl: a.base_saves[1],
            will: a.base_saves[2],
        },
        base_defence: a.base_defence,
        base_attack: a.base_attack,
        bab: a.bab,
        force_focus_tier: a.force_focus_tier,
        guards_immunity: types::GuardsI8 {
            t0: a.guards_immunity[0],
            t1: a.guards_immunity[1],
            t2: a.guards_immunity[2],
            t3: a.guards_immunity[3],
            t4: a.guards_immunity[4],
            t5: a.guards_immunity[5],
            t6: a.guards_immunity[6],
            t7: a.guards_immunity[7],
            t8: a.guards_immunity[8],
            t9: a.guards_immunity[9],
            t10: a.guards_immunity[10],
            t11: a.guards_immunity[11],
            t12: a.guards_immunity[12],
        },
        guards_resist: types::GuardsU8 {
            t0: a.guards_resist[0],
            t1: a.guards_resist[1],
            t2: a.guards_resist[2],
            t3: a.guards_resist[3],
            t4: a.guards_resist[4],
            t5: a.guards_resist[5],
            t6: a.guards_resist[6],
            t7: a.guards_resist[7],
            t8: a.guards_resist[8],
            t9: a.guards_resist[9],
            t10: a.guards_resist[10],
            t11: a.guards_resist[11],
            t12: a.guards_resist[12],
        },
        speed_level: a.speed_level,
        protect_level: a.protect_level,
        absorb_level: a.absorb_level,
        valor_level: a.valor_level,
        resist_level: a.resist_level,
        slow_level: a.slow_level,
        sapped_lost: a.sapped_lost,
        poison_immune: a.poison_immune,
        whirlwind_active: a.whirlwind_active,
        weapon_dice: a.weapon_dice,
        weapon_die: a.weapon_die,
        weapon_bonus: a.weapon_bonus,
        weapon_crit_mult: a.weapon_crit_mult,
        weapon_damage_types: a.weapon_damage_types,
        weapon_cadence_ms: a.weapon_cadence_ms,
        speed_until: a.speed_until,
        protect_until: a.protect_until,
        absorb_until: a.absorb_until,
        valor_until: a.valor_until,
        resist_until: a.resist_until,
        slow_until: a.slow_until,
        sapped_next_ms: a.sapped_next_ms,
        held_until: a.held_until,
        attack_cd_ms: a.attack_cd_ms,
        effective_defence: a.effective_defence,
        effective_attack: a.effective_attack,
        effective_saves: types::EffectiveSaves3 {
            fort: a.effective_saves[0],
            refl: a.effective_saves[1],
            will: a.effective_saves[2],
        },
        effective_extra_attacks: a.effective_extra_attacks,
        last_damage_centi: a.last_damage_centi,
        last_damage_type: a.last_damage_type,
    }
}

fn event_to_wit(e: AbiDamageEvent) -> types::DamageEvent {
    types::DamageEvent {
        attacker_id: e.attacker_id,
        target_id: e.target_id,
        raw_centi: e.raw_centi,
        final_centi: e.final_centi,
        damage_type: e.damage_type,
        is_force: e.is_force,
        bypass_guards: e.bypass_guards,
        cancelled: e.cancelled,
    }
}

export!(CombatGuest);
