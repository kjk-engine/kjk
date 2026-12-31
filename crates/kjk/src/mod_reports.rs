//! The reports of `kjk mod check`, `build` and `pack` as other programs read
//! them.
//!
//! Every report has the fields of the other answers of `kjk mod`: `ok`, and
//! after an error `error_code`, `message` and `hint`. The report for an AI has
//! the text of the mod in `untrusted_metadata` ([`for_ai`]).

use std::path::Path;

use mod_manager::issues::count;
use mod_manager::{Error, ErrorCode, Paths, Result, untrusted};
use serde_json::{Value, json};

use crate::cli_mod::OutputFormat;
use crate::mod_time::AI_CHECK_SECONDS;

/// The parts of the report of `kjk mod check` that quote the mod.
pub const CHECK_TEXT: [&str; 11] = [
    "name",
    "version",
    "warnings",
    "notes",
    "skipped_checks",
    "rule_files",
    "record_files",
    "wasm_hooks",
    "view_wasm_modules",
    "conflicts",
    "not_checked",
];

/// The parts of the reports of `kjk mod build` and `kjk mod pack` that quote
/// the mod.
pub const WORK_TEXT: [&str; 5] = ["version", "converted", "modules", "left_out", "warnings"];

/// The text `error` with one line for each mistake. The parser of TOML writes a
/// mistake in five lines, which have the place, a picture of the line and the
/// reason. Here it becomes one line with the file, the line and the reason.
pub fn one_line_each(error: &str) -> String {
    const PLACE: &str = "TOML parse error at line ";
    if !error.contains(PLACE) {
        return error.to_string();
    }
    let mut lines = error.lines().filter(|line| !line.trim().is_empty());
    let mut said = Vec::new();
    while let Some(line) = lines.next() {
        let Some((before, place)) = line.split_once(PLACE) else {
            said.push(line.to_string());
            continue;
        };
        let number: String = place.chars().take_while(char::is_ascii_digit).collect();
        // Before the place stand the file and words such as "invalid TOML".
        let file = match before.split_once(".toml: ") {
            Some((file, _)) => format!("{file}.toml: "),
            None => before.to_string(),
        };
        let of_picture = |line: &&str| {
            let rest = line
                .trim_start()
                .trim_start_matches(|c: char| c.is_ascii_digit());
            rest.trim_start().starts_with('|')
        };
        let reason = lines.find(|line| !of_picture(line)).unwrap_or("not TOML");
        said.push(format!("{file}line {number}: {reason}"));
    }
    said.join("\n")
}

/// The most files that [`not_whole`] names.
const MOST_NAMED: usize = 200;

/// The report of a check of `path` that ended before it looked at the files
/// `left`. `kind` says whether `path` is a mod or a profile.
pub fn not_whole(path: &Path, kind: &str, left: &[String]) -> Value {
    checked(json!({
        "status": "error",
        "kind": kind,
        "path": path.to_string_lossy(),
        "error": format!(
            "A check for an AI ends after {AI_CHECK_SECONDS} seconds. This check did not look at {}, so the mod can still have mistakes.",
            count(left.len(), "file")
        ),
        "error_code": ErrorCode::ModNotChecked,
        "hint": "check the mod again. kjk keeps the models and pictures that it converted, so the next check gets further. A check that the player runs in a terminal has no time limit",
        "not_checked": left.iter().take(MOST_NAMED).collect::<Vec<_>>(),
        "not_checked_count": left.len(),
    }))
}

/// The report `report` of [`not_whole`] as text.
pub fn not_whole_text(report: &Value) -> String {
    let said = |field: &str| report[field].as_str().unwrap_or("").to_string();
    let files = report["not_checked"].as_array().into_iter().flatten();
    let files: Vec<&str> = files.filter_map(Value::as_str).collect();
    format!(
        "{}\nNot checked: {}\nTry: {}",
        said("message"),
        files.join(", "),
        said("hint")
    )
}

