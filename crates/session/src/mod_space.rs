//! The decisions about space that the mods of a profile take part in (`[space]` in `mod.toml`,
//! `mod_abi::providers`).

use std::collections::BTreeMap;

use record::SpaceSections;
use sim_core::InternId;
use space_api::UniverseCatalog;
use vehicle_api::VehicleCatalog;

#[cfg(feature = "wasm-mods")]
pub(crate) use deciders::add;

/// What the mods of a profile declare for space, by their `sim_mod_index`.
#[derive(Clone, Debug, Default)]
pub struct Space(pub BTreeMap<u32, SpaceSections>);

impl Space {
    pub(crate) fn add(&mut self, manifest: &record::ModManifest, load_index: u32) {
        if !manifest.space.is_empty() {
            self.0.insert(load_index, manifest.space.clone());
        }
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Adds everything here to the profile's digest.
    pub(crate) fn hash(&self, hasher: &mut blake3::Hasher) {
        let mut line = |parts: &[&str]| {
            for part in parts {
                hasher.update(&(part.len() as u64).to_le_bytes());
                hasher.update(part.as_bytes());
            }
        };
        for (index, sections) in &self.0 {
            let index = &index.to_string();
            if sections.flight {
                line(&["flight", index]);
            }
            for (name, own) in sections.providers() {
                let how = format!("{:?} {:?}", own.way, own.reach.to_bits());
                line(&[name, index, &how, &own.claims.len().to_string()]);
                own.claims.iter().for_each(|claim| line(&[claim]));
            }
            for own in &sections.generators {
                let versions = format!("{:?}", own.versions);
                line(&["generator", index, &own.name, &versions]);
            }
        }
    }
}

/// The claims in `sections` that name a record that does not exist, each with a sentence for the
/// person who wrote the mod.
pub fn loose_claims(
    sections: &SpaceSections,
    vehicles: &VehicleCatalog,
    universe: &UniverseCatalog,
) -> Vec<String> {
    let is_there = |name: &str| {
        let id = InternId::of(name);
        universe.system(id).is_some()
            || universe.place(id).is_some()
            || universe.lane(id).is_some()
            || universe.good(id).is_some()
            || universe.markets().any(|market| market.id == id)
            || universe.traffic_of(id).is_some()
            || vehicles.vehicle(id).is_some()
            || vehicles.encounter(id).is_some()
    };
    (sections.providers())
        .flat_map(|(name, own)| own.claims.iter().map(move |claim| (name, claim)))
        .filter(|(_, claim)| !is_there(claim))
        .map(|(name, claim)| {
            format!(
                "mod.toml `[space.{name}].claims` has `{claim}`, and there is no such record. The mod decides nothing about it"
            )
        })
        .collect()
}

#[cfg(feature = "wasm-mods")]
mod deciders {
    use std::sync::Arc;

    use mod_abi::campaign::name_number;
    use mod_abi::interop::method;
    use mod_abi::providers::{
        self as abi, Deal as DealAnswer, DetailRow, GoodRow, GroupRow, LookRow, MOST_GROUPS,
        PlaceRow, SectorCtx, ShelfRow, TraderCtx, TravelRow, VisitCtx, Way, detail_state,
        look_state, refusal, side, travel, visited,
    };
    use mod_abi::vehicle::contact_level;
    use mod_abi::{NO_ID, campaign};
    use record::{ProviderSection, SpaceSections, SpaceWay};
    use sim_core::InternId;
    use sim_world::contacts::ContactLevel;
    use space_api::records::{SYSTEM, schemas};
    use space_api::{
        Deal, EconomyChange, EncounterChange, GeneratedRecord, GoodAsk, Groups, Refusal, Shelf,
        SystemGenerator, Trader, TravelAnswer, TravelAsk, TravelChange, TravelQuestion, Visit,
        sector_of,
    };
    use vehicle_api::records::{EncounterGroup, EncounterSide};
    use vehicle_api::{
        DetailChange, DetailLook, Provided, Reading, SensorChange, SensorLook, VehicleCatalog,
        check_groups,
    };
    use wasm_host::{GuestPool, MOST_ROWS_OF_TRADER};

