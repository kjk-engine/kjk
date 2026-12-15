//! A shader edit queues again only the pipelines whose linked variant used
//! a declaration that changed (`bevy_shader`'s `ShaderCache::set_shader`),
//! both when the edited declaration is in a module of its own and when it
//! is in one large shader file.

use bevy_asset::{AssetId, uuid::Uuid};
use bevy_shader::{Shader, ShaderCache, ShaderCacheSource, ShaderDefVal};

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

fn rock(on: bool) -> Vec<ShaderDefVal> {
    vec![ShaderDefVal::Bool("ROCK".into(), on)]
}

fn queued(mut pipelines: Vec<usize>) -> Vec<usize> {
    pipelines.sort_unstable();
    pipelines.dedup();
    pipelines
}

const ONE_FILE: &str = "
@if(ROCK) fn surface() -> f32 { return rock_wall(); }
@if(!ROCK) fn surface() -> f32 { return 0.5; }
fn rock_wall() -> f32 { return 0.25; }
fn micro_shadow() -> f32 { return 1.0; }
@fragment
fn fragment() -> @location(0) vec4<f32> { return vec4(surface() * micro_shadow()); }
";

/// The main shader as one file: pipeline 0 links it with the rock wall,
/// pipeline 1 without.
fn one_file() -> (ShaderCache<String, ()>, AssetId<Shader>) {
    let mut cache = cache();
    let main = id(1);
    cache.set_shader(main, Shader::from_wesl(ONE_FILE, "shaders/main.wesl"));
    cache.get(0, main, &rock(true)).unwrap();
    cache.get(1, main, &rock(false)).unwrap();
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
        "only the variant with the rock wall calls rock_wall"
    );

    let (mut cache, main) = one_file();
    assert_eq!(
        edit(&mut cache, main, "return 1.0;", "return 0.9;"),
        vec![0, 1],
        "both variants call micro_shadow"
    );

    let (mut cache, main) = one_file();
    assert_eq!(
        edit(&mut cache, main, "return 0.5;", "return 0.6;"),
        vec![0, 1],
        "the two versions of surface share one name, so both variants count as users"
    );
}

