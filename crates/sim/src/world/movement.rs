//! The step's moves: players held in conversations, then every actor
//! moved (`move_actors`).

use sim_world::craft::{Attached, CellPhysics, CraftBody, Helm};

use super::*;
use crate::walk::WalkerExt as _;

/// A player held in a conversation stands still and does nothing else:
/// its command keeps where it looks, its selections and its answer, its
/// yaw held where the body faces (a line's start turns it, S2).
///
/// A seat's body is held in the conversation it stands in (`Told::holding`,
/// R1), else, while a conversation is up that stops every player in the place
/// (`Told::stopping`), in that one: every seat's body then. A body watching
/// a pazaak match (`Tabled`, R9a) is held so too, turned to the table's
/// player, the match paused or
/// not: its table stays up with Leave (R39), and a fight that reaches it
/// ends its watching. A watching seat has no body, and keeps its command.
///
/// The pilot of a ship or a plane who talks lets go of the controls, and the
/// throttle stays where it was. The craft flies on under its flight assist. One
/// that follows an order goes on with the order.
pub(super) fn hold_talkers(
    (talking, tabled, level): (Res<Talking>, Res<Tabled>, Res<Static>),
    (mut inputs, mut seat_inputs): (ResMut<Inputs>, ResMut<sim_world::SeatInputs>),
    avatars: Query<(&Id, &Avatar, &Player, Option<&Attached>)>,
    crafts: Query<(&Id, &CraftBody), Without<Helm>>,
    others: Query<(&Id, Option<&Player>, Option<&Placed>)>,
    scripts: Res<scripts::Scripts>,
) {
    let watched = tabled.0.iter().any(|table| !table.watchers.is_empty());
    if talking.0.conversations.is_empty() && !watched {
        return;
    }
    let lent = lent(&scripts.state.party);
    let seats = scene::seat_bodies(
        avatars.iter().map(|(id, avatar, ..)| (avatar.0, id.0)),
        lent,
    );
    let stopping = talking.0.stopping(&seats);
    for (id, avatar, player, on) in &avatars {
        let acting = acting_body(avatar.0, id.0, lent);
        // A conversation with the companion it moves holds it too.
        let id = &match lent.filter(|_| avatar.0 == LEADER_SEAT) {
            Some(body)
                if talking
                    .0
                    .holding(script_ncs::vm::ObjectId(body.0))
                    .is_some() =>
            {
                Id(body)
            }
            _ => Id(id.0),
        };
        let own = talking.0.holding(script_ncs::vm::ObjectId(id.0.0));
        let table = tabled
            .0
            .iter()
            .find(|table| table.watchers.contains(&acting.0));
        let faced = match (own.or(stopping), table) {
            (Some(_), _) => None,
            (None, Some(table)) => Some(table.player),
            (None, None) => continue,
        };
        let Some(command) = inputs.0.get(avatar.0).copied() else {
            continue;
        };
        let table_player =
            faced.and_then(|faced| others.iter().find(|(other, ..)| other.0.0 == faced));
        let toward = table_player.and_then(|(_, body, placed)| match (body, placed) {
            (Some(body), _) => Some(body.0.origin),
            (None, Some(placed)) => Some(scale(placed.0, 1.0 / UNIT)),
            _ => None,
        });
        let from = player.0.origin;
        let yaw = toward
            .filter(|_| faced != Some(id.0.0))
            .map_or(player.0.view[1], |to| {
                math::atan2_deg(to[1] - from[1], to[0] - from[0])
            });
        let mut angles = command.angles;
        angles[1] = mind::looking(&player.0, 0.0, yaw).angles[1];
        let flown = on.filter(|on| on.slot.seat().is_some()).and_then(|on| {
            let (_, craft) = crafts.iter().find(|(id, _)| id.0 == on.parent)?;
            (level.0.vehicles().flies(craft)).then_some(craft.control.translate[0])
        });
        let held = Command {
            angles,
            forward: flown.unwrap_or(0),
            reply: command.reply,
            weapon: command.weapon,
            force: command.force,
            ..Command::default()
        };
        inputs.0.insert(avatar.0, held);
        seat_inputs.insert(avatar.0, held);
    }
}

/// What a seat's command may not ask for in the player restrict mode
/// (`SetPlayerRestrictMode`): attacks (and with them JA's kicks, specials
/// and saber throw), the Force buttons, the saber style, the item buttons
/// (grenades, medpacs, shields, stims). The stealth and mine buttons stay:
/// their own steps refuse them with the games' lines (`covert`, `traps`).
const RESTRICTED_BUTTONS: u16 = buttons::ATTACK
    | buttons::ALT_ATTACK
    | buttons::FORCE_GRIP
    | buttons::FORCE_POWER
    | buttons::FORCE_LIGHTNING
    | buttons::FORCE_DRAIN
    | buttons::SABER_STYLE
    | buttons::GRENADE
    | buttons::MEDPAC
    | buttons::SHIELD
    | buttons::STIM;

/// "You cannot equip or use any items while wearing an enviro-suit.": both
/// games' line for an action the player restrict mode refuses.
pub const SUITED: u32 = 42346;

/// The player restrict mode: what the games' envirosuit and space suit
/// sections set on entering (K1's Manaan sea floor and Leviathan space walk,
/// TSL's Peragus asteroid walk). Both executables then leave the player no
/// attack, no Force power, no combat feat, no change of weapons or of
/// equipment, no stealth, no mine, and only plot items to use (the
/// Manaan sea floor's sonic emitter). Each seat with a body keeps its look,
/// its walk and use, and loses the rest of its command: those buttons
/// (`RESTRICTED_BUTTONS`), [Aim] and the feat attack, and the up axis, so
/// JA's jump, crouch and roll, which KOTOR has none of, go too. Its weapon
/// goes away (`move_actors`). Its actions are refused by the scripts' step
/// (`seats::refused`).
/// Whether `module` is currently blacked out by a screen fade (actively
/// fading out or paused at full black waiting to fade in, excluding arrival
/// fade-ins so module-entry arrival scenes keep their input rules).
pub(super) fn screen_blacked_out(module: &Module, now_ms: u64) -> bool {
    module.world_fade_in != crate::snapshot::WorldFadeIn::AfterArrival
        && module.fade.is_some_and(|fade| fade.holds_black(now_ms))
}

#[allow(clippy::type_complexity)]
pub(super) fn restrict_seats(
    (module, clock, scripts, modes, held, remotes): (
        Res<Module>,
        Res<Clock>,
        Res<scripts::Scripts>,
        Res<super::modes::ActiveSimModes>,
        Res<scene::Held>,
        Res<remote::Remotes>,
    ),
    (mut inputs, mut seat_inputs): (ResMut<Inputs>, ResMut<sim_world::SeatInputs>),
    avatars: Query<&Avatar>,
    riders: Query<(&Id, Option<&Avatar>, &Attached)>,
) {
    let lent = lent(&scripts.state.party);
    let in_vehicles: Vec<Seat> = (riders.iter())
        .filter(|(.., on)| on.slot.seat().is_some())
        .filter_map(|(id, avatar, _)| keyed_by(avatar.map(|avatar| avatar.0), id.0, lent))
        .collect();
    // Strip buttons, holds, Force choice, roll and vertical axis replaced by
    // any active sim mode or ground-nav locomotion once at the top of the
    // step. A seat flying a remote droid steers the droid instead, so its
    // commands pass untouched. The commands of a player in a vehicle steer the
    // vehicle and fire its guns, and `craft_stages::vehicle_controls` strips what
    // is left for the character. A player who presses the use key can be on foot
    // later in this tick, so that command is stripped here.
    let strip_seats: Vec<Seat> = (inputs.0.iter())
        .filter(|(seat, command)| {
            command.buttons & buttons::USE != 0 || !in_vehicles.contains(seat)
        })
        .map(|(seat, _)| seat)
        .filter(|seat| !remotes.0.iter().any(|remote| remote.seat == *seat))
        .collect();
    for seat in strip_seats {
        if let Some(mut command) = inputs.0.get(seat).copied() {
            let before = command;
            super::modes::strip_command(&mut command, &modes, held.world);
            if command != before {
                inputs.0.insert(seat, command);
                seat_inputs.insert(seat, command);
            }
        }
    }
    let blacked_out = screen_blacked_out(&module, clock.time_ms);
    if !scripts.state.party.restrict && !blacked_out {
        return;
    }
    for avatar in &avatars {
        let Some(command) = inputs.0.get(avatar.0).copied() else {
            continue;
        };
        let mut restricted = Command {
            buttons: command.buttons & !RESTRICTED_BUTTONS,
            up: 0,
            ..command
        };
        restricted.drop_attacks();
        inputs.0.insert(avatar.0, restricted);
        seat_inputs.insert(avatar.0, restricted);
    }
}

/// The buttons whose press uses something other than a readied grenade: the
/// Force powers, the medpacs, the energy shields, the stims, stealth mode
/// and the mines. The action bar's other slots and the power wheel's other
/// entries hold these down.
const OTHER_USES: u16 = buttons::FORCE_GRIP
    | buttons::FORCE_POWER
    | buttons::FORCE_LIGHTNING
    | buttons::FORCE_DRAIN
    | buttons::MEDPAC
    | buttons::SHIELD
    | buttons::STIM
    | buttons::STEALTH
    | buttons::LAY_MINE;

/// The attack button and the weapon's other attack.
const ATTACKS: u16 = buttons::ATTACK | buttons::ALT_ATTACK;

/// The bodies whose holster key put a readied grenade away this step. The
/// key then leaves the weapon in its holster (`move_actors`), since the
/// player asked for it holstered.
#[derive(Resource, Default, Clone)]
pub(crate) struct GrenadeHolsterKeys(pub Vec<SimId>);

pub(crate) use sim_world::combat::items::stow_grenade;

/// Each seat's readied grenade (`items::Readied`), on the body its commands
/// act through. It runs before the moves, wherever the step runs, so a
/// client predicts the throws the host makes.
///
/// - `Action::Grenade` readies a grenade or puts it away. A grenade picked
///   for the grenade slot (`Action::PickItem`) is readied too.
/// - While a grenade is readied, the attack button is read as the grenade
///   button (`grenades::pull` charges and throws it), and the weapon's other
///   attack puts the grenade away. Neither reaches the weapon, and neither
///   do [Feat attack] and [Aim].
/// - The grenade is put away when the body goes down, when no seat acts
///   through it any more (the leader changed), while a conversation holds
///   the world or the player restrict mode is on, when its player switches
///   weapon sets or holsters, and when its player uses a Force power, a
///   feat attack or another item.
///
/// Readying a grenade holsters the weapon drawn, as the holster key does
/// (`Pack::redraw`). The firing step puts the grenade away after its throw
/// and when the body has no grenade left (`firing::fire`).
pub(super) fn ready_grenades(
    (module, clock): (Res<Module>, Res<Clock>),
    (mut inputs, mut seat_inputs, mut holster_keys): (
        ResMut<Inputs>,
        ResMut<sim_world::SeatInputs>,
        ResMut<GrenadeHolsterKeys>,
    ),
    (level, personas, scripts): (Res<Static>, Res<Personas>, Res<scripts::Scripts>),
    (held, remotes, modes): (
        Res<scene::Held>,
        Res<remote::Remotes>,
        Res<super::modes::ActiveSimModes>,
    ),
    mut bodies: Query<(&Id, Option<&Avatar>, Option<&Object>, &mut Fighting)>,
) {
    use crate::action::GrenadeOrder;
    use crate::combat::items::Readied;
    holster_keys.0.clear();
    if modes.replaced_now(crate::hooks::ModeCaps::ITEMS_COMBAT, held.world) {
        return;
    }
    let lent = lent(&scripts.state.party);
    let library = level.0.scripts();
    let blacked_out = screen_blacked_out(&module, clock.time_ms);
    // A seat flying the remote droid steers the droid, not its body.
    let flying = |seat: Seat| remotes.0.iter().any(|remote| remote.seat == seat);
    for (id, avatar, object, mut fighting) in &mut bodies {
        let fighter = &mut fighting.0;
        let seat = keyed_by(avatar.map(|avatar| avatar.0), id.0, lent);
        let Some((seat, mut command)) = seat
            .filter(|seat| !flying(*seat))
            .and_then(|seat| Some((seat, inputs.0.get(seat).copied()?)))
        else {
            stow_grenade(fighter, Readied::Off, true);
            continue;
        };
        let hands_locked = crate::script::body_hands_locked(
            library.map(|v| &**v),
            fighter.look,
            object.and_then(|object| object.facts.as_deref()),
            avatar.and_then(|avatar| crate::persona::of(&personas.0, avatar.0)),
        );
        let raw = command.buttons;
        let pressed = raw & !fighter.last_command.buttons;
        let mut ready = None;
        let mut away = !fighter.alive()
            || held.world
            || scripts.state.party.restrict
            || blacked_out
            || hands_locked
            || pressed & OTHER_USES != 0;
        // The player asked for the weapon holstered: it stays so.
        let mut keep_holstered = !fighter.alive();
        for (_, action) in inputs.0.actions().iter().filter(|(from, _)| *from == seat) {
            match action {
                Action::Grenade(GrenadeOrder::Toggle) => {
                    let on = ready.unwrap_or(fighter.pack.readied == Readied::On);
                    ready = Some(!on);
                }
                Action::PickItem { row }
                    if crate::combat::items::use_of(*row)
                        == Some(crate::combat::items::Use::Grenade) =>
                {
                    ready = Some(true);
                }
                Action::Holster => {
                    away = true;
                    keep_holstered = true;
                }
                Action::Grenade(GrenadeOrder::PutAway)
                | Action::SwitchWeapons
                | Action::Feat { .. }
                | Action::Cast { .. } => away = true,
                _ => {}
            }
        }
        if fighter.pack.readied == Readied::On && raw & buttons::ALT_ATTACK != 0 {
            away = true;
        }
        let readied = match (ready, away) {
            (_, true) | (Some(false), false) => match fighter.pack.readied {
                Readied::Off => Readied::Off,
                _ => Readied::Stowing,
            },
            (Some(true), false) => Readied::On,
            (None, false) => fighter.pack.readied,
        };
        let was = fighter.pack.readied;
        if readied != Readied::On && was == Readied::On {
            // A holster key that put the grenade away draws nothing
            // (`move_actors`).
            if keep_holstered && fighter.alive() {
                holster_keys.0.push(id.0);
            }
            stow_grenade(fighter, readied, keep_holstered);
        } else if readied == Readied::On && was != Readied::On {
            // The weapon drawn goes to its holster while the grenade is in
            // hand, and comes out again after it (`stow_grenade`).
            fighter.pack.redraw = !fighter.weapon_away(clock.time_ms);
            if fighter.pack.redraw {
                fighter.sheath = Sheath::Holstering;
            }
        }
        fighter.pack.readied = match readied {
            Readied::Stowing if raw & ATTACKS == 0 => Readied::Off,
            other => other,
        };
        if fighter.pack.readied == Readied::Off {
            continue;
        }
        // No attack reaches the weapon, nor [Feat attack] or [Aim], which
        // would raise the holstered gun while the grenade is in hand.
        command.drop_attacks();
        if fighter.pack.readied == Readied::On && raw & buttons::ATTACK != 0 {
            command.buttons |= buttons::GRENADE;
        }
        inputs.0.insert(seat, command);
        seat_inputs.insert(seat, command);
    }
}

