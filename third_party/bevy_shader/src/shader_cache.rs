use crate::SourceHook;
use crate::declarations::{ModuleDeclarations, VariantUsage};
use crate::shader::*;
use alloc::borrow::Cow;
use alloc::sync::Arc;
use bevy_asset::AssetId;
use bevy_platform::collections::{HashMap, HashSet, hash_map::EntryRef};
use core::hash::Hash;
use thiserror::Error;
use tracing::debug;
use tracing::warn;

pub(crate) fn wesl_module_path(import_path: &ShaderImport) -> Option<wesl::syntax::ModulePath> {
    match import_path {
        ShaderImport::Custom(name) => {
            let mut segments = name.split("::");
            let package = segments.next().filter(|s| !s.is_empty())?;
            let components = segments
                .map(|s| (!s.is_empty()).then(|| s.to_string()))
                .collect::<Option<Vec<_>>>()?;
            Some(wesl::syntax::ModulePath {
                origin: wesl::syntax::PathOrigin::Package(package.to_string()),
                components,
            })
        }
        // `ModulePath::from_path` would strip anything after a `.` as an extension.
        ShaderImport::AssetPath(path) => {
            let components: Vec<String> = path
                .split('/')
                .filter(|component| !component.is_empty())
                .map(str::to_string)
                .collect();
            (!components.is_empty()).then_some(wesl::syntax::ModulePath {
                origin: wesl::syntax::PathOrigin::Absolute,
                components,
            })
        }
    }
}

fn is_module_not_found(error: &wesl::Error) -> bool {
    match error {
        wesl::Error::ResolveError(wesl::error::ResolveError::ModuleNotFound(..))
        | wesl::Error::ImportError(wesl::error::ImportError::ResolveError(
            wesl::error::ResolveError::ModuleNotFound(..),
        )) => true,
        wesl::Error::Error(diagnostic) => is_module_not_found(&diagnostic.error),
        _ => false,
    }
}

/// Fully composed source code of a shader module, with all shader defs applied.
///
/// This is roughly equivalent to [`wgpu::ShaderSource`](https://docs.rs/wgpu/latest/wgpu/enum.ShaderSource.html),
/// but with less variants and more concrete types instead of [`Cow`].
///
/// This source will be parsed and validated by the renderer.
///
/// Any necessary shader translation (e.g. from WGSL to SPIR-V or vice versa)
/// must be done internally by the renderer.
#[derive(Clone, Debug)]
pub enum ShaderCacheSource<'a> {
    /// SPIR-V module represented as a slice of words.
    SpirV(&'a [u8]),
    /// WGSL module as a string slice.
    Wgsl(String),
}

/// Owned shader source prepared under a read lock on [`ShaderCache`], ready to
/// be compiled into a `ShaderModule` after the lock is released.
pub struct PreparedShader<ShaderModule, RenderDevice> {
    device: RenderDevice,
    load_module: fn(
        &RenderDevice,
        ShaderCacheSource,
        &ValidateShader,
    ) -> Result<ShaderModule, ShaderCacheError>,
    source: PreparedShaderSource,
    validate_shader: ValidateShader,
    dependencies: LinkedDependencies,
    /// Generation of `ShaderData` captured when the source was prepared; checked
    /// on insertion so a concurrent `set_shader`/`remove` never stores a stale
    /// module.
    generation: u64,
}

enum PreparedShaderSource {
    SpirV(Vec<u8>),
    Wgsl(String),
}

impl<ShaderModule, RenderDevice> PreparedShader<ShaderModule, RenderDevice> {
    /// Compiles the prepared shader source into a `ShaderModule` without
    /// holding any lock on [`ShaderCache`].
    pub fn finish(self) -> Result<(ShaderModule, LinkedDependencies, u64), ShaderCacheError> {
        let module = match self.source {
            PreparedShaderSource::SpirV(data) => (self.load_module)(
                &self.device,
                ShaderCacheSource::SpirV(data.as_slice()),
                &self.validate_shader,
            )?,
            PreparedShaderSource::Wgsl(source) => (self.load_module)(
                &self.device,
                ShaderCacheSource::Wgsl(source),
                &self.validate_shader,
            )?,
        };
        Ok((module, self.dependencies, self.generation))
    }
}

/// kjk: what one linked variant of a WESL shader depends on: the modules it
/// imports, and the declarations it used from each module, so that an edit
/// of a declaration it did not use keeps it (`ShaderCache::set_shader`).
#[derive(Default)]
pub struct LinkedDependencies {
    ids: Vec<AssetId<Shader>>,
    usage: Option<VariantUsage>,
}

/// An id of a pipeline, typically in the [`PipelineCache`](https://docs.rs/bevy/latest/bevy/render/render_resource/struct.PipelineCache.html)
/// Typically corresponds to a unique combination of [`Shader`] and [`ShaderDefVal`]s.
pub type CachedPipelineId = usize;

struct ShaderData<ShaderModule> {
    pipelines: HashSet<CachedPipelineId>,
    processed_shaders: HashMap<Box<[ShaderDefVal]>, Arc<ShaderModule>>,
    /// kjk: the declarations each linked WESL variant used.
    usage: HashMap<Box<[ShaderDefVal]>, VariantUsage>,
    /// kjk: the pipelines that use each variant.
    variant_pipelines: HashMap<Box<[ShaderDefVal]>, HashSet<CachedPipelineId>>,
    /// kjk: the pipelines whose last link of this shader failed. A change of
    /// this shader or of a module it imports queues them again.
    failed: HashSet<CachedPipelineId>,
    resolved_imports: HashMap<ShaderImport, AssetId<Shader>>,
    dependents: HashSet<AssetId<Shader>>,
    generation: u64,
}

impl<T> Default for ShaderData<T> {
    fn default() -> Self {
        Self {
            pipelines: Default::default(),
            processed_shaders: Default::default(),
            usage: Default::default(),
            variant_pipelines: Default::default(),
            failed: Default::default(),
            resolved_imports: Default::default(),
            dependents: Default::default(),
            generation: 0,
        }
    }
}

