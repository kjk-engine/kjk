//! Fights between two groups of ships with AI pilots, from the start to the end.
//!
//! The program `matchups` in `examples` runs many of them on all cores of the computer.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use sim::fight_groups::{self, Course, Fate, Group, Strike, Terms};
use sim::probe::{Checks, check};
use sim_core::{InternId, Medium, PartInstanceId};
use sim_world::craft::{Cargo, RigidState};
use vehicle_api::skirmish::{
    ATTACKS, Aim, Attack, BACK_S, Entrant, Hits, RUN_MS, SIZES, Skirmish, SkirmishRules,
};
use vehicle_api::{Detail, PartRules, VehicleCatalog};

use crate::checked;

/// The ships of the fights that no record of kjk has.
pub const SHIPS: &str = r#"
schema = 1

[[records]]
record = "probe.fights:vehicle/fighter"
[records.fields]
name = "Fighter"
mass_kg = 6000
hull = [{ at = [0.0, 0.0, 0.0], half = [6.0, 5.0, 2.0] }]
tuning = { vacuum = "probe.fights:handling/fighter" }
hull_points = 400
signature = 0.8
[records.fields.seats.pilot]
kind = "pilot"
at = [0.0, 0.0, 0.4]
channels = ["flight", "weapon.0"]
[records.fields.hardpoints.gun]
kinds = ["weapon"]
at = [5.0, 0.0, -0.5]
half = [0.8, 0.2, 0.2]
[records.fields.loadout]
gun = "kjk.vehicles:part/light_laser_cannon"

[[records]]
record = "probe.fights:handling/fighter"
[records.fields]
model = "space"
top_speed_m_s = 160.0
boost_speed_m_s = 240.0
reverse_speed_m_s = 20.0
strafe_speed_m_s = 40.0
accel_m_s2 = 50.0
brake_m_s2 = 50.0
strafe_accel_m_s2 = 30.0
pitch_deg_s = 70.0
yaw_deg_s = 50.0
roll_deg_s = 120.0
turn_response_hz = 3.0
assist = "velocity"

[[records]]
record = "probe.fights:pilot/poor"
[records.fields]
model = "fighter"
sight_m = 8000.0
reaction_ms = 700
aim_error_deg = 1.6
turn_share = 0.6
fire_angle_deg = 3.0
fire_range_share = 0.9
break_m = 150.0
break_ms = 4000
chase_m = 450.0
"#;

/// How well the ships above and those of kjk hit each other.
const DUELS: &str = include_str!("duels.rec.toml");

/// The ships of one side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Band {
    /// A vehicle or a loadout.
    pub ship: &'static str,
    pub pilot: &'static str,
    pub count: u8,
    pub cargo: Cargo,
}

/// Two groups that meet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Matchup {
    pub name: &'static str,
    pub sides: [Band; 2],
}

const FIGHTER: &str = "probe.fights:vehicle/fighter";
const COURIER: &str = crate::COURIER;
const REGULAR: &str = "kjk.vehicles:pilot/regular";
const POOR: &str = "probe.fights:pilot/poor";
const RAIDER: &str = "kjk.vehicles:pilot/raider";
const PATROL: &str = "kjk.vehicles:pilot/patrol";

const fn band(count: u8, ship: &'static str, pilot: &'static str) -> Band {
    Band {
        ship,
        pilot,
        count,
        cargo: Cargo::None,
    }
}

/// The fights that are compared.
pub const MATCHUPS: [Matchup; 8] = [
    Matchup {
        name: "3 fighters against 2",
        sides: [band(3, FIGHTER, REGULAR), band(2, FIGHTER, REGULAR)],
    },
    Matchup {
        name: "2 fighters against 2 with poor pilots",
        sides: [band(2, FIGHTER, REGULAR), band(2, FIGHTER, POOR)],
    },
    Matchup {
        name: "a courier against 4 fighters",
        sides: [band(1, COURIER, REGULAR), band(4, FIGHTER, REGULAR)],
    },
    Matchup {
        name: "a courier against 6 fighters with poor pilots",
        sides: [band(1, COURIER, REGULAR), band(6, FIGHTER, POOR)],
    },
    Matchup {
        name: "2 couriers against 2 with poor pilots",
        sides: [band(2, COURIER, REGULAR), band(2, COURIER, POOR)],
    },
    Matchup {
        name: "a freighter against 5 fighters",
        sides: [
            band(1, "kjk.vehicles:vehicle/freighter", REGULAR),
            band(5, FIGHTER, REGULAR),
        ],
    },
    Matchup {
        name: "a freighter with cargo against 2 raiders",
        sides: [
            Band {
                cargo: Cargo::Own,
                ..band(
                    1,
                    "kjk.vehicles:vehicle/freighter",
                    "kjk.vehicles:pilot/trader",
                )
            },
            band(2, COURIER, RAIDER),
        ],
    },
    Matchup {
        name: "2 patrols against 3 raiders",
        sides: [band(2, COURIER, PATROL), band(3, COURIER, RAIDER)],
    },
];