/// What pulls at `body` in a cell with `physics` besides the gravity of the rulebook, in units
/// per second squared.
fn pull_on(
    physics: &CellPhysics,
    body: &motion::MotionState,
    book: &rules::RuleBook,
) -> math::Vec3 {
    let place = body.origin.map(|part| f64::from(part) * f64::from(UNIT));
    let moving = (place, scale(body.velocity, UNIT));
    let full = book.movement.air.gravity * UNIT;
    let most = book.space.insides.most_push_m_s2;
    let pull = physics.pull_on_people(moving, full, most);
    pull.map_or([0.0; 3], |pull| scale(pull, 1.0 / UNIT))
}

/// Characters in order, each moved by its command through move_body: players
/// in seat order, then creatures in id order (`command_for`). Doors stand as
/// their states have them, and every living character is a body others
/// run into, moved before the next character's move (as JA links each
/// client after its move). With friendly fire off, a party member a
/// conversation holds or a script walks passes through the party's other
/// members. A character stuck against another for long enough walks
/// through it until the two have parted (`jams`). The dead and the downed
/// meet only the level and what play made (`lying`).
///
/// Each character's move runs its weapon step too (`motion::Arms`): its
/// weapon changes, knockdowns and saber moves, whose checks see the other
/// living characters as they stand when it moves, and whose synced rolls
/// (JA's time-seeded synced roll) come from a hash of the tick
/// and the character (`SimRng::new` as the hash), so no one's rolls depend
/// on who else moved.
///
/// Predicting, a creature that is dead or farther than `PREDICT_NEAR` from
/// every player keeps its state: nothing it does there can meet a player
/// before the next authority snapshot corrects it, and its moves are most
/// of what re-stepping costs (the authority moves everyone).
#[allow(clippy::type_complexity)]
pub(super) fn move_actors(
    (module, clock, physics, slow): (
        Res<Module>,
        Res<Clock>,
        Res<CellPhysics>,
        Res<super::paces::Slow>,
    ),
    (inputs, grenade_keys, hooks, saber_move_hooks, mut mod_components, modes): (
        Res<Inputs>,
        Res<GrenadeHolsterKeys>,
        Res<crate::hooks::Hooks>,
        Res<sim_world::SaberMoveHooks>,
        ResMut<crate::components::ModComponentTables>,
        Res<super::modes::ActiveSimModes>,
    ),
    level: Res<Static>,
    (
        mut bumped,
        mut sent,
        mut move_meter,
        mut force_leaps,
        mut link_crossings,
        mut active_exchanges,
        mut exchange_buf,
        mut facing_goals,
    ): (
        ResMut<Bumped>,
        ResMut<TorsoSent>,
        ResMut<scripts::MoveMeter>,
        ResMut<super::ground_nav::ActiveForceLeaps>,
        ResMut<super::ground_nav::ActiveLinkCrossings>,
        ResMut<super::ground_nav::ActiveCombatExchanges>,
        ResMut<super::sim_v7::ModCombatExchangeBuffer>,
        ResMut<super::sim_v7::ModFacingGoals>,
    ),
    (driven, scripts, held, talking, fight, made_faces, personas, rules, rulebook): (
        Res<Driven>,
        Res<scripts::Scripts>,
        Res<scene::Held>,
        Res<Talking>,
        Res<InCombat>,
        Res<MadeFaces>,
        Res<Personas>,
        Res<super::Rules>,
        Res<super::RuleBookRes>,
    ),
    (objects, made, crafts): (
        Query<&Object>,
        Query<(&Id, &Object, &Placed), Without<Player>>,
        Query<(&Id, &sim_world::craft::CraftBody)>,
    ),
    // Who sits in a vehicle does not walk, and nobody bumps into them. The
    // vehicle takes them along (`craft_stages::attach`).
    mut actors: Query<
        (
            &Id,
            Option<&Avatar>,
            Option<&Object>,
            Option<&PlayerSheet>,
            &mut Player,
            &mut Fighting,
        ),
        Without<sim_world::craft::Attached>,
    >,
) {
    let rulebook: &rules::RuleBook = &rulebook.0;
    let states = door_states(&level.0, &objects);
    let lent = lent(&scripts.state.party);
    sent.0 = actors
        .iter()
        .map(|(id, .., player, _)| (id.0, player.0.torso.anim))
        .collect();
    let mut actors: Vec<_> = actors.iter_mut().collect();
    actors.sort_by_key(|(id, avatar, ..)| (avatar.is_none(), avatar.map(|a| a.0), id.0));
    // The living a move meets: everyone, or all but the party, or all but
    // the companions (a body a seat's player moves stays solid, `world::played`).
    let living = |passes: Passes| {
        let mut bodies: Vec<Body> = actors
            .iter()
            .filter(|(id, avatar, .., fighting)| {
                fighting.0.alive()
                    && match passes {
                        Passes::None => true,
                        Passes::Party => !in_party(*avatar, &fighting.0),
                        Passes::Companions => {
                            !in_party(*avatar, &fighting.0) || super::played(id.0, *avatar, lent)
                        }
                    }
            })
            .map(|(id, _, object, _, player, _)| blocking(id.0, &player.0, *object, rulebook))
            .collect();
        bodies.sort_by_key(|body| body.entity);
        bodies
    };
    // What the rest's moves meet, and what the party's do; both meet what
    // play made.
    let placed = level.0.placed().len();
    let mut props: Vec<Body> = made
        .iter()
        .flat_map(|(id, object, at)| made_bodies(id.0, object, at.0, placed, rulebook))
        .collect();
    // A battle in space can have hundreds of crafts and nobody on foot.
    if !actors.is_empty() {
        props.extend(super::craft_stages::hull_bodies(
            level.0.vehicles(),
            crafts.iter(),
        ));
    }
    let ridden = super::craft_mounts::ridden(level.0.vehicles(), crafts.iter());
    props.sort_by_key(|body| body.entity);
    // Where each one stands, for a body inside its footprint (made on top
    // of it: Calo Nord's rubble falls where he surrenders), whose edge
    // cells hold nothing inside.
    let footprints: Vec<Footprint> = made
        .iter()
        .filter_map(|(id, object, at)| made_footprint(id.0, object, at.0, placed))
        .collect();
    let (mut everyone, mut outside, mut beside_players) = (
        living(Passes::None),
        living(Passes::Party),
        living(Passes::Companions),
    );
    for bodies in [&mut everyone, &mut outside, &mut beside_players] {
        bodies.extend(props.iter().copied());
        bodies.sort_by_key(|body| body.entity);
    }
    // How far the way is clear for each body that a script's push has just
    // begun to slide back under Classic movement (`slide`). Everyone still
    // stands where the push found them, so the order of the bodies does not
    // matter.
    if modes.ground_nav() {
        for (id, _, _, _, player, _) in &mut actors {
            if !slide::unmeasured(&player.0) {
                continue;
            }
            let mine = body_with(id.0, &player.0, None, rulebook);
            let mut inside = clear_of(&met_as(&mine, false), &everyone);
            // A vehicle that ran somebody over still touches them, and it does not stop
            // their way out from under it.
            let is_on = |body: &Body| {
                (crafts.iter()).any(|(craft, _)| craft.0.0 | BODY == body.entity)
                    && (0..3).all(|axis| {
                        body.min[axis] < mine.max[axis] && mine.min[axis] < body.max[axis]
                    })
            };
            if !crafts.is_empty() && inside.bodies.iter().any(is_on) {
                inside.bodies.to_mut().retain(|body| !is_on(body));
            }
            level.0.with(states.as_deref(), |world| {
                let masked = motion::walker_world_with_rules(
                    world,
                    level.0.nav().is_some(),
                    player.0.origin,
                    player.0.maxs_z,
                    rulebook,
                );
                let world = Bodies::new(&masked, &inside.bodies).skipping(id.0.0 | BODY);
                slide::measure(&level.0, &world, &mut player.0, rulebook);
            });
        }
    }
    // What the dead's moves meet: what play made alone. A corpse passes
    // through bodies (JA's `PmoveSingle` takes `CONTENTS_BODY` out of the
    // mask of one with no health left), so the living walking through it
    // do not shove it along: a Sith thug's on Korriban, run through by the
    // player, was pushed 7 m and its remains stood far from where it fell.
    let lying = &props;
    let mut others: Vec<motion::Other> = actors
        .iter()
        .filter(|(.., fighting)| fighting.0.alive())
        .map(|(id, _, _, _, player, _)| motion::Other {
            entity: id.0.0 | BODY,
            legs: player.0.legs.anim,
        })
        .collect();
    others.sort_by_key(|other| other.entity);
    // Each living character's eye, by id: a creature's swings aim at its
    // enemy's.
    let mut eyes: Vec<(SimId, [f32; 3])> = actors
        .iter()
        .filter(|(.., fighting)| fighting.0.alive())
        .map(|(id, _, _, _, player, _)| (id.0, crate::combat::mind::eye(&player.0)))
        .collect();
    eyes.sort_by_key(|(id, _)| *id);
    let players: Vec<[f32; 3]> = actors
        .iter()
        .filter(|(_, avatar, ..)| avatar.is_some())
        .map(|(.., player, _)| player.0.origin)
        .collect();
    // The bodies the seats' players move, by entity (`world::played`).
    let played: Vec<u32> = actors
        .iter()
        .filter(|(id, avatar, ..)| super::played(id.0, *avatar, lent))
        .map(|(id, ..)| id.0.0 | BODY)
        .collect();
    // Who KOTOR's walkers push aside rather than bump into (`walk::Met`),
    // by id: a creature idle (nothing queued, `Mind::queued`; no walk, no
    // animation playing now, a scene's clip played out counting as none
    // (Mission, after her scene in Javyar's Cantina, was never pushed aside
    // and the Vulkars leaving bumped into her until they gave up), out of a
    // fight and of conversations; not a player
    // nor the party's, nor one that never moves (`Body::immobile`: Telos's
    // hidden turret in Slusk's office was pushed 0.9 m into the way out)),
    // with its side; and everyone's personal space, and whether a walk not
    // given up carries it (`walk::Met::walks`). All of it is in the snapshot,
    // so a client predicts the pushes the authority makes.
    let mut pushable: Vec<(SimId, Option<Side>, f32, bool, bool, Option<SimId>)> = actors
        .iter()
        .filter(|(.., fighting)| fighting.0.alive())
        .map(|(id, avatar, object, sheet, player, fighting)| {
            let fighter = &fighting.0;
            let who = id.0.0;
            let active_yield = fighter
                .mind
                .yield_step
                .filter(|ys| clock.time_ms < ys.until_ms);
            let idle = avatar.is_none()
                && object.is_some()
                && !in_party(*avatar, fighter)
                && fighter.mind.walker.is_none()
                && active_yield.is_none()
                && fighter.mind.task == crate::combat::ai::Task::Idle
                && !fighter
                    .acting
                    .is_some_and(|acting| acting.playing(clock.time_ms))
                && fighter.combat_until <= clock.time_ms
                && !fighter.mind.queued
                && talking.0.holding(script_ncs::vm::ObjectId(who)).is_none()
                && !object
                    .and_then(|object| object.facts.as_ref()?.body)
                    .is_some_and(|body| body.immobile());
            let side = idle.then(|| side_of(id.0, *avatar, fighter, &sheet_of(*sheet, *object)));
            let walks = fighter.mind.walker.is_some_and(|walker| !walker.stuck());
            let still = fighter.mind.walker.is_none()
                && active_yield.is_none()
                && player.0.velocity == [0.0; 3];
            (
                id.0,
                side,
                personal_space(*object),
                walks,
                still,
                active_yield.map(|ys| ys.by),
            )
        })
        .collect();
    pushable.sort_by_key(|(id, ..)| *id);
    // Who walks through whom (`jams`), and each living character's side,
    // by id: two characters fighting each other never walk through each
    // other, nor two of the party dueling (friendly fire on).
    let mut jams = Jams::of(
        actors
            .iter()
            .map(|(id, .., player, _)| (id.0.0 | BODY, &player.0.jam)),
    );
    let mut sides: Vec<(SimId, Side)> = actors
        .iter()
        .filter(|(.., fighting)| fighting.0.alive())
        .map(|(id, avatar, object, sheet, _, fighting)| {
            let side = side_of(id.0, *avatar, &fighting.0, &sheet_of(*sheet, *object));
            (id.0, side)
        })
        .collect();
    sides.sort_by_key(|(id, _)| *id);
    let duels = level.0.friendly_fire != FriendlyFire::Off;
    let walkers_push = (level.0.script_module()).is_none_or(|module| pushes_aside(module));
    let standing = level.0.standing(&scripts.state.reputation);
    let side = |who: SimId| {
        sides
            .binary_search_by_key(&who, |(id, _)| *id)
            .ok()
            .map(|at| sides[at].1)
    };
    // The party's bodies playing by KOTOR's rules now (`scene::Held::scene`),
    // standing, by id: those `spaced` keeps apart.
    let mut scene_party: Vec<Spaced> = actors
        .iter()
        .filter(|(id, avatar, .., player, fighting)| {
            fighting.0.alive()
                && in_party(*avatar, &fighting.0)
                && fighting.0.mind.walker.is_none()
                && !slide::sliding(&player.0)
                && !driven.0.contains(&id.0)
                && held.scene(&talking.0, id.0)
        })
        .map(|(id, avatar, object, _, player, _)| Spaced {
            id: id.0,
            at: player.0.origin,
            space: personal_space(*object),
            seat: avatar.is_some(),
        })
        .collect();
    scene_party.sort_by_key(|spaced| spaced.id);
    let mut walker_pushes: Vec<(SimId, SimId, [f32; 3])> = Vec::new();
    let mut spaced_pushes: Vec<(SimId, [f32; 3])> = Vec::new();
    let predicting = clock.reason == StepReason::Predict;
    // While a conversation holds the world (S3) a body walking a route
    // moves on KOTOR's walker (`walk::kotor_step`), at its
    // `creaturespeed.2da` rates: a seat's body at the player's.
    let scene_held = &*held;
    let held = held.world;
    // The bodies the seats move, which walk at the `PLAYER` row's rates.
    let seat_bodies = scene::seat_bodies(
        actors
            .iter()
            .filter_map(|(id, avatar, ..)| avatar.map(|avatar| (avatar.0, id.0))),
        lent,
    );
    let table = move_rates(&level.0);
    // Each object's state by its placement, for the doors KOTOR's walker
    // meets.
    let object_states: std::collections::BTreeMap<u32, crate::snapshot::ObjectState> = objects
        .iter()
        .map(|object| (object.index, object.state))
        .collect();
    let object_state = |index: u32| {
        object_states
            .get(&index)
            .copied()
            .unwrap_or(crate::snapshot::ObjectState::GONE)
    };
    bumped.0.clear();
    let stage_plugins = level.0.stage_plugins();
    let action_motion =
        sim_world::combat_stages(&stage_plugins).find_map(|plugin| plugin.action_motion());
    let _ = &mut move_meter;
    for (id, avatar, object, sheet, player, fighting) in actors.iter_mut() {
        let (id, avatar, object, sheet) = (*id, *avatar, *object, *sheet);
        let Some(clock) = slow.clock(id.0, &clock) else {
            continue;
        };
        let placed_object = object;
        let ridden = super::craft_mounts::ridden_as(&ridden, id.0);
        if predicting && avatar.is_none() {
            // Who rides it is not among the players on foot.
            let near = ridden.is_some()
                || players.iter().any(|at| {
                    let d = math::sub(*at, player.0.origin);
                    d[0] * d[0] + d[1] * d[1] + d[2] * d[2] <= PREDICT_NEAR * PREDICT_NEAR
                });
            if !fighting.0.alive() || !near {
                continue;
            }
        }
        let unmanned_leader = lent.is_some() && avatar.is_some_and(|a| a.0 == LEADER_SEAT);
        let guest_steered = avatar.is_some_and(|a| a.0 != LEADER_SEAT)
            && object.is_some()
            && fighting.0.mind.steered;
        let scripted = driven.0.contains(&id.0)
            || (predicting
                && fighting.0.mind.moving
                && (lent == Some(id.0)
                    || guest_steered
                    || (avatar.is_some() && object.is_none() && !unmanned_leader)));
        // A scene's attacker whose blow begins (`CutsceneAttack`) plays it
        // at once, up from a knockdown (a script's push): KOTOR's attack
        // takes over from what its body played, as its move does
        // [verify: the K1 exe's attack action on a pushed creature].
        let begins = |strike: &crate::script::effects::Strike| {
            strike.by.0 == id.0.0
                && (strike.starts_ms()..=strike.starts_ms() + 2 * u64::from(clock.msec))
                    .contains(&clock.time_ms)
        };
        if fighting.0.saber.floored()
            && fighting.0.alive()
            && scripts.state.strikes.iter().any(begins)
        {
            fighting.0.saber.stand_up();
        }
        // The companion leading takes its player's commands; the player's
        // own body goes by its mind meanwhile (`minds`).
        let leads = lent
            .filter(|body| *body == id.0)
            .map(|_| Avatar(LEADER_SEAT));
        let keyed = keyed_by(avatar.map(|avatar| avatar.0), id.0, lent);
        let plays = keyed.is_some();
        // A creature that a player rides goes where the player steers it, and
        // not where its mind or a script wants.
        if ridden.is_some() {
            super::craft_mounts::reins(&mut fighting.0);
        }
        let seat = keyed.filter(|_| !scripted).map(Avatar);
        let seat = seat.as_ref();
        // A script's lit saber is one act: `SetOverrideLightsaberState`
        // powers it once and holds nothing. The game decides again from the
        // next fight (`SetCombatState`), and the party's goes out once no
        // conversation has it.
        let member = in_party(avatar, &fighting.0);
        let fights = (member && fight.0)
            || fighting.0.target.is_some()
            || fighting.0.combat_until > clock.time_ms;
        let talk_pending = scripts.state.has_pending_talk();
        if fighting.0.sheath == Sheath::Lit
            && (fights || (member && !scene_held.talks(&talking.0, id.0) && !talk_pending))
        {
            fighting.0.sheath = Sheath::Fight;
        }
        // A party member in a conversation, with no fight of its own nor a
        // script's blow to deal.
        let in_talk = member
            && fighting.0.target.is_none()
            && !fighting.0.faking(clock.time_ms)
            && scene_held.scene(&talking.0, id.0)
            && !scripts
                .state
                .strikes
                .iter()
                .any(|strike| strike.by.0 == id.0.0);
        let restricted = scripts.state.party.restrict || screen_blacked_out(&module, clock.time_ms);
        let classic_combat = modes.replaced_now(crate::hooks::ModeCaps::COMBAT_ACTION, held);
        // Classic combat follows the combat state rather than manual real-time
        // draw or holster overrides. Heal any stale manual sheath on running
        // steps after a mode switch or save load, leaving scripted overrides
        // and restricted suit holstering alone.
        if classic_combat
            && !restricted
            && modes.transitions.is_empty()
            && matches!(
                fighting.0.sheath,
                Sheath::Drawn | Sheath::Holstered | Sheath::Holstering
            )
        {
            fighting.0.sheath = Sheath::Fight;
        }
        // Its seat's draw or holster key puts its weapon away when it is out
        // (`Sheath::Holstering`) and draws it when it is away
        // (`Sheath::Drawn`). Its weapon step plays either. The key draws
        // nothing in a conversation or in the player restrict mode, nor when
        // it put a readied grenade away (`ready_grenades`).
        let mut drew = false;
        if !classic_combat
            && let Some(seat) = seat
            && fighting.0.alive()
            && !grenade_keys.0.contains(&id.0)
            && inputs.0.actions().contains(&(seat.0, Action::Holster))
        {
            if !fighting.0.weapon_away(clock.time_ms) {
                fighting.0.sheath = Sheath::Holstering;
            } else if !in_talk && !restricted {
                fighting.0.sheath = Sheath::Drawn;
                drew = true;
            }
        }
        // A seat that keeps its weapon out (`holds::KEEP_OUT`, held by the
        // player's view in first and third person alike): a weapon the game's
        // rule has out stays out as one its player drew does. The holster key
        // still puts it away, and it is not drawn again until the key or a
        // fight draws it.
        let keeps_out = seat.is_some_and(|seat| {
            (inputs.0.get(seat.0))
                .is_some_and(|command| command.holds & crate::input::holds::KEEP_OUT != 0)
        });
        if keeps_out
            && !in_talk
            && !restricted
            && fighting.0.alive()
            && fighting.0.sheath == Sheath::Fight
            && !fighting.0.weapon_away(clock.time_ms)
        {
            fighting.0.sheath = Sheath::Drawn;
        }
        // In a conversation such a party member puts its weapon away and
        // stands in the conversation's pose: a blade to its sheath
        // (`weapon::sheathes`), and any weapon still out, a blaster or a
        // blade drawn by a blow of the last seconds (`COMBAT_MS`), as the
        // game puts it away once a fight is over: the conversation ends the
        // fight's timers. Its sheath stays the game's rule
        // (`Sheath::Fight`), not its player's holster, so a fight that starts
        // as the conversation ends draws the weapon again as it would on
        // `main`.
        let at_rest = in_talk && matches!(fighting.0.sheath, Sheath::Fight | Sheath::Drawn);
        if at_rest && fighting.0.sheath == Sheath::Drawn {
            fighting.0.sheath = Sheath::Fight;
        }
        if at_rest && fighting.0.alive() && !fighting.0.weapon_away(clock.time_ms) {
            let now = clock.time_ms;
            fighting.0.combat_until = fighting.0.combat_until.min(now);
            fighting.0.saber.out_until = fighting.0.saber.out_until.min(now);
        }
        // The player restrict mode (`restricted`: the envirosuit's and the
        // space suit's) puts a seat's weapon away and keeps it there, as
        // KOTOR draws none while its player can neither attack nor change
        // weapons. A script's lit saber stays a script's.
        if restricted
            && avatar.or(leads.as_ref()).is_some()
            && fighting.0.alive()
            && matches!(fighting.0.sheath, Sheath::Fight | Sheath::Drawn)
        {
            fighting.0.sheath = Sheath::Holstering;
        }
        // A weapon a player drew goes back to the game's rule once no seat's
        // keys act through its body (`seat`): a companion its player no longer
        // leads, the first seat's own character while a companion leads, a
        // guest's body after the guest left, a player a script walks.
        if seat.is_none() && fighting.0.sheath == Sheath::Drawn {
            fighting.0.sheath = Sheath::Fight;
        }
        // A route its mind walks: a creature's, a player's a script walks, a
        // guest's companion while its mind steers it, the companion leading
        // a script walks. Its command is the walker's, which the snapshot
        // carries, so a client predicting steps it as the authority does.
        let routed = fighting.0.mind.walker.is_some()
            && (seat.is_none()
                || fighting.0.mind.steered
                || leads.is_some()
                || (avatar.is_some() && object.is_none()));
        // Its `creaturespeed.2da` rates (`walk::rates`): a seat's body's the
        // table's `PLAYER` row. Its player's own walk, and any in stealth
        // mode, goes at its appearance's `driveanimwalk` (a companion's by
        // its template, a player's by its persona), as K1's executable
        // drives it; a script's walk of it, not in stealth, at the row's
        // walk, as K1 walks every creature a script moves.
        let seat_body = seat_bodies.contains(&script_ncs::vm::ObjectId(id.0.0));
        let driven = !routed || fighting.0.covert.stealth;
        // A disguise (a script's `EffectDisguise`, else a worn item's) moves
        // its wearer at its own body's rates, a player's too, as both
        // executables set a disguised creature's rate from the disguise's
        // `moverate`: K1's envirosuit and space suit walk `VSLOW`.
        let disguise = (fighting.0.effects.disguise(clock.time_ms))
            .or_else(|| sheet_of(sheet, object).gear.disguise)
            .and_then(|appearance| disguise_rates(&level.0, appearance, driven));
        let own_body = object
            .and_then(|object| object.facts.as_ref())
            .and_then(|facts| facts.body.as_ref());
        let appearance = own_body.map(|body| body.appearance).or_else(|| {
            avatar
                .and_then(|avatar| crate::persona::of(&personas.0, avatar.0))
                .map(|persona| persona.appearance)
        });
        // The effects are in the speed of a ridden creature already, and the step applies them
        // again.
        let ridden_rate = ridden.map(|ridden| {
            let times = super::ground_nav::kotor_speed_multiplier(
                &fighting.0,
                &player.0,
                clock.time_ms,
                rulebook,
            );
            ridden.speed.abs() / math::fmax(times, f32::MIN_POSITIVE)
        });
        let rates = || {
            if let Some(rate) = ridden_rate {
                return Some((rate, rate));
            }
            if disguise.is_some() {
                return disguise;
            }
            let drive_walk = appearance
                .filter(|_| driven)
                .and_then(|appearance| drive_walk(&level.0, appearance));
            walk::rates(own_body, seat_body || object.is_none(), drive_walk, table)
        };
        let ps = &player.0;
        // Sync walker's active link crossing into `ActiveLinkCrossings` on
        // authority before deciding whether KOTOR's walker runs (MASTER-PLAN
        // section 0 item 5). Client prediction reads `ActiveLinkCrossings`
        // directly from the restored snapshot.
        if !predicting {
            if let Some(walker) = fighting.0.mind.walker.as_ref() {
                if let Some(crossing) = walker.link {
                    link_crossings.0.insert(id.0.0, crossing);
                } else if seat.is_none() || !modes.ground_nav() {
                    link_crossings.0.remove(&id.0.0);
                }
            } else if seat.is_none() || !modes.ground_nav() {
                link_crossings.0.remove(&id.0.0);
            }
        }
        let mut active_link = link_crossings
            .0
            .get(&id.0.0)
            .copied()
            .filter(|c| c.phase != walk::LinkPhase::Approach);
        // A player's routed target-walk in `GroundNav` mode (`target_view`,
        // D3/D7/D27) requests crossing a specific validated link via
        // `Action::CrossLink`. Manual WASD never emits this action.
        if active_link.is_none()
            && modes.ground_nav()
            && let Some(seat_av) = seat
            && !held
            && !in_talk
            && fighting.0.alive()
            && !fighting.0.force.stunned(clock.time_ms)
            && !fighting.0.saber.floored()
            && !fighting.0.is_held()
            && ps.flags & motion::motion_flags::KNOCKBACK_HOLD == 0
            && !force_leaps.0.contains_key(&id.0.0)
            && ps.ground.is_some()
            && let Some((link_index, reverse)) = inputs.0.actions().iter().find_map(|(s, a)| {
                if *s != seat_av.0 {
                    return None;
                }
                match *a {
                    Action::CrossLink {
                        link_index,
                        reverse,
                    } => Some((link_index, reverse)),
                    _ => None,
                }
            })
            && let Some(nav) = level.0.nav()
            && let Some(link) = nav.links.get(link_index as usize)
        {
            let req_speed = if reverse {
                link.min_speed_rev_mps
            } else {
                Some(link.min_speed_fwd_mps)
            };
            if let Some(min_speed) = req_speed {
                let is_legless = appearance.is_some_and(|app| legless(&level.0, app, rulebook));
                let walk_only = fighting.0.effects.worn_traits & gear::traits::WALK_ONLY != 0;
                let stealth_walk = fighting.0.covert.stealth
                    && !sheet_of(sheet, object)
                        .feats
                        .has(crate::combat::sheet::feats::STEALTH_RUN);
                let (caps, eff_run_mps) = super::ground_nav::actor_link_caps(
                    rates(),
                    &fighting.0,
                    ps,
                    is_legless,
                    walk_only,
                    stealth_walk,
                    false,
                    true,
                    clock.time_ms,
                    rulebook,
                );
                let allowed = match link.kind {
                    collision::nav::LinkKind::Jump => {
                        caps.can_jump && caps.max_run_mps >= min_speed
                    }
                    collision::nav::LinkKind::Drop => caps.can_drop,
                };
                let (leave_m, land_m) = if reverse {
                    (link.to, link.from)
                } else {
                    (link.from, link.to)
                };
                let leave = walk::floor_to_origin(leave_m);
                let land = walk::floor_to_origin(land_m);
                let near_leave = math::flat_distance(ps.origin, leave)
                    <= rulebook.walking.links.take_off
                    && (ps.origin[2] - leave[2]).abs() <= motion::STEP_HEIGHT;
                if allowed && near_leave {
                    let crossing = walk::LinkCrossing::in_transit_arc(
                        link_index,
                        reverse,
                        link.kind,
                        leave,
                        land,
                        ps.origin,
                        clock.time_ms,
                        eff_run_mps,
                        rulebook,
                    );
                    link_crossings.0.insert(id.0.0, crossing);
                    fighting.0.mind.walker = None;
                    active_link = Some(crossing);
                }
            }
        }
        if active_link.is_some()
            && (!fighting.0.alive()
                || fighting.0.force.stunned(clock.time_ms)
                || fighting.0.saber.floored()
                || fighting.0.is_held())
        {
            link_crossings.0.remove(&id.0.0);
            if let Some(walker) = fighting.0.mind.walker.as_mut() {
                walker.abort_link_crossing(clock.time_ms);
            }
            active_link = None;
        }
        let ground_nav_arc =
            active_link.filter(|c| modes.ground_nav() && c.phase == walk::LinkPhase::InTransit);
        // A script's move of a body no seat drives, out of a fight, goes on
        // KOTOR's walker held or not. KOTOR's walker is a point on the
        // walkmesh that bumps bodies and goes round them (`walk::kotor_step`);
        // on move_body two walkers met box to box and shoved along each other
        // at a crawl, legs walking, never bumping (Dantooine's enclave droid
        // and Jedi), and a tent's guy rope across the Outcast village's
        // walkway (Taris) held an outcast's box until its forced move's
        // timeout.
        // Check `active_link.is_none()` BEFORE `kotor_step_at_with_rules` runs
        // so KOTOR's walker never steps on a tick when an actor is crossing a
        // link (MASTER-PLAN section 0 item 5).
        let mind = &fighting.0.mind;
        let script_walk = seat.is_none()
            && mind.moving
            && mind.task != crate::combat::ai::Task::Engage
            && mind
                .walker
                .is_some_and(|walker| walker.stage >= 1 || !walker.stuck());
        // Under Classic movement a body that a push slides, or that lies on the
        // floor or gets up, does not walk. The rest of the Classic step holds
        // such a body still too.
        let kotor = (active_link.is_none()
            && (held || script_walk)
            && routed
            && fighting.0.alive()
            && !fighting.0.force.stunned(clock.time_ms)
            && !(modes.ground_nav() && slide::helpless(ps, &fighting.0))
            && ps.ground.is_some()
            && ps.flags & (motion::motion_flags::KNOCKBACK_HOLD | motion::motion_flags::DEAD) == 0)
            .then(rates)
            .flatten();
        let mut command = if kotor.is_some() {
            fighting.0.last_command
        } else {
            let fighter = &fighting.0;
            let now = clock.time_ms;
            let creature = !plays;
            let able = fighter.alive() && !fighter.force.stunned(now);
            let command = match ridden.filter(|_| able) {
                Some(ridden) => ridden.command(&player.0, rulebook),
                None => command_for(&inputs.0, seat, &player.0, fighter, now),
            };
            // The aim step reads the body's own sheet (`sheet_of`: a player's,
            // or the one a creature's equipment changed), and only for a body
            // a seat plays, since a creature never aims.
            let sheet = (!creature).then(|| sheet_of(sheet, object));
            slowed_to_aim_with_rules(command, fighter, sheet.as_ref(), now, rulebook)
        };
        // The rules this body plays by: JA's in a scene (`saber_rules`).
        let session = *rules;
        let rules = scene_held.saber_rules(&talking.0, id.0, session.0);
        let targeted = rules.targeted(session.1);
        // JA has no block button: its bit is dropped, so a fighter's kept
        // command is JA's own. The kick bit stays, because under JA the kick
        // key kicks with the staff as the alternate attack does. A blaster's
        // aim and feat attack stay too, because they work under every
        // rule set.
        if !rules.block_button() {
            command.holds &= !crate::input::holds::BLOCK;
        }
        // A creature its appearance gives no movement (`moverate` NOMOVE,
        // both rates none: a turret) moves not at all, in a fight too (JA's
        // pace there let Telos's hidden turrets chase the Exile out of their
        // alcove into the Exchange's doorway); it turns and attacks.
        if seat.is_none() && rates().is_some_and(|(walk, run)| walk <= 0.0 && run <= 0.0) {
            command.forward = 0;
            command.right = 0;
            command.up = 0;
        }
        // A droid that rolls or floats has no legs (`Library::legless`). Its
        // jump and crouch keys do nothing, so it never jumps, rolls, flips
        // or runs along a wall. T3-M4 driven by its player is one.
        let is_legless =
            appearance.is_some_and(|appearance| legless(&level.0, appearance, rulebook));
        if is_legless {
            command.up = 0;
        }
        // KOTOR's stealth disables the run (`world::covert`) unless its
        // character knows Stealth Run, and a worn item's Special Walk
        // disables it always: its axes held to a walk's, as JA's client
        // sends a walk.
        let walk_only = fighting.0.effects.worn_traits & gear::traits::WALK_ONLY != 0;
        let stealth_walk = fighting.0.covert.stealth
            && !sheet_of(sheet, object)
                .feats
                .has(crate::combat::sheet::feats::STEALTH_RUN);
        if stealth_walk || walk_only {
            let walk = rulebook.stealth.mode.walk_axis;
            command.forward = command.forward.clamp(-walk, walk);
            command.right = command.right.clamp(-walk, walk);
            command.buttons |= buttons::WALKING;
        }
        let party = in_party(avatar, &fighting.0);
        player.0.flags &= !motion::motion_flags::PACED;
        fighting.0.last_command = command;
        if ridden.is_some() {
            // The creature does not go on when nobody rides it any more.
            fighting.0.last_command = Command {
                angles: command.angles,
                ..Command::default()
            };
        }
        let own = id.0.0 | BODY;
        // The party is solid to itself, as KOTOR's is (issue 280). With
        // friendly fire off, a party member that a conversation holds
        // passes through the party's other members, as before: KOTOR's
        // walker gives a walk up on a body it cannot go round, and a scene
        // would then wait on it for ever. One that a script has ordered to
        // move passes through the other companions but not through the
        // players: KOTOR's walker bumps into a player and goes round it,
        // and never pushes one (Q-0267). Walking through a player that
        // walked on, it bent the player's run aside (the Discord report of
        // 11 November, "like bumper cars").
        let ordered = fighting.0.mind.moving || scripts.state.goals.contains_key(&id.0.0);
        let passes = !duels && party && (held || script_walk || ordered);
        // Those it has parted from since it walked through them are solid
        // again (`jams`); the dead walk through no one.
        let my_box = blocking(id.0, &player.0, object, rulebook);
        let living: &[Body] = if fighting.0.alive() { &everyone } else { &[] };
        jams.release_with_rules(own, &mut player.0.jam, &my_box, living, rulebook);
        // QUIRKS.md Q-0768: in co-op, a guest's companion executing a scripted
        // move during its own private conversation (`held == false`) passes
        // through the host rather than getting body-blocked in narrow doorways
        // (e.g. Taris Undercity gate `tar04_outwom043`). Single-player keeps
        // Q-0267 intact.
        let in_talk_move = held
            || (players.len() > 1
                && scripted
                && avatar.is_some_and(|a| a.0 != LEADER_SEAT)
                && !talking.0.conversations.is_empty()
                && scene_held.talks(&talking.0, id.0));
        let bodies = if !fighting.0.alive() {
            lying
        } else if passes && in_talk_move {
            &outside
        } else if passes {
            &beside_players
        } else {
            &everyone
        };
        let met = jams.meets(own, bodies);
        let bodies = met.as_ref();
        // The bodies its walk may run into; a creature walking pushes aside
        // the idle ones not hostile to it, the party leader none (KOTOR's).
        // A companion a guest drives is no leader: it pushes as it would
        // with no one driving it (Carth, walked out of Hendar's gate, gave
        // the walk up between the two outcasts at its sides, and the scene
        // waited on him for ever). KOTOR 1's walkers push no one aside
        // (`pushes_aside`).
        let me = routed.then(|| side_of(id.0, avatar, &fighting.0, &sheet_of(sheet, object)));
        let leader = avatar.is_some_and(|avatar| avatar.0 == LEADER_SEAT) || leads.is_some();
        let pusher = walkers_push && !leader && (avatar.is_none() || object.is_some());
        let space = personal_space(object);
        let mets: Vec<walk::Met> = bodies
            .iter()
            .filter(|_| routed)
            .filter(|body| body.entity & BODY != 0 && body.entity != own)
            .filter_map(|body| {
                let who = SimId(body.entity & !BODY);
                let at = pushable.binary_search_by_key(&who, |(id, ..)| *id).ok()?;
                let (_, idle_side, theirs, walks, still, yielding_to) = pushable[at];
                if yielding_to == Some(id.0) {
                    return None;
                }
                let push = idle_side
                    .zip(me)
                    .filter(|(side, me)| {
                        pusher && crate::module::relation(None, *me, *side) != Relation::Hostile
                    })
                    .map(|_| theirs);
                let hostile = me.zip(side(who)).is_some_and(|(mine, their_side)| {
                    crate::module::relation(standing, mine, their_side) == Relation::Hostile
                        || (duels && mine.party && their_side.party)
                });
                Some(walk::Met {
                    who,
                    at: origin_of(body, rulebook),
                    space: theirs,
                    push,
                    walks,
                    hostile,
                    still,
                })
            })
            .collect();
        #[cfg(feature = "probes")]
        let active_move = (!predicting)
            .then(|| scripts::MoveMeter::active_move(&scripts.state, id.0.0))
            .flatten();
        #[cfg(feature = "probes")]
        let mut step_replans = 0u16;
        #[cfg(feature = "probes")]
        let kotor_tried = kotor.is_some();
        let in_combat = (party && fight.0)
            || fighting.0.target.is_some()
            || fighting.0.combat_until > clock.time_ms
            || fighting.0.mind.task == crate::combat::ai::Task::Engage;
        let allow_stage2 = fighting.0.mind.moving && !fighting.0.mind.wandering && !in_combat;
        let mind_waits = fighting.0.mind.waits_at_shut;
        let opens_held = avatar.is_none_or(|a| a.0 != LEADER_SEAT)
            && crate::script::actions::walks_to_doors(scripts.state.actions.get(&id.0.0), true);
        let stepped = kotor.and_then(|rates| {
            let multiplier = crate::combat::effects::kotor_multiplier_with_rules(
                &fighting.0,
                player.0.run_speed / rulebook.movement.ground.base_speed,
                clock.time_ms,
                rulebook,
            );
            let (link_caps, eff_run_mps) = super::ground_nav::actor_link_caps(
                Some(rates),
                &fighting.0,
                &player.0,
                is_legless,
                walk_only,
                stealth_walk,
                fighting.0.mind.wandering,
                modes.ground_nav(),
                clock.time_ms,
                rulebook,
            );
            let walker = fighting.0.mind.walker.as_mut()?;
            let moves = command.forward != 0 || command.right != 0;
            let run = command.buttons & buttons::WALKING == 0;
            let speed = if moves {
                walk::kotor_speed_with_rules(rates, multiplier, run, rulebook)
            } else {
                0.0
            };
            walker.give_up_unable(&command, speed);
            // The doors as this body may open them: none, for the party
            // while the world is held (S4), unless a companion is following
            // a scripted `ActionMoveToObject` or `ActionOpenDoor`.
            let doors = |index: u32| match object_state(index) {
                state if party && held && !opens_held => walk::opening_none(state),
                state => state,
            };
            let walled = walk::Walled {
                doors: &doors,
                walled: &made_faces.0,
            };
            // A script's move to an object waits at a door that will not
            // open for it (`walk::ThroughShut`).
            let waits = mind_waits
                || crate::script::actions::walks_to_doors(
                    scripts.state.actions.get(&id.0.0),
                    false,
                );
            let through_shut = walk::ThroughShut(&walled, waits);
            let ways =
                walk::WithLinks::new(&through_shut, link_caps, modes.ground_nav(), eff_run_mps);
            let ctx = walk::KotorStepCtx {
                now_ms: clock.time_ms,
                allow_reroute: true,
                allow_stage2,
            };
            #[cfg(feature = "probes")]
            if active_move.is_some() {
                walk::reset_replans();
            }
            let out = walk::kotor_step_at_with_rules(
                &level.0, &player.0, walker, speed, clock.msec, run, space, &mets, &ways, ctx,
                rulebook,
            );
            #[cfg(feature = "probes")]
            if active_move.is_some() {
                step_replans = walk::take_replans();
            }
            out
        });
        // Alive, out of a fight and still: what may stand `tucked` below.
        let at_ease = fighting.0.alive()
            && fighting.0.target.is_none()
            && fighting.0.combat_until <= clock.time_ms
            && command.forward == 0
            && command.right == 0
            && command.up == 0;
        let actor_sheet = sheet_of(sheet, object);
        let mut kit = Kit::of_with_styles(&actor_sheet, rulebook, level.0.style_unlocks());
        // The throw costs what the bar shows for it and any other power would
        // (`ModuleData::power_cost`: TSL's Forms and rooms change it), and
        // the items worn may bar it. Asked only while a button that throws is
        // held.
        if let Some(throw) = kit.throw
            && command.buttons & (buttons::FORCE_POWER | buttons::ALT_ATTACK) != 0
            && let Some(module) = level.0.script_module()
        {
            let barred = module.power_barred(throw.row, actor_sheet.gear.force_items);
            let caster = crate::combat::effects::sheet_now_with_rules(
                actor_sheet,
                &fighting.0,
                clock.time_ms,
                rulebook,
            );
            let cost = module.power_cost_with_rules(
                throw.row,
                &caster,
                super::in_party(avatar, &fighting.0),
                scale(player.0.origin, UNIT),
                crate::combat::force::Shapes::of(level.0.scripts().map(|library| &**library)),
                rulebook,
            );
            kit.resolve_throw(barred, cost);
        }
        let motion_out = if !hooks.motion.is_empty() && fighting.0.alive() && kotor.is_none() {
            use crate::hooks::motion_cc_flags;
            let mut cc_flags = 0u16;
            if fighting.0.force.stunned(clock.time_ms) {
                cc_flags |= motion_cc_flags::STUNNED;
            }
            if fighting.0.saber.floored() {
                cc_flags |= motion_cc_flags::FLOORED;
            }
            if fighting.0.force.gripped_by.is_some() {
                cc_flags |= motion_cc_flags::GRIPPED;
            }
            if restricted || held {
                cc_flags |= motion_cc_flags::RESTRICTED;
            }
            let ps_ref = &player.0;
            let ground_normal = || {
                if ps_ref.ground.is_none() {
                    return [0.0; 3];
                }
                level.0.with(states.as_deref(), |world| {
                    let from = scale(ps_ref.origin, UNIT);
                    let to = [from[0], from[1], from[2] - 0.25 * UNIT];
                    let half = rulebook.movement.body.half_width * UNIT;
                    let extents = Extents {
                        mins: [-half, -half, rulebook.movement.body.sole_z * UNIT],
                        maxs: [half, half, ps_ref.maxs_z * UNIT],
                    };
                    let trace =
                        world.trace(from, to, &extents, Contents::SOLID | Contents::PLAYER_CLIP);
                    if trace.fraction < 1.0 && !trace.all_solid {
                        trace.plane.normal
                    } else {
                        [0.0, 0.0, 1.0]
                    }
                })
            };
            crate::hooks::run_motion_hooks(
                &hooks,
                id.0,
                seat.is_some(),
                clock.reason == StepReason::Predict,
                clock.time_ms,
                clock.msec,
                ps_ref,
                &command,
                &actor_sheet.feats,
                fighting.0.fp,
                i32::from(actor_sheet.max_fp) * 100,
                cc_flags,
                ground_normal,
                &mut mod_components,
            )
        } else {
            None
        };
        let mut rolls = SimRng::new(clock.tick, u64::from(id.0.0));
        let enemy = fighting
            .0
            .target
            .and_then(|target| eyes.binary_search_by_key(&target, |(id, _)| *id).ok())
            .map(|at| eyes[at].1);
        let move_before = fighting.0.saber.current_move;
        let mine_other = side_of(id.0, avatar, &fighting.0, &sheet_of(sheet, object));
        let is_hostile = |entity: u32| {
            let who = SimId(entity & !BODY);
            side(who).is_some_and(|their_side| {
                crate::module::relation(standing, mine_other, their_side) == Relation::Hostile
                    || (duels && mine_other.party && their_side.party)
            })
        };
        let mut arms = motion::Arms {
            fighter: &mut fighting.0,
            kit: &kit,
            player: avatar.is_some() || (rules.duel() && leads.is_some()),
            keyed: seat.is_some() && !classic_combat,
            others: &others,
            is_hostile: &is_hostile,
            rng: &mut rolls,
            enemy,
            at_rest,
            drew,
            rules,
            targeted,
            id: id.0,
            moves: crate::hooks::MoveSite {
                hooks: &saber_move_hooks.hooks,
                styles: level.0.styles(),
                unlocks: level.0.style_unlocks(),
                input_ranges: &saber_move_hooks.input_ranges,
                components: Some(&*mod_components),
            },
            motion_out,
            action: action_motion,
        };
        // A made box it stands in (made where it stood) holds it not: it
        // walks out of it.
        let mine = body_with(id.0, &player.0, None, rulebook);
        // A seat's player meets a body it touches as one it stands inside:
        // it slides along it, as K1's player slides along a creature
        // (Q-0267), rather than being held by its box's corner. In
        // Chuundar's throne room Freyyr, come up beside the player at a
        // slanting wall, held it with his box's corner on either side, a
        // pocket no walk got out of.
        let inside = clear_of(&met_as(&mine, plays), bodies);
        let bodies = inside.bodies.as_ref();
        let before = player.0.origin;
        let standing_in = props
            .iter()
            .find(|prop| {
                (0..3)
                    .all(|axis| prop.min[axis] < mine.max[axis] && mine.min[axis] < prop.max[axis])
            })
            .map(|prop| prop.entity)
            .or_else(|| {
                let at = scale(player.0.origin, UNIT);
                footprints
                    .iter()
                    .find(|footprint| footprint.holds(at))
                    .map(|footprint| footprint.entity)
            });
        // KOTOR has no falling: a creature with no floor at all below it
        // (placed over a room the game gives no walkable face) stands where
        // it is, as the reference keeps it, rather than falling forever.
        // Its feet's box is what finds the floor, as its fall would: a
        // point slips through a crack between rocks (Thalia, out of a jump
        // in Korriban's Shyrack cave, stood frozen in the air, parrying
        // every blow). Feet that start in the level touch it, and stand on
        // it: the trace passes out through what it starts in (Jolee, placed
        // with his feet on Kashyyyk's Shadowlands floor, stood rooted while
        // the katarns his scene waits on ran round him).
        let floorless = avatar.is_none()
            && active_link.is_none()
            && player.0.ground.is_none()
            && level.0.with(states.as_deref(), |world| {
                let from = scale(player.0.origin, UNIT);
                let below = [from[0], from[1], from[2] - FLOOR_SEARCH_M];
                let half = rulebook.movement.body.half_width * UNIT;
                let feet = Extents {
                    mins: [-half, -half, rulebook.movement.body.sole_z * UNIT],
                    maxs: [half, half, 0.0],
                };
                let trace =
                    world.trace(from, below, &feet, Contents::SOLID | Contents::PLAYER_CLIP);
                !trace.start_solid && trace.fraction >= 1.0
            });
        // A script's push slides the body back, whatever else it was doing.
        // Death ends the slide.
        if !arms.fighter.alive() {
            slide::end(&mut player.0);
        }
        let slid = slide::sliding(&player.0).then(|| {
            force_leaps.0.remove(&id.0.0);
            level.0.with(states.as_deref(), |world| {
                let masked = motion::walker_world_with_rules(
                    world,
                    level.0.nav().is_some(),
                    player.0.origin,
                    player.0.maxs_z,
                    rulebook,
                );
                slide::step(&level.0, &masked, &mut player.0, clock.msec, rulebook)
            })
        });
        let stepped = slid.or(stepped);
        // Idle bystanders nudged aside (`Mind::yield_step`) glide smoothly to
        // their yield spot over `walking.yield.duration_ms` rather than
        // snapping 0.72 m in a single tick.
        let stepped = stepped.or_else(|| {
            if avatar.is_none()
                && seat.is_none()
                && !routed
                && !floorless
                && arms.fighter.alive()
                && let Some(ys) = arms.fighter.mind.yield_step
            {
                if clock.time_ms >= ys.until_ms {
                    arms.fighter.mind.yield_step = None;
                } else {
                    let doors = |index: u32| object_state(index);
                    let walled = walk::Walled {
                        doors: &doors,
                        walled: &made_faces.0,
                    };
                    let (step, done) = walk::yield_step_walkmesh_with_rules(
                        &level.0,
                        &player.0,
                        ys.to,
                        rulebook.walking.r#yield.speed_m_s,
                        clock.msec,
                        &walled,
                        rulebook,
                    );
                    if done {
                        arms.fighter.mind.yield_step = None;
                    }
                    return Some(step);
                }
            }
            None
        });
        // KOTOR's walker is a point: a creature standing still out of a
        // fight where its box is buried in the level's drawn furniture but
        // the walker has room and a floor (`tucked`) stays there, standing as
        // the walker holds it, rather than move_body's unburying lifting it
        // a step and out onto what buries it (TSL's Jedi Council, placed at
        // their chairs to sit, stood on the seats, #277).
        let stepped = stepped.or_else(|| {
            (avatar.is_none()
                && !floorless
                && at_ease
                && level.0.with(states.as_deref(), |world| {
                    tucked(
                        world,
                        level.0.nav().map(|nav| &**nav),
                        player.0.origin,
                        player.0.maxs_z,
                    )
                }))
            .then(|| walk::Stepped {
                origin: player.0.origin,
                velocity: [0.0; 3],
                yaw: motion::view_of_with_rules(command.angles, player.0.view_offset, rulebook)[1],
                legs: motion::Anim::BOTH_STAND1,
                bumped: None,
                door: None,
                pushed: None,
                slid: false,
                pass_through: false,
            })
        });
        // A body off the ground (one stuck in the level never finds it), or
        // carried last step, may be stuck in geometry that KOTOR's walker
        // never meets (`step_stuck_actor`).
        let walked_out = stepped
            .is_none()
            .then(|| {
                let may_be_stuck = player.0.ground.is_none()
                    || player.0.flags & motion::motion_flags::CARRIED != 0;
                if !may_be_stuck
                    || floorless
                    || active_link.is_some()
                    || ground_nav_arc.is_some()
                    || force_leaps.0.contains_key(&id.0.0)
                    || !arms.fighter.alive()
                    || level.0.nav().is_none()
                {
                    return None;
                }
                let no_way = level.0.with(states.as_deref(), |world| {
                    let nav = level.0.nav().map(|nav| &**nav);
                    tucked(world, nav, player.0.origin, player.0.maxs_z)
                        && motion::stuck(&player.0, world, &level.0.anims, rulebook)
                });
                if !no_way {
                    return None;
                }
                let held = arms.fighter.force.stunned(clock.time_ms)
                    || arms.fighter.saber.floored()
                    || arms.fighter.is_held();
                let command = if held { Command::default() } else { command };
                let doors = |index: u32| object_state(index);
                Some(super::ground_nav::step_stuck_actor(
                    &level.0,
                    &player.0,
                    arms.fighter,
                    &command,
                    rates(),
                    (clock.msec, clock.time_ms),
                    &walk::Walled {
                        doors: &doors,
                        walled: &made_faces.0,
                    },
                    rulebook,
                ))
            })
            .flatten();
        let stuck = walked_out.is_some();
        let stepped = stepped.or(walked_out);
        // Finding 17: because `active_link.is_some()` forces `kotor = None`
        // above, gating on `kotor.is_none() && stepped.is_none()` keeps
        // scripted movers crossing a link in `JaDefault` at their true
        // `creaturespeed.2da` / disguise / debuff pace (never bursting to
        // unpaced `250 u/s`), while keeping off-mesh `kotor.is_some()` fallback
        // walks on zero-link levels bit-identical to baseline.
        let mut paced_base = None;
        if kotor.is_none() && stepped.is_none() && ground_nav_arc.is_none() && arms.fighter.alive()
        {
            let mind = &arms.fighter.mind;
            let scripted_move =
                seat.is_none() && mind.task != crate::combat::ai::Task::Engage && mind.moving;
            let as_players = seat.is_some() || mind.task == crate::combat::ai::Task::Follow;
            let fights = !(party && restricted)
                && (!arms.fighter.weapon_away(clock.time_ms) || (party && fight.0));
            let leader_walk = (seat.is_none() && mind.task == crate::combat::ai::Task::Follow)
                .then(|| mind.leader.unwrap_or(super::LEADER_SEAT))
                .and_then(|seat| crate::persona::of(&personas.0, seat))
                .and_then(|persona| drive_walk(&level.0, persona.appearance));
            let combat_pace = rulebook.walking.pace.in_combat;
            let rates = (scripted_move || combat_pace || (as_players && !fights))
                .then(rates)
                .flatten()
                .map(|(walk, run)| (leader_walk.unwrap_or(walk), run));
            if let Some(rates) = rates {
                let run = command.buttons & buttons::WALKING == 0;
                let ja = player.0.run_speed / rulebook.movement.ground.base_speed;
                let multiplier = if fights && combat_pace {
                    ja
                } else {
                    crate::combat::effects::kotor_multiplier_with_rules(
                        arms.fighter,
                        ja,
                        clock.time_ms,
                        rulebook,
                    )
                };
                let speed = walk::kotor_speed_with_rules(rates, multiplier, run, rulebook);
                let left = arms.fighter.combat_until.max(arms.fighter.saber.out_until);
                let keep = match left {
                    _ if combat_pace => 0.0,
                    0 => 0.0,
                    _ if as_players => {
                        walk::pace_kept_with_rules(clock.time_ms.saturating_sub(left), rulebook)
                    }
                    _ => 0.0,
                };
                paced_base = Some(walk::paced(&command, &player.0, speed, keep));
                player.0.flags |= motion::motion_flags::PACED;
                if let Some(walker) = arms.fighter.mind.walker.as_mut() {
                    walker.give_up_unable(&command, speed);
                }
            }
            if let Some(ridden) = ridden {
                let speed = ridden.speed.abs();
                paced_base = Some(walk::paced(&command, &player.0, speed, 0.0));
                player.0.flags |= motion::motion_flags::PACED;
            }
        }
        // One KOTOR's walker moved last step and no longer walking stops
        // dead, as KOTOR's bodies carry no momentum.
        if stepped.is_none()
            && ground_nav_arc.is_none()
            && player.0.flags & motion::motion_flags::CARRIED != 0
        {
            player.0.flags &= !motion::motion_flags::CARRIED;
            if command.forward == 0 && command.right == 0 {
                player.0.velocity = [0.0; 3];
            }
        }
        // A paced step moves at its pace's base speed; the body's own (its
        // effects' and powers') is kept.
        let run_speed = player.0.run_speed;
        if let Some(paced) = paced_base {
            player.0.run_speed = paced;
        }
        // Under `ground_nav` a player's camera heading is the player's own.
        // A Force Leap, a walker's step and a mod's nav move turn the body
        // only. The step below may turn the heading with the body (`face`),
        // so the heading's offset is put back after it. A body that a mod
        // moves takes its player's own look as well, not its mind's. A
        // stuck body that walks out keeps its player's heading too.
        let heading = ((modes.ground_nav() || stuck) && plays).then(|| {
            let look = keyed
                .and_then(|seat| inputs.0.get(seat))
                .map(|command| command.angles);
            (player.0.view_offset, look)
        });
        // Active deterministic `ForceLeap` ballistic arc (`SimCmd::ForceLeap`, PR 5.4).
        let active_leap = force_leaps.0.get(&id.0.0).copied();
        let mut landed_leap = None;
        let touches = if let Some(arc) = active_leap {
            let landed = level.0.with(states.as_deref(), |world| {
                let world = Bodies::new(world, bodies).skipping(own);
                super::ground_nav::step_force_leap(
                    arc,
                    &level.0,
                    &world,
                    &mut player.0,
                    arms.fighter,
                    clock.time_ms,
                    clock.msec,
                    rulebook,
                )
            });
            if landed {
                force_leaps.0.remove(&id.0.0);
                landed_leap = Some(arc);
            }
            Vec::new()
        } else if let Some(crossing) = ground_nav_arc {
            let outcome = level.0.with(states.as_deref(), |world| {
                let masked = motion::walker_world_with_rules(
                    world,
                    routed || level.0.nav().is_some(),
                    player.0.origin,
                    player.0.maxs_z,
                    rulebook,
                );
                let world = Bodies::new(&masked, bodies).skipping(own);
                super::ground_nav::step_link_arc(
                    crossing,
                    &level.0,
                    &world,
                    &mut player.0,
                    clock.time_ms,
                    clock.msec,
                    rulebook,
                )
            });
            match outcome {
                super::ground_nav::LinkArcStep::InFlight => {}
                super::ground_nav::LinkArcStep::Landed => {
                    link_crossings.0.remove(&id.0.0);
                    if let Some(walker) = arms.fighter.mind.walker.as_mut() {
                        walker.finish_link_crossing(clock.time_ms);
                    }
                }
                super::ground_nav::LinkArcStep::Aborted => {
                    link_crossings.0.remove(&id.0.0);
                    if let Some(walker) = arms.fighter.mind.walker.as_mut() {
                        walker.abort_link_crossing(clock.time_ms);
                    }
                }
            }
            Vec::new()
        } else if let Some(stepped) = &stepped {
            level.0.with(states.as_deref(), |world| {
                let world = Bodies::new(world, bodies).skipping(own);
                motion::carry_with_rules(
                    &mut player.0,
                    &command,
                    clock.msec,
                    clock.time_ms,
                    &world,
                    &level.0.anims,
                    Some(&mut arms),
                    stepped,
                    rulebook,
                );
            });
            // A shut door it stopped at is run into, as a move_body walker runs
            // into one (a creature opens it, `interact`).
            stepped.door.into_iter().collect()
        } else if floorless {
            Vec::new()
        } else if modes.ground_nav()
            && arms.fighter.alive()
            && !(level.0.nav().is_none()
                && !routed
                && command.forward == 0
                && command.right == 0
                && command.up == 0
                && command.buttons == 0
                && player.0.velocity == [0.0; 3]
                && player.0.maxs_z == motion::STAND_HEIGHT
                && player.0.flags & motion::motion_flags::CARRIED == 0)
        {
            // Grounded KOTOR locomotion (`LocomotionMode::GroundNav`, PR 5.4):
            // smooth walkmesh-clamped walk/run at KOTOR speeds with smooth yaw
            // turning and zero JA shooter physics (jump/roll/wallrun/air-drift).
            let immobilized = arms.fighter.force.stunned(clock.time_ms)
                || arms.fighter.saber.floored()
                || arms.fighter.is_held();
            let mut nav_cmd = command;
            if immobilized {
                nav_cmd.forward = 0;
                nav_cmd.right = 0;
            }
            let ground_step = level.0.with(states.as_deref(), |world| {
                // Authentic KOTOR ground locomotion collides with the walkmesh
                // (`NavMesh`), walls, closed doors, and actors — never against
                // overhanging placeable visual meshes (`Contents::SHAPE`), so
                // combat approaches and manual movement never jam beside tables.
                let masked = motion::walker_world_with_rules(
                    world,
                    routed || level.0.nav().is_some(),
                    player.0.origin,
                    player.0.maxs_z,
                    rulebook,
                );
                let world = Bodies::new(&masked, bodies).skipping(own);
                let world = match standing_in {
                    Some(entity) => world.skipping(entity),
                    None => world,
                };
                // The speed multiplier is read from the body's own run speed.
                // The KOTOR pace written over `run_speed` above is only for
                // the JA step. Reading the multiplier from it would apply the
                // pace twice. A seat out of combat in a module with
                // `creaturespeed.2da` would then run at about 79% of the
                // table's rate.
                let own_speed = motion::MotionState {
                    run_speed,
                    ..player.0
                };
                super::ground_nav::step_grounded_actor(
                    &level.0,
                    &world,
                    &own_speed,
                    arms.fighter,
                    &nav_cmd,
                    seat.is_some(),
                    rates(),
                    (clock.msec, clock.time_ms),
                    rulebook,
                )
            });
            let saved_view_offset = player.0.view_offset;
            let airborne_fall = player.0.ground.is_none() && ground_step.velocity[2] < -1.0;
            level.0.with(states.as_deref(), |world| {
                let world = Bodies::new(world, bodies).skipping(own);
                motion::carry_with_rules(
                    &mut player.0,
                    &nav_cmd,
                    clock.msec,
                    clock.time_ms,
                    &world,
                    &level.0.anims,
                    Some(&mut arms),
                    &ground_step,
                    rulebook,
                );
            });
            if airborne_fall {
                player.0.ground = None;
            }
            if seat.is_some() {
                // Keep camera heading anchored so manual strafing / diagonal WASD
                // moves in a straight line while the character smoothly turns.
                player.0.view_offset = saved_view_offset;
                player.0.view[1] = ground_step.yaw;
            }
            ground_step.door.into_iter().collect()
        } else {
            if active_link.is_some() && !modes.ground_nav() {
                // Preserve approach momentum carried out of KOTOR's walker into a
                // `JaDefault` jump run-up instead of letting `CARRIED` zero velocity.
                player.0.flags &= !motion::motion_flags::CARRIED;
            }
            // `ground_nav` turns a seat's body apart from its camera's
            // heading. JA's step sets the view from the command every tick,
            // so without this a seat that stops would turn to face the
            // camera's heading on its first idle tick.
            let kept_yaw = (modes.ground_nav() && seat.is_some()).then_some(player.0.view[1]);
            let pull = pull_on(&physics, &player.0, rulebook);
            let touches = level.0.with(states.as_deref(), |world| {
                // A body walking a planned route passes through placeables'
                // drawn shapes and is stopped by the walls round their
                // footprints, as KOTOR's walker meets only the walkmesh. A
                // shape standing out past its footprint stalled it (a swoop
                // bike on Tatooine's Anchorhead), and with no walls a
                // creature walked or was pushed through the bike. A body
                // moved by its keys whose box already stands in a shape
                // walks out of it, rather than being lifted onto its top.
                let masked = motion::walker_world_with_rules(
                    world,
                    routed,
                    player.0.origin,
                    player.0.maxs_z,
                    rulebook,
                );
                let world = Bodies::new(&masked, bodies).skipping(own);
                let yielding_entity = pushable
                    .iter()
                    .find(|&&(.., yielding_to)| yielding_to == Some(id.0))
                    .map(|&(who, ..)| who.0 | BODY);
                let world = match standing_in {
                    Some(entity) => world.skipping(entity),
                    None => world,
                };
                let world = match yielding_entity {
                    Some(entity) => world.skipping(entity),
                    None => world,
                };
                motion::move_body_with_rules(
                    &mut player.0,
                    &command,
                    clock.msec,
                    clock.time_ms,
                    &world,
                    &level.0.anims,
                    Some(&mut arms),
                    rulebook,
                    pull,
                )
            });
            if let Some(yaw) = kept_yaw {
                player.0.view[1] = yaw;
            }
            touches
        };
        player.0.run_speed = run_speed;
        if let Some(arc) = landed_leap {
            let attacker_grip = super::ground_nav::WeaponGripStyle::from_sheet(
                &actor_sheet,
                super::ground_nav::creature_model(placed_object),
            );
            super::ground_nav::record_force_leap_landing(
                &arc,
                attacker_grip,
                level.0.scripts().map(|lib| lib.rounds()),
                &mut fighting.0,
                (&mut *active_exchanges, &mut exchange_buf.0),
                (clock.time_ms, clock.tick),
            );
        }
        if let Some((view_offset, look)) = heading {
            player.0.view_offset = view_offset;
            if let Some(look) = look {
                player.0.command_angles = look;
            }
        }
        // A body that reached its mod nav goal with `FACE_TARGET` turns
        // toward the goal at the ground-nav turn rate. A player's body turns
        // apart from the player's camera heading. The turn stops when the
        // body dies, when its player moves it, when a script walks it, or
        // when the area leaves `ground_nav`.
        if let Some(&entry) = facing_goals.0.get(&id.0.0) {
            let moved = seat.is_some() && (command.forward != 0 || command.right != 0);
            let done = !fighting.0.alive()
                || moved
                || !modes.ground_nav()
                || scripts.state.goals.contains_key(&id.0.0)
                || super::ground_nav::turn_body_toward(
                    &mut player.0,
                    entry.yaw_deg,
                    clock.msec,
                    plays,
                );
            if done {
                facing_goals.0.remove(&id.0.0);
            }
        }
        // An attack that uses Flurry lowers the attacker's Defense for the
        // round after it, as KOTOR's Flurry does.
        let saber = &fighting.0.saber;
        if saber.current_move != move_before && saber.current_move.attack() {
            let lowered = saber.style.map_or(0, |style| {
                kit.flurry_defence_with_rules(style, level.0.game(), rulebook)
            });
            if lowered > 0 {
                fighting.0.shooting.lower_defence(lowered, clock.time_ms);
            }
        }
        // KOTOR's walker meets the bodies by its own rule (`kotor_step`: it
        // pushes one aside or bumps and goes round, passing the one it goes
        // round); held off as well, a body going round one it overlapped
        // stopped and started step by step (Dantooine's enclave droid).
        // A seat's player walks along a body it stands inside; a creature
        // steps back from it as before (sliding, Korriban's academy guards
        // moved others' ways and a player's walk turned back and forth).
        if stepped.is_none() && ground_nav_arc.is_none() {
            let maxs_z = player.0.maxs_z;
            let seated = plays;
            let spaces = |entity: u32| {
                let theirs = pushable
                    .binary_search_by_key(&SimId(entity & !BODY), |(id, ..)| *id)
                    .map_or(space, |at| pushable[at].2);
                (space + theirs) / UNIT
            };
            inside.hold_off(
                before,
                &mut player.0,
                seated.then_some(&spaces as &dyn Fn(u32) -> f32),
                |from, to| {
                    seated
                        && level.0.with(states.as_deref(), |world| {
                            slides_clear(world, bodies, own, (from, to), maxs_z)
                        })
                },
            );
        }
        // A companion nobody plays that runs into a player's body waits
        // there, as KOTOR's walker stands when it bumps into a body: its
        // step along the player is taken back, unless it stepped away. On
        // JA's slide it pressed on along the player's side, and the
        // player, running, was turned off its way again and again by it
        // (the Discord report of 11 November, "like bumper cars"). A walk
        // of its own goes round the player (`Walker::meet`, below); one
        // stuck for long enough walks through it (`jams`).
        if stepped.is_none()
            && ground_nav_arc.is_none()
            && member
            && seat.is_none()
            && fighting.0.alive()
        {
            let moved = [
                player.0.origin[0] - before[0],
                player.0.origin[1] - before[1],
            ];
            let toward = |entity: &u32| {
                bodies
                    .iter()
                    .chain(living.iter())
                    .find(|body| body.entity == *entity)
                    .map(|body| origin_of(body, rulebook))
                    .is_some_and(|at| {
                        // On the player's very place no way leads toward it.
                        let way = [at[0] - before[0], at[1] - before[1]];
                        way != [0.0; 2] && way[0] * moved[0] + way[1] * moved[1] >= 0.0
                    })
            };
            let pressed = touches
                .iter()
                .copied()
                .chain(inside.entities())
                .filter(|entity| played.contains(entity))
                .any(|entity| toward(&entity));
            if pressed && (moved[0] != 0.0 || moved[1] != 0.0) {
                player.0.origin[0] = before[0];
                player.0.origin[1] = before[1];
                player.0.velocity[0] = 0.0;
                player.0.velocity[1] = 0.0;
            }
        }
        // Whom it ran into this step (`jams`): the body KOTOR's walker
        // bumped into, or one move_body touched while its command moved it
        // at a crawl. Kept on for long enough, it walks through that one.
        let my_side = side(id.0);
        let may = |entity: u32| {
            let theirs = side(SimId(entity & !BODY));
            my_side.zip(theirs).is_some_and(|(mine, theirs)| {
                crate::module::relation(standing, mine, theirs) != Relation::Hostile
                    && !(duels && mine.party && theirs.party)
            })
        };
        // What move_body touched: the bodies its traces stopped at, and those
        // it stood in or (a seat's player) touched, which held it off.
        let ran_into = match &stepped {
            Some(_) if fighting.0.mind.moving => None,
            Some(stepped) => stepped
                .bumped
                .filter(|_| math::flat_distance(before, player.0.origin) <= WALKED)
                .map(|who| who.0 | BODY)
                .filter(|e| may(*e)),
            None => jams::blocked_by_with_rules(
                fighting.0.alive() && (command.forward != 0 || command.right != 0),
                math::flat_distance(before, player.0.origin),
                clock.msec,
                &touches
                    .iter()
                    .copied()
                    .chain(inside.entities())
                    .collect::<Vec<_>>(),
                player.0.jam.by,
                may,
                rulebook,
            ),
        };
        jams.ran_into_with_rules(own, &mut player.0.jam, ran_into, clock.msec, rulebook);
        // A body its walk carries on plays its walk or run: KOTOR's movement
        // replaces what a script or a line played on it, as reone's creature
        // takes its move clip and plays no other while it moves. A death's
        // clip and a scene's blow play on. A body that only slides to a stop,
        // or that something pushes, does not walk: Darth Malak kneels while
        // his last run still carries him on.
        let walks = routed || command.forward != 0 || command.right != 0;
        if fighting.0.alive()
            && walks
            && math::flat_distance(before, player.0.origin) > WALKED
            && fighting.0.acting.is_some_and(|acting| {
                acting.playing(clock.time_ms)
                    && acting.animation != death::DIE
                    && acting.animation != crate::script::presentation::OVERLAY
                    && crate::script::effects::blows::of(acting.animation).is_none()
            })
        {
            fighting.0.acting = None;
        }
        // A creature's walk on move_body that ran into a body meets it at once as
        // KOTOR's walker does (`Walker::meet`): pushes it aside, or bumps
        // into it and goes round, rather than stalling a second first. One
        // KOTOR's walker carried met what it ran into in its step.
        let scripted_move = seat.is_none()
            && fighting.0.mind.moving
            && fighting.0.mind.task != crate::combat::ai::Task::Engage;
        #[cfg(feature = "probes")]
        let (mut fallback_bump, mut fallback_push) = (false, false);
        if let Some(stepped) = &stepped {
            if let Some((who, spot)) = stepped.pushed {
                walker_pushes.push((id.0, who, spot));
            }
        } else if routed
            && fighting.0.alive()
            && let Some(walker) = fighting.0.mind.walker.as_mut()
        {
            let at = player.0.origin;
            let toward = walker.heading();
            let ahead = |p: [f32; 3]| {
                (p[0] - at[0]) * (toward[0] - at[0]) + (p[1] - at[1]) * (toward[1] - at[1]) > 0.0
            };
            let met = touches
                .iter()
                .filter(|entity| *entity & BODY != 0)
                .filter_map(|entity| mets.iter().find(|met| met.who.0 == entity & !BODY))
                .find(|met| !walker.passes_with_rules(met, rulebook) && ahead(met.at));
            if let Some(met) = met {
                let doors = |index: u32| match object_state(index) {
                    state if party && held && !opens_held => walk::opening_none(state),
                    state => state,
                };
                let walled = walk::Walled {
                    doors: &doors,
                    walled: &made_faces.0,
                };
                if let Some(spot) = walker
                    .meet_with_rules(&level.0, &player.0, space, met, &mets, &walled, rulebook)
                {
                    #[cfg(feature = "probes")]
                    {
                        fallback_push = true;
                    }
                    walker_pushes.push((id.0, met.who, spot));
                } else {
                    #[cfg(feature = "probes")]
                    {
                        fallback_bump = true;
                    }
                }
            }
            // A script's move out of a fight on move_body (KOTOR's walker
            // found no floor ahead) whose step went nowhere against the level
            // (a placeable it touched, or the level's own solid on its way
            // ahead, `walk::way_clear`; not a body nor a door, which keep
            // their own rules) has stalled at once, not a second later.
            let commanded = command.forward != 0 || command.right != 0;
            let placeable = |entity: &u32| {
                level
                    .0
                    .placed()
                    .get(*entity as usize)
                    .is_some_and(|object| object.kind == crate::module::ObjectKind::Placeable)
            };
            if scripted_move
                && commanded
                && walker.stalls == 0
                && !walker.is_crossing_link()
                && walker.waypoint.is_some()
                && math::flat_distance(before, player.0.origin) <= WALKED
                && !touches.iter().any(|entity| *entity & BODY != 0)
                && (touches.iter().any(placeable)
                    || !walk::way_clear_with_rules(
                        &level.0,
                        &player.0,
                        command.forward,
                        command.right,
                        rulebook,
                    ))
            {
                walker.stalls = 1;
            }
        }
        #[cfg(feature = "probes")]
        if let Some(move_run) = active_move {
            let stats = move_meter.active.entry(id.0.0).or_default();
            if !stats.initialized
                && let Some(goal) = scripts.state.goals.get(&id.0.0)
            {
                let goal_point = fighting.0.mind.walker.map_or_else(
                    || walk::on_floor_walkmesh_with_rules(&level.0, goal.point, rulebook),
                    |w| w.goal,
                );
                let doors = |index: u32| match object_state(index) {
                    state if party && held && !opens_held => walk::opening_none(state),
                    state => state,
                };
                let walled = walk::Walled {
                    doors: &doors,
                    walled: &made_faces.0,
                };
                let waits = crate::script::actions::walks_to_doors(
                    scripts.state.actions.get(&id.0.0),
                    false,
                );
                let ways = walk::ThroughShut(&walled, waits);
                let route_mm = walk::without_replans(|| {
                    walk::route_ways_walkmesh_with_rules(
                        &level.0, before, goal_point, &ways, rulebook,
                    )
                })
                .map_or_else(
                    || {
                        (f64::from(math::flat_distance(before, goal_point) * UNIT) * 1000.0)
                            .round()
                            .clamp(0.0, f64::from(u32::MAX)) as u32
                    },
                    |corners| walk::polyline_mm(before, &corners),
                );
                let multiplier = crate::combat::effects::kotor_multiplier_with_rules(
                    &fighting.0,
                    run_speed / rulebook.movement.ground.base_speed,
                    clock.time_ms,
                    rulebook,
                );
                let cfg_speed = rates().map_or(0.0, |r| {
                    walk::kotor_speed_with_rules(
                        r,
                        multiplier,
                        move_run && !(stealth_walk || walk_only),
                        rulebook,
                    )
                });
                stats.route_mm = route_mm;
                stats.expected_ms = if cfg_speed > 0.0 {
                    (f64::from(route_mm) / f64::from(cfg_speed))
                        .round()
                        .clamp(0.0, f64::from(u32::MAX)) as u32
                } else {
                    0
                };
                stats.initialized = true;
            }
            let step_dist = math::flat_distance(before, player.0.origin);
            stats.walked_m += f64::from(step_dist * UNIT);
            stats.replans = stats.replans.saturating_add(step_replans);
            if stepped.as_ref().is_some_and(|s| s.bumped.is_some()) || fallback_bump {
                stats.bumps = stats.bumps.saturating_add(1);
            }
            if stepped.as_ref().is_some_and(|s| s.pushed.is_some()) || fallback_push {
                stats.pushes = stats.pushes.saturating_add(1);
            }
            let at_door = stepped.as_ref().is_some_and(|s| s.door.is_some());
            let at_goal = fighting.0.mind.walker.is_some_and(|w| w.arrived_beside)
                || scripts.state.goals.get(&id.0.0).is_some_and(|goal| {
                    let target = walk::on_floor_with_rules(&level.0, goal.point, rulebook);
                    let reach = goal.range.fmax(rulebook.scripts.moves.arrival_floor / UNIT);
                    math::flat_distance(player.0.origin, target) <= reach
                });
            if at_door {
                stats.door_ticks = stats.door_ticks.saturating_add(1);
            } else if !at_goal && step_dist <= WALKED {
                stats.stand_ticks = stats.stand_ticks.saturating_add(1);
            }
            if stepped.as_ref().is_some_and(|s| s.slid) {
                stats.slide_ticks = stats.slide_ticks.saturating_add(1);
            }
            if stepped.as_ref().is_some_and(|s| s.pass_through) {
                stats.pass_ticks = stats.pass_ticks.saturating_add(1);
            }
            if kotor_tried && stepped.is_none() && !floorless {
                stats.fallback_ticks = stats.fallback_ticks.saturating_add(1);
            }
            let chest = crate::combat::mind::chest_of(
                &player.0,
                super::bulk_of(placed_object.and_then(|o| o.facts.as_deref())),
            );
            let radius = space.fmin(rulebook.movement.body.half_width * UNIT);
            let chest_box = Extents {
                mins: [-radius, -radius, -0.1],
                maxs: [radius, radius, 0.1],
            };
            if level.0.collision.level().is_some_and(|lvl| {
                lvl.level_overlaps(scale(chest, UNIT), &chest_box, true, Contents::SOLID)
            }) {
                stats.solid_ticks = stats.solid_ticks.saturating_add(1);
            }
        }
        idle::check_with_rules(
            &mut player.0,
            &mut fighting.0,
            (&command, plays),
            &kit,
            &level.0.anims,
            (clock.time_ms, clock.msec),
            &mut rolls,
            rulebook,
        );
        for bodies in [&mut everyone, &mut outside, &mut beside_players] {
            if let Ok(at) = bodies.binary_search_by_key(&own, |body| body.entity) {
                bodies[at] = blocking(id.0, &player.0, placed_object, rulebook);
            }
        }
        if let Ok(at) = others.binary_search_by_key(&own, |other| other.entity) {
            others[at].legs = player.0.legs.anim;
        }
        // Swinging shows a mind-tricking character again, as firing does
        // (JA's saber attack event).
        if fighting.0.saber.current_move.attack() {
            fighting.0.force.tricked = 0;
        }
        // A creature opens what it runs into only as `opens_doors` has it.
        // A player's body opens nothing it runs into: KOTOR opens a door,
        // or leaves by one, only when it is used. A guest-driven companion
        // whose script took over (`seat.is_none()` and not seat 0 / `lent`)
        // keeps creature door-opening parity with AI companions.
        let guest_scripted_companion =
            seat.is_none() && avatar.is_some_and(|a| a.0 != LEADER_SEAT) && lent != Some(id.0);
        match keyed_by(avatar.map(|a| a.0), id.0, lent) {
            Some(_) if !guest_scripted_companion => {}
            None if avatar.is_some() && !guest_scripted_companion => {}
            _ if opens_doors(&fighting.0) => {
                // A door it touches it opens only where its walk leads
                // through it (`walk::heads_through`).
                let origin = player.0.origin;
                let opens = |entity: &u32| {
                    let door = (*entity & BODY == 0)
                        .then(|| level.0.placed().get(*entity as usize))
                        .flatten()
                        .filter(|object| object.kind == crate::module::ObjectKind::Door);
                    door.is_none_or(|panel| {
                        fighting.0.mind.walker.as_ref().is_some_and(|walker| {
                            walk::heads_through(&level.0, walker, origin, (*entity, panel))
                        })
                    })
                };
                bumped.0.extend(
                    touches
                        .into_iter()
                        .filter(opens)
                        .map(|entity| (id.0, entity)),
                );
            }
            _ => {}
        }
    }
    // The party keeps its personal spaces in a scene (`spaced`), after
    // every move, each where it then stands.
    if level.0.friendly_fire == FriendlyFire::Off && scene_party.len() > 1 {
        for spaced in &mut scene_party {
            if let Some((.., player, _)) = actors.iter().find(|(id, ..)| id.0 == spaced.id) {
                spaced.at = player.0.origin;
            }
        }
        let rest: Vec<(SimId, [f32; 3])> = actors
            .iter()
            .filter(|(.., fighting)| fighting.0.alive())
            .map(|(id, .., player, _)| (id.0, player.0.origin))
            .collect();
        spaced_pushes.extend(spaced(&level.0, &mut scene_party, &rest, rulebook));
    }
    // Idle bystanders pushed by a walker step aside smoothly (`Mind::yield_step`);
    // scene party personal-space separation (`spaced`) still places at once.
    let mut moved: Vec<SimId> = Vec::new();
    for (who, spot) in spaced_pushes {
        if moved.contains(&who) {
            continue;
        }
        moved.push(who);
        if let Some((.., player, _)) = actors.iter_mut().find(|(id, ..)| id.0 == who) {
            player.0.origin = spot;
            player.0.velocity = [0.0; 3];
        }
    }
    let until_ms = clock
        .time_ms
        .saturating_add(rulebook.walking.r#yield.duration_ms);
    for (by, who, spot) in walker_pushes {
        if moved.contains(&who) {
            continue;
        }
        moved.push(who);
        if let Some((.., fighting)) = actors.iter_mut().find(|(id, ..)| id.0 == who) {
            fighting.0.mind.yield_step = Some(crate::combat::ai::YieldStep {
                to: spot,
                by,
                until_ms,
            });
        }
    }
}

/// The bodies a move meets (`clear_of`): those given less the living ones
/// the mover already stands inside, and those ones' centres (units, seen
/// from above) with their entities.
pub struct Inside<'b> {
    pub bodies: std::borrow::Cow<'b, [Body]>,
    centres: Vec<([f32; 2], u32)>,
}

