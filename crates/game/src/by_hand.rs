//! What `kjk play` (and the headless runs) set by hand before the first
//! step: a skill's rank (`--skill`), items the party carries (`--item`),
//! script globals (`--global`), scripts run for the player (`--run`), a
//! conversation started (`--talk`, `--dialog`), companions in the party
//! (`--party`), and where the player stands (`--at`).

use std::sync::OnceLock;

use script_ncs::vm::ObjectId;
use vfs::Game;

/// The skills' labels (`skills.2da` `label`), by row, read once from the
/// first KOTOR install found: the rows are NWScript's `SKILL_*`, the same
/// in both games.
fn skill_labels() -> Result<&'static [String], String> {
    static LABELS: OnceLock<Result<Vec<String>, String>> = OnceLock::new();
    LABELS
        .get_or_init(|| {
            let discovery = crate::discover();
            let table = [Game::Kotor1, Game::Kotor2]
                .into_iter()
                .find_map(|game| crate::viewer::resolver(&discovery, game, None).ok())
                .ok_or("no KOTOR install to read skills.2da from")?
                .two_da("skills")
                .ok_or("skills.2da: not in the install")?;
            Ok((0..table.cells.len())
                .map(|row| table.text(row, "label").unwrap_or_else(String::new))
                .collect())
        })
        .as_deref()
        .map_err(Clone::clone)
}

/// `NAME=RANK`, a skill's rank (`--skill computer=8`): NAME is a skill's
/// `skills.2da` label (`ComputerUse`), or the start of one alone.
pub fn parse_skill(text: &str) -> Result<(usize, u8), String> {
    let (name, rank) = text
        .split_once('=')
        .ok_or_else(|| format!("{text}: NAME=RANK"))?;
    let labels = skill_labels()?;
    let name = name.trim().to_ascii_lowercase();
    let starting: Vec<usize> = (0..labels.len())
        .filter(|&row| labels[row].to_ascii_lowercase().starts_with(&name))
        .collect();
    let row = match starting[..] {
        _ if name.is_empty() => None,
        [row] => Some(row),
        _ => starting
            .into_iter()
            .find(|&row| labels[row].eq_ignore_ascii_case(&name)),
    }
    .ok_or_else(|| format!("{name}: one of {}", labels.join(", ")))?;
    let rank = rank
        .trim()
        .parse()
        .map_err(|_| format!("{text}: {rank} is not a rank (0 to 255)"))?;
    Ok((row, rank))
}

/// `TEMPLATE` or `TEMPLATE=COUNT`, items the party carries (`--item`).
pub fn parse_item(text: &str) -> Result<(String, u16), String> {
    let (template, count) = text.split_once('=').unwrap_or((text, "1"));
    let count = count
        .trim()
        .parse()
        .map_err(|_| format!("{text}: {count} is not a count"))?;
    Ok((template.trim().to_ascii_lowercase(), count))
}

/// `sheet` with the ranks `--skill` gives.
pub fn with_skills(mut sheet: sim::combat::Sheet, skills: &[(usize, u8)]) -> sim::combat::Sheet {
    for &(row, rank) in skills {
        sheet.skills[row] = rank;
    }
    sheet
}

/// `sheet` knowing the feats `--feat` gives (`feat.2da` rows).
pub fn with_feats(mut sheet: sim::combat::Sheet, feats: &[u16]) -> sim::combat::Sheet {
    for &feat in feats {
        sheet.feats.insert(feat);
    }
    sheet
}

/// `sheet` knowing the Force powers `--power` gives (`spells.2da` rows).
pub fn with_powers(mut sheet: sim::combat::Sheet, powers: &[u16]) -> sim::combat::Sheet {
    for &power in powers {
        sheet.powers.insert(power);
    }
    sheet
}

/// `sheet` with the most Force points `--force-points` gives, if given.
pub fn with_force_points(mut sheet: sim::combat::Sheet, points: Option<u16>) -> sim::combat::Sheet {
    if let Some(points) = points {
        sheet.max_fp = points;
    }
    sheet
}

/// What the first player and the party have from the beginning of a stage (`--global`,
/// `--quest`, `--gold`, `--xp`, `--item` and `--equip`).
#[derive(Clone, Copy, Default)]
pub struct Outfit<'a> {
    pub globals: &'a [(String, i32)],
    pub quests: &'a [(String, i32)],
    pub gold: Option<i32>,
    pub xp: Option<i32>,
    pub items: &'a [(String, u16)],
    pub equip: &'a [String],
}

