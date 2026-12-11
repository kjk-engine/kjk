//! Shared JSON-pointer fact evaluator used by both console `await` and the
//! Golden KOTOR Scenarios runner.

use serde_json::Value;

/// Comparison operator supported by `await POINTER OP VALUE` and scenario checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Near,
    Has,
}

impl Op {
    pub fn parse(token: &str) -> Option<Self> {
        match token {
            "==" | "eq" => Some(Self::Eq),
            "!=" | "ne" => Some(Self::Ne),
            "<" | "lt" => Some(Self::Lt),
            "<=" | "le" => Some(Self::Le),
            ">" | "gt" => Some(Self::Gt),
            ">=" | "ge" => Some(Self::Ge),
            "~" | "near" => Some(Self::Near),
            "has" => Some(Self::Has),
            _ => None,
        }
    }

    pub fn symbol(self) -> &'static str {
        match self {
            Self::Eq => "==",
            Self::Ne => "!=",
            Self::Lt => "<",
            Self::Le => "<=",
            Self::Gt => ">",
            Self::Ge => ">=",
            Self::Near => "~",
            Self::Has => "has",
        }
    }
}

/// Evaluates `found OP expected` (with default tolerance `0.05` for `Op::Near`).
pub fn compare(found: Option<&Value>, op: Op, expected: &Value) -> bool {
    compare_with_tol(found, op, expected, 0.05)
}

/// Evaluates `found OP expected` with an explicit tolerance for `Op::Near`.
pub fn compare_with_tol(found: Option<&Value>, op: Op, expected: &Value, tol: f64) -> bool {
    let val = found.unwrap_or(&Value::Null);
    match op {
        Op::Eq => json_eq(val, expected),
        Op::Ne => !json_eq(val, expected),
        Op::Lt => as_f64(val)
            .zip(as_f64(expected))
            .is_some_and(|(a, b)| a < b),
        Op::Le => as_f64(val)
            .zip(as_f64(expected))
            .is_some_and(|(a, b)| a <= b),
        Op::Gt => as_f64(val)
            .zip(as_f64(expected))
            .is_some_and(|(a, b)| a > b),
        Op::Ge => as_f64(val)
            .zip(as_f64(expected))
            .is_some_and(|(a, b)| a >= b),
        Op::Near => as_f64(val)
            .zip(as_f64(expected))
            .is_some_and(|(a, b)| (a - b).abs() <= tol),
        Op::Has => match val {
            Value::String(s) => expected.as_str().is_some_and(|needle| s.contains(needle)),
            Value::Array(items) => items.iter().any(|item| json_eq(item, expected)),
            _ => false,
        },
    }
}

/// Resolves an RFC 6901 JSON pointer against `root`. Accepts pointers either
/// with or without a leading `/facts` prefix when reading full dump files.
pub fn pointer_at<'a>(root: &'a Value, pointer: &str) -> Option<&'a Value> {
    if let Some(v) = root.pointer(pointer) {
        return Some(v);
    }
    if let Some(facts) = root.get("facts") {
        return facts.pointer(pointer);
    }
    None
}

/// Extracts a 3D `[x, y, z]` position from a JSON array.
pub fn as_vec3(value: &Value) -> Option<[f64; 3]> {
    let arr = value.as_array()?;
    if arr.len() < 2 {
        return None;
    }
    let x = as_f64(&arr[0])?;
    let y = as_f64(&arr[1])?;
    let z = arr.get(2).and_then(as_f64).unwrap_or(0.0);
    Some([x, y, z])
}

/// Euclidean distance between two 3D positions.
pub fn distance3(a: [f64; 3], b: [f64; 3]) -> f64 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    (dx * dx + dy * dy + dz * dz).sqrt()
}

fn as_f64(v: &Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_i64().map(|n| n as f64))
        .or_else(|| v.as_u64().map(|n| n as f64))
}

fn json_eq(a: &Value, b: &Value) -> bool {
    if a == b {
        return true;
    }
    if let (Some(fa), Some(fb)) = (as_f64(a), as_f64(b)) {
        return (fa - fb).abs() <= 1e-6;
    }
    false
}
