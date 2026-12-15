//! The combat parity fixes of `PARITY-FIXES.md` (R2, R8, R10, R12, R14,
//! R15, R16, R19 and R20), each checked against the behaviour of the
//! original K1 that its section describes.

/// Prints each probe's finding and fails when any probe failed or fewer
/// than `at_least` ran.
fn probed<N: AsRef<str>>(what: &str, checks: &[(N, Result<String, String>)], at_least: usize) {
    for (name, result) in checks {
        let name = name.as_ref();
        match result {
            Ok(detail) => println!("ok   {name}: {detail}"),
            Err(detail) => println!("FAIL {name}: {detail}"),
        }
    }
    let failed: Vec<&str> = checks
        .iter()
        .filter(|(_, result)| result.is_err())
        .map(|(name, _)| name.as_ref())
        .collect();
    assert!(checks.len() >= at_least, "{what} probes went missing");
    assert!(failed.is_empty(), "{what} probes failed: {failed:?}");
}

/// R8, R12 and R19. While a conversation stops the world in the Classic
/// mode, a scene's gunner fires every bolt of its clip, and the last bolt
/// strikes. A fighter in a scene uses the talent that its own generic combat
/// script picks.
#[test]
fn scene_fights_under_classic_ground_movement() {
    probed("scene", &sim::scene_probes::parity_combat(), 2);
}

/// R2 and R16. The word "miss" floats over the target only when the
/// player's own melee attack does not hit. Nothing floats when an enemy
/// misses the player, when two other characters duel, when the player's
/// blaster shot misses, or when a lightsaber blocks in the action combat.
/// Needs `--features rig`, because the view's code is in the game's library.
#[test]
fn miss_floats_only_for_the_players_melee() {
    #[cfg(not(feature = "rig"))]
    println!("miss_floats_only_for_the_players_melee skipped: run with --features rig");
    #[cfg(feature = "rig")]
    probed("miss", &kjk_game::floaty_view::miss_probes(), 8);
}

/// R20. In the Classic mode, each shot of a blaster round plays its shot
/// sound as its bolt leaves the gun. Each bolt that does not hit plays its
/// impact sound where its flight ends. Needs `--features rig`, because the
/// view's code is in the game's library.
#[test]
fn classic_blaster_rounds_sound_each_shot() {
    #[cfg(not(feature = "rig"))]
    println!("classic_blaster_rounds_sound_each_shot skipped: run with --features rig");
    #[cfg(feature = "rig")]
    probed("blaster exchange", &kjk_game::exchange_shot_probes(), 4);
}

/// R10. A Classic run with the plain soldier on a module stage plays K1's
/// own level-1 soldier, made by quick creation. The soldier knows every
/// feat that K1 grants a level-1 soldier, knows neither Lightsaber
/// Proficiency nor Jedi Defense, and has no item. Needs `--features rig`,
/// because the choice is in the launcher. The check of the made soldier
/// also needs K1 installed, and is skipped without it.
#[test]
fn classic_runs_start_as_k1_soldier() {
    #[cfg(not(feature = "rig"))]
    println!("classic_runs_start_as_k1_soldier skipped: run with --features rig");
    #[cfg(feature = "rig")]
    probed("classic start", &kjk::probes::classic_start(), 1);
}

#[cfg(all(feature = "wasm", feature = "script-mods"))]
use crate::classic_mock;

/// R15 and the door delay. The Classic mod's Enemy Sighted and Mine Sighted
/// pauses, run in the built mod against the mock host.
#[cfg(all(feature = "wasm", feature = "script-mods"))]
mod sighted {
    use super::classic_mock::*;

    const PLAYER: u32 = 1;
    /// A companion that no player controls.
    const COMPANION: u32 = 4;
    /// A second player's character in co-op.
    const SECOND_PLAYER: u32 = 5;

    /// A party walking with the Classic mode on and the Enemy Sighted
    /// pause turned on. The player character stands at the origin, and
    /// enemies stand along the x axis.
    struct Walk {
        guest: SimGuest,
        host: MockSimHost,
        now: u64,
        /// The reasons of every pause the mod asked for, in order.
        pauses: Vec<u16>,
    }

    impl Walk {
        fn new(art: &BuiltArtifacts) -> Walk {
            let mut host = MockSimHost::new();
            host.settings.insert(
                "autopause_enemy_sighted".into(),
                SimSettingValue::Bool(true),
            );
            host.actors
                .insert(PLAYER, fighter(PLAYER, true, [0.0; 3], melee_weapon(false)));
            Walk {
                guest: load_sim_guest(art),
                host,
                now: 1000,
                pauses: Vec::new(),
            }
        }

