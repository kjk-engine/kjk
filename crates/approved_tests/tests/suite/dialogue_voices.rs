use std::sync::Arc;

use approved_tests::{ResolverSource, discovery, module_source};
use session::imported::{self, Imported};
use session::{AreaCache, Overrides, Request, plan_with};
use sim::motion::AnimTable;
use vfs::resolver::{Resolver, TextureQuality};
use vfs::{DirIndex, Game};

#[test]
fn voice_resolution_without_precomputed_table() {
    approved_tests::init_stage_plugins();
    let probes = session::voice_resolution_probes();
    let failed: Vec<_> = probes
        .into_iter()
        .filter_map(|(name, result)| result.err().map(|err| (name, err)))
        .collect();
    assert!(
        failed.is_empty(),
        "voice resolution probes failed: {failed:?}"
    );
}

#[test]
fn imported_none_voices_matches_live_endar_spire() {
    approved_tests::init_stage_plugins();
    let discovery = discovery();
    let Some(install) = discovery.get(Game::Kotor1) else {
        println!("skipped: no KOTOR install (set KJK_KOTOR1 in .env)");
        return;
    };
    let index = DirIndex::of_install(install).expect("K1 DirIndex builds");
    let base =
        Resolver::base(Game::Kotor1, &index, TextureQuality::High).expect("K1 base resolver opens");
    let templates = imported::templates(&ResolverSource(base));
    let source = module_source(&discovery, Game::Kotor1, "end_m01aa")
        .expect("end_m01aa module source opens");

    let anims = Arc::new(AnimTable::stand_in());
    let request = Request::new("k1", "end_m01aa", None, 1);

    let live = plan_with(
        &source,
        &request,
        anims.clone(),
        Overrides::PLAY,
        None,
        &|_| {},
    )
    .expect("live end_m01aa plan succeeds");

    let cache = AreaCache::with_imported(Arc::new(Imported {
        templates,
        voices: None,
    }));
    let imported_no_voices = plan_with(
        &source,
        &request,
        anims,
        Overrides::PLAY,
        Some(&cache),
        &|_| {},
    )
    .expect("imported(voices: None) end_m01aa plan succeeds");

    assert_eq!(live.level.digest(), imported_no_voices.level.digest());

    let live_lib = live.level.scripts().expect("live script library present");
    let no_voices_lib = imported_no_voices
        .level
        .scripts()
        .expect("imported script library present");
    assert_eq!(live_lib.digest(), no_voices_lib.digest());
    assert_eq!(live_lib.digests().voices, no_voices_lib.digests().voices);

    let trask = no_voices_lib
        .dialogue("end_trask01")
        .expect("end_trask01 dialogue present");
    let node = trask.entries.get(55).expect("end_trask01 entry 55 present");
    assert!(
        no_voices_lib.entry_voice(trask, node, None).is_some(),
        "end_trask01 entry 55 must resolve a voice when Imported.voices is None"
    );
}

#[cfg(feature = "rig")]
#[test]
fn game_dialogue_voice_probes() {
    approved_tests::init_stage_plugins();
    let failed: Vec<_> = kjk_game::import_verbs::voices_key_probes()
        .into_iter()
        .chain(kjk_game::dialogue_view::stop_line_probes())
        .filter_map(|(name, result)| result.err().map(|err| (name, err)))
        .collect();
    assert!(
        failed.is_empty(),
        "game dialogue voice probes failed: {failed:?}"
    );
}