/// A body's round seen from above (units): its box's middle, and half its
/// width, as a body moving round across meets it (`collision::Bodies`).
pub(super) use sim_world::round_of;

/// Whether a creature no seat moves opens the doors it runs into: only
/// while it walks a route (KOTOR's open the doors their path goes
/// through; one fighting in place pushes no door open), and only alive.
/// A Sith on the Endar Spire, killed as his walk met end_door10_cut2, his
/// walk not yet cleared, opened it, and its scene, kept for a party
/// member's opening (`k_pend_room5_02`: IsObjectPartyMember of
/// GetLastOpenedBy), never played.
pub fn opens_doors(fighter: &crate::combat::Fighter) -> bool {
    fighter.mind.walker.is_some() && fighter.alive()
}

/// `bodies` less the living ones `mine` (a body's box) already stands inside:
/// a move is not held by a body it overlaps, so it walks out of it (JA's
/// traces hold a box inside another wherever a step leaves it inside, and
/// KOTOR moves no body out of another), and `Inside::hold_off` keeps it
/// from walking further in. Whichever of two overlapping bodies moves, it
/// meets the other alike. Bodies overlap as they meet, round across, as
/// KOTOR's creatures keep their personal space round them.
pub fn clear_of<'b>(mine: &Body, bodies: &'b [Body]) -> Inside<'b> {
    let (centre, reach) = round_of(mine);
    let overlap_centre = |other: &Body| -> Option<[f32; 2]> {
        if other.contents != Contents::BODY
            || other.entity == mine.entity
            || !(other.min[2] < mine.max[2] && mine.min[2] < other.max[2])
        {
            return None;
        }
        let (theirs, radius) = round_of(other);
        let dx = theirs[0] - centre[0];
        let dy = theirs[1] - centre[1];
        let sum = reach + radius;
        if !(dx.abs() <= sum && dy.abs() <= sum) {
            return None;
        }
        (math::flat_length([dx, dy, 0.0]) < sum).then_some(theirs)
    };
    let Some((first, first_centre)) = bodies
        .iter()
        .enumerate()
        .find_map(|(i, other)| overlap_centre(other).map(|theirs| (i, theirs)))
    else {
        return Inside {
            bodies: std::borrow::Cow::Borrowed(bodies),
            centres: Vec::new(),
        };
    };
    let mut kept = Vec::with_capacity(bodies.len().saturating_sub(1));
    kept.extend_from_slice(&bodies[..first]);
    let mut centres = vec![(first_centre, bodies[first].entity)];
    for other in &bodies[first + 1..] {
        if let Some(theirs) = overlap_centre(other) {
            centres.push((theirs, other.entity));
        } else {
            kept.push(*other);
        }
    }
    Inside {
        bodies: std::borrow::Cow::Owned(kept),
        centres,
    }
}

