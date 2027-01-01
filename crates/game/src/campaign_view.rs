//! What only the player can do whose program hosts a campaign with flight (`campaign_host`), and
//! what the host of a stage or a campaign tells the players ([`hear`]).
//!
//! This player joined the host like everybody else (`net_join`), so the game draws and predicts
//! as it does for a joined player. Beside that, the player saves and loads the game, a menu
//! holds it while nobody else plays, and the settings of the mods apply. The host's thread does
//! all of that between two ticks (`own_host::Order`).

use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use bevy::ecs::schedule::ScheduleConfigs;
use bevy::ecs::system::ScheduleSystem;
use bevy::prelude::*;
use sim::notice::Notice;

use crate::campaign_host::{self, Campaign};
use crate::console_view::ConsoleLog;
use crate::flight_autosave::{self, Flight, Seen};
use crate::mod_costs::{Look, Watch};
use crate::net_join::Joined;
use crate::own_host::{Order, Word};
use crate::save_thread::{Asker, Beside, Slot, Writing};
use crate::save_view::{Autosaved, Played, SaveOutcome, SaveRequest, Saved, party_now};
use crate::scene::Headless;
use crate::settings::Settings;
use crate::sim_host::{
    AutosaveDue, FromSave, Frozen, MenuHush, ModCostsAsked, Recorded, ReloadRequest, SaveRecord,
    SceneSwap, VehicleReload, WorldHere, copy_of, menu_holds_world, task_of,
};
use crate::ui_view::Ui;

/// The game asks so often where the ship of the player is, and tries an autosave again.
const AGAIN: Duration = Duration::from_secs(1);
/// The game waits at most so long until the host's thread stands still for a load.
const STOP_WAIT: Duration = Duration::from_secs(5);
const NO_ANSWER: &str = "The host of the game does not answer.";

/// What runs after the frame of the joined player (`net_join::advance`).
pub(crate) fn systems() -> ScheduleConfigs<ScheduleSystem> {
    let campaign = (load, save, autosave, tell, settle_choices, hold)
        .chain()
        .run_if(hosts);
    let host = (hear, reload_vehicles, tell_mod_costs)
        .chain()
        .run_if(has_host);
    (host, campaign).chain()
}

/// Whether the host is in this program. It plays a campaign or a stage.
fn has_host(joined: Option<Res<Joined>>) -> bool {
    joined.is_some_and(|joined| joined.joining.own_host.is_some())
}

fn hosts(joined: Option<Res<Joined>>) -> bool {
    joined.is_some_and(|joined| joined.has_campaign())
}

/// The campaign that is loaded on a thread of its own. A save comes with its time played.
type Loads = Receiver<Result<(Campaign, Option<u64>), String>>;

/// Why a campaign is loaded in place of the one that runs.
enum Why {
    /// The player loads the save with this id.
    Save(String),
    /// So many vehicles were read from their files again ([`reload_vehicles`]).
    Vehicles(usize),
}

/// What the frames of one session keep.
#[derive(Resource, Default)]
pub(crate) struct Kept {
    /// What is loaded now.
    loads: Option<(Why, Mutex<Loads>)>,
}

/// The autosaves of a campaign with flight.
#[derive(Default)]
struct Autosaves {
    due: AutosaveDue,
    /// Whether the player has been in this session before this frame.
    has_begun: bool,
    /// The area of the player's character, or the last one before the character went to space, and
    /// how many there were in this session.
    area: String,
    entered: usize,
    flight: Flight,
    /// The last question to the host about the ship of the player.
    asks: Option<Asks>,
}

/// The game has asked the host where the ship of the player is.
struct Asks {
    since: Instant,
    /// How many areas the player had come into then.
    entered: usize,
    /// There is none after the answer came.
    answer: Option<Mutex<Receiver<Option<Seen>>>>,
}

