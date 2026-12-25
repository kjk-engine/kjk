//! Creatures' character sheets, the faction table and the Force powers'
//! costs, from the module's files (`sim::combat::Sheet`,
//! `sim::module::Repute`, `ModuleData::force_costs`).
//!
//! A creature's UTC gives its scores, classes and levels, feats, hit and
//! force points, faction, flags and its items (`items::held`); the class
//! tables (`classes.2da`, `cls_atk_*`, `cls_st_*`, `acbonus.2da`) give its
//! base attack bonus, saves and class defence; its equipped items' facts
//! (`items`) dress the sheet (`sim::inventory::dress`: the weapons in its
//! hands, its armour's defence and DEX cap, every worn item's guards), and
//! the items it carries give what it uses in a fight (grenades, medpacs,
//! shields, stims). A template or table that does not read leaves the
//! creature without a sheet: it fights as `Sheet::commoner` (the plan
//! counts them). Its skill list gives its ranks, its `PerceptionRange` how
//! far it sees and hears (`ranges.2da`; I17).

use std::collections::BTreeMap;
use std::sync::Arc;

use asset_odyssey::module::{Source, Title, localized};
use fmt_odyssey::ResType;
use fmt_odyssey::gff::{Gff, GffStruct};
use fmt_odyssey::tlk::Tlk;
use fmt_odyssey::twoda::TwoDa;
use sim::combat::Sheet;
use sim::combat::damage::ROUND_MS;
use sim::combat::sheet::{Guards, flags, races};
use sim::inventory::{self, Held, ItemFacts, slots};
use sim::module::{
    Bulk, Global, ModuleData, ObjectData, ObjectKind, Opens, Placement, Repute, Senses, Strike,
};

use crate::items;
use crate::sim_bounds::SimBoundsCtx;

/// A tag as its data writes it, when that has capitals; empty otherwise
/// (`ObjectData::cased_tag`).
pub(crate) fn cased(bytes: &[u8]) -> String {
    sim::module::cased(&String::from_utf8_lossy(bytes))
}

/// The clips a body stands in, each by its names (a creature model type's
/// first, as the view looks them up): its idle and its ready stance.
const STANDS: [&[&str]; 2] = [&["cpause1", "pause1"], &["creadyr"]];
/// How many moments of each standing clip a body's bulk is taken at.
const STAND_SAMPLES: usize = 8;

/// The 2DAs sheets read, each parsed once per plan, the item templates
/// read (`items::facts`) and the creature models' attacks (`attacks`).
pub(crate) struct Tables<'a> {
    pub source: &'a dyn Source,
    bounds: Option<SimBoundsCtx<'a>>,
    cache: asset_odyssey::tables::Tables,
    pub items: BTreeMap<String, Option<ItemFacts>>,
    attacks: BTreeMap<String, Attacks>,
    rigs: BTreeMap<String, bool>,
    bulks: BTreeMap<String, Option<Bulk>>,
    /// The rows-by-label maps of the source's tables, read when first
    /// asked for (`rows`).
    rows: Option<rules::rows::RowMaps>,
}

/// A creature model's attacks (`Tables::attacks`).
#[derive(Clone, Copy)]
struct Attacks {
    hit_ms: u16,
    melee_set: bool,
}

impl<'a> Tables<'a> {
    pub fn new(source: &'a dyn Source) -> Tables<'a> {
        Self::with_bounds(source, None)
    }

    pub fn with_bounds(source: &'a dyn Source, bounds: Option<SimBoundsCtx<'a>>) -> Tables<'a> {
        Tables {
            source,
            bounds,
            cache: asset_odyssey::tables::Tables::default(),
            items: BTreeMap::new(),
            attacks: BTreeMap::new(),
            rigs: BTreeMap::new(),
            bulks: BTreeMap::new(),
            rows: None,
        }
    }

    /// The rows-by-label maps of the source's tables (`crate::rows`): what
    /// turns an install row a template names into a canonical number.
    pub(crate) fn rows(&mut self) -> &rules::rows::RowMaps {
        let source = self.source;
        self.rows
            .get_or_insert_with(|| crate::rows::row_maps(source))
    }

    /// Install row `row` of `table`, as a template names it, as a canonical
    /// number; none when the row has no number.
    pub(crate) fn canonical(&mut self, table: rules::rows::Table, row: i64) -> Option<u16> {
        self.rows().get(table).canonical(u16::try_from(row).ok()?)
    }

    /// Model `name` as it is drawn standing (`sim::module::Bulk`): its
    /// drawn meshes' box through its idle and its ready stance (`STANDS`,
    /// its own clips or its supermodels'), sampled `STAND_SAMPLES` times
    /// over each; its rest pose where it has neither (rest is a binding
    /// pose: a rancor's arms out to 17 m, a probe droid's legs up over its
    /// head). `None` for a humanoid, whose body JA's animations pose
    /// (`asset_ja::rig::is_humanoid`), for a model that draws nothing and
    /// for one that does not read.
    pub(crate) fn bulk(&mut self, name: &str) -> Option<Bulk> {
        if let Some(known) = self.bulks.get(name) {
            return *known;
        }
        let bulk = match self.bounds {
            Some(ctx) => ctx.standing_bulk(name, || self.standing(name, false).map(Bulk::from)),
            None => self.standing(name, false).map(Bulk::from),
        };
        self.bulks.insert(name.to_string(), bulk);
        bulk
    }

    /// Model `name`'s drawn box standing (`bulk`); a humanoid's only when
    /// `humanoids` asks for it (`kjk combat bodies`).
    pub(crate) fn standing(&self, name: &str, humanoids: bool) -> Option<[f32; 6]> {
        use asset_odyssey::anim::pose;
        let body = self.model(name)?;
        if !humanoids && asset_ja::rig::is_humanoid(&body) {
            return None;
        }
        // The model, then its supermodels (a loop stops at eight).
        let mut chain = vec![body];
        while chain.len() < 8 {
            let Some(next) = chain.last().and_then(|ir| ir.supermodel.clone()) else {
                break;
            };
            let Some(ir) = self.model(&next.to_ascii_lowercase()) else {
                break;
            };
            chain.push(ir);
        }
        let body = &chain[0];
        let clips = STANDS.iter().filter_map(|names| {
            names
                .iter()
                .find_map(|wanted| chain.iter().find_map(|ir| ir.animation(wanted)))
        });
        let mut bounds: Option<[f32; 6]> = None;
        for clip in clips {
            for sample in 0..STAND_SAMPLES {
                let at = clip.length * sample as f32 / STAND_SAMPLES as f32;
                let Some(b) = body.bounds(&pose(body, clip, body.animation_scale, at)) else {
                    continue;
                };
                let all = bounds.get_or_insert(b);
                for axis in 0..3 {
                    all[axis] = sim::math::fmin(all[axis], b[axis]);
                    all[axis + 3] = sim::math::fmax(all[axis + 3], b[axis + 3]);
                }
            }
        }
        bounds.or_else(|| body.rest_bounds())
    }

    /// Model `name` read whole (its MDX too).
    pub(crate) fn model(&self, name: &str) -> Option<asset_odyssey::model::ModelIr> {
        let mdl = self.source.read(name, ResType::MDL)?;
        let mdx = self
            .source
            .read(name, ResType::MDX)
            .unwrap_or_else(Vec::new);
        let model = fmt_odyssey::mdl::Model::parse(&mdl, &mdx).ok()?;
        Some(asset_odyssey::model::ModelIr::from_model(&model))
    }

    /// Model `name`'s attacks, its own or a supermodel's: when its melee
    /// attack lands (ms; `sim::module::Strike`), the `hit` event of its
    /// `m0a1`, else its `g0a1`, else half that animation, else half a round;
    /// and whether it has the melee set (`m0a1`, a Gamorrean's axe blows).
    fn attacks(&mut self, name: &str) -> Attacks {
        if let Some(known) = self.attacks.get(name) {
            return *known;
        }
        let compute = || {
            let mut chain = Vec::new();
            let mut next = Some(name.to_string());
            // A supermodel's supermodel, and so on (a loop stops at eight).
            for _ in 0..8 {
                let Some(model) = next.take() else {
                    break;
                };
                let Some(read) = self
                    .source
                    .read(&model, ResType::MDL)
                    .and_then(|bytes| fmt_odyssey::mdl::Model::timings(&bytes).ok())
                else {
                    break;
                };
                next = read.0;
                chain.extend(read.1);
            }
            let attack = ["m0a1", "g0a1"]
                .iter()
                .find_map(|wanted| chain.iter().find(|timing| timing.name == *wanted));
            let seconds = attack.map_or(ROUND_MS as f32 / 2000.0, |attack| {
                attack
                    .events
                    .iter()
                    .find(|(_, event)| event == "hit")
                    .map_or(attack.length / 2.0, |(at, _)| *at)
            });
            (
                (seconds * 1000.0).round().clamp(0.0, f32::from(u16::MAX)) as u16,
                chain.iter().any(|timing| timing.name == "m0a1"),
            )
        };
        let (hit_ms, melee_set) = match self.bounds {
            Some(ctx) => ctx.attacks(name, compute),
            None => compute(),
        };
        let attacks = Attacks { hit_ms, melee_set };
        self.attacks.insert(name.to_string(), attacks);
        attacks
    }

