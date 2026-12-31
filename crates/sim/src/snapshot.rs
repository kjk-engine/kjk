//! A snapshot is the sim's state after a tick, as plain values. It is the
//! only thing that leaves the sim: render, UI and audio read snapshots, a
//! save is one, a client will receive them. What is absent from a snapshot
//! cannot reach any of them.
//!
//! It is complete: `SimWorld::from_snapshot` rebuilds a world that steps
//! exactly as the original would have.

use crate::math::DetFloat as _;
use std::cell::RefCell;
use std::fmt;
use std::sync::{Arc, Mutex, OnceLock, Weak};

use script_ncs::vm::ObjectId;
pub use sim_core::{CellId, SimId, SnapshotHash};
pub use sim_world::{Absence, Absent};

use crate::combat::bar::BarSimExt as _;
use crate::combat::fighter::{FighterSimExt as _, Life};
use crate::combat::force::ChannelSimExt as _;
use crate::combat::missiles::MissileWire as _;
use crate::combat::picks::PicksWire as _;
use crate::combat::sheet::SheetSimExt as _;
use crate::combat::{Fighter, Missile, Sheet};
use crate::input::Seat;
use crate::inventory::Goods;
use crate::module::ObjectKind;
use crate::motion::{Anim, Ground, MotionState, Part};
use crate::reconcile::Origin;
use crate::rng::SimRng;
use crate::script::dialogue::{Conversation, Told};
use crate::visitors::Visitors;
use crate::wire::{DecodeError, Reader, Stored, Versions, Writer, read_fixed, write_fixed};

mod redact;

use redact::Named;
pub use redact::{NOBODY, Redacted, Unknown};

const MAGIC: &[u8; 4] = b"KJKS";
/// How many entities a client can make by itself in a cell where it is not told the next free
/// number (`Snapshot::encode_head_unknown`).
const NUMBERS_OF_CLIENT: u32 = 1 << 16;
/// Bump when the encoding changes: old snapshots then refuse to decode
/// instead of decoding wrong. 2: avatars carry their movement state (I13).
/// 3: the module, its objects, the transition asked for, the modules left
/// (I14). 4: characters fight: avatars and creatures carry a fighter
/// (and creatures their movement), avatars their sheet (I23). 5: fighters
/// carry their saber and Force states. 6: and their mind (I27) and their
/// blaster special (`combat::specials`). 7: sheets carry their race and
/// guards by damage type, weapons a bonus against a race. 8: fighters carry
/// their skeleton's pose, blade trails and swing, the saber's lock, throw,
/// kick and bolt cooldown (I24). 9: grenades: carried on sheets, thrown
/// and suffered on fighters, in flight on missiles. 10: weapons carry their
/// reach. 11: sheets their skills, minds when they become aware. 12:
/// sheets carry four kinds of items, fighters their pack (`combat::items`).
/// 13: fighters carry KOTOR's effects on them (`combat::effects`). 14: and
/// the blade hits held for them (I25, C19's defender grace). 15: sheets an
/// attack modifier, packs a stim's vitality and a poison its poisoner.
/// 16: events carry the weapon that struck (I22 C20's sparks). 17: and
/// where a block happened (its flare). 18: a bolt held for its target's
/// grace (C19 for bolts). 19: a pose's blend carries the blend it began in
/// (CHARACTER-LOOK). 20: effects carry the lasting effects scripts apply
/// (`combat::effects::Lasting`). 21: events a script's visual effect
/// (`Outcome::Visual`); objects a sound's volume, the area its sound. 23:
/// the conversations, barks and custom tokens everyone sees (I18). 24: the
/// objects made in play, here and stashed (I19, `Spawned`). 25:
/// containers: objects carry the slots taken from them, the tail what each
/// seat carries (I21). 26: the goods: the party's gold and items, trades and
/// their stores' stock (I19, `inventory::Goods`); what a seat took from
/// containers is the party's items, no longer a list of its own. 27: the
/// story's progress everyone sees: the journal and the party's XP (I19).
/// 28: objects carry their lock as scripts, keys and Security leave it
/// (`ObjectState::lock`). 29: an object made in play carries its facing
/// (`Spawned::yaw`: a made placeable's, which its collision and its model
/// turn by). 30: sheets carry their alignment (`Sheet::good_evil`). 31:
/// co-op (I30, I31): minds carry the seat that
/// drives them (P2, `Mind::driver`) and whether a driven one is steered
/// (`Mind::steered`, so a client predicts it as the authority moves it); a
/// module's place carries the players it was planned for (P21,
/// `Place::players`), and the head the seats the session holds
/// (`seats_held`); conversations carry who asked and the other seats'
/// markers (P6, P8); fighters fall: `Life::Downed` and its record
/// (`Fighter::fallen`, who revives it); the tail carries when the whole
/// party went down (`lost`; P11–P13) and the party's calls: in combat, a
/// break's caller, a ready check (`world::party`). 32: the tail carries the
/// modules left by their BLAKE3 (`Stash::digest`), their bytes come last, and
/// the hash leaves those bytes out (the digest stands for them). 33: the
/// tail carries the minigame in play (`minigame::Course`); objects a
/// sound's speed scripts fixed, how often they started it and how long
/// their stop fades it (`ObjectState::pitch`, `plays`, `fade`). 34: the
/// room clip a script plays (`AreaSound::rooms`). 35: the head carries the
/// screen's fade as scripts, the engine and conversations' lines set it
/// (`Fade`, with its lock and whether a line set it) and the engine's fade
/// in at a module's beginning (`WorldFadeIn`). 36: the tail carries the
/// companion leading the party in the first seat's hands (`leading`). 37: a
/// minigame's co-op: a race's run per seat with its globals and finish,
/// the turret's gunners, the module a race holds, each bolt's gunner; a
/// fighter's lasting effects may be a visual (`Modifies::Visual`). 38:
/// conversations carry the placed camera a script cut to
/// (`SetDialogPlaceableCamera`). 39: a shield up carries the damage types it
/// takes (`combat::items::Shielded`); a poison carries its course
/// (`combat::items::Course`), and the abilities poisons drained
/// (`Pack::drained`). 40: both together (main's cameras with the second
/// engine-smells batch).
/// 41: a poison carries the script effect it came linked in
/// (`Poisoned::link`). 42: the tail carries the pazaak match a script
/// started (`pazaak::Match`); a fighter's pack its last item used, a heal
/// under way its row and the use Use Item asked for (`combat::items::Pack`);
/// the goods' items their upgrades fitted (`inventory::Item::upgrades`); a
/// sheet's weapons how they are held (`Weapon::build`).
/// 43: sheets carry what worn items add to skills (`Sheet::item_skills`);
/// objects their trap's state (`ObjectState::trap`); fighters their
/// stealth and skill buttons (`Fighter::covert`).
/// 44: the tail carries who each seat's player is (`persona`), the progress
/// the careers (`Progress::careers`).
/// 45: an object's state the hit points it lost (`ObjectState::damage`:
/// bashing); the tail carries what the party explored of each area's
/// map (`fog`).
/// 46: an object's state a placeable's animation state (`ObjectState::state`,
/// `look`); the tail carries the scripts' visual effects on doors and
/// placeables (`visuals`).
/// 47: sheets carry what worn items give in place of their skills
/// (`Sheet::gear`); weapons their typed extras, massive criticals, on-hit
/// effects, Mighty, enhancement and traits, a bonus against a side
/// (`gear::Versus`); fighters' effects their worn immunities, traits and
/// regeneration (`Effects::worn_immune`); the goods' items TSL's upgrades
/// fitted (`inventory::Item::fitted`). 47: what play made carries what a
/// container made with its own goods holds (`Spawned::holds`: a dead
/// creature's remains).
/// 49: an entity with a lifetime carries how it goes (`Going`: the part of
/// it gone to scripts, only drawn, and the part drawn fading out), as
/// `DestroyObject`'s `bNoFade` and `fDelayUntilFade` ask.
/// 50: an entity a destroy took away is out of the world at once; the tail
/// carries it as it went while it is drawn going (`departing`), and a
/// lifetime how it goes (`EntityState::going`: fading in the world, the
/// dead, or departing after, what a destroy takes).
/// 51: the progress carries the XP the party's latest kills gave
/// (`Progress::kills`). 52: and the party's latest statuses
/// (`Progress::statuses`).
/// 53: a bolt says whether a script fired it (`combat::Missile::scripted`).
/// 54: a fighter says who has its weapon out or away (`combat::Sheath`).
/// 55: the pazaak match says whose it is (`pazaak::Match::player`).
/// 56: a conversation's listener, joined bodies, party, lock, request, wait
/// and the match its line dealt (private conversations); the pazaak
/// matches, each player's, and a match's pause, its player's seat dropped
/// and its hurt (`pazaak::Match::paused`, `away`, `hurt`), and who watches
/// it (`watchers`).
/// 57: a creature's mind carries its pacing (`combat::pace`, a blade
/// wielder's; `combat::troop`, a gunner's); a swing carries when its
/// holder's last attack began (`saber::sweep::Swing::struck_ms`).
/// 58: a conversation carries its camera angle, the default-angle table's
/// place, step and direction, the angles its nodes were given, the line's
/// listener, the previous line's pair and the turn and head-follow locks;
/// a walker carries its bumps and the body it last bumped into (scene
/// mode, `walk::Walker::bumps`).
/// 59: the head carries the video effect scripts enabled
/// (`EnableVideoEffect`: a `videoeffects.2da` row).
/// 60: a status may be TSL's influence a companion gained or lost
/// (`StatusKind::Influence`).
/// 61: a lasting effect carries when it took hold (`Lasting::at`) and may
/// be a KOTOR state or TSL's effects (`Modifies::State`, `Blind`, `Fury`,
/// …); a fighter's effects carry Fury's kills (`Effects::fury`), its Force
/// the state holding it (`ForceState::state`, `state_until`).
/// 62: a sheet carries TSL's bonus Force points, base save bonuses and Form
/// in use (`Sheet::bonus_fp`, `save_bonus`, `form`); a fighter its fake
/// combat and its flourish's wait (`Fighter::fake_until`,
/// `flourish_ready`), its Force TSL's regeneration's carry
/// (`ForceState::fp_carry`); a status may be the most Force points raised
/// or lowered (`StatusKind::MaxForcePoints`).
/// 63: a fighter carries the body scripts made it for good (`combat::Look`:
/// `ChangeObjectAppearance`, `DuplicateHeadAppearance`); the progress the
/// feedback floating over objects (`Progress::feedback`,
/// `DisplayFeedBackText`); the tail the in-game screens as scripts leave
/// them (`Screens`: the map jammed, the map page's return button).
/// 64: a minigame's course carries the jump key held, the swoop's jump
/// speed and the bump that holds its speed (TSL's races), and each
/// obstacle whether a script took it off the course.
/// 65: the screens whether TSL's Bao-Dur has been met
/// (`Screens::bao_dur_met`). 66: the items lying on the area's floor
/// (`Goods::floor`). 67: a player carries its last command's crosshair
/// line (`MotionState::command_aim`, `Command::aim`), and so does a
/// fighter's last command.
/// 68: a conversation carries its walk through TSL's alien speech's
/// variants and the variant each entry took (`Conversation::voice_cursor`,
/// `voices`).
/// 69: an item's flag that no one may put it on (`Item::non_equippable`).
/// 70: a pistol in each hand: the left gun's timer, its turn, the hands of the
/// last shot and a Rapid Shot's left shot still to fire (`Shooting::off_ms`,
/// `next_off`, `hands`, `off_burst`).
/// 71: a container no longer carries the slots taken from it
/// (`ObjectState::taken`); the goods carry what each container held open holds.
/// 72: a swing's contact keeps whether its chance to be turned was drawn
/// (`Contact::drawn`).
/// 73: a snapshot carries the seats' remote droids (`Snapshot::remotes`). Old
/// saves: old saves hold no droids: the world makes a seat's again each step.
/// 74: a fighter's item use says whether its action began it (`Pack::ordered`).
/// Old saves: old saves read `ordered = false`: a use under way in one was a
/// button's.
/// 75: an effect's modification may be an icon linked to it (`Modifies::Icon`,
/// index 30). Old saves: old saves read as they are: no effect in them carries
/// an icon.
/// 76: a sheet carries the feat attacks its wearer chose
/// (`combat::picks::Picks`). Old saves: old saves read no choices: guns take
/// their own line, two blades and double-bladed weapons carry none.
/// 77: a sheet's choices carry the item kind picked for each key, and a pack
/// whether a pick dropped the grenade charge (`Picks::items`,
/// `Pack::charge_off`). Old saves: old saves read no item picks and no dropped
/// charge: each key uses what it did.
/// 78: a remote droid carries its view's pitch and where its last shock bolt
/// stopped (`Remote::pitch`, `Remote::bolt_to`). Old saves: old saves read a
/// level view and the last bolt stopped at the droid: a save holds no droid,
/// the world makes them again each step.
/// 79: the snapshot and each module left keep the placements' roster as
/// installed (`Snapshot::roster`). Old saves: old saves read no roster: trusted
/// as before.
/// 80: a conversation carries when its camera clip began
/// (`Conversation::clip_from_ms`), and a fighter when a script's push last
/// threw it (`Fighter::blasted_ms`). Old saves: old snapshots read
/// `clip_from_ms = 0` and `blasted_ms = 0`: no camera clip playing, no body
/// blasted.
/// 81: a snapshot carries the scripts' standing changes (`Snapshot::standing`),
/// which the view reads hostility by. Old saves: old snapshots read no standing
/// changes; the next step makes them again from the scripts' state, which the
/// save holds.
/// 82: a shield up carries its effect's id, vulnerable types, resistance and
/// whether it has no end (`Shielded`). Old saves: an old snapshot's shield
/// reads as an item's own (no effect id, no vulnerable types, no cap on a hit),
/// as it drained before..
/// 83: a lasting effect may be haste's own part, a concealment or a spell
/// immunity (`Modifies::Haste`, `Concealment`, `SpellImmunity`). Old saves: old
/// snapshots read as they are: the new kinds are new indices after the old,
/// which no old snapshot holds.
/// 84: a lasting effect keeps a third integer (`Lasting::third`: a damage
/// reduction's limit left, a damage shield's damage type), and may be an
/// invisibility, a damage reduction or a damage shield
/// (`Modifies::Invisibility`, `DamageReduction`, `DamageShield`). Old saves:
/// old snapshots read `third = 0` (no limit), and hold none of the new kinds,
/// which are new indices after the old.
/// 85: the goods carry ChangeItemCost's multipliers by base item
/// (`Goods::costs`), and a lasting effect may be a blaster deflection change
/// (`Modifies::BlasterDeflection`). Old saves: old snapshots read no cost
/// multipliers (every value as its template's), and hold none of the new kind,
/// a new index after the old.
/// 86: a poison's course no longer carries the drained points' own time
/// (`items::Course::drain_ms`): they end with the poison. The course is written
/// in the snapshot (a fighter's poison) and in the save's scripts section (a
/// script's `Effect::Poison`); both read it by the snapshot's version, the
/// scripts section by the one `Save::decode_versioned` just read from the
/// snapshot. Old saves: old saves skip the course's drain time, in the snapshot
/// and in the save's scripts section alike; points already drained keep the
/// time they were given.
/// 87: the tail carries solo mode (`solo`), for the HUD's solo toggle and the
/// solo key. Old saves: old saves read `solo = false`; the scripts' party
/// table, saved as before, sets it again on the first step.
/// 88: the story's progress shows the skill points each character left unspent
/// (`Progress::unspent`). Old saves: old saves read none shown: the first step
/// shows those the scripts' state kept.
/// 89: the goods carry the facts of the items in play the module's catalog
/// lacks (`Goods::known`), by template. Old saves: old saves read no known
/// facts in the goods: the next step's goods carry them again from the script
/// state.
/// 90: the tail names TSL's puppets in the party (`puppets`), which follow the
/// first seat but are no member the HUD lists or the leader key picks; the map
/// page's return button carries why a return to the Ebon Hawk is refused
/// (`Transit::refused`). Old saves: old saves read no puppets and no refusal:
/// the next step finds both again.
/// 91: the area's sound carries the clip scripts play on each room
/// (`AreaSound::rooms`), not only the last one played. Old saves: old saves
/// read as before: the one room clip's flag byte reads as a count of one.
/// 92: shooting carries its bloom, kick and last shot's time (`combat::bloom`).
/// Old saves: old saves read no bloom and no kick: no shot in a save is
/// mid-burst.
/// 93: a body keeps the character it keeps running into and those it walks
/// through (`MotionState::jam`). Old saves: old saves read an empty `jam`:
/// nobody is running into anyone, and nobody walks through anyone.
/// 94: the goods list the module's empty containers (`Goods::empty`). Old
/// saves: old saves read no container as empty; the next step that gathers the
/// goods lists them again.
/// 95: the world keeps the session's saber rules (`Snapshot::saber_rules`) and
/// a saber its duel meters and timers (`SaberState::duel`: points, mishaps, the
/// block and perfect window, fakes, stance, wear, the refill and guard timers);
/// a command its held duel bits (`Command::holds`). Old saves: old saves read
/// JA's rules and full, unhurried duel meters: no save was made under a duel
/// mode, and a kept command held no duel bits; a snapshot or replay naming the
/// plain duel mode MD (number 1, no longer offered) reads MDA.
/// 96: a fighter carries its stance set and the one it waits for
/// (`Fighter::stance_set`, `stance_queued`), and each part of its pose the
/// sequence it plays in place of its animation's own (`Shown::plays`). Old
/// saves: old saves read no stance set, none waited for and every part playing
/// its animation's own sequence: no save was made with stance sets in the sim.
/// 97: a saber keeps the perfect parry it plays with its start and end
/// (`Duel::parry`, `parry_at`, `parry_until`) and no sprint fuel (`Duel::fuel`,
/// `fuel_at`), and a stance set numbers 61 sequences, the moving guards and the
/// perfect parries after the first 28 (`Shown::plays`). Old saves: old saves
/// (the pre-release v0.17.1-md-rc.1's) read no perfect parry playing and drop
/// the sprint's fuel and its timer; a sequence of a stance set keeps its set
/// and its place among the first 28.
/// 98: a fighter's weapon may be drawn by its player (`Sheath::Drawn`, byte 4).
/// Old saves: old saves never hold byte 4 and read unchanged: no weapon in them
/// was drawn by its player.
/// 99: a command's selected power is a `spells.2da` row of two bytes
/// (`Command::force`), and a sheet's picks keep the melee line chosen for fists
/// and a stun baton (`Picks::hands`). Old saves: old snapshots read the
/// selected power's one byte as the same row, and no melee line chosen for
/// fists.
/// 100: a sheet keeps its action bar: six slots, the powers hidden from the
/// power wheel, the lower tiers shown on it, what the bar's own fill has seen,
/// and whether that fill has run (`Sheet::bar`). Old saves: old snapshots read
/// an empty action bar that has not been filled yet.
/// 101: a fighter's pack keeps whether its player has a grenade readied, and
/// whether readying it holstered the weapon (`Pack::readied`, `Pack::redraw`).
/// Old saves: old snapshots read no grenade readied.
/// 102: a sheet's worn gear keeps the kinds of item worn that bar or allow
/// Force powers (`Gear::force_items`). Old saves: old snapshots read no item
/// worn that bars a power; the mask is set again the next time the character's
/// equipment changes.
/// 103: a bolt keeps whether a Power Blast fired it (`Missile::power`). Old
/// saves: old saves read `power = false`: a bolt in flight in a save is drawn
/// as a plain bolt.
/// 104: a saber keeps one bar of block points (`Duel::points`) and no mishap
/// count, fatigued mark, drained mark or decay time (`Duel::mishap`,
/// `fatigued`, `drained`, `decay_at`). Old saves: old saves drop the mishap
/// count, the fatigued and drained flags and the decay time; block points are
/// kept.
/// 105: a blade wielder's pace keeps when its target began to back away, when
/// it last did and when the pace last thought, its sidestep's end and side, and
/// when its choice may change again, since when its target has held a block,
/// when it won its last saber lock, and whether it was in a lock, is backing
/// off or has rested (`Pace::receding_since`, `receding_last`, `last_look`,
/// `sidestep_until`, `sidestep_side`, `decided_until`, `decided_way`,
/// `block_since`, `lock_won_at`, and one byte of flags for `locked`,
/// `backing_off` and `rested`) and its keys for crouching or jumping, the
/// alternate attack and the kick (`Keys::up`, `Keys::alt`, `Keys::kick`, and
/// how many kicks it has pressed against the held block and when it pressed the
/// last, and when it last waited for its own swing to end before a kick
/// (`Pace::kick_tries`, `Pace::kick_last`, `Pace::kick_wait`), and since when
/// its target has stood off the walkable floor and on it again, the jumps it
/// tried, when it may try the next, whether it backs off for a run at the
/// perch, the spot it hides at and when it looks again, and whether it switched
/// to its ranged weapon (`Pace::off_floor_since`, `floor_since`, `jump_tries`,
/// `jump_at`, `run_up`, `hide_at`, `look_at`, `swapped`), and its tier, the
/// tier the bench forced on it, its chain limit, when its rest between attacks
/// ends, whether its swing was under way, the special move it presses the keys
/// of and since when, the last one it started and when it may start one again
/// (`Pace::tier`, `forced`, `chain_limit`, `rest_until`, `swung`, `special`,
/// `special_since`, `last_special`, `special_after`), when it may start its
/// next Force power and whether the Force Push it started is the first half of
/// a boss's push and charge (`Pace::power_at`, `Pace::push_then_charge`), and
/// its charge: how far it has come, when its wind-up ends or the run is given
/// up, whom it is at, whether it ends with the lunge and when it may charge
/// again (`Pace::charge`, `Pace::charge_until`, `Pace::charge_foe`,
/// `Pace::charge_lunge`, `Pace::again_at`). A blade wielder's duel also keeps
/// when its wind-up ends and whether its charge is under way and when its swing
/// under way began, its wind-up included (`Duel::windup_until`,
/// `Duel::charging`, `Duel::swing_began`). Old saves: old saves read the
/// forty-two new pace fields and the three new duel fields as zero: no
/// sidestep, no kept choice, no backing target, no block, no won lock, no rest,
/// no kick, no kick count, no wait for a swing, no charge, no wait before one,
/// no tier, no rest and no special move, no wait before a Force power, no push
/// before a charge, no swing begun, no target off the floor, no jump tried, no
/// hiding spot and no switch of weapon.
/// 106: the world keeps whether the session plays with targeted blocks
/// (`Snapshot::targeted_blocks`), the player's choice at the start of a game,
/// which counts only under the Advanced rules. Each saber keeps the last camera
/// turn of the body that holds block (`SaberState::turn`), which targeted
/// blocks read as the player's aim. Each hit a fighter's grace holds back keeps
/// the striker's move when the blade met the body (`Held::swung`), which
/// targeted blocks read the swing's side from. Each saber keeps the move of the
/// swing whose ordinary block a late press of attack may still make perfect
/// (`Duel::late_swing`). Old saves: old saves read the flag as off, so a game
/// started before this update plays without targeted blocks, every saber reads
/// with no camera turn, every held hit reads with the ready move, which has no
/// side, and every saber reads with no late swing.
/// 107: the tail names the companions standing out of the party in one of the
/// party's bases (`waiting`), for the in-game pages; and a part's played number
/// counts 68 places for each stance set instead of 61 (`stance::Played`). Old
/// saves: old saves read no companions waiting: the next step makes them again
/// from the scripts' party table; and old saves read each set's place at the
/// same place of the same set, and JA's broken parries and attempts after the
/// last set keep their meaning (`Played::of_sets_without_gaits`).
/// 108: a character's Force state keeps when its ears were last uncovered
/// (`ForceState::ears_until`), and a hold may be the ear covering
/// (`Hold::Ears`). Old saves: old saves read `ears_until = 0`: no character in
/// them has covered its ears.
/// 109: a character's Force state keeps the looped clip of a scripted power's
/// cast (`ForceState::cast_loop`), and a hand may be that cast's
/// (`Gesture::Cast`); a sheet knows 512 power rows and 512 feat rows
/// (`sheet::Powers`, `sheet::Feats`), and what its items give 512 feat rows.
/// Old saves: old saves read `cast_loop = None`, as no character in them is
/// casting a scripted power; their sheets read 256 feat rows and 320 power
/// rows, and the rows past those are empty.
/// 110: a sheet's action bar has ten slots (`bar::SLOTS`). Old saves: old saves
/// read six slots, and slots 7 to 10 are empty.
/// 111: a fighter's event keeps whether a bolt only met a blade that was not
/// blocking (`Event::wild`). Old saves: old saves read `wild = false`: a bolt
/// turned wildly in the 2 seconds before the save counts as a deflection after
/// loading.
/// 112: the world keeps the share of the normal damage the party and the
/// enemies take, in percent (`Snapshot::damage_taken`). Old saves: old saves
/// read 100% for both sides; a loaded game then takes the options' values.
/// 113: a fighter carries how far its gun is raised to aim and whether it
/// steadies a Sniper Shot (`Shooting::aim`, `Shooting::steadying`). Old saves:
/// Old saves read the gun lowered and no Sniper Shot steadying. The old Sniper
/// Shot aim flag is dropped. A player who holds [Aim] after loading raises the
/// gun again..
/// 114: a fighter keeps the grab it is in, holding or held
/// (`Fighter::grapple`). Old saves: old saves read `grapple = None`: no
/// character in a save is in a grab.
/// 115: a fighter keeps when its last punch with bare hands began
/// (`Fighter::punched_at`). Old saves: old saves read `punched_at = 0`: a punch
/// under way when the game was saved cannot be followed by a spin kick after
/// loading.
/// 116: a fighter keeps its attack button as its punches read it
/// (`Fighter::fists`) and the finisher its keys picked as its grab began
/// (`Fighter::grab_pick`). Old saves: old saves read no attack held or kept and
/// no picked finisher: a punch or a grab under way when the game was saved goes
/// on as though no key was held.
/// 117: a fighter's hold keeps its save, its next roll and its recent holds
/// (`ForceState::save`). Old saves: old saves read no save and no recent holds,
/// so a running hold keeps its end and rolls nothing.
/// 118: a fighter keeps when its last stun baton swing began
/// (`Fighter::swung_at`). Old saves: old saves read `swung_at = 0`: a baton
/// swing under way when the game was saved deals no blow after loading.
/// 119: an action bar slot can hold a device, an item the party carries that
/// its user uses on itself, such as the Sonic Emitter (`bar::Content::Device`),
/// and the bar keeps the devices its fill has already put on it
/// (`bar::Contents::devices`). Old saves: an older save's bar has seen no
/// device, so the next step puts each device the party carries in the first
/// empty slot of each member's bar.
/// 120: a conversation keeps the reply shown before it runs
/// (`Conversation::chosen`). Old saves: an older snapshot reads no reply shown:
/// no conversation in it was showing one.
/// 121: a character's effects keep the hit points and bar points they added to
/// its most at the last step (`Effects::added`). Old saves: an older snapshot
/// reads nothing added: older builds never raised the current points, so the
/// first step after the load raises them by what the effects and worn items
/// add.
/// 122: omit actor position/velocity duplicated by MotionState, reorder entity
/// sheet and cold tail blobs for Arc memoization. Old saves: old snapshots
/// encode explicit actor position/velocity, sheet before missile, and
/// interleaved tail fields.
/// 123: the world keeps the session's cheat rule and whether a cheat was ever
/// carried out outside an arena level (`Snapshot::cheats`). Old saves: old
/// saves read the cheat rule Off and no cheat used: the host's game sends its
/// rule when the session starts.
/// 124: keep EnableRendering visibility across snapshots, a creature's on its
/// fighter (`Fighter::hidden`) and a door's or placeable's on its object state
/// (`ObjectState::hidden`). Old saves: old snapshots read hidden = false for
/// all creatures and objects.
/// 125: a sheet carries its Jedi Weapon Master class level
/// (`Sheet::weapon_master_level`), progress carries live companion party
/// numbers (`Progress::companions`), a fighter tracks armed Shield Breaker
/// (`Fighter::shield_breaker`), and the action bar holds Shield Breaker
/// (`FeatLine::ShieldBreaker`). Old saves: old saves read `weapon_master_level
/// = 0`, an empty companion map, and `shield_breaker = false` without Shield
/// Breaker on the action bar.
/// 126: a walker keeps its avoided blockers, route-remaining progress, reroute
/// count, pass-through stage, and lookahead next corner (`Walker`), and a mind
/// keeps its wandering and door-wait flags and smooth bystander yield step
/// (`Mind`). Old saves: old saves read empty avoided blockers, fresh
/// route-progress baselines, stage 0, and no lookahead corner on walkers, and
/// clear wandering/door-wait flags and no active bystander yield step on minds.
/// 127: a mind keeps intense fight timing, side waits, feat change timing, and
/// escape/drift/special state (`Mind::intense_until`, `Mind::used_at`,
/// `Mind::feat_at`, `Pace::escape`, `Pace::escape_after`, `Pace::drift`,
/// `Pace::special_began`), and `Picks::player` marks lines the player picked.
/// Old saves: old saves read `intense_until = 0`, `used_at` all zero, `feat_at
/// = 0`, no player feat marks, no escape under way, `escape_after = 0`, zero
/// drift, and `special_began = 0`.
/// 128: a saber's duel state drops the retired Force refill timers
/// (`Duel::force_at`, `Duel::tick_at`). Old saves: old saves read and drop
/// `force_at` and `tick_at`.
/// 129: a character's Force keeps until when its regeneration stops after a
/// power it paid for (`ForceState::cast_pause_until`). Old saves: old saves
/// read `cast_pause_until = 0`: no character in an old save is in the pause
/// after a power.
/// 130: a door keeps whether a player closed it (`ObjectState::player_closed`).
/// Old saves: old saves read `player_closed = false`: no door in an old save
/// was closed by a player.
/// 131: a placed object keeps a script-assigned faction override
/// (`ObjectState::faction`). Old saves: old saves read `faction = None`: the
/// object uses its template faction (and any script faction override is
/// restored from script state on load).
/// 132: a fighter sheet carries its alignment mastery mask (`Sheet::mastery`),
/// `Picks::item` carries a fifth Wrist Launcher slot, `Bar` encodes
/// `Shelf::Launcher`, and `Progress::unjoined_switch` marks an unjoined
/// switched NPC. Old saves: old snapshots read `mastery = 0` (recomputed from
/// live careers and templates when the world steps), the fifth `Picks::item`
/// slot as `None`, and `unjoined_switch = false`..
/// 133: an object keeps how much of a door's opening animation remains
/// (`ObjectState::opening_ms`), dialogue snapshots carry the last picked reply
/// (`Told::picked`), and party goods track previously carried datapad templates
/// (`Goods::seen_templates`). Old saves: old saves read `opening_ms = 0`,
/// `Told::picked = None`, and empty `Goods::seen_templates`.
/// 134: a swoop race's follower carries its own accel pad reach
/// (`Mover::reach`). Old saves: old saves read `reach = 0`: a race saved before
/// this change keeps the two spheres alone until it starts again.
/// 135: a fighter's Force state carries the strikes still being dealt out to it
/// (`ForceState::streams`). Old saves: old saves read no streams: a strike
/// saved mid-way was already dealt whole.
/// 136: a channelled power keeps the `spells.2da` row it started with
/// (`Channel::row`). Old saves: an old snapshot's channel reads the row it ran
/// as then: the lowest row of its power and level that the caster knows, else
/// the caster's best row of the power (`Channel::with_row_before`)..
/// 137: Phase 2B: module cell IDs (`Place::cell`, `Snapshot::next_cell`), mod
/// input bits (`Command::extra`), and synced mod components. Old saves: old
/// saves assign cell IDs in stashed module order then active module, read
/// `Command::extra = 0`, and read empty mod components.
/// 138: a fighter carries its unarmed kick and grab state (`Fighter::unarmed`:
/// `kick_held` and the kick's direction (`kick_dir`) in one byte,
/// `kick_guard_until`, `stagger_guard_until`, `grab_guard_until`,
/// `kick_charge_ms`, `kick_power_ms`). The byte of `Fighter::fists` also
/// carries the punch chain: which of its style's three finishers the punch
/// under way is, if it is one, the style it is thrown in, and how many plain
/// punches came before it. A grapple's flags carry whether its blows deal the
/// full finisher damage (`Grapple::finisher_cap`). The saber duel's old kick
/// flag and kick guard time are retired. Their slots stay in the snapshot and
/// are written blank. Old saves: an old snapshot has no unarmed kick/grab
/// state, so `Fighter::unarmed` defaults to zeroed guards and uncharged kicks.
/// Its `Fighter::fists` byte reads as a plain punch in the fast style with no
/// punches before it. Its grapples use the clinch damage. Its saber duel's kick
/// flag and kick guard time are read and dropped..
/// 139: a fighter stores the conversation gesture it plays and what the gesture
/// went over (`Fighter::gesture`: the conversation, the gesture's animation and
/// start, the lying or sitting gesture it covers and the script's loop
/// beneath). Old saves: an old snapshot has no gesture on any fighter
/// (`Fighter::gesture` is `None`), so a body gesturing in a conversation saved
/// mid-line keeps what it plays until something else plays on it, as before..
/// 140: an item pack keeps whether the injection under way has landed
/// (`Pack::landed`), so it lands once, on the first step past its impact. Old
/// saves: old saves read `landed = false`: an injection under way in one saved
/// before its impact lands on its next step past it, as it would have; one
/// saved in the rest of its use (after its impact, before its end, under a
/// second) lands again.
/// 141: a fighter's shooting state carries wrapping per-hand shot counters
/// (`Shooting::shots`). Old saves: old saves read `Shooting::shots = [0, 0]`
/// and fall back to torso flip shot detection.
/// 142: Phase 4: world-scoped mod KV (`all_peers` and `authority_only`),
/// per-mod RNG draw counters, and deferred authority mod event queue. Old
/// saves: old saves read empty mod KV namespaces, empty per-mod RNG counters,
/// and empty deferred mod event queues.
/// 143: the head carries the switchable `[sim]` mods that are turned on
/// (`Snapshot::active_sim_modes`), after `next_cell`. Old saves: old saves read
/// no switchable `[sim]` mods turned on.
/// 144: after `cheats`, the tail stores the active replicated paired combat
/// exchanges (`Snapshot::combat_exchanges`) and the `ForceLeap` arcs in the air
/// (`Snapshot::force_leaps`). Old saves: old saves read no active mod combat
/// exchanges and no `ForceLeap` in the air.
/// 145: after `force_leaps`, the tail stores how a break ends
/// (`Snapshot::unpause`: the co-op unpause rule and the seats ready to resume),
/// the party members' AI styles (`Snapshot::ai_styles`), and active `[sim]` mod
/// navigation goals (`Snapshot::mod_nav_goals`). Old saves: old saves read the
/// caller-or-host unpause rule with no seat ready to resume, no party member's
/// AI style (the next step lists the AI styles again from the scripts' party
/// table, which the save keeps), and no mod nav goals.
/// 146: head carries the mode switch counter (`Snapshot::mode_epoch`) and
/// pending switch (`Snapshot::pending_mode_switch`); tail carries
/// `ModFacingGoals` (`Snapshot::mod_facing_goals`) and
/// `NavGoalEntry::owner_mod`; each `Fighter` carries a pending grapple finisher
/// (`Fighter::finisher`) and each `Acting` clip carries its origin
/// (`Acting::origin`). Old saves: old saves read `mode_epoch = 0`,
/// `pending_mode_switch = None`, `owner_mod = 0`, empty `mod_facing_goals`,
/// `Fighter::finisher = None`, and `Acting::origin = Script`.
/// 147: tail drops the retired co-op unpause rule byte and ready mask, and
/// carries `Snapshot::mod_pause` (`ModPauseState`) and
/// `Snapshot::world_conversations`. Old saves: snapshots written since
/// `PHASE5_7A_RUNTIME_COOP_AI` and before `PHASE5_9D_COOP_CLASSIC` read and
/// validate the retired unpause rule byte (0 or 1) and ready mask and drop
/// both; old saves read `mod_pause = None` and `world_conversations = 0`.
/// 148: each sheet carries its Force-die level counts (`Sheet::force_levels`)
/// and its `PLAYER_CHARACTER` flag bit; `ForceState` carries a Classic power
/// cast waiting for its cast point (`ForceState::pending_cast`). Old saves: old
/// saves read `force_levels = [0; 4]`, `PLAYER_CHARACTER` cleared (populated on
/// load for player avatars from their careers), and `pending_cast = None`.
/// 149: each fighter carries the player level at the moment an autobalanced
/// creature spawned (`Fighter::spawn_player_level`). Old saves: old saves read
/// `Fighter::spawn_player_level = 0` (falling back to the current PC level
/// until respawned).
/// 150: active off-mesh navigation link crossings in progress
/// (`Snapshot::link_crossings`). Old saves: old saves read no active navigation
/// link crossings.
/// 151: a command's held flags take two bytes (`Command::holds`). Old saves:
/// old saves read one byte, which holds the flags in bits 0 to 5.
/// 152: a trap the party sees carries whether it is hostile to the party
/// (`trap::HOSTILE`). Old saves: old saves read no trap as hostile. The first
/// step sets `trap::HOSTILE` again on each seen trap that is hostile to the
/// party..
/// 153: a module left lists the creatures a story restore kept there, which the
/// next arrival makes (`Stashed::awaited`). Old saves: old saves read an empty
/// list, as no restore before this one kept a creature in a module left.
/// 154: a conversation keeps its other party when two non-players converse
/// (`Conversation::partner`). Old saves: an old snapshot's conversations read
/// `partner = INVALID`: their lines fall back to the player, as they did when
/// the snapshot was taken.
/// 155: Swing contacts store `started_ms` and `delivered_ms` (two u64 fields)
/// for per-pass cadence and continuous-contact delivery. Old saves: old saves
/// read `started_ms = touched_ms` and `delivered_ms = 0` for each contact.
/// 156: each body part keeps the speed it plays its animation at
/// (`Part::speed`). Old saves: old saves read `speed = 1.0`: a clip under way
/// in the save plays on as the pose saved it, and the next clip starts at its
/// own speed.
/// 157: a character keeps the mine kit picked for its mine key (`Picks::mine`).
/// Old saves: old saves read no mine kit picked: the mine key lays the
/// deadliest kit the character can set, as before.
/// 158: Seam 6 `DeferredModEvent` carries `tick`, `cell`, and `actors`. A
/// conversation says whether it began in a cell that never stops. Old saves:
/// old snapshots read `DeferredModEvent` with `tick = 0`, `cell = CellId(0)`,
/// `actors = [None, None]`.
/// 159: a lasting effect keeps its subtype (`Lasting::subtype`). Old saves: old
/// saves read every effect as magical, and drop the copies of a permanent
/// marked effect that a mod's script piled up because it could not find its
/// last one (`Effects::drop_piled_copies`)..
pub const VERSION: u32 = 159 + crate::pending::SNAPSHOT;
/// The version this build writes, for a save's meta to name.
pub const FORMAT: u32 = VERSION;

