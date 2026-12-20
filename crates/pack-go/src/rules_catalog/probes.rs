//! Single-source planted broken/clean probes driving both `able_to_fail` and `deslop selftest`.

use core_contract::types::RuleProbe;

const ARCH_YML: &str = "version: 3\nworkdir: internal\ncomponents:\n  domain:\n    in: domain\n  infra:\n    in: infra\ndeps:\n  domain:\n    mayDependOn: []\n  infra:\n    mayDependOn:\n      - domain\n";

/// Able-to-fail probes covering all 16 Go D0 rules.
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
        rule_id: "GO_UNBOUNDED_EXEC_COMMAND",
        bad_files: &[(
            "pkg/git/status.go",
            "package git\nimport \"os/exec\"\nfunc Status() ([]byte, error) { return exec.Command(\"git\", \"status\").Output() }\n",
        )],
        good_files: &[(
            "pkg/git/status.go",
            "package git\nimport (\n  \"context\"\n  \"os/exec\"\n)\nfunc Status(ctx context.Context) ([]byte, error) { return exec.CommandContext(ctx, \"git\", \"status\").Output() }\n",
        )],
    },
    RuleProbe {
        rule_id: "GO_HTTP_CLIENT_NO_TIMEOUT",
        bad_files: &[(
            "pkg/net/client.go",
            "package netclient\nimport \"net/http\"\nfunc New() *http.Client { return &http.Client{} }\n",
        )],
        good_files: &[(
            "pkg/net/client.go",
            "package netclient\nimport (\n  \"net/http\"\n  \"time\"\n)\nfunc New() *http.Client { return &http.Client{Timeout: 10 * time.Second} }\n",
        )],
    },
    RuleProbe {
        rule_id: "GO_UNBOUNDED_HTTP_READ",
        bad_files: &[(
            "pkg/net/read.go",
            "package netclient\nimport (\n  \"io\"\n  \"net/http\"\n)\nfunc Read(resp *http.Response) ([]byte, error) { return io.ReadAll(resp.Body) }\n",
        )],
        good_files: &[(
            "pkg/net/read.go",
            "package netclient\nimport (\n  \"io\"\n  \"net/http\"\n)\nfunc Read(resp *http.Response) ([]byte, error) { return io.ReadAll(io.LimitReader(resp.Body, 4<<20)) }\n",
        )],
    },
    RuleProbe {
        rule_id: "GO_TIME_AFTER_IN_LOOP",
        bad_files: &[(
            "pkg/worker/tick.go",
            "package worker\nimport \"time\"\nfunc Poll(ch <-chan int) {\n  for {\n    select {\n    case <-ch:\n    case <-time.After(time.Second):\n    }\n  }\n}\n",
        )],
        good_files: &[(
            "pkg/worker/tick.go",
            "package worker\nimport \"time\"\nfunc Poll(ch <-chan int) {\n  t := time.NewTimer(time.Second)\n  defer t.Stop()\n  for {\n    select {\n    case <-ch:\n    case <-t.C:\n    }\n  }\n}\n",
        )],
    },
    RuleProbe {
        rule_id: "GO_ERRORF_NO_WRAP",
        bad_files: &[(
            "pkg/git/cmd.go",
            "package git\nimport \"fmt\"\nfunc Wrap(err error) error { return fmt.Errorf(\"git failed: %v\", err) }\n",
        )],
        good_files: &[(
            "pkg/git/cmd.go",
            "package git\nimport \"fmt\"\nfunc Wrap(err error) error { return fmt.Errorf(\"git failed: %w\", err) }\n",
        )],
    },
    RuleProbe {
        rule_id: "GO_OS_EXIT_IN_LIB",
        bad_files: &[(
            "pkg/cfg/load.go",
            "package cfg\nimport \"os\"\nfunc Load() { os.Exit(1) }\n",
        )],
        good_files: &[(
            "cmd/app/main.go",
            "package main\nimport \"os\"\nfunc main() { os.Exit(0) }\n",
        )],
    },
    RuleProbe {
        rule_id: "GO_TICKER_NO_STOP",
        bad_files: &[(
            "pkg/worker/heartbeat.go",
            "package worker\nimport \"time\"\nfunc Run() {\n  t := time.NewTicker(time.Second)\n  <-t.C\n}\n",
        )],
        good_files: &[(
            "pkg/worker/heartbeat.go",
            "package worker\nimport \"time\"\nfunc Run() {\n  t := time.NewTicker(time.Second)\n  defer t.Stop()\n  <-t.C\n}\n",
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
    RuleProbe {
        rule_id: "GO_BG_UI_MUTATION",
        bad_files: &[(
            "ui/view.go",
            "package view\nimport \"example.com/app/ui\"\nfunc Load(status *ui.Signal[string]) {\n  go func() {\n    status.Set(\"ready\")\n  }()\n}\n",
        )],
        good_files: &[(
            "ui/view.go",
            "package view\nimport \"example.com/app/ui\"\nfunc Load(status *ui.Signal[string]) {\n  go func() {\n    ui.PostUI(func() {\n      status.Set(\"ready\")\n    })\n  }()\n}\n",
        )],
    },
    RuleProbe {
        rule_id: "GO_VIEW_RENDER_SIGNAL_WRITE",
        bad_files: &[(
            "ui/card.go",
            "package view\nimport \"example.com/app/ui\"\nfunc RenderCard(ready *ui.Signal[bool]) ui.Node {\n  ready.Set(true)\n  return ui.Text(\"hi\")\n}\n",
        )],
        good_files: &[(
            "ui/card.go",
            "package view\nimport \"example.com/app/ui\"\nfunc RenderCard(ready *ui.Signal[bool]) ui.Node {\n  return ui.Button(\"ok\").OnClick(func() {\n    ready.Set(true)\n  })\n}\n",
        )],
    },
    RuleProbe {
        rule_id: "GO_DUPLICATE_HELPER",
        bad_files: &[(
            "internal/util/dup.go",
            "package util\nimport \"strings\"\nfunc sumAlpha(items []string) int {\n  total := 0\n  for _, item := range items {\n    clean := strings.TrimSpace(item)\n    if clean != \"\" {\n      total += len(clean)\n    }\n  }\n  return total\n}\nfunc sumBeta(entries []string) int {\n  acc := 0\n  for _, entry := range entries {\n    trimmed := strings.TrimSpace(entry)\n    if trimmed != \"\" {\n      acc += len(trimmed)\n    }\n  }\n  return acc\n}\n",
        )],
        good_files: &[(
            "internal/util/ok.go",
            "package util\nimport \"strings\"\nfunc sumNames(items []Entry) int {\n  total := 0\n  for _, item := range items {\n    clean := strings.TrimSpace(item.Name)\n    if clean != \"\" {\n      total += len(clean)\n    }\n  }\n  return total\n}\nfunc sumTitles(items []Entry) int {\n  total := 0\n  for _, item := range items {\n    clean := strings.TrimSpace(item.Title)\n    if clean != \"\" {\n      total += len(clean)\n    }\n  }\n  return total\n}\n",
        )],
    },
    RuleProbe {
        rule_id: "GO_UI_STALE_REACTIVE_KEY",
        bad_files: &[(
            "ui/list.go",
            "package view\nimport \"example.com/app/ui\"\ntype Row struct { ID, Title string }\nfunc Render(rows *ui.Signal[[]Row]) {\n  ui.DynamicOn(func() int { return len(rows.Get()) }, func(_ int) {})\n  ui.For(rows, func(r Row) string { return r.ID }, func(r Row) { ui.Text(r.Title) })\n}\n",
        )],
        good_files: &[(
            "ui/list.go",
            "package view\nimport \"example.com/app/ui\"\ntype Row struct { ID, Title string }\nfunc rowKey(r Row) string { return r.ID + \":\" + r.Title }\nfunc Render(rows *ui.Signal[[]Row], ids *ui.Signal[[]string]) {\n  ui.For(rows, rowKey, func(r Row) { ui.Text(r.Title) })\n  ui.For(ids, func(id string) string { return id }, func(id string) { ui.Text(id) })\n}\n",
        )],
    },
];
