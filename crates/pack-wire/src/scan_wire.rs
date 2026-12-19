//! Static cross-language wire contract scanner across Rust, Go, and TypeScript files.

use std::collections::BTreeSet;

use core_contract::types::{FileScope, Finding, Lang, Layer, RepoConfig, Severity};
use core_scanner::walker::{ScannedFile, read_file_text};
use core_scanner::workspace_roots::path_glob_matches;
use rayon::prelude::*;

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

#[derive(Default)]
struct FileWireScan<'a> {
    findings: Vec<Finding>,
    emitted_topics: BTreeSet<String>,
    frontend_subs: Vec<(&'a ScannedFile, usize, String, String)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EventParityMode {
    Disabled,
    Enabled,
}

/// Scans discovered workspace files for cross-language wire contract drift.
#[must_use]
pub fn scan_wire_contracts(files: &[ScannedFile], config: &RepoConfig) -> Vec<Finding> {
    let has_backend = files
        .iter()
        .any(|f| !f.is_manifest && matches!(f.lang, Lang::Rust | Lang::Go));
    let has_frontend = files
        .iter()
        .any(|f| !f.is_manifest && f.lang == Lang::TypeScript);
    let parity = if has_backend && has_frontend {
        EventParityMode::Enabled
    } else {
        EventParityMode::Disabled
    };

    let targets: Vec<&ScannedFile> = files
        .iter()
        .filter(|f| {
            !f.is_manifest
                && f.scope == FileScope::Production
                && matches!(f.lang, Lang::Rust | Lang::Go | Lang::TypeScript)
        })
        .collect();

    let per_file: Vec<FileWireScan<'_>> = if targets.len() >= 8 {
        targets
            .par_iter()
            .map(|file| scan_single_wire_file(file, config, parity))
            .collect()
    } else {
        targets
            .iter()
            .map(|file| scan_single_wire_file(file, config, parity))
            .collect()
    };

    let mut findings = Vec::new();
    let mut emitted_topics = BTreeSet::new();
    let mut frontend_subs = Vec::new();
    for mut item in per_file {
        findings.append(&mut item.findings);
        emitted_topics.extend(item.emitted_topics);
        frontend_subs.append(&mut item.frontend_subs);
    }

    if parity == EventParityMode::Enabled {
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

fn scan_single_wire_file<'a>(
    file: &'a ScannedFile,
    config: &RepoConfig,
    parity: EventParityMode,
) -> FileWireScan<'a> {
    let mut out = FileWireScan::default();
    let Some(raw) = read_file_text(file) else {
        return out;
    };

    match file.lang {
        Lang::Rust => scan_rust_wire_file(file, raw, config, parity, &mut out),
        Lang::Go => scan_go_wire_file(file, raw, config, parity, &mut out),
        Lang::TypeScript => scan_ts_wire_file(file, raw, config, parity, &mut out),
        Lang::Agnostic | Lang::CrossWire => {}
    }

    out
}

fn scan_rust_wire_file(
    file: &ScannedFile,
    raw: &str,
    config: &RepoConfig,
    parity: EventParityMode,
    out: &mut FileWireScan<'_>,
) {
    let check_dtos = !config.wire_dto_types.is_empty();
    let check_scrapes = !is_codec_file(&file.rel_path, &config.wire_codec_globs);
    let check_topics = parity == EventParityMode::Enabled;
    if !check_dtos && !check_scrapes && !check_topics {
        return;
    }

    let lines: Vec<&str> = if check_dtos {
        raw.lines().collect()
    } else {
        Vec::new()
    };

    let mut scrape_hits: Vec<(usize, &str)> = Vec::new();
    for (idx, line) in raw.lines().enumerate() {
        let trimmed = line.trim();
        let is_comment = trimmed.starts_with("//");
        if check_topics {
            for p in &config.wire_backend_event_prefixes {
                if let Some(topic) = extract_string_after(line, p) {
                    out.emitted_topics.insert(topic);
                }
            }
        }
        if is_comment {
            continue;
        }
        if check_scrapes && trimmed.contains(".get(\"") && trimmed.contains(".and_then(") {
            scrape_hits.push((idx + 1, trimmed));
        }
        if check_dtos {
            check_dto_line_destructure(
                file,
                &lines,
                idx,
                trimmed,
                &config.wire_dto_types,
                &mut out.findings,
            );
        }
    }

    if scrape_hits.len() >= 3
        && let Some(&(line_no, snippet)) = scrape_hits.first()
    {
        let mut f = wire_finding("WIRE_STRINGLY_JSON_SCRAPE", file, line_no, snippet);
        f.what = format!(
            "File '{}' performs {} untyped `.get(\"key\").and_then(...)` JSON scrapes instead of decoding typed structs.",
            file.rel_path,
            scrape_hits.len()
        );
        out.findings.push(f);
    }
}

