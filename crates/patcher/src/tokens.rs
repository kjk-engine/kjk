use std::collections::BTreeMap;

use crate::PatchError;

/// Stateful token environment bound during execution of a single mod's `changes.ini`.
#[derive(Debug, Clone, Default)]
pub struct TokenEnv {
    /// Maps lowercased `strref<n>` -> 0-based `dialog.tlk` index.
    pub strrefs: BTreeMap<String, u32>,
    /// Maps lowercased `2damemory<n>` -> captured `RowIndex`, `RowLabel`, cell text, or `ListIndex`.
    pub memory_2da: BTreeMap<String, String>,
}

impl TokenEnv {
    /// Binds a `StrRef<n>` token (case-insensitive key) to `index`.
    pub fn bind_strref(&mut self, key: &str, index: u32) {
        self.strrefs.insert(key.trim().to_ascii_lowercase(), index);
    }

    /// Binds a `2DAMEMORY<n>` token (case-insensitive key) to `value`.
    pub fn bind_2da_memory(&mut self, key: &str, value: String) {
        self.memory_2da
            .insert(key.trim().to_ascii_lowercase(), value);
    }

    /// Looks up a normalized token name (`strref<n>` or `2damemory<n>`).
    /// Returns `Ok(None)` if `name` does not match either token prefix,
    /// `Err(UndefinedToken)` if it matches a prefix but is unbound, or `Ok(Some(val))`.
    pub fn lookup_token(&self, name: &str) -> Result<Option<String>, PatchError> {
        let lower = name.to_ascii_lowercase();
        let is_valid_chars = !lower.is_empty()
            && lower
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_');
        if !is_valid_chars {
            return Ok(None);
        }
        if let Some(suffix) = lower.strip_prefix("strref")
            && !suffix.is_empty()
        {
            return self
                .strrefs
                .get(&lower)
                .map(|v| Some(v.to_string()))
                .ok_or_else(|| PatchError::UndefinedToken(name.to_string()));
        }
        if let Some(suffix) = lower.strip_prefix("2damemory")
            && !suffix.is_empty()
        {
            return self
                .memory_2da
                .get(&lower)
                .map(|v| Some(v.clone()))
                .ok_or_else(|| PatchError::UndefinedToken(name.to_string()));
        }
        Ok(None)
    }

    /// Performs single-pass left-to-right expansion of `#StrRef<n>#` and `#2DAMEMORY<n>#`
    /// delimiters in NWScript sources. Substituted values are NOT re-scanned, and unrelated
    /// `#` characters (such as `#include` or comments) are preserved verbatim.
    pub fn expand_str(&self, input: &str) -> Result<String, PatchError> {
        if !input.contains('#') {
            return Ok(input.to_string());
        }
        let mut out = String::with_capacity(input.len());
        let mut pos = 0;
        while pos < input.len() {
            let Some(rel_hash) = input[pos..].find('#') else {
                out.push_str(&input[pos..]);
                break;
            };
            let start = pos + rel_hash;
            out.push_str(&input[pos..start]);
            let after_open = start + 1;
            let Some(rel_close) = input[after_open..].find('#') else {
                out.push_str(&input[start..]);
                break;
            };
            let end = after_open + rel_close;
            let candidate = &input[after_open..end];
            if let Some(value) = self.lookup_token(candidate)? {
                out.push_str(&value);
                pos = end + 1;
            } else {
                out.push('#');
                pos = after_open;
            }
        }
        Ok(out)
    }

    /// Resolves a bare `StrRef<n>` or `2DAMEMORY<n>` token (case-insensitive, whole
    /// trimmed value). Unbound tokens fail with `PatchError::UndefinedToken`;
    /// non-token values are returned unchanged.
    pub fn resolve_bare(&self, raw: &str) -> Result<String, PatchError> {
        let trimmed = raw.trim();
        if let Some(value) = self.lookup_token(trimmed)? {
            return Ok(value);
        }
        Ok(raw.to_string())
    }

    /// Resolves a `StrRef` / SSF slot value (`StrRef<n>`, `2DAMEMORY<n>`,
    /// integer `u32`, or `-1` / `****` / `4294967295` -> `u32::MAX`).
    pub fn resolve_strref(&self, raw: &str) -> Result<u32, PatchError> {
        let trimmed = raw.trim();
        if trimmed == "-1" || trimmed == "****" {
            return Ok(u32::MAX);
        }
        let resolved = self.resolve_bare(trimmed)?;
        let res_trim = resolved.trim();
        if res_trim == "-1" || res_trim == "****" {
            return Ok(u32::MAX);
        }
        parse_u32_radix(res_trim).ok_or_else(|| PatchError::InvalidDirectiveValue {
            key: "StrRef".to_string(),
            value: raw.to_string(),
        })
    }
}

/// Returns whether `expr` is the standalone `High()` token (case-insensitive, UTF-8 safe).
pub fn is_high_token(expr: &str) -> bool {
    expr.trim().eq_ignore_ascii_case("high()")
}

/// Evaluates the standalone `High()` token against `high`.
/// Returns `Some(high.to_string())` when `expr` is `High()` (case-insensitive), else `None`.
pub fn eval_high(expr: &str, high: usize) -> Option<String> {
    is_high_token(expr).then(|| high.to_string())
}

/// Parses a `u32` from decimal or `0x`-prefixed hexadecimal.
pub fn parse_u32_radix(s: &str) -> Option<u32> {
    let s = s.trim();
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16).ok()
    } else {
        s.parse::<u32>().ok()
    }
}

/// Parses a `usize` from decimal or `0x`-prefixed hexadecimal.
pub fn parse_usize_radix(s: &str) -> Option<usize> {
    let s = s.trim();
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        usize::from_str_radix(hex, 16).ok()
    } else {
        s.parse::<usize>().ok()
    }
}