impl Outfit<'_> {
    /// Gives all of it to the first player of `world`, who has a character with the `sheet`.
    ///
    /// On an arena the player also carries every item of the game (`arena::gear`), and has a
    /// lightsaber in hand unless the sheet has a blaster (`--class soldier@ROW`) or `equip` names
    /// a weapon. Of an item that `items` or `equip` names, the player has as many as they say.
    pub fn put_on(
        self,
        world: &mut sim::SimWorld,
        sheet: &sim::combat::Sheet,
    ) -> Result<(), String> {
        use sim::inventory::slots::{LEFT_WEAPON, RIGHT_WEAPON};
        set_globals(world, self.globals);
        set_quests(world, self.quests);
        if self.gold.is_some() || self.xp.is_some() {
            let mut state = world.script_state().clone();
            if let Some(gold) = self.gold {
                state.gold = gold;
            }
            if let Some(xp) = self.xp {
                state.xp.insert(sim::inventory::PARTY, xp);
            }
            world.set_script_state(state);
        }
        give_items(world, self.items)?;
        let is_gun = |weapon: &sim::combat::Weapon| {
            matches!(weapon.delivery, sim::combat::Delivery::Blaster(_))
        };
        let is_arena = world.level().arena_rules().is_some();
        if let Some(library) = world.level().scripts().cloned()
            && is_arena
        {
            let named: Vec<&str> = (self.items.iter().map(|(name, _)| name))
                .chain(self.equip)
                .map(String::as_str)
                .collect();
            give_items(world, &crate::arena::gear(&library, &named))?;
            // The guns `--class soldier@ROW,ROW` names, drawn in hand
            // (`Library::gun_of_row`).
            let guns: Vec<(&str, u8)> = (sheet.weapons.iter())
                .zip([RIGHT_WEAPON, LEFT_WEAPON])
                .filter_map(|(weapon, slot)| {
                    let row = weapon.filter(is_gun)?.base_item;
                    Some((library.gun_of_row(row)?, slot))
                })
                .collect();
            if !guns.is_empty() {
                world.wear_new_items(sim::Seat(0), &guns)?;
            }
        }
        let armed = wear(world, self.equip)?;
        if is_arena && !armed && !sheet.weapons[0].as_ref().is_some_and(is_gun) {
            world.wear_new_items(sim::Seat(0), &crate::arena::sabers(sheet))?;
        }
        Ok(())
    }
}

/// Items of the templates given made in the party's inventory of
/// `world`'s scripts, as a script's `CreateItemOnObject` makes them.
pub fn give_items(world: &mut sim::SimWorld, items: &[(String, u16)]) -> Result<(), String> {
    if items.is_empty() {
        return Ok(());
    }
    let library = world
        .level()
        .scripts()
        .cloned()
        .ok_or("the stage has no scripts")?;
    let mut state = world.script_state().clone();
    for (template, count) in items {
        state
            .make_item(
                library.items(),
                template,
                sim::inventory::PARTY,
                *count,
                None,
            )
            .ok_or(format!("{template}: no such item template"))?;
    }
    world.set_script_state(state);
    Ok(())
}

/// The player wears a new item of each of `templates` (`--equip`). Each item
/// goes into the first free slot that its kind belongs in, so a second
/// one-handed weapon goes into the left hand. Returns whether the right hand
/// has one of them.
pub fn wear(world: &mut sim::SimWorld, templates: &[String]) -> Result<bool, String> {
    use sim::inventory::slots;
    if templates.is_empty() {
        return Ok(false);
    }
    let library = world
        .level()
        .scripts()
        .cloned()
        .ok_or("the stage has no scripts")?;
    let mut worn: Vec<(&str, u8)> = Vec::new();
    for template in templates {
        let facts = world
            .script_state()
            .item_facts(library.items(), template)
            .ok_or(format!("{template}: no such item template"))?;
        let free = |slot: &u8| {
            facts.slots & 1 << *slot != 0 && worn.iter().all(|(_, taken)| taken != slot)
        };
        let slot = (slots::RIGHT_WEAPON..=slots::BELT)
            .chain(slots::HEAD..slots::RIGHT_WEAPON)
            .find(free)
            .ok_or(format!("{template}: a character has no free slot for it"))?;
        worn.push((template, slot));
    }
    world.wear_new_items(sim::Seat(0), &worn)?;
    Ok(worn.iter().any(|(_, slot)| *slot == slots::RIGHT_WEAPON))
}