impl Autosaves {
    /// Asks the host again when it is time, and takes in what it said. The answer is why an
    /// autosave is owed now because of the ship of the player.
    fn watch(&mut self, joined: &mut Joined) -> Option<flight_autosave::Moment> {
        let asks = self.asks.as_mut();
        let seen = asks.and_then(|asks| {
            let answer = asks.answer.as_ref()?;
            let answer = answer.lock().unwrap_or_else(PoisonError::into_inner);
            let seen = match answer.try_recv() {
                Ok(seen) => seen,
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => None,
            };
            drop(answer);
            asks.answer = None;
            Some((seen?, asks.entered))
        });
        if (self.asks.as_ref())
            .is_none_or(|asks| asks.answer.is_none() && asks.since.elapsed() >= AGAIN)
        {
            let seat = joined.joining.seat;
            let (tells, answer) = channel();
            let look = move |universe: &mut sim::Universe| {
                let _ = tells.send(flight_autosave::look(universe, seat));
            };
            joined.campaign()?.order(Order::Look(Box::new(look)));
            self.asks = Some(Asks {
                since: Instant::now(),
                entered: self.entered,
                answer: Some(Mutex::new(answer)),
            });
        }
        let (seen, entered) = seen?;
        let module = joined.level.module().map(|module| &module.name);
        // The host is ahead while the player's own game loads the next cell.
        let is_here = seen.module.as_ref() == module;
        is_here
            .then(|| self.flight.observe(seen.at, entered))
            .flatten()
    }

    /// The game goes on from a save. What was known about the ship before does not count.
    fn forget_flight(&mut self) {
        (self.flight, self.asks) = (Flight::default(), None);
    }
}

/// A script asked for an autosave, or a save was loaded.
#[derive(Resource, Default)]
pub(crate) struct Asked {
    pub(crate) autosave: bool,
    is_loaded: bool,
    /// Another thread reads a save. The area of the save can be here before the campaign is.
    loads: bool,
}

/// The save of the campaign that another thread writes now. The next one waits for it, and so
/// does a save that is loaded.
#[derive(Resource, Default)]
pub(crate) struct Writes(Option<Writing>);

/// The program ends. The save that another thread writes is finished first.
pub(crate) fn finish_save(mut exits: MessageReader<AppExit>, mut writes: ResMut<Writes>) {
    if exits.read().next().is_some()
        && let Some(writing) = &mut writes.0
    {
        writing.wait();
    }
}

/// Does what the host says to the player's own game. The host of a stage tells the players in this
/// way too why something does not work.
fn hear(
    mut joined: ResMut<Joined>,
    mut ui: Option<ResMut<Ui>>,
    volumes: Option<ResMut<crate::sound::Volumes>>,
    mut asked: ResMut<Asked>,
) {
    let own = joined.joining.seat;
    let Some(host) = joined.joining.own_host.as_mut() else {
        return;
    };
    let mut volumes = volumes;
    for word in host.words() {
        match word {
            Word::Notice(_, Notice::AutoSave) => asked.autosave = host.about().is_some(),
            Word::Notice(_, Notice::MusicVolume(bits)) => {
                if let Some(volumes) = volumes.as_deref_mut() {
                    volumes.0.insert(audio::Bus::Music, f32::from_bits(bits));
                }
            }
            Word::Notice(seat, notice) => {
                let text = crate::loot::words(&notice, ui.as_deref_mut());
                host.order(Order::Say(seat, text));
            }
            Word::NoModule(module) => {
                error!(target: "session", module, "the area does not load, so nobody goes there");
                host.order(Order::Say(own, format!("The area {module} does not load.")));
            }
        }
    }
}