/// The fights in which the records `duel` of kjk's own ships are measured. Each ship meets
/// each other one with each pilot, once against pilots that stay and once against traders
/// that flee. It also fights with one ship more than the others have, and with one ship less,
/// because a ship that nobody attacks aims better.
pub fn measured() -> Vec<Matchup> {
    let ships = [COURIER, "kjk.vehicles:vehicle/freighter"];
    let pilots = [REGULAR, PATROL, RAIDER, "kjk.vehicles:pilot/trader"];
    let mut all = Vec::new();
    for ship in ships {
        for pilot in pilots {
            for target in ships {
                let trader = Band {
                    cargo: Cargo::Own,
                    ..band(2, target, "kjk.vehicles:pilot/trader")
                };
                let fights = [
                    (2, band(2, target, REGULAR)),
                    (2, trader),
                    (3, band(2, target, PATROL)),
                    (2, band(3, target, RAIDER)),
                ];
                all.extend(fights.map(|(count, other)| Matchup {
                    name: "a measurement",
                    sides: [band(count, ship, pilot), other],
                }));
            }
        }
    }
    all
}

/// The records `duel` that follow from many fights, as the text of a record file. `prefix` is
/// the id of the mod that they belong to.
pub fn duels(fought: &[(Matchup, Vec<Course>)], prefix: &str) -> String {
    let mut pairs: BTreeMap<[&str; 3], Vec<(&[Course], usize)>> = BTreeMap::new();
    for (matchup, courses) in fought {
        for side in [0, 1] {
            let (own, other) = (matchup.sides[side], matchup.sides[1 - side]);
            let key = [own.ship, own.pilot, other.ship];
            pairs.entry(key).or_default().push((courses, side));
        }
    }
    let mut text = String::from("schema = 1\n");
    for ([ship, pilot, target], fights) in pairs {
        let aim = measure(&fights);
        let short = |name: &str| name.rsplit('/').next().unwrap_or(name).to_string();
        let name = [ship, pilot, target].map(short).join("_");
        text += &format!(
            "\n[[records]]\nrecord = \"{prefix}:duel/{name}\"\n[records.fields]\n\
             ship = \"{ship}\"\npilot = \"{pilot}\"\ntarget = \"{target}\"\n\
             turn_s = {:.1}\nmeet_s = {:.1}\nkeeps_s = {:.0}\n",
            aim.turn_s, aim.meet_s, aim.keeps_s
        );
        for (word, hits) in aim.named().iter().filter(|(_, hits)| hits.points > 0.0) {
            text += &format!("{word} = {}\n", shown(hits));
        }
    }
    text
}

/// The numbers of one kind of attack as the text of a record.
pub fn shown(hits: &Hits) -> String {
    let sizes = hits
        .runs
        .map(|size| format!("{:.0}", size.ceil()))
        .join(", ");
    let lasts = hits.lasts.map(|seconds| format!("{seconds:.1}")).join(", ");
    let Hits { points, hit, .. } = hits;
    format!("{{ points = {points:.2}, hit = {hit:.1}, runs = [{sizes}], lasts = [{lasts}] }}")
}

/// A fight that is not over after so many seconds has no winner.
pub const LONGEST_S: u32 = 900;

/// The vehicles of kjk and those of the fights.
pub fn catalog() -> Result<Arc<VehicleCatalog>, String> {
    catalog_with(None)
}

