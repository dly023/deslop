//! Stateful TypeScript/JS comment (`//`, `/* */`) and string (`'`, `"`, `` ` ``) stripper.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TsLexState {
    Normal,
    BlockComment,
    SingleQuote,
    DoubleQuote,
    Backtick,
}

/// Strips comments and string/template bodies line-by-line cleanly.
#[must_use]
pub fn strip_ts_file(source: &str) -> Vec<String> {
    let mut state = TsLexState::Normal;
    source
        .lines()
        .map(|raw| {
            let (stripped, next) = strip_ts_line(raw, state);
            state = next;
            stripped
        })
        .collect()
}

/// Checks whether ASCII identifier `word` appears on word boundaries in `haystack`.
#[must_use]
pub fn has_ts_word(haystack: &str, word: &str) -> bool {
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
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
}

fn strip_ts_line(raw: &str, mut state: TsLexState) -> (String, TsLexState) {
    let bytes = raw.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0usize;

    while i < len {
        match state {
            TsLexState::BlockComment => {
                if bytes.get(i..i + 2) == Some(b"*/") {
                    i += 2;
                    state = TsLexState::Normal;
                } else {
                    i += 1;
                }
            }
            TsLexState::SingleQuote => {
                if bytes[i] == b'\\' {
                    i += if i + 1 < len { 2 } else { 1 };
                } else if bytes[i] == b'\'' {
                    out.push('\'');
                    i += 1;
                    state = TsLexState::Normal;
                } else {
                    i += 1;
                }
            }
            TsLexState::DoubleQuote => {
                if bytes[i] == b'\\' {
                    i += if i + 1 < len { 2 } else { 1 };
                } else if bytes[i] == b'"' {
                    out.push('"');
                    i += 1;
                    state = TsLexState::Normal;
                } else {
                    i += 1;
                }
            }
            TsLexState::Backtick => {
                if bytes[i] == b'\\' {
                    i += if i + 1 < len { 2 } else { 1 };
                } else if bytes[i] == b'`' {
                    out.push('`');
                    i += 1;
                    state = TsLexState::Normal;
                } else {
                    i += 1;
                }
            }
            TsLexState::Normal => {
                if bytes.get(i..i + 2) == Some(b"//") {
                    break;
                }
                if bytes.get(i..i + 2) == Some(b"/*") {
                    i += 2;
                    state = TsLexState::BlockComment;
                    continue;
                }
                if bytes[i] == b'\'' {
                    out.push('\'');
                    i += 1;
                    state = TsLexState::SingleQuote;
                    continue;
                }
                if bytes[i] == b'"' {
                    out.push('"');
                    i += 1;
                    state = TsLexState::DoubleQuote;
                    continue;
                }
                if bytes[i] == b'`' {
                    out.push('`');
                    i += 1;
                    state = TsLexState::Backtick;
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