    /// Whether model `name` has the humanoid skeleton JA's animations drive
    /// (`asset_ja::rig::is_humanoid`, from its node names): a creature model
    /// on it (a Gamorrean) is drawn retargeted, swinging JA's way.
    fn humanoid(&mut self, name: &str) -> bool {
        if let Some(known) = self.rigs.get(name) {
            return *known;
        }
        let compute = || {
            self.source
                .read(name, ResType::MDL)
                .and_then(|bytes| fmt_odyssey::mdl::Model::node_names(&bytes).ok())
                .is_some_and(|names| {
                    asset_ja::rig::humanoid_names(names.iter().map(String::as_str))
                })
        };
        let humanoid = match self.bounds {
            Some(ctx) => ctx.humanoid(name, compute),
            None => compute(),
        };
        self.rigs.insert(name.to_string(), humanoid);
        humanoid
    }

    pub fn table(&mut self, name: &str) -> Option<Arc<TwoDa>> {
        self.cache.get(self.source, name)
    }

    /// Whether the install is TSL's: only its data has `itemcreate.2da`
    /// (its workbench's recipes). K1's `global.rim` ships an
    /// `upgradetypes.2da` too (six rows), so that one tells nothing.
    pub fn tsl(&mut self) -> bool {
        self.table("itemcreate").is_some()
    }

    /// A cell as an integer (`TwoDa::int`).
    pub fn int(&mut self, name: &str, row: usize, column: &str) -> Option<i64> {
        self.table(name)?.int(row, column)
    }

    fn float(&mut self, name: &str, row: usize, column: &str) -> Option<f32> {
        self.table(name)?.float(row, column)
    }

    /// A cell's text, trimmed (`TwoDa::text`).
    pub fn text(&mut self, name: &str, row: usize, column: &str) -> Option<String> {
        self.table(name)?.text(row, column)
    }
}

/// Fills in `module`'s creatures, its containers' items and its faction
/// table from `tables` (the module's resolver); how many creatures got a
/// sheet. A creature its GIT entry gives nothing of its own beyond its
/// place is its template as `creatures` has it (the library's, from the
/// store when imported), shared, its UTC not read again; another reads its
/// UTC: sheet, starting items, senses and the rest.
pub(crate) fn fill(
    tables: &mut Tables,
    module: &mut ModuleData,
    creatures: &BTreeMap<String, Arc<ObjectData>>,
) -> usize {
    module.repute = repute(tables);
    module.force_costs = force_costs(tables);
    module.force_items = force_items(tables);
    // Both games ship `forceadjust.2da`, so a party member's alignment
    // changes what a power costs in K1 too. K1's rooms have no Force rating.
    module.force = force_rules(tables);
    module.traps = traps(tables);
    module.ranges = ranges(tables);
    module.globals = globals(tables);
    module.encounter_tables = encounter_tables(tables);
    // A placed trigger's DCs are its row's (KOTOR's load: only doors and
    // placeables keep their own `TrapDetectDC` and `DisarmDC`).
    let rows = module.traps.clone();
    module.change_each(
        |object| object.kind == ObjectKind::Trigger && object.trap.is_some(),
        |_, object| {
            if let Some(trap) = object.trap.as_mut()
                && let Some(row) = rows.get(usize::from(trap.row))
            {
                trap.detect_dc = row.detect_mod;
                trap.disarm_dc = row.disarm_mod;
            }
        },
    );
    let mut read = 0;
    for placement in &mut module.placements {
        let Placement::Own(object) = placement else {
            continue;
        };
        // A sound object's pitch variation (`SoundObjectGetPitchVariance`).
        if object.kind == ObjectKind::Sound {
            object.pitch_variation = tables
                .source
                .read(&object.template, ResType::UTS)
                .and_then(|bytes| Gff::parse(&bytes).ok())
                .and_then(|uts| uts.root.float("PitchVariation"))
                .unwrap_or(0.0);
            continue;
        }
        if object.kind != ObjectKind::Creature {
            continue;
        }
        if let Some(template) = creatures
            .get(&object.template)
            .filter(|template| as_template(template, object))
        {
            read += usize::from(template.sheet.is_some());
            module
                .templates
                .insert(object.template.clone(), template.clone());
            *placement = Placement::Template {
                template: object.template.clone(),
                position: object.position,
                yaw: object.yaw,
            };
            continue;
        }
        let Some(utc) = tables
            .source
            .read(&object.template, ResType::UTC)
            .and_then(|bytes| Gff::parse(&bytes).ok())
        else {
            continue;
        };
        creature(tables, &utc.root, object);
        read += usize::from(object.sheet.is_some());
    }
    items::fill_containers(tables, module);
    read
}

/// Whether the creature `placed` (as its GIT entry has it, before its UTC
/// is read) is `template` as it is: the entry gives it nothing of its own
/// beyond its place (everything else is read from the same UTC).
fn as_template(template: &ObjectData, placed: &ObjectData) -> bool {
    template.template == placed.template
        && template.tag == placed.tag
        && template.scripts == placed.scripts
        && template.conversation == placed.conversation
        && template.link == placed.link
        && template.geometry == placed.geometry
        && template.opens == placed.opens
        && template.state == placed.state
        && template.container == placed.container
}

/// What the game reads off a creature's `appearance.2da` row: its size,
/// its `moverate` as the `creaturespeed.2da` row it names (by `2daname`;
/// `MOVEMENT_SPEED_DEFAULT`, row 7, where none does), its walk and run
/// speeds (that row's, or the row its template's `walk_rate` names where
/// that is not 7), its head arc, and what its death leaves
/// (`sim::remains`): its remains' `bodybag.2da` row, its template's `bag`
/// unless that row has no appearance (row 0, every template's), then the
/// appearance's `body_bag`; how long until it is taken away and how long it
/// fades (seconds as ms).
fn body(tables: &mut Tables, row: usize, bag: u8, walk_rate: Option<i64>) -> sim::module::Body {
    const DEFAULT_SPEED: u8 = 7;
    let size = tables
        .int("appearance", row, "sizecategory")
        .map_or(0, |size| size.clamp(0, 255) as u8);
    let rate = tables.text("appearance", row, "moverate");
    let movement = rate
        .and_then(|rate| {
            let table = tables.table("creaturespeed")?;
            let column = table.column("2daname")?;
            (0..table.row_labels.len()).find(|&at| {
                table.get(at, column).is_some_and(|cell| {
                    String::from_utf8_lossy(cell)
                        .trim()
                        .eq_ignore_ascii_case(&rate)
                })
            })
        })
        .map_or(DEFAULT_SPEED, |at| at.min(255) as u8);
    let speeds = walk_rate
        .filter(|rate| *rate != i64::from(DEFAULT_SPEED))
        .and_then(|rate| usize::try_from(rate).ok())
        .unwrap_or(usize::from(movement));
    let mut speed = |column: &str| tables.float("creaturespeed", speeds, column).unwrap_or(0.0);
    let (walk_mps, run_mps) = (speed("walkrate"), speed("runrate"));
    let head_arc_h = (tables.table("appearance")).map_or(0.0, |appearances| {
        asset_odyssey::creature::head_arc_h(&appearances, row)
    });
    let looks = tables
        .int("bodybag", usize::from(bag), "appearance")
        .is_some();
    let bag = match tables.int("appearance", row, "body_bag") {
        Some(own) if !looks => own.clamp(0, 255) as u8,
        _ => bag,
    };
    let mut ms = |column: &str| {
        tables
            .float("appearance", row, column)
            .map(|seconds| (sim::math::fmax(seconds, 0.0) * 1000.0).round() as u32)
    };
    let (destroy_ms, fade_ms) = (ms("destroyobjectdelay"), ms("fadedelayondeath"));
    sim::module::Body {
        appearance: row.min(usize::from(u16::MAX)) as u16,
        size,
        movement,
        walk_mps,
        run_mps,
        head_arc_h,
        bag,
        destroy_ms: destroy_ms.unwrap_or(sim::remains::DESTROY_MS),
        fade_ms,
        bulk: body_model(tables, row).and_then(|model| tables.bulk(&model)),
    }
}

/// One `appearance.2da` row for `kjk combat bodies`: its label, model
/// type and body model, the box round that model standing (`Tables::bulk`;
/// metres, its own space, soles at 0; `None` where it does not read or
/// draws nothing), and
/// the bulk shots and blades meet it by (`None`: a humanoid, JA's box).
#[derive(Debug, Clone)]
pub struct BulkRow {
    pub row: usize,
    pub label: String,
    pub model_type: String,
    pub model: Option<String>,
    /// Its model has the humanoid skeleton JA's animations pose.
    pub humanoid: bool,
    pub drawn: Option<[f32; 6]>,
    pub bulk: Option<Bulk>,
}

/// Every `appearance.2da` row of `source` as `BulkRow`s.
pub fn bulk_census(source: &dyn Source) -> Vec<BulkRow> {
    let mut tables = Tables::new(source);
    let rows = tables
        .table("appearance")
        .map_or(0, |table| table.cells.len());
    (0..rows)
        .map(|row| {
            let model = body_model(&mut tables, row);
            let humanoid = (model.as_deref())
                .and_then(|model| tables.model(model))
                .is_some_and(|ir| asset_ja::rig::is_humanoid(&ir));
            let drawn = model
                .as_deref()
                .and_then(|model| tables.standing(model, true));
            BulkRow {
                row,
                label: tables
                    .text("appearance", row, "label")
                    .unwrap_or_else(String::new),
                model_type: tables
                    .text("appearance", row, "modeltype")
                    .unwrap_or_else(String::new),
                bulk: model.as_deref().and_then(|model| tables.bulk(model)),
                model,
                humanoid,
                drawn,
            }
        })
        .collect()
}

