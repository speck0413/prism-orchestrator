//! Scopes in the data model and the CLI: the file format and its validation, tier resolution, the
//! scope tag on plans (back-compatible), the on/off filter, the merge lint and `prism scope`.

#[path = "support/big_repo.rs"]
mod big_repo;

use big_repo::{git, TempDir};
use prism_core::cli::run_cli;
use prism_core::increment::{merge_increment_scoped, IncrementError, IncrementPatch};
use prism_core::scope::{self, CheckoutMode, Scope, Tier};
use prism_core::{Ticket, TicketDag};
use std::collections::HashSet;
use std::path::Path;

fn scope(id: &str, change: &[&str]) -> Scope {
    Scope::new(id, change.iter().map(|s| s.to_string()).collect())
}

#[test]
fn validation_refuses_bad_scopes_with_plain_messages() {
    let tree = |p: &str| p.starts_with("drivers") || p.starts_with("include");
    let exists: &dyn Fn(&str) -> bool = &tree;
    let table: Vec<(Scope, &str)> = vec![
        (scope("usb-serial", &[]), "at least one path"),
        (scope("Bad_Id", &["drivers/usb"]), "not a usable scope id"),
        (scope("", &["drivers/usb"]), "not a usable scope id"),
        (scope("-x", &["drivers/usb"]), "not a usable scope id"),
        (scope("ok", &["../etc"]), "no `..`"),
        (scope("ok", &["/abs"]), "relative to the repository"),
        (scope("ok", &["drivers/*.c"]), "wildcards"),
        (
            scope("ok", &["fs/ext4"]),
            "not in the repository's current tree",
        ),
        (
            {
                let mut s = scope("ok", &["drivers/usb"]);
                s.read = vec!["drivers/usb".into()];
                s
            },
            "both change and read",
        ),
        (
            {
                let mut s = scope("ok", &["drivers/usb"]);
                s.build = vec!["include".into()];
                s.read = vec!["include".into()];
                s
            },
            "both read and build",
        ),
        (
            {
                let mut s = scope("ok", &["drivers/usb"]);
                s.build_files = vec!["a/Kconfig".into()];
                s
            },
            "file name pattern",
        ),
    ];
    for (s, needle) in table {
        let err = s.normalized().validate(Some(exists)).expect_err(needle);
        assert!(err.contains(needle), "{needle:?} not in {err:?}");
    }
    // Nested entries in different tiers are fine, and `/**` and trailing slashes are accepted.
    let mut ok = scope("ok", &["drivers/usb/**"]);
    ok.read = vec!["drivers/usb/core/".into()];
    ok.build_files = vec!["Kconfig*".into()];
    ok.normalized().validate(Some(exists)).unwrap();
}

#[test]
fn tiers_resolve_to_the_most_specific_entry() {
    let mut s = scope("usb", &["drivers/usb"]);
    s.read = vec!["drivers/usb/core".into(), "include/linux/usb".into()];
    s.build = vec!["scripts".into()];
    s.build_files = vec!["Kconfig*".into()];
    let s = s.normalized();
    assert_eq!(s.tier_of("drivers/usb/serial/a.c"), Some(Tier::Change));
    assert_eq!(s.tier_of("drivers/usb/core/hub.c"), Some(Tier::Read));
    assert_eq!(s.tier_of("include/linux/usb/serial.h"), Some(Tier::Read));
    assert_eq!(s.tier_of("scripts/check.py"), Some(Tier::Build));
    assert_eq!(s.tier_of("fs/ext4/Kconfig"), Some(Tier::Build));
    assert_eq!(s.tier_of("fs/ext4/inode.c"), None);
    assert_eq!(s.tier_of("Makefile"), Some(Tier::Read));
    assert!(s.may_change("drivers/usb/serial/new.c"));
    assert!(!s.may_change("drivers/usb/core/hub.c"));
}