    use crate::mod_hooks::WasmMod;
    use crate::mod_plugins::{Plugins, kept};

    // A module cuts the galaxy into the same sectors as the engine, and it knows records by the
    // same numbers.
    const _: () = {
        assert!(abi::LIGHT_YEAR_KM == space_api::LIGHT_YEAR_KM);
        assert!(abi::SECTOR_KM == space_api::SECTOR_KM);
        assert!(name_number("kjk") == InternId::of("kjk").0);
    };

    /// Adds what `sections` of the mod `wasm` declares. Its guests are `guests`.
    pub(crate) fn add(
        all: &mut Plugins,
        wasm: &WasmMod,
        sections: &SpaceSections,
        guests: &Arc<GuestPool>,
    ) -> Result<(), String> {
        let hooks = &wasm.section.hooks;
        let has = |export: &str| hooks.iter().any(|(hook, _)| hook == export);
        if let Some(own) = &sections.sensors {
            let does = ModSensors {
                reach: own.reach,
                guests: Arc::clone(guests),
            };
            let change: Provided<dyn SensorChange> = provided(wasm, own, Arc::new(does));
            (all.vehicles.add_sensor_change(change)).map_err(|error| error.to_string())?;
        }
        if let Some(own) = &sections.detail {
            let change: Provided<dyn DetailChange> =
                provided(wasm, own, Arc::new(ModDetail(Arc::clone(guests))));
            (all.vehicles.add_detail_change(change)).map_err(|error| error.to_string())?;
        }
        if let Some(own) = &sections.travel {
            let change: Provided<dyn TravelChange> =
                provided(wasm, own, Arc::new(ModTravel(Arc::clone(guests))));
            (all.space.travels.add_change(change)).map_err(|error| error.to_string())?;
        }
        if let Some(own) = &sections.economy {
            let does = ModEconomy {
                has_prices: has(abi::EXPORT_SPACE_PRICES),
                has_trade: has(abi::EXPORT_SPACE_TRADE),
                guests: Arc::clone(guests),
            };
            let change: Provided<dyn EconomyChange> = provided(wasm, own, Arc::new(does));
            (all.space.economies.add_change(change)).map_err(|error| error.to_string())?;
        }
        if let Some(own) = &sections.encounters {
            let change: Provided<dyn EncounterChange> =
                provided(wasm, own, Arc::new(ModEncounters(Arc::clone(guests))));
            (all.space.encounters.add_change(change)).map_err(|error| error.to_string())?;
        }
        for own in &sections.generators {
            for version in &own.versions {
                let generator = ModGenerator {
                    id: kept(&format!("{}:{}", wasm.id, own.name)),
                    owner: wasm.id.clone(),
                    number: method(&own.name),
                    version: *version,
                    guests: Arc::clone(guests),
                };
                (all.space.generators.add(Arc::new(generator)))
                    .map_err(|error| error.to_string())?;
            }
        }
        Ok(())
    }

    fn provided<T: ?Sized>(wasm: &WasmMod, own: &ProviderSection, does: Arc<T>) -> Provided<T> {
        let claims = own.claims.iter().map(|claim| InternId::of(claim));
        Provided {
            by: wasm.id.clone(),
            mod_index: Some(wasm.load_index),
            way: match own.way {
                SpaceWay::Replace => vehicle_api::Way::Replace,
                SpaceWay::Claim => vehicle_api::Way::Claim(claims.collect()),
                SpaceWay::Modify => vehicle_api::Way::Modify,
            },
            does,
        }
    }

    /// The bits of `states` that are true.
    fn bits(states: &[(u32, bool)]) -> u32 {
        let on = states.iter().filter(|(_, is_so)| *is_so);
        on.fold(0, |bits, (bit, _)| bits | bit)
    }

    /// `kjk_space_sensors`.
    struct ModSensors {
        reach: f32,
        guests: Arc<GuestPool>,
    }

    fn number_of(level: ContactLevel) -> u32 {
        match level {
            ContactLevel::Detected => contact_level::DETECTED,
            ContactLevel::Identified => contact_level::IDENTIFIED,
            ContactLevel::Scanned => contact_level::SCANNED,
        }
    }

