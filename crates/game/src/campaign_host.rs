//! A campaign whose ships fly from planet to planet (`[space] flight = true` in the `mod.toml`
//! of a mod).
//!
//! A game of KOTOR or TSL steps one area, and the host stops the world for the next one
//! (`sim_host`). A campaign with flight needs more than that: a ship leaves its area, open space
//! is around it, and other areas run while it flies. So the game starts a host with a universe
//! on a thread of its own (`own_host`) and joins it, as it does for the space stage. The story
//! goes on in every area where somebody is.
//!
//! A save has the same world as every other save, which is the cell with the player's character.
//! Beside it is the file [`FILE`] with the whole universe. A game without flight reads only the
//! first one. A save without the second one, for example of the same game before the mod was
//! added, goes on from its one area.
//!
//! Two rules of `[session]` in the `mod.toml` need the same host without any flight. These are
//! guests with characters of their own (`guests = "character"`), and a new module that not
//! everybody goes to (`new_module`). In such a campaign nothing happens in open space.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::AtomicU8;

use net::session::msg::InstallRequest;
use net::session::server::SeatKey;
use sim::{
    Announcement, CellId, CellWorld, InGalaxy, Kind, Level, Origin, Save, Seat, SimWorld, Snapshot,
    Universe, UniverseHead, UniverseLoadPolicy, UniverseMode, WorldConfig,
};
use sim_core::campaign::GuestPlays;
use sim_core::universe::TransitionRule;
use sim_core::wire::{ByteReader, DecodeError, Writer};
use space_api::Spot;

use vfs::Discovery;

use crate::campaign_cells::{self, CampaignCells, FIRST, Known, Players};
use crate::lifecycle::Installer;
use crate::own_host::{self, Joins, OwnHost, Spec};
use crate::play;
use crate::profile::LoadedProfile;
use crate::settings::Settings;
use crate::sim_host::SimSetup;
use crate::solo::OpenNet;

/// The file with the universe in the folder of a save.
pub const FILE: &str = "universe.kjku";
const FORMAT: &str = "the universe of a save";
const MAGIC: &[u8; 4] = b"KJKU";
const VERSION: u32 = 1;

/// Whether ships fly in a campaign with the mods of `profile`.
pub fn flies(profile: Option<&LoadedProfile>) -> bool {
    let mods = profile.into_iter().flat_map(|loaded| &loaded.solved_mods);
    mods.into_iter().any(|own| own.manifest.space.flight)
}

/// Whether a campaign with the mods of `profile` needs a host with a universe.
fn needs_universe(profile: Option<&LoadedProfile>) -> bool {
    let mods = profile.into_iter().flat_map(|loaded| &loaded.solved_mods);
    let rules = session::mod_campaign::session_rules(mods.map(|own| &own.manifest));
    flies(profile)
        || rules.guests == GuestPlays::Character
        || rules.new_module != TransitionRule::Everybody
}

/// Whether `options` start such a campaign. A stage that is no area of the game does not.
pub fn has_universe(options: &play::Options<'_>) -> bool {
    let is_area =
        options.save.is_some() || options.story.is_some() || crate::stage::is_area(options.stage);
    is_area && options.replay.is_none() && needs_universe(options.profile.as_deref())
}

/// What the player reads who loads a save from open space without a mod whose ships fly.
pub const MADE_IN_SPACE: &str = "This save was made in space, in a game with a mod whose ships fly. Turn on that mod in your profile and load the save again.";

/// Refuses the save `id` when the player's character is in open space and no ship flies with the
/// mods of this session (`flies`). Without the mod there is no such place.
pub fn check_space(id: &str, flies: bool) -> Result<(), String> {
    read(id).map_or(Ok(()), |saved| saved.needs_flights(flies))
}

/// The part of a save that only a campaign with flight has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Saved {
    /// The BLAKE3 hash of the world in the same save.
    pub world: [u8; 32],
    /// The cell that this world is.
    pub home: CellId,
    /// The modules that have a cell.
    pub known: BTreeMap<CellId, InstallRequest>,
    /// The seats of guests with characters of their own. The key says whose seat it is.
    pub keys: Vec<(Seat, SeatKey)>,
    /// The universe, as `UniverseHead::encode` makes it.
    pub head: Vec<u8>,
}