#[test]
fn a_scope_file_round_trips() {
    let tmp = TempDir::new("scope-rt");
    let mut s = scope("usb-serial", &["drivers/usb/serial"]);
    s.name = "USB serial drivers".into();
    s.description = "Adapters that show up as serial ports.".into();
    s.read = vec!["include/linux/usb".into()];
    s.build = vec!["scripts".into()];
    s.build_files = vec!["Kconfig*".into()];
    s.checkout = Some(CheckoutMode::Sparse);
    s.checks.setup = vec!["make defconfig".into()];
    s.checks.ticket = vec!["make M=drivers/usb/serial".into()];
    s.checks.milestone = vec!["make M=drivers/usb/serial W=1".into()];
    scope::save(tmp.path(), &s).unwrap();
    assert_eq!(scope::load(tmp.path(), "usb-serial").unwrap(), s);
    // A file whose id differs from its name is refused.
    std::fs::write(
        scope::scope_path(tmp.path(), "other"),
        "id = \"usb-serial\"\nchange = [\"a\"]\n",
    )
    .unwrap();
    assert!(scope::load(tmp.path(), "other")
        .unwrap_err()
        .contains("must match"));
}

#[test]
fn a_plan_without_scopes_loads_and_saves_byte_identical() {
    let tmp = TempDir::new("plan-compat");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/plan-without-scopes.json");
    let original = std::fs::read_to_string(&fixture).unwrap();
    let dag = TicketDag::load_from_file(&fixture).unwrap();
    assert!(dag.tickets.iter().all(|t| t.scope.is_none()));
    assert!(dag.milestones.iter().all(|m| m.scope.is_none()));
    let out = tmp.path().join("plan.json");
    dag.save_to_file(&out).unwrap();
    assert_eq!(std::fs::read_to_string(&out).unwrap(), original);
    assert!(!original.contains("\"scope\""));
}

fn ticket(id: &str, owned: &[&str]) -> Ticket {
    serde_json::from_value(serde_json::json!({
        "id": id, "title": id, "description": "d", "status": "queued",
        "depends_on": [], "layers_impacted": ["Core", "CLI"],
        "implementation_state": "implement", "milestone_id": null, "worktree_branch": null,
        "model_assignment": { "model": "fast", "rationale": "r" },
        "acceptance_criteria": ["works"], "owned_paths": owned,
    }))
    .unwrap()
}

fn base_dag() -> TicketDag {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/plan-without-scopes.json");
    TicketDag::load_from_file(fixture).unwrap()
}

#[test]
fn a_scope_that_is_off_keeps_its_queued_tickets_from_being_ready() {
    let mut dag = base_dag();
    dag.tickets[0].status = prism_core::TicketStatus::Verified;
    assert_eq!(dag.ready_tickets().len(), 1);
    dag.tickets[1].scope = Some("usb-serial".into());
    let off: HashSet<String> = ["usb-serial".to_string()].into();
    assert!(dag.ready_tickets_except(&off).is_empty());
    assert_eq!(dag.ready_tickets_except(&HashSet::new()).len(), 1);
}

#[test]
fn merging_a_scoped_increment_tags_it_and_lints_owned_paths() {
    let dag = base_dag();
    let mut usb = scope("usb-serial", &["drivers/usb/serial"]);
    usb.checks.ticket = vec!["make M=drivers/usb/serial".into()];
    let usb = usb.normalized();
    let patch = |owned: &[&str]| IncrementPatch {
        milestone_label: "USB".into(),
        scope: Some("usb-serial".into()),
        tickets: vec![ticket("A", owned)],
        ..IncrementPatch::default()
    };

    let merged = merge_increment_scoped(
        &dag,
        &patch(&["drivers/usb/serial/new.c"]),
        std::slice::from_ref(&usb),
    )
    .unwrap();
    let m = merged.milestones.last().unwrap();
    assert_eq!(m.scope.as_deref(), Some("usb-serial"));
    let t = merged.tickets.last().unwrap();
    assert_eq!(t.scope.as_deref(), Some("usb-serial"));
    assert_eq!(
        t.gate_commands,
        vec!["make M=drivers/usb/serial".to_string()]
    );
    assert_eq!(scope::milestones_of(&merged, "usb-serial").len(), 1);
    assert_eq!(scope::unfinished_tickets(&merged, "usb-serial").len(), 1);

    let err = merge_increment_scoped(
        &dag,
        &patch(&["fs/ext4/inode.c"]),
        std::slice::from_ref(&usb),
    )
    .unwrap_err();
    assert!(matches!(err, IncrementError::Lint(_)), "{err:?}");
    assert!(err.to_string().contains("outside"), "{err}");

    let err = merge_increment_scoped(&dag, &patch(&["x"]), &[scope("other", &["a"])]).unwrap_err();
    assert_eq!(err, IncrementError::UnknownScope("usb-serial".into()));
}