    impl SensorChange for ModSensors {
        fn reach(&self) -> f32 {
            self.reach
        }

        fn change(
            &self,
            looks: &[SensorLook<'_>],
            found: &mut [Option<Reading>],
            most: usize,
        ) -> usize {
            let mut asked: Vec<usize> = (0..looks.len()).collect();
            if asked.len() > most {
                asked.sort_by(|a, b| {
                    let [a_look, b_look] = [a, b].map(|nth| &looks[*nth]);
                    (b_look.has_player.cmp(&a_look.has_player))
                        .then(a_look.far_m.total_cmp(&b_look.far_m))
                        .then(a.cmp(b))
                });
                asked.truncate(most);
                asked.sort_unstable();
            }
            let row = |nth: &usize| {
                let look = &looks[*nth];
                let [(own, own_body), (other, other_body)] = [look.own, look.other];
                let [own_id, other_id] = look.ids.map(|id| id.0);
                let now = found[*nth];
                LookRow {
                    own_vehicle: own.id.0,
                    other_vehicle: other.id.0,
                    own: own_id,
                    other: other_id,
                    sensors_m: look.senses[0].sensors_m,
                    signature: look.senses[1].signature,
                    at: (own_body.rot.inverse()).turn_f32(other_body.pos.minus(own_body.pos)),
                    since_ms: look.since_ms,
                    level_before: look.before.map_or(0, |before| number_of(before.level)),
                    scan_before_ms: look.before.map_or(0, |before| before.scan_ms),
                    level: now.map_or(0, |now| number_of(now.level)),
                    scan_ms: now.map_or(0, |now| now.scan_ms),
                    state: bits(&[
                        (look_state::HIDDEN, look.is_hidden),
                        (look_state::PLAYER, look.has_player),
                    ]),
                    reserved: 0,
                }
            };
            let rows: Vec<LookRow> = asked.iter().map(row).collect();
            for (nth, answer) in asked.iter().zip(self.guests.sensors(&rows)) {
                let Some(answer) = answer else {
                    continue;
                };
                let level = match answer.level {
                    contact_level::DETECTED => Some(ContactLevel::Detected),
                    contact_level::IDENTIFIED => Some(ContactLevel::Identified),
                    contact_level::SCANNED => Some(ContactLevel::Scanned),
                    _ => None,
                };
                found[*nth] = level.map(|level| Reading {
                    level,
                    scan_ms: answer.scan_ms,
                });
            }
            looks.len() - asked.len()
        }
    }

    /// `kjk_space_detail`.
    struct ModDetail(Arc<GuestPool>);

    impl DetailChange for ModDetail {
        fn change(&self, crafts: &[DetailLook], ranks: &mut [f32], most: usize) -> usize {
            let mut asked: Vec<usize> = (0..crafts.len()).collect();
            if asked.len() > most {
                asked.sort_by(|a, b| {
                    let far = |nth: &usize| crafts[*nth].far_m;
                    far(a).total_cmp(&far(b)).then(a.cmp(b))
                });
                asked.truncate(most);
                asked.sort_unstable();
            }
            let row = |nth: &usize| {
                let craft = &crafts[*nth];
                DetailRow {
                    vehicle: craft.vehicle.0,
                    craft: craft.id.0,
                    far_m: craft.far_m,
                    state: bits(&[
                        (detail_state::PLAYER, craft.has_player),
                        (detail_state::TARGET, craft.is_target),
                        (detail_state::THREAT, craft.is_threat),
                    ]),
                    rank: ranks[*nth],
                }
            };
            let rows: Vec<DetailRow> = asked.iter().map(row).collect();
            for (nth, answer) in asked.iter().zip(self.0.details(&rows)) {
                ranks[*nth] = answer.unwrap_or(ranks[*nth]);
            }
            crafts.len() - asked.len()
        }
    }

    /// `kjk_space_travel`.
    struct ModTravel(Arc<GuestPool>);