        /// Turns the mode on. Enemies placed before this count as seen.
        fn start(&mut self) {
            self.host.activate_mode(&mut self.guest, K1, self.now);
        }

        /// Puts the hostile character `id` at `x` metres on the x axis.
        fn enemy(&mut self, id: u32, x: f32) {
            self.host
                .actors
                .insert(id, fighter(id, false, [x, 0.0, 0.0], melee_weapon(false)));
        }

        /// Puts a party member at `x` metres. `player` says whether a
        /// player controls it.
        fn member(&mut self, id: u32, x: f32, player: bool) {
            let mut actor = fighter(id, true, [x, 0.0, 0.0], melee_weapon(false));
            if !player {
                actor.side &= !combatant_flags::PLAYER_CONTROLLED;
            }
            self.host.actors.insert(id, actor);
        }

        /// Moves the character `id` 200 m away, out of everyone's sight.
        fn away(&mut self, id: u32) {
            self.host.actors.get_mut(&id).unwrap().summary.pos_m = [200.0, 0.0, 0.0];
        }

        /// Sets the character's combat bit.
        fn fighting(&mut self, id: u32, on: bool) {
            let actor = self.host.actors.get_mut(&id).unwrap();
            if on {
                actor.side |= combatant_flags::IN_COMBAT;
            } else {
                actor.side &= !combatant_flags::IN_COMBAT;
            }
        }

        /// Sets whether the player character is in a conversation that
        /// leaves the world running.
        fn talking(&mut self, on: bool) {
            let actor = self.host.actors.get_mut(&PLAYER).unwrap();
            if on {
                actor.summary.actor_flags |= actor_flags::IN_CONVERSATION;
            } else {
                actor.summary.actor_flags &= !actor_flags::IN_CONVERSATION;
            }
        }

        /// Lets `ms` pass and runs one step with the context `flags`.
        fn step_with(&mut self, ms: u64, flags: u32) {
            self.now += ms;
            self.host.tick_with(&mut self.guest, K1, self.now, flags, 8);
            self.collect();
        }

        /// Lets `ms` pass and runs one step.
        fn step(&mut self, ms: u64) {
            self.step_with(ms, 0);
        }

        /// A player opens a door on the next step.
        fn door(&mut self) {
            self.step_with(8, combat_ctx_flags::DOOR_USED);
        }

        /// A conversation that stops the world starts and ends between two
        /// steps. The host runs no step while it lasts.
        fn conversation(&mut self, ms: u64) {
            self.host.conversations += 1;
            self.step(ms);
        }

        /// The view reports a hostile mine.
        fn mine(&mut self) {
            self.host.action_at(
                &mut self.guest,
                self.now,
                PLAYER,
                NO_ID,
                TAG_MINE_SIGHTED,
                &77u32.to_le_bytes(),
            );
            self.collect();
        }

        fn collect(&mut self) {
            let asked = self
                .host
                .pauses()
                .into_iter()
                .filter(|p| p.flags & mod_abi::sim_v7::pause_flags::RESUME == 0)
                .map(|p| p.reason_tag);
            self.pauses.extend(asked);
            self.host.cmds.clear();
        }
    }

    const ENEMY: u16 = 1;
    const MINE: u16 = 3;

    /// Each case: what it shows, what happens, and the pauses the mod must
    /// ask for, in order.
    type Case = (&'static str, fn(&mut Walk), &'static [u16]);

