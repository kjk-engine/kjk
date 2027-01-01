//! Shared lossless `ModEventBus` hook trait (`EventHook`) and subscriptions (PR 4.5).
//!
//! Lives in `sim_core` (zero external dependencies beyond `mod_abi`) so `sim`,
//! `wasm_host` (PR 4.5), and `script_host` (PR 4.6) share the exact same
//! cold-event dispatch contract over [`ColdCx`].

use crate::SimId;
use crate::cold_cx::{ColdCx, DeferredModEvent};
use crate::hooks::HookKey;

/// The most events that one mod receives in a tick. Events above it are dropped, and the
/// mod's `Tally` counts them.
pub const MOST_EVENTS_OF_MOD: u32 = 256;

/// The most events that all mods together receive in a tick.
pub const MOST_EVENTS_OF_ALL: u32 = 1_024;

/// The most fuel that the event functions of all mods use in a tick. When it is used up, the
/// rest of the events wait for the next tick. When only some of the mods have heard an event, the
/// others hear it first in the next tick. A call that has begun goes on to its end, so a tick can
/// use more: up to the limit of one call, which is 1,525,000 for a script
/// (`script_host::limits::EVENT_OPS_BUDGET`).
pub const MOST_FUEL_OF_EVENTS: u64 = 400_000;

/// The most events that wait for the next tick because of [`MOST_FUEL_OF_EVENTS`]. More of them
/// are dropped, the latest first.
pub const MOST_WAITING_EVENTS: usize = 1_024;

/// `DeferredModEvent::emitter_mod_index` of the events that the engine sends itself.
pub const ENGINE: u32 = u32::MAX;

/// `DeferredModEvent::emitter_priority` of the engine's events. They come before those of
/// every mod.
pub const ENGINE_PRIORITY: i32 = i32::MIN;

/// The topics of the events that the engine sends. Their payload is text with a fact on each
/// line, such as `tag=bounty_target_taris` (`fact`).
pub mod topics {
    /// The players come into an area. The first actor is the character of the first player
    /// there. The payload has the area's name as `module`.
    pub const MODULE_ENTERED: &str = "module.entered";
    /// A character dies. The first actor is the dead character and the second is its killer.
    /// The payload has the character's tag as `tag`.
    pub const CHARACTER_DIED: &str = "character.died";
    /// A character walks into a trigger. It is the first actor. The payload has the
    /// trigger's tag as `tag`.
    pub const TRIGGER_ENTERED: &str = "trigger.entered";
    /// A player uses a placeable or speaks to a character. The first actor is the character of
    /// the player and the second is the placeable or the other character. The payload has the tag
    /// of the second one as `tag`. A mod can open a screen with it.
    pub const OBJECT_USED: &str = "object.used";
    /// A quest reaches another entry. The payload has its tag as `quest` and the number of
    /// the entry as `stage`.
    pub const QUEST_STAGE: &str = "quest.stage";
    /// A character uses an item. The first actor is the character and the second is the
    /// target. The payload has the name of the item's template as `item`.
    pub const ITEM_USED: &str = "item.used";
    /// A line of a conversation runs a script. The first actor is the speaker. The payload
    /// has the name of the script as `tag`. The script need not exist.
    pub const DIALOG_ACTION: &str = "dialog.action";
    /// A player bought something from a store or sold something to it. The first actor is the
    /// player's character and the second is the store. The payload has the name of the item's
    /// template as `item`, the credits as `price`, and `bought` or `sold` as `kind`.
    pub const BARTER_COMPLETED: &str = "barter.completed";
    /// The players got an item. The payload has the name of its template as `item`, and how
    /// many of it came as `count`.
    pub const ITEM_ACQUIRED: &str = "item.acquired";
    /// An item left the players. The payload has the name of its template as `item`, and how
    /// many of it went as `count`.
    pub const ITEM_REMOVED: &str = "item.removed";
    /// The campaign's clock went forward. The payload has the seconds as `seconds`.
    pub const CLOCK_SKIPPED: &str = "clock.skipped";
    /// A trade that the mod asked for was carried out. The payload has the mod's own number
    /// for the trade as `number`. Only the mod that asked receives it.
    pub const TRADE_ACCEPTED: &str = "trade.accepted";
    /// A trade that the mod asked for was not carried out, and nothing of it happened. The
    /// payload has its number as `number` and one word as `reason`. Only the mod that asked
    /// receives it.
    pub const TRADE_REFUSED: &str = "trade.refused";
    /// A player has a screen of the mod open now. The first actor is the character of the player,
    /// and the second is what the screen is about, such as a terminal. The payload has the name of
    /// the screen as `screen`. Only the mod that has the screen receives this event and the next
    /// three ones, which have the same actors and the same fact.
    pub const SCREEN_OPENED: &str = "screen.opened";
    /// The player does not have the screen open any more.
    pub const SCREEN_CLOSED: &str = "screen.closed";
    /// The screen shows rows of a table that it does not have yet. The payload has the table as
    /// `table`, the number of the first row as `first`, counted from 0, and how many rows as
    /// `rows`. The mod answers with `send_page`.
    pub const SCREEN_PAGE_ASKED: &str = "screen.page.asked";
    /// The player used a button of the screen or chose a row. The payload has the button or the
    /// table as `control`, and the number on the screen as `number`. When a row is chosen, it also
    /// has its table as `table` and its key as `key`.
    pub const SCREEN_PRESSED: &str = "screen.pressed";
    /// Another change that the mod asked for did not happen. The payload has its kind as
    /// `change` and one word as `reason`. Only the mod that asked receives it.
    pub const CHANGE_REFUSED: &str = "change.refused";