/// The same with more records, which are the text of a record file.
pub fn catalog_with(more: Option<&str>) -> Result<Arc<VehicleCatalog>, String> {
    let read = |name: &str, text: &str, file: &str| {
        let own = record::parse_record_toml(text, file).map_err(|error| error.to_string())?;
        Ok::<_, String>((name.to_string(), own))
    };
    let mut mods = vec![
        read("probe.fights", SHIPS, "fights.rec.toml")?,
        read("probe.duels", DUELS, "duels.rec.toml")?,
    ];
    if let Some(text) = more {
        mods.push(read("probe.more", text, "more.rec.toml")?);
    }
    Ok(Arc::new(checked(
        &vehicle_builtin::records()?.with(&mods)?,
    )?))
}

/// The groups of `matchup`.
pub(crate) fn groups(matchup: &Matchup) -> [Group; 2] {
    matchup.sides.map(|band| Group {
        ship: InternId::of(band.ship),
        pilot: InternId::of(band.pilot),
        count: band.count,
        cargo: band.cargo,
    })
}

/// Lets the groups of `matchup` fight `count` times in the quick calculation
/// ([`vehicle_api::skirmish`]).
pub fn quick(catalog: &VehicleCatalog, matchup: &Matchup, count: u64) -> Result<Summary, String> {
    let rules = PartRules::default();
    let group = |band: &Band| -> Result<Vec<Entrant>, String> {
        let fitted = catalog
            .named(InternId::of(band.ship))
            .ok_or("no such ship")?;
        let new = PartInstanceId::default;
        let craft = catalog.craft_with(fitted, RigidState::default(), Medium::Vacuum, new);
        let profile = catalog.profile(&craft, InternId::of(band.pilot), &rules);
        let entrant = Entrant {
            profile: Arc::new(profile.ok_or("the ship cannot fight")?),
            hull: 1.0,
            cargo: band.cargo,
        };
        Ok(vec![entrant; usize::from(band.count)])
    };
    let [left, right] = [group(&matchup.sides[0])?, group(&matchup.sides[1])?];
    let rules = SkirmishRules::of(&rules::RuleBook::defaults());
    let courses: Vec<Course> = (1..=count)
        .map(|seed| {
            let mut fight = Skirmish::new(catalog, rules, [&left, &right], seed);
            fight.run(catalog, LONGEST_S);
            Course {
                won: fight.winner(),
                seconds: fight.seconds() as f32,
                ships: [0, 1].map(|side| fight.ships(side).copied().collect()),
                ..Course::default()
            }
        })
        .collect();
    Ok(Summary::of(&courses))
}

/// What many fights had in common.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Summary {
    pub fights: usize,
    /// The share that each side won.
    pub won: [f64; 2],
    pub seconds: f64,
    /// The share of the hull that the ships of the winner have left on average, with those
    /// that are out of action.
    pub hull: [f64; 2],
    /// The share of the ships of each side that fled, and of those that surrendered.
    pub fled: [f64; 2],
    pub yielded: [f64; 2],
    /// The share of the ships of each side that threw their cargo away.
    pub dropped: [f64; 2],
    /// How well the ships of each side hit those of the other one.
    pub aim: [Aim; 2],
}

impl Summary {
    pub fn of(courses: &[Course]) -> Self {
        let mut sum = Self {
            fights: courses.len(),
            ..Self::default()
        };
        for course in courses {
            sum.seconds += f64::from(course.seconds);
            for side in [0, 1] {
                let ships = &course.ships[side];
                let share = |fate: Fate| {
                    let count = ships.iter().filter(|ship| ship.fate == fate).count();
                    count as f64 / ships.len() as f64
                };
                sum.fled[side] += share(Fate::Fled);
                sum.yielded[side] += share(Fate::Surrendered);
                let dropped = ships.iter().filter(|ship| ship.has_dropped).count();
                sum.dropped[side] += dropped as f64 / ships.len() as f64;
                if course.won == Some(side) {
                    let hull: f32 = ships.iter().map(|ship| ship.hull).sum();
                    sum.won[side] += 1.0;
                    sum.hull[side] += f64::from(hull) / ships.len() as f64;
                }
            }
        }
        let count = courses.len().max(1) as f64;
        for side in [0, 1] {
            sum.hull[side] /= sum.won[side].max(1.0);
            sum.won[side] /= count;
            sum.fled[side] /= count;
            sum.yielded[side] /= count;
            sum.dropped[side] /= count;
        }
        sum.seconds /= count;
        sum.aim = [0, 1].map(|side| measure(&[(courses, side)]));
        sum
    }
}

