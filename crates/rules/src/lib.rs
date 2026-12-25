//! The rulebook: every number the game's rules use, with what it does, in
//! one place (`data/rules/*.toml`; the format is `build.rs`'s). The sim
//! reads each as a constant (`rules::combat::damage::PACE`); the pages
//! (`docs/RULEBOOK.md` by `cargo xtask rulebook`, the wiki by `kjk rules`,
//! the game's own descriptions) read the same book, so a page can never
//! say another number than the game plays. Changing a value is changing
//! the game: edit the book, build, play.

pub mod audit;
pub mod page;
pub mod rows;
pub mod shown;
pub mod task_budget;

/// Skill points granted by a level of a class with base `base` and
/// Intelligence modifier `intelligence`.
///
/// When `whole` is true (KOTOR 2), `classes.2da` stores the per-level base, so
/// `base + intelligence` is used at every level. When `whole` is false
/// (KOTOR 1), `classes.2da` stores twice the base: at level 1
/// (`first_level`), the base is halved before adding the full Intelligence
/// modifier, then clamped and quadrupled; at later levels, `(base + intelligence)`
/// is halved before clamping.
pub fn skill_points(
    base: u8,
    intelligence: i32,
    whole: bool,
    first_level: bool,
    divisor: i32,
    least: i32,
    first_times: i32,
) -> i32 {
    let base = i32::from(base);
    let per_level = if whole {
        base + intelligence
    } else if first_level {
        base / divisor + intelligence
    } else {
        (base + intelligence) / divisor
    };
    let times = if first_level { first_times } else { 1 };
    per_level.max(least) * times
}

/// One entry of the book: a section heading the rules inside it, or a rule.
#[derive(Debug)]
pub struct Entry {
    /// Its place in the book: `chapter.section.rule`.
    pub path: &'static str,
    /// Its depth (a chapter is 0).
    pub depth: usize,
    pub title: &'static str,
    /// What it does, every value it names filled in.
    pub summary: &'static str,
    pub detail: &'static str,
    /// A rule's value as a page shows it (an array's each entry).
    pub values: &'static [&'static str],
    /// What it applies to (`spell:FORCE_POWER_FORCE_PUSH`, `kind:weapon`): the
    /// pages about those things quote it.
    pub applies: &'static [&'static str],
    pub kind: Kind,
}

#[derive(Debug)]
pub enum Kind {
    Section,
    Rule {
        /// The element's Rust type.
        ty: &'static str,
        array: bool,
        unit: &'static str,
        /// An array's entries' names.
        labels: &'static [&'static str],
        /// Where the number comes from.
        source: &'static str,
        /// Where the code applies it.
        see: &'static str,
        /// The constant the code reads.
        constant: &'static str,
    },
}

impl Entry {
    /// The rule's whole value as the games would say it (`3 seconds`,
    /// `-6 / -6 / -4 / -2`); empty for a section.
    pub fn value(&self) -> String {
        match self.kind {
            Kind::Rule { unit, .. } => self
                .values
                .iter()
                .map(|value| shown::said(value, unit))
                .collect::<Vec<_>>()
                .join(" / "),
            Kind::Section => String::new(),
        }
    }

    /// The rule's value as the book writes it, with its unit (`3000 ms`);
    /// empty for a section.
    pub fn written(&self) -> String {
        match self.kind {
            Kind::Rule { unit, .. } => shown::with_unit(&self.values.join(" / "), unit),
            Kind::Section => String::new(),
        }
    }

    pub fn is_rule(&self) -> bool {
        matches!(self.kind, Kind::Rule { .. })
    }

    /// The chapter it belongs to (its path's first word).
    pub fn chapter(&self) -> &'static str {
        self.path.split('.').next().unwrap_or(self.path)
    }
}

