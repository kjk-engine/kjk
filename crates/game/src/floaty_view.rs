//! Floating words over creatures in `kjk play` (render side only, from the
//! presented snapshot): each kill's XP the party gained (`Progress::kills`)
//! over its dead, "XP 25" in KOTOR's magenta, following its head's node on
//! the screen and fading out over `Kill::SHOWN_MS` (`ui::screens::floaty`);
//! the feedback scripts float (`Progress::feedback`, `DisplayFeedBackText`:
//! "Resisted", "Immune", "Saved") over `Feedback::SHOWN_MS`, and a skill
//! check's outcome over its user, starred (`*failure*`: `STARRED`); the damage a
//! hit does, as the K1 executable floats it (`Damages`); none while the one
//! it floats over is off the screen or behind the camera. The word "miss"
//! floats over the target when the player's own melee attack misses, as the
//! K1 executable floats it (`Damages::missed`). With KOTOR 2's feedback
//! option "Floating Numbers" off, the experience, the damage and "miss" do
//! not float, as KOTOR 2 floats none of them then.

use std::collections::BTreeMap;

use bevy::prelude::*;
use sim::combat::{Delivery, Event, Fighter, Outcome};
use sim::hooks::{ModFloatingFeedbackEntry, feedback_kind};
use sim::{Feedback, Kill, SimId};
use ui::draw::Textures as _;
use ui::screens::floaty::{XP_COLOR, XP_LINE};
use ui::skin::Source;

use crate::cast::Hitboxes;
use crate::lifecycle_view::SceneCamera;
use crate::sim_host::{OwnSeat, PresentedSnapshot, SceneSwap};
use crate::ui_view::Ui;

/// The damage numbers floated, as the K1 executable floats them (its
/// "Floating Numbers" option on): a hit's damage (in whole hit points) in
/// red over the one it lands on when the player's own character dealt it,
/// and over the player's own character whoever dealt it; for
/// `DAMAGE_SHOWN_MS`, from when the view first saw the hit. Any other
/// damage (another's, a script's with no player behind it) floats nothing.
#[derive(Default)]
struct Damages {
    generation: Option<u32>,
    /// Each character's next event unseen.
    seen: BTreeMap<SimId, u16>,
    /// Over whom, how much, from when (world ms).
    shown: Vec<(u32, i32, u64)>,
    /// The "miss" words: over whom, from when (world ms).
    missed: Vec<(u32, u64)>,
}

const DAMAGE_COLOR: [f32; 3] = [0.74, 0.11, 0.0];
const DAMAGE_SHOWN_MS: u64 = 1500;
/// K1 draws the word "miss" in white.
const MISS_COLOR: [f32; 3] = [1.0, 1.0, 1.0];
const MOD_FEEDBACK_SHOWN_MS: u64 = 1500;

pub use session::combat_mode::{decode_mod_floating_feedback_notice, format_mod_floating_feedback};

/// Structured floating feedback events emitted by ABI v7 mods via
/// `SimCmd::EmitFloatingFeedback` (`SimWorld::take_mod_floating_feedback` on
/// the authority, or `MOD_NOTICE_TAG_FLOATING_FEEDBACK` on co-op clients).
#[derive(Resource, Default, Debug, Clone)]
pub struct IncomingModFloatingFeedback(pub Vec<ModFloatingFeedbackEntry>);

#[derive(Default)]
struct ModFloaties {
    generation: Option<u32>,
    /// `(entity_id, text_bytes, color, at_ms)`
    shown: Vec<(u32, Vec<u8>, [f32; 3], u64)>,
}

impl Damages {
    /// Follows the `fighters` at `now` (world ms), `me` the player's own
    /// character: their new hits' numbers begin, those shown their time
    /// end.
    fn follow<'a>(
        &mut self,
        now: u64,
        fighters: impl Iterator<Item = (SimId, &'a Fighter)>,
        me: Option<SimId>,
    ) {
        self.shown
            .retain(|&(.., at)| now.saturating_sub(at) < DAMAGE_SHOWN_MS);
        self.missed
            .retain(|&(_, at)| now.saturating_sub(at) < DAMAGE_SHOWN_MS);
        for (id, fighter) in fighters {
            let Some(last) = self.seen.insert(id, fighter.next_event) else {
                continue;
            };
            let fresh = fighter.next_event.wrapping_sub(last);
            if fresh > u16::MAX / 2 {
                continue;
            }
            let hits = fighter.newest().take(usize::from(fresh)).filter(|event| {
                event.damage > 0
                    && matches!(
                        event.result,
                        Outcome::Hit | Outcome::Critical | Outcome::Automatic
                    )
                    && me.is_some_and(|me| event.by == Some(me) || id == me)
            });
            let new: Vec<_> = hits
                .filter_map(|event| Some((id.0, event.whole_damage()?.max(1), now)))
                .collect();
            // Newest first in the events; floated in the order dealt.
            self.shown.extend(new.into_iter().rev());
            let misses = (fighter.newest().take(usize::from(fresh)))
                .filter(|event| floats_miss(event, me))
                .count();
            self.missed.extend(std::iter::repeat_n((id.0, now), misses));
        }
    }
}

