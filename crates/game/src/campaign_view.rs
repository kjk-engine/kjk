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
use crate::net_join::Joined;
use crate::own_host::{Order, Word};
use crate::save_thread::{Asker, Beside, Slot, Writing};
use crate::save_view::{Autosaved, Played, SaveOutcome, SaveRequest, Saved, party_now};
use crate::scene::Headless;
use crate::settings::Settings;
use crate::sim_host::{
    AutosaveDue, FromSave, Frozen, MenuHush, Recorded, ReloadRequest, SaveRecord, WorldHere,
    copy_of, menu_holds_world, task_of,
};
use crate::ui_view::Ui;

/// The game waits at most so long until the host's thread stands still for a load.
const STOP_WAIT: Duration = Duration::from_secs(5);
const NO_ANSWER: &str = "The host of the game does not answer.";

/// What runs after the frame of the joined player (`net_join::advance`).
pub(crate) fn systems() -> ScheduleConfigs<ScheduleSystem> {
    let campaign = (load, save, autosave, tell, settle_choices, hold)
        .chain()
        .run_if(hosts);
    (hear.run_if(has_host), campaign).chain()
}

/// Whether the host is in this program. It plays a campaign or a stage.
fn has_host(joined: Option<Res<Joined>>) -> bool {
    joined.is_some_and(|joined| joined.joining.own_host.is_some())
}

fn hosts(joined: Option<Res<Joined>>) -> bool {
    joined.is_some_and(|joined| joined.has_campaign())
}

/// The save that is loaded on a thread of its own, with its time played.
type Loads = Receiver<Result<(Campaign, Option<u64>), String>>;

/// What the frames of one session keep.
#[derive(Default)]
struct Kept {
    /// The save that is loaded now, with its id.
    loads: Option<(String, Mutex<Loads>)>,
}

/// The autosaves of a campaign with flight.
#[derive(Default)]
struct Autosaves {
    due: AutosaveDue,
    /// The area of the player's character, and how many there were in this session.
    area: String,
    entered: usize,
}

/// A script asked for an autosave, or a save was loaded.
#[derive(Resource, Default)]
struct Asked {
    autosave: bool,
    is_loaded: bool,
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
    asked: Option<ResMut<Asked>>,
    mut commands: Commands,
) {
    let own = joined.joining.seat;
    let Some(host) = joined.joining.own_host.as_mut() else {
        return;
    };
    let Some(mut asked) = asked else {
        commands.init_resource::<Asked>();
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
    (ui, asked, writes): (Option<ResMut<Ui>>, Option<ResMut<Asked>>, Res<Writes>),
    mut kept: Local<Kept>,
) {
    if joined.is_added() {
        *kept = Kept::default();
    }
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
            Ok(loads) => kept.loads = Some((id, Mutex::new(loads))),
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
        && let Some((id, _)) = kept.loads.take()
        && let Some(host) = joined.campaign()
    {
        match done {
            Ok((campaign, then)) => {
                info!(target: "saves", id, "the campaign goes on from the save");
                host.load(campaign);
                if let Some(mut asked) = asked {
                    asked.is_loaded = true;
                }
                if let Some(mut played) = played {
                    *played = Played::from(then);
                }
            }
            Err(why) => {
                host.order(Order::Abandon);
                refused = Some(why);
            }
        }
    }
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
    let lifecycle = joined.lifecycle.as_ref();
    let installer = Arc::clone(&lifecycle.ok_or("This run loads no areas.")?.installer);
    let (rules, seats) = (Arc::clone(&joined.joining.rules), joined.joining.seats);
    let host = joined.campaign().ok_or(NO_ANSWER)?;
    let (orders, about) = (host.orders(), host.about().cloned().ok_or(NO_ANSWER)?);
    let (id, settings) = (id.to_string(), settings.cloned());
    let (tells, loads) = channel();
    let run = move || {
        let asks = |request| {
            let (tells, tick) = channel();
            (orders.send(Order::Installing(request, tells))).map_err(|_| NO_ANSWER)?;
            tick.recv_timeout(STOP_WAIT)
                .map_err(|_| NO_ANSWER.to_string())
        };
        let from = (&installer, &rules);
        let loaded = campaign_host::load(&id, &about, from, (seats, settings.as_ref()), asks);
        let _ = tells.send(loaded);
    };
    let thread = std::thread::Builder::new().name("load a save".into());
    thread.spawn(run).map_err(|why| why.to_string())?;
    Ok(loads)
}

/// Copies the campaign as it is now. Another thread writes it into `slot`.
fn write(
    joined: &mut Joined,
    (slot, asker): (Slot, Asker),
    names: (String, String),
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
    let copy = host.look(move |universe| campaign_host::copy(universe, seat));
    let campaign_host::Copy { save, level, rest } = copy.ok_or(NO_ANSWER)??;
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
    match write(&mut joined, of, names, recorded, movie) {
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

/// Makes the autosave that is owed since the player came into another area, or because a script
/// asked for it. The rules are those of a game without flight (`AutosaveDue`).
#[allow(clippy::type_complexity)]
fn autosave(
    mut joined: ResMut<Joined>,
    (player, settings): (Option<Res<crate::crash::PlayerRun>>, Option<Res<Settings>>),
    (showing, asked, presented): (
        Option<Res<crate::movie_view::Showing>>,
        Option<ResMut<Asked>>,
        Option<Res<crate::sim_host::PresentedSnapshot>>,
    ),
    mut writes: ResMut<Writes>,
    (made, from_save, mut commands): (
        Option<Res<crate::character::Made>>,
        Option<Res<FromSave>>,
        Commands,
    ),
    (ui, record): (Option<Res<Ui>>, SaveRecord),
    mut own: Local<Autosaves>,
) {
    let is_new = joined.is_added();
    if is_new {
        *own = Autosaves::default();
    }
    let Some(mut asked) = asked.filter(|_| joined.is_playing()) else {
        return;
    };
    let Some((name, area)) =
        (joined.level.module()).map(|module| (module.name.clone(), module.area_title.clone()))
    else {
        return;
    };
    let is_first = own.area.is_empty();
    if own.area != name {
        own.area = name;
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
    let eligible = player.is_some_and(|player| player.0)
        && settings
            .is_some_and(|settings| settings.value(crate::settings::AUTOSAVE) == Some("true"));
    let own = &mut *own;
    if own.due.observe(own.entered, is_first, eligible, loaded) {
        info!(target: "saves", areas = own.entered, "autosave owed");
    }
    let time_ms = presented.map_or(0, |presented| presented.0.current().time_ms);
    let every_ms = joined.level.session_rules().save_every_ms;
    if own.due.wait(every_ms, time_ms, eligible) {
        info!(target: "saves", ?every_ms, "autosave owed, as the project wants");
    }
    if std::mem::take(&mut asked.autosave) && eligible {
        info!(target: "saves", "a script asks for an autosave");
        own.due.owed = true;
    }
    let now = Instant::now();
    let is_soon = |tried: Instant| now - tried < Duration::from_secs(1);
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
    let planet = ui::screens::save_groups::planet_and_area(&area).0;
    let names = (planet.to_string(), area);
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
