//! Saving and loading in the game (`docs/UI.md`), the
//! window's side: the saves' folder listed for the screens, what a save
//! made now would be called, the screens' Save and Delete, quick save and
//! quick load (F5, F9), and what became of a save. The host writes it
//! (`sim_host::save_world`); a load goes through the session flow: from
//! the menu, or in place during play, only played alone, as the reload
//! after the party fell, which the host makes in place for every player
//! from its own latest save (`sim_host::ReloadRequest`, I30 P13). A copy
//! of another host's save is listed under its own name, marked with whose
//! it is (`SaveView::from`).

use std::path::PathBuf;
use std::sync::{Mutex, mpsc};

use bevy::prelude::*;
use ui::intent::{Intent, SessionIntent};
use ui::vm::SaveView;

use crate::settings::Action;
use crate::sim_host::{ReloadRequest, SceneSwap, WorldHere};
use crate::ui_view::{Ui, UiIntents};

/// A save asked for: over `slot` (a save's id) or a new one, named `name`,
/// in the area called `area`; by the Save screen (`on_screen`: a refusal
/// is told in a message) or a key or the console (only in the feedback
/// log: a message would hold the player in the middle of a fight).
pub struct Asked {
    /// The screenshot the save keeps (`save_shot`), written beside it.
    pub shot: Option<std::sync::Arc<crate::save_shot::Picture>>,
    pub slot: Option<String>,
    pub name: String,
    pub area: String,
    pub on_screen: bool,
    /// The portraits of the party members now, the leader's first
    /// (`saves::Meta::party`).
    pub party: Vec<String>,
}

/// How long the game in play has been played (`saves::Meta::played`): the
/// time played of the save it was loaded from, or none for a new game, and
/// the seconds played since. None when the save it was loaded from did not
/// record its time played, so that a save of it records none either.
#[derive(Resource, Debug, Default, Clone, Copy)]
pub struct Played {
    then: Option<u64>,
    since: f64,
    /// A game is being played: a new game was started, or a save loaded.
    counting: bool,
}

impl Played {
    /// A game whose earlier time played is `then`, in seconds, starting
    /// now. A new game starts from `Some(0)`.
    pub fn from(then: Option<u64>) -> Played {
        Played {
            then,
            since: 0.0,
            counting: true,
        }
    }

    /// The time played now, in whole seconds. None when it is unknown.
    pub fn now(&self) -> Option<u64> {
        self.then
            .filter(|_| self.counting)
            .map(|then| then + self.since as u64)
    }
}

/// The time played counts on while a world is played (`WorldHere`), menus
/// and pauses included, in real seconds.
fn count_played(time: Res<Time<Real>>, world: Option<Res<WorldHere>>, mut played: ResMut<Played>) {
    if world.is_some() && played.counting {
        played.since += time.delta_secs_f64();
    }
}

/// The save the host makes next (`sim_host::save_world`).
#[derive(Resource, Default)]
pub struct SaveRequest(pub Option<Asked>);

/// What became of a save: its id, or why it was refused.
pub struct Saved {
    pub result: Result<String, String>,
    pub on_screen: bool,
}

#[derive(Resource, Default)]
pub struct SaveOutcome(pub Option<Saved>);

/// An autosave was written (`sim_host::autosave`) since the screens last
/// listed the saves. The list is read again (`told`), so that the lost box's
/// Load and the Load screen see the autosave as the newest save.
#[derive(Resource, Default)]
pub struct Autosaved(pub bool);

/// The host's save copies this player received (I30 P17): each one's id
/// here, or why it was refused (`net_join`).
#[derive(Resource, Default)]
pub struct Received(pub Vec<Result<String, String>>);

/// The quick save's name.
pub(crate) const QUICK_NAME: &str = "Quick save";

/// An active Sandbox session's mechanics campaign. Installed and removed with play.
#[derive(Resource, Clone, Copy)]
pub(crate) struct SandboxSession(pub vfs::Game);

/// The Story saves folder used by the main menu and command-line tools.
pub fn folder() -> Option<PathBuf> {
    folder_for(None)
}

/// The save folder within a session's explicit scope.
pub(crate) fn folder_for(scope: Option<vfs::Game>) -> Option<PathBuf> {
    root_folder().map(|root| scoped_folder(root, scope))
}

fn root_folder() -> Option<PathBuf> {
    saves::folder(|name| std::env::var(name).ok())
}

fn scoped_folder(root: PathBuf, sandbox: Option<vfs::Game>) -> PathBuf {
    match sandbox {
        Some(game) => root.join("sandbox").join(game.key()),
        None => root,
    }
}