/// Bodies met where their models are drawn, on K1's own data (skipped
/// without the install): the rancor (`appearance.2da` row 80) stands over
/// 5 m and reaches past JA's box; the probe droid (row 62) floats over a
/// metre up; a player body (row 137, `pmbam`) is posed by JA's animations
/// and has none; every row whose model is not a humanoid's and draws has
/// one.
pub fn bulk_probes(k1: Option<&dyn Source>) -> Vec<(&'static str, Result<String, String>)> {
    let Some(k1) = k1 else {
        return vec![(
            "k1_bulks",
            Ok("skipped: no K1 install (set KJK_KOTOR1 in .env)".into()),
        )];
    };
    let check = |ok: bool, detail: String| if ok { Ok(detail) } else { Err(detail) };
    let rows = bulk_census(k1);
    let bulk = |row: usize| rows.get(row).and_then(|census| census.bulk);
    let (rancor, droid, player) = (bulk(80), bulk(62), bulk(137));
    let ja = rules::movement::body::HALF_WIDTH * collision::UNIT;
    let missing: Vec<&str> = rows
        .iter()
        .filter(|row| row.drawn.is_some() && row.bulk.is_none() && !row.humanoid)
        .map(|row| row.label.as_str())
        .collect();
    vec![
        (
            "rancor_drawn_tall",
            check(
                rancor.is_some_and(|b| b.max[2] > 5.0 && b.reach() > ja),
                format!("row 80: {rancor:?}"),
            ),
        ),
        (
            "probe_droid_floats",
            check(
                droid.is_some_and(|b| b.min[2] > 1.0),
                format!("row 62: {droid:?}"),
            ),
        ),
        (
            "player_body_ja",
            check(player.is_none(), format!("row 137: {player:?}")),
        ),
        (
            "every_drawn_creature_has_one",
            check(missing.is_empty(), format!("without: {missing:?}")),
        ),
    ]
}

/// The body model `appearance.2da` row `row` draws, lowercase: a player
/// body's (type `B`) unarmoured `modela`, any other's `race`
/// (`asset_odyssey::creature::resolve_appearance`).
pub(crate) fn body_model(tables: &mut Tables, row: usize) -> Option<String> {
    let kind = tables.text("appearance", row, "modeltype")?;
    let column = if kind.eq_ignore_ascii_case("B") {
        "modela"
    } else {
        "race"
    };
    tables
        .text("appearance", row, column)
        .filter(|model| !model.is_empty() && model != "****")
        .map(|model| model.to_ascii_lowercase())
}

/// `bodybag.2da` by row (empty where the game has none), named as the
/// game shows them (`talk`).
pub(crate) fn bags(tables: &mut Tables, talk: Option<&Tlk>) -> Vec<sim::remains::BagRow> {
    let rows = tables.table("bodybag").map_or(0, |table| table.cells.len());
    (0..rows)
        .map(|row| {
            let name = tables
                .int("bodybag", row, "name")
                .and_then(|strref| u32::try_from(strref).ok())
                .map(Title::StrRef);
            sim::remains::BagRow {
                appearance: tables
                    .int("bodybag", row, "appearance")
                    .and_then(|row| u16::try_from(row).ok()),
                name: name.map_or_else(String::new, |name| crate::objects::shown(&name, talk)),
                corpse: tables
                    .int("bodybag", row, "corpse")
                    .is_some_and(|flag| flag != 0),
            }
        })
        .collect()
}

/// A creature's facts from its UTC's root: its items, sheet, senses,
/// gender, subrace, personal space, challenge rating, name, classes,
/// portrait and whether it is interruptable.
fn creature(tables: &mut Tables, root: &GffStruct, object: &mut ObjectData) {
    object.interruptable = root.int("Interruptable").is_none_or(|flag| flag != 0);
    object.not_reorienting = root.int("NotReorienting").is_some_and(|flag| flag != 0);
    object.will_not_render = root.int("WillNotRender").is_some_and(|flag| flag != 0);
    object.portrait = root
        .int("PortraitId")
        .and_then(|row| u16::try_from(row).ok());
    object.inventory = items::held(tables, root, false);
    object.sheet = sheet(tables, root, &object.inventory);
    object.senses = senses(tables, root);
    let byte = |label: &str| root.int(label).unwrap_or(0).clamp(0, 255) as u8;
    object.gender = byte("Gender");
    object.subrace = byte("SubraceIndex");
    let appearance = root
        .int("Appearance_Type")
        .and_then(|row| usize::try_from(row).ok());
    object.personal_space = appearance
        .and_then(|row| tables.float("appearance", row, "perspace"))
        .unwrap_or(0.0);
    object.strike = appearance.and_then(|row| {
        let strike = strike(tables, row, &object.inventory)?;
        on_ja(tables, row, strike, object.sheet.as_mut())
    });
    object.body = appearance.map(|row| body(tables, row, byte("BodyBag"), root.int("WalkRate")));
    // Hurt as the template has it: `CurrentHitPoints` under `HitPoints`
    // (both without Constitution, which `MaxHitPoints` adds: Trask's 30,
    // 30, 36 is whole); `sim::install` starts the creature that much short.
    let hp = |label: &str| {
        root.int(label)
            .map(|hp| hp.clamp(0, i64::from(i32::MAX)) as i32)
    };
    object.hit_points = hp("CurrentHitPoints").zip(hp("HitPoints"));
    object.challenge = root.float("ChallengeRating").unwrap_or(0.0);
    object.multiplier_set = root
        .uint("MultiplierSet")
        .and_then(|set| u8::try_from(set).ok())
        .unwrap_or(0);
    let talk = tables.source.talk();
    let named = |label| crate::objects::shown(&localized(root.get(label)), talk.as_deref());
    object.name = crate::objects::full_name(named("FirstName"), named("LastName"));
    object.classes = root
        .list("ClassList")
        .iter()
        .filter_map(|class| {
            let row = u8::try_from(class.int("Class")?).ok()?;
            let levels = class.int("ClassLevel").unwrap_or(0).clamp(0, 255) as u8;
            Some((row, levels))
        })
        .collect();
}

/// A 2DA of `columns` and `rows` (each a row's cells, in order), made here.
fn made_table(columns: &[&str], rows: &[&[&str]]) -> Vec<u8> {
    let bytes = |text: &&str| text.as_bytes().to_vec();
    TwoDa {
        columns: columns.iter().map(bytes).collect(),
        row_labels: (0..rows.len())
            .map(|n| n.to_string().into_bytes())
            .collect(),
        cells: rows
            .iter()
            .map(|row| row.iter().map(bytes).collect())
            .collect(),
        column_separator: b'\t',
        row_separator: b'\t',
    }
    .write()
}

/// The creatures' speeds and head arc (`sim::module::Body`), for `kjk sim
/// probes`. From tables made here (K1's `creaturespeed.2da` rows 0 to 7,
/// one appearance moving `FAST` with a head arc of 30°): a UTC's
/// `WalkRate` 4 walks at 1.70 m/s and runs at 5.40, and 7 or none at the
/// appearance's `FAST` row (2.00, 6.00). With `k1` (K1's install), its own
/// table's player row walks at 3.20 m/s; without, that check is skipped.
pub fn speed_probes(k1: Option<&dyn Source>) -> Vec<(&'static str, Result<String, String>)> {
    use asset_odyssey::made::{Files, gff};
    use fmt_odyssey::gff::GffValue;
    let speeds = made_table(
        &["label", "2daname", "walkrate", "runrate"],
        &[
            &["PC_Movement", "PLAYER", "3.20", "5.40"],
            &["Immobile", "NOMOVE", "0.00", "0.00"],
            &["Very_Slow", "VSLOW", "0.75", "1.50"],
            &["Slow", "SLOW", "1.25", "2.50"],
            &["Normal", "NORM", "1.70", "5.40"],
            &["Fast", "FAST", "2.00", "6.00"],
            &["Very_Fast", "VFAST", "2.50", "6.50"],
            &["Default", "DEFAULT", "1.70", "5.40"],
        ],
    );
    let appearance = made_table(
        &["label", "moverate", "head_arc_h"],
        &[&["Probe", "FAST", "30"]],
    );
    let utc = |rate: Option<i32>| {
        let mut fields = vec![("Appearance_Type", GffValue::Word(0))];
        fields.extend(rate.map(|rate| ("WalkRate", GffValue::Int(rate))));
        gff(b"UTC ", fields)
    };
    let files = Files(BTreeMap::from([
        ("creaturespeed.2da".into(), speeds),
        ("appearance.2da".into(), appearance),
    ]));
    let mut tables = Tables::new(&files);
    let body = |tables: &mut Tables, rate: Option<i32>| {
        let root = Gff::parse(&utc(rate)).ok()?.root;
        let mut object = ObjectData::creature("probe", "probe", [0.0; 3], Sheet::dev_soldier());
        creature(tables, &root, &mut object);
        object
            .body
            .map(|body| (body.walk_mps, body.run_mps, body.head_arc_h))
    };
    let check = |ok: bool, detail: String| if ok { Ok(detail) } else { Err(detail) };
    let named = body(&mut tables, Some(4));
    let own = [body(&mut tables, Some(7)), body(&mut tables, None)];
    let rates = crate::library::move_rates(&files);
    let player = k1.map(|k1| {
        let mut tables = Tables::new(k1);
        (
            tables.float("creaturespeed", 0, "walkrate"),
            tables.text("creaturespeed", 0, "2daname"),
        )
    });
    vec![
        (
            "move_rates_rows",
            check(
                rates.player == Some((3.20, 5.40)) && rates.default == Some((1.70, 5.40)),
                format!("PLAYER and DEFAULT: {rates:?}"),
            ),
        ),
        (
            "walk_rate_row",
            check(
                named == Some((1.70, 5.40, 30.0)),
                format!("WalkRate 4: (walk, run, head arc) {named:?}"),
            ),
        ),
        (
            "walk_rate_default",
            check(
                own == [Some((2.00, 6.00, 30.0)); 2],
                format!("WalkRate 7, none: {own:?}"),
            ),
        ),
        (
            "k1_player_speed",
            match player {
                None => Ok("skipped: no K1 install (set KJK_KOTOR1 in .env)".into()),
                Some(row) => check(
                    row == (Some(3.20), Some("PLAYER".into())),
                    format!("K1's row 0: {row:?}"),
                ),
            },
        ),
    ]
}