/// The player talks to the first object tagged `tag`, as using it does
/// (`world::scripts::talk_to`): farther than talking range, the player first
/// stands where a use's walk would bring it (`TALK_STAND` short of the
/// object along the walkmesh's route to it, `walked_up`; with no route, on
/// the line from where it stood), facing it; then the object's
/// dialogue hook runs with listen pattern −1 and the player as speaker (the
/// games' handlers clear the owner's actions, then begin its conversation);
/// one with no hook starts its conversation. When `talk` names a
/// conversation (`--dialog`), the object starts that one with the player
/// instead, and its hook does not run. A party banter, `banter.dlg`, is
/// started so, since no object's hook names it. When the player first
/// stands at `from` (`--at`), its distance to the object is measured from
/// there.
///
/// It is a start by hand, as `set_globals` is, made before the first step:
/// a seat's own talk (`Action::Use` with `Verb::Talk`) is refused out of
/// reach, and the walk that brings a player there is the view's, step by
/// step (`sim::target::Walk`), so the player is put there at once (a
/// jump). The use itself is told to the scripts within a step only
/// (`scripts::Used`, cleared as each step's uses begin), hence its rule
/// made here.
pub fn talk_to(world: &mut sim::SimWorld, talk: &Talk, from: Option<Spot>) -> Result<(), String> {
    let Talk { tag, dialog } = talk;
    let snapshot = world.snapshot();
    let me = ObjectId(
        crate::cast::me(&snapshot, sim::Seat(0))
            .ok_or("no player")?
            .0,
    );
    let objects = sim::Instances::in_snapshot(world.level(), &snapshot);
    let (owner, object, there) = snapshot
        .entities
        .iter()
        .find_map(|entity| {
            let object = objects.of_entity(entity)?;
            object
                .tag
                .eq_ignore_ascii_case(tag)
                .then_some((ObjectId(entity.id.0), object, entity))
        })
        .ok_or(format!("{tag}: no such object"))?;
    // Its soles: a character's position is its box's origin, above them.
    let raised = there
        .player
        .map_or(0.0, |_| sim::motion::SOLE_Z * collision::UNIT);
    let there = there.position;
    let here = match from {
        Some(spot) => spot.soles,
        None => snapshot
            .entities
            .iter()
            .find(|entity| entity.id.0 == me.0)
            .map(|entity| entity.position)
            .ok_or("no player")?,
    };
    let hook = match dialog {
        Some(_) => None,
        None => sim::script::Hook::Dialogue.of(object).map(str::to_string),
    };
    let dialog = dialog
        .clone()
        .unwrap_or_else(|| object.conversation.clone());
    let mut state = world.script_state().clone();
    let (dx, dy) = (here[0] - there[0], here[1] - there[1]);
    let apart = dx.hypot(dy);
    if apart > sim::script::CONVERSATION_RANGE {
        let straight = [
            there[0] + dx / apart * TALK_STAND,
            there[1] + dy / apart * TALK_STAND,
            there[2] + raised,
        ];
        // The walk's route starts where the player stands in the snapshot,
        // so a player put elsewhere first (`--at`) takes the straight line.
        let stand = match from {
            Some(_) => straight,
            None => walked_up(
                world,
                &snapshot,
                me,
                [there[0], there[1], there[2] + raised],
            )
            .unwrap_or(straight),
        };
        let (dx, dy) = (stand[0] - there[0], stand[1] - there[1]);
        let facing = (-dy).atan2(-dx).to_degrees();
        state
            .actions
            .entry(me.0)
            .or_default()
            .push(sim::script::actions::Queued {
                action: sim::script::actions::Action::Jump {
                    to: sim::script::actions::Target::Point(stand, facing),
                },
                started_ms: None,
            });
    }
    match hook {
        Some(script) => {
            use sim::script::last;
            state.last.insert((owner.0, last::SPEAKER), me.0);
            let mut pending = sim::script::Pending::new(&script, owner);
            pending.entering = Some(me);
            pending.number = -1;
            pending.asker = Some(me);
            state.pending.push_back(pending);
        }
        None if dialog.is_empty() => return Err(format!("{tag}: has no conversation")),
        None => state.talk.asked.push(sim::script::dialogue::Start {
            owner,
            pc: me,
            asker: ObjectId::INVALID,
            partner: ObjectId::INVALID,
            dialog,
            bark: false,
            cue: None,
            after_talk: None,
        }),
    }
    world.set_script_state(state);
    Ok(())
}

