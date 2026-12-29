//! Checks of what mods do with a campaign: tables, systems at a fixed rate, trades, purses,
//! prices and the clock. The mods here are native code, so that the checks need neither the
//! script engine nor the WASM host.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sim_core::campaign::{
    Approval, Belonging, ClockRule, Good, Leg, Owner, PurseId, Request, SessionRules, Trade,
    TradeApprover, Whereabouts, credits,
};
use sim_core::cold_cx::{ColdCx, DeferredModEvent, KvNamespaceSpec, KvSync, KvValue};
use sim_core::events::{EventSubscription, fact, topics};
use sim_core::faction::{Agreement, AgreementKind, Ends, FactionRequest, Membership, Regard};
use sim_core::hooks::{ComponentDescriptor, ComponentSize, ComponentSync, HookKey};
use sim_core::prices::{PriceAsk, PriceHook, PriceRow, PriceSource};
use sim_core::services::{self, NativeService, RpcRequest, Services};
use sim_core::systems::{
    self, Cadence, Called, Cursor, MOST_FUEL_OF_CALL, MOST_FUEL_OF_TICK, System, SystemHook,
    SystemTally, Work,
};
use sim_core::tables::{KeyKind, RowSize, TableSpec, Tables};
use sim_core::{CellId, InternId, SimId, SimRng, UniverseId};
use sim_world::factions::{self as allegiances, Allegiance, Allegiances, FIRST_LABEL};
use sim_world::native_hooks::{PlayersRule, Strangers};

use super::SimWorld;
use crate::action::{Action, Verb};
use crate::combat::Relation;
use crate::combat::sheet::factions;
use crate::hooks::{Hooks, ModHooks};
use crate::input::{Command, Seat};
use crate::inventory::{Catalog, ItemFacts, PARTY, Terms};
use crate::module::{Adjustments, ObjectData, ObjectKind, Placement, Repute, Side, relation};
use crate::notice::Notice;
use crate::probe::{Checks, check};
use crate::script::Pending;
use crate::script::factions::{decode_allegiances, encode_allegiances};
use crate::script::mods::{HELD, refusals};
use crate::wire::{Reader, Writer};
use crate::{CellFrame, Level, Snapshot, StepReason, TickInput, Universe, WorldConfig};

pub fn probes() -> Checks {
    vec![
        ("tables keep their rows in order", tables()),
        ("two cells change one table", merged_tables()),
        ("systems run at their rates", rates()),
        ("work that goes on", long_work()),
        ("too much work waits", crowded()),
        ("trades of mods", trades()),
        ("a project approves trades", approved_trades()),
        ("a database that answers late", late_answers()),
        ("a purse that has no room", full_purse()),
        ("one purse and six purses", purses()),
        (
            "purses in an area without scripts",
            purses_without_scripts(),
        ),
        ("items and experience of each player", own_things()),
        ("who can take money from a faction", purse_ranks()),
        ("owners by their permanent numbers", permanent_owners()),
        ("prices of mods", prices()),
        ("events of items and shops", item_events()),
        ("events of used things", used_things()),
        ("creatures and quests of mods", encounters()),
        ("time goes forward", skipped()),
        ("players in two areas", two_areas()),
        ("a trade that ends in another area", late_in_another_area()),
        ("components in two areas", far_components()),
        ("a trade with a store that is away", store_away()),
        ("the money of a removed faction", removed_faction()),
        ("whom a faction looks for", looked_for()),
        ("agreements between two areas", far_agreements()),
        ("a crate decides who fights whom", players_by_a_crate()),
        ("mods for one area", one_area()),
        ("hooks of a crate in native code", native_crate()),
        ("services and old saves of crates", native_services()),
        ("changes of synced components", synced_changes()),
        ("a save with large tables", large_tables()),
        ("the time of a tick with 1,024 events", event_time()),
        ("the newest agreement decides", newest_agreement()),
        ("the time to know a friend from an enemy", relation_time()),
    ]
}

/// The routines that the requests of mods use.
const CATALOG: &str = r#"
// 0
void AddJournalQuestEntry(string szPlotID, int nState, int bAllowOverrideHigher=FALSE);
// 1
void DestroyObject(object oDestroy, float fDelay=0.0f, int bNoFade = FALSE, float fDelayUntilFade = 0.0f);
"#;
pub(super) const TICK_MS: u32 = 8;
pub const MOD: &str = "probe.trader";
const STORE: &str = "shop";
/// What a blade is worth.
const BLADE: u32 = 100;

pub(super) fn catalog() -> Catalog {
    let item = |template: &str, cost, stacking| ItemFacts {
        cost,
        stacking,
        ..ItemFacts::plain(template)
    };
    Catalog::new([
        item("blade", BLADE, 1),
        item("medpac", 10, 10),
        // The one that the sample Dynamic Economy sells.
        item("g_i_medeqpmnt01", 20, 10),
        item("gem", 40, 100),
        ItemFacts {
            base_item: crate::inventory::CREDITS,
            ..item("coins", 1, 50_000)
        },
    ])
}

/// The proving ground with a store beside the entry.
fn shop() -> Result<Level, String> {
    let creature = ObjectData {
        sheet: Some(crate::combat::Sheet::dev_soldier()),
        template: "thug".to_string(),
        ..ObjectData::bare(ObjectKind::Creature, "thug", [0.0; 3])
    };
    let creature = (creature.template.clone(), Arc::new(creature));
    let library = crate::probe::library(CATALOG, [] as [(&str, _); 0])
        .with_items(catalog())
        .with_creatures([creature].into_iter().collect());
    Ok(shop_without_scripts()?.with_scripts(library))
}

/// The same area without scripts, items and creatures, as a space port of a server is.
fn shop_without_scripts() -> Result<Level, String> {
    let ground = crate::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
    let at = data.entry.position;
    data.placements.push(Placement::Own(ObjectData {
        template: STORE.to_string(),
        ..ObjectData::bare(ObjectKind::Store, STORE, [at[0] + 2.0, at[1], at[2]])
    }));
    Ok(ground.with_module(data).with_stage_plugins(Vec::new()))
}

/// What the check and its mod tell each other.
#[derive(Default)]
struct Desk {
    /// What the mod asks for in its next run.
    asks: Mutex<Vec<Request>>,
    /// The events that it heard: the topic and the facts.
    heard: Mutex<Vec<(String, String)>>,
    /// The seconds of the time skips that it heard of.
    skips: Mutex<Vec<u32>>,
    /// The characters and things that it looks for, by their tag, and what it found of each.
    looks: Mutex<Vec<(String, Vec<Whereabouts>)>>,
    /// What the mod does in its next run. An error is one of the whole run.
    deeds: Mutex<Vec<Deed>>,
}

type Deed = Box<dyn FnOnce(&mut ColdCx<'_>) -> Result<(), String> + Send>;

impl Desk {
    fn ask(&self, request: Request) {
        self.asks.lock().expect("no check panicked").push(request);
    }

    fn heard(&self) -> Vec<(String, String)> {
        std::mem::take(&mut self.heard.lock().expect("no check panicked"))
    }
}

/// The mod's system.
struct Asker(Arc<Desk>);

impl SystemHook for Asker {
    fn run(&self, work: Work, _: Cursor, _: u64, cx: &mut ColdCx<'_>) -> Called {
        if let Work::Skip { seconds } = work {
            self.0
                .skips
                .lock()
                .expect("no check panicked")
                .push(seconds);
        }
        for (tag, found) in &mut *self.0.looks.lock().expect("no check panicked") {
            let campaign = cx.campaign().expect("a system can read the campaign");
            let all = (0..).map_while(|nth| campaign.find(tag, nth));
            *found = all.filter_map(|id| campaign.whereabouts(id)).collect();
        }
        let asks = std::mem::take(&mut *self.0.asks.lock().expect("no check panicked"));
        let deeds = std::mem::take(&mut *self.0.deeds.lock().expect("no check panicked"));
        let done = asks.into_iter().try_for_each(|request| cx.request(request));
        let done = done.and_then(|()| deeds.into_iter().try_for_each(|deed| deed(cx)));
        Called {
            fuel: 1_000,
            more: done.map(|()| None),
        }
    }
}

type MakesHooks = Arc<dyn Fn() -> Hooks + Send + Sync>;

/// A profile whose hooks a check makes.
struct Profile(MakesHooks);

impl ModHooks for Profile {
    fn hooks(&self) -> Hooks {
        (self.0)()
    }

    fn digest(&self) -> [u8; 32] {
        [0x5A; 32]
    }
}

/// The hooks of the mod that asks for what the desk has and writes down what it hears.
fn asking(desk: &Arc<Desk>, session: SessionRules) -> Hooks {
    let mut hooks = Hooks::default();
    hooks.mod_ids.insert(0, MOD.to_string());
    hooks.session = session;
    hooks.systems.push(System {
        mod_index: 0,
        mod_id: MOD.to_string(),
        cadence: Cadence::EveryTick,
        run_in_dialogue: true,
        on_time_advance: true,
        hook: Arc::new(Asker(Arc::clone(desk))),
    });
    let ears = Arc::clone(desk);
    hooks.event_hooks.push(EventSubscription {
        key: HookKey {
            priority: 0,
            mod_index: 0,
            entry: 0,
        },
        mod_id: MOD.to_string(),
        topic_filter: "*".to_string(),
        hook: Box::new(
            move |event: &DeferredModEvent, _: u16, _: &mut ColdCx<'_>| {
                let facts = String::from_utf8_lossy(&event.payload)
                    .trim()
                    .replace('\n', " ");
                let mut heard = ears.heard.lock().expect("no check panicked");
                heard.push((event.topic.clone(), facts));
                Ok(())
            },
        ),
    });
    hooks
}

/// A game with a shop and some players. The checks of the session layer use it too.
pub struct Game {
    pub world: SimWorld,
    level: Level,
    desk: Arc<Desk>,
    pub tick: u64,
    seats: u8,
    pub players: Vec<SimId>,
    pub store: SimId,
    pub last: Snapshot,
    told: Vec<(Seat, Notice)>,
}

impl Game {
    fn new(seats: u8, session: SessionRules) -> Result<Self, String> {
        let desk = Arc::new(Desk::default());
        let of = Arc::clone(&desk);
        Self::with(seats, desk, Arc::new(move || asking(&of, session)))
    }

    fn with(seats: u8, desk: Arc<Desk>, hooks: MakesHooks) -> Result<Self, String> {
        Self::of_mods(seats, desk, Arc::new(Profile(hooks)))
    }

    /// A game with the mods of a profile.
    pub fn with_mods(seats: u8, mods: Arc<dyn ModHooks>) -> Result<Self, String> {
        Self::of_mods(seats, Arc::default(), mods)
    }

    /// [`Self::asking`] with hooks that `change` adds something to.
    pub fn hooked(
        seats: u8,
        change: impl Fn(&mut Hooks) + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let desk = Arc::new(Desk::default());
        let of = Arc::clone(&desk);
        let hooks = move || {
            let mut hooks = asking(&of, SessionRules::default());
            change(&mut hooks);
            hooks
        };
        Self::with(seats, desk, Arc::new(hooks))
    }

    /// [`Self::with_mods`] in a level that `on` changes before the game begins.
    pub fn with_mods_on(
        seats: u8,
        mods: Arc<dyn ModHooks>,
        on: impl FnOnce(Level) -> Level,
    ) -> Result<Self, String> {
        let config = WorldConfig {
            seats,
            ..WorldConfig::one_seat()
        };
        Self::with_mods_in(config, mods, on)
    }

    /// [`Self::with_mods_on`] in a world with this configuration.
    pub fn with_mods_in(
        config: WorldConfig,
        mods: Arc<dyn ModHooks>,
        on: impl FnOnce(Level) -> Level,
    ) -> Result<Self, String> {
        Self::of_level(config, Arc::default(), on(shop()?.with_mods(Some(mods))))
    }

    fn of_mods(seats: u8, desk: Arc<Desk>, mods: Arc<dyn ModHooks>) -> Result<Self, String> {
        let config = WorldConfig {
            seats,
            ..WorldConfig::one_seat()
        };
        Self::of_level(config, desk, shop()?.with_mods(Some(mods)))
    }

    /// A game whose mod is the check itself. The check asks for changes ([`Self::ask`]) and
    /// reads what the mod heard ([`Self::heard`]). `on` changes the level before the game begins.
    pub fn asking(
        config: WorldConfig,
        session: SessionRules,
        on: impl FnOnce(Level) -> Level,
    ) -> Result<Self, String> {
        let desk = Arc::new(Desk::default());
        let of = Arc::clone(&desk);
        let hooks: MakesHooks = Arc::new(move || asking(&of, session));
        let level = on(shop()?).with_mods(Some(Arc::new(Profile(hooks))));
        Self::of_level(config, desk, level)
    }

    fn of_level(config: WorldConfig, desk: Arc<Desk>, level: Level) -> Result<Self, String> {
        let seats = config.seats;
        let mut world = SimWorld::new(config, level.clone()).map_err(|why| why.to_string())?;
        let mut state = world.script_state().clone();
        state.gold = 1_000;
        world.set_script_state(state);
        let mut game = Self {
            last: world.snapshot(),
            world,
            level,
            desk,
            tick: 0,
            seats,
            players: Vec::new(),
            store: SimId(0),
            told: Vec::new(),
        };
        game.step([]);
        let objects = crate::Instances::in_snapshot(game.world.level(), &game.last);
        let is_store = |entity: &&crate::EntityState| {
            let data = objects.of_entity(entity);
            data.is_some_and(|data| data.tag == STORE)
        };
        let entities = &game.last.entities;
        game.store = entities
            .iter()
            .find(is_store)
            .ok_or("there is no store")?
            .id;
        game.players = (0..seats)
            .filter_map(|seat| Some(game.last.body(Seat(seat))?.id))
            .collect();
        if game.players.len() != usize::from(seats) {
            return Err(format!(
                "only {} of {seats} players are there",
                game.players.len()
            ));
        }
        // The mod heard that the players came.
        game.desk.heard();
        Ok(game)
    }

    /// How the character `a` stands to the character `b`, as the game of every player works it out.
    pub fn relation(&self, a: SimId, b: SimId) -> Option<Relation> {
        let side = |who: SimId| {
            let body = self.last.get(who)?;
            let faction = body.fighter.as_ref().and_then(|fighter| fighter.faction);
            let of_sheet = body.sheet.as_ref().map(|sheet| sheet.faction);
            Some(Side {
                id: who.0,
                faction: faction.or(of_sheet).unwrap_or(factions::NEUTRAL),
                party: crate::party_member(body),
            })
        };
        let standing = self.last.standings(self.world.level().module()?);
        Some(relation(Some(standing), side(a)?, side(b)?))
    }

    /// The mod of [`Self::asking`] asks for this in its next run.
    pub fn ask(&self, request: Request) {
        self.desk.ask(request);
    }

    /// The events that the mod of [`Self::asking`] heard since the last call: the topic and the
    /// facts of each.
    pub fn heard(&self) -> Vec<(String, String)> {
        self.desk.heard()
    }

    /// What the players were told since the last call, with their seats.
    pub fn told(&mut self) -> Vec<(Seat, Notice)> {
        std::mem::take(&mut self.told)
    }

    pub fn step<const N: usize>(&mut self, actions: [(u8, Action); N]) {
        self.step_with(actions, |_| Command::default());
    }

    /// A step in which the player of each seat gives the command that `command` says.
    pub fn step_with<const N: usize>(
        &mut self,
        actions: [(u8, Action); N],
        command: impl Fn(u8) -> Command,
    ) {
        self.tick += 1;
        let mut input = TickInput::default();
        for seat in 0..self.seats {
            input.insert(Seat(seat), command(seat));
        }
        for (seat, action) in actions {
            input.act(Seat(seat), action);
        }
        let reason = StepReason::Authority;
        self.last = crate::step(&mut self.world, self.tick, &input, TICK_MS, reason);
        self.told.extend(self.world.take_notices());
    }

    /// A step in which only the players of `seats` give a command. The others are away.
    pub fn step_of(&mut self, seats: &[u8]) {
        self.tick += 1;
        let mut input = TickInput::default();
        for seat in seats {
            input.insert(Seat(*seat), Command::default());
        }
        let reason = StepReason::Authority;
        self.last = crate::step(&mut self.world, self.tick, &input, TICK_MS, reason);
        self.told.extend(self.world.take_notices());
    }

    /// A step with actions of the host.
    fn act(&mut self, actions: Vec<Action>) {
        self.tick += 1;
        let mut input = TickInput::default();
        for seat in 0..self.seats {
            input.insert(Seat(seat), Command::default());
        }
        for action in actions {
            input.act(Seat(0), action);
        }
        let reason = StepReason::Authority;
        self.last = crate::step(&mut self.world, self.tick, &input, TICK_MS, reason);
        self.told.extend(self.world.take_notices());
    }

    pub fn steps(&mut self, count: u32) {
        for _ in 0..count {
            self.step([]);
        }
    }

    /// Sends an event of the engine with these facts and actors, and goes on for one tick.
    pub fn tell(&mut self, topic: &str, facts: &[(&str, &str)], actors: [Option<SimId>; 2]) {
        let tick = self.tick;
        let events = self.world.deferred_mod_events_mut();
        let sequence = events.len() as u32;
        events.push(DeferredModEvent {
            emitter_mod_index: sim_core::events::ENGINE,
            emitter_priority: sim_core::events::ENGINE_PRIORITY,
            sequence,
            tick,
            cell: CellId::ROOT,
            actors,
            topic: topic.to_string(),
            payload: sim_core::events::facts(facts),
        });
        self.step([]);
    }

    /// The character opens the store, which asks 110% and pays 50% of what an item is worth.
    pub fn open_store(&mut self, player: SimId) {
        let mut state = self.world.script_state().clone();
        let terms = Terms {
            markup: 110,
            markdown: 50,
            sells: true,
            buys: true,
        };
        state.open_trade(player.0, self.store.0, terms, (0, 0));
        self.world.set_script_state(state);
    }

    /// The bytes of the newest state that other players receive.
    pub fn bytes_for_others(&self) -> usize {
        let parts = self.last.split();
        let shared = parts.shared().into_iter().map(|part| part.len());
        parts.state(true).len() + shared.sum::<usize>()
    }

