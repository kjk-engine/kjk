#![no_std]

//! Shared `#[repr(C)]` ABI types, KJK combat/Force-effect constants, and
//! deterministic subsystem kernel compiled identically into:
//! 1. Native Rust baseline (`host-runner`)
//! 2. Real Rust `wasm32-unknown-unknown` batched linear-memory guest (`kjk-combat-core`)
//! 3. Real Rust `wasm32-wasip2` WIT Component guest (`kjk-combat-wit`)
//! 4. Additive Rust WASM mods (`mod-force-crush`, `mod-sith-bleed`)

pub const DT_SEC: f32 = 0.008; // 125 Hz
pub const DT_MS: u64 = 8;
pub const UNIT: f32 = 0.0254;
pub const ARENA_LIMIT_UNITS: f32 = 24.0 / UNIT;

// KJK Force-effect & combat constants (matching crates/rules & crates/sim).
pub const SPEED_DEFENCE: [i8; 3] = [2, 4, 4];
pub const SPEED_ATTACKS: [i32; 3] = [0, 1, 2];
pub const EXTRA_ATTACK_PERCENT: i32 = 50;
pub const PROTECT_BONUS: [i8; 3] = [2, 4, 6];
pub const VALOR_BONUS: [u8; 3] = [2, 3, 5];
pub const PARTY_REACH: f32 = 20.0 / UNIT;
pub const PARTY_REACH_SQ: f32 = PARTY_REACH * PARTY_REACH;

pub const RESIST: u8 = 15;
pub const RESIST_TYPES: [usize; 4] = [5, 7, 8, 10]; // Cold, Electrical, Fire, Sonic
pub const DAMAGE_TYPES: usize = 13;

pub const SLOW_PENALTY: i8 = 2;
pub const SAP_MOST: [u8; 2] = [7, 12];
pub const SAP_EVERY_MS: [u32; 2] = [3000, 1000];
pub const SLOWED_SPEED: f32 = 0.5;

pub const WHIRLWIND_DIVISOR: u16 = 3;
pub const WHIRLWIND_LEAST: u16 = 1;
pub const WHIRLWIND_RANGE_SQ: f32 = (8.0 / UNIT) * (8.0 / UNIT);

pub const FORCE_DC_BASE: i32 = 5;
pub const FORCE_FOCUS_DC: [i32; 4] = [0, 1, 2, 4];

pub const MARGIN_BASE: i32 = 21;
pub const MARGIN_STEP: i64 = 20;
pub const MARGIN_LEAST: i64 = 50;
pub const MARGIN_MOST: i64 = 950;
pub const PACE: i64 = 4;
pub const ROUND_MS: i64 = 3000;
pub const DAMAGE_LEAST: i64 = 1;

pub const FLAG_PLOT: u8 = 1;
pub const FLAG_MIN_ONE_HP: u8 = 2;
pub const FLAG_DROID: u8 = 4;
pub const FLAG_HOSTILE: u8 = 8;

pub const TYPE_BLUDGEONING: u8 = 0;
pub const TYPE_ENERGY: u8 = 12;

pub const HOOK_BEFORE_DAMAGE: u8 = 1;
pub const HOOK_AFTER_DAMAGE: u8 = 2;