/// The save `id` in the saves' folder: its world and its meta.
pub fn read(id: &str) -> Result<(sim::Save, saves::Meta), String> {
    read_for(id, None)
}

pub(crate) fn read_for(
    id: &str,
    scope: Option<vfs::Game>,
) -> Result<(sim::Save, saves::Meta), String> {
    let root = folder_for(scope).ok_or("no folder for saves here")?;
    let (save, meta) = saves::read(&root, id)?;
    if save.script.sandbox.is_some() != scope.is_some() {
        return Err("This save is for a different game mode.".into());
    }
    if let Some(game) = scope
        && game_of(&root, id, &meta) != game
    {
        return Err("This Sandbox save is for a different KOTOR game.".into());
    }
    Ok((save, meta))
}

/// A refusal told in a message over the screen open (and in the feedback
/// log).
pub(crate) fn refuse_on_screen(ui: &mut Ui, why: String) {
    ui.vm.feedback.push(why.clone());
    ui.vm.session.error = Some(why);
    ui.stack.open("message", &ui.vm);
}

/// The day `saved` (Unix seconds) was, as the lobby shows it (UTC):
/// "2026-11-14".
pub fn date(saved: u64) -> String {
    let (year, month, day) = saves::civil_from_days((saved / 86_400) as i64);
    format!("{year:04}-{month:02}-{day:02}")
}

/// When `saved` (Unix seconds) was, as KOTOR 2's save screens show it under
/// a save's name: the time and then the day, month and year, "13:41:07 -
/// 20, 08, 2024". It is in local time where the system gives the time
/// zone. Elsewhere it is in UTC, and "UTC" follows it.
fn when(saved: u64) -> String {
    let offset = local_offset(saved);
    let at = i64::try_from(saved)
        .unwrap_or(i64::MAX)
        .saturating_add(offset.unwrap_or(0));
    let (days, seconds) = (at.div_euclid(86_400), at.rem_euclid(86_400));
    let (year, month, day) = saves::civil_from_days(days);
    let time = format!(
        "{:02}:{:02}:{:02} - {day:02}, {month:02}, {year:04}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    );
    match offset {
        Some(_) => time,
        None => format!("{time} UTC"),
    }
}

/// How far the local time zone is ahead of UTC at `at` (Unix seconds), in
/// seconds, as the system tells it (`localtime_r`).
#[cfg(unix)]
fn local_offset(at: u64) -> Option<i64> {
    let at = libc::time_t::try_from(at).ok()?;
    // SAFETY: `tm` is plain data, valid when zeroed, and `localtime_r`
    // only reads `at` and writes `tm`, both of which live through the call.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let done = unsafe { libc::localtime_r(&at, &mut tm) };
    // `tm_gmtoff` is a C long, which is 32 bits wide on 32-bit systems.
    #[allow(clippy::useless_conversion)]
    let offset = i64::from(tm.tm_gmtoff);
    (!done.is_null()).then_some(offset)
}

/// Other systems give no time zone here: the screens show UTC.
#[cfg(not(unix))]
fn local_offset(_: u64) -> Option<i64> {
    None
}

/// A save's name as the lists show it: the autosaves as such, a damaged
/// one marked (it does not load: `saves::read` refuses it).
fn shown_name(id: &str, name: String, damaged: bool) -> String {
    let name = match saves::auto_slot(id) {
        Some(0) => format!("Autosave: {name}"),
        Some(_) => format!("Autosave (earlier): {name}"),
        None => name,
    };
    if damaged {
        format!("{name} (damaged)")
    } else {
        name
    }
}

/// The screens that list the saves.
const LISTING: [&str; 4] = ["solo", "host", "save", "load"];

/// The campaign the menu or the game is on now. With no screens' assets,
/// KOTOR 1.
fn campaign(ui: &Ui) -> vfs::Game {
    ui.assets
        .as_ref()
        .map_or(vfs::Game::Kotor1, |assets| assets.game)
}

/// The quick save id of the campaign the game is on now. KOTOR 1 and
/// KOTOR 2 each have their own quick save.
pub(crate) fn quick_id(ui: &Ui) -> &'static str {
    saves::quick(campaign(ui).key())
}

/// The game save `id` in `root` belongs to. A save made by this release
/// names its game in its meta. An older save is placed by its story, else
/// by which installed game has the module it was made in.
fn game_of(root: &std::path::Path, id: &str, meta: &saves::Meta) -> vfs::Game {
    meta.game
        .as_deref()
        .and_then(vfs::Game::from_key)
        .unwrap_or_else(|| crate::menu_figure::game_of(meta, saves::read_story(root, id).as_ref()))
}