/// Something that lasted for a while, or that was cut off.
type Span = (f64, bool);

/// Which share of `spans` ends at each length, with the shortest length first. A span that was
/// cut off would have been longer. Therefore the answer comes from the share of the spans that
/// end at each length, among those that got that far. The rest gets the greatest length.
fn ends(spans: &[Span]) -> Vec<(f64, f64)> {
    let mut spans = spans.to_vec();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut left, mut there) = (1.0, spans.len());
    let mut shares = Vec::new();
    for same in spans.chunk_by(|a, b| a.0 == b.0) {
        let ended = same.iter().filter(|(_, is_cut)| !is_cut).count();
        let share = left * ended as f64 / there as f64;
        shares.push((same[0].0, share));
        left -= share;
        there -= same.len();
    }
    shares.extend(spans.last().map(|(longest, _)| (*longest, left)));
    shares
}

/// How far apart the results of the full fights and of the quick calculation may be.
const MOST_APART: f64 = 0.05;

/// The choices of the pilots may be this far apart.
const CHOICES_APART: f64 = 0.1;

/// Compares the quick calculation of many fights with full ones. The answer says how far apart
/// they are, and it is an error when that is too much.
pub fn compare(full: &Summary, quick: &Summary) -> Result<String, String> {
    let apart = |of: fn(&Summary) -> [f64; 2]| {
        let (full, quick) = (of(full), of(quick));
        [0, 1].map(|side: usize| quick[side] - full[side])
    };
    let most = |pair: [f64; 2]| pair[0].abs().max(pair[1].abs());
    let won = apart(|sum| sum.won);
    let choices = [
        ("fled", apart(|sum| sum.fled)),
        ("surrendered", apart(|sum| sum.yielded)),
        ("dropped", apart(|sum| sum.dropped)),
    ];
    let points = |[a, b]: [f64; 2]| format!("{:+.1} and {:+.1}", a * 100.0, b * 100.0);
    let mut says = format!("percentage points apart: won {}", points(won));
    for (word, pair) in choices {
        says += &format!(", {word} {}", points(pair));
    }
    let is_far = choices.iter().any(|(_, pair)| most(*pair) > CHOICES_APART);
    match most(won) > MOST_APART || is_far {
        true => Err(says),
        false => Ok(says),
    }
}

/// The attack runs of one kind that were counted.
#[derive(Debug, Clone, Default)]
struct Count {
    points: f64,
    hits: usize,
    /// How many points each run took away, and how long it lasted, in seconds.
    runs: Vec<[f64; 2]>,
    /// How many of the runs had no pause before them.
    first: usize,
    /// How long all of the runs lasted, in seconds.
    seconds: f64,
}

/// Runs whose sizes differ by less than this factor are of the same size.
const ALIKE: f64 = 1.25;

/// The length of a run of some size comes from at least so many runs.
const LEAST_RUNS: usize = 5;

impl Count {
    /// How many points the runs take away: the average of the smallest fifth of them, of the
    /// next one and so on.
    fn sizes(&self) -> [f64; SIZES] {
        let mut sizes: Vec<f64> = self.runs.iter().map(|[points, _]| *points).collect();
        sizes.sort_by(f64::total_cmp);
        let part = sizes.len() as f64 / SIZES as f64;
        std::array::from_fn(|nth| {
            // A run at the border of two fifths belongs to both in part.
            let (from, to) = (nth as f64 * part, (nth + 1) as f64 * part);
            let all = sizes.iter().enumerate().map(|(at, points)| {
                let at = at as f64;
                ((at + 1.0).min(to) - at.max(from)).max(0.0) * points
            });
            all.sum::<f64>() / part.max(f64::MIN_POSITIVE)
        })
    }

