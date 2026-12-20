//! Canonical catalog of all 20 Go static D0 rules with self-explanatory descriptions.

mod probes;
pub use probes::GO_PROBES;

use core_contract::types::{Finding, Lang, Layer, RuleSpec, Severity};

/// All 20 Go D0 rules (19 source rules + 1 `.go-arch-lint.yml` boundary rule).
pub const GO_RULES: &[RuleSpec] = &[
    RuleSpec {
        id: "GO_IGNORED_ERROR",
        lang: Lang::Go,
        layer: Layer::StaticD0,
        default_severity: Severity::Error,
        summary: "Production Go code explicitly discards an error or return value with `_ = ...`.",
        why: "Silently dropping Go errors masks disk-full writes, closed sockets, and failed validations until later corruption occurs.",
        fix: "Check the returned error with `if err != nil { return ... }` or handle cleanup failures explicitly.",
    },
    RuleSpec {
        id: "GO_PROD_PANIC",
        lang: Lang::Go,
        layer: Layer::StaticD0,
        default_severity: Severity::Error,
        summary: "Library package invokes `panic(...)` in production code instead of returning an error.",
        why: "Library panics crash the caller's entire Go process without allowing HTTP handlers or workers to return errors cleanly.",
        fix: "Return a descriptive `fmt.Errorf(...)` error so callers control retries and shutdown.",
    },
    RuleSpec {
        id: "GO_BG_CONTEXT_IN_HANDLER",
        lang: Lang::Go,
        layer: Layer::StaticD0,
        default_severity: Severity::Warning,
        summary: "HTTP handler uses `context.Background()` instead of propagating `r.Context()`.",
        why: "Detaching from the incoming request context leaks goroutines, database queries, and upstream requests after clients disconnect.",
        fix: "Derive timeouts from `r.Context()` (for example `ctx, cancel := context.WithTimeout(r.Context(), ...)`).",
    },
    RuleSpec {
        id: "GO_HTTP_DEFAULT_CLIENT",
        lang: Lang::Go,
        layer: Layer::StaticD0,
        default_severity: Severity::Error,
        summary: "Uses `http.Get`, `http.Post`, `http.Head`, or `http.DefaultClient` which have no request timeout.",
        why: "Go's default HTTP client uses a zero (infinite) timeout, allowing stalled upstream servers to hang worker goroutines forever.",
        fix: "Create a dedicated `&http.Client{Timeout: 10 * time.Second}` and issue requests via `http.NewRequestWithContext`.",
    },
    RuleSpec {
        id: "GO_SQL_STRING_CONCAT",
        lang: Lang::Go,
        layer: Layer::StaticD0,
        default_severity: Severity::Error,
        summary: "SQL query string is dynamically assembled with `fmt.Sprintf` or `+` concatenation.",
        why: "Interpolating values into SQL strings opens SQL injection vulnerabilities and disables database prepared-plan caching.",
        fix: "Pass parameterized placeholders (`$1`, `?`) as arguments to `.QueryContext(ctx, query, args...)`.",
    },
    RuleSpec {
        id: "GO_UNREAD_CMD_PIPE",
        lang: Lang::Go,
        layer: Layer::StaticD0,
        default_severity: Severity::Error,
        summary: "Creates `StdoutPipe()` or `StderrPipe()` with `cmd.Start()` without reading the pipe or calling `Output()`.",
        why: "If the child process fills the ~64 KiB OS pipe buffer without a reader, the child blocks forever before `cmd.Wait()` can finish.",
        fix: "Read from the returned pipe before `cmd.Wait()`, or use `cmd.Output()` (stdout) or `cmd.CombinedOutput()`.",
    },
    RuleSpec {
        id: "GO_DEFER_IN_LOOP",
        lang: Lang::Go,
        layer: Layer::StaticD0,
        default_severity: Severity::Warning,
        summary: "`defer` statement runs inside a `for` loop body.",
        why: "Go runs deferred calls when the enclosing function returns, not at each loop iteration—leaking file descriptors and mutex locks until loop exit.",
        fix: "Extract the loop iteration body into a helper function or close/unlock explicitly at the end of each iteration.",
    },
    RuleSpec {
        id: "GO_SILENT_RECOVER",
        lang: Lang::Go,
        layer: Layer::StaticD0,
        default_severity: Severity::Error,
        summary: "`recover()` is called without checking or logging its recovered panic value.",
        why: "Bare `recover()` silently swallows serious runtime panics while leaving goroutines or partial state silently broken.",
        fix: "Capture `if r := recover(); r != nil { ... }` and log or convert the panic to an explicit error.",
    },
    RuleSpec {
        id: "GO_UNBOUNDED_EXEC_COMMAND",
        lang: Lang::Go,
        layer: Layer::StaticD0,
        default_severity: Severity::Error,
        summary: "Spawns an external subprocess with `exec.Command(...)` without a context deadline.",
        why: "Unbounded subprocesses (such as stalled `git`, `rg`, or helper binaries) can hang worker goroutines or UI actions indefinitely.",
        fix: "Derive a timeout context (`ctx, cancel := context.WithTimeout(...)`) and invoke `exec.CommandContext(ctx, ...)`.",
    },
    RuleSpec {
        id: "GO_HTTP_CLIENT_NO_TIMEOUT",
        lang: Lang::Go,
        layer: Layer::StaticD0,
        default_severity: Severity::Error,
        summary: "Constructs an `http.Client{...}` literal without setting `Timeout`.",
        why: "An `http.Client` with zero `Timeout` stalls forever on half-open TCP sockets just like `http.DefaultClient`.",
        fix: "Set an explicit `Timeout` (for example `&http.Client{Timeout: 10 * time.Second}`) or pass a bounded request context.",
    },
    RuleSpec {
        id: "GO_UNBOUNDED_HTTP_READ",
        lang: Lang::Go,
        layer: Layer::StaticD0,
        default_severity: Severity::Warning,
        summary: "Reads an entire HTTP body with `io.ReadAll(*.Body)` without an `io.LimitReader` cap.",
        why: "An oversized or malicious HTTP response/request body can exhaust process memory when buffered unboundedly.",
        fix: "Wrap the body with `io.LimitReader(resp.Body, maxBytes)` before calling `io.ReadAll`.",
    },
    RuleSpec {
        id: "GO_TIME_AFTER_IN_LOOP",
        lang: Lang::Go,
        layer: Layer::StaticD0,
        default_severity: Severity::Warning,
        summary: "Calls `time.After(...)` inside a `for` loop body.",
        why: "Each `time.After` allocates a timer that stays live until expiry; hot loops with `select` accumulate leaked timers.",
        fix: "Allocate one `time.NewTimer(d)` before the loop, `defer t.Stop()`, and reset it explicitly per iteration.",
    },
    RuleSpec {
        id: "GO_ERRORF_NO_WRAP",
        lang: Lang::Go,
        layer: Layer::StaticD0,
        default_severity: Severity::Warning,
        summary: "Formats an error with `%v`/`%s` in `fmt.Errorf(...)` instead of `%w`.",
        why: "Formatting errors with `%v` or `err.Error()` severs the error chain so callers cannot match typed errors via `errors.Is` or `errors.As`.",
        fix: "Use `%w` with the error value (for example `fmt.Errorf(\"open config: %w\", err)`).",
    },
    RuleSpec {
        id: "GO_OS_EXIT_IN_LIB",
        lang: Lang::Go,
        layer: Layer::StaticD0,
        default_severity: Severity::Error,
        summary: "Non-`main` package calls `os.Exit` or `log.Fatal*`, abruptly terminating the process.",
        why: "`os.Exit` and `log.Fatal*` skip all `defer` cleanups, break unit tests, and crash host apps instead of letting callers recover.",
        fix: "Return a descriptive error to the caller and reserve process exit strictly for `package main`.",
    },
    RuleSpec {
        id: "GO_TICKER_NO_STOP",
        lang: Lang::Go,
        layer: Layer::StaticD0,
        default_severity: Severity::Error,
        summary: "Creates a local `time.NewTicker(...)` without calling `.Stop()` in the enclosing function.",
        why: "An unstopped `time.Ticker` retains its runtime timer and channel references until GC or goroutine exit, leaking memory and wakeups.",
        fix: "Add `defer ticker.Stop()` immediately after `time.NewTicker(...)` or store/return the ticker with explicit lifecycle ownership.",
    },
    RuleSpec {
        id: "GO_ARCH_BOUNDARY",
        lang: Lang::Go,
        layer: Layer::StaticD0,
        default_severity: Severity::Error,
        summary: "Go package import violates component dependency or third-party (`vendor`) allowlist rules in `.go-arch-lint.yml`.",
        why: "Unchecked cross-layer imports erode clean boundaries and create circular or infrastructure-leaking package graphs.",
        fix: "Move shared interfaces/models into an allowed component or declare the approved dependency explicitly in `.go-arch-lint.yml`.",
    },
    RuleSpec {
        id: "GO_BG_UI_MUTATION",
        lang: Lang::Go,
        layer: Layer::StaticD0,
        default_severity: Severity::Error,
        summary: "Background goroutine mutates a reactive UI signal directly (`.Set(...)` / `.Update(...)`) outside `PostUI(...)`.",
        why: "Mutating UI signals from worker goroutines causes off-thread data races and torn widget redraws.",
        fix: "Marshal the state update onto the UI thread with `ui.PostUI(func() { signal.Set(value) })`.",
    },
    RuleSpec {
        id: "GO_VIEW_RENDER_SIGNAL_WRITE",
        lang: Lang::Go,
        layer: Layer::StaticD0,
        default_severity: Severity::Error,
        summary: "Synchronous `.Set(...)` or `.Update(...)` signal write inside a UI render function returning `ui.Node`.",
        why: "Mutating reactive signals during render creates feedback-loop redraws, torn frame state, and violates retained-view purity.",
        fix: "Compute derived display values via `ui.NewMemo` or `s.Dynamic` during render, and move signal writes into event handlers (`OnClick`) or `ui.Watch`.",
    },
    RuleSpec {
        id: "GO_DUPLICATE_HELPER",
        lang: Lang::Go,
        layer: Layer::StaticD0,
        default_severity: Severity::Warning,
        summary: "Non-trivial unexported helper duplicates another function in the same Go package after renaming local variables and parameters.",
        why: "Duplicate unexported helpers under different names split bug fixes and hide existing package utilities from future edits.",
        fix: "Reuse the existing unexported helper inside the package instead of re-implementing its body under a new name.",
    },
    RuleSpec {
        id: "GO_UI_STALE_REACTIVE_KEY",
        lang: Lang::Go,
        layer: Layer::StaticD0,
        default_severity: Severity::Error,
        summary: "Retained reactive UI call uses a count-only `DynamicOn(len(...))` key or a single ID-field `For`/`Table` key while reading other fields by value.",
        why: "Retained UI frameworks skip re-rendering when the key is unchanged, freezing stale titles, statuses, badges, or tooltips after in-place updates.",
        fix: "Return a content digest string covering every mutable display field captured in the render closure (instead of `len(...)` or `item.ID` alone).",
    },
];

