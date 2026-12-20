//! Alpha-renaming AST fingerprint primitive for deterministic duplicate private-helper detection.
//!
// NOTICE: Alpha-normalization design adapted from alint-dev/alint:
// https://github.com/alint-dev/alint/blob/d3514910a89b29383aa729ef8e4aa06684bc586b/packages/plugin-simplicity/src/fingerprint/fingerprint.ts#L1-L146

use std::collections::{BTreeMap, BTreeSet};

use core_contract::hash::fnv1a_64_hex;

/// Normalized alpha-renamed representation of a function signature + body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlphaFingerprint {
    hash: String,
    normalized: String,
    token_count: usize,
}

impl AlphaFingerprint {
    /// Stable FNV-1a-64 hex hash of `normalized()`.
    #[must_use]
    pub fn hash(&self) -> &str {
        &self.hash
    }

    /// Comment-stripped, whitespace-collapsed, alpha-renamed source text.
    #[must_use]
    pub fn normalized(&self) -> &str {
        &self.normalized
    }

    /// Number of alphanumeric/identifier/number content tokens in `normalized()`.
    #[must_use]
    pub const fn token_count(&self) -> usize {
        self.token_count
    }
}

#[derive(Debug, Clone, Copy)]
enum TextEdit<'a> {
    Space {
        start: usize,
        end: usize,
    },
    Ident {
        start: usize,
        end: usize,
        name: &'a str,
    },
}

impl TextEdit<'_> {
    const fn start(self) -> usize {
        match self {
            Self::Space { start, .. } | Self::Ident { start, .. } => start,
        }
    }

    const fn end(self) -> usize {
        match self {
            Self::Space { end, .. } | Self::Ident { end, .. } => end,
        }
    }
}

/// Computes an alpha-renamed fingerprint over `text` with `comment_ranges` replaced by spaces
/// and renameable `ident_ranges` whose lexeme appears in `binder_names` mapped to `$0`, `$1`, ...
/// in deterministic first-appearance order.
///
/// Field accesses, property names, method names, and type names must be omitted from
/// `ident_ranges` so structurally distinct code (e.g. `entry.name` vs `entry.size`) never collides.
#[must_use]
pub fn compute_alpha_fingerprint(
    text: &str,
    comment_ranges: &[(usize, usize)],
    ident_ranges: &[(usize, usize)],
    binder_names: &BTreeSet<String>,
) -> Option<AlphaFingerprint> {
    let mut valid_comments: Vec<(usize, usize)> = comment_ranges
        .iter()
        .copied()
        .filter(|&(s, e)| s < e && text.get(s..e).is_some())
        .collect();
    valid_comments.sort_unstable();

    let mut edits: Vec<TextEdit<'_>> = valid_comments
        .iter()
        .map(|&(start, end)| TextEdit::Space { start, end })
        .collect();

    for &(start, end) in ident_ranges {
        if start >= end {
            continue;
        }
        if overlaps_any_range(start, end, &valid_comments) {
            continue;
        }
        let Some(name) = text.get(start..end) else {
            continue;
        };
        if binder_names.contains(name) {
            edits.push(TextEdit::Ident { start, end, name });
        }
    }

    edits.sort_by_key(|edit| (edit.start(), edit.end()));

    let mut placeholders: BTreeMap<&str, String> = BTreeMap::new();
    let mut raw_norm = String::with_capacity(text.len());
    let mut cursor = 0usize;

    for edit in edits {
        let start = edit.start();
        let end = edit.end();
        if start < cursor {
            continue;
        }
        let prefix = text.get(cursor..start)?;
        raw_norm.push_str(prefix);
        match edit {
            TextEdit::Space { .. } => raw_norm.push(' '),
            TextEdit::Ident { name, .. } => {
                let next_idx = placeholders.len();
                let placeholder = placeholders
                    .entry(name)
                    .or_insert_with(|| format!("${next_idx}"));
                raw_norm.push_str(placeholder);
            }
        }
        cursor = end;
    }

    let tail = text.get(cursor..)?;
    raw_norm.push_str(tail);

    let normalized = collapse_whitespace(&raw_norm);
    let token_count = count_content_tokens(&normalized);
    let hash = fnv1a_64_hex(normalized.as_bytes());
    Some(AlphaFingerprint {
        hash,
        normalized,
        token_count,
    })
}

fn overlaps_any_range(start: usize, end: usize, sorted: &[(usize, usize)]) -> bool {
    sorted.iter().any(|&(cs, ce)| start < ce && cs < end)
}

