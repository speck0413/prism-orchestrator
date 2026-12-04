//! `prism scope list | show | new | edit | on | off | remove`: the CLI over [`crate::scope`].

use crate::cli::CliError;
use crate::dag::TicketDag;
use crate::scope::{self, CheckoutMode, Scope};
use serde_json::json;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

const USAGE: &str = "\
prism scope list [--json]
prism scope show <id> [--json]
prism scope new <id> --name <text> --change <path>... [--read <path>...] [--build <path>...]
                [--build-file <pattern>...] [--description <text>] [--setup <cmd>...]
                [--check <cmd>...] [--milestone-check <cmd>...] [--sparse | --full]
prism scope edit <id> [the same flags: a flag given replaces that part of the scope]
prism scope tree [<dir>] [--json]       (the folders of the repository, one level at a time, with file counts)
prism scope suggest \"<text>\" [--json]   (folders whose names match the words; no model is called)
prism scope check <id>     (try the scope's checks in a temporary folder made the way a ticket folder is)
prism scope on <id> | off <id> | remove <id>
(every form accepts --workspace <path>)";

fn usage(message: &str) -> CliError {
    CliError::Usage(format!("{message}\n\n{USAGE}"))
}

fn fail(message: impl Into<String>) -> CliError {
    CliError::Import(message.into())
}

/// Flags of `new` and `edit`: a list flag takes every value up to the next `--flag`.
#[derive(Default)]
struct Flags {
    workspace: Option<String>,
    json: bool,
    name: Option<String>,
    description: Option<String>,
    change: Option<Vec<String>>,
    read: Option<Vec<String>>,
    build: Option<Vec<String>>,
    build_files: Option<Vec<String>>,
    setup: Option<Vec<String>>,
    check: Option<Vec<String>>,
    milestone_check: Option<Vec<String>>,
    checkout: Option<CheckoutMode>,
    positional: Vec<String>,
}

fn parse(args: &[&str]) -> Result<Flags, CliError> {
    let mut f = Flags::default();
    let mut i = 0;
    while i < args.len() {
        let arg = args[i];
        i += 1;
        if !arg.starts_with("--") {
            f.positional.push(arg.to_string());
            continue;
        }
        let mut values = Vec::new();
        while i < args.len() && !args[i].starts_with("--") {
            values.push(args[i].to_string());
            i += 1;
        }
        let one = |values: &[String]| -> Result<String, CliError> {
            match values {
                [v] => Ok(v.clone()),
                _ => Err(usage(&format!("`{arg}` takes one value"))),
            }
        };
        let many = |values: Vec<String>| -> Result<Vec<String>, CliError> {
            if values.is_empty() {
                Err(usage(&format!("`{arg}` needs at least one value")))
            } else {
                Ok(values)
            }
        };
        match arg {
            "--workspace" => f.workspace = Some(one(&values)?),
            "--json" if values.is_empty() => f.json = true,
            "--sparse" if values.is_empty() => f.checkout = Some(CheckoutMode::Sparse),
            "--full" if values.is_empty() => f.checkout = Some(CheckoutMode::Full),
            "--name" => f.name = Some(one(&values)?),
            "--description" => f.description = Some(one(&values)?),
            "--change" => f.change = Some(many(values)?),
            "--read" => f.read = Some(many(values)?),
            "--build" => f.build = Some(many(values)?),
            "--build-file" => f.build_files = Some(many(values)?),
            "--setup" => f.setup = Some(many(values)?),
            "--check" => f.check = Some(many(values)?),
            "--milestone-check" => f.milestone_check = Some(many(values)?),
            other => return Err(usage(&format!("unknown flag `{other}`"))),
        }
    }
    Ok(f)
}

fn apply(scope: &mut Scope, f: &Flags) {
    if let Some(v) = &f.name {
        scope.name = v.clone();
    }
    if let Some(v) = &f.description {
        scope.description = v.clone();
    }
    if let Some(v) = &f.change {
        scope.change = v.clone();
    }
    if let Some(v) = &f.read {
        scope.read = v.clone();
    }
    if let Some(v) = &f.build {
        scope.build = v.clone();
    }
    if let Some(v) = &f.build_files {
        scope.build_files = v.clone();
    }
    if let Some(v) = &f.setup {
        scope.checks.setup = v.clone();
    }
    if let Some(v) = &f.check {
        scope.checks.ticket = v.clone();
    }
    if let Some(v) = &f.milestone_check {
        scope.checks.milestone = v.clone();
    }
    if f.checkout.is_some() {
        scope.checkout = f.checkout;
    }
}

fn workspace(f: &Flags, cwd: &Path) -> PathBuf {
    match &f.workspace {
        Some(w) => {
            let p = PathBuf::from(w);
            if p.is_absolute() {
                p
            } else {
                cwd.join(p)
            }
        }
        None => cwd.to_path_buf(),
    }
}

fn spec_path(root: &Path) -> String {
    crate::config::PrismConfig::load_from_file(root.join("prism.config.toml"))
        .map(|c| c.planning.spec_path)
        .unwrap_or_else(|_| crate::config::DEFAULT_SPEC_PATH.to_string())
}

/// Commits the scope files (and PRISM's other files) with `message`.
pub(crate) fn commit(root: &Path, message: &str) -> Result<(), CliError> {
    crate::import::commit_prism_files_as(root, &spec_path(root), message)
        .map(|_| ())
        .map_err(fail)
}

fn dag_of(root: &Path) -> Option<TicketDag> {
    TicketDag::load_from_file(crate::runner::default_dag_path(root)).ok()
}

pub fn run(args: &[&str], cwd: &Path) -> Result<String, CliError> {
    let Some((verb, rest)) = args.split_first() else {
        return Err(usage("missing `scope` subcommand"));
    };
    let f = parse(rest)?;
    let root = workspace(&f, cwd);
    let id = f.positional.first().map(String::as_str);
    match *verb {
        "list" => list(&root, &f),
        "show" => show(&root, id.ok_or_else(|| usage("missing <id>"))?, &f),
        "new" => new(&root, id.ok_or_else(|| usage("missing <id>"))?, &f),
        "edit" => edit(&root, id.ok_or_else(|| usage("missing <id>"))?, &f),
        "on" => set_enabled(&root, id.ok_or_else(|| usage("missing <id>"))?, true),
        "off" => set_enabled(&root, id.ok_or_else(|| usage("missing <id>"))?, false),
        "remove" => remove(&root, id.ok_or_else(|| usage("missing <id>"))?),
        "check" => check(&root, id.ok_or_else(|| usage("missing <id>"))?, &f),
        "tree" => tree(&root, id.unwrap_or(""), &f),
        "suggest" => suggest(&root, id.ok_or_else(|| usage("missing the words"))?, &f),
        other => Err(usage(&format!("unknown `scope` subcommand `{other}`"))),
    }
}

fn counts(dag: Option<&TicketDag>, id: &str) -> (usize, usize, usize) {
    match dag {
        Some(d) => (
            scope::milestones_of(d, id).len(),
            scope::tickets_of(d, id).len(),
            scope::unfinished_tickets(d, id).len(),
        ),
        None => (0, 0, 0),
    }
}

fn list(root: &Path, f: &Flags) -> Result<String, CliError> {
    let (scopes, problems) = scope::load_all_with_problems(root);
    let dag = dag_of(root);
    if f.json {
        let rows: Vec<_> = scopes
            .iter()
            .map(|s| {
                let (milestones, tickets, unfinished) = counts(dag.as_ref(), &s.id);
                json!({
                    "id": s.id,
                    "name": s.display_name(),
                    "enabled": s.enabled,
                    "change": s.change,
                    "read": s.read,
                    "build": s.build,
                    "milestones": milestones,
                    "tickets": tickets,
                    "unfinished_tickets": unfinished,
                })
            })
            .collect();
        return Ok(format!(
            "{}\n",
            serde_json::to_string_pretty(&json!({ "scopes": rows, "problems": problems }))
                .unwrap_or_default()
        ));
    }
    let mut out = String::new();
    if scopes.is_empty() {
        let _ = writeln!(
            out,
            "No scopes yet. Make one with `prism scope new <id> --name <text> --change <path>...`."
        );
    }
    for s in &scopes {
        let (milestones, tickets, _) = counts(dag.as_ref(), &s.id);
        let _ = writeln!(
            out,
            "{:<20} {:<4} {}  (may change: {}; {} milestone(s), {} ticket(s))",
            s.id,
            if s.enabled { "on" } else { "off" },
            s.display_name(),
            s.change.join(", "),
            milestones,
            tickets
        );
    }
    for p in problems {
        let _ = writeln!(out, "Problem: {p}");
    }
    Ok(out)
}

fn show(root: &Path, id: &str, f: &Flags) -> Result<String, CliError> {
    let s = scope::load(root, id).map_err(fail)?;
    let dag = dag_of(root);
    let milestones: Vec<_> = dag
        .as_ref()
        .map(|d| scope::milestones_of(d, id))
        .unwrap_or_default();
    let tickets: Vec<_> = dag
        .as_ref()
        .map(|d| scope::tickets_of(d, id))
        .unwrap_or_default();
    if f.json {
        let value = json!({
            "scope": s,
            "milestones": milestones.iter().map(|m| json!({
                "id": m.id, "version": m.version, "label": m.label,
            })).collect::<Vec<_>>(),
            "tickets": tickets.iter().map(|t| json!({
                "id": t.id, "title": t.title, "status": t.status.as_str(),
                "milestone": t.milestone_id,
            })).collect::<Vec<_>>(),
        });
        return Ok(format!(
            "{}\n",
            serde_json::to_string_pretty(&value).unwrap_or_default()
        ));
    }
    let mut out = String::new();
    let _ = writeln!(
        out,
        "{} ({}) is {}",
        s.display_name(),
        s.id,
        if s.enabled { "on" } else { "off" }
    );
    if !s.description.is_empty() {
        let _ = writeln!(out, "  {}", s.description);
    }
    let _ = writeln!(out, "  PRISM may change: {}", s.change.join(", "));
    if !s.read.is_empty() {
        let _ = writeln!(out, "  Can read, not change: {}", s.read.join(", "));
    }
    if !s.build.is_empty() {
        let _ = writeln!(out, "  Kept for the checks: {}", s.build.join(", "));
    }
    if !s.build_files.is_empty() {
        let _ = writeln!(out, "  Kept everywhere: {}", s.build_files.join(", "));
    }
    let mode = match s.checkout {
        Some(CheckoutMode::Sparse) => "sparse",
        Some(CheckoutMode::Full) => "full",
        None => "the project default",
    };
    let _ = writeln!(out, "  Ticket folders: {mode}");
    for (label, list) in [
        ("Setup", &s.checks.setup),
        ("Ticket checks", &s.checks.ticket),
        ("Milestone checks", &s.checks.milestone),
    ] {
        if !list.is_empty() {
            let _ = writeln!(out, "  {label}: {}", list.join("; "));
        }
    }
    let _ = writeln!(out, "  Milestones ({}):", milestones.len());
    for m in &milestones {
        let _ = writeln!(out, "    {} {} {}", m.id, m.version, m.label);
    }
    let _ = writeln!(out, "  Tickets ({}):", tickets.len());
    for t in &tickets {
        let _ = writeln!(out, "    {} [{}] {}", t.id, t.status.as_str(), t.title);
    }
    Ok(out)
}

fn finish_save(root: &Path, scope: Scope, message: &str) -> Result<String, CliError> {
    let scope = scope.normalized();
    scope::validate_in(root, &scope).map_err(fail)?;
    scope::save(root, &scope).map_err(fail)?;
    commit(root, message)?;
    let mut out = format!("Scope `{}` saved.\n", scope.id);
    let others = scope::load_all(root);
    for (other, what) in scope.change_overlaps(&others) {
        let _ = writeln!(
            out,
            "Note: {what} overlap with the scope `{other}`. That is safe (tickets own their files), but usually a mistake."
        );
    }
    Ok(out)
}

fn new(root: &Path, id: &str, f: &Flags) -> Result<String, CliError> {
    scope::validate_id(id).map_err(fail)?;
    if scope::scope_path(root, id).exists() {
        return Err(fail(format!(
            "A scope `{id}` already exists. Use `prism scope edit {id}` to change it; ids are never reused."
        )));
    }
    let mut s = Scope::new(id, Vec::new());
    apply(&mut s, f);
    finish_save(root, s, &format!("scope: add {id}"))
}

fn edit(root: &Path, id: &str, f: &Flags) -> Result<String, CliError> {
    let mut s = scope::load(root, id).map_err(fail)?;
    apply(&mut s, f);
    finish_save(root, s, &format!("scope: change {id}"))
}

pub fn set_enabled(root: &Path, id: &str, on: bool) -> Result<String, CliError> {
    let mut s = scope::load(root, id).map_err(fail)?;
    if s.enabled == on {
        return Ok(format!(
            "Scope `{id}` is already {}.\n",
            if on { "on" } else { "off" }
        ));
    }
    s.enabled = on;
    scope::save(root, &s).map_err(fail)?;
    commit(
        root,
        &format!("scope: switch {} {id}", if on { "on" } else { "off" }),
    )?;
    Ok(if on {
        format!("Scope `{id}` is on: its tickets can start again.\n")
    } else {
        format!("Scope `{id}` is off: its queued tickets wait; work already running finishes its step.\n")
    })
}

pub fn remove(root: &Path, id: &str) -> Result<String, CliError> {
    let s = scope::load(root, id).map_err(fail)?;
    if let Some(dag) = dag_of(root) {
        let open = scope::unfinished_tickets(&dag, id);
        if !open.is_empty() {
            let names: Vec<&str> = open.iter().take(5).map(|t| t.id.as_str()).collect();
            return Err(fail(format!(
                "Scope `{}` still has {} unfinished ticket(s) ({}). Finish or remove them first, or switch the scope off instead.",
                s.id,
                open.len(),
                names.join(", ")
            )));
        }
    }
    std::fs::remove_file(scope::scope_path(root, id)).map_err(|e| fail(e.to_string()))?;
    commit(root, &format!("scope: remove {id}"))?;
    Ok(format!("Scope `{id}` removed.\n"))
}

/// `prism scope check <id>`: the scope's checks in a temporary folder made like a ticket folder.
fn check(root: &Path, id: &str, f: &Flags) -> Result<String, CliError> {
    let config = crate::config::PrismConfig::load_from_file(root.join("prism.config.toml"))
        .map(|c| scope::config_of(&c))
        .unwrap_or_default();
    let report =
        scope::check_scope(root, &config, id, &crate::runner::ShellCommandRunner).map_err(fail)?;
    if f.json {
        let text = serde_json::to_string_pretty(&report).unwrap_or_default();
        return if report.passed() {
            Ok(format!("{text}\n"))
        } else {
            Err(fail(text))
        };
    }
    let mut out = String::new();
    let _ = writeln!(
        out,
        "Scope `{id}`: temporary {} folder with {} files on disk.",
        report.checkout, report.files_on_disk
    );
    if report.steps.is_empty() {
        let _ = writeln!(out, "The scope has no checks to try (add some with `prism scope edit {id} --check <command>`).");
    }
    for step in &report.steps {
        let _ = writeln!(
            out,
            "  [{}] {} {}  ({}, {:.1}s)",
            step.phase,
            if step.passed { "passed" } else { "FAILED" },
            step.command,
            match step.exit_code {
                Some(code) => format!("exit {code}"),
                None => "no exit code".to_string(),
            },
            step.seconds
        );
        if !step.passed && !step.output_tail.is_empty() {
            for line in step.output_tail.lines() {
                let _ = writeln!(out, "      {line}");
            }
        }
    }
    if report.passed() {
        let _ = writeln!(
            out,
            "The scope's checks pass in a folder that holds only the scope."
        );
        return Ok(out);
    }
    let _ = writeln!(
        out,
        "\nThe check could not pass with only the scope on disk. Options: add the folder it needs to --build (or --read) with `prism scope edit {id} ...`, change the check, or use --full so ticket folders hold the whole repository."
    );
    Err(fail(out))
}

fn tree(root: &Path, dir: &str, f: &Flags) -> Result<String, CliError> {
    let nodes = crate::scope_app::tree(root, dir).map_err(fail)?;
    if f.json {
        return Ok(format!(
            "{}\n",
            serde_json::to_string_pretty(&nodes).unwrap_or_default()
        ));
    }
    let mut out = String::new();
    for n in nodes {
        let _ = writeln!(
            out,
            "{}{}  ({} file{})",
            n.path,
            if n.is_dir { "/" } else { "" },
            n.files,
            if n.files == 1 { "" } else { "s" }
        );
    }
    Ok(out)
}

fn suggest(root: &Path, text: &str, f: &Flags) -> Result<String, CliError> {
    let found = crate::scope_app::suggest(root, text).map_err(fail)?;
    if f.json {
        return Ok(format!(
            "{}\n",
            serde_json::to_string_pretty(&found).unwrap_or_default()
        ));
    }
    if found.is_empty() {
        return Ok("No folder name matches those words.\n".into());
    }
    let mut out = String::new();
    for s in found {
        let _ = writeln!(out, "{:<7} {}  ({})", s.tier, s.path, s.reason);
    }
    let _ = writeln!(out, "Found by matching folder names. No AI was used.");
    Ok(out)
}
