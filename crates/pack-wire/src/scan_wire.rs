//! Static cross-language wire contract scanner across Rust, Go, and TypeScript files.

use std::collections::BTreeSet;
use std::fs;

use core_contract::types::{FileScope, Finding, Lang, Layer, RepoConfig, Severity};
use core_scanner::walker::ScannedFile;

use crate::rules_catalog::WIRE_RULES;

const DOM_EVENTS: &[&str] = &[
    "click",
    "dblclick",
    "keydown",
    "keyup",
    "keypress",
    "mousedown",
    "mouseup",
    "mousemove",
    "mouseenter",
    "mouseleave",
    "focus",
    "blur",
    "input",
    "change",
    "submit",
    "resize",
    "scroll",
    "load",
    "unload",
    "beforeunload",
    "message",
    "open",
    "close",
    "error",
    "abort",
    "domcontentloaded",
    "DOMContentLoaded",
];

/// Scans discovered workspace files for cross-language wire contract drift.
#[must_use]
pub fn scan_wire_contracts(files: &[ScannedFile], config: &RepoConfig) -> Vec<Finding> {
    let mut findings = Vec::new();
    let has_backend = files
        .iter()
        .any(|f| !f.is_manifest && matches!(f.lang, Lang::Rust | Lang::Go));
    let has_frontend = files
        .iter()
        .any(|f| !f.is_manifest && f.lang == Lang::TypeScript);

    let mut emitted_topics = BTreeSet::new();
    let mut frontend_subs: Vec<(&ScannedFile, usize, String, String)> = Vec::new();

    for file in files {
        if file.is_manifest || file.scope != FileScope::Production {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&file.abs_path) else {
            continue;
        };

        match file.lang {
            Lang::Rust => {
                if !config.wire_dto_types.is_empty() {
                    check_exhaustive_destructure(file, &raw, &config.wire_dto_types, &mut findings);
                }
                if !is_codec_file(&file.rel_path) {
                    check_stringly_json_scrapes(file, &raw, &mut findings);
                }
                if has_backend && has_frontend {
                    collect_backend_topics(&raw, &mut emitted_topics);
                }
            }
            Lang::Go => {
                if has_backend && has_frontend {
                    collect_backend_topics(&raw, &mut emitted_topics);
                }
            }
            Lang::TypeScript => {
                if !config.wire_client_dirs.is_empty()
                    && !in_allowed_dir(&file.rel_path, &config.wire_client_dirs)
                {
                    check_raw_fetch_calls(file, &raw, &mut findings);
                }
                if has_backend && has_frontend {
                    collect_frontend_subscriptions(file, &raw, &mut frontend_subs);
                }
            }
            Lang::Agnostic | Lang::CrossWire => {}
        }
    }

    if has_backend && has_frontend {
        for (file, line, topic, raw_line) in frontend_subs {
            if !DOM_EVENTS.contains(&topic.as_str()) && !emitted_topics.contains(&topic) {
                let mut f = wire_finding("WIRE_ORPHAN_EVENT_TOPIC", file, line, &raw_line);
                f.what = format!(
                    "Frontend subscribes to custom event topic '{topic}', which is never emitted by backend code."
                );
                findings.push(f);
            }
        }
    }

    findings
}

fn check_exhaustive_destructure(
    file: &ScannedFile,
    raw: &str,
    dto_types: &[String],
    findings: &mut Vec<Finding>,
) {
    let lines: Vec<&str> = raw.lines().collect();
    for (idx, &raw_line) in lines.iter().enumerate() {
        let trimmed = raw_line.trim();
        if trimmed.starts_with("//") {
            continue;
        }
        for dto in dto_types {
            let pat = format!("{dto} {{");
            let pat_compact = format!("{dto}{{");
            if (trimmed.contains(&pat) || trimmed.contains(&pat_compact))
                && !trimmed.starts_with("pub struct ")
                && !trimmed.starts_with("struct ")
            {
                let span: String = lines
                    .iter()
                    .skip(idx)
                    .take(8)
                    .copied()
                    .collect::<Vec<_>>()
                    .join(" ");
                let head = span.split('}').next().unwrap_or("");
                if head.contains(", ..") || head.contains("{ ..") || head.contains("{..") {
                    let mut f = wire_finding("WIRE_EXHAUSTIVE_DESTRUCTURE", file, idx + 1, trimmed);
                    f.what = format!(
                        "Protocol DTO '{dto}' is destructured with wildcard `..`, silently ignoring fields."
                    );
                    findings.push(f);
                }
            }
        }
    }
}

