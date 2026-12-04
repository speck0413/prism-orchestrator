//! What agents may run: the `[permissions]` section, the allowlist PRISM builds from the project
//! and the arguments each harness gets for it.
//!
//! Three modes (`[permissions].mode`):
//!
//! - `project_commands` (default): agents may edit files and run the project's own commands: its
//!   setup commands, every state's required commands, the gate, e2e, app-smoke and launch
//!   commands (and their obvious prefixes, so `cargo test` covers `cargo test --quiet`), read-only
//!   git, and the package-manager commands of the stack. Nothing else needs no approval.
//! - `approved_list`: the same, plus the commands the user added (`allowed_commands`). The user's
//!   list is merged into `project_commands` as well, so the two only differ in intent: with
//!   `approved_list` the user has curated the list.
//! - `allow_everything`: agents run any command without asking (Claude Code
//!   `bypassPermissions`). Only for a sandbox, container or VM.
//!
//! Claude Code gets the list as `--allowedTools "Bash(<prefix>:*)"`, one flag per entry (verified
//! against Claude Code 2.1.333: a rule `Bash(cargo test:*)` allows `cargo test --quiet`, and a
//! command outside every rule comes back in the result envelope's `permission_denials`).

use crate::config::PrismConfig;
use crate::dag::TicketDag;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// One line shown wherever allow-everything is set.
pub const ALLOW_EVERYTHING_WARNING: &str =
    "Warning: allow_everything lets agents run ANY command and touch ANY file your user account can, with no prompt and no review. Use it only in a sandbox, container or VM with no secrets or production credentials in reach.";

/// How much agents may run (`[permissions].mode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionMode {
    #[default]
    ProjectCommands,
    ApprovedList,
    AllowEverything,
}

impl PermissionMode {
    pub const ALL: [PermissionMode; 3] = [
        PermissionMode::ProjectCommands,
        PermissionMode::ApprovedList,
        PermissionMode::AllowEverything,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            PermissionMode::ProjectCommands => "project_commands",
            PermissionMode::ApprovedList => "approved_list",
            PermissionMode::AllowEverything => "allow_everything",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text.trim() {
            "project_commands" => Some(PermissionMode::ProjectCommands),
            "approved_list" => Some(PermissionMode::ApprovedList),
            "allow_everything" => Some(PermissionMode::AllowEverything),
            _ => None,
        }
    }

    /// One sentence for the person choosing.
    pub fn describe(self) -> &'static str {
        match self {
            PermissionMode::ProjectCommands => {
                "Agents edit files and run this project's own commands (tests, build, format, lint, local git commits); anything else is refused and asks you."
            }
            PermissionMode::ApprovedList => {
                "The project's commands plus the ones you approved by name; anything else is refused and asks you."
            }
            PermissionMode::AllowEverything => {
                "Agents run any command without asking. Only for a sandbox, container or VM."
            }
        }
    }

    pub fn allows_everything(self) -> bool {
        self == PermissionMode::AllowEverything
    }
}

/// What milestone and release-acceptance reviewers may run (`[permissions].reviewers`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewerPermissions {
    /// Reviewers run anything in their own throwaway copy of the project (default): exploratory
    /// app testing cannot be written as an allowlist.
    #[default]
    AllowEverything,
    /// Reviewers get the same permissions as the other agents.
    SameAsAgents,
}

impl ReviewerPermissions {
    pub fn allows_everything(self) -> bool {
        self == ReviewerPermissions::AllowEverything
    }

    pub const ALL: [ReviewerPermissions; 2] = [
        ReviewerPermissions::AllowEverything,
        ReviewerPermissions::SameAsAgents,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ReviewerPermissions::AllowEverything => "allow_everything",
            ReviewerPermissions::SameAsAgents => "same_as_agents",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text.trim() {
            "allow_everything" => Some(ReviewerPermissions::AllowEverything),
            "same_as_agents" => Some(ReviewerPermissions::SameAsAgents),
            _ => None,
        }
    }

    /// One sentence for the person choosing.
    pub fn describe(self) -> &'static str {
        match self {
            ReviewerPermissions::AllowEverything => {
                "Reviewers run any command in their own throwaway copy of the project, so they can drive the app, set environment variables and use fixtures."
            }
            ReviewerPermissions::SameAsAgents => {
                "Reviewers get the same permissions as the other agents; a command outside them is refused and asks you."
            }
        }
    }
}

/// `PRISM_EXECUTION_PHASE` values of the reviewers that [`ReviewerPermissions`] applies to:
/// milestone checks and release-acceptance walkthroughs (and their correction resumes).
pub const REVIEWER_PHASES: [&str; 2] = ["milestone_vision_e2e", "acceptance"];

/// `[permissions]` in `prism.config.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PermissionsConfig {
    #[serde(default)]
    pub mode: PermissionMode,
    /// What milestone and release-acceptance reviewers may run.
    #[serde(default)]
    pub reviewers: ReviewerPermissions,
    /// Commands the user approved (a command or its leading words: `cargo test`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allowed_commands: Vec<String>,
}

/// Where an allowlist entry came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AllowSource {
    /// The project's own configuration or plan.
    Project,
    /// Read-only git.
    Git,
    /// A package manager or toolchain the project uses.
    Toolchain,
    /// Added by the user (`allowed_commands`).
    User,
}

impl AllowSource {
    pub fn as_str(self) -> &'static str {
        match self {
            AllowSource::Project => "project",
            AllowSource::Git => "git",
            AllowSource::Toolchain => "toolchain",
            AllowSource::User => "you",
        }
    }
}

