//! Stateful Rust lexer/stripper replacing comments and string/char bodies with empty placeholders
//! while tracking `#[cfg(test)]`, `async fn`, and `impl Drop` blocks.

/// Per-line stripped representation of a Rust source file.
#[derive(Debug, Clone)]
pub struct StrippedLine {
    /// Line with comments removed and string/char contents emptied (`""`/`''`).
    pub code: String,
    /// True if this line is inside a `#[cfg(test)]` / `#[test]` test item or module.
    pub in_test: bool,
    /// True if this line is inside an `async fn` block.
    pub in_async_fn: bool,
    /// True if this line is inside an `impl Drop for ...` block.
    pub in_drop_impl: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LexState {
    Normal,
    BlockComment(usize),
    StringLit,
    RawString(usize),
}

/// Strips comments and string/char literals line-by-line while tracking test, async, and Drop regions.
#[must_use]
pub fn strip_rust_file(source: &str) -> Vec<StrippedLine> {
    let raw_lines: Vec<&str> = source.lines().collect();
    let mut state = LexState::Normal;
    let mut result = Vec::with_capacity(raw_lines.len());

    let mut pending_test = false;
    let mut test_depth: Option<isize> = None;

    let mut brace_depth = 0isize;
    let mut async_depth_threshold: Option<isize> = None;
    let mut pending_async_sig = false;

    let mut drop_depth_threshold: Option<isize> = None;
    let mut pending_drop_sig = false;

    for raw in &raw_lines {
        let (code, next_state) = strip_single_line(raw, state);
        state = next_state;

        let trimmed = code.trim();
        let line_opens = count_char(&code, '{');
        let line_closes = count_char(&code, '}');

        if is_test_attribute(trimmed) && test_depth.is_none() {
            pending_test = true;
        }
        let mut line_in_test = test_depth.is_some();
        if pending_test {
            line_in_test = true;
            if trimmed.contains('{') {
                test_depth = Some(line_opens - line_closes);
                pending_test = false;
                if test_depth == Some(0) && trimmed.contains('}') {
                    test_depth = None;
                }
            } else if trimmed.ends_with(';') {
                pending_test = false;
            }
        } else if let Some(depth) = test_depth {
            let next = depth + line_opens - line_closes;
            test_depth = if next <= 0 { None } else { Some(next) };
        }

        if has_word(trimmed, "async") && has_word(trimmed, "fn") {
            pending_async_sig = true;
        }
        let line_in_async = async_depth_threshold.is_some() || pending_async_sig;
        if pending_async_sig {
            if trimmed.contains('{') {
                let target = brace_depth + line_opens - line_closes;
                if target > brace_depth {
                    async_depth_threshold = Some(brace_depth);
                }
                pending_async_sig = false;
            } else if trimmed.ends_with(';') {
                pending_async_sig = false;
            }
        }

        if has_word(trimmed, "impl") && contains_drop_for(trimmed) {
            pending_drop_sig = true;
        }
        let line_in_drop = drop_depth_threshold.is_some() || pending_drop_sig;
        if pending_drop_sig {
            if trimmed.contains('{') {
                let target = brace_depth + line_opens - line_closes;
                if target > brace_depth {
                    drop_depth_threshold = Some(brace_depth);
                }
                pending_drop_sig = false;
            } else if trimmed.ends_with(';') {
                pending_drop_sig = false;
            }
        }

        brace_depth += line_opens - line_closes;
        if let Some(thresh) = async_depth_threshold
            && brace_depth <= thresh
        {
            async_depth_threshold = None;
        }
        if let Some(thresh) = drop_depth_threshold
            && brace_depth <= thresh
        {
            drop_depth_threshold = None;
        }

        result.push(StrippedLine {
            code,
            in_test: line_in_test,
            in_async_fn: line_in_async,
            in_drop_impl: line_in_drop,
        });
    }

    result
}

/// Checks whether identifier `word` appears as a whole ASCII word token inside `haystack`.
#[must_use]
pub fn has_word(haystack: &str, word: &str) -> bool {
    let bytes = haystack.as_bytes();
    let wlen = word.len();
    let mut from = 0usize;
    while let Some(rel) = haystack[from..].find(word) {
        let start = from + rel;
        let end = start + wlen;
        let left_ok = start == 0 || !is_ident_byte(bytes[start - 1]);
        let right_ok = end == bytes.len() || !is_ident_byte(bytes[end]);
        if left_ok && right_ok {
            return true;
        }
        from = start + 1;
    }
    false
}

/// Checks whether `<method>(` occurs outside comments/strings (allowing whitespace before `(`).
#[must_use]
pub fn has_method_call(code: &str, method: &str) -> bool {
    let needle = format!(".{method}");
    let mut from = 0usize;
    while let Some(rel) = code[from..].find(&needle) {
        let after = from + rel + needle.len();
        let rest = code[after..].trim_start();
        if rest.starts_with('(') {
            return true;
        }
        from += rel + 1;
    }
    false
}

/// Checks whether `<macro_name>!(`, `<macro_name>![`, or `<macro_name>!{` occurs in `code`.
#[must_use]
pub fn has_macro_call(code: &str, macro_name: &str) -> bool {
    let bytes = code.as_bytes();
    let mut from = 0usize;
    while let Some(rel) = code[from..].find(macro_name) {
        let start = from + rel;
        let end = start + macro_name.len();
        let left_ok = start == 0 || !is_ident_byte(bytes[start - 1]);
        if left_ok {
            let rest = code[end..].trim_start();
            if let Some(after_bang) = rest.strip_prefix('!') {
                let delim = after_bang.trim_start().as_bytes().first().copied();
                if matches!(delim, Some(b'(' | b'[' | b'{')) {
                    return true;
                }
            }
        }
        from = start + 1;
    }
    false
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn count_char(text: &str, target: char) -> isize {
    isize::try_from(text.chars().filter(|&c| c == target).count()).unwrap_or(0)
}

fn is_test_attribute(trimmed: &str) -> bool {
    trimmed.starts_with("#[cfg(test)]")
        || trimmed.starts_with("#[cfg(all(test")
        || trimmed.starts_with("#[cfg(any(test")
        || trimmed.starts_with("#[test]")
        || trimmed.starts_with("#[tokio::test")
        || trimmed.starts_with("#[async_std::test")
}

fn contains_drop_for(trimmed: &str) -> bool {
    has_word(trimmed, "Drop") && has_word(trimmed, "for")
}

fn strip_single_line(raw: &str, mut state: LexState) -> (String, LexState) {
    let bytes = raw.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0usize;

    while i < len {
        match state {
            LexState::BlockComment(mut depth) => {
                if bytes.get(i..i + 2) == Some(b"/*") {
                    depth += 1;
                    i += 2;
                    state = LexState::BlockComment(depth);
                } else if bytes.get(i..i + 2) == Some(b"*/") {
                    depth -= 1;
                    i += 2;
                    state = if depth == 0 {
                        LexState::Normal
                    } else {
                        LexState::BlockComment(depth)
                    };
                } else {
                    i += 1;
                }
            }
            LexState::StringLit => {
                if bytes[i] == b'\\' {
                    i += if i + 1 < len { 2 } else { 1 };
                } else if bytes[i] == b'"' {
                    out.push('"');
                    i += 1;
                    state = LexState::Normal;
                } else {
                    i += 1;
                }
            }
            LexState::RawString(hashes) => {
                if bytes[i] == b'"' && hashes_match(bytes, i + 1, hashes) {
                    out.push('"');
                    for _ in 0..hashes {
                        out.push('#');
                    }
                    i += 1 + hashes;
                    state = LexState::Normal;
                } else {
                    i += 1;
                }
            }
            LexState::Normal => {
                if bytes.get(i..i + 2) == Some(b"//") {
                    break;
                }
                if bytes.get(i..i + 2) == Some(b"/*") {
                    state = LexState::BlockComment(1);
                    i += 2;
                    continue;
                }
                if let Some((prefix_len, hashes, is_c_or_b)) = match_raw_string_start(bytes, i) {
                    let _ = is_c_or_b;
                    out.push_str(&raw[i..i + prefix_len]);
                    i += prefix_len;
                    state = LexState::RawString(hashes);
                    continue;
                }
                if bytes[i] == b'"' {
                    out.push('"');
                    i += 1;
                    state = LexState::StringLit;
                    continue;
                }
                if bytes[i] == b'\''
                    && let Some(end) = match_char_literal(bytes, i)
                {
                    out.push_str("''");
                    i = end;
                    continue;
                }
                let ch = raw[i..].chars().next().unwrap_or(' ');
                out.push(ch);
                i += ch.len_utf8();
            }
        }
    }

    (out, state)
}

fn hashes_match(bytes: &[u8], start: usize, needed: usize) -> bool {
    bytes
        .get(start..start + needed)
        .is_some_and(|slice| slice.iter().all(|&b| b == b'#'))
}

fn match_raw_string_start(bytes: &[u8], i: usize) -> Option<(usize, usize, bool)> {
    let prefix_chars = if bytes.get(i..i + 2) == Some(b"br") || bytes.get(i..i + 2) == Some(b"cr") {
        let prev_ident = i > 0 && is_ident_byte(bytes[i - 1]);
        if prev_ident {
            return None;
        }
        2usize
    } else if bytes[i] == b'r' {
        let prev_ident = i > 0 && is_ident_byte(bytes[i - 1]);
        if prev_ident {
            return None;
        }
        1usize
    } else {
        return None;
    };

    let mut hashes = 0usize;
    let mut pos = i + prefix_chars;
    while pos < bytes.len() && bytes[pos] == b'#' {
        hashes += 1;
        pos += 1;
    }
    if bytes.get(pos) == Some(&b'"') {
        Some((pos + 1 - i, hashes, prefix_chars == 2))
    } else {
        None
    }
}

fn match_char_literal(bytes: &[u8], i: usize) -> Option<usize> {
    let next = bytes.get(i + 1).copied()?;
    if next == b'\\' {
        let mut pos = i + 3;
        while pos < bytes.len() && pos < i + 10 {
            if bytes[pos] == b'\'' {
                return Some(pos + 1);
            }
            pos += 1;
        }
        None
    } else {
        let s = std::str::from_utf8(bytes.get(i + 1..)?).ok()?;
        let ch = s.chars().next()?;
        let after = i + 1 + ch.len_utf8();
        if bytes.get(after) == Some(&b'\'') {
            Some(after + 1)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_raw_strings_nested_comments_and_preserves_lifetimes() {
        let src = r####"
fn keep<'a>(s: &'a str) {
    /* outer /* inner */ still comment */
    let fake = r#"x.unwrap() panic!()"#;
    let ch = '"';
    let real = s.len();
}
#[cfg(test)]
mod tests {
    fn t() { None::<i32>.unwrap(); }
}
"####;
        let stripped = strip_rust_file(src);
        let joined: String = stripped
            .iter()
            .filter(|l| !l.in_test)
            .map(|l| l.code.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(joined.contains("fn keep<'a>"));
        assert!(!joined.contains("unwrap"));
        assert!(!joined.contains("panic"));
        assert!(stripped.iter().any(|l| l.in_test));
    }

    #[test]
    fn nested_test_attribute_inside_cfg_test_preserves_mod_test_scope() {
        let src = r#"
#[cfg(test)]
mod tests {
    #[test]
    fn a() {}
    fn helper() { None::<i32>.unwrap(); }
}
"#;
        let lines = strip_rust_file(src);
        let helper_line = lines
            .iter()
            .find(|l| l.code.contains("fn helper"))
            .expect("helper line present");
        assert!(
            helper_line.in_test,
            "helper inside #[cfg(test)] mod tests after #[test] fn a() must keep in_test == true"
        );
    }
}