/// The object the player talks to at the start (`--talk`, its tag), and the
/// conversation it then starts in place of its own (`--dialog`).
#[derive(Debug, Clone, PartialEq)]
pub struct Talk {
    pub tag: String,
    pub dialog: Option<String>,
}

/// `--talk`'s tag and `--dialog`'s conversation, as one `Talk`.
pub fn talk(tag: Option<String>, dialog: Option<String>) -> Option<Talk> {
    tag.map(|tag| Talk { tag, dialog })
}

/// Where the player stands at the start (`--at`). The soles are in game
/// space, in metres. The facing is in degrees from +X, turning left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot {
    pub soles: [f32; 3],
    pub facing: f32,
}

/// `X,Y,Z` or `X,Y,Z,FACING` (`--at`). A facing left out is 0.
pub fn parse_at(text: &str) -> Result<Spot, String> {
    let refused = || format!("{text}: X,Y,Z or X,Y,Z,FACING, in metres and degrees");
    let numbers: Vec<f32> = text
        .split(',')
        .map(|part| part.trim().parse::<f32>())
        .collect::<Result<_, _>>()
        .map_err(|_| refused())?;
    let (soles, facing) = match numbers[..] {
        [x, y, z] => ([x, y, z], 0.0),
        [x, y, z, facing] => ([x, y, z], facing),
        _ => return Err(refused()),
    };
    Ok(Spot { soles, facing })
}

/// The player is put at `spot` (`--at`) before the first step. It is a jump
/// queued for the player, which the first step makes, so a recording's
/// start holds it. A stage that is no module, and a spot with no free
/// place at it or near it, are refused, since the jump would not happen.
pub fn place(world: &mut sim::SimWorld, spot: Spot) -> Result<(), String> {
    let [x, y, z] = spot.soles;
    if world.level().module().is_none() {
        return Err("--at: only on a module stage".into());
    }
    if world.jump_landing(spot.soles).is_none() {
        return Err(format!(
            "--at {x},{y},{z}: there is no place to stand there or near it"
        ));
    }
    let snapshot = world.snapshot();
    let me = crate::cast::me(&snapshot, sim::Seat(0)).ok_or("no player")?;
    let mut state = world.script_state().clone();
    state
        .actions
        .entry(me.0)
        .or_default()
        .push(sim::script::actions::Queued {
            action: sim::script::actions::Action::Jump {
                to: sim::script::actions::Target::Point(spot.soles, spot.facing),
            },
            started_ms: None,
        });
    world.set_script_state(state);
    Ok(())
}

/// How far from the object `--talk` stands the player (metres): inside
/// talking range (`CONVERSATION_RANGE`), at arm's length.
const TALK_STAND: f32 = 1.5;

/// Where a use's walk from the player (`me`) toward soles `there` (metres)
/// first comes within `TALK_STAND` of it, along the walkmesh's route
/// (`sim::walk::route`, the doors as they stand): the player's soles there,
/// else none (no route).
fn walked_up(
    world: &sim::SimWorld,
    snapshot: &sim::Snapshot,
    me: ObjectId,
    there: [f32; 3],
) -> Option<[f32; 3]> {
    use sim::motion::SOLE_Z;
    let unit = collision::UNIT;
    let from = snapshot
        .entities
        .iter()
        .find(|e| e.id.0 == me.0)?
        .player?
        .origin;
    let goal = [there[0] / unit, there[1] / unit, there[2] / unit - SOLE_Z];
    let states = door_states(snapshot);
    let corners = sim::walk::route(world.level(), from, goal, &states)?;
    let flat = |a: [f32; 3]| ((a[0] - goal[0]) * unit).hypot((a[1] - goal[1]) * unit);
    let mut last = from;
    for corner in corners {
        let (near, far) = (flat(corner), flat(last));
        if near <= TALK_STAND {
            // The point on this leg TALK_STAND from the goal (the leg's
            // ends straddle it: far outside, near inside).
            let share = if far > near {
                ((far - TALK_STAND) / (far - near)).clamp(0.0, 1.0)
            } else {
                1.0
            };
            let at = sim::math::mad(last, share, sim::math::sub(corner, last));
            return Some([at[0] * unit, at[1] * unit, (at[2] + SOLE_Z) * unit]);
        }
        last = corner;
    }
    None
}