pub const SECTION_CORE_ACTORS: u16 = 1;
pub const SECTION_CRUSHED_STATUS: u16 = 101;
pub const SECTION_BLEED_STATUS: u16 = 102;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ActorCombat {
    // 4-byte aligned block (32 + 8 = 40 bytes)
    pub id: u32,
    pub target_idx: u32,
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub yaw_deg: f32,
    pub move_scale: f32,
    pub hp: i32,
    pub fp: i32,
    // 8-byte aligned block (8 * 8 = 64 bytes -> offset 104)
    pub speed_until: u64,
    pub protect_until: u64,
    pub absorb_until: u64,
    pub valor_until: u64,
    pub resist_until: u64,
    pub slow_until: u64,
    pub sapped_next_ms: u64,
    pub held_until: u64,
    // 4-byte aligned block (9 * 4 = 36 bytes -> offset 140)
    pub attack_cd_ms: i32,
    pub effective_defence: i32,
    pub effective_attack: i32,
    pub effective_saves: [i32; 3],
    pub effective_extra_attacks: i32,
    pub last_damage_centi: i32,
    pub weapon_cadence_ms: u32,
    // 2-byte aligned block (3 * 2 = 6 bytes -> offset 146)
    pub max_hp: u16,
    pub effective_max_hp: u16,
    pub weapon_damage_types: u16,
    // 1-byte aligned block (57 + 5 = 62 bytes -> total 208 bytes, 0 implicit padding)
    pub party: u8,
    pub race: u8,
    pub level: u8,
    pub flags: u8,
    pub base_abilities: [u8; 6],
    pub base_saves: [i8; 3],
    pub base_defence: i8,
    pub base_attack: i8,
    pub bab: i8,
    pub force_focus_tier: u8,
    pub guards_immunity: [i8; DAMAGE_TYPES],
    pub guards_resist: [u8; DAMAGE_TYPES],
    pub speed_level: u8,
    pub protect_level: u8,
    pub absorb_level: u8,
    pub valor_level: u8,
    pub resist_level: u8,
    pub slow_level: u8,
    pub sapped_lost: u8,
    pub poison_immune: u8,
    pub whirlwind_active: u8,
    pub weapon_dice: u8,
    pub weapon_die: u8,
    pub weapon_bonus: i8,
    pub weapon_crit_mult: u8,
    pub last_damage_type: u8,
    pub _pad: [u8; 5],
}