struct SavesLoaded {
    root: Option<PathBuf>,
    unread: Vec<String>,
    all_saves: Vec<(vfs::Game, SaveView)>,
}

#[derive(Resource)]
struct PendingSaves {
    rx: Mutex<mpsc::Receiver<SavesLoaded>>,
    /// Another save mutation happened while this background scan was in flight;
    /// re-scan once it finishes so the list never settles on stale state.
    rerun: bool,
}

/// Switch the save list and screenshot cache together at a session boundary.
pub(crate) fn switch_scope(ui: &mut Ui, scope: Option<vfs::Game>) {
    if ui.sandbox_scope == scope {
        return;
    }
    ui.sandbox_scope = scope;
    ui.stack.forget_sandbox_picker();
    ui.all_saves.clear();
    if let Some(assets) = ui.assets.as_mut() {
        crate::sandbox::tool_display(assets, scope);
        assets.release_shots();
        assets.set_shots_folder(folder_for(scope));
    }
    if scope.is_some() {
        refresh(ui);
    } else {
        show(ui);
    }
}

/// Clears in-flight save requests and starts an async save-list rescan when
/// returning to the main menu so any saves made during the session appear.
pub(crate) fn uninstall(world: &mut World) {
    world.remove_resource::<SandboxSession>();
    if let Some(mut ui) = world.get_resource_mut::<Ui>() {
        switch_scope(&mut ui, None);
    }
    if let Some(mut r) = world.get_resource_mut::<SaveRequest>() {
        *r = SaveRequest::default();
    }
    if let Some(mut r) = world.get_resource_mut::<SaveOutcome>() {
        *r = SaveOutcome::default();
    }
    if let Some(mut r) = world.get_resource_mut::<Autosaved>() {
        *r = Autosaved::default();
    }
    if let Some(mut r) = world.get_resource_mut::<Received>() {
        *r = Received::default();
    }
    if let Some(mut r) = world.get_resource_mut::<Played>() {
        *r = Played::default();
    }
    if let Some(mut pending) = world.get_resource_mut::<PendingSaves>() {
        pending.rerun = true;
    } else {
        world.insert_resource(PendingSaves {
            rx: spawn_save_scan(None),
            rerun: false,
        });
    }
}

fn spawn_save_scan(scope: Option<vfs::Game>) -> Mutex<mpsc::Receiver<SavesLoaded>> {
    // Run on a dedicated short-lived OS thread rather than `AsyncComputeTaskPool`
    // or `IoTaskPool` so cold save listings never compete with shader compilation
    // OR Bevy asset loading (critical on 4-core CPUs where `IoTaskPool` has 1 thread).
    let (tx, rx) = mpsc::channel();
    let _ = std::thread::Builder::new()
        .name("kjk-save-list".into())
        .spawn(move || {
            let _ = tx.send(read_all_saves(scope));
        });
    Mutex::new(rx)
}

fn read_all_saves(scope: Option<vfs::Game>) -> SavesLoaded {
    let root = folder_for(scope);
    let listing = root
        .as_deref()
        .map_or_else(saves::Listing::default, saves::list);
    let mut received = listing.received;
    let damaged = listing.damaged;
    let all_saves = listing
        .saves
        .into_iter()
        .map(|(id, meta)| {
            let game = root
                .as_deref()
                .map_or(vfs::Game::Kotor1, |root| game_of(root, &id, &meta));
            let is_damaged = damaged.contains(&id);
            let raw_name = meta.name.clone();
            let name = shown_name(&id, meta.name, is_damaged);
            let from = received.remove(&id).map(|copy| copy.from);
            // An older KOTOR 2 save in one of KOTOR 1's slots moves to
            // KOTOR 2's own.
            let id = root
                .as_deref()
                .and_then(|root| saves::move_to_own_slot(root, &id, game.key()))
                .map_or(id, String::from);
            // Its screenshot, named for when it was saved, so that a save
            // written over shows its new one (`ui::assets::SHOT_PREFIX`).
            let shot = root
                .as_deref()
                .filter(|root| root.join(&id).join(ui::assets::SHOT_FILE).is_file())
                .map(|_| format!("{}{id}/{}", ui::assets::SHOT_PREFIX, meta.saved));
            let view = SaveView {
                name,
                from,
                id,
                area: meta.area,
                module: meta.module,
                when: when(meta.saved),
                cheats: meta.cheats,
                character: meta.character.as_ref().map(saves::character_key),
                pc: meta
                    .character
                    .as_ref()
                    .map_or_else(String::new, |made| made.name.trim().to_string()),
                bookmarked: meta.bookmarked,
                party: meta.party,
                played: meta.played,
                shot,
                raw_name: Some(raw_name),
                damaged: is_damaged,
            };
            (game, view)
        })
        .collect();
    SavesLoaded {
        root,
        unread: listing.unread,
        all_saves,
    }
}

