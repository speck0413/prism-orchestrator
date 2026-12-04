//! Importing an existing project: a deterministic scan of a folder (no agent) that produces the
//! "project dossier" the plan pipeline starts from.
//!
//! The scan collects what the folder already says about itself: documentation, manifests, the
//! build/test/lint/launch commands found in them and in the CI files, the tests (and whether the
//! end-to-end specs drive the real app), the top-level tree, the languages and a short git log.
//! The dossier is written to `.prism/import/dossier.json` and `.md`; the Markdown is rendered
//! from the template `plan/import-dossier.md`, so no wording lives in Rust. Files that may hold
//! secrets are never read: only their count is reported.

use crate::dag::Conventions;
use crate::prompts::{row, Data};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// Workspace-relative folder of the import files.
pub const IMPORT_REL_DIR: &str = ".prism/import";

/// Most files the scan looks at (a safety limit); the files past it are counted per top-level
/// folder in the dossier, never dropped silently.
pub const MAX_FILES: usize = 30_000;
/// Most case-collision examples kept in the dossier.
const MAX_CASE_EXAMPLES: usize = 20;
/// Deepest folder level the scan descends to.
const MAX_DEPTH: usize = 12;
/// Bytes read from the start of each documentation file.
pub const DOC_BYTES: usize = 6_000;
/// Documentation files kept.
const MAX_DOCS: usize = 12;
/// Git subjects kept.
const MAX_COMMITS: usize = 20;
/// Lines of the top-level tree.
const MAX_TREE_LINES: usize = 150;

pub const SKIP_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "dist",
    "build",
    "out",
    ".next",
    ".nuxt",
    ".svelte-kit",
    ".turbo",
    ".cache",
    ".venv",
    "venv",
    "env",
    "__pycache__",
    ".tox",
    ".mypy_cache",
    ".pytest_cache",
    ".gradle",
    ".idea",
    ".vscode",
    "vendor",
    "coverage",
    "test-results",
    "playwright-report",
    ".prism",
];

/// A detected command: what it is for (`setup`, `build`, `test`, `lint`, `e2e`, `launch`), the
/// command line and where it was found.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectedCommand {
    pub role: String,
    pub command: String,
    pub source: String,
}

/// A manifest file and a few facts from it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub path: String,
    pub kind: String,
    pub summary: Vec<String>,
}

/// The start of a documentation file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocExcerpt {
    pub path: String,
    pub text: String,
    pub truncated: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LanguageCount {
    pub name: String,
    pub files: usize,
}

/// What the scan found about the tests.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestSummary {
    /// Every test file found (end-to-end specs included).
    pub test_files: usize,
    /// Folders that hold tests, most files first.
    pub folders: Vec<String>,
    /// Test frameworks named by the manifests.
    pub runners: Vec<String>,
    /// File naming patterns, most common first.
    pub naming: Vec<String>,
    /// Globs of the end-to-end specs.
    pub e2e_globs: Vec<String>,
    pub e2e_total: usize,
    /// End-to-end specs that drive the real app.
    pub e2e_real: usize,
    /// End-to-end specs that drive a stand-in (a mocked backend or IPC).
    pub e2e_stand_in: usize,
    pub stand_in_files: Vec<String>,
}

/// Why a file was left out of the scan (see [`LeftOut`]).
pub const LEFT_OUT_FILTER: &str = "outside the folders you chose";
pub const LEFT_OUT_LIMIT: &str = "past the safety limit";
pub const LEFT_OUT_IGNORED: &str = "an ignored folder (build output, dependencies, caches)";

/// Files the scan did not read: how many, from which top-level folder, and why.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeftOut {
    /// The top-level folder (`(top level)` for files in the root).
    pub folder: String,
    pub files: usize,
    pub why: String,
}

/// What to scan: the whole folder, or only the given repo-relative folders or globs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScanOptions {
    /// Repo-relative folders (`drivers/net`) or globs (`drivers/**/*.c`); empty = everything.
    pub paths: Vec<String>,
    /// Import for one scope of a very large repository: the scan reads the scope's `change` and
    /// `read` folders plus the files at the top level, and the dossier describes the scope.
    #[serde(default)]
    pub scope: Option<ScopeFacts>,
}

/// What the dossier and the planner prompts say about a scope.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScopeFacts {
    pub id: String,
    pub name: String,
    /// What PRISM may change.
    pub change: Vec<String>,
    /// What agents may read but not change.
    pub read: Vec<String>,
    /// The scope's own checks.
    #[serde(default)]
    pub setup: Vec<String>,
    #[serde(default)]
    pub ticket: Vec<String>,
    #[serde(default)]
    pub milestone: Vec<String>,
}

impl ScopeFacts {
    pub fn of(scope: &crate::scope::Scope) -> Self {
        Self {
            id: scope.id.clone(),
            name: scope.display_name().to_string(),
            change: scope.change.clone(),
            read: scope.read.clone(),
            setup: scope.checks.setup.clone(),
            ticket: scope.checks.ticket.clone(),
            milestone: scope.checks.milestone.clone(),
        }
    }

    /// One line per kind of check the scope has (`setup: ...`, `ticket: ...`, `milestone: ...`).
    pub fn check_lines(&self) -> Vec<String> {
        [
            ("setup", &self.setup),
            ("ticket", &self.ticket),
            ("milestone", &self.milestone),
        ]
        .into_iter()
        .filter(|(_, list)| !list.is_empty())
        .map(|(kind, list)| format!("{kind}: {}", list.join("; ")))
        .collect()
    }

    /// The values of the scope card of the planner prompts (`plan/scope-card.md`); `scope.id` is
    /// empty without a scope, so a template can test it.
    pub fn prompt_data(
        data: crate::prompts::Data,
        facts: Option<&ScopeFacts>,
    ) -> crate::prompts::Data {
        let join = |f: fn(&ScopeFacts) -> String| facts.map(f).unwrap_or_default();
        data.set("scope.id", join(|f| f.id.clone()))
            .set("scope.name", join(|f| f.name.clone()))
            .set("scope.change", join(|f| f.change.join(", ")))
            .set("scope.read", join(|f| f.read.join(", ")))
            .set("scope.checks_setup", join(|f| f.setup.join(" && ")))
            .set("scope.checks_ticket", join(|f| f.ticket.join(" && ")))
            .set("scope.checks_milestone", join(|f| f.milestone.join(" && ")))
    }
}

impl ScanOptions {
    pub fn with_paths<S: AsRef<str>>(paths: &[S]) -> Self {
        Self {
            paths: normalize_paths(paths),
            scope: None,
        }
    }

    /// Scan for one scope: its `change` and `read` folders and the top-level files.
    pub fn for_scope(scope: &crate::scope::Scope) -> Self {
        let mut paths = scope.change.clone();
        paths.extend(scope.read.iter().cloned());
        Self {
            paths: normalize_paths(&paths),
            scope: Some(ScopeFacts::of(scope)),
        }
    }
}

/// The scan options of a request: the scope's when it names one that exists in `root`, else the
/// plain `paths` filter.
pub fn scan_options_for(
    root: &Path,
    paths: &[String],
    scope_id: Option<&str>,
) -> Result<ScanOptions, String> {
    match scope_id {
        Some(id) => {
            let scope = crate::scope::load(root, id)?.normalized();
            Ok(ScanOptions::for_scope(&scope))
        }
        None => Ok(ScanOptions::with_paths(paths)),
    }
}

/// Tag the plan of an imported scope: its milestones and tickets carry the scope, and a ticket
/// with no checks of its own gets the scope's.
pub fn tag_plan_with_scope(
    dag: &mut crate::dag::TicketDag,
    root: &Path,
    scope_id: &str,
) -> Result<(), String> {
    let scope = crate::scope::load(root, scope_id)?;
    for milestone in &mut dag.milestones {
        milestone.scope = Some(scope_id.to_string());
    }
    for ticket in &mut dag.tickets {
        ticket.scope = Some(scope_id.to_string());
        if ticket.gate_commands.is_empty() {
            ticket.gate_commands = scope.checks.ticket.clone();
        }
    }
    Ok(())
}

/// The number of tracked files at `HEAD` (0 when `root` is not a repository).
pub fn tracked_file_count(root: &Path) -> usize {
    crate::gitread::head_paths(root).map_or(0, |p| p.len())
}