    /// The fame or the infamy of somebody with a faction changed. The first actor is the
    /// character when the reputation belongs to one. The payload has `owner` (`character`,
    /// `group`, `faction` or `world`), the number of a group as `group`, the id of a faction that
    /// is the owner as `owner_faction`, the id of the faction that thinks so of the owner as
    /// `faction`, the new numbers as `fame` and `infamy`, the old ones as `old_fame` and
    /// `old_infamy`, and as `reason` the mod that asked for it or `time`.
    pub const FACTION_REPUTATION: &str = "faction.reputation.changed";
    /// The first actor has another rank in a faction. The payload has `faction`, `rank`,
    /// `old_rank` and as `reason` the mod that asked for it.
    pub const FACTION_RANK: &str = "faction.rank.changed";
    /// The first actor joined a faction or left one. The payload has `faction`, `joined` (`true`
    /// or `false`), `rank` and `reason`.
    pub const FACTION_MEMBER: &str = "faction.membership.changed";
    /// Two factions think differently of each other. The payload has `faction_a`, `faction_b`,
    /// `relation`, `old_relation` and `reason`.
    pub const FACTION_RELATION: &str = "faction.relation.changed";
    /// A mod made a faction. The payload has its id as `faction`, its `title` and `reason`.
    pub const FACTION_CREATED: &str = "faction.created";
    /// A faction that a mod had made is gone. The payload has `faction` and `reason`.
    pub const FACTION_REMOVED: &str = "faction.removed";
    /// An agreement such as a duel started. The actors are its sides when they are characters.
    /// The payload has its `kind`, the mod that made it as `by`, that mod's number for it as
    /// `number`, and the sides as `side_a` and `side_b`. A side is `holder:7`, `group:2` or
    /// `faction:my_mod:faction/guild`.
    pub const AGREEMENT_STARTED: &str = "relation.agreement.started";
    /// An agreement ended. It has the facts of `relation.agreement.started`. The `reason` is the
    /// mod that ended it, or one of the words `time`, `distance`, `place`, `health`, `death`,
    /// `surrender` and `faction`. When one side lost, `loser` is `side_a` or `side_b`.
    pub const AGREEMENT_ENDED: &str = "relation.agreement.ended";
    /// A mod wants a duel or a war, and the players of both sides have to accept it first. It has
    /// the facts of `relation.agreement.started`.
    pub const AGREEMENT_ASKED: &str = "relation.agreement.asked";
    /// A duel or a war does not start. It has the facts of `relation.agreement.started`. The
    /// `reason` is `refused` when a player refused it, `time` when somebody did not answer, or
    /// the mod that no longer wants it. The first actor is the player who refused it.
    pub const AGREEMENT_REFUSED: &str = "relation.agreement.refused";
    /// The first actor helped a side of a duel or a war and joined it, or gave up and left it. It
    /// has the facts of `relation.agreement.started`, the side as `side`, which is `side_a` or
    /// `side_b`, and `joined`, which is `true` or `false`. The `reason` is `help` or `surrender`.
    pub const AGREEMENT_HELPER: &str = "relation.agreement.helper";
    /// The first actor is the middle of a safe zone, or no longer. The payload has the radius as
    /// `metres`, which is 0 when the zone is gone, and as `reason` the mod that asked for it.
    pub const SAFE_ZONE_CHANGED: &str = "relation.safe_zone.changed";
    /// The story protects the first actor, or it no longer does. The payload has `protected`
    /// (`true` or `false`) and `reason`.
    pub const PROTECTED_CHANGED: &str = "relation.protected.changed";
    /// The first actor is disguised as a member of a faction, or no longer. The payload has
    /// `faction`, which is left out when the disguise is gone, `disguised` (`true` or `false`)
    /// and `reason`.
    pub const DISGUISE_CHANGED: &str = "faction.disguise.changed";
    /// A faction looks for somebody, or no longer does. The first actor is the character when it
    /// is one. The payload has `owner`, `group` and `owner_faction` as
    /// `faction.reputation.changed`, `faction`, `wanted` (`true` or `false`), `bounty` and
    /// `reason`.
    pub const WANTED_CHANGED: &str = "relation.wanted.changed";
    /// The first actor is in another group of players. The payload has `group`, `old_group` and
    /// `reason`.
    pub const GROUP_CHANGED: &str = "relation.group.changed";
    /// Nobody of a group of players stands any more, and the project's rule for a defeat is
    /// `safe_place` or `script`. The first actor is one of the group. The payload has `group`.
    pub const GROUP_DEFEATED: &str = "relation.group.defeated";