/// A change the rulebook makes to one cell of a game's own table
/// (`data/rules/tables/<game>/<table>.toml`): the game reads the table so
/// changed (`vfs::Resolver`).
#[derive(Debug)]
pub struct TableChange {
    /// `k1` or `tsl`.
    pub game: &'static str,
    /// The 2DA's name, lowercase (`baseitems`).
    pub table: &'static str,
    /// The row: its `label` cell (ignoring case), or its number.
    pub row: &'static str,
    pub column: &'static str,
    /// The cell's new text.
    pub value: &'static str,
    pub why: &'static str,
}

/// The tables of `game` (`k1`, `tsl`) the rulebook changes, each once.
pub fn changed_tables(game: &str) -> Vec<&'static str> {
    let mut tables: Vec<&'static str> = TABLE_CHANGES
        .iter()
        .filter(|change| change.game == game)
        .map(|change| change.table)
        .collect();
    tables.dedup();
    tables
}

/// The entry at `path`, if the book has one.
pub fn entry(path: &str) -> Option<&'static Entry> {
    BOOK.iter().find(|entry| entry.path == path)
}

/// The entries under `path` (itself first), in the book's order.
pub fn under(path: &str) -> impl Iterator<Item = &'static Entry> + '_ {
    BOOK.iter().filter(move |entry| {
        entry.path == path
            || entry
                .path
                .strip_prefix(path)
                .is_some_and(|rest| rest.starts_with('.'))
    })
}

/// The entries that apply to `tag` (`spell:FORCE_POWER_FORCE_PUSH`, matched
/// ignoring case), in the book's order.
pub fn applying(tag: &str) -> impl Iterator<Item = &'static Entry> + '_ {
    BOOK.iter().filter(move |entry| {
        entry
            .applies
            .iter()
            .any(|applies| applies.eq_ignore_ascii_case(tag))
    })
}

include!(concat!(env!("OUT_DIR"), "/book.rs"));

/// The numbers that mods define for themselves, each under
/// `mods.<mod id>.<key>` in a mod's rule file. The engine has no rule of its
/// own there. A mod's native code reads them with [`RuleBook::mod_number`].
/// The set is empty while no mod defines a number, and an empty set changes
/// no digest.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ModRules {
    /// Each number by its mod's ID, then by its key. A lookup by `&str`
    /// needs no new `String`.
    values: std::collections::BTreeMap<String, std::collections::BTreeMap<String, f64>>,
}

impl ModRules {
    pub const fn new() -> Self {
        ModRules {
            values: std::collections::BTreeMap::new(),
        }
    }

    /// The number the mod `mod_id` defines under `key`.
    #[inline]
    pub fn get(&self, mod_id: &str, key: &str) -> Option<f64> {
        self.values.get(mod_id)?.get(key).copied()
    }

    /// Every number, as (mod ID, key, value), sorted by mod ID and key.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str, f64)> {
        self.values.iter().flat_map(|(id, numbers)| {
            (numbers.iter()).map(move |(key, value)| (id.as_str(), key.as_str(), *value))
        })
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// Passes every number to `mix`, in order, for the book's edition. An
    /// empty set passes nothing, so a book without mod numbers keeps the
    /// edition it had before mods could define any.
    fn mix(&self, mix: &mut dyn FnMut(&[u8])) {
        for (id, key, value) in self.iter() {
            for text in [id, key] {
                mix(&(text.len() as u64).to_le_bytes());
                mix(text.as_bytes());
            }
            mix(&value.to_bits().to_le_bytes());
        }
    }

