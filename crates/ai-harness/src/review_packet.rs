//! Builds a self-contained copy-review packet containing all user-facing CLI, rule, and skill text.

use core_contract::types::RuleSpec;

use crate::catalog::{AGENTS, PRINCIPLES_MD, SKILLS};

/// Renders every CLI help page, static rule explanation, principle, and skill into one review packet.
#[must_use]
pub fn build_copy_review_packet(cli_helps: &[(&str, &str)], rule_groups: &[&[RuleSpec]]) -> String {
    let mut out = String::new();
    out.push_str("# `deslop` Self-Explanatory Copy Review Packet\n\n");
    out.push_str("## Reviewer Instructions\n");
    out.push_str(AGENTS[0].markdown);
    out.push_str("\n---\n\n## 1. CLI Help Pages\n\n");

    for (topic, body) in cli_helps {
        out.push_str(&format!("### Command: `{topic}`\n```text\n{body}\n```\n\n"));
    }

    out.push_str("---\n\n## 2. Static Rule Diagnostics (`summary` / `why` / `fix`)\n\n");
    for group in rule_groups {
        for r in *group {
            out.push_str(&format!(
                "### `{}` ({}, {})\n- **Summary**: {}\n- **Why**: {}\n- **Fix**: {}\n\n",
                r.id,
                r.lang.as_str(),
                r.default_severity.as_str(),
                r.summary,
                r.why,
                r.fix
            ));
        }
    }

    out.push_str("---\n\n## 3. Core Engineering Principles & Skills\n\n");
    out.push_str(PRINCIPLES_MD);
    out.push('\n');
    for skill in SKILLS {
        out.push_str(&format!(
            "### Skill: `{}`\n\n{}\n\n",
            skill.slug, skill.markdown
        ));
    }

    out
}
