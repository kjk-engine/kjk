//! kjk: which declarations of a WESL module an edit changed, and which ones
//! each linked variant used.
//!
//! When a module is replaced, `ShaderCache::set_shader` drops only the
//! variants that used a declaration whose text changed. Their pipelines are
//! queued again. The other variants keep their module and their pipelines.
//! A shader file of 7,000 lines then costs an edit of one function only the
//! pipelines whose variant calls that function, and a module that many
//! roots import but few use costs only those few.
//!
//! The comparison is made on each declaration as wgsl_parse prints it, so
//! an edit of a comment or of spacing changes nothing. The linked WGSL text
//! is never compared, because WESL writes a variant's declarations in a
//! different order on every link.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use bevy_asset::AssetId;
use bevy_platform::collections::{HashMap, HashSet};
use wesl::Mangler;
use wesl::syntax::{
    GlobalDeclaration, GlobalDeclarationNode, ModulePath, PathOrigin, TranslationUnit,
};
use wgsl_parse::SyntaxNode;

use crate::Shader;

/// The declarations of one module's source.
pub(crate) struct ModuleDeclarations {
    /// The text of each named declaration. Declarations that share a name,
    /// such as two versions under different `@if` attributes, are joined.
    named: HashMap<String, String>,
    /// The imports, the directives and the declarations without a name
    /// (`const_assert`).
    rest: String,
}

impl ModuleDeclarations {
    /// Parses a WESL source. `None` if it does not parse.
    pub(crate) fn parse(source: &str) -> Option<Self> {
        let unit: TranslationUnit = source.parse().ok()?;
        let mut declarations = Self {
            named: HashMap::default(),
            rest: String::new(),
        };
        for import in &unit.imports {
            declarations.rest += &format!("{import}\n");
        }
        for directive in &unit.global_directives {
            declarations.rest += &format!("{directive}\n");
        }
        for declaration in &unit.global_declarations {
            declarations.add(declaration, "");
        }
        Some(declarations)
    }

    /// Adds `declaration`, which stands inside the `@if` blocks whose
    /// attributes are `outer`. The declarations of an `@if` block at module
    /// scope count one by one, each with the block's attributes.
    fn add(&mut self, declaration: &GlobalDeclarationNode, outer: &str) {
        if let GlobalDeclaration::Compound(block) = declaration.node() {
            let mut inner = String::from(outer);
            for attribute in &block.attributes {
                inner += &attribute.to_string();
                inner.push(' ');
            }
            for declaration in &block.body {
                self.add(declaration, &inner);
            }
            return;
        }
        let text = format!("{outer}{declaration}\n");
        match declaration.ident() {
            Some(ident) => self
                .named
                .entry(ident.name().clone())
                .or_default()
                .push_str(&text),
            None => self.rest += &text,
        }
    }

    /// The names of the declarations that differ between `self`, the old
    /// source, and `new`, including the ones added or removed. `None` when
    /// the change may alter what an unchanged declaration means: a change to
    /// the imports, the directives or a `const_assert`, or a new declaration
    /// whose name an old declaration mentions (it may now resolve to the new
    /// one in place of an import or a built-in function).
    pub(crate) fn changed(&self, new: &Self) -> Option<HashSet<String>> {
        if self.rest != new.rest {
            return None;
        }
        let mut changed = HashSet::default();
        for (name, text) in &self.named {
            if new.named.get(name) != Some(text) {
                changed.insert(name.clone());
            }
        }
        for name in new.named.keys() {
            if !self.named.contains_key(name) {
                if self.named.values().any(|text| mentions(text, name)) {
                    return None;
                }
                changed.insert(name.clone());
            }
        }
        Some(changed)
    }
}

/// Whether `text` holds `name` as a whole identifier.
fn mentions(text: &str, name: &str) -> bool {
    let is_ident = |c: char| c.is_alphanumeric() || c == '_';
    text.match_indices(name).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + name.len()..].chars().next();
        !before.is_some_and(is_ident) && !after.is_some_and(is_ident)
    })
}

/// The declarations one module gave a linked variant.
struct UsedNames {
    /// The module's path as WESL knew it while linking, or `None` for the
    /// variant's own root module, whose names WESL does not mangle.
    mangled_under: Option<ModulePath>,
    /// The names as they are after the link: mangled with WESL's escape
    /// mangler, the default of the options `ShaderCache` links with, except
    /// in the root.
    names: HashSet<String>,
}

/// The declarations a linked variant used, per module.
#[derive(Default)]
pub(crate) struct VariantUsage(HashMap<AssetId<Shader>, UsedNames>);

impl VariantUsage {
    /// Reads `compiled`, the link of the root module `root` at `root_path`.
    /// `ids` gives each module's shader; a module that has none, such as the
    /// virtual `constants` module, is left out. Returns the variant's
    /// dependencies apart from `root`, and its usage.
    pub(crate) fn read(
        compiled: &wesl::CompileResult,
        root: AssetId<Shader>,
        root_path: &ModulePath,
        ids: &HashMap<ModulePath, AssetId<Shader>>,
    ) -> (Vec<AssetId<Shader>>, Self) {
        let mut dependencies = Vec::new();
        for module in &compiled.modules {
            if let Some(id) = ids.get(&registered_path(&module.path))
                && *id != root
            {
                dependencies.push(*id);
            }
        }
        let mut usage = HashMap::default();
        for (path, idents) in compiled.used_items.iter() {
            let Some(id) = ids.get(&registered_path(path)).copied() else {
                continue;
            };
            let names = idents.keys().map(|ident| ident.name().clone()).collect();
            let mangled_under = (path != root_path).then(|| path.clone());
            usage.insert(
                id,
                UsedNames {
                    mangled_under,
                    names,
                },
            );
        }
        (dependencies, Self(usage))
    }

    /// Whether the variant used one of the declarations `changed` of the
    /// module of shader `id`.
    pub(crate) fn uses(&self, id: AssetId<Shader>, changed: &HashSet<String>) -> bool {
        let Some(used) = self.0.get(&id) else {
            return false;
        };
        changed.iter().any(|name| match &used.mangled_under {
            None => used.names.contains(name),
            Some(path) => used
                .names
                .contains(&wesl::mangler::EscapeMangler.mangle(path, name)),
        })
    }
}

/// The path under which a module's shader is registered: a package path
/// keeps only its last part, as `ShaderCache` registers it.
fn registered_path(path: &ModulePath) -> ModulePath {
    match &path.origin {
        PathOrigin::Package(package) if package.contains('/') => ModulePath {
            origin: PathOrigin::Package(package.rsplit('/').next().unwrap_or(package).to_string()),
            components: path.components.clone(),
        },
        _ => path.clone(),
    }
}
