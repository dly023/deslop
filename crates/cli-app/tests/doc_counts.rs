//! Ensures documented D0 rule counts in `README.md` and `docs/ARCHITECTURE.md` match live catalogs.

use core_runner::pack::LanguagePack;
use core_scanner::rules::CORE_RULES;
use pack_go::GoPack;
use pack_rust::RustPack;
use pack_ts::TypeScriptPack;
use pack_wire::WirePack;

#[test]
fn readme_and_architecture_rule_counts_match_catalogs() {
    let core = CORE_RULES.len();
    let rust = RustPack.rules().len();
    let go = GoPack.rules().len();
    let ts = TypeScriptPack.rules().len();
    let wire = WirePack.rules().len();
    let total = core + rust + go + ts + wire;

    let readme = include_str!("../../../README.md");
    for expected in [
        format!("{total} deterministic rules"),
        format!("`CORE_*` ({core})"),
        format!("`RUST_*` ({rust})"),
        format!("`GO_*` ({go}"),
        format!("`TS_*` ({ts})"),
        format!("`WIRE_*` ({wire})"),
    ] {
        assert!(
            readme.contains(&expected),
            "README.md missing catalog-aligned count `{expected}`"
        );
    }

    let arch = include_str!("../../../docs/ARCHITECTURE.md");
    for expected in [
        format!("{rust}-rule static scanner"),
        format!("{go} static D0 rules"),
        format!("{ts} static D0 rules"),
        format!("{wire} cross-language contract rules"),
    ] {
        assert!(
            arch.contains(&expected),
            "docs/ARCHITECTURE.md missing catalog-aligned count `{expected}`"
        );
    }
}