    /// Reads the table `mods.<id>` of a rule file, where `owner` is the ID
    /// of the mod whose file it is. Only the mod's own ID is accepted, and
    /// every entry must be a key of lower-case letters, digits and `_` with
    /// a number value. Returns how many numbers it set.
    fn apply(&mut self, mods: &toml_edit::Item, owner: Option<&str>) -> Result<usize, String> {
        let Some(owner) = owner else {
            return Err(
                "`mods.*` rules belong to mods, and only a mod's own rule files may set them"
                    .to_string(),
            );
        };
        let ids = mods
            .as_table_like()
            .ok_or("`mods` must be a table of mod IDs")?;
        let mut set = 0;
        for (id, entries) in ids.iter() {
            if id != owner {
                return Err(format!(
                    "`mods.{id}`: a mod may define rules only under its own ID, `mods.{owner}`"
                ));
            }
            let entries = entries
                .as_table_like()
                .ok_or_else(|| format!("`mods.{id}` must be a table of numbers"))?;
            for (key, item) in entries.iter() {
                let path = format!("mods.{id}.{key}");
                let named = !key.is_empty()
                    && key
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
                if !named {
                    return Err(format!(
                        "`{path}`: a key is made of lower-case letters, digits and `_`"
                    ));
                }
                let value = item
                    .as_value()
                    .ok_or_else(|| format!("`{path}` must be a number"))?;
                let number = parse_runtime::as_float(value, None, &path)?;
                (self.values.entry(id.to_string()).or_default()).insert(key.to_string(), number);
                set += 1;
            }
        }
        Ok(set)
    }
}

impl RuleBook {
    /// The number the mod `mod_id` defines under `mods.<mod_id>.<key>`, if
    /// its rule files define one.
    #[inline]
    pub fn mod_number(&self, mod_id: &str, key: &str) -> Option<f64> {
        self.mods.get(mod_id, key)
    }

    /// Returns `true` when every field in this book equals [`DEFAULTS`].
    pub fn is_default(&self) -> bool {
        self.edition() == DEFAULTS.edition()
    }

    /// Handshake digest for multiplayer compatibility checks: returns
    /// [`EDITION`] verbatim when all rules match defaults, or deterministically
    /// mixes [`EDITION`] with [`Self::edition`] when runtime overrides are active.
    pub fn handshake_edition(&self) -> u64 {
        if self.is_default() {
            return EDITION;
        }
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for word in [EDITION, self.edition()] {
            for b in word.to_le_bytes() {
                h ^= u64::from(b);
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
        }
        h
    }

    /// Applies sparse TOML overrides atomically (`chapter.section.rule = value`
    /// or `[chapter.section.rule]\nvalue = value`) after verifying type, array
    /// length, and `[min, max]` range constraints. If any override fails
    /// validation, `self` is left unchanged. It refuses the table `mods`,
    /// which only a mod's own rule file may set ([`Self::apply_mod_toml`]).
    pub fn apply_toml(&mut self, toml_src: &str) -> Result<usize, String> {
        self.apply(toml_src, None)
    }

    /// Applies the rule file of the mod `mod_id` as [`Self::apply_toml`]
    /// does. The file may also define numbers of its own under
    /// `mods.<mod_id>.<key>`, and under no other mod's ID.
    pub fn apply_mod_toml(&mut self, toml_src: &str, mod_id: &str) -> Result<usize, String> {
        self.apply(toml_src, Some(mod_id))
    }

    fn apply(&mut self, toml_src: &str, owner: Option<&str>) -> Result<usize, String> {
        let doc = toml_edit::Document::parse(toml_src)
            .map_err(|error| format!("rulebook override parse error: {error}"))?;
        let mut candidate = self.clone();
        let mut applied = 0usize;
        let mut rules = doc.as_table().clone();
        if let Some(mods) = rules.remove("mods") {
            applied += candidate.mods.apply(&mods, owner)?;
        }
        fn walk(
            book: &mut RuleBook,
            table: &toml_edit::Table,
            prefix: &str,
            applied: &mut usize,
        ) -> Result<(), String> {
            for (key, item) in table.iter() {
                let path = if prefix.is_empty() {
                    key.to_string()
                } else {
                    format!("{prefix}.{key}")
                };
                match item {
                    toml_edit::Item::Table(sub) => {
                        if let Some(toml_edit::Item::Value(val)) = sub.get("value")
                            && book.has_rule(&path)
                        {
                            for (sub_key, _) in sub.iter() {
                                if sub_key != "value" && sub_key != "why" {
                                    return Err(format!(
                                        "{path}: unexpected override key `{sub_key}`"
                                    ));
                                }
                            }
                            book.set_rule_value(&path, val)?;
                            *applied += 1;
                        } else {
                            walk(book, sub, &path, applied)?;
                        }
                    }
                    toml_edit::Item::Value(val) => {
                        if let Some(inline) = val.as_inline_table() {
                            if let Some(inner) = inline.get("value")
                                && book.has_rule(&path)
                            {
                                for (sub_key, _) in inline.iter() {
                                    if sub_key != "value" && sub_key != "why" {
                                        return Err(format!(
                                            "{path}: unexpected override key `{sub_key}`"
                                        ));
                                    }
                                }
                                book.set_rule_value(&path, inner)?;
                                *applied += 1;
                            } else {
                                return Err(format!("{path}: inline table has no known rule"));
                            }
                        } else {
                            book.set_rule_value(&path, val)?;
                            *applied += 1;
                        }
                    }
                    _ => return Err(format!("{path}: unsupported TOML item")),
                }
            }
            Ok(())
        }
        walk(&mut candidate, &rules, "", &mut applied)?;
        *self = candidate;
        Ok(applied)
    }
}

mod parse_runtime {
    use toml_edit::Value;

