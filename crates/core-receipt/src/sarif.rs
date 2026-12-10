//! SARIF 2.1.0 serializer for `deslop` static findings.

use std::collections::BTreeMap;

use core_contract::json::{JsonStyle, Value, int_from_usize, to_json_string};
use core_contract::types::{Finding, Severity};

pub(crate) fn render_check_sarif(findings: &[Finding]) -> String {
    let results: Vec<Value> = findings
        .iter()
        .map(|f| {
            let level = match f.severity {
                Severity::Error => "error",
                Severity::Warning => "warning",
            };
            let mut msg = BTreeMap::new();
            msg.insert(
                "text".to_string(),
                Value::Str(format!("{} Why: {} Fix: {}", f.what, f.why, f.fix)),
            );
            let mut artifact = BTreeMap::new();
            artifact.insert("uri".to_string(), Value::Str(f.file.clone()));
            let mut region = BTreeMap::new();
            region.insert("startLine".to_string(), int_from_usize(f.line.max(1)));
            let mut phys = BTreeMap::new();
            phys.insert("artifactLocation".to_string(), Value::Object(artifact));
            phys.insert("region".to_string(), Value::Object(region));
            let mut loc = BTreeMap::new();
            loc.insert("physicalLocation".to_string(), Value::Object(phys));

            let mut item = BTreeMap::new();
            item.insert("ruleId".to_string(), Value::Str(f.rule_id.clone()));
            item.insert("level".to_string(), Value::Str(level.to_string()));
            item.insert("message".to_string(), Value::Object(msg));
            item.insert(
                "locations".to_string(),
                Value::Array(vec![Value::Object(loc)]),
            );
            Value::Object(item)
        })
        .collect();

    let mut driver = BTreeMap::new();
    driver.insert("name".to_string(), Value::Str("deslop".to_string()));
    let mut tool = BTreeMap::new();
    tool.insert("driver".to_string(), Value::Object(driver));
    let mut run = BTreeMap::new();
    run.insert("tool".to_string(), Value::Object(tool));
    run.insert("results".to_string(), Value::Array(results));

    let mut root = BTreeMap::new();
    root.insert("version".to_string(), Value::Str("2.1.0".to_string()));
    root.insert("runs".to_string(), Value::Array(vec![Value::Object(run)]));
    to_json_string(&Value::Object(root), JsonStyle::Pretty)
}