    /// A refusal as a number, with the place that it is about.
    fn number_and_place(why: Option<Refusal>) -> (u32, u64) {
        match why {
            None => (refusal::NONE, 0),
            Some(Refusal::NoSuchPlace) => (refusal::NO_SUCH_PLACE, 0),
            Some(Refusal::TooClose(place)) => (refusal::TOO_CLOSE, place.0),
            Some(Refusal::TooFar(place)) => (refusal::TOO_FAR, place.0),
            Some(Refusal::NoWay) => (refusal::NO_WAY, 0),
            Some(Refusal::NoDrive) => (refusal::NO_DRIVE, 0),
            // The rules for travel do not know the landing places and the areas. Only the universe
            // refuses with these two, and it does not ask the mods then.
            Some(Refusal::NotNow | Refusal::NoRoom | Refusal::NoArea) => (refusal::NOT_NOW, 0),
        }
    }

    fn refusal_of(way: &Way) -> Result<Option<Refusal>, String> {
        let place = InternId(way.place);
        Ok(Some(match way.refusal {
            refusal::NONE => return Ok(None),
            refusal::NO_SUCH_PLACE => Refusal::NoSuchPlace,
            refusal::TOO_CLOSE => Refusal::TooClose(place),
            refusal::TOO_FAR => Refusal::TooFar(place),
            refusal::NO_WAY => Refusal::NoWay,
            refusal::NO_DRIVE => Refusal::NoDrive,
            refusal::NOT_NOW => Refusal::NotNow,
            other => {
                return Err(format!(
                    "`kjk_space_travel` answered the refusal {other}, and there are only the refusals 0 to 6"
                ));
            }
        }))
    }

    impl TravelChange for ModTravel {
        fn change(&self, ask: &TravelAsk<'_>, answer: &mut TravelAnswer) {
            let (refusal, place) = number_and_place(answer.refusal);
            let mut row = TravelRow {
                ship: ask.ship.0,
                system: ask.system.0,
                place: ask.place.0,
                place_system: ask.place_system.0,
                lane: ask.lane.0,
                near: ask.near.map_or(0, |(_, near)| near.0),
                galaxy_ms: ask.galaxy_ms,
                near_m: ask.near.map_or(0.0, |(far_m, _)| far_m),
                what: travel::JUMP,
                nth: 0,
                of: 0,
                ships: 0,
                light_years: ask.light_years,
                drive: ask.drive,
                chance: 0.0,
                reserved: 0,
                so_far: Way {
                    number: answer.number,
                    place,
                    refusal,
                    charge_ms: answer.charge_ms,
                    way_ms: answer.way_ms,
                    stages: u32::from(answer.stages),
                },
            };
            match ask.what {
                TravelQuestion::Jump => {}
                TravelQuestion::Stage { nth, of, chance } => {
                    row.what = travel::STAGE;
                    (row.nth, row.of) = (u32::from(nth), u32::from(of));
                    row.chance = chance;
                }
                TravelQuestion::Charge => row.what = travel::CHARGE,
                TravelQuestion::Cruise => row.what = travel::CRUISE,
                TravelQuestion::Arrive => row.what = travel::ARRIVE,
                TravelQuestion::Wait { ships } => {
                    row.what = travel::WAIT;
                    row.ships = u32::try_from(ships).unwrap_or(u32::MAX);
                }
                TravelQuestion::Land => row.what = travel::LAND,
                TravelQuestion::Launch => row.what = travel::LAUNCH,
            }
            let read = |way: Way| {
                let next = TravelAnswer {
                    refusal: refusal_of(&way)?,
                    charge_ms: way.charge_ms,
                    way_ms: way.way_ms,
                    stages: u8::try_from(way.stages).unwrap_or(u8::MAX),
                    number: way.number,
                };
                match next.is_sound(ask.what) {
                    true => Ok(next),
                    false => Err(format!(
                        "`kjk_space_travel` gave an answer that is not possible to the question {:?}: {way:?}",
                        ask.what
                    )),
                }
            };
            if let Some(next) = self.0.way(&row, read) {
                *answer = next;
            }
        }
    }

    /// `kjk_space_prices` and `kjk_space_trade`.
    struct ModEconomy {
        has_prices: bool,
        has_trade: bool,
        guests: Arc<GuestPool>,
    }

