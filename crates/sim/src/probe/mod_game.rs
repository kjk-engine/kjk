//! A game with a shop, some players and a mod, which the checks of mods play. The mod is native
//! code, and a check can put the mods of a profile in its place. The checks of the simulation
//! (`sim_probes::mod_probes` and others) and those of `session` use it.

use std::sync::{Arc, Mutex};

use sim_core::campaign::{Owner, PurseId, Request, SessionRules, Whereabouts};
use sim_core::cold_cx::{ColdCx, DeferredModEvent};
use sim_core::events::EventSubscription;
use sim_core::hooks::HookKey;
use sim_core::systems::{Cadence, Called, Cursor, System, SystemHook, Work};
use sim_core::{CellId, SimId};

use crate::action::Action;
use crate::combat::Relation;
use crate::combat::sheet::factions;
use crate::hooks::{Hooks, ModHooks};
use crate::input::{Command, Seat};
use crate::inventory::{Catalog, ItemFacts, PARTY, Terms};
use crate::module::{ObjectData, ObjectKind, Placement, Side, relation};
use crate::notice::Notice;
use crate::world::SimWorld;
use crate::{Level, Snapshot, StepReason, TickInput, WorldConfig};

/// The routines that the requests of mods use.
pub const CATALOG: &str = r#"
// 0
void AddJournalQuestEntry(string szPlotID, int nState, int bAllowOverrideHigher=FALSE);
// 1
void DestroyObject(object oDestroy, float fDelay=0.0f, int bNoFade = FALSE, float fDelayUntilFade = 0.0f);
"#;
pub const TICK_MS: u32 = 8;
pub const MOD: &str = "probe.trader";
pub const STORE: &str = "shop";
/// What a blade is worth.
pub const BLADE: u32 = 100;

pub fn catalog() -> Catalog {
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
pub fn shop() -> Result<Level, String> {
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
pub fn shop_without_scripts() -> Result<Level, String> {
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
pub struct Desk {
    /// What the mod asks for in its next run.
    pub asks: Mutex<Vec<Request>>,
    /// The events that it heard: the topic and the facts.
    pub heard: Mutex<Vec<(String, String)>>,
    /// The seconds of the time skips that it heard of.
    pub skips: Mutex<Vec<u32>>,
    /// The characters and things that it looks for, by their tag, and what it found of each.
    pub looks: Mutex<Vec<(String, Vec<Whereabouts>)>>,
    /// What the mod does in its next run. An error is one of the whole run.
    pub deeds: Mutex<Vec<Deed>>,
}

pub type Deed = Box<dyn FnOnce(&mut ColdCx<'_>) -> Result<(), String> + Send>;

impl Desk {
    pub fn ask(&self, request: Request) {
        self.asks.lock().expect("no check panicked").push(request);
    }

    pub fn heard(&self) -> Vec<(String, String)> {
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

pub type MakesHooks = Arc<dyn Fn() -> Hooks + Send + Sync>;

/// A profile whose hooks a check makes.
pub struct Profile(pub MakesHooks);

impl ModHooks for Profile {
    fn hooks(&self) -> Hooks {
        (self.0)()
    }

    fn digest(&self) -> [u8; 32] {
        [0x5A; 32]
    }
}

/// The hooks of the mod that asks for what the desk has and writes down what it hears.
pub fn asking(desk: &Arc<Desk>, session: SessionRules) -> Hooks {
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

/// A game with a shop and some players.
pub struct Game {
    pub world: SimWorld,
    pub level: Level,
    pub desk: Arc<Desk>,
    pub tick: u64,
    seats: u8,
    pub players: Vec<SimId>,
    pub store: SimId,
    pub last: Snapshot,
    pub told: Vec<(Seat, Notice)>,
}

impl Game {
    pub fn new(seats: u8, session: SessionRules) -> Result<Self, String> {
        let desk = Arc::new(Desk::default());
        let of = Arc::clone(&desk);
        Self::with(seats, desk, Arc::new(move || asking(&of, session)))
    }

    pub fn with(seats: u8, desk: Arc<Desk>, hooks: MakesHooks) -> Result<Self, String> {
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

    pub fn of_level(config: WorldConfig, desk: Arc<Desk>, level: Level) -> Result<Self, String> {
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
    pub fn act(&mut self, actions: Vec<Action>) {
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