    pub fn as_bool(value: &Value, path: &str) -> Result<bool, String> {
        value
            .as_bool()
            .ok_or_else(|| format!("{path}: expected bool"))
    }

    pub fn as_float(value: &Value, range: Option<(f64, f64)>, path: &str) -> Result<f64, String> {
        let number = value
            .as_float()
            .or_else(|| value.as_integer().map(|i| i as f64))
            .ok_or_else(|| format!("{path}: expected number"))?;
        if !number.is_finite() {
            return Err(format!("{path}: non-finite number"));
        }
        if let Some((least, most)) = range
            && !(least..=most).contains(&number)
        {
            return Err(format!("{path}: {number} outside range [{least}, {most}]"));
        }
        Ok(number)
    }

    pub fn as_int(value: &Value, range: Option<(f64, f64)>, path: &str) -> Result<i64, String> {
        let int = value
            .as_integer()
            .ok_or_else(|| format!("{path}: expected integer"))?;
        if let Some((least, most)) = range {
            let number = int as f64;
            if !(least..=most).contains(&number) {
                return Err(format!("{path}: {number} outside range [{least}, {most}]"));
            }
        }
        Ok(int)
    }

    pub fn array<T: Copy, const N: usize>(
        value: &Value,
        path: &str,
        mut parse_one: impl FnMut(&Value, &str) -> Result<T, String>,
    ) -> Result<[T; N], String> {
        let items = value
            .as_array()
            .ok_or_else(|| format!("{path}: expected array of length {N}"))?;
        if items.len() != N {
            return Err(format!(
                "{path}: expected array of length {N}, got {}",
                items.len()
            ));
        }
        let mut parsed = Vec::with_capacity(N);
        for elem in items.iter() {
            parsed.push(parse_one(elem, path)?);
        }
        parsed
            .try_into()
            .map_err(|_| format!("{path}: array length mismatch"))
    }

    macro_rules! int_conv {
        ($name:ident, $ty:ty) => {
            #[allow(dead_code)]
            pub fn $name(raw: i64, path: &str) -> Result<$ty, String> {
                <$ty>::try_from(raw)
                    .map_err(|_| format!("{path}: {raw} does not fit `{}`", stringify!($ty)))
            }
        };
    }

    int_conv!(i64_to_i8, i8);
    int_conv!(i64_to_i16, i16);
    int_conv!(i64_to_i32, i32);
    int_conv!(i64_to_i64, i64);
    int_conv!(i64_to_isize, isize);
    int_conv!(i64_to_u8, u8);
    int_conv!(i64_to_u16, u16);
    int_conv!(i64_to_u32, u32);
    int_conv!(i64_to_u64, u64);
    int_conv!(i64_to_usize, usize);
}
