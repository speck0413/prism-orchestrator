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
  prism status [--config <path>] [--dag <path>]
  prism worktree prepare <ticket_id> [--config <path>]
  prism worktree clean <ticket_id> [--config <path>]
  prism run [--dag <path>] [--config <path>] [--max-parallel <n>]
  prism review generate <milestone_id> [--dag <path>] [--config <path>] [--manifest <path>] [--workspace <path>]
  prism models list [--refresh] [--config <path>]
  prism models check <model_or_alias> [--config <path>]
  prism usage [--config <path>]
  prism doctor [--workspace <path>]
  prism prompts list | diff <file> | restore <file>|--all [--workspace <path>]
  prism board show [<subject>] [--limit <n>] [--workspace <path>]
  prism board comment <subject> <text> [--workspace <path>]
  prism ticket submit <ticket_id> --summary <text> [--workspace <path>]
  prism ticket assign <ticket_id> (--model <[harness:]model_or_alias> | --human) [--workspace <path>]
  prism ticket approve <ticket_id> [--note <text>] [--workspace <path>]
  prism ticket reject <ticket_id> --note <text> [--workspace <path>]
  prism plan generate --name <n> --user <text> --workflows <text> --constraints <text>
                      [--discovery <text>] [--workspace <path>] [--dry-run] [--resume] [--config <template>]
                      [--harness <h>] [--planning-model <m>] [--execution-model <m>]
                      [--test-strategy e2e_only|tdd] [--permission-mode bypassPermissions|acceptEdits]
                      [--max-parallel <n>]
  prism --help | -h

