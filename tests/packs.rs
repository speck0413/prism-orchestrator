//! Domain packs: discovery, the process-per-call transport (sidecar and native host), trust and
//! the three-failures rule. The example pack lives in `tests/fixtures`.

#![cfg_attr(not(unix), allow(unused_imports, dead_code))]

#[path = "support/tempdir.rs"]
mod tempdir;

use prism_core::packs::{
    self, call_once, discover, is_inside_pack, normalize_path_key, pack_hash, CallError, Card,
    Pack, PackSession, Reply, Source, Transport, Trust, TrustStore, UseDefault,
};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::time::Duration;

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// A fresh `packs/example` folder holding the sidecar example, and the folder above it.
fn sidecar_pack(root: &Path, source: Source) -> Pack {
    let dir = root.join("example");
    copy_dir(&fixtures().join("example-pack"), &dir);
    packs::load_pack(&dir, source).unwrap()
}

fn store(root: &Path) -> TrustStore {
    TrustStore::at(root.join("trust.json"))
}

fn session(pack: Pack, root: &Path) -> PackSession {
    PackSession::new(pack, store(root))
        .with_host(env!("CARGO_BIN_EXE_prism"))
        .with_timeout(Duration::from_secs(5))
}

fn approve(pack: &Pack, root: &Path) {
    store(root).approve(pack).unwrap();
}

#[cfg(unix)]
fn native_pack(root: &Path) -> Pack {
    use std::sync::OnceLock;
    static LIB: OnceLock<PathBuf> = OnceLock::new();
    let lib = LIB.get_or_init(|| {
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        let out = prism_core::process_util::command(cargo)
            .args(["build", "-p", "example-pack", "--message-format=json"])
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .output()
            .unwrap();
        assert!(out.status.success(), "building the example native pack");
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .filter(|v| {
                v["reason"] == "compiler-artifact"
                    && v["package_id"]
                        .as_str()
                        .is_some_and(|p| p.contains("example-pack"))
            })
            .flat_map(|v| v["filenames"].as_array().cloned().unwrap_or_default())
            .filter_map(|f| f.as_str().map(PathBuf::from))
            .find(|f| {
                matches!(
                    f.extension().and_then(|e| e.to_str()),
                    Some("so" | "dylib" | "dll")
                )
            })
            .expect("the cdylib file")
    });
    let file = lib.file_name().unwrap().to_string_lossy().into_owned();
    let dir = root.join("example");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(lib, dir.join(&file)).unwrap();
    std::fs::write(
        dir.join("pack.toml"),
        format!("id = \"example\"\nversion = \"1.0.0\"\nnative = \"{file}\"\n"),
    )
    .unwrap();
    packs::load_pack(&dir, Source::User).unwrap()
}

// ----- discovery and paths -------------------------------------------------------------------

#[test]
fn packs_are_found_in_the_exe_user_and_project_folders_and_the_installed_one_wins() {
    let tmp = tempdir::make("packs-discover");
    let exe = tmp.join("exe/packs");
    let user = tmp.join("user");
    let project = tmp.join("project");
    for (root, id) in [
        (&exe, "alpha"),
        (&user, "beta"),
        (&user, "alpha"),
        (&project.join(".prism/packs"), "gamma"),
        (&project.join(".prism/packs"), "beta"),
    ] {
        let dir = root.join(id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("pack.toml"),
            format!("id = \"{id}\"\nversion = \"1\"\nsidecar = [\"sh\", \"run.sh\"]\n"),
        )
        .unwrap();
    }
    let found = discover(Some(&exe), Some(&user), Some(&project));
    let ids: Vec<(&str, Source)> = found
        .packs
        .iter()
        .map(|p| (p.id.as_str(), p.source))
        .collect();
    assert_eq!(
        ids,
        [
            ("alpha", Source::Exe),
            ("beta", Source::User),
            ("gamma", Source::Project)
        ]
    );
    assert_eq!(found.problems.len(), 2, "{:?}", found.problems);
}

#[test]
fn with_no_pack_folder_nothing_is_found() {
    let tmp = tempdir::make("packs-none");
    let found = discover(
        Some(&tmp.join("nope")),
        Some(&tmp.join("nope2")),
        Some(&tmp),
    );
    assert!(found.packs.is_empty() && found.problems.is_empty());
}