/// A cache for shaders and shader imports, with asset state-tracking for
/// waiting to load shaders until all imports are resolved.
///
/// Note that the `RenderDevice` generic parameter is a means by which
/// to avoid a cyclic dependency with `bevy_render`, while also permitting
/// alternative rendering implementations. The actual processing of the
/// shader source into a usable compiled module is left to the renderer.
pub struct ShaderCache<ShaderModule, RenderDevice> {
    device: RenderDevice,
    data: HashMap<AssetId<Shader>, ShaderData<ShaderModule>>,
    load_module: fn(
        &RenderDevice,
        ShaderCacheSource,
        &ValidateShader,
    ) -> Result<ShaderModule, ShaderCacheError>,
    module_path_to_asset_id: HashMap<wesl::syntax::ModulePath, AssetId<Shader>>,
    shaders: HashMap<AssetId<Shader>, Shader>,
    import_path_shaders: HashMap<ShaderImport, AssetId<Shader>>,
    waiting_on_import: HashMap<ShaderImport, Vec<AssetId<Shader>>>,
    missing_import_logged: HashSet<AssetId<Shader>>,
    /// kjk: the declarations of each WESL shader that was replaced once,
    /// to compare with its next version.
    declarations: HashMap<AssetId<Shader>, ModuleDeclarations>,
    /// kjk: what changes this cache's links and comparisons
    /// (`set_source_hook`).
    source_hook: Option<Arc<dyn SourceHook>>,
}

