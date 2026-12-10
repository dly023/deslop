//! Zero-dependency parser for repository-level `deslop.toml` settings.

use std::fs;
use std::path::Path;

use crate::types::{Lang, RepoConfig};

/// Loads `<root>/deslop.toml` if present, falling back to `RepoConfig::default()` if absent.
///
/// # Errors
/// Returns a self-explanatory message if `deslop.toml` exists but contains invalid syntax or unknown fields.
pub fn load_repo_config(root: &Path) -> Result<RepoConfig, String> {
    let path = root.join("deslop.toml");
    if !path.is_file() {
        return Ok(RepoConfig::default());
    }
    let content = fs::read_to_string(&path).map_err(|err| {
        format!(
            "Could not read '{}': {err}. Fix file permissions or check the path.",
            path.display()
        )
    })?;
    parse_repo_config(&content)
}

/// Parses `deslop.toml` source text into `RepoConfig`.
///
/// # Errors
/// Reports the exact line number, bad key/value, and expected format.
pub(crate) fn parse_repo_config(raw: &str) -> Result<RepoConfig, String> {
    let mut cfg = RepoConfig::default();
    let lines: Vec<&str> = raw.lines().collect();
    let mut idx = 0usize;
    while idx < lines.len() {
        let stripped = strip_toml_comment(lines[idx]).trim();
        if stripped.is_empty() {
            idx += 1;
            continue;
        }
        let mut combined = stripped.to_string();
        let start_line = idx + 1;
        while has_unclosed_bracket(&combined) && idx + 1 < lines.len() {
            idx += 1;
            combined.push(' ');
            combined.push_str(strip_toml_comment(lines[idx]).trim());
        }
        let Some((key_raw, val_raw)) = combined.split_once('=') else {
            return Err(format!(
                "Invalid deslop.toml at line {start_line}: expected `key = value`, found `{combined}`."
            ));
        };
        let key = key_raw.trim();
        let val = val_raw.trim();
        match key {
            "languages" => {
                for item in parse_str_array(val, start_line, key)? {
                    let lang = Lang::parse(&item).ok_or_else(|| {
                        format!(
                            "Invalid deslop.toml at line {start_line}: unknown language '{item}'. Supported values are rust, go, typescript."
                        )
                    })?;
                    if !cfg.languages.contains(&lang) {
                        cfg.languages.push(lang);
                    }
                }
            }
            "max_prod_file_lines" => {
                let n = val.parse::<usize>().map_err(|_| {
                    format!(
                        "Invalid deslop.toml at line {start_line}: `max_prod_file_lines` must be a positive integer, found `{val}`."
                    )
                })?;
                if n == 0 {
                    return Err(format!(
                        "Invalid deslop.toml at line {start_line}: `max_prod_file_lines` must be at least 1."
                    ));
                }
                cfg.max_prod_file_lines = n;
            }
            "layer_order" => cfg.layer_order = parse_str_array(val, start_line, key)?,
            "exclude_dirs" => cfg.exclude_dirs = parse_str_array(val, start_line, key)?,
            "disabled_rules" => cfg.disabled_rules = parse_str_array(val, start_line, key)?,
            "wire_dto_types" => cfg.wire_dto_types = parse_str_array(val, start_line, key)?,
            "wire_client_dirs" => cfg.wire_client_dirs = parse_str_array(val, start_line, key)?,
            other => {
                return Err(format!(
                    "Invalid deslop.toml at line {start_line}: unknown key `{other}`. Allowed keys: languages, max_prod_file_lines, layer_order, exclude_dirs, disabled_rules, wire_dto_types, wire_client_dirs."
                ));
            }
        }
        idx += 1;
    }
    Ok(cfg)
}

fn strip_toml_comment(line: &str) -> &str {
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_double {
            if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
        } else if in_single {
            if ch == '\'' {
                in_single = false;
            }
        } else if ch == '"' {
            in_double = true;
        } else if ch == '\'' {
            in_single = true;
        } else if ch == '#' {
            return &line[..idx];
        }
    }
    line
}

fn has_unclosed_bracket(text: &str) -> bool {
    let mut depth = 0isize;
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for ch in text.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_double {
            if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
        } else if in_single {
            if ch == '\'' {
                in_single = false;
            }
        } else if ch == '"' {
            in_double = true;
        } else if ch == '\'' {
            in_single = true;
        } else if ch == '[' {
            depth += 1;
        } else if ch == ']' {
            depth -= 1;
        }
    }
    depth > 0
}

fn parse_str_array(raw: &str, line: usize, key: &str) -> Result<Vec<String>, String> {
    let trimmed = raw.trim();
    if !trimmed.starts_with('[') || !trimmed.ends_with(']') {
        return Err(format!(
            "Invalid deslop.toml at line {line}: `{key}` must be a string list like [\"a\", \"b\"]."
        ));
    }
    let inner = trimmed[1..trimmed.len() - 1].trim();
    if inner.is_empty() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for ch in inner.chars() {
        if let Some(q) = quote {
            if escaped {
                cur.push(ch);
                escaped = false;
            } else if q == '"' && ch == '\\' {
                escaped = true;
            } else if ch == q {
                quote = None;
                out.push(std::mem::take(&mut cur));
            } else {
                cur.push(ch);
            }
        } else if ch == '"' || ch == '\'' {
            quote = Some(ch);
        } else if ch.is_whitespace() || ch == ',' {
            continue;
        } else {
            return Err(format!(
                "Invalid deslop.toml at line {line}: `{key}` elements must be quoted strings."
            ));
        }
    }
    if quote.is_some() {
        return Err(format!(
            "Invalid deslop.toml at line {line}: unterminated string in `{key}`."
        ));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_full_deslop_toml() {
        let cfg = parse_repo_config(
            r#"
languages = ["rust", "go"]
max_prod_file_lines = 500 # keep files concise
layer_order = [
  "core",
  "pack",
  "cli",
]
exclude_dirs = ["fixtures"]
disabled_rules = []
"#,
        )
        .unwrap();
        assert_eq!(cfg.languages, vec![Lang::Rust, Lang::Go]);
        assert_eq!(cfg.max_prod_file_lines, 500);
        assert_eq!(cfg.layer_order, vec!["core", "pack", "cli"]);
        assert_eq!(cfg.exclude_dirs, vec!["fixtures"]);
    }

    #[test]
    fn rejects_unknown_key_with_helpful_hint() {
        let err = parse_repo_config("bogus = 1").unwrap_err();
        assert!(err.contains("Allowed keys"), "got: {err}");
    }
}
