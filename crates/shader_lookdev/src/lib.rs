//! The rewrites of a WESL module's text in kjk's look-dev builds
//! (docs/MAIN-SHADER.md, "In a look-dev build").
//!
//! A program keeps one [`Rewriter`] for each shader cache, and sets what it
//! rewrites with [`Rewriter::set`]. Each time a variant of the chosen shader
//! is linked, the source of each of its modules passes through
//! [`Rewriter::rewrite`] before WESL parses it: the game hands it to the
//! copied shader cache through its hook (`bevy_shader::SourceHook`). The
//! other shaders' links keep their text. Players' builds do not contain
//! this crate.
//!
//! **Soft switches.** A soft switch is a feature switch that only guards
//! statements. In a variant linked with soft switches, an `@if` on a
//! statement that names one becomes an ordinary `if` that tests the
//! switch at run time, with the test the program gives for it. Many
//! materials then share one variant, so an edit compiles a few wide
//! variants in place of one per combination of switches. Only the soft
//! switches that are on in the variant's features are tested at run time,
//! and WESL decides the others as before. Since a soft switch tested at run
//! time is on, what it guards outside functions (imports, declarations,
//! struct members) is declared. It may therefore only appear without a
//! negation there.
//!
//! **Numbers read from a table.** A function is armed with
//! [`Rewriter::arm`] when one
//! of its numbers is first edited. From the next link on, each float number
//! written in an armed function is read from a table on the graphics card
//! ([`NumberTable`]), and a later edit that changes only its numbers writes
//! the table ([`Rewriter::write`]) and compiles nothing: the shader cache
//! compares an armed function's text with its numbers masked
//! ([`Rewriter::compared`]).
//!
//! The text is changed in place, span by span, so that every line keeps
//! its number and an error still points at the line of the file.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use wesl::syntax::{
    Attribute, BinaryOperator, DeclarationKind, Expression, GlobalDeclaration, LiteralExpression,
    Statement, StatementNode, TranslationUnit, UnaryOperator,
};
pub use wesl::syntax::{GlobalDeclarationNode, ModulePath};
pub use wesl::{Feature, Features};
use wgsl_parse::SyntaxNode;

/// The settings of the rewrite, which live with what the main shader is
/// made of, so that a crate without WESL can build them.
pub use main_shader::{Lookdev, NumberTable, SoftSwitch};