/// Loads a save in place of the game. The files are read on a thread of their own, while the
/// world stands still and the loading screen is up.
fn load(
    mut joined: ResMut<Joined>,
    mut request: ResMut<ReloadRequest>,
    (settings, played): (Option<Res<Settings>>, Option<ResMut<Played>>),
    (ui, mut asked, writes): (Option<ResMut<Ui>>, ResMut<Asked>, Res<Writes>),
    (mut kept, log): (ResMut<Kept>, Option<ResMut<ConsoleLog>>),
) {
    if writes.0.is_some() {
        return;
    }
    let mut refused = None;
    if let Some(id) = request.0.take() {
        let loads = match kept.loads {
            Some(_) => Err("A save is loading already.".to_string()),
            None => begin(&mut joined, &id, settings.as_deref()),
        };
        match loads {
            Ok(loads) => kept.loads = Some((Why::Save(id), Mutex::new(loads))),
            Err(why) => refused = Some(why),
        }
    }
    let done = kept.loads.as_ref().and_then(|(_, loads)| {
        let loads = loads.lock().unwrap_or_else(PoisonError::into_inner);
        match loads.try_recv() {
            Ok(done) => Some(done),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("The save does not load.".into())),
        }
    });
    if let Some(done) = done
        && let Some((why, _)) = kept.loads.take()
        && let Some(host) = joined.campaign()
    {
        match done {
            Ok((campaign, then)) => {
                let in_space = campaign.begins_outside();
                host.load(campaign);
                joined.cells.begin_from_save(in_space);
                joined.loaded_look.awaits_save();
                asked.is_loaded = true;
                match why {
                    Why::Save(id) => {
                        info!(target: "saves", id, "the campaign goes on from the save");
                        if let Some(mut played) = played {
                            *played = Played::from(then);
                        }
                    }
                    Why::Vehicles(count) => {
                        tell_in_console(log, Ok(format!("{count} vehicles were read again.")));
                    }
                }
            }
            Err(wrong) => {
                host.order(Order::Abandon);
                match why {
                    Why::Save(_) => refused = Some(wrong),
                    Why::Vehicles(_) => tell_in_console(log, Err(wrong)),
                }
            }
        }
    }
    asked.loads = kept.loads.is_some();
    if let Some(why) = refused {
        warn!(target: "saves", "not loaded: {why}");
        if let Some(mut ui) = ui {
            crate::save_view::refuse_on_screen(&mut ui, why);
        }
    }
}

/// Begins to load the save `id`.
fn begin(joined: &mut Joined, id: &str, settings: Option<&Settings>) -> Result<Loads, String> {
    if !joined.is_playing() {
        return Err("The save does not load now, because an area is loading.".into());
    }
    let id = id.to_string();
    let load = move |from: Files<'_>, asks: Tells<'_>| {
        let places = (from.seats, from.settings);
        campaign_host::load(&id, from.about, (from.installer, from.rules), places, asks)
    };
    begin_thread(joined, settings, load)
}

/// What a campaign is loaded from.
struct Files<'a> {
    about: &'a campaign_host::About,
    installer: &'a Arc<crate::lifecycle::Installer>,
    rules: &'a Arc<rules::RuleBook>,
    seats: u8,
    settings: Option<&'a Settings>,
}

/// Tells the host which area comes. The answer is the last tick of the world that stands still.
type Tells<'a> = &'a dyn Fn(net::session::msg::InstallRequest) -> Result<u64, String>;

/// Lets `load` make a campaign for this session on a thread of its own.
fn begin_thread(
    joined: &mut Joined,
    settings: Option<&Settings>,
    load: impl FnOnce(Files<'_>, Tells<'_>) -> Result<(Campaign, Option<u64>), String> + Send + 'static,
) -> Result<Loads, String> {
    let lifecycle = joined.lifecycle.as_ref();
    let installer = Arc::clone(&lifecycle.ok_or("This run loads no areas.")?.installer);
    let (rules, seats) = (Arc::clone(&joined.joining.rules), joined.joining.seats);
    let host = joined.campaign().ok_or(NO_ANSWER)?;
    let (orders, about) = (host.orders(), host.about().cloned().ok_or(NO_ANSWER)?);
    let settings = settings.cloned();
    let (tells, loads) = channel();
    let run = move || {
        let asks = |request| {
            let (tells, tick) = channel();
            (orders.send(Order::Installing(request, tells))).map_err(|_| NO_ANSWER)?;
            tick.recv_timeout(STOP_WAIT)
                .map_err(|_| NO_ANSWER.to_string())
        };
        let from = Files {
            about: &about,
            installer: &installer,
            rules: &rules,
            seats,
            settings: settings.as_ref(),
        };
        let _ = tells.send(load(from, &asks));
    };
    let thread = std::thread::Builder::new().name("load a save".into());
    thread.spawn(run).map_err(|why| why.to_string())?;
    Ok(loads)
}

