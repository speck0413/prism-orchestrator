//! `prism detect` on real folders, through the binary.

use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "support/tempdir.rs"]
mod tempdir;

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = tempdir::registered(format!(
        "prism-detect-{tag}-{}-{nanos}-{}",
        std::process::id(),
        tempdir::seq()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn prism(args: &[&str], cwd: &Path) -> (bool, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_prism"))
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn detect_prints_the_kind_the_reasons_and_the_flow() {
    let dir = temp_dir("text");
    write(&dir, "Cargo.toml", "[dependencies]\nclap = \"4\"\n");
    write(&dir, "src/main.rs", "fn main() {}\n");
    let (ok, out, err) = prism(&["detect"], &dir);
    assert!(ok, "{err}");
    assert!(
        out.starts_with("This looks like a command-line project ("),
        "{out}"
    );
    assert!(out.contains("Suggested flow: prism-e2e."), "{out}");
    assert!(
        out.contains("scaffold for a new project: rust-cli"),
        "{out}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn detect_json_for_a_named_folder_is_the_detection_struct() {
    let dir = temp_dir("json");
    let other = temp_dir("elsewhere");
    for i in 0..4 {
        write(&dir, &format!("rtl/a{i}.sv"), "");
    }
    write(&dir, "Makefile", "all:\n\tverilator x\n");
    let (ok, out, err) = prism(&["detect", dir.to_str().unwrap(), "--json"], &other);
    assert!(ok, "{err}");
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["kind"], "rtl");
    assert_eq!(v["confidence"], "high");
    assert_eq!(v["recommendation"]["flow"], "sv-block");
    assert_eq!(v["recommendation"]["pack"], "sv");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&other);
}

#[test]
fn detect_on_an_empty_folder_says_it_is_a_new_project() {
    let dir = temp_dir("empty");
    let (ok, out, _) = prism(&["detect"], &dir);
    assert!(ok);
    assert!(out.contains("treated as a new project"), "{out}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn detect_refuses_a_file_and_unknown_flags() {
    let dir = temp_dir("bad");
    write(&dir, "f.txt", "");
    let (ok, _, err) = prism(&["detect", "f.txt"], &dir);
    assert!(!ok);
    assert!(err.contains("is not a folder"), "{err}");
    let (ok, _, err) = prism(&["detect", "--nope"], &dir);
    assert!(!ok);
    assert!(err.contains("unknown flag"), "{err}");
    let _ = std::fs::remove_dir_all(&dir);
}
