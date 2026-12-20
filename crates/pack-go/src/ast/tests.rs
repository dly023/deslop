#![cfg(test)]

use super::*;
use core_contract::types::{FileScope, Lang};
use core_scanner::walker::new_scanned_file;

fn scan_go_src(path: &str, src: &str) -> Vec<Finding> {
    let file = new_scanned_file(
        path.to_string(),
        path.into(),
        Lang::Go,
        FileScope::Production,
    );
    let raw_lines: Vec<&str> = src.lines().collect();
    scan_go_ast(&file, src, &raw_lines, &RepoConfig::default()).unwrap()
}

#[test]
fn ast_defer_in_closure_inside_loop_is_safe_while_direct_defer_fires() {
    let src = "\
package worker
func Safe(paths []string) {
    for _, p := range paths {
        func() {
            f := openFile(p)
            defer f.Close()
        }()
    }
}
func Bad(paths []string) {
    for _, p := range paths {
        defer closeFile(p)
    }
}
";
    let hits = scan_go_src("pkg/worker/loop.go", src);
    let summary: Vec<(&str, usize)> = hits.iter().map(|f| (f.rule_id.as_str(), f.line)).collect();
    assert_eq!(summary, vec![("GO_DEFER_IN_LOOP", 12)]);
}

#[test]
fn ast_handles_multiline_http_handler_and_function_scoped_cmd_pipe() {
    let src = "\
package api
import (
    \"context\"
    \"io\"
    \"net/http\"
    \"os/exec\"
)
func Handle(
    w http.ResponseWriter,
    r *http.Request,
) {
    useCtx(context.Background())
}
func Helper(r io.Reader) {
    _, _ = io.ReadAll(r)
}
func Run(c *exec.Cmd) {
    c.StdoutPipe()
    c.Start()
}
";
    let hits = scan_go_src("pkg/api/handler.go", src);
    let summary: Vec<(&str, usize)> = hits.iter().map(|f| (f.rule_id.as_str(), f.line)).collect();
    assert_eq!(
        summary,
        vec![
            ("GO_BG_CONTEXT_IN_HANDLER", 12),
            ("GO_IGNORED_ERROR", 15),
            ("GO_UNREAD_CMD_PIPE", 18),
        ]
    );
}