impl Saved {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Writer::default();
        out.bytes(MAGIC);
        out.u32(VERSION);
        out.bytes(&self.world);
        out.u32(self.home.0);
        out.u32(self.known.len() as u32);
        for (cell, request) in &self.known {
            out.u32(cell.0);
            out.string(&request.game);
            out.string(&request.module);
            out.string(&request.arrival);
            out.u8(request.seats);
            out.u8(request.players);
        }
        out.u8(self.keys.len() as u8);
        for (seat, key) in &self.keys {
            out.u8(seat.0);
            out.bytes(&key.0);
        }
        out.section(&self.head);
        out.0
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, DecodeError> {
        let mut r = ByteReader::new(FORMAT, bytes);
        r.header(MAGIC, VERSION)?;
        let world = r.array()?;
        let home = CellId(r.u32()?);
        let mut known = BTreeMap::new();
        for _ in 0..r.u32()? {
            let cell = CellId(r.u32()?);
            let request = InstallRequest {
                game: r.string()?,
                module: r.string()?,
                arrival: r.string()?,
                seats: r.u8()?,
                players: r.u8()?,
            };
            known.insert(cell, request);
        }
        let keys = (0..r.u8()?)
            .map(|_| Ok((Seat(r.u8()?), SeatKey(r.array()?))))
            .collect::<Result<_, DecodeError>>()?;
        let len = r.u32()? as usize;
        let head = r.take(len)?.to_vec();
        r.finish()?;
        Ok(Self {
            world,
            home,
            known,
            keys,
            head,
        })
    }

    /// Whether the player's character is in a cell of open space.
    fn is_in_space(&self) -> Result<bool, String> {
        let head = UniverseHead::decode(&self.head).map_err(|why| why.to_string())?;
        Ok(head.space.like(self.home) != self.home)
    }

    /// Refuses the save when it was made in space and no ship flies in this session (`flies`).
    fn needs_flights(&self, flies: bool) -> Result<(), String> {
        match !flies && self.is_in_space()? {
            true => Err(MADE_IN_SPACE.to_string()),
            false => Ok(()),
        }
    }

    /// The area in which the players begin who load the save. A save that was made in space
    /// begins in the area that the space belongs to.
    pub fn begins(&self) -> Result<InstallRequest, String> {
        let head = UniverseHead::decode(&self.head).map_err(|why| why.to_string())?;
        let known = self.known.get(&head.space.like(self.home));
        Ok(known
            .ok_or("the save does not say where it begins")?
            .clone())
    }
}

/// The universe in the save `id`. There is none in a save of a campaign without flight, and one
/// that does not belong to the world of the save does not count.
pub fn read(id: &str) -> Option<Saved> {
    let folder = crate::save_view::folder()?.join(id);
    let bytes = std::fs::read(folder.join(FILE)).ok()?;
    let saved = Saved::decode(&bytes)
        .inspect_err(|why| bevy::log::warn!(target: "saves", id, "{why}"))
        .ok()?;
    let world = std::fs::read(folder.join(saves::WORLD)).ok()?;
    let belongs = *blake3::hash(&world).as_bytes() == saved.world;
    if !belongs {
        bevy::log::warn!(target: "saves", id, "the universe of the save belongs to another save");
    }
    belongs.then_some(saved)
}

/// The settings of the player whose game hosts, in a new world or one of a save.
pub fn set(world: &mut SimWorld, settings: Option<&Settings>) {
    let Some(settings) = settings else {
        world.set_targeted_blocks(crate::settings::targeted_blocks_from_env());
        return;
    };
    let duel = settings.duel();
    world.set_saber_rules(duel.rules);
    world.set_targeted_blocks(duel.targeted);
    world.set_damage_taken(settings.damage_taken());
    choose(world, settings);
}

/// The settings that also apply when the player changes them during the game.
fn choose(world: &mut SimWorld, settings: &Settings) {
    world.set_show_replies(settings.on(ui::screens::options::SHOW_REPLIES));
    let defaults = world.hooks().mod_settings.clone();
    if !defaults.is_empty() {
        let values = session::combat_mode::filter_mod_settings(settings.values());
        let own = world.mod_settings_mut();
        session::combat_mode::apply_ui_mod_settings(&values, &defaults, own);
    }
}

