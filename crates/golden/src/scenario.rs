//! TOML scenario definitions, template placeholder expansion, and expectation
//! evaluation for `data/golden/*.toml`.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::Value;
use toml_edit::{DocumentMut, Item, TableLike};

use crate::expect::{self, Op};

#[derive(Debug, Clone)]
pub struct Scenario {
    pub name: String,
    pub title: String,
    pub tiers: Vec<String>,
    pub games: Vec<String>,
    pub stages: BTreeMap<String, Stage>,
    pub prelude: String,
    pub steps: String,
    pub expects: Vec<Expect>,
}

#[derive(Debug, Clone)]
pub struct Stage {
    pub module: String,
    pub arrive: Option<String>,
    pub at: Option<String>,
    pub class: Option<String>,
    pub profile: Option<String>,
    pub hostile: Vec<String>,
    pub ally: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Expect {
    pub at: String,
    pub path: String,
    pub check: Check,
}

#[derive(Debug, Clone)]
pub enum Check {
    Compare {
        op: Op,
        value: GameVal,
        tol: f64,
    },
    OneOf(Vec<GameVal>),
    Absent(bool),
    Len(usize),
    Moved {
        from: String,
        lt: Option<f64>,
        gt: Option<f64>,
    },
}

#[derive(Debug, Clone)]
pub enum GameVal {
    Any(Value),
    PerGame(BTreeMap<String, Value>),
}

impl GameVal {
    pub fn for_game(&self, game: &str) -> Option<&Value> {
        match self {
            Self::Any(v) => Some(v),
            Self::PerGame(map) => map.get(game),
        }
    }
}

/// Parses one TOML scenario file from disk.
pub fn load(path: &Path) -> Result<Scenario, String> {
    let text =
        std::fs::read_to_string(path).map_err(|e| format!("reading {}: {e}", path.display()))?;
    parse(&text).map_err(|e| format!("parsing {}: {e}", path.display()))
}

/// Parses a scenario from TOML source using `toml_edit`.
pub fn parse(source: &str) -> Result<Scenario, String> {
    let doc: DocumentMut = source.parse().map_err(|e| format!("invalid TOML: {e}"))?;
    let root = doc.as_table();
    let name = req_str(root, "name")?;
    let title = opt_str(root, "title").unwrap_or_else(|| name.clone());
    let tiers = str_array(root, "tiers");
    let games = str_array(root, "games");
    let prelude = opt_str(root, "prelude").unwrap_or_else(String::new);
    let steps = opt_str(root, "steps").unwrap_or_else(String::new);

    let mut stages = BTreeMap::new();
    if let Some(stage_tbl) = root.get("stage").and_then(Item::as_table_like) {
        for (game, item) in stage_tbl.iter() {
            let Some(tbl) = item.as_table_like() else {
                continue;
            };
            stages.insert(
                game.to_string(),
                Stage {
                    module: req_str(tbl, "module")?,
                    arrive: opt_str(tbl, "arrive"),
                    at: opt_str(tbl, "at"),
                    class: opt_str(tbl, "class"),
                    profile: opt_str(tbl, "profile"),
                    hostile: str_array(tbl, "hostile"),
                    ally: str_array(tbl, "ally"),
                },
            );
        }
    }

    let mut expects = Vec::new();
    if let Some(arr) = root.get("expect").and_then(Item::as_array_of_tables) {
        for tbl in arr.iter() {
            let at = req_str(tbl, "at")?;
            let path = req_str(tbl, "path")?;
            let check = parse_check(tbl)?;
            expects.push(Expect { at, path, check });
        }
    }

    Ok(Scenario {
        name,
        title,
        tiers,
        games,
        stages,
        prelude,
        steps,
        expects,
    })
}

/// Replaces `{spell:LABEL}`, `{feat:LABEL}`, and `{trap:LABEL}` placeholders
/// using a caller-provided lookup closure.
pub fn expand_placeholders(
    script: &str,
    mut lookup: impl FnMut(&str, &str) -> Option<usize>,
) -> Result<String, String> {
    let mut out = String::with_capacity(script.len());
    let mut rest = script;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else {
            return Err("unclosed `{` in scenario script".to_string());
        };
        let token = &after[..close];
        if let Some((kind, label)) = token.split_once(':')
            && matches!(kind, "spell" | "feat" | "trap")
        {
            let row = lookup(kind, label)
                .ok_or_else(|| format!("missing {kind} label `{label}` in 2DA table"))?;
            out.push_str(&row.to_string());
        } else {
            out.push('{');
            out.push_str(token);
            out.push('}');
        }
        rest = &after[close + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

/// Evaluates all `[[expect]]` checks of `scenario` against loaded `<dump>.json`
/// objects keyed by dump name. Returns a list of human-readable failure lines.
pub fn evaluate(scenario: &Scenario, game: &str, dumps: &BTreeMap<String, Value>) -> Vec<String> {
    let mut failures = Vec::new();
    for (idx, exp) in scenario.expects.iter().enumerate() {
        let Some(dump) = dumps.get(&exp.at) else {
            failures.push(format!(
                "expect[{idx}] @{}: missing dump `{}`",
                exp.path, exp.at
            ));
            continue;
        };
        let found = expect::pointer_at(dump, &exp.path);
        match &exp.check {
            Check::Compare { op, value, tol } => {
                let Some(wanted) = value.for_game(game) else {
                    continue;
                };
                if !expect::compare_with_tol(found, *op, wanted, *tol) {
                    failures.push(format!(
                        "expect[{idx}] {}:{}: expected {} {}, found {}",
                        exp.at,
                        exp.path,
                        op.symbol(),
                        wanted,
                        found.unwrap_or(&Value::Null)
                    ));
                }
            }
            Check::OneOf(choices) => {
                let matched = choices.iter().any(|c| {
                    c.for_game(game)
                        .is_some_and(|w| expect::compare(found, Op::Eq, w))
                });
                if !matched {
                    failures.push(format!(
                        "expect[{idx}] {}:{}: value {} not in one_of list",
                        exp.at,
                        exp.path,
                        found.unwrap_or(&Value::Null)
                    ));
                }
            }
            Check::Absent(want_absent) => {
                let is_absent = found.is_none_or(Value::is_null);
                if is_absent != *want_absent {
                    failures.push(format!(
                        "expect[{idx}] {}:{}: expected absent={want_absent}, found {}",
                        exp.at,
                        exp.path,
                        found.unwrap_or(&Value::Null)
                    ));
                }
            }
            Check::Len(want_len) => {
                let got = found.and_then(|v| {
                    v.as_array()
                        .map(Vec::len)
                        .or_else(|| v.as_str().map(str::len))
                });
                if got != Some(*want_len) {
                    failures.push(format!(
                        "expect[{idx}] {}:{}: expected len={want_len}, found {got:?}",
                        exp.at, exp.path
                    ));
                }
            }
            Check::Moved { from, lt, gt } => {
                let Some(from_dump) = dumps.get(from) else {
                    failures.push(format!(
                        "expect[{idx}] {}:{}: missing `from` dump `{from}`",
                        exp.at, exp.path
                    ));
                    continue;
                };
                let a = expect::pointer_at(from_dump, &exp.path).and_then(expect::as_vec3);
                let b = found.and_then(expect::as_vec3);
                match (a, b) {
                    (Some(a), Some(b)) => {
                        let d = expect::distance3(a, b);
                        if let Some(limit) = lt
                            && (d.is_nan() || d >= *limit)
                        {
                            failures.push(format!(
                                "expect[{idx}] {}:{}: moved {d:.3}m from `{from}` (expected < {limit}m)",
                                exp.at, exp.path
                            ));
                        }
                        if let Some(min_d) = gt
                            && (d.is_nan() || d <= *min_d)
                        {
                            failures.push(format!(
                                "expect[{idx}] {}:{}: moved {d:.3}m from `{from}` (expected > {min_d}m)",
                                exp.at, exp.path
                            ));
                        }
                    }
                    _ => failures.push(format!(
                        "expect[{idx}] {}:{}: could not read 3D vector for moved check",
                        exp.at, exp.path
                    )),
                }
            }
        }
    }
    failures
}

fn parse_check(tbl: &dyn TableLike) -> Result<Check, String> {
    for (key, op) in [
        ("eq", Op::Eq),
        ("ne", Op::Ne),
        ("lt", Op::Lt),
        ("le", Op::Le),
        ("gt", Op::Gt),
        ("ge", Op::Ge),
        ("has", Op::Has),
    ] {
        if let Some(item) = tbl.get(key) {
            return Ok(Check::Compare {
                op,
                value: item_to_game_val(item)?,
                tol: 0.05,
            });
        }
    }
    if let Some(item) = tbl.get("near") {
        let arr = item
            .as_array()
            .ok_or_else(|| "`near` must be `[value, tolerance]`".to_string())?;
        let val = arr
            .get(0)
            .ok_or_else(|| "`near` missing value".to_string())?;
        let tol = arr
            .get(1)
            .and_then(|v| v.as_float().or_else(|| v.as_integer().map(|n| n as f64)))
            .unwrap_or(0.05);
        return Ok(Check::Compare {
            op: Op::Near,
            value: GameVal::Any(toml_val_to_json(val)?),
            tol,
        });
    }
    if let Some(item) = tbl.get("one_of") {
        let arr = item
            .as_array()
            .ok_or_else(|| "`one_of` must be an array".to_string())?;
        let mut choices = Vec::new();
        for v in arr.iter() {
            choices.push(GameVal::Any(toml_val_to_json(v)?));
        }
        return Ok(Check::OneOf(choices));
    }
    if let Some(item) = tbl.get("absent") {
        let b = item
            .as_bool()
            .ok_or_else(|| "`absent` must be a bool".to_string())?;
        return Ok(Check::Absent(b));
    }
    if let Some(item) = tbl.get("len") {
        let n = item
            .as_integer()
            .ok_or_else(|| "`len` must be an integer".to_string())?;
        return Ok(Check::Len(n.max(0) as usize));
    }
    if let Some(item) = tbl.get("moved") {
        let t = item
            .as_table_like()
            .ok_or_else(|| "`moved` must be a table `{ from = ..., lt/gt = ... }`".to_string())?;
        let from = req_str(t, "from")?;
        let lt = opt_f64(t, "lt");
        let gt = opt_f64(t, "gt");
        return Ok(Check::Moved { from, lt, gt });
    }
    Err("expect entry missing operator (`eq`, `ne`, `lt`, `le`, `gt`, `ge`, `near`, `has`, `one_of`, `absent`, `len`, `moved`)".to_string())
}

fn item_to_game_val(item: &Item) -> Result<GameVal, String> {
    if let Some(tbl) = item.as_table_like() {
        let mut map = BTreeMap::new();
        for (k, v) in tbl.iter() {
            if let Some(val) = v.as_value() {
                map.insert(k.to_string(), toml_val_to_json(val)?);
            }
        }
        return Ok(GameVal::PerGame(map));
    }
    if let Some(val) = item.as_value() {
        return Ok(GameVal::Any(toml_val_to_json(val)?));
    }
    Err("unsupported TOML item in expect".to_string())
}

fn toml_val_to_json(val: &toml_edit::Value) -> Result<Value, String> {
    match val {
        toml_edit::Value::String(s) => Ok(Value::String(s.value().clone())),
        toml_edit::Value::Integer(n) => Ok(Value::Number((*n.value()).into())),
        toml_edit::Value::Float(f) => serde_json::Number::from_f64(*f.value())
            .map(Value::Number)
            .ok_or_else(|| "non-finite float in TOML".to_string()),
        toml_edit::Value::Boolean(b) => Ok(Value::Bool(*b.value())),
        toml_edit::Value::Array(arr) => {
            let mut out = Vec::with_capacity(arr.len());
            for elem in arr.iter() {
                out.push(toml_val_to_json(elem)?);
            }
            Ok(Value::Array(out))
        }
        toml_edit::Value::InlineTable(t) => {
            let mut map = serde_json::Map::new();
            for (k, v) in t.iter() {
                map.insert(k.to_string(), toml_val_to_json(v)?);
            }
            Ok(Value::Object(map))
        }
        toml_edit::Value::Datetime(d) => Ok(Value::String(d.value().to_string())),
    }
}

fn req_str(tbl: &dyn TableLike, key: &str) -> Result<String, String> {
    opt_str(tbl, key).ok_or_else(|| format!("missing string key `{key}`"))
}

fn opt_str(tbl: &dyn TableLike, key: &str) -> Option<String> {
    tbl.get(key)?.as_str().map(str::to_string)
}

fn opt_f64(tbl: &dyn TableLike, key: &str) -> Option<f64> {
    let item = tbl.get(key)?;
    item.as_float()
        .or_else(|| item.as_integer().map(|n| n as f64))
}

fn str_array(tbl: &dyn TableLike, key: &str) -> Vec<String> {
    let Some(arr) = tbl.get(key).and_then(Item::as_array) else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect()
}