/// A compile time shader value definition to be inlined into the shader source.
/// Variant tuples contain the name of the definition, and the value.
#[expect(missing_docs, reason = "Enum variants are self-explanatory")]
#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Eq, Debug, Hash)]
pub enum ShaderDefVal {
    Bool(Cow<'static, str>, bool),
    Int(Cow<'static, str>, i32),
    UInt(Cow<'static, str>, u32),
}

impl From<&'static str> for ShaderDefVal {
    fn from(key: &'static str) -> Self {
        ShaderDefVal::Bool(key.into(), true)
    }
}

impl From<String> for ShaderDefVal {
    fn from(key: String) -> Self {
        ShaderDefVal::Bool(key.into(), true)
    }
}

impl ShaderDefVal {
    /// Returns the value of the define as a string.
    pub fn value_as_string(&self) -> String {
        match self {
            ShaderDefVal::Bool(_, def) => def.to_string(),
            ShaderDefVal::Int(_, def) => def.to_string(),
            ShaderDefVal::UInt(_, def) => def.to_string(),
        }
    }
}

impl<ShaderModule, RenderDevice> ShaderCache<ShaderModule, RenderDevice> {
    /// Creates a new [`ShaderCache`] with the given shader module loading
    /// function. `load_module` is responsible for actually compiling shader
    /// source into a module usable by the render device.
    pub fn new(
        device: RenderDevice,
        load_module: fn(
            &RenderDevice,
            ShaderCacheSource,
            &ValidateShader,
        ) -> Result<ShaderModule, ShaderCacheError>,
    ) -> Self {
        Self {
            device,
            load_module,
            data: Default::default(),
            module_path_to_asset_id: Default::default(),
            shaders: Default::default(),
            import_path_shaders: Default::default(),
            waiting_on_import: Default::default(),
            missing_import_logged: Default::default(),
            declarations: Default::default(),
            source_hook: None,
        }
    }

    /// kjk: sets the hook that changes the text of each WESL module for a
    /// link, and the text an edit compares a function by (`SourceHook`).
    /// It belongs to this cache, so another app in the same process is not
    /// affected. Set it before the shaders it changes are loaded: a module
    /// loaded before keeps the comparisons it was read with until its next
    /// edit. A later call replaces it.
    pub fn set_source_hook(&mut self, hook: Arc<dyn SourceHook>) {
        self.source_hook = Some(hook);
    }

    /// Whether a shader is loaded at `id`.
    pub fn is_loaded(&self, id: AssetId<Shader>) -> bool {
        self.shaders.contains_key(&id)
    }

    /// Attempts to retrieve or create a compiled shader module for the given
    /// shader id and shader definitions.
    ///
    /// The provided `pipeline` is tracked so it may later be reported "dirty"
    /// when a shader is removed or replaced.
    ///
    /// Note that the cache is keyed by `id` and `shader_defs`, meaning providing
    /// the same `shader_defs` in a different order, or with redundancies, will
    /// not result in cache hits, and thus require re-composing the module and
    /// calling `load_module` again.
    pub fn get(
        &mut self,
        pipeline: CachedPipelineId,
        id: AssetId<Shader>,
        shader_defs: &[ShaderDefVal],
    ) -> Result<Arc<ShaderModule>, ShaderCacheError> {
        let linked = self.link(pipeline, id, shader_defs);
        if linked.is_err() {
            self.link_failed(pipeline, id);
        }
        linked
    }

    /// kjk: notes that a link of `id` for `pipeline` failed, so that the next
    /// change of `id` or of a module it imports queues the pipeline again.
    /// A later link of `id` for it that succeeds takes the note away.
    pub fn link_failed(&mut self, pipeline: CachedPipelineId, id: AssetId<Shader>) {
        self.data.entry(id).or_default().failed.insert(pipeline);
    }

    fn link(
        &mut self,
        pipeline: CachedPipelineId,
        id: AssetId<Shader>,
        shader_defs: &[ShaderDefVal],
    ) -> Result<Arc<ShaderModule>, ShaderCacheError> {
        let shader = self
            .shaders
            .get(&id)
            .ok_or(ShaderCacheError::ShaderNotLoaded(id))?;

        let data = self.data.entry(id).or_default();

        // Wesl imports are scanned as both module and item candidates.
        if !matches!(shader.source, Source::Wesl(_)) {
            let n_asset_imports = shader
                .imports
                .iter()
                .filter(|import| matches!(import, ShaderImport::AssetPath(_)))
                .count();
            let n_resolved_asset_imports = data
                .resolved_imports
                .keys()
                .filter(|import| matches!(import, ShaderImport::AssetPath(_)))
                .count();
            if n_asset_imports != n_resolved_asset_imports {
                return Err(ShaderCacheError::ShaderImportNotYetAvailable);
            }
        }

        data.pipelines.insert(pipeline);

        let mut dependencies = LinkedDependencies::default();

        let module = match data.processed_shaders.entry_ref(shader_defs) {
            EntryRef::Occupied(entry) => entry.into_mut(),
            EntryRef::Vacant(entry) => {
                debug!(
                    "processing shader {}, with shader defs {:?}",
                    id, shader_defs
                );
                let shader_source = match &shader.source {
                    Source::SpirV(data) => ShaderCacheSource::SpirV(data.as_ref()),
                    Source::Wesl(_) => {
                        if let Some(module_path) = wesl_module_path(&shader.import_path) {
                            let mut compiler_options = wesl_options();

                            let mut closure_defs = Vec::new();
                            let mut visited = HashSet::new();
                            let mut to_visit = vec![id];
                            while let Some(dep_id) = to_visit.pop() {
                                if !visited.insert(dep_id) {
                                    continue;
                                }
                                let Some(dep) = self.shaders.get(&dep_id) else {
                                    continue;
                                };
                                if dep_id != id {
                                    closure_defs.extend(dep.shader_defs.iter());
                                }
                                for import in &dep.imports {
                                    if let Some(import_id) = self.import_path_shaders.get(import) {
                                        to_visit.push(*import_id);
                                    }
                                }
                            }
                            let mut constants = alloc::collections::BTreeMap::new();
                            for shader_def in closure_defs
                                .into_iter()
                                .chain(shader_defs.iter())
                                .chain(shader.shader_defs.iter())
                            {
                                match shader_def {
                                    ShaderDefVal::Bool(key, value) => {
                                        compiler_options
                                            .features
                                            .flags
                                            .insert(key.to_string(), (*value).into());
                                    }
                                    ShaderDefVal::Int(key, value) => {
                                        compiler_options
                                            .features
                                            .flags
                                            .insert(key.to_string(), true.into());
                                        constants.insert(key.as_ref(), value.to_string());
                                    }
                                    ShaderDefVal::UInt(key, value) => {
                                        compiler_options
                                            .features
                                            .flags
                                            .insert(key.to_string(), true.into());
                                        constants.insert(key.as_ref(), value.to_string());
                                    }
                                }
                            }
                            let constants_source: String = constants
                                .iter()
                                .map(|(name, value)| format!("const {name} = {value};\n"))
                                .collect();

                            let shader_resolver = ShaderResolver::new(
                                &self.module_path_to_asset_id,
                                &self.shaders,
                                &constants_source,
                            );
                            let shader_resolver = match self.source_hook.as_deref() {
                                Some(hook) => shader_resolver.for_link(
                                    hook,
                                    &module_path,
                                    &compiler_options.features,
                                ),
                                None => shader_resolver,
                            };

                            let compiled =
                                wesl::compile(&module_path, &compiler_options, &shader_resolver)
                                    .map_err(|error| {
                                        // We use render_plain to avoid rendering ANSI codes
                                        // Workaround for: https://github.com/tokio-rs/tracing/issues/3378
                                        if is_module_not_found(&error) {
                                            if self.missing_import_logged.insert(id) {
                                                warn!(
                                                    "Shader `{}` has an unresolved import:\n{}",
                                                    shader.path,
                                                    error.diagnostic().render_plain()
                                                );
                                            }
                                            ShaderCacheError::ShaderImportNotYetAvailable
                                        } else {
                                            ShaderCacheError::ProcessShaderError(
                                                error.diagnostic().render_plain(),
                                            )
                                        }
                                    })?;

                            let (ids, usage) = VariantUsage::read(
                                &compiled,
                                id,
                                &module_path,
                                &self.module_path_to_asset_id,
                                compiler_options.mangler,
                            );
                            dependencies = LinkedDependencies {
                                ids,
                                usage: Some(usage),
                            };

                            ShaderCacheSource::Wgsl(compiled.to_string())
                        } else {
                            return Err(ShaderCacheError::ProcessShaderError(format!(
                                "Wesl shader `{}` has a malformed import path `{:?}`",
                                shader.path, shader.import_path
                            )));
                        }
                    }
                    Source::Wgsl(wgsl_source) => ShaderCacheSource::Wgsl(wgsl_source.to_string()),
                };

                let shader_module =
                    (self.load_module)(&self.device, shader_source, &shader.validate_shader)?;

                entry.insert(Arc::new(shader_module))
            }
        };
        let module = module.clone();
        data.failed.remove(&pipeline);
        data.variant_pipelines
            .entry_ref(shader_defs)
            .or_default()
            .insert(pipeline);
        if let Some(usage) = dependencies.usage {
            data.usage.insert(shader_defs.into(), usage);
        }

        for dep_id in dependencies.ids {
            self.data.entry(dep_id).or_default().dependents.insert(id);
        }

        Ok(module)
    }

    /// Looks up an already-compiled shader module without taking a write lock.
    pub fn get_cached(
        &self,
        id: AssetId<Shader>,
        shader_defs: &[ShaderDefVal],
    ) -> Result<Option<Arc<ShaderModule>>, ShaderCacheError> {
        let shader = self
            .shaders
            .get(&id)
            .ok_or(ShaderCacheError::ShaderNotLoaded(id))?;
        if !matches!(shader.source, Source::Wesl(_)) {
            let n_asset_imports = shader
                .imports
                .iter()
                .filter(|import| matches!(import, ShaderImport::AssetPath(_)))
                .count();
            let n_resolved_asset_imports = self.data.get(&id).map_or(0, |data| {
                data.resolved_imports
                    .keys()
                    .filter(|import| matches!(import, ShaderImport::AssetPath(_)))
                    .count()
            });
            if n_asset_imports != n_resolved_asset_imports {
                return Err(ShaderCacheError::ShaderImportNotYetAvailable);
            }
        }
        Ok(self
            .data
            .get(&id)
            .and_then(|data| data.processed_shaders.get(shader_defs))
            .cloned())
    }

    /// Prepares an owned shader source under shared read access so the caller
    /// can drop the cache lock before invoking `load_module` (which can block
    /// for seconds inside slow GPU drivers and would otherwise starve writers).
    pub fn prepare_uncached(
        &self,
        id: AssetId<Shader>,
        shader_defs: &[ShaderDefVal],
    ) -> Result<PreparedShader<ShaderModule, RenderDevice>, ShaderCacheError>
    where
        RenderDevice: Clone,
    {
        let generation = self.data.get(&id).map_or(0, |data| data.generation);
        let (shader_source, validate_shader, dependencies) =
            self.compose_uncached(id, shader_defs)?;
        Ok(PreparedShader {
            device: self.device.clone(),
            load_module: self.load_module,
            source: shader_source,
            validate_shader,
            dependencies,
            generation,
        })
    }

    /// Compiles a shader module using only shared read access to the cache,
    /// allowing multiple shader variants to compile concurrently across threads.
    pub fn compile_uncached(
        &self,
        id: AssetId<Shader>,
        shader_defs: &[ShaderDefVal],
    ) -> Result<(ShaderModule, LinkedDependencies), ShaderCacheError> {
        let (shader_source, validate_shader, dependencies) =
            self.compose_uncached(id, shader_defs)?;
        let shader_module = match shader_source {
            PreparedShaderSource::SpirV(data) => (self.load_module)(
                &self.device,
                ShaderCacheSource::SpirV(data.as_slice()),
                &validate_shader,
            )?,
            PreparedShaderSource::Wgsl(source) => (self.load_module)(
                &self.device,
                ShaderCacheSource::Wgsl(source),
                &validate_shader,
            )?,
        };
        Ok((shader_module, dependencies))
    }

    fn compose_uncached(
        &self,
        id: AssetId<Shader>,
        shader_defs: &[ShaderDefVal],
    ) -> Result<(PreparedShaderSource, ValidateShader, LinkedDependencies), ShaderCacheError> {
        let shader = self
            .shaders
            .get(&id)
            .ok_or(ShaderCacheError::ShaderNotLoaded(id))?;
        if !matches!(shader.source, Source::Wesl(_)) {
            let n_asset_imports = shader
                .imports
                .iter()
                .filter(|import| matches!(import, ShaderImport::AssetPath(_)))
                .count();
            let n_resolved_asset_imports = self.data.get(&id).map_or(0, |data| {
                data.resolved_imports
                    .keys()
                    .filter(|import| matches!(import, ShaderImport::AssetPath(_)))
                    .count()
            });
            if n_asset_imports != n_resolved_asset_imports {
                return Err(ShaderCacheError::ShaderImportNotYetAvailable);
            }
        }

        debug!(
            "processing shader {}, with shader defs {:?}",
            id, shader_defs
        );
        let mut dependencies = LinkedDependencies::default();
        let shader_source = match &shader.source {
            Source::SpirV(data) => PreparedShaderSource::SpirV(data.as_ref().to_vec()),
            Source::Wesl(_) => {
                if let Some(module_path) = wesl_module_path(&shader.import_path) {
                    let mut compiler_options = wesl_options();

                    let mut closure_defs = Vec::new();
                    let mut visited = HashSet::new();
                    let mut to_visit = vec![id];
                    while let Some(dep_id) = to_visit.pop() {
                        if !visited.insert(dep_id) {
                            continue;
                        }
                        let Some(dep) = self.shaders.get(&dep_id) else {
                            continue;
                        };
                        if dep_id != id {
                            closure_defs.extend(dep.shader_defs.iter());
                        }
                        for import in &dep.imports {
                            if let Some(import_id) = self.import_path_shaders.get(import) {
                                to_visit.push(*import_id);
                            }
                        }
                    }
                    let mut constants = alloc::collections::BTreeMap::new();
                    for shader_def in closure_defs
                        .into_iter()
                        .chain(shader_defs.iter())
                        .chain(shader.shader_defs.iter())
                    {
                        match shader_def {
                            ShaderDefVal::Bool(key, value) => {
                                compiler_options
                                    .features
                                    .flags
                                    .insert(key.to_string(), (*value).into());
                            }
                            ShaderDefVal::Int(key, value) => {
                                compiler_options
                                    .features
                                    .flags
                                    .insert(key.to_string(), true.into());
                                constants.insert(key.as_ref(), value.to_string());
                            }
                            ShaderDefVal::UInt(key, value) => {
                                compiler_options
                                    .features
                                    .flags
                                    .insert(key.to_string(), true.into());
                                constants.insert(key.as_ref(), value.to_string());
                            }
                        }
                    }
                    let constants_source: String = constants
                        .iter()
                        .map(|(name, value)| format!("const {name} = {value};\n"))
                        .collect();

                    let shader_resolver = ShaderResolver::new(
                        &self.module_path_to_asset_id,
                        &self.shaders,
                        &constants_source,
                    );
                    let shader_resolver = match self.source_hook.as_deref() {
                        Some(hook) => {
                            shader_resolver.for_link(hook, &module_path, &compiler_options.features)
                        }
                        None => shader_resolver,
                    };

                    let compiled = wesl::compile(&module_path, &compiler_options, &shader_resolver)
                        .map_err(|error| {
                            if is_module_not_found(&error) {
                                ShaderCacheError::ShaderImportNotYetAvailable
                            } else {
                                ShaderCacheError::ProcessShaderError(
                                    error.diagnostic().render_plain(),
                                )
                            }
                        })?;

                    let (ids, usage) = VariantUsage::read(
                        &compiled,
                        id,
                        &module_path,
                        &self.module_path_to_asset_id,
                        compiler_options.mangler,
                    );
                    dependencies = LinkedDependencies {
                        ids,
                        usage: Some(usage),
                    };

                    PreparedShaderSource::Wgsl(compiled.to_string())
                } else {
                    return Err(ShaderCacheError::ProcessShaderError(format!(
                        "Wesl shader `{}` has a malformed import path `{:?}`",
                        shader.path, shader.import_path
                    )));
                }
            }
            Source::Wgsl(wgsl_source) => PreparedShaderSource::Wgsl(wgsl_source.to_string()),
        };

        Ok((shader_source, shader.validate_shader.clone(), dependencies))
    }

    /// Records a pipeline's dependency on the variant `shader_defs` of `id`
    /// after a cache hit.
    pub fn record_pipeline(
        &mut self,
        pipeline: CachedPipelineId,
        id: AssetId<Shader>,
        shader_defs: &[ShaderDefVal],
    ) {
        let data = self.data.entry(id).or_default();
        data.pipelines.insert(pipeline);
        data.failed.remove(&pipeline);
        data.variant_pipelines
            .entry_ref(shader_defs)
            .or_default()
            .insert(pipeline);
    }

    /// Inserts a shader module compiled by `compile_uncached`, returning the
    /// canonical cached `Arc<ShaderModule>`.
    pub fn insert_compiled(
        &mut self,
        pipeline: CachedPipelineId,
        id: AssetId<Shader>,
        shader_defs: &[ShaderDefVal],
        module: Arc<ShaderModule>,
        dependencies: LinkedDependencies,
    ) -> Arc<ShaderModule> {
        let data = self.data.entry(id).or_default();
        data.pipelines.insert(pipeline);
        data.failed.remove(&pipeline);
        data.variant_pipelines
            .entry_ref(shader_defs)
            .or_default()
            .insert(pipeline);
        let stored = match data.processed_shaders.entry_ref(shader_defs) {
            EntryRef::Occupied(entry) => entry.into_mut().clone(),
            EntryRef::Vacant(entry) => {
                if let Some(usage) = dependencies.usage {
                    data.usage.insert(shader_defs.into(), usage);
                }
                entry.insert(module).clone()
            }
        };
        for dep_id in dependencies.ids {
            self.data.entry(dep_id).or_default().dependents.insert(id);
        }
        stored
    }

    /// Inserts a shader module compiled by `PreparedShader::finish` if the
    /// shader has not been replaced or removed since `prepare_uncached` ran.
    /// Returns `Err(LinkOvertaken)` on a generation mismatch so
    /// the caller re-queues compilation against the fresh shader source.
    pub fn insert_compiled_checked(
        &mut self,
        pipeline: CachedPipelineId,
        id: AssetId<Shader>,
        shader_defs: &[ShaderDefVal],
        module: Arc<ShaderModule>,
        dependencies: LinkedDependencies,
        expected_generation: u64,
    ) -> Result<Arc<ShaderModule>, ShaderCacheError> {
        if !self.shaders.contains_key(&id) {
            return Err(ShaderCacheError::ShaderNotLoaded(id));
        }
        let current_generation = self.data.get(&id).map_or(0, |data| data.generation);
        if current_generation != expected_generation {
            return Err(ShaderCacheError::LinkOvertaken);
        }
        Ok(self.insert_compiled(pipeline, id, shader_defs, module, dependencies))
    }

    /// Drops the variants of `id` and of the shaders that import it, and
    /// returns their pipelines. With `changed`, the names of the
    /// declarations of `id` that changed, a WESL variant that used none of
    /// them keeps its module, and its pipelines are not returned.
    fn clear(
        &mut self,
        id: AssetId<Shader>,
        changed: Option<&HashSet<String>>,
    ) -> Vec<CachedPipelineId> {
        let mut shaders_to_clear = vec![id];
        let mut visited = HashSet::new();
        let mut pipelines_to_queue = Vec::new();
        while let Some(handle) = shaders_to_clear.pop() {
            if !visited.insert(handle) {
                continue;
            }
            let data = self.data.entry(handle).or_default();
            shaders_to_clear.extend(data.dependents.iter().copied());
            // A link of this shader that started before the edit is refused
            // when it is stored, even a link of a variant not stored yet.
            data.generation = data.generation.wrapping_add(1);
            // A pipeline whose last link of this shader failed is queued
            // again, whatever changed. A variant that failed holds no usage,
            // so the declarations it would use are not known. Another
            // variant of the same pipeline may still be kept.
            pipelines_to_queue.extend(data.failed.iter().copied());
            let Some(changed) = changed else {
                data.processed_shaders.clear();
                data.usage.clear();
                data.variant_pipelines.clear();
                pipelines_to_queue.extend(data.pipelines.iter().copied());
                continue;
            };
            let stale: Vec<Box<[ShaderDefVal]>> = data
                .processed_shaders
                .keys()
                .filter(|defs| {
                    data.usage
                        .get(*defs)
                        .is_none_or(|usage| usage.uses(id, changed))
                })
                .cloned()
                .collect();
            // A pipeline of a dropped variant is queued even when a kept
            // variant also holds it, as one pipeline does when its two
            // stages use one shader with different defs.
            for defs in &stale {
                data.processed_shaders.remove(defs);
                data.usage.remove(defs);
                if let Some(pipelines) = data.variant_pipelines.remove(defs) {
                    pipelines_to_queue.extend(pipelines);
                }
            }
        }

        pipelines_to_queue
    }

    /// The names of the declarations that changed between the loaded
    /// version of `id` and `new`. `None` when the edit is not one of
    /// declarations alone, or when either version is not a WESL source
    /// that parses: every variant that imports `id` is then dropped.
    fn changed_declarations(
        &mut self,
        id: AssetId<Shader>,
        new: &Shader,
    ) -> Option<HashSet<String>> {
        let Some(old) = self.shaders.get(&id) else {
            // kjk: with a hook, a module's declarations are read as it
            // loads, with the texts the hook compares its functions by at
            // that time. Read later, at its first edit, they would take the
            // hook's texts of that edit, and a function the hook compares
            // differently from then on would look unchanged. A cache
            // without a hook reads them at the first edit.
            if let Some(hook) = self.source_hook.as_deref()
                && let Source::Wesl(source) = &new.source
                && let Some(module) = wesl_module_path(&new.import_path).map(|path| path.to_string())
                && hook.compares(&module)
                && let Some(declarations) =
                    ModuleDeclarations::parse_in(source, Some(&module), Some(hook))
            {
                self.declarations.insert(id, declarations);
            }
            return None;
        };
        let (Source::Wesl(old_source), Source::Wesl(new_source)) = (&old.source, &new.source)
        else {
            self.declarations.remove(&id);
            return None;
        };
        let module = self
            .source_hook
            .as_deref()
            .and_then(|_| wesl_module_path(&new.import_path))
            .map(|path| path.to_string());
        let hook = self
            .source_hook
            .as_deref()
            .filter(|hook| module.as_deref().is_some_and(|module| hook.compares(module)));
        let new_declarations = ModuleDeclarations::parse_in(new_source, module.as_deref(), hook);
        let old_declarations = match self.declarations.remove(&id) {
            Some(declarations) => Some(declarations),
            None => ModuleDeclarations::parse_in(old_source, module.as_deref(), hook),
        };
        let same_shader = old.path == new.path
            && old.import_path == new.import_path
            && old.imports == new.imports
            && old.shader_defs == new.shader_defs;
        let changed = match (&old_declarations, &new_declarations) {
            (Some(old), Some(new)) if same_shader => old.changed(new),
            _ => None,
        };
        if let Some(new_declarations) = new_declarations {
            self.declarations.insert(id, new_declarations);
        }
        changed
    }

    /// Inserts and possibly replaces a shader at the given asset id.
    ///
    /// Returns a vec of which cached pipelines depended on it
    /// (directly or indirectly via a shader import) and thus must be recompiled.
    pub fn set_shader(&mut self, id: AssetId<Shader>, shader: Shader) -> Vec<CachedPipelineId> {
        self.missing_import_logged.clear();
        let changed = self.changed_declarations(id, &shader);
        let mut pipelines_to_queue = self.clear(id, changed.as_ref());
        let path = &shader.import_path;
        self.import_path_shaders.insert(path.clone(), id);
        if let Some(waiting_shaders) = self.waiting_on_import.get_mut(path) {
            for waiting_shader in waiting_shaders.drain(..) {
                // resolve waiting shader import
                let data = self.data.entry(waiting_shader).or_default();
                data.resolved_imports.insert(path.clone(), id);
                // add waiting shader as dependent of this shader
                let data = self.data.entry(id).or_default();
                data.dependents.insert(waiting_shader);
            }
        }

        for import in shader.imports.iter() {
            if let Some(import_id) = self.import_path_shaders.get(import).copied() {
                // resolve import because it is currently available
                let data = self.data.entry(id).or_default();
                data.resolved_imports.insert(import.clone(), import_id);
                // add this shader as a dependent of the import
                let data = self.data.entry(import_id).or_default();
                data.dependents.insert(id);
            } else {
                let waiting = self.waiting_on_import.entry(import.clone()).or_default();
                waiting.push(id);
            }
        }

        if let Source::Wesl(_) = shader.source {
            match wesl_module_path(&shader.import_path) {
                Some(module_path) => {
                    if let Some(existing) = self.module_path_to_asset_id.get(&module_path).copied()
                        && existing != id
                    {
                        warn!(
                            "Shader module path `{module_path}` was registered to a different \
                            shader, replacing with `{}`",
                            shader.path
                        );
                        pipelines_to_queue.extend(self.clear(existing, None));
                    }
                    self.module_path_to_asset_id.insert(module_path, id);
                }
                None => warn!(
                    "Shader `{}` has a malformed import path `{:?}`",
                    shader.path, shader.import_path
                ),
            }
        }
        self.shaders.insert(id, shader);
        pipelines_to_queue
    }

    /// Removes the shader with the given asset id.
    ///
    /// Returns a vec of which cached pipelines depended on it
    /// (directly or indirectly via a shader import) and thus must be recompiled.
    pub fn remove(&mut self, id: AssetId<Shader>) -> Vec<CachedPipelineId> {
        self.declarations.remove(&id);
        let pipelines_to_queue = self.clear(id, None);
        if let Some(shader) = self.shaders.remove(&id) {
            if self.import_path_shaders.get(&shader.import_path) == Some(&id) {
                self.import_path_shaders.remove(&shader.import_path);
            }
            if let Source::Wesl(_) = shader.source
                && let Some(module_path) = wesl_module_path(&shader.import_path)
                && self.module_path_to_asset_id.get(&module_path) == Some(&id)
            {
                self.module_path_to_asset_id.remove(&module_path);
            }
        }

        pipelines_to_queue
    }
}

/// A Wesl import resolver. Maps module paths to actual Wesl shader source.
pub struct ShaderResolver<'a> {
    module_path_to_asset_id: &'a HashMap<wesl::syntax::ModulePath, AssetId<Shader>>,
    shaders: &'a HashMap<AssetId<Shader>, Shader>,
    constants_source: &'a str,
    /// kjk: the cache's hook, with the root module of the link and its
    /// features, which the hook reads (`SourceHook::rewrite`).
    link: Option<(
        &'a dyn SourceHook,
        &'a wesl::syntax::ModulePath,
        &'a wesl::Features,
    )>,
}

impl<'a> ShaderResolver<'a> {
    /// Creates a shader resolver with the given map of module paths to shader asset ids,
    /// map of shader asset ids to shader source, and the source of the virtual
    /// `constants` module. This resolver is not meant to be long living.
    pub fn new(
        module_path_to_asset_id: &'a HashMap<wesl::syntax::ModulePath, AssetId<Shader>>,
        shaders: &'a HashMap<AssetId<Shader>, Shader>,
        constants_source: &'a str,
    ) -> Self {
        Self {
            module_path_to_asset_id,
            shaders,
            constants_source,
            link: None,
        }
    }