    /// Puts items into the hands of a holder.
    pub fn give(
        &mut self,
        holder: u32,
        template: &str,
        count: u16,
        endless: bool,
    ) -> Result<u32, String> {
        let mut state = self.world.script_state().clone();
        let made = state.make_item(&catalog(), template, holder, count, None);
        let id = made.ok_or(format!("no {template}"))?.0;
        if endless && let Some(mut item) = state.items.get_mut(&id) {
            item.infinite = true;
        }
        self.world.set_script_state(state);
        Ok(id)
    }

    /// How many of an item a holder has.
    pub fn count(&self, holder: u32, template: &str) -> u32 {
        let state = self.world.script_state();
        let held = state.items.held_by(holder);
        held.filter(|(_, item)| item.template == template)
            .map(|(_, item)| u32::from(item.stack.max(1)))
            .sum()
    }

    pub fn money(&self, owner: Owner) -> i64 {
        self.world.script_state().money(PurseId::credits_of(owner))
    }

    /// The credits that the player can spend.
    pub fn credits(&self, seat: u8) -> i32 {
        self.last.goods.credits(Seat(seat))
    }

    /// Gives a character credits of its own, or the party when it has none of its own.
    pub fn fund(&mut self, player: SimId, amount: i64) {
        let mut state = self.world.script_state().clone();
        let owner = match state.payer(player.0) {
            PARTY => Owner::Group(0),
            own => Owner::Holder(SimId(own)),
        };
        state.add_money(PurseId::credits_of(owner), amount);
        self.world.set_script_state(state);
    }

    /// The game goes on from a save of this moment.
    pub fn reload(&mut self) -> Result<(), String> {
        let save = self.saved()?;
        self.world = (save.world_as_saved(self.level.clone())).map_err(|why| why.to_string())?;
        Ok(())
    }

    /// The save of this game is loaded for `seats` players, as a host loads it.
    pub fn hosted_for(&mut self, seats: u8) -> Result<(), String> {
        let save = self.saved()?;
        (self.world, self.seats) = (save.world(&self.level, seats, None)?, seats);
        Ok(())
    }

    pub fn saved(&self) -> Result<crate::Save, String> {
        let save = crate::Save {
            hz: crate::TICK_HZ,
            level: self.world.level().id(),
            snapshot: self.last.clone(),
            script: self.world.script_state().clone(),
            stances: self.world.stance_ids(),
            power_labels: self.world.power_labels(),
            feat_labels: self.world.feat_labels(),
            mods: self.world.saved_mods(),
        };
        crate::Save::decode(&save.encode()).map_err(|why| why.to_string())
    }
}

fn money(from: Option<Owner>, to: Option<Owner>, amount: u32) -> Leg {
    let good = Good::Money {
        currency: credits(),
        amount,
    };
    Leg { from, to, good }
}

fn items(from: Option<Owner>, to: Option<Owner>, template: &str, count: u16) -> Leg {
    let template = template.to_string();
    let good = Good::Items { template, count };
    Leg { from, to, good }
}

fn spec(mod_id: &str, name: &str, key: KeyKind, value: RowSize, max_rows: u32) -> TableSpec {
    TableSpec {
        mod_id: mod_id.to_string(),
        name: name.to_string(),
        key,
        value,
        max_rows,
    }
}

fn blake(bytes: &[u8]) -> [u8; 32] {
    *blake3::hash(bytes).as_bytes()
}

/// A table against a plain map: random rows come, change and go.
fn tables() -> Result<String, String> {
    let specs = [spec("a", "rows", KeyKind::U64, RowSize::Most(40), 4_000)];
    sim_core::tables::check_specs(&specs)?;
    let mut tables = Tables::declared(&Tables::default(), &specs);
    let mut model: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();
    let mut rng = SimRng::new(7, 1);
    let (mut full, mut removed) = (0, 0);
    for _ in 0..40_000 {
        let key = u64::from(rng.below(6_000)).to_be_bytes().to_vec();
        if rng.below(4) == 0 {
            let was = tables.remove(0, &key).map_err(|why| format!("{why:?}"))?;
            if was != model.remove(&key).is_some() {
                return Err(format!("removing {key:?} said {was}"));
            }
            removed += u32::from(was);
            continue;
        }
        let value: Vec<u8> = (0..rng.below(41)).map(|_| rng.below(256) as u8).collect();
        match tables.set(0, &key, &value) {
            Ok(()) => drop(model.insert(key, value)),
            Err(sim_core::tables::TableError::Full) if model.len() == 4_000 => full += 1,
            Err(why) => return Err(format!("a row of {} bytes: {why:?}", value.len())),
        }
    }
    let table = tables.table(0).ok_or("no table")?;
    let same = table
        .from(&[])
        .eq(model.iter().map(|(key, value)| (&**key, &**value)));
    let middle = 3_000_u64.to_be_bytes();
    let from = model.range(middle.to_vec()..);
    let scans = (table.from(&middle)).eq(from.map(|(key, value)| (&**key, &**value)));
    let mut bytes = Vec::new();
    table.encode(&mut bytes);
    let read =
        sim_core::tables::Table::decode("a", "rows", &bytes).ok_or("it does not read back")?;
    let digest = table.digest(blake);
    let is_too_long =
        tables.set(0, &middle, &[0; 41]).is_err() && tables.set(0, &[1; 4], &[]).is_err();
    let table = tables.table(0).ok_or("no table")?;
    // How long a lookup and a scan of 64 rows take.
    let begun = Instant::now();
    let mut found = 0_u64;
    for key in 0..6_000_u64 {
        found += u64::from(table.get(&key.to_be_bytes()).is_some());
    }
    let lookup = begun.elapsed().as_secs_f64() * 1e6 / 6_000.0;
    let begun = Instant::now();
    for key in 0..1_000_u64 {
        found += table.from(&key.to_be_bytes()).take(64).count() as u64;
    }
    let scan = begun.elapsed().as_secs_f64() * 1e6 / 1_000.0;
    check(
        same && scans
            && is_too_long
            && table.len() as usize == model.len()
            && read.digest(blake) == digest
            && found > 0
            && lookup < 20.0
            && scan < 20.0,
        format!(
            "{} rows in {} pages are the same as in a map after 40,000 changes ({removed} removed, {full} refused by the full table). A lookup took less than 20 µs, and so did a scan of 64 rows.",
            table.len(),
            table.pages()
        ),
    )
}

/// Two cells change different rows of one table in one tick, and both changes stay.
fn merged_tables() -> Result<String, String> {
    let specs = [spec(
        "a",
        "rows",
        KeyKind::Text(16),
        RowSize::Fixed(4),
        3_000,
    )];
    let mut base = Tables::declared(&Tables::default(), &specs);
    let set = |tables: &mut Tables, row: u32, value: u32| {
        let key = format!("row{row:05}");
        let done = tables.set(0, key.as_bytes(), &value.to_le_bytes());
        done.map_err(|why| format!("{why:?}"))
    };
    for row in 0..2_000 {
        set(&mut base, row, row)?;
    }
    let (mut one, mut two) = (base.clone(), base.clone());
    for row in (0..2_000).step_by(2) {
        set(&mut one, row, 7)?;
        set(&mut two, row + 1, 9)?;
    }
    set(&mut one, 2_500, 1)?;
    two.remove(0, b"row00003")
        .map_err(|why| format!("{why:?}"))?;
    let mut merged = base.clone();
    merged.merge(&base, &one);
    merged.merge(&base, &two);
    let table = merged.table(0).ok_or("no table")?;
    let value = |row: u32| {
        let value = table.get(format!("row{row:05}").as_bytes())?;
        Some(u32::from_le_bytes(value.try_into().ok()?))
    };
    let is_right = (0..2_000).all(|row| match row {
        3 => value(row).is_none(),
        row => value(row) == Some(if row % 2 == 0 { 7 } else { 9 }),
    });
    let changed = Tables::changed_rows(&base, &one).len();
    check(
        is_right && value(2_500) == Some(1) && table.len() == 2_000 && changed == 1_001,
        format!(
            "{} rows after both cells, and {changed} changed rows in the first",
            table.len()
        ),
    )
}

/// A system that counts its runs. A job takes `calls` calls.
struct Counter {
    calls: u32,
    fuel: u64,
}

impl SystemHook for Counter {
    fn run(&self, work: Work, cursor: Cursor, _: u64, cx: &mut ColdCx<'_>) -> Called {
        let at = u32::from_le_bytes([cursor[0], cursor[1], cursor[2], cursor[3]]) + 1;
        let key = match work {
            Work::Period => "calls",
            Work::Skip { .. } => "skip.calls",
        };
        let was = match cx.kv_get(KvSync::AuthorityOnly, key) {
            Some(KvValue::Int(was)) => *was,
            _ => 0,
        };
        let _ = cx.kv_set(KvSync::AuthorityOnly, key, KvValue::Int(was + 1));
        let mut next = Cursor::default();
        next[..4].copy_from_slice(&at.to_le_bytes());
        let is_done = at >= self.calls;
        if is_done {
            let _ = cx.kv_set(KvSync::AuthorityOnly, "last", KvValue::Int(i64::from(at)));
        }
        Called {
            fuel: self.fuel,
            more: Ok((!is_done).then_some(next)),
        }
    }
}

fn system(index: u32, cadence: Cadence, calls: u32, fuel: u64) -> System {
    System {
        mod_index: index,
        mod_id: format!("probe.s{index:02}"),
        cadence,
        run_in_dialogue: false,
        on_time_advance: true,
        hook: Arc::new(Counter { calls, fuel }),
    }
}

/// A game in which only systems run.
fn working(of: impl Fn() -> Vec<System> + Send + Sync + 'static) -> Result<Game, String> {
    let hooks = move || {
        let mut hooks = Hooks {
            systems: of(),
            ..Hooks::default()
        };
        for system in &hooks.systems {
            hooks
                .mod_ids
                .insert(system.mod_index, system.mod_id.clone());
            hooks.kv_specs.push(KvNamespaceSpec {
                mod_id: system.mod_id.clone(),
                max_keys: 8,
                max_bytes: 256,
                all_peers_max_bytes: 0,
                exported_prefixes: Vec::new(),
                schema_version: 0,
            });
        }
        hooks
    };
    Game::with(1, Arc::new(Desk::default()), Arc::new(hooks))
}

impl Game {
    fn number(&self, index: u32, key: &str) -> i64 {
        let kv = self.world.mod_kv();
        match kv.get(&format!("probe.s{index:02}"), KvSync::AuthorityOnly, key) {
            Some(KvValue::Int(value)) => *value,
            _ => 0,
        }
    }

    fn tally(&self, index: u32) -> SystemTally {
        let costs = self.world.mod_costs();
        let cost = costs.into_iter().find(|cost| cost.mod_index == index);
        cost.map(|cost| cost.system)
            .unwrap_or_else(SystemTally::default)
    }
}

/// Six systems for two minutes, with a save in the middle.
fn rates() -> Result<String, String> {
    let of = || {
        let cadences = Cadence::ALL.into_iter().zip(0..);
        cadences
            .map(|(cadence, index)| system(index, cadence, 1, 1_000))
            .collect()
    };
    #[allow(clippy::type_complexity)]
    let run = |is_reloaded: bool| -> Result<(Vec<(&str, i64)>, crate::SnapshotHash), String> {
        let mut game = working(of)?;
        game.steps(7_000);
        if is_reloaded {
            game.reload()?;
        }
        game.steps(7_999);
        let cadences = Cadence::ALL.into_iter().zip(0..);
        let counts = cadences.map(|(cadence, index)| (cadence.name(), game.number(index, "calls")));
        Ok((counts.collect(), game.last.authority_hash()))
    };
    let (counts, hash) = run(false)?;
    let again = run(true)?;
    let wanted = [
        ("every_tick", 15_000),
        ("hz25", 3_000),
        ("hz5", 600),
        ("hz1", 120),
        ("minute", 2),
        ("event_only", 0),
    ];
    let count = |name: &&str| {
        counts
            .iter()
            .find(|(of, _)| *of == *name)
            .map(|(_, count)| *count)
    };
    check(
        wanted.iter().all(|(name, of)| count(name) == Some(*of)) && again == (counts.clone(), hash),
        format!(
            "calls in 15,000 ticks: {counts:?}. A game that was saved and loaded in the middle ends with the same hash: {}",
            again.1 == hash
        ),
    )
}

/// Work that takes several calls goes on in the next ticks with its cursor, also after a save.
fn long_work() -> Result<String, String> {
    // The third one needs more calls than a period has.
    let of = || {
        vec![
            system(0, Cadence::Hz1, 10, 1_000),
            system(1, Cadence::Hz5, 8, 1_000),
            system(2, Cadence::Hz5, 20, 1_000),
        ]
    };
    let run = |is_reloaded: bool| -> Result<(Vec<i64>, crate::SnapshotHash), String> {
        let mut game = working(of)?;
        // The work of the first system begins in the tick 125.
        game.steps(128);
        let (early, done) = (game.number(0, "calls"), game.number(0, "last"));
        if is_reloaded {
            game.reload()?;
        }
        game.steps(120);
        let after = [
            early,
            done,
            game.number(0, "calls"),
            game.number(0, "last"),
            game.number(1, "calls"),
            game.number(2, "calls"),
            game.number(2, "last"),
            (0..3).map(|index| game.tally(index).faults as i64).sum(),
        ];
        Ok((after.to_vec(), game.last.authority_hash()))
    };
    let (seen, hash) = run(false)?;
    let again = run(true)?;
    // The second system had nine periods with eight calls, and the tenth begins in the last
    // tick. The third one has at most eight calls in a period, goes on in the next one, and is
    // done after twenty. So it had three times twenty calls, and two of the tenth period.
    check(
        seen[..4] == [5, 0, 10, 10]
            && seen[4] == 73
            && seen[5] == 62
            && seen[6] == 20
            && seen[7] == 0
            && again == (seen.clone(), hash),
        format!(
            "{seen:?}, the same after a save in the middle: {}",
            again.1 == hash
        ),
    )
}

/// Twelve systems that use all of their fuel. Four calls fit into a tick, and none is lost.
fn crowded() -> Result<String, String> {
    let systems: Vec<System> = (0..12)
        .map(|index| system(index, Cadence::Hz25, 1, MOST_FUEL_OF_CALL))
        .collect();
    let (mut states, mut tallies) = (Vec::new(), Vec::new());
    let mut calls = [0_u32; 12];
    let mut most = 0;
    let mut turn = |tick: u64, systems: &[System], calls: &mut [u32; 12]| {
        let mut of_tick = 0;
        systems::turn(
            systems,
            &mut states,
            &mut tallies,
            (tick, false),
            |system, _, _, _| {
                calls[system.mod_index as usize] += 1;
                of_tick += 1;
                Called {
                    fuel: MOST_FUEL_OF_CALL,
                    more: Ok(None),
                }
            },
        );
        most = most.max(of_tick);
        states.len()
    };
    // A tick has room for two calls, so 8 calls in 5 ticks fit.
    let room = MOST_FUEL_OF_TICK / MOST_FUEL_OF_CALL;
    for tick in 1..=5_000 {
        turn(tick, &systems[..8], &mut calls);
    }
    let fits = calls;
    let late: u64 = tallies.iter().map(|(_, tally)| tally.late).sum();
    // The same work in every tick does not fit. The systems take turns.
    let every: Vec<System> = (0..12)
        .map(|index| System {
            cadence: Cadence::EveryTick,
            ..systems[index].clone()
        })
        .collect();
    let (mut states, mut tallies, mut calls) = (Vec::new(), Vec::new(), [0_u32; 12]);
    for tick in 1..=300 {
        systems::turn(
            &every,
            &mut states,
            &mut tallies,
            (tick, false),
            |system, _, _, _| {
                calls[system.mod_index as usize] += 1;
                Called {
                    fuel: MOST_FUEL_OF_CALL,
                    more: Ok(None),
                }
            },
        );
    }
    let owed: Vec<u32> = states.iter().map(|state| state.owed).collect();
    let is_even = calls.iter().max() == calls.iter().min();
    let counts = calls.iter().zip(&owed);
    let is_whole =
        counts.clone().count() == 12 && counts.into_iter().all(|(done, owed)| done + owed == 300);
    check(
        fits[..8].iter().all(|count| *count == 1_000)
            && late == 0
            && most == room
            && is_even
            && is_whole
            && tallies.iter().all(|(_, tally)| tally.late > 0),
        format!(
            "with room: {} calls each, at most {most} in a tick. Without room each system had {} of 300 calls and still waits for {}.",
            fits[0], calls[0], owed[0]
        ),
    )
}

/// The outcome of a trade as the mod heard it.
fn outcome(heard: &[(String, String)], number: u32) -> Option<String> {
    heard.iter().find_map(|(topic, facts)| {
        let lines = facts.replace(' ', "\n");
        let of = fact(lines.as_bytes(), "number")?.parse::<u32>().ok()?;
        if of != number {
            return None;
        }
        match topic.as_str() {
            topics::TRADE_ACCEPTED => Some("yes".to_string()),
            topics::TRADE_REFUSED => fact(lines.as_bytes(), "reason").map(str::to_string),
            _ => None,
        }
    })
}