/// Builds a typed Go finding using metadata from `GO_RULES`.
pub(crate) fn build_go_finding(
    rule_id: &str,
    rel_path: &str,
    line: usize,
    snippet: &str,
) -> Finding {
    let spec = GO_RULES.iter().find(|r| r.id == rule_id);
    let (severity, what, why, fix) = match spec {
        Some(s) => (
            s.default_severity,
            s.summary.to_string(),
            s.why.to_string(),
            s.fix.to_string(),
        ),
        None => (
            Severity::Warning,
            format!("Go static finding '{rule_id}'."),
            "Static verification flagged this pattern.".to_string(),
            "Fix the flagged Go expression cleanly.".to_string(),
        ),
    };
    Finding {
        rule_id: rule_id.to_string(),
        lang: Lang::Go,
        layer: Layer::StaticD0,
        severity,
        file: rel_path.to_string(),
        line,
        what,
        why,
        fix,
        snippet: snippet.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn all_go_rules_have_unique_ids_and_self_explanatory_copy() {
        assert_eq!(GO_RULES.len(), 20);
        let mut seen = BTreeSet::new();
        for rule in GO_RULES {
            assert!(seen.insert(rule.id), "duplicate rule id: {}", rule.id);
            assert_eq!(rule.lang, Lang::Go);
            assert!(rule.summary.len() >= 16, "short summary: {}", rule.id);
            assert!(rule.why.len() >= 16, "short why: {}", rule.id);
            assert!(rule.fix.len() >= 16, "short fix: {}", rule.id);
        }
    }
}
