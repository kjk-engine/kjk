//! A project with a galaxy of its own plays without the star systems of the games and of kjk. Its
//! galaxy says so with the field `replaces_others`.

use std::borrow::Cow;
use std::collections::BTreeSet;

use record_types::Value;

use crate::catalog::kind_of;
use crate::records::{BODY, GALAXY, LANE, MARKET, POI, PORT, STATION, SYSTEM, TRAFFIC};

/// The texts that the field `field` of a record names. It is one text or a list.
fn named<'a>(record: &'a Value, field: &str) -> impl Iterator<Item = &'a str> + use<'a> {
    let value = record.get(field);
    let list = value.and_then(Value::as_array).into_iter().flatten();
    list.chain(value).filter_map(Value::as_str)
}

/// The places and the star systems that a record cannot be without.
fn needs<'a>(kind: &str, record: &'a Value) -> Vec<&'a str> {
    let fields: &[&str] = match kind {
        BODY | STATION | POI => &["parent"],
        LANE => &["from", "to"],
        PORT => &["station"],
        MARKET => &["at"],
        TRAFFIC => &["places"],
        _ => &[],
    };
    let mut needs = Vec::new();
    for field in fields {
        needs.extend(named(record, field));
    }
    needs
}

/// The records `all` without those of the galaxies that another galaxy replaces.
///
/// When a galaxy has `replaces_others = true`, every star system that names no such galaxy is
/// left out. So are the bodies, stations, areas, ports, lanes, points of interest, markets and
/// ships that belong only to such systems. A record that needs a place of both kinds stays, and
/// the catalogue then says which place is missing. Without such a galaxy nothing changes.
pub fn without_replaced<'a>(all: &'a [(String, Value)]) -> Cow<'a, [(String, Value)]> {
    let row = |(id, record): &'a (String, Value)| (kind_of(id), id.as_str(), record);
    let rows = || all.iter().map(row);
    let replaces = |record: &Value| record.get("replaces_others") == Some(&Value::Bool(true));
    let stays: BTreeSet<&str> = rows()
        .filter(|(kind, _, record)| *kind == GALAXY && replaces(record))
        .map(|(_, id, _)| id)
        .collect();
    if stays.is_empty() {
        return Cow::Borrowed(all);
    }
    let mut gone: BTreeSet<&str> = BTreeSet::new();
    for (kind, id, record) in rows() {
        match kind {
            GALAXY if !stays.contains(id) => {
                gone.insert(id);
            }
            SYSTEM if !named(record, "galaxy").any(|galaxy| stays.contains(galaxy)) => {
                gone.insert(id);
                gone.extend(named(record, "stars"));
            }
            _ => {}
        }
    }
    // A moon goes with its planet, and a port with the station that goes with the moon.
    loop {
        let before = gone.len();
        for (kind, id, record) in rows() {
            let needs = needs(kind, record);
            if !needs.is_empty() && needs.iter().all(|place| gone.contains(place)) {
                gone.insert(id);
            }
            if matches!(kind, BODY | STATION) && gone.contains(id) {
                gone.extend(named(record, "sites"));
            }
        }
        if gone.len() == before {
            break;
        }
    }
    let left = all.iter().filter(|(id, _)| !gone.contains(id.as_str()));
    Cow::Owned(left.cloned().collect())
}