fn check_dto_line_destructure(
    file: &ScannedFile,
    lines: &[&str],
    idx: usize,
    trimmed: &str,
    dto_types: &[String],
    findings: &mut Vec<Finding>,
) {
    if !trimmed.contains('{')
        || trimmed.starts_with("pub struct ")
        || trimmed.starts_with("struct ")
    {
        return;
    }
    for dto in dto_types {
        let matches_dto = trimmed.match_indices(dto.as_str()).any(|(pos, _)| {
            let after = &trimmed[pos + dto.len()..];
            after.starts_with(" {") || after.starts_with('{')
        });
        if matches_dto {
            let mut span = String::new();
            for line in lines.iter().skip(idx).take(8) {
                if !span.is_empty() {
                    span.push(' ');
                }
                span.push_str(line);
            }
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

fn scan_go_wire_file(
    file: &ScannedFile,
    raw: &str,
    config: &RepoConfig,
    parity: EventParityMode,
    out: &mut FileWireScan<'_>,
) {
    let check_raw_api = !config.wire_client_dirs.is_empty()
        && !in_allowed_dir(&file.rel_path, &config.wire_client_dirs);
    let check_topics = parity == EventParityMode::Enabled;
    if !check_raw_api && !check_topics {
        return;
    }

    for (idx, line) in raw.lines().enumerate() {
        if check_topics {
            for p in &config.wire_backend_event_prefixes {
                if let Some(topic) = extract_string_after(line, p) {
                    out.emitted_topics.insert(topic);
                }
            }
        }
        if check_raw_api {
            let trimmed = line.trim();
            if trimmed.starts_with("//") {
                continue;
            }
            let Some(matched_prefix) = config
                .wire_api_prefixes
                .iter()
                .find(|p| trimmed.contains(p.as_str()))
            else {
                continue;
            };
            let has_http_call = trimmed.contains("http.NewRequest")
                || trimmed.contains("http.Get(")
                || trimmed.contains("http.Post(")
                || trimmed.contains("http.Head(");
            if has_http_call {
                let mut f = wire_finding("WIRE_RAW_RPC_CALL", file, idx + 1, trimmed);
                f.what = format!(
                    "Backend/client Go code issues a raw HTTP call matching '{matched_prefix}...' outside `wire_client_dirs`."
                );
                out.findings.push(f);
            }
        }
    }
}

fn scan_ts_wire_file<'a>(
    file: &'a ScannedFile,
    raw: &str,
    config: &RepoConfig,
    parity: EventParityMode,
    out: &mut FileWireScan<'a>,
) {
    let check_fetch = !config.wire_client_dirs.is_empty()
        && !in_allowed_dir(&file.rel_path, &config.wire_client_dirs);
    let check_subs = parity == EventParityMode::Enabled;
    if !check_fetch && !check_subs {
        return;
    }

    for (idx, line) in raw.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with("//") {
            continue;
        }
        if check_fetch
            && let Some(matched_prefix) = config.wire_api_prefixes.iter().find(|prefix| {
                trimmed.contains(&format!("fetch(\"{prefix}"))
                    || trimmed.contains(&format!("fetch('{prefix}"))
                    || trimmed.contains(&format!("fetch(`{prefix}"))
            })
        {
            let mut f = wire_finding("WIRE_RAW_RPC_CALL", file, idx + 1, trimmed);
            f.what = format!(
                "Frontend code calls `fetch(\"{matched_prefix}...\")` outside the configured typed transport client directory."
            );
            out.findings.push(f);
        }
        if check_subs {
            for p in &config.wire_frontend_event_prefixes {
                if let Some(topic) = extract_string_after(trimmed, p) {
                    out.frontend_subs
                        .push((file, idx + 1, topic, trimmed.to_string()));
                }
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
    allowed.iter().any(|dir| {
        let d = dir.trim_end_matches('/');
        rel == d || (rel.starts_with(d) && rel.as_bytes().get(d.len()) == Some(&b'/'))
    })
}

fn is_codec_file(rel: &str, codec_globs: &[String]) -> bool {
    codec_globs.iter().any(|glob| path_glob_matches(glob, rel))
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