fn trades() -> Result<String, String> {
    #[allow(clippy::type_complexity)]
    let run =
        |is_reloaded: bool| -> Result<(Vec<(u32, String)>, String, crate::SnapshotHash), String> {
            let mut game = Game::new(1, SessionRules::default())?;
            let (player, store) = (game.players[0], game.store);
            let (me, shop) = (Some(Owner::Holder(player)), Some(Owner::Holder(store)));
            let faction = Owner::Faction(sim_core::InternId::of("guild"));
            let guild = Some(faction);
            game.give(store.0, "blade", 1, false)?;
            game.give(store.0, "gem", 5, true)?;
            game.give(PARTY, "medpac", 8, false)?;
            let trade = |game: &mut Game, number: u32, actor: SimId, legs: Vec<Leg>| {
                game.desk.ask(Request::Trade(Trade {
                    number,
                    actor,
                    legs,
                }));
                game.steps(2);
                let heard = game.desk.heard();
                (
                    number,
                    outcome(&heard, number).unwrap_or("nothing".to_string()),
                )
            };
            let mut seen = Vec::new();
            // A blade for money.
            let blade = |amount| vec![money(me, shop, amount), items(shop, me, "blade", 1)];
            seen.push(trade(&mut game, 1, player, blade(5_000)));
            seen.push(trade(&mut game, 2, player, blade(300)));
            seen.push(trade(&mut game, 3, player, blade(300)));
            // Five of eight medpacs into nothing, and more than there are.
            seen.push(trade(
                &mut game,
                4,
                player,
                vec![items(me, None, "medpac", 5)],
            ));
            seen.push(trade(
                &mut game,
                5,
                player,
                vec![money(me, guild, 50), items(me, None, "medpac", 5)],
            ));
            if is_reloaded {
                game.reload()?;
            }
            // From a stock that does not end, and into a guild's purse.
            seen.push(trade(
                &mut game,
                6,
                player,
                vec![items(shop, me, "gem", 250), money(me, guild, 200)],
            ));
            seen.push(trade(
                &mut game,
                7,
                player,
                vec![items(None, me, "lightning", 1)],
            ));
            seen.push(trade(&mut game, 8, SimId(999), vec![money(me, guild, 1)]));
            seen.push(trade(
                &mut game,
                9,
                player,
                vec![items(me, guild, "gem", 1)],
            ));
            seen.push(trade(&mut game, 10, player, Vec::new()));
            let state = game.world.script_state();
            let guild = game.money(faction);
            let after = format!(
                "party {} credits, {} blades, {} medpacs, {} gems. Store {} credits, {} blades, {} gems. Guild {guild} credits, {} items held.",
                state.gold,
                game.count(PARTY, "blade"),
                game.count(PARTY, "medpac"),
                game.count(PARTY, "gem"),
                game.money(Owner::Holder(store)),
                game.count(store.0, "blade"),
                game.count(store.0, "gem"),
                state.items.held_by(HELD).count(),
            );
            Ok((seen, after, game.last.authority_hash()))
        };
    let (seen, after, hash) = run(false)?;
    let again = run(true)?;
    let wanted = [
        refusals::MONEY,
        "yes",
        refusals::ITEMS,
        "yes",
        refusals::ITEMS,
        "yes",
        refusals::TEMPLATE,
        refusals::ACTOR,
        refusals::HOLDER,
        refusals::PARTS,
    ];
    let is_right = seen.iter().map(|(_, what)| what.as_str()).eq(wanted);
    let sum = "party 500 credits, 1 blades, 3 medpacs, 250 gems. Store 300 credits, 0 blades, 5 gems. Guild 200 credits, 0 items held.";
    check(
        is_right && after == sum && again == (seen.clone(), after.clone(), hash),
        format!(
            "{seen:?}. {after} The same with a save in the middle: {}",
            again.2 == hash
        ),
    )
}

fn approved_trades() -> Result<String, String> {
    let session = SessionRules {
        approval_ms: Some(1_000),
        ..SessionRules::default()
    };
    let mut game = Game::new(1, session)?;
    let (player, store) = (game.players[0], game.store);
    let (me, shop) = (Some(Owner::Holder(player)), Some(Owner::Holder(store)));
    game.give(store.0, "blade", 1, false)?;
    let buy = |game: &Game, number| {
        let legs = vec![money(me, shop, 300), items(shop, me, "blade", 1)];
        game.desk.ask(Request::Trade(Trade {
            number,
            actor: player,
            legs,
        }));
    };
    let held = |game: &Game| {
        let state = game.world.script_state();
        let trades: Vec<u64> = state.mods.trades.keys().copied().collect();
        (state.gold, state.items.held_by(HELD).count(), trades)
    };
    let mut seen = Vec::new();
    // The approver says no.
    buy(&game, 1);
    game.steps(2);
    let first = held(&game);
    // Nobody else can buy the blade meanwhile.
    buy(&game, 2);
    game.steps(3);
    seen.push(outcome(&game.desk.heard(), 2));
    game.reload()?;
    let number = *first.2.first().ok_or("no trade waits")?;
    let no = Action::AnswerTrade {
        number,
        refusal: Some("banned".to_string()),
    };
    game.step([(0, no)]);
    game.steps(2);
    seen.push(outcome(&game.desk.heard(), 1));
    let back = held(&game);
    // It says yes.
    buy(&game, 3);
    game.steps(2);
    let number = *held(&game).2.first().ok_or("no trade waits")?;
    let yes = Action::AnswerTrade {
        number,
        refusal: None,
    };
    game.step([(0, yes.clone())]);
    game.steps(2);
    seen.push(outcome(&game.desk.heard(), 3));
    let bought = (held(&game), game.count(PARTY, "blade"));
    // A second answer changes nothing.
    game.step([(0, yes)]);
    // It says nothing at all.
    let sell = vec![items(me, shop, "blade", 1), money(shop, me, 10)];
    game.desk.ask(Request::Trade(Trade {
        number: 4,
        actor: player,
        legs: sell,
    }));
    game.steps(100);
    let waits = held(&game);
    game.steps(40);
    seen.push(outcome(&game.desk.heard(), 4));
    let end = (held(&game), game.count(PARTY, "blade"));
    let seen: Vec<String> = seen
        .into_iter()
        .map(|text| text.unwrap_or_else(String::new))
        .collect();
    check(
        seen == [refusals::ITEMS, "banned", "yes", refusals::TIME]
            && (first.0, first.1, first.2.len()) == (700, 1, 1)
            && back == (1_000, 0, Vec::new())
            && bought == ((700, 0, Vec::new()), 1)
            && (waits.0, waits.1, waits.2.len()) == (700, 1, 1)
            && end == ((700, 0, Vec::new()), 1),
        format!(
            "answers {seen:?}. While the first one waited the party had {} credits and {} item was reserved. At the end {end:?}",
            first.0, first.1
        ),
    )
}

/// A database that answers some ticks after it was asked.
#[derive(Default)]
struct Database {
    asked: Mutex<Vec<(u64, u32)>>,
    answers: Mutex<Vec<(u64, Approval)>>,
}

impl TradeApprover for Database {
    fn ask(&self, number: u64, trade: &Trade) -> Approval {
        let mut asked = self.asked.lock().expect("no check panicked");
        asked.push((number, trade.number));
        match trade.number {
            // It knows this one already.
            1 => Approval::Yes,
            _ => Approval::Later,
        }
    }

    fn answers(&self) -> Vec<(u64, Approval)> {
        std::mem::take(&mut self.answers.lock().expect("no check panicked"))
    }
}

fn late_answers() -> Result<String, String> {
    let session = SessionRules {
        approval_ms: Some(1_000),
        ..SessionRules::default()
    };
    let mut game = Game::new(1, session)?;
    let database = Arc::new(Database::default());
    let approver: Arc<dyn TradeApprover> = Arc::clone(&database) as _;
    let mut desk = crate::TradeDesk::new(approver);
    let guild = Owner::Faction(sim_core::InternId::of("guild"));
    let me = Owner::Holder(game.players[0]);
    for (number, amount) in [(1, 10), (2, 20), (3, 40), (4, 80)] {
        game.desk.ask(Request::Trade(Trade {
            number,
            actor: game.players[0],
            legs: vec![money(Some(me), Some(guild), amount)],
        }));
    }
    let mut waiting = Vec::new();
    let mut inputs: Vec<Vec<Action>> = Vec::new();
    for tick in 0..200 {
        let answers = desk.look(game.world.held_trades());
        inputs.push(answers.clone());
        game.act(answers);
        waiting.push(game.world.held_trades().len());
        if tick == 50 {
            let asked = database
                .asked
                .lock()
                .map_err(|_| "a check panicked")?
                .clone();
            let mut answers = database.answers.lock().map_err(|_| "a check panicked")?;
            for (number, of) in asked {
                match of {
                    2 => answers.push((number, Approval::Yes)),
                    3 => answers.push((number, Approval::No("limit".to_string()))),
                    _ => {}
                }
            }
            // An answer to a trade that nobody made.
            answers.push((77, Approval::Yes));
        }
    }
    let heard = game.desk.heard();
    let outcomes: Vec<String> = (1..=4)
        .map(|number| outcome(&heard, number).unwrap_or_else(String::new))
        .collect();
    let asked = database.asked.lock().map_err(|_| "a check panicked")?.len();
    // The same game from the recorded actions, without the database.
    let mut again = Game::new(1, session)?;
    for (number, amount) in [(1, 10), (2, 20), (3, 40), (4, 80)] {
        again.desk.ask(Request::Trade(Trade {
            number,
            actor: again.players[0],
            legs: vec![money(Some(me), Some(guild), amount)],
        }));
    }
    inputs.into_iter().for_each(|answers| again.act(answers));
    let same = again.last.authority_hash() == game.last.authority_hash()
        && again.world.script_state().mods == game.world.script_state().mods;
    let (gold, guild) = (game.world.script_state().gold, game.money(guild));
    check(
        outcomes == ["yes", "yes", "limit", refusals::TIME]
            && asked == 4
            && (gold, guild) == (970, 30)
            && waiting[10] == 3
            && waiting[100] == 1
            && waiting[199] == 0
            && same,
        format!(
            "answers {outcomes:?} after {asked} questions. The party has {gold} credits and the guild {guild}. A replay without the database is the same: {same}"
        ),
    )
}

/// Two players want money from the purse of a guild. The project decides from which rank on a
/// member gets some. A creature that belongs to no group wants money of the party.
fn purse_ranks() -> Result<String, String> {
    let run = |purse_rank: Option<i16>| -> Result<(Vec<String>, i64), String> {
        let session = SessionRules {
            own_credits: true,
            purse_rank,
            ..SessionRules::default()
        };
        let config = WorldConfig {
            seats: 2,
            ..WorldConfig::one_seat()
        };
        let mut game = Game::asking(config, session, with_thief)?;
        let thief = |entity: &&crate::EntityState| {
            matches!(entity.kind, crate::Kind::Object(ObjectKind::Creature, _))
        };
        let thief = game.last.entities.iter().find(thief).ok_or("no thief")?.id;
        let faction = InternId::of("guild");
        let (guild, party) = (Some(Owner::Faction(faction)), Some(Owner::Group(0)));
        let (first, second) = (game.players[0], game.players[1]);
        let (me, you) = (Some(Owner::Holder(first)), Some(Owner::Holder(second)));
        let mut state = game.world.script_state().clone();
        for owner in [Owner::Faction(faction), Owner::Group(0)] {
            state.add_money(PurseId::credits_of(owner), 100);
        }
        game.world.set_script_state(state);
        let trade = |number, actor, leg| {
            let legs = vec![leg];
            Request::Trade(Trade {
                number,
                actor,
                legs,
            })
        };
        // Nobody is a member yet. Everybody can take money from their own group and put it in.
        game.desk.ask(trade(1, first, money(guild, me, 10)));
        game.desk.ask(trade(2, first, money(party, me, 10)));
        game.desk.ask(trade(3, first, money(me, guild, 5)));
        game.steps(2);
        let mut state = game.world.script_state().clone();
        for (who, rank) in [(first, 3), (second, 2)] {
            let member = Membership { faction, rank };
            let factions = Arc::make_mut(&mut state.mods.factions);
            factions.members.insert(who.0, vec![member]);
        }
        game.world.set_script_state(state);
        game.desk.ask(trade(4, first, money(guild, me, 10)));
        game.desk.ask(trade(5, second, money(guild, you, 10)));
        game.desk.ask(trade(6, thief, money(party, None, 10)));
        game.steps(2);
        let heard = game.desk.heard();
        let of = |number| outcome(&heard, number).unwrap_or_default();
        Ok((
            (1..=6).map(of).collect(),
            game.money(Owner::Faction(faction)),
        ))
    };
    let (with_rule, left) = run(Some(3))?;
    let (free, left_free) = run(None)?;
    let refused = refusals::RULES;
    check(
        with_rule == [refused, "yes", "yes", "yes", refused, refused]
            && left == 95
            && free.iter().all(|answer| answer == "yes")
            && left_free == 75,
        format!(
            "from rank 3 on: {with_rule:?}, and the guild has {left} credits. Without the rule: {free:?}, and it has {left_free}"
        ),
    )
}

/// Puts a creature into the shop that belongs to no group.
fn with_thief(level: Level) -> Level {
    let Some(module) = level.module() else {
        return level;
    };
    let mut data = (**module).clone();
    let at = data.entry.position;
    data.placements.push(Placement::Own(ObjectData {
        sheet: Some(crate::combat::Sheet::dev_soldier()),
        ..ObjectData::bare(ObjectKind::Creature, "thief", [at[0], at[1] + 4.0, at[2]])
    }));
    level.with_module(data)
}

/// Two parts of a trade fit into a purse one by one, but not together. Then two smaller ones fit.
fn full_purse() -> Result<String, String> {
    let mut game = Game::new(1, SessionRules::default())?;
    let me = Some(Owner::Holder(game.players[0]));
    let has = i64::from(i32::MAX) - 100;
    game.fund(game.players[0], has - game.money(Owner::Group(0)));
    let mut seen = Vec::new();
    for (number, amount) in [(1, 80), (2, 50)] {
        game.desk.ask(Request::Trade(Trade {
            number,
            actor: game.players[0],
            legs: vec![money(None, me, amount), money(None, me, amount)],
        }));
        game.steps(2);
        let answer = outcome(&game.desk.heard(), number).unwrap_or_default();
        seen.push((answer, game.money(Owner::Group(0)) - has));
    }
    check(
        seen == [(refusals::FULL.to_string(), 0), ("yes".to_string(), 100)],
        format!("a purse with room for 100 credits gets 80 twice and then 50 twice: {seen:?}"),
    )
}

/// Six players in the same shop. In the first game they share one purse, and in the second one
/// each has their own.
fn purses() -> Result<String, String> {
    let run = |own_credits: bool| -> Result<(Game, Vec<i32>, Vec<Notice>), String> {
        let session = SessionRules {
            own_credits,
            ..SessionRules::default()
        };
        let mut game = Game::new(6, session)?;
        game.give(game.store.0, "medpac", 10, true)?;
        let shop = Some(Owner::Holder(game.store));
        // Every player gets 30 credits of the mod, buys a gem of it for 20, and then a
        // medpac of the store for 12.
        for (number, actor) in (0..).zip(game.players.clone()) {
            let me = Some(Owner::Holder(actor));
            let gift = vec![money(None, me, 30)];
            let gem = vec![money(me, shop, 20), items(None, me, "gem", 1)];
            for (number, legs) in [(number * 2, gift), (number * 2 + 1, gem)] {
                let trade = Trade {
                    number,
                    actor,
                    legs,
                };
                game.desk.ask(Request::Trade(trade));
            }
        }
        game.steps(2);
        game.told.clear();
        let mut state = game.world.script_state().clone();
        let terms = Terms {
            markup: 120,
            markdown: 50,
            sells: true,
            buys: true,
        };
        for player in &game.players {
            state.open_trade(player.0, game.store.0, terms, (0, 0));
        }
        game.world.set_script_state(state);
        let state = game.world.script_state();
        let medpac = state
            .items
            .held_by(game.store.0)
            .next()
            .ok_or("no medpac")?
            .0;
        let buy = |store: SimId| Action::Buy {
            store: store.0,
            item: medpac,
        };
        for _ in 0..3 {
            let store = game.store;
            game.step([0, 1, 2, 3, 4, 5].map(|seat| (seat, buy(store))));
        }
        let credits = (0..6).map(|seat| game.last.goods.credits(Seat(seat)));
        let credits = credits.collect();
        let told = game.told.iter().map(|(_, notice)| notice.clone()).collect();
        Ok((game, credits, told))
    };
    let (one, shared, _) = run(false)?;
    let (mut six, own, told) = run(true)?;
    let refused = told
        .iter()
        .filter(|notice| **notice == Notice::CannotAfford)
        .count();
    let sum: i64 = six
        .players
        .iter()
        .map(|player| six.money(Owner::Holder(*player)))
        .sum();
    // Players two to six could pay for the first medpac only: 30 - 20 = 10 is less than 12.
    let (six_gems, one_gems) = (six.count(PARTY, "gem"), one.count(PARTY, "gem"));
    let medpacs = (one.count(PARTY, "medpac"), six.count(PARTY, "medpac"));
    // The project changes its mind, and the players put their money together.
    let desk = Arc::clone(&six.desk);
    let rules = SessionRules::default();
    six.level = shop()?.with_mods(Some(Arc::new(Profile(Arc::new(move || {
        asking(&desk, rules)
    })))));
    six.reload()?;
    six.steps(2);
    let together = (
        six.world.script_state().gold,
        six.world.script_state().mods.players.len(),
    );
    check(
        shared == [1_000 + 6 * 10 - 18 * 12; 6]
            && own == [1_000 + 10 - 3 * 12, 10, 10, 10, 10, 10]
            && refused == 15
            && medpacs == (18, 3)
            && (one_gems, six_gems) == (6, 6)
            && sum == 1_024
            && together == (1_024, 0),
        format!(
            "one purse: {shared:?}. Six purses: {own:?}, and {refused} times somebody had too little. Medpacs {medpacs:?}. With one purse again the party has {} credits.",
            together.0
        ),
    )
}

/// Every player has credits of their own from the first tick on, also where the area has no scripts.
/// A space port of a server is such an area.
fn purses_without_scripts() -> Result<String, String> {
    let desk = Arc::new(Desk::default());
    let of = Arc::clone(&desk);
    let session = SessionRules {
        own_credits: true,
        items: Belonging::Character,
        experience: Belonging::Character,
        ..SessionRules::default()
    };
    let hooks: MakesHooks = Arc::new(move || asking(&of, session));
    let level = shop_without_scripts()?.with_mods(Some(Arc::new(Profile(hooks))));
    let config = WorldConfig {
        seats: 3,
        ..WorldConfig::one_seat()
    };
    let mut game = Game::of_level(config, desk, level)?;
    let [first, second, third] = [0, 1, 2].map(|seat| Owner::Holder(game.players[seat]));
    let pays = |number, (from, to), amount| {
        let actor = game.players[1];
        let legs = vec![money(from, Some(to), amount)];
        let trade = Trade {
            number,
            actor,
            legs,
        };
        Request::Trade(trade)
    };
    // The second player gets 30 credits, gives 20 of them away and cannot give 20 more.
    let trades = [
        pays(1, (None, second), 30),
        pays(2, (Some(second), third), 20),
        pays(3, (Some(second), third), 20),
    ];
    for trade in trades {
        game.ask(trade);
        game.steps(2);
    }
    let credits = |game: &Game| [0, 1, 2].map(|seat| game.last.goods.credits(Seat(seat)));
    let own = credits(&game);
    let kept = [first, second, third].map(|who| game.money(who));
    let refused = game.desk.heard();
    let refused = (refused.iter()).filter(|(topic, _)| topic == topics::TRADE_REFUSED);
    let refused = refused.count();
    game.reload()?;
    game.steps(2);
    let loaded = credits(&game);
    // The scripts work out the first experience of a character. Here nobody can.
    let xp = &game.world.script_state().xp;
    // The party had 1,000 credits, and they are the first player's.
    check(
        own == [1_000, 10, 20]
            && kept == [1_000, 10, 20]
            && refused == 1
            && loaded == own
            && xp.is_empty(),
        format!(
            "the three players have {own:?} credits and {loaded:?} after a load. The campaign has {kept:?}. {refused} trade was refused. Known experience: {xp:?}"
        ),
    )
}

