//! A lazy, read-only provider of module resources for
//! [`crate::resolver::Resolver`].
//!
//! New maps are stored as recipes (`maps/<module>.toml`) instead of copied
//! game files. A provider attached to a resolver lists those maps in
//! [`crate::resolver::Resolver::all_modules`], and
//! [`crate::resolver::Resolver::with_module`] mounts one at the rank of a
//! `.mod` file ([`Rank::Erf2`]). The provider builds each room only when a
//! lookup first asks for one of its files.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use fmt_odyssey::ResType;

use crate::resolver::{Layer, LayerProblem, Location, Rank, ResKey};

/// One resource produced by a [`ResourceProvider`].
#[derive(Debug, Clone)]
pub struct ProvidedResource {
    pub resref: String,
    pub restype: ResType,
    pub bytes: Arc<[u8]>,
}

/// Static description of one lazily built part of a provided module, such as
/// one room of a map recipe.
#[derive(Debug, Clone)]
pub struct PartSpec {
    /// Resource keys known before this part is built, in lowercase resref
    /// form (for example `<room>.mdl`, `<room>.mdx`, `<room>.wok`).
    pub known_keys: Vec<ResKey>,
    /// Resource types this part may also emit under names discovered only
    /// when it is built (for example duplicate lightmaps or Jedi Academy room
    /// textures). Empty when [`Self::known_keys`] is exhaustive.
    pub dynamic_types: Vec<ResType>,
    /// Lowercase resref prefixes that every dynamic resource of this part
    /// begins with. When non-empty, lookups for other resrefs skip building
    /// this part.
    pub dynamic_prefixes: Vec<String>,
}

impl PartSpec {
    /// Whether this part can dynamically produce `key` (outside
    /// [`Self::known_keys`]).
    pub(crate) fn may_provide_dynamic(&self, key: &ResKey) -> bool {
        if !self.dynamic_types.contains(&key.1) {
            return false;
        }
        self.dynamic_prefixes.is_empty()
            || self
                .dynamic_prefixes
                .iter()
                .any(|prefix| key.0.starts_with(prefix))
    }
}

/// Static description of one module served by a [`ResourceProvider`],
/// returned without building any room.
#[derive(Debug, Clone)]
pub struct ModuleManifest {
    /// The module's lowercase name.
    pub module: String,
    /// Resource keys served by [`ResourceProvider::build_meta`] (for example
    /// `module.ifo`, `<module>.lyt`, `<module>.vis`).
    pub meta_keys: Vec<ResKey>,
    /// One entry for each lazily built part (for example each room of a map).
    pub parts: Vec<PartSpec>,
}

/// A lazy, read-only source of module resources attached to a
/// [`crate::resolver::Resolver`].
///
/// The resolver never calls [`Self::build_meta`] or [`Self::build_part`]
/// until a caller opens a module with
/// [`crate::resolver::Resolver::with_module`] and asks for a resource that
/// the module may serve.
pub trait ResourceProvider: Send + Sync + fmt::Debug {
    /// Every module name this provider serves, in lowercase.
    fn modules(&self) -> Vec<String>;

    /// Whether this provider serves `module` (compared without case).
    fn has_module(&self, module: &str) -> bool {
        self.modules()
            .iter()
            .any(|name| name.eq_ignore_ascii_case(module))
    }

    /// Lightweight manifest of `module`'s lazy parts, without building any
    /// room. Returns `None` when this provider does not serve `module`.
    fn describe(&self, module: &str) -> Option<ModuleManifest>;

    /// Builds the module's metadata resources (`module.ifo`, `<module>.lyt`,
    /// `<module>.vis`) without building any room.
    fn build_meta(&self, module: &str) -> Result<Vec<ProvidedResource>, String>;

    /// Builds part `part` of `module` (one room's copy and its textures and
    /// lightmaps).
    fn build_part(&self, module: &str, part: usize) -> Result<Vec<ProvidedResource>, String>;
}

/// One provided module mounted on a [`crate::resolver::Resolver`] at
/// [`Rank::Erf2`]. Cloning a resolver shares the `OnceLock` cells so each
/// part builds at most once.
#[derive(Debug)]
pub struct MountedProvider {
    provider: Arc<dyn ResourceProvider>,
    manifest: ModuleManifest,
    meta: OnceLock<Arc<Layer>>,
    parts: Vec<OnceLock<Arc<Layer>>>,
    problems: Mutex<Vec<LayerProblem>>,
}

impl MountedProvider {
    pub(crate) fn new(
        provider: Arc<dyn ResourceProvider>,
        manifest: ModuleManifest,
    ) -> MountedProvider {
        let parts = (0..manifest.parts.len()).map(|_| OnceLock::new()).collect();
        MountedProvider {
            provider,
            manifest,
            meta: OnceLock::new(),
            parts,
            problems: Mutex::new(Vec::new()),
        }
    }

    /// The lowercase name of the mounted module.
    pub fn module(&self) -> &str {
        &self.manifest.module
    }

