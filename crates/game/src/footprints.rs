//! Each machine follows the feet of the cast it draws.
use crate::area_wind::AreaWind;
use crate::ground::{AreaGround, GroundCanvasFrame, Uploaded};
use crate::ground_stamps::half_pair;
use bevy::prelude::*;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

// A row holds sixteen one-based numbers, two per word. Zero ends the row.
// `ground_stamps.wesl` reads them (`BOOT_LIMIT`, `boot_row`).
pub(crate) const LIMIT: usize = 16384;
pub(crate) const PER_CELL: usize = 16;
/// The metres a print's picture reaches either side of its sole's centre,
/// along the sole, at the walker's scale 1 (`BOOT_PRINT_HALF_M` in
/// `ground_stamps.wesl`).
pub(crate) const PRINT_HALF_M: f32 = 0.20;
pub const WORDS: usize = LIMIT * (8 + PER_CELL / 2);

pub(crate) struct Walker {
    pub at: Vec2,
    pub sole_z: f32,
    pub grounded: bool,
    pub run: bool,
    pub scale: f32,
    pub feet: Option<[(Vec2, Vec2, f32); 2]>,
}

#[derive(Default)]
struct Track {
    previous: Option<Vec2>,
    stood: bool,
    airborne: bool,
    lifted: [bool; 2],
    distance: f32,
    count: u32,
    next_side: usize,
    direction: Vec2,
}

#[derive(Clone, Copy, Debug)]
pub struct Sole {
    pub at: Vec2,
    pub forward: Vec2,
    pub scale: f32,
}

impl Sole {
    pub fn extent(self) -> Vec2 {
        let f = self.forward.abs();
        (f * 0.167 + Vec2::new(f.y, f.x) * 0.075) * self.scale
    }

    pub(crate) fn rows(self) -> impl Iterator<Item = usize> {
        let lo = ((self.at - self.extent()) * 2.).floor().as_ivec2();
        let hi = ((self.at + self.extent()) * 2.).floor().as_ivec2();
        (lo.y..=hi.y).flat_map(move |y| (lo.x..=hi.x).map(move |x| row_of(IVec2::new(x, y))))
    }
}

/// The index's row of the half-metre cell `cell` (`boot_row` in
/// `ground_stamps.wesl`).
pub(crate) fn row_of(cell: IVec2) -> usize {
    (cell.x.wrapping_mul(73856093) ^ cell.y.wrapping_mul(19349663)) as usize % LIMIT
}

#[derive(Default, Debug, Clone)]
pub struct Changes {
    pub clear: bool,
    pub writes: Vec<(usize, [u32; 8])>,
    pub settled: Vec<(usize, u32)>,
    pub dirty: Vec<Sole>,
    /// Newly pressed dry sand, game-space contact and wind velocity.
    pub dust: Vec<(Vec3, Vec2)>,
}

struct Print {
    sole: Sole,
    boot: u32,
    depth: f32,
    words: [u32; 8],
    order: u64,
    /// The seconds its water takes to rise (`PrintLook::rise_s`).
    rise_s: f32,
    /// How far the wind has filled it on dry sand, from 0 to 1, as the game
    /// counts it and as the graphics card last heard, and the seconds it
    /// lasts there.
    filled: f32,
    told: f32,
    lasts_s: f32,
}

#[derive(Default)]
pub(crate) struct List {
    area: Uploaded<AreaGround>,
    tracks: BTreeMap<sim::SimId, Track>,
    prints: Vec<Option<Print>>,
    rows: Vec<[u16; PER_CELL]>,
    free: Vec<usize>,
    rising: VecDeque<(f64, usize, u64)>,
    serial: u64,
    wind: AreaWind,
}

struct Step {
    sole_z: f32,
    sole: Sole,
    boot: u32,
    variant: u32,
    run: bool,
    landing: bool,
}