/// The portraits of the party members now, the leader's first, as the HUD
/// draws them: what a save made now records (`saves::Meta::party`).
pub(crate) fn party_now(vm: &ui::vm::ViewModel) -> Vec<String> {
    ui::screens::save_groups::party_now(vm)
}

/// The saves on disk, read again into `Ui::all_saves`, and the list of the
/// campaign's saves shown (`show`).
pub(crate) fn refresh(ui: &mut Ui) {
    let loaded = read_all_saves(ui.sandbox_scope);
    for why in &loaded.unread {
        warn!(target: "saves", "{why}");
    }
    ui.all_saves = loaded.all_saves;
    show(ui);
}

/// Refreshes the save list without blocking the main thread during interactive
/// play (uses a dedicated background thread so neither `AsyncComputeTaskPool`
/// shader compilation nor `IoTaskPool` asset loading is delayed). Headless and
/// scripted runs refresh synchronously so scripts observe changes on the same
/// tick.
fn schedule_refresh(
    commands: &mut Commands,
    ui: &mut Ui,
    pending: Option<&mut PendingSaves>,
    headless: Option<&crate::scene::Headless>,
    scripted: Option<&crate::console_view::Scripted>,
) {
    if headless.is_some_and(|h| h.0) || scripted.is_some_and(|s| s.0) {
        refresh(ui);
        return;
    }
    if let Some(pending) = pending {
        pending.rerun = true;
        return;
    }
    commands.insert_resource(PendingSaves {
        rx: spawn_save_scan(ui.sandbox_scope),
        rerun: false,
    });
}

/// The screens' list made of the saves of the campaign the menu or the game
/// is on now. A KOTOR 1 save is never listed while KOTOR 2 is on, and the
/// other way round. A list screen that is open starts over (its rows moved
/// under it).
fn show(ui: &mut Ui) {
    let game = campaign(ui);
    for screen in LISTING {
        ui.stack.rewind(screen);
    }
    ui.vm.saves = ui
        .all_saves
        .iter()
        .filter(|(of, _)| *of == game)
        .map(|(_, view)| view.clone())
        .collect();
    ui.saves_for = Some(game);
}

/// A new game's row: the campaign's start module
/// (`ui::intent::new_game_module`), named as its entry area's ARE `Name`
/// (the area a save there would name; the IFO's `Mod_Name` is a code: K1
/// `end_m01aa`, TSL `001EBO`).
fn new_game(assets: &mut ui::assets::GuiAssets) -> SaveView {
    let module = ui::intent::new_game_module(assets.game);
    let area = assets
        .module_resolver(module)
        .and_then(|resolver| {
            let ir = asset_odyssey::module::ModuleIr::build(
                module,
                &crate::viewer::ResolverSource(&resolver),
            )
            .ok()?;
            ir.areas
                .iter()
                .find(|area| area.resref == ir.entry_area)?
                .name_strref
        })
        .and_then(|strref| ui::draw::Textures::text(assets, ui::skin::Source::Campaign, strref))
        .map(|words| fmt_odyssey::code_page(&words))
        .unwrap_or_else(String::new);
    SaveView {
        area,
        module: module.to_string(),
        ..SaveView::default()
    }
}

/// The screens' saves taken: a load they asked for is in `UiIntents` for the
/// session flow.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct Acted;

pub struct SaveViewPlugin;

fn start_saves(
    mut commands: Commands,
    mut ui: ResMut<Ui>,
    headless: Option<Res<crate::scene::Headless>>,
    scripted: Option<Res<crate::console_view::Scripted>>,
    sandbox: Option<Res<SandboxSession>>,
) {
    ui.sandbox_scope = sandbox.map(|scope| scope.0);
    schedule_refresh(
        &mut commands,
        &mut ui,
        None,
        headless.as_deref(),
        scripted.as_deref(),
    );
}

fn poll_saves(mut commands: Commands, mut ui: ResMut<Ui>, pending: Option<ResMut<PendingSaves>>) {
    let Some(mut pending) = pending else {
        return;
    };
    let loaded = match pending.rx.lock().map(|rx| rx.try_recv()) {
        Ok(Ok(loaded)) => loaded,
        Ok(Err(mpsc::TryRecvError::Empty)) => return,
        Ok(Err(mpsc::TryRecvError::Disconnected)) | Err(_) => {
            commands.remove_resource::<PendingSaves>();
            return;
        }
    };
    if loaded.root != folder_for(ui.sandbox_scope) {
        pending.rx = spawn_save_scan(ui.sandbox_scope);
        pending.rerun = false;
        return;
    }
    for why in &loaded.unread {
        warn!(target: "saves", "{why}");
    }
    let ui = &mut *ui;
    ui.all_saves = loaded.all_saves;
    show(ui);
    if pending.rerun {
        pending.rx = spawn_save_scan(ui.sandbox_scope);
        pending.rerun = false;
    } else {
        commands.remove_resource::<PendingSaves>();
    }
}

