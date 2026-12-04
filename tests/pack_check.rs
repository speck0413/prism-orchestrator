//! `prism pack check`: the conformance suite. The example pack passes; a pack whose checks miss
//! the seeded bug, or that has none, or whose manifest is wrong, fails with a reason.
#![cfg(unix)]

#[path = "support/tempdir.rs"]
mod tempdir;

use prism_core::pack_check::check;
use std::fs;
use std::path::{Path, PathBuf};

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().flatten() {
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn example(name: &str) -> PathBuf {
    let tmp = tempdir::make(name);
    let dir = tmp.join("example");
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/example-pack"),
        &dir,
    );
    dir
}

fn failures(dir: &Path) -> Vec<String> {
    check(dir)
        .checks
        .into_iter()
        .filter(|c| !c.ok)
        .map(|c| format!("{}: {}", c.name, c.detail))
        .collect()
}

#[test]
fn the_example_pack_passes_every_check() {
    let dir = example("check-ok");
    let report = check(&dir);
    assert!(report.passed(), "{}", report.text());
    assert!(report.text().contains("A person can now approve"));
    assert!(report
        .checks
        .iter()
        .any(|c| c.name.contains("seeded-bug fixture exists")));
}

#[test]
fn a_digest_that_misses_the_seeded_bug_fails() {
    let dir = example("check-blind");
    let sh = fs::read_to_string(dir.join("pack.sh")).unwrap();
    // A digest that never reports anything.
    fs::write(
        dir.join("pack.sh"),
        sh.replace("list=$(findings \"$path\")", "list=\"\""),
    )
    .unwrap();
    let failed = failures(&dir);
    assert!(
        failed
            .iter()
            .any(|f| f.contains("seeded bug was NOT caught")),
        "{failed:?}"
    );
}

#[test]
fn a_pack_that_digests_but_has_no_seeded_bug_fixture_fails() {
    let dir = example("check-no-seed");
    let toml = fs::read_to_string(dir.join("pack.toml")).unwrap();
    fs::write(
        dir.join("pack.toml"),
        toml.replace("expect = \"findings\"", "expect = \"clean\""),
    )
    .unwrap();
    let failed = failures(&dir);
    assert!(
        failed
            .iter()
            .any(|f| f.contains("seeded-bug fixture exists")),
        "{failed:?}"
    );
}

#[test]
fn a_wrong_manifest_and_a_broken_flow_are_reported() {
    let dir = example("check-manifest");
    let sh = fs::read_to_string(dir.join("pack.sh")).unwrap();
    fs::write(
        dir.join("pack.sh"),
        sh.replace("\"id\":\"example\"", "\"id\":\"other\""),
    )
    .unwrap();
    assert!(failures(&dir)
        .iter()
        .any(|f| f.contains("differs from the folder")));

    let dir = example("check-flow");
    let flow = dir.join("flows/example-block/workflow.toml");
    let text = fs::read_to_string(&flow).unwrap();
    fs::write(
        &flow,
        text.replace("on_fail", "on_fail_typo")
            .replace("expert = ", "expertise = "),
    )
    .unwrap();
    assert!(
        failures(&dir).iter().any(|f| f.contains("example-block")),
        "{:?}",
        failures(&dir)
    );
}

#[test]
fn a_pack_that_crashes_or_prints_garbage_fails() {
    let dir = example("check-crash");
    fs::write(dir.join("pack.sh"), "#!/bin/sh\nexit 3\n").unwrap();
    let failed = failures(&dir);
    assert!(
        failed.iter().any(|f| f.starts_with("describe")),
        "{failed:?}"
    );
    let dir = example("check-garbage");
    fs::write(dir.join("pack.sh"), "#!/bin/sh\nprintf 'not json'\n").unwrap();
    assert!(!check(&dir).passed());
}
