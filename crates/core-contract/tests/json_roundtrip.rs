//! Round-trip and error-handling tests for RFC-8259 JSON parser/serializer.

use core_contract::json::{JsonStyle, Value, parse_json, to_json_string};

#[test]
fn json_round_trip_and_surrogates() {
    let src = r#"{"b":[true,null,-42,3.5],"emoji":"\uD83D\uDE00","text":"hi\n\"world\""}"#;
    let parsed = parse_json(src).unwrap();
    let compact = to_json_string(&parsed, JsonStyle::Compact);
    let reparsed = parse_json(&compact).unwrap();
    assert_eq!(parsed, reparsed);
    assert_eq!(
        reparsed
            .as_object()
            .unwrap()
            .get("emoji")
            .and_then(Value::as_str),
        Some("😀")
    );
}

#[test]
fn json_rejects_excessive_nesting() {
    let mut deep = "[".repeat(132);
    deep.push_str(&"]".repeat(132));
    let err = parse_json(&deep).unwrap_err();
    assert!(err.contains("128"), "got: {err}");
}