    const CASES: &[Case] = &[
        (
            "an enemy comes into view of the player character, who is out of combat",
            |w| {
                w.start();
                w.enemy(2, 10.0);
                w.step(8);
                w.step(8);
            },
            &[ENEMY],
        ),
        (
            "a new enemy comes into view while the player character is in combat",
            |w| {
                w.fighting(PLAYER, true);
                w.start();
                w.enemy(2, 10.0);
                w.step(8);
            },
            &[],
        ),
        (
            "a second enemy comes into view while the first is still in view",
            |w| {
                w.start();
                w.enemy(2, 10.0);
                w.step(8);
                w.enemy(3, 12.0);
                w.step(8);
            },
            &[ENEMY],
        ),
        (
            "a new enemy pauses the game only after none was in view for 10 seconds",
            |w| {
                w.start();
                w.enemy(2, 10.0);
                w.step(8);
                w.away(2);
                w.step(8);
                // 9 seconds after the last sighting: no pause.
                w.enemy(3, 10.0);
                w.step(9_000);
                w.away(3);
                w.step(8);
                // 10 seconds after the last sighting: the memory ends.
                w.step(9_992);
                w.enemy(4, 10.0);
                w.step(8);
            },
            &[ENEMY, ENEMY],
        ),
        (
            "the player character leaves combat, and a new enemy then comes into view",
            |w| {
                w.fighting(PLAYER, true);
                w.start();
                w.enemy(2, 10.0);
                w.step(8);
                w.fighting(PLAYER, false);
                w.away(2);
                w.step(8);
                w.enemy(3, 10.0);
                w.step(8);
            },
            &[ENEMY],
        ),
        (
            "a companion leaves combat while no enemy is in view",
            |w| {
                w.member(COMPANION, 2.0, false);
                w.fighting(COMPANION, true);
                w.start();
                w.enemy(2, 10.0);
                w.step(8);
                w.away(2);
                w.step(8);
                w.fighting(COMPANION, false);
                w.step(8);
                w.enemy(3, 10.0);
                w.step(8);
            },
            &[ENEMY, ENEMY],
        ),
        (
            "a conversation starts and ends while an enemy is in view",
            |w| {
                w.start();
                w.enemy(2, 10.0);
                w.step(8);
                w.conversation(4_000);
                w.step(8);
            },
            &[ENEMY, ENEMY],
        ),
        (
            "a conversation that leaves the world running starts while an enemy is in view",
            |w| {
                w.start();
                w.enemy(2, 10.0);
                w.step(8);
                w.talking(true);
                w.step(8);
                w.step(8);
                w.talking(false);
                w.step(8);
                w.step(8);
            },
            &[ENEMY, ENEMY],
        ),
        (
            "only a companion that no player controls can see the enemy",
            |w| {
                w.member(COMPANION, 60.0, false);
                w.start();
                w.enemy(2, 70.0);
                w.step(8);
            },
            &[],
        ),
        (
            "a wall blocks the player character's line of sight",
            |w| {
                w.host.los = false;
                w.start();
                w.enemy(2, 10.0);
                w.step(8);
            },
            &[],
        ),
        (
            "an enemy at 25 m pauses the game",
            |w| {
                w.start();
                w.enemy(2, 25.0);
                w.step(8);
            },
            &[ENEMY],
        ),
        (
            "an enemy at 31 m does not pause the game",
            |w| {
                w.start();
                w.enemy(2, 31.0);
                w.step(8);
            },
            &[],
        ),
        (
            "turning the mode on with an enemy in view does not pause the game",
            |w| {
                w.enemy(2, 10.0);
                w.start();
                w.step(8);
            },
            &[],
        ),
        (
            "no check runs while the game is paused",
            |w| {
                w.start();
                w.enemy(2, 10.0);
                w.now += 8;
                w.host.tick_with(&mut w.guest, K1, w.now, 0, 0);
                w.collect();
            },
            &[],
        ),
        (
            "in co-op, a second player's character sees an enemy while out of combat",
            |w| {
                w.member(SECOND_PLAYER, 60.0, true);
                w.start();
                w.enemy(2, 70.0);
                w.step(8);
            },
            &[ENEMY],
        ),
        (
            "in co-op, one player's character in combat does not stop the other's pause",
            |w| {
                w.member(SECOND_PLAYER, 2.0, true);
                w.fighting(PLAYER, true);
                w.start();
                w.enemy(2, 10.0);
                w.step(8);
            },
            &[ENEMY],
        ),
        (
            "an enemy seen within 5 seconds of a door action pauses the game 1 second later",
            |w| {
                w.start();
                w.door();
                w.step(4_000);
                w.enemy(2, 10.0);
                w.step(8);
                assert!(w.pauses.is_empty(), "the pause fired before its second");
                w.step(500);
                assert!(w.pauses.is_empty(), "the pause fired before its second");
                w.step(500);
                w.step(8);
            },
            &[ENEMY],
        ),
        (
            "an enemy seen more than 5 seconds after a door action pauses the game at once",
            |w| {
                w.start();
                w.door();
                w.step(5_000);
                w.enemy(2, 10.0);
                w.step(8);
            },
            &[ENEMY],
        ),
        (
            "a held pause is dropped when the player character is in combat by then",
            |w| {
                w.start();
                w.door();
                w.enemy(2, 10.0);
                w.step(8);
                w.fighting(PLAYER, true);
                w.step(1_000);
                w.step(8);
            },
            &[],
        ),
        (
            "a dropped pause does not stop later pauses",
            |w| {
                w.start();
                w.door();
                w.enemy(2, 10.0);
                w.step(8);
                w.fighting(PLAYER, true);
                w.step(1_000);
                w.fighting(PLAYER, false);
                w.away(2);
                w.step(8);
                w.enemy(3, 10.0);
                w.step(8);
                w.mine();
            },
            &[ENEMY, MINE],
        ),
        (
            "a mine seen within 5 seconds of a door action pauses the game 1 second later",
            |w| {
                w.start();
                w.door();
                w.mine();
                w.mine();
                w.step(500);
                assert!(w.pauses.is_empty(), "the pause fired before its second");
                w.step(500);
            },
            &[MINE],
        ),
    ];