/// Why an import or planning pass of a very large repository stops until a scope is chosen;
/// `None` when a scope is given, an explicit path filter already bounds the scan (`import
/// --path`), the repository is not that large or is not a repository.
pub fn scope_required_message(
    root: &Path,
    config: &crate::config::PrismConfig,
    scope_id: Option<&str>,
    import_paths: &[String],
) -> Option<String> {
    if scope_id.is_some() || !normalize_paths(import_paths).is_empty() {
        return None;
    }
    let limit = crate::scope::config_of(config).required_above();
    let count = tracked_file_count(root);
    if count <= limit {
        return None;
    }
    Some(format!(
        "This repository has {count} tracked files, more than the {limit} PRISM reads in one piece. \
Work on one part at a time: a scope names what PRISM may change, what it may only read and how to check it.\n\
  1. Create one: prism scope new <id> --name \"<what it is>\" --change <folder> [--read <folder>] [--build <folder>] [--check \"<command>\"]\n\
  2. Try it:     prism scope check <id>\n\
  3. Run this command again with --scope <id>.\n\
`prism scope list` shows the scopes that exist."
    ))
}

/// Trim, drop `./` and trailing `/`, and drop empty entries and duplicates.
pub fn normalize_paths<S: AsRef<str>>(paths: &[S]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for p in paths {
        let p = p
            .as_ref()
            .trim()
            .replace('\\', "/")
            .trim_start_matches("./")
            .trim_end_matches('/')
            .to_string();
        if !p.is_empty() && !out.contains(&p) {
            out.push(p);
        }
    }
    out
}

/// The project dossier.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dossier {
    pub name: String,
    pub root: String,
    /// `app`, `cli`, `library` or `unknown`.
    pub kind: String,
    /// Frameworks and tools named by the manifests.
    pub stack: Vec<String>,
    pub languages: Vec<LanguageCount>,
    pub manifests: Vec<Manifest>,
    pub docs: Vec<DocExcerpt>,
    pub commands: Vec<DetectedCommand>,
    pub tests: TestSummary,
    /// Layout the plan inherits (source roots, test location and naming, entry points,
    /// end-to-end globs).
    pub conventions: Conventions,
    pub tree: Vec<String>,
    pub recent_commits: Vec<String>,
    /// Number of files left unread because they may hold secrets.
    pub skipped_sensitive: usize,
    /// More than [`MAX_FILES`] files: the counts are lower bounds.
    #[serde(default)]
    pub truncated: bool,
    /// The files came from `git ls-files` (tracked and untracked, ignored ones left out).
    #[serde(default)]
    pub via_git: bool,
    /// The folders or globs the scan was limited to (empty = the whole folder).
    #[serde(default)]
    pub paths: Vec<String>,
    /// Files that were candidates (not secrets), before the filter and the limits.
    #[serde(default)]
    pub total_files: usize,
    /// Files the scan read.
    #[serde(default)]
    pub scanned_files: usize,
    /// Every file left out, per top-level folder and reason.
    #[serde(default)]
    pub left_out: Vec<LeftOut>,
    /// Pairs of paths that differ only by letter case (they break on Windows and macOS).
    #[serde(default)]
    pub case_collisions: Vec<String>,
    /// How many collisions there are in all (`case_collisions` keeps the first few).
    #[serde(default)]
    pub case_collision_total: usize,
    /// True when no end-to-end spec drives the real app and the project is not a library: the
    /// first change of the plan builds one.
    pub needs_e2e_harness: bool,
    /// The scope this dossier was made for (a very large repository, one part at a time).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<ScopeFacts>,
    /// Where the scope sits: the top two levels of the whole repository with file counts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repo_tree: Vec<String>,
    /// What kind of project this looks like and the flow to suggest (path based, see
    /// [`crate::detect`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detection: Option<crate::detect::Detection>,
}

impl Dossier {
    /// The commands of one role, in the order found.
    pub fn commands_for(&self, role: &str) -> Vec<&DetectedCommand> {
        self.commands.iter().filter(|c| c.role == role).collect()
    }

    /// The commands PRISM runs before a change is merged: the build, the lint checks, the unit
    /// tests and the end-to-end command, each role's detected commands (one for build, test and
    /// e2e; the manifest's own lint checks, else the first from the CI files).
    pub fn gate_commands(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut push = |c: &str| {
            if !out.iter().any(|x| x == c) {
                out.push(c.to_string());
            }
        };
        if let Some(c) = self.commands_for("build").first() {
            push(&c.command);
        }
        let lint = self.commands_for("lint");
        let manifest_lint: Vec<_> = lint
            .iter()
            .filter(|c| !c.source.starts_with(".github"))
            .collect();
        if manifest_lint.is_empty() {
            if let Some(c) = lint.first() {
                push(&c.command);
            }
        } else {
            for c in manifest_lint.into_iter().take(3) {
                push(&c.command);
            }
        }
        if let Some(c) = self.commands_for("test").first() {
            push(&c.command);
        }
        if let Some(c) = self.commands_for("e2e").first() {
            push(&c.command);
        }
        out
    }

    /// What prepares a fresh checkout.
    pub fn setup_commands(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for c in self.commands_for("setup") {
            if !out.contains(&c.command) {
                out.push(c.command.clone());
            }
        }
        out
    }

    /// Values for the template `plan/import-dossier.md`. `doc_chars` caps each documentation
    /// excerpt and `max_docs` how many are shown.
    pub fn data(&self, doc_chars: usize, max_docs: usize) -> Data {
        let t = &self.tests;
        Data::new()
            .set("d.name", self.name.clone())
            .set("d.kind", self.kind.clone())
            .set("d.stack", self.stack.join(", "))
            .rows(
                "d.languages",
                self.languages
                    .iter()
                    .map(|l| row([("name", l.name.clone()), ("files", l.files.to_string())]))
                    .collect(),
            )
            .rows(
                "d.manifests",
                self.manifests
                    .iter()
                    .map(|m| {
                        row([
                            ("path", m.path.clone()),
                            ("kind", m.kind.clone()),
                            ("summary", m.summary.join("; ")),
                        ])
                    })
                    .collect(),
            )
            .rows(
                "d.commands",
                self.commands
                    .iter()
                    .map(|c| {
                        row([
                            ("role", c.role.clone()),
                            ("command", c.command.clone()),
                            ("source", c.source.clone()),
                        ])
                    })
                    .collect(),
            )
            .set("d.gate_commands", self.gate_commands().join(" && "))
            .set("d.test_files", t.test_files.to_string())
            .set("d.test_folders", t.folders.join(", "))
            .set("d.test_runners", t.runners.join(", "))
            .set("d.test_naming", t.naming.join(", "))
            .set("d.e2e_globs", t.e2e_globs.join(", "))
            .set("d.e2e_total", t.e2e_total.to_string())
            .set("d.e2e_real", t.e2e_real.to_string())
            .set("d.e2e_stand_in", t.e2e_stand_in.to_string())
            .set("d.stand_in_files", t.stand_in_files.join(", "))
            .flag("d.needs_e2e_harness", self.needs_e2e_harness)
            .set("d.source_roots", self.conventions.source_roots.join(", "))
            .set("d.test_location", self.conventions.test_location.clone())
            .set("d.entry_points", self.conventions.entry_points.join(", "))
            .rows(
                "d.tree",
                self.tree
                    .iter()
                    .map(|l| row([("line", l.clone())]))
                    .collect(),
            )
            .rows(
                "d.commits",
                self.recent_commits
                    .iter()
                    .map(|l| row([("subject", l.clone())]))
                    .collect(),
            )
            .rows(
                "d.docs",
                self.docs
                    .iter()
                    .take(max_docs)
                    .map(|d| {
                        let text: String = d.text.chars().take(doc_chars).collect();
                        let cut = d.truncated || d.text.chars().count() > doc_chars;
                        row([
                            ("path", d.path.clone()),
                            ("text", text.trim_end().to_string()),
                            ("cut", if cut { "true" } else { "" }.to_string()),
                        ])
                    })
                    .collect(),
            )
            .set("d.skipped", self.skipped_sensitive.to_string())
            .flag("d.truncated", self.truncated)
            .flag("d.via_git", self.via_git)
            .set("d.paths", self.paths.join(", "))
            .set("d.total_files", self.total_files.to_string())
            .set("d.scanned_files", self.scanned_files.to_string())
            .set("d.max_files", MAX_FILES.to_string())
            .flag("d.left_out_any", !self.left_out.is_empty())
            .set(
                "d.left_out_total",
                self.left_out
                    .iter()
                    .map(|l| l.files)
                    .sum::<usize>()
                    .to_string(),
            )
            .rows(
                "d.left_out",
                self.left_out
                    .iter()
                    .map(|l| {
                        row([
                            ("folder", l.folder.clone()),
                            ("files", l.files.to_string()),
                            ("why", l.why.clone()),
                        ])
                    })
                    .collect(),
            )
            .flag("d.scoped", self.scope.is_some())
            .set(
                "d.scope_id",
                self.scope
                    .as_ref()
                    .map(|f| f.id.clone())
                    .unwrap_or_default(),
            )
            .set(
                "d.scope_name",
                self.scope
                    .as_ref()
                    .map(|f| f.name.clone())
                    .unwrap_or_default(),
            )
            .set(
                "d.scope_change",
                self.scope
                    .as_ref()
                    .map(|f| f.change.join(", "))
                    .unwrap_or_default(),
            )
            .set(
                "d.scope_read",
                self.scope
                    .as_ref()
                    .map(|f| f.read.join(", "))
                    .unwrap_or_default(),
            )
            .rows(
                "d.scope_checks",
                self.scope
                    .as_ref()
                    .map(|f| {
                        f.check_lines()
                            .into_iter()
                            .map(|c| row([("line", c)]))
                            .collect()
                    })
                    .unwrap_or_default(),
            )
            .rows(
                "d.repo_tree",
                self.repo_tree
                    .iter()
                    .map(|l| row([("line", l.clone())]))
                    .collect(),
            )
            .set("d.case_total", self.case_collision_total.to_string())
            .rows(
                "d.case_collisions",
                self.case_collisions
                    .iter()
                    .map(|c| row([("pair", c.clone())]))
                    .collect(),
            )
    }