/// Writes what came of a command into the console and the log of the program.
fn tell_in_console(log: Option<ResMut<ConsoleLog>>, done: Result<String, String>) {
    let (text, is_wrong) = match done {
        Ok(text) => (text, false),
        Err(text) => (text, true),
    };
    match is_wrong {
        true => warn!(target: "console", "{text}"),
        false => info!(target: "console", "{text}"),
    }
    if let Some(mut log) = log {
        for line in text.lines() {
            log.push(line.to_string(), is_wrong);
        }
    }
}

/// Reads the vehicles of the mods from their files again when the console asks for it
/// (`reloadvehicles`), and loads the areas of the campaign again as they are now.
fn reload_vehicles(
    mut joined: ResMut<Joined>,
    mut wanted: ResMut<VehicleReload>,
    (settings, writes): (Option<Res<Settings>>, Res<Writes>),
    (mut kept, log): (ResMut<Kept>, Option<ResMut<ConsoleLog>>),
) {
    if joined.is_added() {
        *kept = Kept::default();
    }
    if !std::mem::take(&mut wanted.0) {
        return;
    }
    let is_busy = kept.loads.is_some() || writes.0.is_some();
    match begin_again(&mut joined, settings.as_deref(), is_busy) {
        Ok((count, loads)) => kept.loads = Some((Why::Vehicles(count), Mutex::new(loads))),
        Err(why) => tell_in_console(log, Err(why)),
    }
}

/// Begins to load the campaign that runs from its files again, with the vehicles as they are in the
/// files now. This also gives the number of vehicles.
fn begin_again(
    joined: &mut Joined,
    settings: Option<&Settings>,
    is_busy: bool,
) -> Result<(usize, Loads), String> {
    let host = joined.campaign();
    let host = host.ok_or("Vehicles can only be read again in a campaign.")?;
    if !host.is_alone() {
        return Err("Vehicles can only be read again in a game that you play alone.".into());
    }
    if is_busy || !joined.is_playing() {
        return Err("The game is loading or saving. Try again when it is done.".into());
    }
    let lifecycle = joined.lifecycle.as_ref();
    let lifecycle = lifecycle.ok_or("This run loads no areas.")?;
    let count = lifecycle.installer.install().reload_vehicles()?;
    let seat = joined.joining.seat;
    let host = joined.campaign().ok_or(NO_ANSWER)?;
    let keys = host.keys().ok_or(NO_ANSWER)?;
    let known = host.about().ok_or(NO_ANSWER)?.known.all();
    let copy = host.look(move |universe| campaign_host::copy(universe, seat));
    let copy = copy.ok_or(NO_ANSWER)??;
    let load = move |from: Files<'_>, asks: Tells<'_>| {
        // Nobody reads the hash, because this copy is never a file.
        let saved = copy.rest.into_saved(known, keys, [0; 32]);
        let files = (from.installer, from.rules);
        let campaign = campaign_host::again(&saved, from.about, files, from.settings, asks)?;
        Ok((campaign, None))
    };
    Ok((count, begin_thread(joined, settings, load)?))
}

/// The question to the host what the code of the mods has used.
#[derive(Default)]
struct Costs {
    watch: Watch,
    /// The game looks by itself again at this time, in seconds.
    next_s: f64,
    answer: Option<Mutex<Receiver<Look>>>,
    /// Whether the console waits for the answer.
    is_asked: bool,
}