/// One allowed command prefix and where it came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AllowEntry {
    /// The command or its leading words (`cargo test`).
    pub command: String,
    pub source: AllowSource,
    /// What named it (`setup command`, `required command of perform_qa`, `added by you`).
    pub origin: String,
}

/// The effective permissions of a workspace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffectivePermissions {
    pub mode: PermissionMode,
    /// What milestone and release-acceptance reviewers may run.
    pub reviewers: ReviewerPermissions,
    /// The allowlist; empty for `allow_everything` (everything is allowed).
    pub entries: Vec<AllowEntry>,
}

/// Read-only git commands every agent may run.
pub const GIT_READ_ONLY: [&str; 9] = [
    "git status",
    "git diff",
    "git log",
    "git show",
    "git branch",
    "git rev-parse",
    "git ls-files",
    "git blame",
    "git describe",
];

/// Local git writes every agent may run: they only touch the ticket's own repository. Never
/// `push`, `fetch`, `pull`, `remote`, `reset` or `clean`: a rule is a word-boundary prefix, so
/// `git add:*` cannot match `git push`. `merge` and `rebase` only combine local refs in the
/// ticket's worktree (PRISM brings the integration branch in itself; agents are told not to).
pub const GIT_LOCAL_WRITE: [&str; 6] = [
    "git add",
    "git commit",
    "git restore",
    "git stash",
    "git merge",
    "git rebase",
];

/// Simple file setup inside the working folder. Claude Code keeps these confined to the working
/// directory even with an allow rule (checked with `claude -p`: a path outside is still refused).
pub const FILE_SETUP: [&str; 4] = ["mkdir", "touch", "cp", "mv"];

/// Harmless read-only shell tools every agent may run. `find` is left out on purpose: a
/// `Bash(find:*)` rule would also allow `find -exec` and `find -delete`.
pub const SHELL_READ_ONLY: [&str; 13] = [
    "tail", "head", "grep", "wc", "cat", "ls", "echo", "sort", "uniq", "cut", "pwd", "which",
    "true",
];

/// Strip a trailing `:*` / ` *` the user may have typed, so `cargo test:*` and `cargo test *`
/// both mean the prefix `cargo test`.
pub fn normalize_user_command(command: &str) -> String {
    let mut c = command.trim();
    loop {
        let before = c;
        c = c.trim_end_matches(['*']).trim_end();
        c = c.strip_suffix(':').unwrap_or(c).trim_end();
        if c == before {
            break;
        }
    }
    c.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_word_boundary_stop(token: &str) -> bool {
    token.starts_with('-')
        || token.starts_with('{')
        || token.starts_with('$')
        || token.starts_with('"')
        || token.starts_with('\'')
        || token.starts_with('.')
        || token.starts_with('/')
        || token.starts_with('~')
        || token.contains('=')
        || token.contains('/')
}

/// The allowlist prefixes of one shell command line: one per simple command (split on `&&`,
/// `||`, `;`, `|`), keeping the program and its subcommand (`cargo test`, `npm run test:e2e`,
/// `python -m unittest`) and dropping flags and arguments, so a longer variant of the command
/// is covered too. Setup steps that only change directory or print are skipped.
pub fn command_prefixes(command_line: &str) -> Vec<String> {
    let line = crate::cmdspec::parse(command_line).1;
    let mut out: Vec<String> = Vec::new();
    for segment in split_simple_commands(line) {
        if let Some(prefix) = segment_prefix(&segment) {
            if !out.contains(&prefix) {
                out.push(prefix);
            }
        }
    }
    out
}

/// What a refused command (or a card's list of them) breaks into: the parts that can safely go on
/// the allowlist, and the parts that cannot, each with the one-line reason.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RefusalParts {
    /// Program plus subcommand (`cargo test`), one per allowlistable simple command.
    pub allowable: Vec<String>,
    /// `(part as refused, why it is not offered)`.
    pub skipped: Vec<(String, String)>,
}

impl RefusalParts {
    /// One line naming every skipped part and why (empty when nothing was skipped).
    pub fn skipped_note(&self) -> String {
        self.skipped
            .iter()
            .map(|(part, why)| format!("`{part}` is not offered: {why}"))
            .collect::<Vec<_>>()
            .join("; ")
    }
}

/// Split refused commands into their individually allowlistable parts. A compound command
/// (`a; b | c`) is never allowed as one string. Parts that cannot be allowed safely are skipped
/// with a reason: `git -C <dir> ...` (it names a folder outside the ticket, and a bare `git` rule
/// would allow every git command), anything with `${` or another expansion, file and web tools.
/// Shell plumbing (`cd`, `echo`, ...) is ignored.
pub fn refusal_parts(denied: &[String]) -> RefusalParts {
    let mut parts = RefusalParts::default();
    for entry in denied {
        let line = crate::cmdspec::parse(entry).1;
        for segment in split_simple_commands(line) {
            let segment = segment.trim();
            let Some(first) = segment.split_whitespace().next() else {
                continue;
            };
            if matches!(
                first,
                "Read"
                    | "Edit"
                    | "Write"
                    | "Glob"
                    | "Grep"
                    | "NotebookEdit"
                    | "WebFetch"
                    | "WebSearch"
            ) {
                parts.skipped.push((
                    segment.to_string(),
                    "it is a file or web tool, not a shell command; the agent stays inside its ticket folder".into(),
                ));
                continue;
            }
            let Some(prefix) = segment_prefix(segment) else {
                continue;
            };
            let why = if segment.contains("${") || segment.contains("$(") || segment.contains('`') {
                Some("it uses a shell expansion that cannot be matched by a rule")
            } else if segment.split_whitespace().any(|t| t == "-C") && prefix.starts_with("git") {
                Some("`git -C` points at another folder; run `git status` and the like directly in the ticket folder")
            } else if prefix == "git" {
                Some("a bare `git` rule would allow every git command")
            } else {
                None
            };
            match why {
                Some(why) => parts.skipped.push((segment.to_string(), why.to_string())),
                None => {
                    if !parts.allowable.contains(&prefix) {
                        parts.allowable.push(prefix);
                    }
                }
            }
        }
    }
    parts
}

