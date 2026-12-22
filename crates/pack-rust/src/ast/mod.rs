//! Private AST helpers for Rust region classification, signature rules, and async safety checks.

pub(crate) mod async_rules;
pub(crate) mod dirty_tricks;
pub(crate) mod dirty_tricks_lexical;
pub(crate) mod dup_helper;
pub(crate) mod macro_descent;
pub(crate) mod regex_cache;
pub(crate) mod regions;
pub(crate) mod rules;
pub(crate) mod utf8_slice;
