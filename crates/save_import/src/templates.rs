//! The template behind each saved item, companion and object that a script
//! made. A save records no template names, so the import finds each in
//! kjk's install by the tag, the base item, the name and the like.

use std::collections::BTreeMap;
use std::sync::Arc;

use fmt_odyssey::ResType;
use fmt_odyssey::save::{Creature, Item};
use sim::inventory::{Catalog, ItemFacts};
use sim::module::ObjectKind;

use crate::install::{CreatureTemplate, Install, ObjectTemplate};

/// How an item's template was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    /// A template named as the item's tag, of the same base item.
    ByName,
    /// The one template whose `Tag` is the item's tag, of the same base
    /// item.
    ByTag,
    /// The best of several templates whose `Tag` is the item's tag. The
    /// others are named.
    Tie(Vec<String>),
}

/// An item's template, as a story names it, and its facts.
#[derive(Debug, Clone)]
pub struct Resolved {
    pub template: String,
    pub facts: ItemFacts,
    pub found: Found,
}

/// Templates by their lowercase `Tag`.
type ByTag = BTreeMap<String, Vec<String>>;

/// The install's item templates by tag, and the modules whose own
/// templates an import may search.
pub struct ItemIndex<'a> {
    install: &'a Install,
    by_tag: ByTag,
    /// The modules the save has visited, whose own templates are searched
    /// by tag before the rest of the install's modules.
    visited: Vec<String>,
    /// Each module's own templates, and them by tag, once read.
    own_by_tag: BTreeMap<String, (Arc<Catalog>, ByTag)>,
}

/// The templates of `catalog` by their `Tag`, lowercase.
fn by_tag(catalog: &Catalog) -> ByTag {
    let mut out = ByTag::new();
    for facts in catalog.iter() {
        out.entry(facts.tag.to_ascii_lowercase())
            .or_default()
            .push(facts.template.clone());
    }
    out
}

impl<'a> ItemIndex<'a> {
    /// The index of `install`'s templates, searching the modules in
    /// `visited` first.
    pub fn new(install: &'a Install, visited: Vec<String>) -> ItemIndex<'a> {
        ItemIndex {
            install,
            by_tag: by_tag(&install.items),
            visited,
            own_by_tag: BTreeMap::new(),
        }
    }

    /// The facts of template `template`, a resref of the shared data or a
    /// module's own (`fmt_odyssey::own_template`).
    pub fn facts(&mut self, template: &str) -> Option<ItemFacts> {
        match fmt_odyssey::module_of(template) {
            Some(module) => self.own(module).0.get(template).cloned(),
            None => self.install.items.get(template).cloned(),
        }
    }

    fn own(&mut self, module: &str) -> &(Arc<Catalog>, ByTag) {
        let install = self.install;
        self.own_by_tag
            .entry(module.to_string())
            .or_insert_with(|| {
                let catalog = install.own_items(module);
                let tags = by_tag(&catalog);
                (catalog, tags)
            })
    }

    /// The template of `item`, as the plan's order finds it. `None` when
    /// no template of the install fits.
    pub fn resolve(&mut self, item: &Item) -> Option<Resolved> {
        let tag = item.tag.to_ascii_lowercase();
        let base = u16::try_from(item.base_item).ok()?;
        let same_base = |facts: &ItemFacts| facts.base_item == base;
        // 1. A template named as the tag, of the shared data or else of the
        // one module that holds it.
        if let Some(facts) = self
            .install
            .items
            .get(&tag)
            .filter(|facts| same_base(facts))
        {
            return Some(Resolved {
                template: tag,
                facts: facts.clone(),
                found: Found::ByName,
            });
        }
        if let Some(module) = self.install.owners(ResType::UTI).get(&tag).cloned() {
            let own = fmt_odyssey::own_template(&tag, &module);
            if let Some(facts) = self
                .own(&module)
                .0
                .get(&own)
                .filter(|facts| same_base(facts))
            {
                return Some(Resolved {
                    template: own,
                    facts: facts.clone(),
                    found: Found::ByName,
                });
            }
        }
        // 2. Templates whose `Tag` is the item's: the shared data's, then
        // the visited modules' own, then every other module's own.
        let mut candidates: Vec<ItemFacts> = self
            .by_tag
            .get(&tag)
            .into_iter()
            .flatten()
            .filter_map(|template| self.install.items.get(template))
            .filter(|facts| same_base(facts))
            .cloned()
            .collect();
        if candidates.is_empty() {
            candidates = self.own_tagged(&tag, base, false);
        }
        if candidates.is_empty() {
            candidates = self.own_tagged(&tag, base, true);
        }
        // 3. Ties: the name, the properties and the cost decide, then the
        // template's name.
        let score = |facts: &ItemFacts| tie_score(item, facts);
        candidates.sort_by(|a, b| {
            score(b)
                .cmp(&score(a))
                .then_with(|| a.template.cmp(&b.template))
        });
        let mut candidates = candidates.into_iter();
        let best = candidates.next()?;
        // Several modules often hold copies of one template. A copy equal
        // to the chosen one apart from its module makes no other item.
        let unowned = |facts: &ItemFacts| ItemFacts {
            template: fmt_odyssey::resref_of(&facts.template).to_string(),
            ..facts.clone()
        };
        let chosen = unowned(&best);
        let others: Vec<String> = candidates
            .filter(|facts| unowned(facts) != chosen)
            .map(|facts| facts.template)
            .collect();
        Some(Resolved {
            template: best.template.clone(),
            facts: best,
            found: if others.is_empty() {
                Found::ByTag
            } else {
                Found::Tie(others)
            },
        })
    }

    /// The module-only templates whose `Tag` is `tag`, of base item `base`:
    /// of the visited modules, or of every other module when `all`. Each
    /// module's templates are read once and kept.
    fn own_tagged(&mut self, tag: &str, base: u16, all: bool) -> Vec<ItemFacts> {
        let modules = if all {
            self.install
                .modules()
                .into_iter()
                .filter(|module| !self.visited.contains(module))
                .collect()
        } else {
            self.visited.clone()
        };
        let mut found = Vec::new();
        for module in modules {
            let (catalog, tags) = self.own(&module);
            found.extend(
                tags.get(tag)
                    .into_iter()
                    .flatten()
                    .filter_map(|template| catalog.get(template))
                    .filter(|facts| facts.base_item == base)
                    .cloned(),
            );
        }
        found
    }
}

/// How well template `facts` fits saved item `item`: its name's string
/// reference counts most, then the number of its properties, then its cost.
fn tie_score(item: &Item, facts: &ItemFacts) -> u8 {
    let name = item.name.as_ref().map_or(u32::MAX, |name| name.strref);
    let properties = item.raw.list("PropertiesList").len();
    let cost = item
        .raw
        .int("Cost")
        .and_then(|cost| u32::try_from(cost).ok());
    4 * u8::from(name == facts.name)
        + 2 * u8::from(properties == facts.properties.len())
        + u8::from(cost == Some(facts.cost))
}

/// How a companion's template was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kin {
    /// Its tag and conversation are the creature's.
    Exact,
    /// Only its tag is the creature's. Its conversation differs.
    TagOnly,
}