/// Whether `event`, a blow on a character, floats the word "miss" over that
/// character, `me` being the player's own character. The K1 executable
/// floats "miss" over the target of each attack in a melee round that does
/// not hit, and only when the player's own character made the attack. A
/// missed blaster shot floats nothing, and nothing floats when another
/// character misses the player.
///
/// The Classic mode's melee blows that do not hit are recorded as a miss, a
/// dodge or a parry. A lightsaber block of the action combat is also
/// recorded as a parry, with the place where the blades met (`Event::at`).
/// That block is no attack roll, so it floats nothing.
fn floats_miss(event: &Event, me: Option<SimId>) -> bool {
    let melee = matches!(
        event.weapon,
        Some(Delivery::Melee | Delivery::Saber(_) | Delivery::Baton | Delivery::Unarmed)
    );
    matches!(
        event.result,
        Outcome::Miss | Outcome::Dodged | Outcome::Parried
    ) && melee
        && event.at.is_none()
        && me.is_some_and(|me| event.by == Some(me))
}

pub struct FloatyViewPlugin;

impl Plugin for FloatyViewPlugin {
    fn build(&self, app: &mut App) {
        // After the scene's camera has its place for the frame, so the
        // words are drawn where this frame's camera sees their creatures
        // (`ui_view::Floated`).
        app.init_resource::<IncomingModFloatingFeedback>()
            .add_systems(
                PostUpdate,
                (show, floor_labels)
                    .chain()
                    .run_if(resource_exists::<PresentedSnapshot>)
                    .after(bevy::transform::TransformSystems::Propagate)
                    .before(crate::ui_view::Floated),
            );
    }
}

