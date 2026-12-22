//! Lexical fallback for `RUST_POLLING_SLEEP_LOOP`, `RUST_SERDE_VALUE_ROUNDTRIP`,
//! and `RUST_NESTED_LOCK_MAP` when `syn::parse_file` fails on invalid/incomplete syntax.

use std::collections::BTreeSet;

use core_contract::types::Finding;
use core_scanner::walker::ScannedFile;

use super::dirty_tricks::MAX_SHORT_POLL_SLEEP_MS;
use crate::rules_catalog::make_finding;
use crate::strip::StrippedLine;

#[derive(Clone, Copy, PartialEq, Eq)]
enum LoopBackoff {
    Absent,
    Present,
}

/// Scans raw/stripped Rust lines for anti-dirty-trick patterns when AST parsing fails.
pub(crate) fn collect_lexical_dirty_trick_findings(
    file: &ScannedFile,
    raw_lines: &[&str],
    stripped: &[StrippedLine],
    findings: &mut Vec<Finding>,
) {
    if !file.scope.is_production_code() {
        return;
    }
    let mut in_serialize = false;
    let mut serialize_depth = 0usize;
    let mut loop_depth = 0usize;
    let mut loop_backoff = LoopBackoff::Absent;
    let mut pending_poll_lines: Vec<usize> = Vec::new();
    let mut emitted = BTreeSet::new();

    for (idx, line) in stripped.iter().enumerate() {
        if line.in_test {
            continue;
        }
        let code = line.code.as_str();
        let trimmed = code.trim();
        let line_no = idx + 1;
        let raw_line = raw_lines.get(idx).copied().unwrap_or("").trim();

        let opens = code.chars().filter(|&c| c == '{').count();
        let closes = code.chars().filter(|&c| c == '}').count();

        if !in_serialize
            && trimmed.starts_with("impl")
            && code.contains("Serialize")
            && code.contains(" for ")
        {
            in_serialize = true;
            serialize_depth = opens.saturating_sub(closes).max(1);
        } else if in_serialize {
            if code.contains("serde_json::to_value(")
                && emitted.insert(("RUST_SERDE_VALUE_ROUNDTRIP", line_no))
            {
                findings.push(make_finding(
                    "RUST_SERDE_VALUE_ROUNDTRIP",
                    file,
                    line_no,
                    raw_line,
                ));
            }
            serialize_depth = serialize_depth.saturating_add(opens).saturating_sub(closes);
            if serialize_depth == 0 {
                in_serialize = false;
            }
        }

        if (code.contains("serde_json::from_value(serde_json::to_value(")
            || code.contains("serde_json::from_value(serde_json::json!")
            || code.contains("serde_json::from_value(json!"))
            && emitted.insert(("RUST_SERDE_VALUE_ROUNDTRIP", line_no))
        {
            findings.push(make_finding(
                "RUST_SERDE_VALUE_ROUNDTRIP",
                file,
                line_no,
                raw_line,
            ));
        }

        let compact: String = code.chars().filter(|c| !c.is_whitespace()).collect();
        if has_lexical_nested_lock_map(&compact)
            && emitted.insert(("RUST_NESTED_LOCK_MAP", line_no))
        {
            findings.push(make_finding(
                "RUST_NESTED_LOCK_MAP",
                file,
                line_no,
                raw_line,
            ));
        }

        if loop_depth == 0 && (trimmed.starts_with("loop") || trimmed.starts_with("while ")) {
            loop_depth = opens.saturating_sub(closes);
            loop_backoff = LoopBackoff::Absent;
            pending_poll_lines.clear();
            if loop_depth > 0 {
                if has_lexical_backoff(code) {
                    loop_backoff = LoopBackoff::Present;
                }
                if has_lexical_short_sleep(code) {
                    pending_poll_lines.push(line_no);
                }
            }
        } else if loop_depth > 0 {
            if has_lexical_backoff(code) {
                loop_backoff = LoopBackoff::Present;
            }
            if has_lexical_short_sleep(code) {
                pending_poll_lines.push(line_no);
            }
            loop_depth = loop_depth.saturating_add(opens).saturating_sub(closes);
            if loop_depth == 0 {
                flush_poll_lines(
                    file,
                    raw_lines,
                    &mut pending_poll_lines,
                    loop_backoff,
                    &mut emitted,
                    findings,
                );
            }
        }
    }
    if loop_depth > 0 {
        flush_poll_lines(
            file,
            raw_lines,
            &mut pending_poll_lines,
            loop_backoff,
            &mut emitted,
            findings,
        );
    }
}

