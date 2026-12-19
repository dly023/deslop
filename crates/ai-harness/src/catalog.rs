//! Embedded canonical Markdown knowledge base (`ai/`).

/// Core engineering charter including self-explanatory copy rules.
pub const PRINCIPLES_MD: &str = include_str!("../../../ai/principles.md");

/// Blinded A/B evaluation rubric.
pub const EVAL_RUBRIC_MD: &str = include_str!("../../../ai/eval-rubric.md");

/// Embedded skill asset emitted into all supported agent harnesses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SkillAsset {
    /// Directory slug under `skills/<slug>/`.
    pub slug: &'static str,
    /// Full canonical `SKILL.md` markdown source (frontmatter is the single source of truth).
    pub markdown: &'static str,
}

/// Embedded agent definition emitted into `agents/<slug>.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgentAsset {
    /// Filename stem under `agents/<slug>.md`.
    pub slug: &'static str,
    /// Full canonical agent definition markdown.
    pub markdown: &'static str,
}

/// Canonical skill list synced across Antigravity, Claude Code, Codex, and Cursor.
pub const SKILLS: &[SkillAsset] = &[
    SkillAsset {
        slug: "setup-deslop",
        markdown: include_str!("../../../ai/skills/setup-deslop/SKILL.md"),
    },
    SkillAsset {
        slug: "deslop-router",
        markdown: include_str!("../../../ai/skills/deslop-router/SKILL.md"),
    },
    SkillAsset {
        slug: "formal-verification",
        markdown: include_str!("../../../ai/skills/formal-verification/SKILL.md"),
    },
    SkillAsset {
        slug: "deletion-first-audit",
        markdown: include_str!("../../../ai/skills/deletion-first-audit/SKILL.md"),
    },
    SkillAsset {
        slug: "comment-and-prose-hygiene",
        markdown: include_str!("../../../ai/skills/comment-and-prose-hygiene/SKILL.md"),
    },
    SkillAsset {
        slug: "blast-radius",
        markdown: include_str!("../../../ai/skills/blast-radius/SKILL.md"),
    },
    SkillAsset {
        slug: "copy-clarity-review",
        markdown: include_str!("../../../ai/skills/copy-clarity-review/SKILL.md"),
    },
    SkillAsset {
        slug: "rust-metacognition",
        markdown: include_str!("../../../ai/skills/rust-metacognition/SKILL.md"),
    },
    SkillAsset {
        slug: "rust-review",
        markdown: include_str!("../../../ai/skills/rust-review/SKILL.md"),
    },
    SkillAsset {
        slug: "rust-port",
        markdown: include_str!("../../../ai/skills/rust-port/SKILL.md"),
    },
];

/// Returns `true` when `skill.markdown`'s YAML frontmatter sets `disable-model-invocation: true`.
#[must_use]
pub fn skill_disables_model_invocation(skill: &SkillAsset) -> bool {
    frontmatter_value(skill.markdown, "disable-model-invocation")
        .is_some_and(|v| v.eq_ignore_ascii_case("true"))
}

/// Extracts `name` from `skill.markdown`'s YAML frontmatter if present.
#[must_use]
pub fn skill_frontmatter_name(skill: &SkillAsset) -> Option<&'static str> {
    frontmatter_value(skill.markdown, "name")
}

fn frontmatter_value<'a>(markdown: &'a str, key: &str) -> Option<&'a str> {
    let rest = markdown
        .strip_prefix("---\n")
        .or_else(|| markdown.strip_prefix("---\r\n"))?;
    let end = rest.find("\n---")?;
    let header = &rest[..end];
    for line in header.lines() {
        let trimmed = line.trim();
        if let Some((k, v)) = trimmed.split_once(':')
            && k.trim() == key
        {
            let cleaned = v.trim().trim_matches('"').trim_matches('\'');
            return (!cleaned.is_empty()).then_some(cleaned);
        }
    }
    None
}

/// Canonical independent agent definitions.
pub const AGENTS: &[AgentAsset] = &[AgentAsset {
    slug: "copy-clarity-reviewer",
    markdown: include_str!("../../../ai/agents/copy-clarity-reviewer.md"),
}];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_skills_have_matching_frontmatter_name_and_expected_invocation_flags() {
        for skill in SKILLS {
            assert_eq!(
                skill_frontmatter_name(skill),
                Some(skill.slug),
                "SKILL.md frontmatter name must match slug '{}'",
                skill.slug
            );
            let expected_disabled = !matches!(skill.slug, "setup-deslop" | "rust-metacognition");
            assert_eq!(
                skill_disables_model_invocation(skill),
                expected_disabled,
                "unexpected disable-model-invocation flag for '{}'",
                skill.slug
            );
        }
    }
}
