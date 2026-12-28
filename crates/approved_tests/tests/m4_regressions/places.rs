//! Every place that the sim keeps between two ticks moves with its cell.
//!
//! The origin of a cell in space moves, and characters cross from one cell into
//! another. `sim_core::Rebase` then moves the places that a value stores. A
//! place that it forgets stays behind, by hundreds of metres. These checks read
//! the source of the sim's crates. They start at the components, the resources,
//! the snapshot and the universe, and follow the types of their fields. A place
//! is a `Vec3`, a `[f32; 3]`, a `[u32; 3]` with the bits of one, a
//! `collision::Body`, the `CraftPos` of a vehicle, or a height whose name ends
//! with `_z`.

use std::collections::{BTreeMap, BTreeSet};

use approved_tests::sim_areas::{AREAS_FILE, Areas, imports, parse_without_probes, read_tree};
use proc_macro2::{TokenStream, TokenTree};
use quote::ToTokens;
use syn::visit::{self, Visit};

const CRATES: [&str; 6] = [
    "collision",
    "combat_action",
    "combat_rtwp",
    "sim",
    "sim_core",
    "sim_world",
];
/// The types and fields that stay as they are, each with the reason.
const LIST: &str = "data/rules/not-places.txt";
/// What is kept although it is neither a component nor a resource.
const KEPT: [&str; 2] = ["Snapshot", "Universe"];
/// A box in the world. Its crate does not know `Rebase`, so what keeps one
/// moves it with `rebase_body`.
const BOX: (&str, &str) = ("crates/collision/src/bodies.rs", "Body");

type Path = Vec<String>;

/// What the type of a field says.
#[derive(Debug, Clone, Default)]
struct Mentions {
    place: bool,
    types: BTreeSet<Path>,
}

impl<'ast> Visit<'ast> for Mentions {
    fn visit_type_array(&mut self, array: &'ast syn::TypeArray) {
        let is = |name: &str| matches!(&*array.elem, syn::Type::Path(of) if of.path.is_ident(name));
        let three = array.len.to_token_stream().to_string() == "3";
        self.place |= three && (is("f32") || is("u32"));
        visit::visit_type_array(self, array);
    }

    fn visit_type_path(&mut self, of: &'ast syn::TypePath) {
        let path = of.path.segments.iter().map(|part| part.ident.to_string());
        let path: Path = path.collect();
        let is_place = |name: &String| name == "Vec3" || name == "CraftPos";
        match path.last().is_some_and(is_place) {
            true => self.place = true,
            false => _ = self.types.insert(path),
        }
        visit::visit_type_path(self, of);
    }