/// The options of the mods and the choice to show replies, in every area that runs. An area that
/// begins to run later takes them from the others.
pub fn set_choices(universe: &mut Universe, settings: &Settings) {
    for cell in universe.active_cell_ids() {
        if let Some(cell) = universe.cell_mut(cell) {
            choose(cell.sim_mut(), settings);
        }
    }
}

/// What the player's own game has to know of a campaign that its host plays.
#[derive(Clone)]
pub struct About {
    pub known: Known,
    /// How many players play now, which the host keeps up to date.
    pub players: Arc<AtomicU8>,
    /// What the areas that nobody has been to begin with.
    pub config: WorldConfig,
    /// Whether ships fly in it.
    pub flies: bool,
}

/// A campaign with flight before the first tick of its host.
pub struct Campaign {
    pub universe: Universe,
    pub cells: CampaignCells,
    pub about: About,
    /// The area in which players begin whose game was in another campaign, and its world. They
    /// load it before they are told of the universe.
    pub first: (Announcement, Snapshot),
    /// The seats that are kept for guests with characters of their own ([`Saved::keys`]).
    pub keys: Vec<(Seat, SeatKey)>,
}

/// The session in which a save is loaded.
pub struct Session {
    /// The last tick. The ticks of the campaign go on from there.
    pub tick: u64,
    /// As [`About::players`].
    pub players: Arc<AtomicU8>,
}

impl Campaign {
    /// The campaign goes on from `world`, which is one area. `config` is what the areas that
    /// nobody has been to begin with, and with `flies` ships fly between them. `players` is that
    /// of the session that already runs, if there is one ([`About::players`]).
    pub fn of_world(
        mut world: SimWorld,
        installer: &Arc<Installer>,
        (config, flies): (WorldConfig, bool),
        players: Option<Arc<AtomicU8>>,
    ) -> Result<Self, String> {
        let snapshot = world.snapshot();
        let level = world.level().clone();
        let first = Announcement::new(&level, None, &snapshot);
        let first = first.ok_or("the campaign does not begin in an area of the game")?;
        let request = InstallRequest {
            arrival: String::new(),
            ..InstallRequest::of(&first)
        };
        let left = snapshot.stash.iter().map(|left| &left.place);
        let left = left.map(|place| (place.module.to_ascii_lowercase(), place.players));
        let players = Players {
            now: players.unwrap_or_else(|| Arc::new(AtomicU8::new(1))),
            before: left.collect(),
            seats: snapshot.seats(),
        };
        let known = Known::new([(FIRST, request)].into());
        let config = WorldConfig {
            seats: snapshot.seats(),
            ..config
        };
        let new_module = world.hooks().session.new_module;
        let cell = CellWorld::from_sim(FIRST, world);
        let mut universe = Universe::from_single_cell(cell, config.seed);
        let mode = UniverseMode::multi_cell(sim::cells_for(config.seats));
        (mode.and_then(|mode| universe.set_mode(mode))).map_err(|why| why.to_string())?;
        universe.set_transition_rule(new_module);
        if let Some(site) = level.universe().landable_in(level.name()) {
            universe.set_home_in_space(Some(Origin::At(site.of)));
        }
        let active = &[FIRST];
        Ok(Self::new(
            universe,
            installer,
            (known, active),
            (players, config, flies),
            (first, snapshot),
        ))
    }

