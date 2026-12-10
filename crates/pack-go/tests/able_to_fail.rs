//! "Able to fail" verification proof for all 9 Go static D0 rules.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use core_contract::types::{Finding, RepoConfig};
use core_runner::pack::{LanguagePack, ScanContext};
use core_scanner::walker::discover_files;
use pack_go::GoPack;
use pack_go::rules_catalog::GO_RULES;

static GO_SEQ: AtomicU64 = AtomicU64::new(0);

struct GoRuleCase {
    rule_id: &'static str,
    rel_file: &'static str,
    bad_src: &'static str,
    good_src: &'static str,
}

fn scan_go_fixture(files: &[(&str, &str)]) -> Result<Vec<Finding>, String> {
    let seq = GO_SEQ.fetch_add(1, Ordering::Relaxed);
    let root: PathBuf =
        std::env::temp_dir().join(format!("deslop-go-atf-{}-{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    for (rel, body) in files {
        let full = root.join(rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::write(&full, body).map_err(|e| e.to_string())?;
    }
    let cfg = RepoConfig::default();
    let discovered = discover_files(&root, &cfg);
    let pack = GoPack;
    let ctx = ScanContext {
        root: &root,
        files: &discovered,
        config: &cfg,
    };
    let findings = pack.scan_static(&ctx).findings;
    let _ = fs::remove_dir_all(&root);
    Ok(findings)
}

#[test]
fn all_9_go_rules_prove_able_to_fail_and_pass_clean() {
    let cases: &[GoRuleCase] = &[
        GoRuleCase {
            rule_id: "GO_IGNORED_ERROR",
            rel_file: "pkg/store/save.go",
            bad_src: "package store\nfunc Save() { _ = writeFile() }\n",
            good_src: "package store\nfunc Save() error { return writeFile() }\n",
        },
        GoRuleCase {
            rule_id: "GO_PROD_PANIC",
            rel_file: "pkg/lib/parse.go",
            bad_src: "package lib\nfunc Parse() { panic(\"bad\") }\n",
            good_src: "package lib\nfunc Parse() error { return nil }\n",
        },
        GoRuleCase {
            rule_id: "GO_BG_CONTEXT_IN_HANDLER",
            rel_file: "pkg/api/handler.go",
            bad_src: "package api\nfunc Handle(w http.ResponseWriter, r *http.Request) { _ = context.Background() }\n",
            good_src: "package api\nfunc Handle(w http.ResponseWriter, r *http.Request) error { return doWork(r.Context()) }\n",
        },
        GoRuleCase {
            rule_id: "GO_HTTP_DEFAULT_CLIENT",
            rel_file: "pkg/fetch/client.go",
            bad_src: "package fetch\nfunc Get() { http.Get(\"https://example.com\") }\n",
            good_src: "package fetch\nfunc Get(c *http.Client, req *http.Request) { c.Do(req) }\n",
        },
        GoRuleCase {
            rule_id: "GO_SQL_STRING_CONCAT",
            rel_file: "pkg/repo/user.go",
            bad_src: "package repo\nfunc Find(db *sql.DB, id string) { db.Query(fmt.Sprintf(\"SELECT * FROM u WHERE id=%s\", id)) }\n",
            good_src: "package repo\nfunc Find(db *sql.DB, id string) { db.Query(\"SELECT * FROM u WHERE id = $1\", id) }\n",
        },
        GoRuleCase {
            rule_id: "GO_UNREAD_CMD_PIPE",
            rel_file: "pkg/exec/run.go",
            bad_src: "package exec\nfunc Run(c *exec.Cmd) { c.StdoutPipe(); c.Start() }\n",
            good_src: "package exec\nfunc Run(c *exec.Cmd) ([]byte, error) { return c.CombinedOutput() }\n",
        },
        GoRuleCase {
            rule_id: "GO_DEFER_IN_LOOP",
            rel_file: "pkg/worker/loop.go",
            bad_src: "package worker\nfunc Walk(items []string) {\n  for _, it := range items {\n    defer closeItem(it)\n  }\n}\n",
            good_src: "package worker\nfunc Walk(items []string) {\n  for _, it := range items {\n    processOne(it)\n  }\n}\n",
        },
        GoRuleCase {
            rule_id: "GO_SILENT_RECOVER",
            rel_file: "pkg/safe/recover.go",
            bad_src: "package safe\nfunc Guard() {\n  defer func() {\n    recover()\n  }()\n}\n",
            good_src: "package safe\nfunc Guard(onErr func(any)) {\n  defer func() {\n    if r := recover(); r != nil { onErr(r) }\n  }()\n}\n",
        },
    ];

    let mut tested_ids: BTreeSet<&str> = cases.iter().map(|c| c.rule_id).collect();
    tested_ids.insert("GO_ARCH_BOUNDARY");
    let catalog_ids: BTreeSet<&str> = GO_RULES.iter().map(|r| r.id).collect();
    assert_eq!(tested_ids, catalog_ids);

    for case in cases {
        let bad = scan_go_fixture(&[(case.rel_file, case.bad_src)]).unwrap();
        assert!(
            bad.iter().any(|f| f.rule_id == case.rule_id),
            "Rule {} failed on broken Go fixture:\n{}",
            case.rule_id,
            case.bad_src
        );

        let good = scan_go_fixture(&[(case.rel_file, case.good_src)]).unwrap();
        assert!(
            !good.iter().any(|f| f.rule_id == case.rule_id),
            "Rule {} false-fired on clean Go fixture:\n{}\nFindings: {:?}",
            case.rule_id,
            case.good_src,
            good
        );
    }

    let arch_yml = "version: 3\nworkdir: internal\ncomponents:\n  domain:\n    in: domain\n  infra:\n    in: infra\ndeps:\n  domain:\n    mayDependOn: []\n  infra:\n    mayDependOn:\n      - domain\n";
    let bad_arch = scan_go_fixture(&[
        ("go.mod", "module example.com/app\ngo 1.23\n"),
        (".go-arch-lint.yml", arch_yml),
        (
            "internal/domain/service.go",
            "package domain\nimport \"example.com/app/internal/infra\"\nfunc F() {}\n",
        ),
        ("internal/infra/db.go", "package infra\nfunc DB() {}\n"),
    ])
    .unwrap();
    assert!(
        bad_arch.iter().any(
            |f| f.rule_id == "GO_ARCH_BOUNDARY" && f.what.contains("forbidden project package")
        ),
        "expected forbidden project import finding, got: {bad_arch:?}"
    );

    let good_arch = scan_go_fixture(&[
        ("go.mod", "module example.com/app\ngo 1.23\n"),
        (".go-arch-lint.yml", arch_yml),
        (
            "internal/domain/service.go",
            "package domain\nimport \"fmt\"\nfunc F() {}\n",
        ),
        (
            "internal/infra/db.go",
            "package infra\nimport \"example.com/app/internal/domain\"\nfunc DB() {}\n",
        ),
    ])
    .unwrap();
    assert!(
        !good_arch.iter().any(|f| f.rule_id == "GO_ARCH_BOUNDARY"),
        "unexpected GO_ARCH_BOUNDARY findings: {:?}",
        good_arch
    );
}