    // A function keeps nothing that it is called with.
    fn visit_type_trait_object(&mut self, _: &'ast syn::TypeTraitObject) {}
    fn visit_type_bare_fn(&mut self, _: &'ast syn::TypeBareFn) {}
}

/// A type, with its fields by their names. The fields of an enum's variant count
/// as one that has the variant's name.
#[derive(Debug)]
struct Type {
    krate: String,
    /// The file in the crate's `src`.
    file: String,
    name: String,
    /// Whether it is a component or a resource.
    kept: bool,
    /// Whether it is only another name for a type.
    alias: bool,
    fields: Vec<(String, Mentions)>,
}

impl Type {
    fn path(&self) -> String {
        format!("crates/{}/src/{}", self.krate, self.file)
    }
}

/// An `impl Rebase`, with every name in it.
struct Moves {
    of: Type,
    names: BTreeSet<String>,
}

/// Every name and number in `tokens`.
fn words(tokens: TokenStream, out: &mut BTreeSet<String>) {
    for token in tokens {
        match token {
            TokenTree::Group(group) => words(group.stream(), out),
            TokenTree::Punct(_) => {}
            word => _ = out.insert(word.to_string()),
        }
    }
}

/// What the check says of a `Type.field` in `file` that nothing moves.
fn stays_behind(file: &str, field: &str) -> String {
    format!("{file}: `{field}` is a place that stays. Move it with `Rebase`, or list it in {LIST}")
}

fn mentions(fields: &syn::Fields) -> Vec<(String, Mentions)> {
    let read = |(number, field): (usize, &syn::Field)| {
        let name = (field.ident.as_ref()).map_or_else(|| number.to_string(), ToString::to_string);
        let mut found = Mentions::default();
        found.visit_type(&field.ty);
        found.place |= name.ends_with("_z") && found.types.contains(&vec!["f32".to_string()]);
        (name, found)
    };
    fields.iter().enumerate().map(read).collect()
}

/// What the source of the sim declares.
#[derive(Default)]
struct Source {
    krate: String,
    file: String,
    types: Vec<Type>,
    moves: Vec<Moves>,
    /// What each file imports, by the crate and the file.
    imports: BTreeMap<(String, String), BTreeMap<String, Path>>,
}

impl<'ast> Visit<'ast> for Source {
    fn visit_item_struct(&mut self, item: &'ast syn::ItemStruct) {
        let fields = mentions(&item.fields);
        self.add(&item.ident, &item.attrs, &item.generics, fields);
    }

    fn visit_item_enum(&mut self, item: &'ast syn::ItemEnum) {
        let join = |variant: &syn::Variant| {
            let mut all = Mentions::default();
            for (_, found) in mentions(&variant.fields) {
                all.place |= found.place;
                all.types.extend(found.types);
            }
            (variant.ident.to_string(), all)
        };
        let fields = item.variants.iter().map(join).collect();
        self.add(&item.ident, &item.attrs, &item.generics, fields);
    }

    fn visit_item_type(&mut self, item: &'ast syn::ItemType) {
        let mut found = Mentions::default();
        found.visit_type(&item.ty);
        let alias = Type {
            alias: true,
            ..self.declare(&item.ident, vec![(String::new(), found)])
        };
        self.types.push(alias);
    }

    fn visit_item_use(&mut self, item: &'ast syn::ItemUse) {
        let file = (self.krate.clone(), self.file.clone());
        imports(
            &item.tree,
            Vec::new(),
            self.imports.entry(file).or_default(),
        );
    }

    fn visit_item_impl(&mut self, item: &'ast syn::ItemImpl) {
        if let (Some((_, of, _)), syn::Type::Path(on)) = (&item.trait_, &*item.self_ty)
            && of
                .segments
                .last()
                .is_some_and(|name| name.ident == "Rebase")
            && let Some(on) = on.path.get_ident()
        {
            let mut names = BTreeSet::new();
            for part in &item.items {
                words(part.to_token_stream(), &mut names);
            }
            let of = self.declare(on, Vec::new());
            self.moves.push(Moves { of, names });
        }
        visit::visit_item_impl(self, item);
    }
}

impl Source {
    fn declare(&self, name: &syn::Ident, fields: Vec<(String, Mentions)>) -> Type {
        Type {
            krate: self.krate.clone(),
            file: self.file.clone(),
            name: name.to_string(),
            kept: false,
            alias: false,
            fields,
        }
    }

    fn add(
        &mut self,
        name: &syn::Ident,
        attrs: &[syn::Attribute],
        generics: &syn::Generics,
        fields: Vec<(String, Mentions)>,
    ) {
        // Nothing can keep a type that borrows.
        if generics.lifetimes().next().is_some() {
            return;
        }
        let mut derives = BTreeSet::new();
        for attr in attrs.iter().filter(|attr| attr.path().is_ident("derive")) {
            words(attr.to_token_stream(), &mut derives);
        }
        let kept = KEPT.iter().any(|kept| name == kept)
            || ["Component", "Resource"].map(|kind| derives.contains(kind)) != [false; 2];
        let added = Type {
            kept,
            ..self.declare(name, fields)
        };
        self.types.push(added);
    }

    fn read(&mut self, krate: &str, file: &str, text: &str) {
        (self.krate, self.file) = (krate.into(), file.into());
        let parsed = parse_without_probes(text)
            .unwrap_or_else(|error| panic!("crates/{krate}/src/{file}:{error}"));
        self.visit_file(&parsed);
    }

    /// The types that `path` can mean in the file of `from`.
    fn named(&self, from: &Type, path: &[String]) -> Vec<&Type> {
        let Some((name, modules)) = path.split_last() else {
            return Vec::new();
        };
        let all = || self.types.iter().filter(|of| of.name == *name);
        let here: Vec<&Type> = (all())
            .filter(|of| modules.is_empty() && (&of.krate, &of.file) == (&from.krate, &from.file))
            .collect();
        if !here.is_empty() {
            return here;
        }
        let file = (from.krate.clone(), from.file.clone());
        let imported = (self.imports.get(&file)).and_then(|names| names.get(&path[0]));
        let full: Path = match imported {
            Some(import) => import.iter().chain(&path[1..]).cloned().collect(),
            None => path.to_vec(),
        };
        let krate = (CRATES.into_iter())
            .find(|krate| full[0] == *krate)
            .unwrap_or(&from.krate);
        let outer = ["crate", "self", "super", krate];
        let modules: Path = (full[..full.len() - 1].iter())
            .filter(|part| !outer.contains(&part.as_str()))
            .cloned()
            .collect();
        let module = modules.join("/");
        // A crate can export a type from another module than it is in, or from
        // another crate, where the module mostly has the same name.
        let in_crate = |of: &&Type| of.krate == krate;
        let same_module = |of: &&Type| !module.is_empty() && of.file.starts_with(&module);
        let in_module = |of: &&Type| in_crate(of) && same_module(of);
        let near: [&dyn Fn(&&Type) -> bool; 3] = [&in_module, &same_module, &in_crate];
        for is_near in near {
            let found: Vec<&Type> = all().filter(is_near).collect();
            if !found.is_empty() {
                return found;
            }
        }
        all().collect()
    }

    /// The names in the `rebase` of `of`, if it has one.
    fn moved(&self, of: &Type) -> Option<&BTreeSet<String>> {
        let is = |found: &Type| std::ptr::eq(found, of);
        (self.moves.iter())
            .filter(|moves| moves.of.name == of.name)
            .find(|moves| {
                let on = self.named(&moves.of, std::slice::from_ref(&moves.of.name));
                on.into_iter().any(is)
            })
            .map(|moves| &moves.names)
    }

    /// Whether a field has a place in it or something that `Rebase` moves, and
    /// the types that it is made of.
    fn look<'a>(&'a self, of: &'a Type, field: &'a Mentions) -> (bool, Vec<&'a Type>) {
        let mut place = field.place;
        let mut made_of = Vec::new();
        for path in &field.types {
            for found in self.named(of, path) {
                if found.alias && std::ptr::eq(found, of) {
                    continue;
                }
                if found.alias {
                    let (inner, more) = self.look(found, &found.fields[0].1);
                    place |= inner;
                    made_of.extend(more);
                } else if (&*found.path(), &*found.name) == BOX {
                    place = true;
                } else {
                    place |= self.moved(found).is_some();
                    made_of.push(found);
                }
            }
        }
        (place, made_of)
    }

    /// The kept places that neither `Rebase` moves nor `list` names, and the
    /// lines of `list` that are not needed.
    fn problems(&self, list: &str) -> Vec<String> {
        let mut problems = Vec::new();
        let mut unused = BTreeSet::new();
        for line in list.lines().filter(|line| !line.is_empty()) {
            let (entry, why) = line.split_once('#').unwrap_or((line, ""));
            match entry.trim().split_once(' ') {
                Some((file, name)) if !why.trim().is_empty() => {
                    unused.insert((file.to_string(), name.to_string()));
                }
                None if entry.is_empty() => {}
                _ => problems.push(format!("{LIST} needs `file Type  # why`, not `{line}`")),
            }
        }
        let listed = unused.clone();
        let mut is_listed = |of: &Type, name: &str| {
            let entry = (of.path(), name.to_string());
            unused.remove(&entry);
            listed.contains(&entry)
        };

        let mut open: Vec<&Type> = self.types.iter().filter(|of| of.kept).collect();
        let mut seen = BTreeSet::new();
        while let Some(of) = open.pop() {
            if !seen.insert((of.path(), &of.name)) || is_listed(of, &of.name) {
                continue;
            }
            let moved = self.moved(of);
            for (name, field) in &of.fields {
                let (place, made_of) = self.look(of, field);
                open.extend(made_of);
                let stays = place && moved.is_none_or(|names| !names.contains(name));
                let field = format!("{}.{name}", of.name);
                if stays && !is_listed(of, &field) {
                    problems.push(stays_behind(&of.path(), &field));
                }
            }
        }
        let unneeded = |(file, name)| format!("{LIST} does not need `{file} {name}`");
        problems.extend(unused.into_iter().map(unneeded));
        problems.sort();
        problems
    }
}

/// The components, the resources, the snapshot and the universe keep no place
/// that stays behind when an origin moves or a character crosses.
#[test]
fn kept_places_move() {
    let root = approved_tests::workspace();
    let text = |file: &str| {
        std::fs::read_to_string(root.join(file)).unwrap_or_else(|error| panic!("{file}: {error}"))
    };
    let areas = Areas::parse(&text(AREAS_FILE)).expect("the table of areas is valid");
    let mut source = Source::default();
    for krate in CRATES {
        let folder = root.join("crates").join(krate).join("src");
        let files = read_tree(&folder, |file| areas.is_probe_file(file));
        for (file, text) in files.expect("the source is readable") {
            source.read(krate, &file, &text);
        }
    }
    let kept = source.types.iter().filter(|of| of.kept).count();
    assert!(
        kept > 80 && source.moves.len() > 40,
        "found {kept} kept types"
    );
    let problems = source.problems(&text(LIST));
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}

/// The check finds each kind of forgotten place in a made-up crate, and accepts
/// what is moved or listed.
#[test]
fn forgotten_places_are_found() {
    const WORLD: &str = "\
        use crate::parts::Arm;\n\
        #[derive(Component)] struct Body { at: Vec3, arm: Arm, way: Way, speed: u8 }\n\
        #[derive(Resource)] struct Marks(Vec<[f32; 3]>);\n\
        #[derive(Resource)] struct Calls { sees: Box<dyn Fn(Vec3) -> bool>, now: fn(Vec3) }\n\
        struct Passing { at: Vec3 }\n\
        type Way = Option<Goal>;\n\
        struct Goal { jump_z: f32, bits: [u32; 3], ship: Option<CraftPos> }\n";
    const PARTS: &str = "\
        pub enum Arm { Still, Reaching { to: [f32; 3] } }\n\
        pub struct Goal(Vec3);\n";
    const MOVED: &str = "\
        use crate::parts::Arm;\n\
        use crate::world::{Body, Goal, Marks};\n\
        impl Rebase for Body { fn rebase(&mut self) { at(self.at); self.arm.rebase(); self.way.rebase() } }\n\
        impl Rebase for Arm { fn rebase(&mut self) { if let Arm::Reaching { to } = self {} } }\n\
        impl Rebase for Marks { fn rebase(&mut self) { self.0.rebase() } }\n\
        impl Rebase for Goal { fn rebase(&mut self) { self.jump_z += 1.0; self.bits.rebase(); self.ship.rebase() } }\n";
    let problems = |moved: &str, list: &str| {
        let mut source = Source::default();
        let files = [
            ("world.rs", WORLD),
            ("parts.rs", PARTS),
            ("moved.rs", moved),
        ];
        for (file, text) in files {
            source.read("sim", file, text);
        }
        source.problems(list)
    };
    assert!(problems(MOVED, "").is_empty(), "{:?}", problems(MOVED, ""));

    for (moves, instead, file, field) in [
        ("at(self.at);", "", "world.rs", "Body.at"),
        ("self.arm.rebase();", "", "world.rs", "Body.arm"),
        ("self.way.rebase()", "", "world.rs", "Body.way"),
        (
            "Arm::Reaching { to }",
            "Some(to)",
            "parts.rs",
            "Arm.Reaching",
        ),
        ("self.0", "self", "world.rs", "Marks.0"),
        ("jump_z", "x", "world.rs", "Goal.jump_z"),
        ("bits", "x", "world.rs", "Goal.bits"),
        ("self.ship", "self", "world.rs", "Goal.ship"),
    ] {
        let (file, moved) = (
            format!("crates/sim/src/{file}"),
            MOVED.replace(moves, instead),
        );
        let entry = format!("{file} {field}");
        let because = format!("{entry}  # it is no place");
        let stays = stays_behind(&file, field);
        let not_needed = format!("{LIST} does not need `{entry}`");
        let no_reason = format!("{LIST} needs `file Type  # why`, not `{entry}`");
        assert_eq!(problems(&moved, ""), [stays.as_str()]);
        assert_eq!(problems(&moved, &because), [""; 0]);
        assert_eq!(problems(&moved, &entry), [stays, no_reason]);
        assert_eq!(problems(MOVED, &because), [not_needed]);
    }
}