#[test]
fn ast_detects_unbounded_exec_http_timeout_body_read_and_time_after_in_loop() {
    let src = "\
package netops
import (
    \"context\"
    \"io\"
    \"net/http\"
    \"os/exec\"
    \"time\"
)
func Bad(resp *http.Response, ch <-chan int) {
    _ = exec.Command(\"git\", \"status\")
    c := &http.Client{}
    _, _ = io.ReadAll(resp.Body)
    for {
        select {
        case <-ch:
        case <-time.After(time.Second):
        }
    }
    _ = c
}
func Good(ctx context.Context, resp *http.Response) ([]byte, error) {
    cmd := exec.CommandContext(ctx, \"git\", \"status\")
    c := &http.Client{Timeout: 5 * time.Second}
    _ = cmd
    _ = c
    return io.ReadAll(io.LimitReader(resp.Body, 1<<20))
}
";
    let hits = scan_go_src("pkg/netops/ops.go", src);
    let ids: Vec<&str> = hits.iter().map(|f| f.rule_id.as_str()).collect();
    assert!(ids.contains(&"GO_UNBOUNDED_EXEC_COMMAND"), "hits: {ids:?}");
    assert!(ids.contains(&"GO_HTTP_CLIENT_NO_TIMEOUT"), "hits: {ids:?}");
    assert!(ids.contains(&"GO_UNBOUNDED_HTTP_READ"), "hits: {ids:?}");
    assert!(ids.contains(&"GO_TIME_AFTER_IN_LOOP"), "hits: {ids:?}");
    // Good() must not trigger any of the 4 new rules.
    assert_eq!(
        hits.iter()
            .filter(|f| f.line >= 21
                && matches!(
                    f.rule_id.as_str(),
                    "GO_UNBOUNDED_EXEC_COMMAND"
                        | "GO_HTTP_CLIENT_NO_TIMEOUT"
                        | "GO_UNBOUNDED_HTTP_READ"
                        | "GO_TIME_AFTER_IN_LOOP"
                ))
            .count(),
        0,
        "unexpected false positive in Good(): {hits:?}"
    );
}

#[test]
fn ast_detects_errorf_no_wrap_os_exit_in_lib_and_ticker_no_stop() {
    let src = "\
package svc
import (
    \"fmt\"
    \"log\"
    \"os\"
    \"time\"
)
type Holder struct { t *time.Ticker }
func Bad(err error) error {
    t := time.NewTicker(time.Second)
    <-t.C
    os.Exit(1)
    log.Fatalf(\"boom\")
    return fmt.Errorf(\"cmd failed: %v\", err)
}
func Good(h *Holder, err error) (*time.Ticker, error) {
    h.t = time.NewTicker(time.Second)
    local := time.NewTicker(time.Second)
    defer local.Stop()
    return h.t, fmt.Errorf(\"cmd failed: %w\", err)
}
";
    let hits = scan_go_src("pkg/svc/svc.go", src);
    let ids: Vec<&str> = hits.iter().map(|f| f.rule_id.as_str()).collect();
    assert!(ids.contains(&"GO_TICKER_NO_STOP"), "hits: {ids:?}");
    assert!(ids.contains(&"GO_OS_EXIT_IN_LIB"), "hits: {ids:?}");
    assert!(ids.contains(&"GO_ERRORF_NO_WRAP"), "hits: {ids:?}");
    assert_eq!(
        hits.iter().filter(|f| f.line >= 16).count(),
        0,
        "unexpected false positive in Good(): {hits:?}"
    );
}

#[test]
fn ast_falls_back_to_lexical_when_go_syntax_is_invalid() {
    let broken = "package bad\nfunc Broken( {\n    panic(\"boom\")\n";
    let file = new_scanned_file(
        "pkg/bad/broken.go".to_string(),
        "pkg/bad/broken.go".into(),
        Lang::Go,
        FileScope::Production,
    );
    let raw_lines: Vec<&str> = broken.lines().collect();
    assert!(scan_go_ast(&file, broken, &raw_lines, &RepoConfig::default()).is_none());
}

#[test]
fn ast_post_closure_exempts_gio_style_ui_mutation_and_honors_custom_render_type() {
    let gio_src = r#"
package view
import "example.com/ui"
func Update(cx *Ctx, sig *ui.Signal[int]) {
    go func() {
        cx.Post(func() {
            sig.Set(1)
        })
    }()
}
func BadHttpPost(url string, sig *ui.Signal[int]) {
    go func() {
        http.Post(url, "application/json", nil)
        sig.Set(2)
    }()
}
"#;
    let hits = scan_go_src("view.go", gio_src);
    let bg_lines: Vec<usize> = hits
        .iter()
        .filter(|f| f.rule_id == "GO_BG_UI_MUTATION")
        .map(|f| f.line)
        .collect();
    assert_eq!(
        bg_lines,
        vec![14],
        "expected only BadHttpPost sig.Set: {hits:?}"
    );

    let custom_render_src = r#"
package view
func Render(sig *Signal[int]) app.View {
    sig.Set(3)
    return app.View{}
}
"#;
    let file = new_scanned_file(
        "view.go".to_string(),
        "view.go".into(),
        Lang::Go,
        FileScope::Production,
    );
    let raw_lines: Vec<&str> = custom_render_src.lines().collect();
    let cfg = RepoConfig {
        go_ui_render_returns: vec!["app.View".to_string()],
        ..RepoConfig::default()
    };
    let render_hits = scan_go_ast(&file, custom_render_src, &raw_lines, &cfg).unwrap();
    assert!(
        render_hits
            .iter()
            .any(|f| f.rule_id == "GO_VIEW_RENDER_SIGNAL_WRITE"),
        "expected custom app.View render hit: {render_hits:?}"
    );
}

#[test]
fn ast_handles_defer_closure_ticker_stop_unrelated_stop_and_max_bytes_reader() {
    let src = "\
package netops
import (
    \"io\"
    \"net/http\"
    \"os/exec\"
    \"time\"
)
func DeferredClosureTicker(other interface{ Stop() }) {
    ticker := time.NewTicker(time.Second)
    defer func() {
        ticker.Stop()
    }()
    other.Stop()
}
func UnrelatedStopLeavesTickerLeaked(other interface{ Stop() }, sink func(*time.Ticker)) {
    leaked := time.NewTicker(time.Second)
    other.Stop()
    sink(leaked)
}
func BoundedBodyHandler(w http.ResponseWriter, r *http.Request) ([]byte, error) {
    r.Body = http.MaxBytesReader(w, r.Body, 4096)
    return io.ReadAll(r.Body)
}
func AsyncPipeDrain(cmd *exec.Cmd, dst io.Writer, handleErr func(error)) error {
    pipe, err := cmd.StdoutPipe()
    if err != nil {
        return err
    }
    if err := cmd.Start(); err != nil {
        return err
    }
    go func() {
        if _, err := io.Copy(dst, pipe); err != nil {
            handleErr(err)
        }
    }()
    return nil
}
";
    let hits = scan_go_src("pkg/netops/clean_cases.go", src);
    let pairs: Vec<(&str, usize)> = hits.iter().map(|f| (f.rule_id.as_str(), f.line)).collect();
    assert_eq!(pairs, vec![("GO_TICKER_NO_STOP", 16)]);
}

#[test]
fn ast_detects_bg_ui_mutation_outside_post_ui() {
    let src = "\
package view
import \"example.com/app/ui\"
func Load(status *ui.Signal[string]) {
    go func() {
        status.Set(\"bad\")
    }()
    go func() {
        ui.PostUI(func() {
            status.Set(\"good\")
        })
    }()
}
";
    let hits = scan_go_src("ui/view.go", src);
    let pairs: Vec<(&str, usize)> = hits.iter().map(|f| (f.rule_id.as_str(), f.line)).collect();
    assert_eq!(pairs, vec![("GO_BG_UI_MUTATION", 5)]);
}

#[test]
fn ast_recognizes_private_post_ui_helpers_and_catches_view_render_signal_write() {
    let src = "\
package view
import \"example.com/app/ui\"
type Panel struct { postUI func(func()); sig *ui.Signal[string] }
func (p *Panel) AsyncOK() {
    go func() {
        p.postUI(func() {
            p.sig.Set(\"ok\")
        })
    }()
}
func RenderBad(s *ui.Signal[int]) []ui.Node {
    s.Set(1)
    return []ui.Node{
        ui.Button(\"go\").OnClick(func() {
            s.Set(2)
        }),
    }
}
";
    let hits = scan_go_src("ui/panel.go", src);
    let pairs: Vec<(&str, usize)> = hits.iter().map(|f| (f.rule_id.as_str(), f.line)).collect();
    assert_eq!(pairs, vec![("GO_VIEW_RENDER_SIGNAL_WRITE", 12)]);
}

#[test]
fn ast_detects_stale_reactive_keys_without_false_positives() {
    let src = "\
package view
import \"example.com/app/ui\"
type Item struct { ID, Title, Status string }
func (it Item) Key() string { return it.ID + \":\" + it.Title }
func Render(items *ui.Signal[[]Item], ids *ui.Signal[[]string]) {
    ui.DynamicOn(func() int { return len(items.Get()) }, func(_ int) {})
    ui.For(items, func(it Item) string { return it.ID }, func(it Item) {
        row := it
        ui.Text(row.Title)
    })
    ui.Table(items, func(it Item) string { return it.ID }, nil, func(it Item, col int) {
        ui.Text(it.Status)
    })
    ui.For(items, func(it Item) string { return it.Key() }, func(it Item) { ui.Text(it.Title) })
    ui.For(items, func(it Item) string { return it.ID + it.Title }, func(it Item) { ui.Text(it.Title) })
    ui.For(items, func(it Item) string { return it.ID + \":\" + it.Title }, func(it Item) { ui.Text(it.Status) })
    ui.For(items, func(it Item) string { return it.ID + \":\" + it.Title }, func(it Item) { ui.Button(it.Title).OnClick(func() { _ = it.Status }) })
    ui.For(ids, func(id string) string { return id }, func(id string) { ui.Text(id) })
    ui.For(items, func(it Item) string { return it.ID }, func(it Item) { ui.Text(it.ID) })
}
";
    let hits = scan_go_src("ui/view.go", src);
    let stale_lines: Vec<usize> = hits
        .iter()
        .filter(|f| f.rule_id == "GO_UI_STALE_REACTIVE_KEY")
        .map(|f| f.line)
        .collect();
    assert_eq!(stale_lines, vec![6, 7, 11, 16], "hits: {hits:?}");
}