/// The first player gives the second one credits that are an item. Each player has items and
/// credits of their own, so the second player has the money. When only the credits are their own,
/// the item is for the whole party, and the one who made the trade has it.
fn coins() -> Result<[[i64; 2]; 2], String> {
    let run = |items_of: Belonging| -> Result<[i64; 2], String> {
        let session = SessionRules {
            own_credits: true,
            items: items_of,
            ..SessionRules::default()
        };
        let mut game = Game::new(2, session)?;
        let [first, second] = [0, 1].map(|seat| game.players[seat]);
        let own = |game: &Game| [first, second].map(|who| game.money(Owner::Holder(who)));
        let before = own(&game);
        game.desk.ask(Request::Trade(Trade {
            number: 1,
            actor: first,
            legs: vec![items(None, Some(Owner::Holder(second)), "coins", 25)],
        }));
        game.steps(2);
        let after = own(&game);
        Ok([after[0] - before[0], after[1] - before[1]])
    };
    Ok([
        run(Belonging::Character)?,
        run(SessionRules::default().items)?,
    ])
}

/// Three players, each with items and experience of their own, while the credits belong to the
/// party. A script gives them experience. Then the project changes its mind.
fn own_things() -> Result<String, String> {
    use fmt_odyssey::ncs::{Const, Op};
    const CATALOG: &str = r#"
// 0
object GetFirstPC();
// 1
void GiveXPToCreature(object oCreature, int nGiveXPAmount);
"#;
    let call = |routine: u16, args: u8| Op::Action { routine, args };
    let mut asm = script_ncs::probes::Asm::default();
    asm.op(Op::Const(Const::Int(500)))
        .op(call(0, 0))
        .op(call(1, 2))
        .op(Op::Retn);
    let library = crate::probe::library(CATALOG, [("probe_xp", asm.build())]).with_items(catalog());
    let config = WorldConfig {
        seats: 3,
        ..WorldConfig::one_seat()
    };
    let own = SessionRules {
        items: Belonging::Character,
        experience: Belonging::Character,
        ..SessionRules::default()
    };
    let mut game = Game::asking(config, own, |level| level.with_scripts(library))?;
    let [first, second, third] = [0, 1, 2].map(|seat| game.players[seat]);
    // What the party had is the first player's.
    game.give(PARTY, "gem", 3, false)?;
    let mut state = game.world.script_state().clone();
    state.set_xp(PARTY, 1_000);
    game.world.set_script_state(state);
    game.steps(2);
    let gems = |game: &Game| [first, second, third].map(|who| game.count(who.0, "gem"));
    let before = gems(&game);
    // The mod gives one to the second player, who sells it. The third player cannot sell it.
    game.ask(Request::Trade(Trade {
        number: 1,
        actor: first,
        legs: vec![items(None, Some(Owner::Holder(second)), "gem", 2)],
    }));
    game.steps(2);
    let given = gems(&game);
    for player in [second, third] {
        game.open_store(player);
    }
    let state = game.world.script_state();
    let gem = state.items.held_by(second.0).next().ok_or("no gem")?.0;
    let sell = Action::Sell {
        store: game.store.0,
        item: gem,
    };
    let gold = game.world.script_state().gold;
    game.told();
    game.step([(2, sell.clone())]);
    let refused = game.told();
    let refused = refused.contains(&(Seat(2), Notice::NotForSale));
    game.step([(1, sell)]);
    let sold = (gems(&game), game.world.script_state().gold > gold);
    let mut state = game.world.script_state().clone();
    state
        .pending
        .push_back(Pending::new("probe_xp", crate::script::MODULE));
    game.world.set_script_state(state);
    game.step([]);
    let state = game.world.script_state();
    let xp = [first, second, third].map(|who| state.xp(who.0));
    let shown = [first, second, third].map(|who| game.last.progress.xp_of(who));
    game.reload()?;
    game.steps(2);
    let loaded = gems(&game);
    // Everything belongs to the party again.
    let desk = Arc::clone(&game.desk);
    let shared = Profile(Arc::new(move || asking(&desk, SessionRules::default())));
    game.level = (game.level.clone()).with_mods(Some(Arc::new(shared)));
    game.reload()?;
    game.steps(2);
    let state = game.world.script_state();
    let together = (game.count(PARTY, "gem"), state.xp(PARTY), gems(&game));
    let coins = coins()?;
    check(
        before == [3, 0, 0]
            && coins == [[0, 25], [25, 0]]
            && given == [3, 2, 0]
            && refused
            && sold == ([3, 1, 0], true)
            && xp == [1_500, 500, 500]
            && shown == xp
            && loaded == sold.0
            && together == (4, 1_500, [0; 3]),
        format!(
            "gems {before:?}, {given:?} after a gift, {:?} after a sale and {loaded:?} after a load. Somebody else could not sell it: {refused}. Experience {xp:?}, shown {shown:?}. The party has {together:?} at the end. An item that is 25 credits gave the two players {coins:?} credits, with items of their own and without.",
            sold.0
        ),
    )
}

/// A trade names characters by their permanent numbers. Money for somebody who is not here
/// waits, and a save keeps it.
fn permanent_owners() -> Result<String, String> {
    let session = SessionRules {
        own_credits: true,
        ..SessionRules::default()
    };
    let mut game = Game::new(2, session)?;
    let (me, other) = (game.players[0], game.players[1]);
    let of = |who: SimId| Some(Owner::Character(UniverseId::of(who)));
    let away = of(SimId(77_777));
    // The number of a part of a ship.
    let part = Some(Owner::Character(UniverseId(5)));
    let all = [
        vec![money(None, of(other), 30)],
        vec![items(None, of(other), "gem", 2)],
        vec![money(of(me), away, 70)],
        vec![money(away, of(other), 20)],
        vec![money(away, of(other), 60)],
        vec![items(None, away, "gem", 1)],
        vec![money(None, part, 10)],
    ];
    let mut seen = Vec::new();
    for (number, legs) in (0..).zip(all) {
        let trade = Trade {
            number,
            actor: me,
            legs,
        };
        game.desk.ask(Request::Trade(trade));
        game.steps(2);
        let heard = game.desk.heard();
        seen.push(outcome(&heard, number).unwrap_or("nothing".to_string()));
    }
    let of_party = game.count(PARTY, "gem");
    game.reload()?;
    game.steps(10);
    let waits = game.money(Owner::Character(UniverseId::of(SimId(77_777))));
    let own = [me, other].map(|who| game.money(Owner::Holder(who)));
    let numbers = [SimId(0), me, SimId(u32::MAX)].map(|id| UniverseId::of(id).entity());
    let wanted = [
        "yes",
        "yes",
        "yes",
        "yes",
        refusals::MONEY,
        refusals::HOLDER,
        refusals::HOLDER,
    ];
    check(
        seen == wanted
            && of_party == 2
            && (own, waits) == ([1_000 - 70, 30 + 20], 50)
            && numbers == [Some(SimId(0)), Some(me), None],
        format!(
            "the answers were {}. The players have {own:?} credits, and {waits} wait for somebody who is not here",
            seen.join(", ")
        ),
    )
}

/// A hook that changes every price by a share, and counts its calls.
struct Markup {
    percent: u32,
    fails: bool,
}

impl PriceHook for Markup {
    fn quote(&self, ask: PriceAsk, rows: &mut [PriceRow], cx: &mut ColdCx) -> Result<(), String> {
        let second = cx.moment().now_ms / 1_000;
        for row in rows {
            row.price =
                row.price * self.percent / 100 + if ask.is_buying { second as u32 } else { 0 };
        }
        // A price hook only reads.
        if cx
            .kv_set(KvSync::AuthorityOnly, "x", KvValue::Int(1))
            .is_ok()
        {
            return Err("it wrote".to_string());
        }
        if self.fails {
            Err("no".to_string())
        } else {
            Ok(())
        }
    }
}

fn prices() -> Result<String, String> {
    let desk = Arc::new(Desk::default());
    let of = Arc::clone(&desk);
    let hooks = move || {
        let mut hooks = asking(&of, SessionRules::default());
        let sources = [(150, false), (900, true), (200, false)];
        for ((percent, fails), index) in sources.into_iter().zip(0..) {
            hooks.prices.push(PriceSource {
                mod_index: index,
                mod_id: format!("probe.p{index}"),
                hook: Arc::new(Markup { percent, fails }),
            });
        }
        hooks
    };
    let mut game = Game::with(1, desk, Arc::new(hooks))?;
    let (player, store) = (game.players[0], game.store);
    let blade = game.give(store.0, "blade", 1, false)?;
    game.give(store.0, "gem", 5, true)?;
    let medpac = game.give(PARTY, "medpac", 3, false)?;
    let calls = game.last.goods.offers.len();
    game.open_store(player);
    game.steps(2);
    let price =
        |game: &Game, is_buying, template| game.last.goods.offer(player.0, is_buying, template);
    let first = [
        price(&game, true, "blade"),
        price(&game, true, "gem"),
        price(&game, false, "medpac"),
    ];
    game.steps(130);
    let later = price(&game, true, "blade").ok_or("no price")?;
    let had = game.last.goods.gold;
    game.step([(
        0,
        Action::Buy {
            store: store.0,
            item: blade,
        },
    )]);
    let paid = had - game.world.script_state().gold;
    let had = game.world.script_state().gold;
    game.step([(
        0,
        Action::Sell {
            store: store.0,
            item: medpac,
        },
    )]);
    let got = game.world.script_state().gold - had;
    game.steps(2);
    // The blade can be sold back now.
    let back = price(&game, false, "blade");
    game.step([(0, Action::Leave(store.0))]);
    game.steps(2);
    let left = game.last.goods.offers.len() + game.world.script_state().quotes.len();
    check(
        calls == 0
            && first == [Some(330), Some(132), Some(14)]
            && later == 333
            && paid == 333
            && got == 14
            && back == Some(150)
            && left == 0,
        format!(
            "at first {first:?}. After a second the blade costs {later}, and the player paid {paid}. A medpac brought {got}. The store would pay {back:?} for the blade."
        ),
    )
}

fn item_events() -> Result<String, String> {
    let mut game = Game::new(1, SessionRules::default())?;
    let (player, store) = (game.players[0], game.store);
    let blade = game.give(store.0, "blade", 1, false)?;
    let medpac = game.give(PARTY, "medpac", 3, false)?;
    let mut state = game.world.script_state().clone();
    let terms = Terms {
        markup: 100,
        markdown: 50,
        sells: true,
        buys: true,
    };
    state.open_trade(player.0, store.0, terms, (0, 0));
    game.world.set_script_state(state);
    game.steps(3);
    let quiet = game.desk.heard();
    game.step([(
        0,
        Action::Buy {
            store: store.0,
            item: blade,
        },
    )]);
    game.step([(
        0,
        Action::Sell {
            store: store.0,
            item: medpac,
        },
    )]);
    let stock = |template: &str, change| Request::Stock {
        store,
        template: template.to_string(),
        change,
    };
    game.desk.ask(stock("gem", 7));
    game.desk.ask(stock("medpac", -9));
    game.desk.ask(Request::Stock {
        store: player,
        template: "gem".to_string(),
        change: 1,
    });
    game.steps(3);
    let heard = game.desk.heard();
    let wanted = [
        ("item.acquired", "item=blade count=1"),
        ("barter.completed", "item=blade price=100 kind=bought"),
        ("barter.completed", "item=medpac price=5 kind=sold"),
        ("item.removed", "item=medpac count=1"),
        (
            "change.refused",
            "mod=probe.trader change=stock reason=holder",
        ),
    ];
    let mut sorted = heard.clone();
    sorted.sort();
    let mut expected = wanted.map(|(topic, facts)| (topic.to_string(), facts.to_string()));
    expected.sort();
    let stock = (game.count(store.0, "gem"), game.count(store.0, "medpac"));
    check(
        quiet.is_empty() && sorted == expected && stock == (7, 0),
        format!("{heard:?}. The store has {stock:?} gems and medpacs."),
    )
}

/// A mod hears which placeable a player uses and to which character a player speaks, and who the
/// player is. It hears nothing of a thing that is out of reach.
fn used_things() -> Result<String, String> {
    const THINGS: [(ObjectKind, &str, f32, Verb); 3] = [
        (ObjectKind::Placeable, "terminal", 1.0, Verb::Use),
        (ObjectKind::Creature, "clerk", -1.0, Verb::Talk),
        (ObjectKind::Placeable, "far_terminal", 9.0, Verb::Use),
    ];
    let users: Arc<Mutex<Vec<[Option<SimId>; 2]>>> = Arc::default();
    let desk = Arc::new(Desk::default());
    let (of, ears) = (Arc::clone(&desk), Arc::clone(&users));
    let hooks: MakesHooks = Arc::new(move || {
        let mut hooks = asking(&of, SessionRules::default());
        let ears = Arc::clone(&ears);
        hooks.event_hooks.push(EventSubscription {
            key: HookKey {
                priority: 0,
                mod_index: 0,
                entry: 1,
            },
            mod_id: MOD.to_string(),
            topic_filter: topics::OBJECT_USED.to_string(),
            hook: Box::new(
                move |event: &DeferredModEvent, _: u16, _: &mut ColdCx<'_>| {
                    ears.lock().expect("no check panicked").push(event.actors);
                    Ok(())
                },
            ),
        });
        hooks
    });
    let level = shop()?;
    let mut data = (**level.module().ok_or("the level has no module")?).clone();
    let at = data.entry.position;
    let first = data.placements.len() as u32;
    data.placements.extend(THINGS.map(|(kind, tag, y, _)| {
        Placement::Own(ObjectData {
            useable: true,
            sheet: (kind == ObjectKind::Creature).then(crate::combat::Sheet::dev_soldier),
            ..ObjectData::bare(kind, tag, [at[0], at[1] + y, at[2]])
        })
    }));
    let level = level
        .with_module(data)
        .with_mods(Some(Arc::new(Profile(hooks))));
    let mut game = Game::of_level(WorldConfig::one_seat(), desk, level)?;
    game.steps(60);
    game.heard();
    let mut wanted = Vec::new();
    for (nth, (kind, _, _, verb)) in (first..).zip(THINGS) {
        let place = crate::Kind::Object(kind, nth);
        let thing = (game.last.entities.iter()).find(|entity| entity.kind == place);
        wanted.push([
            Some(game.players[0]),
            Some(thing.ok_or(format!("the thing {nth} is not there"))?.id),
        ]);
        // Two uses in one tick are one.
        let used = || (0, Action::Use { object: nth, verb });
        game.step([used(), used()]);
        game.steps(5);
    }
    let heard: Vec<String> = (game.heard().into_iter())
        .filter(|(topic, _)| topic == topics::OBJECT_USED)
        .map(|(_, facts)| facts)
        .collect();
    let users = users.lock().expect("no check panicked").clone();
    check(
        heard == ["tag=terminal", "tag=clerk"] && users == wanted[..2],
        format!("{heard:?} by {users:?}, and the things are {wanted:?}"),
    )
}

fn encounters() -> Result<String, String> {
    let run = |is_reloaded: bool| -> Result<(String, bool, crate::SnapshotHash), String> {
        let desk = Arc::new(Desk::default());
        let of = Arc::clone(&desk);
        let hooks = move || {
            let mut hooks = asking(&of, SessionRules::default());
            for (name, template) in [("ambush", "thug"), ("ghosts", "ghost")] {
                hooks.encounters.push(crate::hooks::ModEncounter {
                    mod_id: MOD.to_string(),
                    name: name.to_string(),
                    creatures: vec![(template.to_string(), 3)],
                    range_m: 6.0,
                });
            }
            hooks
        };
        let mut game = Game::with(1, desk, Arc::new(hooks))?;
        let near = game.players[0];
        let ask = |game: &Game, name: &str| {
            let name = name.to_string();
            game.desk.ask(Request::Encounter { name, near });
        };
        let look = |game: &mut Game| {
            let looks = vec![("thug".to_string(), Vec::new())];
            *game.desk.looks.lock().expect("no check panicked") = looks;
            game.steps(1);
            let mut looks = game.desk.looks.lock().expect("no check panicked");
            looks.pop().map(|(_, found)| found).unwrap_or_else(Vec::new)
        };
        ask(&game, "ambush");
        ask(&game, "ghosts");
        ask(&game, "nothing");
        game.steps(5);
        let came = look(&mut game);
        let me = game.last.body(Seat(0)).ok_or("no player")?.position;
        let near_me = came.iter().all(|thug| {
            let [x, y] = [thug.at_m[0] - me[0], thug.at_m[1] - me[1]];
            x * x + y * y < 8.0 * 8.0
        });
        let refused: Vec<String> = game
            .desk
            .heard()
            .into_iter()
            .map(|(_, facts)| facts)
            .collect();
        if is_reloaded {
            game.reload()?;
        }
        // The mod sends one of them away. Nobody else's creature obeys it.
        let made: Vec<u32> = game
            .world
            .script_state()
            .mods
            .made
            .keys()
            .copied()
            .collect();
        let first = SimId(*made.first().ok_or("the mod made nobody")?);
        game.desk.ask(Request::Despawn { creature: first });
        game.desk.ask(Request::Despawn { creature: near });
        game.steps(200);
        let stay = look(&mut game).len();
        // Fewer than 32 of a mod's creatures live at once.
        for _ in 0..12 {
            ask(&game, "ambush");
        }
        game.steps(5);
        let most = look(&mut game).len();
        let quest = "K_TRADE".to_string();
        game.desk.ask(Request::Quest { quest, stage: 20 });
        game.steps(3);
        let stage = game.world.script_state().quest("k_trade");
        let more = game.desk.heard();
        let full = more
            .iter()
            .filter(|(_, facts)| facts.ends_with("reason=full"))
            .count();
        let holder = more
            .iter()
            .filter(|(_, facts)| facts.ends_with("reason=holder"))
            .count();
        let told = format!(
            "{} creatures came near the player: {near_me}. Refused: {refused:?}. {stay} stayed after one was sent away. At most {most} live at once, and {full} encounters were refused. The quest is at stage {stage}.",
            came.len()
        );
        let is_right = came.len() == 3
            && near_me
            && refused
                == [
                    format!("mod={MOD} change=encounter reason=template"),
                    format!("mod={MOD} change=encounter reason=name"),
                ]
            && stay == 2
            && holder == 1
            && (most, full) == (32, 2)
            && stage == 20;
        Ok((told, is_right, game.last.authority_hash()))
    };
    let (told, is_right, hash) = run(false)?;
    let again = run(true)?;
    check(
        is_right && again == (told.clone(), is_right, hash),
        format!("{told} The same after a save: {}", again.2 == hash),
    )
}