    /// A move of two characters began. The first actor does it and the second one is the other
    /// character. The payload has the mod that asked for it as `mod` and the time that the move
    /// takes as `duration_ms`.
    pub const ACTOR_HELD: &str = "actor.held";
    /// A move of two characters ended. It has the same actors as `actor.held`. The `reason` is
    /// `time`, `mod` when the mod ended it, `damage` when a third character hurt one of the two,
    /// and `partner` when one of them died or left the area.
    pub const ACTOR_RELEASED: &str = "actor.released";
    /// The first actor is unconscious. The second actor is the other character of the move that
    /// held it. The payload has the mod that asked for it as `mod` and the time as `duration_ms`.
    /// The time is `none` when the character does not wake by itself.
    pub const ACTOR_UNCONSCIOUS: &str = "actor.unconscious";
    /// The first actor is awake again. The `reason` is `time`, `damage` or `mod`.
    pub const ACTOR_WOKE: &str = "actor.woke";
    /// A mod had the first actor hide or stop hiding. The payload has the mod as `mod`, and
    /// `enabled` is `true` or `false`.
    pub const ACTOR_STEALTH: &str = "actor.stealth.changed";
    /// The first actor heard a noise that the second one made. The payload has the mod that
    /// asked for the noise as `mod`. `goes` is `true` when the first actor goes to look.
    pub const ACTOR_HEARD: &str = "actor.heard";

