//! Importing an existing project: the deterministic scan (the dossier), and `prism import` driven
//! by a fake planner harness. No agent reads the folder; nothing here needs a network.

use prism_core::cli::run_import_with_adapter;
use prism_core::import::{
    case_collisions, check_importable, scan, scan_with, spec_path, write_dossier, ScanOptions,
    MAX_FILES,
};
use prism_core::{
    AgentSignal, HarnessAdapter, HarnessCommandSpec, HarnessError, HarnessInvocation,
    HarnessOutput, TicketDag, TokenUsage,
};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Keep tests away from the user's real price cache and the network: every test process uses
/// its own empty pricing cache and offline pricing.
fn isolate_pricing() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let dir = tempdir::registered(format!("prism-test-cache-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        std::env::set_var("PRISM_CACHE_DIR", &dir);
        std::env::set_var("PRISM_PRICING_OFFLINE", "1");
    });
}

fn temp_dir(tag: &str) -> PathBuf {
    isolate_pricing();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    // Tests run in parallel threads of one process; the counter keeps two same-tag folders
    // made in the same instant apart.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = tempdir::registered(format!(
        "prism-import-{tag}-{}-{nanos}-{n}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn git(root: &Path, args: &[&str]) {
    git_run(root, args);
    // PRISM itself commits in the imported folder (the scope tag, the plan); a machine with no
    // global git identity, such as CI, needs one set in the fixture.
    if args.first() == Some(&"init") {
        git_run(root, &["config", "user.name", "Fixture Person"]);
        git_run(root, &["config", "user.email", "person@example.com"]);
    }
}

fn git_run(root: &Path, args: &[&str]) {
    let out = std::process::Command::new("git")
        .args([
            "-c",
            "user.name=Fixture Person",
            "-c",
            "user.email=person@example.com",
        ])
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// A Node/TypeScript app: scripts, a unit test, one end-to-end spec that drives a stand-in.
fn node_app(stand_in: bool) -> PathBuf {
    let root = temp_dir("node");
    write(
        &root,
        "package.json",
        r#"{
  "name": "notes-app",
  "scripts": {
    "build": "vite build",
    "test": "vitest run",
    "lint": "eslint .",
    "typecheck": "tsc --noEmit",
    "test:e2e": "playwright test",
    "dev": "vite"
  },
  "dependencies": {"react": "^18", "react-dom": "^18"},
  "devDependencies": {"typescript": "^5", "vite": "^5", "vitest": "^1", "@playwright/test": "^1"}
}"#,
    );
    write(&root, "package-lock.json", "{}");
    write(&root, "index.html", "<div id=root></div>");
    write(&root, "src/App.tsx", "export const App = () => null;\n");
    write(&root, "src/App.test.tsx", "test('x', () => {});\n");
    write(&root, "src/main.tsx", "import './App';\n");
    write(
        &root,
        "playwright.config.ts",
        "export default { testDir: './e2e' };\n",
    );
    write(
        &root,
        "e2e/home.spec.ts",
        if stand_in {
            "import { mockIPC } from '@tauri-apps/api/mocks';\ntest('home', async () => { mockIPC(() => 1); });\n"
        } else {
            "test('home', async ({ page }) => { await page.goto('/'); });\n"
        },
    );
    write(
        &root,
        "README.md",
        "# Notes app\n\nTake notes. Run `npm run dev`.\n",
    );
    write(&root, "docs/guide.md", "# Guide\n\nHow it works.\n");
    write(
        &root,
        ".github/workflows/ci.yml",
        "name: ci\njobs:\n  build:\n    steps:\n      - run: npm ci\n      - run: |\n          npm run lint\n          npm test\n",
    );
    write(&root, ".gitignore", "node_modules/\n");
    git(&root, &["init", "-q"]);
    // The person's own identity, as in any repository they work in.
    git(&root, &["config", "user.name", "Fixture Person"]);
    git(&root, &["config", "user.email", "person@example.com"]);
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "feat: first notes"]);
    root
}

