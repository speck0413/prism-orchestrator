//! The real `sv` pack (a separate repository, built to `dist/sv` by its `scripts/package.sh`) is
//! the consumer these steps were made for. This test copies the built folder into a temporary
//! packs folder (with a temporary trust store; nothing persistent is touched), then checks it,
//! installs its flows into a project and calls one of its tools. It does nothing when the pack is
//! not built next to this repository (`../prism-pack-sv/dist/sv`; override the place with
//! `PRISM_SV_PACK_DIST`).
#![cfg(unix)]

mod phase4_support;

use phase4_support::*;
use prism_core::domains::{Classified, DomainMap};
use prism_core::pack_check::check;
use prism_core::pack_install::install;
use prism_core::packs::{self, TrustStore};
use prism_core::PrismConfig;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

fn dist() -> Option<PathBuf> {
    let dir = std::env::var_os("PRISM_SV_PACK_DIST")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            // By default, a checkout of the pack next to this repository.
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../prism-pack-sv/dist/sv")
        });
    dir.join("pack.toml").is_file().then_some(dir)
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().flatten() {
        // The bundled tools are large and the check does not need them.
        if entry.file_name() == "tools" {
            continue;
        }
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[test]
fn the_real_sv_pack_checks_installs_and_answers_a_tool() {
    let Some(dist) = dist() else {
        eprintln!("the sv pack is not built here; skipping");
        return;
    };
    let packs_dir = temp_dir("sv-packs");
    std::env::set_var("PRISM_PACKS_DIR", &packs_dir);
    std::env::set_var("PRISM_PACK_HOST", env!("CARGO_BIN_EXE_prism"));
    let pack_dir = packs_dir.join("sv");
    copy_dir(&dist, &pack_dir);

    // 1. The conformance suite. Everything but the fixtures passes; the pack lists no
    //    `[[fixture]]` yet, so the seeded-bug line is the one open item.
    let report = check(&pack_dir);
    let failed: Vec<String> = report
        .checks
        .iter()
        .filter(|c| !c.ok)
        .map(|c| format!("{}: {}", c.name, c.detail))
        .collect();
    eprintln!("{}", report.text());
    assert!(
        failed.iter().all(|f| f.contains("seeded-bug fixture")),
        "unexpected failures: {failed:?}"
    );

    // 2. Not approved: install and the tool refuse. Approved (temporary store): they work.
    let repo = init_workspace("sv-real", &Cfg::default(), "implement", &[("A", &[])], None);
    assert!(install(&repo, "sv", &BTreeMap::new())
        .unwrap_err()
        .contains("not approved"));
    let found = packs::discover(None, Some(&packs_dir), None);
    TrustStore::at(packs_dir.join("trust.json"))
        .approve(found.get("sv").unwrap())
        .unwrap();

    let mut params: BTreeMap<String, Vec<String>> = BTreeMap::new();
    params.insert("sv_sim_quick".into(), vec!["make sim-quick".into()]);
    let done = install(&repo, "sv", &params).unwrap();
    assert_eq!(done.default_flow.as_deref(), Some("sv-block"));
    assert!(done.skipped.contains(&"sv-regression".to_string()));
    let config = PrismConfig::load_from_file(repo.join("prism.config.toml")).unwrap();
    for flow in [
        "sv-spec",
        "sv-block-mc",
        "sv-bugfix",
        "sv-coverage",
        "sv-integration",
        "sv-regression-manual",
        "sv-signoff",
    ] {
        assert!(config.state_machines.flows.contains_key(flow), "{flow}");
    }
    // The default flow is sv-block, rendered: the answer reached its commands, no placeholder is left.
    let text = fs::read_to_string(repo.join("prism.config.toml")).unwrap();
    assert!(text.contains("make sim-quick"));
    assert!(!text.contains("{{"), "an unexpanded placeholder is left");
    assert!(config
        .state_machines
        .implementation
        .states
        .iter()
        .any(|s| s.id == "rtl" && s.expert.as_deref() == Some("sv.rtl_author")));
    assert!(config.state_machines.flows["sv-block-mc"]
        .states
        .iter()
        .any(|s| s.timeout_secs.is_some()));
    // Roles on tiers, and the `high_stakes` tier resolves to a model.
    assert_eq!(
        config.roles["sv.architect"].model.as_deref(),
        Some("high_stakes")
    );
    assert_ne!(config.resolve_model_alias("high_stakes"), "high_stakes");
    assert!(config.packs.as_ref().unwrap().active.contains(&"sv".into()));
    if let Err(errors) = config.validate(&repo) {
        panic!("the installed flows must validate: {errors:?}");
    }

    // 3. The pack's globs assign domain and flow.
    let map = DomainMap::build(&repo, &config);
    let flow_of = |p: &str| match map.classify(&[p.to_string()]) {
        Classified::One { domain, flow } => (domain, flow),
        other => panic!("{p}: {other:?}"),
    };
    assert_eq!(
        flow_of("rtl/alu/alu.sv"),
        ("sv".into(), Some("sv-block".into()))
    );
    assert_eq!(
        flow_of("rtl/top/top.sv"),
        ("sv".into(), Some("sv-integration".into()))
    );
    assert_eq!(
        flow_of("spec/alu/uarch.md"),
        ("sv".into(), Some("sv-spec".into()))
    );

    // 4. A tool through `prism pack run`: stdout is the tool's, the exit code is its own.
    std::env::set_var("PRISM_OWNED_PATHS", "rtl/alu/**");
    std::env::set_var("PRISM_TICKET_ID", "A");
    let out = prism_core::pack_cli::run_tool(&["sv", "ticket-env"], &repo);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(out.stdout.contains("export"), "{}", out.stdout);
    let missing = prism_core::pack_cli::run_tool(&["sv", "need", "simulator"], &repo);
    assert_ne!(missing.code, 0, "a missing tool never passes");
    let _ = fs::remove_dir_all(&repo);
}