/// How far round a body (metres, across) another counts as touching it:
/// twice the gap a trace stops short of a plane, as a move stopped by it
/// leaves them.
const TOUCH: f32 = 2.0 * collision::CONTACT_GAP;

/// The box `clear_of` weighs a body by: a seat's player's grown across by
/// `TOUCH`, so a body it touches counts as one it stands inside; a
/// creature's as it is.
pub fn met_as(mine: &Body, seated: bool) -> Body {
    let mut grown = *mine;
    if seated {
        for axis in 0..2 {
            grown.min[axis] -= TOUCH;
            grown.max[axis] += TOUCH;
        }
    }
    grown
}

impl Inside<'_> {
    /// The entities of the bodies the move stood inside (or, a seat's
    /// player, touched), which `hold_off` holds it off rather than a trace.
    pub(crate) fn entities(&self) -> impl Iterator<Item = u32> + '_ {
        self.centres.iter().map(|(_, entity)| *entity)
    }

    /// A move from `before` that took `ps` deeper into a body it stood
    /// inside (nearer its centre) keeps only its part round that body (the
    /// part toward its centre taken off), when `clear` lets a box go there
    /// from `before` (a seat's player's, `movement`); else it is taken back
    /// across the floor. It walks out of the other or round it, never into
    /// it, as a trace stopped by the round slides round it. Weighed as
    /// boxes, a step off a box's corner was deeper across one face, and a
    /// body between two others' corners had no way out but back (the Exile
    /// held by the royal soldiers out of Onderon's palace gas room).
    ///
    /// A seat's player weighs it as K1's player meets a creature
    /// (Q-0267), by their personal spaces (`spaces`: the two summed, units,
    /// by the other's entity): deeper only nearer its centre than both.
    /// Freyyr standing in the mouth of a nook of Chuundar's throne room
    /// left the player no way out past him on either side, where K1's
    /// spaces leave a body's width. Taken back whole, a player pressed
    /// between a wall and a body it overlapped (Freyyr, come up to talk
    /// there) never got out: every way its walk tried led nearer him.
    pub fn hold_off(
        &self,
        before: [f32; 3],
        ps: &mut MotionState,
        spaces: Option<&dyn Fn(u32) -> f32>,
        clear: impl Fn([f32; 3], [f32; 3]) -> bool,
    ) {
        // Nearer the centre of one it stood inside than it stood (and, for
        // a seat's player, than their spaces), by the step `moved` (weighed
        // from the centre, where a step round it is not lost to the
        // coordinates' rounding far from the origin).
        let from: Vec<([f32; 2], f32)> = self
            .centres
            .iter()
            .map(|(centre, entity)| {
                let rel = [before[0] - centre[0], before[1] - centre[1]];
                let near = rel[0] * rel[0] + rel[1] * rel[1];
                let near = spaces.map_or(near, |spaces| {
                    let s = spaces(*entity);
                    near.fmin(s * s)
                });
                (rel, near)
            })
            .collect();
        let deeper = |moved: [f32; 2]| {
            from.iter().any(|(rel, near)| {
                let at = [rel[0] + moved[0], rel[1] + moved[1]];
                at[0] * at[0] + at[1] * at[1] < *near
            })
        };
        let mut moved = [ps.origin[0] - before[0], ps.origin[1] - before[1]];
        if !deeper(moved) {
            return;
        }
        let mut velocity = [ps.velocity[0], ps.velocity[1]];
        for (rel, _) in &from {
            let length = math::flat_length([rel[0], rel[1], 0.0]);
            if length <= f32::EPSILON {
                continue;
            }
            let out = [rel[0] / length, rel[1] / length];
            for v in [&mut moved, &mut velocity] {
                let toward = v[0] * out[0] + v[1] * out[1];
                if toward < 0.0 {
                    v[0] -= toward * out[0];
                    v[1] -= toward * out[1];
                }
            }
        }
        let along = [before[0] + moved[0], before[1] + moved[1], ps.origin[2]];
        if !deeper(moved) && clear(before, along) {
            ps.origin = along;
            ps.velocity[0] = velocity[0];
            ps.velocity[1] = velocity[1];
        } else {
            ps.origin[0] = before[0];
            ps.origin[1] = before[1];
            ps.velocity[0] = 0.0;
            ps.velocity[1] = 0.0;
        }
    }
}