fn split_simple_commands(line: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match quote {
            Some(q) => {
                current.push(c);
                if c == q {
                    quote = None;
                }
            }
            None => match c {
                '"' | '\'' => {
                    quote = Some(c);
                    current.push(c);
                }
                '&' | '|' | ';' | '\n' => {
                    parts.push(std::mem::take(&mut current));
                    // `&&` and `||`
                    if i + 1 < chars.len() && chars[i + 1] == c && (c == '&' || c == '|') {
                        i += 1;
                    }
                }
                '>' | '<' => {
                    // Redirections (`2>&1`) are not commands: drop the rest of this word.
                    current.push(' ');
                    while i + 1 < chars.len() && !chars[i + 1].is_whitespace() {
                        i += 1;
                    }
                }
                _ => current.push(c),
            },
        }
        i += 1;
    }
    parts.push(current);
    parts
}

fn segment_prefix(segment: &str) -> Option<String> {
    let mut tokens: Vec<&str> = segment.split_whitespace().collect();
    // `FOO=bar cargo test`
    while tokens
        .first()
        .is_some_and(|t| t.contains('=') && !t.starts_with('-') && !t.starts_with('.'))
    {
        tokens.remove(0);
    }
    let program = *tokens.first()?;
    if matches!(
        program,
        "cd" | "echo"
            | "export"
            | "set"
            | "true"
            | "false"
            | "exit"
            | "test"
            | "["
            | "sleep"
            | "tail"
            | "head"
            | "cat"
            | "ls"
            | "grep"
            | "wc"
            | "sort"
            | "tee"
    ) {
        return None;
    }
    let rest = &tokens[1..];
    let plain = |t: &str| !is_word_boundary_stop(t);
    let words: Vec<&str> = match program {
        "python" | "python3" | "py" => match rest {
            ["-m", module, ..] if !module.starts_with('-') => vec!["-m", module],
            [script, ..] if !script.starts_with('-') => vec![script],
            _ => vec![],
        },
        "node" | "bash" | "sh" | "zsh" | "pwsh" | "powershell" | "deno" | "ruby" | "perl" => {
            match rest {
                [script, ..] if !script.starts_with('-') => vec![script],
                _ => vec![],
            }
        }
        "npm" | "pnpm" | "yarn" | "bun" => match rest {
            [run, script, ..] if matches!(*run, "run" | "run-script") && plain(script) => {
                vec![run, script]
            }
            [sub, ..] if plain(sub) => vec![sub],
            _ => vec![],
        },
        "npx" => rest.iter().take(1).copied().filter(|t| plain(t)).collect(),
        "cargo" => {
            // `cargo +1.93.1 test`
            let rest: Vec<&str> = rest
                .iter()
                .copied()
                .filter(|t| !t.starts_with('+'))
                .collect();
            let toolchain: Vec<&str> = tokens[1..]
                .iter()
                .copied()
                .take_while(|t| t.starts_with('+'))
                .collect();
            let mut words = toolchain;
            if let Some(sub) = rest.first().filter(|t| !is_word_boundary_stop(t)) {
                words.push(sub);
            }
            words
        }
        _ => rest.iter().take(1).copied().filter(|t| plain(t)).collect(),
    };
    let mut prefix = program.to_string();
    for w in words {
        prefix.push(' ');
        prefix.push_str(w);
    }
    Some(prefix)
}

fn add(out: &mut Vec<AllowEntry>, command: String, source: AllowSource, origin: &str) {
    let command = command.trim().to_string();
    if command.is_empty() || out.iter().any(|e| e.command == command) {
        return;
    }
    out.push(AllowEntry {
        command,
        source,
        origin: origin.to_string(),
    });
}

fn add_command_lines<'a>(
    out: &mut Vec<AllowEntry>,
    lines: impl IntoIterator<Item = &'a String>,
    origin: &str,
) {
    for line in lines {
        for prefix in command_prefixes(line) {
            add(out, prefix, AllowSource::Project, origin);
        }
    }
}

