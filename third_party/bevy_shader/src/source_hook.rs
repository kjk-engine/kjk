//! kjk: a hook that a program sets on one shader cache
//! (`ShaderCache::set_source_hook`) to change the text of a WESL module for
//! one link, and the text an edit compares a function by. kjk's look-dev
//! build sets one (`crates/shader_lookdev`). A cache without a hook links
//! and compares every module as it is.

use alloc::{string::String, sync::Arc};
use wesl::Features;
use wesl::syntax::{GlobalDeclarationNode, ModulePath};

/// What a program changes in the shader cache's links and comparisons.
/// The hook belongs to one cache, so another app in the same process is
/// not affected.
pub trait SourceHook: Send + Sync + 'static {
    /// The text of `module`, whose source is `source`, for a link of the
    /// root module `root` with `features`, or `None` to link `source` as it
    /// is. An error fails the link, with the shader's path before it.
    fn rewrite(
        &self,
        root: &ModulePath,
        module: &ModulePath,
        source: &str,
        features: &Features,
    ) -> Result<Option<Arc<str>>, String>;

    /// The text that an edit of `module` compares the function `node` of
    /// `source` by, or `None` for its own text as `wgsl_parse` prints it.
    /// `earlier` counts the functions of the same name that come before it
    /// in the module, as `@if` may give a module two of one name. A
    /// function whose compared text is the same before and after an edit
    /// counts as unchanged, and the variants that use it are kept.
    fn compared(
        &self,
        module: &str,
        source: &str,
        node: &GlobalDeclarationNode,
        earlier: usize,
    ) -> Option<String>;

    /// Whether `compared` may give another text for a function of `module`.
    /// Only those modules are read as they load, so that the first edit
    /// compares against the texts of that time. By default every module.
    fn compares(&self, module: &str) -> bool {
        let _ = module;
        true
    }
}