    /// The campaign goes on as it was `saved`, by the `settings` of the player whose game hosts.
    /// This loads every area that ran. `session` is the one that already runs, if there is one.
    /// With `party` other players play than those in the save: the world of the save as they
    /// play it, and how many they can be.
    pub fn of_saved(
        saved: &Saved,
        (installer, rules): (&Arc<Installer>, &Arc<rules::RuleBook>),
        (config, flies): (WorldConfig, bool),
        settings: Option<&Settings>,
        party: Option<(&Save, u8)>,
        session: Option<Session>,
    ) -> Result<Self, String> {
        saved.needs_flights(flies)?;
        let mut head = UniverseHead::decode(&saved.head).map_err(|why| why.to_string())?;
        head.primary_cell = saved.home;
        if let Some(session) = &session {
            head.tick = session.tick;
        }
        let like: BTreeSet<CellId> = (head.active_cells.keys())
            .map(|cell| head.space.like(*cell))
            .collect();
        let mut levels = BTreeMap::new();
        for cell in &like {
            let request = saved.known.get(cell);
            let request =
                request.ok_or(format!("the save does not say what cell {} is", cell.0))?;
            levels.insert(*cell, campaign_cells::level(installer, request)?);
        }
        let of = |cell: CellId| levels[&cell].clone();
        let policy = UniverseLoadPolicy::default();
        let loaded = Universe::from_head_with_rules(&head, of, policy, Arc::clone(rules));
        let mut universe = loaded.map_err(|why| why.to_string())?.universe;
        if let Some((save, seats)) = party {
            let home = universe.cell(saved.home);
            let level = home.ok_or("the save does not have its own area")?;
            let level = level.sim().level().clone();
            let (tick, rules) = (Some(head.tick), Arc::clone(rules));
            let (world, _) = play::from_save(save, &level, seats, tick, rules)?;
            universe.put_world(saved.home, world)?;
        }
        for cell in universe.active_cell_ids() {
            if let Some(cell) = universe.cell_mut(cell) {
                set(cell.sim_mut(), settings);
            }
        }
        let primary = head.primary_cell;
        let area = &levels[&head.space.like(primary)];
        let world = universe.cell_mut(primary);
        let mut after = world
            .ok_or("the first cell of the save does not run")?
            .snapshot();
        let seats = after.seats();
        (universe.set_most_cells(sim::cells_for(seats))).map_err(|why| why.to_string())?;
        let config = WorldConfig { seats, ..config };
        if head.space.like(primary) != primary {
            // The save was made in space. The players load the area that the space is like first,
            // because a session begins in an area. This area has the clock of the save, because a
            // jump of the time would count as time that somebody played.
            let world = SimWorld::new_with_rules(config, area.clone(), Arc::clone(rules));
            let mut world = world.map_err(|why| why.to_string())?;
            let (tick, time_ms) = (after.tick, after.time_ms);
            after = world.snapshot();
            (after.tick, after.time_ms) = (tick, time_ms);
            look_as_in(&mut universe, &mut after);
        }
        let first = Announcement::new(area, None, &after).ok_or("the save is in no area")?;
        let now = session.map(|session| session.players);
        let players = Players {
            now: now.unwrap_or_else(|| Arc::new(AtomicU8::new(1))),
            before: BTreeMap::new(),
            seats,
        };
        let running: Vec<CellId> = (head.active_cells.keys())
            .filter(|cell| saved.known.contains_key(cell))
            .copied()
            .collect();
        let campaign = Self::new(
            universe,
            installer,
            (Known::new(saved.known.clone()), &running),
            (players, config, flies),
            (first, after),
        );
        Ok(Self {
            keys: saved.keys.clone(),
            ..campaign
        })
    }

    /// Whether the players begin in no area of the game, but in open space or in the room inside of
    /// a ship. The area in `first` is then only the one that this space is like.
    pub fn begins_outside(&self) -> bool {
        let first = self.universe.cell(self.universe.primary_cell());
        first.is_some_and(|cell| cell.sim().level().module().is_none())
    }

    fn new(
        mut universe: Universe,
        installer: &Arc<Installer>,
        (known, active): (Known, &[CellId]),
        (players, config, flies): (Players, WorldConfig, bool),
        first: (Announcement, Snapshot),
    ) -> Self {
        universe.set_space_lives(flies);
        universe.set_space_traffic(flies);
        universe.set_moves_players(true);
        let about = About {
            known: known.clone(),
            players: Arc::clone(&players.now),
            config,
            flies,
        };
        Self {
            universe,
            cells: CampaignCells::new(installer, (known, active), players, config),
            about,
            first,
            keys: Vec::new(),
        }
    }
}

/// Everybody in `area` looks where their character in `universe` looks. The game of a player takes
/// its look from the first world that it is sent (`loaded_look`).
fn look_as_in(universe: &mut Universe, area: &mut Snapshot) {
    for cell in universe.active_cell_ids() {
        let Some(world) = universe.cell_mut(cell).map(CellWorld::snapshot) else {
            continue;
        };
        for entity in &mut area.entities {
            let Kind::Avatar(seat) = entity.kind else {
                continue;
            };
            let looks = world.body(seat).and_then(|body| body.player.as_ref());
            if let (Some(looks), Some(player)) = (looks, entity.player.as_mut()) {
                player.command_angles = looks.command_angles;
            }
        }
    }
}