/// The toolchain commands for what the project uses: found from the commands themselves and from
/// the marker files in the workspace.
fn toolchain_entries(out: &mut Vec<AllowEntry>, programs: &[String], workspace: Option<&Path>) {
    let uses = |p: &str, marker: &[&str]| {
        programs.iter().any(|x| x == p)
            || workspace.is_some_and(|w| marker.iter().any(|m| w.join(m).exists()))
    };
    let mut push = |cmds: &[&str], origin: &str| {
        for c in cmds {
            add(out, (*c).to_string(), AllowSource::Toolchain, origin);
        }
    };
    if uses("cargo", &["Cargo.toml"]) {
        push(
            &[
                "cargo build",
                "cargo check",
                "cargo test",
                "cargo fmt",
                "cargo clippy",
                "cargo run",
            ],
            "cargo (Rust toolchain)",
        );
    }
    if uses("npm", &["package.json", "package-lock.json"]) || uses("npx", &[]) {
        push(
            &[
                "npm install",
                "npm ci",
                "npm test",
                "npm run",
                "npx playwright",
                "npx tsc",
            ],
            "npm (Node toolchain)",
        );
    }
    if uses("pnpm", &["pnpm-lock.yaml"]) {
        push(
            &["pnpm install", "pnpm test", "pnpm run"],
            "pnpm (Node toolchain)",
        );
    }
    if uses("yarn", &["yarn.lock"]) {
        push(
            &["yarn install", "yarn test", "yarn run"],
            "yarn (Node toolchain)",
        );
    }
    if uses("python", &["pyproject.toml", "requirements.txt"])
        || uses("python3", &[])
        || uses("pip", &[])
    {
        push(
            &[
                "python -m pytest",
                "python -m unittest",
                "python3 -m pytest",
                "python3 -m unittest",
                "pip install",
            ],
            "python toolchain",
        );
    }
    if uses("go", &["go.mod"]) {
        push(&["go build", "go test", "go vet", "go mod"], "go toolchain");
    }
}

/// Everything the project itself names: from the configuration and, when loaded, the plan.
pub fn project_entries(
    config: &PrismConfig,
    dag: Option<&TicketDag>,
    workspace: Option<&Path>,
) -> Vec<AllowEntry> {
    let mut out = Vec::new();
    if let Some(dag) = dag {
        add_command_lines(&mut out, &dag.setup_commands, "setup command");
    }
    for machine in std::iter::once(&config.state_machines.planning)
        .chain(config.state_machines.implementation_machines())
    {
        for state in &machine.states {
            let origin = format!("required command of state {}", state.id);
            add_command_lines(&mut out, &state.required_commands, &origin);
            add_command_lines(
                &mut out,
                &state.required_failing_commands,
                &format!("required (must fail) command of state {}", state.id),
            );
        }
    }
    add_command_lines(
        &mut out,
        &config.git.merge_gate_commands,
        "merge gate command",
    );
    if let Some(dag) = dag {
        for ticket in &dag.tickets {
            let origin = format!("gate command of {}", ticket.id);
            add_command_lines(&mut out, &ticket.gate_commands, &origin);
        }
        add_command_lines(
            &mut out,
            std::iter::once(&dag.conventions.app_smoke).filter(|s| !s.trim().is_empty()),
            "app smoke command",
        );
    }
    if let Some(smoke) = config
        .runner
        .as_ref()
        .and_then(|r| r.app_smoke.as_ref())
        .filter(|s| !s.trim().is_empty())
    {
        add_command_lines(&mut out, std::iter::once(smoke), "app smoke command");
    }
    if let Some(ws) = workspace {
        // A scope's own checks are commands the project names, like a plan's gate commands.
        for scope in crate::scope::load_all(ws) {
            let id = scope.id.clone();
            add_command_lines(
                &mut out,
                &scope.checks.setup,
                &format!("setup check of scope {id}"),
            );
            add_command_lines(
                &mut out,
                &scope.checks.ticket,
                &format!("ticket check of scope {id}"),
            );
            add_command_lines(
                &mut out,
                &scope.checks.milestone,
                &format!("milestone check of scope {id}"),
            );
        }
        for (rel, origin) in [
            (".prism/launch.json", "launch command"),
            ("launch.json", "launch command"),
        ] {
            if let Ok(text) = std::fs::read_to_string(ws.join(rel)) {
                add_command_lines(&mut out, &launch_commands(&text), origin);
            }
        }
    }
    let programs: Vec<String> = out
        .iter()
        .filter_map(|e| e.command.split_whitespace().next().map(str::to_string))
        .collect();
    for g in GIT_READ_ONLY {
        add(&mut out, g.to_string(), AllowSource::Git, "git (read-only)");
    }
    // Tools of add-on packs that a person approved: `prism pack run <pack> ...` only (never
    // `pack approve`, and never a pack that is new or changed).
    for p in crate::pack_run::approved_allow_prefixes(workspace, config) {
        add(
            &mut out,
            p,
            AllowSource::Project,
            "add-on pack tools (prism pack run)",
        );
    }
    for g in GIT_LOCAL_WRITE {
        add(
            &mut out,
            g.to_string(),
            AllowSource::Git,
            "git (local writes, never push)",
        );
    }
    for c in FILE_SETUP {
        add(
            &mut out,
            c.to_string(),
            AllowSource::Toolchain,
            "file setup inside the working folder",
        );
    }
    for c in SHELL_READ_ONLY.iter().chain(["test"].iter()) {
        add(
            &mut out,
            c.to_string(),
            AllowSource::Toolchain,
            "read-only shell tool",
        );
    }
    toolchain_entries(&mut out, &programs, workspace);
    if let Some(ws) = workspace {
        artifact_entries(&mut out, ws);
    }
    out
}