/// How a creature attacks when its model has no humanoid skeleton
/// (`appearance.2da` `modeltype` S or L: its own bones, which JA's swings
/// cannot drive): its first creature weapon (right, left, bite), its
/// appearance's `hitdist` and its model's hit moment (`sim::module::Strike`).
/// `None` for a body of type B or F (the player bodies, the full-body
/// humanoids, astromechs), which swings JA's way.
fn strike(tables: &mut Tables, row: usize, held: &[Held]) -> Option<Strike> {
    let kind = tables.text("appearance", row, "modeltype")?;
    if !asset_odyssey::creature::creature_model(&kind) {
        return None;
    }
    let weapon = [
        slots::CREATURE_RIGHT,
        slots::CREATURE_LEFT,
        slots::CREATURE_BITE,
    ]
    .iter()
    .find_map(|slot| {
        let item = held.iter().find(|item| item.slot == Some(*slot))?;
        items::facts(tables, &item.template)?.weapon
    });
    let hit_ms = match creature_model(tables, row) {
        Some(model) => tables.attacks(&model).hit_ms,
        None => (ROUND_MS / 2) as u16,
    };
    Some(Strike {
        weapon,
        hit_distance: tables.float("appearance", row, "hitdist").unwrap_or(0.0),
        hit_ms,
    })
}

/// A creature model's model (`appearance.2da` `race`), lowercase.
fn creature_model(tables: &mut Tables, row: usize) -> Option<String> {
    tables
        .text("appearance", row, "race")
        .filter(|model| !model.is_empty() && model != "****")
        .map(|model| model.to_ascii_lowercase())
}

/// The model of appearance `row` when it is a creature model (type S or L)
/// on JA's skeleton (the humanoid bones: drawn retargeted).
fn ja_model(tables: &mut Tables, row: usize) -> Option<String> {
    let kind = tables.text("appearance", row, "modeltype")?;
    let model = creature_model(tables, row)?;
    (asset_odyssey::creature::creature_model(&kind) && tables.humanoid(&model)).then_some(model)
}

/// A creature model's `strike` as it fights on the skeleton it is drawn on.
/// On its own bones, its strike. On JA's skeleton (its model has the
/// humanoid bones: drawn retargeted), by what its model carries:
/// - with its own melee attack (`m0a1`: a Gamorrean, whose axe is part of
///   its mesh) and nothing in its right hand, it holds its strike's weapon
///   there as a blade (`creature_blade`) and swings JA's way, as one
///   holding an axe does (TSL's armed Gamorreans); its strike stays its
///   creature's (scripted rounds, `sim::module::Strike`);
/// - without one (a Jawa), no strike: it fights as a humanoid does, its
///   fists with nothing in hand (`sim::world::strikes`' punch).
fn on_ja(
    tables: &mut Tables,
    row: usize,
    strike: Strike,
    sheet: Option<&mut Sheet>,
) -> Option<Strike> {
    let Some(model) = ja_model(tables, row) else {
        return Some(strike);
    };
    if !tables.attacks(&model).melee_set {
        return None;
    }
    if let Some(sheet) = sheet.filter(|sheet| sheet.weapons[0].is_none()) {
        sheet.weapons[0] = Some(creature_blade(&strike));
    }
    Some(strike)
}

/// `strike`'s weapon as a blade in the hand (`on_ja`): its creature
/// weapon (a claw's base item is a melee one already), else its bare
/// body's blows as one.
fn creature_blade(strike: &Strike) -> sim::combat::Weapon {
    use sim::combat::{Weapon, sheet::Delivery};
    let weapon = strike.weapon.unwrap_or(Weapon::UNARMED);
    Weapon {
        delivery: Delivery::Melee,
        ..weapon
    }
}

/// The probe of K1's alignment costs (`kjk sim probes --only "k1 force
/// costs"`), on K1's data where this machine has the install. A light side
/// party member is charged more than Force Storm's listed cost. A higher
/// Charisma lowers that cost, but never below the listed one. A dark side
/// party member is charged no more than the listed cost.
pub fn force_cost_probes(k1: Option<&dyn Source>) -> Vec<(&'static str, Result<String, String>)> {
    const STORM: u16 = sim::combat::spells::FORCE_POWER_FORCE_STORM;
    let Some(source) = k1 else {
        return vec![("k1_alignment_costs", Ok("skipped: no K1 install".into()))];
    };
    let mut tables = Tables::new(source);
    let rules = force_rules(&mut tables);
    let base = force_costs(&mut tables)
        .get(usize::from(STORM))
        .copied()
        .unwrap_or(0);
    let cost = |good_evil: u8, cha: u8| {
        let mut sheet = Sheet {
            good_evil,
            ..Sheet::dev_jedi()
        };
        sheet.abilities[sim::combat::sheet::Ability::Charisma as usize] = cha;
        rules.cost(STORM, base, &sheet, true, 0)
    };
    let (light, charming, dark) = (cost(100, 10), cost(100, 18), cost(0, 10));
    let base = i32::from(base);
    let ok = base > 0 && light > base && (base..light).contains(&charming) && dark <= base;
    let said = format!(
        "Force Storm lists {base}; light side {light}, with 18 Charisma {charming}; dark side {dark}"
    );
    vec![("k1_alignment_costs", if ok { Ok(said) } else { Err(said) })]
}

/// The JA-skeleton rule's probes (`kjk sim probes --only creature_blades`,
/// `on_ja`), on the installs this machine has: a Gamorrean (K1's
/// `c_gammorean`, an axe in hand; TSL's `g_gammorean01`, nothing) holds a
/// blade and keeps its strike; a Jawa (`c_jawa`) has no strike and nothing
/// in hand (its fists); a kath hound (its own bones) strikes with nothing
/// in hand. The facts list every creature model template on JA's skeleton
/// with an empty weapon slot: which hold the creature blade, which punch
/// (K1's Taris Gamorreans are the modules' own: `kjk combat roster`).
pub fn blade_probes(
    k1: Option<&dyn Source>,
    tsl: Option<&dyn Source>,
) -> Vec<(&'static str, Result<String, String>)> {
    use sim::combat::sheet::Delivery;
    // How a template fights: (a blade in its right hand, a strike), and
    // whether it is a creature model on JA's skeleton with an empty weapon
    // slot.
    let held = |source: &dyn Source, template: &str| {
        let mut tables = Tables::new(source);
        let object = creature_template(&mut tables, template)?;
        let empty = (object.inventory.iter()).all(|item| item.slot != Some(slots::RIGHT_WEAPON));
        let utc = Gff::parse(&source.read(template, ResType::UTC)?).ok()?;
        let row = utc
            .root
            .int("Appearance_Type")
            .and_then(|row| usize::try_from(row).ok());
        let on_ja = empty && row.is_some_and(|row| ja_model(&mut tables, row).is_some());
        let blade =
            object.sheet?.weapons[0].is_some_and(|weapon| weapon.delivery == Delivery::Melee);
        Some(((blade, object.strike.is_some()), on_ja))
    };
    let case = |name, game: &str, source: Option<&dyn Source>, cases: &[(&str, (bool, bool))]| {
        let Some(source) = source else {
            return (name, Ok(format!("skipped: no {game} install")));
        };
        let found: Vec<_> = cases
            .iter()
            .map(|(template, _)| held(source, template).map(|(fights, _)| fights))
            .collect();
        let ok = cases
            .iter()
            .zip(&found)
            .all(|((_, wanted), found)| *found == Some(*wanted));
        let mut names = source.names(ResType::UTC);
        names.sort();
        let (blades, fists): (Vec<_>, Vec<_>) = names
            .into_iter()
            .filter_map(|name| {
                let ((blade, _), on_ja) = held(source, &name)?;
                on_ja.then_some((name, blade))
            })
            .partition(|(_, blade)| *blade);
        let names =
            |list: Vec<(String, bool)>| list.into_iter().map(|(name, _)| name).collect::<Vec<_>>();
        let detail = format!(
            "(blade, strike) {cases:?}: {found:?}; on JA's skeleton, empty-handed: a blade {:?}, fists {:?}",
            names(blades),
            names(fists)
        );
        (name, if ok { Ok(detail) } else { Err(detail) })
    };
    vec![
        case(
            "k1_gamorreans_hold_blades",
            "K1",
            k1,
            &[
                ("c_gammorean", (true, true)),
                ("c_jawa", (false, false)),
                ("c_khounda", (false, true)),
            ],
        ),
        case(
            "tsl_gamorreans_hold_blades",
            "TSL",
            tsl,
            &[("g_gammorean01", (true, true)), ("c_jawa", (false, false))],
        ),
    ]
}