#[allow(clippy::too_many_arguments)]
fn show(
    presented: Res<PresentedSnapshot>,
    (swap, seat): (Option<Res<SceneSwap>>, Option<Res<OwnSeat>>),
    hitboxes: Option<Res<Hitboxes>>,
    places: Query<&GlobalTransform>,
    cameras: Query<(&GlobalTransform, &Camera), SceneCamera>,
    mut ui: ResMut<Ui>,
    (mut damages, mut mod_floaties, mut incoming_mod): (
        Local<Damages>,
        Local<ModFloaties>,
        Option<ResMut<IncomingModFloatingFeedback>>,
    ),
    mut facts: ResMut<console::DumpFacts>,
    session_gen: Option<Res<crate::session_flow::SessionGen>>,
    origin: Option<Res<crate::scene::RenderOrigin>>,
    mut seen_gen: Local<u64>,
) {
    let generation = session_gen.map_or(0, |session| session.0);
    if *seen_gen != generation {
        *seen_gen = generation;
        *damages = Damages::default();
    }
    let snapshot = presented.0.current();
    // What the sim floats (over whom, the strref) and what was drawn.
    if facts.wanted() {
        facts.0.insert(
            "floaties".into(),
            serde_json::json!({
                "feedback": snapshot.progress.feedback.iter()
                    .map(|feedback| [feedback.over, feedback.strref])
                    .collect::<Vec<_>>(),
                "drawn": ui.vm.floaties.iter()
                    .map(|floaty| String::from_utf8_lossy(&floaty.text).into_owned())
                    .collect::<Vec<_>>(),
            }),
        );
    }
    let step = |was: Option<u32>| swap.as_ref()?.step_since(was?);
    let generation = swap.as_ref().map(|swap| swap.generation);
    // The numbers float on over the same characters after a step through a
    // doorway.
    if step(damages.generation).is_some() {
        damages.generation = generation;
    }
    if step(mod_floaties.generation).is_some() {
        mod_floaties.generation = generation;
    }
    if damages.generation != generation {
        *damages = Damages {
            generation,
            ..Damages::default()
        };
    }
    if mod_floaties.generation != generation {
        *mod_floaties = ModFloaties {
            generation,
            shown: Vec::new(),
        };
    }
    mod_floaties
        .shown
        .retain(|&(.., at)| snapshot.time_ms.saturating_sub(at) < MOD_FEEDBACK_SHOWN_MS);
    let me = crate::cast::me(snapshot, seat.map_or(sim::Seat(0), |seat| seat.0));
    let fighters = snapshot
        .entities
        .iter()
        .filter_map(|entity| Some((entity.id, entity.fighter.as_ref()?)));
    damages.follow(snapshot.time_ms, fighters, me);
    let progress = &snapshot.progress;
    let text = |strref: u32| {
        ui.assets
            .as_ref()
            .and_then(|assets| assets.text(Source::Campaign, strref))
            .map(|text| fmt_odyssey::tlk::unbraced(&text))
    };
    if let Some(incoming) = incoming_mod.as_deref_mut()
        && !incoming.0.is_empty()
    {
        for entry in incoming.0.drain(..) {
            // `sim_v7` also pushes `strref_or_key != 0` into `snapshot.progress.feedback`;
            // avoid showing a duplicate when `feedback_kind == STRREF` is already present.
            if entry.feedback_kind == feedback_kind::STRREF
                && entry.strref_or_key != 0
                && progress.feedback.iter().any(|f| {
                    f.over == entry.entity
                        && f.strref == entry.strref_or_key
                        && f.at_ms == entry.at_ms
                })
            {
                continue;
            }
            if let Some((words, color)) = format_mod_floating_feedback(&entry, &text) {
                let at_ms = entry.at_ms.min(snapshot.time_ms);
                mod_floaties.shown.push((entry.entity, words, color, at_ms));
            }
        }
    }
    // KOTOR 2's feedback option "Floating Numbers" off floats no experience
    // and no damage. The scripts' feedback words still float.
    let numbers = ui::feedback::on(&ui.vm.settings, ui::feedback::FLOATING_NUMBERS);
    let kills: &[Kill] = if numbers { &progress.kills } else { &[] };
    let dealt: &[(u32, i32, u64)] = if numbers { &damages.shown } else { &[] };
    let missed: &[(u32, u64)] = if numbers { &damages.missed } else { &[] };
    let (Some(camera), false) = (
        cameras.single().ok(),
        kills.is_empty()
            && progress.feedback.is_empty()
            && dealt.is_empty()
            && missed.is_empty()
            && mod_floaties.shown.is_empty(),
    ) else {
        ui.vm.floaties.clear();
        return;
    };
    let label = text(XP_LINE).unwrap_or_else(|| b"XP".to_vec());
    // Each line: over whom, its words, colour, when and for how long.
    let kills = kills.iter().map(|kill| {
        let mut words = label.clone();
        words.extend(format!(" {}", kill.xp).bytes());
        (kill.dead, words, XP_COLOR, kill.at_ms, Kill::SHOWN_MS)
    });
    let feedback = progress.feedback.iter().map(|feedback| {
        // A row with no strref reads so in KOTOR.
        let words = match feedback.strref {
            0 => None,
            strref => text(strref),
        };
        let mut words = words.unwrap_or_else(|| BAD_STRREF.to_vec());
        if STARRED.contains(&feedback.strref) {
            words = [b"*", &words[..], b"*"].concat();
        }
        let color = FEEDBACK_COLOR;
        (
            feedback.over,
            words,
            color,
            feedback.at_ms,
            Feedback::SHOWN_MS,
        )
    });
    let dealt = dealt.iter().map(|&(over, hp, at_ms)| {
        let words = hp.to_string().into_bytes();
        (over, words, DAMAGE_COLOR, at_ms, DAMAGE_SHOWN_MS)
    });
    // The install's own word for "miss": "miss" in English K1.
    let miss = text(session::combat_mode::MISS_STRREF).unwrap_or_else(|| b"miss".to_vec());
    let missed = missed
        .iter()
        .map(|&(over, at_ms)| (over, miss.clone(), MISS_COLOR, at_ms, DAMAGE_SHOWN_MS));
    let mod_lines = mod_floaties
        .shown
        .iter()
        .map(|(over, words, color, at_ms)| {
            (*over, words.clone(), *color, *at_ms, MOD_FEEDBACK_SHOWN_MS)
        });
    let lines: Vec<_> = kills
        .chain(feedback)
        .chain(dealt)
        .chain(missed)
        .chain(mod_lines)
        .collect();
    let floaties =
        lines
            .iter()
            .enumerate()
            .filter_map(|(at, (whom, words, color, at_ms, shown_ms))| {
                let age = snapshot.time_ms.saturating_sub(*at_ms);
                let id = SimId(*whom);
                let over = crate::bark_view::over(
                    snapshot,
                    id,
                    0.0,
                    hitboxes.as_deref(),
                    &places,
                    camera,
                    origin.as_deref(),
                )?;
                Some(ui::vm::FloatyView {
                    text: words.clone(),
                    color: *color,
                    alpha: 1.0 - age as f32 / *shown_ms as f32,
                    over,
                    stacked: lines[at + 1..]
                        .iter()
                        .filter(|line| line.0 == *whom)
                        .count(),
                })
            });
    ui.vm.floaties = floaties.collect();
}