    /// How long the runs of about the size `points` last on average, in seconds.
    fn lasts(&self, points: f64) -> f64 {
        let apart = |own: f64| (own.max(1.0) / points.max(1.0)).ln().abs();
        let mut near: Vec<[f64; 2]> = (self.runs.iter())
            .map(|[own, seconds]| [apart(*own), *seconds])
            .collect();
        near.sort_by(|a, b| a[0].total_cmp(&b[0]));
        let alike = near.iter().filter(|[far, _]| *far < ALIKE.ln()).count();
        near.truncate(alike.max(LEAST_RUNS));
        near.iter().map(|[_, seconds]| seconds).sum::<f64>() / near.len().max(1) as f64
    }

    fn hits(&self, points: f64) -> Hits {
        let hit = self.points / self.hits.max(1) as f64;
        let sizes = self.sizes();
        Hits {
            points: points as f32,
            hit: hit as f32,
            // No run is smaller than a single hit.
            runs: sizes.map(|size| size.max((hit * 10.0).ceil() / 10.0 + 0.5) as f32),
            lasts: sizes.map(|size| self.lasts(size) as f32),
        }
    }

    /// How many points a run takes away on average.
    fn run(&self) -> f64 {
        self.points / self.runs.len().max(1) as f64
    }

    /// The numbers of the record for attacks that lasted `seconds` all together.
    fn attack(&self, seconds: f64) -> Hits {
        let pauses = seconds - self.seconds;
        if self.runs.is_empty() || pauses <= 0.0 {
            return Hits::default();
        }
        let lasts = self.seconds / self.runs.len() as f64;
        let count = (self.runs.len() - self.first).max(1);
        self.hits(self.run() / (pauses / count as f64 + lasts))
    }

    /// The numbers of the record for meetings, of which there were `meetings`.
    fn meeting(&self, meetings: f64) -> Hits {
        if self.runs.is_empty() || meetings <= 0.0 {
            return Hits::default();
        }
        self.hits((self.runs.len() - self.first) as f64 * self.run() / meetings)
    }

    /// The numbers of the record for the pass at the start, with `ships` ships.
    fn pass(&self, ships: usize) -> Hits {
        if self.runs.is_empty() {
            return Hits::default();
        }
        self.hits(self.points / ships.max(1) as f64)
    }
}

/// The time after which half of the ships have come back from the pass, in seconds.
fn turn_s(first: &[Span]) -> f32 {
    let mut sum = 0.0;
    let half = ends(first).into_iter().find(|(_, share)| {
        sum += share;
        sum >= 0.5
    });
    half.map_or(30.0, |(seconds, _)| seconds as f32)
}

/// A ship of a fight: its side, and its place there.
type Who = (usize, usize);

/// Whom a ship attacks, and since when, in seconds.
type Aims = BTreeMap<Who, (Who, f64)>;

/// Two ships have begun to attack each other.
struct Turn {
    side: usize,
    attack: Attack,
    /// How long it went on, in seconds.
    lasts: f64,
}

/// What follows from the targets of the ships of a fight.
#[derive(Default)]
struct Looks {
    turns: Vec<Turn>,
    /// For how many seconds the ships of each side had a target while both fought.
    kept_s: [f64; 2],
    /// How often they lost a target that still fought.
    lost: [usize; 2],
}

/// A target that goes out of action within so many seconds was not lost before.
const DOWN_S: f64 = 0.3;

/// The first hit of each ship after the pass, in seconds.
fn firsts(course: &Course) -> BTreeMap<Who, f64> {
    let mut firsts = BTreeMap::new();
    for hit in (course.strikes.iter()).filter(|hit| hit.at_ms > u64::from(BACK_S) * 1_000) {
        (firsts.entry(hit.from)).or_insert(hit.at_ms as f64 / 1_000.0);
    }
    firsts
}

/// Until when the ship `who` took part in the fight, in seconds.
fn until(course: &Course, who: Who) -> f64 {
    let ship = &course.ships[who.0][who.1];
    f64::from(match ship.fate {
        Fate::Fights => course.seconds,
        _ => ship.until_s,
    })
}

