//! Zero-dependency RFC-8259 JSON parser and deterministic sorted-key serializer.

use std::collections::BTreeMap;

pub use crate::json_value::{JsonStyle, Value, int_from_usize, to_json_string};

const MAX_JSON_DEPTH: usize = 128;

/// Parses a UTF-8 JSON document into `Value`.
///
/// # Errors
/// Returns a plain-language message explaining the syntax error and byte position.
pub fn parse_json(input: &str) -> Result<Value, String> {
    let mut parser = Parser {
        bytes: input.as_bytes(),
        pos: 0,
    };
    parser.skip_ws();
    let val = parser.parse_value(0)?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() {
        return Err(format!(
            "Invalid JSON: unexpected trailing character at byte offset {}. Remove extra data after the root JSON value.",
            parser.pos
        ));
    }
    Ok(val)
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn bump(&mut self) -> Option<u8> {
        let b = self.peek()?;
        self.pos += 1;
        Some(b)
    }

    fn skip_ws(&mut self) {
        while let Some(b) = self.peek() {
            if matches!(b, b' ' | b'\n' | b'\r' | b'\t') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn parse_value(&mut self, depth: usize) -> Result<Value, String> {
        if depth > MAX_JSON_DEPTH {
            return Err(format!(
                "Invalid JSON: nesting exceeds {MAX_JSON_DEPTH} levels. Simplify the JSON structure."
            ));
        }
        self.skip_ws();
        let start = self.pos;
        match self.peek() {
            Some(b'n') => self.parse_literal(b"null", Value::Null),
            Some(b't') => self.parse_literal(b"true", Value::Bool(true)),
            Some(b'f') => self.parse_literal(b"false", Value::Bool(false)),
            Some(b'"') => self.parse_string().map(Value::Str),
            Some(b'[') => self.parse_array(depth + 1),
            Some(b'{') => self.parse_object(depth + 1),
            Some(b'-' | b'0'..=b'9') => self.parse_number(),
            Some(other) => Err(format!(
                "Invalid JSON: unexpected byte 0x{other:02x} at offset {start}."
            )),
            None => Err("Invalid JSON: input ended unexpectedly before a value.".to_string()),
        }
    }

    fn parse_literal(&mut self, expected: &[u8], val: Value) -> Result<Value, String> {
        let end = self.pos + expected.len();
        if self.bytes.get(self.pos..end) == Some(expected) {
            self.pos = end;
            Ok(val)
        } else {
            Err(format!(
                "Invalid JSON: malformed keyword at offset {}.",
                self.pos
            ))
        }
    }

    fn parse_string(&mut self) -> Result<String, String> {
        if self.bump() != Some(b'"') {
            return Err("Invalid JSON: expected opening '\"' for string.".to_string());
        }
        let mut out = String::new();
        while let Some(b) = self.bump() {
            match b {
                b'"' => return Ok(out),
                b'\\' => {
                    let esc = self.bump().ok_or_else(|| {
                        "Invalid JSON: incomplete escape sequence at end of input.".to_string()
                    })?;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000C}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let ch = self.parse_unicode_escape()?;
                            out.push(ch);
                        }
                        other => {
                            return Err(format!(
                                "Invalid JSON: unsupported escape '\\{}' at offset {}.",
                                char::from(other),
                                self.pos
                            ));
                        }
                    }
                }
                0x00..=0x1F => {
                    return Err(format!(
                        "Invalid JSON: unescaped control character in string at offset {}.",
                        self.pos
                    ));
                }
                _ => {
                    if b < 0x80 {
                        out.push(char::from(b));
                    } else {
                        let start = self.pos - 1;
                        let width = utf8_char_width(b);
                        let end = start + width;
                        let slice = self.bytes.get(start..end).ok_or_else(|| {
                            "Invalid JSON: truncated UTF-8 sequence in string.".to_string()
                        })?;
                        let text = std::str::from_utf8(slice).map_err(|_| {
                            "Invalid JSON: malformed UTF-8 sequence in string.".to_string()
                        })?;
                        out.push_str(text);
                        self.pos = end;
                    }
                }
            }
        }
        Err("Invalid JSON: unterminated string literal.".to_string())
    }

    fn parse_unicode_escape(&mut self) -> Result<char, String> {
        let code = self.read_hex4()?;
        if (0xD800..=0xDBFF).contains(&code) {
            if self.bytes.get(self.pos..self.pos + 2) != Some(b"\\u") {
                return Err(
                    "Invalid JSON: lone UTF-16 high surrogate without low surrogate.".to_string(),
                );
            }
            self.pos += 2;
            let low = self.read_hex4()?;
            if !(0xDC00..=0xDFFF).contains(&low) {
                return Err("Invalid JSON: invalid UTF-16 low surrogate.".to_string());
            }
            let combined = 0x10000 + ((u32::from(code) - 0xD800) << 10) + (u32::from(low) - 0xDC00);
            char::from_u32(combined).ok_or_else(|| {
                "Invalid JSON: surrogate pair does not map to Unicode scalar.".to_string()
            })
        } else {
            char::from_u32(u32::from(code))
                .ok_or_else(|| "Invalid JSON: lone UTF-16 low surrogate.".to_string())
        }
    }

    fn read_hex4(&mut self) -> Result<u16, String> {
        let slice = self
            .bytes
            .get(self.pos..self.pos + 4)
            .ok_or_else(|| "Invalid JSON: truncated \\uXXXX escape sequence.".to_string())?;
        let text = std::str::from_utf8(slice)
            .map_err(|_| "Invalid JSON: non-ASCII hex escape.".to_string())?;
        let val = u16::from_str_radix(text, 16)
            .map_err(|_| format!("Invalid JSON: invalid hex escape '\\u{text}'."))?;
        self.pos += 4;
        Ok(val)
    }

    fn parse_number(&mut self) -> Result<Value, String> {
        let start = self.pos;
        let mut is_float = false;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => {
                self.pos += 1;
                if matches!(self.peek(), Some(b'0'..=b'9')) {
                    return Err(
                        "Invalid JSON: leading zeros are not allowed in numbers.".to_string()
                    );
                }
            }
            Some(b'1'..=b'9') => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => {
                return Err(format!("Invalid JSON: malformed number at offset {start}."));
            }
        }
        if self.peek() == Some(b'.') {
            is_float = true;
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err("Invalid JSON: decimal point requires trailing digits.".to_string());
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            is_float = true;
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err("Invalid JSON: exponent requires digits.".to_string());
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        let slice = self
            .bytes
            .get(start..self.pos)
            .ok_or_else(|| "Invalid JSON: number slice out of bounds.".to_string())?;
        let text = std::str::from_utf8(slice)
            .map_err(|_| "Invalid JSON: non-UTF8 number token.".to_string())?;
        if is_float {
            let parsed = text
                .parse::<f64>()
                .map_err(|_| format!("Invalid JSON: could not parse float '{text}'."))?;
            Ok(Value::Float(parsed))
        } else {
            let parsed = text.parse::<i64>().map_err(|_| {
                format!("Invalid JSON: integer '{text}' is out of 64-bit signed range.")
            })?;
            Ok(Value::Int(parsed))
        }
    }

    fn parse_array(&mut self, depth: usize) -> Result<Value, String> {
        self.bump();
        self.skip_ws();
        let mut items = Vec::new();
        if self.peek() == Some(b']') {
            self.bump();
            return Ok(Value::Array(items));
        }
        loop {
            items.push(self.parse_value(depth)?);
            self.skip_ws();
            match self.bump() {
                Some(b',') => {}
                Some(b']') => return Ok(Value::Array(items)),
                Some(other) => {
                    return Err(format!(
                        "Invalid JSON: expected ',' or ']' in array at offset {}, found 0x{other:02x}.",
                        self.pos
                    ));
                }
                None => return Err("Invalid JSON: unterminated array.".to_string()),
            }
        }
    }

    fn parse_object(&mut self, depth: usize) -> Result<Value, String> {
        self.bump();
        self.skip_ws();
        let mut map = BTreeMap::new();
        if self.peek() == Some(b'}') {
            self.bump();
            return Ok(Value::Object(map));
        }
        loop {
            self.skip_ws();
            let key = self.parse_string()?;
            self.skip_ws();
            if self.bump() != Some(b':') {
                return Err(format!(
                    "Invalid JSON: expected ':' after object key '{key}' at offset {}.",
                    self.pos
                ));
            }
            let val = self.parse_value(depth)?;
            map.insert(key, val);
            self.skip_ws();
            match self.bump() {
                Some(b',') => {}
                Some(b'}') => return Ok(Value::Object(map)),
                Some(other) => {
                    return Err(format!(
                        "Invalid JSON: expected ',' or '}}' in object at offset {}, found 0x{other:02x}.",
                        self.pos
                    ));
                }
                None => return Err("Invalid JSON: unterminated object.".to_string()),
            }
        }
    }
}

const fn utf8_char_width(first: u8) -> usize {
    if first < 0xE0 {
        2
    } else if first < 0xF0 {
        3
    } else {
        4
    }
}
