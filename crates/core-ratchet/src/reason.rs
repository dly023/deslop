//! Anti-trivial-reason validation so suppressions and SAFETY comments explain the real invariant.

const MIN_REASON_CHARS: usize = 12;

const TRIVIAL_EXACT: &[&str] = &[
    "ok", "safe", "fix", "todo", "later", "temp", "tmp", "ignore", "none", "wip", "hack", "skip",
    "na", "n/a", "trust me", "works", "needed", "fine", "test", "legacy",
];

const TRIVIAL_SUBSTRINGS: &[&str] = &[
    "temporary workaround",
    "placeholder",
    "document reason",
    "fix later",
    "remove later",
    "will fix",
];

/// Validates that a waiver reason, lint `reason = "..."`, or `// SAFETY:` explanation
/// states a concrete invariant rather than a placeholder.
///
/// # Errors
/// Returns a self-explanatory error describing why the justification is insufficient and what to write instead.
pub fn validate_reason(raw: &str) -> Result<(), String> {
    let cleaned = raw
        .trim()
        .trim_matches(|c: char| matches!(c, '"' | '\'' | '.' | '!'));
    let normalized = cleaned.to_ascii_lowercase();

    if cleaned.chars().count() < MIN_REASON_CHARS {
        return Err(format!(
            "Reason '{cleaned}' is too short ({} chars; need at least {MIN_REASON_CHARS}). State the concrete invariant, external constraint, or tracking plan (for example: \"Parser guarantees non-empty slice on the line above\").",
            cleaned.chars().count()
        ));
    }

    if TRIVIAL_EXACT.contains(&normalized.as_str())
        || normalized.starts_with("todo:")
        || normalized.starts_with("fixme:")
        || TRIVIAL_SUBSTRINGS
            .iter()
            .any(|needle| normalized.contains(needle))
    {
        return Err(format!(
            "Reason '{cleaned}' is a placeholder justification (such as 'todo', 'temp', 'needed', or 'will fix'). State the concrete invariant, external constraint, or tracking ticket explaining why this exception is safe today."
        ));
    }

    Ok(())
}

/// Convenience predicate returning true when `validate_reason` rejects `raw`.
#[must_use]
pub fn is_trivial_reason(raw: &str) -> bool {
    validate_reason(raw).is_err()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_short_and_placeholder_reasons() {
        for bad in [
            "",
            "ok",
            "fix",
            "needed",
            "TODO: clean up",
            "Temporary workaround",
            "just fine...",
        ] {
            assert!(is_trivial_reason(bad), "expected '{bad}' to be rejected");
        }
    }

    #[test]
    fn accepts_substantive_technical_reasons() {
        let valid = "Bounded by protocol frame max size of 64 KiB before allocation";
        assert!(validate_reason(valid).is_ok());
        assert!(!is_trivial_reason(valid));

        // Boundary around MIN_REASON_CHARS (12)
        assert!(validate_reason("bounds chec").is_err());
        assert!(validate_reason("bounds check").is_ok());
    }
}
