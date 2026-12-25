//! kjk keeps a few large functions of one shader apart. Apple's shader
//! compiler gives up ("Failed to encode.") when enough of that shader's code
//! comes together, and copying every function into its callers brings it
//! together. A function marked here stays a function of its own. The mark
//! goes into the Metal text, because WGSL has no such attribute.

use alloc::string::String;
use core::sync::atomic::{AtomicU32, Ordering};
use std::sync::OnceLock;

/// What `keep_apart` was given.
struct Marks {
    /// Text that only the shader in question holds.
    shader: &'static str,
    functions: &'static [&'static str],
    /// Those of `functions` that only some texts of the shader hold.
    in_some: &'static [&'static str],
}

static MARKS: OnceLock<Marks> = OnceLock::new();
/// How many texts of the shader were looked at, and a bit for each function
/// that one of them held.
static LOOKED_AT: AtomicU32 = AtomicU32::new(0);
static HELD: AtomicU32 = AtomicU32::new(0);
/// After this many texts, a function that none of them held was renamed or
/// is gone.
const ENOUGH: u32 = 30;

const MARK: &str = "__attribute__((noinline)) ";

/// Keeps `functions` (at most 32) apart in every fragment shader whose text
/// holds `shader` and that traces no rays. A function that is also in `in_some`
/// may be missing without an error in the log. The first call counts.
pub fn keep_apart(
    shader: &'static str,
    functions: &'static [&'static str],
    in_some: &'static [&'static str],
) {
    let _ = MARKS.set(Marks {
        shader,
        functions,
        in_some,
    });
}

/// Whether `line` begins the definition of `function`: a type, then the name
/// as WESL and naga write it (`kjk_1module_1name`, where a digit stands before
/// the name), then an open bracket that ends the line.
fn begins(line: &str, function: &str) -> bool {
    let Some(before) = line
        .strip_suffix('(')
        .and_then(|line| line.strip_suffix(function))
    else {
        return false;
    };
    !line.starts_with([' ', '\t'])
        && before.contains(' ')
        && before.ends_with(|c: char| c == ' ' || c.is_ascii_digit())
}

/// `source`, the Metal text of a fragment shader, with the marks.
pub(super) fn marked(source: String) -> String {
    let Some(marks) = MARKS.get() else {
        return source;
    };
    if !source.contains(marks.shader) || source.contains("intersection_query") {
        return source;
    }
    let mut out = String::with_capacity(source.len() + 256);
    let mut held = 0_u32;
    for line in source.split_inclusive('\n') {
        let text = line.trim_end();
        if let Some(at) = marks.functions.iter().position(|f| begins(text, f)) {
            held |= 1 << at;
            out.push_str(MARK);
        }
        out.push_str(line);
    }
    let before = HELD.fetch_or(held, Ordering::Relaxed);
    if LOOKED_AT.fetch_add(1, Ordering::Relaxed) + 1 == ENOUGH {
        for (at, function) in marks.functions.iter().enumerate() {
            if (before | held) & (1 << at) == 0 && !marks.in_some.contains(function) {
                log::error!(
                    "none of the first {ENOUGH} main shaders holds the function `{function}`, \
                     which is kept apart so that Apple's shader compiler does not crash: was it \
                     renamed? See main_shader::KEPT_APART"
                );
            }
        }
    }
    out
}