    /// Somebody takes a seat of a vehicle. The first actor is the vehicle and the second is the
    /// character. The payload has the vehicle's record as `vehicle` and the name of the seat as
    /// `seat`. A character that changes seats leaves one and enters the other.
    pub const VEHICLE_ENTERED: &str = "vehicle.entered";
    /// Somebody leaves a seat of a vehicle. It has the same actors and facts as
    /// `vehicle.entered`.
    pub const VEHICLE_LEFT: &str = "vehicle.left";
    /// Nobody steers a vehicle any more. The first actor is the vehicle and the second is the
    /// pilot. The payload has the vehicle's record as `vehicle` and why as `reason`. The word is
    /// `left` when the pilot got up, `dead` when the pilot cannot act any more, and
    /// `disconnected` when the pilot's player lost the connection.
    pub const VEHICLE_PILOT_LEFT: &str = "vehicle.pilot_left";
    /// Shots hit a vehicle. All hits of one attacker on one vehicle in a tick are one event. The
    /// first actor is the vehicle that was hit and the second is the vehicle that fired. An
    /// object in space counts as a vehicle here. The
    /// payload has the record of the vehicle as `vehicle`, the points that its shields and its
    /// hull lost as `shield` and `hull`, and the points of damage that the hull had none left
    /// for as `overkill`. The other facts are about the strongest hit: the record of the shot as
    /// `weapon`, the kind of damage as `type`, the character at the gun as `gunner`, the name of
    /// the hardpoint that was hit as `part` with its place in the list as `part_index`, and the
    /// place on the vehicle in centimetres as `x`, `y` and `z`. A fact that there is not is
    /// left out.
    pub const VEHICLE_DAMAGED: &str = "vehicle.damaged";
    /// A vehicle goes out of action. Nobody can steer it any more. It has the same actors and
    /// facts as `vehicle.damaged`. A vehicle that no shot put out of action has only the first
    /// actor and the fact `vehicle`.
    pub const VEHICLE_DISABLED: &str = "vehicle.disabled";
    /// A vehicle breaks up, and it is not there any more. The first actor is the vehicle and the
    /// second is the one that put it out of action. The payload has its record as `vehicle`, and
    /// `wreck` or `empty` as `reason`. An object in space has `space.object.destroyed` instead.
    pub const VEHICLE_DESTROYED: &str = "vehicle.destroyed";
    /// A part of a vehicle works better or worse than before, because of a hit or a repair. The
    /// first actor is the vehicle, and the second is the one whose hit did it. The payload has
    /// the vehicle's record as `vehicle`, the name of the hardpoint as `part`, the record of the
    /// part as `record`, the part's own number as `instance`, and two of the words `working`,
    /// `worn` and `broken` as `was` and `now`.
    pub const VEHICLE_PART_CHANGED: &str = "vehicle.part_changed";
    /// A vehicle is at the place that its AI pilot was sent to (`order_craft` with `hold` or
    /// `go`). The first actor is the vehicle. The payload has its record as `vehicle`.
    pub const VEHICLE_ARRIVED: &str = "vehicle.arrived";
    /// A mod created a vehicle. The first actor is the new vehicle, and the second is the vehicle
    /// or the character near which it appeared. The payload has the record of the new one as
    /// `vehicle`, the id of the mod as `mod` and the mod's own number as `key`.
    pub const VEHICLE_CREATED: &str = "vehicle.created";

    /// The events of vehicles. The engine looks for what happened only when a mod listens to one
    /// of them.
    pub const OF_VEHICLES: [&str; 8] = [
        VEHICLE_ENTERED,
        VEHICLE_LEFT,
        VEHICLE_PILOT_LEFT,
        VEHICLE_DAMAGED,
        VEHICLE_DISABLED,
        VEHICLE_DESTROYED,
        VEHICLE_PART_CHANGED,
        VEHICLE_ARRIVED,
    ];