/// The project's own runnable artifacts, read from its manifests: the built binaries of a Cargo
/// package, the module or script a Python project runs, the `bin`/`main` files of a Node package.
/// Only what the project defines.
fn artifact_entries(out: &mut Vec<AllowEntry>, ws: &Path) {
    let mut push = |cmd: String, origin: &str| add(out, cmd, AllowSource::Project, origin);
    if let Some(cargo) = std::fs::read_to_string(ws.join("Cargo.toml"))
        .ok()
        .and_then(|t| toml::from_str::<toml::Value>(&t).ok())
    {
        let mut bins: Vec<String> = Vec::new();
        let package = cargo
            .get("package")
            .and_then(|p| p.get("name"))
            .and_then(|n| n.as_str());
        if let Some(arr) = cargo.get("bin").and_then(|b| b.as_array()) {
            bins.extend(
                arr.iter()
                    .filter_map(|b| b.get("name").and_then(|n| n.as_str()))
                    .map(str::to_string),
            );
        }
        if let Some(name) = package {
            // A package with `src/main.rs` builds a binary named after it.
            if ws.join("src/main.rs").is_file() {
                bins.push(name.to_string());
            }
        }
        if let Ok(dir) = std::fs::read_dir(ws.join("src/bin")) {
            for e in dir.flatten() {
                let path = e.path();
                if path.extension().is_some_and(|x| x == "rs") {
                    if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                        bins.push(stem.to_string());
                    }
                }
            }
        }
        for bin in bins {
            if !safe_artifact_name(&bin) {
                continue;
            }
            for dir in ["debug", "release"] {
                for prefix in ["./target", "target"] {
                    push(
                        format!("{prefix}/{dir}/{bin}"),
                        "built binary of this Cargo package",
                    );
                }
            }
        }
    }
    if let Some(py) = std::fs::read_to_string(ws.join("pyproject.toml"))
        .ok()
        .and_then(|t| toml::from_str::<toml::Value>(&t).ok())
    {
        let mut modules: Vec<String> = Vec::new();
        for scripts in [
            py.get("project").and_then(|p| p.get("scripts")),
            py.get("tool")
                .and_then(|t| t.get("poetry"))
                .and_then(|p| p.get("scripts")),
        ]
        .into_iter()
        .flatten()
        {
            if let Some(table) = scripts.as_table() {
                for target in table.values().filter_map(|v| v.as_str()) {
                    // `package.module:function`
                    let module = target.split(':').next().unwrap_or("").trim();
                    if !module.is_empty() {
                        modules.push(module.to_string());
                        if let Some((pkg, _)) = module.split_once('.') {
                            modules.push(pkg.to_string());
                        }
                    }
                }
            }
        }
        if let Some(name) = py
            .get("project")
            .and_then(|p| p.get("name"))
            .or_else(|| {
                py.get("tool")
                    .and_then(|t| t.get("poetry"))
                    .and_then(|p| p.get("name"))
            })
            .and_then(|n| n.as_str())
        {
            let module = name.replace(['-', '.'], "_");
            if ws.join(&module).is_dir() || ws.join("src").join(&module).is_dir() {
                modules.push(module);
            }
        }
        for module in modules {
            if safe_artifact_name(&module) {
                for exe in ["python3", "python"] {
                    push(
                        format!("{exe} -m {module}"),
                        "module of this Python project",
                    );
                }
            }
        }
    }
    for entry in ["main.py", "app.py", "__main__.py", "manage.py"] {
        if ws.join(entry).is_file() {
            for exe in ["python3", "python"] {
                push(
                    format!("{exe} {entry}"),
                    "entry script of this Python project",
                );
            }
        }
    }
    if let Some(pkg) = std::fs::read_to_string(ws.join("package.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
    {
        let mut files: Vec<String> = Vec::new();
        match pkg.get("bin") {
            Some(serde_json::Value::String(s)) => files.push(s.clone()),
            Some(serde_json::Value::Object(map)) => {
                files.extend(map.values().filter_map(|v| v.as_str()).map(str::to_string))
            }
            _ => {}
        }
        if let Some(main) = pkg.get("main").and_then(|m| m.as_str()) {
            files.push(main.to_string());
        }
        for file in files {
            let file = file.trim_start_matches("./").to_string();
            if safe_artifact_name(&file) && !file.starts_with('/') && !file.contains("..") {
                push(
                    format!("node {file}"),
                    "bin or main file of this Node package",
                );
            }
        }
        if pkg
            .get("scripts")
            .and_then(|s| s.get("start"))
            .is_some_and(|s| s.is_string())
        {
            push("npm start".into(), "start script of this Node package");
        }
    }
}

/// A manifest-provided name that is safe to put in a rule: no spaces, quotes, globs or shell
/// characters.
fn safe_artifact_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/' | ':' | '@'))
}