fn skipped() -> Result<String, String> {
    let mut game = Game::new(1, SessionRules::default())?;
    game.steps(10);
    let before = game.last.authority_hash();
    game.step([(0, Action::SkipTime { seconds: 8 * 3_600 })]);
    game.desk.ask(Request::SkipTime { seconds: 60 });
    game.reload()?;
    game.steps(3);
    let heard = game.desk.heard();
    let skips = game
        .desk
        .skips
        .lock()
        .map_err(|_| "a check panicked")?
        .clone();
    let skipped = game.world.script_state().mods.skipped_ms;
    let time = game.last.time_ms;
    game.told.clear();
    game.step([(0, Action::SkipTime { seconds: 0 })]);
    let refused = game.told.contains(&(Seat(0), Notice::CannotWait));
    // A project whose clock nobody moves.
    let session = SessionRules {
        clock: ClockRule::Fixed,
        ..SessionRules::default()
    };
    let mut fixed = Game::new(1, session)?;
    fixed.told.clear();
    fixed.step([(0, Action::SkipTime { seconds: 60 })]);
    fixed.desk.ask(Request::SkipTime { seconds: 60 });
    fixed.steps(2);
    let stays = fixed.told.contains(&(Seat(0), Notice::CannotWait));
    let why = fixed.desk.heard();
    let clock = fixed.world.script_state().mods.skipped_ms;
    // Two groups in one area have to agree. Two players of the same group do not.
    let session = SessionRules {
        clock: ClockRule::Agreed,
        ..SessionRules::default()
    };
    let mut groups = Game::new(2, session)?;
    groups.told.clear();
    let wait = |seat, seconds| [(seat, Action::SkipTime { seconds })];
    let ahead = |game: &Game| game.world.script_state().mods.skipped_ms;
    groups.step(wait(0, 3_600));
    let asked = groups.told.contains(&(
        Seat(1),
        Notice::WantsToWait {
            by: Seat(0),
            seconds: 3_600,
        },
    ));
    let alone = ahead(&groups);
    groups.step(wait(1, 1_800));
    let together = ahead(&groups);
    for who in groups.players.clone() {
        let request = FactionRequest::Group { who, group: 7 };
        groups.desk.ask(Request::Faction(request));
    }
    groups.steps(2);
    groups.step(wait(0, 60));
    let agreed = [alone, together, ahead(&groups)];
    let wanted = [
        ("clock.skipped", "seconds=28800"),
        ("clock.skipped", "seconds=60"),
    ];
    check(
        before != game.last.authority_hash()
            && heard == wanted.map(|(topic, facts)| (topic.to_string(), facts.to_string()))
            && skips == [28_800, 60]
            && skipped == 28_860_000
            && time < 1_000
            && refused
            && stays
            && clock == 0
            && asked
            && agreed == [0, 1_800_000, 1_860_000]
            && why
                == [(
                    "change.refused".to_string(),
                    format!("mod={MOD} change=time reason=rules"),
                )],
        format!(
            "heard {heard:?}, and the system {skips:?}. The clock is {skipped} ms ahead of the game. With a fixed clock: {why:?}. With groups that have to agree the clock was {agreed:?} ms ahead after the first player, after both and after one of the same group, and the second player was asked {asked}"
        ),
    )
}

/// Two players in two areas with a store each. The first area is the primary one.
fn two_areas() -> Result<String, String> {
    const HERE: CellId = CellId(1);
    const THERE: CellId = CellId(2);
    let run = |order: bool| -> Result<(String, bool, [[u8; 32]; 2]), String> {
        let desk = Arc::new(Desk::default());
        let of = Arc::clone(&desk);
        let session = SessionRules {
            own_credits: true,
            ..SessionRules::default()
        };
        let hooks: MakesHooks = Arc::new(move || asking(&of, session));
        let level = shop()?.with_mods(Some(Arc::new(Profile(hooks))));
        let config = WorldConfig {
            seats: 2,
            ..WorldConfig::one_seat()
        };
        let text = |why: &dyn std::fmt::Debug| format!("{why:?}");
        let mut universe =
            Universe::new_multi_cell(3, HERE, CellFrame::root(HERE), config, level.clone())
                .map_err(|why| text(&why))?;
        let mut tick = 0;
        let mut step = |universe: &mut Universe, actions: Vec<(u8, Action)>| {
            tick += 1;
            let mut input = TickInput::default();
            for seat in 0..2 {
                input.insert(Seat(seat), Command::default());
            }
            for (seat, action) in actions {
                input.act(Seat(seat), action);
            }
            let reason = StepReason::Authority;
            let step = universe.step_with_order(tick, &input, TICK_MS, reason, order);
            step.universe_hash().0
        };
        step(&mut universe, Vec::new());
        let config = WorldConfig { seats: 0, ..config };
        universe
            .activate_cell(THERE, CellFrame::root(THERE), level, config)
            .map_err(|why| text(&why))?;
        universe.with_cell_script_state_mut(HERE, |state| state.gold = 1_000);
        step(&mut universe, Vec::new());
        let body = |universe: &mut Universe, cell, seat| {
            let snapshot = universe.cell_mut(cell)?.snapshot();
            Some(snapshot.body(Seat(seat))?.id)
        };
        let first = body(&mut universe, HERE, 0).ok_or("no first player")?;
        let second = body(&mut universe, HERE, 1).ok_or("no second player")?;
        if !universe.rehome_entity(second, HERE, THERE) {
            return Err("the second player does not go".to_string());
        }
        step(&mut universe, Vec::new());
        step(&mut universe, Vec::new());
        let store = |universe: &mut Universe, cell: CellId| {
            let cell = universe.cell_mut(cell)?;
            let snapshot = cell.snapshot();
            let objects = crate::Instances::in_snapshot(cell.sim().level(), &snapshot);
            let is_store = |entity: &&crate::EntityState| {
                let data = objects.of_entity(entity);
                data.is_some_and(|data| data.tag == STORE)
            };
            Some(snapshot.entities.iter().find(is_store)?.id)
        };
        let here = store(&mut universe, HERE).ok_or("no store here")?;
        let there = store(&mut universe, THERE).ok_or("no store there")?;
        desk.heard();
        let owner = |who| Some(Owner::Holder(who));
        // The first player gives the second one money. Then both buy new blades from the store
        // of their own area.
        let trade = |number, actor, legs| {
            Request::Trade(Trade {
                number,
                actor,
                legs,
            })
        };
        desk.ask(trade(
            1,
            first,
            vec![money(owner(first), owner(second), 400)],
        ));
        let buys = |who, shop| {
            vec![
                money(owner(who), owner(shop), 150),
                items(None, owner(shop), "gem", 3),
                items(None, owner(who), "blade", 1),
            ]
        };
        desk.ask(trade(2, second, buys(second, there)));
        desk.ask(trade(3, first, buys(first, here)));
        // More than the second player has left.
        desk.ask(trade(4, second, vec![money(owner(second), None, 251)]));
        for _ in 0..4 {
            step(&mut universe, Vec::new());
        }
        let heard = desk.heard();
        let answers: Vec<String> = (1..=4)
            .map(|number| outcome(&heard, number).unwrap_or_else(String::new))
            .collect();
        // One player alone cannot move the clock.
        let wait = |seconds| Action::SkipTime { seconds };
        step(&mut universe, vec![(1, wait(7_200))]);
        step(&mut universe, Vec::new());
        let alone = universe.campaign().scripts.mods.skipped_ms;
        step(&mut universe, vec![(0, wait(3_600))]);
        let hash = step(&mut universe, Vec::new());
        let agreed = universe.campaign().scripts.mods.skipped_ms;
        step(&mut universe, Vec::new());
        let skips = desk.skips.lock().map_err(|_| "a check panicked")?.clone();
        // A duel of the two. Each accepts it in the own area. It ends at once, because they are
        // not in the same place.
        desk.heard();
        desk.ask(Request::Faction(FactionRequest::Start(Agreement {
            number: 1,
            kind: AgreementKind::Duel,
            sides: [first, second].map(Owner::Holder),
            ends: Ends::default(),
        })));
        for _ in 0..3 {
            step(&mut universe, Vec::new());
        }
        for seat in [1, 0] {
            let answer = Action::AnswerAgreement {
                number: None,
                accept: true,
            };
            step(&mut universe, vec![(seat, answer)]);
        }
        let hash = [hash, step(&mut universe, Vec::new())];
        step(&mut universe, Vec::new());
        let duel: Vec<String> = (desk.heard().into_iter())
            .filter_map(|(topic, facts)| {
                let word = topic.strip_prefix("relation.agreement.")?;
                let reason = facts.split("reason=").nth(1).unwrap_or("");
                Some(format!("{word} {reason}"))
            })
            .collect();
        let (mut sums, mut blades) = (Vec::new(), Vec::new());
        for cell in [HERE, THERE] {
            let state = universe.cell_script_state(cell).ok_or("no cell")?;
            let of = |who| state.money(PurseId::credits_of(Owner::Holder(who)));
            sums.push([of(first), of(second)]);
            blades.push(state.items.held_by(PARTY).count());
        }
        let shops = [(HERE, here), (THERE, there)].map(|(cell, store)| {
            let state = universe.cell_script_state(cell);
            state.map(|state| {
                let gems = state
                    .items
                    .held_by(store.0)
                    .map(|(_, item)| item.stack)
                    .sum::<u16>();
                (state.money(PurseId::credits_of(Owner::Holder(store))), gems)
            })
        });
        let told = format!(
            "answers {answers:?}, money {sums:?}, blades {blades:?}, stores {shops:?}. Alone a player moved the clock by {alone} ms, together by {agreed} ms, and the system heard {skips:?}. The duel of the two gave {duel:?}."
        );
        let is_right = answers == ["yes", "yes", "yes", refusals::MONEY]
            && sums == [[450, 250]; 2]
            && blades == [2, 2]
            && shops == [Some((150, 3)); 2]
            && (alone, agreed) == (0, 3_600_000)
            && skips == [3_600]
            && duel
                == [
                    format!("asked {MOD}"),
                    format!("started {MOD}"),
                    "ended place".to_string(),
                ];
        Ok((told, is_right, hash))
    };
    let (told, is_right, hash) = run(false)?;
    let again = run(true)?;
    check(
        is_right && again == (told.clone(), is_right, hash),
        format!(
            "{told} The other order of the cells gives the same: {}",
            again.2 == hash
        ),
    )
}

/// The second player wants money of the store in another area, and the project never answers. The
/// money is back in the store when the time of the trade is over. The first area is the primary one.
fn late_in_another_area() -> Result<String, String> {
    const HERE: CellId = CellId(1);
    const THERE: CellId = CellId(2);
    const WAITS_MS: u32 = 10 * TICK_MS;
    let desk = Arc::new(Desk::default());
    let of = Arc::clone(&desk);
    let session = SessionRules {
        own_credits: true,
        approval_ms: Some(WAITS_MS),
        ..SessionRules::default()
    };
    let hooks: MakesHooks = Arc::new(move || asking(&of, session));
    let level = shop()?.with_mods(Some(Arc::new(Profile(hooks))));
    let config = WorldConfig {
        seats: 2,
        ..WorldConfig::one_seat()
    };
    let text = |why: &dyn std::fmt::Debug| format!("{why:?}");
    let mut universe =
        Universe::new_multi_cell(3, HERE, CellFrame::root(HERE), config, level.clone())
            .map_err(|why| text(&why))?;
    let mut tick = 0;
    let mut steps = |universe: &mut Universe, count: u32| {
        for _ in 0..count {
            tick += 1;
            let mut input = TickInput::default();
            for seat in 0..2 {
                input.insert(Seat(seat), Command::default());
            }
            universe.step_with_order(tick, &input, TICK_MS, StepReason::Authority, false);
        }
    };
    steps(&mut universe, 1);
    let config = WorldConfig { seats: 0, ..config };
    universe
        .activate_cell(THERE, CellFrame::root(THERE), level, config)
        .map_err(|why| text(&why))?;
    steps(&mut universe, 1);
    let snapshot = universe.cell_mut(HERE).ok_or("no first area")?.snapshot();
    let second = snapshot.body(Seat(1)).ok_or("no second player")?.id;
    if !universe.rehome_entity(second, HERE, THERE) {
        return Err("the second player does not go".to_string());
    }
    steps(&mut universe, 2);
    let cell = universe.cell_mut(THERE).ok_or("no second area")?;
    let snapshot = cell.snapshot();
    let objects = crate::Instances::in_snapshot(cell.sim().level(), &snapshot);
    let is_store = |entity: &&crate::EntityState| {
        let data = objects.of_entity(entity);
        data.is_some_and(|data| data.tag == STORE)
    };
    let store = snapshot.entities.iter().find(is_store);
    let store = store.ok_or("no store there")?.id;
    let purse = PurseId::credits_of(Owner::Holder(store));
    universe.with_cell_script_state_mut(THERE, |state| state.add_money(purse, 100));
    let has = |universe: &Universe| {
        [HERE, THERE].map(|cell| {
            let state = universe.cell_script_state(cell);
            state.map_or(-1, |state| state.money(purse))
        })
    };
    let before = has(&universe);
    desk.ask(Request::Trade(Trade {
        number: 1,
        actor: second,
        legs: vec![money(
            Some(Owner::Holder(store)),
            Some(Owner::Holder(second)),
            40,
        )],
    }));
    steps(&mut universe, 3);
    let during = (has(&universe), universe.held_trades().len());
    steps(&mut universe, 12);
    let after = (has(&universe), universe.held_trades().len());
    let answer = outcome(&desk.heard(), 1).unwrap_or_default();
    check(
        before == [0, 100]
            && during == ([0, 60], 1)
            && after == ([0, 100], 0)
            && answer == refusals::TIME,
        format!(
            "the purse of the store in the two areas and the trades that wait: {before:?}, {during:?} while the trade waits, and {after:?} after the answer {answer:?}"
        ),
    )
}

/// The two areas of [`Areas`]. The first one is the primary one.
const AREAS: [CellId; 2] = [CellId(1), CellId(2)];
/// The factions of the checks that need some.
const WATCH: InternId = InternId::of("city:faction/watch");
const GUILD: &str = "probe.trader:faction/guild";

/// A universe with two areas. Each has a store and a creature. The first player is in the first
/// area, and the second player is in the second one.
struct Areas {
    universe: Universe,
    desk: Arc<Desk>,
    level: Level,
    tick: u64,
    /// Which area does its tick first. It must make no difference.
    order: bool,
    /// The hash of the universe after the last tick.
    hash: [u8; 32],
    players: [SimId; 2],
    stores: [SimId; 2],
    creatures: [SimId; 2],
}

impl Areas {
    fn new(
        order: bool,
        session: SessionRules,
        change: impl Fn(&mut Hooks) + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let desk = Arc::new(Desk::default());
        let of = Arc::clone(&desk);
        let hooks: MakesHooks = Arc::new(move || {
            let mut hooks = asking(&of, session);
            change(&mut hooks);
            hooks
        });
        let level = with_watch(with_thief(shop()?))?.with_mods(Some(Arc::new(Profile(hooks))));
        let config = WorldConfig {
            seats: 2,
            ..WorldConfig::one_seat()
        };
        let [here, there] = AREAS;
        let universe =
            Universe::new_multi_cell(3, here, CellFrame::root(here), config, level.clone())
                .map_err(|why| why.to_string())?;
        let mut all = Self {
            universe,
            desk,
            level,
            tick: 0,
            order,
            hash: [0; 32],
            players: [SimId(0); 2],
            stores: [SimId(0); 2],
            creatures: [SimId(0); 2],
        };
        all.steps(1);
        all.comes_up()?;
        all.steps(1);
        let snapshot = (all.universe.cell_mut(here).ok_or("no first area")?).snapshot();
        for (seat, player) in (0..).zip(&mut all.players) {
            *player = snapshot.body(Seat(seat)).ok_or("a player is missing")?.id;
        }
        if !all.universe.rehome_entity(all.players[1], here, there) {
            return Err("the second player does not go".to_string());
        }
        all.steps(2);
        for (nth, area) in AREAS.into_iter().enumerate() {
            all.stores[nth] = all.tagged(area, STORE)?;
            all.creatures[nth] = all.tagged(area, "thief")?;
        }
        all.desk.heard();
        Ok(all)
    }

    /// The second area runs, for the first time or again.
    fn comes_up(&mut self) -> Result<(), String> {
        let there = AREAS[1];
        let config = WorldConfig {
            seats: 0,
            ..WorldConfig::one_seat()
        };
        let level = self.level.clone();
        self.universe
            .activate_cell(there, CellFrame::root(there), level, config)
    }

    fn tagged(&mut self, area: CellId, tag: &str) -> Result<SimId, String> {
        let cell = self.universe.cell_mut(area).ok_or("no such area")?;
        let snapshot = cell.snapshot();
        let objects = crate::Instances::in_snapshot(cell.sim().level(), &snapshot);
        let is_it = |entity: &&crate::EntityState| {
            let data = objects.of_entity(entity);
            data.is_some_and(|data| data.tag == tag)
        };
        let found = snapshot.entities.iter().find(is_it);
        Ok(found.ok_or_else(|| format!("no {tag} in an area"))?.id)
    }

    fn step(&mut self, actions: Vec<(u8, Action)>) {
        self.tick += 1;
        let mut input = TickInput::default();
        for seat in 0..2 {
            input.insert(Seat(seat), Command::default());
        }
        for (seat, action) in actions {
            input.act(Seat(seat), action);
        }
        let reason = StepReason::Authority;
        let step = self
            .universe
            .step_with_order(self.tick, &input, TICK_MS, reason, self.order);
        self.hash = step.universe_hash().0;
    }

    fn steps(&mut self, count: u32) {
        for _ in 0..count {
            self.step(Vec::new());
        }
    }