/// Shows what the code of each mod costs when the console asked for it (`mods costs`), and looks by
/// itself now and then, as `sim_host::tell_mod_costs` does in a campaign without flight. The
/// host answers a few frames later.
fn tell_mod_costs(
    joined: Res<Joined>,
    mut asked: ResMut<ModCostsAsked>,
    mut log: Option<ResMut<ConsoleLog>>,
    time: Res<Time<Real>>,
    mut costs: Local<Costs>,
) {
    if joined.is_added() {
        *costs = Costs::default();
    }
    let answer = costs.answer.as_ref().map(|answer| {
        let answer = answer.lock().unwrap_or_else(PoisonError::into_inner);
        answer.try_recv()
    });
    match answer {
        Some(Ok(now)) => {
            costs.answer = None;
            if std::mem::take(&mut costs.is_asked) {
                let hz = sim::TickRate::default().hz();
                for text in crate::mod_costs::told(&costs.watch.costs(&now, hz)) {
                    info!(target: "console", "{text}");
                    if let Some(log) = &mut log {
                        log.push(text, false);
                    }
                }
            }
            let now_s = time.elapsed_secs_f64();
            if now_s >= costs.next_s {
                costs.next_s = now_s + crate::mod_costs::LOOKS_S;
                for text in costs.watch.look(now) {
                    warn!(target: "mods", "{text}");
                }
            }
        }
        Some(Err(TryRecvError::Disconnected)) => costs.answer = None,
        Some(Err(TryRecvError::Empty)) | None => {}
    }
    costs.is_asked |= std::mem::take(&mut asked.0);
    let is_due = time.elapsed_secs_f64() >= costs.next_s && joined.level.mods().is_some();
    if costs.answer.is_none()
        && (costs.is_asked || is_due)
        && let Some(host) = &joined.joining.own_host
    {
        let (tells, answer) = channel();
        host.order(Order::ModCosts(tells));
        costs.answer = Some(Mutex::new(answer));
    }
}

/// Copies the campaign as it is now. Another thread writes it into `slot`. `names` says how the
/// save is called and which area it shows.
fn write(
    joined: &mut Joined,
    (slot, asker): (Slot, Asker),
    names: impl FnOnce(&campaign_host::Copy) -> (String, String),
    made: Recorded,
    movie: bool,
) -> Result<Writing, String> {
    if movie {
        return Err("You cannot save during a movie.".into());
    }
    if !joined.is_playing() {
        return Err("You cannot save while an area loads.".into());
    }
    let seat = joined.joining.seat;
    let host = joined.campaign().ok_or(NO_ANSWER)?;
    let keys = host.keys().ok_or(NO_ANSWER)?;
    let is_auto = matches!(asker, Asker::Game);
    let copy = host.look(move |universe| {
        let waits = is_auto.then(|| flight_autosave::refusal(universe, seat));
        match waits.flatten() {
            Some(why) => Err(why.to_string()),
            None => campaign_host::copy(universe, seat),
        }
    });
    let copy = copy.ok_or(NO_ANSWER)??;
    let names = names(&copy);
    let campaign_host::Copy {
        save, level, rest, ..
    } = copy;
    let known = host.about().ok_or(NO_ANSWER)?.known.all();
    let mut task = task_of((save, level), (None, slot), names, made)?;
    campaign_host::belongs(&mut task.meta, known.get(&rest.area()));
    task.beside = Some(Beside {
        file: campaign_host::FILE,
        bytes: Box::new(rest.into_file(known, keys)),
    });
    Writing::start(task, asker)
}

/// Makes the save that the player asked for.
fn save(
    mut joined: ResMut<Joined>,
    (mut request, mut writes): (ResMut<SaveRequest>, ResMut<Writes>),
    mut outcome: ResMut<SaveOutcome>,
    (made, record): (Option<Res<crate::character::Made>>, SaveRecord),
    showing: Option<Res<crate::movie_view::Showing>>,
) {
    if writes.0.is_some() {
        return;
    }
    let Some(asked) = request.0.take() else {
        return;
    };
    let on_screen = asked.on_screen;
    let recorded = Recorded {
        character: made.and_then(|made| made.0.clone()),
        party: asked.party,
        played: record.played(),
        shot: asked.shot,
        layers: record.layers(),
    };
    let movie = showing.is_some_and(|showing| showing.0);
    let names = (asked.name, asked.area);
    let of = (Slot::Named(asked.slot), Asker::Player { on_screen });
    match write(&mut joined, of, |_| names, recorded, movie) {
        Ok(writing) => writes.0 = Some(writing),
        Err(why) => {
            warn!(target: "saves", "not saved: {why}");
            let result = Err(why);
            outcome.0 = Some(Saved { result, on_screen });
        }
    }
}