/// The creature templates the party and scripts may make: every UTC the
/// install lists, and those `named`.
pub(crate) fn creature_catalog<'a>(
    tables: &mut Tables,
    named: impl IntoIterator<Item = &'a str>,
) -> BTreeMap<String, Arc<ObjectData>> {
    let mut names = tables.source.names(ResType::UTC);
    names.extend(named.into_iter().map(str::to_string));
    names.sort();
    names.dedup();
    names
        .into_iter()
        .filter_map(|name| Some((name.clone(), Arc::new(creature_template(tables, &name)?))))
        .collect()
}

/// A creature made from its template alone (`SpawnAvailableNPC`,
/// `CreateObject`): its tag and event scripts from the UTC, its facts as a
/// module's creature's; `None` when the template does not read.
pub(crate) fn creature_template(tables: &mut Tables, template: &str) -> Option<ObjectData> {
    let utc = Gff::parse(&tables.source.read(template, ResType::UTC)?).ok()?;
    let mut object = ObjectData {
        kind: ObjectKind::Creature,
        tag: utc.root.resref("Tag").unwrap_or_else(String::new),
        cased_tag: cased(utc.root.bytes("Tag").unwrap_or(&[])),
        placed_tag: String::new(),
        template: template.to_string(),
        position: [0.0; 3],
        yaw: 0.0,
        link: None,
        geometry: Vec::new(),
        use_points: Vec::new(),
        transitions: Vec::new(),
        drawn: Default::default(),
        opens: Opens::Never,
        state: 0,
        ways: sim::module::Ways::One,
        open_ms: 0,
        scripts: asset_odyssey::module::scripts(&utc.root),
        sheet: None,
        senses: None,
        classes: Vec::new(),
        gender: 0,
        subrace: 0,
        personal_space: 0.0,
        strike: None,
        challenge: 0.0,
        multiplier_set: 0,
        name: String::new(),
        inventory: Vec::new(),
        container: false,
        useable: false,
        store: None,
        lock: None,
        hit_points: None,
        toughness: sim::module::Toughness::default(),
        faction: 0,
        body: None,
        map_note: None,
        trap: None,
        conversation: utc.root.resref("Conversation").unwrap_or_else(String::new),
        interruptable: true,
        not_reorienting: false,
        will_not_render: false,
        portrait: None,
        pitch_variation: 0.0,
        encounter: None,
        spared_locks: Vec::new(),
    };
    creature(tables, &utc.root, &mut object);
    Some(object)
}

/// The install's placeable template `template` (`placeable_template`),
/// for a stage that makes one of its own (the Debug Mode map's terminal).
pub fn placeable_facts(source: &dyn Source, template: &str) -> Option<ObjectData> {
    placeable_template(&mut Tables::new(source), template)
}

/// A placeable's facts from its UTP alone, as a script makes one
/// (`CreateObject`): its tag, name, scripts, conversation, look, whether it
/// holds items (and those), is used, and its lock. Its place is the
/// script's.
pub(crate) fn placeable_template(tables: &mut Tables, template: &str) -> Option<ObjectData> {
    let utp = Gff::parse(&tables.source.read(template, ResType::UTP)?).ok()?;
    let root = &utp.root;
    let held = asset_odyssey::module::Lock::read(&[root]);
    let locked = root.int("Locked").is_some_and(|locked| locked != 0);
    let talk = tables.source.talk();
    let tsl = tables.tsl();
    let model = placeable_model(tables, root.int("Appearance"));
    let source = tables.source;
    let bounds = tables.bounds;
    Some(ObjectData {
        kind: ObjectKind::Placeable,
        tag: root.resref("Tag").unwrap_or_else(String::new),
        cased_tag: cased(root.bytes("Tag").unwrap_or(&[])),
        placed_tag: String::new(),
        template: template.to_string(),
        position: [0.0; 3],
        yaw: 0.0,
        link: None,
        geometry: walkmesh_footprint(tables, root.int("Appearance")),
        use_points: model
            .as_deref()
            .map_or_else(Vec::new, |model| crate::doors::use_points(source, model)),
        transitions: model.as_deref().map_or_else(Vec::new, |model| {
            crate::doors::transitions_cached(source, model, bounds)
        }),
        drawn: model.as_deref().map_or_else(Default::default, |model| {
            crate::doors::drawn_boxes_cached(source, model, bounds)
        }),
        opens: if locked { Opens::Locked } else { Opens::Never },
        // The look its `AnimationState` places it in, as KOTOR's template
        // load reads it: a "Sitting" body lies dead.
        state: sim::look::placed(
            root.int("AnimationState")
                .and_then(|state| u32::try_from(state).ok())
                .unwrap_or(0),
        ),
        ways: sim::module::Ways::One,
        open_ms: 0,
        scripts: asset_odyssey::module::scripts(root),
        sheet: None,
        senses: None,
        classes: Vec::new(),
        gender: 0,
        subrace: 0,
        personal_space: 0.0,
        strike: None,
        challenge: 0.0,
        multiplier_set: 0,
        name: crate::objects::shown(&localized(root.get("LocName")), talk.as_deref()),
        inventory: crate::items::held(tables, root, true),
        container: asset_odyssey::module::container(root) == Some(true),
        useable: root.int("Useable").is_some_and(|useable| useable != 0),
        store: None,
        lock: crate::objects::lock(&held, tsl, locked),
        trap: asset_odyssey::module::TrapIr::read(&[root])
            .map(|found| crate::objects::trap(found, &held)),
        conversation: root.resref("Conversation").unwrap_or_else(String::new),
        hit_points: root.int("HP").map(|most| {
            let now = root.int("CurrentHP").unwrap_or(most);
            (
                i32::try_from(now).unwrap_or(i32::MAX),
                i32::try_from(most).unwrap_or(i32::MAX),
            )
        }),
        toughness: crate::objects::toughness(asset_odyssey::module::Toughness::read(&[root])),
        faction: root
            .int("Faction")
            .map_or(0, |faction| faction.clamp(0, 255) as u8),
        body: None,
        map_note: None,
        interruptable: true,
        not_reorienting: false,
        will_not_render: false,
        portrait: None,
        pitch_variation: 0.0,
        encounter: None,
        spared_locks: Vec::new(),
    })
}

/// A waypoint's facts from its UTW alone, as a script makes one
/// (`CreateObject`): its tag, name and map note. Its place is the script's.
pub(crate) fn waypoint_template(tables: &mut Tables, template: &str) -> Option<ObjectData> {
    let utw = Gff::parse(&tables.source.read(template, ResType::UTW)?).ok()?;
    let root = &utw.root;
    let talk = tables.source.talk();
    let shown = |label| crate::objects::shown(&localized(root.get(label)), talk.as_deref());
    let noted = root.int("HasMapNote").is_some_and(|has| has != 0);
    Some(ObjectData {
        name: shown("LocalizedName"),
        map_note: noted.then(|| sim::module::MapNote {
            text: shown("MapNote"),
            enabled: root.int("MapNoteEnabled").is_some_and(|on| on != 0),
        }),
        ..marker(ObjectKind::Waypoint, template, root)
    })
}

/// A waypoint's or a store's facts from its template's `root` before what
/// is its kind's own: its tag and template, with no body, scripts, items or
/// name.
fn marker(kind: ObjectKind, template: &str, root: &GffStruct) -> ObjectData {
    ObjectData {
        kind,
        tag: root.resref("Tag").unwrap_or_else(String::new),
        cased_tag: cased(root.bytes("Tag").unwrap_or(&[])),
        placed_tag: String::new(),
        template: template.to_string(),
        position: [0.0; 3],
        yaw: 0.0,
        link: None,
        geometry: Vec::new(),
        use_points: Vec::new(),
        opens: Opens::Never,
        state: 0,
        ways: sim::module::Ways::One,
        open_ms: 0,
        transitions: Vec::new(),
        drawn: Default::default(),
        scripts: Vec::new(),
        sheet: None,
        senses: None,
        classes: Vec::new(),
        gender: 0,
        subrace: 0,
        personal_space: 0.0,
        strike: None,
        challenge: 0.0,
        multiplier_set: 0,
        name: String::new(),
        inventory: Vec::new(),
        container: false,
        useable: false,
        store: None,
        lock: None,
        trap: None,
        conversation: String::new(),
        hit_points: None,
        toughness: sim::module::Toughness::default(),
        faction: 0,
        body: None,
        map_note: None,
        interruptable: true,
        not_reorienting: false,
        will_not_render: false,
        portrait: None,
        pitch_variation: 0.0,
        encounter: None,
        spared_locks: Vec::new(),
    }
}

