//! Reading what a peer sent and what a cancelled load left behind.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use asset_odyssey::module::{Source, StyleRow};
use fmt_odyssey::ResType;
use rules::task_budget::TaskBudget;
use session::{AreaCache, Overrides, Request, plan_with_additions_cancellable};
use sim::action::Action;
use sim::motion::AnimTable;
use sim::{
    CellId, CellWorld, Recording, Save, SimWorld, StepReason, TickInput, TickRate, WorldConfig,
};

use crate::{A, scripted};

/// An action for a cell in an action for a cell is refused, however deep it
/// goes. A peer could once send enough of them to overflow the host's stack.
#[test]
fn nested_actions_are_refused_at_any_depth() {
    let plain = Action::Open(3);
    let inner = plain.to_bytes();
    let outer = plain.clone().in_cell(CellId(1));
    assert_eq!(Action::from_bytes(&outer.to_bytes()), Ok(outer.clone()));
    let prefix = &outer.to_bytes()[..outer.to_bytes().len() - inner.len()];
    for depth in [2, 3, 1_000, 2_000_000] {
        let mut bytes = prefix.repeat(depth);
        bytes.extend(&inner);
        assert!(Action::from_bytes(&bytes).is_err(), "{depth} deep");
        // Without the action itself the bytes end too soon.
        let cut = &bytes[..bytes.len() - inner.len()];
        assert!(Action::from_bytes(cut).is_err(), "{depth} deep, cut off");
    }
}

/// A module's files, of which the load is cancelled at read number `stop`. As
/// in the resolver, every read after that finds nothing.
struct Cancelled<'a> {
    files: &'a dyn Source,
    reads: AtomicUsize,
    stop: usize,
    cancel: Arc<AtomicBool>,
}

impl<'a> Cancelled<'a> {
    fn new(files: &'a dyn Source, stop: usize) -> Cancelled<'a> {
        Cancelled {
            files,
            reads: AtomicUsize::new(0),
            stop,
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    /// The source for one more read, if the load still goes on.
    fn go_on(&self) -> Option<&dyn Source> {
        if self.reads.fetch_add(1, Ordering::Relaxed) >= self.stop {
            self.cancel.store(true, Ordering::Release);
        }
        (!self.cancel.load(Ordering::Acquire)).then_some(self.files)
    }
}

impl Source for Cancelled<'_> {
    fn read(&self, resref: &str, restype: ResType) -> Option<Vec<u8>> {
        self.go_on()?.read(resref, restype)
    }
    fn exists(&self, resref: &str, restype: ResType) -> bool {
        self.go_on()
            .is_some_and(|files| files.exists(resref, restype))
    }
    fn names(&self, restype: ResType) -> Vec<String> {
        self.files.names(restype)
    }
    fn own_names(&self, restype: ResType) -> Vec<String> {
        self.files.own_names(restype)
    }
    fn override_names(&self, restype: ResType) -> Vec<String> {
        self.files.override_names(restype)
    }
    fn voice(&self, resref: &str) -> Option<Vec<u8>> {
        self.go_on()?.voice(resref)
    }
    fn talk(&self) -> Option<Arc<fmt_odyssey::tlk::Tlk>> {
        self.files.talk()
    }
    fn lent_script(&self, resref: &str) -> bool {
        self.files.lent_script(resref)
    }
    fn door_tag_from_git(&self) -> bool {
        self.files.door_tag_from_git()
    }
    fn lent_icon_map(&self) -> std::collections::BTreeMap<u16, u16> {
        self.files.lent_icon_map()
    }
    fn power_shapes(&self) -> Vec<(String, String, u8)> {
        self.files.power_shapes()
    }
    fn saber_styles(&self) -> Vec<StyleRow> {
        self.files.saber_styles()
    }
}

/// Loads the module with the kept `cache`, cancelled at read number `stop`.
/// Returns the level's digest, if it loaded, and how many reads were made.
fn load(files: &dyn Source, cache: &AreaCache, stop: usize) -> (Option<[u8; 32]>, usize) {
    let source = Cancelled::new(files, stop);
    let budget = TaskBudget::foreground(Arc::clone(&source.cancel));
    let plan = plan_with_additions_cancellable(
        &source,
        &Request::new("k1", "end_m01aa", None, 1),
        Arc::new(AnimTable::stand_in()),
        Overrides::PLAY,
        Some(cache),
        None,
        Some(&budget),
        &|_| {},
    );
    let level = plan.ok().map(|plan| plan.level.digest());
    (level, source.reads.load(Ordering::Relaxed))
}

/// A recording from before world streaming still converts. It does not say
/// which save version its scripts were written with, and the reader once took
/// them for scripts of today. The recording is 40 ticks in the placeholder
/// arena, made with `kjk sim record`.
#[test]
fn a_recording_from_before_world_streaming_converts() {
    let old = include_bytes!("../../recordings/before-m4.kjkr");
    assert!(Recording::decode(old).is_err(), "it has an older version");
    let recording = Recording::decode_converting(old).expect("it converts");
    assert_eq!(recording.ticks.len(), 40);
}

/// A load that is cancelled, at whichever read, leaves nothing in the cache
/// that changes the next load.
#[test]
fn a_cancelled_load_does_not_change_the_next_one() {
    approved_tests::init_stage_plugins();
    let discovery = approved_tests::discovery();
    let game = vfs::Game::Kotor1;
    let files = match approved_tests::module_source(&discovery, game, "end_m01aa") {
        Ok(files) => files,
        Err(why) => {
            println!("skipped: {why}");
            return;
        }
    };
    let (whole, reads) = load(&files, &AreaCache::default(), usize::MAX);
    let whole = whole.expect("the module loads");
    const CUTS: usize = 24;
    for cut in 1..CUTS {
        let cache = AreaCache::default();
        let stop = reads * cut / CUTS;
        load(&files, &cache, stop);
        let (next, _) = load(&files, &cache, usize::MAX);
        assert_eq!(next, Some(whole), "after a stop at read {stop} of {reads}");
    }
}

/// A save names a Force power that the game has no more. The world that loaded
/// it still reports the power after a tick is taken back.
#[test]
fn a_report_of_the_load_outlives_a_tick_done_again() {
    let level = |row: u16, power: &str| {
        let powers = vec![(row, power.to_string())];
        approved_tests::arena().with_scripts(scripted([]).with_row_labels(powers, Vec::new()))
    };
    let had = level(290, "gone");
    let mut world = SimWorld::new(WorldConfig::one_seat(), had.clone()).expect("the arena");
    let mut snapshot = world.snapshot();
    let sheet = snapshot.entities[0].sheet.as_mut().expect("the player");
    sheet.powers.insert(290);
    let save = Save {
        hz: TickRate::default().hz(),
        level: had.id(),
        snapshot,
        script: world.script_state().clone(),
        stances: world.stance_ids(),
        power_labels: world.power_labels(),
        feat_labels: world.feat_labels(),
        mods: world.saved_mods(),
    };
    let loaded = save.world(&level(0, "push"), 1, None).expect("the save");
    let gone = ["gone".to_string()];
    assert_eq!(loaded.powers_gone(), &gone);

    let mut cell = CellWorld::from_sim(A, loaded);
    let campaign = cell.extract_campaign();
    let tick = cell.snapshot().tick + 1;
    let point = cell.rewind_point(tick);
    cell.step(tick, &TickInput::default(), 8, StepReason::Authority);
    cell.rewind(point, &campaign, &campaign);
    assert_eq!(cell.sim().powers_gone(), &gone);
}