/// The oldest version a save's snapshot is read in: v0.1.0's. Each change
/// since keeps its old read (`crate::since::snapshot`, `bumps/README.md`).
/// The network's snapshots are this build's alone (`Snapshot::decode`).
pub const OLDEST: u32 = crate::wire::later(72, crate::pending::oldest::SNAPSHOT);

/// The pre-releases whose saves' snapshot version `main` later gave to
/// another change. A save that does not read as `main`'s layout of its
/// version is read again as each of these (`Save::decode_versioned`).
pub(crate) const PRERELEASES: &[crate::wire::Prerelease] = &[
    crate::wire::Prerelease {
        // Movie Duels' first saber rules, built on v0.15.0 (93). Its snapshot
        // version 94 is `main`'s EMPTY_CONTAINERS, which it does not hold.
        name: "v0.15.0-md-rc.1",
        snapshot: 94,
        base: 93,
        save: None,
        holds: &[crate::since::snapshot::SABER_MODES],
        early: &[],
    },
    crate::wire::Prerelease {
        // The Advanced rules branch as of 14 November (commit 6b2ea2a),
        // which reports itself as v0.18.1 and which players played. It was
        // built on a `main` with snapshot 97 and save 82, and numbered its
        // three pending snapshot bumps 98 to 100 and its three pending save
        // bumps 83 to 85. Snapshot 98 (Stealth Mode's drawn weapon) and
        // save 83 (issue 366's factions) mean the same on `main`. Snapshot
        // 99 and 100 and save 84 and 85 are other changes on `main`, which
        // its saves do not hold. Its pacing changed after this build, so
        // its saves hold an earlier layout of it.
        name: "v0.18.1-6b2ea2a",
        snapshot: 100,
        base: 98,
        save: Some((85, 83)),
        holds: &[
            crate::since::snapshot::FEAT_ADVANCED_COMBAT,
            crate::since::save::FEAT_ADVANCED_COMBAT,
            crate::since::save::FEAT_ADVANCED_PACING,
        ],
        early: &[crate::wire::Early::FirstPacing],
    },
];

/// What an entity is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A seat's player, moved by that seat's commands through JA's
    /// movement (`move_body`).
    Avatar(Seat),
    /// Walks in random directions; the authority spawns and expires them.
    Wanderer,
    /// An object of the area: its kind and its number among the area's
    /// instances (`crate::instance`), where its facts are.
    Object(ObjectKind, u32),
    /// A bolt in flight (`combat::Missile`).
    Missile,
    /// A vehicle, a ship or a station (`Snapshot::crafts`).
    Craft,
}

pub use sim_world::object::{ObjectState, lock, look, pin, sound, trap};

/// A track of the area's (music, battle music, ambience) as scripts set
/// it: started or stopped (`sound::*`), the day's and night's track
/// (`ambientmusic.2da` / `ambientsound.2da` rows; `None` the ARE's), and
/// the volume (1 + 0..=127; 0 the ARE's).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Track {
    pub state: u8,
    pub day: Option<u16>,
    pub night: Option<u16>,
    pub volume: u8,
}

/// A room's clip a script plays (`PlayRoomAnimation`: the turret's
/// skybox): the room by its name's hash (`room_key`), the clip's number
/// (`scriptloop0<n>`), when it began (world ms).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RoomAnim {
    pub room: u32,
    pub anim: u8,
    pub since_ms: u64,
}

/// A room's key in `RoomAnim`: FNV-1a over its lowercase name.
pub fn room_key(name: &str) -> u32 {
    name.trim()
        .bytes()
        .map(|b| b.to_ascii_lowercase())
        .fold(0x811c_9dc5u32, |hash, b| {
            (hash ^ u32::from(b)).wrapping_mul(0x0100_0193)
        })
}

/// The area's music, battle music and ambience as scripts set them, and
/// the clip scripts last played on each room, by room key (each room keeps
/// its own: Peragus' `104per` loops the Harbinger's room while its flame
/// vents take turns). Reset on each install (KOTOR keeps it per area:
/// later).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AreaSound {
    pub music: Track,
    pub battle: Track,
    pub ambient: Track,
    pub rooms: Vec<RoomAnim>,
}

impl AreaSound {
    fn encode(&self, out: &mut Writer) {
        for track in [self.music, self.battle, self.ambient] {
            out.u8(track.state);
            out.u16(track.day.unwrap_or(u16::MAX));
            out.u16(track.night.unwrap_or(u16::MAX));
            out.u8(track.volume);
        }
        // A count, then the rooms (one room's was a flag, then it: the
        // same bytes).
        out.u8(u8::try_from(self.rooms.len()).expect("fewer room clips than 256"));
        for room in &self.rooms {
            out.u32(room.room);
            out.u8(room.anim);
            out.u64(room.since_ms);
        }
    }

    /// Plays `clip` on its room, in place of the one the room played.
    pub fn play_room(&mut self, clip: RoomAnim) {
        match self
            .rooms
            .binary_search_by_key(&clip.room, |room| room.room)
        {
            Ok(at) => self.rooms[at] = clip,
            Err(at) => self.rooms.insert(at, clip),
        }
    }

    /// Each track back to playing as placed: what a script started or
    /// stopped is forgotten, while the rows and volumes scripts chose stay.
    /// This is how a save loads (`Save::world`).
    pub fn play_as_placed(&mut self) {
        for track in [&mut self.music, &mut self.battle, &mut self.ambient] {
            track.state = sound::AS_PLACED;
        }
    }

    /// The clip scripts play on room `room` (`room_key`), if any.
    pub fn room(&self, room: u32) -> Option<RoomAnim> {
        (self
            .rooms
            .binary_search_by_key(&room, |clip| clip.room)
            .ok())
        .map(|at| self.rooms[at])
    }

    fn decode(input: &mut Reader) -> Result<AreaSound, DecodeError> {
        let mut track = || -> Result<Track, DecodeError> {
            Ok(Track {
                state: input.u8()?,
                day: Some(input.u16()?).filter(|t| *t != u16::MAX),
                night: Some(input.u16()?).filter(|t| *t != u16::MAX),
                volume: input.u8()?,
            })
        };
        let (music, battle, ambient) = (track()?, track()?, track()?);
        let mut rooms: Vec<RoomAnim> = Vec::new();
        for _ in 0..input.u8()? {
            let at = input.at();
            let room = RoomAnim {
                room: input.u32()?,
                anim: input.u8()?,
                since_ms: input.u64()?,
            };
            // By room, each once: one state, one encoding.
            if rooms.last().is_some_and(|last| last.room >= room.room) {
                return Err(input.invalid("room clip", at));
            }
            rooms.push(room);
        }
        Ok(AreaSound {
            music,
            battle,
            ambient,
            rooms,
        })
    }
}

/// The screen's fade as scripts last set it (`SetGlobalFadeOut`,
/// `SetGlobalFadeIn`), the same for everyone: from `start_ms` (sim ms) the
/// screen holds as covered as it was (`from`) for `wait_ms`, then ramps
/// from there to the colour over `length_ms` (out) or from there to clear
/// (in), and stays so: a fade in over one already lifting goes on from
/// where the screen is, never back to the colour (xoreos restarts it from
/// the colour; the owner saw that flash in the Dantooine council's end,
/// where its last script's fade in follows the montage's first line's).
/// The engine lifts a covering fade of its own accord (`lifted`): as a
/// module begins and as a conversation starts (`WorldFadeIn`), unless a
/// script locked it (`SetFadeUntilScript`, TSL).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fade {
    pub start_ms: u64,
    pub wait_ms: u32,
    pub length_ms: u32,
    /// Red, green and blue, 0 to 1.
    pub colour: [f32; 3],
    /// Covering (out) or uncovering (in).
    pub out: bool,
    /// How covered the screen was when it was set (0 clear, 1 the colour).
    pub from: f32,
    /// Only `SetGlobalFadeIn` lifts it (`SetFadeUntilScript`).
    pub locked: bool,
    /// A conversation's node set it (`NodeFade`): lifted as the
    /// conversation ends.
    pub conversation: bool,
}

/// How long the engine takes to lift a fade (ms) [verify in the game].
pub const LIFT_MS: u32 = rules::engine::shown::FADE_LIFT_MS;

impl Fade {
    const BLANK: Fade = Fade {
        start_ms: 0,
        wait_ms: 0,
        length_ms: 0,
        colour: [0.0; 3],
        out: false,
        from: 0.0,
        locked: false,
        conversation: false,
    };

    /// A fade set at `now_ms` from a screen covered `from`: after `wait`
    /// seconds over `length` (below 0 as 0), to (out) or from `colour`
    /// (each within 0 to 1).
    pub fn set(
        now_ms: u64,
        wait: f32,
        length: f32,
        colour: [f32; 3],
        out: bool,
        from: f32,
    ) -> Fade {
        let ms = |seconds: f32| (seconds.fmax(0.0) * 1000.0).round() as u32;
        Fade {
            start_ms: now_ms,
            wait_ms: ms(wait),
            length_ms: ms(length),
            colour: colour.map(|channel| channel.clamp(0.0, 1.0)),
            out,
            from,
            ..Fade::BLANK
        }
    }

    /// The fade a module loads under (`nwscript.nss`'s "LevelLoad fade"):
    /// black, covering from `now_ms`.
    pub fn level_load(now_ms: u64) -> Fade {
        Fade {
            start_ms: now_ms,
            out: true,
            from: 1.0,
            ..Fade::BLANK
        }
    }

    /// This fade gone at once, the screen clear from `now_ms`.
    pub fn cleared(self, now_ms: u64) -> Fade {
        Fade {
            start_ms: now_ms,
            wait_ms: 0,
            length_ms: 0,
            out: false,
            from: 0.0,
            conversation: false,
            ..self
        }
    }

    /// The fade as the engine leaves it lifting it at `now_ms`: a covering
    /// one not locked fades in from where it is over `LIFT_MS` (a clear
    /// screen stays clear); any other stands.
    pub fn lifted(self, now_ms: u64) -> Fade {
        if !self.out || self.locked {
            return self;
        }
        let alpha = self.alpha(now_ms);
        Fade {
            start_ms: now_ms,
            length_ms: LIFT_MS,
            colour: self.colour,
            from: alpha,
            ..Fade::BLANK
        }
    }

    /// How covered the screen is at `now_ms` (sim ms): 0 clear, 1 the
    /// colour.
    pub fn alpha(&self, now_ms: u64) -> f32 {
        let since = now_ms.saturating_sub(self.start_ms);
        let Some(run) = since.checked_sub(u64::from(self.wait_ms)) else {
            return self.from;
        };
        let done = match self.length_ms {
            0 => 1.0,
            length => (run as f32 / length as f32).fmin(1.0),
        };
        if self.out {
            self.from + (1.0 - self.from) * done
        } else {
            self.from * (1.0 - done)
        }
    }

    /// Opacity threshold at which a fade holds the screen completely black.
    const FULL_BLACK: f32 = 0.99;

    /// Whether this fade currently holds the screen black (actively fading
    /// out, or paused before fading in from full black).
    pub fn holds_black(&self, now_ms: u64) -> bool {
        let elapsed = now_ms >= self.start_ms.saturating_add(u64::from(self.wait_ms));
        (self.out && (elapsed || self.from >= Self::FULL_BLACK))
            || (!self.out && self.wait_ms > 0 && !elapsed && self.from >= Self::FULL_BLACK)
    }

    /// Whether the screen is clear at `now_ms` and stays so: a fade in run
    /// out. A covering one never is, waiting or done (the screen dark
    /// until a script lifts it).
    pub fn settled(&self, now_ms: u64) -> bool {
        !self.out && self.alpha(now_ms) <= 0.0
    }

    fn encode(&self, out: &mut Writer) {
        out.u64(self.start_ms);
        out.u32(self.wait_ms);
        out.u32(self.length_ms);
        for channel in self.colour {
            out.f32(channel);
        }
        out.u8(u8::from(self.out) | u8::from(self.locked) << 1 | u8::from(self.conversation) << 2);
        out.f32(self.from);
    }

    fn decode(input: &mut Reader) -> Result<Fade, DecodeError> {
        let (start_ms, wait_ms, length_ms) = (input.u64()?, input.u32()?, input.u32()?);
        let colour = [input.f32()?, input.f32()?, input.f32()?];
        let at = input.at();
        let flags = input.u8()?;
        if flags > 7 {
            return Err(input.invalid("fade flags", at));
        }
        Ok(Fade {
            start_ms,
            wait_ms,
            length_ms,
            colour,
            out: flags & 1 != 0,
            from: input.f32()?,
            locked: flags & 2 != 0,
            conversation: flags & 4 != 0,
        })
    }
}

/// Where the engine's fade in at a module's beginning stands
/// (`nwscript.nss`: `HoldWorldFadeInForDialog` holds "the fade in at the
/// begining of a module until a dialog starts").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WorldFadeIn {
    /// Done, or no module began.
    #[default]
    Done,
    /// The module just began: once its arrival's scripts have run, the
    /// engine lifts the fade [verify in the game].
    AfterArrival,
    /// Held by `HoldWorldFadeInForDialog`: lifted when a conversation
    /// starts.
    AtDialog,
}

impl WorldFadeIn {
    const ALL: [WorldFadeIn; 3] = [
        WorldFadeIn::Done,
        WorldFadeIn::AfterArrival,
        WorldFadeIn::AtDialog,
    ];

    fn decode(input: &mut Reader) -> Result<WorldFadeIn, DecodeError> {
        let at = input.at();
        WorldFadeIn::ALL
            .get(usize::from(input.u8()?))
            .copied()
            .ok_or(input.invalid("world fade in", at))
    }
}

/// Which module a world is in: what a save or a client must install to
/// continue it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub game: String,
    pub module: String,
    /// `Level::digest`: the module's facts, collision and animation
    /// lengths together.
    pub digest: [u8; 32],
    /// The players the module was planned for (`ModuleData::players`, I30
    /// P21). Coming back to it, or loading a save made in it, plans it for
    /// as many again, so its digest and its creatures stay what they were.
    pub players: u8,
    /// The module's cell ID, assigned the first time the party enters it and
    /// kept across stash, save and load (Phase 2B.1). Never takes part in
    /// level matching (`Place::same_level`).
    pub cell: CellId,
}

impl Place {
    /// Whether `self` and `other` name the same planned level (game, module,
    /// digest and player count), ignoring `cell` so saves converted from
    /// older versions match regardless of cell numbering.
    pub fn same_level(&self, other: &Place) -> bool {
        self.game == other.game
            && self.module == other.module
            && self.digest == other.digest
            && self.players == other.players
    }
}

