//! Built-in core planted broken+clean fixture catalog for `deslop selftest`.

use core_contract::types::Lang;

pub(crate) struct PlantedFixture {
    pub(crate) id: &'static str,
    pub(crate) lang: Lang,
    pub(crate) expected_rule: &'static str,
    pub(crate) bad_files: &'static [(&'static str, &'static str)],
    pub(crate) good_files: &'static [(&'static str, &'static str)],
}

const DEMO_CARGO: &str = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";

pub(crate) const PLANTED_FIXTURES: &[PlantedFixture] = &[
    PlantedFixture {
        id: "core-hardcoded-secret",
        lang: Lang::Agnostic,
        expected_rule: "CORE_HARDCODED_SECRET",
        bad_files: &[
            ("Cargo.toml", DEMO_CARGO),
            ("src/config.rs", "__DYNAMIC_SECRET__"),
        ],
        good_files: &[
            ("Cargo.toml", DEMO_CARGO),
            (
                "src/config.rs",
                "fn token() -> Option<String> { std::env::var(\"API_TOKEN\").ok() }\n",
            ),
        ],
    },
    PlantedFixture {
        id: "core-large-file",
        lang: Lang::Agnostic,
        expected_rule: "CORE_LARGE_FILE",
        bad_files: &[
            ("Cargo.toml", DEMO_CARGO),
            ("deslop.toml", "max_prod_file_lines = 4\n"),
            (
                "src/lib.rs",
                "pub fn f1() {}\npub fn f2() {}\npub fn f3() {}\npub fn f4() {}\npub fn f5() {}\npub fn f6() {}\n",
            ),
        ],
        good_files: &[
            ("Cargo.toml", DEMO_CARGO),
            ("deslop.toml", "max_prod_file_lines = 4\n"),
            ("src/lib.rs", "pub fn f1() {}\npub fn f2() {}\n"),
        ],
    },
    PlantedFixture {
        id: "core-trivial-waiver",
        lang: Lang::Agnostic,
        expected_rule: "CORE_TRIVIAL_WAIVER",
        bad_files: &[
            ("Cargo.toml", DEMO_CARGO),
            (
                "src/main.rs",
                "// deslop:allow RUST_PROD_UNWRAP reason=\"fix\"\nfn main() {}\n",
            ),
        ],
        good_files: &[
            ("Cargo.toml", DEMO_CARGO),
            (
                "src/main.rs",
                "// deslop:allow RUST_CLONE_DENSITY reason=\"Immutable config strings shared across CLI help builders\"\nfn main() {}\n",
            ),
        ],
    },
    PlantedFixture {
        id: "core-non-atomic-secret-write",
        lang: Lang::Agnostic,
        expected_rule: "CORE_NON_ATOMIC_SECRET_WRITE",
        bad_files: &[
            ("Cargo.toml", DEMO_CARGO),
            ("src/lib.rs", "__DYNAMIC_SECRET_WRITE__"),
        ],
        good_files: &[
            ("Cargo.toml", DEMO_CARGO),
            (
                "src/lib.rs",
                "pub fn save() { let _ = std::fs::write(\"notes.txt\", b\"x\"); }\n",
            ),
        ],
    },
    PlantedFixture {
        id: "core-cryptic-error-copy",
        lang: Lang::Agnostic,
        expected_rule: "CORE_CRYPTIC_ERROR_COPY",
        bad_files: &[
            ("Cargo.toml", DEMO_CARGO),
            (
                "src/lib.rs",
                "pub fn load() -> Result<(), String> { Err(\"error\".into()) }\n",
            ),
        ],
        good_files: &[
            ("Cargo.toml", DEMO_CARGO),
            (
                "src/lib.rs",
                "pub fn load() -> Result<(), String> { Err(\"Failed reading config file '/etc/app.toml': permission denied.\".into()) }\n",
            ),
        ],
    },
    PlantedFixture {
        id: "core-boundary-dag",
        lang: Lang::Agnostic,
        expected_rule: "CORE_BOUNDARY_DAG",
        bad_files: &[
            (
                "Cargo.toml",
                "[workspace]\nmembers = [\"crates/*\"]\nresolver = \"3\"\n",
            ),
            ("deslop.toml", "layer_order = [\"core\", \"pack\"]\n"),
            (
                "crates/core-a/Cargo.toml",
                "[package]\nname = \"core-a\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\npack-b = { path = \"../pack-b\" }\n",
            ),
            ("crates/core-a/src/lib.rs", "pub fn a() -> i32 { 1 }\n"),
            (
                "crates/pack-b/Cargo.toml",
                "[package]\nname = \"pack-b\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
            ),
            ("crates/pack-b/src/lib.rs", "pub fn b() -> i32 { 2 }\n"),
        ],
        good_files: &[
            (
                "Cargo.toml",
                "[workspace]\nmembers = [\"crates/*\"]\nresolver = \"3\"\n",
            ),
            ("deslop.toml", "layer_order = [\"core\", \"pack\"]\n"),
            (
                "crates/core-a/Cargo.toml",
                "[package]\nname = \"core-a\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
            ),
            ("crates/core-a/src/lib.rs", "pub fn a() -> i32 { 1 }\n"),
            (
                "crates/pack-b/Cargo.toml",
                "[package]\nname = \"pack-b\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\ncore-a = { path = \"../core-a\" }\n",
            ),
            ("crates/pack-b/src/lib.rs", "pub fn b() -> i32 { 2 }\n"),
        ],
    },
    PlantedFixture {
        id: "core-expired-waiver",
        lang: Lang::Agnostic,
        expected_rule: "CORE_EXPIRED_WAIVER",
        bad_files: &[
            ("Cargo.toml", DEMO_CARGO),
            ("src/lib.rs", "pub fn ok() -> i32 { 1 }\n"),
            (
                ".deslop/waivers.json",
                "{\n  \"schema_version\": 1,\n  \"waivers\": [\n    {\n      \"rule\": \"RUST_PROD_UNWRAP\",\n      \"reason\": \"Temporary CLI arg migration exception waiting removal\",\n      \"file\": \"src/lib.rs\",\n      \"added_at\": \"2020-01-01T00:00:00Z\",\n      \"expires_on\": \"2020-01-02\"\n    }\n  ]\n}\n",
            ),
        ],
        good_files: &[
            ("Cargo.toml", DEMO_CARGO),
            ("src/lib.rs", "pub fn ok() -> i32 { 1 }\n"),
            (
                ".deslop/waivers.json",
                "{\"schema_version\": 1, \"waivers\": []}\n",
            ),
        ],
    },
    PlantedFixture {
        id: "core-stale-waiver",
        lang: Lang::Agnostic,
        expected_rule: "CORE_STALE_WAIVER",
        bad_files: &[
            ("Cargo.toml", DEMO_CARGO),
            ("src/lib.rs", "pub fn ok() -> i32 { 1 }\n"),
            (
                ".deslop/waivers.json",
                "{\n  \"schema_version\": 1,\n  \"waivers\": [\n    {\n      \"rule\": \"RUST_PROD_UNWRAP\",\n      \"reason\": \"Legacy parser migration completed and unwrap removed\",\n      \"file\": \"src/lib.rs\",\n      \"added_at\": \"2026-01-01T00:00:00Z\",\n      \"expires_on\": null\n    }\n  ]\n}\n",
            ),
        ],
        good_files: &[
            ("Cargo.toml", DEMO_CARGO),
            ("src/lib.rs", "pub fn ok() -> i32 { 1 }\n"),
            (
                ".deslop/waivers.json",
                "{\"schema_version\": 1, \"waivers\": []}\n",
            ),
        ],
    },
];