/// Whether a seat's player's step along a body it stands inside
/// (`Inside::hold_off`) goes from `from` to `to` (origins, units) through
/// `world` and the other `bodies` (`own` its own) unstopped. A box the
/// level already holds where it stood (pressed into a walkmesh edge's
/// wall) is weighed by the bodies alone: the step was the level's own
/// move (`motion::move_body`), and a trace begun inside the wall stopped
/// every one. Juhani, back at her post by Dantooine's council chamber
/// wall, held the player between her box and the wall for good. Such a
/// step must still keep the body's waist out of the level's walls
/// (`ground_nav::waist_passes`), as KOTOR's walker never leaves its
/// walkmesh.
pub fn slides_clear(
    world: &dyn CollisionWorld,
    bodies: &[Body],
    own: u32,
    (from, to): ([f32; 3], [f32; 3]),
    maxs_z: f32,
) -> bool {
    if standing_clear(world, from, from, maxs_z) {
        return standing_clear(&Bodies::new(world, bodies).skipping(own), from, to, maxs_z);
    }
    let open = collision::BoxWorld::new();
    standing_clear(&Bodies::new(&open, bodies).skipping(own), from, to, maxs_z)
        && super::ground_nav::waist_passes(world, from, to)
}

/// Whether a standing body (its top `maxs_z` units over its origin) goes
/// from `from` to `to` (origins, units) through `world` unstopped, swept as
/// `motion::move_body` moves it: its box round across
/// (`collision::Shape::Upright`). Weighed as the square box, a body beside
/// a slanting wall stood in it by the box's corner, so its step along a
/// body was weighed by the bodies alone (`slides_clear`) and went into the
/// wall; buried there, every move out was taken back (Kashyyyk's Upper
/// Shadowlands, the player between two tach in the pass to the repulsor
/// field).
pub fn standing_clear(
    world: &dyn CollisionWorld,
    from: [f32; 3],
    to: [f32; 3],
    maxs_z: f32,
) -> bool {
    let half = motion::HALF_WIDTH * UNIT;
    let shape = collision::Shape::Upright(Extents {
        mins: [-half, -half, motion::SOLE_Z * UNIT],
        maxs: [half, half, maxs_z * UNIT],
    });
    let trace = world.sweep(
        scale(from, UNIT),
        scale(to, UNIT),
        &shape,
        Contents::PLAYER_SOLID,
    );
    !trace.start_solid && trace.fraction >= 1.0
}