    #[test]
    fn enemy_sighted_table() {
        let Some(art) = built() else {
            println!("enemy_sighted_table skipped: the mod did not build");
            return;
        };
        let mut failed = Vec::new();
        for (name, run, expected) in CASES {
            let mut walk = Walk::new(art);
            run(&mut walk);
            if walk.pauses == *expected {
                println!("ok   {name}: {:?}", walk.pauses);
            } else {
                println!("FAIL {name}: asked {:?}, want {expected:?}", walk.pauses);
                failed.push(*name);
            }
        }
        assert!(failed.is_empty(), "Enemy Sighted cases failed: {failed:?}");
    }

    /// R2. The mod never sends the word "miss". It sends "Dodged",
    /// "Parried", "Immune" and "Deflected" only when the option
    /// `outcome_words` is on, and the Classic profile leaves it off.
    #[test]
    fn outcome_words_float_only_with_their_option() {
        let Some(art) = built() else {
            println!("outcome_words_float_only_with_their_option skipped: the mod did not build");
            return;
        };
        let words = [
            feedback_kind::DODGED,
            feedback_kind::PARRY,
            feedback_kind::IMMUNITY,
            feedback_kind::DEFLECT,
        ];
        // The first roll misses (a natural 1), and the second hits a
        // defender that is immune to the blow's damage.
        for (option, roll) in [(false, 0), (true, 0), (false, 9), (true, 9)] {
            let mut guest = load_sim_guest(art);
            let mut host = MockSimHost::new();
            host.settings
                .insert("outcome_words".into(), SimSettingValue::Bool(option));
            host.actors
                .insert(1, fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(false)));
            let mut def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false));
            def.sheet.damage_immunity_pct[0] = 100;
            host.actors.insert(2, def);
            host.set_rolls(&[roll, 0]);
            run_one_round(&mut guest, &mut host, K1, None, 1000);
            let kinds: Vec<u16> = host.feedbacks().iter().map(|f| f.feedback_kind).collect();
            println!("outcome_words {option}, roll {roll}: feedback kinds {kinds:?}");
            assert!(
                !kinds.contains(&feedback_kind::MISS),
                "the mod sent \"miss\""
            );
            if !option {
                assert!(
                    !kinds.iter().any(|k| words.contains(k)),
                    "an outcome word floated with the option off"
                );
            }
            if option && roll == 9 {
                assert!(
                    kinds.contains(&feedback_kind::IMMUNITY),
                    "\"Immune\" is missing"
                );
            }
        }
    }
}

/// R10 and R16. The Classic mod's K1 dice rules, run in the built mod
/// against the mock host. The attacker (id 1) has base attack 10 and every
/// ability at 10. Its target (id 2) has defence 10, unless a case says
/// otherwise.
#[cfg(all(feature = "wasm", feature = "script-mods"))]
mod dice {
    use super::classic_mock::*;
    use super::probed;
    use mod_abi::sim_v7::{ExtraDamageView, SimCmdDealCombatBlow, blow_flags};

    /// A change to the host, its two characters or what they see.
    type Setup = fn(&mut MockSimHost);

    fn attacker(host: &mut MockSimHost) -> &mut MockActor {
        host.actors.get_mut(&1).expect("the attacker")
    }

    fn target(host: &mut MockSimHost) -> &mut MockActor {
        host.actors.get_mut(&2).expect("the target")
    }

    /// Leaves the host as it is.
    fn unchanged(_: &mut MockSimHost) {}

    /// The blows the attacker deals in one round against the target, `x`
    /// metres away. `rolls` are the dice's raw numbers in the order the mod
    /// asks for them (a raw 9 on a d20 is a 10).
    fn round(
        game: u8,
        weapon: WeaponView,
        x: f32,
        rolls: &[u32],
        setup: Setup,
    ) -> Vec<SimCmdDealCombatBlow> {
        let art = built().expect("the Classic mod builds");
        let mut guest = load_sim_guest(art);
        let mut host = MockSimHost::new();
        host.actors.insert(1, fighter(1, true, [0.0; 3], weapon));
        host.actors
            .insert(2, fighter(2, false, [x, 0.0, 0.0], melee_weapon(false)));
        setup(&mut host);
        host.set_rolls(rolls);
        run_one_round(&mut guest, &mut host, game, None, 1000);
        host.blows()
            .into_iter()
            .filter(|b| b.attacker == 1)
            .collect()
    }

