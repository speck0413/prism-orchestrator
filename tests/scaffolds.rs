//! Factory scaffolds as data: every one parses, renders with sample parameters (including three
//! areas), keeps its declared layout, and nothing is left unfilled. The ignored test generates
//! each scaffold for real and runs its gate commands (network needed).

use prism_core::scaffold::{self, Origin, ParamValue, Registry, Scaffold};
use prism_core::{CommandExecutionLog, CommandRunner, ShellCommandRunner};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const IDS: &[&str] = &[
    "prism-pack-native",
    "prism-pack-sidecar",
    "python-cli",
    "python-library",
    "rust-cli",
    "rust-library",
    "rust-tauri-app",
    "rust-tui",
    "typescript-web-app",
];

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = tempdir::registered(format!(
        "prism-sc-{tag}-{}-{nanos}-{}",
        std::process::id(),
        tempdir::seq()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn params(areas: &[&str]) -> BTreeMap<String, serde_json::Value> {
    let mut given = BTreeMap::new();
    given.insert("project_name".into(), "Acme Notes".into());
    given.insert("areas".into(), serde_json::Value::from(areas.to_vec()));
    given
}

/// Parameters a scaffold declares, taken from the sample values.
fn sample(scaffold: &Scaffold, areas: &[&str]) -> scaffold::Resolved {
    let mut given = params(areas);
    given.retain(|k, _| scaffold.spec.parameters.iter().any(|p| &p.name == k));
    scaffold::resolve_params(&scaffold.spec, &given).expect("sample parameters are valid")
}

fn factory() -> Registry {
    let registry = scaffold::factory_registry();
    assert!(registry.problems.is_empty(), "{:?}", registry.problems);
    registry
}

#[test]
fn every_factory_scaffold_parses() {
    let registry = factory();
    assert_eq!(registry.ids(), IDS);
    for s in &registry.scaffolds {
        assert_eq!(s.origin, Origin::Factory);
        assert!(!s.spec.languages.is_empty(), "{}", s.spec.id);
        assert!(!s.spec.project_types.is_empty(), "{}", s.spec.id);
        assert!(!s.spec.gate_commands.is_empty(), "{}", s.spec.id);
        assert!(!s.spec.prerequisites.is_empty(), "{}", s.spec.id);
        assert!(s.spec.launch.is_some(), "{}", s.spec.id);
        assert!(!s.guide.trim().is_empty(), "{}", s.spec.id);
        assert!(!s.files.is_empty(), "{}", s.spec.id);
        // No empty file: an empty file would count as missing and be rewritten.
        assert!(s.files.iter().all(|f| !f.bytes.is_empty()), "{}", s.spec.id);
    }
}

#[test]
fn templates_render_with_three_areas_and_leave_no_placeholder() {
    for s in &factory().scaffolds {
        let resolved = sample(s, &["Search", "Notes list", "Say \"hi\""]);
        let files =
            scaffold::render_files(s, &resolved).unwrap_or_else(|e| panic!("{}: {e}", s.spec.id));
        let defaults =
            scaffold::plan_defaults(s, &resolved).unwrap_or_else(|e| panic!("{}: {e}", s.spec.id));
        scaffold::render_guide(s, &resolved).unwrap_or_else(|e| panic!("{}: {e}", s.spec.id));
        for file in &files {
            // Kit files are copied as they are: their examples may hold `{{`.
            if let Some(text) = std::str::from_utf8(&file.bytes)
                .ok()
                .filter(|_| !file.verbatim)
            {
                assert!(
                    !text.contains("{{"),
                    "{}: {} still holds a placeholder",
                    s.spec.id,
                    file.path
                );
            }
            assert!(!file.path.contains("{{"), "{}: {}", s.spec.id, file.path);
        }
        // Per-area files exist once per area.
        if s.spec.parameters.iter().any(|p| p.name == "areas") {
            let per_area = files.iter().filter(|f| f.per_area).count();
            assert!(
                per_area > 0 && per_area % 3 == 0,
                "{}: {per_area}",
                s.spec.id
            );
        }
        assert!(defaults
            .conventions
            .source_roots
            .iter()
            .all(|r| !r.contains("{{")));
    }
}

#[test]
fn declared_source_roots_and_shared_files_exist_in_the_output() {
    for s in &factory().scaffolds {
        let resolved = sample(s, &["Search", "Notes list", "Type"]);
        let files = scaffold::render_files(s, &resolved).unwrap();
        let paths: BTreeSet<String> = files.iter().map(|f| f.path.clone()).collect();
        let defaults = scaffold::plan_defaults(s, &resolved).unwrap();
        let c = &defaults.conventions;
        for root in &c.source_roots {
            let prefix = format!("{}/", root.trim_end_matches('/'));
            assert!(
                paths.iter().any(|p| p.starts_with(&prefix)),
                "{}: source root `{root}` holds nothing",
                s.spec.id
            );
        }
        for file in c.shared_files.iter().chain(&c.entry_points) {
            assert!(
                paths.contains(file),
                "{}: `{file}` is declared but not generated",
                s.spec.id
            );
        }
        for point in &c.registration_points {
            assert!(
                c.shared_files.contains(point),
                "{}: registration point `{point}` is not a shared file",
                s.spec.id
            );
        }
        let per_area: Vec<&str> = files
            .iter()
            .filter(|f| f.per_area)
            .map(|f| f.path.as_str())
            .collect();
        for shared in &c.shared_files {
            assert!(
                !per_area.contains(&shared.as_str()),
                "{}: shared file `{shared}` is per area",
                s.spec.id
            );
        }
    }
}

/// Files whose content depends on the areas are exactly the declared shared files: a new area
/// changes nothing else, so feature slices never collide.
#[test]
fn only_declared_registration_points_depend_on_the_areas() {
    for s in &factory().scaffolds {
        if !s.spec.parameters.iter().any(|p| p.name == "areas") {
            continue;
        }
        let one = scaffold::render_files(s, &sample(s, &["Search"])).unwrap();
        let three_resolved = sample(s, &["Search", "Notes list", "Type"]);
        let three = scaffold::render_files(s, &three_resolved).unwrap();
        let defaults = scaffold::plan_defaults(s, &three_resolved).unwrap();
        let one: BTreeMap<&str, &Vec<u8>> = one
            .iter()
            .filter(|f| !f.per_area)
            .map(|f| (f.path.as_str(), &f.bytes))
            .collect();
        for file in three.iter().filter(|f| !f.per_area) {
            let Some(before) = one.get(file.path.as_str()) else {
                panic!("{}: `{}` exists only with more areas", s.spec.id, file.path);
            };
            if **before != file.bytes {
                assert!(
                    defaults
                        .conventions
                        .registration_points
                        .contains(&file.path),
                    "{}: `{}` changes with the areas but is not a registration point",
                    s.spec.id,
                    file.path
                );
            }
        }
    }
}

#[test]
fn parameters_are_validated_against_their_declared_types() {
    let registry = factory();
    let tui = registry.get("rust-tui").unwrap();
    let spec = &tui.spec;
    let mut given = params(&["Search"]);
    assert!(scaffold::resolve_params(spec, &given).is_ok());

    given.remove("project_name");
    let err = scaffold::resolve_params(spec, &given).unwrap_err();
    assert!(err
        .iter()
        .any(|e| e.contains("project_name") && e.contains("required")));

    let mut given = params(&[]);
    let err = scaffold::resolve_params(spec, &given).unwrap_err();
    assert!(
        err.iter()
            .any(|e| e.contains("areas") && e.contains("at least 1")),
        "{err:?}"
    );

    given.insert("areas".into(), serde_json::json!(["Search", "search!"]));
    let err = scaffold::resolve_params(spec, &given).unwrap_err();
    assert!(err.iter().any(|e| e.contains("same thing")), "{err:?}");

    given.insert("areas".into(), serde_json::json!("Search, Notes"));
    let ok = scaffold::resolve_params(spec, &given).unwrap();
    assert_eq!(ok.list("areas"), vec!["Search", "Notes"]);

    given.insert("areas".into(), serde_json::json!(7));
    assert!(scaffold::resolve_params(spec, &given).is_err());

    let mut given = params(&["Search"]);
    given.insert("surprise".into(), "x".into());
    let err = scaffold::resolve_params(spec, &given).unwrap_err();
    assert!(err
        .iter()
        .any(|e| e.contains("unknown parameter `surprise`")));

    let mut given = params(&["Search"]);
    given.insert("project_name".into(), "two\nlines".into());
    assert!(scaffold::resolve_params(spec, &given).is_err());
}

fn toy_scaffold(toml: &str, files: &[(&str, &str)]) -> Scaffold {
    scaffold::parse_scaffold(
        "toy",
        toml,
        "guide".into(),
        files
            .iter()
            .map(|(p, c)| scaffold::ScaffoldFile {
                path: p.to_string(),
                bytes: c.as_bytes().to_vec(),
                verbatim: false,
            })
            .collect(),
        Origin::Workspace,
    )
    .unwrap()
}

const TOY: &str = r#"
id = "toy"
name = "Toy"
description = "A toy."
commands = ["gen {{flavour}}"]
post_commands = ["lock {{project_slug}}"]

[[parameters]]
name = "project_name"
type = "string"

[[parameters]]
name = "flavour"
type = "identifier"
default = "plain"
"#;

#[derive(Default)]
struct Recorder {
    root: Mutex<Option<PathBuf>>,
    seen: Mutex<Vec<(String, bool)>>,
}

impl CommandRunner for Recorder {
    fn run_command(&self, command: &str, dir: &Path) -> CommandExecutionLog {
        // Whether the template file already exists when this command runs.
        let exists = dir.join("out.txt").exists();
        *self.root.lock().unwrap() = Some(dir.to_path_buf());
        self.seen
            .lock()
            .unwrap()
            .push((command.to_string(), exists));
        CommandExecutionLog {
            timed_out_after_secs: None,
            log_file: None,
            tool_logs: Vec::new(),
            command: command.into(),
            exit_code: Some(0),
            success: true,
            stdout: String::new(),
            stderr: String::new(),
        }
    }
}

#[test]
fn commands_run_before_the_files_and_post_commands_after() {
    let s = toy_scaffold(
        TOY,
        &[(
            "out.txt",
            "{{project_name}} / {{project_slug}} / {{flavour}}",
        )],
    );
    let resolved = scaffold::resolve_params(
        &s.spec,
        &params(&[])
            .into_iter()
            .filter(|(k, _)| k == "project_name")
            .collect(),
    )
    .unwrap();
    let dir = temp_dir("toy");
    let runner = Recorder::default();
    let report = scaffold::apply(&s, &resolved, &dir, &runner).unwrap();
    assert_eq!(
        *runner.seen.lock().unwrap(),
        vec![
            ("gen plain".to_string(), false),
            ("lock acme-notes".to_string(), true)
        ]
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("out.txt")).unwrap(),
        "Acme Notes / acme-notes / plain"
    );
    assert_eq!(report.hash, scaffold::content_hash(&s, &resolved));
    // The hash follows the parameters.
    let mut other = params(&[]);
    other.retain(|k, _| k == "project_name");
    other.insert("project_name".into(), "Other".into());
    let other = scaffold::resolve_params(&s.spec, &other).unwrap();
    assert_ne!(report.hash, scaffold::content_hash(&s, &other));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn free_text_never_reaches_a_command() {
    let toml = TOY.replace("gen {{flavour}}", "gen {{project_name}}");
    let s = toy_scaffold(&toml, &[("out.txt", "x")]);
    let mut given = BTreeMap::new();
    given.insert("project_name".to_string(), serde_json::json!("a; rm -rf /"));
    let resolved = scaffold::resolve_params(&s.spec, &given).unwrap();
    let err = scaffold::apply(&s, &resolved, &temp_dir("inject"), &Recorder::default());
    assert!(
        err.unwrap_err().to_string().contains("unknown placeholder"),
        "free text in a command must be refused"
    );
}

#[test]
fn a_template_with_an_unknown_placeholder_touches_nothing() {
    let s = toy_scaffold(TOY, &[("out.txt", "{{nope}}")]);
    let mut given = BTreeMap::new();
    given.insert("project_name".to_string(), serde_json::json!("X"));
    let resolved = scaffold::resolve_params(&s.spec, &given).unwrap();
    let dir = temp_dir("unknown");
    let runner = Recorder::default();
    let err = scaffold::apply(&s, &resolved, &dir, &runner).unwrap_err();
    assert!(err.to_string().contains("nope"), "{err}");
    assert!(runner.seen.lock().unwrap().is_empty());
    assert!(!dir.join("out.txt").exists());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_workspace_folder_wins_and_factory_files_are_populated_and_restored() {
    let root = temp_dir("registry");
    // No folders yet: the compiled scaffolds are used.
    assert_eq!(scaffold::registry(&root).scaffolds.len(), IDS.len());
    assert_eq!(scaffold::status(&root, "rust-cli"), "factory");

    // Populating writes nothing into the project.
    assert!(scaffold::ensure_files(&root).is_empty());
    assert!(!root.join(".prism/scaffolds").exists());
    // A copy made for editing counts as untouched until edited; an untouched copy is removed.
    scaffold::materialize(&root, "rust-cli").unwrap();
    assert_eq!(scaffold::status(&root, "rust-cli"), "default");
    assert!(scaffold::ensure_files(&root).is_empty());
    assert!(
        !root.join(".prism/scaffolds").exists(),
        "untouched copy pruned"
    );
    assert_eq!(scaffold::status(&root, "rust-cli"), "factory");
    scaffold::materialize(&root, "rust-cli").unwrap();

    // An edit is the workspace's own and is never replaced by populating.
    let toml = root.join(".prism/scaffolds/rust-cli/scaffold.toml");
    let edited = std::fs::read_to_string(&toml)
        .unwrap()
        .replace("A Rust binary", "My Rust binary");
    std::fs::write(&toml, &edited).unwrap();
    scaffold::ensure_files(&root);
    assert_eq!(std::fs::read_to_string(&toml).unwrap(), edited);
    let registry = scaffold::registry(&root);
    let rust_cli = registry.get("rust-cli").unwrap();
    assert!(rust_cli.spec.description.starts_with("My Rust binary"));
    assert_eq!(rust_cli.origin, Origin::Workspace);
    assert_eq!(scaffold::status(&root, "rust-cli"), "modified");

    // In a kept folder a deleted file comes back; restore gives the folder back to the binary.
    std::fs::remove_file(root.join(".prism/scaffolds/rust-cli/guide.md")).unwrap();
    assert_eq!(scaffold::ensure_files(&root).len(), 1);
    assert!(scaffold::restore(&root, "rust-cli").unwrap());
    assert_eq!(scaffold::status(&root, "rust-cli"), "factory");
    assert!(!scaffold::restore(&root, "my-own").unwrap());

    // A user's own folder is listed as custom and can be broken without hiding the others.
    let own = root.join(".prism/scaffolds/my-own");
    std::fs::create_dir_all(&own).unwrap();
    std::fs::write(
        own.join("scaffold.toml"),
        "id = \"wrong\"\nname=\"x\"\ndescription=\"y\"\n",
    )
    .unwrap();
    let registry = scaffold::registry(&root);
    assert!(registry
        .problems
        .iter()
        .any(|(f, p)| f == "my-own" && p.contains("must match")));
    assert_eq!(registry.scaffolds.len(), IDS.len());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn cli_lists_shows_and_applies_a_scaffold() {
    use prism_core::cli::run_cli;
    let root = temp_dir("cli");
    let list = run_cli(["scaffold", "list"], &root).unwrap();
    for id in IDS {
        assert!(list.contains(id), "{list}");
    }
    let shown = run_cli(["scaffold", "show", "python-library"], &root).unwrap();
    assert!(shown.contains("registration points"));
    assert!(run_cli(["scaffold", "show", "nope"], &root).is_err());
    let target = root.join("out");
    let applied = run_cli(
        [
            "scaffold",
            "apply",
            "python-library",
            "--dir",
            "out",
            "--param",
            "project_name=Demo App",
        ],
        &root,
    )
    .unwrap();
    assert!(applied.contains("applied"));
    assert!(target.join("demo_app/__init__.py").is_file());
    let err = run_cli(["scaffold", "apply", "python-library"], &root);
    assert!(err.is_err());
    let _ = std::fs::remove_dir_all(root);
}

/// A resolved value of each kind survives the JSON the plan stores.
#[test]
fn resolved_values_round_trip_through_json() {
    let registry = factory();
    let tui = registry.get("rust-tui").unwrap();
    let resolved = sample(tui, &["Search", "Notes"]);
    let json = resolved.to_json();
    assert_eq!(json["areas"], serde_json::json!(["Search", "Notes"]));
    let again = scaffold::resolve_params(&tui.spec, &json).unwrap();
    assert_eq!(again, resolved);
    assert!(matches!(again.values["project_name"], ParamValue::Text(_)));
}

/// The scaffolds carry the real-app checks as data, and the generated files honour them.
#[test]
fn app_scaffolds_declare_the_fake_backend_lint_and_the_tauri_scaffold_the_smoke() {
    let registry = factory();
    let tauri = registry.get("rust-tauri-app").unwrap();
    let c = &tauri.spec.conventions;
    assert_eq!(c.e2e_test_globs, vec!["e2e/app/**"]);
    for pattern in [
        "__TAURI_INTERNALS__",
        "mockIPC",
        "window.__TAURI__ =",
        "vi.mock('@tauri-apps",
        "fake backend",
    ] {
        assert!(
            c.e2e_forbidden_patterns.iter().any(|p| p == pattern),
            "{pattern}"
        );
    }
    assert!(c.app_smoke.contains("{screenshot}"));
    let web = registry.get("typescript-web-app").unwrap();
    assert!(!web.spec.conventions.e2e_forbidden_patterns.is_empty());
    assert!(!web.spec.conventions.e2e_test_globs.is_empty());

    // The generated app tests pass their own lint (the component harness may fake the backend),
    // and the shell sets the WebKitGTK renderer variable with its reason.
    let dir = temp_dir("lint-own");
    let resolved = sample(tauri, &["Search"]);
    for file in scaffold::render_files(tauri, &resolved).unwrap() {
        let dest = dir.join(&file.path);
        std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
        std::fs::write(dest, &file.bytes).unwrap();
    }
    let defaults = scaffold::plan_defaults(tauri, &resolved).unwrap();
    let findings = prism_core::real_app::lint_e2e_files(
        &dir,
        &defaults.conventions.e2e_test_globs,
        &defaults.conventions.e2e_forbidden_patterns,
    );
    assert!(findings.is_empty(), "{findings:?}");
    let main = std::fs::read_to_string(dir.join("src-tauri/src/main.rs")).unwrap();
    assert!(
        main.contains("WEBKIT_DISABLE_DMABUF_RENDERER") && main.contains("target_os = \"linux\"")
    );
    assert!(dir.join("scripts/app-smoke.sh").is_file());
    let _ = std::fs::remove_dir_all(dir);
}

/// Slow: generates each scaffold into a temp directory (network allowed: npm and cargo fetch
/// packages) and runs its gate commands. Run with
/// `cargo test --test scaffolds -- --ignored real_scaffolds`; narrow it with
/// `PRISM_SCAFFOLDS=rust-cli,python-cli`; `PRISM_SHELL=simple|workspace|data` picks the UI shell.
#[test]
#[ignore]
fn real_scaffolds_generate_and_pass_their_own_gates() {
    let only: Option<Vec<String>> = std::env::var("PRISM_SCAFFOLDS")
        .ok()
        .map(|v| v.split(',').map(|s| s.trim().to_string()).collect());
    let mut failures = Vec::new();
    for s in &factory().scaffolds {
        if only.as_ref().is_some_and(|o| !o.contains(&s.spec.id)) {
            continue;
        }
        // `PRISM_SHELL=workspace` generates the UI scaffolds with that shell (default: simple).
        let mut given = params(&["Search", "Notes list", "Type"]);
        if let Ok(shell) = std::env::var("PRISM_SHELL") {
            given.insert("shell".into(), shell.into());
        }
        given.retain(|k, _| s.spec.parameters.iter().any(|p| &p.name == k));
        let resolved =
            scaffold::resolve_params(&s.spec, &given).expect("sample parameters are valid");
        let dir = temp_dir(&format!("real-{}", s.spec.id));
        eprintln!("== {}: generating into {}", s.spec.id, dir.display());
        if let Err(e) = scaffold::apply(s, &resolved, &dir, &ShellCommandRunner) {
            failures.push(format!("{}: {e}", s.spec.id));
            continue;
        }
        let defaults = scaffold::plan_defaults(s, &resolved).unwrap();
        if !defaults.conventions.app_smoke.trim().is_empty() {
            // The real app, launched by its own smoke command, must give a non-blank picture.
            let setup_ok = defaults.setup_commands.iter().all(|command| {
                eprintln!("== {}: {command}", s.spec.id);
                ShellCommandRunner.run_command(command, &dir).success
            });
            let shot = dir.join(".prism/state/milestones/m1/app.png");
            let command = defaults
                .conventions
                .app_smoke
                .replace("{screenshot}", &shot.to_string_lossy());
            eprintln!("== {}: app_smoke: {command}", s.spec.id);
            let log = if setup_ok {
                ShellCommandRunner.run_command(&command, &dir)
            } else {
                failures.push(format!("{}: setup failed before app_smoke", s.spec.id));
                continue;
            };
            match prism_core::real_app::check_screenshot(&shot) {
                Ok(stats) if log.success => {
                    eprintln!("== {}: app_smoke OK: {}", s.spec.id, stats.describe())
                }
                other => failures.push(format!(
                    "{}: app_smoke failed ({other:?})\n{}\n{}",
                    s.spec.id, log.stdout, log.stderr
                )),
            }
        }
        for command in defaults
            .setup_commands
            .iter()
            .chain(&defaults.gate_commands)
        {
            eprintln!("== {}: {command}", s.spec.id);
            let log = ShellCommandRunner.run_command(command, &dir);
            if !log.success {
                failures.push(format!(
                    "{}: `{command}` failed\n{}\n{}",
                    s.spec.id, log.stdout, log.stderr
                ));
                break;
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

// ---------------------------------------------------------------------------------------------
// The UI kit in the two UI scaffolds
// ---------------------------------------------------------------------------------------------

const UI_IDS: &[&str] = &["typescript-web-app", "rust-tauri-app"];

fn kit(rel: &str) -> Vec<u8> {
    prism_core::design::compiled("prism", rel).unwrap_or_else(|| panic!("{rel} is not in the kit"))
}

fn write_config(root: &Path, design_section: &str) {
    std::fs::write(root.join("prism.config.toml"), design_section).unwrap();
}

#[test]
fn ui_scaffolds_ship_the_design_kit_and_gate_on_the_style_check() {
    let registry = factory();
    for id in UI_IDS {
        let s = registry.get(id).unwrap();
        let resolved = sample(s, &["Search", "Notes list", "Type"]);
        let files = scaffold::render_files(s, &resolved).unwrap();
        let get = |path: &str| {
            files
                .iter()
                .find(|f| f.path == path)
                .unwrap_or_else(|| panic!("{id}: {path} is not generated"))
        };
        assert_eq!(get("docs/ui-guide.md").bytes, kit("ui-guide.md"), "{id}");
        assert_eq!(
            get("docs/ui-guide-markdown.md").bytes,
            kit("ui-guide-markdown.md")
        );
        assert_eq!(
            get("ui/src/theme/tokens.css").bytes,
            kit("tokens.css"),
            "{id}"
        );
        assert_eq!(get("ui/src/theme/tokens.ts").bytes, kit("tokens.ts"));
        assert_eq!(get("ui/src/theme/base.css").bytes, kit("base.css"));
        assert_eq!(
            get("scripts/check-ui-style.mjs").bytes,
            kit("check-ui-style.mjs")
        );
        let defaults = scaffold::plan_defaults(s, &resolved).unwrap();
        assert_eq!(defaults.conventions.ui_guide, "docs/ui-guide.md", "{id}");
        let build = defaults
            .gate_commands
            .iter()
            .position(|c| c == "npm run build")
            .unwrap();
        assert_eq!(
            defaults.gate_commands[build + 1],
            "node scripts/check-ui-style.mjs",
            "{id}: the lint follows the build"
        );
        for path in ["index.html", "harness.html"] {
            let html = String::from_utf8(get(path).bytes.clone()).unwrap();
            assert!(
                html.contains("viewport-fit=cover") && html.contains("color-scheme"),
                "{id}: {path}"
            );
        }
        let main = String::from_utf8(get("ui/src/main.ts").bytes.clone()).unwrap();
        assert!(main.contains("./theme/tokens.css") && main.contains("initTheme"));
        let guide = scaffold::render_guide(s, &resolved).unwrap();
        assert!(guide.contains("docs/ui-guide.md") && guide.contains("check-ui-style"));
        // Both ship the starter shell and its `shell` parameter.
        assert!(s.spec.parameters.iter().any(|p| p.name == "shell"), "{id}");
        for path in ["ui/src/shell/shell.ts", "ui/src/app.config.ts"] {
            get(path);
        }
    }
}

#[test]
fn the_shell_parameter_is_rendered_into_a_typed_constant() {
    let registry = factory();
    let web = registry.get("typescript-web-app").unwrap();
    let mut given = params(&["Search"]);
    given.insert("shell".into(), "workspace".into());
    let resolved = scaffold::resolve_params(&web.spec, &given).unwrap();
    let files = scaffold::render_files(web, &resolved).unwrap();
    let config = files
        .iter()
        .find(|f| f.path == "ui/src/app.config.ts")
        .unwrap();
    let text = String::from_utf8(config.bytes.clone()).unwrap();
    assert!(text.contains("SHELL: ShellKind = 'workspace'"), "{text}");
    // The Tauri scaffold has the same parameter and constant.
    let tauri = registry.get("rust-tauri-app").unwrap();
    let resolved = scaffold::resolve_params(&tauri.spec, &given).unwrap();
    let files = scaffold::render_files(tauri, &resolved).unwrap();
    let config = files
        .iter()
        .find(|f| f.path == "ui/src/app.config.ts")
        .unwrap();
    let text = String::from_utf8(config.bytes.clone()).unwrap();
    assert!(text.contains("SHELL: ShellKind = 'workspace'"), "{text}");
    let conf = files
        .iter()
        .find(|f| f.path == "src-tauri/tauri.conf.json")
        .unwrap();
    let conf = String::from_utf8(conf.bytes.clone()).unwrap();
    assert!(conf.contains("\"minWidth\": 320") && conf.contains("\"minHeight\": 480"));
    // The default is the simple tool.
    let simple = sample(web, &["Search"]);
    let default = scaffold::render_files(web, &simple).unwrap();
    let text = String::from_utf8(
        default
            .iter()
            .find(|f| f.path == "ui/src/app.config.ts")
            .unwrap()
            .bytes
            .clone(),
    )
    .unwrap();
    assert!(text.contains("= 'simple'"));
    // Only a clean word can be given (it is a safe identifier, never free text).
    given.insert("shell".into(), "x'; rm -rf /".into());
    assert!(scaffold::resolve_params(&web.spec, &given).is_err());
}

#[test]
fn design_system_none_copies_nothing_and_a_custom_guide_copies_the_kit_without_the_guide() {
    for id in UI_IDS {
        // none: nothing UI-related, and the project still builds without the kit.
        let root = temp_dir("design-none");
        write_config(&root, "[design]\nsystem = \"none\"\n");
        let s = scaffold::load(&root, id).unwrap();
        let resolved = sample(&s, &["Search", "Notes list"]);
        let files = scaffold::render_files(&s, &resolved).unwrap();
        for path in [
            "docs/ui-guide.md",
            "ui/src/theme/tokens.css",
            "ui/src/shell/shell.ts",
            "scripts/check-ui-style.mjs",
        ] {
            assert!(
                !files.iter().any(|f| f.path == path),
                "{id}: {path} in none"
            );
        }
        let defaults = scaffold::plan_defaults(&s, &resolved).unwrap();
        assert!(defaults.conventions.ui_guide.is_empty(), "{id}");
        assert!(
            !defaults
                .gate_commands
                .iter()
                .any(|c| c.contains("check-ui-style")),
            "{id}"
        );
        assert!(defaults.gate_commands.iter().all(|c| !c.trim().is_empty()));
        assert!(defaults
            .conventions
            .shared_files
            .iter()
            .all(|f| !f.contains("theme/") && !f.contains("shell/")));
        let main = files.iter().find(|f| f.path == "ui/src/main.ts").unwrap();
        let main = String::from_utf8(main.bytes.clone()).unwrap();
        assert!(!main.contains("theme/tokens"), "{id}");
        let index = files.iter().find(|f| f.path == "index.html").unwrap();
        let index = String::from_utf8(index.bytes.clone()).unwrap();
        assert!(!index.contains("viewport-fit"), "{id}");
        let guide = scaffold::render_guide(&s, &resolved).unwrap();
        assert!(!guide.contains("ui-guide"), "{id}");
        let _ = std::fs::remove_dir_all(root);

        // A project's own guide: tokens, shell and lint, but not PRISM's guide documents.
        let root = temp_dir("design-custom");
        write_config(&root, "[design]\nsystem = \"docs/design-system.md\"\n");
        let s = scaffold::load(&root, id).unwrap();
        let resolved = sample(&s, &["Search"]);
        let files = scaffold::render_files(&s, &resolved).unwrap();
        for path in [
            "ui/src/theme/tokens.css",
            "ui/src/theme/base.css",
            "scripts/check-ui-style.mjs",
        ] {
            assert!(files.iter().any(|f| f.path == path), "{id}: {path} missing");
        }
        for path in ["docs/ui-guide.md", "docs/ui-guide-markdown.md"] {
            assert!(!files.iter().any(|f| f.path == path), "{id}: {path}");
        }
        assert!(files.iter().any(|f| f.path == "ui/src/shell/shell.ts"));
        let defaults = scaffold::plan_defaults(&s, &resolved).unwrap();
        assert!(defaults.conventions.ui_guide.is_empty(), "{id}");
        assert!(defaults
            .gate_commands
            .iter()
            .any(|c| c == "node scripts/check-ui-style.mjs"));
        let guide = scaffold::render_guide(&s, &resolved).unwrap();
        assert!(guide.contains("project's own guide"), "{id}");
        let _ = std::fs::remove_dir_all(root);
    }
}

#[test]
fn an_edited_workspace_kit_file_wins_and_a_bad_design_file_entry_is_a_problem() {
    let root = temp_dir("design-edit");
    prism_core::design::ensure_files(&root);
    std::fs::write(root.join(".prism/design/prism/tokens.css"), "/* mine */\n").unwrap();
    let s = scaffold::load(&root, "typescript-web-app").unwrap();
    let resolved = sample(&s, &["Search"]);
    let files = scaffold::render_files(&s, &resolved).unwrap();
    let tokens = files
        .iter()
        .find(|f| f.path == "ui/src/theme/tokens.css")
        .unwrap();
    assert_eq!(tokens.bytes, b"/* mine */\n");
    let _ = std::fs::remove_dir_all(&root);

    // An unknown `from`, an escaping `to` and a `to` that collides with a template are problems
    // of that workspace folder, not of the others.
    let root = temp_dir("design-bad");
    for (tag, entry) in [
        ("unknown", "from = \"nope.css\"\nto = \"x.css\"\n"),
        ("escape", "from = \"tokens.css\"\nto = \"../x.css\"\n"),
        ("collide", "from = \"tokens.css\"\nto = \"src/lib.rs\"\n"),
    ] {
        let dir = root.join(".prism/scaffolds/bad");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("files/src")).unwrap();
        std::fs::write(dir.join("files/src/lib.rs"), "// x\n").unwrap();
        std::fs::write(
            dir.join("scaffold.toml"),
            format!(
                "id = \"bad\"\nname = \"Bad\"\ndescription = \"Bad.\"\n[[design_files]]\n{entry}"
            ),
        )
        .unwrap();
        let registry = scaffold::registry(&root);
        assert!(
            registry.problems.iter().any(|(f, _)| f == "bad"),
            "{tag}: {:?}",
            registry.problems
        );
        assert!(registry.get("bad").is_err(), "{tag}");
    }
    let _ = std::fs::remove_dir_all(root);
}

#[path = "support/tempdir.rs"]
mod tempdir;