    /// Any build errors recorded while lazily materializing this module.
    pub fn problems(&self) -> Vec<LayerProblem> {
        self.problems
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn record_problem(&self, source: String, problem: String) {
        self.problems
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(LayerProblem { source, problem });
    }

    fn meta_layer_name(&self) -> String {
        format!("modules/{}.mod", self.manifest.module)
    }

    fn part_layer_name(&self, index: usize) -> String {
        format!("modules/{}.mod#part{index}", self.manifest.module)
    }

    fn build_layer(
        &self,
        name: String,
        built: Result<Vec<ProvidedResource>, String>,
    ) -> Arc<Layer> {
        let mut resources = BTreeMap::new();
        match built {
            Ok(items) => {
                for item in items {
                    let resref = item.resref.to_ascii_lowercase();
                    let size = item.bytes.len() as u64;
                    let path = PathBuf::from(format!("{name}/{resref}.{}", item.restype.0));
                    resources
                        .entry((resref, item.restype))
                        .or_insert_with(|| Location::held_span(path, item.bytes, 0, size));
                }
            }
            Err(problem) => self.record_problem(name.clone(), problem),
        }
        Arc::new(Layer {
            name,
            rank: Rank::Erf2,
            resources,
            hidden: BTreeSet::new(),
        })
    }

    pub(crate) fn meta_layer(&self) -> &Layer {
        self.meta.get_or_init(|| {
            self.build_layer(
                self.meta_layer_name(),
                self.provider.build_meta(&self.manifest.module),
            )
        })
    }

    pub(crate) fn part_layer(&self, index: usize) -> &Layer {
        self.parts[index].get_or_init(|| {
            self.build_layer(
                self.part_layer_name(index),
                self.provider.build_part(&self.manifest.module, index),
            )
        })
    }

    /// Finds `key` in this mounted module, building only the metadata or the
    /// part that can supply it.
    pub(crate) fn find(&self, key: &ResKey) -> Option<(&Layer, &Location)> {
        if self.manifest.meta_keys.contains(key) {
            let layer = self.meta_layer();
            if let Some(location) = layer.resources.get(key) {
                return Some((layer, location));
            }
        }
        for (index, spec) in self.manifest.parts.iter().enumerate().rev() {
            if spec.known_keys.contains(key) {
                let layer = self.part_layer(index);
                if let Some(location) = layer.resources.get(key) {
                    return Some((layer, location));
                }
            }
        }
        // Check parts that are already materialized first (the common case
        // when a room's model has just been read and its textures/lightmaps
        // are requested next).
        for cell in self.parts.iter().rev() {
            if let Some(layer) = cell.get()
                && let Some(location) = layer.resources.get(key)
            {
                return Some((&**layer, location));
            }
        }
        // Only materialize remaining parts whose dynamic spec matches `key`.
        for (index, (spec, cell)) in self
            .manifest
            .parts
            .iter()
            .zip(&self.parts)
            .enumerate()
            .rev()
        {
            if cell.get().is_some() {
                continue;
            }
            if spec.may_provide_dynamic(key) {
                let layer = self.part_layer(index);
                if let Some(location) = layer.resources.get(key) {
                    return Some((layer, location));
                }
            }
        }
        None
    }

    /// Returns the slot index of `layer` inside this mounted module (0 for
    /// metadata, `1 + part` for a part layer), for `txi_beside` ordering.
    pub(crate) fn layer_slot(&self, layer: &Layer) -> Option<usize> {
        if let Some(meta) = self.meta.get()
            && std::ptr::eq(&**meta, layer)
        {
            return Some(0);
        }
        for (index, cell) in self.parts.iter().enumerate() {
            if let Some(part) = cell.get()
                && std::ptr::eq(&**part, layer)
            {
                return Some(index + 1);
            }
        }
        None
    }

    /// Number of slots (`1 + parts.len()`), for ordering multiple mounted
    /// providers.
    pub(crate) fn slot_count(&self) -> usize {
        1 + self.parts.len()
    }

    /// Known resource names of `restype` without building unbuilt parts, plus
    /// any dynamic resource names from parts already materialized.
    pub(crate) fn names(&self, restype: ResType) -> Vec<String> {
        let mut out = Vec::new();
        for (resref, kind) in &self.manifest.meta_keys {
            if *kind == restype {
                out.push(resref.clone());
            }
        }
        for (spec, cell) in self.manifest.parts.iter().zip(&self.parts) {
            if let Some(layer) = cell.get() {
                for (resref, kind) in layer.resources.keys() {
                    if *kind == restype {
                        out.push(resref.clone());
                    }
                }
            } else {
                for (resref, kind) in &spec.known_keys {
                    if *kind == restype {
                        out.push(resref.clone());
                    }
                }
            }
        }
        out
    }

    /// Every layer already materialized in this mounted module (lowest to
    /// highest), plus the metadata layer when materialized.
    pub(crate) fn materialized_layers(&self) -> Vec<&Layer> {
        let mut layers = Vec::new();
        if let Some(meta) = self.meta.get() {
            layers.push(&**meta);
        }
        for cell in &self.parts {
            if let Some(part) = cell.get() {
                layers.push(&**part);
            }
        }
        layers
    }

    /// Shared handles to the metadata layer (materializing metadata only,
    /// never rooms) and any already-materialized part layers, for
    /// `Resolver::every_layer`.
    pub(crate) fn shared_meta_and_built(&self) -> Vec<Arc<Layer>> {
        let mut layers = vec![Arc::clone(self.meta.get_or_init(|| {
            self.build_layer(
                self.meta_layer_name(),
                self.provider.build_meta(&self.manifest.module),
            )
        }))];
        for cell in &self.parts {
            if let Some(part) = cell.get() {
                layers.push(Arc::clone(part));
            }
        }
        layers
    }
}