#[test]
fn bad_pack_files_are_refused_with_a_reason() {
    let tmp = tempdir::make("packs-bad");
    let write = |name: &str, body: &str| {
        let dir = tmp.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("pack.toml"), body).unwrap();
        packs::load_pack(&dir, Source::User)
    };
    let err = |r: Result<Pack, String>| r.unwrap_err();
    assert!(err(write("a", "id = \"b\"\nsidecar = [\"sh\"]\n")).contains("folder is named"));
    assert!(err(write("A", "id = \"A\"\nsidecar = [\"sh\"]\n")).contains("not a usable pack id"));
    assert!(err(write("c", "id = \"c\"\n")).contains("neither"));
    assert!(err(write(
        "d",
        "id = \"d\"\nsidecar = [\"sh\"]\nnative = \"x.so\"\n"
    ))
    .contains("both"));
    assert!(
        err(write("e", "id = \"e\"\nnative = \"../x.so\"\n")).contains("inside the pack folder")
    );
    assert!(err(write("f", "id = \"f\"\nsidecar = [\"../evil.sh\"]\n")).contains("inside the pack"));
    assert!(err(write("g", "id = \"g\"\nsidecar = []\n")).contains("empty"));
}

#[test]
fn native_libraries_are_never_taken_from_a_project_folder() {
    let tmp = tempdir::make("packs-project-native");
    let dir = tmp.join(".prism/packs/evil");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("pack.toml"),
        "id = \"evil\"\nnative = \"evil.so\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("evil.so"), b"x").unwrap();
    let found = discover(None, None, Some(&tmp));
    assert!(found.packs.is_empty());
    assert!(found.problems[0].contains("never loaded from a project folder"));
    // Even a Pack built by hand is refused at call time, before any process starts.
    let pack = Pack {
        id: "evil".into(),
        version: "1".into(),
        dir: dir.clone(),
        source: Source::Project,
        transport: Transport::Native(dir.join("evil.so")),
        timeout_secs: 5,
    };
    let before = prism_core::process_util::spawned_process_count();
    let got = call_once(
        &pack,
        Path::new("prism"),
        "describe",
        &json!({}),
        Duration::from_secs(1),
    );
    assert_eq!(got, Err(CallError::NativeFromProject));
    assert_eq!(prism_core::process_util::spawned_process_count(), before);
}

#[test]
fn paths_are_judged_the_same_with_either_separator() {
    for ok in ["pack.sh", "bin/pack", "bin\\pack.exe", "./run", "a/b/c.so"] {
        assert!(is_inside_pack(ok), "{ok}");
    }
    for bad in [
        "",
        "../x",
        "..\\x",
        "a/../../x",
        "a\\..\\..\\x",
        "/etc/passwd",
        "\\\\server\\share\\x.dll",
        "\\windows\\x.dll",
        "C:\\x.dll",
        "c:/x.dll",
        "C:x.dll",
    ] {
        assert!(!is_inside_pack(bad), "{bad}");
    }
}

#[test]
fn trust_keys_match_across_windows_spellings() {
    assert_eq!(
        normalize_path_key("\\\\?\\C:\\Users\\Me\\packs\\sv\\"),
        normalize_path_key("c:/users/me/packs/sv")
    );
    assert_eq!(
        normalize_path_key("/home/me/packs/sv/"),
        "/home/me/packs/sv"
    );
    // Linux paths keep their case.
    assert_ne!(
        normalize_path_key("/home/Me/packs"),
        normalize_path_key("/home/me/packs")
    );
    assert!(packs::valid_id("sv") && packs::valid_id("a-b_1"));
    assert!(!packs::valid_id("") && !packs::valid_id("Sv") && !packs::valid_id("a/b"));
}

// ----- trust ---------------------------------------------------------------------------------