    /// A ship comes into another part of space or into an area, which is a cell of its own. The
    /// first actor is the ship. The payload has its record as `vehicle`, and the number of the
    /// cell where it was as `from`. The event has the number of the new cell. A journey, a
    /// landing and a meeting with other ships can each move a ship to another cell.
    pub const SPACE_CELL_ENTERED: &str = "space.cell.entered";
    /// A ship leaves a cell. It has the same actor as `space.cell.entered`. The payload has the
    /// record of the ship as `vehicle`, and the number of the cell where it is now as `to`. The
    /// mods hear it only when the old cell is still awake.
    pub const SPACE_CELL_LEFT: &str = "space.cell.left";
    /// A ship sets out on a way through its star system. The first actor is the ship. The
    /// payload has its record as `vehicle`, and `cruise`, `landing` or `launch` as `kind`. A
    /// cruise is a fast flight. The fact `to` is the record of the body or station of a
    /// cruise, or that of the area of a landing. The fact `from` is the record of the area of a
    /// launch. A cruise without a goal has none of the two.
    pub const SPACE_TRAVEL_STARTED: &str = "space.travel.started";
    /// The way through the star system ends. It has the same actor and facts as
    /// `space.travel.started`. The fact `to` is the place where the ship is now. A cruise that
    /// ends far from everything has none.
    pub const SPACE_TRAVEL_ENDED: &str = "space.travel.ended";
    /// A ship charges its jump drive. The first actor is the ship. The payload has its record
    /// as `vehicle`, and that of the body or station where it wants to go as `to`.
    pub const SPACE_JUMP_CHARGING: &str = "space.jump.charging";
    /// The charge ended without a jump. It has the same actor and facts as
    /// `space.jump.charging`.
    pub const SPACE_JUMP_STOPPED: &str = "space.jump.stopped";
    /// A ship jumps. It has the same actor and facts as `space.jump.charging`.
    pub const SPACE_JUMP_ENTERED: &str = "space.jump.entered";
    /// Something pulled a ship out of its jump, between the stars. The first actor is the ship.
    /// The payload has its record as `vehicle`, and that of the lane as `lane` when it was on
    /// one.
    pub const SPACE_JUMP_INTERDICTED: &str = "space.jump.interdicted";
    /// A ship comes out of its jump. It has the same actor and facts as
    /// `space.jump.charging`.
    pub const SPACE_JUMP_EXITED: &str = "space.jump.exited";
    /// The pilot of a ship asks for a port. The first actor is the ship, and the payload has
    /// its record as `vehicle`. The answer comes in the same tick as `space.dock.granted` or
    /// `space.dock.refused`.
    pub const SPACE_DOCK_REQUESTED: &str = "space.dock.requested";
    /// A port took a ship. The first actor is the ship and the second is the one with the port.
    /// The payload has the record of the ship as `vehicle`, that of the other one as `to`, the
    /// name of its port as `port`, and `port` or `beam` as `by`. A beam holds the ship by
    /// force, and nobody asked for it.
    pub const SPACE_DOCK_GRANTED: &str = "space.dock.granted";
    /// No port took the ship. It has the same actor and fact as `space.dock.requested`. The
    /// payload also has a `reason`. The word is `out_of_reach` when no port is near enough that
    /// would take the ship, `badly_placed` when the ship is too fast or does not look at the
    /// port, `no_clearance` when the port is only for members of a faction, and `held` when
    /// another ship holds it by force.
    pub const SPACE_DOCK_REFUSED: &str = "space.dock.refused";
    /// A ship is free from a port. It has the same actors and facts as `space.dock.granted`.
    /// When the other one is gone, only the first actor and `vehicle` are there.
    pub const SPACE_UNDOCKED: &str = "space.undocked";
    /// The tow line of a ship took hold of something. The first actor is the ship and the second is
    /// what it tows now. The payload has the record of the first as `vehicle`, and that of the
    /// second as `to`.
    pub const SPACE_TOW_BEGAN: &str = "space.tow.began";
    /// The tow line let go. It has the same actors and facts as `space.tow.began`. When the other
    /// one is gone, only the first actor and `vehicle` are there. The payload also has a `reason`.
    /// It is `let_go` when the pilot pressed the key, `torn` when the two were too far apart,
    /// `broken` when the part or the ship does not work any more, `gone` when the other one is not
    /// there any more, `manned` when somebody flies it again, and `moved` when one of the two docked,
    /// landed or set out on a way.
    pub const SPACE_TOW_ENDED: &str = "space.tow.ended";
    /// The sensors of a ship found another one. The first actor is the ship with the sensors
    /// and the second is the one that they found. The payload has the record of the first as
    /// `vehicle`, and how much the sensors know as `level`, which is `detected`, `identified`
    /// or `scanned`. From `identified` on the record of the second is there as `contact`. These
    /// three events exist only for ships with a player on board or with a component of a mod.
    pub const SPACE_CONTACT_DETECTED: &str = "space.contact.detected";
    /// A scan of another ship is complete. It has the same actors and facts as
    /// `space.contact.detected`. The payload also has the word `none`, `own`, `dropped` or
    /// `loot` as `cargo`.
    pub const SPACE_CONTACT_SCANNED: &str = "space.contact.scanned";
    /// The sensors lost another ship. It has the same actors as `space.contact.detected`, and
    /// `vehicle` in its payload.
    pub const SPACE_CONTACT_LOST: &str = "space.contact.lost";
    /// A mod created an object in space. The first actor is the new object, and the second is the
    /// vehicle or the character near which it appeared. The payload has the record of the object
    /// as `object`, the id of the mod as `mod` and the mod's own number as `key`.
    pub const SPACE_OBJECT_CREATED: &str = "space.object.created";
    /// A ship uses an object in space. The first actor is the ship and the second is the object.
    /// The payload has the record of the object as `object`, that of the ship as `vehicle`, and
    /// the number of the character who steers the ship as `who`. The fact `by` is `key` when the
    /// pilot pressed the key for it, and `near` when the ship came close to an object that works
    /// by itself. The fact `rescued` is the number of people in the object whom the ship took on
    /// board. It is only there when it took somebody.
    pub const SPACE_OBJECT_INTERACTED: &str = "space.object.interacted";
    /// An object in space is not there any more. The first actor is the object. The payload has
    /// its record as `object`. The fact `reason` is `damage` when somebody destroyed it, `used`
    /// when a ship used it up, and `time` when it stayed for as long as its record says. The
    /// second actor is the ship that did it.
    pub const SPACE_OBJECT_DESTROYED: &str = "space.object.destroyed";
    /// Another second has gone by in the galaxy. It has no actors. The payload has the time of
    /// the galaxy in whole seconds as `seconds`. When the players skip time, the next event
    /// just has a much later time.
    pub const SPACE_ABSTRACT_TICK: &str = "space.abstract.tick";