fn collapse_whitespace(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut pending_space = false;
    for ch in input.chars() {
        if ch.is_whitespace() {
            if !out.is_empty() {
                pending_space = true;
            }
        } else {
            if pending_space {
                out.push(' ');
                pending_space = false;
            }
            out.push(ch);
        }
    }
    out
}

fn count_content_tokens(text: &str) -> usize {
    let mut count = 0usize;
    let mut in_token = false;
    for ch in text.chars() {
        let is_word = ch.is_ascii_alphanumeric() || ch == '_' || ch == '$';
        if is_word && !in_token {
            count += 1;
            in_token = true;
        } else if !is_word {
            in_token = false;
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find_all_ident_spans(src: &str, targets: &[&str]) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        for tok in targets {
            let mut offset = 0usize;
            while let Some(rel) = src.get(offset..).and_then(|s| s.find(tok)) {
                let start = offset + rel;
                let end = start + tok.len();
                let before_ok = start == 0
                    || !src
                        .get(..start)
                        .and_then(|s| s.chars().next_back())
                        .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
                let after_ok = end == src.len()
                    || !src
                        .get(end..)
                        .and_then(|s| s.chars().next())
                        .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
                if before_ok && after_ok {
                    out.push((start, end));
                }
                offset = end;
            }
        }
        out
    }

    #[test]
    fn renamed_binders_share_identical_hash_while_anchored_fields_differ() {
        let a = "(items: &[Item]) { let total = items.len(); let out = total + 1; out }";
        let b = "(xs: &[Item]) { let count = xs.len(); let res = count + 1; res }";

        let a_binders: BTreeSet<String> = ["items", "total", "out"]
            .into_iter()
            .map(str::to_string)
            .collect();
        let b_binders: BTreeSet<String> = ["xs", "count", "res"]
            .into_iter()
            .map(str::to_string)
            .collect();

        let fp_a = compute_alpha_fingerprint(
            a,
            &[],
            &find_all_ident_spans(a, &["items", "total", "out"]),
            &a_binders,
        )
        .unwrap();
        let fp_b = compute_alpha_fingerprint(
            b,
            &[],
            &find_all_ident_spans(b, &["xs", "count", "res"]),
            &b_binders,
        )
        .unwrap();

        assert_eq!(fp_a.hash(), fp_b.hash());
        assert_eq!(fp_a.normalized(), fp_b.normalized());
        assert!(fp_a.token_count() >= 10);

        let c = "(entry: &Entry) { let v = entry.name; v }";
        let d = "(entry: &Entry) { let v = entry.size; v }";
        let binders: BTreeSet<String> = ["entry", "v"].into_iter().map(str::to_string).collect();
        let fp_c =
            compute_alpha_fingerprint(c, &[], &find_all_ident_spans(c, &["entry", "v"]), &binders)
                .unwrap();
        let fp_d =
            compute_alpha_fingerprint(d, &[], &find_all_ident_spans(d, &["entry", "v"]), &binders)
                .unwrap();
        assert_ne!(fp_c.hash(), fp_d.hash());
    }

    #[test]
    fn inline_comments_normalize_to_space_without_gluing_tokens() {
        let src = "fn f(){let x=a/*note*/+b;x}";
        let start = src.find("/*note*/").unwrap();
        let end = start + "/*note*/".len();
        let binders: BTreeSet<String> =
            ["note", "a", "b"].into_iter().map(str::to_string).collect();
        // Include ident inside comment, touching comment boundaries, duplicate span, and invalid comment ranges.
        let note_s = start + 2;
        let note_e = note_s + 4;
        let a_s = start - 1;
        let fp = compute_alpha_fingerprint(
            src,
            &[(start, end), (1, 1), (0, src.len() + 5)],
            &[(note_s, note_e), (a_s, start), (a_s, start)],
            &binders,
        )
        .unwrap();
        assert_eq!(fp.normalized(), "fn f(){let x=$0 +b;x}");
        assert_eq!(fp.token_count(), 7);

        let adjacent = "a/*c*/b";
        let cs = adjacent.find("/*c*/").unwrap();
        let ce = cs + "/*c*/".len();
        let ab: BTreeSet<String> = ["a", "b"].into_iter().map(str::to_string).collect();
        let fp_adj =
            compute_alpha_fingerprint(adjacent, &[(cs, ce)], &[(0, cs), (ce, adjacent.len())], &ab)
                .unwrap();
        assert_eq!(fp_adj.normalized(), "$0 $1");
        assert_eq!(fp_adj.token_count(), 2);

        let tok_fp =
            compute_alpha_fingerprint("foo$bar_1+baz", &[], &[], &BTreeSet::new()).unwrap();
        assert_eq!(tok_fp.token_count(), 2);
    }
}
