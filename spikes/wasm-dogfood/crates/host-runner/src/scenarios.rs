use kjk_abi::{
    ActorCombat, BleedEntry, CrushedEntry, DAMAGE_TYPES, FLAG_DROID, FLAG_HOSTILE,
    FLAG_MIN_ONE_HP, TYPE_BLUDGEONING, TYPE_ENERGY, UNIT,
};

pub fn make_actors(n: usize) -> Vec<ActorCombat> {
    (0..n)
        .map(|i| {
            let party = if i % 4 == 0 { 1 } else { 0 };
            let is_droid = (i % 7 == 3) && party == 0;
            let mut flags = FLAG_MIN_ONE_HP;
            if is_droid {
                flags |= FLAG_DROID;
            }
            if party == 0 {
                flags |= FLAG_HOSTILE;
            }
            let mut guards_immunity = [0i8; DAMAGE_TYPES];
            let mut guards_resist = [0u8; DAMAGE_TYPES];
            if i % 3 == 0 {
                guards_resist[0] = 5;
                guards_resist[12] = 10;
            }
            if i % 5 == 2 {
                guards_immunity[7] = 25; // electrical immunity
                guards_immunity[8] = -25; // fire vulnerability
            }

            // Place actors in clusters within melee & Force reach (~3-15m apart).
            let x = (((i % 8) as f32) - 3.5) * (2.5 / UNIT);
            let y = (((i / 8) as f32) - 2.0) * (2.5 / UNIT);

            ActorCombat {
                id: i as u32,
                target_idx: ((i + 1) % n) as u32,
                x,
                y,
                vx: 0.0,
                vy: 0.0,
                yaw_deg: (i as f32 * 23.5) % 360.0,
                move_scale: 1.0,
                hp: 15_000 + (i as i32 % 5) * 2_000, // 150..230 HP in centi
                fp: 12_000,
                max_hp: 150 + (i as u16 % 5) * 20,
                effective_max_hp: 150 + (i as u16 % 5) * 20,
                party,
                race: if is_droid { 5 } else { 6 },
                level: 8 + (i as u8 % 10),
                flags,
                base_abilities: [
                    14 + (i as u8 % 6), // STR
                    12 + (i as u8 % 6), // DEX
                    14 + (i as u8 % 4), // CON
                    10,
                    14 + (i as u8 % 4), // WIS
                    12 + (i as u8 % 4), // CHA
                ],
                base_saves: [4, 5, 4],
                base_defence: 14 + (i as i8 % 4),
                base_attack: 3,
                bab: 8 + (i as i8 % 6),
                force_focus_tier: (i as u8) % 4,
                guards_immunity,
                guards_resist,
                speed_level: if i % 2 == 0 { ((i / 2) % 3 + 1) as u8 } else { 0 },
                protect_level: if i % 3 == 0 { ((i / 3) % 3 + 1) as u8 } else { 0 },
                absorb_level: 0,
                valor_level: if party == 1 && i == 0 { 3 } else { 0 },
                resist_level: if party == 1 && i == 4 { 2 } else if i % 6 == 1 { 1 } else { 0 },
                slow_level: if party == 0 && i % 5 == 0 {
                    3 // Plague
                } else if party == 0 && i % 5 == 1 {
                    2 // Affliction
                } else if party == 0 && i % 5 == 2 {
                    1 // Slow
                } else {
                    0
                },
                sapped_lost: 0,
                poison_immune: 0,
                whirlwind_active: u8::from(i % 6 == 0),
                weapon_dice: 2,
                weapon_die: 8,
                weapon_bonus: 3,
                weapon_crit_mult: 2,
                weapon_damage_types: if i % 2 == 0 {
                    1 << TYPE_ENERGY
                } else {
                    1 << TYPE_BLUDGEONING
                },
                weapon_cadence_ms: 600,
                speed_until: if i % 2 == 0 { 30_000 } else { 0 },
                protect_until: if i % 3 == 0 { 30_000 } else { 0 },
                absorb_until: 0,
                valor_until: if party == 1 && i == 0 { 20_000 } else { 0 },
                resist_until: if (party == 1 && i == 4) || (i % 6 == 1) {
                    120_000
                } else {
                    0
                },
                slow_until: if party == 0 && i % 5 <= 2 { 30_000 } else { 0 },
                sapped_next_ms: 0,
                held_until: 0,
                attack_cd_ms: (i as i32 * 40) % 600,
                effective_defence: 0,
                effective_attack: 0,
                effective_saves: [0; 3],
                effective_extra_attacks: 0,
                last_damage_centi: 0,
                last_damage_type: 0,
                _pad: [0; 5],
            }
        })
        .collect()
}

pub fn as_bytes<T: Copy>(slice: &[T]) -> &[u8] {
    unsafe {
        core::slice::from_raw_parts(
            slice.as_ptr() as *const u8,
            core::mem::size_of_val(slice),
        )
    }
}

pub fn digest_actors(actors: &[ActorCombat]) -> [u8; 32] {
    *blake3::hash(as_bytes(actors)).as_bytes()
}

pub fn digest_crushed(entries: &[CrushedEntry]) -> [u8; 32] {
    *blake3::hash(as_bytes(entries)).as_bytes()
}

pub fn digest_bleed(entries: &[BleedEntry]) -> [u8; 32] {
    *blake3::hash(as_bytes(entries)).as_bytes()
}

pub fn digest_world(
    tick: u32,
    core: &[u8; 32],
    crushed: &[u8; 32],
    bleed: &[u8; 32],
) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(&tick.to_le_bytes());
    hasher.update(core);
    hasher.update(crushed);
    hasher.update(bleed);
    *hasher.finalize().as_bytes()
}

pub fn hex_short(digest: &[u8; 32]) -> String {
    digest[..8].iter().map(|b| format!("{b:02x}")).collect()
}

pub fn hex_full(digest: &[u8; 32]) -> String {
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn median_p95_us(samples: &mut [f64]) -> (f64, f64) {
    samples.sort_by(|a, b| a.total_cmp(b));
    let n = samples.len();
    let median = if n % 2 == 1 {
        samples[n / 2]
    } else {
        0.5 * (samples[n / 2 - 1] + samples[n / 2])
    };
    let p95_idx = ((n as f64) * 0.95).ceil() as usize;
    let p95 = samples[p95_idx.min(n - 1)];
    (median, p95)
}