/// Tells of the save that another thread wrote, when it is done, and sends the other players a
/// copy. A run without a window does not measure its frames, so it waits for the save. A script
/// finds the file in the same frame.
fn tell(
    mut joined: ResMut<Joined>,
    mut writes: ResMut<Writes>,
    (mut outcome, mut autosaved): (ResMut<SaveOutcome>, ResMut<Autosaved>),
    (settings, headless): (Option<Res<Settings>>, Option<Res<Headless>>),
) {
    let waits = headless.is_some_and(|headless| headless.0);
    let is_done = |writing: &mut Writing| waits || writing.is_done();
    let Some(writing) = writes.0.take_if(is_done) else {
        return;
    };
    let (asker, stored) = writing.finish();
    let Asker::Player { on_screen } = asker else {
        match stored {
            Ok(_) => autosaved.0 = true,
            Err(why) => warn!(target: "saves", "no autosave: {why}"),
        }
        return;
    };
    if let (Ok(stored), Some(host)) = (&stored, joined.campaign())
        && !host.is_alone()
    {
        let install = settings.map_or_else(
            || Settings::load().host_id().to_string(),
            |settings| settings.host_id().to_string(),
        );
        let of = (&stored.meta, &stored.copy[..]);
        host.order(Order::Copy(copy_of(of, &stored.id, install, || {
            "host".into()
        })));
    }
    if let Err(why) = &stored {
        warn!(target: "saves", "not saved: {why}");
    }
    outcome.0 = Some(Saved {
        result: stored.map(|stored| stored.id),
        on_screen,
    });
}

/// Makes the autosave that is owed since the player came into another area, because of what the
/// ship of the player did (`flight_autosave`), or because a script or the project wants one. In an
/// area the rules are those of a game without flight (`AutosaveDue`).
#[allow(clippy::type_complexity)]
fn autosave(
    mut joined: ResMut<Joined>,
    (player, settings): (Option<Res<crate::crash::PlayerRun>>, Option<Res<Settings>>),
    (showing, mut asked, presented): (
        Option<Res<crate::movie_view::Showing>>,
        ResMut<Asked>,
        Option<Res<crate::sim_host::PresentedSnapshot>>,
    ),
    mut writes: ResMut<Writes>,
    (made, from_save, mut commands): (
        Option<Res<crate::character::Made>>,
        Option<Res<FromSave>>,
        Commands,
    ),
    (ui, record, swap): (Option<Res<Ui>>, SaveRecord, Option<Res<SceneSwap>>),
    mut own: Local<Autosaves>,
) {
    let is_new = joined.is_added();
    if is_new {
        *own = Autosaves::default();
    }
    if !joined.is_playing() || asked.loads {
        return;
    }
    let own = &mut *own;
    let is_first = !std::mem::replace(&mut own.has_begun, true);
    // Space and most ships are no areas.
    if let Some(module) = joined.level.module()
        && own.area != module.name
    {
        own.area.clone_from(&module.name);
        own.entered += usize::from(!is_first);
    }
    let mut loaded = std::mem::take(&mut asked.is_loaded);
    if loaded {
        own.entered += 1;
    }
    if from_save.is_some() {
        commands.remove_resource::<FromSave>();
        loaded = true;
    }
    if loaded {
        own.forget_flight();
    }
    let eligible = player.is_some_and(|player| player.0)
        && settings
            .is_some_and(|settings| settings.value(crate::settings::AUTOSAVE) == Some("true"));
    if own.due.observe(own.entered, is_first, eligible, loaded) {
        info!(target: "saves", areas = own.entered, "autosave owed");
    }
    let flies = (joined.campaign()).is_some_and(|host| host.about().is_some_and(|of| of.flies));
    if !eligible {
        own.forget_flight();
    } else if flies && let Some(moment) = own.watch(&mut joined) {
        info!(target: "saves", ?moment, "autosave owed in a flight");
        own.due.owed = true;
    }
    let time_ms = presented.map_or(0, |presented| presented.0.current().time_ms);
    let every_ms = joined.level.session_rules().save_every_ms;
    if !joined.loaded_look.is_shown() {
        // This can still be the time of the world from before the load.
        own.due.count_again();
    } else if own.due.wait(every_ms, time_ms, eligible) {
        info!(target: "saves", ?every_ms, "autosave owed, as the project wants");
    }
    if std::mem::take(&mut asked.autosave) && eligible {
        info!(target: "saves", "a script asks for an autosave");
        own.due.owed = true;
    }
    let now = Instant::now();
    let is_soon = |tried: Instant| now - tried < AGAIN;
    if !own.due.owed || writes.0.is_some() || own.due.tried.is_some_and(is_soon) {
        return;
    }
    own.due.tried = Some(now);
    let recorded = Recorded {
        character: made.and_then(|made| made.0.clone()),
        party: (ui.as_deref()).map_or_else(Vec::new, |ui| party_now(&ui.vm)),
        played: record.played(),
        shot: None,
        layers: record.layers(),
    };
    let movie = showing.is_some_and(|showing| showing.0);
    let resolver = swap.as_ref().and_then(|swap| swap.resolver.as_deref());
    let names = |copy: &campaign_host::Copy| {
        let area = copy.title(resolver);
        let planet = ui::screens::save_groups::planet_and_area(&area).0;
        (planet.to_string(), area)
    };
    match write(
        &mut joined,
        (Slot::Auto, Asker::Game),
        names,
        recorded,
        movie,
    ) {
        Ok(writing) => {
            own.due.made(time_ms);
            writes.0 = Some(writing);
        }
        // The game cannot be saved in this moment. The autosave waits.
        Err(why) if why.starts_with("You cannot save") => {
            debug!(target: "saves", "autosave waits: {why}");
        }
        Err(why) => {
            warn!(target: "saves", "no autosave: {why}");
            own.due.owed = false;
        }
    }
}