/// Whether a body standing at `origin` (units, its top `maxs_z` units over
/// it) is buried in `world` where KOTOR's walker stands: its box starts in
/// the level's solid (a chair it was put at to sit), while the walker has
/// room and a floor. With a walkmesh (`nav`) the floor is the walkmesh's,
/// within a step of the soles, and the room is the walkmesh's too
/// (`install::walker_has_room`), as the executables put a creature at the
/// walkmesh's height on every update and test no drawn geometry. Without
/// one, a point a body high is free over a walkable floor within a step
/// below.
pub fn tucked(
    world: &dyn CollisionWorld,
    nav: Option<&collision::nav::NavMesh>,
    origin: [f32; 3],
    maxs_z: f32,
) -> bool {
    let at = scale(origin, UNIT);
    let half = motion::HALF_WIDTH * UNIT;
    let body = Extents {
        mins: [-half, -half, motion::SOLE_Z * UNIT],
        maxs: [half, half, maxs_z * UNIT],
    };
    if !world.trace(at, at, &body, Contents::PLAYER_SOLID).all_solid {
        return false;
    }
    if let Some(nav) = nav {
        let soles = at[2] + motion::SOLE_Z * UNIT;
        let step = motion::STEP_HEIGHT * UNIT;
        return nav
            .height([at[0], at[1], soles], step, step)
            .is_some_and(|floor| (floor - soles).abs() <= step)
            && crate::install::walker_has_room(world, at, maxs_z);
    }
    let point = crate::install::WALKER_HALF_WIDTH_M;
    let walker = Extents {
        mins: [-point, -point, motion::SOLE_Z * UNIT],
        maxs: [point, point, maxs_z * UNIT],
    };
    let below = [at[0], at[1], at[2] - motion::STEP_HEIGHT * UNIT];
    let floor = world.trace(at, below, &walker, Contents::PLAYER_SOLID);
    !floor.start_solid && floor.fraction < 1.0 && floor.plane.normal[2] >= motion::WALKABLE_NORMAL_Z
}