/// Each module object's state in `snapshot` by its index (one the snapshot
/// lacks is out of play, `ObjectState::GONE`): what `sim::walk::route` asks
/// of the doors on the way.
pub fn door_states(snapshot: &sim::Snapshot) -> impl Fn(u32) -> sim::ObjectState + use<> {
    let states: std::collections::BTreeMap<u32, sim::ObjectState> = snapshot
        .entities
        .iter()
        .filter_map(|entity| match (entity.kind, entity.object) {
            (sim::Kind::Object(_, index), Some(object)) => Some((index, object)),
            _ => None,
        })
        .collect();
    move |index: u32| {
        states
            .get(&index)
            .copied()
            .unwrap_or(sim::ObjectState::GONE)
    }
}

/// `NAME=NUMBER`, a script global (`--global`) or a quest's entry
/// (`--quest`).
pub fn parse_global(text: &str) -> Result<(String, i32), String> {
    let (name, value) = text
        .split_once('=')
        .ok_or_else(|| format!("{text}: NAME=NUMBER"))?;
    let value = value
        .trim()
        .parse()
        .map_err(|_| format!("{text}: {value} is not a whole number"))?;
    Ok((name.trim().to_string(), value))
}

/// Sets script globals in `world`'s scripts: `SetGlobalBoolean`'s for
/// those `globalcat.2da` declares boolean (non-zero is TRUE),
/// `SetGlobalNumber`'s for the rest.
pub fn set_globals(world: &mut sim::SimWorld, globals: &[(String, i32)]) {
    if globals.is_empty() {
        return;
    }
    let boolean = |name: &str| {
        world.level().module().is_some_and(|module| {
            module.globals.get(&sim::script::key(name)) == Some(&sim::module::Global::Boolean)
        })
    };
    let mut state = world.script_state().clone();
    for (name, value) in globals {
        if boolean(name) {
            sim::script::set_global(&mut state.booleans, name, *value != 0);
        } else {
            sim::script::set_global(&mut state.numbers, name, *value);
        }
    }
    world.set_script_state(state);
}

/// Sets the entries that quests have reached in the journal, by the quests'
/// tags (`--quest`), as `AddJournalQuestEntry` does.
pub fn set_quests(world: &mut sim::SimWorld, quests: &[(String, i32)]) {
    if quests.is_empty() {
        return;
    }
    let mut state = world.script_state().clone();
    for (tag, entry) in quests {
        state.set_quest(tag, *entry, true);
    }
    world.set_script_state(state);
}

/// Queues scripts of `world`'s module (by resref) to run for the first
/// seat's player at the end of the first step: a story's moment by hand
/// (`CreateObject`'s reinforcements, a companion woken), as `set_globals`
/// sets its state.
pub fn queue_scripts(world: &mut sim::SimWorld, scripts: &[String]) -> Result<(), String> {
    if scripts.is_empty() {
        return Ok(());
    }
    let me = crate::cast::me(&world.snapshot(), sim::Seat(0)).ok_or("no player to run them for")?;
    let library = world.level().scripts().ok_or("the stage has no scripts")?;
    let mut state = world.script_state().clone();
    for script in scripts {
        library
            .program(script)
            .ok_or(format!("{script}: not among the module's scripts"))?;
        state
            .pending
            .push_back(sim::script::Pending::new(script, ObjectId(me.0)));
    }
    world.set_script_state(state);
    Ok(())
}