/// Loads a game that one player plays alone, as `play::load` does. A campaign that needs a
/// universe gets a host of its own. `save` is as for [`start`]. A run without a window has no
/// settings.
pub fn play_alone(
    discovery: &Discovery,
    options: play::Options<'_>,
    save: Option<&str>,
    has_settings: bool,
    status: &(dyn Fn(String) + Sync),
) -> Result<play::Loaded, String> {
    let profile = options.profile.clone();
    if let Some(save) = save {
        check_space(save, flies(profile.as_deref()))?;
    }
    if !has_universe(&options) {
        return play::load(discovery, &options);
    }
    let settings = has_settings.then(|| Settings::load().of_profile(profile.as_deref()));
    let combat_modes = options.combat_modes.clone();
    let from = (save, settings.as_ref());
    let spec = Spec {
        joins: Joins::Nobody,
        sheet: options.sheet,
        conditions: crate::netem_conditions(None)?,
        profile: profile.as_ref(),
        combat_modes: &combat_modes,
        status: &|text| status(text),
    };
    start(discovery, options, from, &spec, None, status)
}

/// Loads the campaign of `options` as `play::load` does, starts a host inside of this program for
/// it and joins it. `save` is the id of the save that `options` goes on from, and `settings` are
/// those of the player. The players of the co-op lobby `lobby` are kept.
pub fn start(
    discovery: &Discovery,
    options: play::Options<'_>,
    (save, settings): (Option<&str>, Option<&Settings>),
    spec: &Spec<'_>,
    lobby: Option<OpenNet>,
    status: &(dyn Fn(String) + Sync),
) -> Result<play::Loaded, String> {
    let saved = save.and_then(read);
    let flies = flies(options.profile.as_deref());
    let begins = saved.as_ref().map(Saved::begins);
    // From here on they can name the area in which the save begins.
    let mut options = options;
    let universe = match (&saved, &begins) {
        (Some(saved), Some(Ok(begins))) => {
            // A lobby writes its party into the world of the save.
            let is_new_party = lobby.is_some() || begins.seats < options.seats;
            let from = (saved, begins, is_new_party);
            Some(go_on(discovery, &mut options, from, (settings, flies)))
        }
        (_, Some(Err(why))) => Some(Err(why.clone())),
        _ => None,
    };
    let (loaded, campaign) = match universe {
        Some(Ok(both)) => both,
        other => {
            if let Some(Err(why)) = other {
                bevy::log::warn!(target: "saves", "only the area of the save goes on: {why}");
            }
            let mut loaded = play::load(discovery, &options)?;
            let campaign = begin(&mut loaded.sim, (settings, flies))?;
            (loaded, campaign)
        }
    };
    let level = loaded.sim.level.clone();
    let rules = Arc::clone(&loaded.sim.rules);
    let host = OwnHost::campaign(discovery, campaign, (&level, &rules), spec, lobby)?;
    let address = host.address().to_string();
    let join = crate::JoinSpec {
        moves: options.moves,
        sim_blades: options.sim_blades,
        trace: options.trace,
        bake: options.bake.clone(),
        ..own_host::joins((&address, host.token()), spec, status)
    };
    crate::join_own_host(discovery, join, Some(loaded), host)
}

/// The campaign goes on as it was `saved`, in the area that it begins in. With `is_new_party`
/// other players play than in the save, and the world in `options` has them.
fn go_on<'a>(
    discovery: &Discovery,
    options: &mut play::Options<'a>,
    (saved, begins, is_new_party): (&Saved, &'a InstallRequest, bool),
    (settings, flies): (Option<&Settings>, bool),
) -> Result<(play::Loaded, Campaign), String> {
    // The area is loaded as for a new game. Its world comes from the host.
    let save = options.save.take();
    let stage = std::mem::replace(&mut options.stage, &begins.module);
    let loaded = play::load(discovery, options);
    (options.save, options.stage) = (save, stage);
    let loaded = loaded?;
    let installer = installer(&loaded.sim)?;
    let config = (loaded.sim.setup.world, flies);
    let from = (installer, &loaded.sim.rules);
    let party = options.save.filter(|_| is_new_party);
    let party = party.map(|save| (save, options.seats));
    let campaign = Campaign::of_saved(saved, from, config, settings, party, None)?;
    Ok((loaded, campaign))
}