/// This step's faces under the placeables play made (`MadeFaces`).
pub(super) fn made_faces(
    level: Res<Static>,
    mut faces: ResMut<MadeFaces>,
    made: Query<(&Object, &Placed), Without<Player>>,
) {
    let placed = level.0.placed().len() as u32;
    let mut objects: Vec<(u32, [f32; 3], Option<Arc<ObjectData>>)> = made
        .iter()
        .filter(|(object, _)| object.kind == ObjectKind::Placeable && object.index >= placed)
        .map(|(object, at)| (object.index, at.0, object.facts.clone()))
        .collect();
    objects.sort_by_key(|(index, ..)| *index);
    let places: Vec<(u32, [f32; 3])> = objects.iter().map(|(index, at, _)| (*index, *at)).collect();
    let facts = |index: u32| {
        objects
            .iter()
            .find(|(of, ..)| *of == index)
            .and_then(|(.., facts)| facts.clone())
    };
    let MadeFaces(now, walls) = &mut *faces;
    let walled = walls.faces(&level.0, &places, &facts);
    if !Arc::ptr_eq(now, walled) {
        *now = walled.clone();
    }
}

/// Whether a creature walking in `module` pushes an idle creature in its
/// way aside (`walk::Met::push`). KOTOR 2's walker does: its executable
/// checks whether the creature met may be bumped and moves it out of the
/// way. KOTOR 1's executable has no such step, so its walkers bump into
/// every creature they meet and go round it. In KOTOR 1 the Ebon Hawk's
/// gizkas, wandering about, pushed the crew off their places (issue 393).
/// The proving grounds and stages of neither game push as KOTOR 2 does.
pub(super) fn pushes_aside(module: &crate::module::ModuleData) -> bool {
    module.game != K1
}