/// Changes that the player makes to the options of the mods apply at once.
fn settle_choices(mut joined: ResMut<Joined>, settings: Option<Res<Settings>>) {
    let Some(settings) = settings.filter(|settings| settings.is_changed()) else {
        return;
    };
    if let Some(host) = joined.campaign() {
        let settings = settings.clone();
        host.order(Order::Look(Box::new(move |universe| {
            campaign_host::set_choices(universe, &settings);
        })));
    }
}

/// Holds the game while a movie plays. When nobody else plays, a menu, the summary of a
/// character's progress and photo mode hold it too, as in a game without flight.
#[allow(clippy::type_complexity)]
fn hold(
    mut joined: ResMut<Joined>,
    ui: Option<Res<Ui>>,
    (showing, summary, photo): (
        Option<Res<crate::movie_view::Showing>>,
        Option<Res<crate::progress::SummaryHold>>,
        Option<Res<crate::photo_mode::PhotoMode>>,
    ),
    (mut here, mut frozen, mut hush): (Option<ResMut<WorldHere>>, ResMut<Frozen>, ResMut<MenuHush>),
) {
    let is_playing = joined.is_playing();
    let has_player = joined.has_player();
    let Some(host) = joined.campaign() else {
        return;
    };
    let is_alone = host.is_alone();
    if let Some(here) = &mut here {
        here.alone = is_alone;
    }
    let menu = has_player && ui.is_some_and(|ui| menu_holds_world(!is_alone, &ui.stack));
    let summary = is_alone && summary.is_some_and(|summary| summary.0);
    let photo = photo.filter(|photo| is_alone && photo.is_on());
    let photo = photo.is_some_and(|photo| photo.holds_world());
    let movie = showing.is_some_and(|showing| showing.0);
    host.hold(is_playing && (movie || menu || summary || photo));
    let answers = host.is_answering();
    let hushed = hush.step(menu, answers);
    frozen.0 |= movie || summary || photo || hushed || (menu && !answers);
}