    /// The dossier as Markdown (template `plan/import-dossier.md` of `prompt_root`).
    pub fn markdown(&self, prompt_root: &Path, doc_chars: usize, max_docs: usize) -> String {
        crate::prompts::render(
            prompt_root,
            "plan/import-dossier",
            &self.data(doc_chars, max_docs),
        )
    }
}

// ---------------------------------------------------------------------------------------------
// The folder
// ---------------------------------------------------------------------------------------------

/// Whether `root` is a PRISM project already: it has a `prism.config.toml` or a ticket DAG
/// (`.prism/tickets-dag.json`, or `tickets-dag.json` in the root). A `.prism` folder that holds
/// only factory files (prompts, agents, caches, state), as an older build left behind just by
/// opening a folder, does not count; neither do leftovers of an unfinished import.
pub fn is_prism_project(root: &Path) -> bool {
    root.join("prism.config.toml").is_file()
        || root.join(".prism").join("tickets-dag.json").is_file()
        || root.join("tickets-dag.json").is_file()
}

/// Whether `root` can be imported: a folder, not a PRISM project unless `force`.
pub fn check_importable(root: &Path, force: bool) -> Result<(), String> {
    if !root.is_dir() {
        return Err(format!("{} is not a folder", root.display()));
    }
    if !force && is_prism_project(root) {
        return Err(format!(
            "{} is already a PRISM project (it has a prism.config.toml or a tickets-dag.json). Open it instead; to import it anyway, rerun with --force.",
            root.display()
        ));
    }
    Ok(())
}

/// Where the specification of an imported project is written: `docs/PRD.md` unless a file is
/// there already, then `docs/PRISM-SPEC.md`.
pub fn spec_path(root: &Path) -> String {
    if root.join(crate::config::DEFAULT_SPEC_PATH).exists() {
        "docs/PRISM-SPEC.md".to_string()
    } else {
        crate::config::DEFAULT_SPEC_PATH.to_string()
    }
}

/// Write the dossier next to the plan: `.prism/import/dossier.json` and `.md`.
/// File name (without extension) of a dossier in `.prism/import/`: `dossier`, or
/// `dossier-<scope id>` for one made for a scope.
pub fn dossier_stem(scope_id: Option<&str>) -> String {
    match scope_id {
        Some(id) => format!("dossier-{id}"),
        None => "dossier".to_string(),
    }
}

pub fn write_dossier(root: &Path, dossier: &Dossier) -> Result<(), String> {
    let dir = root.join(IMPORT_REL_DIR);
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("failed to create {}: {e}", dir.display()))?;
    crate::prompts::ensure_files(root);
    crate::design::ensure_files(root);
    let json = serde_json::to_string_pretty(dossier).map_err(|e| e.to_string())?;
    let stem = dossier_stem(dossier.scope.as_ref().map(|f| f.id.as_str()));
    std::fs::write(dir.join(format!("{stem}.json")), format!("{json}\n"))
        .map_err(|e| e.to_string())?;
    std::fs::write(
        dir.join(format!("{stem}.md")),
        dossier.markdown(root, DOC_BYTES, MAX_DOCS),
    )
    .map_err(|e| e.to_string())
}

/// Add PRISM's runtime folders to the project's own `.gitignore` (a new project gets its own
/// file from the plan; an imported one keeps its file and only gains what is missing).
pub fn ensure_prism_ignores(root: &Path) {
    let path = root.join(".gitignore");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return;
    };
    let missing: Vec<&str> = [
        ".prism/worktrees/",
        ".prism/state/",
        ".prism/cache/",
        ".prism/skills/",
    ]
    .into_iter()
    .filter(|p| !text.lines().any(|l| l.trim() == *p))
    .collect();
    if missing.is_empty() {
        return;
    }
    let mut out = text;
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str("\n# PRISM runtime\n");
    for p in missing {
        out.push_str(p);
        out.push('\n');
    }
    let _ = std::fs::write(path, out);
}

// ---------------------------------------------------------------------------------------------
// Scan
// ---------------------------------------------------------------------------------------------

/// Whether a file name may hold secrets; such files are never read.
fn is_sensitive(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n == ".env"
        || n.starts_with(".env.")
        || n.ends_with(".env")
        || n.ends_with(".pem")
        || n.ends_with(".key")
        || n.ends_with(".p12")
        || n.ends_with(".pfx")
        || n.ends_with(".jks")
        || n.ends_with(".keystore")
        || n.starts_with("id_rsa")
        || n.starts_with("id_ed25519")
        || n.starts_with("id_ecdsa")
        || n.contains("credentials")
        || n.contains("secret")
        || n == ".npmrc"
        || n == ".netrc"
        || n == ".pypirc"
        || n == "htpasswd"
        || n == ".htpasswd"
}

/// The files a scan reads and the files it left out.
#[derive(Default)]
struct Files {
    /// Relative paths with forward slashes.
    list: Vec<String>,
    sensitive: usize,
    /// Candidates (not secrets), before the filter and the limits.
    total: usize,
    /// (reason, top-level folder) -> files.
    left_out: BTreeMap<(&'static str, String), usize>,
    /// The folders or globs the scan is limited to.
    paths: Vec<String>,
    /// With `paths`: files at the top level of the repository are read too (a scope's scan).
    top_level: bool,
    via_git: bool,
    /// Every path seen, for the case-collision check (git mode keeps the tracked ones).
    all: Vec<String>,
}

/// The top-level folder of a repo-relative path.
fn top_folder(rel: &str) -> String {
    match rel.split_once('/') {
        Some((top, _)) => top.to_string(),
        None => "(top level)".to_string(),
    }
}

/// Whether `rel` lies in one of the folders or matches one of the globs of `paths`: a glob that
/// matches a folder takes everything below it.
fn in_paths(paths: &[String], rel: &str) -> bool {
    if paths.is_empty() {
        return true;
    }
    let mut end = 0;
    for part in rel.split('/') {
        end += part.len();
        let prefix = &rel[..end];
        if paths
            .iter()
            .any(|p| crate::real_app::glob_matches(p, prefix))
        {
            return true;
        }
        end += 1;
    }
    false
}

impl Files {
    fn leave_out(&mut self, why: &'static str, rel: &str) {
        *self.left_out.entry((why, top_folder(rel))).or_default() += 1;
    }

    /// Take one file of the project into the scan, or count it as left out.
    fn accept(&mut self, rel: String) {
        if is_sensitive(file_name(&rel)) {
            self.sensitive += 1;
            return;
        }
        self.total += 1;
        if !in_paths(&self.paths, &rel) && !(self.top_level && !rel.contains('/')) {
            self.leave_out(LEFT_OUT_FILTER, &rel);
        } else if self.list.len() >= MAX_FILES {
            self.leave_out(LEFT_OUT_LIMIT, &rel);
        } else {
            self.list.push(rel);
        }
    }