/// The creature template of `creature`, a companion of the save: the
/// template, the module whose own archives hold it (none for the shared
/// data's) and how it was found. A template with the creature's
/// conversation comes first, then one with its appearance, then the
/// templates named `p_*` and those of the modules in `visited`. Scripts
/// change a companion's appearance during the story, such as Kreia's and
/// the Handmaiden's in KOTOR 2. The story keeps the saved appearance, so a
/// template of another appearance is still the companion's.
pub fn companion(
    install: &Install,
    creature: &Creature,
    visited: &[String],
) -> Option<(CreatureTemplate, Kin)> {
    let tag = creature.tag.to_ascii_lowercase();
    let conversation = creature
        .raw
        .resref("Conversation")
        .unwrap_or(String::new())
        .to_ascii_lowercase();
    let appearance = creature
        .raw
        .int("Appearance_Type")
        .and_then(|value| u16::try_from(value).ok());
    let mut candidates: Vec<CreatureTemplate> = install
        .creatures()
        .iter()
        .filter(|template| template.tag == tag)
        .cloned()
        .collect();
    let owners = install.owners(ResType::UTC);
    let mut modules: Vec<String> = visited.to_vec();
    if candidates.is_empty() {
        // A companion whose template only a module holds: that module's,
        // where the template is named as the tag, then the visited ones'.
        if let Some(module) = owners.get(&tag) {
            modules.insert(0, module.clone());
        }
        for module in &modules {
            candidates.extend(
                install
                    .own_creatures(module)
                    .iter()
                    .filter(|template| template.tag == tag)
                    .cloned(),
            );
        }
    }
    let exact = |template: &CreatureTemplate| template.conversation == conversation;
    let rank = |template: &CreatureTemplate| {
        (
            !exact(template),
            template.appearance != appearance,
            !template.template.starts_with("p_"),
            !template
                .module
                .as_ref()
                .is_some_and(|module| visited.contains(module)),
            template.module.is_some(),
            template.template.clone(),
        )
    };
    let best = candidates.into_iter().min_by_key(rank)?;
    let kin = if exact(&best) {
        Kin::Exact
    } else {
        Kin::TagOnly
    };
    Some((best, kin))
}

/// The template of `creature`, which a script made in module `module`.
/// kjk makes such a creature again from a template of the shared data or
/// of the module's own archives, so only those count. A template with the
/// creature's conversation comes first, then one with its appearance, then
/// the module's own templates.
pub fn made_creature(
    install: &Install,
    module: &str,
    creature: &Creature,
) -> Option<CreatureTemplate> {
    let tag = creature.tag.to_ascii_lowercase();
    let conversation = creature
        .raw
        .resref("Conversation")
        .unwrap_or(String::new())
        .to_ascii_lowercase();
    let appearance = creature
        .raw
        .int("Appearance_Type")
        .and_then(|value| u16::try_from(value).ok());
    let own = install.own_creatures(module);
    install
        .creatures()
        .iter()
        .chain(own.iter())
        .filter(|template| template.tag == tag)
        .min_by_key(|template| {
            (
                template.conversation != conversation,
                template.appearance != appearance,
                template.module.is_none(),
                template.template.clone(),
            )
        })
        .cloned()
}

/// The template of a placeable, store or waypoint of `kind` tagged `tag`,
/// which a script made in module `module`. Only the templates of the
/// shared data and of the module's own archives count. A placeable's
/// template of the saved `appearance` comes first, then the module's own
/// templates, then one named as the tag.
pub fn made_object(
    install: &Install,
    module: &str,
    kind: ObjectKind,
    tag: &str,
    appearance: Option<u16>,
) -> Option<String> {
    let tag = tag.to_ascii_lowercase();
    let own = install.own_objects(module);
    let rank = |template: &ObjectTemplate, owned: bool| {
        (
            template.appearance != appearance,
            !owned,
            template.template != tag,
            template.template.clone(),
        )
    };
    let shared = install.objects().iter().map(|template| (template, false));
    shared
        .chain(own.iter().map(|template| (template, true)))
        .filter(|(template, _)| template.kind == kind && template.tag == tag)
        .min_by_key(|&(template, owned)| rank(template, owned))
        .map(|(template, _)| template.template.clone())
}