fn looks(course: &Course) -> Looks {
    let firsts = firsts(course);
    let is_back = |who: &Who, at: f64| firsts.get(who).is_some_and(|first| *first <= at);
    // The ships that flee and those that surrender lose their targets for another reason.
    let stays = |who: Who| {
        let fate = course.ships[who.0][who.1].fate;
        matches!(fate, Fate::Fights | Fate::Down)
    };
    let mut found = Looks::default();
    let mut aims = Aims::new();
    let last = (course.ships.iter().enumerate())
        .flat_map(|(side, ships)| (0..ships.len()).map(move |nth| (side, nth)))
        .map(|who| (f64::from(course.seconds), who, None));
    let changes = (course.aims.iter()).map(|aim| (aim.at_ms as f64 / 1_000.0, aim.from, aim.to));
    for (at, who, to) in changes.chain(last) {
        // Both are over when one of the two looks elsewhere or is gone.
        if let Some((old, began)) = aims.remove(&who) {
            let end = at.min(until(course, who)).min(until(course, old));
            if stays(who) && stays(old) {
                let from = began.max(f64::from(BACK_S));
                found.kept_s[who.0] += (end - from).max(0.0);
                let is_lost = at < until(course, who) && until(course, old) > at + DOWN_S;
                found.lost[who.0] += usize::from(is_lost && at > f64::from(BACK_S));
            }
            let back = aims.get(&old).filter(|(back, _)| *back == who);
            if let Some((_, theirs)) = back {
                let since = began.max(*theirs);
                if end > since && is_back(&who, since) && is_back(&old, since) {
                    for (own, own_began, other_began) in
                        [(who, began, *theirs), (old, *theirs, began)]
                    {
                        found.turns.push(Turn {
                            side: own.0,
                            attack: match own_began > other_began {
                                true => Attack::Late,
                                false => Attack::Held,
                            },
                            lasts: end - since,
                        });
                    }
                }
            }
        }
        if let Some(to) = to {
            aims.insert(who, (to, at));
        }
    }
    found
}

/// How long the two ships of the hit `hit` have attacked each other, in seconds.
fn met_after(course: &Course, hit: &Strike) -> f64 {
    let since = |who: Who| {
        let own = course.aims.iter().rev();
        let mut own = own.filter(|aim| aim.from == who && aim.at_ms <= hit.at_ms);
        own.next().map_or(0, |aim| aim.at_ms)
    };
    (hit.at_ms - since(hit.from).max(since(hit.to))) as f64 / 1_000.0
}

/// Without at least so many seconds nobody knows how long a ship keeps its target.
const LEAST_KEPT_S: f64 = 60.0;

/// How well the ships of one side hit the others in all these fights. Each list of fights
/// comes with the side that counts.
pub fn measure(fights: &[(&[Course], usize)]) -> Aim {
    let (mut pass, mut back) = (Count::default(), Vec::new());
    let mut attack: [Count; ATTACKS] = Default::default();
    let mut seconds = [0.0; ATTACKS];
    let (mut turns, mut delays) = (Vec::new(), Vec::new());
    let (mut kept_s, mut lost) = (0.0, 0);
    let courses = (fights.iter()).flat_map(|(list, side)| list.iter().map(|one| (one, *side)));
    for (course, side) in courses {
        for (all, one) in seconds.iter_mut().zip(course.attacks_s[side]) {
            *all += f64::from(one);
        }
        let looks = looks(course);
        turns.extend(looks.turns.into_iter().filter(|turn| turn.side == side));
        kept_s += looks.kept_s[side];
        lost += looks.lost[side];
        let firsts = firsts(course);
        for nth in 0..course.ships[side].len() {
            let left = (until(course, (side, nth)), true);
            back.push((firsts.get(&(side, nth))).map_or(left, |first| (*first, false)));
        }
        let mut pairs: BTreeMap<_, Vec<&Strike>> = BTreeMap::new();
        for strike in course.strikes.iter().filter(|strike| strike.from.0 == side) {
            pairs
                .entry((strike.from, strike.to))
                .or_default()
                .push(strike);
        }
        for ((from, _), strikes) in pairs {
            for run in strikes.chunk_by(|a, b| b.at_ms <= a.at_ms + RUN_MS) {
                let (first, last) = (run[0], run[run.len() - 1]);
                let is_pass = first.at_ms <= u64::from(BACK_S) * 1_000;
                let count = match is_pass {
                    true => &mut pass,
                    false => &mut attack[first.attack as usize],
                };
                let points = run.iter().map(|hit| f64::from(hit.damage)).sum::<f64>();
                let lasts = (last.at_ms - first.at_ms) as f64 / 1_000.0;
                count.runs.push([points, lasts]);
                count.points += points;
                count.hits += run.len();
                let began = first.at_ms as f64 / 1_000.0;
                count.first += usize::from(!is_pass && firsts.get(&from) == Some(&began));
                count.seconds += lasts;
                if !is_pass && matches!(first.attack, Attack::Held | Attack::Late) {
                    delays.push(met_after(course, first));
                }
            }
        }
    }
    // Two ships that turned away from each other too early did not meet.
    let meets = |lasts: f64| {
        let early = delays.iter().filter(|delay| **delay <= lasts + 0.5).count();
        early as f64 / delays.len().max(1) as f64
    };
    let meetings = |kind: Attack| {
        let own = turns.iter().filter(|turn| turn.attack == kind);
        own.map(|turn| meets(turn.lasts)).sum::<f64>()
    };
    let mut hits: [Hits; ATTACKS] = std::array::from_fn(|kind| attack[kind].attack(seconds[kind]));
    for kind in [Attack::Held, Attack::Late] {
        hits[kind as usize] = attack[kind as usize].meeting(meetings(kind));
    }
    Aim {
        pass: pass.pass(back.len()),
        turn_s: turn_s(&back),
        meet_s: match delays.len() {
            0 => 6.0,
            count => (delays.iter().sum::<f64>() / count as f64) as f32,
        },
        keeps_s: match kept_s > LEAST_KEPT_S {
            true => (kept_s / lost.max(1) as f64).min(10_000.0) as f32,
            false => 100.0,
        },
        attack: hits,
    }
}