fn check_stringly_json_scrapes(file: &ScannedFile, raw: &str, findings: &mut Vec<Finding>) {
    let mut hits: Vec<(usize, &str)> = Vec::new();
    for (idx, line) in raw.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with("//") {
            continue;
        }
        let get_str_and_then = trimmed.contains(".get(\"") && trimmed.contains(".and_then(");
        if get_str_and_then {
            hits.push((idx + 1, trimmed));
        }
    }
    if hits.len() >= 3
        && let Some(&(line_no, snippet)) = hits.first()
    {
        let mut f = wire_finding("WIRE_STRINGLY_JSON_SCRAPE", file, line_no, snippet);
        f.what = format!(
            "File '{}' performs {} untyped `.get(\"key\").and_then(...)` JSON scrapes instead of decoding typed structs.",
            file.rel_path,
            hits.len()
        );
        findings.push(f);
    }
}

fn check_raw_fetch_calls(file: &ScannedFile, raw: &str, findings: &mut Vec<Finding>) {
    for (idx, line) in raw.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with("//") {
            continue;
        }
        if trimmed.contains("fetch(\"/api/")
            || trimmed.contains("fetch('/api/")
            || trimmed.contains("fetch(`/api/")
        {
            findings.push(wire_finding("WIRE_RAW_RPC_CALL", file, idx + 1, trimmed));
        }
    }
}

fn collect_backend_topics(raw: &str, out: &mut BTreeSet<String>) {
    const PREFIXES: &[&str] = &[
        "emit_event(\"",
        "emit(\"",
        "publish_event(\"",
        "event: \"",
        "\"event\": \"",
        "EmitEvent(\"",
        "Emit(\"",
    ];
    for line in raw.lines() {
        for p in PREFIXES {
            if let Some(topic) = extract_string_after(line, p) {
                out.insert(topic);
            }
        }
    }
}

fn collect_frontend_subscriptions<'a>(
    file: &'a ScannedFile,
    raw: &str,
    out: &mut Vec<(&'a ScannedFile, usize, String, String)>,
) {
    const PREFIXES: &[&str] = &[
        "addEventListener(\"",
        "addEventListener('",
        "onEvent(\"",
        "onEvent('",
        "subscribe(\"",
        "subscribe('",
    ];
    for (idx, line) in raw.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with("//") {
            continue;
        }
        for p in PREFIXES {
            if let Some(topic) = extract_string_after(trimmed, p) {
                out.push((file, idx + 1, topic, trimmed.to_string()));
            }
        }
    }
}

fn extract_string_after(line: &str, prefix: &str) -> Option<String> {
    let pos = line.find(prefix)?;
    let quote = prefix.as_bytes().last().copied()?;
    let rest = &line[pos + prefix.len()..];
    let end = rest.find(char::from(quote))?;
    let val = rest[..end].trim();
    if val.is_empty() {
        None
    } else {
        Some(val.to_string())
    }
}

fn in_allowed_dir(rel: &str, allowed: &[String]) -> bool {
    allowed
        .iter()
        .any(|dir| rel == dir || rel.starts_with(&format!("{}/", dir.trim_end_matches('/'))))
}

fn is_codec_file(rel: &str) -> bool {
    rel.ends_with("json.rs")
        || rel.ends_with("builder.rs")
        || rel.ends_with("waiver.rs")
        || rel.ends_with("ratchet.rs")
        || rel.ends_with("timings.rs")
}

fn wire_finding(rule_id: &str, file: &ScannedFile, line: usize, snippet: &str) -> Finding {
    let spec = WIRE_RULES.iter().find(|r| r.id == rule_id);
    let (severity, what, why, fix) = match spec {
        Some(s) => (
            s.default_severity,
            s.summary.to_string(),
            s.why.to_string(),
            s.fix.to_string(),
        ),
        None => (
            Severity::Warning,
            format!("Wire contract finding '{rule_id}'."),
            "Cross-language contract parity check flagged this pattern.".to_string(),
            "Align frontend and backend contracts using shared typed definitions.".to_string(),
        ),
    };
    Finding {
        rule_id: rule_id.to_string(),
        lang: Lang::CrossWire,
        layer: Layer::StaticD0,
        severity,
        file: file.rel_path.clone(),
        line,
        what,
        why,
        fix,
        snippet: snippet.to_string(),
    }
}
