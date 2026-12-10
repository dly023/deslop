//! Stateful Go comment, string, raw-backtick, and loop/handler block scanner.

/// Per-line stripped representation of a Go source file.
#[derive(Debug, Clone)]
pub struct GoStrippedLine {
    /// Source line with comments removed and string/rune contents emptied (`""`/`''`).
    pub code: String,
    /// True when inside a function taking `http.ResponseWriter` or `*http.Request`.
    pub in_http_handler: bool,
    /// True when inside a `for` loop body.
    pub in_for_loop: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GoLexState {
    Normal,
    BlockComment,
    DoubleQuote,
    RawBacktick,
}

/// Strips comments and string/rune contents while tracking HTTP handlers and `for` loops.
#[must_use]
pub fn strip_go_file(source: &str) -> Vec<GoStrippedLine> {
    let raw_lines: Vec<&str> = source.lines().collect();
    let mut state = GoLexState::Normal;
    let mut result = Vec::with_capacity(raw_lines.len());

    let mut brace_depth = 0isize;
    let mut handler_thresh: Option<isize> = None;
    let mut pending_handler = false;
    let mut loop_thresh: Option<isize> = None;
    let mut pending_loop = false;

    for raw in raw_lines {
        let (code, next_state) = strip_single_go_line(raw, state);
        state = next_state;
        let trimmed = code.trim();
        let opens = count_ch(&code, '{');
        let closes = count_ch(&code, '}');

        if trimmed.starts_with("func ")
            && (trimmed.contains("http.ResponseWriter") || trimmed.contains("*http.Request"))
        {
            pending_handler = true;
        }
        let in_handler = handler_thresh.is_some() || pending_handler;
        if pending_handler && trimmed.contains('{') {
            if brace_depth + opens - closes > brace_depth {
                handler_thresh = Some(brace_depth);
            }
            pending_handler = false;
        }

        if has_go_word(trimmed, "for") {
            pending_loop = true;
        }
        let in_loop = loop_thresh.is_some() || pending_loop;
        if pending_loop && trimmed.contains('{') {
            if brace_depth + opens - closes > brace_depth {
                loop_thresh = Some(brace_depth);
            }
            pending_loop = false;
        }

        brace_depth += opens - closes;
        if let Some(t) = handler_thresh
            && brace_depth <= t
        {
            handler_thresh = None;
        }
        if let Some(t) = loop_thresh
            && brace_depth <= t
        {
            loop_thresh = None;
        }

        result.push(GoStrippedLine {
            code,
            in_http_handler: in_handler,
            in_for_loop: in_loop,
        });
    }

    result
}

/// Checks whether ASCII identifier `word` appears on word boundaries in `haystack`.
#[must_use]
pub fn has_go_word(haystack: &str, word: &str) -> bool {
    let bytes = haystack.as_bytes();
    let wlen = word.len();
    let mut from = 0usize;
    while let Some(rel) = haystack[from..].find(word) {
        let start = from + rel;
        let end = start + wlen;
        let left_ok = start == 0 || !is_ident(bytes[start - 1]);
        let right_ok = end == bytes.len() || !is_ident(bytes[end]);
        if left_ok && right_ok {
            return true;
        }
        from = start + 1;
    }
    false
}

fn is_ident(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn count_ch(s: &str, target: char) -> isize {
    isize::try_from(s.chars().filter(|&c| c == target).count()).unwrap_or(0)
}

fn strip_single_go_line(raw: &str, mut state: GoLexState) -> (String, GoLexState) {
    let bytes = raw.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0usize;

    while i < len {
        match state {
            GoLexState::BlockComment => {
                if bytes.get(i..i + 2) == Some(b"*/") {
                    i += 2;
                    state = GoLexState::Normal;
                } else {
                    i += 1;
                }
            }
            GoLexState::DoubleQuote => {
                if bytes[i] == b'\\' {
                    i += if i + 1 < len { 2 } else { 1 };
                } else if bytes[i] == b'"' {
                    out.push('"');
                    i += 1;
                    state = GoLexState::Normal;
                } else {
                    i += 1;
                }
            }
            GoLexState::RawBacktick => {
                if bytes[i] == b'`' {
                    out.push('`');
                    i += 1;
                    state = GoLexState::Normal;
                } else {
                    i += 1;
                }
            }
            GoLexState::Normal => {
                if bytes.get(i..i + 2) == Some(b"//") {
                    break;
                }
                if bytes.get(i..i + 2) == Some(b"/*") {
                    i += 2;
                    state = GoLexState::BlockComment;
                    continue;
                }
                if bytes[i] == b'"' {
                    out.push('"');
                    i += 1;
                    state = GoLexState::DoubleQuote;
                    continue;
                }
                if bytes[i] == b'`' {
                    out.push('`');
                    i += 1;
                    state = GoLexState::RawBacktick;
                    continue;
                }
                if bytes[i] == b'\'' {
                    out.push_str("''");
                    i += 1;
                    while i < len {
                        if bytes[i] == b'\\' {
                            i += 2;
                        } else if bytes[i] == b'\'' {
                            i += 1;
                            break;
                        } else {
                            i += 1;
                        }
                    }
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