/// A module change a player asked for by walking into (or using) a door or
/// trigger that leads out, in the step that asked. The authority's host
/// installs it (the world waits for it meanwhile); an ask it cannot
/// install is dropped, and asked again while the player stays at it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transition {
    pub seat: Seat,
    /// The door or trigger, or the object whose script started the module
    /// (`StartNewModule`).
    pub via: SimId,
    pub module: String,
    /// The door or waypoint to arrive at; empty for the module's entry.
    pub tag: String,
}

pub use sim_world::party::ReadyCheck;

/// What a player's body is in (R10), as its portrait's icon shows it:
/// asking the host in, playing pazaak, trading, talking, the first that
/// holds in that order (`Snapshot::busy`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Busy {
    Talking,
    Shopping,
    Pazaak,
    Asking,
}

/// Why the host's keys on a join request's card wait (R5): an
/// exit's ready check is up (its ready key is the accept key by default),
/// the host does not stand (down, its follow key the end key), or the sim
/// keeps the request waiting: the party is in combat, or the host stands
/// in another locked conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestWait {
    ReadyCheck,
    Down,
    InCombat,
    Talking,
}

/// A module left, as it was: coming back finds it so (KOTOR keeps every
/// module's state in the save).
#[derive(Debug, Clone, PartialEq)]
pub struct Stashed {
    pub place: Place,
    /// Its objects, by id.
    pub entities: Vec<EntityState>,
    /// The objects made in it in play (`Snapshot::spawned`).
    pub spawned: Vec<Spawned>,
    /// Its placements as first installed (`Snapshot::roster`); none in a
    /// save from before they were kept.
    pub roster: Option<Vec<Origin>>,
    /// Stashed `all_peers` mod component sections for this module (Phase 2B.3).
    pub mod_components: Vec<crate::components::ComponentSection>,
    /// Stashed `authority_only` mod component sections for this module (Phase 2B.3).
    pub authority_components: Vec<crate::components::ComponentSection>,
    /// The creatures a story restore kept in it (`saves::Story::restore`),
    /// which the next arrival makes from the module's templates
    /// (`crate::reconcile`). Play never leaves one here.
    pub awaited: Vec<Awaited>,
    /// The vehicles that were left in it (`Snapshot::crafts`), and who of
    /// `entities` sits in one. Their entities are in `entities` too.
    pub crafts: Vec<(SimId, sim_world::craft::CraftState)>,
}

/// A creature of a module left that a story restore kept only by what the
/// story says of it. The restore does not have the module's templates, so
/// the creature has no entity until the party next arrives. The arrival
/// makes it from its template, as entity `id`, without its spawn script,
/// and stocks its template's items (`crate::reconcile`). Its locals wait
/// under `id` in the scripts' state.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Awaited {
    pub id: SimId,
    /// Its number in the stash's numbering: a placement's, or one past the
    /// placements for a creature made in play (`Stashed::spawned`).
    pub number: u32,
    /// Where the origin of its collision box stands (units) and which way
    /// it faces (degrees). With none, it stands where its placement puts it.
    pub at: Option<([f32; 3], f32)>,
    /// Its hit points (hundredths). With none, it has the hit points its
    /// template places it with.
    pub hp: Option<i32>,
    /// The faction a script put it in. With none, it keeps its template's.
    pub faction: Option<u8>,
}

fn encode_awaited(awaited: &[Awaited], out: &mut Writer) {
    out.u32(awaited.len() as u32);
    for creature in awaited {
        out.u32(creature.id.0);
        out.u32(creature.number);
        out.u8(u8::from(creature.at.is_some()));
        if let Some(([x, y, z], yaw)) = creature.at {
            for value in [x, y, z, yaw] {
                out.f32(value);
            }
        }
        out.u8(u8::from(creature.hp.is_some()));
        if let Some(hp) = creature.hp {
            out.u32(hp as u32);
        }
        out.u8(u8::from(creature.faction.is_some()));
        if let Some(faction) = creature.faction {
            out.u8(faction);
        }
    }
}

fn decode_awaited(input: &mut Reader) -> Result<Vec<Awaited>, DecodeError> {
    fn flag(input: &mut Reader, what: &'static str) -> Result<bool, DecodeError> {
        let at = input.at();
        match input.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(input.invalid(what, at)),
        }
    }
    (0..input.u32()?)
        .map(|_| {
            let id = SimId(input.u32()?);
            let number = input.u32()?;
            let at = if flag(input, "awaited place flag")? {
                Some(([input.f32()?, input.f32()?, input.f32()?], input.f32()?))
            } else {
                None
            };
            let hp = if flag(input, "awaited hit points flag")? {
                Some(input.u32()? as i32)
            } else {
                None
            };
            let faction = if flag(input, "awaited faction flag")? {
                Some(input.u8()?)
            } else {
                None
            };
            Ok(Awaited {
                id,
                number,
                at,
                hp,
                faction,
            })
        })
        .collect()
}

/// The modules left, by name, shared: they change only at an install, so a
/// snapshot's copy is a pointer, and their encoding and its BLAKE3 are made
/// once, when they are, not each tick. Equal when their encodings are. One
/// copy a process: a stash made or read that is one held already (a solo
/// player's client rebuilds its own host's) is that one (`LIVE`). Over the
/// network a client holds only the digest and max stashed entity id (`DigestOnly`).
#[derive(Clone)]
pub enum Stash {
    Full(Arc<Left>),
    DigestOnly { digest: [u8; 32], ids_end: u32 },
}

/// The stashes this process holds, by their digest.
static LIVE: Mutex<Vec<Weak<Left>>> = Mutex::new(Vec::new());

/// The live stash whose encoding's BLAKE3 is `digest`.
fn live(digest: &[u8; 32]) -> Option<Stash> {
    let mut live = LIVE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    live.retain(|left| left.strong_count() > 0);
    live.iter()
        .filter_map(Weak::upgrade)
        .find(|left| left.digest == *digest)
        .map(Stash::Full)
}

#[doc(hidden)]
pub struct Left {
    modules: Vec<Stashed>,
    /// Their encoding: what a snapshot's encoding ends with.
    bytes: Vec<u8>,
    digest: [u8; 32],
    /// One past the highest id stashed (0 for none), which a snapshot's
    /// next id must not be below.
    ids_end: u32,
}

impl Stash {
    pub fn new(modules: Vec<Stashed>) -> Stash {
        let mut out = Writer::default();
        out.u32(u32::try_from(modules.len()).expect("fewer than 2^32 modules"));
        for stashed in &modules {
            encode_place(Some(&stashed.place), &mut out);
            encode_entities(&stashed.entities, &mut out);
            encode_spawned(&stashed.spawned, &mut out);
            crate::reconcile::encode(stashed.roster.as_deref(), &mut out);
            crate::components::encode_sections(&stashed.mod_components, &mut out);
            crate::components::encode_sections(&stashed.authority_components, &mut out);
            encode_awaited(&stashed.awaited, &mut out);
            sim_world::craft::CraftState::encode_list(&stashed.crafts, &mut out);
        }
        let entities = modules
            .iter()
            .flat_map(|stashed| &stashed.entities)
            .map(|entity| entity.id);
        let awaited = modules
            .iter()
            .flat_map(|stashed| &stashed.awaited)
            .map(|creature| creature.id);
        let ids_end = entities
            .chain(awaited)
            .map(|id| id.0.saturating_add(1))
            .max()
            .unwrap_or(0);
        let digest = *blake3::hash(&out.0).as_bytes();
        if let Some(held) = live(&digest) {
            return held;
        }
        let left = Arc::new(Left {
            digest,
            bytes: out.0,
            modules,
            ids_end,
        });
        LIVE.lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(Arc::downgrade(&left));
        Stash::Full(left)
    }

    /// Digest of an empty `Stash` (`0` modules).
    pub fn empty_digest() -> [u8; 32] {
        static EMPTY: OnceLock<[u8; 32]> = OnceLock::new();
        *EMPTY.get_or_init(|| *blake3::hash(&0u32.to_le_bytes()).as_bytes())
    }

    /// A digest-only placeholder received over the network (`Full([])` if empty).
    pub fn digest_only(digest: [u8; 32], ids_end: u32) -> Stash {
        if digest == Self::empty_digest() && ids_end == 0 {
            return Stash::default();
        }
        Stash::DigestOnly { digest, ids_end }
    }

    pub fn is_digest_only(&self) -> bool {
        matches!(self, Stash::DigestOnly { .. })
    }

    pub fn ids_end(&self) -> u32 {
        match self {
            Stash::Full(left) => left.ids_end,
            Stash::DigestOnly { ids_end, .. } => *ids_end,
        }
    }

    /// The BLAKE3 of their encoding: what a snapshot's tail and hash carry
    /// for them.
    pub fn digest(&self) -> [u8; 32] {
        match self {
            Stash::Full(left) => left.digest,
            Stash::DigestOnly { digest, .. } => *digest,
        }
    }

    /// The BLAKE3 of their encoding with Phase 2B's added fields left out
    /// (`Snapshot::first_party_hash`). Used only by the converted replay
    /// check, never on the hot tick path.
    pub fn first_party_digest(&self) -> [u8; 32] {
        match self {
            Stash::Full(left) => {
                if left.modules.is_empty() {
                    return Self::empty_digest();
                }
                let mut out = Writer::default();
                out.u32(u32::try_from(left.modules.len()).expect("fewer than 2^32 modules"));
                for stashed in &left.modules {
                    encode_place_first_party(Some(&stashed.place), &mut out);
                    encode_entities_first_party(&stashed.entities, &mut out);
                    encode_spawned(&stashed.spawned, &mut out);
                    crate::reconcile::encode(stashed.roster.as_deref(), &mut out);
                    // Only when there are some, so the hash of a stash
                    // without them stays what older builds made it.
                    if !stashed.awaited.is_empty() {
                        encode_awaited(&stashed.awaited, &mut out);
                    }
                }
                *blake3::hash(&out.0).as_bytes()
            }
            Stash::DigestOnly { digest, .. } => *digest,
        }
    }

    /// Their encoding (`Snapshot::encode`'s last bytes); empty for `DigestOnly`.
    pub fn bytes(&self) -> &[u8] {
        match self {
            Stash::Full(left) => &left.bytes,
            Stash::DigestOnly { .. } => &[],
        }
    }

    /// The modules left that `bytes` encode (`bytes`), in name order: the
    /// stash held already when it is one (not read again).
    pub fn decode(bytes: &[u8]) -> Result<Stash, DecodeError> {
        Self::decode_stored(bytes, Versions::THIS_BUILD)
    }

    /// [`Self::decode`] for the bytes of `versions` of the stored formats.
    pub(crate) fn decode_stored(bytes: &[u8], versions: Versions) -> Result<Stash, DecodeError> {
        if let Some(held) = live(blake3::hash(bytes).as_bytes()) {
            return Ok(held);
        }
        let mut input = Reader::new("stash", bytes).with_versions(versions);
        let stash = Stash::read(&mut input)?;
        input.finish()?;
        Ok(stash)
    }

    fn read(input: &mut Reader) -> Result<Stash, DecodeError> {
        let mut modules: Vec<Stashed> = Vec::new();
        for _ in 0..input.u32()? {
            let at = input.at();
            let place = decode_place(input)?.ok_or(input.invalid("stashed module", at))?;
            if modules
                .last()
                .is_some_and(|last| last.place.module >= place.module)
            {
                return Err(input.invalid("stashed module order", at));
            }
            // Below the snapshot's next id, which `Snapshot::decode` checks.
            let entities = decode_entities(input, u32::MAX)?;
            let spawned = decode_spawned(input)?;
            let roster = if input.since(crate::since::snapshot::CLAUDE_SAVE_RECONCILE) {
                crate::reconcile::decode(input)?
            } else {
                None
            };
            let (mod_components, authority_components) =
                if input.since(crate::since::snapshot::FEAT_MODDING_PHASE_2B) {
                    (
                        crate::components::decode_sections(input)?,
                        crate::components::decode_sections(input)?,
                    )
                } else {
                    (Vec::new(), Vec::new())
                };
            let awaited = if input.since(crate::since::snapshot::VANILLA_IMPORT_PHASE_2B_STORY) {
                decode_awaited(input)?
            } else {
                Vec::new()
            };
            let crafts = if input.since(crate::since::snapshot::M5_SPACE_VEHICLES_SHIPS) {
                sim_world::craft::CraftState::decode_list(input)?
            } else {
                Vec::new()
            };
            modules.push(Stashed {
                place,
                entities,
                spawned,
                roster,
                mod_components,
                authority_components,
                awaited,
                crafts,
            });
        }
        Ok(Stash::new(modules))
    }
}

impl Default for Stash {
    fn default() -> Stash {
        Stash::new(Vec::new())
    }
}

impl From<Vec<Stashed>> for Stash {
    fn from(modules: Vec<Stashed>) -> Stash {
        Stash::new(modules)
    }
}

impl std::ops::Deref for Stash {
    type Target = [Stashed];

    fn deref(&self) -> &[Stashed] {
        match self {
            Stash::Full(left) => &left.modules,
            Stash::DigestOnly { .. } => &[],
        }
    }
}

impl PartialEq for Stash {
    fn eq(&self, other: &Stash) -> bool {
        match (self, other) {
            (Stash::Full(a), Stash::Full(b)) => Arc::ptr_eq(a, b) || a.digest == b.digest,
            _ => self.digest() == other.digest() && self.ids_end() == other.ids_end(),
        }
    }
}

impl Eq for Stash {}

impl fmt::Debug for Stash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

/// An object made in play (I19: a companion, `CreateObject`): its kind,
/// template and facing as made (degrees; a creature's own turns with it).
/// Those of an area are its instances after the module's placements, in the
/// order made (`crate::instance::Instances`); their facts are the
/// template's (the script library's creatures and placeables), a
/// placeable's facing its own; creatures' sheets ride in the snapshot.
#[derive(Debug, Clone, PartialEq)]
pub struct Spawned {
    pub kind: ObjectKind,
    pub template: String,
    pub yaw: f32,
    /// What a container made holding its own goods holds as made, in
    /// place of its template's (a dead creature's remains,
    /// `world::remains`): each template and stack; empty for the rest.
    pub holds: Vec<(String, u16)>,
}

fn encode_spawned(spawned: &[Spawned], out: &mut Writer) {
    out.u32(spawned.len() as u32);
    for made in spawned {
        out.u8(made.kind.index());
        out.string(&made.template);
        out.f32(made.yaw);
        out.u32(made.holds.len() as u32);
        for (template, stack) in &made.holds {
            out.string(template);
            out.u16(*stack);
        }
    }
}

fn decode_spawned(input: &mut Reader) -> Result<Vec<Spawned>, DecodeError> {
    (0..input.u32()?)
        .map(|_| {
            let at = input.at();
            let kind = ObjectKind::ALL
                .get(usize::from(input.u8()?))
                .copied()
                .ok_or(input.invalid("spawned kind", at))?;
            Ok(Spawned {
                kind,
                template: input.string()?,
                yaw: input.f32()?,
                holds: (0..input.u32()?)
                    .map(|_| Ok((input.string()?, input.u16()?)))
                    .collect::<Result<_, DecodeError>>()?,
            })
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EntityState {
    pub id: SimId,
    pub kind: Kind,
    /// Game space (Z up), metres. A player's is its movement box's origin,
    /// 24 units (0.61 m) above its soles.
    pub position: [f32; 3],
    /// Metres per second.
    pub velocity: [f32; 3],
    /// A character's movement state, in JA units (the position and
    /// velocity above are it in metres).
    pub player: Option<MotionState>,
    /// Wanderers: milliseconds until the next change of heading.
    pub retarget_ms: u32,
    /// Milliseconds until the entity is removed; `None` stays.
    pub life_ms: Option<u32>,
    /// With a lifetime, how it is drawn going (`Going`; none: it is not).
    pub going: Option<Going>,
    /// An object's changing state.
    pub object: Option<ObjectState>,
    /// A character's fight: players and creatures.
    pub fighter: Option<Fighter>,
    /// A player's sheet; a creature's once its equipment changed (else its
    /// module's data).
    pub sheet: Option<Sheet>,
    /// A bolt's flight.
    pub missile: Option<Missile>,
}

/// How a thing a destroy takes out of the world is drawn going (ms): as
/// KOTOR's client fades the model it still holds once the server removed
/// the object (`DestroyObject`'s `fDelayUntilFade`, the dead's remains),
/// whole for `whole_ms`, then fading out over `fade_ms`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Departure {
    pub whole_ms: u32,
    pub fade_ms: u32,
}

/// How an entity with a lifetime is drawn going.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Going {
    /// Fading out over the last `ms` of its life, in the world until it
    /// ends: a dead body taken away (`world::remains`), as KOTOR's client
    /// fades a body from the fade delay its death set while the server
    /// still holds it.
    Fades(u32),
    /// Out of the world when its life ends, then drawn departing
    /// (`Departing`): what `DestroyObject` takes.
    Departs(Departure),
}

impl Going {
    /// How opaque one with `life_ms` left is drawn in the world.
    pub fn alpha(self, life_ms: u32) -> f32 {
        match self {
            Going::Fades(fade_ms) if fade_ms > 0 => (life_ms as f32 / fade_ms as f32).fmin(1.0),
            _ => 1.0,
        }
    }

    fn encode(going: Option<&Going>, out: &mut Writer) {
        let (tag, a, b) = match going {
            None => (0, 0, 0),
            Some(Going::Fades(ms)) => (1, *ms, 0),
            Some(Going::Departs(departure)) => (2, departure.whole_ms, departure.fade_ms),
        };
        out.u8(tag);
        out.u32(a);
        out.u32(b);
    }

    fn decode(input: &mut Reader) -> Result<Option<Going>, DecodeError> {
        let at = input.at();
        match (input.u8()?, input.u32()?, input.u32()?) {
            (0, 0, 0) => Ok(None),
            (1, ms, 0) => Ok(Some(Going::Fades(ms))),
            (2, whole_ms, fade_ms) => Ok(Some(Going::Departs(Departure { whole_ms, fade_ms }))),
            _ => Err(input.invalid("going", at)),
        }
    }
}

/// A thing out of the world, still drawn as it goes (`Departure`): as it
/// was when it went, and how long it is drawn yet (ms), over the last
/// `fade_ms` of them fading out. Nothing in the world meets it: it is only
/// the view's.
#[derive(Debug, Clone, PartialEq)]
pub struct Departing {
    pub entity: EntityState,
    pub left_ms: u32,
    pub fade_ms: u32,
}

impl Departing {
    /// One that went as `entity` is, going as `departure` says.
    pub fn new(mut entity: EntityState, departure: Departure) -> Self {
        (entity.life_ms, entity.going) = (None, None);
        Departing {
            entity,
            left_ms: departure.whole_ms + departure.fade_ms,
            fade_ms: departure.fade_ms,
        }
    }

    /// How opaque it is drawn: 1 whole, 0 gone.
    pub fn alpha(&self) -> f32 {
        if self.fade_ms == 0 {
            return 1.0;
        }
        (self.left_ms as f32 / self.fade_ms as f32).fmin(1.0)
    }
}

impl EntityState {
    /// Whether it is a character: a player or a creature, moving by move_body
    /// and fighting.
    pub fn is_actor(&self) -> bool {
        is_actor(self.kind)
    }

    /// Its sheet: its own, or that of its facts in `instances`.
    pub fn sheet_in(&self, instances: &crate::Instances) -> Option<Sheet> {
        (self.sheet).or_else(|| instances.of_entity(self)?.sheet)
    }
}

/// Players and creatures are characters.
pub(crate) fn is_actor(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::Avatar(_) | Kind::Object(ObjectKind::Creature, _)
    )
}

#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    /// The tick this state is the result of; 0 before the first step.
    pub tick: u64,
    /// Sim time at the end of `tick`, the sum of the steps' milliseconds.
    pub time_ms: u64,
    /// The module the world is in; `None` for a level without one.
    pub place: Option<Place>,
    /// Ordered by id.
    pub entities: Vec<EntityState>,
    /// A module change asked for in this step.
    pub transition: Option<Transition>,
    /// The modules left, by name.
    pub stash: Stash,
    /// The area's sound as scripts set it.
    pub area_sound: AreaSound,
    /// The screen's fade as scripts and the engine last set it; `None`
    /// clear.
    pub fade: Option<Fade>,
    /// The engine's fade in at the module's beginning.
    pub world_fade_in: WorldFadeIn,
    /// The video effect scripts enabled (`EnableVideoEffect`), a
    /// `videoeffects.2da` row, until they disable it
    /// (`DisableVideoEffect`); kept across modules.
    pub video_effect: Option<u16>,
    /// Conversations under way, barks, custom tokens.
    pub talk: Told,
    /// The party's gold and items, the trades under way and their stock.
    pub goods: Arc<Goods>,
    pub spawned: Arc<Vec<Spawned>>,
    /// Those of `entities` who came from another cell, with their facts,
    /// because the level of this cell lacks their templates. The bytes and the
    /// hash of a snapshot do not have them. Whoever stores or sends a cell
    /// keeps them beside its snapshot (`Visitors::encode`). `away` is empty.
    pub visitors: Arc<Visitors>,
    /// The module's placements as first installed, which a changed module
    /// is matched against (`crate::reconcile`); none for a module whose
    /// save did not keep them.
    pub roster: Option<Arc<Vec<Origin>>>,
    /// The journal and the party's XP.
    pub progress: Arc<Progress>,
    /// Who each seat's player is, by seat (`persona`).
    pub personas: Arc<Vec<crate::persona::Persona>>,
    /// The seats the session holds (`WorldConfig::seats`): its players and
    /// its guests, a body or not (I30 P1).
    pub seats_held: u8,
    /// When the whole party went down (sim ms): the loss (I30 P13).
    pub lost: Option<u64>,
    /// The party is in combat (`world::party`: KOTOR's "enemies nearby"),
    /// as the step left it.
    pub in_combat: bool,
    /// A break holds, called by this seat (P10): steps change nothing but
    /// their tick until it ends.
    pub paused_by: Option<Seat>,
    /// An exit a player walked into, waiting for the others (P16).
    pub ready: Option<ReadyCheck>,
    /// The companions kept for the seats that drove them, by seat
    /// (`world::drivers`).
    pub kept: Vec<Kept>,
    /// The own characters of the players who are away, by seat, when the project wants something
    /// for them (`world::drivers`).
    pub absent: Vec<Absent>,
    /// The companion leading the party (`world::lent`: the host's portrait
    /// click or a script's `SetPartyLeader`), which the first seat moves
    /// while its own character stands.
    pub leading: Option<SimId>,
    /// Solo mode is on (`GetSoloMode`): the companions stand rather than
    /// follow the leader. The scripts' party table holds it; this is made
    /// again each step, for the HUD's solo toggle.
    pub solo: bool,
    /// The minigame in play, in a minigame's module.
    pub minigame: Option<crate::minigame::Course>,
    /// The pazaak matches under way (`PlayPazaak`), each its player's
    /// (`pazaak_of`, I30 P20).
    pub pazaak: Vec<crate::pazaak::Match>,
    /// What the party explored of each area's map, by module, here and in
    /// the modules left (`fog`).
    pub explored: Arc<Vec<crate::fog::Explored>>,
    /// The scripts' visual effects on the module's doors and placeables,
    /// until they end (`visuals`).
    pub visuals: Vec<crate::visuals::OnObject>,
    /// The things destroys took out of the world still drawn going, by id
    /// (`Departing`): the view's alone.
    pub departing: Vec<Departing>,
    /// The in-game screens as scripts leave them (`Screens`).
    pub screens: Screens,
    /// The seats' remote droids, by seat (`crate::remote`): made again each
    /// step, never saved.
    pub remotes: Vec<crate::remote::Remote>,
    /// How scripts changed the factions' standings (`AdjustReputation`,
    /// `script::State::reputation`), as the step left them: what the view
    /// reads a creature's hostility by (`standings`), on a host and a guest
    /// alike. The scripts' state is the save's truth; this is made again
    /// each step.
    pub standing: Arc<crate::module::Adjustments>,
    /// TSL's puppets in the party (`script::party::Party::puppet_creatures`:
    /// Bao-Dur's remote), by body: they follow the first seat but are no
    /// party member it lists or leads (`follows`). Made each step from the
    /// scripts' party table.
    pub puppets: Vec<SimId>,
    /// The rules the blades play by, the session's (`saber::duel`).
    pub saber_rules: crate::combat::saber::SaberRules,
    /// Whether the session plays with targeted blocks, the player's choice
    /// when the game started. It counts only under the Advanced rules
    /// (`SimWorld::targeted`).
    pub targeted_blocks: bool,
    /// In one of the party's bases (`script::party::BASES`), the creatures
    /// of the party table's available companions that stand out of the
    /// party (`Party::waiting_creatures`). The in-game pages show them
    /// after the party (`cast::pages_of`). Elsewhere it is empty.
    pub waiting: Vec<SimId>,
    /// The share of the normal damage the party and the enemies take, the
    /// session's (`combat::damage::Taken`).
    pub damage_taken: crate::combat::damage::Taken,
    /// The session's cheat rule, and whether a cheat was ever carried out
    /// outside an arena level (`world::cheats`).
    pub cheats: crate::cheats::Cheats,
    /// Active paired combat choreography exchanges emitted by mods or grounded
    /// `ForceLeap` landings (PR 5.4). Synced to solo and co-op views; omitted
    /// from `first_party_hash()`.
    pub combat_exchanges: Vec<crate::world::ground_nav::CombatExchange>,
    /// `ForceLeap` arcs in the air, in actor order (PR 5.4). A loaded save
    /// and a co-op guest's prediction finish them as the authority does.
    /// Only a `[sim]` mod starts one, so they are omitted from
    /// `first_party_hash()` like `combat_exchanges`.
    pub force_leaps: Vec<crate::world::ground_nav::ForceLeapArc>,
    /// Active mod-requested pause (`ModPauseState`: owning mod index and
    /// reason tag), carried across snapshots, late join, and rollback.
    /// `None` when no mod pause holds. Left out of `first_party_hash()`.
    pub mod_pause: Option<ModPause>,
    /// Number of world-holding conversations started so far (`scene::Held`),
    /// passed as `CombatStepCtx::conversations` so only world-holding
    /// conversations clear the party's Enemy Sighted memory and stale round
    /// blows. Left out of `first_party_hash()`.
    pub world_conversations: u32,
    /// The AI style (`NPC_AISTYLE_*`) of each party member that its scripts
    /// or a player set one for, in id order. The scripts' party table holds
    /// it (`script::party::Party::ai_styles`); this is made again each step
    /// for the Character Sheet. It is left out of `first_party_hash()`.
    pub ai_styles: Vec<(SimId, u8)>,
    /// Active ground-nav goals requested by `[sim]` mods
    /// (`SimCmd::SetNavGoal`), in rising actor id order. Empty in unmodded
    /// runs and left out of `first_party_hash()`.
    pub mod_nav_goals: Vec<(SimId, crate::world::ground_nav::NavGoalEntry)>,
    /// Active arrival-facing goals owned by `[sim]` mods (`ModFacingGoals`),
    /// in rising actor id order. Empty in unmodded runs and left out of
    /// `first_party_hash()`.
    pub mod_facing_goals: Vec<(SimId, crate::world::ground_nav::FacingGoalEntry)>,
    /// Active off-mesh navigation link crossings in progress
    /// (`ActiveLinkCrossings`), in rising actor id order. Empty on levels
    /// without navigation links and left out of `first_party_hash()`.
    pub link_crossings: Vec<(SimId, crate::walk::LinkCrossing)>,
    /// The vehicles, ships and stations, and who rides in them, in rising id
    /// order. A riding creature and a character in a seat are entities of their
    /// own kind, and here is only what they have to do with a craft. It is
    /// empty in KOTOR and TSL without mods, and no part of
    /// [`Snapshot::first_party_hash`].
    pub crafts: Vec<(SimId, sim_world::craft::CraftState)>,
    /// The shots from the guns of crafts, in the order in which they were fired.
    /// It is left out of [`Snapshot::first_party_hash`] like the crafts.
    pub shots: Vec<sim_world::craft::CraftShot>,
    pub shared: SimRng,
    pub authority: SimRng,
    /// Numbers the entities the world makes.
    pub ids: sim_world::NextId,
    /// The next `CellId` to hand out when the party enters an unvisited
    /// module (Phase 2B.1).
    pub next_cell: u32,
    /// The `sim_mod_index` of each switchable `[sim]` mod that is turned on
    /// now, in ascending order with no repeats (PR 5.1). A `[sim]` mod that
    /// is not switchable is always active and is never listed here.
    /// `Action::SetModMode` changes the list. It is left out of
    /// `first_party_hash`.
    pub active_sim_modes: Vec<u16>,
    /// Monotonic counter incremented on every mode switch transaction that
    /// goes ahead (`ActiveSimModes::epoch`, Phase C). Left out of
    /// `first_party_hash()`.
    pub mode_epoch: u32,
    /// Switchable mode change waiting for a blocking state (conversation,
    /// leader Pazaak/minigame, or area change) to end
    /// (`ActiveSimModes::pending`, Phase C). Left out of `first_party_hash()`.
    pub pending_mode_switch: Option<crate::PendingModeSwitch>,
    /// The active cell's `all_peers` mod component sections (Phase 2B.3).
    pub mod_components: sim_world::SharedSections<crate::components::ComponentSection>,
    /// The active cell's `authority_only` mod component sections (Phase 2B.3).
    /// Saved and replayed on the host; never sent to clients and omitted from
    /// `Snapshot::hash`.
    pub authority_components: sim_world::SharedSections<crate::components::ComponentSection>,
    /// World-scoped `all_peers` mod KV sections (PR 4.3, `<= 1 KiB/mod`,
    /// `<= 4 KiB/profile`). Covered by `Snapshot::hash()` and synced to peers.
    pub mod_kv: sim_world::SharedSections<crate::kv::KvSection>,
    /// World-scoped `authority_only` mod KV sections + per-mod RNG counters
    /// (PR 4.3). Saved and replayed on the host; never sent to clients and
    /// omitted from `Snapshot::hash()`, covered by `Snapshot::authority_hash()`.
    pub authority_kv: sim_world::SharedSections<crate::kv::KvSection>,
    /// Authority-only deferred mod events carried across ticks (PR 4.3 / 4.5).
    /// Omitted from `Snapshot::hash()`, covered by `Snapshot::authority_hash()`.
    pub deferred_mod_events: Vec<sim_core::cold_cx::DeferredModEvent>,
    /// What the crafts of the active cell know of each other through their
    /// sensors. Saved and replayed on the host; never sent to clients and
    /// omitted from `Snapshot::hash()`, covered by `Snapshot::authority_hash()`.
    pub contacts: sim_world::contacts::Contacts,
    /// The campaign tables of the mods, and where their systems are. Never sent to clients.
    pub mod_data: sim_world::ModData,
}

