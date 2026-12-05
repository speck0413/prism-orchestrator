use crate::config::{ConfigError, ConfigValidationError, PrismConfig};
use crate::dag::{DagError, DagLoadError, TicketDag, TicketStatus};
use crate::harness::TokenUsage;
use crate::harness::{
    check_model_endpoint, resolve_model_catalog, CliHarnessAdapter, CurlHttpProbeClient,
    HarnessError,
};
use crate::runner::{load_run_state, RunnerError, RunnerOptions, ShellCommandRunner};
use crate::standup::{
    build_tts_adapter, default_manifest_path, generate_milestone_review, CliPlaywrightAdapter,
    MockPlaywrightAdapter, PlaywrightCaptureAdapter, StandupError,
};
use crate::state_machine::{MachineKind, StateMachine, StateMachineError};
use crate::worktree::{WorktreeError, WorktreeManager};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use thiserror::Error;

const USAGE: &str = "\
PRISM (IDE 2.0) — Deterministic Rust orchestrator CLI

Usage:
  prism init [--config <path>]
  prism dag validate <file>
  prism status [<ticket>] [--workspace <path>] [--config <path>] [--dag <path>]
  prism worktree prepare <ticket_id> [--config <path>]
  prism worktree clean <ticket_id> [--config <path>]
  prism run [--dag <path>] [--config <path>] [--max-parallel <n>] [--max-usd <usd|-1>]
  prism pack list | approve <id> | call <id> <message> [json] [--workspace <path>]
  prism pause [--workspace <path>]
  prism stop [--workspace <path>]
  prism resume [--dag <path>] [--config <path>] [--max-parallel <n>] [--max-usd <usd|-1>]
  prism budget show | estimate | set <usd|-1|unlimited> | approve [<request_id>] [<usd>] | raise [--workspace <path>]
  prism budget off | on [--workspace <path>]
  prism pricing show [<model>] | refresh | source <models.dev|aws|url <url>|file|none> [--workspace <path>]
  prism budget request <usd|-1> --reason <text> [--by <role>] | decline <request_id> [--workspace <path>]
  prism review generate <milestone_id> [--dag <path>] [--config <path>] [--manifest <path>] [--workspace <path>]
  prism models list [--refresh] [--config <path>]
  prism models check <model_or_alias> [--config <path>]
  prism usage [--config <path>]
  prism doctor [--claude-call] [--workspace <path>]
  prism permissions show | allow <command> | remove <command>
                    | mode <project_commands|approved_list|allow_everything>
                    | reviewers <allow_everything|same_as_agents> [--workspace <path>]
  prism clean [--dry-run] [--workspace <path>]
  prism prompts list | diff <file> | restore <file>|--all [--workspace <path>]
  prism scaffold list | show <id> | restore <id>|--all [--workspace <path>]
  prism scaffold apply <id> --dir <path> [--param <name>=<value> ...] [--workspace <path>]
  prism workflow list | show <id> | restore <id>|--all [--workspace <path>]
  prism workflow apply <id> [--param <name>=<value> ...] [--workspace <path>]
  prism workflow save <id> --name <n> [--description <text>] [--workspace]
  prism workflow export <id> <file.zip|dir> | import <path> [--workspace] [--force]
  prism board show [<subject>] [--limit <n>] [--workspace <path>]
  prism board comment <subject> <text> [--workspace <path>]
  prism ticket submit <ticket_id> --summary <text> [--workspace <path>]
  prism ticket assign <ticket_id> (--model <[harness:]model_or_alias> | --human) [--workspace <path>]
  prism acceptance approve <issue_id ...|all> [--workspace <path>]
  prism decision override <decision_id> <option_number|text> [--workspace <path>]
  prism ticket approve <ticket_id> [--note <text>] [--workspace <path>]
  prism ticket reject <ticket_id> --note <text> [--workspace <path>]
  prism ticket resolve <ticket_id> --note <text> [--state <state_id>] [--workspace <path>]
  prism milestone resolve <milestone_id> --note <text> [--workspace <path>]
  prism plan generate --name <n> --user <text> --workflows <text> --constraints <text>
                      [--discovery <text>] [--workspace <path>] [--dry-run] [--resume] [--config <template>]
                      [--harness <h>] [--planning-model <m>] [--execution-model <m>]
                      [--test-strategy e2e_only|tdd] [--permission-mode project_commands|allow_everything]
                      [--workflow <id>] [--param <name>=<value> ...] [--max-parallel <n>]
                      [--check <text> ...] [--check-self <text> ...] [--decide <N|question>=<choice> ...]
                      [--answers <file.json>] [--skip-suggestions]
  prism plan extend \"<text>\" [--scope <id>] [--constraints <text>] [--harness <h>] [--planning-model <m>]
                    [--execution-model <m>] [--dry-run] [--decide <N|question>=<choice> ...]
                    [--run] [--json] [--workspace <path>]
  prism import <dir> [--want <text>] [--scope <id>] [--path <folder-or-glob>]... [--answers <file.json>] [--dry-run] [--force]
                     [--harness <h>] [--planning-model <m>] [--execution-model <m>] [--resume]
                     [--check <text> ...] [--decide <N|question>=<choice> ...] [--skip-suggestions]
  prism detect [<dir>] [--json]
  prism scope list [--json] | show <id> [--json] | on <id> | off <id> | check <id> | remove <id> [--workspace <path>]
  prism scope new <id> --name <text> --change <path>... [--read <path>...] [--build <path>...]
                       [--build-file <pattern>...] [--check <cmd>...] [--milestone-check <cmd>...]
                       [--setup <cmd>...] [--sparse | --full] [--workspace <path>]
  prism scope edit <id> [the same flags]
  prism clone <github-link-or-address> [<folder>] [--partial]
  prism --help | -h