    /// kjk: the resolver of a link of `root` with `features`, whose modules
    /// pass through `hook` (`SourceHook::rewrite`).
    pub fn for_link(
        mut self,
        hook: &'a dyn SourceHook,
        root: &'a wesl::syntax::ModulePath,
        features: &'a wesl::Features,
    ) -> Self {
        self.link = Some((hook, root, features));
        self
    }
}

impl<'a> wesl::Resolver for ShaderResolver<'a> {
    fn resolve_source(
        &self,
        module_path: &wesl::syntax::ModulePath,
    ) -> Result<Cow<'_, str>, wesl::error::ResolveError> {
        let module_path = self.canonical_path(module_path);
        if module_path.origin == wesl::syntax::PathOrigin::Package("constants".to_string())
            && module_path.components.is_empty()
        {
            return Ok(Cow::Borrowed(self.constants_source));
        }
        let asset_id = self
            .module_path_to_asset_id
            .get(&module_path)
            .ok_or_else(|| {
                wesl::error::ResolveError::ModuleNotFound(
                    module_path.clone(),
                    "no shader registered for this module path".to_string(),
                )
            })?;

        let shader = self.shaders.get(asset_id).ok_or_else(|| {
            wesl::error::ResolveError::ModuleNotFound(
                module_path.clone(),
                "shader asset not loaded".to_string(),
            )
        })?;
        if let Some((hook, root, features)) = self.link {
            match hook.rewrite(root, &module_path, shader.source.as_str(), features) {
                Ok(Some(text)) => return Ok(Cow::Owned(text.to_string())),
                Ok(None) => {}
                Err(why) => {
                    return Err(wesl::error::ResolveError::Error(
                        wesl::error::Diagnostic::from(wesl::Error::Custom(format!(
                            "{}: {why}",
                            shader.path
                        ))),
                    ));
                }
            }
        }
        Ok(Cow::Borrowed(shader.source.as_str()))
    }

