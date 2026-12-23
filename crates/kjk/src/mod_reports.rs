//! The reports of `kjk mod check`, `build` and `pack` as other programs read
//! them.
//!
//! Every report has the fields of the other answers of `kjk mod`: `ok`, and
//! after an error `error_code`, `message` and `hint`. The report for an AI has
//! the text of the mod in `untrusted_metadata` ([`for_ai`]).

use mod_manager::{Error, ErrorCode, Result, untrusted};
use serde_json::{Value, json};

use crate::cli_mod::OutputFormat;

/// The parts of the report of `kjk mod check` that quote the mod.
pub const CHECK_TEXT: [&str; 9] = [
    "name",
    "version",
    "warnings",
    "skipped_checks",
    "rule_files",
    "record_files",
    "wasm_hooks",
    "view_wasm_modules",
    "conflicts",
];

/// The parts of the reports of `kjk mod build` and `kjk mod pack` that quote
/// the mod.
pub const WORK_TEXT: [&str; 5] = ["version", "converted", "modules", "left_out", "warnings"];

/// What a report for an AI says instead of the text of an error.
const WRONG: &str = "kjk found a mistake in the files of the mod.";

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

/// The report `report` of a check, with `ok` and the fields of an error.
/// `report` has `status`, and `error` when something is wrong with the mod.
pub fn checked(mut report: Value) -> Value {
    let ok = report["status"] == "ok";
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
    report["error_code"] = json!(code);
    report["message"] = json!(message);
    report["hint"] = json!(hint);
    report
}

/// The report `report` for an AI: the parts `quoting` and the text of an
/// error are in `untrusted_metadata`, and every other text is cleaned.
pub fn for_ai(mut report: Value, quoting: &[&'static str]) -> Value {
    if report["ok"] == false {
        report["error"] = report["message"].take();
        report["message"] = json!(WRONG);
    }
    let mut keys = quoting.to_vec();
    keys.extend(["error", "diagnostics"]);
    untrusted::clean_value(untrusted::moved(report, &keys))
}

/// The report `text` in the format `format`, without control characters. For
/// an AI, a JSON report has the form of [`for_ai`] with the parts `ai`.
pub fn printed(text: &str, format: OutputFormat, ai: Option<&[&'static str]>) -> String {
    match (format, serde_json::from_str::<Value>(text)) {
        (OutputFormat::Json, Ok(report)) => match ai {
            Some(quoting) => for_ai(report, quoting),
            None => untrusted::clean_value_lines(report),
        }
        .to_string(),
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
    let code = serde_json::from_value(report["error_code"].clone());
    let said = |field: &str| report[field].as_str().unwrap_or("").to_string();
    Err(Error::new(code.unwrap_or(ErrorCode::ModInvalid), WRONG)
        .quoting(said("message"))
        .hint(said("hint")))
}