/// The floors stage's labels (`floor_arena::labels`), floated over the
/// patches near the player's own character, in KOTOR's floaty words.
fn floor_labels(
    presented: Res<PresentedSnapshot>,
    (swap, seat): (Option<Res<SceneSwap>>, Option<Res<OwnSeat>>),
    cameras: Query<(&GlobalTransform, &Camera), SceneCamera>,
    origin: Option<Res<crate::scene::RenderOrigin>>,
    mut ui: ResMut<Ui>,
) {
    if swap.is_none_or(|swap| swap.level.name() != crate::floor_arena::NAME) {
        return;
    }
    let Ok((place, camera)) = cameras.single() else {
        return;
    };
    let snapshot = presented.0.current();
    let me = crate::cast::me(snapshot, seat.map_or(sim::Seat(0), |seat| seat.0))
        .and_then(|id| snapshot.get(id));
    let Some(me) = me else {
        return;
    };
    for (middle, words) in crate::floor_arena::labels(me.position) {
        let at = crate::scene::to_bevy_world(Vec3::from_array(middle), origin.as_deref());
        let Some(share) = camera
            .world_to_viewport(place, at)
            .ok()
            .zip(camera.logical_viewport_size())
            .map(|(at, size)| at / size)
            .filter(|share| (0.0..=1.0).contains(&share.x) && (0.0..=1.0).contains(&share.y))
        else {
            continue;
        };
        let lines = words
            .into_iter()
            .enumerate()
            .map(|(row, words)| ui::vm::FloatyView {
                text: words.into_bytes(),
                color: LABEL_COLOR,
                alpha: 1.0,
                over: [share.x, share.y],
                stacked: 1 - row,
            });
        ui.vm.floaties.extend(lines);
    }
}

const LABEL_COLOR: [f32; 3] = [0.85, 0.85, 0.8];

/// The damage numbers' probes (`kjk sim probes --only "damage numbers"`):
/// the player's own hits float over the struck, any hit on the player
/// over it, others' none; each for 1.5 s.
#[cfg(feature = "probes")]
pub fn damage_probes() -> sim::probe::Checks {
    use sim::combat::{Event, Location};
    use sim::probe::check;
    let (me, foe, other) = (SimId(1), SimId(2), SimId(3));
    let mut fighters = [me, foe, other].map(|id| (id, Fighter::fresh(30, 0)));
    let mut damages = Damages::default();
    let follow = |damages: &mut Damages, fighters: &[(SimId, Fighter)], now| {
        damages.follow(now, fighters.iter().map(|(id, f)| (*id, f)), Some(me));
    };
    follow(&mut damages, &fighters, 0);
    let hit = |by: SimId, damage: i32| Event {
        sequence: 0,
        tick: 0,
        by: Some(by),
        result: Outcome::Hit,
        location: Location::None,
        damage,
        weapon: None,
        at: None,
        visual: None,
        wild: false,
    };
    fighters[1].1.record(hit(me, 649));
    fighters[1].1.record(hit(me, 25));
    fighters[1].1.record(hit(me, i32::MAX));
    fighters[0].1.record(hit(foe, 300));
    fighters[2].1.record(hit(foe, 500));
    follow(&mut damages, &fighters, 100);
    let shown = damages.shown.clone();
    let death = hit(me, i32::MAX).whole_damage();
    let ordinary = hit(me, i32::MAX - 1).whole_damage();
    follow(&mut damages, &fighters, 1600);
    vec![
        (
            "the player's own hits and the hits on it float",
            check(
                shown == [(me.0, 3, 100), (foe.0, 6, 100), (foe.0, 1, 100)]
                    && damages.shown.is_empty(),
                format!("{shown:?}, after 1.5 s {:?}", damages.shown),
            ),
        ),
        (
            "a death effect has no numeric damage and large ordinary hits still round",
            check(
                death.is_none() && ordinary == Some(21_474_836),
                format!("death {death:?}, ordinary {ordinary:?}"),
            ),
        ),
    ]
}