fn manual_slot(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit())
}

fn resume_slot(id: &str) -> bool {
    matches!(id, saves::QUICK | saves::TSL_QUICK)
        || saves::AUTOS.contains(&id)
        || saves::TSL_AUTOS.contains(&id)
}

pub(crate) fn sandbox_character(
    game: vfs::Game,
    id: &str,
    from_sandbox: bool,
    resume: bool,
) -> Result<(sim::Save, saves::Meta), String> {
    if !(manual_slot(id) || resume && from_sandbox && resume_slot(id)) {
        return Err("Select a manual save.".into());
    }
    let scope = from_sandbox.then_some(game);
    let (save, meta) = read_for(id, scope)?;
    let root = folder_for(scope).ok_or("no folder for saves here")?;
    if game_of(&root, id, &meta) != game {
        return Err("This character is from a different KOTOR game.".into());
    }
    Ok((save, meta))
}

type CharacterCache = std::collections::BTreeMap<
    std::path::PathBuf,
    (std::time::SystemTime, Option<saves::story::StoryCharacter>),
>;

fn scan_sandbox_characters(cache: &mut CharacterCache) -> Vec<ui::screens::SavedCharacter> {
    let Some(root) = root_folder() else {
        return Vec::new();
    };
    let mut characters = Vec::new();
    for scope in [None, Some(vfs::Game::Kotor1), Some(vfs::Game::Kotor2)] {
        let root = scoped_folder(root.clone(), scope);
        let listing = saves::list(&root);
        let source = if scope.is_some() { "Sandbox" } else { "Story" };
        for (id, meta) in listing.saves {
            if !(manual_slot(&id) || scope.is_some() && resume_slot(&id))
                || listing.damaged.contains(&id)
            {
                continue;
            }
            let game = game_of(&root, &id, &meta);
            // A readable story summary alone cannot start a Sandbox character.
            // Validate the binary in the background and cache by modification time.
            let path = root.join(&id).join("save.kjkv");
            let modified = path.metadata().and_then(|data| data.modified()).ok();
            let saved = if let Some(time) = modified
                && let Some((prior, character)) = cache.get(&path)
                && *prior == time
            {
                character.clone()
            } else {
                let character = saves::read(&root, &id)
                    .ok()
                    .filter(|(save, _)| save.script.sandbox.is_some() == scope.is_some())
                    .and_then(|(save, _)| saves::Story::saved_player(&save));
                if let Some(time) = modified {
                    cache.insert(path, (time, character.clone()));
                }
                character
            };
            let name = saved
                .as_ref()
                .map(|character| character.name.as_str())
                .filter(|name| !name.is_empty())
                .or_else(|| {
                    meta.character
                        .as_ref()
                        .map(|character| character.name.as_str())
                });
            let name = name.filter(|name| !name.is_empty()).unwrap_or(&meta.name);
            characters.push((
                meta.saved,
                ui::screens::SavedCharacter {
                    compatible: saved.is_some(),
                    game,
                    label: format!("{name} ({source}, {})", meta.name),
                    portrait_row: saved.as_ref().map(|character| {
                        let step = crate::alignment_look::aligned(
                            game == vfs::Game::Kotor2,
                            character.alignment,
                        )
                        .step;
                        (character.portrait, step)
                    }),
                    portrait: meta.character.map(|character| character.portrait),
                    resume_only: resume_slot(&id),
                    id,
                    from_sandbox: scope.is_some(),
                },
            ));
        }
    }
    characters.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.label.cmp(&b.1.label)));
    characters
        .into_iter()
        .map(|(_, character)| character)
        .collect()
}

#[derive(Default)]
struct CharacterScan {
    open: bool,
    pending: Option<Mutex<mpsc::Receiver<Vec<ui::screens::SavedCharacter>>>>,
    cache: std::sync::Arc<Mutex<CharacterCache>>,
}

