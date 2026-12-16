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

use crate::{Shader, SourceHook};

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
    /// Parses the WESL source of the module `module`. With a hook, each
    /// function is compared by the text the hook gives for it
    /// (`SourceHook::compared`).
    pub(crate) fn parse_in(
        source: &str,
        module: Option<&str>,
        hook: Option<&dyn SourceHook>,
    ) -> Option<Self> {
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
        let mut place = Place {
            source,
            module,
            hook,
            functions: HashMap::default(),
        };
        for declaration in &unit.global_declarations {
            declarations.add(declaration, "", &mut place);
        }
        Some(declarations)
    }

    /// Adds `declaration`, which stands inside the `@if` blocks whose
    /// attributes are `outer`. The declarations of an `@if` block at module
    /// scope count one by one, each with the block's attributes.
    fn add(&mut self, declaration: &GlobalDeclarationNode, outer: &str, place: &mut Place) {
        if let GlobalDeclaration::Compound(block) = declaration.node() {
            let mut inner = String::from(outer);
            for attribute in &block.attributes {
                inner += &attribute.to_string();
                inner.push(' ');
            }
            for declaration in &block.body {
                self.add(declaration, &inner, place);
            }
            return;
        }
        let text = place.compared(declaration).map_or_else(
            || format!("{outer}{declaration}\n"),
            |masked| format!("{outer}{masked}\n"),
        );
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
    /// source, and `new`, including the ones added. `None` when the change
    /// may alter what an unchanged declaration means, or whether a variant
    /// still links: a change to the imports, the directives or a
    /// `const_assert`, a removed declaration (a module that imports it by
    /// name, without using it, would no longer link), or a new declaration
    /// whose name an old declaration mentions (it may now resolve to the new
    /// one in place of an import or a built-in function).
    pub(crate) fn changed(&self, new: &Self) -> Option<HashSet<String>> {
        if self.rest != new.rest {
            return None;
        }
        let mut changed = HashSet::default();
        for (name, text) in &self.named {
            match new.named.get(name) {
                None => return None,
                Some(new_text) if new_text != text => {
                    changed.insert(name.clone());
                }
                Some(_) => {}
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

/// Where a declaration of a module stands, for the text the hook compares
/// a function by.
struct Place<'a> {
    source: &'a str,
    module: Option<&'a str>,
    hook: Option<&'a dyn SourceHook>,
    /// How many functions of each name came before.
    functions: HashMap<String, usize>,
}

impl Place<'_> {
    /// The text the hook compares a function by, when it gives one.
    fn compared(&mut self, declaration: &GlobalDeclarationNode) -> Option<String> {
        let hook = self.hook?;
        let module = self.module?;
        let GlobalDeclaration::Function(function) = declaration.node() else {
            return None;
        };
        let count = self
            .functions
            .entry(function.ident.name().to_string())
            .or_default();
        let earlier = *count;
        *count += 1;
        hook.compared(module, self.source, declaration, earlier)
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
    /// The names as they are after the link: mangled with `mangler`,
    /// except in the root.
    names: HashSet<String>,
    /// The mangler of the options the variant was linked with.
    mangler: wesl::ManglerKind,
}

/// The declarations a linked variant used, per module.
#[derive(Default)]
pub(crate) struct VariantUsage(HashMap<AssetId<Shader>, UsedNames>);

impl VariantUsage {
    /// Reads `compiled`, the link of the root module `root` at `root_path`.
    /// `ids` gives each module's shader; a module that has none, such as the
    /// virtual `constants` module, is left out. Returns the variant's
    /// dependencies apart from `root`, and its usage. `mangler` is the one
    /// the link's options named.
    pub(crate) fn read(
        compiled: &wesl::CompileResult,
        root: AssetId<Shader>,
        root_path: &ModulePath,
        ids: &HashMap<ModulePath, AssetId<Shader>>,
        mangler: wesl::ManglerKind,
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
                    mangler,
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
        let Some(path) = &used.mangled_under else {
            return changed.iter().any(|name| used.names.contains(name));
        };
        let mangler = Box::<dyn Mangler>::from(used.mangler);
        changed
            .iter()
            .any(|name| used.names.contains(&mangler.mangle(path, name)))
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

/// A shader edit queues again only the pipelines whose linked variant used
/// a declaration that changed (`ShaderCache::set_shader`), both when the
/// edited declaration is in a module of its own and when it is in one large
/// shader file.
#[cfg(test)]
mod tests {
    use crate::{Shader, ShaderCache, ShaderCacheSource, ShaderDefVal};
    use bevy_asset::{AssetId, uuid::Uuid};

    fn cache() -> ShaderCache<String, ()> {
        ShaderCache::new((), |_, source, _| match source {
            ShaderCacheSource::Wgsl(wgsl) => Ok(wgsl),
            ShaderCacheSource::SpirV(_) => panic!("the test shaders are WESL"),
        })
    }

    fn id(n: u128) -> AssetId<Shader> {
        AssetId::Uuid {
            uuid: Uuid::from_u128(n),
        }
    }

    fn edge(on: bool) -> Vec<ShaderDefVal> {
        vec![ShaderDefVal::Bool("EDGE".into(), on)]
    }

    fn queued(mut pipelines: Vec<usize>) -> Vec<usize> {
        pipelines.sort_unstable();
        pipelines.dedup();
        pipelines
    }

    const ONE_FILE: &str = "
    @if(EDGE) fn surface() -> f32 { return edge_light(); }
    @if(!EDGE) fn surface() -> f32 { return 0.5; }
    fn edge_light() -> f32 { return 0.25; }
    fn soft_shadow() -> f32 { return 1.0; }
    @fragment
    fn fragment() -> @location(0) vec4<f32> { return vec4(surface() * soft_shadow()); }
    ";

    /// The main shader as one file: pipeline 0 links it with EDGE on,
    /// pipeline 1 with EDGE off.
    fn one_file() -> (ShaderCache<String, ()>, AssetId<Shader>) {
        let mut cache = cache();
        let main = id(1);
        cache.set_shader(main, Shader::from_wesl(ONE_FILE, "shaders/main.wesl"));
        cache.get(0, main, &edge(true)).unwrap();
        cache.get(1, main, &edge(false)).unwrap();
        (cache, main)
    }

    fn edit(
        cache: &mut ShaderCache<String, ()>,
        main: AssetId<Shader>,
        from: &str,
        to: &str,
    ) -> Vec<usize> {
        let source = ONE_FILE.replace(from, to);
        assert_ne!(source, ONE_FILE, "the edit must change the text");
        queued(cache.set_shader(main, Shader::from_wesl(source, "shaders/main.wesl")))
    }

    #[test]
    fn one_file_edit_of_a_function_queues_its_users_alone() {
        let (mut cache, main) = one_file();
        assert_eq!(
            edit(&mut cache, main, "return 0.25;", "return 0.3;"),
            vec![0],
            "only the variant with EDGE on calls edge_light"
        );

        let (mut cache, main) = one_file();
        assert_eq!(
            edit(&mut cache, main, "return 1.0;", "return 0.9;"),
            vec![0, 1],
            "both variants call soft_shadow"
        );

        let (mut cache, main) = one_file();
        assert_eq!(
            edit(&mut cache, main, "return 0.5;", "return 0.6;"),
            vec![0, 1],
            "the two versions of surface share one name, so both variants count as users"
        );
    }

    /// A hook that links `edge_light` with 0.75 in place of its 0.25, and
    /// compares it by its name alone, as if each edit of it changed only
    /// what the hook keeps out of the comparison.
    struct SameEdgeLight;

    impl crate::SourceHook for SameEdgeLight {
        fn rewrite(
            &self,
            _root: &wesl::syntax::ModulePath,
            _module: &wesl::syntax::ModulePath,
            source: &str,
            _features: &wesl::Features,
        ) -> Result<Option<alloc::sync::Arc<str>>, String> {
            Ok(source
                .contains("return 0.25;")
                .then(|| source.replace("return 0.25;", "return 0.75;").into()))
        }

        fn compared(
            &self,
            _module: &str,
            _source: &str,
            node: &wesl::syntax::GlobalDeclarationNode,
            earlier: usize,
        ) -> Option<String> {
            let wesl::syntax::GlobalDeclaration::Function(function) = node.node() else {
                return None;
            };
            (function.ident.name().to_string() == "edge_light")
                .then(|| format!("edge_light {earlier}"))
        }
    }

    #[test]
    fn a_hook_changes_the_link_and_what_an_edit_compares() {
        let mut cache = cache();
        cache.set_source_hook(alloc::sync::Arc::new(SameEdgeLight));
        let main = id(1);
        cache.set_shader(main, Shader::from_wesl(ONE_FILE, "shaders/main.wesl"));
        let linked = cache.get(0, main, &edge(true)).unwrap();
        assert!(linked.contains("0.75"), "the link takes the hook's text: {linked}");
        cache.get(1, main, &edge(false)).unwrap();
        assert_eq!(
            edit(&mut cache, main, "return 0.25;", "return 0.3;"),
            Vec::<usize>::new(),
            "the hook compares edge_light by its name, so the edit changes nothing"
        );
        assert_eq!(
            edit(&mut cache, main, "return 1.0;", "return 0.9;"),
            vec![0, 1],
            "soft_shadow is compared by its own text"
        );
    }

    #[test]
    fn one_file_edit_of_a_comment_queues_nothing() {
        let (mut cache, main) = one_file();
        assert_eq!(
            edit(
                &mut cache,
                main,
                "fn soft_shadow",
                "// The shadow of the small relief.\nfn soft_shadow"
            ),
            Vec::<usize>::new()
        );
    }

    #[test]
    fn one_file_new_function_that_an_old_one_names_queues_every_user() {
        let source = ONE_FILE.replace("return 0.5;", "return clamp(0.5, 0.0, 1.0);");
        let mut cache = cache();
        let main = id(1);
        cache.set_shader(main, Shader::from_wesl(source.clone(), "shaders/main.wesl"));
        cache.get(0, main, &edge(true)).unwrap();
        cache.get(1, main, &edge(false)).unwrap();
        let shadowed =
            format!("{source}\nfn clamp(x: f32, a: f32, b: f32) -> f32 {{ return x; }}\n");
        assert_eq!(
            queued(cache.set_shader(main, Shader::from_wesl(shadowed, "shaders/main.wesl"))),
            vec![0, 1]
        );
    }

    #[test]
    fn one_file_new_unused_function_queues_nothing() {
        let (mut cache, main) = one_file();
        assert_eq!(
            edit(
                &mut cache,
                main,
                "fn soft_shadow",
                "fn glint() -> f32 { return 0.1; }\nfn soft_shadow"
            ),
            Vec::<usize>::new()
        );
    }

    #[test]
    fn a_failed_link_is_tried_again_on_the_next_edit() {
        let (mut cache, main) = one_file();
        let broken = edit(&mut cache, main, "return 0.25;", "return 0.25 +;");
        assert_eq!(
            broken,
            vec![0, 1],
            "a source that does not parse drops every variant"
        );
        assert!(cache.get(0, main, &edge(true)).is_err());
        assert!(cache.get(1, main, &edge(false)).is_err());
        assert_eq!(
            queued(cache.set_shader(main, Shader::from_wesl(ONE_FILE, "shaders/main.wesl"))),
            vec![0, 1],
            "pipelines whose last link failed are queued again"
        );
    }

    const EDGE_MODULE: &str = "
    fn edge_light() -> f32 { return 0.25; }
    fn edge_tint() -> f32 { return 0.75; }
    ";
    const SHADOW_MODULE: &str = "fn soft_shadow() -> f32 { return 1.0; }";
    const ROOT: &str = "
    import test_pkg::edge::{edge_light, edge_tint};
    import test_pkg::shadow::soft_shadow;
    @if(EDGE) fn surface() -> f32 { return edge_light(); }
    @if(!EDGE) fn surface() -> f32 { return 0.5; }
    @fragment
    fn fragment() -> @location(0) vec4<f32> { return vec4(surface() * soft_shadow()); }
    ";

    /// The main shader split into modules: two roots each with two variants.
    /// Pipelines 0 and 2 have EDGE on, 1 and 3 do not.
    fn split() -> (ShaderCache<String, ()>, AssetId<Shader>, AssetId<Shader>) {
        let mut cache = cache();
        let (edge_id, shadow_id) = (id(10), id(11));
        cache.set_shader(
            edge_id,
            Shader::from_wesl(EDGE_MODULE, "embedded://test_pkg/edge.wesl"),
        );
        cache.set_shader(
            shadow_id,
            Shader::from_wesl(SHADOW_MODULE, "embedded://test_pkg/shadow.wesl"),
        );
        let (opaque, blend) = (id(20), id(21));
        cache.set_shader(opaque, Shader::from_wesl(ROOT, "shaders/opaque.wesl"));
        cache.set_shader(blend, Shader::from_wesl(ROOT, "shaders/blend.wesl"));
        cache.get(0, opaque, &edge(true)).unwrap();
        cache.get(1, opaque, &edge(false)).unwrap();
        cache.get(2, blend, &edge(true)).unwrap();
        cache.get(3, blend, &edge(false)).unwrap();
        (cache, edge_id, shadow_id)
    }

    #[test]
    fn split_edit_of_a_module_queues_the_variants_that_use_it() {
        let (mut cache, edge_id, _) = split();
        let edited = EDGE_MODULE.replace("return 0.25;", "return 0.3;");
        assert_eq!(
            queued(cache.set_shader(
                edge_id,
                Shader::from_wesl(edited, "embedded://test_pkg/edge.wesl")
            )),
            vec![0, 2]
        );

        let (mut cache, edge_id, _) = split();
        let edited = EDGE_MODULE.replace("return 0.75;", "return 0.7;");
        assert_eq!(
            queued(cache.set_shader(
                edge_id,
                Shader::from_wesl(edited, "embedded://test_pkg/edge.wesl")
            )),
            Vec::<usize>::new(),
            "edge_tint is imported but no variant calls it"
        );

        let (mut cache, _, shadow_id) = split();
        let edited = SHADOW_MODULE.replace("return 1.0;", "return 0.9;");
        assert_eq!(
            queued(cache.set_shader(
                shadow_id,
                Shader::from_wesl(edited, "embedded://test_pkg/shadow.wesl")
            )),
            vec![0, 1, 2, 3]
        );
    }

    #[test]
    fn split_kept_variant_is_served_from_the_cache() {
        let (mut cache, edge_id, _) = split();
        let before = cache.get(1, id(20), &edge(false)).unwrap();
        let edited = EDGE_MODULE.replace("return 0.25;", "return 0.3;");
        cache.set_shader(
            edge_id,
            Shader::from_wesl(edited, "embedded://test_pkg/edge.wesl"),
        );
        let after = cache.get_cached(id(20), &edge(false)).unwrap();
        assert!(after.is_some_and(|after| std::sync::Arc::ptr_eq(&after, &before)));
        let relinked = cache.get(0, id(20), &edge(true)).unwrap();
        assert!(
            relinked.contains("0.3"),
            "the variant with EDGE on links the new text"
        );
    }

    #[test]
    fn a_link_that_started_before_an_edit_is_not_stored() {
        let mut cache = cache();
        let edge_id = id(10);
        cache.set_shader(
            edge_id,
            Shader::from_wesl(EDGE_MODULE, "embedded://test_pkg/edge.wesl"),
        );
        cache.set_shader(
            id(11),
            Shader::from_wesl(SHADOW_MODULE, "embedded://test_pkg/shadow.wesl"),
        );
        let root = id(20);
        cache.set_shader(root, Shader::from_wesl(ROOT, "shaders/opaque.wesl"));
        cache.get(1, root, &edge(false)).unwrap();
        let prepared = cache.prepare_uncached(root, &edge(true)).unwrap();
        let edited = EDGE_MODULE.replace("return 0.25;", "return 0.3;");
        cache.set_shader(
            edge_id,
            Shader::from_wesl(edited, "embedded://test_pkg/edge.wesl"),
        );
        let (module, dependencies, generation) = prepared.finish().unwrap();
        assert!(
            module.contains("0.25"),
            "the link read the text before the edit"
        );
        assert!(
            cache
                .insert_compiled_checked(
                    0,
                    root,
                    &edge(true),
                    std::sync::Arc::new(module),
                    dependencies,
                    generation,
                )
                .is_err(),
            "no stored variant used edge_light, yet the link made before its edit is refused"
        );
    }

    #[test]
    fn a_pipeline_with_two_variants_of_one_shader_is_queued_when_one_is_dropped() {
        let mut cache = cache();
        let main = id(1);
        cache.set_shader(main, Shader::from_wesl(ONE_FILE, "shaders/main.wesl"));
        cache.get(5, main, &edge(true)).unwrap();
        cache.get(5, main, &edge(false)).unwrap();
        assert_eq!(
            edit(&mut cache, main, "return 0.25;", "return 0.3;"),
            vec![5],
            "the variant with EDGE on calls edge_light, and the one with EDGE off is kept"
        );
    }

    #[test]
    fn a_pipeline_with_two_variants_is_queued_again_when_its_failed_variant_is_fixed() {
        let mut cache = cache();
        let main = id(1);
        cache.set_shader(main, Shader::from_wesl(ONE_FILE, "shaders/main.wesl"));
        cache.get(5, main, &edge(true)).unwrap();
        cache.get(5, main, &edge(false)).unwrap();
        cache.get(6, main, &edge(false)).unwrap();
        assert_eq!(
            edit(&mut cache, main, "return 0.25;", "return no_such_light;"),
            vec![5],
            "only the variant with EDGE on calls edge_light"
        );
        cache.get(5, main, &edge(false)).unwrap();
        assert!(
            cache.get(5, main, &edge(true)).is_err(),
            "edge_light names a value that does not exist"
        );
        assert_eq!(
            queued(cache.set_shader(main, Shader::from_wesl(ONE_FILE, "shaders/main.wesl"))),
            vec![5],
            "the fix queues the pipeline whose variant with EDGE on failed, although its variant \
             with EDGE off is kept, and leaves pipeline 6 alone"
        );
        cache.get(5, main, &edge(true)).unwrap();
        assert_eq!(
            edit(&mut cache, main, "return 1.0;", "return 0.9;"),
            vec![5, 6],
            "once its link succeeds, the pipeline is queued only for what it uses"
        );
        assert_eq!(
            edit(&mut cache, main, "fn soft_shadow", "// A comment.\nfn soft_shadow"),
            Vec::<usize>::new(),
            "no pipeline is left noted as failed"
        );
    }

    #[test]
    fn split_removed_declaration_queues_every_user_of_the_module() {
        let (mut cache, edge_id, _) = split();
        let edited = EDGE_MODULE.replace("fn edge_tint() -> f32 { return 0.75; }", "");
        assert_eq!(
            queued(cache.set_shader(
                edge_id,
                Shader::from_wesl(edited, "embedded://test_pkg/edge.wesl")
            )),
            vec![0, 1, 2, 3],
            "edge_tint is imported by name, so every importer links again"
        );
    }

    const BLOCK_FILE: &str = "
    @if(LAYERS) {
    fn edge_light() -> f32 { return 0.25; }
    fn edge_tint() -> f32 { return 0.75; }
    }
    @if(EDGE) fn surface() -> f32 { return edge_light(); }
    @if(!EDGE) fn surface() -> f32 { return 0.5; }
    @fragment
    fn fragment() -> @location(0) vec4<f32> { return vec4(surface()); }
    ";

    #[test]
    fn declarations_in_an_if_block_count_one_by_one() {
        let defs = |on: bool| {
            vec![
                ShaderDefVal::Bool("LAYERS".into(), true),
                ShaderDefVal::Bool("EDGE".into(), on),
            ]
        };
        let edited = |from: &str, to: &str| {
            let mut cache = cache();
            let main = id(1);
            cache.set_shader(main, Shader::from_wesl(BLOCK_FILE, "shaders/main.wesl"));
            cache.get(0, main, &defs(true)).unwrap();
            cache.get(1, main, &defs(false)).unwrap();
            let source = BLOCK_FILE.replace(from, to);
            assert_ne!(source, BLOCK_FILE);
            queued(cache.set_shader(main, Shader::from_wesl(source, "shaders/main.wesl")))
        };
        assert_eq!(edited("return 0.25;", "return 0.3;"), vec![0]);
        assert_eq!(edited("return 0.75;", "return 0.7;"), Vec::<usize>::new());
        assert_eq!(
            edited("@if(LAYERS) {", "@if(LAYERS && !EDGE) {"),
            vec![0],
            "a changed condition changes every declaration of the block"
        );
    }
}
