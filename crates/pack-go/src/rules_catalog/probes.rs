//! Single-source planted broken/clean probes driving both `able_to_fail` and `deslop selftest`.

use core_contract::types::RuleProbe;

const ARCH_YML: &str = "version: 3\nworkdir: internal\ncomponents:\n  domain:\n    in: domain\n  infra:\n    in: infra\ndeps:\n  domain:\n    mayDependOn: []\n  infra:\n    mayDependOn:\n      - domain\n";

/// Able-to-fail probes covering all 9 Go D0 rules.
pub const GO_PROBES: &[RuleProbe] = &[
    RuleProbe {
        rule_id: "GO_IGNORED_ERROR",
        bad_files: &[(
            "pkg/store/save.go",
            "package store\nfunc Save() { _ = writeFile() }\n",
        )],
        good_files: &[(
            "pkg/store/save.go",
            "package store\nfunc Save() error { return writeFile() }\n",
        )],
    },
    RuleProbe {
        rule_id: "GO_PROD_PANIC",
        bad_files: &[(
            "pkg/lib/parse.go",
            "package lib\nfunc Parse() { panic(\"bad\") }\n",
        )],
        good_files: &[(
            "pkg/lib/parse.go",
            "package lib\nfunc Parse() error { return nil }\n",
        )],
    },
    RuleProbe {
        rule_id: "GO_BG_CONTEXT_IN_HANDLER",
        bad_files: &[(
            "pkg/api/handler.go",
            "package api\nfunc Handle(w http.ResponseWriter, r *http.Request) { _ = context.Background() }\n",
        )],
        good_files: &[(
            "pkg/api/handler.go",
            "package api\nfunc Handle(w http.ResponseWriter, r *http.Request) error { return doWork(r.Context()) }\n",
        )],
    },
    RuleProbe {
        rule_id: "GO_HTTP_DEFAULT_CLIENT",
        bad_files: &[(
            "pkg/fetch/client.go",
            "package fetch\nfunc Get() { http.Get(\"https://example.com\") }\n",
        )],
        good_files: &[(
            "pkg/fetch/client.go",
            "package fetch\nfunc Get(c *http.Client, req *http.Request) { c.Do(req) }\n",
        )],
    },
    RuleProbe {
        rule_id: "GO_SQL_STRING_CONCAT",
        bad_files: &[(
            "pkg/repo/user.go",
            "package repo\nfunc Find(db *sql.DB, id string) { db.Query(fmt.Sprintf(\"SELECT * FROM u WHERE id=%s\", id)) }\n",
        )],
        good_files: &[(
            "pkg/repo/user.go",
            "package repo\nfunc Find(db *sql.DB, id string) { db.Query(\"SELECT * FROM u WHERE id = $1\", id) }\n",
        )],
    },
    RuleProbe {
        rule_id: "GO_UNREAD_CMD_PIPE",
        bad_files: &[(
            "pkg/exec/run.go",
            "package exec\nfunc Run(c *exec.Cmd) { c.StdoutPipe(); c.Start() }\n",
        )],
        good_files: &[(
            "pkg/exec/run.go",
            "package exec\nfunc Run(c *exec.Cmd) ([]byte, error) { return c.CombinedOutput() }\n",
        )],
    },
    RuleProbe {
        rule_id: "GO_DEFER_IN_LOOP",
        bad_files: &[(
            "pkg/worker/loop.go",
            "package worker\nfunc Walk(items []string) {\n  for _, it := range items {\n    defer closeItem(it)\n  }\n}\n",
        )],
        good_files: &[(
            "pkg/worker/loop.go",
            "package worker\nfunc Walk(items []string) {\n  for _, it := range items {\n    processOne(it)\n  }\n}\n",
        )],
    },
    RuleProbe {
        rule_id: "GO_SILENT_RECOVER",
        bad_files: &[(
            "pkg/safe/recover.go",
            "package safe\nfunc Guard() {\n  defer func() {\n    recover()\n  }()\n}\n",
        )],
        good_files: &[(
            "pkg/safe/recover.go",
            "package safe\nfunc Guard(onErr func(any)) {\n  defer func() {\n    if r := recover(); r != nil { onErr(r) }\n  }()\n}\n",
        )],
    },
    RuleProbe {
        rule_id: "GO_ARCH_BOUNDARY",
        bad_files: &[
            ("go.mod", "module example.com/app\ngo 1.23\n"),
            (".go-arch-lint.yml", ARCH_YML),
            (
                "internal/domain/service.go",
                "package domain\nimport \"example.com/app/internal/infra\"\nfunc F() {}\n",
            ),
            ("internal/infra/db.go", "package infra\nfunc DB() {}\n"),
        ],
        good_files: &[
            ("go.mod", "module example.com/app\ngo 1.23\n"),
            (".go-arch-lint.yml", ARCH_YML),
            (
                "internal/domain/service.go",
                "package domain\nimport \"fmt\"\nfunc F() {}\n",
            ),
            (
                "internal/infra/db.go",
                "package infra\nimport \"example.com/app/internal/domain\"\nfunc DB() {}\n",
            ),
        ],
    },
];