fn show_sandbox_characters(mut ui: ResMut<Ui>, mut scan: Local<CharacterScan>) {
    let open = ui.stack.has("sandbox_character");
    if open && !scan.open {
        let (tx, rx) = mpsc::channel();
        scan.pending = Some(Mutex::new(rx));
        ui.vm.sandbox.characters.clear();
        let cache = std::sync::Arc::clone(&scan.cache);
        std::thread::spawn(move || {
            let mut cache = cache
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let _ = tx.send(scan_sandbox_characters(&mut cache));
        });
    }
    scan.open = open;
    if let Some(pending) = scan.pending.as_mut() {
        let mut characters = match pending
            .get_mut()
            .expect("character scan receiver")
            .try_recv()
        {
            Ok(characters) => characters,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                scan.pending = None;
                ui.vm
                    .feedback
                    .push("Could not load saved characters.".into());
                return;
            }
        };
        if let Some(assets) = ui.assets.as_mut() {
            let game = assets.game;
            for save in characters.iter_mut().filter(|save| save.game == game) {
                if let Some((row, step)) = save.portrait_row
                    && let Some(portrait) = assets.portrait(usize::from(row), step)
                {
                    save.portrait = Some(portrait);
                }
            }
        }
        ui.vm.sandbox.characters = characters;
        scan.pending = None;
    }
}

impl Plugin for SaveViewPlugin {
    fn build(&self, app: &mut App) {
        // `SaveRequest`, `SaveOutcome` and `Autosaved` are the host's
        // (`SimHostPlugin`).
        app.init_resource::<Received>()
            .init_resource::<Played>()
            .add_systems(Startup, start_saves)
            .add_systems(Update, count_played)
            .add_systems(
                Update,
                (poll_saves, show_sandbox_characters, here, act, told)
                    .chain()
                    .in_set(Acted)
                    .after(crate::ui_view::Stepped),
            );
    }
}

/// What a save made now would be: the area's name, its module; none where
/// the world is another's, or not a module's. Also keeps `vm.new_game` in
/// sync with the active campaign when `solo` or `host` is open, cached per
/// game so switching campaigns on the main menu does no synchronous disk I/O.
/// When the campaign changes, the screens' list is made again of the new
/// campaign's saves (`show`), from the saves already read.
fn here(
    mut ui: ResMut<Ui>,
    world: Option<Res<WorldHere>>,
    swap: Option<Res<SceneSwap>>,
    made: Option<Res<crate::character::Made>>,
    mut cached: Local<[Option<SaveView>; 2]>,
    mut key: Local<Option<(ui::intent::CharacterDesc, String)>>,
) {
    let ui = &mut *ui;
    if ui.saves_for != Some(campaign(ui)) {
        show(ui);
    }
    // The screens read each save's screenshot from the saves' folder.
    if let Some(assets) = ui.assets.as_mut()
        && !assets.has_shots_folder()
    {
        assets.set_shots_folder(folder_for(ui.sandbox_scope));
    }
    if (ui.stack.has("solo") || ui.stack.has("host"))
        && let Some(assets) = ui.assets.as_mut()
    {
        let slot = usize::from(assets.game == vfs::Game::Kotor2);
        let entry = cached[slot].get_or_insert_with(|| new_game(assets));
        if ui.vm.new_game.module != entry.module || ui.vm.new_game.area != entry.area {
            ui.vm.new_game = entry.clone();
        }
    }
    let vm = &mut ui.vm;
    vm.load_in_play = world.is_some();
    let module = swap.filter(|_| world.is_some());
    let module = module.as_ref().and_then(|swap| swap.level.module());
    // The character played: the save screens open on its saves. Its key
    // is worked out again only when the character changes.
    let made = made.as_deref().and_then(|made| made.0.as_ref());
    if key.as_ref().map(|(of, _)| of) != made {
        *key = made.map(|made| (made.clone(), saves::character_key(made)));
    }
    let character = key.as_ref().map(|(_, key)| key.as_str());
    if vm
        .here
        .as_ref()
        .map(|here| (here.module.as_str(), here.character.as_deref()))
        == module.map(|module| (module.name.as_str(), character))
    {
        return;
    }
    vm.here = module.map(|module| SaveView {
        // A new save is named after the planet alone, as the area's name
        // shows under the save's picture.
        name: ui::screens::save_groups::planet_and_area(&module.area_title)
            .0
            .to_string(),
        area: module.area_title.clone(),
        module: module.name.clone(),
        character: character.map(String::from),
        pc: made.map_or_else(String::new, |made| made.name.trim().to_string()),
        ..SaveView::default()
    });
}

