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
    scan_go_ast(&file, src, &raw_lines).unwrap()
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
fn ast_falls_back_to_lexical_when_go_syntax_is_invalid() {
    let broken = "package bad\nfunc Broken( {\n    panic(\"boom\")\n";
    let file = new_scanned_file(
        "pkg/bad/broken.go".to_string(),
        "pkg/bad/broken.go".into(),
        Lang::Go,
        FileScope::Production,
    );
    let raw_lines: Vec<&str> = broken.lines().collect();
    assert!(scan_go_ast(&file, broken, &raw_lines).is_none());
}