    /// The attacker's first blow of a round with a d20 of 10.
    fn first(
        game: u8,
        weapon: WeaponView,
        x: f32,
        setup: Setup,
    ) -> Result<SimCmdDealCombatBlow, String> {
        round(game, weapon, x, &[9, 0, 0, 0], setup)
            .first()
            .copied()
            .ok_or_else(|| "the attacker dealt no blow".to_string())
    }

    /// The difference that `change` makes to the attack bonus.
    fn bonus_change(game: u8, weapon: WeaponView, x: f32, change: Setup) -> Result<i32, String> {
        let changed = first(game, weapon, x, change)?.roll_bonus;
        let plain = first(game, weapon, x, unchanged)?.roll_bonus;
        Ok(i32::from(changed - plain))
    }

    /// The defence the target has against the attacker's first blow.
    fn defence(game: u8, setup: Setup) -> Result<i32, String> {
        Ok(first(game, melee_weapon(false), 1.0, setup)?
            .target_dc
            .into())
    }

    fn expect(what: &str, got: i32, want: i32) -> Result<String, String> {
        if got == want {
            Ok(format!("{what} is {got}"))
        } else {
            Err(format!("{what} is {got}, want {want}"))
        }
    }

    fn critical(blows: &[SimCmdDealCombatBlow]) -> Result<i32, String> {
        let blow = blows.first().ok_or("the attacker dealt no blow")?;
        Ok(i32::from(blow.flags & blow_flags::CRIT_CONFIRMED != 0))
    }

    fn damage(blows: &[SimCmdDealCombatBlow], index: usize) -> Result<i32, String> {
        blows
            .get(index)
            .map(|blow| blow.damage)
            .ok_or_else(|| format!("the attacker dealt no blow {index}"))
    }

    fn stun_baton() -> WeaponView {
        WeaponView {
            delivery: 2,
            ..melee_weapon(false)
        }
    }

    fn six_sided() -> WeaponView {
        WeaponView {
            die: 6,
            ..melee_weapon(false)
        }
    }

    fn flanked(host: &mut MockSimHost) {
        attacker(host).sheet.flanking_allies = 2;
    }

    fn dueling(host: &mut MockSimHost) {
        attacker(host).sheet.dueling_rank = 3;
    }

    /// The target's defence of 14 holds a Dexterity bonus of 4.
    fn nimble(host: &mut MockSimHost) {
        target(host).sheet.defense = 14;
        target(host).sheet.defense_dex = 4;
    }

    /// The target's defence of 8 holds a Dexterity penalty of 2.
    fn clumsy(host: &mut MockSimHost) {
        target(host).sheet.defense = 8;
        target(host).sheet.defense_dex = -2;
    }

    fn unseen(host: &mut MockSimHost) {
        host.unseen.insert((2, 1));
    }

    fn in_stealth(host: &mut MockSimHost) {
        unseen(host);
        attacker(host).sheet.sheet_flags |= sheet_flags::STEALTH_ACTIVE;
    }

    fn strong(host: &mut MockSimHost) {
        attacker(host).sheet.ability_mods[0] = 4;
    }

    /// The attacker has two dice of sneak attack. The target, east of the
    /// attacker, faces west towards it.
    fn sneaky(host: &mut MockSimHost) {
        attacker(host).sheet.sneak_attack_dice = 2;
        target(host).summary.yaw_deg = 180.0;
    }

    /// The target faces north, 90 degrees off the attacker.
    fn looks_away(host: &mut MockSimHost) {
        sneaky(host);
        target(host).summary.yaw_deg = 90.0;
    }

    fn sneak_immune(host: &mut MockSimHost) {
        target(host).sheet.immunity_mask |= 1 << 30;
    }

    /// Whether the attacker's first blow in a round of `weapon` at `x`
    /// metres is a sneak attack (1) or not (0).
    fn sneak(weapon: WeaponView, x: f32, setup: Setup) -> Result<i32, String> {
        let blow = first(K1, weapon, x, setup)?;
        Ok(i32::from(blow.flags & blow_flags::SNEAK_APPLIED != 0))
    }