    fn shelf_row(shelf: &Shelf) -> ShelfRow {
        ShelfRow {
            good: shelf.good.0,
            stock: shelf.stock,
            most: shelf.most as u32,
            price: shelf.price,
        }
    }

    impl EconomyChange for ModEconomy {
        fn prices(&self, goods: &[GoodAsk], prices: &mut [u32]) {
            if !self.has_prices {
                return;
            }
            let rows: Vec<GoodRow> = (goods.iter().zip(&*prices))
                .map(|(good, so_far)| GoodRow {
                    market: good.market.0,
                    place: good.at.0,
                    system: good.system.0,
                    good: good.shelf.good.0,
                    galaxy_ms: good.galaxy_ms,
                    cost: good.shelf.price,
                    so_far: *so_far,
                    most: good.shelf.most,
                    per_hour: good.shelf.per_hour,
                })
                .collect();
            for (price, answer) in prices.iter_mut().zip(self.guests.goods(&rows)) {
                *price = answer.unwrap_or(*price);
            }
        }

        fn deal(&self, trader: &Trader<'_>, deal: &mut Option<Deal>) {
            if !self.has_trade || trader.here.len() > MOST_ROWS_OF_TRADER {
                return;
            }
            // The place that was chosen so far comes along in any case, and then the nearest.
            let chosen = deal.map(|deal| deal.to);
            let mut others: Vec<usize> = (0..trader.others.len()).collect();
            others.sort_by(|a, b| {
                let [a_offer, b_offer] = [a, b].map(|nth| &trader.others[*nth]);
                let is_other = [a_offer, b_offer].map(|offer| Some(offer.at) != chosen);
                (is_other[0].cmp(&is_other[1]))
                    .then(a_offer.way_s.total_cmp(&b_offer.way_s))
                    .then(a.cmp(b))
            });
            let mut left = MOST_ROWS_OF_TRADER - trader.here.len();
            others.retain(|nth| {
                let rows = 1 + trader.others[*nth].shelves.len();
                let fits = rows <= left;
                left -= if fits { rows } else { 0 };
                fits
            });
            others.sort_unstable();
            let mut shelves: Vec<ShelfRow> = trader.here.iter().map(shelf_row).collect();
            let mut places = Vec::with_capacity(others.len());
            for nth in others {
                let offer = &trader.others[nth];
                places.push(PlaceRow {
                    place: offer.at.0,
                    first: shelves.len() as u32,
                    count: offer.shelves.len() as u32,
                    way_s: offer.way_s as f32,
                    reserved: 0,
                });
                shelves.extend(offer.shelves.iter().map(shelf_row));
            }
            let so_far = deal.map_or_else(DealAnswer::default, |deal| DealAnswer {
                to: deal.to.0,
                good: deal.buys.map_or(0, |(good, _)| good.0),
                units: deal.buys.map_or(0, |(_, units)| units),
                reserved: 0,
            });
            let ctx = TraderCtx {
                work: trader.work.0,
                place: trader.at.0,
                galaxy_ms: trader.galaxy_ms,
                credits: trader.credits,
                cargo: trader.cargo.map_or(0, |(good, _)| good.0),
                cargo_units: trader.cargo.map_or(0, |(_, units)| units),
                hold: trader.hold,
                here: trader.here.len() as u32,
                places: places.len() as u32,
                shelves: shelves.len() as u32,
                stay_s: trader.stay_s as f32,
                so_far,
            };
            let read = |answer: DealAnswer| {
                if answer.to == 0 {
                    return Ok(None);
                }
                let next = Deal {
                    buys: (answer.good != 0).then_some((InternId(answer.good), answer.units)),
                    to: InternId(answer.to),
                };
                match trader.can(&next) {
                    true => Ok(Some(next)),
                    false => Err(format!(
                        "`kjk_space_trade` answered a deal that the trader cannot do: {answer:?}. The place has to be one of those in the arguments, the goods have to be here, and the units have to fit into an empty hold of {}",
                        trader.hold
                    )),
                }
            };
            if let Some(next) = self.guests.deal(&ctx, (&places, &shelves), read) {
                *deal = next;
            }
        }
    }

    /// `kjk_space_encounter`.
    struct ModEncounters(Arc<GuestPool>);