impl Track {
    fn walk(&mut self, id: u32, w: &Walker, steps: &mut Vec<Step>) {
        let delta = w.at - self.previous.replace(w.at).unwrap_or(w.at);
        let len = delta.length();
        if len > 0.001 {
            self.direction = delta / len;
        }
        // A newly loaded body can spend a frame above its starting floor.
        // Wait for it to stand before counting a jump.
        let landing = self.stood && self.airborne && w.grounded;
        self.stood |= w.grounded;
        self.airborne = !w.grounded;
        if !w.grounded || len > 3.0 {
            self.distance = 0.;
            self.lifted = [false; 2];
            return;
        }
        let mut emit = |side: usize, at, forward| {
            self.count = self.count.wrapping_add(1);
            let variant = self
                .count
                .wrapping_mul(2654435761)
                .wrapping_add(id.rotate_left(17))
                >> 28;
            steps.push(Step {
                sole_z: w.sole_z,
                sole: Sole {
                    at,
                    forward,
                    scale: w.scale,
                },
                boot: (id % 3) * 2 + side as u32,
                variant,
                run: w.run,
                landing,
            });
        };
        if let Some(feet) = w.feet {
            self.distance = 0.;
            for (i, (at, f, h)) in feet.into_iter().enumerate() {
                if h > 0.055 {
                    self.lifted[i] = true;
                }
                if landing || (h <= 0.012 && self.lifted[i]) {
                    self.lifted[i] = false;
                    emit(i, at, f);
                }
            }
        } else {
            self.lifted = [false; 2];
            let f = self.direction.normalize_or(Vec2::Y);
            let stride = if w.run { 0.75 } else { 0.38 } * w.scale;
            let offset = f.perp() * 0.09;
            if landing {
                emit(0, w.at + offset, f);
                emit(1, w.at - offset, f);
                self.distance = 0.;
            } else {
                self.distance += len;
                while self.distance >= stride {
                    self.distance -= stride;
                    let side = self.next_side;
                    emit(
                        side,
                        w.at - f * self.distance + if side == 0 { offset } else { -offset },
                        f,
                    );
                    self.next_side = 1 - side;
                }
            }
        }
    }
}

impl List {
    fn remove(&mut self, i: usize, changes: &mut Changes, rows: &mut BTreeSet<usize>) {
        let Some(old) = self.prints[i].take() else {
            return;
        };
        for r in old.sole.rows() {
            let row = &mut self.rows[r];
            if let Some(j) = row.iter().position(|&id| id as usize == i + 1) {
                row[j..].rotate_left(1);
                row[PER_CELL - 1] = 0;
                rows.insert(r);
            }
        }
        changes.dirty.push(old.sole);
        self.free.push(i);
    }

    fn add(
        &mut self,
        mut p: Print,
        now: f64,
        canvas: Option<(Vec2, Vec2)>,
        changes: &mut Changes,
        rows: &mut BTreeSet<usize>,
    ) {
        if self.rows.is_empty() {
            self.rows.resize(LIMIT, [0; PER_CELL]);
        }
        let touched = p.sole.rows().collect::<BTreeSet<_>>();
        for &r in &touched {
            for id in self.rows[r] {
                if id == 0 {
                    break;
                }
                let i = id as usize - 1;
                let Some(old) = &mut self.prints[i] else {
                    continue;
                };
                if old.boot == p.boot
                    && old.sole.at.distance(p.sole.at) < 0.04
                    && old.sole.forward.dot(p.sole.forward) > 0.9659258
                {
                    if p.depth > old.depth {
                        old.depth = p.depth;
                        old.words[6] = (old.words[6] & 0xffff0000) | (p.words[6] & 65535);
                        changes.writes.push((i * 8, old.words));
                        changes.dirty.push(old.sole);
                    }
                    return;
                }
            }
        }
        for &r in &touched {
            if self.rows[r][PER_CELL - 1] != 0 {
                self.remove(self.rows[r][0] as usize - 1, changes, rows);
            }
        }
        if self.free.is_empty()
            && self.prints.len() == LIMIT
            && let Some((i, _)) = self
                .prints
                .iter()
                .enumerate()
                .filter_map(|(i, p)| p.as_ref().map(|p| (i, p)))
                .min_by_key(|(_, p)| {
                    (
                        canvas.is_some_and(|(lo, hi)| {
                            let r = p.sole.extent();
                            (p.sole.at + r).cmpge(lo).all() && (p.sole.at - r).cmple(hi).all()
                        }),
                        p.order,
                    )
                })
        {
            self.remove(i, changes, rows);
        }
        let i = self.free.pop().unwrap_or_else(|| {
            self.prints.push(None);
            self.prints.len() - 1
        });
        for r in touched {
            let row = &mut self.rows[r];
            let j = row.partition_point(|&id| id != 0);
            row[j] = (i + 1) as u16;
            rows.insert(r);
        }
        self.serial += 1;
        p.order = self.serial;
        self.rising
            .push_back((now + f64::from(p.rise_s), i, p.order));
        changes.writes.push((i * 8, p.words));
        changes.dirty.push(p.sole);
        self.prints[i] = Some(p);
    }
}