    fn left_out_rows(&self) -> Vec<LeftOut> {
        let mut rows: Vec<LeftOut> = self
            .left_out
            .iter()
            .map(|((why, folder), files)| LeftOut {
                folder: folder.clone(),
                files: *files,
                why: (*why).to_string(),
            })
            .collect();
        rows.sort_by(|a, b| {
            a.why
                .cmp(&b.why)
                .then(b.files.cmp(&a.files))
                .then(a.folder.cmp(&b.folder))
        });
        rows
    }
}

fn walk(root: &Path, dir: &Path, depth: usize, out: &mut Files) {
    if depth > MAX_DEPTH {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_symlink() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if kind.is_dir() {
            if !SKIP_DIRS.contains(&name.as_str()) {
                walk(root, &entry.path(), depth + 1, out);
            }
        } else if kind.is_file() {
            if let Ok(rel) = entry.path().strip_prefix(root) {
                out.accept(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
}

/// The files of a git repository: tracked ones plus untracked ones that are not ignored (one
/// `git ls-files` call, so a huge tree costs no directory walk). `None` when git cannot say.
fn git_files(root: &Path, out: &mut Files) -> Option<()> {
    if !root.join(".git").exists() {
        return None;
    }
    let output = git_output(
        root,
        &[
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ],
    )
    .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut seen = std::collections::HashSet::new();
    for rel in text.split('\0').filter(|p| !p.is_empty()) {
        if !seen.insert(rel) {
            continue;
        }
        out.all.push(rel.to_string());
        let dirs: Vec<&str> = rel.split('/').collect();
        let dirs = &dirs[..dirs.len() - 1];
        if dirs.iter().any(|d| matches!(*d, ".git" | ".prism")) || dirs.len() > MAX_DEPTH {
            continue;
        }
        if dirs.iter().any(|d| SKIP_DIRS.contains(d)) {
            if !is_sensitive(file_name(rel)) {
                out.total += 1;
                out.leave_out(LEFT_OUT_IGNORED, rel);
            }
            continue;
        }
        out.accept(rel.to_string());
    }
    out.via_git = true;
    Some(())
}

/// The case collisions among the files of the git repository at `root` (`git ls-files`: tracked
/// and untracked ones that are not ignored). `None` when it is not a repository or git fails.
pub fn repository_case_collisions(root: &Path) -> Option<(Vec<String>, usize)> {
    let mut files = Files::default();
    git_files(root, &mut files)?;
    Some(case_collisions(&files.all))
}

/// Pairs of paths that differ only by letter case, in any folder or file name: both cannot
/// exist on Windows or macOS. Returns the first few as `a  and  b` plus how many there are.
pub fn case_collisions(paths: &[String]) -> (Vec<String>, usize) {
    use std::collections::{HashMap, HashSet};
    let mut first: HashMap<String, String> = HashMap::new();
    let mut seen: HashSet<&str> = HashSet::new();
    let mut found: Vec<String> = Vec::new();
    let mut total = 0;
    for path in paths {
        let mut end = 0;
        let mut parent_collides = false;
        for part in path.split('/') {
            end += part.len();
            let prefix = &path[..end];
            end += 1;
            if !seen.insert(prefix) {
                continue;
            }
            let key = prefix.to_lowercase();
            match first.get(&key) {
                Some(other) if other != prefix => {
                    if !parent_collides {
                        total += 1;
                        if found.len() < MAX_CASE_EXAMPLES {
                            found.push(format!("{other}  and  {prefix}"));
                        }
                    }
                    parent_collides = true;
                }
                Some(_) => {}
                None => {
                    first.insert(key, prefix.to_string());
                }
            }
        }
    }
    (found, total)
}

/// The first `limit` bytes of a text file (lossy), and whether the file is longer.
fn read_head(path: &Path, limit: usize) -> Option<(String, bool)> {
    use std::io::Read;
    let file = std::fs::File::open(path).ok()?;
    let mut buf = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut buf).ok()?;
    if buf.contains(&0) {
        return None;
    }
    let cut = buf.len() > limit;
    buf.truncate(limit);
    Some((String::from_utf8_lossy(&buf).to_string(), cut))
}

/// A line with the value of anything that looks like a credential replaced.
fn redact_line(line: &str) -> String {
    let lower = line.to_ascii_lowercase();
    let keyed = [
        "api_key", "apikey", "api-key", "secret", "token", "password", "passwd",
    ]
    .iter()
    .any(|k| lower.contains(k));
    if keyed {
        if let Some(at) = line.find(['=', ':']) {
            let value = line[at + 1..].trim().trim_matches(['"', '\'', '`']);
            if value.len() >= 12 && !value.contains(' ') && !value.starts_with("${") {
                return format!("{}[redacted]", &line[..=at]);
            }
        }
    }
    let long_token = line.split_whitespace().any(|w| {
        let w = w.trim_matches(['"', '\'', '`', ',', ';']);
        (w.starts_with("sk-") && w.len() > 20)
            || (w.starts_with("ghp_") && w.len() > 20)
            || (w.starts_with("xox") && w.len() > 20)
            || (w.starts_with("AKIA") && w.len() == 20)
    });
    if long_token {
        return "[redacted]".to_string();
    }
    line.to_string()
}

fn redact(text: &str) -> String {
    text.lines().map(redact_line).collect::<Vec<_>>().join("\n")
}

fn lang_of(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "rs" => "Rust",
        "ts" | "tsx" | "mts" | "cts" => "TypeScript",
        "js" | "jsx" | "mjs" | "cjs" => "JavaScript",
        "py" => "Python",
        "go" => "Go",
        "java" => "Java",
        "kt" | "kts" => "Kotlin",
        "swift" => "Swift",
        "c" | "h" => "C",
        "cc" | "cpp" | "cxx" | "hpp" => "C++",
        "cs" => "C#",
        "rb" => "Ruby",
        "php" => "PHP",
        "dart" => "Dart",
        "ex" | "exs" => "Elixir",
        "lua" => "Lua",
        "sh" | "bash" => "Shell",
        "css" | "scss" | "sass" | "less" => "CSS",
        "html" | "htm" => "HTML",
        "vue" => "Vue",
        "svelte" => "Svelte",
        _ => return None,
    })
}

fn file_name(rel: &str) -> &str {
    rel.rsplit('/').next().unwrap_or(rel)
}

fn parent(rel: &str) -> &str {
    rel.rsplit_once('/').map(|(p, _)| p).unwrap_or("")
}

/// The naming pattern of a test file, if it is one.
fn test_pattern(rel: &str) -> Option<String> {
    let name = file_name(rel);
    let lower = name.to_ascii_lowercase();
    // `vitest.e2e.config.ts` configures tests; it is not one.
    if lower.contains(".config.") {
        return None;
    }
    for marker in [".test.", ".spec.", ".e2e."] {
        if let Some(at) = lower.find(marker) {
            let ext = &lower[at + marker.len()..];
            if !ext.is_empty() && !ext.contains('/') {
                return Some(format!("*{marker}{ext}"));
            }
        }
    }
    if lower.ends_with("_test.go") {
        return Some("*_test.go".into());
    }
    if lower.ends_with(".py") && lower.starts_with("test_") {
        return Some("test_*.py".into());
    }
    if lower.ends_with("_test.py") {
        return Some("*_test.py".into());
    }
    if lower.ends_with("_test.rs") {
        return Some("*_test.rs".into());
    }
    let in_tests_dir = rel
        .split('/')
        .rev()
        .skip(1)
        .any(|d| d == "tests" || d == "test");
    if in_tests_dir
        && (lower.ends_with(".rs") || lower.ends_with(".java") || lower.ends_with(".kt"))
    {
        let ext = lower.rsplit('.').next().unwrap_or("rs");
        return Some(format!("tests/*.{ext}"));
    }
    None
}

fn top_counts(counts: BTreeMap<String, usize>, n: usize) -> Vec<String> {
    let mut v: Vec<(String, usize)> = counts.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    v.into_iter().take(n).map(|(k, _)| k).collect()
}

// ---- manifests and commands --------------------------------------------------------------

struct Found {
    commands: Vec<DetectedCommand>,
    manifests: Vec<Manifest>,
    stack: Vec<String>,
    runners: Vec<String>,
    members: Vec<String>,
    /// Hints for the project kind.
    app: bool,
    cli: bool,
    library: bool,
    /// The folder the Playwright config names for its specs.
    playwright_dir: Option<String>,
}

impl Found {
    fn command(&mut self, role: &str, command: &str, source: &str) {
        let command = command.trim();
        if command.is_empty()
            || self
                .commands
                .iter()
                .any(|c| c.role == role && c.command == command)
        {
            return;
        }
        self.commands.push(DetectedCommand {
            role: role.to_string(),
            command: command.to_string(),
            source: source.to_string(),
        });
    }

    fn stack(&mut self, name: &str) {
        if !self.stack.iter().any(|s| s == name) {
            self.stack.push(name.to_string());
        }
    }

    fn runner(&mut self, name: &str) {
        if !self.runners.iter().any(|s| s == name) {
            self.runners.push(name.to_string());
        }
    }
}

/// The role of a package script or Makefile target.
fn script_role(name: &str) -> Option<&'static str> {
    match name {
        "build" | "compile" | "build:all" => Some("build"),
        "test" | "test:unit" | "test:ci" | "unit" | "tests" => Some("test"),
        "lint" | "lint:ci" | "lint:js" | "typecheck" | "type-check" | "tsc" | "check"
        | "check:types" | "format:check" => Some("lint"),
        "e2e" | "test:e2e" | "e2e:test" | "test:playwright" | "playwright" | "cypress" => {
            Some("e2e")
        }
        "start" | "dev" | "serve" | "preview" => Some("launch"),
        _ => None,
    }
}

fn package_manager(files: &[String]) -> &'static str {
    let has = |n: &str| files.iter().any(|f| f == n);
    if has("pnpm-lock.yaml") {
        "pnpm"
    } else if has("yarn.lock") {
        "yarn"
    } else {
        "npm"
    }
}