/// `ModuleData::game` for KOTOR 1.
const K1: &str = "k1";

/// A party member standing in a scene, as `spaced` weighs it: where it
/// stands (units), its personal space (metres), and whether a seat's
/// player drives it.
struct Spaced {
    id: SimId,
    at: [f32; 3],
    space: f32,
    seat: bool,
}

/// Where the party's standing bodies in a scene are pushed aside to, so
/// none stands within another's personal space. KOTOR's creatures never
/// come nearer each other than their two personal spaces, the party's
/// included (its walkers bump or push aside every creature they meet,
/// Q-0267). Ours can still stand inside each other when a conversation
/// stops them: one walked through the other after being stuck against it
/// (`jams`), or two companions were put on one spot (Mission and Carth,
/// issue 41). In a
/// scene, where KOTOR's rules hold, the one of each such pair is pushed
/// aside as KOTOR's walker pushes an idle creature it meets
/// (`walk::pushed_aside`): straight out from the other, past their two
/// spaces and the push's margin, onto the first free spot on the mesh, at
/// once. A companion is pushed before a seat's player, the later of two
/// alike; one with no free spot stays. In id order, each pair as the
/// pushes before left it.
fn spaced(
    level: &Level,
    party: &mut [Spaced],
    rest: &[(SimId, [f32; 3])],
    book: &rules::RuleBook,
) -> Vec<(SimId, [f32; 3])> {
    let mut pushes = Vec::new();
    for i in 0..party.len() {
        for j in i + 1..party.len() {
            let (a, b) = (&party[i], &party[j]);
            let spaces = a.space + b.space;
            let tall = motion::STAND_HEIGHT - motion::SOLE_Z;
            if math::flat_distance(a.at, b.at) >= spaces / UNIT || (a.at[2] - b.at[2]).abs() >= tall
            {
                continue;
            }
            let (from, mover) = if a.seat && !b.seat {
                (i, j)
            } else if b.seat && !a.seat {
                (j, i)
            } else {
                (i, j)
            };
            let (at, body) = (party[from].at, party[mover].at);
            // Away from the other (the way `pushed_aside` pushes out from
            // runs back from it): straight out; one standing on the other
            // goes to its right as it faces +X.
            let out = [body[0] - at[0], body[1] - at[1]];
            let away = if math::flat_length([out[0], out[1], 0.0]) < f32::EPSILON {
                [at[0] - 1.0, at[1], at[2]]
            } else {
                [at[0] - out[0], at[1] - out[1], at[2]]
            };
            let who = party[mover].id;
            let others: Vec<[f32; 3]> = rest
                .iter()
                .filter(|(id, _)| *id != who)
                .map(|(id, origin)| {
                    party
                        .iter()
                        .find(|spaced| spaced.id == *id)
                        .map_or(*origin, |spaced| spaced.at)
                })
                .collect();
            if let Some(spot) =
                walk::pushed_aside_with_rules(level, at, away, body, spaces, &others, book)
            {
                party[mover].at = spot;
                pushes.push((who, spot));
            }
        }
    }
    pushes
}

/// Which living bodies a move passes through (`move_actors`).
#[derive(Clone, Copy)]
enum Passes {
    None,
    /// Every party member's.
    Party,
    /// The companions' only: a body a seat's player moves stays solid.
    Companions,
}

/// A character's personal space (metres): its appearance's `perspace`
/// (`module::ObjectData::personal_space`), else a humanoid's.
pub(super) fn personal_space(object: Option<&Object>) -> f32 {
    super::personal_space_of(object.and_then(|object| object.facts.as_deref()))
}