#[test]
fn one_file_edit_of_a_comment_queues_nothing() {
    let (mut cache, main) = one_file();
    assert_eq!(
        edit(
            &mut cache,
            main,
            "fn micro_shadow",
            "// The shadow of the small relief.\nfn micro_shadow"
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
    cache.get(0, main, &rock(true)).unwrap();
    cache.get(1, main, &rock(false)).unwrap();
    let shadowed = format!("{source}\nfn clamp(x: f32, a: f32, b: f32) -> f32 {{ return x; }}\n");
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
            "fn micro_shadow",
            "fn wet_rock() -> f32 { return 0.1; }\nfn micro_shadow"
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
    assert!(cache.get(0, main, &rock(true)).is_err());
    assert!(cache.get(1, main, &rock(false)).is_err());
    assert_eq!(
        queued(cache.set_shader(main, Shader::from_wesl(ONE_FILE, "shaders/main.wesl"))),
        vec![0, 1],
        "pipelines whose last link failed are queued again"
    );
}

const ROCK_MODULE: &str = "
fn rock_wall() -> f32 { return 0.25; }
fn rock_colour() -> f32 { return 0.75; }
";
const SHADOW_MODULE: &str = "fn micro_shadow() -> f32 { return 1.0; }";
const ROOT: &str = "
import kjk_test::rock::{rock_wall, rock_colour};
import kjk_test::shadow::micro_shadow;
@if(ROCK) fn surface() -> f32 { return rock_wall(); }
@if(!ROCK) fn surface() -> f32 { return 0.5; }
@fragment
fn fragment() -> @location(0) vec4<f32> { return vec4(surface() * micro_shadow()); }
";

/// The main shader split into modules: two roots each with two variants.
/// Pipelines 0 and 2 have the rock wall, 1 and 3 do not.
fn split() -> (ShaderCache<String, ()>, AssetId<Shader>, AssetId<Shader>) {
    let mut cache = cache();
    let (rock_id, shadow_id) = (id(10), id(11));
    cache.set_shader(
        rock_id,
        Shader::from_wesl(ROCK_MODULE, "embedded://kjk_test/rock.wesl"),
    );
    cache.set_shader(
        shadow_id,
        Shader::from_wesl(SHADOW_MODULE, "embedded://kjk_test/shadow.wesl"),
    );
    let (opaque, blend) = (id(20), id(21));
    cache.set_shader(opaque, Shader::from_wesl(ROOT, "shaders/opaque.wesl"));
    cache.set_shader(blend, Shader::from_wesl(ROOT, "shaders/blend.wesl"));
    cache.get(0, opaque, &rock(true)).unwrap();
    cache.get(1, opaque, &rock(false)).unwrap();
    cache.get(2, blend, &rock(true)).unwrap();
    cache.get(3, blend, &rock(false)).unwrap();
    (cache, rock_id, shadow_id)
}

#[test]
fn split_edit_of_a_module_queues_the_variants_that_use_it() {
    let (mut cache, rock_id, _) = split();
    let edited = ROCK_MODULE.replace("return 0.25;", "return 0.3;");
    assert_eq!(
        queued(cache.set_shader(
            rock_id,
            Shader::from_wesl(edited, "embedded://kjk_test/rock.wesl")
        )),
        vec![0, 2]
    );

    let (mut cache, rock_id, _) = split();
    let edited = ROCK_MODULE.replace("return 0.75;", "return 0.7;");
    assert_eq!(
        queued(cache.set_shader(
            rock_id,
            Shader::from_wesl(edited, "embedded://kjk_test/rock.wesl")
        )),
        Vec::<usize>::new(),
        "rock_colour is imported but no variant calls it"
    );

    let (mut cache, _, shadow_id) = split();
    let edited = SHADOW_MODULE.replace("return 1.0;", "return 0.9;");
    assert_eq!(
        queued(cache.set_shader(
            shadow_id,
            Shader::from_wesl(edited, "embedded://kjk_test/shadow.wesl")
        )),
        vec![0, 1, 2, 3]
    );
}

#[test]
fn split_kept_variant_is_served_from_the_cache() {
    let (mut cache, rock_id, _) = split();
    let before = cache.get(1, id(20), &rock(false)).unwrap();
    let edited = ROCK_MODULE.replace("return 0.25;", "return 0.3;");
    cache.set_shader(
        rock_id,
        Shader::from_wesl(edited, "embedded://kjk_test/rock.wesl"),
    );
    let after = cache.get_cached(id(20), &rock(false)).unwrap();
    assert!(after.is_some_and(|after| std::sync::Arc::ptr_eq(&after, &before)));
    let relinked = cache.get(0, id(20), &rock(true)).unwrap();
    assert!(
        relinked.contains("0.3"),
        "the variant with the rock wall links the new text"
    );
}

const BLOCK_FILE: &str = "
@if(LAYERS) {
fn rock_wall() -> f32 { return 0.25; }
fn wall_colour() -> f32 { return 0.75; }
}
@if(ROCK) fn surface() -> f32 { return rock_wall(); }
@if(!ROCK) fn surface() -> f32 { return 0.5; }
@fragment
fn fragment() -> @location(0) vec4<f32> { return vec4(surface()); }
";

#[test]
fn declarations_in_an_if_block_count_one_by_one() {
    let defs = |on: bool| {
        vec![
            ShaderDefVal::Bool("LAYERS".into(), true),
            ShaderDefVal::Bool("ROCK".into(), on),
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
        edited("@if(LAYERS) {", "@if(LAYERS && !ROCK) {"),
        vec![0],
        "a changed condition changes every declaration of the block"
    );
}
