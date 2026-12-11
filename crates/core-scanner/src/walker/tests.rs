#![cfg(test)]

use super::*;
use std::process::Command;

#[test]
fn scope_classification_distinguishes_prod_from_tests_and_build() {
    assert_eq!(
        classify_scope("src/lib.rs", "lib.rs"),
        FileScope::Production
    );
    assert_eq!(
        classify_scope("crates/a/src/build.rs", "build.rs"),
        FileScope::Production
    );
    assert_eq!(
        classify_scope("crates/a/build.rs", "build.rs"),
        FileScope::BuildScript
    );
    assert_eq!(
        classify_scope("benches/parse.rs", "parse.rs"),
        FileScope::Bench
    );
    assert_eq!(
        classify_scope("bench/parse.rs", "parse.rs"),
        FileScope::Bench
    );
    assert_eq!(
        classify_scope("src/parse_bench.rs", "parse_bench.rs"),
        FileScope::Bench
    );
    assert_eq!(
        classify_scope("examples/demo.rs", "demo.rs"),
        FileScope::Example
    );
    assert_eq!(
        classify_scope("example/demo.rs", "demo.rs"),
        FileScope::Example
    );

    for (rel, name) in [
        ("crates/a/tests/e2e.rs", "e2e.rs"),
        ("crates/a/test/e2e.rs", "e2e.rs"),
        ("web/__tests__/a.ts", "a.ts"),
        ("pkg/testdata/x.go", "x.go"),
        ("src/tests.rs", "tests.rs"),
        ("src/foo_test.rs", "foo_test.rs"),
        ("src/foo_tests.rs", "foo_tests.rs"),
        ("pkg/foo_test.go", "foo_test.go"),
        ("web/app.test.ts", "app.test.ts"),
        ("web/app.test.tsx", "app.test.tsx"),
        ("web/app.test.js", "app.test.js"),
        ("web/app.test.mjs", "app.test.mjs"),
        ("web/app.spec.ts", "app.spec.ts"),
        ("web/app.spec.tsx", "app.spec.tsx"),
        ("web/app.spec.js", "app.spec.js"),
        ("web/app.spec.mjs", "app.spec.mjs"),
    ] {
        assert_eq!(classify_scope(rel, name), FileScope::Test, "for {rel}");
    }
}

#[test]
fn scanned_file_eq_classify_file_and_skip_dir_cover_all_fields() {
    let base = new_scanned_file(
        "src/lib.rs".into(),
        PathBuf::from("/repo/src/lib.rs"),
        Lang::Rust,
        FileScope::Production,
    );
    assert_eq!(base, base.clone());

    let diff_rel = new_scanned_file(
        "src/other.rs".into(),
        PathBuf::from("/repo/src/lib.rs"),
        Lang::Rust,
        FileScope::Production,
    );
    let diff_abs = new_scanned_file(
        "src/lib.rs".into(),
        PathBuf::from("/repo/src/other.rs"),
        Lang::Rust,
        FileScope::Production,
    );
    let diff_lang = new_scanned_file(
        "src/lib.rs".into(),
        PathBuf::from("/repo/src/lib.rs"),
        Lang::Go,
        FileScope::Production,
    );
    let diff_scope = new_scanned_file(
        "src/lib.rs".into(),
        PathBuf::from("/repo/src/lib.rs"),
        Lang::Rust,
        FileScope::Test,
    );
    let mut diff_manifest = base.clone();
    diff_manifest.is_manifest = true;
    for other in [diff_rel, diff_abs, diff_lang, diff_scope, diff_manifest] {
        assert_ne!(base, other);
    }

    for (name, expected) in [
        ("Cargo.toml", (Lang::Rust, true)),
        ("go.mod", (Lang::Go, true)),
        ("go.work", (Lang::Go, true)),
        (".go-arch-lint.yml", (Lang::Go, true)),
        ("package.json", (Lang::TypeScript, true)),
        ("tsconfig.json", (Lang::TypeScript, true)),
        ("main.rs", (Lang::Rust, false)),
        ("main.go", (Lang::Go, false)),
        ("app.ts", (Lang::TypeScript, false)),
        ("app.tsx", (Lang::TypeScript, false)),
        ("README.md", (Lang::Agnostic, false)),
    ] {
        assert_eq!(classify_file(name), expected, "for {name}");
    }

    let excludes = vec!["gen/out".to_string(), "scratch".to_string()];
    assert!(should_skip_dir("target", "target", &excludes));
    assert!(should_skip_dir("out", "gen/out", &excludes));
    assert!(should_skip_dir("sub", "gen/out/sub", &excludes));
    assert!(should_skip_dir("scratch", "nested/scratch", &excludes));
    assert!(!should_skip_dir("src", "src", &excludes));
}