/// A store's facts from its UTM alone, as a script makes one
/// (`CreateObject`): its tag, name, scripts, stock and terms. Its place is
/// the script's.
pub(crate) fn store_template(tables: &mut Tables, template: &str) -> Option<ObjectData> {
    let utm = Gff::parse(&tables.source.read(template, ResType::UTM)?).ok()?;
    let root = &utm.root;
    let talk = tables.source.talk();
    Some(ObjectData {
        scripts: asset_odyssey::module::scripts(root),
        name: crate::objects::shown(&localized(root.get("LocName")), talk.as_deref()),
        inventory: crate::items::held(tables, root, true),
        store: Some(crate::items::terms(root)),
        ..marker(ObjectKind::Store, template, root)
    })
}

/// The model `placeables.2da` names for a placeable's appearance.
fn placeable_model(tables: &mut Tables, appearance: Option<i64>) -> Option<String> {
    appearance
        .and_then(|row| usize::try_from(row).ok())
        .and_then(|row| tables.text("placeables", row, "modelname"))
        .filter(|model| !model.is_empty() && model != "****")
}

/// A placeable template's collision footprint: the cells of a grid of
/// `FOOTPRINT_CELL_M` squares over its walkmesh (`<model>.pwk`, the model
/// `placeables.2da` names by its appearance, as a placement's collision is
/// built) that its faces cover, seen from above, shrunk by a cell, each as
/// its least and greatest corners in the template's own frame (metres),
/// its height the walkmesh's; only those along the footprint's edge (no
/// body comes inside). None without a walkmesh.
fn walkmesh_footprint(tables: &mut Tables, appearance: Option<i64>) -> Vec<[f32; 3]> {
    let walkmesh = placeable_model(tables, appearance)
        .and_then(|model| {
            tables
                .source
                .read(&model.to_ascii_lowercase(), ResType::PWK)
        })
        .and_then(|bytes| fmt_odyssey::bwm::Walkmesh::parse(&bytes).ok());
    let Some(walkmesh) = walkmesh.filter(|walkmesh| !walkmesh.vertices.is_empty()) else {
        return Vec::new();
    };
    let (mut least, mut most) = ([f32::MAX; 3], [f32::MIN; 3]);
    for vertex in &walkmesh.vertices {
        for axis in 0..3 {
            least[axis] = sim::math::fmin(least[axis], vertex[axis]);
            most[axis] = sim::math::fmax(most[axis], vertex[axis]);
        }
    }
    let count = |axis: usize| {
        sim::math::fmax(((most[axis] - least[axis]) / FOOTPRINT_CELL_M).ceil(), 1.0) as usize
    };
    let (across, along) = (count(0), count(1));
    let size = |axis: usize, n: usize| (most[axis] - least[axis]) / n as f32;
    let (dx, dy) = (size(0, across), size(1, along));
    let triangles: Vec<[[f32; 2]; 3]> = walkmesh
        .faces
        .iter()
        .filter_map(|face| {
            let corner = |k: usize| {
                let v = walkmesh.vertices.get(face.vertices[k] as usize)?;
                Some([v[0], v[1]])
            };
            Some([corner(0)?, corner(1)?, corner(2)?])
        })
        .collect();
    // A cell is covered when its middle is in a face, or a face's corner in
    // it (a sliver thinner than a cell).
    let covered = |i: usize, j: usize| {
        let (x0, y0) = (least[0] + i as f32 * dx, least[1] + j as f32 * dy);
        let middle = [x0 + dx / 2.0, y0 + dy / 2.0];
        triangles.iter().any(|triangle| {
            in_triangle(triangle, middle)
                || triangle
                    .iter()
                    .any(|p| (x0..=x0 + dx).contains(&p[0]) && (y0..=y0 + dy).contains(&p[1]))
        })
    };
    let covers: Vec<Vec<bool>> = (0..across)
        .map(|i| (0..along).map(|j| covered(i, j)).collect())
        .collect();
    // KOTOR keeps a body's middle off a placeable's walkmesh; a box as
    // wide as the body would keep half a body farther off (Calo Nord's
    // fallen rubble shut the way to the Ebon Hawk): the footprint shrunk by
    // a cell, unless that leaves nothing.
    let inner = |i: usize, j: usize| {
        covers[i][j]
            && i > 0
            && j > 0
            && i + 1 < across
            && j + 1 < along
            && covers[i - 1][j]
            && covers[i + 1][j]
            && covers[i][j - 1]
            && covers[i][j + 1]
    };
    let shrunk: Vec<Vec<bool>> = (0..across)
        .map(|i| (0..along).map(|j| inner(i, j)).collect())
        .collect();
    let grid = if shrunk.iter().flatten().any(|cell| *cell) {
        shrunk
    } else {
        covers
    };
    let at = |i: isize, j: isize| {
        usize::try_from(i)
            .ok()
            .zip(usize::try_from(j).ok())
            .and_then(|(i, j)| grid.get(i)?.get(j).copied())
            .unwrap_or(false)
    };
    let mut cells = Vec::new();
    for (i, j) in (0..across).flat_map(|i| (0..along).map(move |j| (i, j))) {
        let (si, sj) = (i as isize, j as isize);
        let edge = [(-1, 0), (1, 0), (0, -1), (0, 1)]
            .iter()
            .any(|(di, dj)| !at(si + di, sj + dj));
        if grid[i][j] && edge {
            let (x0, y0) = (least[0] + i as f32 * dx, least[1] + j as f32 * dy);
            cells.push([x0, y0, least[2]]);
            cells.push([x0 + dx, y0 + dy, most[2]]);
        }
    }
    cells
}

/// The side (metres) of a placeable footprint's cells at most
/// (`walkmesh_footprint`).
const FOOTPRINT_CELL_M: f32 = 0.5;

/// Whether `point` lies in `triangle` (seen from above), edges included.
fn in_triangle(triangle: &[[f32; 2]; 3], point: [f32; 2]) -> bool {
    let side = |a: [f32; 2], b: [f32; 2]| {
        (b[0] - a[0]) * (point[1] - a[1]) - (b[1] - a[1]) * (point[0] - a[0])
    };
    let [a, b, c] = *triangle;
    let (d1, d2, d3) = (side(a, b), side(b, c), side(c, a));
    let negative = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let positive = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(negative && positive)
}

/// `repute.2da` as a square matrix: row `a` (a faction) gives how it
/// regards each faction from 1 (`hostile_1`, its first numeric column) on.
/// The table has no column for the player's own faction (row 0), so how a
/// faction regards the player is how the player regards it (the player's
/// row), and the player regards itself as friendly.
pub(crate) fn repute(tables: &mut Tables) -> Repute {
    let Some(table) = tables.table("repute") else {
        return Repute::default();
    };
    let columns: Vec<usize> = (0..table.columns.len())
        .filter(|&column| !table.columns[column].eq_ignore_ascii_case(b"label"))
        .collect();
    let count = table.cells.len();
    let value = |row: usize, faction: usize| {
        columns
            .get(faction.wrapping_sub(1))
            .and_then(|&column| table.get(row, column))
            .and_then(|cell| String::from_utf8_lossy(cell).trim().parse::<u8>().ok())
            .unwrap_or(50)
    };
    let rows = (0..count)
        .map(|a| {
            (0..count)
                .map(|b| match (a, b) {
                    (0, 0) => 100,
                    (a, 0) => value(0, a),
                    (a, b) => value(a, b),
                })
                .collect()
        })
        .collect();
    Repute { rows }
}