fn run_script(pm: &str, script: &str) -> String {
    match (pm, script) {
        (_, "test") => format!("{pm} test"),
        (_, "start") if pm != "yarn" => format!("{pm} start"),
        ("yarn", s) => format!("yarn {s}"),
        (pm, s) => format!("{pm} run {s}"),
    }
}

fn names(map: Option<&serde_json::Map<String, serde_json::Value>>) -> Vec<String> {
    map.map(|m| m.keys().cloned().collect()).unwrap_or_default()
}

fn scan_package_json(root: &Path, rel: &str, files: &[String], at_root: bool, found: &mut Found) {
    let Some((text, _)) = read_head(&root.join(rel), 400_000) else {
        return;
    };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) else {
        return;
    };
    let mut summary = Vec::new();
    if let Some(name) = json.get("name").and_then(|v| v.as_str()) {
        summary.push(format!("name: {name}"));
    }
    let scripts = json.get("scripts").and_then(|v| v.as_object());
    let script_names = names(scripts);
    if !script_names.is_empty() {
        summary.push(format!("scripts: {}", script_names.join(", ")));
    }
    let mut deps: Vec<String> = names(json.get("dependencies").and_then(|v| v.as_object()));
    deps.extend(names(
        json.get("devDependencies").and_then(|v| v.as_object()),
    ));
    let has_dep = |d: &str| deps.iter().any(|x| x == d);
    if !deps.is_empty() {
        let shown: Vec<_> = deps.iter().take(15).cloned().collect();
        summary.push(format!("dependencies: {}", shown.join(", ")));
    }
    found.manifests.push(Manifest {
        path: rel.to_string(),
        kind: "package.json".into(),
        summary,
    });
    for (dep, label, kind) in [
        ("typescript", "TypeScript", ""),
        ("react", "React", "app"),
        ("vue", "Vue", "app"),
        ("svelte", "Svelte", "app"),
        ("next", "Next.js", "app"),
        ("nuxt", "Nuxt", "app"),
        ("solid-js", "Solid", "app"),
        ("@angular/core", "Angular", "app"),
        ("vite", "Vite", ""),
        ("electron", "Electron", "app"),
        ("@tauri-apps/api", "Tauri", "app"),
        ("@tauri-apps/cli", "Tauri", "app"),
        ("@mui/material", "MUI", ""),
        ("express", "Express", ""),
        ("fastify", "Fastify", ""),
    ] {
        if has_dep(dep) {
            found.stack(label);
            if kind == "app" {
                found.app = true;
            }
        }
    }
    for (dep, label) in [
        ("@playwright/test", "Playwright"),
        ("playwright", "Playwright"),
        ("cypress", "Cypress"),
        ("jest", "Jest"),
        ("vitest", "Vitest"),
        ("mocha", "Mocha"),
    ] {
        if has_dep(dep) {
            found.runner(label);
        }
    }
    if json.get("bin").is_some() {
        found.cli = true;
    }
    if (json.get("main").is_some() || json.get("exports").is_some() || json.get("module").is_some())
        && !found.app
    {
        found.library = true;
    }
    if !at_root {
        return;
    }
    let pm = package_manager(files);
    let setup = match pm {
        "pnpm" => "pnpm install --frozen-lockfile",
        "yarn" => "yarn install --frozen-lockfile",
        _ if files.iter().any(|f| f == "package-lock.json") => "npm ci",
        _ => "npm install",
    };
    found.command("setup", setup, rel);
    if let Some(scripts) = scripts {
        for (name, body) in scripts {
            let body = body.as_str().unwrap_or_default();
            if body.contains("no test specified") {
                continue;
            }
            if let Some(role) = script_role(name) {
                found.command(role, &redact_line(&run_script(pm, name)), rel);
            }
        }
    }
    let has_e2e_script = found.commands.iter().any(|c| c.role == "e2e");
    if !has_e2e_script && (has_dep("@playwright/test") || has_dep("playwright")) {
        found.command("e2e", "npx playwright test", rel);
    }
}

fn scan_cargo(root: &Path, rel: &str, at_root: bool, found: &mut Found) {
    let Some((text, _)) = read_head(&root.join(rel), 200_000) else {
        return;
    };
    let Ok(value) = text.parse::<toml::Value>() else {
        return;
    };
    let mut summary = Vec::new();
    if let Some(name) = value
        .get("package")
        .and_then(|p| p.get("name"))
        .and_then(|n| n.as_str())
    {
        summary.push(format!("package: {name}"));
    }
    let workspace = value.get("workspace");
    let members: Vec<String> = workspace
        .and_then(|w| w.get("members"))
        .and_then(|m| m.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    if !members.is_empty() {
        summary.push(format!("workspace members: {}", members.join(", ")));
    }
    let bins: Vec<String> = value
        .get("bin")
        .and_then(|b| b.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|b| b.get("name").and_then(|n| n.as_str()).map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    if !bins.is_empty() {
        summary.push(format!("binaries: {}", bins.join(", ")));
    }
    let mut deps: Vec<String> = Vec::new();
    for table in [
        value.get("dependencies"),
        value.get("dev-dependencies"),
        workspace.and_then(|w| w.get("dependencies")),
    ]
    .into_iter()
    .flatten()
    {
        if let Some(t) = table.as_table() {
            deps.extend(t.keys().cloned());
        }
    }
    if !deps.is_empty() {
        summary.push(format!(
            "dependencies: {}",
            deps.iter().take(15).cloned().collect::<Vec<_>>().join(", ")
        ));
    }
    found.manifests.push(Manifest {
        path: rel.to_string(),
        kind: "Cargo.toml".into(),
        summary,
    });
    found.stack("Rust");
    for (dep, label) in [
        ("tauri", "Tauri"),
        ("axum", "axum"),
        ("actix-web", "actix-web"),
        ("clap", "clap"),
        ("tokio", "tokio"),
    ] {
        if deps.iter().any(|d| d == dep) {
            found.stack(label);
            if dep == "tauri" {
                found.app = true;
            }
        }
    }
    if at_root {
        let flag = if workspace.is_some() {
            " --workspace"
        } else {
            ""
        };
        found.members = members;
        found.command("build", &format!("cargo build{flag}"), rel);
        found.command("test", &format!("cargo test{flag}"), rel);
        found.runner("cargo test");
    }
}

fn scan_python(root: &Path, files: &[String], found: &mut Found) {
    let has = |n: &str| files.iter().any(|f| f == n);
    let mut summary = Vec::new();
    let mut ruff = has("ruff.toml") || has(".ruff.toml");
    let mut pytest = has("pytest.ini") || has("tox.ini") || has("conftest.py");
    let mut scripts = false;
    if has("pyproject.toml") {
        if let Some((text, _)) = read_head(&root.join("pyproject.toml"), 200_000) {
            if let Ok(v) = text.parse::<toml::Value>() {
                if let Some(name) = v
                    .get("project")
                    .and_then(|p| p.get("name"))
                    .and_then(|n| n.as_str())
                {
                    summary.push(format!("project: {name}"));
                }
                scripts = v.get("project").and_then(|p| p.get("scripts")).is_some();
                ruff |= v.get("tool").and_then(|t| t.get("ruff")).is_some();
                pytest |= v.get("tool").and_then(|t| t.get("pytest")).is_some();
            }
            let lower = text.to_ascii_lowercase();
            pytest |= lower.contains("pytest");
            for (needle, label) in [
                ("django", "Django"),
                ("flask", "Flask"),
                ("fastapi", "FastAPI"),
            ] {
                if lower.contains(needle) {
                    found.stack(label);
                    found.app = true;
                }
            }
        }
        found.manifests.push(Manifest {
            path: "pyproject.toml".into(),
            kind: "pyproject.toml".into(),
            summary,
        });
    }
    if has("requirements.txt") {
        let mut reqs = Vec::new();
        if let Some((text, _)) = read_head(&root.join("requirements.txt"), 20_000) {
            for line in text.lines() {
                let name: String = line
                    .trim()
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))
                    .collect();
                if !name.is_empty() && !line.trim_start().starts_with('#') {
                    if name.eq_ignore_ascii_case("pytest") {
                        pytest = true;
                    }
                    reqs.push(name);
                }
            }
        }
        found.manifests.push(Manifest {
            path: "requirements.txt".into(),
            kind: "requirements.txt".into(),
            summary: vec![format!(
                "dependencies: {}",
                reqs.iter().take(15).cloned().collect::<Vec<_>>().join(", ")
            )],
        });
    }
    let python = has("pyproject.toml") || has("requirements.txt") || has("setup.py");
    if !python {
        return;
    }
    found.stack("Python");
    if scripts || has("__main__.py") || has("main.py") {
        found.cli = true;
    }
    let tests_dir = files
        .iter()
        .any(|f| f.starts_with("tests/") || f.starts_with("test/"));
    if pytest || tests_dir {
        found.command("test", "python -m pytest", "pyproject.toml");
        found.runner("pytest");
    }
    if ruff {
        found.command("lint", "ruff check .", "pyproject.toml");
    }
}