/// The campaign goes on from the world of `sim`, which was loaded for a game without flight.
fn begin(
    sim: &mut SimSetup,
    (settings, flies): (Option<&Settings>, bool),
) -> Result<Campaign, String> {
    let world = sim.world.take();
    let mut world = world.ok_or("the campaign does not begin in an area of the game")?;
    // The player's own game shows this until the first snapshot of the host is there.
    let start = world.snapshot();
    let shown = SimWorld::from_snapshot_with_rules(&start, sim.level.clone(), sim.rules.clone());
    sim.world = Some(shown.map_err(|why| why.to_string())?);
    set(&mut world, settings);
    Campaign::of_world(world, installer(sim)?, (sim.setup.world, flies), None)
}

fn installer(sim: &SimSetup) -> Result<&Arc<Installer>, String> {
    let lifecycle = sim.lifecycle.as_ref();
    let lifecycle = lifecycle.ok_or("the campaign does not begin in an area of the game")?;
    Ok(&lifecycle.installer)
}

/// Loads the save `id` for the session `about`, which already runs and has `seats` seats. This
/// also gives the time played (`saves::Meta::played`). `asks` tells the host which area comes and
/// answers with the session's last tick. The world stands still from then on.
pub fn load(
    id: &str,
    about: &About,
    (installer, rules): (&Arc<Installer>, &Arc<rules::RuleBook>),
    (seats, settings): (u8, Option<&Settings>),
    asks: impl FnOnce(InstallRequest) -> Result<u64, String>,
) -> Result<(Campaign, Option<u64>), String> {
    let wrong = |why: String| format!("The save does not load: {why}");
    check_space(id, about.flies)?;
    let config = (about.config, about.flies);
    let (save, meta) = crate::save_view::read(id).map_err(wrong)?;
    let players = Arc::clone(&about.players);
    let saved = read(id).and_then(|saved| {
        let begins = saved.begins();
        let begins = begins.inspect_err(|why| bevy::log::warn!(target: "saves", id, "{why}"));
        Some((begins.ok()?, saved))
    });
    if let Some((begins, saved)) = saved {
        // The session keeps its players, also when the save was made with more or fewer.
        let party = (begins.seats != seats).then_some((&save, seats));
        let tick = asks(InstallRequest { seats, ..begins })?;
        let session = Some(Session { tick, players });
        let from = (installer, rules);
        let campaign = Campaign::of_saved(&saved, from, config, settings, party, session);
        return Ok((campaign.map_err(wrong)?, meta.played));
    }
    let place = save.snapshot.place.as_ref();
    let place = place.ok_or("The save does not load: it is in no area.")?;
    let request = InstallRequest {
        game: installer.key().to_string(),
        module: place.module.clone(),
        arrival: String::new(),
        seats,
        players: place.players,
    };
    let tick = asks(request.clone())?;
    let level = campaign_cells::level(installer, &request).map_err(wrong)?;
    let world = play::from_save(&save, &level, seats, Some(tick), Arc::clone(rules));
    let (mut world, _) = world.map_err(wrong)?;
    set(&mut world, settings);
    let campaign = Campaign::of_world(world, installer, config, Some(players));
    Ok((campaign.map_err(wrong)?, meta.played))
}

/// Loads the areas of the campaign in `saved` from their files again, for the session `about`, which
/// plays it now. The rest is as in [`load`].
pub fn again(
    saved: &Saved,
    about: &About,
    from: (&Arc<Installer>, &Arc<rules::RuleBook>),
    settings: Option<&Settings>,
    asks: impl FnOnce(InstallRequest) -> Result<u64, String>,
) -> Result<Campaign, String> {
    let session = Session {
        tick: asks(saved.begins()?)?,
        players: Arc::clone(&about.players),
    };
    let config = (about.config, about.flies);
    Campaign::of_saved(saved, from, config, settings, None, Some(session))
}

/// The game of a player as a save has it.
pub struct Copy {
    /// The cell with the character of the player.
    pub save: Save,
    pub level: Level,
    /// Where the player is in the galaxy.
    pub at: Option<InGalaxy>,
    pub rest: Rest,
}