/// A companion kept for the seat that drove it (I31): its `NPC_*` number
/// and when the seat last drove it (sim ms). For `world::drivers::KEEP_MS`
/// from then the seat takes it again when it speaks, and no other seat
/// does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Kept {
    pub seat: Seat,
    pub npc: u8,
    pub at_ms: u64,
}

impl Snapshot {
    /// BLAKE3 of the encoding up to the stash's bytes (their digest is in
    /// the tail), so it costs the live state, however many modules are left.
    ///
    /// Streams directly into BLAKE3 using a single reused scratch buffer,
    /// interned cold sheets, and cached `SharedSections` wire blobs (`Seam 7+`)
    /// so unchanged mod sections avoid re-encoding and giant state allocations.
    pub fn hash(&self) -> SnapshotHash {
        Gathered::with(|hasher| {
            hasher.write_with(|buf| {
                self.encode_head(buf);
                buf.u32(u32::try_from(self.entities.len()).expect("fewer than 2^32 entities"));
            });
            for entity in &self.entities {
                hasher.write_with(|buf| {
                    encode_entity_hot(entity, buf);
                    encode_entity_cold(entity, buf);
                });
            }
            hasher.write_with(|buf| self.encode_tail(buf));
            let mod_comp = self
                .mod_components
                .encoded_or_init(crate::components::encode_sections_arc);
            hasher.update(&mod_comp);
            let mod_kv = self
                .mod_kv
                .encoded_or_init(|s| crate::kv::encode_kv_sections_arc(s, false));
            hasher.update(&mod_kv);
        })
    }