fn scan_go(root: &Path, files: &[String], found: &mut Found) {
    if !files.iter().any(|f| f == "go.mod") {
        return;
    }
    let mut summary = Vec::new();
    if let Some((text, _)) = read_head(&root.join("go.mod"), 50_000) {
        if let Some(line) = text.lines().find(|l| l.starts_with("module ")) {
            summary.push(line.trim().to_string());
        }
        if let Some(line) = text.lines().find(|l| l.starts_with("go ")) {
            summary.push(line.trim().to_string());
        }
    }
    found.manifests.push(Manifest {
        path: "go.mod".into(),
        kind: "go.mod".into(),
        summary,
    });
    found.stack("Go");
    found.command("build", "go build ./...", "go.mod");
    found.command("test", "go test ./...", "go.mod");
    found.command("lint", "go vet ./...", "go.mod");
    found.runner("go test");
    if files
        .iter()
        .any(|f| f == "main.go" || f.starts_with("cmd/"))
    {
        found.cli = true;
    }
}

fn scan_makefile(root: &Path, files: &[String], found: &mut Found) {
    let Some(name) = ["Makefile", "makefile", "GNUmakefile"]
        .into_iter()
        .find(|n| files.iter().any(|f| f == n))
    else {
        return;
    };
    let Some((text, _)) = read_head(&root.join(name), 100_000) else {
        return;
    };
    let mut targets = Vec::new();
    for line in text.lines() {
        if line.starts_with(['\t', ' ', '#', '.']) {
            continue;
        }
        if let Some((target, rest)) = line.split_once(':') {
            if rest.starts_with('=') || target.contains(['$', '%', ' ', '=']) {
                continue;
            }
            targets.push(target.trim().to_string());
        }
    }
    if targets.is_empty() {
        return;
    }
    found.manifests.push(Manifest {
        path: name.to_string(),
        kind: "Makefile".into(),
        summary: vec![format!("targets: {}", targets.join(", "))],
    });
    for target in &targets {
        if let Some(role) = script_role(target) {
            if role != "launch" || target == "run" {
                found.command(role, &format!("make {target}"), name);
            }
        }
    }
}

/// The role and normalised command of a CI `run:` line, when it is one PRISM can use.
fn classify_ci(line: &str) -> Option<(&'static str, String)> {
    let c = line.trim().trim_end_matches('\\').trim();
    let l = c.to_ascii_lowercase();
    let starts = |p: &str| l.starts_with(p);
    let role = if starts("cargo test") {
        "test"
    } else if starts("cargo build") || starts("cargo check") {
        "build"
    } else if starts("cargo clippy") || starts("cargo fmt") {
        "lint"
    } else if starts("npx playwright test") || starts("npx cypress run") {
        "e2e"
    } else if starts("npx tsc") || l == "tsc" || starts("tsc ") {
        "lint"
    } else if starts("pytest") || starts("python -m pytest") || starts("python3 -m pytest") {
        "test"
    } else if starts("ruff ") || starts("flake8") || starts("mypy") || starts("pylint") {
        "lint"
    } else if starts("go test") {
        "test"
    } else if starts("go build") {
        "build"
    } else if starts("go vet") || starts("golangci-lint") {
        "lint"
    } else if let Some(rest) = l
        .strip_prefix("npm run ")
        .or_else(|| l.strip_prefix("pnpm run "))
        .or_else(|| l.strip_prefix("pnpm "))
        .or_else(|| l.strip_prefix("yarn "))
    {
        let script = rest.split_whitespace().next().unwrap_or("");
        match script_role(script)? {
            "launch" => return None,
            role => role,
        }
    } else if l == "npm test" || l == "pnpm test" || l == "yarn test" {
        "test"
    } else {
        let target = l.strip_prefix("make ")?;
        match script_role(target.split_whitespace().next().unwrap_or(""))? {
            "launch" => return None,
            role => role,
        }
    };
    Some((role, c.to_string()))
}

fn scan_ci(root: &Path, files: &[String], found: &mut Found) {
    for rel in files {
        let in_workflows = rel.starts_with(".github/workflows/")
            && (rel.ends_with(".yml") || rel.ends_with(".yaml"));
        if !in_workflows {
            continue;
        }
        let Some((text, _)) = read_head(&root.join(rel), 100_000) else {
            continue;
        };
        let mut lines = text.lines().peekable();
        while let Some(line) = lines.next() {
            let trimmed = line.trim_start().trim_start_matches("- ").trim_start();
            let Some(rest) = trimmed.strip_prefix("run:") else {
                continue;
            };
            let indent = line.len() - line.trim_start().len();
            let rest = rest.trim();
            let mut commands: Vec<String> = Vec::new();
            if rest.starts_with('|') || rest.starts_with('>') {
                while let Some(next) = lines.peek() {
                    let next_indent = next.len() - next.trim_start().len();
                    if !next.trim().is_empty() && next_indent <= indent {
                        break;
                    }
                    commands.push(next.trim().to_string());
                    lines.next();
                }
            } else {
                commands.push(rest.trim_matches(['"', '\'']).to_string());
            }
            for command in commands {
                if command.is_empty() || command.starts_with('#') || command.contains("${{") {
                    continue;
                }
                if let Some((role, command)) = classify_ci(&command) {
                    found.command(role, &redact_line(&command), rel);
                }
            }
        }
    }
}

fn playwright_test_dir(root: &Path, files: &[String]) -> Option<String> {
    let rel = files.iter().find(|f| {
        let n = file_name(f);
        n.starts_with("playwright.config.") && !f.contains('/')
    })?;
    let (text, _) = read_head(&root.join(rel), 50_000)?;
    let at = text.find("testDir")?;
    let rest = &text[at + "testDir".len()..];
    let start = rest.find(['\'', '"', '`'])?;
    let quote = rest.as_bytes()[start] as char;
    let tail = &rest[start + 1..];
    let end = tail.find(quote)?;
    let dir = tail[..end].trim_start_matches("./").trim_end_matches('/');
    (!dir.is_empty() && dir != "." && !dir.contains("..")).then(|| dir.to_string())
}

fn git_subjects(root: &Path) -> Vec<String> {
    if !root.join(".git").exists() {
        return Vec::new();
    }
    crate::gitread::log_subjects(root, MAX_COMMITS)
        .unwrap_or_default()
        .iter()
        .map(|l| redact_line(l.trim()))
        .filter(|l| !l.is_empty())
        .collect()
}

fn collect_docs(root: &Path, files: &[String], scope_dirs: &[String]) -> Vec<DocExcerpt> {
    let mut picked: Vec<&String> = Vec::new();
    // A scope's own README or Kconfig comes before the repository's.
    for dir in scope_dirs {
        for f in files {
            if f.strip_prefix(dir.as_str())
                .and_then(|r| r.strip_prefix('/'))
                .is_some_and(|name| {
                    let l = name.to_ascii_lowercase();
                    !name.contains('/') && (l.starts_with("readme") || l == "kconfig")
                })
            {
                picked.push(f);
            }
        }
    }
    let is_doc_name = |n: &str| {
        let l = n.to_ascii_lowercase();
        l.ends_with(".md") || l.ends_with(".mdx") || l.ends_with(".rst") || l.ends_with(".txt")
    };
    // Entry documents first, then everything in docs/ (one level), by name.
    for f in files.iter().filter(|f| !f.contains('/')) {
        let l = f.to_ascii_lowercase();
        let stem = l.split('.').next().unwrap_or("");
        if is_doc_name(f)
            && matches!(
                stem,
                "readme"
                    | "contributing"
                    | "architecture"
                    | "claude"
                    | "agents"
                    | "design"
                    | "development"
                    | "changelog"
            )
        {
            picked.push(f);
        }
    }
    picked.sort_by_key(|f| {
        let l = f.to_ascii_lowercase();
        (
            !l.starts_with("readme"),
            !l.starts_with("contributing"),
            l.starts_with("changelog"),
            l,
        )
    });
    for f in files.iter().filter(|f| {
        f.strip_prefix("docs/")
            .is_some_and(|rest| !rest.contains('/') && is_doc_name(rest))
    }) {
        picked.push(f);
    }
    picked
        .into_iter()
        .take(MAX_DOCS)
        .filter_map(|rel| {
            let (text, cut) = read_head(&root.join(rel), DOC_BYTES)?;
            Some(DocExcerpt {
                path: rel.clone(),
                text: redact(&text),
                truncated: cut,
            })
        })
        .collect()
}