    fn canonical_path(&self, module_path: &wesl::syntax::ModulePath) -> wesl::syntax::ModulePath {
        match &module_path.origin {
            wesl::syntax::PathOrigin::Package(pkg) if pkg.contains('/') => {
                wesl::syntax::ModulePath {
                    origin: wesl::syntax::PathOrigin::Package(
                        pkg.rsplit('/').next().unwrap().to_string(),
                    ),
                    components: module_path.components.clone(),
                }
            }
            _ => module_path.clone(),
        }
    }

    fn display_name(&self, module_path: &wesl::syntax::ModulePath) -> Option<String> {
        let module_path = self.canonical_path(module_path);
        let asset_id = self.module_path_to_asset_id.get(&module_path)?;
        let shader = self.shaders.get(asset_id)?;
        Some(shader.path.clone())
    }
}

/// kjk: the options every WESL link of the cache starts from. The mangler
/// they name is also the one `VariantUsage` mangles a changed name with.
fn wesl_options() -> wesl::CompileOptions {
    wesl::CompileOptions {
        imports: true,
        condcomp: true,
        visibility: false,
        ..Default::default()
    }
}

/// Type of error returned by a `PipelineCache` when the creation of a GPU pipeline object failed.
#[expect(missing_docs, reason = "Enum variants are self-explanatory")]
#[derive(Error, Debug)]
pub enum ShaderCacheError {
    #[error(
        "Pipeline could not be compiled because the following shader could not be loaded: {0:?}"
    )]
    ShaderNotLoaded(AssetId<Shader>),
    #[error("Failed to process shader:\n{0}")]
    ProcessShaderError(String),
    #[error("Shader import not yet available.")]
    ShaderImportNotYetAvailable,
    /// kjk: an edit replaced a shader while a link of it was made, so the
    /// link was refused and is made again (`insert_compiled_checked`).
    #[error("An edit overtook the shader's link, which is made again.")]
    LinkOvertaken,
    #[error("Could not create shader module: {0}")]
    CreateShaderModule(String),
    /// kjk: the driver refused a pipeline (`PipelineCache`'s
    /// `catch_refused_pipelines`).
    #[error("Could not create pipeline: {0}")]
    CreatePipeline(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_cache() -> ShaderCache<String, ()> {
        ShaderCache::new((), |_, source, _| match source {
            ShaderCacheSource::Wgsl(wgsl) => Ok(wgsl),
            _ => panic!("expected wgsl output"),
        })
    }

    #[test]
    fn import_resolution() {
        let mut cache = test_cache();

        let (maths_id, lighting_id, root_id) = set_test_shaders(&mut cache);

        let compiled = cache
            .get(0, root_id, &[ShaderDefVal::Bool("BRIGHT".into(), true)])
            .unwrap();
        assert!(compiled.contains("fn fragment"));
        assert!(compiled.contains("* 2.0"));
        assert!(compiled.contains("+ 0.1"));

        // kjk: a shader set again with the same declarations queues nothing
        // (`ShaderCache::set_shader`), so each one is set again edited.
        let (_, lighting, _) = test_shaders();
        assert!(cache.set_shader(lighting_id, lighting).is_empty());
        let lighting = Shader::from_wesl(
            "fn brighten(x: f32) -> f32 { return x + 0.2; }",
            "embedded://bevy_pbr/render/lighting.wesl",
        );
        assert!(cache.set_shader(lighting_id, lighting).contains(&0));
        let _ = cache.get(0, root_id, &[ShaderDefVal::Bool("BRIGHT".into(), true)]);
        let maths = Shader::from_wesl(
            "fn double(x: f32) -> f32 { return x * 3.0; }",
            "embedded://bevy_render/maths.wesl",
        );
        assert!(cache.set_shader(maths_id, maths).contains(&0));
    }

    #[test]
    fn constants_module() {
        let mut cache = test_cache();
        let mut shader = Shader::from_wesl(
            r#"
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> scale: f32;
var<uniform> batch: array<vec4<f32>, constants::BATCH_SIZE>;

@fragment
fn fragment() -> @location(0) vec4<f32> {
    return vec4<f32>(scale) + batch[0];
}
"#,
            "shaders/constants_user.wesl",
        );
        shader.shader_defs = vec![ShaderDefVal::UInt("BATCH_SIZE".into(), 4)];
        let id = AssetId::Uuid {
            uuid: bevy_asset::uuid::Uuid::from_u128(7),
        };
        cache.set_shader(id, shader);

        let compiled = cache
            .get(
                0,
                id,
                &[ShaderDefVal::UInt("MATERIAL_BIND_GROUP".into(), 2)],
            )
            .unwrap();
        assert!(compiled.contains("= 2;"));
        assert!(compiled.contains("= 4;"));
    }

    #[test]
    fn compile_error_display_names() {
        let mut cache = test_cache();
        let (maths, _, root) = test_shaders();
        let (maths_id, lighting_id, root_id) = test_ids();
        let broken_lighting = Shader::from_wesl(
            "fn brighten(x: f32) -> f32 { return x + ; }",
            "embedded://bevy_pbr/render/lighting.wesl",
        );
        cache.set_shader(maths_id, maths);
        cache.set_shader(lighting_id, broken_lighting);
        cache.set_shader(root_id, root);

        let error = cache
            .get(0, root_id, &[ShaderDefVal::Bool("BRIGHT".into(), true)])
            .expect_err("syntax error");
        let ShaderCacheError::ProcessShaderError(message) = error else {
            panic!("expected ProcessShaderError, got: {error:?}");
        };
        assert!(message.contains("embedded://bevy_pbr/render/lighting.wesl"));
    }

    #[test]
    fn import_retry() {
        let mut cache = test_cache();
        let (maths, lighting, root) = test_shaders();
        let (maths_id, lighting_id, root_id) = test_ids();

        cache.set_shader(root_id, root);
        assert!(matches!(
            cache.get(0, root_id, &[]),
            Err(ShaderCacheError::ShaderImportNotYetAvailable)
        ));

        cache.set_shader(lighting_id, lighting);
        cache.set_shader(maths_id, maths);
        cache.get(0, root_id, &[]).unwrap();
    }

    fn test_shaders() -> (Shader, Shader, Shader) {
        let maths = Shader::from_wesl(
            "fn double(x: f32) -> f32 { return x * 2.0; }",
            "embedded://bevy_render/maths.wesl",
        );
        let lighting = Shader::from_wesl(
            "fn brighten(x: f32) -> f32 { return x + 0.1; }",
            "embedded://bevy_pbr/render/lighting.wesl",
        );
        let root = Shader::from_wesl(
            r#"
import bevy_pbr::render::lighting::brighten;

@fragment
fn fragment() -> @location(0) vec4<f32> {
    var value = bevy_render::maths::double(1.0);
    @if(BRIGHT) { value = brighten(value); }
    return vec4<f32>(value);
}
"#,
            "shaders/root.wesl",
        );
        (maths, lighting, root)
    }

    fn test_ids() -> (AssetId<Shader>, AssetId<Shader>, AssetId<Shader>) {
        let id = |n| AssetId::Uuid {
            uuid: bevy_asset::uuid::Uuid::from_u128(n),
        };
        (id(1), id(2), id(3))
    }

    #[test]
    fn library_def_scoping() {
        let mut cache = test_cache();
        let id = |n| AssetId::Uuid {
            uuid: bevy_asset::uuid::Uuid::from_u128(n),
        };

        let mut lib_a = Shader::from_wesl(
            "var<uniform> batch_a: array<vec4<f32>, constants::BATCH_SIZE>;",
            "embedded://bevy_a/bindings.wesl",
        );
        lib_a.shader_defs = vec![ShaderDefVal::UInt("BATCH_SIZE".into(), 3)];
        let mut lib_b = Shader::from_wesl(
            "var<uniform> batch_b: array<vec4<f32>, constants::BATCH_SIZE>;",
            "embedded://bevy_b/bindings.wesl",
        );
        lib_b.shader_defs = vec![ShaderDefVal::UInt("BATCH_SIZE".into(), 7)];

        let root_a = Shader::from_wesl(
            r#"
import bevy_a::bindings::batch_a;
@fragment
fn fragment() -> @location(0) vec4<f32> { return batch_a[0]; }
"#,
            "shaders/root_a.wesl",
        );
        let root_b = Shader::from_wesl(
            r#"
import bevy_b::bindings::batch_b;
@fragment
fn fragment() -> @location(0) vec4<f32> { return batch_b[0]; }
"#,
            "shaders/root_b.wesl",
        );

        cache.set_shader(id(1), lib_a);
        cache.set_shader(id(2), lib_b);
        cache.set_shader(id(3), root_a);
        cache.set_shader(id(4), root_b);

        let compiled_a = cache.get(0, id(3), &[]).unwrap();
        let compiled_b = cache.get(1, id(4), &[]).unwrap();
        assert!(compiled_a.contains("= 3;") && !compiled_a.contains("= 7;"));
        assert!(compiled_b.contains("= 7;") && !compiled_b.contains("= 3;"));
    }

    #[test]
    fn cyclic_import_invalidation() {
        let mut cache = test_cache();
        let id = |n| AssetId::Uuid {
            uuid: bevy_asset::uuid::Uuid::from_u128(n),
        };
        let module_a = Shader::from_wesl(
            "import bevy_cycle::b::from_b;\nfn from_a() -> f32 { return 1.0; }",
            "embedded://bevy_cycle/a.wesl",
        );
        let module_b = Shader::from_wesl(
            "import bevy_cycle::a::from_a;\nfn from_b() -> f32 { return 2.0; }",
            "embedded://bevy_cycle/b.wesl",
        );
        cache.set_shader(id(1), module_a);
        cache.set_shader(id(2), module_b);
        let module_a = Shader::from_wesl(
            "import bevy_cycle::b::from_b;\nfn from_a() -> f32 { return 3.0; }",
            "embedded://bevy_cycle/a.wesl",
        );
        cache.set_shader(id(1), module_a);
    }

    fn set_test_shaders(
        cache: &mut ShaderCache<String, ()>,
    ) -> (AssetId<Shader>, AssetId<Shader>, AssetId<Shader>) {
        let (maths, lighting, root) = test_shaders();
        let (maths_id, lighting_id, root_id) = test_ids();
        cache.set_shader(maths_id, maths);
        cache.set_shader(lighting_id, lighting);
        cache.set_shader(root_id, root);
        (maths_id, lighting_id, root_id)
    }
}