    /// The mod does this in the next tick. The answer is what came of it.
    fn does<T: Send + 'static>(
        &mut self,
        deed: impl FnOnce(&mut ColdCx<'_>) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        let slot = Arc::new(Mutex::new(None));
        let kept = Arc::clone(&slot);
        let deed: Deed = Box::new(move |cx| {
            let made = deed(cx);
            let done = made.as_ref().map(drop).map_err(Clone::clone);
            *kept.lock().expect("no check panicked") = Some(made);
            done
        });
        (self.desk.deeds.lock().map_err(|_| "a check panicked")?).push(deed);
        self.steps(1);
        let made = slot.lock().map_err(|_| "a check panicked")?.take();
        made.ok_or("the system of the mod did not run")?
    }

    /// The mod asks for these changes of factions. The answer is what it hears of them.
    fn asks<const N: usize>(&mut self, requests: [FactionRequest; N]) -> Vec<(String, String)> {
        self.desk.heard();
        for request in requests {
            self.desk.ask(Request::Faction(request));
        }
        self.steps(3);
        self.desk.heard()
    }

    /// The credits of a store in its own area. `None` while the area does not run.
    fn till(&self, nth: usize) -> Option<i64> {
        let state = self.universe.cell_script_state(AREAS[nth])?;
        Some(state.money(PurseId::credits_of(Owner::Holder(self.stores[nth]))))
    }

    /// The universe goes on from its own save.
    fn reload(&mut self) -> Result<(), String> {
        let saved = self.universe.to_head().encode();
        let head = crate::UniverseHead::decode(&saved).map_err(|why| why.to_string())?;
        let policy = crate::UniverseLoadPolicy::default();
        let level = self.level.clone();
        let loaded = Universe::from_head(&head, |_| level.clone(), policy);
        self.universe = loaded.map_err(|why| why.to_string())?.universe;
        Ok(())
    }
}