#[test]
fn parse_porcelain_z_handles_renames_copies_short_tokens_and_unicode() {
    let raw = "x\0ab\0abc\0XY_bad\0 M a\0R  dir with spaces/新文件.rs\0my doc.rs\0C  copied.rs\0to skip.rs\0 M crates/a/b.rs\0?? un tracked/c.rs\0";
    let paths = parse_porcelain_z(raw);
    assert!(paths.contains("a"));
    assert!(paths.contains("dir with spaces/新文件.rs"));
    assert!(!paths.contains("my doc.rs"));
    assert!(paths.contains("copied.rs"));
    assert!(!paths.contains("to skip.rs"));
    assert!(paths.contains("crates/a/b.rs"));
    assert!(paths.contains("un tracked/c.rs"));
    assert_eq!(paths.len(), 5);
}

#[test]
fn read_file_text_rejects_oversized_agnostic_files_and_accepts_rust() {
    let dir = std::env::temp_dir().join(format!("deslop-walker-cap-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let exact_ag_path = dir.join("exact.txt");
    fs::write(&exact_ag_path, vec![b'a'; 2 * 1024 * 1024]).unwrap();
    let exact_ag = new_scanned_file(
        "exact.txt".to_string(),
        exact_ag_path,
        Lang::Agnostic,
        FileScope::Production,
    );
    assert!(read_file_text(&exact_ag).is_some());

    let over_ag_path = dir.join("over.txt");
    fs::write(&over_ag_path, vec![b'a'; 2 * 1024 * 1024 + 1]).unwrap();
    let over_ag = new_scanned_file(
        "over.txt".to_string(),
        over_ag_path,
        Lang::Agnostic,
        FileScope::Production,
    );
    assert!(read_file_text(&over_ag).is_none());

    let two_mb_rust_path = dir.join("lib.rs");
    fs::write(&two_mb_rust_path, vec![b' '; 2 * 1024 * 1024]).unwrap();
    let two_mb_rust = new_scanned_file(
        "lib.rs".to_string(),
        two_mb_rust_path,
        Lang::Rust,
        FileScope::Production,
    );
    assert!(read_file_text(&two_mb_rust).is_some());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn walker_honors_gitignore_excludes_symlinks_and_git_status_helpers() {
    let dir = std::env::temp_dir().join(format!("deslop-walker-ignore-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::create_dir_all(dir.join("target")).unwrap();
    fs::create_dir_all(dir.join("custom_skip")).unwrap();
    fs::write(dir.join(".gitignore"), "*.gen.rs\n!keep.gen.rs\n").unwrap();
    fs::write(dir.join("skip.gen.rs"), "pub fn skipped() {}\n").unwrap();
    fs::write(dir.join("keep.gen.rs"), "pub fn kept() {}\n").unwrap();
    fs::write(dir.join("target/build.rs"), "fn build() {}\n").unwrap();
    fs::write(dir.join("custom_skip/gen.rs"), "fn g() {}\n").unwrap();
    fs::write(dir.join("src/lib.rs"), "pub fn ok() {}\n").unwrap();
    #[cfg(unix)]
    let _ = std::os::unix::fs::symlink(dir.join("src/lib.rs"), dir.join("link.rs"));

    assert_eq!(git_head_and_dirty(&dir), (None, false));
    assert_eq!(git_changed_files(&dir), None);

    let cfg = RepoConfig {
        exclude_dirs: vec!["custom_skip".to_string()],
        ..RepoConfig::default()
    };
    let files = discover_files(&dir, &cfg);
    let rels: BTreeSet<&str> = files.iter().map(|f| f.rel_path.as_str()).collect();
    assert!(!rels.contains("skip.gen.rs"));
    assert!(!rels.contains("target/build.rs"));
    assert!(!rels.contains("custom_skip/gen.rs"));
    assert!(!rels.contains("link.rs"));
    assert!(rels.contains("keep.gen.rs"));
    assert!(rels.contains("src/lib.rs"));

    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(&dir)
            .status()
            .unwrap()
            .success()
    );
    for args in [
        &["config", "user.email", "test@example.com"][..],
        &["config", "user.name", "Test User"][..],
        &["add", "src/lib.rs"][..],
        &["commit", "-q", "-m", "init"][..],
    ] {
        assert!(
            Command::new("git")
                .args(args)
                .current_dir(&dir)
                .status()
                .unwrap()
                .success()
        );
    }
    let (head_clean, dirty_clean) = git_head_and_dirty(&dir);
    assert!(head_clean.is_some());
    assert!(dirty_clean); // untracked keep.gen.rs / .gitignore present

    fs::write(
        dir.join(".gitignore"),
        "*.gen.rs\n!keep.gen.rs\nkeep.gen.rs\n",
    )
    .ok();
    for args in [&["add", "-A"][..], &["commit", "-q", "-m", "all"][..]] {
        assert!(
            Command::new("git")
                .args(args)
                .current_dir(&dir)
                .status()
                .unwrap()
                .success()
        );
    }
    let (head2, dirty2) = git_head_and_dirty(&dir);
    assert!(head2.is_some());
    assert!(!dirty2);
    assert_eq!(git_changed_files(&dir), Some(BTreeSet::new()));

    fs::write(dir.join("src/lib.rs"), "pub fn changed() {}\n").unwrap();
    let (_, dirty3) = git_head_and_dirty(&dir);
    assert!(dirty3);
    assert!(git_changed_files(&dir).unwrap().contains("src/lib.rs"));

    let _ = fs::remove_dir_all(&dir);
}