/// Every power's and feat's talent facts (`spells.2da`, `feat.2da`:
/// `category`, a hex code, and `maxcr`; 0 where a row has none).
pub fn talents(source: &dyn Source) -> sim::script::Talents {
    let mut tables = Tables::new(source);
    let mut table = |name: &str| {
        let rows = tables.table(name).map_or(0, |table| table.cells.len());
        (0..rows)
            .map(|row| sim::script::Talent {
                category: tables
                    .text(name, row, "category")
                    .and_then(|text| {
                        let digits = text.trim_start_matches("0x").trim_start_matches("0X");
                        u16::from_str_radix(digits, 16).ok()
                    })
                    .unwrap_or(0),
                maxcr: tables.int(name, row, "maxcr").unwrap_or(0).clamp(0, 255) as u8,
                hostile: tables.int(name, row, "hostilesetting") == Some(1),
                on_user: tables.int(name, row, "itemtargeting") == Some(1),
                reach_dm: tables
                    .text(name, row, "range")
                    .and_then(|range| {
                        ["P", "T", "S", "M", "L"]
                            .iter()
                            .position(|code| *code == range)
                    })
                    .and_then(|at| tables.float("ranges", at, "primaryrange"))
                    .map_or(0, |metres| {
                        (metres * 10.0).round().clamp(0.0, 65535.0) as u16
                    }),
                cast_ms: ["conjtime", "casttime"]
                    .iter()
                    .map(|column| tables.int(name, row, column).unwrap_or(0).max(0))
                    .sum::<i64>()
                    .clamp(0, i64::from(u16::MAX)) as u16,
                conjure_ms: tables
                    .int(name, row, "conjtime")
                    .unwrap_or(0)
                    .clamp(0, i64::from(u16::MAX)) as u16,
                cast_clips: tables.text(name, row, "castanim").map_or([0; 2], |word| {
                    use asset_odyssey::creature::{LOOPED, ONCE, cast_rows};
                    let (once, looped) = cast_rows(&word);
                    [ONCE + once, looped.map_or(0, |row| LOOPED + row)]
                }),
                shown: tables
                    .int(name, row, "name")
                    .is_some_and(|strref| strref != 0)
                    && tables.text(name, row, "iconresref").is_some(),
                innate: tables
                    .int(name, row, "innate")
                    .unwrap_or(0)
                    .clamp(0, i64::from(u8::MAX)) as u8,
                menu: if tables.int(name, row, "forcehostile").is_some() {
                    sim::script::Menu::Hostile
                } else if tables.int(name, row, "forcefriendly").is_some() {
                    sim::script::Menu::Friendly
                } else {
                    sim::script::Menu::None
                },
            })
            .collect()
    };
    let (spells, feats) = (table("spells"), table("feat"));
    let impacts = {
        let rows = tables.table("spells").map_or(0, |table| table.cells.len());
        (0..rows)
            .map(|row| {
                tables
                    .text("spells", row, "impactscript")
                    .map_or_else(String::new, |name| name.to_ascii_lowercase())
            })
            .collect()
    };
    let skill_abilities = {
        let rows = tables.table("skills").map_or(0, |table| table.cells.len());
        (0..rows)
            .map(|row| {
                tables
                    .text("skills", row, "keyability")
                    .and_then(|name| crate::classes::ability(&name))
                    .unwrap_or(u8::MAX)
            })
            .collect()
    };
    let shields = {
        let rows = tables
            .table("forceshields")
            .map_or(0, |table| table.cells.len());
        // An empty cell (a row with fewer looks) is `u16::MAX`.
        let mut cell = |row, column: &str, empty| {
            tables
                .int("forceshields", row, column)
                .map_or(empty, |n| n.clamp(0, i64::from(u16::MAX)) as u16)
        };
        (0..rows)
            .map(|row| sim::script::ShieldRow {
                types: cell(row, "damageflags", 0),
                points: cell(row, "amount", 0),
                vulnerable: cell(row, "vulnerflags", 0),
                resist: cell(row, "resistance", 0),
                looks: std::array::from_fn(|n| {
                    (
                        cell(row, &format!("appearance_{:02}", n + 1), u16::MAX),
                        cell(row, &format!("visualeffect_{:02}", n + 1), u16::MAX),
                    )
                }),
                visual: cell(row, "visualeffectdef", u16::MAX),
            })
            .collect()
    };
    let poisons = {
        let rows = tables.table("poison").map_or(0, |table| table.cells.len());
        let mut number = |row, column, most: i64| {
            tables
                .int("poison", row, column)
                .unwrap_or(0)
                .clamp(0, most)
        };
        (0..rows)
            .map(|row| {
                let [every_ms, for_ms] =
                    ["period", "duration"].map(|column| (number(row, column, 3_600) * 1000) as u32);
                sim::combat::items::Course {
                    points: number(row, "dam_hp", 255) as u8,
                    drains: [
                        "dam_str", "dam_dex", "dam_con", "dam_int", "dam_wis", "dam_chr",
                    ]
                    .map(|column| number(row, column, 255) as u8),
                    every_ms: every_ms.max(1000),
                    for_ms,
                    dc: number(row, "dc_save", 255) as u8,
                }
            })
            .collect()
    };
    sim::script::Talents {
        spells,
        feats,
        impacts,
        skill_abilities,
        shields,
        poisons,
    }
}

/// `spells.2da`'s `forcepoints` by row (0 where it has none).
fn force_costs(tables: &mut Tables) -> Vec<u16> {
    let rows = tables.table("spells").map_or(0, |table| table.cells.len());
    (0..rows)
        .map(|row| {
            tables
                .int("spells", row, "forcepoints")
                .unwrap_or(0)
                .clamp(0, i64::from(u16::MAX)) as u16
        })
        .collect()
}

/// `spells.2da`'s `forbiditemmask` and `requireitemmask` by row (hex, as
/// `0x003f`; none where a row has none), which both games' tables have.
fn force_items(tables: &mut Tables) -> Vec<(u8, u8)> {
    let rows = tables.table("spells").map_or(0, |table| table.cells.len());
    let mut mask = |row: usize, column: &str| {
        tables
            .text("spells", row, column)
            .and_then(|mask| {
                let digits = mask.trim_start_matches("0x").trim_start_matches("0X");
                u16::from_str_radix(digits, 16).ok()
            })
            .map_or(0, |mask| (mask & 0xff) as u8)
    };
    (0..rows)
        .map(|row| (mask(row, "forbiditemmask"), mask(row, "requireitemmask")))
        .collect()
}

/// The Force facts from a game's tables (`sim::module::ForceRules`, rooms
/// aside): each `spells.2da` row's side (`goodevil` `G`, `E`) and
/// `formmask` (TSL's alone; 0 in K1), and `forceadjust.2da`'s `goodcost`
/// and `evilcost` by row.
fn force_rules(tables: &mut Tables) -> sim::module::ForceRules {
    use sim::combat::sheet::Side;
    let rows = tables.table("spells").map_or(0, |table| table.cells.len());
    let sides = (0..rows)
        .map(
            |row| match tables.text("spells", row, "goodevil").as_deref() {
                Some("G" | "g") => Side::Light,
                Some("E" | "e") => Side::Dark,
                _ => Side::Neutral,
            },
        )
        .collect();
    let masks = (0..rows)
        .map(|row| {
            tables
                .text("spells", row, "formmask")
                .and_then(|mask| u8::from_str_radix(mask.trim_start_matches("0x"), 16).ok())
                .unwrap_or(0)
        })
        .collect();
    let adjust_rows = tables
        .table("forceadjust")
        .map_or(0, |table| table.cells.len());
    let adjust = (0..adjust_rows)
        .map(|row| {
            ["goodcost", "evilcost"]
                .map(|column| tables.float("forceadjust", row, column).unwrap_or(1.0))
        })
        .collect();
    sim::module::ForceRules {
        sides,
        masks,
        adjust,
        rooms: Vec::new(),
    }
}

/// `traps.2da` by row (empty where the game has none).
fn traps(tables: &mut Tables) -> Vec<sim::traps::TrapRow> {
    let rows = tables.table("traps").map_or(0, |table| table.cells.len());
    let byte = |value: Option<i64>| value.unwrap_or(0).clamp(0, 255) as u8;
    (0..rows)
        .map(|row| {
            let mut text = |column: &str| {
                tables
                    .text("traps", row, column)
                    .map_or_else(String::new, |text| text.to_ascii_lowercase())
            };
            let (label, script, kit, model, sound) = (
                text("label"),
                text("trapscript"),
                text("resref"),
                text("model"),
                text("explosionsound"),
            );
            sim::traps::TrapRow {
                label,
                script,
                set_dc: byte(tables.int("traps", row, "setdc")),
                detect_mod: byte(tables.int("traps", row, "detectdcmod")),
                disarm_mod: byte(tables.int("traps", row, "disarmdcmod")),
                name: tables
                    .int("traps", row, "trapname")
                    .and_then(|strref| u32::try_from(strref).ok())
                    .unwrap_or(u32::MAX),
                kit,
                model,
                sound,
            }
        })
        .collect()
}

/// The 2DAs encounters read: `encdifficulty.2da`'s `value` and
/// `fractionalcr.2da`'s `min`, by row (empty where the game has none).
fn encounter_tables(tables: &mut Tables) -> sim::spawner::Tables {
    let mut column = |table: &str, column: &str| {
        let rows = tables.table(table).map_or(0, |table| table.cells.len());
        (0..rows)
            .map(|row| tables.float(table, row, column).unwrap_or(0.0))
            .collect::<Vec<f32>>()
    };
    sim::spawner::Tables {
        difficulties: column("encdifficulty", "value")
            .into_iter()
            .map(|value| value as i32)
            .collect(),
        fractional: column("fractionalcr", "min"),
    }
}

/// The most letters a global's name may have in KOTOR 2's catalogue.
const GLOBAL_NAME_LETTERS: usize = 21;

/// Where a kind of global is counted in `globals`, and how many globals of
/// that kind KOTOR 2's catalogue holds. Its executable keeps 900 booleans,
/// 1000 numbers, 100 locations and 5 strings.
fn global_room(kind: Global) -> (usize, usize) {
    match kind {
        Global::Boolean => (0, 900),
        Global::Number => (1, 1000),
        Global::Location => (2, 100),
        Global::String => (3, 5),
    }
}

/// `globalcat.2da`: each declared global's kind by its lowercase name.
///
/// KOTOR 2's executable reads the table from its first row to its last. It
/// skips a row whose name has more than 21 letters, a row whose name an
/// earlier row already declared (in any case), and a row of a kind whose
/// room is full (`global_room`). So the first row of a name decides its
/// kind. A mod's table that declares a name first as a number and then
/// again as a boolean keeps the number, and scripts may set and read that
/// number. KOTOR 1's table is read without these limits, as its executable
/// has not been checked for them.
pub(crate) fn globals(tables: &mut Tables) -> BTreeMap<String, Global> {
    let tsl = tables.tsl();
    let rows = tables
        .table("globalcat")
        .map_or(0, |table| table.cells.len());
    let mut globals = BTreeMap::new();
    let mut counts = [0usize; 4];
    for row in 0..rows {
        let Some(name) = tables.text("globalcat", row, "name") else {
            continue;
        };
        let Some(kind) = tables
            .text("globalcat", row, "type")
            .and_then(|kind| Global::named(&kind))
        else {
            continue;
        };
        let name = name.to_ascii_lowercase();
        if !tsl {
            globals.insert(name, kind);
            continue;
        }
        let (count, room) = global_room(kind);
        if name.len() > GLOBAL_NAME_LETTERS || globals.contains_key(&name) || counts[count] >= room
        {
            continue;
        }
        counts[count] += 1;
        globals.insert(name, kind);
    }
    globals
}