/// The shell commands named in a `launch.json` (every string value under a key called `command`,
/// `run`, `build`, `start` or `cmd`, anywhere in the document).
fn launch_commands(text: &str) -> Vec<String> {
    fn walk(value: &serde_json::Value, out: &mut Vec<String>) {
        match value {
            serde_json::Value::Object(map) => {
                for (k, v) in map {
                    if matches!(k.as_str(), "command" | "run" | "build" | "start" | "cmd") {
                        if let Some(s) = v.as_str() {
                            out.push(s.to_string());
                        }
                    }
                    walk(v, out);
                }
            }
            serde_json::Value::Array(items) => items.iter().for_each(|v| walk(v, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(text) {
        walk(&value, &mut out);
    }
    out
}

/// The `[permissions]` table as it stands in `<workspace>/prism.config.toml` now, so a command a
/// person allowed while a run is going applies to the next dispatch. `fallback` when the file or
/// the table is missing or unreadable.
pub fn current_permissions(workspace: &Path, fallback: &PermissionsConfig) -> PermissionsConfig {
    let Ok(text) = std::fs::read_to_string(workspace.join("prism.config.toml")) else {
        return fallback.clone();
    };
    match toml::from_str::<toml::Value>(&text)
        .ok()
        .and_then(|v| v.get("permissions").cloned())
    {
        Some(table) => table.try_into().unwrap_or_else(|_| fallback.clone()),
        None => fallback.clone(),
    }
}

/// The effective permissions: the mode and, unless everything is allowed, the allowlist (project
/// entries first, then the user's).
pub fn effective(
    config: &PrismConfig,
    permissions: &PermissionsConfig,
    dag: Option<&TicketDag>,
    workspace: Option<&Path>,
) -> EffectivePermissions {
    if permissions.mode.allows_everything() {
        return EffectivePermissions {
            mode: permissions.mode,
            reviewers: permissions.reviewers,
            entries: Vec::new(),
        };
    }
    let mut entries = project_entries(config, dag, workspace);
    for user in &permissions.allowed_commands {
        add(
            &mut entries,
            normalize_user_command(user),
            AllowSource::User,
            "added by you",
        );
    }
    EffectivePermissions {
        mode: permissions.mode,
        reviewers: permissions.reviewers,
        entries,
    }
}

/// Load the plan of a workspace, when there is one.
pub fn load_dag(workspace: &Path) -> Option<TicketDag> {
    [
        workspace.join(".prism").join("tickets-dag.json"),
        workspace.join("tickets-dag.json"),
    ]
    .into_iter()
    .find(|p| p.is_file())
    .and_then(|p| TicketDag::load_from_file(p).ok())
}

/// The effective permissions of a workspace, from the files on disk now.
pub fn effective_for_workspace(workspace: &Path) -> Result<EffectivePermissions, String> {
    let config = PrismConfig::load_from_file(workspace.join("prism.config.toml"))
        .map_err(|e| format!("could not read prism.config.toml: {e}"))?;
    let permissions = current_permissions(workspace, &config.permissions_config());
    Ok(effective(
        &config,
        &permissions,
        load_dag(workspace).as_ref(),
        Some(workspace),
    ))
}

/// `Bash(<prefix>:*)` rule of an allowlist entry.
pub fn claude_rule(command: &str) -> String {
    format!("Bash({command}:*)")
}

/// The `--allowedTools` argument pairs Claude Code gets for `entries`.
pub fn claude_allowed_tools_args(entries: &[AllowEntry]) -> Vec<String> {
    entries
        .iter()
        .flat_map(|e| ["--allowedTools".to_string(), claude_rule(&e.command)])
        .collect()
}

/// Claude rules that let an agent read its own worktree with `git -C <exact path> <verb>`
/// (status, diff, log, show). Built from that dispatch's worktree path, so no other folder matches.
pub fn git_worktree_read_rules(worktree: &Path) -> Vec<String> {
    let dir = worktree.display();
    ["status", "diff", "log", "show"]
        .iter()
        .map(|verb| claude_rule(&format!("git -C {dir} {verb}")))
        .collect()
}

/// `[permissions]` text for the config file.
pub fn render_section(permissions: &PermissionsConfig) -> String {
    let mut out = String::from("[permissions]\n");
    out.push_str(&format!("mode = \"{}\"\n", permissions.mode.as_str()));
    if permissions.reviewers != ReviewerPermissions::default() {
        out.push_str(&format!(
            "reviewers = \"{}\"\n",
            permissions.reviewers.as_str()
        ));
    }
    if !permissions.allowed_commands.is_empty() {
        out.push_str("allowed_commands = [\n");
        for c in &permissions.allowed_commands {
            out.push_str(&format!("  {},\n", toml_string(c)));
        }
        out.push_str("]\n");
    }
    out
}

fn toml_string(s: &str) -> String {
    let mut out = String::from("\"");
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Write `[permissions]` into `<workspace>/prism.config.toml`, replacing the table when it is
/// there and appending it otherwise; every other line (comments included) is kept.
pub fn write_permissions(workspace: &Path, permissions: &PermissionsConfig) -> Result<(), String> {
    let path = workspace.join("prism.config.toml");
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("could not read {}: {e}", path.display()))?;
    let section = render_section(permissions);
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.iter().position(|l| l.trim() == "[permissions]");
    let mut out = String::new();
    match start {
        Some(start) => {
            let end = lines[start + 1..]
                .iter()
                .position(|l| {
                    let t = l.trim_start();
                    t.starts_with('[')
                })
                .map(|p| start + 1 + p)
                .unwrap_or(lines.len());
            for l in &lines[..start] {
                out.push_str(l);
                out.push('\n');
            }
            out.push_str(&section);
            if end < lines.len() {
                out.push('\n');
            }
            for l in &lines[end..] {
                out.push_str(l);
                out.push('\n');
            }
        }
        None => {
            out.push_str(text.trim_end());
            out.push_str("\n\n");
            out.push_str(&section);
        }
    }
    std::fs::write(&path, out).map_err(|e| format!("could not write {}: {e}", path.display()))
}

/// Add `command` to the user's list (idempotent). Returns the prefix that was stored.
pub fn allow_command(workspace: &Path, command: &str) -> Result<String, String> {
    let prefix = normalize_user_command(command);
    if prefix.is_empty() {
        return Err("the command is empty".to_string());
    }
    let config = PrismConfig::load_from_file(workspace.join("prism.config.toml"))
        .map_err(|e| format!("could not read prism.config.toml: {e}"))?;
    let mut permissions = current_permissions(workspace, &config.permissions_config());
    if !permissions.allowed_commands.contains(&prefix) {
        permissions.allowed_commands.push(prefix.clone());
    }
    write_permissions(workspace, &permissions)?;
    Ok(prefix)
}

/// Add what a refused command stands for (its program and subcommand, `cargo test` for
/// `cargo test --quiet`; one entry per simple command of a compound line) to the user's list.
/// Returns the prefixes stored.
pub fn allow_refused_command(workspace: &Path, command: &str) -> Result<Vec<String>, String> {
    // A card's list is joined with ` ; `; each part is judged on its own, and a part that cannot
    // be allowed safely (`git -C ...`, `${...}`, a file tool) is never stored.
    let parts = refusal_parts(&[command.to_string()]);
    if parts.allowable.is_empty() {
        let note = parts.skipped_note();
        if !note.is_empty() {
            return Err(format!("nothing in it can be allowed safely: {note}"));
        }
        // Only plumbing (`cat`, `ls`, ...): the person allows the command as written.
        let prefix = normalize_user_command(command);
        allow_command(workspace, &prefix)?;
        return Ok(vec![prefix]);
    }
    for prefix in &parts.allowable {
        allow_command(workspace, prefix)?;
    }
    Ok(parts.allowable)
}

/// Remove `command` from the user's list. Returns whether it was there.
pub fn remove_command(workspace: &Path, command: &str) -> Result<bool, String> {
    let prefix = normalize_user_command(command);
    let config = PrismConfig::load_from_file(workspace.join("prism.config.toml"))
        .map_err(|e| format!("could not read prism.config.toml: {e}"))?;
    let mut permissions = current_permissions(workspace, &config.permissions_config());
    let before = permissions.allowed_commands.len();
    permissions
        .allowed_commands
        .retain(|c| normalize_user_command(c) != prefix);
    let removed = permissions.allowed_commands.len() != before;
    if removed {
        write_permissions(workspace, &permissions)?;
    }
    Ok(removed)
}

/// Set the mode (the user's list is kept).
pub fn set_mode(workspace: &Path, mode: PermissionMode) -> Result<(), String> {
    let config = PrismConfig::load_from_file(workspace.join("prism.config.toml"))
        .map_err(|e| format!("could not read prism.config.toml: {e}"))?;
    let mut permissions = current_permissions(workspace, &config.permissions_config());
    permissions.mode = mode;
    write_permissions(workspace, &permissions)
}

/// Release the tickets that wait on a permission card whose command `matches`, answered through
/// the same path as `prism ticket resolve` (a live run applies it from its inbox). Returns the
/// number of cards released.
fn release_permission_cards(workspace: &Path, note: &str, matches: impl Fn(&str) -> bool) -> usize {
    let Ok(Some(state)) = crate::runner::load_run_state(workspace) else {
        return 0;
    };
    let mut released = 0;
    for (key, request) in &state.human_requests {
        let Some(command) = key.strip_prefix(crate::runner::human::PERMISSION_KEY_PREFIX) else {
            continue;
        };
        if !matches(command) {
            continue;
        }
        // Tickets first (one resolution releases every ticket of the card), then the
        // milestones whose check was stopped by the refusal.
        if let Some(ticket) = request
            .tickets
            .iter()
            .find(|t| !t.starts_with("milestone:"))
        {
            if crate::runner::resolve_ticket_escalation(workspace, ticket, note, None, None).is_ok()
            {
                released += 1;
            }
        }
        for milestone in request
            .tickets
            .iter()
            .filter_map(|t| t.strip_prefix("milestone:"))
        {
            if crate::runner::resolve_milestone_block(workspace, milestone, note).is_ok() {
                released += 1;
            }
        }
    }
    released
}

/// `prism permissions allow`: add the command and release the cards that wait on it. Returns the
/// stored prefix and the number of cards released.
pub fn allow_and_release(workspace: &Path, command: &str) -> Result<(String, usize), String> {
    let prefix = if command.contains([';', '&', '|']) {
        // A compound command (or a card's whole list): allow each of its commands.
        allow_refused_command(workspace, command)?.join(" ; ")
    } else {
        allow_command(workspace, command)?
    };
    // A card lists every command the agent was refused (joined with ` ; `): it is released once
    // each of them is allowed.
    let allowed: Vec<String> = PrismConfig::load_from_file(workspace.join("prism.config.toml"))
        .map(|config| {
            let permissions = current_permissions(workspace, &config.permissions_config());
            let dag = load_dag(workspace);
            effective(&config, &permissions, dag.as_ref(), Some(workspace))
                .entries
                .into_iter()
                .map(|e| e.command)
                .collect()
        })
        .unwrap_or_default();
    let covered = |p: &str| {
        allowed
            .iter()
            .any(|a| p == a || p.starts_with(&format!("{a} ")))
    };
    let released = release_permission_cards(
        workspace,
        "1 allowed with `prism permissions allow`",
        |card_command| {
            let card = normalize_user_command(card_command);
            if card == prefix || card.starts_with(&format!("{prefix} ")) {
                return true;
            }
            let prefixes = command_prefixes(card_command);
            !prefixes.is_empty() && prefixes.iter().all(|p| covered(p))
        },
    );
    Ok((prefix, released))
}

/// `prism permissions mode`: set the mode; allow_everything also releases every permission card.
/// Returns the number of cards released.
pub fn set_mode_and_release(workspace: &Path, mode: PermissionMode) -> Result<usize, String> {
    set_mode(workspace, mode)?;
    Ok(if mode.allows_everything() {
        release_permission_cards(
            workspace,
            "2 switched to allow_everything with `prism permissions mode`",
            |_| true,
        )
    } else {
        0
    })
}

/// Set who reviewers may run what for (the rest of `[permissions]` is kept).
pub fn set_reviewers(workspace: &Path, reviewers: ReviewerPermissions) -> Result<(), String> {
    let config = PrismConfig::load_from_file(workspace.join("prism.config.toml"))
        .map_err(|e| format!("could not read prism.config.toml: {e}"))?;
    let mut permissions = current_permissions(workspace, &config.permissions_config());
    permissions.reviewers = reviewers;
    write_permissions(workspace, &permissions)
}

/// The line about reviewers shown by `prism permissions show` and the plan summary.
pub fn reviewers_line(effective: &EffectivePermissions) -> String {
    if effective.mode.allows_everything() {
        return "Reviewers (milestone and release checks): allow_everything, like every agent."
            .to_string();
    }
    format!(
        "Reviewers (milestone and release checks): {} - {}",
        effective.reviewers.as_str(),
        effective.reviewers.describe()
    )
}

/// The text of `prism permissions show`.
pub fn describe(effective: &EffectivePermissions, user_only_note: bool) -> String {
    let mut out = format!(
        "Permission mode: {} - {}\n",
        effective.mode.as_str(),
        effective.mode.describe()
    );
    out.push_str(&reviewers_line(effective));
    out.push('\n');
    if effective.mode.allows_everything() {
        out.push_str(ALLOW_EVERYTHING_WARNING);
        out.push('\n');
        if user_only_note {
            out.push_str("No allowlist applies.\n");
        }
        return out;
    }
    out.push_str(&format!(
        "Agents may run {} command(s) (edits stay allowed):\n",
        effective.entries.len()
    ));
    for e in &effective.entries {
        out.push_str(&format!(
            "  {:<32} [{}] {}\n",
            e.command,
            e.source.as_str(),
            e.origin
        ));
    }
    out.push_str(
        "Change it: `prism permissions allow '<command>'`, `prism permissions remove '<command>'`, `prism permissions mode <project_commands|approved_list|allow_everything>`, `prism permissions reviewers <allow_everything|same_as_agents>`.\n",
    );
    out
}

/// What the harnesses other than Claude Code do with the mode, for `prism doctor`.
pub fn harness_support_note(harness: &str, mode: PermissionMode) -> String {
    let everything = mode.allows_everything();
    match harness {
        "claude" => {
            if everything {
                "Claude Code: --permission-mode bypassPermissions (no allowlist).".to_string()
            } else {
                "Claude Code: --permission-mode acceptEdits plus one --allowedTools \"Bash(<command>:*)\" per allowed command.".to_string()
            }
        }
        "opencode" => "OpenCode: PRISM always passes --auto (permissions not explicitly denied are approved), so the mode does not narrow what it runs; there is no per-command allowlist flag.".to_string(),
        "pi" => "Pi: has no permission system in headless mode; agents run any command whatever the mode.".to_string(),
        "codex" => {
            if everything {
                "Codex: --dangerously-bypass-approvals-and-sandbox.".to_string()
            } else {
                "Codex: --sandbox workspace-write (commands run, writes stay in the workspace); Codex has no per-command allowlist flag, so the list is not applied.".to_string()
            }
        }
        other => format!(
            "{other}: no permission flags are known; the mode maps to the harness default."
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefixes_keep_program_and_subcommand() {
        assert_eq!(command_prefixes("cargo test --quiet"), vec!["cargo test"]);
        assert_eq!(
            command_prefixes("cargo +1.93.1 clippy --all-targets -- -D warnings"),
            vec!["cargo +1.93.1 clippy"]
        );
        assert_eq!(
            command_prefixes("npm run test:e2e -- --workers 2"),
            vec!["npm run test:e2e"]
        );
        assert_eq!(
            command_prefixes("python -m unittest discover -s tests"),
            vec!["python -m unittest"]
        );
        assert_eq!(
            command_prefixes("./scripts/check.sh --fast"),
            vec!["./scripts/check.sh"]
        );
        assert_eq!(
            command_prefixes("cd app && npm ci && npm test 2>&1 | tail -5"),
            vec!["npm ci", "npm test"]
        );
        assert_eq!(
            command_prefixes("[timeout 600s] FOO=1 make test"),
            vec!["make test"]
        );
        assert_eq!(
            command_prefixes("bash scripts/setup.sh"),
            vec!["bash scripts/setup.sh"]
        );
    }

    #[test]
    fn user_commands_are_normalised() {
        assert_eq!(normalize_user_command("cargo test:*"), "cargo test");
        assert_eq!(normalize_user_command("  git  status *"), "git status");
    }

    #[test]
    fn section_round_trips_through_the_file() {
        let dir = crate::test_tmp::registered(format!("prism-perm-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("prism.config.toml");
        std::fs::write(&file, "# keep me\n[harness]\nactive = \"claude\"\n\n[permissions]\nmode = \"approved_list\"\n\n[planning]\nx = 1\n").unwrap();
        write_permissions(
            &dir,
            &PermissionsConfig {
                mode: PermissionMode::AllowEverything,
                reviewers: ReviewerPermissions::SameAsAgents,
                allowed_commands: vec!["make \"x\"".into()],
            },
        )
        .unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.starts_with("# keep me"));
        assert!(text.contains("[planning]"));
        assert_eq!(text.matches("[permissions]").count(), 1);
        let parsed: toml::Value = toml::from_str(&text).unwrap();
        let back: PermissionsConfig = parsed["permissions"].clone().try_into().unwrap();
        assert_eq!(back.mode, PermissionMode::AllowEverything);
        assert_eq!(back.reviewers, ReviewerPermissions::SameAsAgents);
        assert_eq!(back.allowed_commands, vec!["make \"x\""]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