/// The look-dev rewrite of one program's shader cache: its settings, the
/// texts already rewritten and the table of the armed functions' numbers.
/// The program hands it to its shader cache's hook, so each app of a
/// process has its own.
#[derive(Default)]
pub struct Rewriter {
    /// The settings, and how many times [`Rewriter::set`] was called, which
    /// are read together.
    settings: RwLock<(u64, Option<Arc<Lookdev>>)>,
    /// The texts already rewritten, by module, source and features.
    rewritten: Mutex<HashMap<u64, Option<Arc<str>>>>,
    table: Mutex<Table>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Rewriter {
    /// A rewrite that changes nothing until [`Rewriter::set`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets what the look-dev rewrites do, or turns them off with `None`.
    /// Variants linked before keep their text: the program queues again
    /// what should change.
    pub fn set(&self, lookdev: Option<Lookdev>) {
        {
            let mut settings = self
                .settings
                .write()
                .unwrap_or_else(PoisonError::into_inner);
            // A rewrite that started before keeps the count it read in its
            // key, so it cannot leave its text in the cache for the new
            // settings.
            *settings = (settings.0 + 1, lookdev.map(Arc::new));
        }
        lock(&self.rewritten).clear();
    }

    /// The look-dev rewrites in force.
    pub fn get(&self) -> Option<Arc<Lookdev>> {
        self.settings_read().1
    }

    /// The count of [`Rewriter::set`] calls and the settings, read at once.
    fn settings_read(&self) -> (u64, Option<Arc<Lookdev>>) {
        self.settings
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn table<R>(&self, f: impl FnOnce(&mut Table) -> R) -> R {
        f(&mut lock(&self.table))
    }

    /// A number that changes whenever a link of the same text with the
    /// same features would give another text: when the settings change, or
    /// when a function is armed or moves in the table. A cache of linked
    /// texts keyed by sources and features must add it to its key. It is
    /// made from the settings and the armed functions themselves, with a
    /// hash whose result never changes, so a cache kept on disk between
    /// runs can use it.
    pub fn fingerprint(&self) -> u64 {
        let mut hasher = Fnv::default();
        self.get().hash(&mut hasher);
        self.table(|table| {
            let mut armed: Vec<_> = table.armed.iter().collect();
            armed.sort();
            armed.hash(&mut hasher);
        });
        hasher.finish()
    }

    /// The armed functions of `module`, by key, with their places.
    fn armed_in(&self, module: &str) -> Vec<(String, (usize, usize))> {
        let mut armed: Vec<_> = self.table(|table| {
            table
                .armed
                .iter()
                .filter(|((armed_in, _), _)| armed_in == module)
                .map(|((_, key), place)| (key.clone(), *place))
                .collect()
        });
        armed.sort();
        armed
    }

    /// Where the numbers of the armed function `function` of `module` are
    /// in the table, and how many it has, or `None` when it is not armed.
    pub fn place(&self, module: &str, function: &str) -> Option<(usize, usize)> {
        self.table(|table| {
            table
                .armed
                .get(&(module.to_string(), function.to_string()))
                .copied()
        })
    }

    /// The source of `module`, rewritten for a link of `root` with `features`,
    /// or `None` when it is left as it is. An error says why a soft switch
    /// cannot become a run-time test, with the line.
    pub fn rewrite(
        &self,
        root: &ModulePath,
        module: &ModulePath,
        source: &str,
        features: &Features,
    ) -> Result<Option<Arc<str>>, String> {
        // What the text is made from is read once, and the key is made of
        // what was read: a link that runs while the settings or the table
        // change keeps a key of its own, and never leaves a text under the
        // key of the new state.
        let (set, Some(lookdev)) = self.settings_read() else {
            return Ok(None);
        };
        if root.to_string() != lookdev.root {
            return Ok(None);
        }
        let module = module.to_string();
        let armed = self.armed_in(&module);
        let key = {
            let mut hasher = std::hash::DefaultHasher::new();
            module.hash(&mut hasher);
            source.hash(&mut hasher);
            armed.hash(&mut hasher);
            set.hash(&mut hasher);
            // Only the switches the text names, and those the rewrite needs to
            // read its tests, change what it gives: the variants of one edit
            // that differ in other switches share a text.
            let needed = |name: &str| {
                mentions(source, name)
                    || name == main_shader::ONE_COMBINATION
                    || lookdev
                        .soft
                        .iter()
                        .any(|soft| soft.when.as_deref() == Some(name))
                    || lookdev
                        .numbers
                        .as_ref()
                        .is_some_and(|numbers| numbers.when == name)
            };
            let mut flags: Vec<_> = features
                .flags
                .iter()
                .filter(|(name, _)| needed(name))
                .collect();
            flags.sort_by(|a, b| a.0.cmp(b.0));
            for (name, feature) in flags {
                name.hash(&mut hasher);
                std::mem::discriminant(feature).hash(&mut hasher);
            }
            hasher.finish()
        };
        if let Some(done) = lock(&self.rewritten).get(&key) {
            return Ok(done.clone());
        }
        let read = lookdev
            .numbers
            .as_ref()
            .filter(|numbers| features.flags.get(&numbers.when) == Some(&Feature::Enable))
            .and_then(|numbers| read_numbers(source, &module, &armed, &lookdev.home, numbers));
        let text = match &read {
            Some(read) => {
                Some(soften(read, &module, &lookdev, features)?.unwrap_or_else(|| read.clone()))
            }
            None => soften(source, &module, &lookdev, features)?,
        }
        .map(Arc::from);
        let mut done = lock(&self.rewritten);
        // The cache holds the texts of the last edits only.
        if done.len() > 4096 {
            done.clear();
        }
        done.insert(key, text.clone());
        Ok(text)
    }

    /// Arms the function `function` of `module` with its numbers `values`, in
    /// the order of its text, or writes them when it is armed with as many.
    /// The next link of a variant that uses it reads them from the table.
    /// A function armed before with more numbers keeps its place. Returns
    /// `false` when the table has no room left (`NumberTable::len`), or when
    /// the settings have no table. A function armed
    /// before with another count is then no longer armed, and keeps its numbers
    /// in its text.
    pub fn arm(&self, module: &str, function: &str, values: &[f32]) -> bool {
        // The table holds as many numbers as the settings give it room for.
        let room = self
            .get()
            .and_then(|lookdev| lookdev.numbers.as_ref().map(|numbers| numbers.len))
            .unwrap_or(0);
        self.table(|table| {
            let key = (module.to_string(), function.to_string());
            if let Some(&(at, len)) = table.armed.get(&key)
                && len == values.len()
            {
                table.values[at..at + len].copy_from_slice(values);
                table.changed = true;
                return true;
            }
            // Fewer numbers than before fit in the function's old place.
            if let Some(&(at, len)) = table.armed.get(&key)
                && values.len() < len
            {
                table.values[at..at + values.len()].copy_from_slice(values);
                table.armed.insert(key, (at, values.len()));
                table.changed = true;
                return true;
            }
            let at = table.values.len();
            if at + values.len() > room {
                table.armed.remove(&key);
                return false;
            }
            table.values.extend_from_slice(values);
            table.armed.insert(key, (at, values.len()));
            table.changed = true;
            true
        })
    }

    /// Writes the numbers of an armed function that has as many. Returns
    /// `false` when it is not armed, or is armed with another count.
    pub fn write(&self, module: &str, function: &str, values: &[f32]) -> bool {
        self.table(|table| {
            let key = (module.to_string(), function.to_string());
            match table.armed.get(&key) {
                Some(&(at, len)) if len == values.len() => {
                    table.values[at..at + len].copy_from_slice(values);
                    table.changed = true;
                    true
                }
                _ => false,
            }
        })
    }

    /// Whether the function `function` of `module` is armed.
    pub fn is_armed(&self, module: &str, function: &str) -> bool {
        self.table(|table| {
            table
                .armed
                .contains_key(&(module.to_string(), function.to_string()))
        })
    }

    /// The armed functions, by module and function key.
    pub fn armed(&self) -> Vec<(String, String)> {
        self.table(|table| table.armed.keys().cloned().collect())
    }

    /// The table's numbers, when they changed since the last call.
    pub fn take_table(&self) -> Option<Vec<f32>> {
        self.table(|table| std::mem::take(&mut table.changed).then(|| table.values.clone()))
    }

    /// The masking assumes that every variant that links `module` reads the
    /// table, so that none of them needs linking again on a number edit. That
    /// holds while only the root of the look-dev settings imports the modules
    /// that have armed functions, and every variant of it has the switch
    /// `NumberTable::when`.
    ///
    /// The text of the function `node` of `source`, as the shader cache
    /// compares it (`bevy_shader::SourceHook::compared`): with its numbers
    /// masked when it is armed in `module` with as many numbers, after a line
    /// that says where they are in the table. That line makes the armed text
    /// differ from the unarmed one even when every number of the function is
    /// `0.0`, and makes a new place in the table count as a change. `earlier`
    /// counts the functions of its name that come before it in the module
    /// ([`FunctionNumbers::key`]).
    pub fn compared(
        &self,
        module: &str,
        source: &str,
        node: &GlobalDeclarationNode,
        earlier: usize,
    ) -> Option<String> {
        let GlobalDeclaration::Function(function) = node.node() else {
            return None;
        };
        let key = format!("{}#{earlier}", function.ident.name());
        let (at, len) = self.table(|table| table.armed.get(&(module.to_string(), key)).copied())?;
        let numbers = numbers_in(function);
        if numbers.len() != len {
            return None;
        }
        Some(format!(
            "// armed at {at}, {len} numbers\n{}",
            masked(source, node, &numbers)
        ))
    }
}

/// `source` with its soft switches turned into run-time tests, or `None`
/// when it names none of them.
pub fn soften(
    source: &str,
    module: &str,
    lookdev: &Lookdev,
    features: &Features,
) -> Result<Option<String>, String> {
    // A soft switch that is off in this variant stays a switch that WESL
    // decides: its material can never have it, and what it guards may not
    // be declared. So does every switch of the main shader in a variant made
    // for one combination (`main_shader::ONE_COMBINATION`). The spare
    // switches, which have a `when`, are still tested there.
    let enabled = |name: &str| features.flags.get(name) == Some(&Feature::Enable);
    let one_combination = enabled(main_shader::ONE_COMBINATION);
    let on: Vec<&SoftSwitch> = lookdev
        .soft
        .iter()
        .filter(|switch| enabled(&switch.name) && (switch.when.is_some() || !one_combination))
        .collect();
    if !on.iter().any(|switch| mentions(source, &switch.name)) {
        return Ok(None);
    }
    // WESL reports a source that does not parse, with its own lines.
    let Ok(unit) = source.parse::<TranslationUnit>() else {
        return Ok(None);
    };
    let home = format!("{}::", lookdev.home);
    let tests: HashMap<&str, String> = on
        .iter()
        .map(|switch| {
            let readable = switch
                .when
                .as_ref()
                .is_none_or(|when| features.flags.get(when) == Some(&Feature::Enable));
            let test = if !readable {
                // The variant cannot read the test, so the switch is off.
                "false".to_owned()
            } else if module == lookdev.home {
                switch.test.replace(&home, "")
            } else {
                switch.test.clone()
            };
            (switch.name.as_str(), test)
        })
        .collect();
    let mut pass = Soften {
        source,
        tests: &tests,
        features,
        functions: functions_of(&unit),
        scopes: vec![globals_of(&unit)],
        edits: Vec::new(),
    };
    pass.unit(&unit)?;
    if pass.edits.is_empty() {
        return Ok(None);
    }
    Ok(Some(apply(source, pass.edits)))
}

/// A replacement of the text from `start` to `end`.
struct Edit {
    start: usize,
    end: usize,
    text: String,
}

/// `source` with `edits`, which do not overlap, applied.
fn apply(source: &str, mut edits: Vec<Edit>) -> String {
    edits.sort_by_key(|edit| (edit.start, edit.end));
    let mut out = String::with_capacity(source.len() + edits.len() * 48);
    let mut at = 0;
    for edit in edits {
        out.push_str(&source[at..edit.start]);
        out.push_str(&edit.text);
        at = edit.end;
    }
    out.push_str(&source[at..]);
    out
}

/// The newlines of `text`, so that a replacement keeps the lines after it
/// where they were.
fn newlines(text: &str) -> String {
    text.chars().filter(|&c| c == '\n').collect()
}

/// What an `@if`, `@elif` or `@else` condition is in a variant: decided,
/// or a run-time test.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Condition {
    True,
    False,
    Test(String),
}

struct Soften<'a> {
    source: &'a str,
    tests: &'a HashMap<&'a str, String>,
    features: &'a Features,
    /// The functions the module declares or imports, which may write what
    /// other code reads, unlike WGSL's own.
    functions: Vec<String>,
    /// The names declared so far, from the module's down to the current
    /// list's.
    scopes: Vec<Vec<String>>,
    edits: Vec<Edit>,
}