/// The rows of `ranges.2da` the rules read by label (`PartyCombat`,
/// `TrapRadius`, `PercepRngPlayer`); K1's for any the table lacks.
fn ranges(tables: &mut Tables) -> sim::module::Ranges {
    let mut ranges = sim::module::Ranges::K1;
    let rows = tables.table("ranges").map_or(0, |table| table.cells.len());
    for row in 0..rows {
        let (Some(label), Some(metres)) = (
            tables.text("ranges", row, "label"),
            tables.float("ranges", row, "primaryrange"),
        ) else {
            continue;
        };
        if label.eq_ignore_ascii_case("PartyCombat") {
            ranges.party_combat_m = metres;
        } else if label.eq_ignore_ascii_case("TrapRadius") {
            ranges.trap_radius_m = metres;
        } else if label.eq_ignore_ascii_case("PercepRngPlayer") {
            ranges.player.sight = metres;
            if let Some(hearing) = tables.float("ranges", row, "secondaryrange") {
                ranges.player.hearing = hearing;
            }
        }
    }
    ranges
}

/// A creature's senses: its `PerceptionRange` row of `ranges.2da`.
fn senses(tables: &mut Tables, root: &GffStruct) -> Option<Senses> {
    let row = usize::try_from(root.int("PerceptionRange")?).ok()?;
    Some(Senses {
        sight: tables.float("ranges", row, "primaryrange")?,
        hearing: tables.float("ranges", row, "secondaryrange")?,
    })
}

fn sheet(tables: &mut Tables, root: &GffStruct, held: &[Held]) -> Option<Sheet> {
    let score = |label: &str| root.int(label).unwrap_or(10).clamp(0, 255) as u8;
    let abilities = ["Str", "Dex", "Con", "Int", "Wis", "Cha"].map(score);
    let (mut level, mut bab, mut saves, mut class_ac) = (0i64, 0i64, [0i64; 3], 0i64);
    let mut weapon_master_level = 0u8;
    let mut mastery = 0u8;
    let mut force_levels = [0u8; 4];
    let mut has_force = false;
    let mut powers = sim::combat::sheet::Powers::default();
    for class in root.list("ClassList") {
        let (Some(row), Some(levels)) = (class.int("Class"), class.int("ClassLevel")) else {
            continue;
        };
        let (row, levels) = (usize::try_from(row).ok()?, levels.max(0));
        level += levels;
        mastery |= sim::combat::sheet::mastery::of_classes(
            &[(row.min(255) as u8, levels.clamp(0, 255) as u8)],
            false,
        );
        if row == usize::from(sim::levels::JEDI_WEAPON_MASTER) {
            weapon_master_level = weapon_master_level.saturating_add(levels.clamp(0, 255) as u8);
        }
        let force_die = tables
            .int("classes", row, "forcedie")
            .unwrap_or(0)
            .clamp(0, 255) as u8;
        if let Some(slot) = Sheet::force_die_slot(force_die) {
            force_levels[slot] = force_levels[slot].saturating_add(levels.clamp(0, 255) as u8);
        }
        has_force |= force_die > 0;
        let cell = |tables: &mut Tables, table: &str, column: &str| {
            crate::classes::level_cell(tables, table, column, levels).unwrap_or(0)
        };
        // The class's defence bonus: its `acbonus.2da` column at its level.
        if let Some(column) = tables.text("classes", row, "armorclasscolumn") {
            class_ac += cell(tables, "acbonus", &column.to_ascii_lowercase());
        }
        if let Some(table) = tables.text("classes", row, "attackbonustable") {
            bab += cell(tables, &table, "bab");
        }
        if let Some(table) = tables.text("classes", row, "savingthrowtable") {
            for (save, column) in saves.iter_mut().zip(["fortsave", "refsave", "willsave"]) {
                *save += cell(tables, &table, column);
            }
        }
        // A template names install rows (`rules::rows`).
        for known in class.list("KnownList0") {
            if let Some(spell) = known
                .int("Spell")
                .and_then(|row| tables.canonical(rules::rows::Table::Spells, row))
            {
                powers.insert(spell);
            }
        }
    }
    let feats = root
        .list("FeatList")
        .iter()
        .filter_map(|feat| tables.canonical(rules::rows::Table::Feats, feat.int("Feat")?))
        .fold(sim::combat::sheet::Feats::default(), |rows, feat| {
            rows.with(feat)
        });
    let defence = root.int("NaturalAC").unwrap_or(0) + class_ac;
    let mut flag = 0;
    if root.int("Plot").unwrap_or(0) != 0 {
        flag |= flags::PLOT;
    }
    if root.int("Min1HP").unwrap_or(0) != 0 {
        flag |= flags::MIN_ONE_HP;
    }
    let race = root
        .int("Race")
        .map_or(races::HUMAN, |race| race.clamp(0, 255) as u8);
    if race == races::DROID {
        flag |= flags::DROID;
    }
    if tables.tsl() {
        flag |= flags::TSL;
    }
    let points = |label: &str, fallback: &str| {
        root.int(label)
            .or_else(|| root.int(fallback))
            .unwrap_or(0)
            .clamp(0, i64::from(u16::MAX)) as u16
    };
    let force_sensitive = feats.has(sim::combat::sheet::feats::FORCE_SENSITIVE);
    let max_fp = if (has_force || force_sensitive) && race != races::DROID {
        let sensitive = if force_sensitive {
            rules::feats::force_sensitive::POINTS
        } else {
            0
        };
        points("ForcePoints", "CurrentForce").saturating_add(sensitive)
    } else {
        0
    };
    // The sheet without its items, then what they add (`sim::inventory`).
    let naked = Sheet {
        abilities,
        level: level.clamp(0, 255) as u8,
        bab: bab.clamp(0, 255) as u8,
        saves: saves.map(|save| save.clamp(-128, 127) as i8),
        max_hp: points("MaxHitPoints", "HitPoints").max(1),
        max_fp,
        defence: defence.clamp(-128, 127) as i8,
        dex_cap: None,
        feats,
        powers,
        faction: root.int("FactionID").unwrap_or(0).clamp(0, 255) as u8,
        race,
        guards: Guards::default(),
        flags: flag,
        weapons: [None; 2],
        items: [None; sim::combat::items::KINDS],
        skills: {
            let mut skills = [0u8; 8];
            for (rank, skill) in skills.iter_mut().zip(root.list("SkillList")) {
                *rank = skill.int("Rank").unwrap_or(0).clamp(0, 255) as u8;
            }
            skills
        },
        gear: Default::default(),
        attack: 0,
        good_evil: root
            .int("GoodEvil")
            .map_or(sim::combat::sheet::NEUTRAL, |value| {
                value.clamp(0, 100) as u8
            }),
        // TSL's: its bonus Force points, base save bonuses and Form in use
        // (none in K1's templates).
        bonus_fp: root
            .int("BonusForcePoints")
            .unwrap_or(0)
            .clamp(-32768, 32767) as i16,
        save_bonus: ["fortbonus", "refbonus", "willbonus"]
            .map(|label| root.int(label).unwrap_or(0).clamp(-128, 127) as i8),
        form: root.int("CurrentForm").unwrap_or(0).clamp(0, 65535) as u16,
        weapon_master_level,
        mastery,
        force_levels,
        picks: Default::default(),
        bar: Default::default(),
    };
    let mut worn = Vec::new();
    let mut usable = Vec::new();
    for item in held {
        let Some(facts) = items::facts(tables, &item.template) else {
            continue;
        };
        if facts.ready(item.slot.is_some()) {
            usable.push((facts.uses_left(item.stack, facts.charges), facts.clone()));
        }
        if let Some(slot) = item.slot {
            worn.push((slot, facts));
        }
    }
    // Consumables cast a spell whose row names an impact script, as
    // `sim::script::Library::item_row` reads the row.
    let rows: BTreeMap<u16, inventory::RowUse> = usable
        .iter()
        .filter_map(|(_, facts)| facts.combat_row())
        .map(|row| {
            let at = usize::from(row);
            let data = inventory::RowUse {
                scripted: tables
                    .text("spells", at, "impactscript")
                    .is_some_and(|script| !script.is_empty()),
                on_user: tables.int("spells", at, "hostilesetting") != Some(1)
                    || tables.int("spells", at, "itemtargeting") == Some(1),
            };
            (row, data)
        })
        .collect();
    Some(Sheet {
        items: inventory::usable(
            race,
            usable.iter().map(|(uses, facts)| (*uses, facts)),
            |row| {
                rows.get(&row).copied().unwrap_or(inventory::RowUse {
                    scripted: false,
                    on_user: false,
                })
            },
            None,
        ),
        ..inventory::dress(naked, worn.iter().map(|(slot, facts)| (*slot, facts)))
    })
}