/// The party of companions made from `templates` (e.g. `p_cand`, two at
/// most), as the story's `AddAvailableNPCByTemplate` and the party
/// selection screen leave it: each available as the `NPC_*` number
/// `npc.2da` gives its template's tag (else the first free), then picked
/// on the screen in the step this takes (`Action::ChooseParty`), which
/// makes each beside the player. A template followed by `@ROW` (e.g.
/// `p_mission@21`) also arms the companion with the gun of that row
/// (`arm`). Without templates, nothing is done and no step taken.
pub fn party(
    world: &mut sim::SimWorld,
    templates: &[String],
    installer: Option<&crate::lifecycle::Installer>,
) -> Result<(), String> {
    if templates.is_empty() {
        return Ok(());
    }
    if templates.len() > 2 {
        return Err("--party: two companions at most".into());
    }
    let library = world
        .level()
        .scripts()
        .ok_or("the stage has no scripts")?
        .clone();
    let numbers = installer.map_or_else(Vec::new, crate::stage::npc_tags);
    let mut state = world.script_state().clone();
    let mut picks = [u8::MAX; 2];
    let mut guns = Vec::new();
    for (entry, pick) in templates.iter().zip(&mut picks) {
        let (template, row) = parse_member(entry)?;
        let template = template.to_ascii_lowercase();
        let tag = library
            .creature(&template)
            .ok_or(format!("--party {template}: no such creature template"))?
            .tag
            .clone();
        let free = |npc: &u8| !state.party.available.contains_key(npc);
        let npc = numbers
            .iter()
            .position(|known| known.eq_ignore_ascii_case(&tag))
            .and_then(|row| u8::try_from(row).ok())
            .filter(free)
            .or_else(|| (0..u8::MAX).find(free))
            .ok_or("--party: no free NPC number")?;
        state.party.available.insert(
            npc,
            sim::script::party::Npc {
                template,
                object: None,
                kept: None,
                template_data: None,
            },
        );
        *pick = npc;
        if let Some(row) = row {
            guns.push((npc, row));
        }
    }
    state.party.selection = Some(sim::script::party::Selection::in_play());
    world.set_script_state(state);
    step_with(world, sim::action::Action::ChooseParty(Some(picks)));
    for (npc, row) in guns {
        arm(world, &library, npc, row)?;
    }
    Ok(())
}

/// A `--party` entry: the template, and the `baseitems.2da` row after an
/// `@` if one follows it (`p_mission@21`).
fn parse_member(entry: &str) -> Result<(&str, Option<u16>), String> {
    match entry.split_once('@') {
        Some((template, row)) => row
            .parse::<u16>()
            .map(|row| (template, Some(row)))
            .map_err(|_| format!("--party {entry}: @ takes a baseitems.2da row")),
        None => Ok((entry, None)),
    }
}

/// Puts the gun of `baseitems.2da` row `row` (`Library::gun_of_row`) in the
/// right hand of the companion with `NPC_*` number `npc`. The party is
/// given the gun, and the companion wears it in a step of its own
/// (`Action::EquipOn`), as the host's equipment screen does.
fn arm(
    world: &mut sim::SimWorld,
    library: &sim::script::Library,
    npc: u8,
    row: u16,
) -> Result<(), String> {
    let template = library
        .gun_of_row(row)
        .ok_or(format!("--party @{row}: no gun of that baseitems.2da row"))?;
    let mut state = world.script_state().clone();
    let who = state
        .party
        .available
        .get(&npc)
        .and_then(|npc| npc.object)
        .ok_or("--party: the companion did not join")?;
    let item = state
        .make_item(library.items(), template, sim::inventory::PARTY, 1, None)
        .ok_or(format!("{template}: no such item template"))?;
    world.set_script_state(state);
    step_with(
        world,
        sim::action::Action::EquipOn {
            who,
            item: item.0,
            slot: sim::inventory::slots::RIGHT_WEAPON,
        },
    );
    Ok(())
}

/// One step of `world` as its authority, with seat 0's `action`.
fn step_with(world: &mut sim::SimWorld, action: sim::action::Action) {
    let mut input = sim::TickInput::default();
    input.act(sim::Seat(0), action);
    let tick = world.snapshot().tick + 1;
    let rate = sim::TickRate::default();
    sim::step(
        world,
        tick,
        &input,
        rate.msec(tick),
        sim::StepReason::Authority,
    );
}

/// A sheet with Jedi Defense at `level` (0 to 3) and nothing else of it.
pub fn with_defence(mut sheet: sim::combat::Sheet, level: usize) -> sim::combat::Sheet {
    for row in sim::combat::sheet::feats::JEDI_DEFENSE {
        sheet.feats.0[usize::from(row / 64)] &= !(1u64 << (row % 64));
    }
    for row in &sim::combat::sheet::feats::JEDI_DEFENSE[..level] {
        sheet.feats.insert(*row);
    }
    sheet
}
