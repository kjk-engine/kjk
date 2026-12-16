//! kjk: the rewrites of a WESL module's text in a look-dev build.
//!
//! The program sets what to rewrite with [`set`]. Each time a variant of
//! the chosen shader is linked, the source of each of its modules passes
//! through [`rewrite`] before WESL parses it. The other shaders' links keep
//! their text. A build without the `lookdev` feature has none of this.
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
//! **Numbers read from a table.** A function is armed with [`arm`] when one
//! of its numbers is first edited. From the next link on, each float number
//! written in an armed function is read from a table on the graphics card
//! ([`NumberTable`]), and a later edit that changes only its numbers writes
//! the table ([`write`]) and compiles nothing: the shader cache compares an
//! armed function's text with its numbers masked (`declarations.rs`).
//!
//! The text is changed in place, span by span, so that every line keeps
//! its number and an error still points at the line of the file.

use alloc::{
    format,
    string::{String, ToString},
    sync::Arc,
    vec::Vec,
};
use bevy_platform::collections::HashMap;
use core::hash::{BuildHasher, Hash, Hasher};
use std::sync::{Mutex, PoisonError, RwLock};
use wesl::syntax::{
    Attribute, BinaryOperator, DeclarationKind, Expression, GlobalDeclaration,
    GlobalDeclarationNode, LiteralExpression, ModulePath, Statement, StatementNode,
    TranslationUnit, UnaryOperator,
};
pub use wesl::{Feature, Features};
use wgsl_parse::SyntaxNode;

/// What the look-dev rewrites do.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lookdev {
    /// The module path of the shader whose links are rewritten, such as
    /// `kjk::odyssey`.
    pub root: String,
    /// The module that holds what the run-time tests read, such as
    /// `kjk::odyssey_bindings`. Inside it, a test reads its names without
    /// the module's path.
    pub home: String,
    /// The soft switches.
    pub soft: Vec<SoftSwitch>,
    /// Where the armed functions read their numbers ([`arm`]), or `None`
    /// to keep every number in the text.
    pub numbers: Option<NumberTable>,
}

/// Where the shader reads the numbers of the armed functions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NumberTable {
    /// The WGSL array the numbers are read from, such as
    /// `kjk::odyssey_bindings::lookdev_values`.
    pub array: String,
    /// The index in that array of the table's first number.
    pub first: usize,
    /// The feature switch a variant has on when it declares the array.
    /// Variants without it keep their numbers in the text.
    pub when: String,
}

/// A soft switch and its run-time test.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoftSwitch {
    /// The switch's name, as `@if` names it.
    pub name: String,
    /// A WGSL expression of type `bool` that is true when the switch is on,
    /// such as `(kjk::odyssey_bindings::params.switches & 4u) != 0u`.
    pub test: String,
    /// A feature switch the variant must have on to read `test`. In a
    /// variant without it, the switch is off: its test is `false`.
    pub when: Option<String>,
}

static STATE: RwLock<Option<Arc<Lookdev>>> = RwLock::new(None);

/// The texts already rewritten, by module, source and features.
static REWRITTEN: Mutex<Option<HashMap<u64, Option<Arc<str>>>>> = Mutex::new(None);