    /// The events that need a look at the ships at the start and at the end of a tick, beside
    /// those of vehicles.
    pub const OF_DOCKS: [&str; 6] = [
        SPACE_DOCK_REQUESTED,
        SPACE_DOCK_GRANTED,
        SPACE_DOCK_REFUSED,
        SPACE_UNDOCKED,
        SPACE_TOW_BEGAN,
        SPACE_TOW_ENDED,
    ];

    /// The events of objects that need such a look too.
    pub const OF_OBJECTS: [&str; 2] = [SPACE_OBJECT_INTERACTED, SPACE_OBJECT_DESTROYED];

    /// The events of the sensors.
    pub const OF_CONTACTS: [&str; 3] = [
        SPACE_CONTACT_DETECTED,
        SPACE_CONTACT_SCANNED,
        SPACE_CONTACT_LOST,
    ];

    /// The events about the ways of ships, which the universe tells after the tick of its cells.
    pub const OF_JOURNEYS: [&str; 10] = [
        SPACE_CELL_ENTERED,
        SPACE_CELL_LEFT,
        SPACE_TRAVEL_STARTED,
        SPACE_TRAVEL_ENDED,
        SPACE_JUMP_CHARGING,
        SPACE_JUMP_STOPPED,
        SPACE_JUMP_ENTERED,
        SPACE_JUMP_INTERDICTED,
        SPACE_JUMP_EXITED,
        SPACE_ABSTRACT_TICK,
    ];
}

/// Whether the event is an answer of the engine to one mod. Its payload names the mod as
/// `mod`, and no other mod receives it.
pub fn is_answer(event: &DeferredModEvent) -> bool {
    let answers = [
        topics::TRADE_ACCEPTED,
        topics::TRADE_REFUSED,
        topics::CHANGE_REFUSED,
        topics::SCREEN_OPENED,
        topics::SCREEN_CLOSED,
        topics::SCREEN_PAGE_ASKED,
        topics::SCREEN_PRESSED,
    ];
    event.emitter_mod_index == ENGINE && answers.contains(&event.topic.as_str())
}

/// Whether the mod `mod_id` may receive the event.
pub fn is_for(event: &DeferredModEvent, mod_id: &str) -> bool {
    !is_answer(event) || fact(&event.payload, "mod") == Some(mod_id)
}

/// The payload of an event of the engine with these facts, each a name and a value.
pub fn facts(facts: &[(&str, &str)]) -> Vec<u8> {
    let mut out = String::new();
    for (name, value) in facts {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(name);
        out.push('=');
        out.extend(value.chars().map(|c| if c.is_control() { ' ' } else { c }));
    }
    let mut end = out.len().min(crate::cold_cx::MAX_EVENT_PAYLOAD_BYTES);
    while !out.is_char_boundary(end) {
        end -= 1;
    }
    out.truncate(end);
    out.into_bytes()
}

/// The value of the fact `name` in the payload of an event of the engine.
pub fn fact<'a>(payload: &'a [u8], name: &str) -> Option<&'a str> {
    std::str::from_utf8(payload).ok()?.lines().find_map(|line| {
        let (of, value) = line.split_once('=')?;
        (of == name).then_some(value)
    })
}