fn repo_with_files() -> TempDir {
    let tmp = TempDir::new("scope-cli");
    let dir = tmp.path();
    git(dir, &["init", "-q", "-b", "main"]);
    git(dir, &["config", "user.name", "T"]);
    git(dir, &["config", "user.email", "t@example.invalid"]);
    std::fs::create_dir_all(dir.join("drivers/usb/serial")).unwrap();
    std::fs::create_dir_all(dir.join("include/linux/usb")).unwrap();
    std::fs::write(dir.join("drivers/usb/serial/a.c"), "int a;\n").unwrap();
    std::fs::write(dir.join("include/linux/usb/serial.h"), "\n").unwrap();
    git(dir, &["add", "."]);
    git(dir, &["commit", "-q", "-m", "init"]);
    tmp
}

fn cli(dir: &Path, args: &[&str]) -> Result<String, String> {
    run_cli(args.iter().copied(), dir).map_err(|e| e.to_string())
}

#[test]
fn prism_scope_round_trips_in_a_repository() {
    let tmp = repo_with_files();
    let dir = tmp.path();
    assert!(cli(dir, &["scope", "list"])
        .unwrap()
        .contains("No scopes yet"));

    let out = cli(
        dir,
        &[
            "scope",
            "new",
            "usb-serial",
            "--name",
            "USB serial",
            "--change",
            "drivers/usb/serial",
            "--read",
            "include/linux/usb",
            "--check",
            "make x",
            "--milestone-check",
            "make y",
        ],
    )
    .unwrap();
    assert!(out.contains("saved"), "{out}");
    // Committed with PRISM's files.
    assert!(git(dir, &["log", "--format=%s", "-1"]).contains("scope: add usb-serial"));
    assert!(git(dir, &["status", "--porcelain"]).trim().is_empty());

    let json: serde_json::Value =
        serde_json::from_str(&cli(dir, &["scope", "list", "--json"]).unwrap()).unwrap();
    assert_eq!(json["scopes"][0]["id"], "usb-serial");
    assert_eq!(json["scopes"][0]["enabled"], true);
    assert_eq!(json["scopes"][0]["change"][0], "drivers/usb/serial");

    // Refusals are plain.
    let e = cli(
        dir,
        &[
            "scope",
            "new",
            "usb-serial",
            "--change",
            "drivers/usb/serial",
        ],
    )
    .unwrap_err();
    assert!(e.contains("already exists"), "{e}");
    let e = cli(
        dir,
        &["scope", "new", "x", "--name", "X", "--change", "fs/nothing"],
    )
    .unwrap_err();
    assert!(e.contains("not in the repository's current tree"), "{e}");
    let e = cli(dir, &["scope", "new", "Bad Id", "--change", "drivers"]).unwrap_err();
    assert!(e.contains("not a usable scope id"), "{e}");

    cli(dir, &["scope", "off", "usb-serial"]).unwrap();
    assert!(!scope::load(dir, "usb-serial").unwrap().enabled);
    assert!(scope::disabled_ids(dir).contains("usb-serial"));
    cli(dir, &["scope", "on", "usb-serial"]).unwrap();
    assert!(scope::disabled_ids(dir).is_empty());

    cli(
        dir,
        &[
            "scope",
            "edit",
            "usb-serial",
            "--full",
            "--description",
            "d",
        ],
    )
    .unwrap();
    let shown = cli(dir, &["scope", "show", "usb-serial"]).unwrap();
    assert!(shown.contains("Ticket folders: full"), "{shown}");
    assert!(shown.contains("Ticket checks: make x"), "{shown}");

    cli(dir, &["scope", "remove", "usb-serial"]).unwrap();
    assert!(cli(dir, &["scope", "list"])
        .unwrap()
        .contains("No scopes yet"));
    assert!(git(dir, &["status", "--porcelain"]).trim().is_empty());
}

