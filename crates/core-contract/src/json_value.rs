//! Dynamic JSON value types and deterministic sorted-key RFC-8259 serializer.

use std::collections::BTreeMap;

/// Dynamic JSON value with deterministic object key ordering.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// JSON `null`.
    Null,
    /// JSON boolean.
    Bool(bool),
    /// Signed 64-bit integer.
    Int(i64),
    /// 64-bit floating-point number.
    Float(f64),
    /// UTF-8 string.
    Str(String),
    /// Ordered JSON array.
    Array(Vec<Value>),
    /// Sorted-key JSON object.
    Object(BTreeMap<String, Value>),
}

/// Indentation style when serializing JSON.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JsonStyle {
    /// Single-line compact JSON.
    Compact,
    /// Two-space indented human-readable JSON.
    Pretty,
}

impl Value {
    /// Returns string slice if `self` is `Value::Str`.
    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s.as_str()),
            _ => None,
        }
    }

    /// Returns non-negative `usize` if `self` is a non-negative `Value::Int`.
    #[must_use]
    pub fn as_usize(&self) -> Option<usize> {
        match self {
            Self::Int(n) => usize::try_from(*n).ok(),
            _ => None,
        }
    }

    /// Returns array slice if `self` is `Value::Array`.
    #[must_use]
    pub fn as_array(&self) -> Option<&[Value]> {
        match self {
            Self::Array(items) => Some(items.as_slice()),
            _ => None,
        }
    }

    /// Returns object map if `self` is `Value::Object`.
    #[must_use]
    pub const fn as_object(&self) -> Option<&BTreeMap<String, Value>> {
        match self {
            Self::Object(map) => Some(map),
            _ => None,
        }
    }
}

/// Serializes `Value` in compact or pretty RFC-8259 form.
#[must_use]
pub fn to_json_string(value: &Value, style: JsonStyle) -> String {
    let mut out = String::new();
    write_value(value, style, 0, &mut out);
    if style == JsonStyle::Pretty {
        out.push('\n');
    }
    out
}

/// Convenience helper converting an integer index or count into `Value::Int`.
#[must_use]
pub fn int_from_usize(n: usize) -> Value {
    match i64::try_from(n) {
        Ok(v) => Value::Int(v),
        Err(_) => Value::Int(i64::MAX),
    }
}

fn write_value(value: &Value, style: JsonStyle, indent: usize, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Int(n) => out.push_str(&n.to_string()),
        Value::Float(f) => {
            if f.is_finite() {
                out.push_str(&f.to_string());
            } else {
                out.push_str("null");
            }
        }
        Value::Str(s) => write_escaped_str(s, out),
        Value::Array(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push('[');
            for (idx, item) in items.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                if style == JsonStyle::Pretty {
                    out.push('\n');
                    push_indent(out, indent + 2);
                }
                write_value(item, style, indent + 2, out);
            }
            if style == JsonStyle::Pretty {
                out.push('\n');
                push_indent(out, indent);
            }
            out.push(']');
        }
        Value::Object(map) => {
            if map.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push('{');
            for (idx, (k, v)) in map.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                if style == JsonStyle::Pretty {
                    out.push('\n');
                    push_indent(out, indent + 2);
                }
                write_escaped_str(k, out);
                out.push(':');
                if style == JsonStyle::Pretty {
                    out.push(' ');
                }
                write_value(v, style, indent + 2, out);
            }
            if style == JsonStyle::Pretty {
                out.push('\n');
                push_indent(out, indent);
            }
            out.push('}');
        }
    }
}

fn push_indent(out: &mut String, spaces: usize) {
    for _ in 0..spaces {
        out.push(' ');
    }
}

fn write_escaped_str(s: &str, out: &mut String) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{0008}' => out.push_str("\\b"),
            '\u{000C}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                use std::fmt::Write;
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}