    /// Host-only determinism hash covering [`Self::hash`] plus every
    /// authority-only mod state surface (`authority_components`, `authority_kv`
    /// including per-mod RNG counters, and `deferred_mod_events`) and the
    /// `contacts` of crafts and the `mod_data`. Never sent
    /// on the wire or compared against client `Snapshot::hash()`.
    pub fn authority_hash(&self) -> SnapshotHash {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"kjk-authority-hash-v1\0");
        hasher.update(&self.hash().0);
        let auth_comp = self
            .authority_components
            .encoded_or_init(crate::components::encode_sections_arc);
        let auth_kv = self
            .authority_kv
            .encoded_or_init(|s| crate::kv::encode_kv_sections_arc(s, true));
        hasher.update(&auth_comp);
        hasher.update(&auth_kv);
        let mut ev = Writer::default();
        crate::kv::encode_deferred_events(&self.deferred_mod_events, &mut ev);
        hasher.update(&ev.0);
        // A game without crafts keeps the hash that it had before there were
        // contacts.
        if !self.contacts.is_empty() {
            hasher.update(&self.contacts.bytes());
        }
        if !self.mod_data.is_empty() {
            hasher.update(&self.mod_data.digest());
        }
        SnapshotHash(*hasher.finalize().as_bytes())
    }

    /// BLAKE3 of the first-party state, leaving out the snapshot format
    /// version and the fields Phase 2B adds so the converted replay check
    /// can compare a branch against a corpus recorded on its base
    /// (`docs/EQUIVALENCE.md`).
    ///
    /// Fields left out of this hash:
    /// - Head `VERSION`: format bumps always move the version number (2B.0).
    /// - Head `next_cell` and `Place::cell` (active and stashed): cell IDs
    ///   are additive metadata and converted pre-2B snapshots number stashed
    ///   modules in stored order rather than visit order (2B.1).
    /// - `Fighter::last_command.extra`: mod input bits (2B.2).
    /// - `mod_components`, `authority_components`, and stashed mod component
    ///   sections (2B.3).
    /// - Head `active_sim_modes`: which switchable `[sim]` mods are turned
    ///   on (PR 5.1). A world without such mods always has an empty list, so
    ///   leaving it out keeps unmodded recordings equal to their base.
    /// - Tail `combat_exchanges` and `force_leaps`: paired combat choreography
    ///   exchanges and `ForceLeap` arcs (PR 5.4), empty in unmodded runs and
    ///   left out so unmodded equivalence is unchanged.
    /// - Tail `ai_styles`, `mod_nav_goals`, `mod_facing_goals`, `mod_pause`,
    ///   `world_conversations`, and `link_crossings`: the party members' AI
    ///   styles, active `[sim]` mod navigation/facing goals, mod pause
    ///   ownership/reason, world-holding conversation count, and active
    ///   off-mesh navigation link crossings. A recording made before them has
    ///   none of them, so they are left out.
    pub fn first_party_hash(&self) -> SnapshotHash {
        SnapshotHash(*blake3::hash(&self.encode_first_party_state()).as_bytes())
    }

    /// The cell ID assigned to `module` (active or stashed), matching names
    /// case-insensitively.
    pub fn cell_of(&self, module: &str) -> Option<CellId> {
        if let Some(place) = &self.place
            && place.module.eq_ignore_ascii_case(module)
        {
            return Some(place.cell);
        }
        self.stash
            .iter()
            .find(|stashed| stashed.place.module.eq_ignore_ascii_case(module))
            .map(|stashed| stashed.place.cell)
    }

    /// The module name that holds `cell` (active or stashed).
    pub fn module_of(&self, cell: CellId) -> Option<&str> {
        if let Some(place) = &self.place
            && place.cell == cell
        {
            return Some(place.module.as_str());
        }
        self.stash
            .iter()
            .find(|stashed| stashed.place.cell == cell)
            .map(|stashed| stashed.place.module.as_str())
    }

    /// The screen as a loaded game shows it: a covering fade lifts over
    /// `LIFT_MS`, as it does when a module has loaded, and no fade in waits
    /// for a conversation any more. The games keep neither in a save. The
    /// fade lives in the game's screen, and when a save has loaded, the
    /// game fades the area in unless a conversation holds the fade.
    /// `HoldWorldFadeInForDialog`'s hold is the screen's too, so a save
    /// made on a black screen loads showing the area (issue 645). A fade
    /// that a script locked (`SetFadeUntilScript`) stays, and a
    /// conversation under way keeps the fades its lines set.
    pub fn fade_in_as_loaded(&mut self) {
        if !self.talk.conversations.is_empty() {
            return;
        }
        self.fade = self.fade.map(|fade| fade.lifted(self.time_ms));
        self.world_fade_in = WorldFadeIn::Done;
    }

    /// Fits a snapshot made with the sets `was` to the sets `now`. A
    /// fighter's set keeps its meaning where `now` has a set of the same
    /// digest, and becomes 0 elsewhere. The set of the same name and digest
    /// is taken first, so a fighter in the second of two sets with equal
    /// digests stays in it. Without one, the first set of the same digest is
    /// taken. A queued set that becomes 0 is no longer queued, and a queued
    /// set 0 stays queued. When any number changed, or the two lists differ at
    /// all, every pose drops its played parts and every part that names a
    /// frame at or past `lent` (`Posed::drop_played`). `lent` is the first
    /// frame the new level's skeleton does not own, so no part is left on a
    /// frame the old sets lent. A level without a skeleton owns no frame
    /// (`lent` is 0), as when a save made with Jedi Academy is loaded
    /// without it. Every pose is dropped there, whatever the sets are. The
    /// fighters in the area, those departing and those in the modules left
    /// are all fitted. Returns the names of the sets that are gone.
    pub fn fit_stances(
        &mut self,
        was: &[(String, [u8; 32])],
        now: &[(String, [u8; 32])],
        lent: i32,
    ) -> Vec<String> {
        let kept = |(name, digest): &(String, [u8; 32])| {
            now.iter()
                .position(|(n, d)| n == name && d == digest)
                .or_else(|| now.iter().position(|(_, d)| d == digest))
        };
        let gone = was
            .iter()
            .filter(|&set| kept(set).is_none())
            .map(|(name, _)| name.clone())
            .collect();
        let number = |set: u8| {
            usize::from(set)
                .checked_sub(1)
                .and_then(|at| was.get(at))
                .and_then(kept)
                .and_then(|at| u8::try_from(at + 1).ok())
                .unwrap_or(0)
        };
        let mut stashed = self.stash.to_vec();
        let mut fighters: Vec<&mut Fighter> = self
            .entities
            .iter_mut()
            .chain(self.departing.iter_mut().map(|going| &mut going.entity))
            .chain(stashed.iter_mut().flat_map(|left| left.entities.iter_mut()))
            .filter_map(|entity| entity.fighter.as_mut())
            .collect();
        let mut changed = was != now;
        for f in fighters.iter_mut() {
            let set = number(f.stance_set);
            let queued = f
                .stance_queued
                .map(number)
                .filter(|&queued| queued != 0 || f.stance_queued == Some(0));
            changed |= set != f.stance_set || queued != f.stance_queued;
            changed |= lent <= 0 && f.pose != Default::default();
            f.stance_set = set;
            f.stance_queued = queued;
        }
        if changed {
            for f in fighters {
                f.pose.drop_played(lent);
            }
            self.stash = Stash::new(stashed);
        }
        gone
    }

    /// Remaps every [`EntityState`] stored in this snapshot
    /// (live entities, departing entities, and stashed visited modules).
    /// The callback returns whether the entity was modified.
    pub(crate) fn remap_entities(&mut self, mut remap: impl FnMut(&mut EntityState) -> bool) {
        for entity in &mut self.entities {
            remap(entity);
        }
        for going in &mut self.departing {
            remap(&mut going.entity);
        }
        if let Stash::Full(left) = &self.stash {
            let mut stashed = left.modules.to_vec();
            let mut changed = false;
            for entry in &mut stashed {
                for entity in &mut entry.entities {
                    changed |= remap(entity);
                }
            }
            if changed {
                self.stash = Stash::new(stashed);
            }
        }
    }

    pub fn get(&self, id: SimId) -> Option<&EntityState> {
        self.entities
            .binary_search_by_key(&id, |entity| entity.id)
            .ok()
            .map(|at| &self.entities[at])
    }

    /// Entity `id` as drawn: in the world, or departing (`departing`); a
    /// seat's own character out of the area (`away`) is not.
    pub fn drawn(&self, id: SimId) -> Option<&EntityState> {
        self.get(id)
            .filter(|entity| !self.away(entity))
            .or_else(|| {
                self.departing
                    .binary_search_by_key(&id, |going| going.entity.id)
                    .ok()
                    .map(|at| &self.departing[at].entity)
            })
    }

    /// Every entity drawn: those in the world but a seat's own character
    /// out of the area (`away`), then those departing.
    pub fn all_drawn(&self) -> impl Iterator<Item = &EntityState> {
        self.entities
            .iter()
            .filter(|entity| !self.away(entity))
            .chain(self.departing.iter().map(|going| &going.entity))
    }

    /// Whether `entity` is a seat's own character while the seat plays
    /// another (`world::switch`).
    pub fn benched(&self, entity: &EntityState) -> bool {
        match entity.kind {
            Kind::Avatar(seat) => self.driven(seat).is_some() || self.absence(seat).is_some(),
            _ => false,
        }
    }

    /// What became of the own character of `seat`, whose player is away.
    pub fn absence(&self, seat: Seat) -> Option<Absence> {
        let absent = self.absent.iter().find(|absent| absent.seat == seat)?;
        Some(absent.is).filter(|is| *is != Absence::Waits)
    }

    /// Whether `entity` is benched out of the area, as its game has it
    /// (`world::switch::leaves_area`: TSL's, not K1's), or gone because its player is away.
    pub fn away(&self, entity: &EntityState) -> bool {
        let Kind::Avatar(seat) = entity.kind else {
            return false;
        };
        if let Some(absence) = self.absence(seat) {
            return absence == Absence::Gone;
        }
        let game = self.place.as_ref().map_or_else(Default::default, |place| {
            crate::combat::passive::Game::named(&place.game)
        });
        self.driven(seat).is_some() && crate::world::switch::leaves_area(game)
    }

    /// A new id, the next the world would give, taken: for what is put
    /// into a snapshot by hand before a world is made of it (a story
    /// restore's companions, and the holders of what companions away keep).
    /// `None` when none is left.
    pub fn take_id(&mut self) -> Option<SimId> {
        self.ids.take()
    }

    /// The body `seat`'s player moves, as the sim's `acting_body` has it:
    /// for the first seat the companion leading the party (`leading`),
    /// which goes before the one it is switched to; else the creature it
    /// drives (a companion, I30 P2; for the first seat, the one it is
    /// switched to, `world::switch`, its own character benched meanwhile),
    /// else its avatar; `None` while it watches (P3).
    pub fn body(&self, seat: Seat) -> Option<&EntityState> {
        self.leading
            .filter(|_| seat == crate::world::LEADER_SEAT)
            .and_then(|id| self.get(id))
            .or_else(|| self.driven(seat))
            .or_else(|| self.own(seat).filter(|_| self.absence(seat).is_none()))
    }

    /// The seat whose commands act through `entity`, if any. It is worked
    /// out by the sim's own rule (`world::keyed_by`) from the seat the body
    /// carries (`carried`) and the companion leading the party (`leading`).
    /// A creature its mind plays has none. The leader's own character has
    /// none while a companion leads or while it is benched.
    pub fn seat_of(&self, entity: &EntityState) -> Option<Seat> {
        crate::world::keyed_by(self.carried(entity), entity.id, self.leading)
    }

    /// The seat `entity` carries, as the sim's `Avatar` component has it. A
    /// companion carries the seat that drives it, a guest's or the first
    /// seat's after a switch. A seat's own character carries its seat
    /// unless that seat drives another body, which leaves it benched.
    fn carried(&self, entity: &EntityState) -> Option<Seat> {
        let driver = entity.fighter.and_then(|fighter| fighter.mind.driver);
        driver.or(match entity.kind {
            Kind::Avatar(seat) if !self.benched(entity) => Some(seat),
            _ => None,
        })
    }

    /// Whether a seat plays `entity` (`seat_of`).
    pub fn played(&self, entity: &EntityState) -> bool {
        self.seat_of(entity).is_some()
    }

    /// Whether a conversation holds the world (S1, `Told::holds_world` of
    /// `seat_bodies`), as the sim's step had it.
    pub fn holds_world(&self) -> bool {
        !self.talk.conversations.is_empty() && self.talk.holds_world(&self.seat_bodies())
    }

    /// Each seat's body as the sim collects them (`scene::seat_bodies`):
    /// its `body`, which is the one it acts through (`acting_body`, the
    /// companion leading the party for seat 0); none for a watching seat.
    /// The drivers' probe `seat_bodies_agree` holds the two together.
    pub fn seat_bodies(&self) -> Vec<ObjectId> {
        let seats =
            (0..self.seats()).filter_map(|seat| Some((Seat(seat), self.body(Seat(seat))?.id)));
        crate::world::seat_bodies(seats, None)
    }

    /// The creature `seat` drives (`Mind::driver`), if it drives one.
    fn driven(&self, seat: Seat) -> Option<&EntityState> {
        self.entities.iter().find(|entity| {
            matches!(entity.kind, Kind::Object(ObjectKind::Creature, _))
                && entity.fighter.is_some_and(|f| f.mind.driver == Some(seat))
        })
    }

    /// Whether targeted blocks apply in this session, as the world has it
    /// (`SimWorld::targeted`): only under the Advanced rules, with the flag
    /// set.
    pub fn targeted(&self) -> bool {
        self.saber_rules.targeted(self.targeted_blocks)
    }

    /// Whether `entity` is in the party as the sim has it
    /// (`world::party_member`): a seat's own character benched while the
    /// seat plays another (`world::switch`) is not; one standing while a
    /// companion leads is.
    pub fn in_party(&self, entity: &EntityState) -> bool {
        crate::world::party_member(entity) && !self.benched(entity)
    }

    /// Whether a shot that `shooter` fires may stop on `target`'s body, as
    /// the sim decides it for its shots (`combat_action::fire`): its crosshair's
    /// line passes through every other body. With friendly fire off, a
    /// party member's shot passes through the party (`Targets::met_by`).
    /// A shot stops on a character only if the shooter's mind attacks it,
    /// both are in the party, or the two are hostile by faction
    /// (`Sides::met`). So it passes through a neutral, such as a bantha,
    /// and through an ally that is not in the party. A body with no side
    /// (no fight or no sheet) stops it. `instances` is
    /// `Instances::in_snapshot` of this snapshot in `level`.
    pub fn shot_stops_on(
        &self,
        (level, instances): (&crate::Level, &crate::Instances),
        shooter: &EntityState,
        target: &EntityState,
    ) -> bool {
        use crate::combat::{FriendlyFire, Relation};
        let party = [shooter, target].map(|entity| self.in_party(entity));
        let are_rivals = self.standing.parts(shooter.id.0, target.id.0);
        if level.friendly_fire() == FriendlyFire::Off && party == [true, true] && !are_rivals {
            return false;
        }
        let side = |entity: &EntityState, party: bool| {
            let fighter = entity.fighter.as_ref()?;
            let sheet = entity.sheet_in(instances)?;
            Some(crate::module::Side {
                id: entity.id.0,
                faction: crate::world::faction_of(fighter, &sheet),
                party,
            })
        };
        let (Some(from), Some(to)) = (side(shooter, party[0]), side(target, party[1])) else {
            return true;
        };
        let standing = self.standings_in(level);
        shooter.fighter.as_ref().and_then(|fighter| fighter.target) == Some(target.id)
            || (from.party && to.party)
            || crate::module::relation(standing, from, to) == Relation::Hostile
    }

    /// The mines in this snapshot that a player's shot stops on
    /// (`traps::shootable`), as floor-snapped `shot_box` bodies without
    /// `BODY` set so a view's predicted bolt or aim line stops on them as on
    /// the level rather than foretelling a creature hit.
    pub fn shootable_mines(
        &self,
        level_and_instances: (&crate::Level, &crate::Instances),
    ) -> Vec<collision::Body> {
        self.shootable_mines_with_rules(level_and_instances, &rules::DEFAULTS)
    }

    /// [`shootable_mines`] reading a live [`rules::RuleBook`].
    pub fn shootable_mines_with_rules(
        &self,
        (level, instances): (&crate::Level, &crate::Instances),
        book: &rules::RuleBook,
    ) -> Vec<collision::Body> {
        use crate::module::ObjectKind;
        use crate::script::{Holder, Hook};
        let table = (level.script_module()).map_or(&[][..], |module| &module.traps[..]);
        self.entities
            .iter()
            .filter(|entity| matches!(entity.kind, Kind::Object(ObjectKind::Trigger, _)))
            .filter_map(|entity| {
                let state = entity.object?;
                let facts = instances.of_entity(entity)?;
                let found = facts.trap.as_ref()?;
                let own =
                    Hook::TrapTriggered.in_scripts(Holder::Object(facts.kind), &facts.scripts);
                let row = table.get(usize::from(found.row));
                crate::traps::shootable(state.trap, false, own, row).then_some(())?;
                let middle = crate::traps::floor_middle(level, &facts.geometry, entity.position);
                let (min, max) = crate::traps::shot_box_with_rules(middle, book);
                Some(collision::Body {
                    entity: entity.id.0,
                    min,
                    max,
                    contents: collision::Contents::BODY,
                })
            })
            .collect()
    }

    /// Why the map page's return to the Ebon Hawk is refused now, as K1's
    /// executable checks it each time the page shows (`Transit::refused`):
    /// the area keeps the party from leaving (`barred`: its transit
    /// disabled, or the area unescapable), a party member stands farther
    /// from the leader than the rule, or a foe is near (`in_combat`, the
    /// executable's hostile creature that sees a party member [verify]); 0
    /// for none.
    pub fn transit_refusal(&self, barred: bool) -> u32 {
        if barred {
            return transit::BARRED;
        }
        use rules::party::return_to_ship::TOGETHER_M;
        let leader = self.body(crate::world::LEADER_SEAT);
        let apart = leader.is_some_and(|leader| {
            self.entities
                .iter()
                .filter(|entity| self.in_party(entity) && !self.puppets.contains(&entity.id))
                .any(|entity| {
                    let d: f32 = (0..3)
                        .map(|axis| {
                            let delta = entity.position[axis] - leader.position[axis];
                            delta * delta
                        })
                        .sum();
                    d > TOGETHER_M * TOGETHER_M
                })
        });
        if apart {
            transit::APART
        } else if self.in_combat {
            transit::FOES
        } else {
            0
        }
    }

    /// Whether `entity` is a companion following `seat`'s player: one the
    /// party lists and its leader key or a portrait may make lead. A puppet
    /// follows too but is none (`puppets`), as TSL's party table keeps its
    /// puppets apart from its members.
    pub fn follows(&self, entity: &EntityState, seat: Seat) -> bool {
        matches!(entity.kind, Kind::Object(..))
            && entity
                .fighter
                .is_some_and(|fighter| fighter.mind.leader == Some(seat))
            && !self.puppets.contains(&entity.id)
    }

    /// The template of what character `holder` wears in `slot`
    /// (`inventory::slots`), as the goods tell it: the party's members
    /// whole, the others in the module their weapons and body armour.
    pub fn worn(&self, holder: u32, slot: u8) -> Option<&str> {
        self.goods
            .items
            .iter()
            .find(|(_, item)| item.holder == holder && item.slot == Some(slot))
            .map(|(_, item)| item.template.as_str())
    }

    /// `seat`'s own character (its avatar), whatever body it moves.
    pub fn own(&self, seat: Seat) -> Option<&EntityState> {
        self.entities
            .iter()
            .find(|entity| entity.kind == Kind::Avatar(seat))
    }

    /// The conversation `seat`'s screen shows (R1): the one its body stands
    /// in, else a party conversation, which every seat sees, a watching one
    /// too.
    pub fn talk_for(&self, seat: Seat) -> Option<&Conversation> {
        self.stands_in(seat).or_else(|| self.talk.party())
    }

    /// Whether `talk` hears a skip that seat `seat` sends now, as the
    /// conversations' pass hears one (`dialogue::advance`): `talk` is the
    /// conversation the seat answers (`talk_for`, not one it only
    /// watches), the seat drives a body, and the conversation is not held
    /// (`Conversation::on_hold`: paused by a script, or waiting on a party
    /// member). Whether the skip then ends the line is
    /// `dialogue::skip_ends_line`'s. A view stops a line's voice on a skip
    /// only where both hold, so a skip the world does not hear never
    /// leaves the line waiting out its time in silence.
    pub fn hears_skip(&self, seat: Seat, talk: &Conversation) -> bool {
        self.body(seat).is_some()
            && self.talk_for(seat).is_some_and(|mine| mine.id == talk.id)
            && !talk.on_hold()
    }

    /// The conversation `seat`'s body stands in (R3), if any.
    pub fn stands_in(&self, seat: Seat) -> Option<&Conversation> {
        self.body(seat)
            .and_then(|body| self.talk.holding(ObjectId(body.id.0)))
    }

    /// Whether `seat`'s player may leave `talk` (R6), the Leave row's state:
    /// none while one seat alone plays a body (one player plays as before:
    /// the sim's `together`), watching, or in a party conversation it is not
    /// the listener of (only its listener leaves one); else whether it is
    /// unlocked, or it joined a player's own (issue 636: a joined player
    /// steps out of a locked one too). The host's own character stands for
    /// its seat too while a companion it leads acts for it (an accepted
    /// request's listener).
    pub fn may_leave(&self, seat: Seat, talk: &Conversation) -> Option<bool> {
        let own = (seat == crate::world::LEADER_SEAT)
            .then(|| self.own(seat))
            .flatten();
        let bodies = || {
            [self.body(seat), own]
                .into_iter()
                .flatten()
                .map(|body| ObjectId(body.id.0))
        };
        let stands = bodies().any(|body| match talk.party {
            true => talk.listener == body,
            false => talk.holds(body),
        });
        let joined = !talk.party && bodies().any(|body| talk.joined.contains(&body));
        (self.together() && stands).then_some(!talk.locked || joined)
    }

    /// More than one seat plays a body, as the sim's `View::together` has
    /// it: watching seats count nothing.
    pub fn together(&self) -> bool {
        (0..self.seats())
            .filter(|&seat| self.body(Seat(seat)).is_some())
            .count()
            > 1
    }

    /// The pazaak match `seat` plays (`pazaak::played_by`), paused or not.
    pub fn pazaak_of(&self, seat: Seat) -> Option<&crate::pazaak::Match> {
        let driven =
            (0..self.seats()).filter_map(|seat| Some((Seat(seat), self.body(Seat(seat))?.id.0)));
        crate::pazaak::played_by(&self.pazaak, seat, driven)
    }

    /// The video effect `seat`'s view takes (a `videoeffects.2da` row): its
    /// body's effects' (TSL's Force Sight, else Fury: `Effects::video_row`,
    /// as the executable's party update picks for the character the player
    /// controls), else the one scripts enabled.
    pub fn video_effect_for(&self, seat: Seat) -> Option<u16> {
        self.body(seat)
            .and_then(|body| body.fighter.as_ref())
            .and_then(|fighter| fighter.effects.video_row(self.time_ms))
            .or(self.video_effect)
    }

    /// The pazaak match `seat`'s body watches (R9a), if any: a body standing
    /// by a table, not a seat watching with no body of its own (I30 P3).
    pub fn watching(&self, seat: Seat) -> Option<&crate::pazaak::Match> {
        let body = self.body(seat)?.id.0;
        self.pazaak
            .iter()
            .find(|table| table.watchers.contains(&body))
    }

    /// What `seat`'s body is in (R10), if anything; none while the seat
    /// watches the game with no body (I30 P3) or its body is down. A body
    /// watching a match (`watching`) is not busy (R9a).
    pub fn busy(&self, seat: Seat) -> Option<Busy> {
        let body = self.standing(seat)?.id;
        let id = ObjectId(body.0);
        if self.talk.conversations.iter().any(|c| c.asking == id) {
            Some(Busy::Asking)
        } else if self.pazaak_of(seat).is_some() {
            Some(Busy::Pazaak)
        } else if self.goods.trade(body.0).is_some() {
            Some(Busy::Shopping)
        } else if self.talk_for(seat).is_some() {
            Some(Busy::Talking)
        } else {
            None
        }
    }

    /// Whether `seat`'s player takes `talk`'s story replies itself (I30
    /// P6): its body is the conversation's player character, or it is the
    /// host's, whose body the sim always counts as one (its own character,
    /// the body a script switched it to, the companion it leads through).
    /// Its screen draws them plain and sends them as replies; a seat
    /// watching takes none.
    pub fn takes_story(&self, seat: Seat, talk: &Conversation) -> bool {
        self.body(seat)
            .is_some_and(|body| seat == crate::world::LEADER_SEAT || body.id.0 == talk.pc.0)
    }

    /// Whether `seat`'s pick of a story reply in `talk` asks the host in
    /// (R5), as the sim decides it: its body stands in that private
    /// conversation and no player character does (the host's body, any
    /// player's own character). Elsewhere a screen only points at it (I30
    /// P6): a player character's pick would take it.
    pub fn asks_host(&self, seat: Seat, talk: &Conversation) -> bool {
        let Some(body) = self.body(seat) else {
            return false;
        };
        let host = self.body(crate::world::LEADER_SEAT).map(|host| host.id);
        let player = |id: &ObjectId| {
            Some(SimId(id.0)) == host
                || self
                    .get(SimId(id.0))
                    .is_some_and(|entity| matches!(entity.kind, Kind::Avatar(_)))
        };
        !talk.party
            && talk.holds(ObjectId(body.id.0))
            && !std::iter::once(&talk.listener)
                .chain(&talk.joined)
                .any(player)
    }

    /// Why the host's keys on a join request's card wait, if they do: a
    /// ready check is up, the host does not stand, or the sim would drop the
    /// answer to the first asking: the party is in combat, or one of the
    /// host's bodies (its character, the companion it leads) stands in
    /// another locked conversation.
    pub fn request_wait(&self) -> Option<RequestWait> {
        let host = crate::world::LEADER_SEAT;
        let first = self
            .talk
            .conversations
            .iter()
            .find(|c| c.asking != ObjectId::INVALID)
            .map(|c| c.id);
        let locked_in = |body: &EntityState| {
            self.talk
                .conversations
                .iter()
                .any(|c| Some(c.id) != first && c.locked && c.holds(ObjectId(body.id.0)))
        };
        if self.ready.is_some() {
            Some(RequestWait::ReadyCheck)
        } else if self.standing(host).is_none() {
            Some(RequestWait::Down)
        } else if self.in_combat {
            Some(RequestWait::InCombat)
        } else if [self.body(host), self.own(host)]
            .into_iter()
            .flatten()
            .any(locked_in)
        {
            Some(RequestWait::Talking)
        } else {
            None
        }
    }

    /// Why `seat` cannot ready for an exit (`party::kept`), if it cannot:
    /// only while more than one seat's body stands (R11), as the ready
    /// check itself keeps seats (`party::ready`).
    pub fn kept_from_exit(&self, seat: Seat) -> Option<&'static str> {
        let standing = (0..self.seats())
            .filter(|&seat| self.standing(Seat(seat)).is_some())
            .count();
        if standing < 2 {
            return None;
        }
        let body = self.body(seat)?.id;
        crate::world::party::kept(&self.talk.conversations, &self.pazaak, body)
    }

    /// `seat`'s body while it stands: none when it is down or dead, or the
    /// seat has no body (I30 P11: a downed player watches through the
    /// follow camera).
    pub fn standing(&self, seat: Seat) -> Option<&EntityState> {
        self.body(seat)
            .filter(|body| body.fighter.is_none_or(|f| f.alive()))
    }

    /// How many avatars are here (players with a body of their own).
    pub fn avatars(&self) -> u8 {
        let avatars = self
            .entities
            .iter()
            .filter(|entity| matches!(entity.kind, Kind::Avatar(_)))
            .count();
        u8::try_from(avatars).unwrap_or(u8::MAX)
    }

    /// Whether the party has been in `module`. That is true when it is in
    /// the module now, and when it left the module and the stash keeps it.
    pub fn visited(&self, module: &str) -> bool {
        let named = |place: &Place| place.module.eq_ignore_ascii_case(module);
        self.place.as_ref().is_some_and(named)
            || self.stash.iter().any(|stashed| named(&stashed.place))
    }

    /// The seats the session holds (`seats_held`): how many the server
    /// admits and an install makes room for.
    pub fn seats(&self) -> u8 {
        self.seats_held
    }

    /// Takes the test aids off every player's sheet, a benched one's too.
    /// The aids are god mode (`sheet::flags::IMMORTAL`) and ten times the
    /// damage (`sheet::flags::MIGHTY`), which `--god` and `--mighty` set.
    /// A playthrough's checkpoint keeps them, and a save made for a player
    /// from one has them taken off here.
    pub fn without_test_aids(&mut self) {
        use crate::combat::sheet::flags;
        let players = self
            .entities
            .iter_mut()
            .filter(|entity| matches!(entity.kind, Kind::Avatar(_)));
        for sheet in players.filter_map(|entity| entity.sheet.as_mut()) {
            sheet.flags &= !(flags::IMMORTAL | flags::MIGHTY);
        }
    }

    /// The players driving a body (I30 P21): the host, always one, and
    /// each other seat held (`seats_held`) whose `body` is not dead, or
    /// whose companion is kept for it while it is away (`kept`). A watching
    /// seat counts nothing. Where every seat has an avatar, that is every
    /// seat.
    pub fn players_driving(&self) -> u8 {
        let guests = (1..self.seats_held)
            .filter(|&seat| {
                self.body(Seat(seat))
                    .is_some_and(|body| body.fighter.is_none_or(|f| f.life != Life::Dead))
                    || self.kept.iter().any(|kept| kept.seat == Seat(seat))
            })
            .count();
        u8::try_from(guests + 1).unwrap_or(u8::MAX)
    }

    /// The players `module` was planned for, if this world is in it or
    /// left it (`Place::players`). A module is counted once, when it is
    /// first planned: its stash, a save made in it and a reinstall from its
    /// own link plan it for as many again.
    pub fn planned_players(&self, module: &str) -> Option<u8> {
        self.place
            .iter()
            .chain(self.stash.iter().map(|stashed| &stashed.place))
            .find(|place| place.module.eq_ignore_ascii_case(module))
            .map(|place| place.players)
    }

    /// What a plan of `module` from this world is for: the count it was
    /// planned for before, else the players driving a body now.
    pub fn players_for(&self, module: &str) -> u8 {
        self.planned_players(module)
            .unwrap_or_else(|| self.players_driving())
    }

    /// Entities by kind (`avatar`, `wanderer`, or an object kind's name),
    /// here and in the modules left: what a lifecycle run counts.
    pub fn census(&self) -> Census {
        let mut census = Census::default();
        for entity in &self.entities {
            *census.live.entry(kind_name(entity.kind)).or_insert(0) += 1;
        }
        for stashed in self.stash.iter() {
            census
                .stashed
                .insert(stashed.place.module.clone(), stashed.entities.len());
        }
        census
    }

    /// The whole state: what `hash` covers, then the host-only component/KV
    /// sections and deferred mod events, and the stash's bytes.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = self.encode_state();
        let auth_comp = self
            .authority_components
            .encoded_or_init(crate::components::encode_sections_arc);
        let auth_kv = self
            .authority_kv
            .encoded_or_init(|s| crate::kv::encode_kv_sections_arc(s, true));
        let mut ev = Writer::default();
        crate::kv::encode_deferred_events(&self.deferred_mod_events, &mut ev);
        out.extend_from_slice(&auth_comp);
        out.extend_from_slice(&auth_kv);
        out.extend_from_slice(&ev.0);
        out.extend_from_slice(&self.contacts.bytes());
        let mut data = Writer::default();
        self.mod_data.encode(&mut data);
        out.extend_from_slice(&data.0);
        out.extend_from_slice(self.stash.bytes());
        out
    }

    /// The encoding up to the authority-only sections and the stash's bytes.
    fn encode_state(&self) -> Vec<u8> {
        let mut out = Writer::default();
        self.encode_head(&mut out);
        encode_entities(&self.entities, &mut out);
        self.encode_tail(&mut out);
        let mod_comp = self
            .mod_components
            .encoded_or_init(crate::components::encode_sections_arc);
        let mod_kv = self
            .mod_kv
            .encoded_or_init(|s| crate::kv::encode_kv_sections_arc(s, false));
        out.bytes(&mod_comp);
        out.bytes(&mod_kv);
        out.0
    }

    /// The encoding up to the stash's bytes for `first_party_hash`: omits the
    /// head version and every field listed on `Snapshot::first_party_hash`.
    fn encode_first_party_state(&self) -> Vec<u8> {
        let mut out = Writer::default();
        self.encode_head_first_party(&mut out);
        encode_entities_first_party(&self.entities, &mut out);
        self.encode_tail_first_party(&mut out);
        out.0
    }

    /// The encoding cut where the network diffs it (`Parts`); `join` makes
    /// the same snapshot again.
    pub fn split(&self) -> Parts {
        self.split_rows(self.entities.iter().map(Snapshot::record_parts))
    }

    /// `split` for a cell whose earlier snapshot was cut into `base`. A row,
    /// or another shared part, that has the same bytes as in `base` is the
    /// base's own `Arc`. A reader can then see without comparing bytes that
    /// it did not change.
    pub fn split_onto(&self, base: &Parts) -> Parts {
        let ids = self.entities.iter().map(|entity| entity.id);
        let rows = self.entities.iter().zip(places(&base.entities, ids));
        let mut parts = self.split_rows(rows.map(|(entity, at)| match at {
            Some(at) => Snapshot::record_onto(entity, &base.entities[at]),
            None => Snapshot::record_parts(entity),
        }));
        for (now, before) in parts.shared_mut().into_iter().zip(base.shared()) {
            share(now, before);
        }
        share_rows(&mut parts.crafts, &base.crafts);
        if crate::components::has_mod_sections(&parts.mod_components) {
            let ids = self.entities.iter().map(|entity| entity.id);
            for (row, at) in (parts.entities.iter_mut()).zip(places(&base.entities, ids)) {
                if let Some(at) = at {
                    share(&mut row.mods, &base.entities[at].mods);
                }
            }
        }
        parts
    }

    /// `split` with the rows of the entities given, each still without its
    /// mod components.
    fn split_rows(&self, rows: impl Iterator<Item = EntityPart>) -> Parts {
        let mut head = Writer::default();
        self.encode_head(&mut head);
        let named = Named::of(self);
        let mut tail = Writer::default();
        self.encode_tail_start(&named, &self.stash.digest(), false, &mut tail);
        let mut shots = Writer::default();
        sim_world::craft::CraftShot::encode_list(&named.shots, &mut shots);
        let mut tail_end = Writer::default();
        encode_absent(&self.absent, &mut tail_end);
        let (mod_components, entities) = if self.mod_components.is_empty() {
            (crate::components::empty_sections_bytes(), rows.collect())
        } else {
            let entity_ids: Vec<SimId> = self.entities.iter().map(|e| e.id).collect();
            let digests = self.mod_components.digests_or_init(|sections| {
                sections
                    .iter()
                    .map(|s| crate::components::section_digest(s.size, &s.rows))
                    .collect::<Vec<_>>()
                    .into()
            });
            let (headers, per_entity_mods) =
                crate::components::split_sections_for_parts_with_digests(
                    &self.mod_components,
                    Some(&digests),
                    &entity_ids,
                );
            let entities = rows
                .zip(per_entity_mods)
                .map(|(row, mods)| EntityPart { mods, ..row })
                .collect();
            (headers, entities)
        };
        Parts {
            head: head.0,
            entities,
            tail: tail.0,
            crafts: craft_rows(&named.crafts),
            shots: shots.0,
            tail_end: tail_end.0,
            tail_cold: self.encode_tail_cold_parts(),
            mod_components,
            mod_kv: self
                .mod_kv
                .encoded_or_init(|s| crate::kv::encode_kv_sections_arc(s, false)),
            authority_components: self
                .authority_components
                .encoded_or_init(crate::components::encode_sections_arc),
            authority_kv: self
                .authority_kv
                .encoded_or_init(|s| crate::kv::encode_kv_sections_arc(s, true)),
            deferred_mod_events: crate::kv::encode_deferred_events_arc(&self.deferred_mod_events),
            contacts: self.contacts.bytes(),
            mod_data: self.mod_data.clone(),
            stash: self.stash.clone(),
        }
    }

    /// One entity's whole record (`hot` then `cold`).
    pub fn record(entity: &EntityState) -> Vec<u8> {
        let mut record = Writer::default();
        encode_entity(entity, &mut record);
        record.0
    }

    /// `record_parts`, where a part that has the same bytes as `before`'s is
    /// `before`'s own.
    fn record_onto(entity: &EntityState, before: &EntityPart) -> EntityPart {
        EntityPart {
            id: entity.id,
            hot: with_scratch(
                |out| encode_entity_hot(entity, out),
                |hot| kept(&before.hot, hot).unwrap_or_else(|| Arc::from(hot)),
            ),
            cold: with_scratch(
                |out| encode_entity_cold(entity, out),
                |cold| kept(&before.cold, cold),
            )
            .unwrap_or_else(|| cold_bytes(entity)),
            mods: crate::components::empty_entity_mods(),
        }
    }

    /// One entity's record split into per-tick hot bytes and memoized cold sheet bytes.
    pub fn record_parts(entity: &EntityState) -> EntityPart {
        EntityPart {
            id: entity.id,
            hot: with_scratch(|out| encode_entity_hot(entity, out), |hot| Arc::from(hot)),
            cold: cold_bytes(entity),
            mods: crate::components::empty_entity_mods(),
        }
    }

    /// The snapshot `parts` cut from: their bytes joined and decoded, so a
    /// snapshot built from parts passes every check a decoded one does. The
    /// stash is the parts' own, shared, not decoded again.
    pub fn join(parts: &Parts) -> Result<Snapshot, DecodeError> {
        Snapshot::join_rows(parts, None)
    }

    /// `join` for a cell whose earlier snapshot was joined from `base`, its
    /// parts and the snapshot. An entity whose row is the base's own `Arc`
    /// (`split_onto`, and a delta that keeps a row) is copied from the base's
    /// snapshot. Its row is not decoded again.
    pub fn join_onto(parts: &Parts, base: (&Parts, &Snapshot)) -> Result<Snapshot, DecodeError> {
        Snapshot::join_rows(parts, Some(Rows { parts, base }))
    }

    fn join_rows(parts: &Parts, rows: Option<Rows>) -> Result<Snapshot, DecodeError> {
        Snapshot::read(
            &parts.state(rows.is_none()),
            rows,
            Some(&parts.stash),
            Some((
                &parts.authority_components,
                &parts.authority_kv,
                &parts.deferred_mod_events,
                &parts.contacts,
                &parts.mod_data,
            )),
            VERSION,
            &mut { Versions::THIS_BUILD },
        )
    }

    fn encode_head(&self, out: &mut Writer) {
        out.bytes(MAGIC);
        out.u32(VERSION);
        self.encode_head_body(false, (&self.authority, &self.ids), out);
    }

    /// The head for a player who may not know what else is in the cell. The dice of the host and
    /// the next free number would tell that a craft was made or that a pilot did something. A
    /// client rolls no dice of the host, and what it makes itself is there only until the host
    /// tells of it.
    fn encode_head_unknown(&self, out: &mut Writer) {
        let end = sim_core::id_space::ENTITY_ID_LIMIT;
        let ids = sim_world::NextId {
            shared_end: Some(end),
            ..sim_world::NextId::alone(end - NUMBERS_OF_CLIENT)
        };
        out.bytes(MAGIC);
        out.u32(VERSION);
        self.encode_head_body(false, (&SimRng::new(0, 0), &ids), out);
    }

    fn encode_head_first_party(&self, out: &mut Writer) {
        out.bytes(MAGIC);
        self.encode_head_body(true, (&self.authority, &self.ids), out);
    }

    fn encode_head_body(
        &self,
        first_party: bool,
        (authority, ids): (&SimRng, &sim_world::NextId),
        out: &mut Writer,
    ) {
        out.u64(self.tick);
        out.u64(self.time_ms);
        self.shared.encode(out);
        authority.encode(out);
        ids.encode(out);
        if !first_party {
            out.u32(self.next_cell);
            out.u16(self.active_sim_modes.len() as u16);
            for &mod_index in &self.active_sim_modes {
                out.u16(mod_index);
            }
            out.u32(self.mode_epoch);
            match self.pending_mode_switch {
                Some(pending) => {
                    out.u8(1);
                    out.u16(pending.mod_index);
                    out.u8(u8::from(pending.active));
                }
                None => out.u8(0),
            }
        }
        out.u8(self.seats_held);
        if first_party {
            encode_place_first_party(self.place.as_ref(), out);
        } else {
            encode_place(self.place.as_ref(), out);
        }
        self.area_sound.encode(out);
        write_fixed(out, self.fade.as_ref(), &Fade::BLANK, Fade::encode);
        out.u8(self.world_fade_in as u8);
        write_fixed(out, self.video_effect.as_ref(), &0, |row, out| {
            out.u16(*row)
        });
    }

    fn encode_tail(&self, out: &mut Writer) {
        self.encode_tail_hot(out);
        for cold in self.encode_tail_cold_parts() {
            out.bytes(&cold);
        }
    }

    fn encode_tail_first_party(&self, out: &mut Writer) {
        let named = Named::of(self);
        self.encode_tail_hot_inner(&named, &self.stash.first_party_digest(), true, out);
        for cold in self.encode_tail_cold_parts() {
            out.bytes(&cold);
        }
    }

    fn encode_tail_hot(&self, out: &mut Writer) {
        self.encode_tail_hot_inner(&Named::of(self), &self.stash.digest(), false, out);
    }

    fn encode_tail_hot_inner(
        &self,
        named: &Named<'_>,
        stash_digest: &[u8; 32],
        first_party: bool,
        out: &mut Writer,
    ) {
        self.encode_tail_start(named, stash_digest, first_party, out);
        if !first_party {
            sim_world::craft::CraftState::encode_list(&named.crafts, out);
            sim_world::craft::CraftShot::encode_list(&named.shots, out);
            encode_absent(&self.absent, out);
        }
    }

    /// The tail up to the crafts. They and their shots are parts of their own (`Parts::crafts`).
    fn encode_tail_start(
        &self,
        named: &Named<'_>,
        stash_digest: &[u8; 32],
        first_party: bool,
        out: &mut Writer,
    ) {
        match &named.transition {
            Some(transition) => {
                out.u8(1);
                out.u8(transition.seat.0);
                out.u32(transition.via.0);
                out.string(&transition.module);
                out.string(&transition.tag);
            }
            None => out.u8(0),
        }
        out.bytes(stash_digest);
        named.talk.encode(out);
        write_fixed(out, self.lost.as_ref(), &0, |ms, out| out.u64(*ms));
        out.u8(u8::from(self.in_combat));
        match self.paused_by {
            Some(seat) => {
                out.u8(1);
                out.u8(seat.0);
            }
            None => out.u8(0),
        }
        match &named.ready {
            Some(check) => {
                out.u8(1);
                check.encode(out);
            }
            None => out.u8(0),
        }
        out.u8(u8::try_from(self.kept.len()).expect("fewer kept than seats"));
        for kept in &self.kept {
            out.u8(kept.seat.0);
            out.u8(kept.npc);
            out.u64(kept.at_ms);
        }
        write_fixed(out, named.leading.as_ref(), &SimId(0), |id, out| {
            out.u32(id.0);
        });
        out.u8(u8::from(self.solo));
        match &named.minigame {
            Some(course) => {
                out.u8(1);
                course.encode(out);
            }
            None => out.u8(0),
        }
        crate::pazaak::encode_tables(&named.pazaak, out);
        crate::visuals::encode(&named.visuals, out);
        out.u32(u32::try_from(named.departing.len()).expect("fewer than 2^32 departing"));
        for going in named.departing.iter() {
            if first_party {
                encode_entity_first_party(&going.entity, out);
            } else {
                encode_entity(&going.entity, out);
            }
            out.u32(going.left_ms);
            out.u32(going.fade_ms);
        }
        self.screens.encode(out);
        crate::remote::encode(&named.remotes, out);
        out.u8(u8::try_from(named.puppets.len()).expect("fewer than 256 puppets"));
        for puppet in named.puppets.iter() {
            out.u32(puppet.0);
        }
        self.saber_rules.encode(out);
        out.u8(u8::from(self.targeted_blocks));
        out.u8(u8::try_from(named.waiting.len()).expect("fewer than 256 companions"));
        for waiting in named.waiting.iter() {
            out.u32(waiting.0);
        }
        out.u16(self.damage_taken.party());
        out.u16(self.damage_taken.enemies());
        self.cheats.encode(out);
        if !first_party {
            crate::world::ground_nav::CombatExchange::encode_list(&named.combat_exchanges, out);
            crate::world::ground_nav::ForceLeapArc::encode_list(&named.force_leaps, out);
            out.u8(u8::try_from(named.ai_styles.len()).expect("fewer than 256 party members"));
            for (who, style) in named.ai_styles.iter() {
                out.u32(who.0);
                out.u8(*style);
            }
            crate::world::ground_nav::NavGoalEntry::encode_list(&named.mod_nav_goals, out);
            crate::world::ground_nav::FacingGoalEntry::encode_list(&named.mod_facing_goals, out);
            encode_mod_pause(self.mod_pause, out);
            out.u32(self.world_conversations);
            crate::walk::LinkCrossing::encode_list(&named.link_crossings, out);
        }
    }

    fn encode_tail_cold_parts(&self) -> [Arc<[u8]>; 7] {
        [
            memo_spawned(&self.spawned),
            memo_goods(&self.goods),
            memo_progress(&self.progress),
            memo_personas(&self.personas),
            memo_explored(&self.explored),
            match &self.roster {
                Some(roster) => memo_roster(roster),
                None => absent_cold_byte(),
            },
            memo_standing(&self.standing),
        ]
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, DecodeError> {
        Snapshot::read(bytes, None, None, None, VERSION, &mut {
            Versions::THIS_BUILD
        })
    }

    /// Decodes a snapshot of any version from `OLDEST` to `VERSION`, for the
    /// converted replay check (`Recording::decode_converting` and
    /// `kjk sim replay --converted`).
    pub fn decode_any(bytes: &[u8]) -> Result<Self, DecodeError> {
        Snapshot::read(bytes, None, None, None, OLDEST, &mut {
            Versions::THIS_BUILD
        })
    }

    /// Decodes a save's snapshot, which may be of any version from
    /// `OLDEST` on, in a save of `versions` (its own then set in them).
    pub(crate) fn decode_stored(
        bytes: &[u8],
        versions: &mut Versions,
    ) -> Result<Self, DecodeError> {
        Snapshot::read(bytes, None, None, None, OLDEST, versions)
    }

    /// Decodes `bytes`, of a version from `oldest` on, the other stored
    /// formats in it of `versions` (its own then set in them): a whole
    /// encoding, or with `stash` given, the encoding up to the authority
    /// component sections and the stash's bytes (`Parts::state`), whose digest
    /// must be the one the tail carries. With `rows` given, the entities come
    /// from there and are not in `bytes`.
    #[allow(clippy::type_complexity)]
    fn read(
        bytes: &[u8],
        rows: Option<Rows>,
        stash: Option<&Stash>,
        authority_override: Option<(&[u8], &[u8], &[u8], &[u8], &sim_world::ModData)>,
        oldest: u32,
        versions: &mut Versions,
    ) -> Result<Self, DecodeError> {
        let mut input = Reader::new("snapshot", bytes).with_versions(*versions);
        let version = input.header_since(MAGIC, Stored::Snapshot, oldest, VERSION)?;
        *versions = input.versions();
        let tick = input.u64()?;
        let time_ms = input.u64()?;
        let shared = SimRng::decode(&mut input)?;
        let authority = SimRng::decode(&mut input)?;
        let ids = sim_world::NextId::decode(&mut input)?;
        let has_cells = input.since(crate::since::snapshot::FEAT_MODDING_PHASE_2B);
        let mut next_cell = if has_cells { input.u32()? } else { 0 };
        let mut active_sim_modes = Vec::new();
        if input.since(crate::since::snapshot::PHASE5_1_STAGE_REPLACE_PAUSE) {
            let at = input.at();
            let count = input.u16()?;
            for _ in 0..count {
                let mod_index = input.u16()?;
                if active_sim_modes
                    .last()
                    .is_some_and(|&last| last >= mod_index)
                {
                    return Err(input.invalid("active sim modes", at));
                }
                active_sim_modes.push(mod_index);
            }
        }
        let (mode_epoch, pending_mode_switch) =
            if input.since(crate::since::snapshot::PHASE5_9C_MODE_SWITCH) {
                let epoch = input.u32()?;
                let at = input.at();
                let pending = match input.u8()? {
                    0 => None,
                    1 => {
                        let mod_index = input.u16()?;
                        let active = decode_bool(&mut input, "pending mode switch active")?;
                        Some(crate::PendingModeSwitch { mod_index, active })
                    }
                    _ => return Err(input.invalid("pending mode switch flag", at)),
                };
                (epoch, pending)
            } else {
                (0, None)
            };
        let at = input.at();
        let seats_held = input.u8()?;
        if seats_held > crate::MAX_SEATS {
            return Err(input.invalid("seats held", at));
        }
        let mut place = decode_place(&mut input)?;
        let area_sound = AreaSound::decode(&mut input)?;
        let fade = read_fixed(&mut input, &Fade::BLANK, Fade::decode, "fade flag")?;
        let world_fade_in = WorldFadeIn::decode(&mut input)?;
        let video_effect = read_fixed(&mut input, &0, |input| input.u16(), "video effect flag")?;
        let entities = match rows {
            Some(rows) => rows.decode(ids.end())?,
            None => decode_entities(&mut input, ids.end())?,
        };
        let current = input.since(crate::since::snapshot::FEAT_COOP_NET_OVERHAUL);
        let transition = decode_transition(&mut input)?;
        let digest_at = input.at();
        let digest: [u8; 32] = input.array()?;
        let talk = Told::decode(&mut input)?;
        let (
            spawned,
            goods,
            progress,
            personas,
            lost,
            in_combat,
            paused_by,
            ready,
            kept,
            leading,
            solo,
            minigame,
            pazaak,
            explored,
            visuals,
            departing,
            screens,
            remotes,
            roster,
            standing,
            puppets,
            saber_rules,
            targeted_blocks,
            waiting,
            damage_taken,
            cheats,
            (combat_exchanges, force_leaps),
            (
                ai_styles,
                mod_nav_goals,
                mod_facing_goals,
                mod_pause,
                world_conversations,
                link_crossings,
                (crafts, shots, absent),
            ),
        ) = if current {
            let lost = read_fixed(&mut input, &0, |input| input.u64(), "lost flag")?;
            let in_combat = decode_bool(&mut input, "in combat flag")?;
            let paused_by = decode_paused_by(&mut input)?;
            let ready = decode_ready(&mut input)?;
            let kept = decode_kept(&mut input)?;
            let leading = read_fixed(
                &mut input,
                &SimId(0),
                |input| Ok(SimId(input.u32()?)),
                "leading flag",
            )?;
            let solo = decode_bool(&mut input, "solo flag")?;
            let minigame = decode_minigame(&mut input)?;
            let pazaak = crate::pazaak::decode_tables(&mut input)?;
            let visuals = crate::visuals::decode(&mut input)?;
            let departing = decode_departing(&mut input, ids.end())?;
            let screens = Screens::decode(&mut input)?;
            let remotes = crate::remote::decode(&mut input)?;
            let puppets = decode_sim_id_list_u8(&mut input)?;
            let saber_rules = crate::combat::saber::SaberRules::decode(&mut input)?;
            let targeted_blocks = decode_targeted(&mut input)?;
            let waiting = decode_sim_id_list_u8(&mut input)?;
            let damage_taken = crate::combat::damage::Taken::new(input.u16()?, input.u16()?);
            // Older snapshots carried none: the rule is Off until the host's
            // game sends it, and no cheat was used.
            let cheats = if input.since(crate::since::snapshot::CONSOLE) {
                crate::cheats::Cheats::decode(&mut input)?
            } else {
                Default::default()
            };
            // Older snapshots stored no mod choreography. After loading one,
            // no exchange plays and no `ForceLeap` is in the air.
            let choreography = if input.since(crate::since::snapshot::PHASE5_4_ODYSSEY_ANIM_NAV) {
                (
                    crate::world::ground_nav::CombatExchange::decode_list(&mut input)?,
                    crate::world::ground_nav::ForceLeapArc::decode_list(&mut input)?,
                )
            } else {
                (Vec::new(), Vec::new())
            };
            // Snapshots written between `PHASE5_7A_RUNTIME_COOP_AI` and
            // `PHASE5_9D_COOP_CLASSIC` stored the retired co-op unpause rule
            // byte (0 or 1) and an 8-byte ready mask; validate the rule byte
            // and drop both values.
            let calls = if input.since(crate::since::snapshot::PHASE5_7A_RUNTIME_COOP_AI) {
                if !input.since(crate::since::snapshot::PHASE5_9D_COOP_CLASSIC) {
                    skip_retired_unpause(&mut input)?;
                }
                let ai_styles = decode_ai_styles(&mut input)?;
                let has_owner_mod = input.since(crate::since::snapshot::PHASE5_9C_MODE_SWITCH);
                let mod_nav_goals =
                    crate::world::ground_nav::NavGoalEntry::decode_list(&mut input, has_owner_mod)?;
                let mod_facing_goals = if input.since(crate::since::snapshot::PHASE5_9C_MODE_SWITCH)
                {
                    crate::world::ground_nav::FacingGoalEntry::decode_list(&mut input)?
                } else {
                    Vec::new()
                };
                let (mod_pause, world_conversations) =
                    if input.since(crate::since::snapshot::PHASE5_9D_COOP_CLASSIC) {
                        (decode_mod_pause(&mut input)?, input.u32()?)
                    } else {
                        (None, 0)
                    };
                let link_crossings =
                    if input.since(crate::since::snapshot::PORT_KJK_STUDIO_NAV_LINKS) {
                        crate::walk::LinkCrossing::decode_list(&mut input)?
                    } else {
                        Vec::new()
                    };
                // Older snapshots have no crafts, no shots of them and no absent players.
                let crafts = if input.since(crate::since::snapshot::M5_SPACE_VEHICLES_SHIPS) {
                    (
                        sim_world::craft::CraftState::decode_list(&mut input)?,
                        sim_world::craft::CraftShot::decode_list(&mut input)?,
                        decode_absent(&mut input)?,
                    )
                } else {
                    Default::default()
                };
                (
                    ai_styles,
                    mod_nav_goals,
                    mod_facing_goals,
                    mod_pause,
                    world_conversations,
                    link_crossings,
                    crafts,
                )
            } else {
                Default::default()
            };
            let spawned = Arc::new(decode_spawned(&mut input)?);
            let goods = Arc::new(Goods::decode(&mut input)?);
            let progress = Arc::new(Progress::decode(&mut input)?);
            let personas = Arc::new(crate::persona::decode(&mut input)?);
            let explored = Arc::new(crate::fog::decode(&mut input)?);
            let roster = crate::reconcile::decode(&mut input)?.map(Arc::new);
            let standing = Arc::new(decode_standing(&mut input, true)?);
            (
                spawned,
                goods,
                progress,
                personas,
                lost,
                in_combat,
                paused_by,
                ready,
                kept,
                leading,
                solo,
                minigame,
                pazaak,
                explored,
                visuals,
                departing,
                screens,
                remotes,
                roster,
                standing,
                puppets,
                saber_rules,
                targeted_blocks,
                waiting,
                damage_taken,
                cheats,
                choreography,
                calls,
            )
        } else {
            let spawned = Arc::new(decode_spawned(&mut input)?);
            let goods = Arc::new(Goods::decode(&mut input)?);
            let progress = Arc::new(Progress::decode(&mut input)?);
            let personas = Arc::new(crate::persona::decode(&mut input)?);
            let lost = read_fixed(&mut input, &0, |input| input.u64(), "lost flag")?;
            let in_combat = decode_bool(&mut input, "in combat flag")?;
            let paused_by = decode_paused_by(&mut input)?;
            let ready = decode_ready(&mut input)?;
            let kept = decode_kept(&mut input)?;
            let leading = read_fixed(
                &mut input,
                &SimId(0),
                |input| Ok(SimId(input.u32()?)),
                "leading flag",
            )?;
            let solo = if input.since(crate::since::snapshot::CLAUDE_BR_TSL_STORY) {
                decode_bool(&mut input, "solo flag")?
            } else {
                false
            };
            let minigame = decode_minigame(&mut input)?;
            let pazaak = crate::pazaak::decode_tables(&mut input)?;
            let explored = Arc::new(crate::fog::decode(&mut input)?);
            let visuals = crate::visuals::decode(&mut input)?;
            let departing = decode_departing(&mut input, ids.end())?;
            let screens = Screens::decode(&mut input)?;
            let remotes = if input.since(crate::since::snapshot::REMOTE_DROID) {
                crate::remote::decode(&mut input)?
            } else {
                Vec::new()
            };
            let roster = if input.since(crate::since::snapshot::CLAUDE_SAVE_RECONCILE) {
                crate::reconcile::decode(&mut input)?.map(Arc::new)
            } else {
                None
            };
            let standing = {
                let present = input.since(crate::since::snapshot::TUSKEN_STANDING);
                Arc::new(decode_standing(&mut input, present)?)
            };
            let puppets = if input.since(crate::since::snapshot::BR9_PARTY) {
                decode_sim_id_list_u8(&mut input)?
            } else {
                Vec::new()
            };
            let saber_rules = if input.since(crate::since::snapshot::SABER_MODES) {
                crate::combat::saber::SaberRules::decode(&mut input)?
            } else {
                crate::combat::saber::SaberRules::Ja
            };
            let targeted_blocks = decode_targeted(&mut input)?;
            let waiting = if input.since(crate::since::snapshot::FIX_BUG_REPORTS_2026_11_17) {
                decode_sim_id_list_u8(&mut input)?
            } else {
                Vec::new()
            };
            let damage_taken = if input.since(crate::since::snapshot::FEAT_DAMAGE_MULTIPLIERS) {
                crate::combat::damage::Taken::new(input.u16()?, input.u16()?)
            } else {
                Default::default()
            };
            let cheats = Default::default();
            (
                spawned,
                goods,
                progress,
                personas,
                lost,
                in_combat,
                paused_by,
                ready,
                kept,
                leading,
                solo,
                minigame,
                pazaak,
                explored,
                visuals,
                departing,
                screens,
                remotes,
                roster,
                standing,
                puppets,
                saber_rules,
                targeted_blocks,
                waiting,
                damage_taken,
                cheats,
                (Vec::new(), Vec::new()),
                Default::default(),
            )
        };
        let has_phase4_state = input.since(crate::since::snapshot::PHASE4_MOD_STATE_AND_MANIFEST);
        let mod_components = if has_cells {
            crate::components::decode_sections(&mut input)?
        } else {
            Vec::new()
        };
        let mod_kv = if has_phase4_state {
            crate::kv::decode_kv_sections(&mut input, false)?
        } else {
            Vec::new()
        };
        let has_seam6_events = input.since(crate::since::snapshot::M4_WORLD_STREAMING);
        let authority_only = match authority_override {
            Some((comp_bytes, kv_bytes, ev_bytes, contact_bytes, data)) => {
                let mut contacts = Reader::new("contacts of crafts", contact_bytes);
                let lists = sim_world::contacts::Contacts::decode(&mut contacts)?;
                contacts.finish()?;
                (
                    crate::components::decode_sections_blob(comp_bytes)?,
                    crate::kv::decode_kv_sections_blob(kv_bytes, true)?,
                    crate::kv::decode_deferred_events_blob_versioned(ev_bytes, has_seam6_events)?,
                    lists,
                    data.clone(),
                )
            }
            None => {
                let auth_comp = if has_cells {
                    crate::components::decode_sections(&mut input)?
                } else {
                    Vec::new()
                };
                let (auth_kv, deferred) = if has_phase4_state {
                    (
                        crate::kv::decode_kv_sections(&mut input, true)?,
                        crate::kv::decode_deferred_events(&mut input, has_seam6_events)?,
                    )
                } else {
                    (Vec::new(), Vec::new())
                };
                let is_new = input.since(crate::since::snapshot::M5_SPACE_VEHICLES_SHIPS);
                let (contacts, data) = if is_new {
                    (
                        sim_world::contacts::Contacts::decode(&mut input)?,
                        sim_world::ModData::decode(&mut input)?,
                    )
                } else {
                    Default::default()
                };
                (auth_comp, auth_kv, deferred, contacts, data)
            }
        };
        let (authority_components, authority_kv, deferred_mod_events, contacts, mod_data) =
            authority_only;
        let mut stash = match stash {
            Some(stash) => stash.clone(),
            None => Stash::read(&mut input)?,
        };
        // The digest is of the stash's bytes as written: an older version's
        // are not this build's re-encoding of them.
        if stash.digest() != digest && version == VERSION {
            return Err(input.invalid("stash digest", digest_at));
        }
        if stash.ids_end() > ids.end() {
            return Err(input.invalid("stashed entity id", digest_at));
        }
        if !has_cells {
            let mut modules = stash.to_vec();
            for (index, stashed) in modules.iter_mut().enumerate() {
                stashed.place.cell = CellId(index as u32);
            }
            next_cell = modules.len() as u32;
            if let Some(active) = place.as_mut() {
                active.cell = CellId(next_cell);
                next_cell += 1;
            }
            if !modules.is_empty() {
                stash = Stash::new(modules);
            }
        }
        input.finish()?;
        Ok(Snapshot {
            tick,
            time_ms,
            place,
            entities,
            transition,
            stash,
            area_sound,
            fade,
            world_fade_in,
            video_effect,
            talk,
            goods,
            spawned,
            visitors: Arc::default(),
            roster,
            progress,
            personas,
            lost,
            in_combat,
            paused_by,
            ready,
            kept,
            absent,
            leading,
            solo,
            minigame,
            pazaak,
            explored,
            visuals,
            departing,
            screens,
            remotes,
            standing,
            puppets,
            saber_rules,
            targeted_blocks,
            waiting,
            damage_taken,
            cheats,
            combat_exchanges,
            force_leaps,
            mod_pause,
            world_conversations,
            ai_styles,
            mod_nav_goals,
            mod_facing_goals,
            link_crossings,
            crafts,
            shots,
            shared,
            authority,
            ids,
            next_cell,
            active_sim_modes,
            mode_epoch,
            pending_mode_switch,
            mod_components: sim_world::SharedSections::from_vec(mod_components),
            authority_components: sim_world::SharedSections::from_vec(authority_components),
            mod_kv: sim_world::SharedSections::from_vec(mod_kv),
            authority_kv: sim_world::SharedSections::from_vec(authority_kv),
            deferred_mod_events,
            contacts,
            mod_data,
            seats_held,
        })
    }

    /// How factions stand in `module` as scripts left them: what decides
    /// whether a creature is shown and offered as hostile.
    pub fn standings<'a>(
        &'a self,
        module: &'a crate::module::ModuleData,
    ) -> crate::module::Standing<'a> {
        module.repute.with(&self.standing)
    }

    /// The same for `level`, which can also be open space or the room of a ship.
    pub fn standings_in<'a>(
        &'a self,
        level: &'a crate::Level,
    ) -> Option<crate::module::Standing<'a>> {
        level.standing(&self.standing)
    }

    /// `seat`'s remote droid, if it flies one.
    pub fn remote(&self, seat: Seat) -> Option<&crate::remote::Remote> {
        self.remotes.iter().find(|remote| remote.seat == seat)
    }
}