/// The screens' Save and Delete; the lost box's Load; quick save and quick
/// load, in play with no screen open.
#[allow(clippy::too_many_arguments)]
fn act(
    mut commands: Commands,
    mut ui: ResMut<Ui>,
    mut intents: ResMut<UiIntents>,
    mut request: ResMut<SaveRequest>,
    mut reload: ResMut<ReloadRequest>,
    mut pending: Option<ResMut<PendingSaves>>,
    headless: Option<Res<crate::scene::Headless>>,
    scripted: Option<Res<crate::console_view::Scripted>>,
    actions: Option<Res<crate::pad::Actions>>,
    world: Option<Res<WorldHere>>,
    mut shot: Option<ResMut<crate::save_shot::SaveShot>>,
    windows: Query<(), With<bevy::window::PrimaryWindow>>,
) {
    let ui = &mut *ui;
    // A save with no name is called after its area.
    let ask = |slot: Option<String>, name: String, on_screen: bool, ui: &mut Ui| {
        let Some(here) = ui.vm.here.as_ref() else {
            ui.vm.feedback.push("There is nothing to save here.".into());
            return None;
        };
        Some(Asked {
            shot: None,
            slot,
            name: match name.trim() {
                "" => here.name.clone(),
                name => name.to_string(),
            },
            area: here.area.clone(),
            on_screen,
            party: party_now(&ui.vm),
        })
    };
    let mut rest = Vec::new();
    let mut deleted_any = false;
    for intent in std::mem::take(&mut intents.0) {
        match intent {
            // The Save screen's (open until the save is made), or the
            // console's.
            Intent::Save { slot, name } => {
                let on_screen = ui.stack.has("save");
                if let Some(mut asked) = ask(slot, name, on_screen, ui) {
                    // The screenshot taken as the screens opened.
                    asked.shot = shot.as_deref().and_then(crate::save_shot::SaveShot::latest);
                    request.0 = Some(asked);
                }
            }
            Intent::DeleteSandboxCharacter { game, id } => {
                let from_picker = ui.stack.has("sandbox_character");
                let listed = ui
                    .vm
                    .sandbox
                    .characters
                    .iter()
                    .any(|save| save.from_sandbox && save.game == game && save.id == id);
                if !from_picker || !listed || !manual_slot(&id) {
                    continue;
                }
                let deleted = root_folder()
                    .ok_or_else(|| "no folder for saves here".to_string())
                    .and_then(|root| saves::delete(&scoped_folder(root, Some(game)), &id));
                match deleted {
                    Ok(()) => {
                        ui.vm.sandbox.characters.retain(|save| {
                            !(save.from_sandbox && save.game == game && save.id == id)
                        });
                        ui.stack.rewind("sandbox_character");
                    }
                    Err(why) => refuse_on_screen(ui, why),
                }
            }
            Intent::DeleteSave(id) => {
                let deleted = folder_for(ui.sandbox_scope)
                    .ok_or_else(|| "no folder for saves here".to_string())
                    .and_then(|root| saves::delete(&root, &id));
                if let Err(why) = deleted {
                    warn!(target: "saves", "not deleted: {why}");
                }
                deleted_any = true;
            }
            Intent::BookmarkSave(id, on) => {
                let marked = folder_for(ui.sandbox_scope)
                    .ok_or_else(|| "no folder for saves here".to_string())
                    .and_then(|root| saves::bookmark(&root, &id, on));
                match marked {
                    // The list shows the mark at once, in place, so that it
                    // keeps its place and its cursor.
                    Ok(()) => {
                        for (_, save) in &mut ui.all_saves {
                            if save.id == id {
                                save.bookmarked = on;
                            }
                        }
                        for save in &mut ui.vm.saves {
                            if save.id == id {
                                save.bookmarked = on;
                            }
                        }
                    }
                    Err(why) => warn!(target: "saves", "not bookmarked: {why}"),
                }
            }
            Intent::RenameSave(id, name) => {
                let renamed = folder_for(ui.sandbox_scope)
                    .ok_or_else(|| "no folder for saves here".to_string())
                    .and_then(|root| saves::rename(&root, &id, &name));
                match renamed {
                    // The list shows the new name at once, in place, so that
                    // it keeps its place and its cursor.
                    Ok(()) => {
                        for (_, save) in &mut ui.all_saves {
                            if save.id == id {
                                save.raw_name = Some(name.clone());
                                save.name = shown_name(&id, name.clone(), save.damaged);
                            }
                        }
                        for save in &mut ui.vm.saves {
                            if save.id == id {
                                save.raw_name = Some(name.clone());
                                save.name = shown_name(&id, name.clone(), save.damaged);
                            }
                        }
                    }
                    Err(why) => warn!(target: "saves", "not renamed: {why}"),
                }
            }
            // The party fell (I30 P13): the host loads its latest save in
            // place, for everyone (its own: never a copy of another's
            // game); with none, back to the menu. A guest waits for the
            // host's.
            Intent::ReloadLatest => {
                let latest = ui.vm.saves.iter().find(|save| save.from.is_none());
                match (&world, latest) {
                    (Some(_), Some(latest)) => reload.0 = Some(latest.id.clone()),
                    (Some(_), None) => rest.push(Intent::Session(SessionIntent::ToMenu)),
                    (None, _) => ui.vm.feedback.push("Waiting for the host.".into()),
                }
            }
            other => rest.push(other),
        }
    }
    if deleted_any {
        // Exit select mode and reset cursors immediately, and spawn at most
        // one background save-list scan even for a multi-save delete.
        for screen in LISTING {
            ui.stack.rewind(screen);
        }
        schedule_refresh(
            &mut commands,
            ui,
            pending.as_deref_mut(),
            headless.as_deref(),
            scripted.as_deref(),
        );
    }
    let (Some(actions), Some(_)) = (actions, world) else {
        intents.0 = rest;
        return;
    };
    if !ui.stack.is_open() {
        let quick = quick_id(ui);
        if actions.pressed(Action::QuickSave)
            && let Some(asked) = ask(Some(quick.into()), QUICK_NAME.into(), false, ui)
        {
            // In a window, a quick save waits for a screenshot of its own
            // (`save_shot`). With no window it is made at once.
            match shot.as_deref_mut().filter(|_| !windows.is_empty()) {
                Some(shot) => shot.quick(asked),
                None => request.0 = Some(asked),
            }
        }
        // Loaded as the screens' Load is: the session flow refuses it while
        // hosting, and says why.
        if actions.pressed(Action::QuickLoad) {
            let active = campaign(ui);
            let exists = ui.vm.saves.iter().any(|save| save.id == quick)
                || folder_for(ui.sandbox_scope).is_some_and(|root| {
                    saves::read_bytes(&root, quick)
                        .ok()
                        .is_some_and(|(_, meta)| game_of(&root, quick, &meta) == active)
                });
            if exists {
                rest.push(Intent::Session(SessionIntent::Solo {
                    save: Some(quick.into()),
                    character: None,
                    campaign: None,
                }));
            } else {
                ui.vm.feedback.push("There is no quick save yet.".into());
            }
        }
    }
    intents.0 = rest;
}