#[test]
fn a_node_app_yields_its_commands_tests_docs_and_history() {
    let root = node_app(true);
    let d = scan(&root).unwrap();
    assert_eq!(d.kind, "app");
    for want in ["React", "TypeScript", "Vite"] {
        assert!(d.stack.iter().any(|s| s == want), "{:?}", d.stack);
    }
    let cmd = |role: &str| -> Vec<String> {
        d.commands_for(role)
            .iter()
            .map(|c| c.command.clone())
            .collect()
    };
    assert_eq!(cmd("setup"), vec!["npm ci"]);
    assert_eq!(cmd("build"), vec!["npm run build"]);
    assert_eq!(cmd("test"), vec!["npm test"]);
    assert_eq!(cmd("lint"), vec!["npm run lint", "npm run typecheck"]);
    assert_eq!(cmd("e2e"), vec!["npm run test:e2e"]);
    assert_eq!(cmd("launch"), vec!["npm run dev"]);
    assert_eq!(
        d.gate_commands(),
        vec![
            "npm run build",
            "npm run lint",
            "npm run typecheck",
            "npm test",
            "npm run test:e2e"
        ]
    );
    // CI lines are read too (and not repeated).
    let ci = d
        .commands
        .iter()
        .filter(|c| c.source.starts_with(".github"))
        .count();
    assert_eq!(ci, 0, "{:?}", d.commands);
    // Tests: the unit test and the spec; the spec drives a stand-in.
    assert_eq!(d.tests.e2e_total, 1);
    assert_eq!(d.tests.e2e_real, 0);
    assert_eq!(d.tests.e2e_stand_in, 1);
    assert!(d.needs_e2e_harness);
    assert!(d.tests.runners.iter().any(|r| r == "Playwright"));
    assert!(d.conventions.source_roots.contains(&"src".to_string()));
    assert!(d.conventions.source_roots.contains(&"e2e".to_string()));
    assert!(
        d.conventions.test_naming.contains("*.test.tsx"),
        "{}",
        d.conventions.test_naming
    );
    assert!(d
        .conventions
        .test_location
        .contains("end-to-end specs: e2e"));
    assert!(d
        .docs
        .iter()
        .any(|x| x.path == "README.md" && x.text.contains("Take notes")));
    assert!(d.docs.iter().any(|x| x.path == "docs/guide.md"));
    // History: subjects only, no author or e-mail.
    assert_eq!(d.recent_commits, vec!["feat: first notes"]);
    let json = serde_json::to_string(&d).unwrap();
    assert!(!json.contains("person@example.com") && !json.contains("Fixture Person"));
    assert!(d.tree.iter().any(|l| l.starts_with("src/")));
    assert!(!d.tree.iter().any(|l| l.contains("node_modules")));
    // The Markdown comes from the template and carries the facts.
    let md = d.markdown(&root, 1_000, 4);
    for want in [
        "# Project dossier: ",
        "npm run build",
        "drive the real app",
        "Take notes",
    ] {
        assert!(md.contains(want), "{want}\n{md}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_real_app_spec_means_no_harness_is_needed() {
    let root = node_app(false);
    let d = scan(&root).unwrap();
    assert_eq!(
        (d.tests.e2e_total, d.tests.e2e_real, d.tests.e2e_stand_in),
        (1, 1, 0)
    );
    assert!(!d.needs_e2e_harness);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_rust_workspace_cli_gets_cargo_commands_and_ci_lint() {
    let root = temp_dir("rust");
    write(
        &root,
        "Cargo.toml",
        "[workspace]\nmembers = [\"crates/core\", \"crates/cli\"]\n",
    );
    write(
        &root,
        "crates/cli/Cargo.toml",
        "[package]\nname = \"tool\"\nversion = \"0.1.0\"\n\n[[bin]]\nname = \"tool\"\npath = \"src/main.rs\"\n\n[dependencies]\nclap = \"4\"\n",
    );
    write(&root, "crates/cli/src/main.rs", "fn main() {}\n");
    write(
        &root,
        "crates/core/Cargo.toml",
        "[package]\nname = \"core\"\nversion = \"0.1.0\"\n",
    );
    write(&root, "crates/core/src/lib.rs", "pub fn x() {}\n");
    write(&root, "tests/cli.rs", "#[test]\nfn it_runs() {}\n");
    write(
        &root,
        ".github/workflows/ci.yaml",
        "jobs:\n  t:\n    steps:\n      - run: cargo clippy --all-targets -- -D warnings\n      - run: cargo test --workspace\n      - run: echo done\n",
    );
    let d = scan(&root).unwrap();
    assert_eq!(d.kind, "cli");
    assert!(d.stack.iter().any(|s| s == "Rust"));
    let all: Vec<(String, String)> = d
        .commands
        .iter()
        .map(|c| (c.role.clone(), c.command.clone()))
        .collect();
    for want in [
        ("build", "cargo build --workspace"),
        ("test", "cargo test --workspace"),
        ("lint", "cargo clippy --all-targets -- -D warnings"),
    ] {
        assert!(all.contains(&(want.0.into(), want.1.into())), "{all:?}");
    }
    assert_eq!(
        d.gate_commands(),
        vec![
            "cargo build --workspace",
            "cargo clippy --all-targets -- -D warnings",
            "cargo test --workspace"
        ]
    );
    assert!(
        d.conventions.source_roots.contains(&"crates".to_string()),
        "{:?}",
        d.conventions.source_roots
    );
    assert!(d.conventions.source_roots.contains(&"tests".to_string()));
    assert!(d.languages.iter().any(|l| l.name == "Rust" && l.files == 3));
    assert!(d
        .manifests
        .iter()
        .any(|m| m.path == "Cargo.toml" && m.summary.join(" ").contains("crates/core")));
    // A command-line tool with no end-to-end spec needs the harness; a library does not.
    assert!(d.needs_e2e_harness);
    let _ = std::fs::remove_dir_all(&root);

    let lib = temp_dir("rustlib");
    write(
        &lib,
        "Cargo.toml",
        "[package]\nname = \"l\"\nversion = \"0.1.0\"\n",
    );
    write(&lib, "src/lib.rs", "pub fn x() {}\n");
    let d = scan(&lib).unwrap();
    assert_eq!(d.kind, "library");
    assert!(!d.needs_e2e_harness);
    let _ = std::fs::remove_dir_all(&lib);
}

#[test]
fn files_that_may_hold_secrets_are_never_read_or_reported() {
    let root = temp_dir("secrets");
    write(&root, ".env", "API_KEY=supersecretvalue123456\n");
    write(&root, ".env.local", "TOKEN=anothersecretvalue99999\n");
    write(
        &root,
        "deploy.pem",
        "-----BEGIN PRIVATE KEY-----\nMIIEvQIBADANBgkq\n",
    );
    write(
        &root,
        "config/credentials.json",
        "{\"password\": \"hunter2hunter2hunter2\"}",
    );
    write(&root, "main.py", "print('hi')\n");
    write(
        &root,
        "README.md",
        "# Tool\n\nSet it up.\n\nexport API_KEY=abcd1234efgh5678ijkl\nghp_abcdefghijklmnopqrstuvwxyz0123\n",
    );
    let d = scan(&root).unwrap();
    assert_eq!(d.skipped_sensitive, 4);
    write_dossier(&root, &d).unwrap();
    for file in ["dossier.json", "dossier.md"] {
        let text = std::fs::read_to_string(root.join(".prism/import").join(file)).unwrap();
        for secret in [
            "supersecretvalue",
            "anothersecret",
            "MIIEvQ",
            "hunter2",
            "abcd1234efgh",
            "ghp_abcdef",
        ] {
            assert!(!text.contains(secret), "{file} leaks {secret}");
        }
        assert!(
            !text.contains(".env") && !text.contains("deploy.pem"),
            "{file} names a secret file"
        );
    }
    let md = std::fs::read_to_string(root.join(".prism/import/dossier.md")).unwrap();
    assert!(
        md.contains("4 file(s) that may hold secrets were not read"),
        "{md}"
    );
    assert!(md.contains("[redacted]"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_repo_with_no_tests_needs_a_harness_and_has_no_gate() {
    let root = temp_dir("bare");
    write(&root, "main.py", "print('hi')\n");
    write(&root, "README.md", "# Bare\n");
    let d = scan(&root).unwrap();
    assert_eq!(d.tests.test_files, 0);
    assert_eq!(d.tests.e2e_total, 0);
    assert!(d.needs_e2e_harness);
    assert!(d.gate_commands().is_empty());
    assert!(d.recent_commits.is_empty());
    assert_eq!(d.conventions.source_roots, vec!["."]);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn an_existing_prism_folder_is_refused_unless_forced() {
    let root = temp_dir("refuse");
    check_importable(&root, false).unwrap();
    write(&root, ".prism/tickets-dag.json", "{}");
    let err = check_importable(&root, false).unwrap_err();
    assert!(err.contains("already a PRISM project"), "{err}");
    check_importable(&root, true).unwrap();
    // Leftovers of an unfinished import do not count.
    let left = temp_dir("leftover");
    write(&left, ".prism/state/plan-gen/outline.json", "{}");
    write(&left, ".prism/import/dossier.json", "{}");
    check_importable(&left, false).unwrap();
    // A `.prism` folder with only factory files (an older build wrote them just by opening the
    // folder) is not a project: neither the prompts, agents, caches nor the factory hashes.
    let opened = temp_dir("opened");
    write(&opened, ".prism/agents/implementer.md", "# agent\n");
    write(&opened, ".prism/prompts/README.md", "# prompts\n");
    write(&opened, ".prism/cache/models.json", "{}");
    write(&opened, ".prism/state/factory-hashes.json", "{}");
    check_importable(&opened, false).unwrap();
    write(
        &opened,
        "prism.config.toml",
        "[harness]\nactive = \"claude\"\n",
    );
    assert!(check_importable(&opened, false).is_err());
    let loose = temp_dir("loose-dag");
    write(&loose, "tickets-dag.json", "{}");
    assert!(check_importable(&loose, false).is_err());
    // A document of the project is never overwritten by the specification.
    assert_eq!(spec_path(&left), "docs/PRD.md");
    write(&left, "docs/PRD.md", "# mine\n");
    assert_eq!(spec_path(&left), "docs/PRISM-SPEC.md");
    assert!(check_importable(&root.join("missing"), false).is_err());
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&left);
}

// ---- prism import with a fake planner --------------------------------------------------------

type Script = dyn Fn(&str, usize) -> String + Send + Sync;

struct FakePlanner {
    script: Box<Script>,
    calls: Mutex<Vec<(String, String)>>,
}

impl FakePlanner {
    fn new(script: impl Fn(&str, usize) -> String + Send + Sync + 'static) -> Self {
        Self {
            script: Box::new(script),
            calls: Mutex::new(Vec::new()),
        }
    }
    fn calls(&self) -> Vec<(String, String)> {
        self.calls.lock().unwrap().clone()
    }
    fn steps(&self) -> Vec<String> {
        self.calls().into_iter().map(|c| c.0).collect()
    }
    fn prompt(&self, step: &str) -> String {
        self.calls()
            .into_iter()
            .find(|c| c.0 == step)
            .map(|c| c.1)
            .unwrap_or_default()
    }
}

impl HarnessAdapter for FakePlanner {
    fn name(&self) -> &str {
        "fake-planner"
    }
    fn build_command(&self, invocation: &HarnessInvocation) -> HarnessCommandSpec {
        HarnessCommandSpec {
            program: PathBuf::from("fake-planner"),
            args: vec![],
            working_dir: invocation.working_dir.clone(),
            env: invocation.env.clone(),
        }
    }
    fn invoke(&self, invocation: &HarnessInvocation) -> Result<HarnessOutput, HarnessError> {
        let step = invocation
            .env
            .iter()
            .find(|(k, _)| k == "PRISM_PLAN_STEP")
            .map(|(_, v)| v.clone())
            .unwrap_or_default();
        let nth = {
            let mut calls = self.calls.lock().unwrap();
            let nth = calls.iter().filter(|c| c.0 == step).count();
            calls.push((step.clone(), invocation.prompt.clone()));
            nth
        };
        let text = (self.script)(&step, nth);
        let signal = AgentSignal::Advance {
            setup_commands_add: Vec::new(),
            same_failure_as_last: false,
            target_state: None,
            summary: "planned".into(),
            notes: None,
        };
        Ok(HarnessOutput {
            exit_code: Some(0),
            stdout: format!(
                "```json\n{text}\n```\n{}",
                serde_json::to_string(&signal).unwrap()
            ),
            stderr: String::new(),
            signal,
            usage: Some(TokenUsage {
                input_tokens: 10,
                output_tokens: 5,
                dispatches: 1,
                turns: 1,
                ..TokenUsage::default()
            }),
            session_id: None,
            permission_denials: vec![],
        })
    }
    fn discover_models(&self) -> Result<Vec<String>, HarnessError> {
        Ok(vec![])
    }
}

fn outline(first_title: &str) -> String {
    json!({
        "spec_markdown": "# Notes app\n\n## Current state\nA notes app.\n\n## Requested changes\nTags.\n",
        "stack": "React and Vite (existing)",
        "stack_justification": "The existing project's stack.",
        "project_id": "notes-app",
        "project_summary": "A notes app for people who take notes.",
        "domain_profile": "ui_ux_app",
        "architectural_layers": ["Core", "UI"],
        "output_layers": ["UI"],
        // The planner would guess these; the scan's values replace them.
        "gate_commands": ["guessed-check"],
        "setup_commands": ["guessed-setup"],
        "conventions": {"source_roots": ["guessed/"], "test_location": "guessed/", "shared_files": []},
        // ...and it picks a scaffold; an import never uses one.
        "scaffold": {"id": "typescript-web-app", "reason": "fits", "parameters": {}},
        "launch_config": {
            "stable": {"command": "npm", "args": ["run", "build"], "cwd": ".", "env": {}, "description": "build"},
            "experimental": {"command": "npm", "args": ["run", "build"], "cwd": ".", "env": {}, "description": "build"}
        },
        "milestones": [{"id": "m1", "version": "v0.1.0", "label": "Tags"}],
        "epics": [
            {"id": "E1", "title": first_title, "scope": "First.", "milestone_id": "m1", "depends_on": []},
            {"id": "E2", "title": "Tags on notes", "scope": "Tag a note.", "milestone_id": "m1", "depends_on": ["E1"]}
        ],
        "verification_checks": [{"text": "Tag a note and the tag shows in the list", "why": "Tags are the request."}],
        "edge_case_questions": []
    })
    .to_string()
}

fn slices() -> String {
    json!({"slices": [
        {"key": "first", "kind": "skeleton", "title": "Do the first thing", "description": "x",
         "acceptance_criteria": ["it works"], "owned_paths": ["src/tags.ts"],
         "layers_impacted": ["Core", "UI"], "depends_on": []}
    ]})
    .to_string()
}

fn planner(first_title: &'static str) -> FakePlanner {
    FakePlanner::new(move |step, _nth| match step {
        "outline" => outline(first_title),
        "outline (repair)" => outline("Real-app end-to-end harness"),
        s if s.starts_with("epic:") => slices(),
        _ => json!({"note": "no estimate"}).to_string(),
    })
}

fn import(
    dir: &Path,
    extra: &[&str],
    planner: &FakePlanner,
) -> Result<String, prism_core::CliError> {
    let cwd = temp_dir("cwd");
    let mut args = vec![dir.to_str().unwrap()];
    args.extend_from_slice(&["--harness", "custom", "--want", "Add tags to notes"]);
    args.extend_from_slice(extra);
    let out = run_import_with_adapter(&args, &cwd, planner);
    let _ = std::fs::remove_dir_all(&cwd);
    out
}

fn config_text(root: &Path) -> String {
    std::fs::read_to_string(root.join("prism.config.toml")).unwrap()
}

#[test]
fn an_import_says_what_kind_of_project_it_looks_like_and_the_flow_without_applying_it() {
    let root = node_app(true);
    let planner = planner("Real-app end-to-end harness");
    let out = import(&root, &["--dry-run"], &planner).unwrap();
    assert!(
        out.starts_with("This looks like a web app project ("),
        "{out}"
    );
    assert!(out.contains("Suggested flow: prism-e2e."), "{out}");
    assert!(out.contains("--workflow prism-e2e"), "{out}");
    // The dossier carries the same detection.
    let dossier = scan(&root).unwrap();
    let detection = dossier.detection.expect("the dossier has a detection");
    assert_eq!(detection.kind, prism_core::detect::ProjectKind::WebApp);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_dry_run_import_plans_the_delta_and_writes_nothing() {
    let root = node_app(true);
    let before: Vec<_> = std::fs::read_dir(&root)
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    let planner = planner("Real-app end-to-end harness");
    let out = import(&root, &["--dry-run"], &planner).unwrap();
    assert!(out.contains("Found in "), "{out}");
    assert!(out.contains("0 driving the real app"), "{out}");
    assert!(out.contains("Dry run: nothing was written."), "{out}");
    assert!(out.contains("--- .prism/import/dossier.md ---"), "{out}");
    assert!(
        out.contains("Gate commands: npm run build && npm run lint"),
        "{out}"
    );
    assert_eq!(
        out.matches("Reviewers may run anything in their own copy of the project; change with `prism permissions reviewers same_as_agents`")
            .count(),
        1,
        "{out}"
    );
    let after: Vec<_> = std::fs::read_dir(&root)
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    assert_eq!(before, after);
    assert!(!root.join(".prism").exists() && !root.join("prism.config.toml").exists());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn an_import_writes_the_delta_with_the_detected_gates_and_no_scaffold_or_skeleton() {
    let root = node_app(true);
    let planner = planner("Real-app end-to-end harness");
    let out = import(&root, &["--skip-suggestions"], &planner).unwrap();
    assert!(
        out.contains("Project dossier: .prism/import/dossier.md"),
        "{out}"
    );

    let dag = TicketDag::load_from_file(root.join(".prism/tickets-dag.json")).unwrap();
    assert!(dag.scaffold.is_none(), "{:?}", dag.scaffold);
    assert!(
        dag.tickets
            .iter()
            .all(|t| t.kind != prism_core::TicketKind::Skeleton),
        "no skeleton slices in an import"
    );
    assert_eq!(dag.tickets.len(), 2);
    // The harness area is first, and everything else builds on it.
    let first = &dag.tickets[0];
    assert_eq!(first.title, "Do the first thing");
    assert!(out.contains("slices: 2"), "{out}");
    assert!(dag.tickets[1].depends_on.contains(&first.id));
    // Gates and conventions come from the scan, not from the planner's guesses.
    let cfg = config_text(&root);
    for gate in [
        "npm run build",
        "npm run lint",
        "npm run typecheck",
        "npm test",
        "npm run test:e2e",
    ] {
        assert!(cfg.contains(gate), "{gate} not in config:\n{cfg}");
    }
    assert!(!cfg.contains("guessed-check"), "{cfg}");
    assert!(
        dag.setup_commands.contains(&"npm ci".to_string()),
        "{:?}",
        dag.setup_commands
    );
    assert!(!dag.setup_commands.contains(&"guessed-setup".to_string()));
    assert!(dag.conventions.source_roots.contains(&"src".to_string()));
    assert!(!dag
        .conventions
        .source_roots
        .contains(&"guessed/".to_string()));
    assert!(dag.conventions.test_naming.contains("*.test.tsx"));
    // The planner was told about the existing project and saw the dossier; no skeleton rule.
    let outline_prompt = planner.prompt("outline");
    assert!(
        outline_prompt.contains("EXISTING project"),
        "{outline_prompt}"
    );
    assert!(outline_prompt.contains("# Project dossier: "));
    assert!(outline_prompt.contains("`npm run build`"));
    assert!(outline_prompt.contains("The FIRST epic builds the real-app end-to-end harness"));
    assert!(!outline_prompt.contains("The FIRST epic is the skeleton"));
    assert!(planner
        .prompt("epic:E1")
        .contains("builds the end-to-end harness the project lacks"));
    assert!(!planner
        .prompt("epic:E1")
        .contains("is the skeleton (`\"kind\": \"skeleton\"`)"));
    // Files: the dossier, the specification beside the project's own docs, PRISM's ignores.
    let md = std::fs::read_to_string(root.join(".prism/import/dossier.md")).unwrap();
    assert!(md.contains("npm run build") && md.contains("Take notes"));
    assert!(root.join(".prism/import/dossier.json").is_file());
    assert!(root.join("docs/PRD.md").is_file());
    assert!(root.join("docs/guide.md").is_file());
    let ignore = std::fs::read_to_string(root.join(".gitignore")).unwrap();
    assert!(
        ignore.contains("node_modules/") && ignore.contains(".prism/worktrees/"),
        "{ignore}"
    );
    // The project's own files are untouched.
    assert_eq!(
        std::fs::read_to_string(root.join("src/App.tsx")).unwrap(),
        "export const App = () => null;\n"
    );

    // Already a PRISM project now: refused with a clear message, unless forced.
    let again = import(&root, &["--dry-run"], &planner)
        .unwrap_err()
        .to_string();
    assert!(again.contains("already a PRISM project"), "{again}");
    import(&root, &["--dry-run", "--force"], &planner).unwrap();
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_specification_does_not_overwrite_a_prd_the_project_already_has() {
    let root = node_app(true);
    write(&root, "docs/PRD.md", "# the team's own PRD\n");
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "docs: our PRD"]);
    import(
        &root,
        &["--skip-suggestions"],
        &planner("Real-app end-to-end harness"),
    )
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(root.join("docs/PRD.md")).unwrap(),
        "# the team's own PRD\n"
    );
    assert!(root.join("docs/PRISM-SPEC.md").is_file());
    assert!(config_text(&root).contains("docs/PRISM-SPEC.md"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn without_a_real_app_harness_an_outline_that_skips_it_is_sent_back_once() {
    let root = node_app(true);
    // The first answer builds a feature first; the repair names the harness.
    let planner = planner("Tags on notes");
    import(&root, &["--dry-run"], &planner).unwrap();
    let steps = planner.steps();
    assert!(steps.contains(&"outline (repair)".to_string()), "{steps:?}");
    let repair = planner.prompt("outline (repair)");
    assert!(
        repair.contains("no end-to-end test that drives the real app"),
        "{repair}"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn with_a_real_app_harness_there_is_no_harness_epic_and_no_repair() {
    let root = node_app(false);
    let planner = planner("Tags on notes");
    import(&root, &["--dry-run"], &planner).unwrap();
    assert!(
        !planner.steps().contains(&"outline (repair)".to_string()),
        "{:?}",
        planner.steps()
    );
    let prompt = planner.prompt("outline");
    assert!(prompt.contains("already has end-to-end specs that drive the real app"));
    assert!(!prompt.contains("The FIRST epic builds the real-app end-to-end harness"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn answers_and_the_want_text_reach_the_plan_like_plan_generate() {
    let root = node_app(false);
    let planner = planner("Tags on notes");
    let answers = root.join("answers.json");
    std::fs::write(
        &answers,
        r#"{"checks": [{"text": "Tag a note and it shows in the list"}], "decisions": []}"#,
    )
    .unwrap();
    let out = import(
        &root,
        &["--dry-run", "--answers", answers.to_str().unwrap()],
        &planner,
    )
    .unwrap();
    assert!(
        out.contains("Tag a note and it shows in the list [user-confirmed]"),
        "{out}"
    );
    assert!(planner.prompt("outline").contains("Add tags to notes"));
    let _ = std::fs::remove_dir_all(&root);
}

fn git_out(root: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[test]
fn a_dirty_tree_is_refused_and_nothing_is_written() {
    let root = node_app(true);
    write(
        &root,
        "src/App.tsx",
        "export const App = () => 1; // edited\n",
    );
    write(&root, "notes.txt", "untracked\n");
    let before = git_out(&root, &["status", "--porcelain", "--untracked-files=all"]);
    let planner = planner("Real-app end-to-end harness");
    let err = import(&root, &["--skip-suggestions"], &planner)
        .unwrap_err()
        .to_string();
    assert!(err.contains("uncommitted changes"), "{err}");
    assert!(
        err.contains("Commit or stash your changes first; PRISM won't touch uncommitted work."),
        "{err}"
    );
    assert!(planner.steps().is_empty(), "no planning is paid for");
    assert!(!root.join(".prism").exists() && !root.join("prism.config.toml").exists());
    assert_eq!(
        before,
        git_out(&root, &["status", "--porcelain", "--untracked-files=all"])
    );
    // A dry run writes nothing, so it may look at work in progress.
    import(&root, &["--dry-run"], &planner).unwrap();
    // Ignored files do not count as uncommitted work.
    git(&root, &["checkout", "-q", "--", "src/App.tsx"]);
    std::fs::remove_file(root.join("notes.txt")).unwrap();
    std::fs::create_dir_all(root.join("node_modules/x")).unwrap();
    write(&root, "node_modules/x/index.js", "1");
    import(&root, &["--skip-suggestions"], &planner).unwrap();
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_clean_repo_gets_exactly_one_commit_of_prism_files_that_worktrees_see() {
    let root = node_app(true);
    let branch = git_out(&root, &["rev-parse", "--abbrev-ref", "HEAD"]);
    let count_before: usize = git_out(&root, &["rev-list", "--count", "HEAD"])
        .parse()
        .unwrap();
    let out = import(
        &root,
        &["--skip-suggestions"],
        &planner("Real-app end-to-end harness"),
    )
    .unwrap();
    let count_after: usize = git_out(&root, &["rev-list", "--count", "HEAD"])
        .parse()
        .unwrap();
    assert_eq!(count_after, count_before + 1, "{out}");
    assert_eq!(
        git_out(&root, &["rev-parse", "--abbrev-ref", "HEAD"]),
        branch
    );
    assert_eq!(
        git_out(&root, &["log", "-1", "--format=%s"]),
        "PRISM: import project (spec, config)"
    );
    // The person's own identity, not PRISM's.
    assert_eq!(
        git_out(&root, &["log", "-1", "--format=%an"]),
        "Fixture Person"
    );
    let id = git_out(&root, &["rev-parse", "--short", "HEAD"]);
    assert!(out.contains(&format!("Committed {id} ")), "{out}");
    // Only PRISM's files; the project's own and PRISM's runtime state are not in it.
    let files = git_out(&root, &["show", "--name-only", "--format=", "HEAD"]);
    let files: Vec<&str> = files.lines().collect();
    assert!(
        files.contains(&"prism.config.toml") && files.contains(&"docs/PRD.md"),
        "{files:?}"
    );
    assert!(
        files.contains(&".gitignore") && files.contains(&".prism/tickets-dag.json"),
        "{files:?}"
    );
    for f in &files {
        let ours = matches!(*f, "prism.config.toml" | "docs/PRD.md" | ".gitignore")
            || f.starts_with(".prism/");
        assert!(
            ours && !f.starts_with(".prism/state") && !f.starts_with(".prism/worktrees"),
            "{f}"
        );
    }
    // Nothing is left uncommitted (so the next import-style check passes).
    assert_eq!(
        git_out(&root, &["status", "--porcelain", "--untracked-files=all"]),
        ""
    );
    // The run's integration branch is that branch, and a ticket's worktree starts from the commit.
    let state = prism_core::load_run_state(&root).unwrap().unwrap();
    assert_eq!(state.integration_branch, branch);
    let info = prism_core::WorktreeManager::with_default_root(&root)
        .prepare("T01")
        .unwrap();
    for f in [
        "docs/PRD.md",
        "prism.config.toml",
        ".prism/tickets-dag.json",
        "src/App.tsx",
    ] {
        assert!(
            info.path.join(f).is_file(),
            "{f} missing from the ticket worktree"
        );
    }
    assert!(std::fs::read_to_string(info.path.join(".gitignore"))
        .unwrap()
        .contains(".prism/worktrees/"));
    let _ = std::fs::remove_dir_all(&root);
}

/// Reads the real PDF project's folder (read-only): run with `--ignored --nocapture` to see what
/// the scan detects. Nothing is written there.
#[test]
#[ignore]
fn scan_the_acrobat_pro_studio_folder_read_only() {
    let home = std::env::var("HOME").unwrap();
    let root = PathBuf::from(home).join("Documents/projects/acrobat-pro-studio");
    if !root.is_dir() {
        eprintln!("{} not found; nothing to scan", root.display());
        return;
    }
    let d = scan(&root).unwrap();
    println!("kind: {}", d.kind);
    println!("stack: {}", d.stack.join(", "));
    println!("languages: {:?}", d.languages);
    println!(
        "manifests: {:?}",
        d.manifests.iter().map(|m| &m.path).collect::<Vec<_>>()
    );
    for c in &d.commands {
        println!("command {}: {} ({})", c.role, c.command, c.source);
    }
    println!("gate: {:?}", d.gate_commands());
    println!("setup: {:?}", d.setup_commands());
    println!("tests: {:?}", d.tests);
    println!("conventions: {:?}", d.conventions);
    println!("needs e2e harness: {}", d.needs_e2e_harness);
    println!(
        "docs: {:?}",
        d.docs
            .iter()
            .map(|x| (&x.path, x.text.len()))
            .collect::<Vec<_>>()
    );
    println!("commits: {}", d.recent_commits.len());
    println!("skipped sensitive files: {}", d.skipped_sensitive);
    println!("tree:\n{}", d.tree.join("\n"));
}

// ---------------------------------------------------------------------------------------------
// A big git repository, the path filter and what is left out
// ---------------------------------------------------------------------------------------------

/// A repository of `MAX_FILES + 500` tracked files: `drivers` (20,000), `arch` (10,500) and a few
/// small folders, plus a tracked `vendor` folder, an ignored folder and one untracked file.
fn big_repo() -> tempdir::TempDir {
    isolate_pricing();
    // An RAII guard: the 30,000-file tree is deleted as soon as the test ends, even on a panic.
    let root = tempdir::TempDir::new("import-big");
    git(&root, &["init", "-q"]);
    write(&root, ".gitignore", "ignored/\n");
    write(&root, "Makefile", "all:\n\ttrue\n");
    write(&root, "README.md", "# Big\n");
    for i in 0..20_000 {
        write_empty(&root, &format!("drivers/d{}/f{i}.c", i % 50));
    }
    for i in 0..10_500 {
        write_empty(&root, &format!("arch/a{}/g{i}.c", i % 20));
    }
    for i in 0..30 {
        write_empty(&root, &format!("vendor/lib/v{i}.c"));
        write_empty(&root, &format!("docs/page{i}.rst"));
    }
    write_empty(&root, "ignored/secret-build.o");
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "big"]);
    write_empty(&root, "newfile.c");
    root
}

fn write_empty(root: &Path, rel: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, "").unwrap();
}

fn left_out(d: &prism_core::import::Dossier, why: &str, folder: &str) -> usize {
    d.left_out
        .iter()
        .find(|l| l.why == why && l.folder == folder)
        .map_or(0, |l| l.files)
}

#[test]
fn a_git_repository_over_the_limit_says_what_was_left_out_per_folder() {
    let root = big_repo();
    let d = scan(&root).unwrap();
    assert!(d.via_git, "listed with git ls-files");
    assert_eq!(d.scanned_files, MAX_FILES);
    assert!(d.truncated);
    // Candidates: drivers, arch, docs, vendor (30 each for the last two) and four root files;
    // the ignored folder is not listed at all.
    assert_eq!(d.total_files, 20_000 + 10_500 + 30 + 30 + 4);
    // Sorted listing: `arch` and `docs` and `drivers` fill the limit, the rest is counted.
    let limit = prism_core::import::LEFT_OUT_LIMIT;
    let dropped: usize = d
        .left_out
        .iter()
        .filter(|l| l.why == limit)
        .map(|l| l.files)
        .sum();
    assert_eq!(
        dropped,
        d.total_files - MAX_FILES - left_out(&d, prism_core::import::LEFT_OUT_IGNORED, "vendor")
    );
    assert!(left_out(&d, limit, "drivers") > 0, "{:?}", d.left_out);
    assert_eq!(left_out(&d, limit, "arch"), 0);
    // The tracked `vendor` folder is an ignored folder: counted, not read.
    assert_eq!(
        left_out(&d, prism_core::import::LEFT_OUT_IGNORED, "vendor"),
        30
    );
    // The dossier says it in words, with the numbers.
    let md = d.markdown(Path::new(env!("CARGO_MANIFEST_DIR")), 500, 3);
    assert!(md.contains("only the first 30000 files were read"), "{md}");
    assert!(
        md.contains("drivers:") && md.contains("past the safety limit"),
        "{md}"
    );
    assert!(md.contains("vendor: 30"), "{md}");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn the_path_filter_reads_only_the_chosen_folders_and_counts_the_rest() {
    let root = big_repo();
    let d = scan_with(
        &root,
        &ScanOptions::with_paths(&["docs", "arch/a1/", "./Makefile"]),
    )
    .unwrap();
    assert!(d.via_git && !d.truncated);
    assert_eq!(d.paths, vec!["docs", "arch/a1", "Makefile"]);
    // docs (30) + arch/a1 (10,500 / 20 = 525) + Makefile (1).
    assert_eq!(d.scanned_files, 30 + 525 + 1);
    let filter = prism_core::import::LEFT_OUT_FILTER;
    assert_eq!(left_out(&d, filter, "drivers"), 20_000);
    assert_eq!(left_out(&d, filter, "arch"), 10_500 - 525);
    assert_eq!(
        left_out(&d, filter, "(top level)"),
        3,
        "README.md, .gitignore, newfile.c"
    );
    let md = d.markdown(Path::new(env!("CARGO_MANIFEST_DIR")), 500, 3);
    assert!(
        md.contains("Only these folders were read: docs, arch/a1, Makefile"),
        "{md}"
    );
    assert!(
        md.contains("drivers: 20000 (outside the folders you chose)"),
        "{md}"
    );
    // A glob that names a folder takes everything below it.
    let g = scan_with(&root, &ScanOptions::with_paths(&["arch/a*/g1*.c"])).unwrap();
    assert!(g.scanned_files > 0 && g.scanned_files < 10_500);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_folder_that_is_not_a_repository_is_walked_and_still_filtered() {
    let root = temp_dir("walk");
    write(&root, "a/one.rs", "");
    write(&root, "b/two.rs", "");
    write(&root, "node_modules/x/three.js", "");
    let all = scan(&root).unwrap();
    assert!(!all.via_git);
    assert_eq!(all.scanned_files, 2);
    let some = scan_with(&root, &ScanOptions::with_paths(&["a"])).unwrap();
    assert_eq!(some.scanned_files, 1);
    assert_eq!(left_out(&some, prism_core::import::LEFT_OUT_FILTER, "b"), 1);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn paths_that_differ_only_by_letter_case_are_reported() {
    let paths: Vec<String> = [
        "include/linux/netfilter/xt_CONNMARK.h",
        "include/linux/netfilter/xt_connmark.h",
        "Docs/a.txt",
        "docs/b.txt",
        "docs/b.txt",
        "src/ok.rs",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let (found, total) = case_collisions(&paths);
    assert_eq!(total, 2, "{found:?}");
    assert!(found
        .iter()
        .any(|f| f.contains("xt_CONNMARK.h") && f.contains("xt_connmark.h")));
    assert!(
        found
            .iter()
            .any(|f| f.contains("Docs") && f.contains("docs")),
        "{found:?}"
    );
    assert!(case_collisions(&["a/b".to_string(), "a/c".to_string()])
        .0
        .is_empty());
}

#[test]
fn a_repository_with_a_case_collision_says_so_in_the_dossier() {
    let root = temp_dir("case");
    git(&root, &["init", "-q"]);
    write(&root, "README.md", "# x\n");
    write(&root, "include/Foo.h", "");
    write(&root, "include/foo.h", "");
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "x"]);
    let probe = root.join("include/FOO.h");
    // On a case-insensitive filesystem the two files cannot both exist; skip the check there.
    if !probe.exists() {
        let d = scan(&root).unwrap();
        assert_eq!(d.case_collision_total, 1, "{:?}", d.case_collisions);
        let md = d.markdown(Path::new(env!("CARGO_MANIFEST_DIR")), 500, 3);
        assert!(
            md.contains("differ only by letter case") && md.contains("include/Foo.h"),
            "{md}"
        );
    }
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn prism_import_path_limits_the_scan_and_the_dossier_says_what_was_left_out() {
    let root = node_app(true);
    let planner = planner("Real-app end-to-end harness");
    let out = import(
        &root,
        &["--dry-run", "--path", "src", "--path", "package.json"],
        &planner,
    )
    .unwrap();
    assert!(
        out.contains("Only these folders were read: src, package.json"),
        "{out}"
    );
    assert!(out.contains("(outside the folders you chose)"), "{out}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_scoped_scan_reads_the_scope_and_the_top_level_and_is_not_truncated() {
    use prism_core::scope::Scope;
    let root = big_repo();
    let mut scope = Scope::new("d1", vec!["drivers/d1".into()]);
    scope.name = "Driver one".into();
    scope.read = vec!["docs".into()];
    scope.checks.ticket = vec!["make -C drivers/d1".into()];
    let scope = scope.normalized();
    let d = scan_with(&root, &ScanOptions::for_scope(&scope)).unwrap();
    assert!(!d.truncated, "the scope is far below the safety limit");
    // drivers/d1 (400 files), docs (30) and the four files at the top level.
    assert_eq!(d.scanned_files, 400 + 30 + 4, "{:?}", d.left_out);
    assert_eq!(d.total_files, 20_000 + 10_500 + 30 + 30 + 4);
    let facts = d.scope.as_ref().expect("the dossier names its scope");
    assert_eq!(facts.id, "d1");
    let md = d.markdown(Path::new(env!("CARGO_MANIFEST_DIR")), 500, 3);
    for needle in [
        "## Scope: Driver one",
        "PRISM may change: drivers/d1",
        "Can read, not change: docs",
        "ticket: make -C drivers/d1",
        "drivers/ (20000 files)",
        "Files read: 434 of 30564",
    ] {
        assert!(md.contains(needle), "{needle:?} missing from:\n{md}");
    }
    assert!(!md.contains("only the first 30000 files were read"), "{md}");
    // A scope with no application in it needs no end-to-end harness; the unscoped scan of the
    // same repository is cut and does.
    assert!(!d.needs_e2e_harness);
    let unscoped = scan(&root).unwrap();
    assert!(unscoped.truncated && unscoped.needs_e2e_harness);
    assert_eq!(prism_core::import::dossier_stem(Some("d1")), "dossier-d1");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn importing_a_very_large_repository_without_a_scope_stops_and_says_how_to_make_one() {
    let root = big_repo();
    let planner = planner("Real-app end-to-end harness");
    let err = import(&root, &["--dry-run"], &planner)
        .unwrap_err()
        .to_string();
    for needle in [
        "30563 tracked files",
        "30000",
        "prism scope new",
        "--scope <id>",
    ] {
        assert!(err.contains(needle), "{needle:?} missing from {err}");
    }
    assert!(
        planner.steps().is_empty(),
        "nothing was planned or paid for"
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_path_filter_bypasses_the_scope_requirement_and_the_stop_names_it() {
    let root = big_repo();
    let planner = planner("Real-app end-to-end harness");
    let err = import(&root, &["--dry-run"], &planner)
        .unwrap_err()
        .to_string();
    assert!(err.contains("--path <folder>"), "{err}");
    let out = import(&root, &["--dry-run", "--path", "drivers/d1"], &planner);
    let text = match &out {
        Ok(o) => o.clone(),
        Err(e) => e.to_string(),
    };
    assert!(
        !text.contains("tracked files, more than"),
        "a path filter is not stopped: {text}"
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn importing_with_a_scope_reads_the_scope_plans_in_it_and_tags_the_plan() {
    let root = big_repo();
    write(
        &root,
        ".prism/scopes/d1.toml",
        "id = \"d1\"\nname = \"Driver one\"\nchange = [\"drivers/d1\"]\nread = [\"docs\"]\n\n[checks]\nticket = [\"make -C drivers/d1\"]\n",
    );
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "scope"]);
    let planner = planner("Real-app end-to-end harness");
    let out = import(&root, &["--scope", "d1", "--skip-suggestions"], &planner).unwrap();
    assert!(
        out.contains("Project dossier: .prism/import/dossier-d1.md"),
        "{out}"
    );
    let dossier = std::fs::read_to_string(root.join(".prism/import/dossier-d1.md")).unwrap();
    assert!(!dossier.contains("only the first 30000 files were read"));
    assert!(dossier.contains("## Scope: Driver one"), "{dossier}");
    let outline = planner.prompt("outline");
    assert!(
        outline.contains("PRISM may change: drivers/d1") && !outline.contains("{{"),
        "the planner receives the scope block:\n{outline}"
    );
    let dag = TicketDag::load_from_file(root.join(".prism/tickets-dag.json")).unwrap();
    assert!(!dag.tickets.is_empty());
    assert!(dag.tickets.iter().all(|t| t.scope.as_deref() == Some("d1")));
    assert!(dag
        .tickets
        .iter()
        .all(|t| t.gate_commands == vec!["make -C drivers/d1".to_string()]));
    assert!(dag
        .milestones
        .iter()
        .all(|m| m.scope.as_deref() == Some("d1")));
    let _ = std::fs::remove_dir_all(root);
}

#[path = "support/tempdir.rs"]
mod tempdir;