/// Runs `count` fights on `threads` threads, the first one with the seed `from`. All ships
/// have the detail `detail`.
pub fn many(
    catalog: &Arc<VehicleCatalog>,
    matchup: &Matchup,
    (from, count): (u64, u64),
    threads: u64,
    detail: Detail,
) -> Result<Vec<Course>, String> {
    let next = AtomicU64::new(0);
    let groups = groups(matchup);
    let run_some = || {
        let mut found = Vec::new();
        loop {
            let nth = next.fetch_add(1, Ordering::Relaxed);
            if nth >= count {
                return Ok::<_, String>(found);
            }
            let terms = Terms {
                seed: from + nth,
                most_s: LONGEST_S,
                detail,
            };
            let course = fight_groups::run(catalog, &groups, terms)?;
            found.push((nth, course));
        }
    };
    let mut all = Vec::new();
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads).map(|_| scope.spawn(run_some)).collect();
        for worker in workers {
            all.extend(worker.join().map_err(|_| "a thread has ended early")??);
        }
        Ok::<(), String>(())
    })?;
    all.sort_by_key(|(nth, _)| *nth);
    Ok(all.into_iter().map(|(_, course)| course).collect())
}

/// What 2,000 full fights of each matchup gave, with the seeds 1 to 2,000. They need hours of
/// computing. After a change of the ships, of their guns or of the AI pilots they have to be
/// repeated with the program `matchups`: `matchups 2000 9 all`.
///
/// A row has the shares of the fights that each side won, those of the ships of each side that
/// fled, surrendered and threw their cargo away, and how many seconds a fight took.
#[allow(clippy::type_complexity)]
const FULL: [([f64; 2], [f64; 2], [f64; 2], [f64; 2], f64); 8] = [
    ([0.980, 0.018], [0.0, 0.0], [0.0, 0.0], [0.0, 0.0], 63.0),
    ([0.739, 0.167], [0.0, 0.0], [0.0, 0.0], [0.0, 0.0], 206.0),
    ([1.0, 0.0], [0.0, 0.0], [0.0, 0.0], [0.0, 0.0], 112.0),
    ([1.0, 0.0], [0.0, 0.0], [0.0, 0.0], [0.0, 0.0], 178.0),
    ([0.545, 0.219], [0.0, 0.0], [0.0, 0.0], [0.0, 0.0], 644.0),
    ([0.986, 0.014], [0.0, 0.0], [0.0, 0.0], [0.0, 0.0], 50.0),
    ([1.0, 0.0], [0.0, 1.0], [0.0, 0.0], [1.0, 0.0], 49.0),
    (
        [0.008, 0.912],
        [0.57, 0.06],
        [0.14, 0.01],
        [0.0, 0.0],
        322.0,
    ),
];

