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
    /// Frontmatter `disable-model-invocation` flag (Codex emits `agents/openai.yaml` when true).
    pub disable_model_invocation: bool,
    /// Full canonical `SKILL.md` markdown source.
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
        disable_model_invocation: false,
        markdown: include_str!("../../../ai/skills/setup-deslop/SKILL.md"),
    },
    SkillAsset {
        slug: "deslop-router",
        disable_model_invocation: true,
        markdown: include_str!("../../../ai/skills/deslop-router/SKILL.md"),
    },
    SkillAsset {
        slug: "formal-verification",
        disable_model_invocation: true,
        markdown: include_str!("../../../ai/skills/formal-verification/SKILL.md"),
    },
    SkillAsset {
        slug: "deletion-first-audit",
        disable_model_invocation: true,
        markdown: include_str!("../../../ai/skills/deletion-first-audit/SKILL.md"),
    },
    SkillAsset {
        slug: "comment-and-prose-hygiene",
        disable_model_invocation: true,
        markdown: include_str!("../../../ai/skills/comment-and-prose-hygiene/SKILL.md"),
    },
    SkillAsset {
        slug: "blast-radius",
        disable_model_invocation: true,
        markdown: include_str!("../../../ai/skills/blast-radius/SKILL.md"),
    },
    SkillAsset {
        slug: "copy-clarity-review",
        disable_model_invocation: true,
        markdown: include_str!("../../../ai/skills/copy-clarity-review/SKILL.md"),
    },
    SkillAsset {
        slug: "rust-metacognition",
        disable_model_invocation: false,
        markdown: include_str!("../../../ai/skills/rust-metacognition/SKILL.md"),
    },
    SkillAsset {
        slug: "rust-review",
        disable_model_invocation: true,
        markdown: include_str!("../../../ai/skills/rust-review/SKILL.md"),
    },
    SkillAsset {
        slug: "rust-port",
        disable_model_invocation: true,
        markdown: include_str!("../../../ai/skills/rust-port/SKILL.md"),
    },
];

/// Canonical independent agent definitions.
pub const AGENTS: &[AgentAsset] = &[AgentAsset {
    slug: "copy-clarity-reviewer",
    markdown: include_str!("../../../ai/agents/copy-clarity-reviewer.md"),
}];