/// The level knows a faction with one rank, whose members nobody hates yet.
fn with_watch(level: Level) -> Result<Level, String> {
    fn read<T: std::str::FromStr>(text: &str) -> Result<T, String> {
        text.parse()
            .map_err(|_| "the record of the watch is wrong".to_string())
    }
    let watch = read(r#"{"name":"Watch","ranks":{"guard":{"rank":0,"title":"Guard"}}}"#)?;
    let factions = faction_api::FactionCatalog::build([("city:faction/watch", &watch)]);
    let factions = factions.map_err(|why| format!("{why:?}"))?;
    Ok(level.with_faction_records(Arc::new(factions)))
}

/// A system of a mod writes to the components of both players. Each row is in the area of its
/// player, and only there. A run that fails changes nothing in either area.
fn far_components() -> Result<String, String> {
    use sim_core::hooks::ComponentLifetime;
    const NAMES: [(&str, ComponentSync); 3] = [
        ("mark", ComponentSync::AllPeers),
        ("secret", ComponentSync::AuthorityOnly),
        ("rank", ComponentSync::AllPeers),
    ];
    type Rows = [[Vec<(usize, u8)>; 3]; 2];
    let run = |order: bool| -> Result<(String, bool, [u8; 32]), String> {
        let mut all = Areas::new(order, SessionRules::default(), |hooks| {
            hooks.components = (NAMES.iter().zip(0u16..))
                .map(|((name, sync), local_index)| ComponentDescriptor {
                    mod_id: MOD.to_string(),
                    component_id: (*name).to_string(),
                    size: ComponentSize::Fixed(1),
                    sync: *sync,
                    mod_index: 0,
                    local_index,
                })
                .collect();
            let of_game = ComponentLifetime::Game;
            hooks.component_lifetimes.insert((0, 2), of_game);
        })?;
        let [first, second] = all.players;
        // The rows of the two players in the tables of each area.
        let rows = |all: &mut Areas| -> Result<Rows, String> {
            let mut found = Rows::default();
            for (area, found) in AREAS.into_iter().zip(&mut found) {
                let cell = all.universe.cell_mut(area).ok_or("an area is gone")?;
                let tables = cell.sim().mod_components();
                for (local, found) in (0..).zip(found) {
                    let table = tables.index_of(0, local).ok_or("no table")?;
                    for (nth, who) in [first, second].into_iter().enumerate() {
                        found.extend(tables.get(table, who).map(|row| (nth, row[0])));
                    }
                }
            }
            Ok(found)
        };
        // What the players of the second area get of the first component.
        let sent = |all: &mut Areas| -> Result<Vec<(SimId, Vec<u8>)>, String> {
            let cell = all.universe.cell_mut(AREAS[1]).ok_or("an area is gone")?;
            let snapshot = cell.snapshot();
            let mut sections = snapshot.mod_components.iter();
            let mark = sections.find(|section| section.component_id == "mark");
            Ok(mark.map(|section| section.rows.clone()).unwrap_or_default())
        };
        all.does(move |cx| {
            cx.comp_set(0, first, vec![1])?;
            cx.comp_set(0, second, vec![2])?;
            cx.comp_set(1, second, vec![3])?;
            cx.comp_set(2, second, vec![4])
        })?;
        let known = sent(&mut all)?;
        all.steps(1);
        let written = rows(&mut all)?;
        let read = all.does(move |cx| {
            let of = |local, who| cx.comp_get(local, who).map(|row| row[0]);
            Ok([of(0, first), of(0, second), of(1, second), of(2, second)])
        })?;
        let failed = all.does(move |cx| -> Result<(), String> {
            cx.comp_set(0, first, vec![8])?;
            cx.comp_set(0, second, vec![9])?;
            cx.comp_remove(1, second)?;
            cx.comp_set(1, first, vec![7])?;
            Err("on purpose".to_string())
        });
        all.steps(1);
        let after_failure = rows(&mut all)?;
        all.reload()?;
        all.steps(1);
        let after_load = rows(&mut all)?;
        let removed = all.does(move |cx| cx.comp_remove(0, second))?;
        all.steps(1);
        let at_end = rows(&mut all)?;
        let shared = vec![(1, 4)];
        let wanted: Rows = [
            [vec![(0, 1)], Vec::new(), shared.clone()],
            [vec![(1, 2)], vec![(1, 3)], shared],
        ];
        let mut without = wanted.clone();
        without[1][0].clear();
        let is_right = written == wanted
            && known == [(second, vec![2])]
            && read == [Some(1), Some(2), Some(3), Some(4)]
            && failed == Err("on purpose".to_string())
            && after_failure == wanted
            && after_load == wanted
            && removed
            && at_end == without;
        let told = format!(
            "The rows of the two areas are {written:?}. The players of the second area get {known:?}, and the system reads {read:?}. After a run that failed they are {after_failure:?}, after a save {after_load:?}, and at the end {at_end:?}."
        );
        Ok((told, is_right, all.hash))
    };
    let (told, is_right, hash) = run(false)?;
    let again = run(true)?;
    check(
        is_right && again == (told.clone(), is_right, hash),
        format!(
            "{told} The other order of the areas gives the same: {}",
            again.2 == hash
        ),
    )
}

/// Two trades with the store of the second area wait for the project. Then the only player there
/// leaves, and the area is stored. The answer comes while it is away. When it runs again, the
/// store has got its payment or its refund, and it gets it only once.
fn store_away() -> Result<String, String> {
    const WAITS_MS: u32 = 40 * TICK_MS;
    /// The credits of the store, of the second player and of those that wait for somebody, and
    /// the blades and the gems of the store.
    type Has = (Option<i64>, i64, i64, [u32; 2]);
    let run = |answer: Option<bool>, is_saved: bool, order: bool| -> Result<_, String> {
        let session = SessionRules {
            own_credits: true,
            approval_ms: Some(WAITS_MS),
            ..SessionRules::default()
        };
        let mut all = Areas::new(order, session, |_| ())?;
        let [here, there] = AREAS;
        let (second, store) = (all.players[1], all.stores[1]);
        let purse = |who| PurseId::credits_of(Owner::Holder(who));
        let made = all.universe.with_cell_script_state_mut(there, |state| {
            state.add_money(purse(store), 100);
            state.add_money(purse(second), 50);
            state.make_item(&catalog(), "blade", store.0, 1, None)
        });
        made.flatten().ok_or("the store has no blade")?;
        all.steps(1);
        let has = |all: &Areas| -> Has {
            let mods = &all.universe.campaign().scripts.mods;
            let waiting = mods.money.iter();
            let waiting = waiting.filter(|(of, _)| matches!(of.owner, Owner::Character(_)));
            let state = all.universe.cell_script_state(here);
            let held = |template: &str| {
                let items = state.map(|state| state.items.held_by(store.0));
                let items = items.into_iter().flatten();
                let of = items.filter(|(_, item)| item.template == template);
                of.map(|(_, item)| u32::from(item.stack.max(1))).sum()
            };
            (
                all.till(1),
                state.map_or(-1, |state| state.money(purse(second))),
                waiting.map(|(_, amount)| *amount).sum(),
                ["blade", "gem"].map(held),
            )
        };
        let before = has(&all);
        let (me, shop) = (Some(Owner::Holder(second)), Some(Owner::Holder(store)));
        let trades = [
            // The store pays for gems.
            vec![money(shop, me, 40), items(None, shop, "gem", 2)],
            // The player pays for a blade.
            vec![money(me, shop, 30), items(shop, me, "blade", 1)],
        ];
        for (number, legs) in (1..).zip(trades) {
            all.desk.ask(Request::Trade(Trade {
                number,
                actor: second,
                legs,
            }));
        }
        all.steps(3);
        let numbers: Vec<u64> = all.universe.held_trades().keys().copied().collect();
        let during = has(&all);
        if !all.universe.rehome_entity(second, there, here) {
            return Err("the second player does not come back".to_string());
        }
        all.steps(1);
        all.universe.demote_cell(there)?;
        if is_saved {
            all.reload()?;
        }
        let answers = answer.map(|is_yes| {
            let answers = numbers.iter().map(|number| {
                let refusal = (!is_yes).then(|| "banned".to_string());
                let number = *number;
                (0, Action::AnswerTrade { number, refusal })
            });
            answers.collect()
        });
        all.desk.heard();
        all.step(answers.unwrap_or_default());
        // Without an answer the time of the trades ends.
        all.steps(50);
        let heard = all.desk.heard();
        let said = [1, 2].map(|number| outcome(&heard, number).unwrap_or_default());
        let left = all.universe.held_trades().len();
        if is_saved {
            all.reload()?;
        }
        all.comes_up()?;
        all.steps(3);
        let back = has(&all);
        // It goes and comes once more, and nothing is paid twice.
        all.universe.demote_cell(there)?;
        all.steps(2);
        all.comes_up()?;
        all.steps(3);
        let end = has(&all);
        let is_right = before == (Some(100), 50, 0, [1, 0])
            && during == (Some(60), 20, 0, [0, 0])
            && numbers.len() == 2
            && left == 0
            && back == end;
        Ok((is_right, said, end, all.hash))
    };
    let paid: Has = (Some(90), 60, 0, [0, 2]);
    let refunded: Has = (Some(100), 50, 0, [1, 0]);
    let cases = [
        (Some(true), "yes", paid),
        (Some(false), "banned", refunded),
        (None, refusals::TIME, refunded),
    ];
    let mut told = Vec::new();
    let mut is_right = true;
    for (answer, word, wanted) in cases {
        let one = run(answer, false, false)?;
        let other_order = run(answer, false, true)?;
        let saved = run(answer, true, false)?;
        is_right &= one.0 && one.1 == [word, word] && one.2 == wanted;
        is_right &=
            other_order == one && (&saved.0, &saved.1, &saved.2) == (&one.0, &one.1, &one.2);
        told.push(format!(
            "{:?} leaves {:?}, and with two saves {:?}. The steps between were right: {}",
            one.1, one.2, saved.2, one.0
        ));
    }
    check(is_right, told.join(". "))
}

/// The money of a faction disappears with it. That goes for its purse and for what a trade that
/// waits would pay or give back to it. The next faction with the same id begins without money.
fn removed_faction() -> Result<String, String> {
    let session = SessionRules {
        approval_ms: Some(1_000),
        ..SessionRules::default()
    };
    let config = WorldConfig::one_seat();
    let watch = with_watch(shop()?)?;
    let records = Arc::clone(watch.faction_records());
    let mut game = Game::asking(config, session, |level| level.with_faction_records(records))?;
    let player = game.players[0];
    let guild = Owner::Faction(InternId::of(GUILD));
    let create = || FactionRequest::Create {
        id: GUILD.to_string(),
        title: "Guild".to_string(),
        like: WATCH,
    };
    let trade = |game: &Game, number, leg| {
        game.ask(Request::Trade(Trade {
            number,
            actor: player,
            legs: vec![leg],
        }));
    };
    let (me, its) = (Some(Owner::Holder(player)), Some(guild));
    let waiting = |game: &Game| -> Vec<u64> {
        let trades = &game.world.script_state().mods.trades;
        trades.keys().copied().collect()
    };
    let has = |game: &Game| (game.world.script_state().gold, game.money(guild));
    game.ask(Request::Faction(create()));
    game.steps(2);
    trade(&game, 1, money(me, its, 100));
    game.steps(2);
    let answer = |number: u64, is_yes: bool| Action::AnswerTrade {
        number,
        refusal: (!is_yes).then(|| "banned".to_string()),
    };
    let first = *waiting(&game).first().ok_or("no trade waits")?;
    game.step([(0, answer(first, true))]);
    game.steps(2);
    let rich = has(&game);
    // The guild pays 30 credits. The player pays it 20 credits and then 5 credits.
    trade(&game, 2, money(its, me, 30));
    trade(&game, 3, money(me, its, 20));
    trade(&game, 4, money(me, its, 5));
    game.steps(2);
    let numbers = waiting(&game);
    let during = has(&game);
    game.ask(Request::Faction(FactionRequest::Remove {
        faction: InternId::of(GUILD),
    }));
    game.steps(2);
    game.ask(Request::Faction(create()));
    game.steps(2);
    let anew = has(&game);
    let [pays, takes, returns] = numbers[..] else {
        return Err(format!("the trades {numbers:?} wait"));
    };
    game.step([
        (0, answer(pays, false)),
        (0, answer(takes, true)),
        (0, answer(returns, false)),
    ]);
    game.steps(3);
    let end = has(&game);
    let heard: Vec<String> = (game.heard().into_iter())
        .map(|(topic, _)| topic)
        .filter(|topic| topic.starts_with("faction."))
        .collect();
    check(
        rich == (900, 100)
            && during == (875, 70)
            && anew == (875, 0)
            && end == (880, 0)
            && heard == ["faction.created", "faction.removed", "faction.created"],
        format!(
            "The credits of the party and of the guild are {rich:?}, and {during:?} while three trades wait. With a new guild they are {anew:?}, and after the answers {end:?}. The mod heard {heard:?}."
        ),
    )
}

/// A faction looks for a whole group. The mod reads the same for a character as the members of
/// the faction do: they attack exactly those with a bounty. The players are in two areas.
fn looked_for() -> Result<String, String> {
    const GROUP: u32 = 5;
    let session = SessionRules {
        reputation: Belonging::Character,
        ..SessionRules::default()
    };
    let mut all = Areas::new(false, session, |_| ())?;
    let players = all.players;
    let wanted = |of, bounty| FactionRequest::Wanted {
        of,
        faction: WATCH,
        bounty,
    };
    let group = |nth: usize, group| FactionRequest::Group {
        who: players[nth],
        group,
    };
    let disguise = |faction| FactionRequest::Disguise {
        who: players[0],
        faction,
    };
    let guards = all.creatures;
    all.asks(guards.map(|who| FactionRequest::Join {
        who,
        faction: WATCH,
        rank: 0,
    }));
    // The bounties of the group and of both players, and whom the guards of each area attack.
    let look = |all: &mut Areas| {
        all.does(move |cx| {
            let factions = cx.factions()?;
            let of = |owner| factions.wanted(owner, WATCH);
            let [first, second] = players.map(|who| of(Owner::Holder(who)));
            let attacked = [0, 1].map(|nth| {
                let regard = factions.regard(guards[nth], players[nth]);
                regard == Some(Regard::Enemy)
            });
            Ok(([of(Owner::Group(GROUP)), first, second], attacked))
        })
    };
    let quiet = look(&mut all)?;
    all.asks([
        group(0, GROUP),
        group(1, GROUP),
        wanted(Owner::Group(GROUP), Some(300)),
    ]);
    let both = look(&mut all)?;
    all.asks([wanted(Owner::Holder(players[0]), Some(100)), group(1, 0)]);
    let own = look(&mut all)?;
    all.asks([disguise(Some(WATCH))]);
    let hidden = look(&mut all)?;
    all.asks([disguise(None), wanted(Owner::Group(GROUP), None)]);
    let alone = look(&mut all)?;
    all.asks([wanted(Owner::Holder(players[0]), None)]);
    let over = look(&mut all)?;
    let mark = Some(300);
    check(
        quiet == ([None; 3], [false; 2])
            && both == ([mark; 3], [true; 2])
            && own == ([mark, Some(100), None], [true, false])
            && hidden == ([mark, None, None], [false; 2])
            && alone == ([None, Some(100), None], [true, false])
            && over == quiet,
        format!(
            "The bounties of the group and of the two players, and whom the guards attack: {both:?} for the mark of the group. With an own mark, and the second player in no group: {own:?}. In disguise: {hidden:?}. With the own mark alone: {alone:?}. Without marks: {over:?}."
        ),
    )
}

/// A bounty and a war find a creature in another area, and the mod reads how the two stand to
/// each other. A duel with it starts too, and it ends at once because the two are not in the same
/// place.
fn far_agreements() -> Result<String, String> {
    const GROUPS: [u32; 2] = [5, 6];
    let run = |order: bool| -> Result<(String, bool, [u8; 32]), String> {
        let mut all = Areas::new(order, SessionRules::default(), |_| ())?;
        let (players, creatures) = (all.players, all.creatures);
        let far = Owner::Holder(creatures[1]);
        let start = |number, kind, sides| {
            FactionRequest::Start(Agreement {
                number,
                kind,
                sides,
                ends: Ends::default(),
            })
        };
        let words = |heard: Vec<(String, String)>| -> Vec<String> {
            let of = heard.into_iter().filter_map(|(topic, facts)| {
                let word = topic.strip_prefix("relation.agreement.").or_else(|| {
                    let is_refusal = topic == "change.refused";
                    is_refusal.then_some("refused")
                })?;
                let reason = facts.split("reason=").nth(1).unwrap_or("");
                Some(format!("{word} {reason}"))
            });
            of.collect()
        };
        // How the first player stands to the creature and to the second player, and the other
        // way round, and whom it can hurt.
        let look = |all: &mut Areas| {
            all.does(move |cx| {
                let factions = cx.factions()?;
                let pairs = [
                    (players[0], creatures[1]),
                    (creatures[1], players[0]),
                    (players[0], players[1]),
                    (players[1], players[0]),
                ];
                Ok(pairs.map(|(a, b)| (factions.regard(a, b), factions.may_hurt(a, b))))
            })
        };
        let enemy = (Some(Regard::Enemy), Some(true));
        let friend = (Some(Regard::Friend), Some(false));
        all.asks([0, 1].map(|nth| FactionRequest::Group {
            who: players[nth],
            group: GROUPS[0],
        }));
        let before = look(&mut all)?;
        let me = Owner::Holder(players[0]);
        let bounty = words(all.asks([start(1, AgreementKind::Bounty, [me, far])]));
        let hunted = look(&mut all)?;
        let end = |number| FactionRequest::End { number };
        let paid = words(all.asks([end(1)]));
        // The whole group fights the creature, and nobody has to accept that.
        let mine = Owner::Group(GROUPS[0]);
        let war = words(all.asks([start(2, AgreementKind::War, [mine, far])]));
        let fought = look(&mut all)?;
        all.asks([end(2)]);
        let duel = words(all.asks([start(3, AgreementKind::Duel, [me, far])]));
        // The two players are in two groups that fight each other. Both accept it.
        all.asks([FactionRequest::Group {
            who: players[1],
            group: GROUPS[1],
        }]);
        let groups = GROUPS.map(Owner::Group);
        all.asks([start(4, AgreementKind::War, groups)]);
        for seat in [0, 1] {
            let answer = Action::AnswerAgreement {
                number: None,
                accept: true,
            };
            all.step(vec![(seat, answer)]);
        }
        all.steps(2);
        let foes = look(&mut all)?;
        let is_right = before[2..] == [friend; 2]
            && before[0].0 != Some(Regard::Enemy)
            && bounty == [format!("started {MOD}")]
            && hunted[0].1 == Some(true)
            && hunted[0] != before[0]
            && paid == [format!("ended {MOD}")]
            && war == [format!("started {MOD}")]
            && fought == [enemy, enemy, friend, friend]
            && duel == [format!("started {MOD}"), "ended place".to_string()]
            && foes[2..] == [enemy; 2];
        let told = format!(
            "The bounty: {bounty:?}, and then {paid:?}. The war: {war:?}. The duel: {duel:?}. The first player and the creature, and the two players: {before:?} at first, {hunted:?} with the bounty, {fought:?} in the war with the creature, and {foes:?} in the war of the two groups."
        );
        Ok((told, is_right, all.hash))
    };
    let (told, is_right, hash) = run(false)?;
    let again = run(true)?;
    check(
        is_right && again == (told.clone(), is_right, hash),
        format!(
            "{told} The other order of the areas gives the same: {}",
            again.2 == hash
        ),
    )
}

/// The groups 1 and 2 are enemies in every area that has a name.
struct Feud;

impl PlayersRule for Feud {
    fn of(&self, strangers: &Strangers<'_>) -> Regard {
        let mut groups = strangers.groups;
        groups.sort_unstable();
        match groups == [1, 2] && !strangers.area.is_empty() {
            true => Regard::Enemy,
            false => Regard::Neutral,
        }
    }
}

/// A crate says how players in different groups stand to each other. Each client gets its answers
/// with the snapshot.
fn players_by_a_crate() -> Result<String, String> {
    let mut game = Game::hooked(3, |hooks| hooks.players = Some(Arc::new(Feud)))?;
    let players = game.players.clone();
    for (group, who) in (1..).zip(&players) {
        let request = FactionRequest::Group { who: *who, group };
        game.ask(Request::Faction(request));
    }
    game.steps(3);
    let sent = Snapshot::decode(&game.last.encode()).map_err(|why| why.to_string())?;
    let known = sent.standing.allegiances.as_ref();
    let pairs = known.map(|own| own.players.clone()).unwrap_or_default();
    let of = |a: usize, b: usize| {
        (
            players[a].0.min(players[b].0),
            players[a].0.max(players[b].0),
        )
    };
    let mut wanted = [
        (of(0, 1), Regard::Enemy),
        (of(0, 2), Regard::Neutral),
        (of(1, 2), Regard::Neutral),
    ];
    wanted.sort_by_key(|(pair, _)| *pair);
    check(
        pairs == wanted,
        format!("A client knows the pairs {pairs:?}."),
    )
}

/// How much slower than on the computer of the design a time may be. These checks also run on
/// slower computers and beside other programs.
const SLOWER: f64 = 4.0;
/// A time is the fastest of up to so many rounds, because other programs only make a round slower.
/// The rounds end early when the time is below its limit, but there are at least [`LEAST_ROUNDS`].
const ROUNDS: u32 = 12;
const LEAST_ROUNDS: u32 = 3;
/// So long a check waits between two rounds, so that not all of them meet the same busy moment.
const PAUSE: Duration = Duration::from_millis(250);

/// Calls `round` until it gives a time below `limit`, or [`ROUNDS`] times. `round` gives the
/// fastest time until then.
fn fastest(limit: f64, mut round: impl FnMut() -> f64) -> f64 {
    let mut best = round();
    for nth in 1..ROUNDS {
        if nth >= LEAST_ROUNDS && best < limit {
            break;
        }
        std::thread::sleep(PAUSE);
        best = round();
    }
    best
}

/// Characters are on the first, the second or both sides of many agreements. A character knows its
/// agreements as sets of bits, and here a list that is read one after the other says the same.
fn newest_agreement() -> Result<String, String> {
    const PEOPLE: u32 = 40;
    let mut rng = SimRng::new(11, 1);
    let fights: Vec<allegiances::Terms> = (0..200)
        .map(|_| allegiances::Terms::of_number(rng.below(4) as u8).expect("one of four"))
        .collect();
    let mut lists: Vec<Vec<(u16, bool)>> = Vec::new();
    for _ in 0..PEOPLE {
        // Some have few agreements and some have many.
        let rare = 1 + rng.below(60);
        let mut own = Vec::new();
        for nth in 0..200 {
            for is_second in [false, true] {
                if rng.below(rare) == 0 {
                    own.push((nth, is_second));
                }
            }
        }
        lists.push(own);
    }
    let people = (1..).zip(&lists).map(|(id, list)| {
        let mut own = Allegiance {
            id,
            ..Allegiance::default()
        };
        for (nth, is_second) in list {
            own.agreements.insert(*nth, *is_second);
        }
        own
    });
    let all = Allegiances {
        people: people.collect(),
        fights,
        ..Allegiances::default()
    };
    for (own, list) in all.people.iter().zip(&lists) {
        if !own.agreements.iter().eq(list.iter().copied())
            || own.agreements.count() as usize != list.len()
        {
            return Err(format!("{:?} are not {list:?}", own.agreements));
        }
    }
    let mut out = Writer::default();
    encode_allegiances(&all, &mut out);
    let read = decode_allegiances(&mut Reader::new("allegiances", &out.0));
    if read.as_ref().ok() != Some(&all) {
        return Err(format!("a client reads something else: {:?}", read.err()));
    }
    // The side of a character in an agreement. Who is on both sides counts for the second one.
    let side_in = |who: u32, nth: u16| {
        let list = &lists[who as usize - 1];
        let mut sides = list.iter().filter(|(own, _)| *own == nth);
        sides.next_back().map(|(_, is_second)| *is_second)
    };
    let of = |id: u32| Side {
        id,
        faction: 5,
        party: false,
    };
    let (mut ruled, mut hunted, mut nothing) = (0_u32, 0_u32, 0_u32);
    for a in 1..=PEOPLE {
        for b in (1..=PEOPLE).filter(|b| *b != a) {
            let against = (0..200_u16).rev().filter(|nth| {
                let (own, other) = (side_in(a, *nth), side_in(b, *nth));
                own.is_some() && other.is_some() && own != other
            });
            let against: Vec<u16> = against.collect();
            let is_bounty =
                |nth: &&u16| all.fights[usize::from(**nth)] == allegiances::Terms::Bounty;
            let rule = against.iter().find(|nth| !is_bounty(nth));
            let bounty = against.iter().find(is_bounty);
            let found = all.relation((of(a), of(b)), || false, || false);
            let is_right = match (rule, bounty) {
                (Some(nth), _) => {
                    ruled += 1;
                    let is_peace = all.fights[usize::from(*nth)] == allegiances::Terms::Peace;
                    found
                        == Some(if is_peace {
                            Relation::Party
                        } else {
                            Relation::Hostile
                        })
                }
                (None, Some(nth)) => {
                    hunted += 1;
                    match side_in(a, *nth) {
                        Some(false) => found == Some(Relation::Hostile),
                        _ => matches!(found, Some(Relation::Open | Relation::Protected)),
                    }
                }
                (None, None) => {
                    nothing += 1;
                    found == Some(Relation::Outsider { aimed: false })
                }
            };
            if !is_right {
                return Err(format!(
                    "{a} and {b} are {found:?} with the agreements {against:?}"
                ));
            }
        }
    }
    if ruled.min(hunted).min(nothing) == 0 {
        return Err(format!("{ruled}, {hunted} and {nothing} pairs are too few"));
    }
    Ok(format!(
        "Of the pairs of {PEOPLE} characters {ruled} stand to each other as their newest duel, war or peace says. {hunted} have only a bounty between them, and {nothing} have nothing."
    ))
}

/// How long the events of mods take in a tick, and how long one answer of `relation` takes, for a
/// person to read.
pub fn times() -> Result<String, String> {
    let (events, relation) = (time_of_events(0.0)?, time_of_relation(0.0)?);
    Ok(format!(
        "1,024 events for four mods make a tick {events:.3} ms longer, and the design allows 0.15 ms. The question whether two characters are enemies takes {relation:.0} ns, and the design allows 50 ns."
    ))
}

/// The text has no time in it, because the text is equal on every system.
fn event_time() -> Result<String, String> {
    let limit = 0.15 * SLOWER;
    let took = time_of_events(limit)?;
    if took >= limit {
        return Err(format!("1,024 events make a tick {took:.3} ms longer"));
    }
    Ok("Four mods received 256 events each in every tick, and none was dropped. A tick was less than 0.6 ms longer with them.".to_string())
}

fn relation_time() -> Result<String, String> {
    let limit = 50.0 * SLOWER;
    let took = time_of_relation(limit)?;
    if took >= limit {
        return Err(format!("one answer takes {took:.0} ns"));
    }
    Ok("64 characters have 8 factions each and 1,024 agreements with each other. The question whether two of them are enemies took less than 200 ns, and each answer was right.".to_string())
}

/// Four mods hear 256 events each in every tick, which is the most that all mods together get. It
/// gives how much longer a tick is in milliseconds. The design allows 0.15 ms on its own computer.
/// The rounds end when the time is below `limit`.
fn time_of_events(limit: f64) -> Result<f64, String> {
    const MODS: u32 = 4;
    const EACH: u32 = 256;
    const TICKS: u32 = 100;
    let hooks = || {
        let mut hooks = Hooks::default();
        for index in 0..MODS {
            let id = format!("probe.e{index}");
            hooks.mod_ids.insert(index, id.clone());
            hooks.event_hooks.push(EventSubscription {
                key: HookKey {
                    priority: 0,
                    mod_index: index,
                    entry: 0,
                },
                mod_id: id,
                topic_filter: format!("probe.e{index}"),
                hook: Box::new(|_: &DeferredModEvent, _: u16, _: &mut ColdCx<'_>| Ok(())),
            });
        }
        hooks
    };
    let mut game = Game::with(1, Arc::new(Desk::default()), Arc::new(hooks))?;
    game.steps(10);
    let mut time_of = |events: u32| {
        let mut times = Vec::new();
        for _ in 0..TICKS {
            let tick = game.tick;
            let new = (0..events).map(|nth| DeferredModEvent {
                emitter_mod_index: nth % MODS,
                emitter_priority: 0,
                sequence: nth,
                tick,
                cell: CellId::ROOT,
                actors: [None, None],
                topic: format!("probe.e{}", nth % MODS),
                payload: b"number=7\n".to_vec(),
            });
            game.world.deferred_mod_events_mut().extend(new);
            let begun = Instant::now();
            game.step([]);
            times.push(begun.elapsed().as_secs_f64() * 1e3);
        }
        times.sort_by(f64::total_cmp);
        times[times.len() / 2]
    };
    let (mut without, mut with, mut rounds) = (f64::MAX, f64::MAX, 0);
    let took = fastest(limit, || {
        without = without.min(time_of(0));
        with = with.min(time_of(MODS * EACH));
        rounds += 1;
        with - without
    });
    let costs = game.world.mod_costs();
    let received: u64 = costs.iter().map(|cost| cost.events.received).sum();
    let dropped: u64 = costs.iter().map(|cost| cost.events.dropped).sum();
    if received != u64::from(rounds * TICKS * MODS * EACH) || dropped != 0 {
        return Err(format!(
            "the mods received {received} events, and {dropped} were dropped"
        ));
    }
    Ok(took)
}

/// How many nanoseconds one answer of `relation` takes in an area with 64 characters. Each has 8
/// factions, 8 that it fights and 8 friends, and there are 1,024 agreements between them. The
/// design allows 50 ns on its own computer. The rounds end when the time is below `limit`.
fn time_of_relation(limit: f64) -> Result<f64, String> {
    const PEOPLE: u16 = 64;
    const AGREEMENTS: u16 = 1_024;
    let person = |nth: u16| {
        // Nobody shares a label with somebody else, so every list is read to its end.
        let labels = |from: u16| {
            let first = FIRST_LABEL + from + nth * 8;
            (first..first + 8).collect::<Vec<_>>()
        };
        Allegiance {
            id: u32::from(nth) + 1,
            is: labels(0),
            foes: labels(1_000),
            friends: labels(2_000),
            ..Allegiance::default()
        }
    };
    let mut people: Vec<Allegiance> = (0..PEOPLE).map(person).collect();
    for nth in 0..AGREEMENTS {
        let first = nth % PEOPLE;
        let second = (first + 1 + nth / PEOPLE) % PEOPLE;
        for (who, is_second) in [(first, false), (second, true)] {
            people[usize::from(who)].agreements.insert(nth, is_second);
        }
    }
    let allegiances = Allegiances {
        people,
        fights: vec![allegiances::Terms::Fight; usize::from(AGREEMENTS)],
        ..Allegiances::default()
    };
    let mut adjusted = Adjustments::default();
    adjusted.allegiances = Some(Arc::new(allegiances));
    let repute = Repute::at_war([1, 2]);
    let sides: Vec<Side> = (1..=u32::from(PEOPLE))
        .map(|id| Side {
            id,
            faction: 5,
            party: false,
        })
        .collect();
    let (mut enemies, mut asked, mut best) = (0_u32, 0_u32, f64::MAX);
    let took = fastest(limit, || {
        for _ in 0..50 {
            (enemies, asked) = (0, 0);
            let begun = Instant::now();
            for a in &sides {
                for b in &sides {
                    let standing = std::hint::black_box(repute.with(&adjusted));
                    let found = relation(Some(standing), *a, std::hint::black_box(*b));
                    enemies += u32::from(found == Relation::Hostile);
                    asked += 1;
                }
            }
            best = best.min(begun.elapsed().as_secs_f64() * 1e9 / f64::from(asked));
        }
        best
    });
    // Each character has an agreement with 16 others as the first side and with 16 as the second.
    if enemies != u32::from(PEOPLE) * 32 {
        return Err(format!("{enemies} of {asked} pairs are enemies"));
    }
    Ok(took)
}

/// Eight mods with full tables: 32 MiB. The step must not become slower, and a save must take
/// next to nothing on the thread of the simulation.
fn large_tables() -> Result<String, String> {
    const ROWS: u32 = 4_000;
    let hooks = || {
        let mut hooks = Hooks::default();
        for index in 0..8 {
            let id = format!("probe.t{index}");
            hooks.mod_ids.insert(index, id.clone());
            hooks
                .table_specs
                .push(spec(&id, "rows", KeyKind::U64, RowSize::Fixed(1_024), ROWS));
        }
        hooks
    };
    sim_core::tables::check_specs(&hooks().table_specs)?;
    let mut game = Game::with(1, Arc::new(Desk::default()), Arc::new(hooks))?;
    let time_of = |game: &mut Game| {
        let mut times: Vec<f64> = (0..400)
            .map(|_| {
                let begun = Instant::now();
                game.step([]);
                begun.elapsed().as_secs_f64() * 1e3
            })
            .collect();
        times.sort_by(f64::total_cmp);
        times[200]
    };
    let empty = time_of(&mut game);
    {
        let mut kv = game.world.world.resource_mut::<crate::kv::ModKvStore>();
        let tables = &mut kv.data_mut().tables;
        for nth in 0..8 {
            for row in 0..ROWS {
                let key = u64::from(row).to_be_bytes();
                let value = [(row + nth as u32) as u8; 1_024];
                tables
                    .set(nth, &key, &value)
                    .map_err(|why| format!("{why:?}"))?;
            }
        }
    }
    let full = time_of(&mut game);
    let bytes: u64 = {
        let kv = game.world.world.resource::<crate::kv::ModKvStore>();
        kv.data().tables.iter().map(|table| table.bytes()).sum()
    };
    // What the simulation's thread does for a save, and what another thread can do.
    let mut taken = Vec::new();
    for _ in 0..20 {
        let begun = Instant::now();
        let data = game
            .world
            .world
            .resource::<crate::kv::ModKvStore>()
            .data()
            .clone();
        taken.push(begun.elapsed().as_secs_f64() * 1e3);
        drop(data);
    }
    taken.sort_by(f64::total_cmp);
    let digests = |game: &Game| -> Vec<[u8; 32]> {
        let kv = game.world.world.resource::<crate::kv::ModKvStore>();
        kv.data()
            .tables
            .iter()
            .map(|table| table.digest(blake))
            .collect()
    };
    let before = digests(&game);
    game.reload()?;
    let is_same = digests(&game) == before;
    // A snapshot for the other players has no byte of it.
    let mut shared = game.last.clone();
    let (whole, seen) = (shared.split().state(true).len(), shared.hash());
    shared.mod_data = Default::default();
    let bare = shared.split().state(true).len();
    let is_unseen = whole == bare && seen == shared.hash();
    let is_right =
        bytes >= 30 << 20 && is_same && taken[10] < 0.5 && full < empty + 0.5 && is_unseen;
    if !is_right {
        return Err(format!(
            "{bytes} bytes, the same after the save: {is_same}, {} ms for a copy, a tick {empty} ms without and {full} ms with rows, a snapshot {whole} bytes with and {bare} without tables",
            taken[10]
        ));
    }
    check(
        is_right,
        format!(
            "{} MiB in 8 tables. The simulation's thread needed less than 0.5 ms for a save's copy, and a tick was at most 0.5 ms slower than with empty tables. The tables came back from the save the same. The other players get not one byte of them.",
            bytes >> 20,
        ),
    )
}

/// A profile with a mod that does not say that it works with several areas.
struct Bound(Vec<String>);

impl ModHooks for Bound {
    fn hooks(&self) -> Hooks {
        Hooks::default()
    }

    fn digest(&self) -> [u8; 32] {
        [0x5B; 32]
    }

    fn one_area(&self) -> &[String] {
        &self.0
    }
}

/// A world that can have several active areas refuses a mod that works with one area only, and
/// names it. A world with one area takes the mod.
fn one_area() -> Result<String, String> {
    const HERE: CellId = CellId(1);
    let made = |most: u8, names: &[&str]| {
        let names = names.iter().map(|name| (*name).to_string()).collect();
        let level = shop()?.with_mods(Some(Arc::new(Bound(names))));
        let config = WorldConfig::one_seat();
        let made = Universe::new_multi_cell(most, HERE, CellFrame::root(HERE), config, level);
        Ok::<_, String>(made.map(|_| ()).map_err(|why| why.to_string()))
    };
    let several = made(3, &["old.mod", "older.mod"])?;
    let one = made(1, &["old.mod"])?;
    let free = made(3, &[])?;
    let told = several.clone().err().unwrap_or_else(String::new);
    check(
        told.contains("old.mod, older.mod") && one.is_ok() && free.is_ok(),
        format!(
            "With three areas the game says: {told:?}. With one area the result is {one:?}, and without such a mod it is {free:?}."
        ),
    )
}

/// The count of the changed bytes of synced components names a component whose row changes in
/// every tick and a mod that changes too much in a second. Rows that take turns, rows that change
/// once a second and components that only the host knows are no reason for it.
fn synced_changes() -> Result<String, String> {
    use crate::events::MOST_CHANGED_BYTES_PER_SECOND;
    const SECOND: u32 = 1_000 / TICK_MS;
    const NAMES: [(&str, u16, ComponentSync); 4] = [
        ("counter", 4, ComponentSync::AllPeers),
        ("turns", 4, ComponentSync::AllPeers),
        ("large", 512, ComponentSync::AllPeers),
        ("hidden", 4, ComponentSync::AuthorityOnly),
    ];
    // The bytes of the large component that change once a second, and how often it changes.
    let run = |counts: bool, large: usize| -> Result<_, String> {
        let mut game = Game::hooked(2, |hooks| {
            let components = NAMES.iter().zip(0u16..);
            hooks.components = components
                .map(|((name, bytes, sync), local_index)| ComponentDescriptor {
                    mod_id: MOD.to_string(),
                    component_id: (*name).to_string(),
                    size: ComponentSize::Fixed(*bytes),
                    sync: *sync,
                    mod_index: 0,
                    local_index,
                })
                .collect();
        })?;
        let players = [game.players[0], game.players[1]];
        for nth in 0..4 * SECOND {
            let tables = game.world.mod_components_mut();
            let table = |local| tables.index_of(0, local);
            let [counter, turns, big, hidden] = [0, 1, 2, 3].map(table);
            let all = (|| Some((counter?, turns?, big?, hidden?)))();
            let (counter, turns, big, hidden) = all.ok_or("no table")?;
            let now = nth.to_le_bytes().to_vec();
            if counts {
                tables.set(counter, players[0], now.clone());
            }
            tables.set(turns, players[(nth % 2) as usize], now.clone());
            tables.set(hidden, players[0], now);
            if (nth % SECOND) < large as u32 {
                tables.set(big, players[0], vec![nth as u8; 512]);
            }
            game.step([]);
        }
        let costs = game.world.mod_costs();
        let own = costs.into_iter().find(|cost| cost.mod_id == MOD);
        Ok(own.ok_or("the mod has no costs")?.synced)
    };
    let quiet = run(false, 1)?;
    let busy = run(true, 1)?;
    let heavy = run(false, 40)?;
    let names = |of: &crate::events::SyncTally| of.every_tick.iter().cloned().collect::<Vec<_>>();
    check(
        names(&quiet).is_empty()
            && quiet.over == 0
            && quiet.most > 0
            && names(&busy) == ["counter"]
            && busy.over == 0
            && heavy.over >= 2
            && heavy.most > MOST_CHANGED_BYTES_PER_SECOND,
        format!(
            "Rows that take turns: {quiet:?}. With a counter: {busy:?}. With a large component that changes 40 times a second: {heavy:?}. A mod should stay below {MOST_CHANGED_BYTES_PER_SECOND} bytes a second."
        ),
    )
}

/// A crate in native code with hooks. It counts the ticks in the save and tells everybody about
/// each tenth one. It hears of what it told, writes to a component and makes goods cost twice as
/// much.
struct NativeCrate {
    /// How many events it heard, and the character that it marks for each of them.
    heard: Arc<Mutex<(u32, Option<SimId>)>>,
}

const COUNTER: &str = "probe-project.counter";

struct Counting;

impl SystemHook for Counting {
    fn run(&self, _: Work, _: Cursor, _: u64, cx: &mut ColdCx<'_>) -> Called {
        let before = match cx.kv_get(KvSync::AuthorityOnly, "ticks") {
            Some(KvValue::Int(before)) => *before,
            _ => 0,
        };
        let count = before + 1;
        let kept = cx.kv_set(KvSync::AuthorityOnly, "ticks", KvValue::Int(count));
        let mut done = kept.map_err(|why| format!("{why:?}"));
        if count % 10 == 0 {
            done = done.and_then(|()| cx.emit_event("counter.ten", count.to_string().into_bytes()));
        }
        Called {
            fuel: 1_000,
            more: done.map(|()| None),
        }
    }
}

impl sim_world::SimPlugin for NativeCrate {
    fn register_systems(&self, _: &mut bevy_ecs::schedule::Schedule) {}

    fn hooks(&self) -> Option<sim_world::NativeHooks> {
        use sim_core::hooks::{ComponentLifetime, ComponentPlaces, EntityKinds};

        let heard = Arc::clone(&self.heard);
        let hears = move |_: &DeferredModEvent, _: u16, cx: &mut ColdCx<'_>| {
            let mut heard = heard.lock().expect("no check panicked");
            heard.0 += 1;
            (heard.1).map_or(Ok(()), |who| cx.comp_set(0, who, vec![7]))
        };
        Some(sim_world::NativeHooks {
            id: COUNTER.to_string(),
            system: Some(sim_world::NativeSystem {
                cadence: Cadence::EveryTick,
                run_in_dialogue: false,
                on_time_advance: false,
                hook: Arc::new(Counting),
            }),
            events: vec![("counter.*".to_string(), Box::new(hears))],
            prices: vec![Arc::new(Markup {
                percent: 200,
                fails: false,
            })],
            components: vec![sim_world::NativeComponent {
                id: "mark".to_string(),
                size: ComponentSize::Fixed(1),
                sync: ComponentSync::AllPeers,
                lifetime: ComponentLifetime::Entity,
                places: ComponentPlaces::default(),
                on: EntityKinds::ALL,
            }],
            values: Some(KvNamespaceSpec::default_for(COUNTER)),
            ..sim_world::NativeHooks::default()
        })
    }
}

const SHELF: &str = "probe-project.shelf";
const READER: &str = "probe-project.reader";

/// A crate that keeps a number and tells it to whoever asks. Its version 2 keeps ten times the
/// number that version 1 kept.
struct Shelf {
    version: u32,
}

struct ShelfService;

impl NativeService for ShelfService {
    fn call(&self, request: RpcRequest<'_>, cx: &mut ColdCx<'_>) -> Result<Vec<u8>, i32> {
        if request.method_id != services::method("count") {
            return Err(services::RPC_ERR_UNKNOWN_METHOD);
        }
        // A service can change nothing.
        if (cx.kv_set(KvSync::AuthorityOnly, "kept", KvValue::Int(0))).is_ok() {
            return Err(services::RPC_ERR_READ_ONLY);
        }
        let kept = int_of(cx.kv_get(KvSync::AuthorityOnly, "kept"));
        Ok((kept + i64::from(request.payload[0]))
            .to_le_bytes()
            .to_vec())
    }
}

fn int_of(value: Option<&KvValue>) -> i64 {
    match value {
        Some(KvValue::Int(value)) => *value,
        _ => 0,
    }
}

impl sim_world::SimPlugin for Shelf {
    fn register_systems(&self, _: &mut bevy_ecs::schedule::Schedule) {}

    fn hooks(&self) -> Option<sim_world::NativeHooks> {
        let upgrade = |from: u32, _: u32, cx: &mut ColdCx<'_>| {
            let kept = int_of(cx.kv_get(KvSync::AuthorityOnly, "kept"));
            // A new game begins with 5.
            let kept = if from == 0 { 5 } else { kept * 10 };
            let done = cx.kv_set(KvSync::AuthorityOnly, "kept", KvValue::Int(kept));
            done.map_err(|why| format!("{why:?}"))
        };
        Some(sim_world::NativeHooks {
            id: SHELF.to_string(),
            services: vec![(format!("{SHELF}@1"), Arc::new(ShelfService))],
            schema_version: self.version,
            save_upgrade: Some(Box::new(upgrade)),
            values: Some(KvNamespaceSpec::default_for(SHELF)),
            ..sim_world::NativeHooks::default()
        })
    }
}