/// The top two levels of the whole repository with file counts: where a scope sits.
fn repo_overview(files: &[String]) -> Vec<String> {
    let mut top: BTreeMap<&str, (usize, BTreeMap<&str, usize>)> = BTreeMap::new();
    for f in files {
        let mut parts = f.split('/');
        let first = parts.next().unwrap_or("");
        let entry = top.entry(first).or_default();
        entry.0 += 1;
        if let (Some(second), true) = (parts.next(), f.matches('/').count() >= 2) {
            *entry.1.entry(second).or_default() += 1;
        }
    }
    let mut lines = Vec::new();
    for (name, (count, subs)) in &top {
        if !f_is_dir(name, files) {
            continue;
        }
        lines.push(format!("{name}/ ({count} files)"));
        let mut subs: Vec<(&&str, &usize)> = subs.iter().collect();
        subs.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        for (sub, n) in subs.iter().take(6) {
            lines.push(format!("  {sub}/ ({n} files)"));
        }
    }
    lines.truncate(MAX_TREE_LINES / 2);
    lines
}

fn f_is_dir(name: &str, files: &[String]) -> bool {
    let prefix = format!("{name}/");
    files.iter().any(|f| f.starts_with(&prefix))
}

fn tree_lines(files: &[String]) -> Vec<String> {
    // Level one: name -> files below it; level two likewise for folders.
    #[derive(Default)]
    struct Level {
        is_dir: bool,
        files: usize,
        subs: BTreeMap<String, (bool, usize)>,
    }
    let mut top: BTreeMap<String, Level> = BTreeMap::new();
    for f in files {
        let parts: Vec<&str> = f.split('/').collect();
        let entry = top.entry(parts[0].to_string()).or_default();
        entry.is_dir = parts.len() > 1;
        entry.files += 1;
        if parts.len() > 1 {
            let sub = entry
                .subs
                .entry(parts[1].to_string())
                .or_insert((parts.len() > 2, 0));
            sub.1 += 1;
        }
    }
    let mut lines = Vec::new();
    let dirs: Vec<_> = top.iter().filter(|(_, v)| v.is_dir).collect();
    let plain: Vec<_> = top.iter().filter(|(_, v)| !v.is_dir).collect();
    for (name, level) in dirs {
        let (count, subs) = (level.files, &level.subs);
        lines.push(format!("{name}/ ({count} files)"));
        for (i, (sub, (is_dir, n))) in subs.iter().enumerate() {
            if i >= 12 {
                lines.push(format!("  ... {} more", subs.len() - 12));
                break;
            }
            if *is_dir {
                lines.push(format!("  {sub}/ ({n} files)"));
            } else {
                lines.push(format!("  {sub}"));
            }
        }
    }
    for (name, _) in plain {
        lines.push(name.clone());
    }
    lines.truncate(MAX_TREE_LINES);
    lines
}

/// Scan `root` and build the dossier. Nothing is written.
pub fn scan(root: &Path) -> Result<Dossier, String> {
    scan_with(root, &ScanOptions::default())
}

/// [`scan`] with options: a git repository is listed with `git ls-files` (any other folder is
/// walked), `options.paths` limits what is read, and everything left out is counted per top-level
/// folder in the dossier.
pub fn scan_with(root: &Path, options: &ScanOptions) -> Result<Dossier, String> {
    if !root.is_dir() {
        return Err(format!("{} is not a folder", root.display()));
    }
    let mut files = Files {
        paths: normalize_paths(&options.paths),
        top_level: options.scope.is_some(),
        ..Files::default()
    };
    if git_files(root, &mut files).is_none() {
        files = Files {
            paths: files.paths,
            top_level: files.top_level,
            ..Files::default()
        };
        walk(root, root, 0, &mut files);
        files.all = files.list.clone();
    }
    let (case_collisions, case_collision_total) = case_collisions(&files.all);
    let left_out = files.left_out_rows();
    let truncated = left_out.iter().any(|l| l.why == LEFT_OUT_LIMIT);
    let list = &files.list;
    let mut found = Found {
        commands: Vec::new(),
        manifests: Vec::new(),
        stack: Vec::new(),
        runners: Vec::new(),
        members: Vec::new(),
        app: false,
        cli: false,
        library: false,
        playwright_dir: playwright_test_dir(root, list),
    };

    // Manifests: the root ones give the commands; nested ones (two levels) are listed.
    for rel in list {
        let depth = rel.matches('/').count();
        let name = file_name(rel);
        if depth > 2 {
            continue;
        }
        match name {
            "package.json" => scan_package_json(root, rel, list, depth == 0, &mut found),
            "Cargo.toml" => scan_cargo(root, rel, depth == 0, &mut found),
            _ => {}
        }
    }
    // A Tauri project keeps its Rust crate one level down.
    if !list.iter().any(|f| f == "Cargo.toml") && list.iter().any(|f| f == "src-tauri/Cargo.toml") {
        found.command(
            "test",
            "cargo test --manifest-path src-tauri/Cargo.toml",
            "src-tauri/Cargo.toml",
        );
        found.runner("cargo test");
    }
    scan_python(root, list, &mut found);
    scan_go(root, list, &mut found);
    scan_makefile(root, list, &mut found);
    scan_ci(root, list, &mut found);

    // Rust: a binary or a library decides what it is.
    let has = |p: &str| list.iter().any(|f| f == p);
    if has("src/main.rs") || list.iter().any(|f| f.ends_with("/src/main.rs")) {
        found.cli = true;
    }
    if has("src-tauri/tauri.conf.json") || has("src-tauri/Cargo.toml") {
        found.app = true;
        found.stack("Tauri");
    }
    if has("index.html") || has("public/index.html") {
        found.app = true;
    }
    if has("src/lib.rs") && !has("src/main.rs") && !found.app {
        found.library = true;
    }
    let kind = if found.app {
        "app"
    } else if found.cli {
        "cli"
    } else if found.library {
        "library"
    } else {
        "unknown"
    };

    // Languages.
    let mut lang_counts: BTreeMap<&str, usize> = BTreeMap::new();
    for rel in list {
        if let Some(lang) = file_name(rel)
            .rsplit_once('.')
            .and_then(|(_, e)| lang_of(&e.to_ascii_lowercase()))
        {
            *lang_counts.entry(lang).or_default() += 1;
        }
    }
    let mut languages: Vec<LanguageCount> = lang_counts
        .into_iter()
        .map(|(name, files)| LanguageCount {
            name: name.to_string(),
            files,
        })
        .collect();
    languages.sort_by(|a, b| b.files.cmp(&a.files).then(a.name.cmp(&b.name)));
    languages.truncate(8);

    // Tests.
    let mut naming: BTreeMap<String, usize> = BTreeMap::new();
    let mut folders: BTreeMap<String, usize> = BTreeMap::new();
    let mut test_files = 0usize;
    for rel in list {
        if let Some(pattern) = test_pattern(rel) {
            test_files += 1;
            *naming.entry(pattern).or_default() += 1;
            let dir = parent(rel);
            *folders
                .entry(if dir.is_empty() {
                    ".".to_string()
                } else {
                    dir.to_string()
                })
                .or_default() += 1;
        }
    }
    let mut e2e_globs: Vec<String> = [
        "e2e/**",
        "tests/e2e/**",
        "cypress/e2e/**",
        "**/*.e2e.*",
        "**/*.e2e-spec.*",
    ]
    .into_iter()
    .map(str::to_string)
    .collect();
    if let Some(dir) = &found.playwright_dir {
        e2e_globs.insert(0, format!("{dir}/**"));
    }
    // The import has no configuration yet: it reads the project for the usual Tauri stand-ins.
    let stand_ins: Vec<String> = crate::real_app::DEFAULT_STAND_IN_PATTERNS
        .iter()
        .map(|p| p.to_string())
        .collect();
    let inventory = crate::real_app::inventory_e2e_files(root, &e2e_globs, &stand_ins);
    let e2e_dirs: Vec<String> = {
        let mut seen: Vec<String> = Vec::new();
        for f in inventory
            .real
            .iter()
            .chain(inventory.stand_in.iter().map(|(f, _)| f))
        {
            let dir = parent(f).to_string();
            if !seen.contains(&dir) {
                seen.push(dir);
            }
        }
        seen
    };
    let tests = TestSummary {
        test_files,
        folders: top_counts(folders, 6),
        runners: found.runners.clone(),
        naming: top_counts(naming, 3),
        e2e_globs: if inventory.total > 0 {
            e2e_globs
                .iter()
                .filter(|g| {
                    list.iter()
                        .any(|f| crate::real_app::glob_matches(g, f) && !f.ends_with(".json"))
                })
                .cloned()
                .collect()
        } else {
            Vec::new()
        },
        e2e_total: inventory.total,
        e2e_real: inventory.real.len(),
        e2e_stand_in: inventory.stand_in.len(),
        stand_in_files: inventory.stand_in.iter().map(|(f, _)| f.clone()).collect(),
    };

    // Conventions the plan inherits.
    let mut source_roots: Vec<String> = Vec::new();
    for dir in [
        "src",
        "lib",
        "app",
        "apps",
        "packages",
        "crates",
        "cmd",
        "internal",
        "pkg",
        "server",
        "client",
        "backend",
        "frontend",
        "web",
        "ui/src",
        "src-tauri/src",
    ] {
        let prefix = format!("{dir}/");
        if list.iter().any(|f| f.starts_with(&prefix)) {
            source_roots.push(dir.to_string());
        }
    }
    for member in &found.members {
        let root_dir = member
            .trim_end_matches("/*")
            .trim_end_matches('/')
            .to_string();
        if !member.contains('*') || member.ends_with("/*") {
            let covered = source_roots
                .iter()
                .any(|r| root_dir == *r || root_dir.starts_with(&format!("{r}/")));
            if !covered && list.iter().any(|f| f.starts_with(&format!("{root_dir}/"))) {
                source_roots.push(root_dir);
            }
        }
    }
    for dir in ["tests", "test", "e2e", "__tests__", "spec", "cypress"] {
        if list.iter().any(|f| f.starts_with(&format!("{dir}/"))) {
            source_roots.push(dir.to_string());
        }
    }
    if let Some(dir) = &found.playwright_dir {
        if !source_roots.iter().any(|r| r == dir) {
            source_roots.push(dir.clone());
        }
    }
    for f in list {
        if let Some(top) = f.strip_suffix("/__init__.py").filter(|t| !t.contains('/')) {
            if !source_roots.iter().any(|r| r == top) {
                source_roots.push(top.to_string());
            }
        }
    }
    if source_roots.is_empty() {
        source_roots.push(".".to_string());
    }
    let entry_points: Vec<String> = [
        "src/main.rs",
        "src/lib.rs",
        "src-tauri/src/main.rs",
        "src-tauri/src/lib.rs",
        "src/main.ts",
        "src/main.tsx",
        "src/index.ts",
        "src/index.tsx",
        "src/App.tsx",
        "ui/src/main.tsx",
        "ui/src/App.tsx",
        "index.js",
        "main.go",
        "cmd/main.go",
        "main.py",
        "app.py",
        "src/main.py",
    ]
    .into_iter()
    .filter(|p| has(p))
    .map(str::to_string)
    .collect();
    let unit_folders: Vec<String> = tests
        .folders
        .iter()
        .filter(|f| !e2e_dirs.contains(f))
        .cloned()
        .collect();
    let test_location = {
        let mut parts = Vec::new();
        if !unit_folders.is_empty() {
            parts.push(format!(
                "unit and integration tests: {}",
                unit_folders.join(", ")
            ));
        }
        if !e2e_dirs.is_empty() {
            parts.push(format!("end-to-end specs: {}", e2e_dirs.join(", ")));
        }
        parts.join("; ")
    };
    let conventions = Conventions {
        source_roots,
        module_naming: String::new(),
        test_location,
        test_naming: tests.naming.join(", "),
        entry_points,
        shared_files: Vec::new(),
        registration_points: Vec::new(),
        e2e_test_globs: tests.e2e_globs.clone(),
        e2e_forbidden_patterns: Vec::new(),
        app_smoke: String::new(),
        ui_guide: String::new(),
    };

    let name = root
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "project".to_string());
    let mut stack = found.stack.clone();
    if stack.is_empty() {
        stack = languages.iter().take(2).map(|l| l.name.clone()).collect();
    }
    let repo_tree = if options.scope.is_some() {
        repo_overview(&files.all)
    } else {
        Vec::new()
    };
    Ok(Dossier {
        name,
        root: root.display().to_string(),
        kind: kind.to_string(),
        stack,
        languages,
        manifests: found.manifests,
        docs: collect_docs(
            root,
            list,
            options
                .scope
                .as_ref()
                .map_or(&[][..], |f| f.change.as_slice()),
        ),
        commands: found.commands,
        // A scope with no application in it is verified by its own checks (see `Scope.checks`),
        // not by an end-to-end harness it cannot have.
        needs_e2e_harness: if options.scope.is_some() {
            kind == "app" && tests.e2e_real == 0
        } else {
            kind != "library" && tests.e2e_real == 0
        },
        tests,
        conventions,
        tree: {
            let mut tree = tree_lines(list);
            tree.truncate(MAX_TREE_LINES - repo_tree.len());
            tree
        },
        repo_tree,
        scope: options.scope.clone(),
        recent_commits: git_subjects(root),
        skipped_sensitive: files.sensitive,
        truncated,
        via_git: files.via_git,
        paths: files.paths.clone(),
        total_files: files.total,
        scanned_files: files.list.len(),
        left_out,
        case_collisions,
        case_collision_total,
        detection: Some(crate::detect::detect(root)),
    })
}