/// What a save made tells at the window's right edge (`progress::Told`).
const SAVED: &str = "Game saved";

/// A save made: listed, told ("Game saved" at the right edge, under the
/// minimap), and the Save screen that asked closed back to the game;
/// refused, told why (in a message over the Save screen when it asked).
/// An autosave is listed without a word.
#[allow(clippy::too_many_arguments)]
fn told(
    mut commands: Commands,
    mut ui: ResMut<Ui>,
    mut outcome: ResMut<SaveOutcome>,
    mut autosaved: ResMut<Autosaved>,
    mut received: ResMut<Received>,
    mut pending: Option<ResMut<PendingSaves>>,
    headless: Option<Res<crate::scene::Headless>>,
    scripted: Option<Res<crate::console_view::Scripted>>,
    summary: Option<ResMut<crate::progress::Told>>,
) {
    let ui = &mut *ui;
    let mut needs_refresh = false;
    if std::mem::take(&mut autosaved.0) {
        needs_refresh = true;
    }
    for kept in received.0.drain(..) {
        match kept {
            Ok(_) => {
                needs_refresh = true;
                ui.vm
                    .feedback
                    .push("The host's save was copied here.".into());
            }
            Err(why) => ui.vm.feedback.push(why),
        }
    }
    if let Some(Saved { result, on_screen }) = outcome.0.take() {
        match result {
            Ok(id) => {
                needs_refresh = true;
                if on_screen {
                    ui.stack.clear();
                }
                let quick = id == saves::QUICK || id == saves::TSL_QUICK;
                ui.vm
                    .feedback
                    .push(if quick { "Quick saved." } else { "Game saved." }.into());
                if let Some(mut summary) = summary {
                    summary.notices.push(SAVED.into());
                }
            }
            Err(why) if on_screen => refuse_on_screen(ui, why),
            // A key's save refused is told where "Game saved" would have been,
            // so a quick load after it is not taken for the save just asked.
            Err(why) => {
                if let Some(mut summary) = summary {
                    summary.notices.push(why.clone());
                }
                ui.vm.feedback.push(why);
            }
        }
    }
    if needs_refresh {
        // Evict cached save screenshots so a slot overwritten within the same
        // second always reloads its updated `screen.png`.
        if let Some(assets) = ui.assets.as_mut() {
            assets.release_shots();
        }
        schedule_refresh(
            &mut commands,
            ui,
            pending.as_deref_mut(),
            headless.as_deref(),
            scripted.as_deref(),
        );
    }
}