/// The story's progress as everyone sees it (the scripts' journal and the
/// party's XP, `script::journal`, `script::xp`): what the journal page, the
/// character sheet and the HUD read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Progress {
    /// The entry each quest has reached, the latest updated last.
    pub journal: Vec<(String, i32)>,
    /// The party's XP, or that of the first player when each player has
    /// their own.
    pub xp: i32,
    /// The players with XP of their own, by seat. It is empty when the party
    /// shares its XP (`script::mods::Shares`).
    pub learners: Vec<(crate::script::mods::Purse, i32)>,
    /// The levels taken in play, by character id: its classes and levels
    /// in each (`State::careers`), what the level-up screen offers from.
    pub careers: std::collections::BTreeMap<u32, crate::levels::Career>,
    /// The skill points each character left unspent at its levels, by id
    /// (`State::unspent`): its next level-up offers them with its own.
    pub unspent: std::collections::BTreeMap<u32, u8>,
    /// The XP the party's kills gave in the last `Kill::SHOWN_MS`, oldest
    /// first: KOTOR floats each over its dead.
    pub kills: Vec<Kill>,
    /// What the scripts told the party in the last `Status::KEPT_MS`,
    /// oldest first: KOTOR's status summary gathers them.
    pub statuses: Vec<Status>,
    /// The feedback floating over objects (`DisplayFeedBackText`) in the
    /// last `Feedback::SHOWN_MS`, oldest first.
    pub feedback: Vec<Feedback>,
    /// Live companion party numbers (`NPC_*`) by creature id
    /// (`State::party.available`), so the character and level-up screens know
    /// which companion column applies without tag matching.
    pub companions: std::collections::BTreeMap<u32, u8>,
    /// Whether the first seat is switched to an unjoined object-added NPC
    /// (`State::is_object_switch`, e.g. TSL's B-4D4 or Remote, excluding
    /// template switches such as T3-M4 in TSL's prologue).
    pub unjoined_switch: bool,
}

pub use sim_world::mod_state::Feedback;

/// The in-game screens as scripts leave them (I35, `docs/UI.md`): TSL's
/// map jammed (`DisableMap`: the party table's `PT_DISABLEMAP`; the map page
/// shows static, the HUD no minimap), the map page's return button
/// (`Transit`), and whether TSL's Bao-Dur has been met (his influence set:
/// the items he cannot equip say so, `cannot_equip`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Screens {
    pub map_disabled: bool,
    pub transit: Transit,
    pub bao_dur_met: bool,
}

/// What TSL's executable adds to the description of an item Bao-Dur cannot
/// equip once he has been met (`CSWSItem::AddCNPCRequirements`): the base
/// items it names (`baseitems.2da`: the Jedi robes 35 to 37, 98 the armoured
/// flight suit, 99 the restrictive robe, 102 the Zeison Sha armour, and 97,
/// a sonic grenade, which its range takes too: QUIRKS.md Q-0266), and the
/// lines, "Cannot Equip" and "Bao-Dur" (talk-table strrefs).
pub mod cannot_equip {
    pub const BASE_ITEMS: [u16; 7] = [35, 36, 37, 97, 98, 99, 102];
    pub const CANNOT_EQUIP: u32 = 130590;
    pub const BAO_DUR: u32 = 102045;

    /// The lines before the rest of `base_item`'s description: "Cannot
    /// Equip:", the companion's name, then a blank line, as the
    /// executable writes them (`line` reads a strref); none for an item of
    /// another base item, or before Bao-Dur is met.
    pub fn lines(base_item: u16, met: bool, line: impl Fn(u32) -> Vec<u8>) -> Vec<u8> {
        if !met || !BASE_ITEMS.contains(&base_item) {
            return Vec::new();
        }
        let mut text = line(CANNOT_EQUIP);
        text.extend_from_slice(b":\n");
        text.extend(line(BAO_DUR));
        text.extend_from_slice(b"\n\n");
        text
    }
}

/// The map page's return button as the scripts leave it: whether it may
/// show (`SetReturnStrref`'s `bShow`), its label and its confirm box's
/// question (strrefs; 0 none), whether the area keeps the party from
/// leaving (`SetDisableTransit`, the ARE's `DisableTransit`), and why the
/// step found a return refused (`Snapshot::transit_refusal`; 0 none).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Transit {
    pub show: bool,
    pub label: u32,
    pub query: u32,
    pub disabled: bool,
    pub refused: u32,
}

/// K1's map page's refusals of the return to the Ebon Hawk (talk-table
/// strrefs): the area keeps the party here, the party is apart, foes are
/// near.
pub mod transit {
    pub const BARRED: u32 = 38451;
    pub const APART: u32 = 38452;
    pub const FOES: u32 = 38462;
}

impl Screens {
    fn encode(&self, out: &mut Writer) {
        let Transit {
            show,
            label,
            query,
            disabled,
            refused,
        } = self.transit;
        out.u8(u8::from(self.map_disabled)
            | u8::from(show) << 1
            | u8::from(disabled) << 2
            | u8::from(self.bao_dur_met) << 3);
        out.u32(label);
        out.u32(query);
        out.u32(refused);
    }

    fn decode(input: &mut Reader) -> Result<Screens, DecodeError> {
        let at = input.at();
        let flags = input.u8()?;
        if flags > 15 {
            return Err(input.invalid("screens flags", at));
        }
        Ok(Screens {
            map_disabled: flags & 1 != 0,
            bao_dur_met: flags & 8 != 0,
            transit: Transit {
                show: flags & 2 != 0,
                disabled: flags & 4 != 0,
                label: input.u32()?,
                query: input.u32()?,
                // Older snapshots carried none: the next step finds it again.
                refused: match input.since(crate::since::snapshot::BR9_PARTY) {
                    true => input.u32()?,
                    false => 0,
                },
            },
        })
    }
}

/// A death's XP for the party: who died (its id), what it gave, and when
/// (sim ms).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Kill {
    pub dead: u32,
    pub xp: i32,
    pub at_ms: u64,
}

impl Kill {
    /// How long KOTOR shows a kill's XP over its dead.
    pub const SHOWN_MS: u64 = rules::engine::shown::KILL_XP_MS;
}

/// What KOTOR's status summary tells the party of (its engine raises one
/// where a script gives or takes from a player's character, not where the
/// party loots, trades or kills): a journal entry added, XP or credits
/// received (lost, if negative), light or dark side points, an item (its
/// template) received, items lost; TSL's influence a companion (`NPC_*`)
/// gained or lost; TSL's most Force points raised or lowered (bonus Force
/// points: the summary adds `by` to the one or the other, as its executable
/// does, and shows the line while that is not 0).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StatusKind {
    Journal,
    Xp(i32),
    Credits(i32),
    Alignment { light: bool },
    Received(String),
    Lost,
    Influence { npc: u8, gained: bool },
    MaxForcePoints { gained: bool, by: i32 },
}

/// A status, and when it was raised (sim ms).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub kind: StatusKind,
    pub at_ms: u64,
}

impl Status {
    /// How long a status stays in the snapshot: long enough for every
    /// player's view to have seen it.
    pub const KEPT_MS: u64 = 3000;

    fn encode(&self, out: &mut Writer) {
        match &self.kind {
            StatusKind::Journal => out.u8(0),
            StatusKind::Xp(xp) => {
                out.u8(1);
                out.u32(*xp as u32);
            }
            StatusKind::Credits(credits) => {
                out.u8(2);
                out.u32(*credits as u32);
            }
            StatusKind::Alignment { light } => {
                out.u8(3);
                out.u8(u8::from(*light));
            }
            StatusKind::Received(template) => {
                out.u8(4);
                out.string(template);
            }
            StatusKind::Lost => out.u8(5),
            StatusKind::Influence { npc, gained } => {
                out.u8(6);
                out.bytes(&[*npc, u8::from(*gained)]);
            }
            StatusKind::MaxForcePoints { gained, by } => {
                out.u8(7);
                out.u8(u8::from(*gained));
                out.u32(*by as u32);
            }
        }
        out.u64(self.at_ms);
    }

    fn decode(input: &mut Reader) -> Result<Status, DecodeError> {
        let at = input.at();
        let kind = match input.u8()? {
            0 => StatusKind::Journal,
            1 => StatusKind::Xp(input.u32()? as i32),
            2 => StatusKind::Credits(input.u32()? as i32),
            3 => StatusKind::Alignment {
                light: input.u8()? != 0,
            },
            4 => StatusKind::Received(input.string()?),
            5 => StatusKind::Lost,
            6 => {
                let [npc, gained] = input.array()?;
                StatusKind::Influence {
                    npc,
                    gained: gained != 0,
                }
            }
            7 => StatusKind::MaxForcePoints {
                gained: input.u8()? != 0,
                by: input.u32()? as i32,
            },
            _ => return Err(input.invalid("status", at)),
        };
        Ok(Status {
            kind,
            at_ms: input.u64()?,
        })
    }
}

impl Progress {
    fn encode(&self, out: &mut Writer) {
        crate::script::journal::encode_journal(out, &self.journal);
        out.u32(self.xp as u32);
        out.u32(self.careers.len() as u32);
        for (id, career) in &self.careers {
            out.u32(*id);
            out.u8(u8::try_from(career.len()).expect("fewer classes than 256"));
            for (class, levels) in career {
                out.u8(*class);
                out.u8(*levels);
            }
        }
        out.u32(self.unspent.len() as u32);
        for (id, points) in &self.unspent {
            out.u32(*id);
            out.u8(*points);
        }
        out.u32(self.kills.len() as u32);
        for kill in &self.kills {
            out.u32(kill.dead);
            out.u32(kill.xp as u32);
            out.u64(kill.at_ms);
        }
        out.u32(self.statuses.len() as u32);
        for status in &self.statuses {
            status.encode(out);
        }
        out.u32(self.feedback.len() as u32);
        for feedback in &self.feedback {
            out.u32(feedback.over);
            out.u32(feedback.strref);
            out.u64(feedback.at_ms);
        }
        out.u32(self.companions.len() as u32);
        for (id, npc) in &self.companions {
            out.u32(*id);
            out.u8(*npc);
        }
        let has_learners = !self.learners.is_empty();
        out.u8(u8::from(self.unjoined_switch) | u8::from(has_learners) << 1);
        if has_learners {
            out.u8(self.learners.len() as u8);
            for (who, xp) in &self.learners {
                who.encode(out);
                out.u32(*xp as u32);
            }
        }
    }

    /// The XP that counts for the level of `who`, a character of the party
    /// (`script::State::learner`).
    pub fn xp_of(&self, who: SimId) -> i32 {
        let its = self.learners.iter().find(|(player, _)| player.has(who.0));
        its.map_or(self.xp, |(_, xp)| *xp)
    }