impl Copy {
    /// What the screens call the place of the save: the name of the area, or in space the one of
    /// [`title_in_space`].
    pub fn title(&self, resolver: Option<&vfs::resolver::Resolver>) -> String {
        match self.level.module() {
            Some(module) => module.area_title.clone(),
            None => title_in_space(&self.level, self.at.as_ref(), resolver)
                .unwrap_or_else(|| self.level.name().to_string()),
        }
    }
}

/// What a save has beside its world.
pub struct Rest {
    home: CellId,
    head: UniverseHead,
}

impl Rest {
    /// The cell of the area that the save belongs to. For a save from space it is the area that
    /// this space is like, in which the players begin who load the save ([`Saved::begins`]).
    pub fn area(&self) -> CellId {
        self.head.space.like(self.home)
    }

    /// Makes [`FILE`] on the thread that writes the save. That thread says the hash of the world
    /// that it has written. `known` are the modules with a cell, and `keys` is as in
    /// [`Saved::keys`].
    pub fn into_file(
        self,
        known: BTreeMap<CellId, InstallRequest>,
        keys: Vec<(Seat, SeatKey)>,
    ) -> impl FnOnce(blake3::Hash) -> Vec<u8> + Send + 'static {
        move |world| self.into_saved(known, keys, *world.as_bytes()).encode()
    }

    /// The same as [`Self::into_file`] before it is written. `world` is the hash of the world.
    pub fn into_saved(
        self,
        known: BTreeMap<CellId, InstallRequest>,
        keys: Vec<(Seat, SeatKey)>,
        world: [u8; 32],
    ) -> Saved {
        Saved {
            world,
            home: self.home,
            known,
            keys,
            head: self.head.encode(),
        }
    }
}

/// What the screens call the place of a save that is made in space or in the room of a ship, in the
/// form of the names of the areas in KOTOR. It is for a player whose cell is at `at`. An area of a
/// game has a name of its own, so there is no answer for it.
pub fn title_in_space(
    level: &Level,
    at: Option<&InGalaxy>,
    resolver: Option<&vfs::resolver::Resolver>,
) -> Option<String> {
    if !level.is_open_space() && !sim::is_inside(level.name()) {
        return None;
    }
    let stars = level.universe();
    let near = at.and_then(|at| match at.spot? {
        Spot::In { system, at_mm } => {
            let place = stars.moves_with(system, at_mm, at.galaxy_ms);
            let name = place.and_then(|place| stars.shown_name(place));
            let name = name.or_else(|| Some(&stars.system(system)?.record.name))?;
            crate::vehicle_use::text_of(name, resolver)
        }
        Spot::Between(_) => None,
    });
    Some(near.map_or_else(|| "Space".to_string(), |near| format!("{near} - Space")))
}

/// Says in `meta` which area the save belongs to when it was made in a place that is no area of a
/// game. The list of saves and the start of a session read the game and the module there.
pub fn belongs(meta: &mut saves::Meta, area: Option<&InstallRequest>) {
    if let (None, Some(area)) = (&meta.game, area) {
        meta.module.clone_from(&area.module);
        meta.game = Some(area.game.clone());
    }
}

/// Copies the campaign in `universe` for a save of the player in `seat`. The error says why the
/// game cannot be saved now.
pub fn copy(universe: &mut Universe, seat: Seat) -> Result<Copy, String> {
    if !universe.module_transitions().is_empty() {
        return Err("You cannot save while an area loads.".to_string());
    }
    let home = universe.seat_cell(seat);
    let home = home.ok_or("You cannot save while you have no character.")?;
    let at = crate::flight_autosave::place(universe, seat);
    let head = universe.checkpoint().finish();
    let cell = universe
        .cell_mut(home)
        .ok_or("There is nothing to save here.")?;
    let world = cell.sim_mut();
    let snapshot = world.snapshot();
    let level = world.level().clone();
    if let Some(why) = saves::refusal(&snapshot, seat, &level) {
        return Err(why);
    }
    Ok(Copy {
        save: Save {
            hz: sim::TickRate::default().hz(),
            level: level.id(),
            script: world.script_state().clone(),
            snapshot,
            stances: world.stance_ids(),
            power_labels: world.power_labels(),
            feat_labels: world.feat_labels(),
            mods: world.saved_mods(),
        },
        level,
        at,
        rest: Rest { home, head },
    })
}

#[cfg(feature = "probes")]
#[path = "campaign_host_probes.rs"]
pub mod probes;