// ---------------------------------------------------------------------------------------------
// Git: a clean tree in, one commit of PRISM's files out
// ---------------------------------------------------------------------------------------------

/// Subject of the one commit an import makes in an existing repository.
pub const IMPORT_COMMIT_MESSAGE: &str = "PRISM: import project (spec, config)";

/// Subject of the commit that ends the creation of a new project (`prism plan generate`, the
/// wizard): PRISM's files, so ticket worktrees branched from HEAD see the specification.
pub const CREATE_COMMIT_MESSAGE: &str = "PRISM: create project (spec, config)";

/// Stays the `git` command line: the import commit is made in the user's own repository, where
/// their commit hooks must run (libgit2 runs none), and `add` honours their pathspec rules.
fn git_output(root: &Path, args: &[&str]) -> Result<std::process::Output, String> {
    // `--no-optional-locks`: never contend for the index lock a running orchestrator holds.
    crate::process_util::command("git")
        .arg("--no-optional-locks")
        .args(args)
        .current_dir(root)
        .output()
        .map_err(|e| format!("failed to run git {args:?}: {e}"))
}

/// Refuse a git repository with uncommitted work (tracked or untracked; ignored files do not
/// count, nor do leftovers of an unfinished import under `.prism/`). PRISM's tickets work in
/// worktrees of the committed branch, so the project must be committed before it is imported.
pub fn check_clean_tree(root: &Path) -> Result<(), String> {
    if !root.join(".git").exists() {
        return Ok(());
    }
    // In-process status (libgit2), untracked files listed one by one; ignored files do not count.
    let entries = crate::gitread::status_entries(root, true)
        .map_err(|e| format!("git status failed in {}: {e}", root.display()))?;
    let dirty: Vec<String> = entries
        .iter()
        .map(|e| e.porcelain_line())
        .filter(|l| !l.starts_with("?? .prism/"))
        .map(|l| l.trim().to_string())
        .collect();
    if dirty.is_empty() {
        return Ok(());
    }
    let shown: Vec<&str> = dirty.iter().take(5).map(String::as_str).collect();
    Err(format!(
        "{} has uncommitted changes ({}{}). Commit or stash your changes first; PRISM won't touch uncommitted work.",
        root.display(),
        shown.join(", "),
        if dirty.len() > 5 { ", ..." } else { "" }
    ))
}

/// After the plan is written into an existing repository: ONE commit on the current branch of
/// PRISM's own files (the specification, `prism.config.toml`, the `.gitignore` lines and
/// `.prism/`, never what `.gitignore` leaves out such as `.prism/state`), made with the user's
/// own git identity. That branch is the integration branch the tickets' worktrees start from.
/// Returns the short commit id, or `None` for a folder that is not a repository or when there
/// was nothing to commit.
pub fn commit_prism_files(root: &Path, spec_rel: &str) -> Result<Option<String>, String> {
    commit_prism_files_as(root, spec_rel, IMPORT_COMMIT_MESSAGE)
}

/// [`commit_prism_files`] with the commit subject of the caller.
pub fn commit_prism_files_as(
    root: &Path,
    spec_rel: &str,
    message: &str,
) -> Result<Option<String>, String> {
    if !root.join(".git").exists() {
        return Ok(None);
    }
    let paths: Vec<&str> = ["prism.config.toml", spec_rel, ".gitignore", ".prism"]
        .into_iter()
        .filter(|p| root.join(p).exists())
        .collect();
    let mut add = vec!["add", "--"];
    add.extend(paths);
    let out = git_output(root, &add)?;
    if !out.status.success() {
        return Err(format!(
            "git add failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    if git_output(root, &["diff", "--cached", "--quiet"])?
        .status
        .success()
    {
        return Ok(None);
    }
    let out = git_output(root, &["commit", "-q", "-m", message])?;
    if !out.status.success() {
        return Err(format!(
            "git commit failed (is your git user.name/user.email set?): {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let id = git_output(root, &["rev-parse", "--short", "HEAD"])?;
    Ok(Some(String::from_utf8_lossy(&id.stdout).trim().to_string()))
}