/// What a filter asks about the actors of an event.
pub trait Actors {
    /// Whether a player plays the entity, or steers it.
    fn is_player(&self, entity: SimId) -> bool;

    /// Whether the entity has the component `component` of the mod `mod_index`.
    fn has_component(&self, mod_index: u32, component: u16, entity: SimId) -> bool;
}

/// Which events a mod wants (`[events.subscribe]`). An event has to pass all of them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EventFilter {
    /// Only events with an actor that a player plays or steers.
    pub with_player: bool,
    /// Only events with an actor that has this component of the mod itself.
    pub with_component: Option<u16>,
    /// Only events that a mod sent, and not those of the engine.
    pub of_mods: bool,
}

impl EventFilter {
    /// Whether the mod `mod_index` wants `event`.
    pub fn wants(&self, mod_index: u32, event: &DeferredModEvent, who: &dyn Actors) -> bool {
        let any =
            |wanted: &dyn Fn(SimId) -> bool| event.actors.iter().flatten().any(|id| wanted(*id));
        !(self.of_mods && event.emitter_mod_index == ENGINE)
            && (!self.with_player || any(&|id| who.is_player(id)))
            && self
                .with_component
                .is_none_or(|component| any(&|id| who.has_component(mod_index, component, id)))
    }
}

/// The topics that one mod subscribes to, each with its filter. The mod has an
/// `EventSubscription` for each of them. An event that several of them let through comes only
/// with the first one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Subscribed(pub Vec<(String, EventFilter)>);

impl Subscribed {
    /// Whether the event comes to the mod `mod_index` with the topic number `nth`.
    pub fn is_with(
        &self,
        nth: usize,
        mod_index: u32,
        event: &DeferredModEvent,
        who: &dyn Actors,
    ) -> bool {
        let first = self.0.iter().position(|(topic, filter)| {
            topic_matches(topic, &event.topic) && filter.wants(mod_index, event, who)
        });
        first == Some(nth)
    }
}

/// How many events a mod received, since the world was made.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tally {
    /// Events that the mod handled.
    pub received: u64,
    /// Events that were dropped because of a limit.
    pub dropped: u64,
    /// Events whose handler failed. Everything that such a handler did was undone.
    pub faults: u64,
    /// What the last failed handler said.
    pub last_fault: Option<String>,
}

/// Authority-only cold event subscriber invoked during `Stage::ModEvents`
/// inside an atomic [`ColdCx`] savepoint.
///
/// Implemented by native test hooks, ABI v6 WASM `kjk_on_event` guests (PR 4.5),
/// and Tier-2 Rhai cold event scripts (PR 4.6).
pub trait EventHook: Send + Sync {
    fn on_event(
        &self,
        event: &DeferredModEvent,
        wave: u16,
        cx: &mut ColdCx<'_>,
    ) -> Result<(), String>;

    /// Whether the mod `mod_index` wants this event. The host asks before it calls
    /// `on_event`, and an event that nobody wants does not count toward a limit.
    fn wants(&self, _mod_index: u32, _event: &DeferredModEvent, _who: &dyn Actors) -> bool {
        true
    }
}

impl<F> EventHook for F
where
    F: Fn(&DeferredModEvent, u16, &mut ColdCx<'_>) -> Result<(), String> + Send + Sync,
{
    fn on_event(
        &self,
        event: &DeferredModEvent,
        wave: u16,
        cx: &mut ColdCx<'_>,
    ) -> Result<(), String> {
        self(event, wave, cx)
    }
}

/// One registered subscriber on `ModEventBus`, ordered by [`HookKey`].
pub struct EventSubscription {
    pub key: HookKey,
    pub mod_id: String,
    /// Exact topic or wildcard prefix ending in `"*"` (e.g. `"bounty.*"` or `"*"`).
    pub topic_filter: String,
    pub hook: Box<dyn EventHook>,
}

/// Returns whether `topic` matches `filter` (`"*"`, `"prefix.*"`, or exact match).
pub fn topic_matches(filter: &str, topic: &str) -> bool {
    if filter == "*" {
        return true;
    }
    if let Some(prefix) = filter.strip_suffix('*') {
        return topic.starts_with(prefix);
    }
    filter == topic
}