#[test]
fn removing_a_scope_with_unfinished_tickets_is_refused() {
    let tmp = repo_with_files();
    let dir = tmp.path();
    cli(
        dir,
        &["scope", "new", "u", "--change", "drivers/usb/serial"],
    )
    .unwrap();
    let mut dag = base_dag();
    dag.tickets[1].scope = Some("u".into());
    std::fs::create_dir_all(dir.join(".prism")).unwrap();
    dag.save_to_file(dir.join(".prism/tickets-dag.json"))
        .unwrap();
    let e = cli(dir, &["scope", "remove", "u"]).unwrap_err();
    assert!(e.contains("unfinished"), "{e}");
    cli(dir, &["scope", "off", "u"]).unwrap();
}

#[test]
fn the_tree_loads_one_level_and_suggestions_match_folder_names() {
    let tmp = repo_with_files();
    let dir = tmp.path();
    let top = prism_core::scope_app::tree(dir, "").unwrap();
    let names: Vec<(&str, bool, usize)> = top
        .iter()
        .map(|n| (n.path.as_str(), n.is_dir, n.files))
        .collect();
    assert_eq!(names, vec![("drivers", true, 1), ("include", true, 1)]);
    let sub = prism_core::scope_app::tree(dir, "drivers/usb").unwrap();
    assert_eq!(sub[0].path, "drivers/usb/serial");
    assert!(prism_core::scope_app::tree(dir, "nope").is_err());

    let found = prism_core::scope_app::suggest(dir, "the USB serial drivers").unwrap();
    assert_eq!(found[0].path, "drivers/usb/serial");
    assert_eq!(found[0].tier, "change");
    assert!(found[0].reason.contains("serial"), "{:?}", found[0]);
    assert!(prism_core::scope_app::suggest(dir, "zzz qqq")
        .unwrap()
        .is_empty());

    let out = cli(dir, &["scope", "tree", "--json"]).unwrap();
    assert!(out.contains("\"drivers\""), "{out}");
    let out = cli(dir, &["scope", "suggest", "usb serial"]).unwrap();
    assert!(
        out.contains("drivers/usb/serial") && out.contains("No AI was used"),
        "{out}"
    );
}

#[test]
fn saving_through_the_app_path_refuses_a_taken_id_and_a_missing_folder() {
    let tmp = repo_with_files();
    let dir = tmp.path();
    let mut s = scope("usb-serial", &["drivers/usb/serial"]);
    s.name = "USB serial".into();
    prism_core::scope_app::save(dir, s.clone(), true).unwrap();
    let again = prism_core::scope_app::save(dir, s, true).unwrap_err();
    assert!(again.contains("already exists"), "{again}");
    let bad = prism_core::scope_app::save(dir, scope("other", &["fs/ext4"]), true).unwrap_err();
    assert!(bad.contains("not in the repository"), "{bad}");
    let (views, problems) = prism_core::scope_app::list_views(dir);
    assert!(problems.is_empty());
    assert_eq!(views.len(), 1);
    assert_eq!(views[0].display_name, "USB serial");
}

#[test]
fn an_imported_plan_carries_the_scope_and_its_checks() {
    let tmp = repo_with_files();
    let dir = tmp.path();
    let mut s = scope("usb-serial", &["drivers/usb/serial"]);
    s.checks.ticket = vec!["make M=drivers/usb/serial".into()];
    prism_core::scope_app::save(dir, s, true).unwrap();
    let mut dag = base_dag();
    prism_core::import::tag_plan_with_scope(&mut dag, dir, "usb-serial").unwrap();
    assert!(dag
        .tickets
        .iter()
        .all(|t| t.scope.as_deref() == Some("usb-serial")
            && t.gate_commands == vec!["make M=drivers/usb/serial".to_string()]));
    assert!(prism_core::import::tag_plan_with_scope(&mut dag, dir, "nope").is_err());
}