Commands:
  init                           Validate prism.config.toml and .prism/agents/*.md
  dag validate <file>            Validate a tickets-dag.json file and print parallel waves
  status                         Show active Planning/Implementation state, ready tickets, and context limits
  worktree prepare <ticket_id>   Create an isolated git worktree and branch for a ticket
  worktree clean <ticket_id>     Remove a ticket's isolated git worktree and branch
  run                            Execute ready DAG waves in parallel isolated worktrees with crash recovery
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
  doctor                         Check that the tools this project's plan needs are installed
  prompts list|diff|restore      Show which prompt and agent files differ from the factory defaults,
                                 what changed, or put a file back (nothing else ever overwrites an edit)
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
    #[error("plan generation failed: {0}")]
    Plan(#[from] crate::plan_gen::PlanGenError),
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
        ["prompts", rest @ ..] => cmd_prompts(rest, cwd),
        ["board", "show", rest @ ..] => cmd_board_show(rest, cwd),
        ["board", "comment", rest @ ..] => cmd_board_comment(rest, cwd),
        ["ticket", "submit", rest @ ..] => cmd_ticket_submit(rest, cwd),
        ["ticket", "assign", rest @ ..] => cmd_ticket_assign(rest, cwd),
        ["ticket", "approve", rest @ ..] => cmd_ticket_gate(rest, cwd, true),
        ["ticket", "reject", rest @ ..] => cmd_ticket_gate(rest, cwd, false),
        ["plan", "generate", rest @ ..] => cmd_plan_generate(rest, cwd),
        ["plan", ..] => Err(CliError::Usage(
            "unknown `prism plan` subcommand; expected `prism plan generate ...`".into(),
        )),
        ["ticket", ..] => Err(CliError::Usage(
            "unknown `ticket` subcommand; expected `prism ticket submit <ticket_id> --summary <text>`, `prism ticket assign <ticket_id> (--model <[harness:]model_or_alias> | --human)`, `prism ticket approve <ticket_id> [--note <text>]` or `prism ticket reject <ticket_id> --note <text>`"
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
    let populated = crate::prompts::ensure_files(workspace_root);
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

fn cmd_status(args: &[&str], cwd: &Path) -> Result<String, CliError> {
    let mut config_arg: Option<&str> = None;
    let mut dag_arg: Option<&str> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i] {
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
            unexpected => {
                return Err(CliError::Usage(format!(
                    "unexpected argument '{unexpected}' for `prism status`; expected `prism status [--config <path>] [--dag <path>]`"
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
        if let Ok(idx) = implementation_sm.index_of(&active.implementation_state) {
            implementation_sm.current_index = idx;
        }
        Some(active.id.as_str())
    });

    let mut out = String::new();
    let _ = writeln!(out, "PRISM Status");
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

    match &loaded_dag {
        Some(dag) => {
            let ready = dag.ready_tickets();
            if ready.is_empty() {
                let _ = writeln!(out, "Ready tickets (0): (none)");
            } else {
                let _ = writeln!(out, "Ready tickets ({}):", ready.len());
                for ticket in ready {
                    let _ = writeln!(
                        out,
                        "  - {}: {} [model: {}, state: {}]",
                        ticket.id,
                        ticket.title,
                        ticket.model_assignment.model,
                        ticket.implementation_state
                    );
                }
            }
        }
        None => {
            let _ = writeln!(out, "Ready tickets: (none — no ticket DAG found)");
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
    let info = mgr.prepare(ticket_id)?;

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
                return Err(CliError::Usage(format!(
                    "unexpected argument '{unexpected}' for `prism run`; expected `prism run [--dag <path>] [--config <path>] [--max-parallel <n>]`"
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
    let registry = crate::agents::CliHarnessRegistry::from_prism_config(&config, prism_bin);
    let command_runner = ShellCommandRunner;

    let options = RunnerOptions {
        dag_path: dag_arg.map(|p| resolve_path(cwd, p)),
        config_path: Some(config_path.clone()),
        max_parallel,
        pause_flag: None,
    };

    let state = crate::runner::run_orchestrator_with_registry(
        workspace_root,
        &options,
        &registry,
        &command_runner,
    )?;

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
        .filter(|t| t.status == TicketStatus::AwaitingHuman && t.awaiting_approval.is_none())
        .map(|t| t.ticket_id.as_str())
        .collect();
    awaiting.sort_unstable();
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

/// `prism doctor`: are the tools this project's plan needs installed?
fn cmd_doctor(args: &[&str], cwd: &Path) -> Result<String, CliError> {
    let (root, rest) = workspace_arg(args, cwd);
    if !rest.is_empty() {
        return Err(CliError::Usage(
            "invalid arguments for `prism doctor`; expected `prism doctor [--workspace <path>]`"
                .into(),
        ));
    }
    let statuses = crate::runner::doctor(&root)?;
    let mut out = String::new();
    if statuses.is_empty() {
        let _ = writeln!(out, "This project's plan names no prerequisites.");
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
    Ok(out)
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
                    file.status, file.path, file.purpose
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
}

fn parse_plan_args(args: &[&str]) -> Result<PlanArgs, CliError> {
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
        let value = args.get(i + 1).copied().ok_or_else(|| {
            CliError::Usage(format!(
                "missing value for `{flag}` in `prism plan generate`"
            ))
        })?;
        match flag {
            "--name" => parsed.request.project_name = value.to_string(),
            "--user" => parsed.request.target_user = value.to_string(),
            "--workflows" => parsed.request.core_workflows = value.to_string(),
            "--constraints" => parsed.request.constraints = value.to_string(),
            "--discovery" => parsed.request.discovery_summary = Some(value.to_string()),
            "--workspace" => parsed.workspace = Some(value.to_string()),
            "--config" => parsed.config = Some(value.to_string()),
            "--harness" => parsed.harness = Some(value.to_string()),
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
                "bypassPermissions" | "acceptEdits" => {
                    parsed.permission_mode = Some(value.to_string())
                }
                other => {
                    return Err(CliError::Usage(format!(
                        "invalid `--permission-mode` value '{other}'; expected bypassPermissions or acceptEdits"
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
    let parsed = parse_plan_args(args)?;
    let (workspace, config) = plan_workspace_and_config(&parsed, cwd)?;
    let prism_bin = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("prism"));
    // Plan generation runs as role `planner`: `[roles.planner]` may name another harness.
    let planner = crate::runner::planner_agent(&config);
    let registry = crate::agents::CliHarnessRegistry::from_prism_config(&config, prism_bin);
    // An explicit `--harness` wins over the role table.
    let harness = match parsed.harness.as_deref() {
        Some(_) => config.harness.active.clone(),
        None => planner.pair.harness.clone(),
    };
    let adapter = registry.cli_adapter(&harness)?;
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
    let parsed = parse_plan_args(args)?;
    let (workspace, config) = plan_workspace_and_config(&parsed, cwd)?;
    plan_generate_and_write(&parsed, &workspace, config, adapter, None)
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

    let scratch = ScratchDir::create().map_err(|source| crate::plan_gen::PlanGenError::Io {
        context: "failed to create a scratch directory for the planner".into(),
        source,
    })?;
    // Prompts are read from the workspace's own files. A dry run of a workspace that has none
    // writes nothing there: its templates are populated in the scratch directory instead.
    let has_own_prompts = workspace.join(crate::prompts::PROMPTS_REL_DIR).is_dir()
        || workspace.join(crate::prompts::AGENTS_REL_DIR).is_dir();
    let prompt_root: &Path = if parsed.dry_run && !has_own_prompts {
        scratch.path()
    } else {
        workspace
    };
    // Stage results are kept in the workspace so a failed capability area does not lose the
    // plan (`--resume` continues from them).
    let stage_dir = workspace.join(crate::plan_gen::PLAN_STAGE_REL_DIR);
    let keep_stages = !parsed.dry_run || parsed.resume;
    let plan = crate::plan_gen::generate_plan_with(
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
    drop(scratch);

    let (planning_model, execution_model) = resolve_plan_models(&config, &parsed.request);
    let run_without_asking = match parsed.permission_mode.as_deref() {
        Some(mode) => mode == PERMISSION_MODE_UNATTENDED,
        None => {
            config.harness.claude_permission_mode.as_deref() == Some(PERMISSION_MODE_UNATTENDED)
        }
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

    let mut out = String::new();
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
        "  Test strategy: {}; agent permission mode: {}",
        config.planning.test_strategy,
        config
            .harness
            .claude_permission_mode
            .as_deref()
            .unwrap_or("acceptEdits")
    );
    if !run_without_asking {
        let _ = writeln!(
            out,
            "  Note: with `acceptEdits` agents cannot run tests unattended; pass `--permission-mode bypassPermissions` only where that is acceptable."
        );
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
        let first_state = config
            .state_machines
            .implementation
            .states
            .first()
            .map(|s| s.id.clone())
            .unwrap_or_default();
        let mut dag = plan.dag.clone();
        for ticket in &mut dag.tickets {
            ticket.implementation_state = first_state.clone();
        }
        let _ = writeln!(out, "\nDry run: nothing was written.");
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

    std::fs::create_dir_all(workspace).map_err(|source| crate::plan_gen::PlanGenError::Io {
        context: format!("failed to create {}", workspace.display()),
        source,
    })?;
    write_project_workspace(
        workspace,
        &config,
        &ProjectFiles {
            spec_markdown: &plan.prd_markdown,
            dag: &plan.dag,
            launch_config: plan.launch_config.as_ref(),
            planning_calls: &plan.planning_calls,
            agent_template_root: None,
        },
    )?;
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
    let common_dir = std::process::Command::new("git")
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .current_dir(cwd)
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| PathBuf::from(String::from_utf8_lossy(&out.stdout).trim()));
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