    fn group_row(own: &EncounterGroup, names: &[&String]) -> GroupRow {
        let attacks = own.attacks.as_ref();
        let attacks = attacks.and_then(|other| names.iter().position(|name| *name == other));
        GroupRow {
            ship: name_number(&own.ship),
            pilot: name_number(&own.pilot),
            formation: name_number(&own.formation),
            at: own.at_m,
            facing_deg: own.facing_deg,
            after_s: own.after_s,
            hull: own.hull,
            count: u32::from(own.count),
            side: match own.side {
                EncounterSide::Enemy => side::ENEMY,
                EncounterSide::Ally => side::ALLY,
            },
            adrift: u32::from(own.adrift),
            faction: own.faction.map_or(NO_ID, u32::from),
            attacks: attacks.map_or(NO_ID, |nth| nth as u32),
        }
    }

    /// The name of the group `nth` of a mod. The names are in the order of the numbers.
    fn group_name(nth: usize) -> String {
        format!("group_{nth:02}")
    }

    /// The groups that a mod answered, as those of a record.
    fn groups_of(rows: &[GroupRow], vehicles: &VehicleCatalog) -> Result<Groups, String> {
        let mut groups = Groups::new();
        for (nth, row) in rows.iter().enumerate() {
            let wrong =
                |why: String| format!("`kjk_space_encounter` answered a group {nth} that {why}");
            let named = |what: &str, number: u64| {
                let name = vehicles.name_of(InternId(number)).map(str::to_string);
                name.ok_or_else(|| {
                    wrong(format!(
                        "has the {what} {number:#018x}, and no record has this number"
                    ))
                })
            };
            let small = |what: &str, number: u32| {
                u8::try_from(number)
                    .map_err(|_| wrong(format!("has the {what} {number}, which is more than 255")))
            };
            let faction = (row.faction != NO_ID).then(|| small("faction", row.faction));
            let attacks = (row.attacks != NO_ID).then(|| group_name(row.attacks as usize));
            let group = EncounterGroup {
                ship: named("ship", row.ship)?,
                pilot: named("pilot", row.pilot)?,
                count: small("count", row.count)?,
                side: match row.side {
                    side::ENEMY => EncounterSide::Enemy,
                    side::ALLY => EncounterSide::Ally,
                    other => return Err(wrong(format!("has the side {other}"))),
                },
                formation: named("formation", row.formation)?,
                at_m: row.at,
                facing_deg: row.facing_deg,
                after_s: row.after_s,
                hull: row.hull,
                adrift: small("number of ships adrift", row.adrift)?,
                faction: faction.transpose()?,
                attacks,
                docked_at: None,
            };
            groups.insert(group_name(nth), group);
        }
        check_groups(&groups)
            .map_err(|why| format!("`kjk_space_encounter` answered wrong groups: {why}"))?;
        Ok(groups)
    }

    /// A mod does not hear which ships are docked in the beginning. A group that it gives back at
    /// the same place in the list and with the same ship is still docked where it was.
    fn keep_docked(next: &mut Groups, before: Option<&Groups>) {
        let before: Vec<(&String, &EncounterGroup)> = before.into_iter().flatten().collect();
        for (nth, (_, own)) in before.iter().enumerate() {
            let Some(other) = &own.docked_at else {
                continue;
            };
            let at = before.iter().position(|(name, _)| *name == other);
            let mut changed = next.clone();
            let same = changed.get_mut(&group_name(nth));
            let Some(group) = same.filter(|group| group.ship == own.ship) else {
                continue;
            };
            group.docked_at = at.map(group_name);
            if check_groups(&changed).is_ok() {
                *next = changed;
            }
        }
    }