const _: () = assert!(core::mem::size_of::<ActorCombat>() == 208);

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DamageEvent {
    pub attacker_id: u32,
    pub target_id: u32,
    pub raw_centi: i32,
    pub final_centi: i32,
    pub damage_type: u8,
    pub is_force: u8,
    pub bypass_guards: u8,
    pub cancelled: u8,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PowerEffectDesc {
    pub power_id: u32,
    pub spell_row: u16,
    pub component_kind: u16,
    pub fp_cost_centi: i32,
    pub cooldown_ms: u32,
    pub range_units: f32,
    pub save_dc_bonus: i8,
    pub _pad: [u8; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HookDesc {
    pub mod_id_hash: u32,
    pub hook_stage: u8,
    pub _pad0: u8,
    pub priority: i16,
    pub component_kind: u16,
    pub _pad1: u16,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CrushedEntry {
    pub actor_id: u32,
    pub caster_id: u32,
    pub remaining_ms: u32,
    pub tick_accum_ms: u32,
    pub severity: u8,
    pub _pad: [u8; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BleedEntry {
    pub actor_id: u32,
    pub source_id: u32,
    pub remaining_ms: u32,
    pub tick_accum_ms: u32,
    pub stacks: u8,
    pub _pad: [u8; 3],
}

#[inline(always)]
pub fn ability_mod(score: u8) -> i32 {
    (i32::from(score) - 10).div_euclid(2)
}

#[inline(always)]
pub fn guards_take(immunity: &[i8; DAMAGE_TYPES], resist: &[u8; DAMAGE_TYPES], row: usize, roll: i64) -> i64 {
    if row >= DAMAGE_TYPES {
        return roll;
    }
    let imm = i64::from(immunity[row]).min(100);
    let through = roll * (100 - imm) / 100;
    (through - i64::from(resist[row])).max(0)
}

#[inline(always)]
pub fn guards_weakest(
    immunity: &[i8; DAMAGE_TYPES],
    resist: &[u8; DAMAGE_TYPES],
    flags: u16,
    roll: i64,
) -> Option<usize> {
    let mut best: Option<(usize, i64)> = None;
    for row in 0..DAMAGE_TYPES {
        if flags & (1 << row) == 0 {
            continue;
        }
        let dmg = guards_take(immunity, resist, row, roll);
        match best {
            None => best = Some((row, dmg)),
            Some((_, best_dmg)) if dmg > best_dmg => best = Some((row, dmg)),
            _ => {}
        }
    }
    best.map(|(r, _)| r)
}

#[inline(always)]
pub fn margin(attack_bonus: i32, defence: i32) -> i64 {
    (i64::from(MARGIN_BASE + attack_bonus - defence) * 1000 / MARGIN_STEP)
        .clamp(MARGIN_LEAST, MARGIN_MOST)
}

#[inline(always)]
pub fn extra_attack_damage(damage: i32, extra: i32) -> i32 {
    let percent = 100 + EXTRA_ATTACK_PERCENT * extra.max(0);
    i32::try_from(i64::from(damage) * i64::from(percent) / 100).unwrap_or(i32::MAX)
}

#[inline(always)]
pub fn pace_factor(cadence_ms: u32) -> i64 {
    PACE * i64::from(cadence_ms) * 1000 / ROUND_MS
}

#[inline(always)]
pub fn splitmix32(mut x: u32) -> u32 {
    x = x.wrapping_add(0x9E37_79B9);
    x = (x ^ (x >> 16)).wrapping_mul(0x85EB_CA6B);
    x = (x ^ (x >> 13)).wrapping_mul(0xC2B2_AE35);
    x ^ (x >> 16)
}

/// Deterministic KJK Force-effects & combat-modifier step over `actors`,
/// using caller-provided `sin_cos_deg` and `atan2_deg` (which come from
/// `collision::trig` on host or host-imported trig inside WASM).
pub fn step_combat_effects_slice<F1, F2>(
    actors: &mut [ActorCombat],
    now_ms: u64,
    tick: u32,
    emit_events: &mut [DamageEvent],
    mut sin_cos_deg: F1,
    mut atan2_deg: F2,
) -> usize
where
    F1: FnMut(f32) -> (f32, f32),
    F2: FnMut(f32, f32) -> f32,
{
    let n = actors.len();
    if n == 0 {
        return 0;
    }

    // Pass 1: Party-reach aura propagation (Valor & Improved Energy Resistance)
    // and Affliction/Plague sapping + Force-effect sheet modifier settlement.
    for i in 0..n {
        let party = actors[i].party;
        let ax = actors[i].x;
        let ay = actors[i].y;

        let mut best_valor: u8 = if actors[i].valor_until > now_ms {
            actors[i].valor_level
        } else {
            0
        };
        let mut best_resist: u8 = if actors[i].resist_until > now_ms {
            actors[i].resist_level
        } else {
            0
        };

        if party != 0 {
            for j in 0..n {
                if actors[j].party != party || actors[j].hp <= 0 {
                    continue;
                }
                let dx = actors[j].x - ax;
                let dy = actors[j].y - ay;
                if dx * dx + dy * dy <= PARTY_REACH_SQ {
                    if actors[j].valor_until > now_ms && actors[j].valor_level > best_valor {
                        best_valor = actors[j].valor_level;
                    }
                    if actors[j].resist_until > now_ms && actors[j].resist_level >= 2 && actors[j].resist_level > best_resist {
                        best_resist = actors[j].resist_level;
                    }
                }
            }
        }

        let a = &mut actors[i];
        let mut abilities = a.base_abilities;
        let mut saves = [
            i32::from(a.base_saves[0]),
            i32::from(a.base_saves[1]),
            i32::from(a.base_saves[2]),
        ];
        let mut defence = i32::from(a.base_defence);
        let mut attack = i32::from(a.base_attack);

        // Protect (Aura, Shield, Armor)
        if a.protect_until > now_ms && a.protect_level > 0 {
            let bonus = i32::from(PROTECT_BONUS[usize::from(a.protect_level.min(3)) - 1]);
            defence += bonus;
            saves[0] += bonus;
            saves[1] += bonus;
            saves[2] += bonus;
        }

        // Speed (Burst, Knight, Master)
        let mut extra_attacks = 0;
        if a.speed_until > now_ms && a.speed_level > 0 {
            let idx = usize::from(a.speed_level.min(3)) - 1;
            defence += i32::from(SPEED_DEFENCE[idx]);
            extra_attacks += SPEED_ATTACKS[idx];
        }

        // Valor (Force, Knight, Master)
        if best_valor > 0 {
            let v_bonus = VALOR_BONUS[usize::from(best_valor.min(3)) - 1];
            saves[0] += i32::from(v_bonus);
            saves[1] += i32::from(v_bonus);
            saves[2] += i32::from(v_bonus);
            abilities[0] = abilities[0].saturating_add(v_bonus);
            abilities[1] = abilities[1].saturating_add(v_bonus);
            abilities[2] = abilities[2].saturating_add(v_bonus);
        }

        // Poison immunity: Knight/Master Valor or Improved Energy Resistance
        let poison_immune = best_valor >= 2 || best_resist >= 2 || (a.flags & FLAG_DROID != 0);
        a.poison_immune = u8::from(poison_immune);

        // Slow / Affliction / Plague (`Effects::sap`)
        let slow_lvl = if a.slow_until > now_ms && !poison_immune {
            a.slow_level
        } else {
            0
        };
        if slow_lvl < 2 {
            a.sapped_lost = 0;
            a.sapped_next_ms = 0;
        } else {
            let at = usize::from((slow_lvl - 2).min(1));
            let most = SAP_MOST[at];
            let every = u64::from(SAP_EVERY_MS[at]);
            if a.sapped_next_ms == 0 {
                a.sapped_next_ms = now_ms;
            }
            while a.sapped_next_ms <= now_ms && a.sapped_lost < most {
                a.sapped_lost += 1;
                a.sapped_next_ms += every;
            }
        }
        if a.sapped_lost > 0 {
            for idx in 0..3 {
                abilities[idx] = abilities[idx].saturating_sub(a.sapped_lost).max(1);
            }
        }
        if slow_lvl == 1 {
            defence -= i32::from(SLOW_PENALTY);
            saves[1] -= i32::from(SLOW_PENALTY);
            attack -= i32::from(SLOW_PENALTY);
        }

        // `constitution_moved`: CON modifier delta * level
        let base_con_mod = ability_mod(a.base_abilities[2]);
        let now_con_mod = ability_mod(abilities[2]);
        let con_gained = (now_con_mod - base_con_mod) * i32::from(a.level.max(1));
        a.effective_max_hp = (i32::from(a.max_hp) + con_gained).clamp(1, i32::from(u16::MAX)) as u16;

        // Effective movement scale (Affliction/Plague slows to 0.5x; Speed scales movement)
        a.move_scale = if slow_lvl >= 2 {
            SLOWED_SPEED
        } else if a.speed_until > now_ms && a.speed_level > 0 {
            1.4
        } else {
            1.0
        };

        // Dex modifier to defence & Reflex, Str modifier to melee attack, Wis/Cha to Force DC
        let str_mod = ability_mod(abilities[0]);
        let dex_mod = ability_mod(abilities[1]);
        a.effective_defence = defence + dex_mod;
        a.effective_attack = attack + i32::from(a.bab) + str_mod;
        a.effective_saves = [
            saves[0] + now_con_mod,
            saves[1] + dex_mod,
            saves[2] + ability_mod(abilities[4]),
        ];
        a.effective_extra_attacks = extra_attacks;
    }

    // Pass 2: Movement steering using host-imported `collision::trig`, Whirlwind Force check,
    // and weapon/damage-resistance resolution emitting DamageEvents.
    let mut emitted = 0usize;
    for i in 0..n {
        if actors[i].hp <= 0 {
            continue;
        }
        let tgt_idx = (actors[i].target_idx as usize) % n;
        let tx = actors[tgt_idx].x;
        let ty = actors[tgt_idx].y;
        let dx = tx - actors[i].x;
        let dy = ty - actors[i].y;

        // Turn toward target using host `atan2_deg`, move using host `sin_cos_deg`.
        if actors[i].held_until <= now_ms {
            let desired_yaw = atan2_deg(dy, dx);
            let mut diff = desired_yaw - actors[i].yaw_deg;
            while diff > 180.0 {
                diff -= 360.0;
            }
            while diff <= -180.0 {
                diff += 360.0;
            }
            let step_turn = diff.clamp(-3.0, 3.0);
            actors[i].yaw_deg += step_turn;
            if actors[i].yaw_deg >= 360.0 {
                actors[i].yaw_deg -= 360.0;
            } else if actors[i].yaw_deg < 0.0 {
                actors[i].yaw_deg += 360.0;
            }

            let (sy, cy) = sin_cos_deg(actors[i].yaw_deg);
            let wish = 180.0 * actors[i].move_scale;
            let dist_sq = dx * dx + dy * dy;
            if dist_sq > (2.0 / UNIT) * (2.0 / UNIT) {
                actors[i].vx = wish * cy;
                actors[i].vy = wish * sy;
            } else {
                actors[i].vx *= 0.8;
                actors[i].vy *= 0.8;
            }
            actors[i].x = (actors[i].x + actors[i].vx * DT_SEC).clamp(-ARENA_LIMIT_UNITS, ARENA_LIMIT_UNITS);
            actors[i].y = (actors[i].y + actors[i].vy * DT_SEC).clamp(-ARENA_LIMIT_UNITS, ARENA_LIMIT_UNITS);
        }

        // Whirlwind periodic Force tick (every 125 ticks if attacker has whirlwind_active)
        if actors[i].whirlwind_active != 0
            && (tick % 125) == ((i as u32) % 125)
            && tgt_idx != i
            && actors[tgt_idx].hp > 0
            && (actors[tgt_idx].flags & FLAG_PLOT == 0)
        {
            let d2 = dx * dx + dy * dy;
            if d2 <= WHIRLWIND_RANGE_SQ {
                let wis_mod = ability_mod(actors[i].base_abilities[4]);
                let cha_mod = ability_mod(actors[i].base_abilities[5]);
                let focus_dc = FORCE_FOCUS_DC[usize::from(actors[i].force_focus_tier.min(3))];
                let dc = FORCE_DC_BASE + i32::from(actors[i].level) + wis_mod + cha_mod + focus_dc;
                let roll = (splitmix32(tick ^ (i as u32).wrapping_mul(7919)) % 20) as i32 + 1;
                let reflex_total = roll + actors[tgt_idx].effective_saves[1];
                if roll == 1 || (roll != 20 && reflex_total < dc) {
                    actors[tgt_idx].held_until = now_ms + 1500;
                    let dmg_pts = (u16::from(actors[i].level) / WHIRLWIND_DIVISOR).max(WHIRLWIND_LEAST);
                    if emitted < emit_events.len() {
                        emit_events[emitted] = DamageEvent {
                            attacker_id: actors[i].id,
                            target_id: actors[tgt_idx].id,
                            raw_centi: i32::from(dmg_pts) * 100,
                            final_centi: i32::from(dmg_pts) * 100,
                            damage_type: TYPE_BLUDGEONING,
                            is_force: 1,
                            bypass_guards: 1,
                            cancelled: 0,
                        };
                        emitted += 1;
                    }
                }
            }
        }

        // Weapon attack cadence & KJK margin + Guards + extra_attack_damage resolution
        if actors[i].attack_cd_ms > 0 {
            actors[i].attack_cd_ms = (actors[i].attack_cd_ms - DT_MS as i32).max(0);
        } else if tgt_idx != i
            && actors[tgt_idx].hp > 0
            && actors[i].held_until <= now_ms
            && (actors[tgt_idx].flags & FLAG_PLOT == 0)
        {
            let d2 = dx * dx + dy * dy;
            if d2 <= (4.0 / UNIT) * (4.0 / UNIT) {
                actors[i].attack_cd_ms = actors[i].weapon_cadence_ms as i32;
                let seed = splitmix32(tick.wrapping_mul(2654435761) ^ actors[i].id);
                let mut roll = i64::from(actors[i].weapon_bonus)
                    + i64::from(ability_mod(actors[i].base_abilities[0]));
                let die = i64::from(actors[i].weapon_die.max(1));
                for d in 0..actors[i].weapon_dice {
                    let v = i64::from(splitmix32(seed ^ u32::from(d)) % (die as u32)) + 1;
                    roll += v;
                }
                roll = roll.max(1);
                let d20 = (splitmix32(seed ^ 0x5555) % 20) as i64 + 1;
                let mult = if d20 >= 19 {
                    i64::from(actors[i].weapon_crit_mult.max(1))
                } else {
                    1
                };
                let whole = roll * mult;

                // Apply target Guards + Energy Resistance (RESIST=15 on cold/elec/fire/sonic)
                let mut eff_resist = actors[tgt_idx].guards_resist;
                if actors[tgt_idx].resist_until > now_ms && actors[tgt_idx].resist_level > 0 {
                    for &r in &RESIST_TYPES {
                        eff_resist[r] = eff_resist[r].max(RESIST);
                    }
                }
                let dmg_row = guards_weakest(
                    &actors[tgt_idx].guards_immunity,
                    &eff_resist,
                    actors[i].weapon_damage_types,
                    whole,
                );
                let hurt = dmg_row.map_or(whole, |r| {
                    guards_take(&actors[tgt_idx].guards_immunity, &eff_resist, r, whole)
                });
                let p = margin(actors[i].effective_attack, actors[tgt_idx].effective_defence);
                let centi = hurt * 100 * p / 1000;
                let paced = centi.saturating_mul(pace_factor(actors[i].weapon_cadence_ms)) / 1000;
                let scaled = extra_attack_damage(
                    i32::try_from(paced.max(DAMAGE_LEAST)).unwrap_or(i32::MAX),
                    actors[i].effective_extra_attacks,
                );
                let dmg_type = dmg_row.map_or(TYPE_ENERGY, |r| r as u8);

                actors[i].last_damage_centi = scaled;
                actors[i].last_damage_type = dmg_type;

                if emitted < emit_events.len() {
                    emit_events[emitted] = DamageEvent {
                        attacker_id: actors[i].id,
                        target_id: actors[tgt_idx].id,
                        raw_centi: scaled,
                        final_centi: scaled,
                        damage_type: dmg_type,
                        is_force: 0,
                        bypass_guards: 0,
                        cancelled: 0,
                    };
                    emitted += 1;
                }
            }
        }
    }

    emitted
}

/// Applies finalized damage events to `actors` (respecting `FLAG_PLOT` and `FLAG_MIN_ONE_HP`).
pub fn apply_damage_events(actors: &mut [ActorCombat], events: &[DamageEvent]) {
    let n = actors.len();
    for ev in events {
        if ev.cancelled != 0 || ev.final_centi <= 0 {
            continue;
        }
        // Lookup by id (actors are created with ids 0..n, fallback scan if reordered)
        let target_opt = if (ev.target_id as usize) < n && actors[ev.target_id as usize].id == ev.target_id {
            Some(&mut actors[ev.target_id as usize])
        } else {
            actors.iter_mut().find(|a| a.id == ev.target_id)
        };
        if let Some(target) = target_opt {
            if target.flags & FLAG_PLOT != 0 {
                continue;
            }
            let mut dmg = ev.final_centi;
            if target.flags & FLAG_MIN_ONE_HP != 0 {
                dmg = dmg.min(target.hp.saturating_sub(100).max(0));
            }
            target.hp = target.hp.saturating_sub(dmg);
        }
    }
}