    #[test]
    fn k1_dice_table() {
        let Some(_) = built() else {
            println!("k1_dice_table skipped: the mod did not build");
            return;
        };
        let checks: Vec<(&str, Result<String, String>)> = vec![
            (
                "K1 has no flanking bonus",
                bonus_change(K1, melee_weapon(false), 1.0, flanked)
                    .and_then(|change| expect("two flanking allies' bonus", change, 0)),
            ),
            (
                "TSL has no flanking bonus",
                bonus_change(TSL, melee_weapon(false), 1.0, flanked)
                    .and_then(|change| expect("two flanking allies' bonus", change, 0)),
            ),
            (
                "a K1 blaster shot at 4.9 m gets +10 and one at 6 m does not",
                first(K1, blaster_weapon(), 4.9, unchanged).and_then(|near| {
                    let far = first(K1, blaster_weapon(), 6.0, unchanged)?;
                    expect(
                        "the close-range bonus",
                        (near.roll_bonus - far.roll_bonus).into(),
                        10,
                    )
                }),
            ),
            (
                "Dueling counts with a pistol in K1",
                bonus_change(K1, blaster_weapon(), 8.0, dueling)
                    .and_then(|change| expect("Master Dueling's bonus", change, 3)),
            ),
            (
                "Dueling counts with a one-handed blade in K1",
                bonus_change(K1, melee_weapon(false), 1.0, dueling)
                    .and_then(|change| expect("Master Dueling's bonus", change, 3)),
            ),
            (
                "Dueling does not count with a stun baton in K1",
                bonus_change(K1, stun_baton(), 1.0, dueling)
                    .and_then(|change| expect("Master Dueling's bonus", change, 0)),
            ),
            (
                "a confirmation roll of 1 confirms when 1 plus the attack bonus reaches the defence",
                critical(&round(
                    K1,
                    melee_weapon(false),
                    1.0,
                    &[19, 0, 0, 0],
                    unchanged,
                ))
                .and_then(|crit| expect("the critical hit", crit, 1)),
            ),
            (
                "a confirmation roll of 20 fails when 20 plus the attack bonus misses the defence",
                critical(&round(
                    K1,
                    melee_weapon(false),
                    1.0,
                    &[19, 19, 0, 0],
                    |host| {
                        target(host).sheet.defense = 40;
                    },
                ))
                .and_then(|crit| expect("the critical hit", crit, 0)),
            ),
            (
                "a critical hit rolls the weapon's dice once for each step of the multiplier",
                damage(&round(K1, six_sided(), 1.0, &[19, 19, 1, 4], unchanged), 0)
                    .and_then(|hurt| expect("the damage of 2 + 5 on a x2 critical", hurt, 7)),
            ),
            (
                "a K1 off-hand blow adds the full Strength modifier",
                damage(
                    &round(K1, melee_weapon(false), 1.0, &[], |host| {
                        strong(host);
                        attacker(host).sheet.weapons[1] = melee_weapon(false);
                    }),
                    1,
                )
                .and_then(|hurt| expect("the off-hand damage of 1 + 4", hurt, 5)),
            ),
            (
                "a K1 double weapon adds the Strength modifier once",
                damage(
                    &round(K1, melee_weapon(false), 1.0, &[], |host| {
                        strong(host);
                        attacker(host).sheet.weapons[0].weapon_flags |= weapon_flags::DOUBLE;
                    }),
                    0,
                )
                .and_then(|hurt| expect("the damage of 1 + 4", hurt, 5)),
            ),
            (
                "a K1 defender's Dexterity counts against an attacker it sees",
                defence(K1, nimble).and_then(|d| expect("the defence", d, 14)),
            ),
            (
                "a K1 defender's Dexterity does not count against an attacker it does not see",
                defence(K1, |host| {
                    nimble(host);
                    unseen(host);
                })
                .and_then(|d| expect("the defence", d, 10)),
            ),
            (
                "a K1 defender's negative Dexterity does not count against an unseen attacker",
                defence(K1, |host| {
                    clumsy(host);
                    unseen(host);
                })
                .and_then(|d| expect("the defence", d, 10)),
            ),
            (
                "a K1 defender's Dexterity bonus does not count against an attacker in stealth",
                defence(K1, |host| {
                    nimble(host);
                    in_stealth(host);
                })
                .and_then(|d| expect("the defence", d, 10)),
            ),
            (
                "a K1 defender's Dexterity penalty counts against an attacker in stealth",
                defence(K1, |host| {
                    clumsy(host);
                    in_stealth(host);
                })
                .and_then(|d| expect("the defence", d, 8)),
            ),
            (
                "a K1 attack from in front of a target that sees the attacker is no sneak attack",
                sneak(melee_weapon(false), 1.0, sneaky)
                    .and_then(|sneak| expect("the sneak attack", sneak, 0)),
            ),
            (
                "a K1 attack on a target that does not see the attacker is a sneak attack",
                sneak(melee_weapon(false), 1.0, |host| {
                    sneaky(host);
                    unseen(host);
                })
                .and_then(|sneak| expect("the sneak attack", sneak, 1)),
            ),
            (
                "a K1 attack from 90 degrees off the target's facing is a sneak attack",
                sneak(melee_weapon(false), 1.0, looks_away)
                    .and_then(|sneak| expect("the sneak attack", sneak, 1)),
            ),
            (
                "immunity stops a K1 sneak attack on a target that does not see the attacker",
                sneak(melee_weapon(false), 1.0, |host| {
                    sneaky(host);
                    unseen(host);
                    sneak_immune(host);
                })
                .and_then(|sneak| expect("the sneak attack", sneak, 0)),
            ),
            (
                "immunity does not stop a K1 sneak attack from off the target's facing",
                sneak(melee_weapon(false), 1.0, |host| {
                    looks_away(host);
                    sneak_immune(host);
                })
                .and_then(|sneak| expect("the sneak attack", sneak, 1)),
            ),
            (
                "a K1 ranged sneak attack off the target's facing reaches 10 m",
                sneak(blaster_weapon(), 9.0, looks_away).and_then(|near| {
                    let far = sneak(blaster_weapon(), 11.0, looks_away)?;
                    expect("the sneak attacks at 9 m and 11 m", near * 10 + far, 10)
                }),
            ),
            (
                "a TSL defender's Dexterity does not count against an attacker it does not see",
                defence(TSL, |host| {
                    nimble(host);
                    unseen(host);
                })
                .and_then(|d| expect("the defence", d, 10)),
            ),
        ];
        probed("K1 dice", &checks, 23);
    }