    impl EncounterChange for ModEncounters {
        fn change(&self, visit: &Visit<'_>, groups: &mut Option<Groups>) {
            let place = visit.catalog.place(visit.poi.id);
            let known = groups.iter().flatten();
            let names: Vec<&String> = known.clone().map(|(name, _)| name).collect();
            let rows: Vec<GroupRow> = known
                .take(MOST_GROUPS)
                .map(|(_, group)| group_row(group, &names))
                .collect();
            let encounter = visit.poi.record.encounter.as_deref();
            let ctx = VisitCtx {
                place: visit.poi.id.0,
                system: place.map_or(0, |place| place.system.0),
                encounter: encounter.map_or(0, name_number),
                galaxy_ms: visit.galaxy_ms,
                seed: visit.seed,
                times: visit.times,
                groups: rows.len() as u32,
            };
            let next = self.0.visit(&ctx, &rows, |answer, rows| match answer.how {
                visited::NOBODY => Ok(Some(None)),
                visited::RECORD => {
                    let fight = visit.vehicles.encounter(InternId(answer.encounter));
                    let fight = fight.ok_or_else(|| {
                        format!(
                            "`kjk_space_encounter` answered the fight {:#018x}, and no record of the kind `encounter` has this number",
                            answer.encounter
                        )
                    })?;
                    Ok(Some(Some(fight.record.groups.clone())))
                }
                visited::GROUPS => {
                    let mut next = groups_of(&rows, visit.vehicles)?;
                    keep_docked(&mut next, groups.as_ref());
                    Ok(Some(Some(next)))
                }
                _ => Ok(None),
            });
            if let Some(next) = next.flatten() {
                *groups = next;
            }
        }
    }

    /// A version of a generator of a mod (`kjk_space_generate`).
    struct ModGenerator {
        id: &'static str,
        /// The id of the mod. The ids of all records of the generator begin with it.
        owner: String,
        number: u32,
        version: u32,
        guests: Arc<GuestPool>,
    }

    impl ModGenerator {
        /// The records in `text`, which a module wrote for `sector` of `galaxy`.
        fn read(
            &self,
            text: &str,
            galaxy: &str,
            sector: [i32; 3],
        ) -> Result<Vec<GeneratedRecord>, String> {
            if text.trim().is_empty() {
                return Ok(Vec::new());
            }
            let file = format!("the sector {sector:?} of the generator `{}`", self.id);
            let whole = format!("schema = {}\n{text}", record::RECORD_SCHEMA);
            let records = record::own_records(&self.owner, &[(&file, &whole)])?;
            let begins = format!("{}:", self.owner);
            let kinds = schemas().map(|(kind, _)| kind);
            let mut out = Vec::new();
            for (id, record) in records.iter() {
                let name = id.to_string();
                let wrong = |why: String| format!("{file} has the record `{name}`. {why}");
                if !name.starts_with(&begins) {
                    return Err(wrong(format!("Its id has to begin with `{begins}`")));
                }
                let kind = id.content_kind().unwrap_or("");
                if !kinds.contains(&kind) {
                    return Err(wrong(format!(
                        "A generator writes only records of the kinds {}",
                        kinds.join(", ")
                    )));
                }
                let fields = record.json().map_err(&wrong)?;
                if kind == SYSTEM {
                    if fields["galaxy"].as_str() != Some(galaxy) {
                        return Err(wrong(format!("Its `galaxy` has to be `{galaxy}`")));
                    }
                    let axis = |axis: usize| fields["galaxy_km"][axis].as_i64();
                    let at = [axis(0), axis(1), axis(2)];
                    let is_inside = match at {
                        [Some(x), Some(y), Some(z)] => sector_of([x, y, z]) == sector,
                        _ => false,
                    };
                    if !is_inside {
                        return Err(wrong(
                            "Its `galaxy_km` is not a place inside of the sector".to_string(),
                        ));
                    }
                }
                out.push(GeneratedRecord { id: name, fields });
            }
            Ok(out)
        }
    }

    impl SystemGenerator for ModGenerator {
        fn id(&self) -> &'static str {
            self.id
        }

        fn version(&self) -> u32 {
            self.version
        }

        fn sector(&self, galaxy: &str, seed: u32, sector: [i32; 3]) -> Vec<GeneratedRecord> {
            let ctx = SectorCtx {
                galaxy: campaign::name_number(galaxy),
                generator: self.number,
                version: self.version,
                seed,
                sector,
                cursor: [0; 16],
            };
            let read = |text: &str| self.read(text, galaxy, sector);
            self.guests.sector(ctx, read).unwrap_or_else(Vec::new)
        }
    }
}
