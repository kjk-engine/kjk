//! What the checks in `vehicle_probes::news` and in other crates begin with.

use sim::Universe;
use sim_core::cold_cx::DeferredModEvent;
use sim_core::events::fact;

/// The events of a check, in the order in which the mods hear them.
pub struct Heard(pub Vec<DeferredModEvent>);

impl Heard {
    pub fn from(universe: &mut Universe) -> Self {
        Self(universe.take_mod_events())
    }

    pub fn of(&self, topic: &str) -> Vec<&DeferredModEvent> {
        let of = self.0.iter().filter(|event| event.topic == topic);
        of.collect()
    }

    /// The topics that begin with one of `starts`, with the facts `named` of each.
    pub fn list(&self, starts: &[&str], named: &[&str]) -> Vec<String> {
        let is_one =
            |event: &&DeferredModEvent| starts.iter().any(|start| event.topic.starts_with(start));
        (self.0.iter().filter(is_one))
            .map(|event| {
                let facts = named.iter().filter_map(|name| fact(&event.payload, name));
                let facts: Vec<&str> = facts.map(short).collect();
                format!("{} {}", event.topic, facts.join(" "))
                    .trim_end()
                    .to_string()
            })
            .collect()
    }

    /// The sum of the fact `name` of all events about `topic`.
    pub fn sum(&self, topic: &str, name: &str) -> i64 {
        let of = self.of(topic);
        of.iter().map(|event| number(event, name)).sum()
    }
}

/// The name of a record without the mod and the kind.
pub fn short(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or(name)
}

pub fn number(event: &DeferredModEvent, name: &str) -> i64 {
    let value = fact(&event.payload, name).and_then(|value| value.parse().ok());
    value.unwrap_or(0)
}