    /// A blade that deals 1 + 4 = 5 damage of the first damage type.
    fn five_damage() -> WeaponView {
        WeaponView {
            damage_bonus: 4,
            ..melee_weapon(false)
        }
    }

    /// A blaster that deals 1 + 4 = 5 energy damage.
    fn five_damage_bolt() -> WeaponView {
        WeaponView {
            damage_bonus: 4,
            ..blaster_weapon()
        }
    }

    /// The damage and the shield drain of the attacker's first blow, as
    /// `damage * 1000 + drain`.
    fn hurt(game: u8, weapon: WeaponView, x: f32, setup: Setup) -> Result<i32, String> {
        let blow = first(game, weapon, x, setup)?;
        Ok(blow.damage * 1000 + i32::from(blow.shield_drain))
    }

    /// The target wears an energy shield against the first damage type. The
    /// shield stops up to 300 points of each hit and has `left` points left
    /// in its pool.
    fn shielded(host: &mut MockSimHost, left: u16) {
        let t = target(host);
        t.summary.actor_flags |= actor_flags::SHIELD_ACTIVE;
        t.sheet.shield_damage_type_mask = 1;
        t.sheet.shield_resist = 300;
        t.sheet.shield_remaining = left;
    }

    /// The target is a party member.
    fn party_target(host: &mut MockSimHost) {
        target(host).summary.actor_flags |= actor_flags::IN_PARTY;
    }

    /// The game is on Easy, where the party takes half damage.
    fn easy(host: &mut MockSimHost) {
        party_target(host);
        host.difficulty = 0;
        host.damage_pct = [50, 100];
    }

    /// The target's defence of `defense` holds a dodge bonus of `dodge` from
    /// effects.
    fn dodging(host: &mut MockSimHost, defense: i16, dodge: i16) {
        target(host).sheet.defense = defense;
        target(host).sheet.defense_effects = dodge;
    }

    fn with_cc(host: &mut MockSimHost, flags: u32) {
        target(host).summary.cc_flags |= flags;
    }

    /// The target is a party member lying at 0 vitality.
    fn dying(host: &mut MockSimHost) {
        target(host).summary.actor_flags |= actor_flags::DOWNED;
    }