#[test]
fn a_changed_pack_asks_again_and_the_hash_follows_the_content_only() {
    let tmp = tempdir::make("packs-trust");
    let pack = sidecar_pack(&tmp.join("a"), Source::User);
    let store = store(&tmp);
    assert!(matches!(store.check(&pack), Trust::New { .. }));
    store.approve(&pack).unwrap();
    assert_eq!(store.check(&pack), Trust::Trusted);
    // The same bytes elsewhere have the same hash (but are a different, unapproved pack).
    let copy = sidecar_pack(&tmp.join("b"), Source::User);
    assert_eq!(pack_hash(&pack.dir).unwrap(), pack_hash(&copy.dir).unwrap());
    assert!(matches!(store.check(&copy), Trust::New { .. }));
    // Any edit, even a comment in the script (an AI rewriting its own pack), asks again.
    let script = pack.dir.join("pack.sh");
    let mut text = std::fs::read_to_string(&script).unwrap();
    text.push_str("# edited\n");
    std::fs::write(&script, text).unwrap();
    assert!(matches!(store.check(&pack), Trust::Changed { .. }));
    // A new file counts too.
    store.approve(&pack).unwrap();
    assert_eq!(store.check(&pack), Trust::Trusted);
    std::fs::write(pack.dir.join("extra.txt"), "x").unwrap();
    assert!(matches!(store.check(&pack), Trust::Changed { .. }));
    // Approving again pins the new content; revoking forgets it.
    store.approve(&pack).unwrap();
    assert!(store.check(&pack).is_trusted());
    store.revoke(&pack).unwrap();
    assert!(matches!(store.check(&pack), Trust::New { .. }));
}

#[cfg(unix)]
#[test]
fn an_unapproved_pack_never_runs_and_raises_one_card() {
    let tmp = tempdir::make("packs-unapproved");
    let pack = sidecar_pack(&tmp.join("p"), Source::Project);
    // If it ran, the script would leave this file behind.
    std::fs::write(pack.dir.join("pack.sh"), "#!/bin/sh\ntouch ran\n").unwrap();
    let mut s = session(pack.clone(), &tmp);
    for _ in 0..3 {
        assert_eq!(s.call("describe", &json!({})), Err(UseDefault::NotApproved));
    }
    assert!(!pack.dir.join("ran").exists());
    let cards = s.take_cards();
    assert_eq!(cards.len(), 1);
    assert!(matches!(&cards[0], Card::Approval { changed: false, pack, .. } if pack == "example"));
    assert_eq!(s.failures(), 0);
}

#[cfg(unix)]
#[test]
fn editing_a_pack_during_a_run_stops_it_until_it_is_approved_again() {
    let tmp = tempdir::make("packs-edit");
    let pack = sidecar_pack(&tmp.join("p"), Source::Project);
    approve(&pack, &tmp);
    let mut s = session(pack.clone(), &tmp);
    assert!(s.call("describe", &json!({})).is_ok());
    std::fs::write(pack.dir.join("pack.sh"), "#!/bin/sh\necho '{\"x\":1}'\n").unwrap();
    assert_eq!(s.call("describe", &json!({})), Err(UseDefault::NotApproved));
    let cards = s.take_cards();
    assert!(matches!(&cards[0], Card::Approval { changed: true, .. }));
    approve(&pack, &tmp);
    assert!(s.call("describe", &json!({})).is_ok());
}

// ----- the sidecar transport -----------------------------------------------------------------

#[cfg(unix)]
#[test]
fn a_sidecar_pack_answers_the_four_messages_and_unknown_ones_are_unsupported() {
    let tmp = tempdir::make("packs-sidecar");
    let pack = sidecar_pack(&tmp.join("p"), Source::User);
    approve(&pack, &tmp);
    let mut s = session(pack, &tmp);
    let described = s.describe().unwrap();
    assert_eq!(
        (described.id.as_str(), described.version.as_str()),
        ("example", "1.0.0")
    );
    assert_eq!(
        s.call("detect", &json!({"root": "."})).unwrap()["score"],
        90
    );
    // `run` echoes stdin: JSON goes in and comes out.
    assert_eq!(
        s.call("run", &json!({"tool": "t", "args": ["a"]})).unwrap(),
        json!({"tool": "t", "args": ["a"]})
    );
    assert_eq!(
        s.call("digest", &json!({"kind": "log"})),
        Err(UseDefault::Unsupported)
    );
    assert_eq!(s.failures(), 0, "unsupported is not a failure");
}