    fn decode(input: &mut Reader) -> Result<Progress, DecodeError> {
        let journal = crate::script::journal::decode_journal(input)?;
        let xp = input.u32()? as i32;
        let mut careers = std::collections::BTreeMap::new();
        for _ in 0..input.u32()? {
            let at = input.at();
            let id = input.u32()?;
            let career = (0..input.u8()?)
                .map(|_| Ok((input.u8()?, input.u8()?)))
                .collect::<Result<_, DecodeError>>()?;
            // By id, one each: one state, one encoding.
            if careers
                .last_key_value()
                .is_some_and(|(last, _)| *last >= id)
            {
                return Err(input.invalid("career id", at));
            }
            careers.insert(id, career);
        }
        let mut unspent = std::collections::BTreeMap::new();
        if input.since(crate::since::snapshot::CLAUDE_BR8_ISSUE_209) {
            for _ in 0..input.u32()? {
                let at = input.at();
                let id = input.u32()?;
                if unspent
                    .last_key_value()
                    .is_some_and(|(last, _)| *last >= id)
                {
                    return Err(input.invalid("unspent id", at));
                }
                unspent.insert(id, input.u8()?);
            }
        }
        let kills = (0..input.u32()?)
            .map(|_| {
                Ok(Kill {
                    dead: input.u32()?,
                    xp: input.u32()? as i32,
                    at_ms: input.u64()?,
                })
            })
            .collect::<Result<_, DecodeError>>()?;
        let statuses = (0..input.u32()?)
            .map(|_| Status::decode(input))
            .collect::<Result<_, DecodeError>>()?;
        let feedback = (0..input.u32()?)
            .map(|_| {
                Ok(Feedback {
                    over: input.u32()?,
                    strref: input.u32()?,
                    at_ms: input.u64()?,
                })
            })
            .collect::<Result<_, DecodeError>>()?;
        let mut companions = std::collections::BTreeMap::new();
        if input.since(crate::since::snapshot::FEAT_MISSING_FEATS) {
            for _ in 0..input.u32()? {
                let at = input.at();
                let id = input.u32()?;
                if companions
                    .last_key_value()
                    .is_some_and(|(last, _)| *last >= id)
                {
                    return Err(input.invalid("companion id", at));
                }
                companions.insert(id, input.u8()?);
            }
        }
        let flags = match input.since(crate::since::snapshot::DISCORD_COMBAT_FORCE_RULES_2026_12_05)
        {
            true => input.u8()?,
            false => 0,
        };
        let unjoined_switch = flags & 1 != 0;
        let mut learners = Vec::new();
        if flags & 2 != 0 {
            for _ in 0..input.u8()? {
                learners.push((
                    crate::script::mods::Purse::decode(input)?,
                    input.u32()? as i32,
                ));
            }
        }
        Ok(Progress {
            journal,
            xp,
            learners,
            careers,
            unspent,
            kills,
            statuses,
            feedback,
            companions,
            unjoined_switch,
        })
    }
}

/// One entity's split network record: per-tick hot state, `Arc`-memoized cold
/// sheet, and optional per-entity packed `all_peers` mod component rows (PR 4.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntityPart {
    pub id: SimId,
    pub hot: Arc<[u8]>,
    pub cold: Arc<[u8]>,
    pub mods: Arc<[u8]>,
}

impl EntityPart {
    /// Whether this row and `other` are the same memory. Rows with the same
    /// bytes in different memory are not.
    pub fn is(&self, other: &EntityPart) -> bool {
        self.id == other.id
            && Arc::ptr_eq(&self.hot, &other.hot)
            && Arc::ptr_eq(&self.cold, &other.cold)
            && Arc::ptr_eq(&self.mods, &other.mods)
    }
}

/// Where the row of each of `ids` is in `rows`. Both are in the order of
/// their ids.
pub fn places<'r>(
    rows: &'r [EntityPart],
    ids: impl Iterator<Item = SimId> + 'r,
) -> impl Iterator<Item = Option<usize>> + 'r {
    let mut at = 0;
    ids.map(move |id| {
        while rows.get(at).is_some_and(|row| row.id < id) {
            at += 1;
        }
        rows.get(at).filter(|row| row.id == id).map(|_| at)
    })
}

/// `before` when its bytes are `now`.
fn kept(before: &Arc<[u8]>, now: &[u8]) -> Option<Arc<[u8]>> {
    (**before == *now).then(|| before.clone())
}

/// Makes `now` the same memory as `before` when the bytes are the same.
fn share(now: &mut Arc<[u8]>, before: &Arc<[u8]>) {
    if !Arc::ptr_eq(now, before)
        && let Some(before) = kept(before, now)
    {
        *now = before;
    }
}

/// `share` for the parts of the rows that `before` has too.
fn share_rows(now: &mut [EntityPart], before: &[EntityPart]) {
    let mut at = 0;
    for row in now {
        while before.get(at).is_some_and(|old| old.id < row.id) {
            at += 1;
        }
        if let Some(old) = before.get(at).filter(|old| old.id == row.id) {
            share(&mut row.hot, &old.hot);
            share(&mut row.cold, &old.cold);
        }
    }
}

/// The rows of crafts (`Parts::crafts`).
fn craft_rows(crafts: &[(SimId, sim_world::craft::CraftState)]) -> Vec<EntityPart> {
    (crafts.iter().take(sim_world::craft::MAX_CRAFTS))
        .map(|(id, craft)| craft_row(*id, craft))
        .collect()
}

fn craft_row(id: SimId, craft: &sim_world::craft::CraftState) -> EntityPart {
    EntityPart {
        id,
        hot: with_scratch(|out| craft.encode_moving(id, out), |bytes| Arc::from(bytes)),
        cold: with_scratch(|out| craft.encode_rest(out), |bytes| Arc::from(bytes)),
        mods: crate::components::empty_entity_mods(),
    }
}

/// What `read` makes of the bytes that `write` wrote. The memory they are
/// written to is used again by the next call.
fn with_scratch<T>(write: impl FnOnce(&mut Writer), read: impl FnOnce(&[u8]) -> T) -> T {
    thread_local! {
        static SCRATCH: RefCell<Writer> = RefCell::default();
    }
    SCRATCH.with_borrow_mut(|scratch| {
        scratch.0.clear();
        write(scratch);
        read(&scratch.0)
    })
}

/// An entity's sheet as its row has it.
fn cold_bytes(entity: &EntityState) -> Arc<[u8]> {
    match &entity.sheet {
        None => absent_cold_byte(),
        Some(sheet) => intern_sheet_bytes(sheet),
    }
}

/// The entities of `parts` on top of a base (`Snapshot::join_onto`).
struct Rows<'a> {
    parts: &'a Parts,
    base: (&'a Parts, &'a Snapshot),
}

impl Rows<'_> {
    fn decode(&self, ids_end: u32) -> Result<Vec<EntityState>, DecodeError> {
        let (base, snapshot) = self.base;
        let rows = &self.parts.entities;
        let mut entities: Vec<EntityState> = Vec::with_capacity(rows.len());
        let mut record = Vec::new();
        let places = places(&base.entities, rows.iter().map(|row| row.id));
        for (row, at) in rows.iter().zip(places) {
            let same = at
                .filter(|&at| base.entities[at].is(row))
                .and_then(|at| snapshot.entities.get(at))
                .filter(|entity| entity.id == row.id);
            if let Some(entity) = same
                && in_order(entities.last(), entity.id, ids_end)
            {
                entities.push(*entity);
                continue;
            }
            record.clear();
            record.extend_from_slice(&row.hot);
            record.extend_from_slice(&row.cold);
            let mut input = Reader::new("entity", &record);
            entities.push(decode_entity(&mut input, entities.last(), ids_end)?);
            input.finish()?;
        }
        Ok(entities)
    }
}

/// Whether `id` may follow the entity `last`: ids rise, and stay below
/// `ids_end`.
fn in_order(last: Option<&EntityState>, id: SimId, ids_end: u32) -> bool {
    last.is_none_or(|last| last.id < id) && id.0 < ids_end
}

/// A snapshot's encoding split for delta compression (`head`, entity hot/cold parts,
/// `tail`, `crafts`, `shots`, `tail_end`,
/// `tail_cold` [spawned, goods, progress, personas, explored, roster, standing],
/// `mod_components`, `authority_components`, and `stash`). Concatenated in canonical
/// order, `state()` matches `Snapshot::encode_state()` byte for byte so `Parts::hash()`
/// equals `Snapshot::hash()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parts {
    pub head: Vec<u8>,
    pub entities: Vec<EntityPart>,
    /// The tail up to the crafts.
    pub tail: Vec<u8>,
    /// The crafts, and who rides in one. `hot` has the entity's number and the body of the
    /// craft, and `cold` has its other components.
    pub crafts: Vec<EntityPart>,
    /// The shots of the crafts in the order in which they were fired, behind their count. Each
    /// has `CraftShot::BYTES`, and it never changes.
    pub shots: Vec<u8>,
    /// The tail after the shots.
    pub tail_end: Vec<u8>,
    pub tail_cold: [Arc<[u8]>; 7],
    /// The active cell's `all_peers` mod component sections (Phase 2B.3).
    pub mod_components: Arc<[u8]>,
    /// World-scoped `all_peers` mod KV sections (PR 4.3).
    pub mod_kv: Arc<[u8]>,
    /// The active cell's `authority_only` mod component sections (Phase 2B.3).
    /// Saved and replayed on the host; never sent to clients and omitted from `Parts::hash`.
    pub authority_components: Arc<[u8]>,
    /// World-scoped `authority_only` mod KV sections + RNG counters (PR 4.3).
    /// Never sent to clients and omitted from `Parts::hash`.
    pub authority_kv: Arc<[u8]>,
    /// Authority-only deferred mod events (PR 4.3 / 4.5). Never sent to clients.
    pub deferred_mod_events: Arc<[u8]>,
    /// The sensor contacts of the crafts. Never sent to clients.
    pub contacts: Arc<[u8]>,
    /// The mods' tables and systems. Never sent to clients.
    pub mod_data: sim_world::ModData,
    pub stash: Stash,
}

impl Default for Parts {
    fn default() -> Self {
        Parts {
            head: Vec::new(),
            entities: Vec::new(),
            tail: Vec::new(),
            crafts: Vec::new(),
            shots: vec![0; 2],
            tail_end: Vec::new(),
            tail_cold: std::array::from_fn(|_| empty_bytes()),
            mod_components: crate::components::empty_sections_bytes(),
            mod_kv: crate::kv::empty_kv_bytes(),
            authority_components: crate::components::empty_sections_bytes(),
            authority_kv: crate::kv::empty_kv_bytes(),
            deferred_mod_events: crate::kv::empty_deferred_events_bytes(),
            contacts: sim_world::contacts::Contacts::default().bytes(),
            mod_data: sim_world::ModData::default(),
            stash: Stash::default(),
        }
    }
}

/// BLAKE3 with its bytes collected first. It hashes many blocks at once, but
/// only within one `update`, and an entity's record is about one block long.
/// The hash is the same however the bytes are cut.
struct Gathered<'a> {
    hasher: blake3::Hasher,
    waiting: &'a mut Writer,
}

impl Gathered<'_> {
    const MOST: usize = 64 * 1024;

    fn with(run: impl FnOnce(&mut Gathered<'_>)) -> SnapshotHash {
        thread_local! {
            static WAITING: RefCell<Writer> =
                RefCell::new(Writer(Vec::with_capacity(Gathered::MOST)));
        }
        WAITING.with(|cell| {
            let mut fallback;
            let mut guard = cell.try_borrow_mut().ok();
            let waiting = match guard.as_deref_mut() {
                Some(waiting) => waiting,
                None => {
                    fallback = Writer(Vec::with_capacity(Gathered::MOST));
                    &mut fallback
                }
            };
            waiting.0.clear();
            let mut gathered = Gathered {
                hasher: blake3::Hasher::new(),
                waiting,
            };
            run(&mut gathered);
            let hash = gathered.finish();
            waiting.0.clear();
            if waiting.0.capacity() > Gathered::MOST * 2 {
                waiting.0 = Vec::with_capacity(Gathered::MOST);
            }
            hash
        })
    }

    fn write_with(&mut self, write: impl FnOnce(&mut Writer)) {
        write(self.waiting);
        if self.waiting.0.len() >= Gathered::MOST {
            self.hasher();
        }
    }

    fn update(&mut self, mut bytes: &[u8]) {
        if self.waiting.0.is_empty() && bytes.len() >= Gathered::MOST {
            self.hasher.update(bytes);
            return;
        }
        while !bytes.is_empty() {
            let room = Gathered::MOST.saturating_sub(self.waiting.0.len());
            if room == 0 {
                self.hasher();
                continue;
            }
            let (now, later) = bytes.split_at(room.min(bytes.len()));
            self.waiting.0.extend_from_slice(now);
            bytes = later;
            if self.waiting.0.len() >= Gathered::MOST {
                self.hasher();
            }
        }
    }

    /// The hasher itself, with everything so far in it.
    fn hasher(&mut self) -> &mut blake3::Hasher {
        if !self.waiting.0.is_empty() {
            self.hasher.update(&self.waiting.0);
            self.waiting.0.clear();
        }
        &mut self.hasher
    }

    fn finish(mut self) -> SnapshotHash {
        SnapshotHash(*self.hasher().finalize().as_bytes())
    }
}

impl Parts {
    /// The parts that are shared as they are while they do not change.
    pub fn shared(&self) -> [&Arc<[u8]>; 9] {
        let [a, b, c, d, e, f, g] = &self.tail_cold;
        [a, b, c, d, e, f, g, &self.mod_components, &self.mod_kv]
    }

    fn shared_mut(&mut self) -> [&mut Arc<[u8]>; 9] {
        let [a, b, c, d, e, f, g] = &mut self.tail_cold;
        let mods = (&mut self.mod_components, &mut self.mod_kv);
        [a, b, c, d, e, f, g, mods.0, mods.1]
    }

    /// The whole encoding (`Snapshot::encode`'s bytes).
    pub fn bytes(&self) -> Vec<u8> {
        let mut out = self.state(true);
        out.extend_from_slice(&self.authority_components);
        out.extend_from_slice(&self.authority_kv);
        out.extend_from_slice(&self.deferred_mod_events);
        out.extend_from_slice(&self.contacts);
        let mut data = Writer::default();
        self.mod_data.encode(&mut data);
        out.extend_from_slice(&data.0);
        out.extend_from_slice(self.stash.bytes());
        out
    }

    /// The snapshot's hash (`Snapshot::hash`): of the head, the records,
    /// the tail (hot + cold), `mod_components`, and `mod_kv`, not
    /// authority-only sections or the stash's bytes.
    pub fn hash(&self) -> SnapshotHash {
        Gathered::with(|hasher| {
            hasher.update(&self.head);
            hasher.update(&self.count().to_le_bytes());
            for entity in &self.entities {
                hasher.update(&entity.hot);
                hasher.update(&entity.cold);
            }
            self.for_tail(|bytes| hasher.update(bytes));
            for cold in &self.tail_cold {
                hasher.update(cold);
            }
            crate::components::hash_sections_from_parts(
                &self.mod_components,
                &self.entities,
                hasher.hasher(),
            );
            hasher.update(&self.mod_kv);
        })
    }

    /// The encoding up to `authority_components` and the stash's bytes, with
    /// or without the entities.
    pub fn state(&self, with_entities: bool) -> Vec<u8> {
        let entities: &[EntityPart] = if with_entities { &self.entities } else { &[] };
        let records: usize = entities
            .iter()
            .map(|entity| entity.hot.len() + entity.cold.len())
            .sum();
        let cold: usize = self.tail_cold.iter().map(|blob| blob.len()).sum();
        let mods_est: usize = self.entities.iter().map(|entity| entity.mods.len()).sum();
        let mut out = Vec::with_capacity(
            self.head.len()
                + 4
                + records
                + self.tail_bytes()
                + cold
                + self.mod_components.len()
                + mods_est
                + self.mod_kv.len(),
        );
        out.extend_from_slice(&self.head);
        if with_entities {
            out.extend_from_slice(&self.count().to_le_bytes());
        }
        for entity in entities {
            out.extend_from_slice(&entity.hot);
            out.extend_from_slice(&entity.cold);
        }
        self.for_tail(|bytes| out.extend_from_slice(bytes));
        for blob in &self.tail_cold {
            out.extend_from_slice(blob);
        }
        crate::components::materialize_sections_from_parts(
            &self.mod_components,
            &self.entities,
            &mut out,
        );
        out.extend_from_slice(&self.mod_kv);
        out
    }

    /// Calls `each` for every piece of the tail, in the order of the snapshot's encoding.
    fn for_tail(&self, mut each: impl FnMut(&[u8])) {
        each(&self.tail);
        each(&(self.crafts.len() as u16).to_le_bytes());
        for craft in &self.crafts {
            each(&craft.hot);
            each(&craft.cold);
        }
        each(&self.shots);
        each(&self.tail_end);
    }

    /// How long the tail is.
    pub fn tail_bytes(&self) -> usize {
        let mut bytes = 0;
        self.for_tail(|piece| bytes += piece.len());
        bytes
    }

    fn count(&self) -> u32 {
        u32::try_from(self.entities.len()).expect("fewer than 2^32 entities")
    }
}

fn empty_bytes() -> Arc<[u8]> {
    static EMPTY: OnceLock<Arc<[u8]>> = OnceLock::new();
    EMPTY.get_or_init(|| Arc::from(&[][..])).clone()
}

fn absent_cold_byte() -> Arc<[u8]> {
    static ZERO: OnceLock<Arc<[u8]>> = OnceLock::new();
    ZERO.get_or_init(|| Arc::from(&[0u8][..])).clone()
}

/// Set in the number of standings when the boardings follow them. A standing is a cell of a
/// table of 256 by 256, so the number itself never needs this bit.
const HAS_BOARDINGS: u32 = 1 << 31;
/// The same for what characters have beside the factions of the game.
const HAS_ALLEGIANCES: u32 = 1 << 30;

/// The changed standings, which crews board each other's ships, and what characters have beside
/// the factions of the game.
pub(crate) fn encode_standing(standing: &crate::module::Adjustments, out: &mut Writer) {
    let count = u32::try_from(standing.len()).expect("fewer than 2^16 standings");
    let boards = !standing.boardings.is_empty();
    let allegiances = if standing.allegiances.is_some() {
        HAS_ALLEGIANCES
    } else {
        0
    };
    out.u32(count | allegiances | if boards { HAS_BOARDINGS } else { 0 });
    for (&(a, b), &by) in standing.iter() {
        out.u8(a);
        out.u8(b);
        out.u16(by as u16);
    }
    if boards {
        out.u32(standing.boardings.len() as u32);
        for boarding in &standing.boardings {
            for (ship, crew) in boarding.ships.iter().zip(&boarding.crews) {
                out.u32(*ship);
                out.u32(crew.len() as u32);
                for id in crew {
                    out.u32(*id);
                }
            }
        }
    }
    if let Some(allegiances) = &standing.allegiances {
        crate::script::factions::encode_allegiances(allegiances, out);
    }
}

/// What follows the standings. `count` is the number of standings as it was read.
pub(crate) fn decode_after_standings(
    input: &mut Reader,
    count: u32,
    standing: &mut crate::module::Adjustments,
) -> Result<(), DecodeError> {
    standing.boardings = decode_boardings(input, count)?;
    if count & HAS_ALLEGIANCES != 0 {
        let allegiances = crate::script::factions::decode_allegiances(input)?;
        standing.allegiances = Some(Arc::new(allegiances));
    }
    Ok(())
}

fn decode_boardings(
    input: &mut Reader,
    count: u32,
) -> Result<Vec<crate::module::Boarding>, DecodeError> {
    let mut boardings = Vec::new();
    if count & HAS_BOARDINGS == 0 {
        return Ok(boardings);
    }
    for _ in 0..input.u32()? {
        let mut boarding = crate::module::Boarding::default();
        for (ship, crew) in boarding.ships.iter_mut().zip(&mut boarding.crews) {
            *ship = input.u32()?;
            for _ in 0..input.u32()? {
                let at = input.at();
                let id = input.u32()?;
                if crew.last().is_some_and(|last| *last >= id) {
                    return Err(input.invalid("order of a crew", at));
                }
                crew.push(id);
            }
        }
        boardings.push(boarding);
    }
    Ok(boardings)
}

/// How many standings `count` says.
pub(crate) const fn standings_in(count: u32) -> u32 {
    count & !(HAS_BOARDINGS | HAS_ALLEGIANCES)
}

fn decode_standing(
    input: &mut Reader,
    present: bool,
) -> Result<crate::module::Adjustments, DecodeError> {
    let mut standing = crate::module::Adjustments::new();
    if !present {
        return Ok(standing);
    }
    let count = input.u32()?;
    for _ in 0..standings_in(count) {
        let at = input.at();
        let (a, b, by) = (input.u8()?, input.u8()?, input.u16()? as i16);
        if standing
            .last_key_value()
            .is_some_and(|(last, _)| *last >= (a, b))
        {
            return Err(input.invalid("standing order", at));
        }
        standing.insert((a, b), by);
    }
    decode_after_standings(input, count, &mut standing)?;
    Ok(standing)
}

fn decode_bool(input: &mut Reader, what: &'static str) -> Result<bool, DecodeError> {
    let at = input.at();
    match input.u8()? {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(input.invalid(what, at)),
    }
}

fn decode_transition(input: &mut Reader) -> Result<Option<Transition>, DecodeError> {
    let at = input.at();
    match input.u8()? {
        0 => Ok(None),
        1 => Ok(Some(Transition {
            seat: Seat(input.u8()?),
            via: SimId(input.u32()?),
            module: input.string()?,
            tag: input.string()?,
        })),
        _ => Err(input.invalid("transition flag", at)),
    }
}

fn decode_paused_by(input: &mut Reader) -> Result<Option<Seat>, DecodeError> {
    let at = input.at();
    match input.u8()? {
        0 => Ok(None),
        1 => Ok(Some(Seat(input.u8()?))),
        _ => Err(input.invalid("break flag", at)),
    }
}

pub use sim_world::mod_state::ModPause;

fn encode_mod_pause(mod_pause: Option<ModPause>, out: &mut Writer) {
    match mod_pause {
        None => out.u8(0),
        Some(p) => {
            out.u8(1);
            out.u32(p.owner_mod);
            out.u16(p.reason_tag);
        }
    }
}

fn decode_mod_pause(input: &mut Reader) -> Result<Option<ModPause>, DecodeError> {
    let at = input.at();
    match input.u8()? {
        0 => Ok(None),
        1 => Ok(Some(ModPause {
            owner_mod: input.u32()?,
            reason_tag: input.u16()?,
        })),
        _ => Err(input.invalid("mod pause flag", at)),
    }
}

/// Reads and validates the retired co-op unpause rule byte (0 or 1) and
/// 8-byte ready mask written between `PHASE5_7A_RUNTIME_COOP_AI` and
/// `PHASE5_9D_COOP_CLASSIC`, then drops both values.
fn skip_retired_unpause(input: &mut Reader) -> Result<(), DecodeError> {
    let at = input.at();
    let rule = input.u8()?;
    if rule > 1 {
        return Err(input.invalid("unpause rule", at));
    }
    let _ready = input.u64()?;
    Ok(())
}

/// The party members' AI styles (`Snapshot::ai_styles`), in strictly
/// rising id order.
fn decode_ai_styles(input: &mut Reader) -> Result<Vec<(SimId, u8)>, DecodeError> {
    let count = input.u8()?;
    let mut styles: Vec<(SimId, u8)> = Vec::with_capacity(usize::from(count));
    for _ in 0..count {
        let at = input.at();
        let who = SimId(input.u32()?);
        if styles.last().is_some_and(|(last, _)| *last >= who) {
            return Err(input.invalid("AI style order", at));
        }
        styles.push((who, input.u8()?));
    }
    Ok(styles)
}

fn decode_ready(input: &mut Reader) -> Result<Option<ReadyCheck>, DecodeError> {
    let at = input.at();
    match input.u8()? {
        0 => Ok(None),
        1 => Ok(Some(ReadyCheck::decode(input)?)),
        _ => Err(input.invalid("ready check flag", at)),
    }
}

fn decode_kept(input: &mut Reader) -> Result<Vec<Kept>, DecodeError> {
    let mut kept: Vec<Kept> = Vec::new();
    for _ in 0..input.u8()? {
        let at = input.at();
        let seat = Seat(input.u8()?);
        if seat.0 >= crate::MAX_SEATS || kept.last().is_some_and(|last| last.seat >= seat) {
            return Err(input.invalid("kept seat", at));
        }
        kept.push(Kept {
            seat,
            npc: input.u8()?,
            at_ms: input.u64()?,
        });
    }
    Ok(kept)
}

fn encode_absent(absent: &[Absent], out: &mut Writer) {
    out.u8(u8::try_from(absent.len()).expect("no more absent players than seats"));
    for absent in absent {
        let is = Absence::ALL.iter().position(|is| *is == absent.is);
        out.u8(absent.seat.0);
        out.u64(absent.since_ms);
        out.u8(is.map_or(0, |code| code as u8));
    }
}

fn decode_absent(input: &mut Reader) -> Result<Vec<Absent>, DecodeError> {
    let mut absent: Vec<Absent> = Vec::new();
    for _ in 0..input.u8()? {
        let at = input.at();
        let seat = Seat(input.u8()?);
        if seat.0 >= crate::MAX_SEATS || absent.last().is_some_and(|last| last.seat >= seat) {
            return Err(input.invalid("absent seat", at));
        }
        let since_ms = input.u64()?;
        let is = Absence::ALL.get(usize::from(input.u8()?)).copied();
        absent.push(Absent {
            seat,
            since_ms,
            is: is.ok_or_else(|| input.invalid("absent player", at))?,
        });
    }
    Ok(absent)
}

fn decode_minigame(input: &mut Reader) -> Result<Option<crate::minigame::Course>, DecodeError> {
    let at = input.at();
    match input.u8()? {
        0 => Ok(None),
        1 => Ok(Some(crate::minigame::Course::decode(input)?)),
        _ => Err(input.invalid("minigame flag", at)),
    }
}

fn decode_departing(input: &mut Reader, ids_end: u32) -> Result<Vec<Departing>, DecodeError> {
    let mut departing: Vec<Departing> = Vec::new();
    for _ in 0..input.u32()? {
        let at = input.at();
        let entity = decode_entity(input, departing.last().map(|d| &d.entity), ids_end)?;
        let (left_ms, fade_ms) = (input.u32()?, input.u32()?);
        if left_ms == 0 || entity.life_ms.is_some() {
            return Err(input.invalid("departing", at));
        }
        departing.push(Departing {
            entity,
            left_ms,
            fade_ms,
        });
    }
    Ok(departing)
}

fn decode_sim_id_list_u8(input: &mut Reader) -> Result<Vec<SimId>, DecodeError> {
    let count = usize::from(input.u8()?);
    let mut ids = Vec::with_capacity(count);
    for _ in 0..count {
        ids.push(SimId(input.u32()?));
    }
    Ok(ids)
}

type MemoCache<T> = RefCell<[Option<(Weak<T>, Arc<[u8]>)>; 2]>;
type SheetTable = RefCell<Vec<Option<(u64, Weak<[u8]>)>>>;