    /// R10 and R16. K1's damage steps, its difficulty, its dodge bonus and
    /// its own set of helpless conditions.
    #[test]
    fn k1_mitigation_and_defence_table() {
        let Some(_) = built() else {
            println!("k1_mitigation_and_defence_table skipped: the mod did not build");
            return;
        };
        let checks: Vec<(&str, Result<String, String>)> = vec![
            (
                "a K1 target with 50% immunity ignores 2 of 5 points, rounded down",
                hurt(K1, five_damage(), 1.0, |host| {
                    target(host).sheet.damage_immunity_pct[0] = 50;
                })
                .and_then(|d| expect("the damage and drain", d, 3000)),
            ),
            (
                "a K1 blade of two types meets the second type's immunity when the first has none",
                hurt(
                    K1,
                    WeaponView {
                        damage_types: 0b11,
                        ..five_damage()
                    },
                    1.0,
                    |host| {
                        target(host).sheet.damage_immunity_pct[1] = 50;
                    },
                )
                .and_then(|d| expect("the damage and drain", d, 3000)),
            ),
            (
                "a K1 shield blocks a whole hit and loses that many points",
                hurt(K1, five_damage(), 1.0, |host| shielded(host, 100))
                    .and_then(|d| expect("the damage and drain", d, 5)),
            ),
            (
                "a K1 shield with 3 points left blocks 3, and a flat resistance of 10 does not add to it",
                hurt(K1, five_damage(), 1.0, |host| {
                    shielded(host, 3);
                    target(host).sheet.damage_resist[0] = 10;
                })
                .and_then(|d| expect("the damage and drain", d, 2003)),
            ),
            (
                "Improved Toughness takes 2 points off a K1 blaster bolt",
                hurt(K1, five_damage_bolt(), 8.0, |host| {
                    target(host).feats.insert(123);
                })
                .and_then(|d| expect("the damage and drain", d, 3000)),
            ),
            (
                "K1 scales the damage that a party member takes once for the whole blow",
                hurt(
                    K1,
                    WeaponView {
                        extras: [
                            ExtraDamageView {
                                damage_type: 4,
                                bonus: 1,
                                ..ExtraDamageView::default()
                            },
                            ExtraDamageView::default(),
                            ExtraDamageView::default(),
                        ],
                        ..melee_weapon(false)
                    },
                    1.0,
                    |host| {
                        party_target(host);
                        host.damage_pct = [150, 100];
                    },
                )
                .and_then(|d| expect("the damage and drain of 2 x 150%", d, 3000)),
            ),
            (
                "an enemy's critical hit counts against a party member on Easy in K1",
                critical(&round(K1, melee_weapon(false), 1.0, &[19, 0, 0, 0], easy))
                    .and_then(|crit| expect("the critical hit", crit, 1)),
            ),
            (
                "an enemy's critical hit counts against a party member on Easy in TSL",
                critical(&round(TSL, melee_weapon(false), 1.0, &[19, 19, 0, 0], easy))
                    .and_then(|crit| expect("the critical hit", crit, 1)),
            ),
            (
                "a K1 dodge bonus counts against an attacker the defender sees",
                defence(K1, |host| dodging(host, 14, 4)).and_then(|d| expect("the defence", d, 14)),
            ),
            (
                "a K1 dodge bonus does not count against an attacker the defender does not see",
                defence(K1, |host| {
                    dodging(host, 14, 4);
                    unseen(host);
                })
                .and_then(|d| expect("the defence", d, 10)),
            ),
            (
                "a K1 dodge bonus does not count against an attacker in stealth",
                defence(K1, |host| {
                    dodging(host, 14, 4);
                    in_stealth(host);
                })
                .and_then(|d| expect("the defence", d, 10)),
            ),
            (
                "a K1 dodge bonus counts up to +10",
                defence(K1, |host| dodging(host, 22, 12))
                    .and_then(|d| expect("the defence", d, 20)),
            ),
            (
                "a K1 dodge penalty does not count against an attacker the defender does not see",
                defence(K1, |host| {
                    dodging(host, 6, -4);
                    unseen(host);
                })
                .and_then(|d| expect("the defence", d, 10)),
            ),
            (
                "a knocked-down K1 defender keeps its Dexterity bonus",
                defence(K1, |host| {
                    nimble(host);
                    with_cc(host, cc_flags::FLOORED);
                })
                .and_then(|d| expect("the defence", d, 14)),
            ),
            (
                "a confused K1 defender loses its Dexterity bonus and 4 more",
                defence(K1, |host| {
                    nimble(host);
                    with_cc(host, cc_flags::CONFUSED);
                })
                .and_then(|d| expect("the defence", d, 6)),
            ),
            (
                "a dying K1 party member loses its Dexterity bonus and 4 more",
                defence(K1, |host| {
                    nimble(host);
                    dying(host);
                })
                .and_then(|d| expect("the defence", d, 6)),
            ),
            (
                "a knocked-down TSL defender loses its Dexterity bonus and 4 more",
                defence(TSL, |host| {
                    nimble(host);
                    with_cc(host, cc_flags::FLOORED);
                })
                .and_then(|d| expect("the defence", d, 6)),
            ),
            (
                "a K1 attack on a knocked-down target that sees the attacker is no sneak attack",
                sneak(melee_weapon(false), 1.0, |host| {
                    sneaky(host);
                    with_cc(host, cc_flags::FLOORED);
                })
                .and_then(|sneak| expect("the sneak attack", sneak, 0)),
            ),
            (
                "a K1 attack on a confused target is a sneak attack",
                sneak(melee_weapon(false), 1.0, |host| {
                    sneaky(host);
                    with_cc(host, cc_flags::CONFUSED);
                })
                .and_then(|sneak| expect("the sneak attack", sneak, 1)),
            ),
            (
                "a K1 attack on a dying party member is a sneak attack",
                sneak(melee_weapon(false), 1.0, |host| {
                    sneaky(host);
                    dying(host);
                })
                .and_then(|sneak| expect("the sneak attack", sneak, 1)),
            ),
        ];
        probed("K1 mitigation and defence", &checks, 20);
    }
}