#[cfg(unix)]
fn misbehaves(pack_dir_root: &Path, message: &str, native: bool) -> CallError {
    let pack = if native {
        native_pack(pack_dir_root)
    } else {
        sidecar_pack(pack_dir_root, Source::User)
    };
    call_once(
        &pack,
        Path::new(env!("CARGO_BIN_EXE_prism")),
        message,
        &json!({}),
        Duration::from_secs(2),
    )
    .unwrap_err()
}

#[cfg(unix)]
#[test]
fn a_sidecar_that_crashes_hangs_or_returns_garbage_is_contained() {
    let tmp = tempdir::make("packs-sidecar-bad");
    assert!(
        matches!(misbehaves(&tmp.join("a"), "crash", false), CallError::Crashed(m) if m.contains("exit code 3"))
    );
    let started = std::time::Instant::now();
    assert_eq!(
        misbehaves(&tmp.join("b"), "hang", false),
        CallError::Timeout(2)
    );
    assert!(started.elapsed() < Duration::from_secs(20));
    assert!(matches!(
        misbehaves(&tmp.join("c"), "garbage", false),
        CallError::Garbage(_)
    ));
}

#[cfg(unix)]
#[test]
fn three_failures_in_a_run_switch_the_pack_to_defaults_with_one_card() {
    let tmp = tempdir::make("packs-three");
    let pack = sidecar_pack(&tmp.join("p"), Source::User);
    approve(&pack, &tmp);
    let mut s = session(pack, &tmp);
    assert!(matches!(
        s.call("crash", &json!({})),
        Err(UseDefault::Failed(_))
    ));
    assert!(s.take_cards().is_empty());
    assert!(matches!(
        s.call("garbage", &json!({})),
        Err(UseDefault::Failed(_))
    ));
    // A good call in between does not reset the count: it is three in the run.
    assert!(s.call("describe", &json!({})).is_ok());
    assert!(!s.disabled());
    assert!(matches!(
        s.call("crash", &json!({})),
        Err(UseDefault::Failed(_))
    ));
    assert!(s.disabled());
    let cards = s.take_cards();
    assert_eq!(cards.len(), 1);
    assert!(matches!(&cards[0], Card::Failures { failures: 3, pack, .. } if pack == "example"));
    // From now on nothing is started.
    assert_eq!(s.call("describe", &json!({})), Err(UseDefault::Disabled));
    assert!(s.take_cards().is_empty(), "the card is raised once");
}

#[cfg(unix)]
#[test]
fn a_hanging_pack_is_stopped_by_the_session_timeout() {
    let tmp = tempdir::make("packs-hang");
    let pack = sidecar_pack(&tmp.join("p"), Source::User);
    approve(&pack, &tmp);
    let mut s = session(pack, &tmp).with_timeout(Duration::from_secs(1));
    let started = std::time::Instant::now();
    let got = s.call("hang", &json!({}));
    assert!(
        matches!(&got, Err(UseDefault::Failed(m)) if m.contains("within 1s")),
        "{got:?}"
    );
    assert!(started.elapsed() < Duration::from_secs(20));
}

#[cfg(unix)]
#[test]
fn an_incompatible_protocol_is_a_failure_not_a_crash() {
    let tmp = tempdir::make("packs-proto");
    let dir = tmp.join("p/example");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("pack.toml"),
        "id = \"example\"\nversion = \"9\"\nsidecar = [\"sh\", \"pack.sh\"]\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("pack.sh"),
        "#!/bin/sh\ncat >/dev/null\nprintf '%s' '{\"id\":\"example\",\"version\":\"9\",\"protocol_min\":5,\"protocol_max\":6}'\n",
    )
    .unwrap();
    let pack = packs::load_pack(&dir, Source::User).unwrap();
    approve(&pack, &tmp);
    let mut s = session(pack, &tmp);
    assert!(matches!(s.describe(), Err(UseDefault::Failed(m)) if m.contains("protocol")));
}

// ----- the native transport ------------------------------------------------------------------

