//! SARIF 2.1.0 serializer for `deslop` static findings.

use core_contract::types::{Finding, Severity};
use serde_json::{Value, json};

pub(crate) fn render_check_sarif(findings: &[Finding]) -> String {
    let results: Vec<Value> = findings
        .iter()
        .map(|f| {
            let level = match f.severity {
                Severity::Error => "error",
                Severity::Warning => "warning",
            };
            json!({
                "ruleId": f.rule_id,
                "level": level,
                "message": {
                    "text": format!("{} Why: {} Fix: {}", f.what, f.why, f.fix),
                },
                "locations": [{
                    "physicalLocation": {
                        "artifactLocation": { "uri": f.file },
                        "region": { "startLine": f.line.max(1) },
                    }
                }],
            })
        })
        .collect();

    let root = json!({
        "version": "2.1.0",
        "runs": [{
            "tool": {
                "driver": { "name": "deslop" }
            },
            "results": results,
        }],
    });
    format!("{root:#}\n")
}