impl Soften<'_> {
    /// The line of the byte `at` of the source, from 1.
    fn line(&self, at: usize) -> usize {
        self.source[..at].matches('\n').count() + 1
    }

    fn unit(&mut self, unit: &TranslationUnit) -> Result<(), String> {
        let mut chain = OutsideChain::default();
        for import in &unit.imports {
            chain.check(self, import.attributes(), None)?;
        }
        let mut chain = OutsideChain::default();
        for directive in &unit.global_directives {
            chain.check(self, directive.attributes(), None)?;
        }
        self.declarations(&unit.global_declarations)
    }

    fn declarations(&mut self, declarations: &[GlobalDeclarationNode]) -> Result<(), String> {
        let mut chain = OutsideChain::default();
        // Whether a link of the current chain was kept for sure.
        let mut taken = false;
        for declaration in declarations {
            let at = Some(declaration.span().start);
            chain.check(self, declaration.attributes(), at)?;
            // What WESL drops from the variant is not walked.
            let condition = declaration
                .attributes()
                .iter()
                .find(|attribute| attribute.is_condcomp())
                .map(|attribute| attribute.node());
            let dead = match condition {
                Some(Attribute::If(expression)) => {
                    let decided = self.evaluate(expression)?;
                    taken = decided == Condition::True;
                    decided == Condition::False
                }
                Some(Attribute::Elif(expression)) if !taken => {
                    let decided = self.evaluate(expression)?;
                    taken = decided == Condition::True;
                    decided == Condition::False
                }
                Some(Attribute::Elif(_) | Attribute::Else) => taken,
                _ => {
                    taken = false;
                    false
                }
            };
            if dead {
                continue;
            }
            match declaration.node() {
                GlobalDeclaration::Compound(block) => self.declarations(&block.body)?,
                GlobalDeclaration::Struct(item) => {
                    let mut chain = OutsideChain::default();
                    for member in &item.members {
                        chain.check(self, member.attributes(), Some(member.span().start))?;
                    }
                }
                GlobalDeclaration::Function(function) => {
                    let mut chain = OutsideChain::default();
                    for parameter in &function.parameters {
                        chain.check(self, &parameter.attributes, at)?;
                    }
                    self.scopes.push(
                        function
                            .parameters
                            .iter()
                            .map(|parameter| parameter.ident.name().to_string())
                            .collect(),
                    );
                    let edits = self.edits.len();
                    let done = self.block(&function.body.statements, &[]);
                    self.scopes.pop();
                    done?;
                    // Two blocks that each return, under a switch and under
                    // its opposite, become two run-time `if`s, after which
                    // WGSL sees a path that returns nothing. The zero value
                    // returned before the function's closing brace is never
                    // reached.
                    if self.edits.len() > edits
                        && let Some(ty) = &function.return_type
                    {
                        let end = declaration.span().end - 1;
                        self.edits.push(Edit {
                            start: end,
                            end,
                            text: format!(" return {ty}(); "),
                        });
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// The statements of one list, in order. `outer` holds the statements
    /// that follow, in the lists around it, each block that WESL opens into
    /// its list (an `@if` that a variant decides): a name such a block
    /// declares is seen there too.
    fn block(
        &mut self,
        statements: &[StatementNode],
        outer: &[&[StatementNode]],
    ) -> Result<(), String> {
        self.scopes.push(Vec::new());
        let done = self.list(statements, outer);
        self.scopes.pop();
        done
    }

    fn list(
        &mut self,
        statements: &[StatementNode],
        outer: &[&[StatementNode]],
    ) -> Result<(), String> {
        let mut index = 0;
        while index < statements.len() {
            if matches!(condition_of(&statements[index]), Some(Attribute::If(_))) {
                let mut end = index + 1;
                while end < statements.len()
                    && matches!(
                        condition_of(&statements[end]),
                        Some(Attribute::Elif(_) | Attribute::Else)
                    )
                {
                    end += 1;
                }
                let kept = self.chain(&statements[index..end], &statements[end..], outer)?;
                for link in kept {
                    let names = self.declared(&statements[index + link]);
                    self.declare(names);
                }
                index = end;
            } else {
                self.inside(&statements[index])?;
                if let Statement::Declaration(declaration) = statements[index].node() {
                    self.declare(vec![(declaration.ident.name().to_string(), 0)]);
                }
                index += 1;
            }
        }
        Ok(())
    }

    /// An `@if` with its `@elif` and `@else` statements. `after` holds the
    /// statements that follow it in the same list.
    /// Returns the links that the variant may run, by their index, whose
    /// names the list then declares.
    fn chain(
        &mut self,
        links: &[StatementNode],
        after: &[StatementNode],
        outer: &[&[StatementNode]],
    ) -> Result<Vec<usize>, String> {
        let mut conditions = Vec::with_capacity(links.len());
        let mut soft = false;
        for link in links {
            match condition_of(link) {
                Some(Attribute::If(expression) | Attribute::Elif(expression)) => {
                    soft |= self.names_soft(expression);
                    conditions.push(self.evaluate(expression)?);
                }
                _ => conditions.push(Condition::True),
            }
        }
        let first_live = conditions.iter().find(|c| **c != Condition::False);
        if !soft || !matches!(first_live, Some(Condition::Test(_))) {
            // WESL decides this chain alone, and opens the block it keeps
            // into the list. The links it drops are not walked: they are
            // not in the variant.
            let mut opened = vec![after];
            opened.extend_from_slice(outer);
            let kept = links
                .iter()
                .zip(&conditions)
                .position(|(_, condition)| *condition == Condition::True);
            if let Some(kept) = kept {
                let link = &links[kept];
                match link.node() {
                    Statement::Compound(compound) => self.block(&compound.statements, &opened)?,
                    _ => self.inside(link)?,
                }
            }
            return Ok(kept.into_iter().collect());
        }
        let live: Vec<(&StatementNode, &Condition)> = {
            let mut live = Vec::new();
            for (link, condition) in links.iter().zip(&conditions) {
                if *condition == Condition::False {
                    continue;
                }
                live.push((link, condition));
                if *condition == Condition::True {
                    break;
                }
            }
            live
        };
        let hoisted = self.hoist(&live, after, outer)?;
        let mut emitted = false;
        let mut closed = false;
        for (link, condition) in links.iter().zip(&conditions) {
            let span = link.span();
            if closed || *condition == Condition::False {
                let text = &self.source[span.start..span.end];
                self.edits.push(Edit {
                    start: span.start,
                    end: span.end,
                    text: newlines(text),
                });
                continue;
            }
            let head = match (emitted, condition) {
                (false, Condition::Test(test)) => format!("{hoisted}if ({test})"),
                (true, Condition::Test(test)) => format!("else if ({test})"),
                (_, _) => String::from("else"),
            };
            closed = *condition == Condition::True;
            emitted = true;
            let attribute = link
                .attributes()
                .iter()
                .find(|attribute| attribute.is_condcomp())
                .map(|attribute| attribute.span())
                .unwrap_or_else(|| link.span());
            match link.node() {
                Statement::Compound(compound) => {
                    let lines = newlines(&self.source[attribute.range()]);
                    self.edits.push(Edit {
                        start: attribute.start,
                        end: attribute.end,
                        text: format!("{head}{lines}"),
                    });
                    self.block(&compound.statements, &[])?;
                }
                // Its declaration went above the chain.
                Statement::Declaration(_) if !hoisted.is_empty() => {
                    let lines = newlines(&self.source[attribute.start..span.end]);
                    self.edits.push(Edit {
                        start: attribute.start,
                        end: span.end,
                        text: format!("{head} {{}}{lines}"),
                    });
                }
                _ => {
                    let lines = newlines(&self.source[attribute.range()]);
                    self.edits.push(Edit {
                        start: attribute.start,
                        end: attribute.end,
                        text: format!("{head} {{{lines}"),
                    });
                    self.edits.push(Edit {
                        start: span.end,
                        end: span.end,
                        text: String::from(" }"),
                    });
                    self.inside(link)?;
                }
            }
        }
        let mut kept = Vec::new();
        for (index, condition) in conditions.iter().enumerate() {
            if *condition == Condition::False {
                continue;
            }
            kept.push(index);
            if *condition == Condition::True {
                break;
            }
        }
        Ok(kept)
    }

    /// The names the live links declare in the list around the chain and
    /// that the statements `after` use: a run-time `if` would hide them.
    /// Each goes above the chain, with the value its live link gives it
    /// picked by `select`, and its declaration leaves each link. This
    /// returns the text that goes above the chain, and fails when a name
    /// cannot move: a link that lacks it, or a value that reads what the
    /// link declared before it.
    fn hoist(
        &mut self,
        live: &[(&StatementNode, &Condition)],
        after: &[StatementNode],
        outer: &[&[StatementNode]],
    ) -> Result<String, String> {
        let mut leaked: Vec<(String, usize)> = Vec::new();
        for (link, _) in live {
            for (name, at) in self.declared(link) {
                if !leaked.iter().any(|(known, _)| *known == name)
                    && self.used_after(&name, after, outer)
                {
                    leaked.push((name, at));
                }
            }
        }
        if leaked.is_empty() {
            return Ok(String::new());
        }
        let mut text = String::new();
        let mut removed = Vec::new();
        for (name, at) in leaked.iter() {
            let refuse = |why: &str| {
                Err(format!(
                    "line {}: a soft switch guards the declaration of `{name}`, which the \
                     statements after the block use, so it cannot become a run-time test: \
                     {why}",
                    self.line(*at)
                ))
            };
            let mut values = Vec::new();
            let mut calls = None;
            let mut var = false;
            let mut ty = None;
            for (link, condition) in live {
                // It may move when what the branch does before it cannot
                // change its value: only declarations that move too stand
                // before it, or its value reads nothing that stands before
                // it and calls no function of the module.
                let mut before = Vec::new();
                let mut only_moved = true;
                let mut preceding = String::new();
                let mut found = None;
                for statement in self.flat(link) {
                    if let Statement::Declaration(declaration) = statement.node()
                        && (core::ptr::eq(statement, *link)
                            || !statement.attributes().iter().any(|a| a.is_condcomp()))
                    {
                        let declared = declaration.ident.name().to_string();
                        if declared == *name {
                            found = Some((statement, declaration));
                            break;
                        }
                        only_moved &= leaked.iter().any(|(moved, _)| *moved == declared);
                        before.push(declared);
                    } else {
                        only_moved = false;
                    }
                    preceding += &without_comments(&self.source[statement.span().range()]);
                    preceding.push('\n');
                }
                let Some((statement, declaration)) = found else {
                    return refuse("a branch does not declare it where it can move from");
                };
                if !only_moved && let Some(value) = &declaration.initializer {
                    if let Some(function) = self.calls(value) {
                        return refuse(&format!(
                            "its value calls `{function}` after statements of the branch, \
                             which may change what it returns"
                        ));
                    }
                    // A function of the module called before it may write a
                    // private global that the value reads.
                    if let Some(function) = self.calls_in(&preceding) {
                        return refuse(&format!(
                            "the branch calls `{function}` before it, which may write what \
                             its value reads"
                        ));
                    }
                    let mut read = None;
                    visit_idents(value, &mut |ident| {
                        if read.is_none() && writes(&preceding, ident) {
                            read = Some(ident.to_string());
                        }
                    });
                    if let Some(read) = read {
                        return refuse(&format!(
                            "its value reads `{read}`, which the branch changes before it"
                        ));
                    }
                }
                var |= !matches!(declaration.kind, DeclarationKind::Let);
                if !matches!(
                    declaration.kind,
                    DeclarationKind::Let | DeclarationKind::Var(None)
                ) {
                    return refuse("only `let` and `var` move");
                }
                if declaration.ty.is_some() {
                    ty = declaration.ty.as_ref().map(ToString::to_string);
                }
                let value = match &declaration.initializer {
                    Some(value) => {
                        if let Some(function) = self.calls(value) {
                            calls.get_or_insert(function);
                        }
                        let value = &self.source[value.span().range()];
                        // A name that moves above the chain before it is
                        // read there with the same value.
                        let moved_before = |earlier: &String| {
                            leaked
                                .iter()
                                .take_while(|(moved, _)| moved != name)
                                .any(|(moved, _)| moved == earlier)
                        };
                        if before
                            .iter()
                            .any(|earlier| mentions(value, earlier) && !moved_before(earlier))
                        {
                            return refuse("its value reads a name the branch declares before it");
                        }
                        // On one line, so the lines after keep their numbers,
                        // and without its comments, which would hide the rest
                        // of that line.
                        Some(
                            without_comments(value)
                                .split_whitespace()
                                .collect::<Vec<_>>()
                                .join(" "),
                        )
                    }
                    None => None,
                };
                values.push((value, (*condition).clone()));
                if !core::ptr::eq(statement, *link) {
                    removed.push(statement.span());
                }
            }
            let same = values.iter().all(|(value, _)| *value == values[0].0);
            let closed = live
                .last()
                .is_some_and(|(_, condition)| **condition == Condition::True);
            // Above the chain the value runs on every path, also where no
            // branch runs when the chain has no `@else`.
            if let Some(function) = calls
                && (!same || !closed)
            {
                return refuse(&format!(
                    "its value calls `{function}`, which may write what other code reads, and \
                     above the chain it would run on every path"
                ));
            }
            let falls_back = !closed && self.in_scope(name);
            // A `var` that takes the outer variable's value where no branch
            // runs is a new variable there too, so a later write would miss
            // the outer one.
            if falls_back && var {
                // The statements after the chain, and after the blocks
                // around it that WESL opens.
                let later: String = after
                    .iter()
                    .chain(outer.iter().flat_map(|statements| statements.iter()))
                    .map(|statement| without_comments(&self.source[statement.span().range()]))
                    .collect();
                if writes(&later, name) {
                    return refuse(
                        "it falls back to a variable declared before the chain, which the \
                         statements after it change",
                    );
                }
            }
            if same && !falls_back {
                values.truncate(1);
            }
            // Without an @else, a name declared before the chain keeps its
            // value where no branch runs.
            if falls_back {
                values.push((Some(name.clone()), Condition::True));
            }
            // The last live link is the fallback, and each one before it
            // picks its value when its test holds.
            let mut value = match &values[values.len() - 1].0 {
                Some(value) => value.clone(),
                None if values.iter().all(|(value, _)| value.is_none()) => String::new(),
                None => return refuse("a branch gives it no value"),
            };
            // `select` takes scalars and vectors only.
            let composite = |text: &str| {
                let text = text.trim_start();
                text.starts_with("mat")
                    || text.starts_with("array")
                    || text.chars().next().is_some_and(char::is_uppercase)
            };
            if values.len() > 1
                && (ty.as_deref().is_some_and(composite)
                    || values
                        .iter()
                        .any(|(value, _)| value.as_deref().is_some_and(composite)))
            {
                return refuse(
                    "its value is a matrix, an array or a structure, which `select` cannot pick",
                );
            }
            for (chosen, condition) in values[..values.len() - 1].iter().rev() {
                let (Some(chosen), Condition::Test(test)) = (chosen, condition) else {
                    return refuse("a branch gives it no value");
                };
                value = format!("select({value}, {chosen}, {test})");
            }
            let kind = if var { "var" } else { "let" };
            let ty = ty.map_or_else(String::new, |ty| format!(": {ty}"));
            if value.is_empty() {
                text += &format!("{kind} {name}{ty}; ");
            } else {
                text += &format!("{kind} {name}{ty} = {value}; ");
            }
        }
        for span in removed {
            let gone = &self.source[span.range()];
            self.edits.push(Edit {
                start: span.start,
                end: span.end,
                text: newlines(gone),
            });
        }
        Ok(text)
    }

    fn declare(&mut self, names: Vec<(String, usize)>) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.extend(names.into_iter().map(|(name, _)| name));
        }
    }

    fn in_scope(&self, name: &str) -> bool {
        self.scopes
            .iter()
            .any(|scope| scope.iter().any(|known| known == name))
    }

    /// The statements of a link as WESL puts them in its list: those of a
    /// compound, with the compounds inside it that an `@if` keeps opened in
    /// their place.
    fn flat<'b>(&self, link: &'b StatementNode) -> Vec<&'b StatementNode> {
        let Statement::Compound(compound) = link.node() else {
            return vec![link];
        };
        let mut out = Vec::new();
        for statement in &compound.statements {
            match (statement.node(), condition_of(statement)) {
                (Statement::Compound(_), Some(Attribute::If(expression))) => {
                    match self.evaluate(expression) {
                        Ok(Condition::True) => out.extend(self.flat(statement)),
                        Ok(Condition::False) => {}
                        _ => out.push(statement),
                    }
                }
                _ => out.push(statement),
            }
        }
        out
    }

    /// A function of the module that `text` calls, if any: a name of
    /// `functions`, or a path, followed by `(`.
    fn calls_in(&self, text: &str) -> Option<String> {
        let is_ident = |c: char| c.is_alphanumeric() || c == '_';
        let mut start = None;
        for (at, c) in text
            .char_indices()
            .chain(core::iter::once((text.len(), ' ')))
        {
            if is_ident(c) || c == ':' {
                start.get_or_insert(at);
                continue;
            }
            let Some(from) = start.take() else {
                continue;
            };
            let word = &text[from..at];
            if !text[at..].trim_start().starts_with('(') {
                continue;
            }
            let name = word.rsplit("::").next().unwrap_or(word);
            if word.contains("::") || self.functions.iter().any(|known| known == name) {
                return Some(name.to_string());
            }
        }
        None
    }

    /// The first function of the module's own that `expression` calls.
    fn calls(&self, expression: &Expression) -> Option<String> {
        let mut found = None;
        visit_calls(expression, &mut |call| {
            let name = call.ty.ident.name().to_string();
            if found.is_none() && (call.ty.path.is_some() || self.functions.contains(&name)) {
                found = Some(name);
            }
        });
        found
    }

    /// The names a link declares in the list around its chain, as WESL
    /// puts them there: its own name for a declaration, or the declarations
    /// at the top of a compound, with those of the compounds inside it that
    /// an `@if` keeps or may keep.
    fn declared(&self, statement: &StatementNode) -> Vec<(String, usize)> {
        match statement.node() {
            Statement::Declaration(declaration) => {
                vec![(declaration.ident.name().to_string(), statement.span().start)]
            }
            Statement::Compound(compound) => compound
                .statements
                .iter()
                .flat_map(|inner| match (inner.node(), condition_of(inner)) {
                    (Statement::Declaration(declaration), _) => {
                        vec![(declaration.ident.name().to_string(), inner.span().start)]
                    }
                    (
                        Statement::Compound(_),
                        Some(Attribute::If(expression) | Attribute::Elif(expression)),
                    ) => match self.evaluate(expression) {
                        Ok(Condition::False) => Vec::new(),
                        _ => self.declared(inner),
                    },
                    (Statement::Compound(_), Some(Attribute::Else)) => self.declared(inner),
                    _ => Vec::new(),
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Whether the statements of one list use `name` as it was declared
    /// before them, before any of them declares it again.
    fn used(&self, name: &str, statements: &[StatementNode]) -> bool {
        self.first_use(name, statements) == Use::Read
    }

    /// Whether `after`, then the lists of `outer`, use `name` before they
    /// declare it again.
    fn used_after(&self, name: &str, after: &[StatementNode], outer: &[&[StatementNode]]) -> bool {
        for statements in core::iter::once(after).chain(outer.iter().copied()) {
            match self.first_use(name, statements) {
                Use::Read => return true,
                Use::Declared => return false,
                Use::None => {}
            }
        }
        false
    }

    fn first_use(&self, name: &str, statements: &[StatementNode]) -> Use {
        for statement in statements {
            match self.use_in(name, statement) {
                Use::None => {}
                found => return found,
            }
        }
        Use::None
    }

    fn use_in(&self, name: &str, statement: &StatementNode) -> Use {
        let text = |range: core::ops::Range<usize>| without_comments(&self.source[range]);
        let read = |range: core::ops::Range<usize>| {
            if mentions(&text(range), name) {
                Use::Read
            } else {
                Use::None
            }
        };
        let inner = |statements: &[StatementNode]| {
            if self.used(name, statements) {
                Use::Read
            } else {
                Use::None
            }
        };
        fn first(uses: impl Iterator<Item = Use>) -> Use {
            let mut uses = uses;
            uses.find(|found| *found == Use::Read).unwrap_or(Use::None)
        }
        match statement.node() {
            Statement::Declaration(declaration) => {
                if let Some(value) = &declaration.initializer
                    && mentions(&text(value.span().range()), name)
                {
                    return Use::Read;
                }
                if *declaration.ident.name() == *name && condition_of(statement).is_none() {
                    Use::Declared
                } else {
                    Use::None
                }
            }
            Statement::Compound(compound) => inner(&compound.statements),
            Statement::If(item) => first(
                core::iter::once(read(item.if_clause.expression.span().range()))
                    .chain(core::iter::once(inner(&item.if_clause.body.statements)))
                    .chain(item.else_if_clauses.iter().flat_map(|clause| {
                        [
                            read(clause.expression.span().range()),
                            inner(&clause.body.statements),
                        ]
                    }))
                    .chain(
                        item.else_clause
                            .iter()
                            .map(|clause| inner(&clause.body.statements)),
                    ),
            ),
            Statement::Loop(item) => {
                let mut uses = vec![inner(&item.body.statements)];
                if let Some(continuing) = &item.continuing {
                    uses.push(inner(&continuing.body.statements));
                    if let Some(break_if) = &continuing.break_if {
                        uses.push(read(break_if.expression.span().range()));
                    }
                }
                first(uses.into_iter())
            }
            Statement::While(item) => first(
                [
                    read(item.condition.span().range()),
                    inner(&item.body.statements),
                ]
                .into_iter(),
            ),
            Statement::Switch(item) => first(
                core::iter::once(read(item.expression.span().range())).chain(
                    item.clauses
                        .iter()
                        .map(|clause| inner(&clause.body.statements)),
                ),
            ),
            // The loop's own declaration may hide the name: it is read as a
            // whole, which errs on the side of a use.
            _ => read(statement.span().range()),
        }
    }

    /// The statement lists inside a statement that is not a link of a soft
    /// chain, and the `@if` on parts of statements, which must not name a
    /// soft switch.
    fn inside(&mut self, statement: &StatementNode) -> Result<(), String> {
        let at = statement.span().start;
        match statement.node() {
            Statement::Compound(compound) => self.block(&compound.statements, &[]),
            Statement::If(item) => {
                self.block(&item.if_clause.body.statements, &[])?;
                for clause in &item.else_if_clauses {
                    self.no_soft(&clause.attributes, at)?;
                    self.block(&clause.body.statements, &[])?;
                }
                if let Some(clause) = &item.else_clause {
                    self.no_soft(&clause.attributes, at)?;
                    self.block(&clause.body.statements, &[])?;
                }
                Ok(())
            }
            Statement::Switch(item) => {
                for clause in &item.clauses {
                    self.no_soft(&clause.attributes, at)?;
                    self.block(&clause.body.statements, &[])?;
                }
                Ok(())
            }
            Statement::Loop(item) => {
                self.block(&item.body.statements, &[])?;
                if let Some(continuing) = &item.continuing {
                    self.no_soft(&continuing.attributes, at)?;
                    self.block(&continuing.body.statements, &[])?;
                    if let Some(break_if) = &continuing.break_if {
                        self.no_soft(&break_if.attributes, at)?;
                    }
                }
                Ok(())
            }
            Statement::For(item) => {
                for part in [&item.initializer, &item.update].into_iter().flatten() {
                    self.no_soft(part.attributes(), at)?;
                }
                // The loop's own variable is in scope in its body.
                let own = match item.initializer.as_ref().map(|part| part.node()) {
                    Some(Statement::Declaration(declaration)) => {
                        vec![declaration.ident.name().to_string()]
                    }
                    _ => Vec::new(),
                };
                self.scopes.push(own);
                let done = self.block(&item.body.statements, &[]);
                self.scopes.pop();
                done
            }
            Statement::While(item) => self.block(&item.body.statements, &[]),
            _ => Ok(()),
        }
    }

    /// Fails when one of `attributes` is an `@if` that names a soft switch,
    /// on a part of a statement that cannot become a run-time test.
    fn no_soft(&self, attributes: &[wesl::syntax::AttributeNode], at: usize) -> Result<(), String> {
        for attribute in attributes {
            if let Attribute::If(expression) | Attribute::Elif(expression) = attribute.node()
                && self.names_soft(expression)
            {
                return Err(format!(
                    "line {}: a soft switch guards a part of a statement, which cannot \
                     become a run-time test",
                    self.line(at)
                ));
            }
        }
        Ok(())
    }

    fn names_soft(&self, expression: &Expression) -> bool {
        let mut found = false;
        visit_names(expression, &mut |name, _| {
            found |= self.tests.contains_key(name);
        });
        found
    }

    /// `expression` in this variant: the switches that are not soft take
    /// their value, and the soft ones become their run-time test.
    fn evaluate(&self, expression: &Expression) -> Result<Condition, String> {
        Ok(match expression {
            Expression::Literal(LiteralExpression::Bool(true)) => Condition::True,
            Expression::Literal(LiteralExpression::Bool(false)) => Condition::False,
            Expression::Parenthesized(inner) => self.evaluate(&inner.expression)?,
            Expression::Unary(unary) if unary.operator == UnaryOperator::LogicalNegation => {
                match self.evaluate(&unary.operand)? {
                    Condition::True => Condition::False,
                    Condition::False => Condition::True,
                    Condition::Test(test) => Condition::Test(format!("!({test})")),
                }
            }
            Expression::Binary(binary) => {
                let left = self.evaluate(&binary.left)?;
                let right = self.evaluate(&binary.right)?;
                match binary.operator {
                    BinaryOperator::ShortCircuitAnd => match (left, right) {
                        (Condition::False, _) | (_, Condition::False) => Condition::False,
                        (Condition::True, other) | (other, Condition::True) => other,
                        (Condition::Test(a), Condition::Test(b)) => {
                            Condition::Test(format!("({a}) && ({b})"))
                        }
                    },
                    BinaryOperator::ShortCircuitOr => match (left, right) {
                        (Condition::True, _) | (_, Condition::True) => Condition::True,
                        (Condition::False, other) | (other, Condition::False) => other,
                        (Condition::Test(a), Condition::Test(b)) => {
                            Condition::Test(format!("({a}) || ({b})"))
                        }
                    },
                    _ => return Err(format!("`{expression}` is not a switch condition")),
                }
            }
            Expression::TypeOrIdentifier(ty) => {
                let name = ty.ident.name();
                if let Some(test) = self.tests.get(name.as_str()) {
                    return Ok(Condition::Test(format!("({test})")));
                }
                match self
                    .features
                    .flags
                    .get(name.as_str())
                    .unwrap_or(&self.features.default)
                {
                    Feature::Enable => Condition::True,
                    Feature::Disable => Condition::False,
                    Feature::Keep | Feature::Error => {
                        return Err(format!("the switch `{name}` has no value"));
                    }
                }
            }
            _ => return Err(format!("`{expression}` is not a switch condition")),
        })
    }
}

/// The `@if` chain of declarations outside functions, where a soft switch
/// is on: it may name one only where it is not negated, and no `@elif` or
/// `@else` may follow a condition that names one.
#[derive(Default)]
struct OutsideChain {
    soft_before: bool,
}

impl OutsideChain {
    fn check(
        &mut self,
        pass: &Soften,
        attributes: &[wesl::syntax::AttributeNode],
        at: Option<usize>,
    ) -> Result<(), String> {
        let line = || at.map_or_else(String::new, |at| format!("line {}: ", pass.line(at)));
        for attribute in attributes {
            match attribute.node() {
                Attribute::If(expression) | Attribute::Elif(expression) => {
                    if matches!(attribute.node(), Attribute::Elif(_)) && self.soft_before {
                        return Err(format!(
                            "{}an @elif follows a condition that names a soft switch outside \
                             a function",
                            line()
                        ));
                    }
                    if matches!(attribute.node(), Attribute::If(_)) {
                        self.soft_before = false;
                    }
                    let mut negated = None;
                    visit_names(expression, &mut |name, positive| {
                        if pass.tests.contains_key(name) {
                            self.soft_before = true;
                            if !positive {
                                negated = Some(name.to_string());
                            }
                        }
                    });
                    if let Some(name) = negated {
                        return Err(format!(
                            "{}the soft switch `{name}` is negated outside a function, where \
                             it is always on",
                            line()
                        ));
                    }
                }
                Attribute::Else if self.soft_before => {
                    return Err(format!(
                        "{}an @else follows a condition that names a soft switch outside a \
                         function",
                        line()
                    ));
                }
                _ => {}
            }
        }
        Ok(())
    }
}

/// Calls `visit` with each name of a switch condition and whether it
/// stands without a negation.
fn visit_names(expression: &Expression, visit: &mut impl FnMut(&str, bool)) {
    fn walk(expression: &Expression, positive: bool, visit: &mut impl FnMut(&str, bool)) {
        match expression {
            Expression::Parenthesized(inner) => walk(&inner.expression, positive, visit),
            Expression::Unary(unary) => walk(&unary.operand, !positive, visit),
            Expression::Binary(binary) => {
                walk(&binary.left, positive, visit);
                walk(&binary.right, positive, visit);
            }
            Expression::TypeOrIdentifier(ty) => visit(&ty.ident.name(), positive),
            _ => {}
        }
    }
    walk(expression, true, visit);
}

/// The `@if`, `@elif` or `@else` attribute of a statement.
fn condition_of(statement: &StatementNode) -> Option<&Attribute> {
    statement
        .attributes()
        .iter()
        .map(|attribute| attribute.node())
        .find(|attribute| {
            matches!(
                attribute,
                Attribute::If(_) | Attribute::Elif(_) | Attribute::Else
            )
        })
}

/// Calls `visit` with each function call inside `expression`.
fn visit_calls(expression: &Expression, visit: &mut impl FnMut(&wesl::syntax::FunctionCall)) {
    match expression {
        Expression::Parenthesized(inner) => visit_calls(&inner.expression, visit),
        Expression::NamedComponent(component) => visit_calls(&component.base, visit),
        Expression::Indexing(indexing) => {
            visit_calls(&indexing.base, visit);
            visit_calls(&indexing.index, visit);
        }
        Expression::Unary(unary) => visit_calls(&unary.operand, visit),
        Expression::Binary(binary) => {
            visit_calls(&binary.left, visit);
            visit_calls(&binary.right, visit);
        }
        Expression::FunctionCall(call) => {
            visit(call);
            for argument in &call.arguments {
                visit_calls(argument, visit);
            }
        }
        Expression::Literal(_) | Expression::TypeOrIdentifier(_) => {}
    }
}

/// Calls `visit` with each name that `expression` reads.
fn visit_idents(expression: &Expression, visit: &mut impl FnMut(&str)) {
    match expression {
        Expression::Parenthesized(inner) => visit_idents(&inner.expression, visit),
        Expression::NamedComponent(component) => visit_idents(&component.base, visit),
        Expression::Indexing(indexing) => {
            visit_idents(&indexing.base, visit);
            visit_idents(&indexing.index, visit);
        }
        Expression::Unary(unary) => visit_idents(&unary.operand, visit),
        Expression::Binary(binary) => {
            visit_idents(&binary.left, visit);
            visit_idents(&binary.right, visit);
        }
        Expression::FunctionCall(call) => {
            for argument in &call.arguments {
                visit_idents(argument, visit);
            }
        }
        Expression::TypeOrIdentifier(ty) => visit(&ty.ident.name()),
        Expression::Literal(_) => {}
    }
}

/// Every name a module declares outside its functions, and every name it
/// imports.
fn globals_of(unit: &TranslationUnit) -> Vec<String> {
    fn declared(declarations: &[GlobalDeclarationNode], names: &mut Vec<String>) {
        for declaration in declarations {
            if let GlobalDeclaration::Compound(block) = declaration.node() {
                declared(&block.body, names);
            } else if let Some(ident) = declaration.ident() {
                names.push(ident.name().to_string());
            }
        }
    }
    let mut names = functions_of(unit);
    declared(&unit.global_declarations, &mut names);
    names
}

/// The names of the functions a module declares and of every name it
/// imports.
fn functions_of(unit: &TranslationUnit) -> Vec<String> {
    fn imported(content: &wesl::syntax::ImportContent, names: &mut Vec<String>) {
        match content {
            wesl::syntax::ImportContent::Item(item) => {
                let ident = item.rename.as_ref().unwrap_or(&item.ident);
                names.push(ident.name().to_string());
            }
            wesl::syntax::ImportContent::Collection(imports) => {
                for import in imports {
                    imported(&import.content, names);
                }
            }
        }
    }
    fn declared(declarations: &[GlobalDeclarationNode], names: &mut Vec<String>) {
        for declaration in declarations {
            match declaration.node() {
                GlobalDeclaration::Function(function) => {
                    names.push(function.ident.name().to_string());
                }
                GlobalDeclaration::Compound(block) => declared(&block.body, names),
                _ => {}
            }
        }
    }
    let mut names = Vec::new();
    for import in &unit.imports {
        imported(&import.content, &mut names);
    }
    declared(&unit.global_declarations, &mut names);
    names
}

/// What a statement does with a name declared before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Use {
    None,
    Read,
    Declared,
}

/// `text` without its `//` and `/* */` comments.
pub fn without_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('/') {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        if tail.starts_with("//") {
            rest = tail.find('\n').map_or("", |end| &tail[end..]);
        } else if tail.starts_with("/*") {
            // WGSL's block comments nest.
            let mut depth = 0usize;
            let mut at = 0;
            rest = "";
            while at < tail.len() {
                if tail[at..].starts_with("/*") {
                    depth += 1;
                    at += 2;
                } else if tail[at..].starts_with("*/") {
                    depth -= 1;
                    at += 2;
                    if depth == 0 {
                        rest = &tail[at..];
                        break;
                    }
                } else {
                    at += tail[at..].chars().next().map_or(1, char::len_utf8);
                }
            }
        } else {
            out.push('/');
            rest = &tail[1..];
        }
    }
    out.push_str(rest);
    out
}

/// Whether `text` holds `name` as a whole identifier.
fn mentions(text: &str, name: &str) -> bool {
    occurrences(text, name).next().is_some()
}

/// Where `text` holds `name` as a whole identifier. A field or a swizzle
/// after a `.`, such as the `a` of `colour.a`, is not the name.
fn occurrences<'t>(text: &'t str, name: &'t str) -> impl Iterator<Item = usize> + 't {
    let is_ident = |c: char| c.is_alphanumeric() || c == '_';
    text.match_indices(name).filter_map(move |(at, _)| {
        let before = text[..at].trim_end().chars().next_back();
        let after = text[at + name.len()..].chars().next();
        (!text[..at].chars().next_back().is_some_and(is_ident)
            && before != Some('.')
            && !after.is_some_and(is_ident))
        .then_some(at)
    })
}

/// Whether `text` may change the variable `name`: it assigns to it or to
/// a part of it, steps it with `++` or `--`, or takes its address.
fn writes(text: &str, name: &str) -> bool {
    occurrences(text, name).any(|at| {
        if text[..at].trim_end().ends_with('&') && !text[..at].trim_end().ends_with("&&") {
            return true;
        }
        // Past the fields and indices that follow it.
        let mut rest = text[at + name.len()..].trim_start();
        loop {
            if let Some(field) = rest.strip_prefix('.') {
                let field = field.trim_start();
                let end = field
                    .find(|c: char| !(c.is_alphanumeric() || c == '_'))
                    .unwrap_or(field.len());
                rest = field[end..].trim_start();
            } else if rest.starts_with('[') {
                let mut depth = 0usize;
                let mut end = rest.len();
                for (i, c) in rest.char_indices() {
                    match c {
                        '[' => depth += 1,
                        ']' => {
                            depth -= 1;
                            if depth == 0 {
                                end = i + 1;
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                rest = rest[end..].trim_start();
            } else {
                break;
            }
        }
        rest.starts_with("++")
            || rest.starts_with("--")
            || (rest.starts_with('=') && !rest.starts_with("=="))
            || ["+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>="]
                .iter()
                .any(|op| rest.starts_with(op))
    })
}

/// The armed functions and their numbers.
#[derive(Default)]
struct Table {
    /// Where each armed function's numbers start in `values`, and how many
    /// it has, by module and function key ([`FunctionNumbers::key`]).
    armed: HashMap<(String, String), (usize, usize)>,
    values: Vec<f32>,
    /// Whether `values` changed since [`Rewriter::take_table`].
    changed: bool,
}

/// `source` with the numbers of its armed functions read from the table,
/// or `None` when `module` has no armed function. A function whose count of
/// numbers is not the one it was armed with keeps its numbers: the program
/// arms it again before the next link.
fn read_numbers(
    source: &str,
    module: &str,
    armed: &[(String, (usize, usize))],
    home: &str,
    numbers: &NumberTable,
) -> Option<String> {
    if armed.is_empty() {
        return None;
    }
    let unit: TranslationUnit = source.parse().ok()?;
    let array = if module == home {
        numbers.array.replace(&format!("{home}::"), "")
    } else {
        numbers.array.clone()
    };
    let mut edits = Vec::new();
    for_functions(&unit.global_declarations, &mut |key, _, function| {
        let Some(&(_, (at, len))) = armed.iter().find(|(armed_key, _)| *armed_key == key) else {
            return;
        };
        let spans = numbers_in(function);
        if spans.len() != len {
            return;
        }
        for (index, (span, _)) in spans.iter().enumerate() {
            edits.push(Edit {
                start: span.start,
                end: span.end,
                text: format!("{array}[{}]", numbers.first + at + index),
            });
        }
    });
    (!edits.is_empty()).then(|| apply(source, edits))
}

/// The 64-bit FNV-1a hash, whose result is the same in every run and with
/// every toolchain.
struct Fnv(u64);

impl Default for Fnv {
    fn default() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
}

impl Hasher for Fnv {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 = (self.0 ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
}

/// One function of a module, with its numbers.
#[derive(Clone, Debug, PartialEq)]
pub struct FunctionNumbers {
    /// The function's key: its name, then `#` and how many functions of
    /// that name come before it in the module (`shade#0`), since `@if` may
    /// give a module two functions of one name.
    pub key: String,
    /// The function's text as `wgsl_parse` prints it, with every number
    /// that the table would hold written as `0.0`. Two versions of the
    /// function with the same masked text differ only by those numbers.
    pub masked: String,
    /// Those numbers, in the order of the text.
    pub values: Vec<f32>,
}

/// Every function of a module's source with its numbers, or `None` when
/// the source does not parse.
pub fn numbers_of(source: &str) -> Option<Vec<FunctionNumbers>> {
    let unit: TranslationUnit = source.parse().ok()?;
    let mut out = Vec::new();
    for_functions(&unit.global_declarations, &mut |key, node, function| {
        let numbers = numbers_in(function);
        out.push(FunctionNumbers {
            key,
            masked: masked(source, node, &numbers),
            values: numbers.iter().map(|(_, value)| *value).collect(),
        });
    });
    Some(out)
}

/// What an edit of a module did to the table of numbers ([`Edits::edited`]).
#[derive(Clone, Debug, PartialEq)]
pub enum Edited {
    /// The numbers of an armed function were written to the table, and
    /// nothing compiles for them.
    Written { function: String },
    /// A function whose numbers alone changed now reads its `count` numbers
    /// from the table. This edit compiles it once.
    Armed { function: String, count: usize },
    /// An armed function whose code changed is armed again with its new
    /// numbers. It compiles, and then reads them from the table.
    ArmedAgain { function: String },
    /// The table had no room for the function, so it keeps its numbers in
    /// its text. `was_armed`: it was armed and its code changed.
    Full { function: String, was_armed: bool },
}

/// The last text of each module's file that parsed, which the next edit of
/// the file is compared with.
///
/// A save that does not parse, such as a typo in progress or a file caught
/// half written, changes nothing in the table. The next save that parses
/// is compared with the last text that parsed, so it takes every change
/// since then: an armed function's new numbers are written, and an armed
/// function whose code or count of numbers changed is armed again.
#[derive(Default)]
pub struct Edits {
    parsed: HashMap<String, String>,
}

impl Edits {
    /// Called with the old and the new text of the file `file` of `module`,
    /// before the shader is replaced. `old` is the text compiled last, which
    /// counts only when no text of the file parsed before. A function whose
    /// numbers alone changed is armed, or has its numbers written when it
    /// is armed already. An armed function whose code changed is armed
    /// again with its new numbers.
    pub fn edited(
        &mut self,
        rewriter: &Rewriter,
        module: &str,
        file: &str,
        old: &str,
        new: &str,
    ) -> Vec<Edited> {
        if !self.parsed.contains_key(file) && numbers_of(old).is_some() {
            self.parsed.insert(file.to_owned(), old.to_owned());
        }
        let Some(new) = numbers_of(new).map(|numbers| (new, numbers)) else {
            return Vec::new();
        };
        let Some(old) = self.parsed.insert(file.to_owned(), new.0.to_owned()) else {
            return Vec::new();
        };
        let Some(old) = numbers_of(&old) else {
            return Vec::new();
        };
        let old: HashMap<&str, &FunctionNumbers> =
            old.iter().map(|f| (f.key.as_str(), f)).collect();
        let mut done = Vec::new();
        for function in &new.1 {
            let armed = rewriter.is_armed(module, &function.key);
            let key = function.key.clone();
            match old.get(function.key.as_str()) {
                Some(before) if before.masked == function.masked => {
                    if before.values == function.values {
                        continue;
                    }
                    if armed && rewriter.write(module, &function.key, &function.values) {
                        done.push(Edited::Written { function: key });
                    } else if rewriter.arm(module, &function.key, &function.values) {
                        done.push(Edited::Armed {
                            function: key,
                            count: function.values.len(),
                        });
                    } else {
                        done.push(Edited::Full {
                            function: key,
                            was_armed: false,
                        });
                    }
                }
                _ if armed => {
                    if rewriter.arm(module, &function.key, &function.values) {
                        done.push(Edited::ArmedAgain { function: key });
                    } else {
                        done.push(Edited::Full {
                            function: key,
                            was_armed: true,
                        });
                    }
                }
                _ => {}
            }
        }
        done
    }
}

/// Calls `visit` with each function of `declarations`, inside `@if` blocks
/// too, with its key.
fn for_functions(
    declarations: &[GlobalDeclarationNode],
    visit: &mut impl FnMut(String, &GlobalDeclarationNode, &wesl::syntax::Function),
) {
    fn walk(
        declarations: &[GlobalDeclarationNode],
        seen: &mut HashMap<String, usize>,
        visit: &mut impl FnMut(String, &GlobalDeclarationNode, &wesl::syntax::Function),
    ) {
        for declaration in declarations {
            match declaration.node() {
                GlobalDeclaration::Function(function) => {
                    let name = function.ident.name().to_string();
                    let count = seen.entry(name.clone()).or_default();
                    let key = format!("{name}#{count}");
                    *count += 1;
                    visit(key, declaration, function);
                }
                GlobalDeclaration::Compound(block) => walk(&block.body, seen, visit),
                _ => {}
            }
        }
    }
    walk(declarations, &mut HashMap::default(), visit);
}

/// The function `node` of `source` printed with each of `numbers` as `0.0`.
fn masked(
    source: &str,
    node: &GlobalDeclarationNode,
    numbers: &[(wgsl_parse::span::Span, f32)],
) -> String {
    let span = node.span();
    let edits = numbers
        .iter()
        .map(|(number, _)| Edit {
            start: number.start - span.start,
            end: number.end - span.start,
            text: String::from("0.0"),
        })
        .collect();
    let text = apply(&source[span.range()], edits);
    match text.parse::<GlobalDeclaration>() {
        Ok(declaration) => declaration.to_string(),
        Err(_) => node.to_string(),
    }
}

/// The numbers the table would hold for `function`: each float number in
/// its statements, in the order of the text, but those of a `const`
/// declaration or a `const_assert`, whose values WGSL needs as it compiles.
fn numbers_in(function: &wesl::syntax::Function) -> Vec<(wgsl_parse::span::Span, f32)> {
    let mut numbers = Vec::new();
    for statement in &function.body.statements {
        statement_numbers(statement, &mut numbers);
    }
    numbers.sort_by_key(|(span, _)| span.start);
    numbers
}

fn statement_numbers(statement: &StatementNode, out: &mut Vec<(wgsl_parse::span::Span, f32)>) {
    let list = |statements: &[StatementNode], out: &mut Vec<_>| {
        for statement in statements {
            statement_numbers(statement, out);
        }
    };
    match statement.node() {
        Statement::Compound(compound) => list(&compound.statements, out),
        Statement::Assignment(item) => {
            expression_numbers(&item.lhs, out);
            expression_numbers(&item.rhs, out);
        }
        Statement::If(item) => {
            expression_numbers(&item.if_clause.expression, out);
            list(&item.if_clause.body.statements, out);
            for clause in &item.else_if_clauses {
                expression_numbers(&clause.expression, out);
                list(&clause.body.statements, out);
            }
            if let Some(clause) = &item.else_clause {
                list(&clause.body.statements, out);
            }
        }
        Statement::Switch(item) => {
            expression_numbers(&item.expression, out);
            for clause in &item.clauses {
                list(&clause.body.statements, out);
            }
        }
        Statement::Loop(item) => {
            list(&item.body.statements, out);
            if let Some(continuing) = &item.continuing {
                list(&continuing.body.statements, out);
                if let Some(break_if) = &continuing.break_if {
                    expression_numbers(&break_if.expression, out);
                }
            }
        }
        Statement::For(item) => {
            for part in [&item.initializer, &item.update].into_iter().flatten() {
                statement_numbers(part, out);
            }
            if let Some(condition) = &item.condition {
                expression_numbers(condition, out);
            }
            list(&item.body.statements, out);
        }
        Statement::While(item) => {
            expression_numbers(&item.condition, out);
            list(&item.body.statements, out);
        }
        Statement::Return(item) => {
            if let Some(value) = &item.expression {
                expression_numbers(value, out);
            }
        }
        Statement::FunctionCall(item) => {
            for argument in &item.call.arguments {
                expression_numbers(argument, out);
            }
        }
        Statement::Declaration(declaration) => {
            if declaration.kind != DeclarationKind::Const
                && let Some(value) = &declaration.initializer
            {
                expression_numbers(value, out);
            }
        }
        Statement::Void
        | Statement::Increment(_)
        | Statement::Decrement(_)
        | Statement::Break(_)
        | Statement::Continue(_)
        | Statement::Discard(_)
        | Statement::ConstAssert(_) => {}
    }
}

fn expression_numbers(
    expression: &wesl::syntax::ExpressionNode,
    out: &mut Vec<(wgsl_parse::span::Span, f32)>,
) {
    match expression.node() {
        Expression::Literal(LiteralExpression::AbstractFloat(value)) => {
            out.push((expression.span(), *value as f32));
        }
        Expression::Literal(LiteralExpression::F32(value)) => {
            out.push((expression.span(), *value));
        }
        Expression::Literal(_) | Expression::TypeOrIdentifier(_) => {}
        Expression::Parenthesized(inner) => expression_numbers(&inner.expression, out),
        Expression::NamedComponent(component) => expression_numbers(&component.base, out),
        Expression::Indexing(indexing) => {
            expression_numbers(&indexing.base, out);
            expression_numbers(&indexing.index, out);
        }
        Expression::Unary(unary) => expression_numbers(&unary.operand, out),
        Expression::Binary(binary) => {
            expression_numbers(&binary.left, out);
            expression_numbers(&binary.right, out);
        }
        Expression::FunctionCall(call) => {
            for argument in &call.arguments {
                expression_numbers(argument, out);
            }
        }
    }
}