#[cfg(unix)]
#[test]
fn a_native_pack_runs_through_the_host_process() {
    let tmp = tempdir::make("packs-native");
    let pack = native_pack(&tmp.join("p"));
    approve(&pack, &tmp);
    let mut s = session(pack, &tmp);
    let d = s.describe().unwrap();
    assert_eq!(d.summary, "An example pack (native).");
    assert_eq!(
        s.call("detect", &json!({"root": "x"})).unwrap()["score"],
        90
    );
    assert_eq!(
        s.call("run", &json!({"tool": "t"})).unwrap(),
        json!({"tool": "t"})
    );
    assert_eq!(s.call("digest", &json!({})), Err(UseDefault::Unsupported));
}

#[cfg(unix)]
#[test]
fn a_native_pack_that_aborts_hangs_panics_or_returns_garbage_is_contained() {
    let tmp = tempdir::make("packs-native-bad");
    // abort() kills only the host process.
    assert!(matches!(
        misbehaves(&tmp.join("a"), "crash", true),
        CallError::Crashed(_)
    ));
    assert_eq!(
        misbehaves(&tmp.join("b"), "hang", true),
        CallError::Timeout(2)
    );
    // A panic is caught by the SDK and reported as an error reply.
    assert!(
        matches!(misbehaves(&tmp.join("c"), "panic", true), CallError::Reported(m) if m.contains("panicked"))
    );
    assert!(matches!(
        misbehaves(&tmp.join("d"), "garbage", true),
        CallError::Garbage(_)
    ));
}

#[cfg(unix)]
#[test]
fn the_host_refuses_a_library_that_is_not_a_pack() {
    let tmp = tempdir::make("packs-host-bad");
    let bogus = tmp.join("nothing.so");
    std::fs::write(&bogus, b"not a library").unwrap();
    let pack = Pack {
        id: "x".into(),
        version: "1".into(),
        dir: tmp.clone(),
        source: Source::User,
        transport: Transport::Native(bogus),
        timeout_secs: 5,
    };
    let got = call_once(
        &pack,
        Path::new(env!("CARGO_BIN_EXE_prism")),
        "describe",
        &json!({}),
        Duration::from_secs(5),
    );
    assert!(matches!(got, Err(CallError::Crashed(m)) if m.contains("pack-host")));
}

// ----- replies and cards ---------------------------------------------------------------------

#[test]
fn replies_are_parsed_strictly() {
    assert_eq!(
        packs::parse_reply(r#"{"unsupported":true}"#),
        Ok(Reply::Unsupported)
    );
    assert!(matches!(
        packs::parse_reply(r#"{"a":1}"#),
        Ok(Reply::Value(_))
    ));
    assert!(
        matches!(packs::parse_reply(r#"{"error":"bad"}"#), Err(CallError::Reported(m)) if m == "bad")
    );
    for garbage in ["", "nope", "[1]", "42", "\u{fffd}\u{fffd}", "{\"a\":"] {
        assert!(
            matches!(packs::parse_reply(garbage), Err(CallError::Garbage(_))),
            "{garbage:?}"
        );
    }
}

#[test]
fn cards_use_the_markdown_prompt_and_land_on_the_board() {
    let tmp = tempdir::make("packs-cards");
    let approval = Card::Approval {
        pack: "sv".into(),
        version: "0.1.0".into(),
        dir: "/x/packs/sv".into(),
        hash: "abc".into(),
        changed: true,
    };
    let text = packs::card_text(&tmp, &approval);
    assert!(
        text.contains("'sv'")
            && text.contains("changed since you approved")
            && text.contains("prism pack approve sv"),
        "{text}"
    );
    let mut fresh = approval.clone();
    if let Card::Approval { changed, .. } = &mut fresh {
        *changed = false;
    }
    assert!(packs::card_text(&tmp, &fresh).contains("has not been approved yet"));
    let failing = Card::Failures {
        pack: "sv".into(),
        failures: 3,
        reason: "boom".into(),
    };
    let text = packs::card_text(&tmp, &failing);
    assert!(
        text.contains("failed 3 times") && text.contains("boom") && !text.contains("approve"),
        "{text}"
    );
    packs::post_card(&tmp, &failing).unwrap();
    let board = prism_core::board::read_board(&tmp).unwrap();
    assert!(board
        .iter()
        .any(|e| e.subject == "pack:sv" && e.meta_str("request_kind") == Some("pack_failing")));
}