/// How freely the wind blows at `at` on the raised swells, from 0 in the
/// shelter behind a crest to 1 on the crest itself.
fn exposure(g: &AreaGround, at: Vec2) -> f32 {
    let smooth = |a: f32, b: f32, v: f32| {
        let t = ((v - a) / (b - a)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let wind = Vec2::from_array(g.ground.sand_wind).normalize_or_zero();
    let here = g.rise(at);
    // The wind comes back down to the ground some eight heights behind a crest.
    let hidden = (1..=6)
        .map(|i| 0.5 * i as f32)
        .map(|m| g.rise(at - wind * m) - here - 0.12 * m)
        .fold(0.0, f32::max);
    (0.25 + 0.75 * smooth(0.02, 0.18, here)) * (1.0 - smooth(0.0, 0.10, hidden))
}

/// How hard the wind blows now at `at` against its mean: little in calm air
/// and most of it in the long gusts.
fn blows(wind: &AreaWind, at: Vec2, seconds: f32) -> f32 {
    let gust = wind.gust(at, seconds);
    0.12 + 0.88 * gust * gust / 0.345
}

/// The metres from one long gust to the next, in place of the short gusts
/// that move cloth.
const LONG_GUST_M: f32 = 130.0;

/// The wind of `scene` with its long gusts.
pub(crate) fn long_gusts(scene: &crate::viewer::LoadedScene) -> AreaWind {
    AreaWind {
        gust_length_m: LONG_GUST_M,
        ..AreaWind::of(scene)
    }
}

/// How fast the wind fills a print at `at` now, against its mean. The area's
/// strong gust does the most of it, where it has one.
pub(crate) fn fills(
    gust: Option<(crate::sand_gust::SandGust, f32)>,
    wind: &AreaWind,
    at: Vec2,
    seconds: f32,
) -> f32 {
    gust.map_or_else(
        || blows(wind, at, seconds),
        |(gust, now)| 0.12 + 0.88 * gust.strength(at, now) / gust.mean(),
    )
}

/// The seconds in which the wind fills a print at `at`.
pub(crate) fn lasts_s(g: &AreaGround, at: Vec2) -> f32 {
    let [free, sheltered] = g.ground.sand_trail_s;
    // The eye loses a print at four fifths of its record's life.
    1.25 * (sheltered + (free - sheltered) * exposure(g, at))
}

fn press(g: &AreaGround, step: Step, pool: f32, time: f32) -> Option<(Print, bool)> {
    let set = g.stamps.as_ref()?;
    let (rule, _, ids) = set.boots.as_ref()?;
    let sole = step.sole;
    // The ground query (`ground_query`) says what lies under the foot: the
    // softness, the wetness and the print look of the strongest layer.
    let here = crate::ground_query::ground_at(g, sole.at, pool)?;
    let look_at = here.print;
    let look = g.ground.prints[look_at].1;
    if pool > look.pool_m {
        return None;
    }
    let depth = (if step.run || step.landing {
        look.run
    } else {
        look.walk
    })
    .clamp(rule.depth[0], rule.depth[1])
        * here.soft;
    if depth < 0.25 {
        return None;
    }
    let wet = here.wet;
    let name = if step.run && !step.landing && step.variant.is_multiple_of(4) {
        "print_boot_toe_push".to_owned()
    } else {
        format!(
            "print_boot_{}_full_{}",
            ['a', 'b', 'c'][step.boot as usize / 2],
            1 + step.variant % 2
        )
    };
    let pic = ids
        .iter()
        .map(|&id| &set.pictures[id])
        .find(|p| p.name == name)?;
    let f = sole.forward / (PRINT_HALF_M * sole.scale);
    let x = if step.boot.is_multiple_of(2) {
        f.perp()
    } else {
        -f.perp()
    };
    let pack = |v: f32| (v * 65535.).round() as u32;
    // The sixth word's top seven bits carry the print's look, its place in
    // `Ground::prints`. The last word carries milliseconds on Bevy's
    // wrapped clock, nine bits of final fill and one bit for a print whose
    // water has settled.
    let mut words = [
        sole.at.x.to_bits(),
        sole.at.y.to_bits(),
        half_pair(x.x, x.y),
        half_pair(f.x, f.y),
        pack(pic.rect[0]) | pack(pic.rect[1]) << 16,
        pack(pic.rect[2]) | pic.slice << 16 | 1 << 24 | (look_at as u32) << 25,
        half_pair(pic.height_m * depth, look.age[0] + look.age[1] * wet),
        ((time * 1000.) as u32 & 0x3fffff) | ((wet * look.fill * 511.).round() as u32) << 22,
    ];
    // The traced sand draws a print from its shape and reads here how far the
    // wind has filled it.
    if g.ground.sand.is_some() {
        words[4] = 0;
    }
    if std::env::var_os("KJK_TRACE_FOOTPRINTS").is_some() {
        info!(
            "boot {} at {} facing {} depth {depth:.3} wetness {wet:.3} time {time:.3}",
            step.boot, sole.at, sole.forward
        );
    }
    Some((
        Print {
            sole,
            boot: step.boot,
            depth,
            words,
            order: 0,
            rise_s: look.rise_s,
            filled: 0.0,
            told: 0.0,
            lasts_s: (g.ground.sand.as_ref()).map_or(f32::INFINITY, |_| lasts_s(g, sole.at)),
        },
        here.dust == Some(collision::Ground::Sand) && wet < 0.1,
    ))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn update(
    primary: crate::scene::PrimaryScene,
    view: Option<Res<crate::play_view::View>>,
    time: Res<Time>,
    mut list: Local<List>,
    mut frame: ResMut<GroundCanvasFrame>,
    mut sand: ResMut<crate::sand_relief::SandPrints>,
    mut gusts: ResMut<crate::sand_gust::SandGustNow>,
    creatures: Option<Res<crate::creature_prints::CreaturePrintsNow>>,
) {
    let canvas = frame.levels.checked_sub(1).map(|level| {
        let texel = GroundCanvasFrame::texel(level);
        let lo = frame.corner(level).as_vec2() * texel;
        (lo, lo + frame.side as f32 * texel)
    });
    let changes = &mut frame.prints;
    *changes = Changes::default();
    let ground = primary.get().and_then(|s| s.ground.as_ref());
    if list.area.renew(ground) || view.as_ref().is_some_and(|v| v.is_added()) {
        let area = std::mem::take(&mut list.area);
        *list = List {
            area,
            wind: primary.get().map_or_else(AreaWind::default, long_gusts),
            ..Default::default()
        };
        changes.clear =
            ground.is_some_and(|g| g.stamps.as_ref().is_some_and(|s| s.boots.is_some()));
        sand.0 = None;
        crate::sand_gust::start(
            ground.and_then(|g| g.ground.sand_gust),
            time.elapsed_secs_wrapped(),
        );
    }
    crate::sand_gust::tick(time.elapsed_secs_wrapped());
    gusts.0 = crate::sand_gust::at(time.elapsed_secs_wrapped());
    let Some(g) = ground.filter(|g| g.stamps.as_ref().is_some_and(|s| s.boots.is_some())) else {
        return;
    };
    let now = time.elapsed_secs_f64();
    let mut steps = Vec::new();
    if let Some(v) = view {
        crate::sand_gust::stand(v.cast.walkers.values().map(|w| w.at));
        list.tracks.retain(|id, _| v.cast.walkers.contains_key(id));
        for (&id, w) in &v.cast.walkers {
            list.tracks.entry(id).or_default().walk(id.0, w, &mut steps);
        }
    }
    let water = primary
        .get()
        .and_then(|s| s.floor_shapes.as_ref()?.water.as_ref());
    let mut rows = BTreeSet::new();
    // A creature's foot treads out the boots' prints under it.
    for &(at, reach) in creatures.iter().flat_map(|c| &c.crushed) {
        let under: Vec<usize> = (list.prints.iter().enumerate())
            .filter(|(_, p)| p.as_ref().is_some_and(|p| p.sole.at.distance(at) < reach))
            .map(|(i, _)| i)
            .collect();
        for i in under {
            list.remove(i, changes, &mut rows);
        }
    }
    for step in steps {
        let pool = water.map_or(0., |w| w.at(step.sole.at));
        let contact = (step.sole.at).extend(step.sole_z + g.rise(step.sole.at));
        if let Some((p, sandy)) = press(g, step, pool, time.elapsed_secs_wrapped()) {
            let wind = Vec2::from_array(g.ground.sand_wind);
            if sandy && wind.length_squared() > 0.0001 {
                changes.dust.push((contact, wind));
            }
            list.add(p, now, canvas, changes, &mut rows);
        }
    }
    // The wind fills the prints on dry sand. A print goes once it is flat.
    if g.ground.sand.is_some() {
        let dt = time.delta_secs();
        let seconds = time.elapsed_secs_wrapped();
        let wind = list.wind;
        let mut flat = Vec::new();
        for (i, p) in list.prints.iter_mut().enumerate() {
            let Some(p) = p else { continue };
            p.filled += dt / p.lasts_s * fills(gusts.0, &wind, p.sole.at, seconds);
            if p.filled >= 1.0 {
                flat.push(i);
            } else if p.filled - p.told > 0.0015 {
                p.told = p.filled;
                p.words[4] = p.filled.to_bits();
                changes.settled.push((i * 8 + 4, p.words[4]));
            }
        }
        for i in flat {
            list.remove(i, changes, &mut rows);
        }
    }
    for r in rows {
        let row = list.rows[r];
        changes.writes.push((
            (LIMIT + r) * 8,
            std::array::from_fn(|j| row[j * 2] as u32 | (row[j * 2 + 1] as u32) << 16),
        ));
    }
    while let Some(&(due, i, serial)) = list.rising.front()
        && due <= now
    {
        list.rising.pop_front();
        if let Some(p) = &mut list.prints[i]
            && p.order == serial
        {
            p.words[7] |= 1 << 31;
            changes.settled.push((i * 8 + 7, p.words[7]));
        }
    }
    // The ripples' sand is cut by the same records the stamps' buffer
    // holds (`sand_relief::SandFloor::height`).
    if g.ground.sand.is_some()
        && (sand.0.is_none()
            || !changes.writes.is_empty()
            || !changes.dirty.is_empty()
            || !changes.settled.is_empty()
            || creatures.as_ref().is_some_and(|c| c.is_changed()))
    {
        sand.0 = Some(std::sync::Arc::new(crate::sand_relief::BootPrints {
            records: (list.prints.iter())
                .map(|p| p.as_ref().map_or([0; 8], |p| p.words))
                .collect(),
            rows: list.rows.clone(),
            creatures: creatures.as_ref().and_then(|c| c.map.clone()),
        }));
    }
}