fn memo_arc<T>(
    cache: &MemoCache<T>,
    value: &Arc<T>,
    encode: impl FnOnce(&T, &mut Writer),
) -> Arc<[u8]> {
    let mut cache = cache.borrow_mut();
    for slot in 0..2 {
        if let Some((weak, bytes)) = &cache[slot]
            && weak
                .upgrade()
                .is_some_and(|alive| Arc::ptr_eq(&alive, value))
        {
            return bytes.clone();
        }
    }
    let mut writer = Writer::default();
    encode(value, &mut writer);
    let bytes: Arc<[u8]> = Arc::from(writer.0.as_slice());
    cache[1] = cache[0].take();
    cache[0] = Some((Arc::downgrade(value), bytes.clone()));
    bytes
}

fn memo_spawned(value: &Arc<Vec<Spawned>>) -> Arc<[u8]> {
    thread_local! {
        static CACHE: MemoCache<Vec<Spawned>> = const { RefCell::new([None, None]) };
    }
    CACHE.with(|cache| memo_arc(cache, value, |v, out| encode_spawned(v, out)))
}

fn memo_goods(value: &Arc<Goods>) -> Arc<[u8]> {
    thread_local! {
        static CACHE: MemoCache<Goods> = const { RefCell::new([None, None]) };
    }
    CACHE.with(|cache| memo_arc(cache, value, Goods::encode))
}

fn memo_progress(value: &Arc<Progress>) -> Arc<[u8]> {
    thread_local! {
        static CACHE: MemoCache<Progress> = const { RefCell::new([None, None]) };
    }
    CACHE.with(|cache| memo_arc(cache, value, Progress::encode))
}

fn memo_personas(value: &Arc<Vec<crate::persona::Persona>>) -> Arc<[u8]> {
    thread_local! {
        static CACHE: MemoCache<Vec<crate::persona::Persona>> = const { RefCell::new([None, None]) };
    }
    CACHE.with(|cache| memo_arc(cache, value, |v, out| crate::persona::encode(v, out)))
}

fn memo_explored(value: &Arc<Vec<crate::fog::Explored>>) -> Arc<[u8]> {
    thread_local! {
        static CACHE: MemoCache<Vec<crate::fog::Explored>> = const { RefCell::new([None, None]) };
    }
    CACHE.with(|cache| memo_arc(cache, value, |v, out| crate::fog::encode(v, out)))
}

fn memo_roster(value: &Arc<Vec<Origin>>) -> Arc<[u8]> {
    thread_local! {
        static CACHE: MemoCache<Vec<Origin>> = const { RefCell::new([None, None]) };
    }
    CACHE.with(|cache| {
        memo_arc(cache, value, |v, out| {
            crate::reconcile::encode(Some(v), out)
        })
    })
}

fn memo_standing(value: &Arc<crate::module::Adjustments>) -> Arc<[u8]> {
    thread_local! {
        static CACHE: MemoCache<crate::module::Adjustments> = const { RefCell::new([None, None]) };
    }
    CACHE.with(|cache| memo_arc(cache, value, encode_standing))
}

fn intern_sheet_bytes(sheet: &Sheet) -> Arc<[u8]> {
    thread_local! {
        static SCRATCH: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
        static TABLE: SheetTable = RefCell::new(vec![None; 128]);
    }
    SCRATCH.with(|scratch| {
        let mut scratch = scratch.borrow_mut();
        scratch.clear();
        let mut writer = Writer(std::mem::take(&mut *scratch));
        writer.u8(1);
        encode_sheet(sheet, &mut writer);
        *scratch = writer.0;
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        for &byte in scratch.iter() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        TABLE.with(|table| {
            let mut table = table.borrow_mut();
            let idx = (hash as usize) & (table.len() - 1);
            if let Some((slot_hash, weak)) = &table[idx]
                && *slot_hash == hash
                && let Some(alive) = weak.upgrade()
                && alive.as_ref() == scratch.as_slice()
            {
                return alive;
            }
            let arc: Arc<[u8]> = Arc::from(scratch.as_slice());
            table[idx] = Some((hash, Arc::downgrade(&arc)));
            arc
        })
    })
}

/// Entity counts: live by kind, and per module left.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Census {
    pub live: std::collections::BTreeMap<&'static str, usize>,
    pub stashed: std::collections::BTreeMap<String, usize>,
}

impl Census {
    pub fn live_total(&self) -> usize {
        self.live.values().sum()
    }

    pub fn stashed_total(&self) -> usize {
        self.stashed.values().sum()
    }
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Avatar(_) => "avatar",
        Kind::Wanderer => "wanderer",
        Kind::Missile => "bolt",
        Kind::Craft => "craft",
        Kind::Object(kind, _) => kind.name(),
    }
}

fn encode_place(place: Option<&Place>, out: &mut Writer) {
    match place {
        Some(place) => {
            out.u8(1);
            out.string(&place.game);
            out.string(&place.module);
            out.bytes(&place.digest);
            out.u8(place.players);
            out.u32(place.cell.0);
        }
        None => out.u8(0),
    }
}

fn encode_place_first_party(place: Option<&Place>, out: &mut Writer) {
    match place {
        Some(place) => {
            out.u8(1);
            out.string(&place.game);
            out.string(&place.module);
            out.bytes(&place.digest);
            out.u8(place.players);
        }
        None => out.u8(0),
    }
}

/// Whether the session plays with targeted blocks
/// (`Snapshot::targeted_blocks`). A snapshot from before the flag reads it as
/// off.
pub fn decode_targeted(input: &mut Reader) -> Result<bool, DecodeError> {
    if !input.since(crate::since::snapshot::FEAT_TARGETED_BLOCKS) {
        return Ok(false);
    }
    let at = input.at();
    match input.u8()? {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(input.invalid("targeted blocks flag", at)),
    }
}

fn decode_place(input: &mut Reader) -> Result<Option<Place>, DecodeError> {
    let at = input.at();
    Ok(match input.u8()? {
        0 => None,
        1 => {
            let (game, module, digest) = (input.string()?, input.string()?, input.array()?);
            let at = input.at();
            let players = input.u8()?;
            if players == 0 {
                return Err(input.invalid("players", at));
            }
            let cell = if input.since(crate::since::snapshot::FEAT_MODDING_PHASE_2B) {
                CellId(input.u32()?)
            } else {
                CellId(0)
            };
            Some(Place {
                game,
                module,
                digest,
                players,
                cell,
            })
        }
        _ => return Err(input.invalid("module flag", at)),
    })
}

fn encode_entities(entities: &[EntityState], out: &mut Writer) {
    out.u32(u32::try_from(entities.len()).expect("fewer than 2^32 entities"));
    for entity in entities {
        encode_entity(entity, out);
    }
}

fn encode_entities_first_party(entities: &[EntityState], out: &mut Writer) {
    out.u32(u32::try_from(entities.len()).expect("fewer than 2^32 entities"));
    for entity in entities {
        encode_entity_first_party(entity, out);
    }
}

fn encode_entity(entity: &EntityState, out: &mut Writer) {
    encode_entity_hot(entity, out);
    encode_entity_cold(entity, out);
}

fn encode_entity_first_party(entity: &EntityState, out: &mut Writer) {
    let mut clean = *entity;
    if let Some(fighter) = clean.fighter.as_mut() {
        fighter.last_command.extra = 0;
    }
    encode_entity(&clean, out);
}

fn encode_entity_hot(entity: &EntityState, out: &mut Writer) {
    out.u32(entity.id.0);
    match entity.kind {
        Kind::Avatar(seat) => {
            out.u8(0);
            out.u8(seat.0);
        }
        Kind::Wanderer => {
            out.u8(1);
            out.u8(0);
        }
        Kind::Missile => {
            out.u8(3);
            out.u8(0);
        }
        Kind::Craft => {
            out.u8(4);
            out.u8(0);
        }
        Kind::Object(kind, index) => {
            out.u8(2);
            out.u8(kind.index());
            out.u32(index);
        }
    }
    if !is_actor(entity.kind) {
        for value in entity.position.iter().chain(&entity.velocity) {
            out.f32(*value);
        }
    }
    out.u32(entity.retarget_ms);
    match &entity.player {
        Some(player) => {
            out.u8(1);
            encode_player(player, out);
        }
        None => out.u8(0),
    }
    match entity.life_ms {
        Some(life) => {
            out.u8(1);
            out.u32(life);
            Going::encode(entity.going.as_ref(), out);
        }
        None => {
            out.u8(0);
            out.u32(0);
        }
    }
    match entity.object {
        Some(object) => {
            out.u8(1);
            out.u8(object.state);
            out.u8(object.volume);
            out.u16(object.pitch);
            out.u8(object.plays);
            out.u16(object.fade);
            out.u64(object.tenants);
            out.u8(object.lock);
            out.u16(object.damage);
            out.u8(object.trap);
            out.u8(u8::from(object.hidden));
            out.u8(u8::from(object.player_closed));
            match object.faction {
                Some(faction) => {
                    out.u8(1);
                    out.u8(faction);
                }
                None => out.u8(0),
            }
            out.u16(object.opening_ms);
        }
        None => out.u8(0),
    }
    match &entity.fighter {
        Some(fighter) => {
            out.u8(1);
            fighter.encode(out);
        }
        None => out.u8(0),
    }
    match &entity.missile {
        Some(missile) => {
            out.u8(1);
            missile.encode(out);
        }
        None => out.u8(0),
    }
}

fn encode_entity_cold(entity: &EntityState, out: &mut Writer) {
    match &entity.sheet {
        Some(sheet) => {
            out.u8(1);
            encode_sheet(sheet, out);
        }
        None => out.u8(0),
    }
}

/// For how many entities `decode_entities` makes room before it has read them.
const MOST_AT_ONCE: u32 = 512;

fn decode_entities(input: &mut Reader, ids_end: u32) -> Result<Vec<EntityState>, DecodeError> {
    let count = input.u32()?;
    // An entity takes almost 7 kB, and a client keeps the last snapshots, so
    // the list has no room that it does not need. The count can be a lie.
    let mut entities: Vec<EntityState> = Vec::with_capacity(count.min(MOST_AT_ONCE) as usize);
    for _ in 0..count {
        let entity = decode_entity(input, entities.last(), ids_end)?;
        entities.push(entity);
    }
    Ok(entities)
}

/// An entity's sheet, then its picks, action bar, and Weapon Master level.
pub fn encode_sheet(sheet: &Sheet, out: &mut Writer) {
    encode_sheet_as(sheet, out, crate::wire::Versions::THIS_BUILD);
}

/// `encode_sheet` as `versions` of the stored formats wrote it.
pub fn encode_sheet_as(sheet: &Sheet, out: &mut Writer, versions: crate::wire::Versions) {
    sheet.encode_as(out, versions);
    let player = versions.snapshot >= crate::since::snapshot::AI_CHOICES.1;
    let launcher =
        versions.snapshot >= crate::since::snapshot::DISCORD_COMBAT_FORCE_RULES_2026_12_05.1;
    sheet.picks.encode_as(out, player, launcher);
    if versions.snapshot >= crate::since::snapshot::FEAT_ACTION_BAR.1 {
        sheet.bar.encode_as(out, versions);
    }
    if versions.snapshot >= crate::since::snapshot::FEAT_MISSING_FEATS.1 {
        out.u8(sheet.weapon_master_level);
    }
    if launcher {
        out.u8(sheet.mastery);
    }
    if versions.snapshot >= crate::since::snapshot::PHASE5_9G_FORCE_RULES.1 {
        out.bytes(&sheet.force_levels);
        out.u8((sheet.flags >> 8) as u8);
    }
    if versions.snapshot >= crate::since::snapshot::MINE_KIT_PICK.1 {
        out.u8(sheet.picks.mine.unwrap_or(NO_MINE));
    }
}

/// A sheet's mine pick when the player picked no kit (`Picks::mine`).
const NO_MINE: u8 = u8::MAX;

/// Reads what `encode_sheet` wrote. A snapshot older than a part reads
/// that part as empty.
pub fn decode_sheet(input: &mut Reader) -> Result<Sheet, DecodeError> {
    let mut sheet = Sheet::decode(input)?;
    let with_launcher = input.since(crate::since::snapshot::DISCORD_COMBAT_FORCE_RULES_2026_12_05);
    if input.since(crate::since::snapshot::FEAT_CYCLE) {
        let items = input.since(crate::since::snapshot::ITEM_CYCLE);
        sheet.picks = crate::combat::picks::Picks::decode(
            input,
            items,
            input.since(crate::since::snapshot::FIX_FORCE_CYCLE),
            input.since(crate::since::snapshot::AI_CHOICES),
            with_launcher,
        )?;
    }
    if input.since(crate::since::snapshot::FEAT_ACTION_BAR) {
        sheet.bar = crate::combat::bar::Bar::decode(input)?;
    }
    if input.since(crate::since::snapshot::FEAT_MISSING_FEATS) {
        sheet.weapon_master_level = input.u8()?;
    }
    if with_launcher {
        sheet.mastery = input.u8()?;
    }
    if input.since(crate::since::snapshot::PHASE5_9G_FORCE_RULES) {
        sheet.force_levels = input.array()?;
        sheet.flags |= u16::from(input.u8()?) << 8;
    }
    if input.since(crate::since::snapshot::MINE_KIT_PICK) {
        sheet.picks.mine = Some(input.u8()?).filter(|row| *row != NO_MINE);
    }
    Ok(sheet)
}

/// One entity, its id after `last`'s and below `ids_end`.
fn decode_entity(
    input: &mut Reader,
    last: Option<&EntityState>,
    ids_end: u32,
) -> Result<EntityState, DecodeError> {
    let at = input.at();
    let id = SimId(input.u32()?);
    if !in_order(last, id, ids_end) {
        return Err(input.invalid("entity id order", at));
    }
    let at = input.at();
    let kind = match (input.u8()?, input.u8()?) {
        (0, seat) => Kind::Avatar(Seat(seat)),
        (1, 0) => Kind::Wanderer,
        (3, 0) => Kind::Missile,
        (4, 0) => Kind::Craft,
        (2, kind) => Kind::Object(
            ObjectKind::from_index(kind).ok_or(input.invalid("object kind", at))?,
            input.u32()?,
        ),
        _ => return Err(input.invalid("entity kind", at)),
    };
    let current = input.since(crate::since::snapshot::FEAT_COOP_NET_OVERHAUL);
    let actor = is_actor(kind);
    let mut values = [0.0; 6];
    if !current || !actor {
        for value in &mut values {
            *value = input.f32()?;
        }
    }
    let retarget_ms = input.u32()?;
    let at = input.at();
    let player = match input.u8()? {
        0 => None,
        1 => Some(decode_player(input)?),
        _ => return Err(input.invalid("player flag", at)),
    };
    if player.is_some() != actor {
        return Err(input.invalid("player state", at));
    }
    let [position, velocity] = if let Some(player) = player.as_ref().filter(|_| current) {
        [
            crate::math::scale(player.origin, collision::UNIT),
            crate::math::scale(player.velocity, collision::UNIT),
        ]
    } else {
        [
            [values[0], values[1], values[2]],
            [values[3], values[4], values[5]],
        ]
    };
    let at = input.at();
    let (life_ms, going) = match (input.u8()?, input.u32()?) {
        (1, life) => (Some(life), Going::decode(input)?),
        (0, 0) => (None, None),
        _ => return Err(input.invalid("entity lifetime", at)),
    };
    // Wanderers expire, and objects a script destroys after a delay
    // (`DestroyObject`, the dead fading); a player never does.
    if life_ms.is_some() && matches!(kind, Kind::Avatar(_)) {
        return Err(input.invalid("entity lifetime", at));
    }
    let at = input.at();
    let object = match input.u8()? {
        0 => None,
        1 => Some(ObjectState {
            state: input.u8()?,
            volume: input.u8()?,
            pitch: input.u16()?,
            plays: input.u8()?,
            fade: input.u16()?,
            tenants: input.u64()?,
            lock: {
                let at = input.at();
                match input.u8()? {
                    lock @ (lock::PLACED | lock::LOCKED | lock::UNLOCKED) => lock,
                    _ => return Err(input.invalid("lock", at)),
                }
            },
            damage: input.u16()?,
            trap: {
                let at = input.at();
                let all = if input.since(crate::since::snapshot::BUG_FIXES_2026_12_11) {
                    trap::ALL
                } else {
                    trap::ALL & !trap::HOSTILE
                };
                match input.u8()? {
                    bits if bits & !all == 0 => bits,
                    _ => return Err(input.invalid("trap", at)),
                }
            },
            hidden: if input.since(crate::since::snapshot::MOD_COMPAT_2026_11_28) {
                input.u8()? != 0
            } else {
                false
            },
            player_closed: if input.since(crate::since::snapshot::DOOR_REOPEN_QUIET) {
                input.u8()? != 0
            } else {
                false
            },
            faction: if input.since(crate::since::snapshot::CUTSCENE_FIXES) {
                let at = input.at();
                match input.u8()? {
                    0 => None,
                    1 => Some(input.u8()?),
                    _ => return Err(input.invalid("object faction flag", at)),
                }
            } else {
                None
            },
            opening_ms: if input.since(crate::since::snapshot::PERAGUS_TELOS_2026_12_04) {
                input.u16()?
            } else {
                0
            },
        }),
        _ => return Err(input.invalid("object flag", at)),
    };
    if object.is_some() != matches!(kind, Kind::Object(..)) {
        return Err(input.invalid("object state", at));
    }
    let at = input.at();
    let fighter = match input.u8()? {
        0 => None,
        1 => Some(Fighter::decode(input)?),
        _ => return Err(input.invalid("fighter flag", at)),
    };
    if fighter.is_some() != actor {
        return Err(input.invalid("fighter", at));
    }
    let (sheet, missile) = if current {
        let missile = decode_entity_missile(input, kind)?;
        let sheet = decode_entity_sheet(input, kind)?;
        (sheet, missile)
    } else {
        let sheet = decode_entity_sheet(input, kind)?;
        let missile = decode_entity_missile(input, kind)?;
        (sheet, missile)
    };
    let mut fighter = fighter;
    if !input.since(crate::since::snapshot::POWER_REGISTRY_CHANNEL_ROW)
        && let (Some(fighter), Some(sheet)) = (fighter.as_mut(), sheet.as_ref())
        && let Some(channel) = fighter.force.channel.as_mut()
    {
        *channel = channel.with_row_before(&crate::combat::force::known_powers(sheet));
    }
    Ok(EntityState {
        id,
        kind,
        position,
        velocity,
        player,
        retarget_ms,
        life_ms,
        going,
        object,
        fighter,
        sheet,
        missile,
    })
}

fn decode_entity_sheet(input: &mut Reader, kind: Kind) -> Result<Option<Sheet>, DecodeError> {
    let at = input.at();
    let sheet = match input.u8()? {
        0 => None,
        1 => Some(decode_sheet(input)?),
        _ => return Err(input.invalid("sheet flag", at)),
    };
    // A player always has one; a creature has one once its equipment
    // changed (I19); nothing else does.
    let required = matches!(kind, Kind::Avatar(_));
    if (required && sheet.is_none()) || (sheet.is_some() && !is_actor(kind)) {
        return Err(input.invalid("sheet", at));
    }
    Ok(sheet)
}

fn decode_entity_missile(input: &mut Reader, kind: Kind) -> Result<Option<Missile>, DecodeError> {
    let at = input.at();
    let missile = match input.u8()? {
        0 => None,
        1 => Some(Missile::decode(input)?),
        _ => return Err(input.invalid("missile flag", at)),
    };
    if missile.is_some() != (kind == Kind::Missile) {
        return Err(input.invalid("missile", at));
    }
    Ok(missile)
}

fn encode_part(part: &Part, out: &mut Writer) {
    out.u16(part.anim.index());
    out.u32(part.timer as u32);
    out.u8(u8::from(part.flip));
    out.f32(part.speed);
}

fn decode_part(input: &mut Reader) -> Result<Part, DecodeError> {
    let at = input.at();
    let anim = Anim::from_index(input.u16()?).ok_or(input.invalid("animation", at))?;
    let timer = input.u32()? as i32;
    let at = input.at();
    let flip = match input.u8()? {
        0 => false,
        1 => true,
        _ => return Err(input.invalid("animation flip", at)),
    };
    let speed = if input.since(crate::since::snapshot::SABER_POSE_SPEED) {
        input.f32()?
    } else {
        1.0
    };
    Ok(Part {
        anim,
        timer,
        flip,
        speed,
    })
}

fn encode_player(player: &MotionState, out: &mut Writer) {
    for value in player
        .origin
        .iter()
        .chain(&player.velocity)
        .chain(&player.view)
    {
        out.f32(*value);
    }
    for angle in player.view_offset.iter().chain(&player.command_angles) {
        out.u16(*angle as u16);
    }
    for step in player.command_aim {
        out.i8(step);
    }
    match player.ground {
        None => {
            out.u8(0);
            out.u32(0);
        }
        Some(Ground::World) => {
            out.u8(1);
            out.u32(0);
        }
        Some(Ground::Entity(entity)) => {
            out.u8(2);
            out.u32(entity);
        }
    }
    out.u16(player.flags);
    out.u32(player.hold_ms as u32);
    encode_part(&player.legs, out);
    encode_part(&player.torso, out);
    out.u8(player.push_dir);
    out.u8(u8::from(player.in_air_anim));
    out.u8(player.footstep_cycle);
    for value in [
        player.maxs_z,
        player.eye_height,
        player.takeoff_z,
        player.run_speed,
        player.gravity,
    ] {
        out.f32(value);
    }
    out.u64(player.slope_next_ms);
    out.u8(player.events);
    out.u64(player.next_use_ms);
    let jam = &player.jam;
    for value in [jam.by, jam.ms, jam.passing[0], jam.passing[1]] {
        out.u32(value);
    }
}

fn decode_player(input: &mut Reader) -> Result<MotionState, DecodeError> {
    let mut vectors = [0.0f32; 9];
    for value in &mut vectors {
        *value = input.f32()?;
    }
    let mut angles = [0i16; 6];
    for angle in &mut angles {
        *angle = input.u16()? as i16;
    }
    let mut command_aim = [0i8; 3];
    for step in &mut command_aim {
        *step = input.i8()?;
    }
    let at = input.at();
    let ground = match (input.u8()?, input.u32()?) {
        (0, 0) => None,
        (1, 0) => Some(Ground::World),
        (2, entity) => Some(Ground::Entity(entity)),
        _ => return Err(input.invalid("ground", at)),
    };
    let flags = input.u16()?;
    let hold_ms = input.u32()? as i32;
    let legs = decode_part(input)?;
    let torso = decode_part(input)?;
    let push_dir = input.u8()?;
    let at = input.at();
    let in_air_anim = match input.u8()? {
        0 => false,
        1 => true,
        _ => return Err(input.invalid("in-air flag", at)),
    };
    let footstep_cycle = input.u8()?;
    let mut scalars = [0.0f32; 5];
    for value in &mut scalars {
        *value = input.f32()?;
    }
    let slope_next_ms = input.u64()?;
    let events = input.u8()?;
    let next_use_ms = input.u64()?;
    let jam = if input.since(crate::since::snapshot::FIX_ISSUE_280) {
        crate::motion::Jam {
            by: input.u32()?,
            ms: input.u32()?,
            passing: [input.u32()?, input.u32()?],
        }
    } else {
        crate::motion::Jam::default()
    };
    Ok(MotionState {
        origin: [vectors[0], vectors[1], vectors[2]],
        velocity: [vectors[3], vectors[4], vectors[5]],
        view: [vectors[6], vectors[7], vectors[8]],
        view_offset: [angles[0], angles[1], angles[2]],
        command_angles: [angles[3], angles[4], angles[5]],
        command_aim,
        ground,
        flags,
        hold_ms,
        legs,
        torso,
        push_dir,
        in_air_anim,
        footstep_cycle,
        maxs_z: scalars[0],
        eye_height: scalars[1],
        takeoff_z: scalars[2],
        run_speed: scalars[3],
        gravity: scalars[4],
        slope_next_ms,
        events,
        next_use_ms,
        jam,
    })
}

/// What render, UI and audio read: the last two snapshots and how far wall
/// time is between them. They never see a `SimWorld`. The snapshots are
/// shared (`Arc`): a snapshot is large (every entity's fight and sheet
/// inline), and copying one cost as much as making it.
#[derive(Debug, Clone)]
pub struct Presented {
    previous: Arc<Snapshot>,
    current: Arc<Snapshot>,
    alpha: f32,
}

/// An entity as drawn this frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PresentedEntity {
    pub id: SimId,
    pub kind: Kind,
    /// Blended between the last two snapshots.
    pub position: [f32; 3],
}

impl Presented {
    pub fn new(first: Snapshot) -> Self {
        Presented::shared(Arc::new(first))
    }

    /// `new` with a snapshot shared already.
    pub fn shared(first: Arc<Snapshot>) -> Self {
        Presented {
            previous: first.clone(),
            current: first,
            alpha: 1.0,
        }
    }

    /// Two snapshots to blend between (`previous` at `alpha = 0`, `current` at `alpha = 1`).
    pub fn between(previous: Arc<Snapshot>, current: Arc<Snapshot>, alpha: f32) -> Self {
        Presented {
            previous,
            current,
            alpha: alpha.clamp(0.0, 1.0),
        }
    }

    /// A new tick's snapshot: the current one becomes the previous.
    pub fn push(&mut self, snapshot: Snapshot) {
        self.push_shared(Arc::new(snapshot));
    }

    /// `push` with a snapshot shared already.
    pub fn push_shared(&mut self, snapshot: Arc<Snapshot>) {
        self.previous = std::mem::replace(&mut self.current, snapshot);
    }

    /// The current snapshot, shared.
    pub fn current_shared(&self) -> &Arc<Snapshot> {
        &self.current
    }

    /// The previous snapshot, shared.
    pub fn previous_shared(&self) -> &Arc<Snapshot> {
        &self.previous
    }

    /// From 0 (show the previous snapshot) to 1 (show the current one).
    pub fn set_alpha(&mut self, alpha: f32) {
        self.alpha = alpha.clamp(0.0, 1.0);
    }

    pub fn current(&self) -> &Snapshot {
        &self.current
    }

    /// The snapshot before the current one.
    pub fn previous(&self) -> &Snapshot {
        &self.previous
    }

    pub fn alpha(&self) -> f32 {
        self.alpha
    }

    /// The current snapshot's entities, each blended from where it was in
    /// the previous one; a new entity shows where it is now.
    pub fn entities(&self) -> impl Iterator<Item = PresentedEntity> + '_ {
        self.current.entities.iter().map(|entity| {
            let position = match self.previous.get(entity.id) {
                Some(before) => std::array::from_fn(|axis| {
                    before.position[axis]
                        + (entity.position[axis] - before.position[axis]) * self.alpha
                }),
                None => entity.position,
            };
            PresentedEntity {
                id: entity.id,
                kind: entity.kind,
                position,
            }
        })
    }
}
