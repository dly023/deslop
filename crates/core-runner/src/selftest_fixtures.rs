//! Built-in core planted broken+clean fixture catalog for `deslop selftest`.

use core_contract::types::Lang;

pub(crate) struct PlantedFixture {
    pub(crate) id: &'static str,
    pub(crate) lang: Lang,
    pub(crate) expected_rule: &'static str,
    pub(crate) rel_file: &'static str,
    pub(crate) manifest: Option<(&'static str, &'static str)>,
    pub(crate) bad_src: &'static str,
    pub(crate) good_src: &'static str,
}

pub(crate) const PLANTED_FIXTURES: &[PlantedFixture] = &[
    PlantedFixture {
        id: "core-hardcoded-secret",
        lang: Lang::Agnostic,
        expected_rule: "CORE_HARDCODED_SECRET",
        rel_file: "src/config.rs",
        manifest: Some(("Cargo.toml", "[package]\nname = \"demo\"\n")),
        bad_src: "__DYNAMIC_SECRET__",
        good_src: "fn token() -> Option<String> { std::env::var(\"API_TOKEN\").ok() }\n",
    },
    PlantedFixture {
        id: "core-trivial-waiver",
        lang: Lang::Agnostic,
        expected_rule: "CORE_TRIVIAL_WAIVER",
        rel_file: "src/main.rs",
        manifest: Some(("Cargo.toml", "[package]\nname = \"demo\"\n")),
        bad_src: "// deslop:allow RUST_PROD_UNWRAP reason=\"fix\"\nfn main() {}\n",
        good_src: "// deslop:allow RUST_CLONE_DENSITY reason=\"Immutable config strings shared across CLI help builders\"\nfn main() {}\n",
    },
];
