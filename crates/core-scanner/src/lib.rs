//! Fast file discovery, git awareness, and language-agnostic D0 static checks.

pub mod dag;
pub mod dsm;
pub mod fingerprint;
pub mod gha;
pub mod git_diff;
pub mod rules;
pub mod walker;
pub mod workspace_roots;
