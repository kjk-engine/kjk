//! What people have in the star systems of a generator.
//!
//! A generator makes stars, planets and stations. The record of the galaxy says what people
//! have there ([`SettledRecord`]): areas where ships can land, markets, and ships that fly
//! between the markets. [`settle`] writes the records of these things beside those of the
//! generator, so every generator can have them.
//!
//! Each planet, moon and station draws for itself, and for each entry of the galaxy's record
//! anew. A new entry therefore changes nothing that is there already.

use std::collections::BTreeSet;

use record_types::{FromRecord, Value};
use sim_core::InternId;
use sim_core::rng::mix64;

use crate::catalog::kind_of;
use crate::generator::GeneratedRecord;
use crate::records::{
    BODY, GalaxyRecord, MARKET, SITE, STATION, SettledPlace, TRAFFIC, TrafficWork,
};

/// The random numbers of the shares are others than those of everything else.
const SHARES: u64 = 0x7365_7474_6c65;

/// The kind of the place that `made` describes. Stars, belts and other records are none.
fn place_of(made: &GeneratedRecord) -> Option<SettledPlace> {
    match kind_of(&made.id) {
        STATION => Some(SettledPlace::Station),
        BODY => match made.fields.get("kind")?.as_str()? {
            "planet" => Some(SettledPlace::Planet),
            "moon" => Some(SettledPlace::Moon),
            _ => None,
        },
        _ => None,
    }
}

/// The id of the record of the kind `kind` that the entry `entry` gives to the place `place`.
fn id_at(kind: &str, place: &str, entry: &str) -> String {
    let (owner, path) = place.split_once(':').unwrap_or(("", place));
    format!("{owner}:{kind}/{}__{entry}", path.replacen('/', "_", 1))
}

/// The name of the copy of an area that the generated record `site` has.
pub fn copy_at(site: InternId) -> String {
    format!("{:016x}", site.0)
}

/// Whether the record `id` is among the `share` of all places that have such a record.
fn is_drawn(id: &str, share: f32) -> bool {
    let number = mix64(InternId::of(id).0 ^ SHARES) >> 40;
    (number as f32) < share * (1_u32 << 24) as f32
}

/// Adds to `made`, which are the records that the generator wrote for the sector `sector` of
/// the galaxy `galaxy`, what the fields `fields` of the galaxy's record say. A mistake in them is
/// reported when the galaxy's record is read.
pub(crate) fn settle(
    (galaxy, fields): (&str, &Value),
    sector: [i32; 3],
    made: &mut Vec<GeneratedRecord>,
) {
    let settled = (GalaxyRecord::read(fields, "").ok()).and_then(|galaxy| galaxy.settled);
    let Some(settled) = settled else {
        return;
    };
    let entry = |kind: &str, name: &str| fields.get("settled")?.get(kind)?.get(name).cloned();
    // A generator can write markets too.
    let mut markets: BTreeSet<String> = (made.iter())
        .filter(|record| kind_of(&record.id) == MARKET)
        .filter_map(|record| Some(record.fields.get("at")?.as_str()?.to_string()))
        .collect();
    let mut new = Vec::new();
    for record in made.iter_mut() {
        let Some(place) = place_of(record) else {
            continue;
        };
        for (name, area) in &settled.areas {
            let id = id_at(SITE, &record.id, name);
            if !area.on.contains(&place) || !is_drawn(&id, area.share) {
                continue;
            }
            let site = entry("areas", name).and_then(|mut area| Some(area.get_mut("site")?.take()));
            let (Some(Value::Object(mut site)), Some(of)) = (site, record.fields.as_object_mut())
            else {
                continue;
            };
            // Each place has an area of its own, also when all of them look the same.
            site.insert("copy".into(), copy_at(InternId::of(&id)).into());
            let sites = of
                .entry("sites")
                .or_insert_with(|| Value::Array(Vec::new()));
            if let Value::Array(sites) = sites {
                sites.push(id.as_str().into());
            }
            let fields = Value::Object(site);
            new.push(GeneratedRecord { id, fields });
        }
        if markets.contains(&record.id) {
            continue;
        }
        let market = settled.markets.iter().find_map(|(name, market)| {
            let id = id_at(MARKET, &record.id, name);
            (market.on.contains(&place) && is_drawn(&id, market.share)).then_some((id, name))
        });
        let Some((id, name)) = market else {
            continue;
        };
        let goods =
            entry("markets", name).and_then(|mut market| Some(market.get_mut("goods")?.take()));
        let mut fields = Value::Object(Default::default());
        fields["at"] = record.id.as_str().into();
        fields["goods"] = goods.unwrap_or(Value::Null);
        new.push(GeneratedRecord { id, fields });
        markets.insert(record.id.clone());
    }
    made.extend(new);
    let (owner, path) = galaxy.split_once(':').unwrap_or(("", galaxy));
    let short = path.rsplit_once('/').map_or(path, |(_, name)| name);
    let [x, y, z] = sector;
    let markets: Vec<Value> = markets.into_iter().map(Value::from).collect();
    for (name, traffic) in &settled.traffic {
        let least = if traffic.does == TrafficWork::Raid {
            1
        } else {
            2
        };
        let Some(Value::Object(mut fields)) = entry("traffic", name) else {
            continue;
        };
        if markets.len() < least {
            continue;
        }
        fields.insert("places".into(), Value::Array(markets.clone()));
        made.push(GeneratedRecord {
            id: format!("{owner}:{TRAFFIC}/{short}_{x}_{y}_{z}__{name}"),
            fields: Value::Object(fields),
        });
    }
}