/// So many quick fights are compared with them.
const QUICK_FIGHTS: u64 = 2_000;

/// The quick calculation gives about the same results as the full fights.
fn is_close() -> Result<String, String> {
    let catalog = catalog()?;
    let (mut texts, mut is_far) = (Vec::new(), false);
    for (matchup, row) in MATCHUPS.iter().zip(FULL) {
        let (won, fled, yielded, dropped, seconds) = row;
        let full = Summary {
            won,
            fled,
            yielded,
            dropped,
            seconds,
            ..Summary::default()
        };
        let own = quick(&catalog, matchup, QUICK_FIGHTS)?;
        let apart = compare(&full, &own);
        is_far |= apart.is_err();
        let (Ok(says) | Err(says)) = apart;
        texts.push(format!("{} ({says})", matchup.name));
    }
    check(!is_far, texts.join(". "))
}

/// A few full fights still go like those that [`FULL`] comes from.
fn is_up_to_date() -> Result<String, String> {
    let catalog = catalog()?;
    let courses = many(&catalog, &MATCHUPS[0], (1, 40), 8, Detail::Full)?;
    let sum = Summary::of(&courses);
    let (won, .., seconds) = FULL[0];
    check(
        (sum.won[0] - won[0]).abs() <= 0.1 && (sum.seconds / seconds - 1.0).abs() <= 0.25,
        format!(
            "In {} full fights the {} won {:.0}% and {:.0}%, and a fight took {:.0} s. In the 2,000 fights before it was {:.0}% and {:.0}%, and {seconds:.0} s.",
            sum.fights,
            MATCHUPS[0].name,
            sum.won[0] * 100.0,
            sum.won[1] * 100.0,
            sum.seconds,
            won[0] * 100.0,
            won[1] * 100.0
        ),
    )
}

/// The fighters of the checks without their records. The numbers of such ships are only estimated,
/// but the fights still have an end, and the stronger side mostly wins.
fn is_estimated() -> Result<String, String> {
    let ships =
        record::parse_record_toml(SHIPS, "fights.rec.toml").map_err(|why| why.to_string())?;
    let own = [("probe.fights".to_string(), ships)];
    let catalog = checked(&vehicle_builtin::records()?.with(&own)?)?;
    let (mut texts, mut is_wrong) = (Vec::new(), false);
    for (matchup, (full, ..)) in MATCHUPS.iter().zip(FULL) {
        let sum = quick(&catalog, matchup, QUICK_FIGHTS)?;
        let won = sum.won[0] + sum.won[1];
        let is_same = (sum.won[0] > sum.won[1]) == (full[0] > full[1]);
        // Every fourth of the full fights between two couriers on each side has no winner either.
        is_wrong |= !is_same || won < 0.6;
        texts.push(format!(
            "{} won {:.0}% and {:.0}% of the fights and full ones {:.0}% and {:.0}%",
            matchup.name,
            sum.won[0] * 100.0,
            sum.won[1] * 100.0,
            full[0] * 100.0,
            full[1] * 100.0
        ));
    }
    check(!is_wrong, texts.join(". "))
}

/// The same seed gives the same quick fight, on every computer.
fn is_repeatable() -> Result<String, String> {
    let catalog = catalog()?;
    let run = || -> Result<Vec<Summary>, String> {
        let all = MATCHUPS.iter();
        all.map(|matchup| quick(&catalog, matchup, 100)).collect()
    };
    let (first, second) = (run()?, run()?);
    let seconds: Vec<String> = (first.iter())
        .map(|sum| format!("{:.2}", sum.seconds))
        .collect();
    check(
        first == second,
        format!(
            "100 fights of each matchup took {} s on average, and the same when they were repeated",
            seconds.join(", ")
        ),
    )
}

/// The probe group `quick fights`.
pub fn probes() -> Checks {
    vec![
        ("quick fights end like full ones", is_close()),
        ("quick fights of ships that nobody measured", is_estimated()),
        ("full fights go as before", is_up_to_date()),
        ("a quick fight can be repeated", is_repeatable()),
    ]
}