Commands:
  init                           Validate prism.config.toml and .prism/agents/*.md
  dag validate <file>            Validate a tickets-dag.json file and print parallel waves
  status                         Show active Planning/Implementation state, ready tickets, and context limits
  worktree prepare <ticket_id>   Create an isolated git worktree and branch for a ticket
  worktree clean <ticket_id>     Remove a ticket's isolated git worktree and branch
  run                            Run ready tickets in a worker pool of isolated worktrees with crash recovery
  pause                          Ask the active run to pause once the agent steps in progress finish
  stop                           Stop the active run now: agents are killed, their steps are requeued
  resume                         Start a run again (refuses while one is active)
  budget                         The run's spending cap: show it, estimate the plan, set it (-1 = unlimited),
                                 approve the planner's proposal or a request, raise it after a pause;
                                 `budget off` switches cost tracking and limits off entirely
  pricing                        Model prices (models.dev, aws, a URL, a file or none) for estimates:
                                 show them, refresh them, choose the source
  review generate <milestone_id> Verify milestone slice coverage and generate a stand-up review reel
  models list                    Discover/list effective models, aliases, and endpoints (with cache)
  models check <model_or_alias>  Run pre-flight policy and endpoint liveness check on a model or alias
  usage                          Show token usage of the persisted run per model and per state role
  board show [<subject>]         Show the ticket board (subject: ticket ID, milestone:<id> or general)
  board comment <subject> <text> Add a note to the ticket board for other agents and humans
  ticket submit <ticket_id>      Hand in your work on a human-assigned ticket; QA, gates and merge follow
  ticket assign <ticket_id>      Assign a ticket to a model or to a human
  ticket approve <ticket_id>     Approve a ticket that waits at a human gate; it moves to its next step
  ticket reject <ticket_id>      Reject it with a note; it goes back to the step the gate names
  ticket resolve <ticket_id>     Unblock a blocked ticket with a note (optionally at a given state)
  doctor                         Check that the tools this project's plan needs are installed
                                 (--claude-call also makes one cheap Claude call and reports its context)
  clone <link> [<folder>]        Copy a repository (add --partial to copy the history and the list of
                                 files now and the files themselves only for the part you choose later)
  scope                          Scopes for very large repositories: what PRISM may change, what it may only
                                 read and the checks for that part; list, show, make, edit, switch on or off,
                                 remove
  permissions                    What agents may run: show the mode and the allowed commands (and where each
                                 came from), allow or remove a command, choose the mode, or choose what reviewers may run
  prompts list|diff|restore      Show which prompt and agent files differ from the factory defaults,
                                 what changed, or put a file back (nothing else ever overwrites an edit)
  scaffold list|show|apply|restore  The project scaffolds a plan can start from: list them, describe one,
                                 generate one into a directory to try it, or put a factory one back
  workflow list|show|apply|save|export|import|restore
                                 Implementation flow templates (PRISM's, Stripe's, Anthropic's, ...): list
                                 them, show one, apply one to this project, save the current flow as a
                                 template, share templates as a folder or zip
  import <dir>                   Bring an existing project into PRISM: scan it (docs, manifests, commands,
                                 tests), plan only the changes you want, take the project's own commands
                                 as gates (--dry-run prints the plan and writes nothing)
  plan generate                  Plan a new project from a brief: write the spec, ticket DAG, launch
                                 config and prism.config.toml into the workspace (--dry-run prints them)";

#[derive(Debug, Error)]
pub enum CliError {
    #[error("{0}\n\n{USAGE}")]
    Usage(String),
    #[error("{0}")]
    Config(#[from] ConfigError),
    #[error("configuration validation failed:\n{0}")]
    ConfigValidation(String),
    #[error("{0}")]
    DagLoad(#[from] DagLoadError),
    #[error("ticket DAG validation failed: {0}")]
    DagValidation(#[from] DagError),
    #[error("state machine error: {0}")]
    StateMachine(#[from] StateMachineError),
    #[error("worktree error: {0}")]
    Worktree(#[from] WorktreeError),
    #[error("stand-up review error: {0}")]
    Standup(#[from] StandupError),
    #[error("harness error: {0}")]
    Harness(#[from] HarnessError),
    #[error("orchestrator run error: {0}")]
    Runner(#[from] RunnerError),
    #[error("{0}")]
    ModelCheckFailed(String),
    #[error("{0}")]
    RunControl(String),
    #[error("{0}")]
    Workflow(#[from] crate::workflow::WorkflowError),
    #[error("plan generation failed: {0}")]
    Plan(#[from] crate::plan_gen::PlanGenError),
    #[error("{0}")]
    Import(String),
    #[error("{0}")]
    Scaffold(#[from] crate::scaffold::ScaffoldError),
    #[error("file error: {0}")]
    Io(#[from] std::io::Error),
}

/// Execute PRISM CLI commands against a working directory, returning formatted stdout.
pub fn run_cli<I, S>(args: I, cwd: &Path) -> Result<String, CliError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let args: Vec<String> = args.into_iter().map(|s| s.as_ref().to_string()).collect();
    let slices: Vec<&str> = args.iter().map(String::as_str).collect();

    match slices.as_slice() {
        [] | ["-h"] | ["--help"] | ["help"] => Ok(format!("{USAGE}\n")),
        ["init", rest @ ..] => cmd_init(rest, cwd),
        ["dag", "validate", file] => cmd_dag_validate(file, cwd),
        ["dag", "validate"] => Err(CliError::Usage(
            "missing <file> argument for `prism dag validate`".into(),
        )),
        ["dag", ..] => Err(CliError::Usage(
            "unknown `dag` subcommand; expected `prism dag validate <file>`".into(),
        )),
        ["status", rest @ ..] => cmd_status(rest, cwd),
        ["worktree", "prepare", rest @ ..] => cmd_worktree_prepare(rest, cwd),
        ["worktree", "clean", rest @ ..] => cmd_worktree_clean(rest, cwd),
        ["worktree", ..] => Err(CliError::Usage(
            "unknown `worktree` subcommand; expected `prism worktree prepare <ticket_id>` or `prism worktree clean <ticket_id>`"
                .into(),
        )),
        ["run", rest @ ..] => cmd_run(rest, cwd),
        ["pause", rest @ ..] => cmd_pause(rest, cwd),
        ["stop", rest @ ..] => cmd_stop(rest, cwd),
        ["resume", rest @ ..] => cmd_resume(rest, cwd),
        ["budget", rest @ ..] => cmd_budget(rest, cwd),
        ["pricing", rest @ ..] => cmd_pricing(rest, cwd),
        ["review", "generate", rest @ ..] => cmd_review_generate(rest, cwd),
        ["review", ..] => Err(CliError::Usage(
            "unknown `review` subcommand; expected `prism review generate <milestone_id> [--dag <path>] [--config <path>]`"
                .into(),
        )),
        ["models", "list", rest @ ..] => cmd_models_list(rest, cwd),
        ["models", "check", rest @ ..] => cmd_models_check(rest, cwd),
        ["models", ..] => Err(CliError::Usage(
            "unknown `models` subcommand; expected `prism models list [--refresh] [--config <path>]` or `prism models check <model_or_alias> [--config <path>]`"
                .into(),
        )),
        ["usage", rest @ ..] => cmd_usage(rest, cwd),
        ["doctor", rest @ ..] => cmd_doctor(rest, cwd),
        ["scope", rest @ ..] => crate::scope_cli::run(rest, cwd),
        ["pack", rest @ ..] => crate::pack_cli::run(rest, cwd),
        ["clone", rest @ ..] => cmd_clone(rest, cwd),
        ["permissions", rest @ ..] => cmd_permissions(rest, cwd),
        ["clean", rest @ ..] => cmd_clean(rest, cwd),
        ["prompts", rest @ ..] => cmd_prompts(rest, cwd),
        ["scaffold", rest @ ..] => cmd_scaffold(rest, cwd),
        ["workflow", rest @ ..] => cmd_workflow(rest, cwd),
        ["board", "show", rest @ ..] => cmd_board_show(rest, cwd),
        ["board", "comment", rest @ ..] => cmd_board_comment(rest, cwd),
        ["decision", "override", rest @ ..] => cmd_decision_override(rest, cwd),
        ["decision", ..] => Err(CliError::Usage(
            "unknown `decision` subcommand; expected `prism decision override <decision_id> <option_number|text> [--workspace <path>]`"
                .into(),
        )),
        ["acceptance", "approve", rest @ ..] => cmd_acceptance_approve(rest, cwd),
        ["acceptance", ..] => Err(CliError::Usage(
            "unknown `acceptance` subcommand; expected `prism acceptance approve <issue_id ...|all> [--workspace <path>]`"
                .into(),
        )),
        ["ticket", "submit", rest @ ..] => cmd_ticket_submit(rest, cwd),
        ["ticket", "assign", rest @ ..] => cmd_ticket_assign(rest, cwd),
        ["ticket", "approve", rest @ ..] => cmd_ticket_gate(rest, cwd, true),
        ["ticket", "reject", rest @ ..] => cmd_ticket_gate(rest, cwd, false),
        ["ticket", "resolve", rest @ ..] => cmd_ticket_resolve(rest, cwd),
        ["milestone", "resolve", rest @ ..] => cmd_milestone_resolve(rest, cwd),
        ["milestone", ..] => Err(CliError::Usage(
            "unknown `milestone` subcommand; expected `prism milestone resolve <milestone_id> --note <text> [--workspace <path>]`"
                .into(),
        )),
        ["plan", "generate", rest @ ..] => cmd_plan_generate(rest, cwd),
        ["plan", "extend", rest @ ..] => cmd_plan_extend(rest, cwd),
        ["import", rest @ ..] => cmd_import(rest, cwd),
        ["detect", rest @ ..] => cmd_detect(rest, cwd),
        ["plan", ..] => Err(CliError::Usage(
            "unknown `prism plan` subcommand; expected `prism plan generate ...` or `prism plan extend \"<text>\" ...`".into(),
        )),
        ["ticket", ..] => Err(CliError::Usage(
            "unknown `ticket` subcommand; expected `prism ticket submit <ticket_id> --summary <text>`, `prism ticket assign <ticket_id> (--model <[harness:]model_or_alias> | --human)`, `prism ticket approve <ticket_id> [--note <text>]`, `prism ticket reject <ticket_id> --note <text>` or `prism ticket resolve <ticket_id> --note <text> [--state <state_id>]`"
                .into(),
        )),
        ["board", ..] => Err(CliError::Usage(
            "unknown `board` subcommand; expected `prism board show [<subject>] [--limit <n>]` or `prism board comment <subject> <text>`"
                .into(),
        )),
        [unknown, ..] => Err(CliError::Usage(format!("unknown command '{unknown}'"))),
    }
}

fn cmd_init(args: &[&str], cwd: &Path) -> Result<String, CliError> {
    let config_path: PathBuf = match args {
        [] => cwd.join("prism.config.toml"),
        ["--config", path] => resolve_path(cwd, path),
        _ => {
            return Err(CliError::Usage(
                "invalid arguments for `prism init`; expected `prism init [--config <path>]`"
                    .into(),
            ));
        }
    };

    let workspace_root = config_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(cwd);

    let config = PrismConfig::load_from_file(&config_path)?;
    // Validation is one of the moments a missing or empty prompt or agent file is written from
    // its factory default. Files that exist are never touched.
    let mut populated = crate::prompts::ensure_files(workspace_root);
    populated.extend(crate::scaffold::ensure_files(workspace_root));
    populated.extend(crate::design::ensure_files(workspace_root));
    populated.extend(crate::workflow::ensure_files(workspace_root));
    let upgraded = crate::factory_files::take_upgraded(workspace_root);
    let pruned = crate::factory_files::take_pruned(workspace_root);
    let report = config
        .validate(workspace_root)
        .map_err(|errs| CliError::ConfigValidation(format_validation_errors(&errs)))?;

    let mut out = String::new();
    let _ = writeln!(out, "PRISM workspace validated.");
    if !populated.is_empty() {
        let _ = writeln!(
            out,
            "  Written from factory defaults ({}):",
            populated.len()
        );
        for file in &populated {
            let _ = writeln!(out, "    - {file}");
        }
    }
    if !pruned.is_empty() {
        let _ = writeln!(
            out,
            "  Removed untouched factory template copies ({}; PRISM reads them from its binary, edited ones are kept):",
            pruned.len()
        );
        for file in &pruned {
            let _ = writeln!(out, "    - {file}");
        }
    }
    if !upgraded.is_empty() {
        let _ = writeln!(
            out,
            "  Upgraded from older factory defaults ({}):",
            upgraded.len()
        );
        for file in &upgraded {
            let _ = writeln!(out, "    - {file}");
        }
    }
    for file in crate::prompts::list_files(workspace_root) {
        for name in &file.unknown_placeholders {
            let _ = writeln!(
                out,
                "  WARNING: {} uses the placeholder {{{{{name}}}}}, which PRISM does not fill in; it will be left as written.",
                file.path
            );
        }
        if file.signal_missing {
            let _ = writeln!(
                out,
                "  WARNING: {} no longer mentions the signal format; an agent that does not end with the JSON signal line cannot be understood.",
                file.path
            );
        }
    }
    let _ = writeln!(out, "  Config: {}", config_path.display());
    if let Ok(cfg) = PrismConfig::load_from_file(&config_path) {
        if !cfg.state_machines.flows.is_empty() {
            let _ = writeln!(out, "  Flows: {}", flows_line(&cfg));
        }
    }
    let _ = writeln!(out, "  Active harness: {}", report.active_harness);
    let _ = writeln!(
        out,
        "  State machines: planning ({} states), implementation ({} states)",
        report.planning_states, report.implementation_states
    );
    let _ = writeln!(
        out,
        "  Verified agent specs ({}):",
        report.verified_agent_specs.len()
    );
    for spec in &report.verified_agent_specs {
        let _ = writeln!(out, "    - {spec}");
    }
    if !report.additional_agent_files.is_empty() {
        let _ = writeln!(
            out,
            "  Additional agent specs ({}):",
            report.additional_agent_files.len()
        );
        for spec in &report.additional_agent_files {
            let _ = writeln!(out, "    - {spec}");
        }
    }
    let ladder_lines =
        crate::escalation::with_real_availability(&config, workspace_root, |avail| {
            crate::escalation::summary_lines(&config, avail)
        });
    for line in ladder_lines {
        let _ = writeln!(out, "  {line}");
    }

    Ok(out)
}

fn cmd_dag_validate(file: &str, cwd: &Path) -> Result<String, CliError> {
    let dag_path = resolve_path(cwd, file);
    let dag = TicketDag::load_from_file(&dag_path)?;
    dag.validate()?;
    let waves = dag.compute_parallel_waves()?;
    let ready: Vec<&str> = dag.ready_tickets().iter().map(|t| t.id.as_str()).collect();

    let mut out = String::new();
    let _ = writeln!(
        out,
        "Ticket DAG valid: {} ({}) — {} tickets, {} wave(s)",
        dag.project_name,
        dag.project_id,
        dag.tickets.len(),
        waves.len()
    );
    for (idx, wave) in waves.iter().enumerate() {
        let _ = writeln!(out, "  Wave {idx}: {}", wave.join(", "));
    }
    if ready.is_empty() {
        let _ = writeln!(out, "Ready tickets: (none)");
    } else {
        let _ = writeln!(out, "Ready tickets: {}", ready.join(", "));
    }

    Ok(out)
}

/// One line per ticket held for a problem with the machine: "Needs you — environment: <reason>".
/// `Acceptance: round 2 (running), 70% works for a user, 1 critical / 2 major / 0 minor`.
fn write_acceptance_lines(out: &mut String, state: &crate::runner::RunState) {
    let Some(acceptance) = &state.acceptance else {
        return;
    };
    let summary = acceptance.summary();
    let percent = summary
        .percent
        .map(|p| format!("{p}% works for a user"))
        .unwrap_or_else(|| "not measured".to_string());
    let _ = writeln!(
        out,
        "  Acceptance: round {} ({}), {percent}, {} critical / {} major / {} minor{}",
        summary.round,
        summary.phase,
        summary.critical,
        summary.major,
        summary.minor,
        match (&summary.outcome, &acceptance.release_tag) {
            (_, Some(tag)) => format!(", released as {tag}"),
            (Some(outcome), None) => format!(", {}", outcome.replace('_', " ")),
            _ => String::new(),
        }
    );
    if summary.phase == "awaiting_approval" {
        let _ = writeln!(
            out,
            "    Waiting for you: `prism acceptance approve <issue_id ...|all>` (report: {})",
            acceptance.report.as_deref().unwrap_or("-")
        );
    }
}

/// One line per milestone that waits for a person, naming the command that answers it.
fn write_milestone_wait_lines(out: &mut String, state: &crate::runner::RunState) {
    let mut milestones: Vec<&str> = state
        .needs_human
        .keys()
        .filter_map(|k| milestone_of_subject(k))
        .collect();
    milestones.sort_unstable();
    milestones.dedup();
    for id in milestones {
        let _ = writeln!(
            out,
            "  Waiting for you: milestone {id}. Answer with `prism milestone resolve {id} --note \"<what you did or decided>\"` (not `prism ticket resolve`)."
        );
    }
}

fn write_environment_lines(out: &mut String, state: &crate::runner::RunState) {
    let mut environment: Vec<(&str, String)> = state
        .tickets
        .values()
        .filter(|t| {
            t.status == TicketStatus::Blocked
                || (t.status == TicketStatus::AwaitingHuman && t.awaiting_request.is_some())
        })
        .filter(|t| {
            t.escalation.as_ref().is_some_and(|e| {
                !e.resolved && e.kind == crate::screening::KIND_ENVIRONMENT_BLOCKER
            })
        })
        .map(|t| {
            let shown = state
                .needs_human
                .get(&t.ticket_id)
                .cloned()
                .or_else(|| t.escalation.as_ref().map(|e| e.reason.clone()))
                .unwrap_or_default();
            (t.ticket_id.as_str(), shown)
        })
        .collect();
    environment.sort();
    for (ticket_id, shown) in environment {
        let shown = shown.split_whitespace().collect::<Vec<_>>().join(" ");
        let _ = writeln!(
            out,
            "  {shown} ({ticket_id}; fix the machine, then `prism ticket resolve {ticket_id} --note <text>`)"
        );
    }
}

/// "Cost so far" per ticket: what the harnesses reported for each ticket's dispatches.
fn write_ticket_cost_lines(out: &mut String, run_state: &crate::runner::RunState) {
    let mut rows: Vec<(&str, u64)> = run_state
        .tickets
        .values()
        .filter(|t| t.cost_micro_usd > 0)
        .map(|t| (t.ticket_id.as_str(), t.cost_micro_usd))
        .collect();
    if rows.is_empty() {
        return;
    }
    rows.sort_unstable_by(|a, b| a.0.cmp(b.0));
    let _ = writeln!(out, "Cost per ticket:");
    for (id, micro) in rows {
        let _ = writeln!(out, "  - {id}: ${:.2}", micro as f64 / 1e6);
    }
}

fn cmd_status(args: &[&str], cwd: &Path) -> Result<String, CliError> {
    let mut config_arg: Option<&str> = None;
    let mut dag_arg: Option<&str> = None;
    let mut workspace_arg: Option<&str> = None;
    let mut ticket_arg: Option<&str> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i] {
            "--workspace" => {
                if workspace_arg.is_some() {
                    return Err(CliError::Usage(
                        "duplicate `--workspace` flag for `prism status`".into(),
                    ));
                }
                let Some(&val) = args.get(i + 1) else {
                    return Err(CliError::Usage(
                        "missing value for `--workspace` in `prism status`".into(),
                    ));
                };
                workspace_arg = Some(val);
                i += 2;
            }
            "--config" => {
                if config_arg.is_some() {
                    return Err(CliError::Usage(
                        "duplicate `--config` flag for `prism status`".into(),
                    ));
                }
                let Some(&val) = args.get(i + 1) else {
                    return Err(CliError::Usage(
                        "missing value for `--config` in `prism status`".into(),
                    ));
                };
                config_arg = Some(val);
                i += 2;
            }
            "--dag" => {
                if dag_arg.is_some() {
                    return Err(CliError::Usage(
                        "duplicate `--dag` flag for `prism status`".into(),
                    ));
                }
                let Some(&val) = args.get(i + 1) else {
                    return Err(CliError::Usage(
                        "missing value for `--dag` in `prism status`".into(),
                    ));
                };
                dag_arg = Some(val);
                i += 2;
            }
            ticket if ticket_arg.is_none() && !ticket.starts_with('-') => {
                ticket_arg = Some(ticket);
                i += 1;
            }
            unexpected => {
                return Err(CliError::Usage(format!(
                    "unexpected argument '{unexpected}' for `prism status`; expected `prism status [<ticket>] [--workspace <path>] [--config <path>] [--dag <path>]`"
                )));
            }
        }
    }

    let config_path = match (config_arg, workspace_arg) {
        (Some(path), _) => resolve_path(cwd, path),
        (None, Some(ws)) => resolve_path(cwd, ws).join("prism.config.toml"),
        (None, None) => cwd.join("prism.config.toml"),
    };
    let workspace_root = config_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(cwd);

    let config = PrismConfig::load_from_file(&config_path)?;
    let planning_sm = StateMachine::new(
        MachineKind::Planning,
        config.state_machines.planning.policy,
        config.state_machines.planning.states.clone(),
    )?;
    let mut implementation_sm = StateMachine::new(
        MachineKind::Implementation,
        config.state_machines.implementation.policy,
        config.state_machines.implementation.states.clone(),
    )?;

    let loaded_dag = if let Some(raw_dag) = dag_arg {
        let path = resolve_path(cwd, raw_dag);
        let dag = TicketDag::load_from_file(&path)?;
        dag.validate()?;
        Some(dag)
    } else {
        discover_default_dag(workspace_root)?
    };

    let active_ticket_id = loaded_dag.as_ref().and_then(|dag| {
        let active = dag
            .tickets
            .iter()
            .find(|t| matches!(t.status, TicketStatus::InProgress | TicketStatus::InQa))?;
        // The active ticket's own flow (its machine), not always the default one.
        let machine = config.state_machines.flow(active.flow.as_deref());
        if let Ok(sm) = StateMachine::new(
            MachineKind::Implementation,
            machine.policy,
            machine.states.clone(),
        ) {
            implementation_sm = sm;
        }
        if let Ok(idx) = implementation_sm.index_of(&active.implementation_state) {
            implementation_sm.current_index = idx;
        }
        Some(active.id.as_str())
    });

    let mut out = String::new();
    let _ = writeln!(out, "PRISM Status");
    write_run_control_lines(&mut out, workspace_root);
    // With cost tracking and limits off there is no spend line at all.
    if config.budget_enabled() {
        let run_state = load_run_state(workspace_root).ok().flatten();
        let spent = run_state
            .as_ref()
            .map_or(0.0, |s| crate::runner::run_spent_micro(s) as f64 / 1e6);
        let cap = config.run_cap().map_err(CliError::ConfigValidation)?;
        let _ = writeln!(
            out,
            "  {}",
            crate::budget::spend_line(
                spent,
                cap,
                run_state.as_ref().and_then(|s| s.max_run_usd_override)
            )
        );
    }
    let _ = writeln!(out, "  Harness: {}", config.harness.active);
    let _ = writeln!(
        out,
        "  Planning state: {} ({}) [policy: {}, {} states]",
        planning_sm.current_state().id,
        planning_sm.current_state().label,
        planning_sm.policy,
        planning_sm.states.len()
    );
    match active_ticket_id {
        Some(ticket_id) => {
            let _ = writeln!(
                out,
                "  Implementation state: {} ({}) [active ticket: {}, policy: {}, {} states]",
                implementation_sm.current_state().id,
                implementation_sm.current_state().label,
                ticket_id,
                implementation_sm.policy,
                implementation_sm.states.len()
            );
        }
        None => {
            let _ = writeln!(
                out,
                "  Implementation state: {} ({}) [policy: {}, {} states]",
                implementation_sm.current_state().id,
                implementation_sm.current_state().label,
                implementation_sm.policy,
                implementation_sm.states.len()
            );
        }
    }

    if !config.state_machines.flows.is_empty() {
        let _ = writeln!(out, "  Flows: {}", flows_line(&config));
    }
    match &loaded_dag {
        Some(dag) => {
            let scopes_off = crate::scope::disabled_ids(workspace_root);
            let ready = dag.ready_tickets_except(&scopes_off);
            if ready.is_empty() {
                let _ = writeln!(out, "Ready tickets (0): (none)");
            } else {
                let _ = writeln!(out, "Ready tickets ({}):", ready.len());
                for ticket in ready {
                    let _ = writeln!(
                        out,
                        "  - {}: {} [model: {}, state: {}{}]",
                        ticket.id,
                        ticket.title,
                        ticket.model_assignment.model,
                        ticket.implementation_state,
                        ticket
                            .flow
                            .as_deref()
                            .map(|f| format!(", flow: {f}"))
                            .unwrap_or_default()
                    );
                }
            }
        }
        None => {
            let _ = writeln!(out, "Ready tickets: (none — no ticket DAG found)");
        }
    }
    if let Some(dag) = &loaded_dag {
        let scopes_off = crate::scope::disabled_ids(workspace_root);
        if !scopes_off.is_empty() {
            let waiting: Vec<String> = dag
                .tickets
                .iter()
                .filter(|t| t.status == TicketStatus::Queued)
                .filter_map(|t| crate::scope::waiting_reason(workspace_root, t, &scopes_off))
                .collect();
            for line in waiting {
                let _ = writeln!(out, "  - {line}");
            }
        }
    }

    // Agents: which pair runs each role, and what is out of usage right now.
    if !config.roles.is_empty() {
        let _ = writeln!(out, "Agents:");
        let mut names: Vec<&String> = config.roles.keys().collect();
        names.sort();
        for name in names {
            let role = &config.roles[name];
            let fallback = match &role.fallback {
                Some(crate::config::FallbackTarget::None) => " [if it runs out: wait]".to_string(),
                Some(crate::config::FallbackTarget::Pair(pair)) => {
                    format!(" [if it runs out: {}]", pair.label())
                }
                None => String::new(),
            };
            let _ = writeln!(
                out,
                "  - {name}: {} / {}{fallback}",
                role.harness.as_deref().unwrap_or(&config.harness.active),
                role.model.as_deref().unwrap_or("(state or ticket model)")
            );
        }
    }
    if let Ok(Some(run_state)) = load_run_state(workspace_root) {
        write_usage_wait_lines(&mut out, &run_state);
        write_promotion_lines(&mut out, &run_state);
        write_environment_lines(&mut out, &run_state);
        write_milestone_wait_lines(&mut out, &run_state);
        write_acceptance_lines(&mut out, &run_state);
        let mut approvals: Vec<&str> = run_state
            .tickets
            .values()
            .filter(|t| t.status == TicketStatus::AwaitingHuman && t.awaiting_approval.is_some())
            .map(|t| t.ticket_id.as_str())
            .collect();
        approvals.sort_unstable();
        if !approvals.is_empty() {
            let _ = writeln!(out, "Awaiting your approval: {}", approvals.join(", "));
        }
        if config.budget_enabled() {
            write_ticket_cost_lines(&mut out, &run_state);
        }
    }
    if let Some(ticket) = ticket_arg {
        write_run_lines(
            &mut out,
            ticket,
            load_run_state(workspace_root).ok().flatten().as_ref(),
        );
    }

    let _ = writeln!(out, "Context limits:");
    if config.context_limits.is_empty() {
        let _ = writeln!(
            out,
            "  - default: {} tokens (fallback)",
            config.context_limit_for("default")
        );
    } else {
        let mut limits: Vec<(&str, usize)> = config
            .context_limits
            .iter()
            .map(|(k, &v)| (k.as_str(), v))
            .collect();
        limits.sort_by(|a, b| a.0.cmp(b.0));
        for (model, limit) in limits {
            let _ = writeln!(out, "  - {model}: {limit} tokens");
        }
    }

    Ok(out)
}

fn cmd_worktree_prepare(args: &[&str], cwd: &Path) -> Result<String, CliError> {
    let (ticket_id, config_arg) = parse_worktree_args("prepare", args)?;
    let mgr = build_worktree_manager(cwd, config_arg)?;
    // A scoped ticket gets the sparse folder its scope describes, like a run would make.
    let root = match config_arg {
        Some(path) => resolve_path(cwd, path)
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| cwd.to_path_buf()),
        None => cwd.to_path_buf(),
    };
    let scope_id = TicketDag::load_from_file(crate::runner::default_dag_path(&root))
        .ok()
        .and_then(|d| d.tickets.iter().find(|t| t.id == ticket_id)?.scope.clone());
    let config = PrismConfig::load_from_file(root.join("prism.config.toml")).ok();
    let sparse = match (&config, scope_id.as_deref()) {
        (Some(config), Some(id)) => {
            crate::scope::sparse_set_for(&root, config, Some(id)).map_err(CliError::Import)?
        }
        _ => None,
    };
    let info = mgr.prepare_with(ticket_id, sparse.as_ref())?;

    let mut out = String::new();
    let _ = writeln!(out, "Worktree prepared for ticket {}.", info.ticket_id);
    let _ = writeln!(out, "  Branch: {}", info.branch);
    let _ = writeln!(out, "  Path: {}", info.path.display());
    Ok(out)
}

fn cmd_worktree_clean(args: &[&str], cwd: &Path) -> Result<String, CliError> {
    let (ticket_id, config_arg) = parse_worktree_args("clean", args)?;
    let mgr = build_worktree_manager(cwd, config_arg)?;
    let report = mgr.clean(ticket_id)?;

    let mut out = String::new();
    let _ = writeln!(out, "Worktree cleaned for ticket {}.", report.ticket_id);
    let _ = writeln!(
        out,
        "  Branch: {} (deleted: {})",
        report.branch, report.branch_deleted
    );
    let _ = writeln!(
        out,
        "  Path: {} (removed: {})",
        report.path.display(),
        report.worktree_removed
    );
    Ok(out)
}

fn parse_worktree_args<'a>(
    subcommand: &str,
    args: &[&'a str],
) -> Result<(&'a str, Option<&'a str>), CliError> {
    let mut ticket_id: Option<&'a str> = None;
    let mut config_arg: Option<&'a str> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i] {
            "--config" => {
                if config_arg.is_some() {
                    return Err(CliError::Usage(format!(
                        "duplicate `--config` flag for `prism worktree {subcommand}`"
                    )));
                }
                let Some(&val) = args.get(i + 1) else {
                    return Err(CliError::Usage(format!(
                        "missing value for `--config` in `prism worktree {subcommand}`"
                    )));
                };
                config_arg = Some(val);
                i += 2;
            }
            arg if arg.starts_with('-') => {
                return Err(CliError::Usage(format!(
                    "unexpected flag '{arg}' for `prism worktree {subcommand}`; expected `prism worktree {subcommand} <ticket_id> [--config <path>]`"
                )));
            }
            arg => {
                if ticket_id.is_some() {
                    return Err(CliError::Usage(format!(
                        "unexpected argument '{arg}' for `prism worktree {subcommand}`; expected `prism worktree {subcommand} <ticket_id> [--config <path>]`"
                    )));
                }
                ticket_id = Some(arg);
                i += 1;
            }
        }
    }

    let Some(ticket_id) = ticket_id else {
        return Err(CliError::Usage(format!(
            "missing <ticket_id> argument for `prism worktree {subcommand}`"
        )));
    };

    Ok((ticket_id, config_arg))
}

fn build_worktree_manager(
    cwd: &Path,
    config_arg: Option<&str>,
) -> Result<WorktreeManager, CliError> {
    if let Some(path) = config_arg {
        let config_path = resolve_path(cwd, path);
        let workspace_root = config_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(cwd);
        let config = PrismConfig::load_from_file(&config_path)?;
        return Ok(WorktreeManager::new(
            workspace_root,
            &config.git.worktree_root,
        ));
    }

    let default_config = cwd.join("prism.config.toml");
    if default_config.is_file() {
        let config = PrismConfig::load_from_file(&default_config)?;
        Ok(WorktreeManager::new(cwd, &config.git.worktree_root))
    } else {
        Ok(WorktreeManager::with_default_root(cwd))
    }
}

fn cmd_review_generate(args: &[&str], cwd: &Path) -> Result<String, CliError> {
    let mut milestone_id: Option<&str> = None;
    let mut dag_arg: Option<&str> = None;
    let mut config_arg: Option<&str> = None;
    let mut manifest_arg: Option<&str> = None;
    let mut workspace_arg: Option<&str> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i] {
            "--dag" => {
                if dag_arg.is_some() {
                    return Err(CliError::Usage(
                        "duplicate `--dag` flag for `prism review generate`".into(),
                    ));
                }
                let Some(&val) = args.get(i + 1) else {
                    return Err(CliError::Usage(
                        "missing value for `--dag` in `prism review generate`".into(),
                    ));
                };
                dag_arg = Some(val);
                i += 2;
            }
            "--config" => {
                if config_arg.is_some() {
                    return Err(CliError::Usage(
                        "duplicate `--config` flag for `prism review generate`".into(),
                    ));
                }
                let Some(&val) = args.get(i + 1) else {
                    return Err(CliError::Usage(
                        "missing value for `--config` in `prism review generate`".into(),
                    ));
                };
                config_arg = Some(val);
                i += 2;
            }
            "--manifest" => {
                if manifest_arg.is_some() {
                    return Err(CliError::Usage(
                        "duplicate `--manifest` flag for `prism review generate`".into(),
                    ));
                }
                let Some(&val) = args.get(i + 1) else {
                    return Err(CliError::Usage(
                        "missing value for `--manifest` in `prism review generate`".into(),
                    ));
                };
                manifest_arg = Some(val);
                i += 2;
            }
            "--workspace" => {
                if workspace_arg.is_some() {
                    return Err(CliError::Usage(
                        "duplicate `--workspace` flag for `prism review generate`".into(),
                    ));
                }
                let Some(&val) = args.get(i + 1) else {
                    return Err(CliError::Usage(
                        "missing value for `--workspace` in `prism review generate`".into(),
                    ));
                };
                workspace_arg = Some(val);
                i += 2;
            }
            arg if arg.starts_with('-') => {
                return Err(CliError::Usage(format!(
                    "unexpected flag '{arg}' for `prism review generate`; expected `prism review generate <milestone_id> [--dag <path>] [--config <path>] [--manifest <path>] [--workspace <path>]`"
                )));
            }
            arg => {
                if milestone_id.is_some() {
                    return Err(CliError::Usage(format!(
                        "unexpected argument '{arg}' for `prism review generate`; expected single <milestone_id>"
                    )));
                }
                milestone_id = Some(arg);
                i += 1;
            }
        }
    }

    let Some(milestone_id) = milestone_id else {
        return Err(CliError::Usage(
            "missing <milestone_id> argument for `prism review generate`".into(),
        ));
    };

    let config_path = match config_arg {
        Some(path) => resolve_path(cwd, path),
        None => cwd.join("prism.config.toml"),
    };
    let workspace_root_buf: PathBuf = match workspace_arg {
        Some(path) => resolve_path(cwd, path),
        None => config_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(cwd)
            .to_path_buf(),
    };
    let workspace_root = workspace_root_buf.as_path();

    let config = PrismConfig::load_from_file(&config_path)?;
    let standup_cfg = config.standup_review_config();

    let dag_path = match dag_arg {
        Some(path) => resolve_path(cwd, path),
        None => {
            let primary = workspace_root.join(".prism").join("tickets-dag.json");
            if primary.is_file() {
                primary
            } else {
                workspace_root.join("tickets-dag.json")
            }
        }
    };
    let mut dag = TicketDag::load_from_file(&dag_path)?;
    dag.validate()?;

    let manifest_path = match manifest_arg {
        Some(path) => resolve_path(cwd, path),
        None => default_manifest_path(workspace_root, &standup_cfg, milestone_id),
    };

    let tts_adapter = build_tts_adapter(&standup_cfg.tts_engine)?;
    let use_mock_capture = standup_cfg.tts_engine.eq_ignore_ascii_case("mock")
        || std::env::var("PRISM_MOCK_PLAYWRIGHT").as_deref() == Ok("1");
    let capture_adapter: Box<dyn PlaywrightCaptureAdapter> = if use_mock_capture {
        Box::new(MockPlaywrightAdapter)
    } else {
        Box::new(CliPlaywrightAdapter::default())
    };

    let report = generate_milestone_review(
        workspace_root,
        &standup_cfg,
        &dag,
        milestone_id,
        &manifest_path,
        capture_adapter.as_ref(),
        tts_adapter.as_ref(),
    )?;

    // The active runner (if any) is the single writer of the DAG; the update is queued for it.
    crate::runner::record_standup_artifact(
        workspace_root,
        &dag_path,
        &mut dag,
        milestone_id,
        &report.review_artifact_rel,
    )?;

    let mut out = String::new();
    let _ = writeln!(
        out,
        "Stand-up review generated for milestone {}.",
        report.milestone_id
    );
    let _ = writeln!(
        out,
        "  Covered slices ({}): {}",
        report.covered_tickets.len(),
        report.covered_tickets.join(", ")
    );
    let _ = writeln!(
        out,
        "  TTS narration: {} (voice: {}, {} tracks, audio_muxed: {})",
        report.tts_engine,
        report.tts_voice,
        report.narration_tracks.len(),
        report.audio_muxed
    );
    let _ = writeln!(out, "  Review artifact: {}", report.review_artifact_rel);
    let _ = writeln!(out, "  Manifest: {}", report.manifest_path.display());
    for warning in &report.warnings {
        let _ = writeln!(out, "  Warning: {warning}");
    }
    Ok(out)
}

fn cmd_models_list(args: &[&str], cwd: &Path) -> Result<String, CliError> {
    let mut refresh = false;
    let mut config_arg: Option<&str> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i] {
            "--refresh" => {
                refresh = true;
                i += 1;
            }
            "--config" => {
                if config_arg.is_some() {
                    return Err(CliError::Usage(
                        "duplicate `--config` flag for `prism models list`".into(),
                    ));
                }
                let Some(&val) = args.get(i + 1) else {
                    return Err(CliError::Usage(
                        "missing value for `--config` in `prism models list`".into(),
                    ));
                };
                config_arg = Some(val);
                i += 2;
            }
            unexpected => {
                return Err(CliError::Usage(format!(
                    "unexpected argument '{unexpected}' for `prism models list`; expected `prism models list [--refresh] [--config <path>]`"
                )));
            }
        }
    }

    let config_path = match config_arg {
        Some(path) => resolve_path(cwd, path),
        None => cwd.join("prism.config.toml"),
    };
    let workspace_root = config_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(cwd);

    let config = PrismConfig::load_from_file(&config_path)?;
    let prism_bin = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("prism"));
    let adapter = CliHarnessAdapter::from_prism_config_cli_only(&config, prism_bin)?;
    let http_client = CurlHttpProbeClient::default();
    let catalog = resolve_model_catalog(workspace_root, &config, &adapter, &http_client, refresh);

    let mut out = String::new();
    let source = if catalog.from_cache {
        "cache"
    } else {
        "live probe"
    };
    let verification = if catalog.verified {
        "verified"
    } else {
        "unverified"
    };
    let _ = writeln!(
        out,
        "PRISM Models ({}, source: {source}, status: {verification})",
        catalog.harness
    );

    if catalog.effective_models.is_empty() {
        let _ = writeln!(out, "Effective selectable pool (0): (none)");
    } else {
        let _ = writeln!(
            out,
            "Effective selectable pool ({}):",
            catalog.effective_models.len()
        );
        for model in &catalog.effective_models {
            let limit = config.context_limit_for(model);
            let _ = writeln!(out, "  - {model} (context limit: {limit} tokens)");
        }
    }

    if !catalog.aliases.is_empty() {
        let mut pairs: Vec<(&String, &String)> = catalog.aliases.iter().collect();
        pairs.sort_by(|a, b| a.0.cmp(b.0));
        let _ = writeln!(out, "Tier aliases ({}):", pairs.len());
        for (alias, target) in pairs {
            let _ = writeln!(out, "  - {alias} -> {target}");
        }
    }

    let models_cfg = config.models_config();
    if !models_cfg.endpoints.is_empty() {
        let mut ep_keys: Vec<&String> = models_cfg.endpoints.keys().collect();
        ep_keys.sort();
        let _ = writeln!(out, "Configured endpoints ({}):", ep_keys.len());
        for key in ep_keys {
            let ep = &models_cfg.endpoints[key];
            let _ = writeln!(
                out,
                "  - {key}: {} [model: {}, provider: {}]",
                ep.base_url, ep.model, ep.provider
            );
        }
    }

    if !catalog.warnings.is_empty() {
        let _ = writeln!(out, "Warnings:");
        for warning in &catalog.warnings {
            let _ = writeln!(out, "  - {warning}");
        }
    }

    Ok(out)
}

fn cmd_models_check(args: &[&str], cwd: &Path) -> Result<String, CliError> {
    let mut model_arg: Option<&str> = None;
    let mut config_arg: Option<&str> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i] {
            "--config" => {
                if config_arg.is_some() {
                    return Err(CliError::Usage(
                        "duplicate `--config` flag for `prism models check`".into(),
                    ));
                }
                let Some(&val) = args.get(i + 1) else {
                    return Err(CliError::Usage(
                        "missing value for `--config` in `prism models check`".into(),
                    ));
                };
                config_arg = Some(val);
                i += 2;
            }
            flag if flag.starts_with('-') => {
                return Err(CliError::Usage(format!(
                    "unexpected flag '{flag}' for `prism models check`; expected `prism models check <model_or_alias> [--config <path>]`"
                )));
            }
            arg => {
                if model_arg.is_some() {
                    return Err(CliError::Usage(format!(
                        "unexpected argument '{arg}' for `prism models check`; expected single <model_or_alias>"
                    )));
                }
                model_arg = Some(arg);
                i += 1;
            }
        }
    }

    let Some(model_or_alias) = model_arg else {
        return Err(CliError::Usage(
            "missing <model_or_alias> argument for `prism models check`".into(),
        ));
    };

    let config_path = match config_arg {
        Some(path) => resolve_path(cwd, path),
        None => cwd.join("prism.config.toml"),
    };
    let workspace_root = config_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(cwd);

    let config = PrismConfig::load_from_file(&config_path)?;
    let prism_bin = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("prism"));
    let adapter = CliHarnessAdapter::from_prism_config_cli_only(&config, prism_bin)?;
    let http_client = CurlHttpProbeClient::default();
    let report = check_model_endpoint(
        workspace_root,
        &config,
        model_or_alias,
        &adapter,
        &http_client,
    );

    let mut out = String::new();
    let status = if report.ok { "OK" } else { "FAILED" };
    let _ = writeln!(out, "PRISM Model Check: {status}");
    let _ = writeln!(out, "  Requested: {}", report.requested);
    let _ = writeln!(out, "  Resolved model: {}", report.resolved_model);
    let _ = writeln!(
        out,
        "  Policy: {}",
        if report.allowed_by_policy {
            "allowed"
        } else {
            "disallowed"
        }
    );
    if report.is_endpoint {
        if let Some(ref name) = report.endpoint_name {
            let _ = writeln!(out, "  Endpoint: {name}");
        }
        if let Some(ref base_url) = report.base_url {
            let _ = writeln!(out, "  Base URL: {base_url}");
        }
        if let Some(ok) = report.models_probe_ok {
            let _ = writeln!(
                out,
                "  /v1/models probe: {}",
                if ok { "OK" } else { "FAILED" }
            );
        }
        if let Some(ok) = report.chat_probe_ok {
            let _ = writeln!(
                out,
                "  /v1/chat/completions probe: {}",
                if ok { "OK" } else { "FAILED" }
            );
        }
        if let Some(ms) = report.latency_ms {
            let _ = writeln!(out, "  Latency: {ms} ms");
        }
    }
    let _ = writeln!(out, "  Verified: {}", report.verified);
    let _ = writeln!(out, "  Detail: {}", report.message);

    if report.ok {
        Ok(out)
    } else {
        Err(CliError::ModelCheckFailed(out.trim_end().to_string()))
    }
}

fn cmd_run(args: &[&str], cwd: &Path) -> Result<String, CliError> {
    let mut dag_arg: Option<&str> = None;
    let mut config_arg: Option<&str> = None;
    let mut max_parallel: usize = 2;
    let mut max_usd: Option<f64> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i] {
            "--dag" => {
                if dag_arg.is_some() {
                    return Err(CliError::Usage(
                        "duplicate `--dag` flag for `prism run`".into(),
                    ));
                }
                let Some(&val) = args.get(i + 1) else {
                    return Err(CliError::Usage(
                        "missing value for `--dag` in `prism run`".into(),
                    ));
                };
                dag_arg = Some(val);
                i += 2;
            }
            "--config" => {
                if config_arg.is_some() {
                    return Err(CliError::Usage(
                        "duplicate `--config` flag for `prism run`".into(),
                    ));
                }
                let Some(&val) = args.get(i + 1) else {
                    return Err(CliError::Usage(
                        "missing value for `--config` in `prism run`".into(),
                    ));
                };
                config_arg = Some(val);
                i += 2;
            }
            "--max-usd" => {
                let Some(&val) = args.get(i + 1) else {
                    return Err(CliError::Usage(
                        "missing value for `--max-usd` in `prism run`".into(),
                    ));
                };
                max_usd = Some(crate::budget::parse_cap(val).map_err(CliError::Usage)?);
                i += 2;
            }
            "--max-parallel" => {
                let Some(&val) = args.get(i + 1) else {
                    return Err(CliError::Usage(
                        "missing value for `--max-parallel` in `prism run`".into(),
                    ));
                };
                max_parallel = val.parse::<usize>().map_err(|_| {
                    CliError::Usage(format!(
                        "invalid value '{val}' for `--max-parallel`; expected a positive integer"
                    ))
                })?;
                if max_parallel == 0 {
                    return Err(CliError::Usage(
                        "`--max-parallel` must be at least 1".into(),
                    ));
                }
                i += 2;
            }
            unexpected => {
                let hint =
                    if unexpected == "-j" || unexpected == "--jobs" || unexpected.starts_with("-j")
                    {
                        " (to run tickets in parallel use `--max-parallel <n>`)"
                    } else {
                        ""
                    };
                return Err(CliError::Usage(format!(
                    "unexpected argument '{unexpected}' for `prism run`{hint}; expected `prism run [--dag <path>] [--config <path>] [--max-parallel <n>] [--max-usd <usd|-1>]`"
                )));
            }
        }
    }

    let config_path = match config_arg {
        Some(path) => resolve_path(cwd, path),
        None => cwd.join("prism.config.toml"),
    };
    let workspace_root = config_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(cwd);

    let config = PrismConfig::load_from_file(&config_path)?;
    let prism_bin = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("prism"));
    // Fail early on a misconfigured active harness; the registry then builds one adapter per
    // harness the roles name, on demand.
    CliHarnessAdapter::from_prism_config(&config, prism_bin.clone())?;
    let registry = crate::agents::CliHarnessRegistry::from_prism_config(&config, prism_bin)
        .with_workspace_root(workspace_root);
    let command_runner = ShellCommandRunner;

    let options = RunnerOptions {
        dag_path: dag_arg.map(|p| resolve_path(cwd, p)),
        config_path: Some(config_path.clone()),
        max_parallel,
        pause_flag: None,
        max_run_usd: max_usd,
    };

    // A redirected `> run.log` shows what the run is doing, one terse line per notable event.
    crate::runner::set_progress_stdout(true);
    let state = crate::runner::run_orchestrator_with_registry(
        workspace_root,
        &options,
        &registry,
        &command_runner,
    );
    crate::runner::set_progress_stdout(false);
    let state = state?;

    let verified_count = state
        .tickets
        .values()
        .filter(|t| t.status == TicketStatus::Verified)
        .count();
    let blocked_count = state
        .tickets
        .values()
        .filter(|t| t.status == TicketStatus::Blocked)
        .count();

    let mut out = String::new();
    let _ = writeln!(out, "PRISM Run: {:?}", state.status);
    let _ = writeln!(out, "  Run ID: {}", state.run_id);
    let _ = writeln!(out, "  Domain profile: {}", state.domain_profile);
    let _ = writeln!(out, "  Max parallel: {}", state.max_parallel);
    let _ = writeln!(
        out,
        "  Tickets: {} verified, {} blocked, {} total",
        verified_count,
        blocked_count,
        state.tickets.len()
    );
    let mut awaiting: Vec<&str> = state
        .tickets
        .values()
        .filter(|t| {
            t.status == TicketStatus::AwaitingHuman
                && t.awaiting_approval.is_none()
                && t.awaiting_request.is_none()
        })
        .map(|t| t.ticket_id.as_str())
        .collect();
    awaiting.sort_unstable();
    for request in state.human_requests.values() {
        let _ = writeln!(
            out,
            "  Needs your answer ({}): {} Affects {}. The card is in Agent Chat; answer with `prism ticket resolve {} --note \"<option number and what you did or decided>\"`.",
            request.kind,
            request.title,
            request.tickets.join(", "),
            request.tickets.first().map(String::as_str).unwrap_or("<ticket_id>")
        );
    }
    write_milestone_wait_lines(&mut out, &state);
    if !awaiting.is_empty() {
        let _ = writeln!(
            out,
            "  Awaiting a human: {} (work in the ticket's worktree, then `prism ticket submit <ticket_id> --summary <text>`)",
            awaiting.join(", ")
        );
    }
    let mut approvals: Vec<&str> = state
        .tickets
        .values()
        .filter(|t| t.status == TicketStatus::AwaitingHuman && t.awaiting_approval.is_some())
        .map(|t| t.ticket_id.as_str())
        .collect();
    approvals.sort_unstable();
    if !approvals.is_empty() {
        let _ = writeln!(
            out,
            "  Awaiting your approval: {} (`prism ticket approve <ticket_id>` or `prism ticket reject <ticket_id> --note <text>`)",
            approvals.join(", ")
        );
    }
    write_environment_lines(&mut out, &state);
    write_usage_wait_lines(&mut out, &state);
    if !state.missing_prerequisites.is_empty() {
        let _ = writeln!(
            out,
            "  Tools not installed: {} (slices that need them wait for you; `prism doctor` explains how to get them)",
            state.missing_prerequisites.join(", ")
        );
    }
    if !state.milestones_completed.is_empty() {
        let _ = writeln!(
            out,
            "  Milestones verified: {}",
            state.milestones_completed.join(", ")
        );
    }
    let _ = writeln!(
        out,
        "  Persisted state: {}",
        workspace_root
            .join(crate::runner::RUN_STATE_REL_PATH)
            .display()
    );
    Ok(out)
}

/// The run's state for `prism status`: phase, process, who is working, what waits.
/// `implementation (4 states, default), sv-block (7 states)`: every flow of a config.
fn flows_line(config: &PrismConfig) -> String {
    let mut parts = vec![format!(
        "implementation ({} states, default)",
        config.state_machines.implementation.states.len()
    )];
    for (id, flow) in &config.state_machines.flows {
        parts.push(format!("{id} ({} states)", flow.states.len()));
    }
    parts.join(", ")
}

fn write_run_control_lines(out: &mut String, workspace_root: &Path) {
    let Ok(status) = crate::run_control::run_control_status(workspace_root) else {
        return;
    };
    let pid = status
        .pid
        .map(|p| format!(" (pid {p})"))
        .unwrap_or_default();
    let _ = writeln!(out, "  Run: {}{pid}", status.status_line());
    let now = crate::runner::now_epoch_secs_pub();
    for step in &status.working {
        let secs = now.saturating_sub(step.since_epoch_secs);
        if step.kind == crate::runner::ActiveStepKind::Command {
            let _ = writeln!(
                out,
                "    {}: {} {}{} for {secs}s",
                if step.waiting_for_heavy {
                    "Waiting for a heavy-command slot"
                } else {
                    "Running"
                },
                step.ticket_id,
                step.state_id,
                step.command
                    .as_deref()
                    .map(|c| format!(": {c}"))
                    .unwrap_or_default(),
            );
        } else {
            let _ = writeln!(
                out,
                "    Working: {} step '{}' on {} for {secs}s",
                step.ticket_id, step.state_id, step.agent
            );
        }
    }
    if status.pause_pending {
        let _ = writeln!(
            out,
            "    Waiting: pause pending (the run pauses when the steps in flight finish)"
        );
    }
    if !status.awaiting_human.is_empty() {
        let _ = writeln!(
            out,
            "    Waiting for a human: {}",
            status.awaiting_human.join(", ")
        );
    }
    if !status.awaiting_approval.is_empty() {
        let _ = writeln!(
            out,
            "    Waiting for your approval: {}",
            status.awaiting_approval.join(", ")
        );
    }
    if !status.blocked.is_empty() {
        let _ = writeln!(
            out,
            "    Blocked (`prism ticket resolve <id> --note <text>`): {}",
            status.blocked.join(", ")
        );
    }
    if !status.waiting_for_usage.is_empty() {
        let _ = writeln!(
            out,
            "    Waiting for usage: {}",
            status.waiting_for_usage.join(", ")
        );
    }
    if !status.waiting_for_base.is_empty() {
        let _ = writeln!(
            out,
            "    Waiting for the integration branch to be fixed: {}",
            status.waiting_for_base.join(", ")
        );
    }
}

/// `--workspace <path>` for the run-control commands.
fn run_control_workspace(cmd: &str, args: &[&str], cwd: &Path) -> Result<PathBuf, CliError> {
    let (root, rest) = workspace_arg(args, cwd);
    if let Some(extra) = rest.first() {
        return Err(CliError::Usage(format!(
            "unexpected argument '{extra}' for `prism {cmd}`; expected `prism {cmd} [--workspace <path>]`"
        )));
    }
    Ok(root)
}

/// `prism pause`: ask the active run to pause after its in-flight agent steps finish.
fn cmd_pause(args: &[&str], cwd: &Path) -> Result<String, CliError> {
    let root = run_control_workspace("pause", args, cwd)?;
    let Some(pid) = crate::runner::active_run_pid(&root) else {
        return Ok("No run is active; nothing to pause.\n".to_string());
    };
    crate::run_control::append_inbox_request(&root, &crate::run_control::ControlRequest::Pause)?;
    let status = crate::run_control::run_control_status(&root)?;
    let mut out = format!(
        "Pause requested for the run (pid {pid}): it pauses once the agent steps in progress finish.\n"
    );
    if status.working.is_empty() {
        out.push_str("No agent step is in flight right now.\n");
    } else {
        let ids: Vec<&str> = status
            .working
            .iter()
            .map(|a| a.ticket_id.as_str())
            .collect();
        let _ = writeln!(out, "Waiting for: {}.", ids.join(", "));
    }
    out.push_str("`prism status` shows progress; `prism resume` starts the run again.\n");
    Ok(out)
}

/// `prism stop`: stop the active run at once.
fn cmd_stop(args: &[&str], cwd: &Path) -> Result<String, CliError> {
    let root = run_control_workspace("stop", args, cwd)?;
    let report = crate::run_control::stop_active_run(&root, std::time::Duration::from_secs(30))
        .map_err(|e| CliError::RunControl(e.to_string()))?;
    let mut out = format!("Stopping the run (pid {}).\n", report.pid);
    if report.interrupted.is_empty() {
        out.push_str("No agent step was in flight.\n");
    } else {
        out.push_str("Interrupted (requeued; each is redone, in its agent session where possible, on the next run):\n");
        for step in &report.interrupted {
            let _ = writeln!(
                out,
                "  - {} step '{}' ({})",
                step.ticket_id, step.state_id, step.agent
            );
        }
    }
    if report.exited {
        out.push_str("The run has stopped. `prism resume` starts it again.\n");
    } else {
        out.push_str("The run has not exited yet; `prism status` shows when it has.\n");
    }
    Ok(out)
}

/// `prism resume [--max-parallel <n>]`: start a run; refuses while one is active.
fn cmd_resume(args: &[&str], cwd: &Path) -> Result<String, CliError> {
    let config_path = args
        .windows(2)
        .find(|w| w[0] == "--config")
        .map(|w| resolve_path(cwd, w[1]))
        .unwrap_or_else(|| cwd.join("prism.config.toml"));
    let workspace_root = config_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(cwd);
    if let Some(pid) = crate::runner::active_run_pid(workspace_root) {
        return Err(CliError::RunControl(format!(
            "a run is already active for this workspace (pid {pid}); nothing was started. `prism status` shows it, `prism pause` or `prism stop` end it first."
        )));
    }
    cmd_run(args, cwd)
}

/// `prism ticket resolve <id> --note <text> [--state <id>]`: unblock a blocked ticket.
fn cmd_ticket_resolve(args: &[&str], cwd: &Path) -> Result<String, CliError> {
    let mut rest: Vec<&str> = Vec::new();
    let mut state: Option<&str> = None;
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--state" {
            let Some(&value) = args.get(i + 1) else {
                return Err(CliError::Usage(
                    "missing value for `--state` in `prism ticket resolve`".into(),
                ));
            };
            state = Some(value);
            i += 2;
        } else {
            rest.push(args[i]);
            i += 1;
        }
    }
    let parsed = parse_ticket_args("resolve", &rest)?;
    if let Some(milestone_id) = milestone_of_subject(parsed.ticket_id) {
        return Err(CliError::RunControl(crate::prompts::phrase(
            &board_workspace_root(cwd, parsed.workspace),
            "board/records",
            "milestone_ticket_resolve_hint",
            &[
                ("subject", parsed.ticket_id.to_string()),
                ("milestone_id", milestone_id.to_string()),
            ],
        )));
    }
    if parsed.summary.is_some() || parsed.model.is_some() || parsed.human {
        return Err(CliError::Usage(
            "`prism ticket resolve` takes only <ticket_id>, `--note <text>`, `--state <state_id>` and `--workspace <path>`"
                .into(),
        ));
    }
    let note = parsed.note.as_deref().map(str::trim).unwrap_or_default();
    if note.is_empty() {
        return Err(CliError::Usage(
            "missing `--note <text>` for `prism ticket resolve <ticket_id> --note <text>`: say what you changed or decided"
                .into(),
        ));
    }
    let workspace_root = board_workspace_root(cwd, parsed.workspace);
    let run_active = crate::runner::active_run_pid(&workspace_root).is_some();
    crate::runner::resolve_ticket_escalation(&workspace_root, parsed.ticket_id, note, state, None)?;
    Ok(if run_active {
        format!(
            "Resolution for {} sent to the active run; it requeues the ticket at its next step.\n",
            parsed.ticket_id
        )
    } else {
        format!(
            "{} is unblocked and queued again. `prism resume` continues the run.\n",
            parsed.ticket_id
        )
    })
}

/// The milestone ID of a `milestone:<id>` or `review:milestone:<id>` subject.
fn milestone_of_subject(subject: &str) -> Option<&str> {
    subject
        .strip_prefix("review:")
        .unwrap_or(subject)
        .strip_prefix("milestone:")
        .filter(|id| !id.is_empty())
}

/// `prism milestone resolve <milestone_id> --note <text> [--workspace <path>]`: answer a milestone
/// that waits for a person (the planner gave up on it, its end-to-end agent reported blocked, or
/// its high-stakes review never converged). Its end-to-end check runs again.
fn cmd_milestone_resolve(args: &[&str], cwd: &Path) -> Result<String, CliError> {
    let mut id: Option<&str> = None;
    let mut note: Option<&str> = None;
    let mut workspace: Option<&str> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i] {
            flag @ ("--note" | "--workspace") => {
                let Some(&value) = args.get(i + 1) else {
                    return Err(CliError::Usage(format!(
                        "missing value for `{flag}` in `prism milestone resolve`"
                    )));
                };
                if flag == "--note" {
                    note = Some(value);
                } else {
                    workspace = Some(value);
                }
                i += 2;
            }
            flag if flag.starts_with("--") => {
                return Err(CliError::Usage(format!(
                    "unexpected flag '{flag}' for `prism milestone resolve`"
                )));
            }
            arg => {
                if id.is_some() {
                    return Err(CliError::Usage(format!(
                        "unexpected argument '{arg}' for `prism milestone resolve`; quote the text"
                    )));
                }
                id = Some(arg);
                i += 1;
            }
        }
    }
    let id = id.ok_or_else(|| {
        CliError::Usage("missing <milestone_id> for `prism milestone resolve`".into())
    })?;
    let id = milestone_of_subject(id)
        .or_else(|| id.strip_prefix("milestone:"))
        .unwrap_or(id);
    let note = note.map(str::trim).unwrap_or_default();
    if note.is_empty() {
        return Err(CliError::Usage(
            "missing `--note <text>` for `prism milestone resolve <milestone_id> --note <text>`: say what you changed or decided"
                .into(),
        ));
    }
    let workspace_root = board_workspace_root(cwd, workspace);
    let run_active = crate::runner::active_run_pid(&workspace_root).is_some();
    crate::runner::resolve_milestone_block(&workspace_root, id, note)?;
    Ok(if run_active {
        format!(
            "Resolution for milestone {id} sent to the active run; it checks the milestone again at its next wave.\n"
        )
    } else {
        format!(
            "Milestone {id} is resolved; its end-to-end check runs again. `prism resume` continues the run.\n"
        )
    })
}

/// Exhausted agent pairs and the tickets waiting for each (`prism status`, `prism run`).
fn write_usage_wait_lines(out: &mut String, state: &crate::runner::RunState) {
    for wait in &state.waiting_for_usage {
        let until = match wait.resume_at_epoch_secs {
            Some(at) => format!("resumes at {}", crate::runner::format_epoch_utc(at)),
            None => format!(
                "reset time unknown, next check {}",
                crate::runner::format_epoch_utc(wait.next_probe_at_epoch_secs)
            ),
        };
        let _ = writeln!(
            out,
            "  Out of usage: {} since {} ({until}){}: {}",
            wait.pair.label(),
            crate::runner::format_epoch_utc(wait.since_epoch_secs),
            if wait.gave_up {
                " [waited too long: dependent work blocks for a human]"
            } else {
                ""
            },
            wait.reason
        );
        if !wait.tickets.is_empty() {
            let _ = writeln!(out, "    Waiting for usage: {}", wait.tickets.join(", "));
        }
    }
}

/// `--workspace <path>` or the current directory.
fn workspace_arg<'a>(args: &[&'a str], cwd: &Path) -> (PathBuf, Vec<&'a str>) {
    let mut rest = Vec::new();
    let mut root = cwd.to_path_buf();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--workspace" && i + 1 < args.len() {
            root = resolve_path(cwd, args[i + 1]);
            i += 2;
        } else {
            rest.push(args[i]);
            i += 1;
        }
    }
    (root, rest)
}

/// `prism clean [--dry-run]`: apply the scratch-folder rule to leftovers on demand.
fn cmd_clean(args: &[&str], cwd: &Path) -> Result<String, CliError> {
    let (root, rest) = workspace_arg(args, cwd);
    let dry_run = rest == ["--dry-run"];
    if !rest.is_empty() && !dry_run {
        return Err(CliError::Usage(
            "invalid arguments for `prism clean`; expected `prism clean [--dry-run] [--workspace <path>]`"
                .into(),
        ));
    }
    let config = PrismConfig::load_from_file(root.join("prism.config.toml"))?;
    let dag = crate::dag::TicketDag::load_from_file(crate::runner::default_dag_path(&root)).ok();
    let report = crate::runner::clean_scratch(&root, &config, dag.as_ref(), dry_run, false);
    let sweep = &report.sweep;
    let mut out = String::new();
    let verb = if dry_run { "would remove" } else { "removed" };
    if let Some(pid) = report.run_active {
        let _ = writeln!(
            out,
            "A run is active (pid {pid}): folders of unfinished tickets, milestone checks and planner subjects, and detached checkouts, are left alone."
        );
    }
    for (name, freed) in &sweep.folders {
        let _ = writeln!(
            out,
            "  {verb} .prism/state/scratch/{name} ({} freed)",
            crate::scratch::human_bytes(*freed)
        );
    }
    for name in &sweep.skipped {
        let _ = writeln!(out, "  kept .prism/state/scratch/{name} (active)");
    }
    for name in &sweep.checkouts {
        let _ = writeln!(out, "  {verb} detached checkout {name}");
    }
    let _ = writeln!(
        out,
        "{} {} scratch folder(s) and {} leftover checkout(s): {} freed; {} of logs and small files {} in .prism/state/scratch-archive/.",
        if dry_run { "Would remove" } else { "Removed" },
        sweep.folders.len(),
        sweep.checkouts.len(),
        crate::scratch::human_bytes(sweep.freed()),
        crate::scratch::human_bytes(sweep.archived),
        if dry_run { "would be kept" } else { "kept" },
    );
    Ok(out)
}

/// `prism doctor`: are the tools this project's plan needs installed?
/// `prism clone <link> [<folder>] [--partial]`: the command-line form of the window's "Get the
/// repository" step.
fn cmd_clone(args: &[&str], cwd: &Path) -> Result<String, CliError> {
    let usage = || {
        CliError::Usage(
            "expected `prism clone <github-link-or-address> [<folder>] [--partial]`".into(),
        )
    };
    let mut partial = false;
    let mut positional: Vec<&str> = Vec::new();
    for a in args {
        match *a {
            "--partial" => partial = true,
            f if f.starts_with("--") => return Err(usage()),
            v => positional.push(v),
        }
    }
    let (url, folder) = match positional.as_slice() {
        [url] => (*url, None),
        [url, folder] => (*url, Some(*folder)),
        _ => return Err(usage()),
    };
    let repo = crate::clone::validate_repo_url(url).map_err(|e| CliError::Import(e.message))?;
    let dest = match folder {
        Some(f) => {
            let p = Path::new(f);
            if p.is_absolute() {
                p.to_path_buf()
            } else {
                cwd.join(p)
            }
        }
        None => cwd.join(&repo.folder_name),
    };
    let mut last = String::new();
    let cancel = crate::clone::CancelFlag::new();
    let path = crate::clone::clone_repo_partial_aware(
        &repo.url,
        &dest,
        crate::clone::CloneOptions { partial },
        &mut |p| {
            let line = match p.percent {
                Some(n) => format!("{} {n}%", p.phase),
                None => p.phase.clone(),
            };
            if line != last {
                eprintln!("{line}");
                last = line;
            }
        },
        &cancel,
    )
    .map_err(|e| CliError::Import(e.message))?;
    Ok(format!(
        "Copied {} to {}{}.",
        repo.url,
        path.display(),
        if partial {
            " (only the history and the list of files; the files themselves come with a scope)"
        } else {
            ""
        }
    ))
}

fn cmd_doctor(args: &[&str], cwd: &Path) -> Result<String, CliError> {
    let (root, rest) = workspace_arg(args, cwd);
    let claude_call = rest == ["--claude-call"];
    if !rest.is_empty() && !claude_call {
        return Err(CliError::Usage(
            "invalid arguments for `prism doctor`; expected `prism doctor [--claude-call] [--workspace <path>]`"
                .into(),
        ));
    }
    let mut out = doctor_report(&root)?;
    if claude_call {
        out.push_str(&claude_call_doctor_lines(&root));
    }
    Ok(out)
}

/// `prism doctor --claude-call`: one cheap call with PRISM's exact flags for `claude_call`.
fn claude_call_doctor_lines(root: &Path) -> String {
    let Ok(config) = PrismConfig::load_from_file(root.join("prism.config.toml")) else {
        return "\nClaude call: prism.config.toml could not be read.\n".to_string();
    };
    if config.harness.active.trim() != "claude" {
        return "\nClaude call: the active harness is not Claude Code, nothing to check.\n"
            .to_string();
    }
    let prism_binary = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("prism"));
    let adapter = match crate::harness::CliHarnessAdapter::from_prism_config(&config, prism_binary)
    {
        Ok(adapter) => adapter.with_claude_max_budget_usd(Some(0.02)),
        Err(err) => return format!("\nClaude call: {err}\n"),
    };
    if !adapter.is_real_claude() {
        return "\nClaude call: the Claude Code binary is a custom one, nothing to check.\n"
            .to_string();
    }
    let model = claude_call_model(&config.planning.default_execution_model);
    claude_call_report(&adapter, root, &model, &crate::harness::run_probe_command)
}

/// The configured cheapest model, without a `harness:` prefix; `haiku` when none is set.
fn claude_call_model(configured: &str) -> String {
    let (_, model) = crate::config::split_harness_model(configured);
    if model.trim().is_empty() {
        "haiku".to_string()
    } else {
        model.trim().to_string()
    }
}

fn claude_call_report(
    adapter: &crate::harness::CliHarnessAdapter,
    root: &Path,
    model: &str,
    run: crate::harness::ProbeRunner<'_>,
) -> String {
    let mode = adapter.claude_call;
    let mode_name = match mode {
        crate::config::ClaudeCall::Owned => "owned",
        crate::config::ClaudeCall::Default => "default",
    };
    match adapter.claude_call_probe(root, model, run) {
        Err(err) => format!(
            "\nClaude call ({mode_name}, model {model}): FAILED. {err}\nChange claude_call back to \"default\" in [harness] if this keeps failing.\n"
        ),
        Ok(usage) => {
            let tokens = usage
                .input_tokens
                .saturating_add(usage.cache_creation_input_tokens)
                .saturating_add(usage.cache_read_input_tokens);
            let mut text = format!(
                "\nClaude call ({mode_name}, model {model}): ok. Context of one call: {tokens} tokens (input {}, cache written {}, cache read {}).\n",
                usage.input_tokens, usage.cache_creation_input_tokens, usage.cache_read_input_tokens
            );
            if let Some(warning) = crate::harness::claude_context_warning(mode, tokens) {
                text.push_str(&warning);
                text.push('\n');
            }
            text
        }
    }
}

fn doctor_report(root: &Path) -> Result<String, CliError> {
    let root = root.to_path_buf();
    let statuses = crate::runner::doctor(&root)?;
    let mut out = String::new();
    if statuses.is_empty() {
        let _ = writeln!(out, "This project's plan names no prerequisites.");
        write_permission_doctor_lines(&mut out, &root);
        write_design_doctor_line(&mut out, &root);
        write_scope_doctor_lines(&mut out, &root);
        write_config_doctor_lines(&mut out, &root);
        return Ok(out);
    }
    let missing = statuses.iter().filter(|s| !s.present).count();
    let _ = writeln!(
        out,
        "PRISM doctor: {} of {} tool(s) this project needs are installed.",
        statuses.len() - missing,
        statuses.len()
    );
    for status in &statuses {
        let _ = writeln!(
            out,
            "  [{}] {}",
            if status.present { "ok" } else { "MISSING" },
            status.name
        );
    }
    if missing > 0 {
        let _ = writeln!(out, "\nWhat to do:");
        let _ = writeln!(
            out,
            "{}",
            crate::runner::describe_missing_prerequisites(&statuses)
        );
        let _ = writeln!(
            out,
            "Slices that need a missing tool wait for you; the rest of a run proceeds."
        );
    }
    write_permission_doctor_lines(&mut out, &root);
    write_design_doctor_line(&mut out, &root);
    write_scope_doctor_lines(&mut out, &root);
    write_config_doctor_lines(&mut out, &root);
    Ok(out)
}

/// Scopes (`prism doctor`): only for a project that has some.
fn write_scope_doctor_lines(out: &mut String, root: &Path) {
    for line in crate::scope::doctor_lines(root) {
        let _ = writeln!(out, "{line}");
    }
}

/// Configuration and repository problems that are not about tools (`prism doctor`): settings that
/// change nothing yet, and file names that cannot exist side by side on Windows or macOS.
fn write_config_doctor_lines(out: &mut String, root: &Path) {
    if let Some((pairs, total)) = crate::import::repository_case_collisions(root) {
        if total > 0 {
            let _ = writeln!(
                out,
                "\nWarning: {total} pair(s) of files differ only by letter case, which breaks on Windows and macOS:"
            );
            for pair in &pairs {
                let _ = writeln!(out, "  - {pair}");
            }
        }
    }
    let Ok(config) = PrismConfig::load_from_file(root.join("prism.config.toml")) else {
        return;
    };
    let _ = writeln!(out);
    let ladder_lines = crate::escalation::with_real_availability(&config, root, |avail| {
        crate::escalation::summary_lines(&config, avail)
    });
    for line in ladder_lines {
        let _ = writeln!(out, "{line}");
    }
    for (key, names) in [
        ("skills", &config.harness.skills),
        ("mcp_servers", &config.harness.mcp_servers),
    ] {
        if !names.is_empty() {
            let _ = writeln!(
                out,
                "\nWarning: [harness] {key} lists {} but PRISM does not pass {key} to any harness yet, so it changes nothing for the agents.",
                names.join(", ")
            );
        }
    }
}

/// The UI guide agents follow for a graphical app (`prism doctor`; `[design]` in the config).
fn write_design_doctor_line(out: &mut String, root: &Path) {
    let Ok(config) = PrismConfig::load_from_file(root.join("prism.config.toml")) else {
        return;
    };
    let design = config.design_config();
    let context = crate::design::context_for_planning(&design, root);
    let guide = if context.guide.is_empty() {
        "no guide in prompts".to_string()
    } else {
        format!("guide {}", context.guide)
    };
    let _ = writeln!(
        out,
        "\nUI design system: {} ({guide}); phone-width pass {}",
        design.system.trim(),
        if context.phone { "on" } else { "off" }
    );
}

/// What the permission mode does for each harness (`prism doctor`).
fn write_permission_doctor_lines(out: &mut String, root: &Path) {
    let Ok(config) = PrismConfig::load_from_file(root.join("prism.config.toml")) else {
        return;
    };
    let mode = crate::permissions::current_permissions(root, &config.permissions_config()).mode;
    let _ = writeln!(out, "\nWhat agents may run: {}", mode.as_str());
    if mode.allows_everything() {
        let _ = writeln!(out, "  {}", crate::permissions::ALLOW_EVERYTHING_WARNING);
    }
    let mut harnesses: Vec<String> = vec![config.harness.active.clone()];
    for role in config.roles.values() {
        if let Some(h) = role.harness.as_ref() {
            if !harnesses.contains(h) {
                harnesses.push(h.clone());
            }
        }
    }
    for h in harnesses {
        let _ = writeln!(
            out,
            "  {}",
            crate::permissions::harness_support_note(
                &crate::config::normalize_harness_name(&h),
                mode
            )
        );
    }
}

/// `prism permissions show | allow <command> | remove <command> | mode <mode>`.
fn cmd_permissions(args: &[&str], cwd: &Path) -> Result<String, CliError> {
    use crate::permissions::{self, PermissionMode};
    let (root, rest) = workspace_arg(args, cwd);
    let usage = || {
        CliError::Usage(
            "expected `prism permissions show`, `prism permissions allow <command>`, `prism permissions remove <command>` or `prism permissions mode <project_commands|approved_list|allow_everything>` or `prism permissions reviewers <allow_everything|same_as_agents>` (add `--workspace <path>` for another workspace)"
                .into(),
        )
    };
    let fail = |e: String| CliError::RunControl(e);
    if !root.join("prism.config.toml").is_file() {
        return Err(CliError::RunControl(format!(
            "{} has no prism.config.toml: this is not a PRISM project (create or import one first).",
            root.display()
        )));
    }
    match rest.as_slice() {
        ["show"] => {
            let eff = permissions::effective_for_workspace(&root).map_err(fail)?;
            Ok(permissions::describe(&eff, true))
        }
        ["allow", command @ ..] if !command.is_empty() => {
            let command = command.join(" ");
            let (prefix, released) =
                permissions::allow_and_release(&root, &command).map_err(fail)?;
            let mut out = format!(
                "Agents may now run `{prefix}` (added to [permissions].allowed_commands).\n"
            );
            if released > 0 {
                let _ = writeln!(
                    out,
                    "{released} ticket card(s) waiting on it were released."
                );
            }
            Ok(out)
        }
        ["remove", command @ ..] if !command.is_empty() => {
            let command = command.join(" ");
            let removed = permissions::remove_command(&root, &command).map_err(fail)?;
            Ok(if removed {
                format!(
                    "Removed `{}` from your allowed commands.\n",
                    permissions::normalize_user_command(&command)
                )
            } else {
                format!("`{}` is not in your allowed commands (project commands are not editable here; see `prism permissions show`).\n", permissions::normalize_user_command(&command))
            })
        }
        ["mode", mode] => {
            let mode = PermissionMode::parse(mode).ok_or_else(usage)?;
            let released = permissions::set_mode_and_release(&root, mode).map_err(fail)?;
            let mut out = format!("Permission mode: {} - {}\n", mode.as_str(), mode.describe());
            if mode.allows_everything() {
                let _ = writeln!(out, "{}", permissions::ALLOW_EVERYTHING_WARNING);
                if released > 0 {
                    let _ = writeln!(
                        out,
                        "{released} ticket card(s) waiting on a refused command were released."
                    );
                }
            }
            Ok(out)
        }
        ["reviewers", choice] => {
            let choice = permissions::ReviewerPermissions::parse(choice).ok_or_else(usage)?;
            permissions::set_reviewers(&root, choice).map_err(fail)?;
            let mut out = format!(
                "Reviewers (milestone and release checks): {} - {}\n",
                choice.as_str(),
                choice.describe()
            );
            if choice.allows_everything() {
                let _ = writeln!(out, "{}", permissions::ALLOW_EVERYTHING_WARNING);
            }
            Ok(out)
        }
        _ => Err(usage()),
    }
}

/// `prism prompts list | diff <file> | restore <file>|--all`.
fn cmd_prompts(args: &[&str], cwd: &Path) -> Result<String, CliError> {
    use crate::prompts;
    let (root, rest) = workspace_arg(args, cwd);
    let usage = || {
        CliError::Usage(
            "expected `prism prompts list`, `prism prompts diff <file>` or `prism prompts restore <file>|--all` (add `--workspace <path>` for another workspace)"
                .into(),
        )
    };
    let unknown = |name: &str| {
        CliError::Usage(format!(
            "`{name}` is not a prompt or agent file with a factory default; see `prism prompts list`"
        ))
    };
    let mut out = String::new();
    match rest.as_slice() {
        ["list"] => {
            let mut group = String::new();
            for file in prompts::list_files(&root) {
                if file.group != group {
                    group = file.group.clone();
                    let _ = writeln!(out, "{group}:");
                }
                let _ = writeln!(
                    out,
                    "  {:<9} {}  ({})",
                    if file.status == "outdated" {
                        "outdated default (will upgrade)"
                    } else {
                        file.status.as_str()
                    },
                    file.path,
                    file.purpose
                );
                for name in &file.unknown_placeholders {
                    let _ = writeln!(out, "            unknown placeholder {{{{{name}}}}}");
                }
                if file.signal_missing {
                    let _ = writeln!(
                        out,
                        "            warning: no longer mentions the signal format"
                    );
                }
            }
        }
        ["diff", name] => {
            let def = prompts::resolve_def(name).ok_or_else(|| unknown(name))?;
            let diff = prompts::diff_against_default(&root, def);
            if diff.is_empty() {
                let _ = writeln!(out, "{} is the factory default.", def.path);
            } else {
                let _ = writeln!(out, "{} (- factory default, + this workspace):", def.path);
                out.push_str(&diff);
            }
        }
        ["restore", "--all"] => {
            let mut restored = 0usize;
            for def in prompts::TEMPLATES {
                let current = std::fs::read_to_string(root.join(def.path)).ok();
                if current.as_deref() != Some(def.default) {
                    prompts::restore_default(&root, def)?;
                    let _ = writeln!(out, "restored {}", def.path);
                    restored += 1;
                }
            }
            let _ = writeln!(out, "{restored} file(s) restored to the factory default.");
        }
        ["restore", name] => {
            let def = prompts::resolve_def(name).ok_or_else(|| unknown(name))?;
            prompts::restore_default(&root, def)?;
            let _ = writeln!(out, "restored {} to the factory default.", def.path);
        }
        _ => return Err(usage()),
    }
    Ok(out)
}

fn cmd_scaffold(args: &[&str], cwd: &Path) -> Result<String, CliError> {
    use crate::scaffold;
    let (root, rest) = workspace_arg(args, cwd);
    let usage = || {
        CliError::Usage(
            "expected `prism scaffold list`, `prism scaffold show <id>`, `prism scaffold apply <id> --dir <path> [--param <name>=<value> ...]` or `prism scaffold restore <id>|--all` (add `--workspace <path>` for another workspace)"
                .into(),
        )
    };
    let mut out = String::new();
    match rest.as_slice() {
        ["list"] => {
            let registry = scaffold::registry(&root);
            for s in &registry.scaffolds {
                let _ = writeln!(
                    out,
                    "{:<22} {:<8} {} [{}; {}; {}]",
                    s.spec.id,
                    scaffold::status(&root, &s.spec.id),
                    s.spec.description,
                    s.spec.languages.join(", "),
                    s.spec.project_types.join(", "),
                    s.spec.size
                );
            }
            for (folder, problem) in &registry.problems {
                let _ = writeln!(out, "{folder:<22} BROKEN   {problem}");
            }
        }
        ["show", id] => {
            let s = scaffold::load(&root, id)?;
            let spec = &s.spec;
            let _ = writeln!(out, "{} ({}): {}", spec.id, spec.name, spec.description);
            let _ = writeln!(
                out,
                "  languages: {}\n  project types: {}\n  size: {}\n  origin: {}",
                spec.languages.join(", "),
                spec.project_types.join(", "),
                spec.size,
                match s.origin {
                    scaffold::Origin::Factory => "factory (not yet in this workspace)",
                    scaffold::Origin::Workspace => "this workspace",
                }
            );
            let _ = writeln!(out, "  parameters:");
            for p in &spec.parameters {
                let _ = writeln!(
                    out,
                    "    - {}",
                    scaffold::describe_params(&scaffold::ScaffoldSpec {
                        parameters: vec![p.clone()],
                        ..spec.clone()
                    })
                );
            }
            let list = |out: &mut String, title: &str, items: &[String]| {
                if !items.is_empty() {
                    let _ = writeln!(out, "  {title}:");
                    for item in items {
                        let _ = writeln!(out, "    - {item}");
                    }
                }
            };
            list(&mut out, "commands", &spec.commands);
            list(&mut out, "gate commands", &spec.gate_commands);
            list(&mut out, "setup commands", &spec.setup_commands);
            list(&mut out, "ignore patterns", &spec.ignore_patterns);
            let prerequisites: Vec<String> = spec
                .prerequisites
                .iter()
                .map(|p| format!("{} (check: `{}`) {}", p.name, p.check, p.install_hint))
                .collect();
            list(&mut out, "prerequisites", &prerequisites);
            let c = &spec.conventions;
            let _ = writeln!(out, "  conventions:");
            let _ = writeln!(out, "    source roots: {}", c.source_roots.join(", "));
            let _ = writeln!(out, "    module naming: {}", c.module_naming);
            let _ = writeln!(out, "    tests: {} ({})", c.test_location, c.test_naming);
            let _ = writeln!(out, "    entry points: {}", c.entry_points.join(", "));
            let _ = writeln!(out, "    shared files: {}", c.shared_files.join(", "));
            let _ = writeln!(
                out,
                "    registration points: {}",
                c.registration_points.join(", ")
            );
            let paths: Vec<String> = s.files.iter().map(|f| f.path.clone()).collect();
            list(&mut out, "template files", &paths);
            if !s.guide.trim().is_empty() {
                let _ = writeln!(out, "\nGuide:\n{}", s.guide.trim());
            }
        }
        ["apply", id, tail @ ..] => {
            let mut dir: Option<&str> = None;
            let mut pairs: Vec<String> = Vec::new();
            let mut i = 0;
            while i < tail.len() {
                match (tail[i], tail.get(i + 1)) {
                    ("--dir", Some(v)) => {
                        dir = Some(v);
                        i += 2;
                    }
                    ("--param", Some(v)) => {
                        pairs.push(v.to_string());
                        i += 2;
                    }
                    _ => return Err(usage()),
                }
            }
            let dir = resolve_path(cwd, dir.ok_or_else(usage)?);
            let s = scaffold::load(&root, id)?;
            let mut given = scaffold::params_from_pairs(&pairs).map_err(CliError::Usage)?;
            let declares_name = s.spec.parameters.iter().any(|p| p.name == "project_name");
            if declares_name && !given.contains_key("project_name") {
                if let Some(name) = dir.file_name().and_then(|n| n.to_str()) {
                    given.insert(
                        "project_name".into(),
                        serde_json::Value::String(name.into()),
                    );
                }
            }
            let params = scaffold::resolve_params(&s.spec, &given)
                .map_err(crate::scaffold::ScaffoldError::Params)?;
            let report = scaffold::apply(&s, &params, &dir, &ShellCommandRunner)?;
            let _ = writeln!(out, "Scaffold {id} applied to {}", dir.display());
            let _ = writeln!(out, "  content hash: {}", report.hash);
            for log in &report.commands {
                let _ = writeln!(out, "  ran `{}`", log.command);
            }
            let _ = writeln!(out, "  {} template file(s) written", report.files.len());
        }
        ["restore", "--all"] => {
            let mut restored = 0usize;
            for id in scaffold::factory_ids() {
                if matches!(
                    scaffold::status(&root, &id),
                    "modified" | "outdated" | "factory"
                ) {
                    scaffold::restore(&root, &id)?;
                    let _ = writeln!(out, "restored {id}");
                    restored += 1;
                }
            }
            let _ = writeln!(
                out,
                "{restored} scaffold(s) restored to the factory default."
            );
        }
        ["restore", id] => {
            if !scaffold::restore(&root, id)? {
                return Err(CliError::Usage(format!(
                    "`{id}` is not a factory scaffold; see `prism scaffold list`"
                )));
            }
            let _ = writeln!(out, "restored {id} to the factory default.");
        }
        _ => return Err(usage()),
    }
    Ok(out)
}

/// Arguments shared by the `prism workflow` subcommands.
#[derive(Default)]
struct WorkflowArgs<'a> {
    root: Option<PathBuf>,
    user_dir: Option<PathBuf>,
    /// `--workspace` without a path: keep a saved or imported template in the project.
    in_workspace: bool,
    force: bool,
    params: Vec<String>,
    name: Option<&'a str>,
    description: Option<&'a str>,
    positional: Vec<&'a str>,
}

fn cmd_workflow(args: &[&str], cwd: &Path) -> Result<String, CliError> {
    use crate::workflow;
    let usage = || {
        CliError::Usage(
            "expected `prism workflow list`, `show <id>`, `apply <id> [--param <name>=<value> ...]`, `save <id> --name <n> [--description <text>] [--workspace]`, `export <id> <file.zip|dir>`, `import <path> [--workspace] [--force]` or `restore <id>|--all` (add `--root <path>` for another workspace)"
                .into(),
        )
    };
    let Some((&sub, tail)) = args.split_first() else {
        return Err(usage());
    };
    // `--workspace` is a flag for save and import, a path (the workspace) for the others.
    let flag_workspace = matches!(sub, "save" | "import");
    let mut a = WorkflowArgs::default();
    let mut i = 0;
    while i < tail.len() {
        let value = tail.get(i + 1).copied();
        match (tail[i], value) {
            ("--workspace", _) if flag_workspace => {
                a.in_workspace = true;
                i += 1;
                continue;
            }
            ("--force", _) => {
                a.force = true;
                i += 1;
                continue;
            }
            ("--workspace" | "--root", Some(v)) => a.root = Some(resolve_path(cwd, v)),
            ("--user-dir", Some(v)) => a.user_dir = Some(resolve_path(cwd, v)),
            ("--all", _) => {
                a.positional.push("--all");
                i += 1;
                continue;
            }
            ("--param", Some(v)) => a.params.push(v.to_string()),
            ("--name", Some(v)) => a.name = Some(v),
            ("--description", Some(v)) => a.description = Some(v),
            (flag, _) if flag.starts_with("--") => return Err(usage()),
            (positional, _) => {
                a.positional.push(positional);
                i += 1;
                continue;
            }
        }
        i += 2;
    }
    let root = a.root.clone().unwrap_or_else(|| cwd.to_path_buf());
    let user_dir = a.user_dir.clone().or_else(workflow::default_user_dir);
    let user = user_dir.as_deref();
    let target = if a.in_workspace {
        workflow::Target::Workspace
    } else {
        workflow::Target::User
    };
    let mut out = String::new();
    match (sub, a.positional.as_slice()) {
        ("list", []) => {
            let registry = workflow::registry(&root, user);
            for w in &registry.workflows {
                let _ = writeln!(
                    out,
                    "{:<32} {:<9} {} - {}",
                    w.spec.id,
                    workflow::status(&root, user, &w.spec.id),
                    w.spec.name,
                    w.spec.description
                );
            }
            for (folder, problem) in &registry.problems {
                let _ = writeln!(out, "{folder:<32} BROKEN    {problem}");
            }
            if let Some(applied) = workflow::read_applied(&root) {
                let _ = writeln!(out, "\nApplied to this project: {}", applied.id);
            }
        }
        ("show", [id]) => {
            let w = workflow::load(&root, user, id)?;
            let spec = &w.spec;
            let _ = writeln!(out, "{} ({}): {}", spec.id, spec.name, spec.description);
            let _ = writeln!(out, "  best for: {}", spec.best_for);
            if let Some(source) = &spec.source {
                let _ = writeln!(out, "  source: {} {}", source.title, source.url);
            }
            let _ = writeln!(out, "  attribution: {}", spec.attribution_note);
            let _ = writeln!(out, "  origin: {}", w.origin.as_str());
            let _ = writeln!(out, "  steps:");
            for step in
                workflow::step_summaries(spec.states(), crate::config::DEFAULT_MAX_QA_ROUNDS)
            {
                let _ = writeln!(
                    out,
                    "    - {} [{}{}] {} ({})",
                    step.id,
                    step.kind,
                    step.role
                        .as_deref()
                        .map(|r| format!(", role {r}"))
                        .unwrap_or_default(),
                    step.label,
                    step.failure
                );
            }
            if !spec.roles.is_empty() {
                let roles: Vec<String> = spec
                    .roles
                    .iter()
                    .map(|(r, m)| format!("{r} -> {m}"))
                    .collect();
                let _ = writeln!(out, "  roles: {}", roles.join(", "));
            }
            if !spec.parameters.is_empty() {
                let _ = writeln!(out, "  parameters:");
                for p in &spec.parameters {
                    let _ = writeln!(
                        out,
                        "    - {} ({}{}{}): {}",
                        p.name,
                        p.kind,
                        if p.optional { ", optional" } else { "" },
                        if p.default_from.is_some() {
                            ", defaults to the project's gate commands"
                        } else {
                            ""
                        },
                        p.description
                    );
                }
            }
        }
        ("apply", [id]) => {
            let given = workflow::params_from_pairs(&a.params).map_err(CliError::Usage)?;
            let report = workflow::apply(&root, user, id, &given)?;
            let _ = writeln!(out, "Workflow {} applied to {}", report.id, root.display());
            let _ = writeln!(out, "  steps: {}", report.states.join(" -> "));
            for (name, values) in &report.values {
                let _ = writeln!(out, "  {name}: {}", values.join(" && "));
            }
            let _ = writeln!(out, "  previous flow saved to {}", report.backup);
            for file in &report.agents_written {
                let _ = writeln!(out, "  wrote {file}");
            }
            for file in &report.agents_kept {
                let _ = writeln!(out, "  kept your existing {file}");
            }
        }
        ("save", [id]) => {
            let name = a.name.ok_or_else(usage)?;
            let dir = workflow::save(
                &root,
                user,
                id,
                name,
                a.description.unwrap_or_default(),
                target,
            )?;
            let _ = writeln!(out, "Saved the current flow as `{id}` in {}", dir.display());
        }
        ("export", [id, dest]) => {
            let written = workflow::export(&root, user, id, &resolve_path(cwd, dest))?;
            let _ = writeln!(out, "Exported {id} to {}", written.display());
        }
        ("import", [path]) => {
            let id = workflow::import(&root, user, &resolve_path(cwd, path), target, a.force)?;
            let _ = writeln!(
                out,
                "Imported workflow `{id}` into the {}.",
                if a.in_workspace {
                    "project"
                } else {
                    "user folder"
                }
            );
        }
        ("restore", ["--all"]) => {
            let mut restored = 0usize;
            for id in workflow::factory_ids() {
                if matches!(
                    workflow::status(&root, user, &id),
                    "modified" | "outdated" | "factory"
                ) {
                    workflow::restore(&root, &id)
                        .map_err(|e| CliError::Usage(format!("could not restore `{id}`: {e}")))?;
                    let _ = writeln!(out, "restored {id}");
                    restored += 1;
                }
            }
            let _ = writeln!(
                out,
                "{restored} workflow(s) restored to the factory default."
            );
        }
        ("restore", [id]) => {
            let done = workflow::restore(&root, id)
                .map_err(|e| CliError::Usage(format!("could not restore `{id}`: {e}")))?;
            if !done {
                return Err(CliError::Usage(format!(
                    "`{id}` is not a factory workflow; see `prism workflow list`"
                )));
            }
            let _ = writeln!(out, "restored {id} to the factory default.");
        }
        _ => return Err(usage()),
    }
    Ok(out)
}

fn cmd_usage(args: &[&str], cwd: &Path) -> Result<String, CliError> {
    let workspace_root: PathBuf = match args {
        [] => cwd.to_path_buf(),
        ["--config", path] => {
            let config_path = resolve_path(cwd, path);
            config_path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(cwd)
                .to_path_buf()
        }
        _ => {
            return Err(CliError::Usage(
                "invalid arguments for `prism usage`; expected `prism usage [--config <path>]`"
                    .into(),
            ));
        }
    };

    let Some(state) = load_run_state(&workspace_root)? else {
        return Ok(format!(
            "No run state found at {}; nothing has run yet.\n",
            workspace_root
                .join(crate::runner::RUN_STATE_REL_PATH)
                .display()
        ));
    };

    let mut out = String::new();
    let _ = writeln!(out, "PRISM token usage — run {}", state.run_id);
    let grand_total: u64 = state
        .usage_by_model
        .values()
        .map(TokenUsage::total_tokens)
        .sum();
    if grand_total == 0 {
        let _ = writeln!(out, "  No agent dispatches recorded yet.");
        return Ok(out);
    }
    write_usage_table(&mut out, "By model", "MODEL", &state.usage_by_model);
    write_usage_table(&mut out, "By role", "ROLE", &state.usage_by_role);
    if !state.usage_by_harness.is_empty() {
        write_usage_table(&mut out, "By harness", "HARNESS", &state.usage_by_harness);
    }

    let total_cost: u64 = state
        .usage_by_model
        .values()
        .map(|u| u.cost_micro_usd)
        .sum();
    let total_dispatches: u64 = state.usage_by_model.values().map(|u| u.dispatches).sum();
    let mut roles: Vec<(&String, &TokenUsage)> = state.usage_by_role.iter().collect();
    roles.sort_by(|a, b| {
        b.1.dispatches
            .cmp(&a.1.dispatches)
            .then_with(|| a.0.cmp(b.0))
    });
    let per_role: Vec<String> = roles
        .iter()
        .map(|(role, usage)| format!("{role} {}", usage.dispatches))
        .collect();
    let _ = writeln!(
        out,
        "\nDispatches: {total_dispatches} ({})",
        per_role.join(", ")
    );
    let _ = writeln!(
        out,
        "Average: {} tokens per dispatch",
        grand_total.checked_div(total_dispatches).unwrap_or(0)
    );
    let _ = writeln!(
        out,
        "Total: {grand_total} tokens, ${:.4} reported cost",
        total_cost as f64 / 1_000_000.0
    );
    let fallback = &state.usage_on_fallback;
    let _ = writeln!(
        out,
        "Ran on fallback: {} of {total_dispatches} dispatches, {} tokens ({:.1}% of all tokens)",
        fallback.dispatches,
        fallback.total_tokens(),
        fallback.total_tokens() as f64 * 100.0 / grand_total.max(1) as f64
    );
    write_resume_section(&mut out, &workspace_root);
    write_configurations_section(&mut out, &workspace_root);
    if state.usage_by_model.values().any(|u| u.estimated) {
        let _ = writeln!(
            out,
            "Rows marked `est` include counts guessed from text length (the harness reported no usage)."
        );
    }
    Ok(out)
}

/// Append the "Configurations" section: each distinct configuration fingerprint seen on a usage
/// event, with its dispatch count.
fn write_configurations_section(out: &mut String, workspace_root: &Path) {
    let Ok(raw) = std::fs::read_to_string(crate::runner::events_log_path(workspace_root)) else {
        return;
    };
    let mut counts: std::collections::BTreeMap<String, u64> = std::collections::BTreeMap::new();
    for line in raw.lines() {
        let Ok(event) = serde_json::from_str::<crate::runner::RunEvent>(line) else {
            continue;
        };
        if event.event_type != "usage" {
            continue;
        }
        if let Some(config) = event.config {
            *counts.entry(config.fingerprint).or_default() += 1;
        }
    }
    if counts.is_empty() {
        return;
    }
    let _ = writeln!(out, "\nConfigurations:");
    for (fingerprint, dispatches) in counts {
        let _ = writeln!(out, "  {fingerprint}  {dispatches} dispatches");
    }
}

/// Append the "Resumed vs fresh" section from the complete event log: how many dispatches resumed
/// an agent session, what each kind costs on average, and how much of a resume was served from the
/// prompt cache depending on how long the session had been idle.
fn write_resume_section(out: &mut String, workspace_root: &Path) {
    let Ok(raw) = std::fs::read_to_string(crate::runner::events_log_path(workspace_root)) else {
        return;
    };
    let mut fresh = TokenUsage::default();
    let mut resumed = TokenUsage::default();
    // <5 min, 5-60 min, >60 min
    let mut buckets = [
        TokenUsage::default(),
        TokenUsage::default(),
        TokenUsage::default(),
    ];
    for line in raw.lines() {
        let Ok(event) = serde_json::from_str::<crate::runner::RunEvent>(line) else {
            continue;
        };
        if event.event_type != "usage" {
            continue;
        }
        let Some(usage) = event.usage else {
            continue;
        };
        match event.session.filter(|s| s.resumed) {
            Some(session) => {
                resumed.accumulate(&usage);
                let idle = session.idle_secs.unwrap_or(0);
                let bucket = if idle < 300 {
                    0
                } else if idle <= 3600 {
                    1
                } else {
                    2
                };
                buckets[bucket].accumulate(&usage);
            }
            None => fresh.accumulate(&usage),
        }
    }
    if fresh.dispatches + resumed.dispatches == 0 {
        return;
    }
    let avg = |u: &TokenUsage| u.total_tokens().checked_div(u.dispatches).unwrap_or(0);
    let _ = writeln!(out, "\nResumed vs fresh:");
    let _ = writeln!(
        out,
        "  {:<8}  {:>10}  {:>12}  {:>12}  {:>12}",
        "KIND", "DISPATCHES", "AVG/DISPATCH", "CACHE_READ", "CACHE_WRITE"
    );
    for (label, usage) in [("fresh", &fresh), ("resumed", &resumed)] {
        let _ = writeln!(
            out,
            "  {label:<8}  {:>10}  {:>12}  {:>12}  {:>12}",
            usage.dispatches,
            avg(usage),
            usage.cache_read_input_tokens,
            usage.cache_creation_input_tokens
        );
    }
    if resumed.dispatches > 0 {
        let _ = writeln!(
            out,
            "  Resumed dispatches by idle time (cache-read share of the tokens sent to the model):"
        );
        for (label, usage) in ["<5 min", "5-60 min", ">60 min"].iter().zip(&buckets) {
            if usage.dispatches == 0 {
                let _ = writeln!(out, "    {label:<8}  {:>4} dispatches", 0);
            } else {
                let _ = writeln!(
                    out,
                    "    {label:<8}  {:>4} dispatches  {:>5.1}% cache read (read {}, write {}, avg {} tokens)",
                    usage.dispatches,
                    usage.cache_read_share() * 100.0,
                    usage.cache_read_input_tokens,
                    usage.cache_creation_input_tokens,
                    avg(usage)
                );
            }
        }
    }
}

/// Parse `<ticket_id>` plus `--summary`, `--model`, `--human` and `--workspace` for the `prism
/// ticket` commands.
struct TicketArgs<'a> {
    ticket_id: &'a str,
    note: Option<String>,
    summary: Option<String>,
    model: Option<&'a str>,
    human: bool,
    workspace: Option<&'a str>,
}

fn parse_ticket_args<'a>(command: &str, args: &[&'a str]) -> Result<TicketArgs<'a>, CliError> {
    let mut ticket_id: Option<&'a str> = None;
    let mut summary: Option<String> = None;
    let mut note: Option<String> = None;
    let mut model: Option<&'a str> = None;
    let mut human = false;
    let mut workspace: Option<&'a str> = None;
    let mut i = 0;
    while i < args.len() {
        let value = |flag: &str| -> Result<&'a str, CliError> {
            args.get(i + 1).copied().ok_or_else(|| {
                CliError::Usage(format!(
                    "missing value for `{flag}` in `prism ticket {command}`"
                ))
            })
        };
        match args[i] {
            "--summary" => {
                summary = Some(value("--summary")?.to_string());
                i += 2;
            }
            "--note" => {
                note = Some(value("--note")?.to_string());
                i += 2;
            }
            "--model" => {
                model = Some(value("--model")?);
                i += 2;
            }
            "--workspace" => {
                workspace = Some(value("--workspace")?);
                i += 2;
            }
            "--human" => {
                human = true;
                i += 1;
            }
            flag if flag.starts_with("--") => {
                return Err(CliError::Usage(format!(
                    "unexpected flag '{flag}' for `prism ticket {command}`"
                )));
            }
            arg => {
                if ticket_id.is_some() {
                    return Err(CliError::Usage(format!(
                        "unexpected argument '{arg}' for `prism ticket {command}`; quote the text"
                    )));
                }
                ticket_id = Some(arg);
                i += 1;
            }
        }
    }
    let ticket_id = ticket_id.ok_or_else(|| {
        CliError::Usage(format!("missing <ticket_id> for `prism ticket {command}`"))
    })?;
    Ok(TicketArgs {
        ticket_id,
        note,
        summary,
        model,
        human,
        workspace,
    })
}

fn cmd_ticket_submit(args: &[&str], cwd: &Path) -> Result<String, CliError> {
    let parsed = parse_ticket_args("submit", args)?;
    let summary = parsed
        .summary
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            CliError::Usage(
                "missing `--summary <text>` for `prism ticket submit <ticket_id> --summary <text>`"
                    .into(),
            )
        })?;
    if parsed.model.is_some() || parsed.human {
        return Err(CliError::Usage(
            "`--model` and `--human` belong to `prism ticket assign`".into(),
        ));
    }
    let workspace_root = board_workspace_root(cwd, parsed.workspace);
    let applied = crate::runner::submit_ticket(&workspace_root, parsed.ticket_id, summary)?;
    Ok(if applied {
        format!(
            "Ticket {} submitted: your changes are committed on its branch and it is queued for QA. Run `prism run` to continue.\n",
            parsed.ticket_id
        )
    } else {
        format!(
            "Submission of {} queued; the active run commits your changes and sends the ticket to QA (a problem is reported on its board thread).\n",
            parsed.ticket_id
        )
    })
}

/// `prism ticket approve <id> [--note <text>]` / `prism ticket reject <id> --note <text>`: decide
/// a ticket parked at a human gate.
fn cmd_ticket_gate(args: &[&str], cwd: &Path, approve: bool) -> Result<String, CliError> {
    let command = if approve { "approve" } else { "reject" };
    let parsed = parse_ticket_args(command, args)?;
    if parsed.summary.is_some() || parsed.model.is_some() || parsed.human {
        return Err(CliError::Usage(format!(
            "`prism ticket {command}` takes only <ticket_id>, `--note <text>` and `--workspace <path>`"
        )));
    }
    let note = parsed.note.as_deref().map(str::trim).unwrap_or_default();
    if !approve && note.is_empty() {
        return Err(CliError::Usage(
            "missing `--note <text>` for `prism ticket reject <ticket_id> --note <text>`: say what to change"
                .into(),
        ));
    }
    let workspace_root = board_workspace_root(cwd, parsed.workspace);
    let applied =
        crate::runner::decide_ticket_gate(&workspace_root, parsed.ticket_id, approve, note)?;
    let verdict = if approve { "approved" } else { "rejected" };
    Ok(if applied {
        format!(
            "Ticket {} {verdict}. Run `prism run` to continue.\n",
            parsed.ticket_id
        )
    } else {
        format!(
            "{} of {} queued; the active run applies it (a problem is reported on the ticket's board thread).\n",
            if approve { "Approval" } else { "Rejection" },
            parsed.ticket_id
        )
    })
}

/// `prism acceptance approve <issue_id ...|all> [--workspace <path>]`: approve release-acceptance
/// issues for the planner (the run was waiting for a person in `approval` mode).
fn cmd_acceptance_approve(args: &[&str], cwd: &Path) -> Result<String, CliError> {
    let mut ids: Vec<String> = Vec::new();
    let mut workspace: Option<&str> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i] {
            "--workspace" => {
                let Some(&value) = args.get(i + 1) else {
                    return Err(CliError::Usage(
                        "missing value for `--workspace` in `prism acceptance approve`".into(),
                    ));
                };
                workspace = Some(value);
                i += 2;
            }
            id => {
                ids.push(id.to_string());
                i += 1;
            }
        }
    }
    if ids.is_empty() {
        return Err(CliError::Usage(
            "missing issue ids for `prism acceptance approve <issue_id ...|all>`".into(),
        ));
    }
    let workspace_root = board_workspace_root(cwd, workspace);
    let applied = crate::runner::approve_acceptance(&workspace_root, &ids)?;
    Ok(if applied {
        format!(
            "Approved {}. Run `prism run` to continue.\n",
            ids.join(", ")
        )
    } else {
        format!(
            "Approval of {} queued; the active run applies it (a problem is reported in its events).\n",
            ids.join(", ")
        )
    })
}

/// `prism decision override <id> <option|text>`: replace a decision PRISM took itself.
fn cmd_decision_override(args: &[&str], cwd: &Path) -> Result<String, CliError> {
    let mut words: Vec<&str> = Vec::new();
    let mut workspace: Option<&str> = None;
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--workspace" {
            let Some(&value) = args.get(i + 1) else {
                return Err(CliError::Usage(
                    "missing value for `--workspace` in `prism decision override`".into(),
                ));
            };
            workspace = Some(value);
            i += 2;
        } else {
            words.push(args[i]);
            i += 1;
        }
    }
    let [id, choice @ ..] = words.as_slice() else {
        return Err(CliError::Usage(
            "expected `prism decision override <decision_id> <option_number|text> [--workspace <path>]`"
                .into(),
        ));
    };
    if choice.is_empty() {
        return Err(CliError::Usage(
            "missing the option number or text in `prism decision override <decision_id> <option_number|text>`"
                .into(),
        ));
    }
    let workspace_root = board_workspace_root(cwd, workspace);
    let (applied, message) =
        crate::runner::override_decision(&workspace_root, id, &choice.join(" "))?;
    Ok(if applied {
        format!("{}\n", message.replace("\n", " "))
    } else {
        format!("Override of {id} queued; the active run applies it (a problem is reported in its events).\n")
    })
}

fn cmd_ticket_assign(args: &[&str], cwd: &Path) -> Result<String, CliError> {
    if parse_ticket_args("assign", args).is_ok_and(|p| p.note.is_some()) {
        return Err(CliError::Usage(
            "`--note` belongs to `prism ticket approve` / `prism ticket reject`".into(),
        ));
    }
    let parsed = parse_ticket_args("assign", args)?;
    if parsed.summary.is_some() {
        return Err(CliError::Usage(
            "`--summary` belongs to `prism ticket submit`".into(),
        ));
    }
    let model = match (parsed.model, parsed.human) {
        (Some(model), false) if !model.trim().is_empty() => Some(model.trim()),
        (None, true) => None,
        _ => {
            return Err(CliError::Usage(
                "expected exactly one of `--model <model_or_alias>` or `--human` for `prism ticket assign <ticket_id>`"
                    .into(),
            ));
        }
    };
    let workspace_root = board_workspace_root(cwd, parsed.workspace);
    let applied = crate::runner::assign_ticket(&workspace_root, parsed.ticket_id, model)?;
    let who = match model {
        Some(model) => format!("model {model}"),
        None => "a human".to_string(),
    };
    Ok(if applied {
        format!("Ticket {} assigned to {who}.\n", parsed.ticket_id)
    } else {
        format!(
            "Assignment of {} to {who} queued; the active run applies it between dispatches (a rejection is reported on the ticket's board thread).\n",
            parsed.ticket_id
        )
    })
}

/// Append one usage table (rows sorted by total tokens, largest first) with each row's share of
/// the table's total tokens.
fn write_usage_table(
    out: &mut String,
    title: &str,
    key_header: &str,
    rows: &std::collections::HashMap<String, TokenUsage>,
) {
    let total: u64 = rows.values().map(TokenUsage::total_tokens).sum();
    let mut sorted: Vec<(&String, &TokenUsage)> = rows.iter().collect();
    sorted.sort_by(|a, b| {
        b.1.total_tokens()
            .cmp(&a.1.total_tokens())
            .then_with(|| a.0.cmp(b.0))
    });
    let key_width = sorted
        .iter()
        .map(|(k, _)| k.len())
        .max()
        .unwrap_or(0)
        .max(key_header.len());

    let _ = writeln!(out, "\n{title}:");
    let _ = writeln!(
        out,
        "  {key_header:<key_width$}  {:>10}  {:>12}  {:>12}  {:>12}  {:>12}  {:>12}  {:>12}  {:>6}  {:>9}  EST",
        "DISPATCHES", "INPUT", "OUTPUT", "CACHE_WRITE", "CACHE_READ", "TOTAL", "AVG/DISPATCH", "SHARE", "COST_USD"
    );
    for (key, usage) in sorted {
        let share = if total == 0 {
            0.0
        } else {
            usage.total_tokens() as f64 * 100.0 / total as f64
        };
        let _ = writeln!(
            out,
            "  {key:<key_width$}  {:>10}  {:>12}  {:>12}  {:>12}  {:>12}  {:>12}  {:>12}  {:>5.1}%  {:>9.4}  {}",
            usage.dispatches,
            usage.input_tokens,
            usage.output_tokens,
            usage.cache_creation_input_tokens,
            usage.cache_read_input_tokens,
            usage.total_tokens(),
            usage
                .total_tokens()
                .checked_div(usage.dispatches)
                .unwrap_or(0),
            share,
            usage.cost_usd(),
            if usage.estimated { "est" } else { "-" }
        );
    }
}

/// Arguments of `prism plan generate`.
#[derive(Debug, Default)]
struct PlanArgs {
    request: crate::plan_gen::PlanRequest,
    workspace: Option<String>,
    config: Option<String>,
    dry_run: bool,
    /// Continue from the stage results of an earlier attempt for the same request.
    resume: bool,
    harness: Option<String>,
    test_strategy: Option<crate::state_machine::TestStrategy>,
    permission_mode: Option<String>,
    max_parallel: usize,
    /// Workflow template the implementation flow comes from (`--workflow`), with its `--param`s.
    workflow: Option<String>,
    workflow_params: Vec<String>,
    /// Checks the person confirms (`--check`, `--check-self`, the answers file).
    checks: Vec<crate::decisions::SpecCheck>,
    /// Answers to the planner's edge-case questions: `(N or question text, choice)`.
    answers: Vec<(String, String)>,
    /// Do not ask for or apply any suggestions.
    skip_suggestions: bool,
    /// `prism import`: the folder of the existing project (also the workspace).
    import_dir: Option<PathBuf>,
    /// `prism import --force`: import a folder that is a PRISM project already.
    force: bool,
}

/// The answers file of `prism plan generate --answers`.
#[derive(Debug, Default, serde::Deserialize)]
struct PlanAnswersFile {
    #[serde(default)]
    checks: Vec<PlanAnswerCheck>,
    #[serde(default)]
    decisions: Vec<PlanAnswerDecision>,
}

#[derive(Debug, serde::Deserialize)]
struct PlanAnswerCheck {
    text: String,
    #[serde(default)]
    user_will_verify: bool,
}

#[derive(Debug, serde::Deserialize)]
struct PlanAnswerDecision {
    /// The question's number (`"1"`) or its text.
    question: serde_json::Value,
    choice: String,
}

fn parse_plan_args(args: &[&str], cwd: &Path, import: bool) -> Result<PlanArgs, CliError> {
    let mut parsed = PlanArgs {
        max_parallel: crate::plan_gen::DEFAULT_PLAN_PARALLELISM,
        ..PlanArgs::default()
    };
    let mut i = 0;
    while i < args.len() {
        let flag = args[i];
        if flag == "--dry-run" {
            parsed.dry_run = true;
            i += 1;
            continue;
        }
        if flag == "--resume" {
            parsed.resume = true;
            i += 1;
            continue;
        }
        if flag == "--skip-suggestions" {
            parsed.skip_suggestions = true;
            i += 1;
            continue;
        }
        if import && flag == "--force" {
            parsed.force = true;
            i += 1;
            continue;
        }
        let value = args.get(i + 1).copied().ok_or_else(|| {
            CliError::Usage(format!(
                "missing value for `{flag}` in `prism plan generate`"
            ))
        })?;
        match flag {
            "--name" => parsed.request.project_name = value.to_string(),
            "--user" => parsed.request.target_user = value.to_string(),
            "--workflows" => parsed.request.core_workflows = value.to_string(),
            "--want" if import => parsed.request.core_workflows = value.to_string(),
            "--constraints" => parsed.request.constraints = value.to_string(),
            "--path" if import => parsed.request.import_paths.push(value.to_string()),
            "--scope" if import => parsed.request.import_scope = Some(value.to_string()),
            "--discovery" => parsed.request.discovery_summary = Some(value.to_string()),
            "--workspace" => parsed.workspace = Some(value.to_string()),
            "--config" => parsed.config = Some(value.to_string()),
            "--harness" => parsed.harness = Some(value.to_string()),
            "--workflow" => parsed.workflow = Some(value.to_string()),
            "--param" => parsed.workflow_params.push(value.to_string()),
            "--check" | "--check-self" => parsed.checks.push(crate::decisions::SpecCheck {
                text: value.to_string(),
                source: crate::decisions::CheckSource::UserConfirmed,
                user_will_verify: flag == "--check-self",
            }),
            "--decide" => {
                let (question, choice) = value.split_once('=').ok_or_else(|| {
                    CliError::Usage(format!(
                        "invalid `--decide` value '{value}'; expected <N or question text>=<choice>"
                    ))
                })?;
                parsed
                    .answers
                    .push((question.trim().to_string(), choice.trim().to_string()));
            }
            "--answers" => {
                let path = resolve_path(cwd, value);
                let text = std::fs::read_to_string(&path).map_err(|e| {
                    CliError::Usage(format!("cannot read the answers file {}: {e}", path.display()))
                })?;
                let file: PlanAnswersFile = serde_json::from_str(&text).map_err(|e| {
                    CliError::Usage(format!("the answers file {} is not valid: {e}", path.display()))
                })?;
                for check in file.checks {
                    parsed.checks.push(crate::decisions::SpecCheck {
                        text: check.text,
                        source: crate::decisions::CheckSource::UserConfirmed,
                        user_will_verify: check.user_will_verify,
                    });
                }
                for decision in file.decisions {
                    let question = match decision.question {
                        serde_json::Value::String(s) => s,
                        other => other.to_string(),
                    };
                    parsed.answers.push((question, decision.choice));
                }
            }
            "--planning-model" => parsed.request.planning_model = value.to_string(),
            "--execution-model" => parsed.request.execution_model = value.to_string(),
            "--test-strategy" => {
                parsed.test_strategy = Some(match value {
                    "e2e_only" => crate::state_machine::TestStrategy::E2eOnly,
                    "tdd" => crate::state_machine::TestStrategy::Tdd,
                    other => {
                        return Err(CliError::Usage(format!(
                            "invalid `--test-strategy` value '{other}'; expected e2e_only or tdd"
                        )))
                    }
                })
            }
            "--permission-mode" => match value {
                "allow_everything" | "bypassPermissions" => {
                    parsed.permission_mode = Some(crate::plan_gen::PERMISSION_MODE_UNATTENDED.to_string())
                }
                "project_commands" | "approved_list" | "acceptEdits" => {
                    parsed.permission_mode = Some(crate::plan_gen::PERMISSION_MODE_EDITS_ONLY.to_string())
                }
                other => {
                    return Err(CliError::Usage(format!(
                        "invalid `--permission-mode` value '{other}'; expected project_commands or allow_everything"
                    )))
                }
            },
            "--max-parallel" => {
                parsed.max_parallel = value.parse::<usize>().ok().filter(|n| *n >= 1).ok_or_else(
                    || {
                        CliError::Usage(format!(
                            "invalid `--max-parallel` value '{value}'; expected a positive integer"
                        ))
                    },
                )?
            }
            other => {
                return Err(CliError::Usage(format!(
                    "unexpected argument '{other}' for `prism plan generate`"
                )))
            }
        }
        i += 2;
    }
    if import {
        return Ok(parsed);
    }
    for (flag, value) in [
        ("--name", &parsed.request.project_name),
        ("--user", &parsed.request.target_user),
        ("--workflows", &parsed.request.core_workflows),
        ("--constraints", &parsed.request.constraints),
    ] {
        if value.trim().is_empty() {
            return Err(CliError::Usage(format!(
                "`prism plan generate` requires `{flag} <text>`"
            )));
        }
    }
    Ok(parsed)
}

/// Workspace and starting configuration of `prism plan generate`: the workspace's own
/// `prism.config.toml`, else the `--config` template, else a neutral starter configuration.
fn plan_workspace_and_config(
    parsed: &PlanArgs,
    cwd: &Path,
) -> Result<(PathBuf, PrismConfig), CliError> {
    let workspace = match parsed.workspace.as_deref() {
        Some(path) => resolve_path(cwd, path),
        None => cwd.to_path_buf(),
    };
    let own = workspace.join("prism.config.toml");
    let mut config = if own.is_file() {
        PrismConfig::load_from_file(&own)?
    } else if let Some(template) = parsed.config.as_deref() {
        PrismConfig::load_from_file(resolve_path(cwd, template))?
    } else {
        // Claude-first defaults; override with --harness/--planning-model/--execution-model.
        crate::plan_gen::default_starter_config()
    };
    if let Some(harness) = parsed.harness.as_deref() {
        if config.harness.active != harness.trim() {
            config.harness.active = harness.trim().to_string();
            config.harness.binary_path = None;
        }
        // An explicit `--harness` wins over the planner role's own harness.
        if let Some(role) = config.roles.get_mut(crate::runner::PLANNER_ROLE) {
            role.harness = None;
        }
    }
    Ok((workspace, config))
}

fn cmd_plan_generate(args: &[&str], cwd: &Path) -> Result<String, CliError> {
    let parsed = parse_plan_args(args, cwd, false)?;
    let (workspace, config) = plan_workspace_and_config(&parsed, cwd)?;
    let prism_bin = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("prism"));
    // Plan generation runs as role `planner`: `[roles.planner]` may name another harness.
    let planner = crate::runner::planner_agent(&config);
    let registry = crate::agents::CliHarnessRegistry::from_prism_config(&config, prism_bin)
        .with_workspace_root(&workspace);
    // An explicit `--harness` wins over the role table.
    let harness = match parsed.harness.as_deref() {
        Some(_) => config.harness.active.clone(),
        None => planner.pair.harness.clone(),
    };
    let adapter = registry.cli_adapter(&harness)?;
    // Fresh prices for the cost estimate, best effort and bounded: a failure only means the
    // estimate uses what is cached (plan generation itself never reads the network for them).
    if config.budget_enabled() {
        let _ = crate::pricing::PriceBook::load(
            &workspace,
            &config,
            crate::pricing::Refresh::IfStale,
            &crate::pricing::Env::for_user(),
        );
    }
    plan_generate_and_write(
        &parsed,
        &workspace,
        config,
        adapter.as_ref(),
        Some(&registry),
    )
}

/// `prism plan generate` with the harness adapter supplied by the caller (tests pass a fake).
pub fn run_plan_generate_with_adapter<A>(
    args: &[&str],
    cwd: &Path,
    adapter: &A,
) -> Result<String, CliError>
where
    A: crate::harness::HarnessAdapter + Sync,
{
    let parsed = parse_plan_args(args, cwd, false)?;
    let (workspace, config) = plan_workspace_and_config(&parsed, cwd)?;
    plan_generate_and_write(&parsed, &workspace, config, adapter, None)
}

/// What `prism plan extend` was asked.
#[derive(Debug, Default)]
struct ExtendArgs {
    request: crate::increment::IncrementRequest,
    workspace: Option<String>,
    dry_run: bool,
    run: bool,
    json: bool,
    answers: Vec<(String, String)>,
}

fn parse_extend_args(args: &[&str]) -> Result<ExtendArgs, CliError> {
    let usage = |msg: String| CliError::Usage(msg);
    let mut parsed = ExtendArgs::default();
    let mut description: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        let flag = args[i];
        match flag {
            "--dry-run" => {
                parsed.dry_run = true;
                i += 1;
                continue;
            }
            "--run" => {
                parsed.run = true;
                i += 1;
                continue;
            }
            "--json" => {
                parsed.json = true;
                i += 1;
                continue;
            }
            _ => {}
        }
        if !flag.starts_with("--") {
            if description.is_some() {
                return Err(usage(format!(
                    "unexpected argument '{flag}' for `prism plan extend`; quote the text"
                )));
            }
            description = Some(flag.to_string());
            i += 1;
            continue;
        }
        let value = args
            .get(i + 1)
            .copied()
            .ok_or_else(|| usage(format!("missing value for `{flag}` in `prism plan extend`")))?;
        match flag {
            "--constraints" => parsed.request.constraints = value.to_string(),
            "--scope" => parsed.request.scope = Some(value.to_string()),
            "--harness" => parsed.request.harness = Some(value.to_string()),
            "--planning-model" => parsed.request.planning_model = Some(value.to_string()),
            "--execution-model" => parsed.request.execution_model = Some(value.to_string()),
            "--workspace" => parsed.workspace = Some(value.to_string()),
            "--decide" => {
                let (question, choice) = value.split_once('=').ok_or_else(|| {
                    usage(format!(
                        "invalid `--decide` value '{value}'; expected <N or question text>=<choice>"
                    ))
                })?;
                parsed
                    .answers
                    .push((question.trim().to_string(), choice.trim().to_string()));
            }
            other => {
                return Err(usage(format!(
                    "unexpected argument '{other}' for `prism plan extend`"
                )))
            }
        }
        i += 2;
    }
    parsed.request.description = description.unwrap_or_default();
    if parsed.request.description.trim().is_empty() {
        return Err(usage(
            "`prism plan extend` needs what to add: `prism plan extend \"<text>\" [--constraints <text>] ...`"
                .into(),
        ));
    }
    Ok(parsed)
}

/// The project a `prism plan extend` works on, with its configuration (the request's harness applied).
fn extend_workspace_and_config(
    parsed: &ExtendArgs,
    cwd: &Path,
) -> Result<(PathBuf, PrismConfig), CliError> {
    let workspace = match parsed.workspace.as_deref() {
        Some(path) => resolve_path(cwd, path),
        None => cwd.to_path_buf(),
    };
    let config_path = workspace.join("prism.config.toml");
    if !config_path.is_file() || !crate::runner::default_dag_path(&workspace).is_file() {
        return Err(CliError::Import(format!(
            "{} is not a PRISM project with a plan (prism.config.toml and the ticket plan are needed). `prism plan generate` or `prism import` create one.",
            workspace.display()
        )));
    }
    let config = PrismConfig::load_from_file(&config_path)?;
    Ok((
        workspace,
        crate::increment::config_for_request(config, &parsed.request),
    ))
}

/// `prism plan extend "<text>"`: plan an increment (a new release) for this project and, unless
/// `--dry-run`, add it to the plan.
fn cmd_plan_extend(args: &[&str], cwd: &Path) -> Result<String, CliError> {
    let parsed = parse_extend_args(args)?;
    let (workspace, config) = extend_workspace_and_config(&parsed, cwd)?;
    let prism_bin = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("prism"));
    let planner = crate::runner::planner_agent(&config);
    let registry = crate::agents::CliHarnessRegistry::from_prism_config(&config, prism_bin)
        .with_workspace_root(&workspace);
    let harness = match parsed.request.harness.as_deref() {
        Some(_) => config.harness.active.clone(),
        None => planner.pair.harness.clone(),
    };
    let adapter = registry.cli_adapter(&harness)?;
    if config.budget_enabled() {
        let _ = crate::pricing::PriceBook::load(
            &workspace,
            &config,
            crate::pricing::Refresh::IfStale,
            &crate::pricing::Env::for_user(),
        );
    }
    extend_and_apply(
        &parsed,
        &workspace,
        &config,
        adapter.as_ref(),
        Some(&registry),
        true,
    )
}

/// `prism plan extend` with the harness adapter supplied by the caller (tests pass a fake). With
/// `--run` the increment is applied but no run is started.
pub fn run_extend_with_adapter<A>(
    args: &[&str],
    cwd: &Path,
    adapter: &A,
) -> Result<String, CliError>
where
    A: crate::harness::HarnessAdapter + Sync,
{
    let parsed = parse_extend_args(args)?;
    let (workspace, config) = extend_workspace_and_config(&parsed, cwd)?;
    extend_and_apply(&parsed, &workspace, &config, adapter, None, false)
}

/// The shared body of `prism plan extend`. `start_runs`: honour `--run` by starting the run.
fn extend_and_apply<A>(
    parsed: &ExtendArgs,
    workspace: &Path,
    config: &PrismConfig,
    adapter: &A,
    registry: Option<&dyn crate::agents::HarnessRegistry>,
    start_runs: bool,
) -> Result<String, CliError>
where
    A: crate::harness::HarnessAdapter + Sync,
{
    if let Some(message) = crate::import::scope_required_message(
        workspace,
        config,
        parsed.request.scope.as_deref(),
        &[],
    ) {
        return Err(CliError::Import(message));
    }
    let mut plan = crate::increment::plan_workspace_increment(
        workspace,
        config,
        adapter,
        &parsed.request,
        &|progress| eprintln!("prism plan: {}", progress.describe()),
        registry,
        parsed.dry_run,
    )
    .map_err(CliError::Import)?;

    // What the person decided (`--decide N=<choice>`), or the planner's own picks tagged as such.
    let decide = PlanArgs {
        answers: parsed.answers.clone(),
        ..PlanArgs::default()
    };
    if let Some(decisions) = plan_decisions_for(&decide, &plan.proposals) {
        plan.patch.decisions = decisions;
    }

    let dag = crate::dag::TicketDag::load_from_file(crate::runner::default_dag_path(workspace))?;
    let merged = crate::increment::merge_increment(&dag, &plan.patch)
        .map_err(|e| CliError::Import(format!("the increment cannot be added: {e}")))?;

    let applied = if parsed.dry_run {
        None
    } else {
        Some(crate::increment::apply_increment(workspace, &plan).map_err(CliError::Import)?)
    };

    if parsed.json {
        let value = serde_json::json!({
            "plan": plan,
            "applied": applied,
            "dry_run": parsed.dry_run,
        });
        return Ok(format!(
            "{}\n",
            serde_json::to_string_pretty(&value).unwrap_or_default()
        ));
    }

    let mut out = String::new();
    write_extend_summary(&mut out, &plan, &dag, &merged, parsed);
    match &applied {
        None => {
            let _ = writeln!(out, "\nDry run: nothing was written.");
        }
        Some(crate::increment::ApplyMode::Written { commit }) => {
            let _ = writeln!(
                out,
                "\nAdded to the plan{}. The specification has the new section.",
                match commit {
                    Some(c) => format!(" and committed ({c})"),
                    None => String::new(),
                }
            );
        }
        Some(crate::increment::ApplyMode::Queued) => {
            let _ = writeln!(
                out,
                "\nA run is active: the increment is queued and the run adds it at its next safe point."
            );
        }
    }
    if parsed.run && applied.is_some() {
        match applied {
            Some(crate::increment::ApplyMode::Queued) => {}
            _ if start_runs => {
                let config_path = workspace.join("prism.config.toml");
                let config_arg = config_path.display().to_string();
                out.push_str(&cmd_resume(&["--config", &config_arg], workspace)?);
            }
            _ => {
                let _ = writeln!(out, "No run was started here; `prism resume` continues.");
            }
        }
    } else if applied.is_some() && !parsed.run {
        let _ = writeln!(
            out,
            "`prism resume` starts building it (or rerun with `--run`)."
        );
    }
    Ok(out)
}

fn write_extend_summary(
    out: &mut String,
    plan: &crate::increment::IncrementPlan,
    before: &crate::dag::TicketDag,
    merged: &crate::dag::TicketDag,
    parsed: &ExtendArgs,
) {
    let known: std::collections::HashSet<&str> =
        before.tickets.iter().map(|t| t.id.as_str()).collect();
    let milestone = merged.milestones.last();
    let _ = writeln!(
        out,
        "New release: {} {} ({})",
        milestone.map(|m| m.id.as_str()).unwrap_or("?"),
        milestone.map(|m| m.version.as_str()).unwrap_or(""),
        plan.patch.milestone_label
    );
    let new: Vec<&crate::dag::Ticket> = merged
        .tickets
        .iter()
        .filter(|t| !known.contains(t.id.as_str()))
        .collect();
    let _ = writeln!(out, "  Tickets ({}):", new.len());
    for t in &new {
        let _ = writeln!(
            out,
            "    {}: {}{}",
            t.id,
            t.title,
            if t.depends_on.is_empty() {
                String::new()
            } else {
                format!(" (after {})", t.depends_on.join(", "))
            }
        );
    }
    for link in &plan.patch.prerequisite_for {
        let _ = writeln!(
            out,
            "  {} waits for the new ticket {}",
            link.target, link.new_ticket
        );
    }
    if !plan.patch.spec_addendum.trim().is_empty() {
        let _ = writeln!(out, "  Specification addendum:");
        for line in plan.patch.spec_addendum.trim().lines() {
            let _ = writeln!(out, "    {line}");
        }
    }
    if let Some(b) = &plan.budget_estimate {
        let _ = writeln!(
            out,
            "  Cost of the new work: about ${:.2} (range ${:.2} to ${:.2}, confidence {:.0}%); a cap of ${:.2} would cover it.",
            b.total_usd,
            b.low_usd,
            b.high_usd,
            b.confidence * 100.0,
            b.proposed_usd
        );
    }
    if !plan.patch.decisions.checks.is_empty() {
        let _ = writeln!(out, "  How we'll know it works:");
        for check in &plan.patch.decisions.checks {
            let _ = writeln!(out, "    - {}", check.text);
        }
    }
    if !plan.patch.decisions.decisions.is_empty() {
        let _ = writeln!(out, "  Decisions and edge cases:");
        for d in &plan.patch.decisions.decisions {
            let _ = writeln!(
                out,
                "    - {} -> {} [{}]",
                d.question,
                d.choice,
                if d.user_decided {
                    "decided by you"
                } else {
                    "the planner's pick: nobody was asked"
                }
            );
        }
    }
    let unanswered: Vec<(usize, &crate::decisions::EdgeQuestion)> = plan
        .proposals
        .questions
        .iter()
        .enumerate()
        .filter(|(_, q)| {
            !plan
                .patch
                .decisions
                .decisions
                .iter()
                .any(|d| d.question == q.question && d.user_decided)
        })
        .collect();
    if parsed.dry_run && !unanswered.is_empty() {
        let _ = writeln!(
            out,
            "  Questions you can still answer (rerun with `--decide <N>=<choice>`):"
        );
        for (idx, q) in unanswered {
            let _ = writeln!(
                out,
                "    {}. {} Options: {}",
                idx + 1,
                q.question,
                q.options.join(" / ")
            );
        }
    }
    if plan.warnings.is_empty() {
        let _ = writeln!(out, "  Warnings: none");
    } else {
        let _ = writeln!(out, "  Warnings ({}):", plan.warnings.len());
        for w in &plan.warnings {
            let _ = writeln!(out, "    - [{}] {}: {}", w.code, w.subject, w.message);
        }
    }
}

/// `prism import <dir> ...`: the arguments, checked, with the folder as workspace.
fn parse_import_args(args: &[&str], cwd: &Path) -> Result<PlanArgs, CliError> {
    let Some((dir, rest)) = args.split_first().filter(|(d, _)| !d.starts_with("--")) else {
        return Err(CliError::Usage(
            "`prism import` needs the folder of the project: `prism import <dir> [--want <text>] ...`"
                .into(),
        ));
    };
    let mut parsed = parse_plan_args(rest, cwd, true)?;
    let dir = resolve_path(cwd, dir);
    crate::import::check_importable(&dir, parsed.force).map_err(CliError::Import)?;
    // A dry run writes nothing, so it may look at a project with work in progress.
    if !parsed.dry_run {
        crate::import::check_clean_tree(&dir).map_err(CliError::Import)?;
    }
    if parsed.request.project_name.trim().is_empty() {
        parsed.request.project_name = dir
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "project".to_string());
    }
    parsed.request.import_root = Some(dir.display().to_string());
    parsed.workspace = Some(dir.display().to_string());
    parsed.import_dir = Some(dir);
    Ok(parsed)
}

/// `prism detect [<dir>] [--json]`: guess the kind of project in a folder and the flow to use.
/// Reads the file list and a few small files; changes nothing and starts no pack.
fn cmd_detect(args: &[&str], cwd: &Path) -> Result<String, CliError> {
    let mut json = false;
    let mut dir: Option<&str> = None;
    for arg in args {
        match *arg {
            "--json" => json = true,
            other if other.starts_with("--") => {
                return Err(CliError::Usage(format!(
                    "unknown flag `{other}`: `prism detect [<dir>] [--json]`"
                )))
            }
            other if dir.is_none() => dir = Some(other),
            _ => {
                return Err(CliError::Usage(
                    "`prism detect` takes one folder: `prism detect [<dir>] [--json]`".into(),
                ))
            }
        }
    }
    let root = dir.map_or_else(|| cwd.to_path_buf(), |d| resolve_path(cwd, d));
    if !root.is_dir() {
        return Err(CliError::Import(format!(
            "{} is not a folder.",
            root.display()
        )));
    }
    let detection = crate::detect::detect(&root);
    if json {
        return serde_json::to_string_pretty(&detection)
            .map_err(|e| CliError::Import(format!("could not write the result: {e}")));
    }
    Ok(detection.report(Some(&root)))
}

/// The "This looks like ..." lines `prism import` shows before planning (empty when the kind is
/// not known). Nothing is applied: `--workflow <id>` is how a person takes the suggestion.
fn import_suggestion(parsed: &PlanArgs) -> String {
    let Some(dir) = &parsed.import_dir else {
        return String::new();
    };
    let detection = crate::detect::detect(dir);
    let summary = detection.summary();
    if summary.is_empty() {
        return String::new();
    }
    let hint = match &detection.recommendation {
        Some(r) if r.usable() && parsed.workflow.is_none() => {
            format!(" To use it, pass `--workflow {}`; to choose another, pass a different `--workflow <id>`.", r.flow)
        }
        Some(_) => String::new(),
        None => " Say which flow you want with `--workflow <id>`.".to_string(),
    };
    format!("{summary}{hint}\n")
}

/// `prism import <dir>`: scan an existing project, plan the changes the person wants and, unless
/// `--dry-run`, make it a PRISM project in place.
fn cmd_import(args: &[&str], cwd: &Path) -> Result<String, CliError> {
    let parsed = parse_import_args(args, cwd)?;
    let suggestion = import_suggestion(&parsed);
    let (workspace, config) = plan_workspace_and_config(&parsed, cwd)?;
    let prism_bin = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("prism"));
    let planner = crate::runner::planner_agent(&config);
    let registry = crate::agents::CliHarnessRegistry::from_prism_config(&config, prism_bin)
        .with_workspace_root(&workspace);
    let harness = match parsed.harness.as_deref() {
        Some(_) => config.harness.active.clone(),
        None => planner.pair.harness.clone(),
    };
    let adapter = registry.cli_adapter(&harness)?;
    if config.budget_enabled() {
        let _ = crate::pricing::PriceBook::load(
            &workspace,
            &config,
            crate::pricing::Refresh::IfStale,
            &crate::pricing::Env::for_user(),
        );
    }
    plan_generate_and_write(
        &parsed,
        &workspace,
        config,
        adapter.as_ref(),
        Some(&registry),
    )
    .map(|out| format!("{suggestion}{out}"))
}

/// `prism import` with the harness adapter supplied by the caller (tests pass a fake).
pub fn run_import_with_adapter<A>(
    args: &[&str],
    cwd: &Path,
    adapter: &A,
) -> Result<String, CliError>
where
    A: crate::harness::HarnessAdapter + Sync,
{
    let parsed = parse_import_args(args, cwd)?;
    let suggestion = import_suggestion(&parsed);
    let (workspace, config) = plan_workspace_and_config(&parsed, cwd)?;
    plan_generate_and_write(&parsed, &workspace, config, adapter, None)
        .map(|out| format!("{suggestion}{out}"))
}

/// What `prism plan generate` carries into the plan. Explicit checks (`--check`, `--check-self`,
/// the answers file) are user-confirmed; without any, the planner's proposed checks stay
/// agent-proposed. Each proposed question takes the person's answer (`--decide N=<choice>`, by
/// number or question text) or, unanswered, the planner's own pick, marked as not decided by a
/// person. `None`: nothing to carry (no proposals and no input, or `--skip-suggestions`).
fn plan_decisions_for(
    parsed: &PlanArgs,
    proposals: &crate::decisions::Proposals,
) -> Option<crate::decisions::PlanDecisions> {
    use crate::decisions::{EdgeDecision, PlanDecisions};
    let explicit = !parsed.checks.is_empty() || !parsed.answers.is_empty();
    if parsed.skip_suggestions && !explicit {
        return None;
    }
    let shown = if parsed.skip_suggestions {
        crate::decisions::Proposals::default()
    } else {
        proposals.clone()
    };
    let mut out: PlanDecisions = shown.defaults();
    if !parsed.checks.is_empty() {
        out.checks = parsed.checks.clone();
    }
    let mut used = vec![false; parsed.answers.len()];
    for (idx, question) in shown.questions.iter().enumerate() {
        let found = parsed.answers.iter().enumerate().find(|(_, (q, _))| {
            q.parse::<usize>().ok() == Some(idx + 1)
                || q.eq_ignore_ascii_case(question.question.trim())
        });
        if let Some((at, (_, choice))) = found {
            used[at] = true;
            out.decisions.retain(|d| d.question != question.question);
            out.decisions.insert(
                idx.min(out.decisions.len()),
                EdgeDecision {
                    question: question.question.clone(),
                    choice: choice.clone(),
                    user_decided: true,
                    ..Default::default()
                },
            );
        }
    }
    // An answer to a question the planner did not ask is still the person's decision.
    for ((question, choice), used) in parsed.answers.iter().zip(used) {
        if !used && question.parse::<usize>().is_err() {
            out.decisions.push(EdgeDecision {
                question: question.clone(),
                choice: choice.clone(),
                user_decided: true,
                ..Default::default()
            });
        }
    }
    let out = out.normalized();
    (!out.is_empty()).then_some(out)
}

/// The checks, the questions and how to answer them, as `prism plan generate` prints them.
fn write_plan_suggestions(
    out: &mut String,
    parsed: &PlanArgs,
    plan: &crate::plan_gen::GeneratedPlan,
) {
    if !plan.spec_record.checks.is_empty() {
        let _ = writeln!(out, "  How we'll know it works:");
        for check in &plan.spec_record.checks {
            let _ = writeln!(
                out,
                "    - {} [{}{}]",
                check.text,
                match check.source {
                    crate::decisions::CheckSource::UserConfirmed => "user-confirmed",
                    crate::decisions::CheckSource::AgentProposed => "agent-proposed",
                },
                if check.user_will_verify {
                    ", you will check this one in the final walkthrough"
                } else {
                    ""
                }
            );
        }
    }
    if !plan.spec_record.decisions.is_empty() {
        let _ = writeln!(out, "  Decisions and edge cases:");
        for decision in &plan.spec_record.decisions {
            let _ = writeln!(
                out,
                "    - {} -> {} [{}]",
                decision.question,
                decision.choice,
                if decision.user_decided {
                    "decided by you"
                } else {
                    "the planner's pick: nobody was asked"
                }
            );
        }
    }
    let unanswered: Vec<(usize, &crate::decisions::EdgeQuestion)> = plan
        .proposals
        .questions
        .iter()
        .enumerate()
        .filter(|(_, q)| {
            !plan
                .spec_record
                .decisions
                .iter()
                .any(|d| d.question == q.question && d.user_decided)
        })
        .collect();
    if !parsed.skip_suggestions && !unanswered.is_empty() {
        let _ = writeln!(
            out,
            "  Questions you can still answer (rerun with `--decide <N>=<choice>`):"
        );
        for (idx, question) in unanswered {
            let _ = writeln!(
                out,
                "    {}. {} Options: {}",
                idx + 1,
                question.question,
                question.options.join(" / ")
            );
        }
    }
    if !parsed.skip_suggestions && parsed.checks.is_empty() && !plan.spec_record.checks.is_empty() {
        let _ = writeln!(
            out,
            "  Replace the checks with your own using `--check <text>` (or `--check-self <text>` for one you will try yourself), or `--answers <file.json>`."
        );
    }
}

fn plan_generate_and_write<A>(
    parsed: &PlanArgs,
    workspace: &Path,
    mut config: PrismConfig,
    adapter: &A,
    registry: Option<&dyn crate::agents::HarnessRegistry>,
) -> Result<String, CliError>
where
    A: crate::harness::HarnessAdapter + Sync,
{
    use crate::plan_gen::{
        apply_project_setup, planning_usage_by_model, resolve_plan_models, write_project_workspace,
        ProjectFiles, ProjectSetup, ScratchDir, PERMISSION_MODE_UNATTENDED,
    };

    // A very large repository is imported one scope at a time.
    if let Some(dir) = &parsed.import_dir {
        if let Some(message) = crate::import::scope_required_message(
            dir,
            &config,
            parsed.request.import_scope.as_deref(),
            &parsed.request.import_paths,
        ) {
            return Err(CliError::Import(format!(
                "{message}\nTo read only some folders without a scope, `prism import` also takes --path <folder>."
            )));
        }
    }
    // A template that does not exist is refused before any planning is paid for.
    let early_workflow = match parsed.workflow.as_deref() {
        Some(id) => Some(crate::workflow::load(
            workspace,
            crate::workflow::default_user_dir().as_deref(),
            id,
        )?),
        None => None,
    };
    // An existing repository must be committed before PRISM adds its files to it (tickets work
    // in worktrees of the committed branch): the same rule as an import.
    if !parsed.dry_run && parsed.import_dir.is_none() {
        crate::import::check_clean_tree(workspace).map_err(CliError::Import)?;
    }
    let scratch = ScratchDir::create().map_err(|source| crate::plan_gen::PlanGenError::Io {
        context: "failed to create a scratch directory for the planner".into(),
        source,
    })?;
    // Prompts are read from the workspace's own files. A dry run of a workspace that has none
    // writes nothing there: its templates are populated in the scratch directory instead.
    let has_own_prompts = workspace.join(crate::prompts::PROMPTS_REL_DIR).is_dir()
        || workspace.join(crate::prompts::AGENTS_REL_DIR).is_dir();
    let prompt_root: &Path = if (parsed.dry_run || parsed.import_dir.is_some()) && !has_own_prompts
    {
        scratch.path()
    } else {
        workspace
    };
    // Stage results are kept in the workspace so a failed capability area does not lose the
    // plan (`--resume` continues from them).
    let stage_dir = workspace.join(crate::plan_gen::PLAN_STAGE_REL_DIR);
    let keep_stages = !parsed.dry_run || parsed.resume;
    let mut plan = crate::plan_gen::generate_plan_with(
        &config,
        adapter,
        &parsed.request,
        scratch.path(),
        parsed.max_parallel,
        &|progress| eprintln!("prism plan: {}", progress.describe()),
        &crate::plan_gen::PlanOptions {
            prompt_root,
            stage_dir: keep_stages.then_some(stage_dir.as_path()),
            resume: parsed.resume,
            registry,
            cancel: None,
        },
    )
    .inspect_err(|_| {
        if keep_stages {
            eprintln!(
                "prism plan: the stages finished so far are kept in {}; run the same command with --resume to continue.",
                stage_dir.display()
            );
        }
    })?;
    // What the person confirmed (flags, answers file), or the planner's own proposals tagged as
    // such: carried into the specification and the slices' acceptance criteria.
    let chosen = plan_decisions_for(parsed, &plan.proposals);
    if let Some(decisions) = &chosen {
        plan = crate::plan_gen::apply_plan_decisions_with(
            &config,
            adapter,
            plan,
            decisions,
            scratch.path(),
            &|progress| eprintln!("prism plan: {}", progress.describe()),
            &crate::plan_gen::PlanOptions {
                prompt_root,
                stage_dir: None,
                resume: false,
                registry,
                cancel: None,
            },
        );
    }
    // The folder as it is now (the plan read the same scan), for the report and the files.
    let dossier = match &parsed.import_dir {
        Some(dir) => Some(
            crate::import::scan_with(
                dir,
                &crate::import::scan_options_for(
                    dir,
                    &parsed.request.import_paths,
                    parsed.request.import_scope.as_deref(),
                )
                .map_err(CliError::Import)?,
            )
            .map_err(CliError::Import)?,
        ),
        None => None,
    };
    let dossier_text = dossier.as_ref().map(|d| d.markdown(prompt_root, 1_500, 6));
    drop(scratch);

    // An imported scope: its plan's milestones and tickets carry the scope, and a ticket with no
    // checks of its own gets the scope's.
    if let (Some(dir), Some(id)) = (&parsed.import_dir, parsed.request.import_scope.as_deref()) {
        crate::import::tag_plan_with_scope(&mut plan.dag, dir, id).map_err(CliError::Import)?;
    }
    let (planning_model, execution_model) = resolve_plan_models(&config, &parsed.request);
    let run_without_asking = match parsed.permission_mode.as_deref() {
        Some(mode) => mode == PERMISSION_MODE_UNATTENDED,
        None => config.permissions_config().mode.allows_everything(),
    };
    let setup = ProjectSetup {
        harness: config.harness.active.clone(),
        planning_model,
        execution_model,
        e2e_vision_model: config.models_config().aliases.get("e2e_vision").cloned(),
        advisor_model: config.models_config().resolve_advisor_model(),
        test_strategy: parsed
            .test_strategy
            .unwrap_or(config.planning.test_strategy),
        run_without_asking,
    };
    apply_project_setup(&mut config, &setup, &plan.qa_required_commands);
    if let Some(dir) = &parsed.import_dir {
        // The imported project keeps its own documents: the specification goes where nothing is.
        config.planning.spec_path = crate::import::spec_path(dir);
    }
    let chosen_workflow = match early_workflow {
        Some(template) => {
            let given = crate::workflow::params_from_pairs(&parsed.workflow_params)
                .map_err(CliError::Usage)?;
            let values = crate::workflow::resolve_params(
                &template.spec,
                &given,
                &plan.qa_required_commands,
            )?;
            crate::workflow::apply_to_config(&mut config, &template, &values)?;
            Some((template, values))
        }
        None => None,
    };

    // Preflight: every command the project will run must have its program on this computer.
    // `python` becomes `python3` where only that exists (recorded in `[preflight]`); anything else
    // missing is a warning now, not a failed first ticket.
    let search_path = crate::preflight::search_path();
    let preflight = crate::preflight::apply(
        &mut config,
        &mut plan.dag,
        plan.launch_config.as_mut(),
        &search_path,
    );
    for command in &mut plan.qa_required_commands {
        *command = crate::preflight::rewrite_command(command, &search_path).0;
    }
    // The specification names the same commands as the tickets; keep them spelled alike.
    plan.prd_markdown = crate::preflight::rewrite_text(&plan.prd_markdown, &search_path).0;
    let mut out = String::new();
    if let Some(d) = &dossier {
        let _ = writeln!(
            out,
            "Found in {}: {} project, {}; tests: {} file(s), {} end-to-end spec(s), {} driving the real app",
            d.name,
            d.kind,
            if d.stack.is_empty() { "stack not detected".to_string() } else { d.stack.join(", ") },
            d.tests.test_files,
            d.tests.e2e_total,
            d.tests.e2e_real
        );
        let _ = writeln!(
            out,
            "  Detected commands: {}",
            if d.commands.is_empty() {
                "(none)".to_string()
            } else {
                d.commands
                    .iter()
                    .map(|c| format!("{}: {}", c.role, c.command))
                    .collect::<Vec<_>>()
                    .join("; ")
            }
        );
    }
    let _ = writeln!(
        out,
        "PRISM plan for {} ({} via {})",
        plan.dag.project_name, plan.model, plan.harness
    );
    if !plan.stack.is_empty() {
        let _ = writeln!(out, "  Stack: {}", plan.stack);
    }
    let _ = writeln!(
        out,
        "  Milestones: {}, slices: {} (from {} capability area(s))",
        plan.dag.milestones.len(),
        plan.dag.tickets.len(),
        plan.epics.len()
    );
    if let Some(stats) = &plan.stats {
        let _ = writeln!(out, "  Structure: {}", stats.describe());
    }
    let _ = writeln!(
        out,
        "  Gate commands: {}",
        if plan.qa_required_commands.is_empty() {
            "(none)".to_string()
        } else {
            plan.qa_required_commands.join(" && ")
        }
    );
    let _ = writeln!(
        out,
        "  Test strategy: {}; agents may run: {}",
        config.planning.test_strategy,
        config.permissions_config().mode.as_str()
    );
    if run_without_asking {
        let _ = writeln!(out, "  {}", crate::permissions::ALLOW_EVERYTHING_WARNING);
    } else {
        let _ = writeln!(
            out,
            "  Agents may run the project's own commands (tests, build, format, lint) and edit files; `prism permissions show` lists them; add one with `prism permissions allow '<command>'`."
        );
        if config.permissions_config().reviewers.allows_everything() {
            let _ = writeln!(
                out,
                "  Reviewers may run anything in their own copy of the project; change with `prism permissions reviewers same_as_agents`."
            );
        }
    }
    for (model, usage) in planning_usage_by_model(&plan.planning_calls) {
        let _ = writeln!(
            out,
            "  Planning usage: {model}: {} tokens over {} call(s){}",
            usage.total_tokens(),
            usage.dispatches,
            if usage.estimated { " (estimated)" } else { "" }
        );
    }
    write_plan_suggestions(&mut out, parsed, &plan);
    if let Some(b) = &plan.budget {
        let _ = writeln!(
            out,
            "  Proposed spending cap: ${:.2} (range ${:.2} to ${:.2}, confidence {:.0}%{}): {}",
            b.proposed_usd,
            b.low_usd,
            b.high_usd,
            b.confidence * 100.0,
            if b.source == "planner" {
                ""
            } else {
                ", estimated by PRISM"
            },
            b.rationale
        );
        let _ = writeln!(
            out,
            "    Not applied: `prism budget approve` in the workspace sets it (or `prism budget set <usd|-1>`)."
        );
    }
    for line in preflight.describe() {
        let _ = writeln!(out, "  {line}");
    }
    if plan.warnings.is_empty() {
        let _ = writeln!(out, "  Warnings: none");
    } else {
        let _ = writeln!(out, "  Warnings ({}):", plan.warnings.len());
        for warning in &plan.warnings {
            let _ = writeln!(
                out,
                "    - [{}] {}: {}",
                warning.code, warning.subject, warning.message
            );
        }
    }

    if parsed.dry_run {
        let mut dag = plan.dag.clone();
        for ticket in &mut dag.tickets {
            ticket.implementation_state = config
                .state_machines
                .flow(ticket.flow.as_deref())
                .states
                .first()
                .map(|s| s.id.clone())
                .unwrap_or_default();
        }
        let _ = writeln!(out, "\nDry run: nothing was written.");
        if let Some(text) = &dossier_text {
            let _ = writeln!(
                out,
                "\n--- {}/{}.md ---\n{}",
                crate::import::IMPORT_REL_DIR,
                crate::import::dossier_stem(parsed.request.import_scope.as_deref()),
                text.trim_end()
            );
        }
        let _ = writeln!(
            out,
            "\n--- {} ---\n{}",
            config.planning.spec_path,
            plan.prd_markdown.trim_end()
        );
        let _ = writeln!(
            out,
            "\n--- .prism/tickets-dag.json ---\n{}",
            serde_json::to_string_pretty(&dag).unwrap_or_default()
        );
        if let Some(launch) = &plan.launch_config {
            let _ = writeln!(
                out,
                "\n--- {} ---\n{}",
                crate::launcher::LAUNCH_CONFIG_REL_PATH,
                serde_json::to_string_pretty(launch).unwrap_or_default()
            );
        }
        let _ = writeln!(
            out,
            "\n--- prism.config.toml ---\n{}",
            toml::to_string_pretty(&config)
                .unwrap_or_default()
                .trim_end()
        );
        return Ok(out);
    }

    // Whatever the repository is (new or existing), the project ends with one commit of PRISM's
    // files, so ticket worktrees branched from HEAD hold the specification and the config.
    std::fs::create_dir_all(workspace).map_err(|source| crate::plan_gen::PlanGenError::Io {
        context: format!("failed to create {}", workspace.display()),
        source,
    })?;
    if let Some((template, _)) = &chosen_workflow {
        crate::workflow::write_agent_files(workspace, template)?;
    }
    crate::budget::ensure_defaults_file(workspace);
    write_project_workspace(
        workspace,
        &config,
        &ProjectFiles {
            spec_markdown: &plan.prd_markdown,
            dag: &plan.dag,
            launch_config: plan.launch_config.as_ref(),
            planning_calls: &plan.planning_calls,
            agent_template_root: None,
            spec_record: Some(&plan.spec_record),
            approved_by: Some("cli"),
            defer_initial_commit: false,
        },
    )?;
    if let Some(d) = &dossier {
        crate::import::write_dossier(workspace, d).map_err(CliError::Import)?;
        crate::import::ensure_prism_ignores(workspace);
        let _ = writeln!(
            out,
            "  Project dossier: {dir}/{stem}.md and {stem}.json",
            dir = crate::import::IMPORT_REL_DIR,
            stem = crate::import::dossier_stem(parsed.request.import_scope.as_deref()),
        );
    }
    if let Some(b) = &plan.budget {
        crate::budget::store_proposal(workspace, b)
            .map_err(crate::plan_gen::PlanGenError::Other)?;
    }
    if let Some((template, values)) = &chosen_workflow {
        crate::workflow::record_applied(
            workspace,
            &template.spec.id,
            &plan.qa_required_commands,
            values,
        )?;
        let _ = writeln!(
            out,
            "  Workflow: {} ({})",
            template.spec.name, template.spec.id
        );
    }
    if workspace.join(".git").exists() {
        // Never commit PRISM's runtime folders, even in a repository whose .gitignore predates them.
        crate::import::ensure_prism_ignores(workspace);
        let message = if parsed.import_dir.is_some() {
            crate::import::IMPORT_COMMIT_MESSAGE
        } else {
            crate::import::CREATE_COMMIT_MESSAGE
        };
        match crate::import::commit_prism_files_as(workspace, &config.planning.spec_path, message)
            .map_err(CliError::Import)?
        {
            Some(id) => {
                let _ = writeln!(
                    out,
                    "  Committed {id} on the current branch: \"{message}\" (PRISM's files only). Tickets branch from it."
                );
            }
            None => {
                let _ = writeln!(out, "  Nothing new to commit.");
            }
        }
    }
    let _ = writeln!(
        out,
        "\nWritten to {}: prism.config.toml, .prism/tickets-dag.json, {}{}, .prism/agents/. Start the build with `prism run`.",
        workspace.display(),
        config.planning.spec_path,
        if plan.launch_config.is_some() {
            ", .prism/launch.json"
        } else {
            ""
        }
    );
    Ok(out)
}

/// Workspace whose board a `prism board` command addresses: `--workspace`, else
/// `$PRISM_WORKSPACE_ROOT` (set by PRISM for every agent), else the main checkout of the git
/// repository `cwd` belongs to (agents run inside ticket worktrees), else `cwd`.
fn board_workspace_root(cwd: &Path, workspace_arg: Option<&str>) -> PathBuf {
    if let Some(path) = workspace_arg {
        return resolve_path(cwd, path);
    }
    if let Some(root) = std::env::var_os("PRISM_WORKSPACE_ROOT").filter(|v| !v.is_empty()) {
        return PathBuf::from(root);
    }
    let common_dir = crate::gitread::common_dir(cwd);
    match common_dir {
        Some(dir) if dir.file_name().and_then(|n| n.to_str()) == Some(".git") => dir
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| cwd.to_path_buf()),
        _ => cwd.to_path_buf(),
    }
}

fn env_non_empty(key: &str) -> Option<String> {
    std::env::var(key)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn cmd_board_show(args: &[&str], cwd: &Path) -> Result<String, CliError> {
    const USAGE_HINT: &str =
        "expected `prism board show [<subject>] [--limit <n>] [--workspace <path>]`";
    let mut subject: Option<&str> = None;
    let mut limit: usize = 50;
    let mut workspace_arg: Option<&str> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i] {
            "--limit" => {
                let Some(&val) = args.get(i + 1) else {
                    return Err(CliError::Usage(
                        "missing value for `--limit` in `prism board show`".into(),
                    ));
                };
                limit = val
                    .parse::<usize>()
                    .ok()
                    .filter(|n| *n > 0)
                    .ok_or_else(|| {
                        CliError::Usage(format!(
                            "invalid value '{val}' for `--limit`; expected a positive integer"
                        ))
                    })?;
                i += 2;
            }
            "--workspace" => {
                let Some(&val) = args.get(i + 1) else {
                    return Err(CliError::Usage(
                        "missing value for `--workspace` in `prism board show`".into(),
                    ));
                };
                workspace_arg = Some(val);
                i += 2;
            }
            flag if flag.starts_with("--") => {
                return Err(CliError::Usage(format!(
                    "unexpected flag '{flag}' for `prism board show`; {USAGE_HINT}"
                )));
            }
            arg => {
                if subject.is_some() {
                    return Err(CliError::Usage(format!(
                        "unexpected argument '{arg}' for `prism board show`; {USAGE_HINT}"
                    )));
                }
                subject = Some(arg);
                i += 1;
            }
        }
    }
    let workspace_root = board_workspace_root(cwd, workspace_arg);
    let entries = crate::board::read_board(&workspace_root).map_err(|source| {
        CliError::Runner(RunnerError::StateIo {
            path: crate::board::board_path(&workspace_root)
                .display()
                .to_string(),
            source,
        })
    })?;
    Ok(crate::board::format_board_with(
        Some(&workspace_root),
        &entries,
        subject,
        limit,
    ))
}

fn cmd_board_comment(args: &[&str], cwd: &Path) -> Result<String, CliError> {
    const USAGE_HINT: &str = "expected `prism board comment <subject> <text> [--workspace <path>]`";
    let mut workspace_arg: Option<&str> = None;
    let mut positional: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--workspace" {
            let Some(&val) = args.get(i + 1) else {
                return Err(CliError::Usage(
                    "missing value for `--workspace` in `prism board comment`".into(),
                ));
            };
            workspace_arg = Some(val);
            i += 2;
        } else {
            positional.push(args[i]);
            i += 1;
        }
    }
    let Some((subject, text_parts)) = positional.split_first() else {
        return Err(CliError::Usage(format!(
            "missing <subject> for `prism board comment`; {USAGE_HINT}"
        )));
    };
    let text = text_parts.join(" ");
    if subject.trim().is_empty() || text.trim().is_empty() {
        return Err(CliError::Usage(format!(
            "missing <text> for `prism board comment`; {USAGE_HINT}"
        )));
    }

    // An agent dispatched by PRISM carries its identity in the environment; anyone else is a human.
    let model = env_non_empty("PRISM_MODEL");
    let state_id = env_non_empty("PRISM_STATE_ID");
    let dispatched = env_non_empty("PRISM_TICKET_ID").is_some()
        || env_non_empty("PRISM_MILESTONE_ID").is_some()
        || state_id.is_some();
    let workspace_root = board_workspace_root(cwd, workspace_arg);
    let author_role = if dispatched {
        let config = PrismConfig::load_from_file(workspace_root.join("prism.config.toml")).ok();
        state_id
            .as_deref()
            .and_then(|id| {
                if id == crate::runner::PLANNER_ROLE {
                    return Some(id.to_string());
                }
                config
                    .as_ref()?
                    .state_machines
                    .implementation
                    .states
                    .iter()
                    .find(|s| s.id == id)
                    .and_then(|s| s.effective_role())
                    .map(|r| r.as_str().to_string())
            })
            .unwrap_or_else(|| "agent".to_string())
    } else {
        "human".to_string()
    };

    let written_now = crate::runner::post_board_comment(
        &workspace_root,
        subject.trim(),
        text.trim(),
        &author_role,
        if dispatched { model.as_deref() } else { None },
        if dispatched {
            state_id.as_deref()
        } else {
            None
        },
    )?;
    Ok(if written_now {
        format!(
            "Comment added to the board for {} as {author_role}.\n",
            subject.trim()
        )
    } else {
        format!(
            "Comment for {} queued as {author_role}; the active run adds it to the board.\n",
            subject.trim()
        )
    })
}

fn discover_default_dag(workspace_root: &Path) -> Result<Option<TicketDag>, CliError> {
    let candidates = [
        workspace_root.join(".prism").join("tickets-dag.json"),
        workspace_root.join("tickets-dag.json"),
    ];
    for candidate in candidates {
        if candidate.is_file() {
            let dag = TicketDag::load_from_file(&candidate)?;
            dag.validate()?;
            return Ok(Some(dag));
        }
    }
    Ok(None)
}

fn resolve_path(cwd: &Path, raw: &str) -> PathBuf {
    let p = PathBuf::from(raw);
    if p.is_absolute() {
        p
    } else {
        cwd.join(p)
    }
}

fn format_validation_errors(errors: &[ConfigValidationError]) -> String {
    errors
        .iter()
        .map(|e| format!("  - {e}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// `prism budget show | estimate | set | approve | raise | request | decline`: the run's spending
/// cap. Only the person-run commands (`set`, `approve`, `raise`) change `max_run_usd`; `request`
/// (for agents) files a request that waits for an `approve`.
fn cmd_budget(args: &[&str], cwd: &Path) -> Result<String, CliError> {
    let usage = |m: &str| CliError::Usage(m.to_string());
    let mut rest: Vec<&str> = Vec::new();
    let mut workspace: Option<&str> = None;
    let mut reason: Option<&str> = None;
    let mut by: Option<&str> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i] {
            flag @ ("--workspace" | "--reason" | "--by") => {
                let Some(&value) = args.get(i + 1) else {
                    return Err(CliError::Usage(format!(
                        "missing value for `{flag}` in `prism budget`"
                    )));
                };
                match flag {
                    "--workspace" => workspace = Some(value),
                    "--reason" => reason = Some(value),
                    _ => by = Some(value),
                }
                i += 2;
            }
            other => {
                rest.push(other);
                i += 1;
            }
        }
    }
    let root = board_workspace_root(cwd, workspace);
    let money = |v: f64| {
        if v == -1.0 {
            "unlimited".to_string()
        } else {
            format!("${v:.2}")
        }
    };
    let to_cli = CliError::RunControl;
    match rest.as_slice() {
        ["off"] => {
            crate::budget::set_enabled(&root, false).map_err(to_cli)?;
            Ok("Cost tracking and limits are off: no spending cap is enforced, no cost estimates or budget requests are made, and no prices are fetched. What the agents report is still recorded; `prism budget on` shows it again.\n".to_string())
        }
        ["on"] => {
            crate::budget::set_enabled(&root, true).map_err(to_cli)?;
            Ok("Cost tracking and limits are on.\n".to_string())
        }
        ["show"] | [] => {
            let v = crate::budget::view(&root);
            let mut out = String::new();
            let _ = writeln!(out, "PRISM Budget");
            if !v.enabled {
                let _ = writeln!(
                    out,
                    "  Cost tracking and limits: off (`prism budget on` turns them on; spend is still recorded)"
                );
                return Ok(out);
            }
            let cap_text = match v.mode.as_str() {
                "capped" => format!("{} (`[runner] max_run_usd`)", money(v.cap_usd.unwrap_or(0.0))),
                "unlimited" => "unlimited (-1)".to_string(),
                _ => "not set (no cap)".to_string(),
            };
            let _ = writeln!(out, "  Cap: {cap_text}");
            if let Some(problem) = &v.problem {
                let _ = writeln!(out, "  Problem: {problem}");
            }
            if let Some(o) = v.run_override_usd {
                let _ = writeln!(out, "  This run only (`--max-usd`): {}", money(o));
            }
            let _ = writeln!(out, "  Spent: ${:.2}", v.spent_usd);
            if let Some(p) = &v.proposal {
                let _ = writeln!(
                    out,
                    "  Proposed by the planner: ${:.2} (range ${:.2} to ${:.2}, confidence {:.0}%): {}",
                    p.proposed_usd,
                    p.low_usd,
                    p.high_usd,
                    p.confidence * 100.0,
                    p.rationale
                );
                let _ = writeln!(out, "    `prism budget approve` applies it.");
            }
            for r in &v.requests {
                let _ = writeln!(
                    out,
                    "  Request {}: {} asks for {} ({}). `prism budget approve {}` or `prism budget decline {}`.",
                    r.id,
                    r.requested_by,
                    money(r.proposed_usd),
                    r.reason,
                    r.id,
                    r.id
                );
            }
            if v.paused_at_cap {
                let _ = writeln!(
                    out,
                    "  The run is paused at the cap: `prism budget raise` sets {}, then `prism resume`.",
                    money(v.raise_to_usd)
                );
            }
            Ok(out)
        }
        ["estimate"] if !crate::budget::budget_enabled(&root) => {
            Err(CliError::RunControl(crate::budget::OFF_MESSAGE.to_string()))
        }
        ["estimate"] => {
            let dag_path = crate::runner::default_dag_path(&root);
            let dag = TicketDag::load_from_file(&dag_path)
                .map_err(|e| CliError::RunControl(format!("{}: {e}", dag_path.display())))?;
            let defaults = crate::budget::Defaults::load(&root);
            let cfg = PrismConfig::load_from_file(root.join("prism.config.toml")).ok();
            let prices = cfg.as_ref().map(|c| {
                crate::pricing::PriceBook::load(
                    &root,
                    c,
                    crate::pricing::Refresh::IfStale,
                    &crate::pricing::Env::for_user(),
                )
            });
            let e = crate::budget::baseline_estimate_priced(
                &root,
                &dag,
                &defaults,
                None,
                cfg.as_ref(),
                prices.as_ref(),
            );
            let mut out = String::new();
            let _ = writeln!(out, "{}", estimate_text(&e));
            Ok(out)
        }
        ["set", value] => {
            let v = crate::budget::parse_cap(value).map_err(CliError::Usage)?;
            crate::budget::set_cap(&root, v).map_err(to_cli)?;
            Ok(format!("Spending cap set to {}.\n", money(v)))
        }
        ["approve"] => {
            let v = crate::budget::approve_proposal(&root, None).map_err(to_cli)?;
            Ok(format!("Proposed spending cap approved: {}.\n", money(v)))
        }
        ["approve", id] if id.to_ascii_uppercase().starts_with("BR-") => {
            let v = crate::budget::approve_request(&root, id, None).map_err(to_cli)?;
            Ok(format!("Request {id} approved: spending cap {}.\n", money(v)))
        }
        ["approve", id, amount] if id.to_ascii_uppercase().starts_with("BR-") => {
            let amount = crate::budget::parse_cap(amount).map_err(CliError::Usage)?;
            let v = crate::budget::approve_request(&root, id, Some(amount)).map_err(to_cli)?;
            Ok(format!("Request {id} approved: spending cap {}.\n", money(v)))
        }
        ["approve", amount] => {
            let amount = crate::budget::parse_cap(amount).map_err(CliError::Usage)?;
            let v = crate::budget::approve_proposal(&root, Some(amount)).map_err(to_cli)?;
            Ok(format!("Spending cap approved: {}.\n", money(v)))
        }
        ["decline", id] => {
            crate::budget::decline_request(&root, id).map_err(to_cli)?;
            Ok(format!("Request {id} declined; the cap is unchanged.\n"))
        }
        ["raise"] => {
            let v = crate::budget::raise_cap(&root).map_err(to_cli)?;
            Ok(format!(
                "Spending cap raised to {}. `prism resume` continues the run.\n",
                money(v)
            ))
        }
        ["request", amount] => {
            let amount = crate::budget::parse_cap(amount).map_err(CliError::Usage)?;
            let reason = reason.ok_or_else(|| usage("missing `--reason <text>` for `prism budget request`"))?;
            let r = crate::budget::file_request(&root, amount, reason, by.unwrap_or("agent"))
                .map_err(to_cli)?;
            Ok(format!(
                "Budget request {} filed for {}. Nothing changed: a person approves it (`prism budget approve {}`).\n",
                r.id,
                money(amount),
                r.id
            ))
        }
        _ => Err(usage(
            "unknown `prism budget` command; expected `show`, `estimate`, `off`, `on`, `set <usd|-1|unlimited>`, `approve [<request_id>] [<usd>]`, `decline <request_id>`, `raise` or `request <usd|-1> --reason <text>`",
        )),
    }
}

/// `prism pricing show [<model>] | refresh | source <...>`: where model prices come from.
fn cmd_pricing(args: &[&str], cwd: &Path) -> Result<String, CliError> {
    use crate::pricing::{Env, PriceBook, Refresh};
    let mut rest: Vec<&str> = Vec::new();
    let mut workspace: Option<&str> = None;
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--workspace" {
            let Some(&value) = args.get(i + 1) else {
                return Err(CliError::Usage(
                    "missing value for `--workspace` in `prism pricing`".to_string(),
                ));
            };
            workspace = Some(value);
            i += 2;
        } else {
            rest.push(args[i]);
            i += 1;
        }
    }
    let root = board_workspace_root(cwd, workspace);
    let to_cli = CliError::RunControl;
    let load_cfg = || {
        PrismConfig::load_from_file(root.join("prism.config.toml"))
            .map_err(|e| CliError::RunControl(e.to_string()))
    };
    match rest.as_slice() {
        ["show"] | [] => {
            let cfg = load_cfg()?;
            let book = PriceBook::load(&root, &cfg, Refresh::IfStale, &Env::for_user());
            Ok(crate::pricing::view_text(&book.view(&cfg)))
        }
        ["show", model] => {
            let cfg = load_cfg()?;
            if !cfg.budget_enabled() {
                return Err(to_cli(crate::budget::OFF_MESSAGE.to_string()));
            }
            let book = PriceBook::load(&root, &cfg, Refresh::IfStale, &Env::for_user());
            let (harness, id) = crate::config::split_harness_model(model);
            let harness = harness.unwrap_or_else(|| cfg.harness.active.clone());
            let id = cfg.resolve_model_alias(id);
            let mut out = String::new();
            match book.lookup(&harness, &id) {
                Some(l) => {
                    let _ = writeln!(
                        out,
                        "{harness}:{id} -> {}/{}{}: {}",
                        l.provider,
                        l.model,
                        if l.origin == crate::pricing::Origin::Override {
                            " (override)"
                        } else {
                            ""
                        },
                        crate::pricing::price_text(&l.price)
                    );
                }
                None => {
                    let _ = writeln!(
                        out,
                        "{harness}:{id}: no price (unknown or local model; add one to {})",
                        crate::pricing::OVERRIDES_REL
                    );
                }
            }
            if let Some(n) = &book.status.note {
                let _ = writeln!(out, "Note: {n}");
            }
            Ok(out)
        }
        ["refresh"] => {
            let cfg = load_cfg()?;
            if !cfg.budget_enabled() {
                return Err(to_cli(crate::budget::OFF_MESSAGE.to_string()));
            }
            let book = PriceBook::load(&root, &cfg, Refresh::Force, &Env::for_user());
            let text = crate::pricing::view_text(&book.view(&cfg));
            let needs_table = !matches!(
                cfg.pricing_config().source,
                crate::config::PricingSource::File | crate::config::PricingSource::None
            );
            if needs_table && book.status.note.is_some() && !book.status.loaded {
                return Err(to_cli(text));
            }
            Ok(text)
        }
        ["source", source, tail @ ..] => {
            let parsed = crate::config::PricingSource::parse(source).ok_or_else(|| {
                CliError::Usage(format!(
                    "unknown price source '{source}': use models.dev, aws, url <url>, file or none"
                ))
            })?;
            let url = tail.first().copied();
            crate::pricing::set_source(&root, parsed, url).map_err(CliError::Usage)?;
            Ok(format!(
                "Price source set to {}{}. `prism pricing refresh` fetches the prices now.\n",
                parsed.as_str(),
                match (parsed, url) {
                    (crate::config::PricingSource::Url, Some(u)) => format!(" ({u})"),
                    _ => String::new(),
                }
            ))
        }
        _ => Err(CliError::Usage(
            "unknown `prism pricing` command; expected `show [<model>]`, `refresh` or `source <models.dev|aws|url <url>|file|none>`"
                .to_string(),
        )),
    }
}

/// The estimate as the CLI prints it (`prism budget estimate`, `prism plan generate`).
pub fn estimate_text(e: &crate::budget::BaselineEstimate) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "Estimated cost: ${:.2} (range ${:.2} to ${:.2}, confidence {:.0}%, priced from {})",
        e.total_usd,
        e.low_usd,
        e.high_usd,
        e.confidence * 100.0,
        if e.source == "history" {
            format!("{} finished slices of this workspace", e.history_tickets)
        } else {
            "the built-in averages".to_string()
        }
    );
    if let Some(b) = &e.price_basis {
        let _ = writeln!(out, "  Real model prices used: {b}");
    }
    for l in &e.lines {
        let _ = writeln!(
            out,
            "  {}: {} x ${:.2} = ${:.2}",
            l.label(),
            l.count,
            l.each_usd,
            l.usd
        );
    }
    let _ = write!(out, "  A cap with headroom would be ${:.2}", e.proposed_usd);
    out
}

/// Tickets carrying a promotion to a stronger model (`prism status`).
/// `prism status <ticket>`: every run of the ticket's steps, with the file of its full output.
fn write_run_lines(out: &mut String, ticket: &str, run_state: Option<&crate::runner::RunState>) {
    let runs = run_state
        .and_then(|rs| rs.tickets.get(ticket))
        .map(|t| t.runs.as_slice())
        .unwrap_or_default();
    if runs.is_empty() {
        let _ = writeln!(out, "Runs of {ticket}: (none yet)");
        return;
    }
    let _ = writeln!(out, "Runs of {ticket}:");
    for run in runs {
        let mut result = run.result.clone();
        if run.failed && result != "failed" {
            result.push_str(", failed");
        }
        if !run.command.is_empty() {
            result.push_str(&format!(": `{}`", run.command));
        }
        if let Some(code) = run.exit_code.filter(|c| *c != 0) {
            result.push_str(&format!(" (exit {code})"));
        }
        let _ = writeln!(
            out,
            "  - {} round {} on {}: {result}; log: {}",
            run.state_id,
            run.round,
            run.model,
            run.log.as_deref().unwrap_or("(none saved)")
        );
    }
}

fn write_promotion_lines(out: &mut String, run_state: &crate::runner::RunState) {
    let mut promoted: Vec<&crate::runner::TicketRunState> = run_state
        .tickets
        .values()
        .filter(|t| t.promotion.is_some())
        .collect();
    if promoted.is_empty() {
        return;
    }
    promoted.sort_by(|a, b| a.ticket_id.cmp(&b.ticket_id));
    let _ = writeln!(out, "Promoted to a stronger model:");
    for ticket in promoted {
        if let Some(p) = &ticket.promotion {
            let _ = writeln!(
                out,
                "  - {}: {} -> {} ({}: {})",
                ticket.ticket_id,
                p.from_pair.label(),
                p.to_pair.label(),
                p.trigger,
                p.evidence
            );
        }
    }
}