/// The report `report` of a command, with `ok` and the fields of an error.
/// `report` has `status`, and `error` when something is wrong. The fields that
/// `report` has already stay as they are, and a field without a value goes.
/// Every report goes through this function before kjk prints it ([`printed`]),
/// so no command can forget `ok`.
pub fn checked(mut report: Value) -> Value {
    if let Some(fields) = report.as_object_mut() {
        fields.retain(|name, value| {
            !(value.is_null() && matches!(name.as_str(), "error" | "error_code" | "hint"))
        });
    }
    let ok = match report["ok"].as_bool() {
        Some(ok) => ok,
        None => report["status"] == "ok",
    };
    report["ok"] = json!(ok);
    if ok {
        return report;
    }
    // A path that does not exist is neither a mod nor a profile.
    let (code, hint) = match report["kind"].as_str() {
        Some("unknown") => (
            ErrorCode::ModNotFound,
            "name a mod's folder, a mod in My mods or a profile",
        ),
        _ => (
            ErrorCode::ModInvalid,
            "correct the files that the error names, and check again",
        ),
    };
    let strict = "The check found warnings, and --strict counts them as errors.";
    let message = report["error"].as_str().unwrap_or(strict).to_string();
    let fields = [
        ("error_code", json!(code)),
        ("message", json!(message)),
        ("hint", json!(hint)),
    ];
    for (name, value) in fields {
        if report[name].is_null() {
            report[name] = value;
        }
    }
    report
}

/// The report of a command that could not do its work because of `why`.
/// [`checked`] adds the other fields of an error.
pub fn failed(code: ErrorCode, why: &str, hint: &str) -> Value {
    json!({ "status": "error", "error_code": code, "error": why, "hint": hint })
}

/// The code of the error in `report`.
fn code_of(report: &Value) -> ErrorCode {
    serde_json::from_value(report["error_code"].clone()).unwrap_or(ErrorCode::ModInvalid)
}

/// The report `report` for an AI: the parts `quoting` and the text of an
/// error are in `untrusted_metadata`, and every other text is cleaned. The
/// message says what the code of the error means. The message of a check that
/// ended too early stays, because it names no file.
pub fn for_ai(mut report: Value, quoting: &[&'static str]) -> Value {
    let code = code_of(&report);
    if report["ok"] == false && code != ErrorCode::ModNotChecked {
        report["error"] = report["message"].take();
        report["message"] = json!(code.said());
    }
    let mut keys = quoting.to_vec();
    keys.extend(["error", "diagnostics"]);
    untrusted::clean_value(untrusted::moved(report, &keys))
}

/// The report `text` in the format `format`, without control characters. For
/// an AI, a JSON report has the form of [`for_ai`] with the parts that `ai`
/// names, and no text of a mod outside `untrusted_metadata`
/// ([`untrusted::for_ai`]).
pub fn printed(
    text: &str,
    format: OutputFormat,
    ai: Option<(&[&'static str], Option<&Paths>)>,
) -> String {
    match (format, serde_json::from_str::<Value>(text)) {
        (OutputFormat::Json, Ok(report)) => match (ai, checked(report)) {
            (Some((quoting, paths)), report) => {
                untrusted::for_ai(for_ai(report, quoting), paths, &[])
            }
            (None, report) => untrusted::clean_value_lines(report),
        }
        .to_string(),
        _ if ai.is_some() => untrusted::noted(&untrusted::clean_lines(text)),
        _ => untrusted::clean_lines(text),
    }
}

/// The report of `kjk mod build` or `kjk mod pack` for an AI, or its error.
pub fn worked(text: &str) -> Result<Value> {
    let report: Value =
        serde_json::from_str(text).map_err(|error| Error::bad(error.to_string()))?;
    if report["ok"] != false {
        return Ok(for_ai(report, &WORK_TEXT));
    }
    let code = code_of(&report);
    let said = |field: &str| report[field].as_str().unwrap_or("").to_string();
    Err(Error::new(code, code.said())
        .quoting(said("message"))
        .hint(said("hint")))
}