/// Sets what the look-dev rewrites do, or turns them off with `None`.
/// Variants linked before keep their text: the program queues again what
/// should change.
pub fn set(lookdev: Option<Lookdev>) {
    *STATE.write().unwrap_or_else(PoisonError::into_inner) = lookdev.map(Arc::new);
    // A rewrite that started before keeps its old key, so it cannot leave
    // its text in the cache for the new settings.
    SETTINGS.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
    *REWRITTEN.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

/// Counts the calls of [`set`].
static SETTINGS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

/// The look-dev rewrites in force.
pub fn get() -> Option<Arc<Lookdev>> {
    STATE.read().unwrap_or_else(PoisonError::into_inner).clone()
}

/// The hook that a shader cache sets to rewrite the links of the chosen
/// shader (`ShaderCache::set_source_hook`).
pub struct Hook;

impl crate::SourceHook for Hook {
    fn rewrite(
        &self,
        root: &ModulePath,
        module: &ModulePath,
        source: &str,
        features: &Features,
    ) -> Result<Option<Arc<str>>, String> {
        rewrite(root, module, source, features)
    }

    fn compared(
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
        compared(source, module, &key, node)
    }
}

/// The source of `module`, rewritten for a link of `root` with `features`,
/// or `None` when it is left as it is. An error says why a soft switch
/// cannot become a run-time test, with the line.
fn rewrite(
    root: &ModulePath,
    module: &ModulePath,
    source: &str,
    features: &Features,
) -> Result<Option<Arc<str>>, String> {
    let Some(lookdev) = get() else {
        return Ok(None);
    };
    if root.to_string() != lookdev.root {
        return Ok(None);
    }
    let module = module.to_string();
    let generation = table(|table| table.generation);
    let key = {
        let mut hasher = bevy_platform::hash::FixedHasher.build_hasher();
        module.hash(&mut hasher);
        source.hash(&mut hasher);
        generation.hash(&mut hasher);
        SETTINGS
            .load(core::sync::atomic::Ordering::Relaxed)
            .hash(&mut hasher);
        // Only the switches the text names, and those the rewrite needs to
        // read its tests, change what it gives: the variants of one edit
        // that differ in other switches share a text.
        let needed = |name: &str| {
            mentions(source, name)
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
            core::mem::discriminant(feature).hash(&mut hasher);
        }
        hasher.finish()
    };
    if let Some(done) = REWRITTEN
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_or_insert_with(HashMap::default)
        .get(&key)
    {
        return Ok(done.clone());
    }
    let read = lookdev
        .numbers
        .as_ref()
        .filter(|numbers| features.flags.get(&numbers.when) == Some(&Feature::Enable))
        .and_then(|numbers| read_numbers(source, &module, &lookdev.home, numbers));
    let text = match &read {
        Some(read) => {
            Some(soften(read, &module, &lookdev, features)?.unwrap_or_else(|| read.clone()))
        }
        None => soften(source, &module, &lookdev, features)?,
    }
    .map(Arc::from);
    let mut done = REWRITTEN.lock().unwrap_or_else(PoisonError::into_inner);
    let done = done.get_or_insert_with(HashMap::default);
    // The cache holds the texts of the last edits only.
    if done.len() > 4096 {
        done.clear();
    }
    done.insert(key, text.clone());
    Ok(text)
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
    // be declared.
    let on: Vec<&SoftSwitch> = lookdev
        .soft
        .iter()
        .filter(|switch| features.flags.get(&switch.name) == Some(&Feature::Enable))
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
            let outer = !closed && self.in_scope(name);
            // A `var` that takes the outer variable's value where no branch
            // runs is a new variable there too, so a later write would miss
            // the outer one.
            if outer && var {
                let later: String = after
                    .iter()
                    .map(|statement| without_comments(&self.source[statement.span().range()]))
                    .collect();
                if writes(&later, name) {
                    return refuse(
                        "it falls back to a variable declared before the chain, which the \
                         statements after it change",
                    );
                }
            }
            if same && !outer {
                values.truncate(1);
            }
            // Without an @else, a name declared before the chain keeps its
            // value where no branch runs.
            if outer {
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
            let ty = ty.map(|ty| format!(": {ty}")).unwrap_or_default();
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

    /// The first function of the module's own that `expression` calls.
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
fn without_comments(text: &str) -> String {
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

/// The most numbers the table holds.
pub const TABLE_LEN: usize = 16 * 1024;

/// The armed functions and their numbers.
#[derive(Default)]
struct Table {
    /// Where each armed function's numbers start in `values`, and how many
    /// it has, by module and function key ([`FunctionNumbers::key`]).
    armed: HashMap<(String, String), (usize, usize)>,
    values: Vec<f32>,
    /// Counts the armings, which change the rewritten texts.
    generation: u64,
    /// Whether `values` changed since [`take_table`].
    changed: bool,
}

static TABLE: Mutex<Option<Table>> = Mutex::new(None);

fn table<R>(f: impl FnOnce(&mut Table) -> R) -> R {
    let mut table = TABLE.lock().unwrap_or_else(PoisonError::into_inner);
    f(table.get_or_insert_with(Table::default))
}

/// Arms the function `function` of `module` with its numbers `values`, in
/// the order of its text, or writes them when it is armed with as many.
/// The next link of a variant that uses it reads them from the table.
/// A function armed before with more numbers keeps its place. Returns
/// `false` when the table has no room left. A function armed
/// before with another count is then no longer armed, and keeps its numbers
/// in its text.
pub fn arm(module: &str, function: &str, values: &[f32]) -> bool {
    table(|table| {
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
            table.generation += 1;
            table.changed = true;
            return true;
        }
        let at = table.values.len();
        if at + values.len() > TABLE_LEN {
            if table.armed.remove(&key).is_some() {
                table.generation += 1;
            }
            return false;
        }
        table.values.extend_from_slice(values);
        table.armed.insert(key, (at, values.len()));
        table.generation += 1;
        table.changed = true;
        true
    })
}

/// Writes the numbers of an armed function that has as many. Returns
/// `false` when it is not armed, or is armed with another count.
pub fn write(module: &str, function: &str, values: &[f32]) -> bool {
    table(|table| {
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
pub fn is_armed(module: &str, function: &str) -> bool {
    table(|table| {
        table
            .armed
            .contains_key(&(module.to_string(), function.to_string()))
    })
}

/// The armed functions, by module and function key.
pub fn armed() -> Vec<(String, String)> {
    table(|table| table.armed.keys().cloned().collect())
}

/// The table's numbers, when they changed since the last call.
pub fn take_table() -> Option<Vec<f32>> {
    table(|table| core::mem::take(&mut table.changed).then(|| table.values.clone()))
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

/// The masking assumes that every variant that links `module` reads the
/// table, so that none of them needs linking again on a number edit. That
/// holds while only the root of the look-dev settings imports the modules
/// that have armed functions, and every variant of it has the switch
/// `NumberTable::when`.
///
/// The text of the function `node` of `source`, as `declarations.rs`
/// compares it: with its numbers masked when it is armed in `module` with
/// as many numbers, after a line that says where they are in the table.
/// That line makes the armed text differ from the unarmed one even when
/// every number of the function is `0.0`, and makes a new place in the
/// table count as a change.
pub(crate) fn compared(
    source: &str,
    module: &str,
    key: &str,
    node: &GlobalDeclarationNode,
) -> Option<String> {
    let GlobalDeclaration::Function(function) = node.node() else {
        return None;
    };
    let (at, len) = table(|table| {
        table
            .armed
            .get(&(module.to_string(), key.to_string()))
            .copied()
    })?;
    let numbers = numbers_in(function);
    if numbers.len() != len {
        return None;
    }
    Some(format!(
        "// armed at {at}, {len} numbers\n{}",
        masked(source, node, &numbers)
    ))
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

/// `source` with the numbers of its armed functions read from the table,
/// or `None` when `module` has no armed function. A function whose count of
/// numbers is not the one it was armed with keeps its numbers: the program
/// arms it again before the next link.
fn read_numbers(source: &str, module: &str, home: &str, numbers: &NumberTable) -> Option<String> {
    let armed: HashMap<String, (usize, usize)> = table(|table| {
        table
            .armed
            .iter()
            .filter(|((armed_in, _), _)| armed_in == module)
            .map(|((_, key), place)| (key.clone(), *place))
            .collect()
    });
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
        let Some(&(at, len)) = armed.get(&key) else {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn lookdev() -> Lookdev {
        Lookdev {
            root: "kjk::main".into(),
            home: "kjk::bindings".into(),
            soft: vec![
                SoftSwitch {
                    name: "EDGE".into(),
                    test: "(kjk::bindings::params.bits & 1u) != 0u".into(),
                    when: None,
                },
                SoftSwitch {
                    name: "TRIM".into(),
                    test: "(kjk::bindings::params.bits & 2u) != 0u".into(),
                    when: None,
                },
            ],
            numbers: None,
        }
    }

    fn features(on: &[&str]) -> Features {
        let mut features = Features::default();
        for name in on {
            features.flags.insert(name.to_string(), Feature::Enable);
        }
        features
    }

    /// `source` rewritten with both soft switches on and the switches `on`.
    fn soft(source: &str, on: &[&str]) -> Result<Option<String>, String> {
        let mut on = on.to_vec();
        on.extend(["EDGE", "TRIM"]);
        soften(source, "kjk::main", &lookdev(), &features(&on))
    }

    #[test]
    fn statements_become_run_time_tests() {
        let source = "fn f() -> f32 {\n    var x = 1.0;\n@if(EDGE) {\n    x = 2.0;\n} @else {\n    x = 3.0;\n}\n    return x;\n}\n";
        let text = soft(source, &["EDGE", "TRIM"]).unwrap().unwrap();
        assert_eq!(
            text,
            "fn f() -> f32 {\n    var x = 1.0;\nif (((kjk::bindings::params.bits & 1u) != 0u)) {\n    x = 2.0;\n} else {\n    x = 3.0;\n}\n    return x;\n return f32(); }\n"
        );
        assert_eq!(text.lines().count(), source.lines().count());
        // The result still parses.
        text.parse::<TranslationUnit>().unwrap();
    }

    #[test]
    fn a_switch_whose_test_cannot_be_read_is_off() {
        let mut gated = lookdev();
        gated.soft[0].when = Some("LOOKDEV".into());
        let source = "fn f() -> f32 {\n    var x = 1.0;\n    @if(EDGE) {\n        x = 2.0;\n    }\n    return x;\n}\n";
        let text = soften(source, "kjk::main", &gated, &features(&["EDGE"]))
            .unwrap()
            .unwrap();
        assert!(text.contains("(false)"), "{text}");
        let text = soften(source, "kjk::main", &gated, &features(&["EDGE", "LOOKDEV"]))
            .unwrap()
            .unwrap();
        assert!(text.contains("params.bits & 1u"), "{text}");
    }

    #[test]
    fn block_comments_nest() {
        assert_eq!(without_comments("a /* x /* y */ z */ b"), "a  b");
        assert_eq!(without_comments("a /*/ x */ b"), "a  b");
    }

    #[test]
    fn a_field_is_not_a_local_name() {
        let source = "fn f(colour: vec4<f32>) -> f32 {\n    @if(EDGE) {\n        let a = 1.0;\n    }\n    return colour.a;\n}\n";
        let text = soft(source, &[]).unwrap().unwrap();
        assert!(!text.contains("select("), "{text}");
    }

    #[test]
    fn a_call_in_a_branch_without_else_does_not_move() {
        let source = "fn helper() -> f32 { return 1.0; }\nfn f() -> f32 {\n    @if(EDGE) {\n        let x = helper();\n    }\n    return x;\n}\n";
        let why = soft(source, &[]).unwrap_err();
        assert!(why.contains("every path"), "{why}");
    }

    #[test]
    fn a_matrix_is_not_picked_by_select() {
        let source = "fn f() -> mat2x2<f32> {\n    @if(EDGE) {\n        let m = mat2x2<f32>(1.0, 0.0, 0.0, 1.0);\n    } @else {\n        let m = mat2x2<f32>(2.0, 0.0, 0.0, 2.0);\n    }\n    return m;\n}\n";
        let why = soft(source, &[]).unwrap_err();
        assert!(why.contains("select"), "{why}");
    }

    #[test]
    fn attributes_over_several_lines_keep_the_line_numbers() {
        let source = "fn f() -> f32 {\n    var x = 1.0;\n    @if(\n        EDGE\n    ) {\n        x = 2.0;\n    }\n    @if(\n        TRIM\n    )\n    x = 3.0;\n    return x;\n}\n";
        let text = soft(source, &[]).unwrap().unwrap();
        assert_eq!(text.lines().count(), source.lines().count(), "{text}");
        let source = "fn f() -> f32 {\n    @if(\n        EDGE\n    )\n    let x = 2.0;\n    @else\n    let x = 3.0;\n    return x;\n}\n";
        let text = soft(source, &[]).unwrap().unwrap();
        assert_eq!(text.lines().count(), source.lines().count(), "{text}");
        assert!(
            text.trim_end().ends_with("return x;\n}") || text.contains("    return x;"),
            "{text}"
        );
    }

    #[test]
    fn a_comment_in_a_moved_value_goes() {
        let source = "fn f() -> f32 {\n    @if(EDGE) {\n        let x = 1.0 + // one\n            2.0;\n    } @else {\n        let x = 3.0;\n    }\n    return x;\n}\n";
        let text = soft(source, &[]).unwrap().unwrap();
        assert!(!text.contains("// one"), "{text}");
        text.parse::<TranslationUnit>().unwrap();
    }

    #[test]
    fn a_value_does_not_move_above_a_call_that_may_write_it() {
        let source = "var<private> film: vec2<f32>;\nfn wet() { film = vec2<f32>(1.0); }\nfn f() -> f32 {\n    @if(EDGE) {\n        wet();\n        let x = film.x;\n    } @else {\n        let x = 0.0;\n    }\n    return x;\n}\n";
        let why = soft(source, &[]).unwrap_err();
        assert!(why.contains("calls `wet` before it"), "{why}");
    }

    #[test]
    fn a_value_moves_above_statements_that_only_read_what_it_reads() {
        let source = "fn f(p: vec2<f32>) -> f32 {\n    var out = 0.0;\n    @if(EDGE) {\n        out = p.y;\n        let x = p.x;\n    } @else {\n        let x = 0.0;\n    }\n    return x + out;\n}\n";
        let text = soft(source, &[]).unwrap().unwrap();
        assert!(text.contains("select(0.0, p.x, "), "{text}");
    }

    #[test]
    fn a_loop_variable_is_in_scope() {
        let source = "fn f() -> f32 {\n    var sum = 0.0;\n    for (var i = 0; i < 2; i++) {\n        @if(EDGE) {\n            var i = 5;\n        }\n        sum += f32(i);\n    }\n    return sum;\n}\n";
        let text = soft(source, &[]).unwrap().unwrap();
        assert!(text.contains("select(i, 5, "), "{text}");
    }

    #[test]
    fn a_new_copy_of_an_outer_variable_that_is_written_later_does_not_move() {
        let source = "fn f() -> f32 {\n    var a = 1.0;\n    {\n        @if(EDGE) {\n            var a = 2.0;\n        }\n        a = a + 1.0;\n    }\n    return a;\n}\n";
        let why = soft(source, &[]).unwrap_err();
        assert!(why.contains("falls back"), "{why}");
    }

    #[test]
    fn a_branch_the_variant_drops_is_not_walked() {
        let source = "fn helper() -> f32 { return 1.0; }\nfn f() -> f32 {\n    @if(HARD) {\n        @if(EDGE) {\n            let x = helper();\n        }\n        let y = x;\n    }\n    return 0.0;\n}\n@if(HARD) {\n    fn g() -> f32 {\n        @if(EDGE) {\n            let z = helper();\n        }\n        return z;\n    }\n}\n";
        let text = soft(source, &[]).unwrap();
        assert!(
            text.as_ref().is_none_or(|text| !text.contains("if (")),
            "{text:?}"
        );
    }

    #[test]
    fn a_rewritten_function_ends_with_a_return() {
        let source = "fn f() -> vec4<f32> {\n@if(EDGE) {\n    return vec4<f32>(1.0);\n}\n@if(!EDGE) {\n    return vec4<f32>(0.0);\n}\n}\n";
        let text = soft(source, &[]).unwrap().unwrap();
        assert!(
            text.trim_end().ends_with(" return vec4<f32>(); }"),
            "{text}"
        );
        assert_eq!(text.lines().count(), source.lines().count());
        text.parse::<TranslationUnit>().unwrap();
    }

    #[test]
    fn other_switches_keep_their_value() {
        let source = "fn f() {\n@if(EDGE && LIT) {\n    g();\n}\n@if(LIT) {\n    h();\n}\n}\n";
        let lit = soft(source, &["EDGE", "LIT"]).unwrap().unwrap();
        assert!(
            lit.contains("if (((kjk::bindings::params.bits & 1u) != 0u)) {"),
            "{lit}"
        );
        assert!(lit.contains("@if(LIT) {"), "{lit}");
        // Off, `LIT` decides the first chain, which WESL then removes.
        let unlit = soft(source, &["EDGE"]).unwrap();
        assert_eq!(unlit, None);
    }

    #[test]
    fn a_single_statement_is_wrapped() {
        let source = "fn f() {\n    var x = 0.0;\n@if(!TRIM) x = 1.0;\n}\n";
        let text = soft(source, &[]).unwrap().unwrap();
        assert!(
            text.contains("if (!(((kjk::bindings::params.bits & 2u) != 0u))) { x = 1.0; }"),
            "{text}"
        );
    }

    #[test]
    fn a_declaration_used_after_becomes_a_select() {
        let source = "fn f() -> f32 {\n@if(EDGE) {\n    let a = 2.0;\n} @else {\n    let a = 3.0;\n}\n    return a;\n}\n";
        let text = soft(source, &[]).unwrap().unwrap();
        assert!(
            text.contains("let a = select(3.0, 2.0, ((kjk::bindings::params.bits & 1u) != 0u));"),
            "{text}"
        );
        assert_eq!(text.lines().count(), source.lines().count());
    }

    #[test]
    fn a_declaration_whose_value_reads_the_branch_is_refused() {
        let source = "fn f() -> f32 {\n@if(EDGE) {\n    let c = 1.0;\n    let a = c * 2.0;\n} @else {\n    let a = 3.0;\n}\n    return a;\n}\n";
        let error = soft(source, &[]).unwrap_err();
        assert!(error.starts_with("line 4:"), "{error}");
    }

    #[test]
    fn a_declaration_used_after_moves_above_the_block() {
        let source = "fn f() -> f32 {\n    var b = 0.0;\n@if(EDGE) {\n    var a = 2.0;\n    b = a;\n    a = a * b;\n} @else {\n    let a = 3.0;\n}\n    return a + b;\n}\n";
        let text = soft(source, &[]).unwrap().unwrap();
        assert!(
            text.contains(
                "var a = select(3.0, 2.0, ((kjk::bindings::params.bits & 1u) != 0u)); if ("
            ),
            "{text}"
        );
        assert!(!text.contains("var a = 2.0"), "{text}");
        assert!(text.contains("b = a;"), "{text}");
        assert_eq!(text.lines().count(), source.lines().count());
        text.parse::<TranslationUnit>().unwrap();
    }

    #[test]
    fn without_else_an_outer_name_is_the_fallback() {
        let source = "fn f() -> f32 {\n    var a = 1.0;\n    if true {\n@if(EDGE) {\n        let a = 2.0;\n}\n        return a;\n    }\n    return a;\n}\n";
        let text = soft(source, &[]).unwrap().unwrap();
        assert!(
            text.contains("let a = select(a, 2.0, ((kjk::bindings::params.bits & 1u) != 0u));"),
            "{text}"
        );
    }

    #[test]
    fn a_constant_declared_after_other_statements_moves() {
        let source = "fn f() -> f32 {\n    var b = 0.0;\n@if(EDGE) {\n    b = 1.0;\n    var c = 1.0;\n    c = c + b;\n}\n    return c;\n}\n";
        let text = soft(source, &[]).unwrap().unwrap();
        assert!(text.contains("var c = 1.0; if ("), "{text}");
        let source = "fn f() -> f32 {\n    var b = 0.0;\n@if(EDGE) {\n    b = 1.0;\n    var c = b;\n}\n    return c;\n}\n";
        assert!(soft(source, &[]).is_err());
    }

    #[test]
    fn a_declaration_seen_past_an_opened_block_moves() {
        let source = "fn f() -> f32 {\n@if(LIT) {\n@if(EDGE) {\n    var a = 0.0;\n    a = 1.0;\n}\n}\n    return a;\n}\n";
        let text = soft(source, &["LIT"]).unwrap().unwrap();
        assert!(text.contains("var a = 0.0; if ("), "{text}");
    }

    #[test]
    fn a_name_declared_again_later_is_not_used() {
        let source = "fn f() -> f32 {\n@if(EDGE) {\n    let a = 2.0;\n    return a;\n}\n    if true {\n        let a = 4.0;\n        return a;\n    }\n    return 1.0;\n}\n";
        let text = soft(source, &[]).unwrap().unwrap();
        assert!(!text.contains("select"), "{text}");
    }

    #[test]
    fn a_declaration_used_only_inside_stays() {
        let source = "fn f() -> f32 {\n    var b = 0.0;\n@if(EDGE) {\n    let a = 2.0;\n    b = a;\n}\n    return b;\n}\n";
        assert!(soft(source, &[]).unwrap().is_some());
    }

    #[test]
    fn a_soft_switch_that_is_off_stays_a_switch() {
        let source = "fn f() {\n@if(EDGE) {\n    g();\n}\n}\n";
        let text = soften(source, "kjk::main", &lookdev(), &features(&["TRIM"])).unwrap();
        assert_eq!(text, None);
    }

    #[test]
    fn an_armed_function_reads_its_numbers_from_the_table() {
        let source = "fn edge(x: f32) -> f32 {\n    const K = 2.0;\n    let y = x * 0.25 + K;\n    return max(y, -1.5);\n}\nfn other() -> f32 { return 3.0; }\n";
        let numbers = numbers_of(source).unwrap();
        assert_eq!(numbers[0].key, "edge#0");
        assert_eq!(numbers[0].values, vec![0.25, 1.5]);
        let module = "kjk::numbers_test";
        assert!(arm(module, "edge#0", &numbers[0].values));
        let table = NumberTable {
            array: "kjk::bindings::values".into(),
            first: 64,
            when: "LOOKDEV".into(),
        };
        let text = read_numbers(source, module, "kjk::bindings", &table).unwrap();
        let at = table_place(module, "edge#0");
        assert!(
            text.contains(&format!("x * kjk::bindings::values[{}] + K", 64 + at)),
            "{text}"
        );
        assert!(
            text.contains(&format!("max(y, -kjk::bindings::values[{}])", 65 + at)),
            "{text}"
        );
        assert!(text.contains("const K = 2.0;"), "{text}");
        assert!(text.contains("return 3.0;"), "{text}");
        text.parse::<TranslationUnit>().unwrap();
    }

    #[test]
    fn a_number_edit_keeps_the_masked_text() {
        let before = numbers_of("fn edge(x: f32) -> f32 {\n    return x * 0.25;\n}\n").unwrap();
        let after =
            numbers_of("fn edge(x: f32) -> f32 {\n    // brighter\n    return x * 0.5;\n}\n")
                .unwrap();
        assert_eq!(before[0].masked, after[0].masked);
        assert_ne!(before[0].values, after[0].values);
        let code = numbers_of("fn edge(x: f32) -> f32 {\n    return x + 0.5;\n}\n").unwrap();
        assert_ne!(before[0].masked, code[0].masked);
    }

    #[test]
    fn writing_needs_the_same_count() {
        let module = "kjk::numbers_write";
        assert!(!write(module, "f#0", &[1.0]));
        assert!(arm(module, "f#0", &[1.0, 2.0]));
        assert!(write(module, "f#0", &[3.0, 4.0]));
        assert!(!write(module, "f#0", &[3.0]));
        let at = table_place(module, "f#0");
        let values = take_table().unwrap();
        assert_eq!(&values[at..at + 2], &[3.0, 4.0]);
    }

    fn table_place(module: &str, key: &str) -> usize {
        table(|table| table.armed[&(module.to_string(), key.to_string())].0)
    }

    #[test]
    fn negated_outside_a_function_is_refused() {
        let source = "@if(!EDGE) import kjk::other::{g};\nfn f() {}\n";
        assert!(soft(source, &[]).is_err());
        let source = "@if(EDGE) const A = 1.0;\n@else const A = 2.0;\nfn f() {}\n";
        assert!(soft(source, &[]).is_err());
        let source = "@if(EDGE) import kjk::other::{g};\nfn f() {}\n";
        assert_eq!(soft(source, &[]).unwrap(), None);
    }

    #[test]
    fn the_home_module_reads_its_own_names() {
        let source = "fn f() {\n@if(EDGE) {\n    g();\n}\n}\n";
        let text = soften(source, "kjk::bindings", &lookdev(), &features(&["EDGE"]))
            .unwrap()
            .unwrap();
        assert!(text.contains("if (((params.bits & 1u) != 0u)) {"), "{text}");
    }

    #[test]
    fn a_decided_link_drops_out() {
        let source = "fn f() {\n@if(LIT) {\n    a();\n} @elif(EDGE) {\n    b();\n} @else {\n    c();\n}\n}\n";
        // `LIT` off: the first link goes and the `@elif` leads.
        let text = soft(source, &[]).unwrap().unwrap();
        assert!(!text.contains("a();"), "{text}");
        assert!(
            text.contains("if (((kjk::bindings::params.bits & 1u) != 0u)) {"),
            "{text}"
        );
        assert!(text.contains("} else {"), "{text}");
        // `LIT` on: WESL keeps the first link alone.
        assert_eq!(soft(source, &["LIT"]).unwrap(), None);
    }
}