/// A crate that asks the shelf in each tick and keeps the answer. It also asks itself, and that is
/// refused.
struct ShelfReader;

struct Asks(Services);

impl SystemHook for Asks {
    fn run(&self, _: Work, _: Cursor, _: u64, cx: &mut ColdCx<'_>) -> Called {
        let mut ask = |interface: &str, method| {
            let answer = self.0.ask((interface, method), &[1], cx);
            answer.map(|bytes| i64::from_le_bytes(bytes.try_into().unwrap_or_default()))
        };
        let shelf = format!("{SHELF}@1");
        let answers = [
            ask(&shelf, "count").unwrap_or(-100),
            ask(&shelf, "nothing").map_or_else(i64::from, |_| 0),
            ask(&format!("{READER}@1"), "count").map_or_else(i64::from, |_| 0),
        ];
        let mut done = Ok(());
        for (nth, answer) in answers.into_iter().enumerate() {
            let kept = cx.kv_set(
                KvSync::AuthorityOnly,
                &format!("answer_{nth}"),
                KvValue::Int(answer),
            );
            done = done.and(kept.map_err(|why| format!("{why:?}")));
        }
        Called {
            fuel: 1_000,
            more: done.map(|()| None),
        }
    }
}

impl sim_world::SimPlugin for ShelfReader {
    fn register_systems(&self, _: &mut bevy_ecs::schedule::Schedule) {}

    fn hooks(&self) -> Option<sim_world::NativeHooks> {
        let services = Services::default();
        Some(sim_world::NativeHooks {
            id: READER.to_string(),
            asks: Some(services.clone()),
            services: vec![(format!("{READER}@1"), Arc::new(ShelfService))],
            system: Some(sim_world::NativeSystem {
                cadence: Cadence::EveryTick,
                run_in_dialogue: false,
                on_time_advance: false,
                hook: Arc::new(Asks(services)),
            }),
            values: Some(KvNamespaceSpec::default_for(READER)),
            ..sim_world::NativeHooks::default()
        })
    }
}

/// A crate asks the service of another crate. A save keeps the version of a crate, a newer version
/// converts what the save has, and an older version refuses the save.
fn native_services() -> Result<String, String> {
    let with = |level: Level, version: u32| {
        let shelf: Arc<dyn sim_world::SimPlugin> = Arc::new(Shelf { version });
        level.with_stage_plugins(vec![shelf, Arc::new(ShelfReader)])
    };
    let session = SessionRules::default();
    let first = |version| {
        Game::asking(WorldConfig::one_seat(), session, |level| {
            with(level, version)
        })
    };
    let mut game = first(1)?;
    game.world
        .run_cold_tx(
            SHELF,
            u32::from(sim_world::native_hooks::FIRST_NATIVE),
            0,
            false,
            |cx| cx.kv_set(KvSync::AuthorityOnly, "kept", KvValue::Int(4)),
        )
        .map_err(|why| format!("{why:?}"))?;
    game.steps(2);
    let answers = |world: &SimWorld| {
        [0, 1, 2].map(|nth| {
            let key = format!("answer_{nth}");
            int_of(world.mod_kv().get(READER, KvSync::AuthorityOnly, &key))
        })
    };
    let asked = answers(&game.world);
    let save = game.saved()?;
    let rules = || Arc::new(rules::RuleBook::defaults());
    let newer = first(2)?.level.clone();
    let mut world = save.world_with_rules(&newer, 1, None, rules())?;
    let converted = int_of(world.mod_kv().get(SHELF, KvSync::AuthorityOnly, "kept"));
    let kept = world.saved_mods();
    let save = crate::Save {
        snapshot: world.snapshot(),
        script: world.script_state().clone(),
        level: world.level().id(),
        mods: kept,
        ..save
    };
    let older = save.world_with_rules(&game.level, 1, None, rules()).err();
    let unknown = i64::from(services::RPC_ERR_UNKNOWN_METHOD);
    let cycle = i64::from(services::RPC_ERR_CYCLE);
    check(
        asked == [5, unknown, cycle] && converted == 40 && older.is_some(),
        format!(
            "The shelf has 4, and the answer to 1 more is {}. The errors for an unknown method and for a question to itself are {:?}. Version 2 made {converted} of the 4. Version 1 refuses the newer save: {older:?}.",
            asked[0],
            &asked[1..]
        ),
    )
}

/// What is not the same in two worlds, for the text of a check.
fn differences(a: &crate::Snapshot, b: &crate::Snapshot) -> Vec<&'static str> {
    let parts = [
        ("entities", a.entities == b.entities),
        ("goods", a.goods == b.goods),
        ("spawned things", a.spawned == b.spawned),
        (
            "random numbers",
            (&a.shared, &a.authority) == (&b.shared, &b.authority),
        ),
        (
            "components of mods",
            (&a.mod_components, &a.authority_components)
                == (&b.mod_components, &b.authority_components),
        ),
        (
            "values of mods",
            (&a.mod_kv, &a.authority_kv) == (&b.mod_kv, &b.authority_kv),
        ),
        (
            "events of mods",
            a.deferred_mod_events == b.deferred_mod_events,
        ),
        ("tables of mods", a.mod_data == b.mod_data),
    ];
    let other = parts.into_iter().filter(|(_, is_same)| !is_same);
    other.map(|(name, _)| name).collect()
}

/// The hooks of a crate run beside those of a mod. A loaded game goes on like the one that was
/// saved. A world that is made from a snapshot has the hooks too, and what the crate and the mods
/// keep is in the snapshot. The purses and the open store of this game are not in a snapshot,
/// because they belong to the state of the scripts, and only a save has that.
fn native_crate() -> Result<String, String> {
    let heard = Arc::new(Mutex::new((0, None)));
    let own = NativeCrate {
        heard: Arc::clone(&heard),
    };
    let mut game = Game::asking(
        WorldConfig::one_seat(),
        SessionRules::default(),
        move |level| level.with_stage_plugins(vec![Arc::new(own) as Arc<dyn sim_world::SimPlugin>]),
    )?;
    let ticks = |world: &SimWorld| {
        let value = world.mod_kv().get(COUNTER, KvSync::AuthorityOnly, "ticks");
        value.cloned()
    };
    heard.lock().expect("no check panicked").1 = Some(game.players[0]);
    let store = game.store;
    game.give(store.0, "blade", 1, false)?;
    game.open_store(game.players[0]);
    game.steps(30);
    let price = game.last.goods.offer(game.players[0].0, true, "blade");
    let told: Vec<_> = game.heard();
    let of_mod = told.iter().filter(|(topic, _)| topic == "counter.ten");
    let of_mod = of_mod.count();
    let of_crate = heard.lock().expect("no check panicked").0;
    let marks = game.world.mod_components().to_sections().0;
    let is_marked = marks.iter().any(|of| of.mod_id == COUNTER);
    let before = ticks(&game.world);
    let mut bare = SimWorld::from_snapshot(&game.world.snapshot(), game.level.clone())
        .map_err(|why| why.to_string())?;
    let mut loaded =
        (game.saved()?.world_as_saved(game.level.clone())).map_err(|why| why.to_string())?;
    let mut input = TickInput::default();
    input.insert(Seat(0), Command::default());
    bare.advance_only(game.tick + 1, &input, TICK_MS, StepReason::Authority);
    let after = ticks(&bare);
    let of_mods = ["components of mods", "values of mods", "events of mods"];
    let mut lost = Vec::new();
    let mut parted = None;
    for nth in 0..30 {
        let tick = game.tick + 1;
        loaded.advance_only(tick, &input, TICK_MS, StepReason::Authority);
        game.step([]);
        let (own, other) = (game.world.snapshot(), loaded.snapshot());
        if nth == 0 {
            lost = differences(&own, &bare.snapshot());
            lost.retain(|part| of_mods.contains(part));
        }
        let is_same = own.hash() == other.hash() && own.authority_hash() == other.authority_hash();
        if parted.is_none() && !is_same {
            parted = Some((nth + 1, differences(&own, &other)));
        }
    }
    let counted = |value: &Option<KvValue>| match value {
        Some(KvValue::Int(count)) => *count,
        _ => 0,
    };
    check(
        of_mod >= 3
            && of_crate >= 3
            && is_marked
            && price == Some(2 * BLADE * 110 / 100)
            && counted(&after) == counted(&before) + 1
            && lost.is_empty()
            && parted.is_none(),
        format!(
            "The crate counted {before:?} ticks and heard {of_crate} events. The mod heard {of_mod} of them. The component is on a character: {is_marked}. A blade with a price of {} costs {price:?}. After a snapshot the count is {after:?}, and these things of mods were lost: {lost:?}. The first of 30 ticks in which a loaded game was not the same, and what was different: {parted:?}.",
            BLADE * 110 / 100
        ),
    )
}