fn flush_poll_lines(
    file: &ScannedFile,
    raw_lines: &[&str],
    pending: &mut Vec<usize>,
    backoff: LoopBackoff,
    emitted: &mut BTreeSet<(&'static str, usize)>,
    findings: &mut Vec<Finding>,
) {
    if backoff == LoopBackoff::Present {
        pending.clear();
        return;
    }
    for pl in pending.drain(..) {
        if emitted.insert(("RUST_POLLING_SLEEP_LOOP", pl)) {
            let pl_raw = raw_lines
                .get(pl.saturating_sub(1))
                .copied()
                .unwrap_or("")
                .trim();
            findings.push(make_finding("RUST_POLLING_SLEEP_LOOP", file, pl, pl_raw));
        }
    }
}

fn has_lexical_backoff(code: &str) -> bool {
    code.contains("*=") || code.contains("saturating_mul") || code.contains("checked_mul")
}

fn has_lexical_short_sleep(code: &str) -> bool {
    let Some(pos) = code.find("from_millis(") else {
        return false;
    };
    if !code.contains("sleep(") {
        return false;
    }
    let after = &code[pos + "from_millis(".len()..];
    let digits: String = after
        .trim_start()
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    matches!(
        digits.parse::<u64>(),
        Ok(ms) if (1..=MAX_SHORT_POLL_SLEEP_MS).contains(&ms)
    )
}

fn has_lexical_nested_lock_map(compact: &str) -> bool {
    let has_outer = compact.contains("Mutex<HashMap<")
        || compact.contains("RwLock<HashMap<")
        || compact.contains("Mutex<BTreeMap<")
        || compact.contains("RwLock<BTreeMap<");
    if !has_outer {
        return false;
    }
    let Some(arc_idx) = compact.find("Arc<") else {
        return false;
    };
    let tail = &compact[arc_idx..];
    let has_inner_lock = tail.contains("Mutex<") || tail.contains("RwLock<");
    if !has_inner_lock {
        return false;
    }
    !(tail.contains("Mutex<()>") || tail.contains("RwLock<()>"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::regions::strip_rust_with_parsed_ast;
    use core_contract::types::{FileScope, Lang};
    use core_scanner::walker::new_scanned_file;

    #[test]
    fn lexical_fallback_catches_all_three_rules_on_broken_syntax() {
        let broken = "\
use std::collections::HashMap;\n\
use std::sync::{Arc, Mutex};\n\
pub struct S { m: Mutex<HashMap<String, Arc<Mutex<usize>>>> }\n\
fn c(x: &Src) -> Result<Dst, E> { serde_json::from_value(serde_json::to_value(x)?) }\n\
async fn w() {\n\
    loop {\n\
        tokio::time::sleep(Duration::from_millis(25)).await;\n\
        let unclosed = (\n\
";
        let file = new_scanned_file(
            "src/lib.rs".to_string(),
            "src/lib.rs".into(),
            Lang::Rust,
            FileScope::Production,
        );
        let raw_lines: Vec<&str> = broken.lines().collect();
        let stripped = strip_rust_with_parsed_ast(broken, None);
        let mut findings = Vec::new();
        collect_lexical_dirty_trick_findings(&file, &raw_lines, &stripped, &mut findings);
        let ids: BTreeSet<&str> = findings.iter().map(|f| f.rule_id.as_str()).collect();
        assert!(
            ids.contains("RUST_NESTED_LOCK_MAP"),
            "missing nested lock: {ids:?}"
        );
        assert!(
            ids.contains("RUST_SERDE_VALUE_ROUNDTRIP"),
            "missing roundtrip: {ids:?}"
        );
        assert!(
            ids.contains("RUST_POLLING_SLEEP_LOOP"),
            "missing poll loop: {ids:?}"
        );
    }
}