/// The "miss" probes (`PARITY-FIXES.md`, R2 and R16). The player's own
/// melee attack that misses, or that the target dodges or parries in the
/// Classic mode, floats one "miss" over the target. Nothing floats for a
/// lightsaber block of the action combat, for a missed blaster shot of the
/// player, for an enemy's miss on the player, or for a duel between two
/// other characters.
#[cfg(feature = "probes")]
pub fn miss_probes() -> sim::probe::Checks {
    use sim::combat::Location;
    use sim::combat::sheet::Blaster;
    use sim::probe::check;
    let (me, foe, other) = (SimId(1), SimId(2), SimId(3));
    let blow = |by: SimId, result: Outcome, weapon: Delivery, at: Option<[i32; 3]>| Event {
        sequence: 0,
        tick: 0,
        by: Some(by),
        result,
        location: Location::None,
        damage: 0,
        weapon: Some(weapon),
        at,
        visual: None,
        wild: false,
    };
    let saber = Delivery::Saber(sim::combat::sheet::SaberShape::Single);
    // Each case: who is struck, the blow, and how many "miss" words float.
    let cases = [
        (
            "the player misses",
            foe,
            blow(me, Outcome::Miss, Delivery::Melee, None),
            1,
        ),
        (
            "the target dodges",
            foe,
            blow(me, Outcome::Dodged, saber, None),
            1,
        ),
        (
            "the target parries",
            foe,
            blow(me, Outcome::Parried, Delivery::Melee, None),
            1,
        ),
        (
            "a blade blocks",
            foe,
            blow(me, Outcome::Parried, saber, Some([0, 0, 0])),
            0,
        ),
        (
            "the player's bolt misses",
            foe,
            blow(me, Outcome::Miss, Delivery::Blaster(Blaster::Pistol), None),
            0,
        ),
        (
            "an enemy misses the player",
            me,
            blow(foe, Outcome::Miss, Delivery::Melee, None),
            0,
        ),
        (
            "an enemy's bolt misses",
            me,
            blow(foe, Outcome::Miss, Delivery::Blaster(Blaster::Pistol), None),
            0,
        ),
        (
            "two others duel",
            other,
            blow(foe, Outcome::Miss, saber, None),
            0,
        ),
    ];
    cases
        .into_iter()
        .map(|(name, struck, event, wanted)| {
            let mut fighters = [(struck, Fighter::fresh(30, 0))];
            let mut damages = Damages::default();
            let follow = |damages: &mut Damages, fighters: &[(SimId, Fighter)], now| {
                damages.follow(now, fighters.iter().map(|(id, f)| (*id, f)), Some(me));
            };
            follow(&mut damages, &fighters, 0);
            fighters[0].1.record(event);
            follow(&mut damages, &fighters, 100);
            let floated = damages.missed.clone();
            let over = floated.iter().all(|&(over, _)| over == struck.0);
            (
                name,
                check(floated.len() == wanted && over, format!("{floated:?}")),
            )
        })
        .collect()
}

/// A skill check's outcome floating over its user (`sim::locks::floats`),
/// which K1's client draws between stars: `*failure*`.
const STARRED: [u32; 4] = {
    use sim::locks::lines;
    [
        lines::SUCCESS,
        lines::FAILURE,
        lines::SKILL_TOO_LOW,
        lines::IMPOSSIBLE,
    ]
};

/// What KOTOR floats for a feedback row with no strref.
const BAD_STRREF: &[u8] = b"BAD STRREF";

/// The colour feedback floats in [verify: KOTOR's `CSWCObject` feedback
/// colour; white here].
const FEEDBACK_COLOR: [f32; 3] = [1.0, 1.0, 1.0];
