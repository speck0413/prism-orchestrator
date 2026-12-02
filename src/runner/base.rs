//! Base broken versus slice broken.
//!
//! When a required command or the merge gate fails for a ticket, PRISM re-runs that same command
//! once on a clean checkout of the integration branch HEAD. If it fails there too, the failure is
//! not the ticket's: it does not count against it, the ticket waits for the integration branch to
//! be fixed, and ONE planner subject `base:<command>` is raised for all waiting tickets. The
//! waiting tickets are requeued when a later merge makes the command pass on the integration
//! branch. The result is cached per (command, integration HEAD, setup commands).
//!
//! A failure is the machine's, and classified as environment without asking a model, when it
//! reproduces on the clean checkout or its output carries a host-failure signature (a file-watch
//! limit, a crashed GPU process; `host_error:` lines of `shared/deviation-markers.md`). Both go
//! to the one environment path of [`super::human`]: at most one planner pass (reproduced
//! failures only; it may add setup commands or hand over to a person), then a person.

use super::*;

/// What is known about one command that fails on the integration branch.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BaseBroken {
    /// The shell command (without any timeout prefix).
    pub command: String,
    /// The command as configured (with its timeout prefix, if any), used to re-run it.
    pub entry: String,
    /// Integration HEAD the command was last checked at.
    pub head_sha: String,
    /// Tail of the command's output on the integration branch.
    pub base_output: String,
    /// Tail of the command's output in the first ticket that hit it.
    pub ticket_output: String,
    /// Tickets waiting for the integration branch to be fixed.
    pub tickets: Vec<String>,
    /// The planner already acted on this subject (it created fix tickets or asked a human).
    #[serde(default)]
    pub handled: bool,
    /// Tickets the planner created to fix the base: they are never parked for it themselves.
    #[serde(default)]
    pub fix_tickets: Vec<String>,
    #[serde(default)]
    pub since_epoch_secs: u64,
    /// False when the command passed on the clean checkout but its output carries a host-failure
    /// signature (`signature`): the machine is at fault even though the failure did not
    /// reproduce this time. Such a record is never released by a re-check; a person answers it.
    #[serde(default = "yes")]
    pub reproduced: bool,
    /// The host-failure signature found in the failing output, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<String>,
    /// The planner added setup commands for this record; when the command still fails on the
    /// integration branch afterwards the cause goes to a person at once.
    #[serde(default)]
    pub setup_fix_applied: bool,
}

fn yes() -> bool {
    true
}

/// The planner subject key of a broken base command: `base:<command>`.
pub fn base_subject(command: &str) -> String {
    format!("base:{command}")
}

#[derive(Clone)]
struct Cached {
    log: CommandExecutionLog,
}

type CacheKey = (PathBuf, String, String);

static CACHE: Mutex<Option<HashMap<CacheKey, Cached>>> = Mutex::new(None);
/// One base check at a time: tickets that fail together share a single run.
static CHECK_LOCK: Mutex<()> = Mutex::new(());

pub(super) enum BaseOutcome {
    Passes {
        head: String,
    },
    Fails {
        head: String,
        log: CommandExecutionLog,
    },
    /// The check could not be made (no checkout, setup failed, shutting down).
    Unknown,
}

fn integration_head(workspace_root: &Path) -> Option<String> {
    run_git_in(workspace_root, &["rev-parse", "HEAD"])
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Run `entry` once on a clean checkout of the integration HEAD (cached per command and HEAD).
/// The run takes a heavy-command slot. `quiet` waits for a moment when nothing else heavy runs,
/// keeps the others out meanwhile and ignores the cache: the answer to "is it really broken" for
/// a failure that looks like a timeout.
pub(super) fn run_on_base<C: CommandRunner + ?Sized>(
    workspace_root: &Path,
    dag_path: &Path,
    worktree_mgr: &WorktreeManager,
    command_runner: &C,
    state_lock: &Mutex<(RunState, TicketDag)>,
    entry: &str,
    quiet: bool,
) -> BaseOutcome {
    let Some(head) = integration_head(workspace_root) else {
        return BaseOutcome::Unknown;
    };
    let setup_now = lock_state(state_lock).1.setup_commands.clone();
    let key: CacheKey = (
        workspace_root.to_path_buf(),
        entry.trim().to_string(),
        format!("{head}|{}", setup_now.join("\n")),
    );
    let _one_at_a_time = CHECK_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let cached = if quiet {
        None
    } else {
        CACHE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_or_insert_with(HashMap::new)
            .get(&key)
            .cloned()
    };
    let log = match cached {
        Some(hit) => hit.log,
        None => {
            let short: String = head.chars().take(12).collect();
            let Ok(checkout) = prepare_detached_checkout(
                workspace_root,
                worktree_mgr,
                dag_path,
                "basecheck",
                &short,
                &head,
            ) else {
                return BaseOutcome::Unknown;
            };
            let _guard = MilestoneCheckoutGuard {
                workspace_root,
                checkout: checkout.clone(),
            };
            let setup = lock_state(state_lock).1.setup_commands.clone();
            if run_setup_commands(command_runner, &setup, &checkout, None).is_err() {
                return BaseOutcome::Unknown;
            }
            let heavy = crate::heavy::global();
            let permit = if quiet {
                heavy.acquire_quiet(&shutdown_requested, &mut || {})
            } else {
                heavy.acquire(&shutdown_requested, &mut || {})
            };
            let Some(_permit) = permit else {
                return BaseOutcome::Unknown;
            };
            let log = run_entry(command_runner, entry, &checkout);
            drop(_permit);
            if shutdown_requested() {
                return BaseOutcome::Unknown;
            }
            CACHE
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get_or_insert_with(HashMap::new)
                .insert(key, Cached { log: log.clone() });
            log
        }
    };
    if log.success {
        BaseOutcome::Passes { head }
    } else {
        BaseOutcome::Fails { head, log }
    }
}

fn output_tail(log: &CommandExecutionLog) -> String {
    tail_output(&format!("{}\n{}", log.stdout, log.stderr), 1500)
}

/// A required command or the merge gate failed for `ts`: when the same command also fails on the
/// integration branch, park the ticket (no failure counted against it) and raise the one planner
/// subject for it. Returns whether the ticket was parked.
#[allow(clippy::too_many_arguments)]
pub(super) fn park_if_base_broken<C: CommandRunner + ?Sized>(
    workspace_root: &Path,
    dag_path: &Path,
    worktree_mgr: &WorktreeManager,
    command_runner: &C,
    state_lock: &Mutex<(RunState, TicketDag)>,
    ts: &mut TicketRunState,
    candidates: &[String],
    failing: &CommandExecutionLog,
) -> Result<bool, RunnerError> {
    let plain = failing.command.clone();
    if retry_after_setup_fix(workspace_root, dag_path, state_lock, ts, &plain)? {
        return Ok(true);
    }
    let entry = candidates
        .iter()
        .find(|c| crate::cmdspec::command_of(c).trim() == plain.trim())
        .cloned()
        .unwrap_or_else(|| plain.clone());
    {
        let guard = lock_state(state_lock);
        // The planner's fix tickets are expected to fail it until they fix it.
        if guard
            .0
            .base_broken
            .get(&plain)
            .is_some_and(|b| b.fix_tickets.contains(&ts.ticket_id))
        {
            return Ok(false);
        }
    }
    // A failure that looks like a timeout is what a loaded machine produces: the base is
    // checked at a quiet moment (nothing else heavy running), never under the load that caused it.
    let markers = crate::screening::Markers::load(workspace_root);
    let own_output = format!("{}\n{}", failing.stdout, failing.stderr);
    let own_timeout = markers.find_timeout(&own_output).is_some();
    let mut quiet_ran = own_timeout;
    let mut outcome = run_on_base(
        workspace_root,
        dag_path,
        worktree_mgr,
        command_runner,
        state_lock,
        &entry,
        own_timeout,
    );
    if !quiet_ran {
        if let BaseOutcome::Fails { log, .. } = &outcome {
            if markers
                .find_timeout(&format!("{}\n{}", log.stdout, log.stderr))
                .is_some()
            {
                quiet_ran = true;
                outcome = run_on_base(
                    workspace_root,
                    dag_path,
                    worktree_mgr,
                    command_runner,
                    state_lock,
                    &entry,
                    true,
                );
            }
        }
    }
    // The planner may have added its setup commands while the base was being checked: this
    // ticket's worktree lacks them, so its failure (and a check that passed with them) is stale.
    if retry_after_setup_fix(workspace_root, dag_path, state_lock, ts, &plain)? {
        return Ok(true);
    }
    // The machine's own failure: the output says so even when the clean checkout passed. The
    // owner-only causes (disk, display) win over the ones the project can fix, and the first
    // fixable phrase of the marker file names the cause (real causes are listed before symptoms).
    let output = own_output;
    let fatal = markers.find_host_fatal(&output);
    let signature = fatal.clone().or_else(|| markers.find_host_error(&output));
    let is_fatal = fatal.is_some();
    // The base passes when nothing else is running, so the ticket's timeout was the load's:
    // it runs once more at a quiet moment, with no count against it.
    if quiet_ran
        && own_timeout
        && signature.is_none()
        && matches!(outcome, BaseOutcome::Passes { .. })
        && ts.quiet_retry.as_deref() != Some(plain.as_str())
    {
        ts.quiet_retry = Some(plain.clone());
        crate::heavy::global().request_quiet(&ts.ticket_id, &plain);
        ts.waiting_for_base = None;
        ts.escalation = None;
        ts.status = TicketStatus::InProgress;
        let message = rec(
            workspace_root,
            "quiet_timeout_retry",
            &[("ticket", ts.ticket_id.clone()), ("command", plain.clone())],
        );
        post_board(
            workspace_root,
            BoardEntry::new(
                ts.ticket_id.clone(),
                BoardKind::Comment,
                ORCHESTRATOR_ROLE,
                message.clone(),
            )
            .meta("outcome", "quiet_timeout_retry"),
        );
        let event = info_event(Some(&ts.ticket_id), "quiet_timeout_retry", message);
        persist_ticket_update(workspace_root, dag_path, state_lock, ts, Some(event))?;
        return Ok(true);
    }
    let (head, base_log, reproduced) = match outcome {
        BaseOutcome::Fails { head, log } => (head, Some(log), true),
        BaseOutcome::Passes { head } if signature.is_some() => (head, None, false),
        BaseOutcome::Unknown if signature.is_some() => (
            integration_head(workspace_root).unwrap_or_default(),
            None,
            false,
        ),
        _ => return Ok(false),
    };
    // A fault of the host that did not reproduce on a clean checkout is retried once, as it is:
    // only a repeat of the same fault counts.
    if !reproduced && !is_fatal && ts.host_retry != signature {
        ts.host_retry = signature.clone();
        ts.waiting_for_base = None;
        ts.escalation = None;
        ts.status = TicketStatus::InProgress;
        let message = rec(
            workspace_root,
            "host_fault_retry",
            &[
                ("ticket", ts.ticket_id.clone()),
                ("command", plain.clone()),
                ("marker", signature.clone().unwrap_or_default()),
            ],
        );
        post_board(
            workspace_root,
            BoardEntry::new(
                ts.ticket_id.clone(),
                BoardKind::Comment,
                ORCHESTRATOR_ROLE,
                message.clone(),
            )
            .meta("outcome", "host_fault_retry"),
        );
        let event = info_event(Some(&ts.ticket_id), "host_fault_retry", message);
        persist_ticket_update(workspace_root, dag_path, state_lock, ts, Some(event))?;
        return Ok(true);
    }
    // The same host failure under another command is the same cause: one record, one request.
    let key = if reproduced {
        plain.clone()
    } else {
        let guard = lock_state(state_lock);
        guard
            .0
            .base_broken
            .values()
            .find(|b| !b.reproduced && b.signature == signature)
            .map(|b| b.command.clone())
            .unwrap_or_else(|| plain.clone())
    };
    // The planner may have added its setup commands while the base was being checked: this
    // ticket's worktree lacks them, so its failure (and the check made before them) is stale.
    if retry_after_setup_fix(workspace_root, dag_path, state_lock, ts, &plain)? {
        return Ok(true);
    }
    let subject = base_subject(&key);
    let (first, tickets) = {
        let mut guard = lock_state(state_lock);
        let first = !guard.0.base_broken.contains_key(&key);
        let record = guard
            .0
            .base_broken
            .entry(key.clone())
            .or_insert_with(|| BaseBroken {
                command: key.clone(),
                entry: entry.clone(),
                since_epoch_secs: now_epoch_secs(),
                ticket_output: output_tail(failing),
                reproduced,
                signature: signature.clone(),
                // Only the machine owner can fix an owner-only fault: no planner pass.
                handled: is_fatal,
                ..BaseBroken::default()
            });
        record.head_sha = head.clone();
        if let Some(log) = &base_log {
            record.base_output = output_tail(log);
        }
        if !record.tickets.contains(&ts.ticket_id) {
            record.tickets.push(ts.ticket_id.clone());
        }
        (first, record.tickets.clone())
    };
    if first && is_fatal {
        let mut guard = lock_state(state_lock);
        let reason = rec(
            workspace_root,
            "needs_human_host_error",
            &[("marker", signature.clone().unwrap_or_default())],
        );
        mark_needs_human(
            workspace_root,
            &mut guard.0,
            &PlanSubject::Base(key.clone()),
            ORCHESTRATOR_ROLE,
            &reason,
        )?;
    }
    ts.waiting_for_base = Some(key.clone());
    ts.escalation = None;
    ts.status = TicketStatus::InProgress;
    let message = rec(
        workspace_root,
        "base_broken_ticket",
        &[
            ("ticket", ts.ticket_id.clone()),
            ("command", key.clone()),
            ("subject", subject.clone()),
        ],
    );
    post_board(
        workspace_root,
        BoardEntry::new(
            ts.ticket_id.clone(),
            BoardKind::Comment,
            ORCHESTRATOR_ROLE,
            message.clone(),
        )
        .meta("outcome", "base_broken")
        .meta("command", key.clone()),
    );
    if first {
        post_board(
            workspace_root,
            BoardEntry::new(
                subject.clone(),
                BoardKind::Comment,
                ORCHESTRATOR_ROLE,
                rec(
                    workspace_root,
                    "base_broken_subject",
                    &[
                        ("command", key.clone()),
                        ("head", head.chars().take(12).collect()),
                        ("ticket", ts.ticket_id.clone()),
                    ],
                ),
            )
            .meta("outcome", "base_broken"),
        );
    }
    let mut event = info_event(Some(&ts.ticket_id), "base_broken", message);
    event.command = Some(key);
    event.exit_code = base_log.as_ref().and_then(|l| l.exit_code);
    persist_ticket_update(workspace_root, dag_path, state_lock, ts, Some(event))?;
    let _ = tickets;
    Ok(true)
}

/// A ticket whose worktree was prepared before the planner added setup commands failed a gate
/// there: the failure is stale, neither the ticket's nor proof about the branch. The ticket goes
/// back for another dispatch (a fresh worker runs the new setup) without a count against it, and
/// without joining or opening a broken-base record, so the planner's one pass stays one pass.
fn retry_after_setup_fix(
    workspace_root: &Path,
    dag_path: &Path,
    state_lock: &Mutex<(RunState, TicketDag)>,
    ts: &mut TicketRunState,
    command: &str,
) -> Result<bool, RunnerError> {
    if lock_state(state_lock).0.setup_generation <= ts.setup_generation {
        return Ok(false);
    }
    ts.waiting_for_base = None;
    ts.escalation = None;
    ts.status = TicketStatus::InProgress;
    let message = rec(
        workspace_root,
        "setup_fixed_retry",
        &[
            ("ticket", ts.ticket_id.clone()),
            ("command", command.to_string()),
        ],
    );
    post_board(
        workspace_root,
        BoardEntry::new(
            ts.ticket_id.clone(),
            BoardKind::Comment,
            ORCHESTRATOR_ROLE,
            message.clone(),
        )
        .meta("outcome", "setup_fixed_retry"),
    );
    let event = info_event(Some(&ts.ticket_id), "setup_fixed_retry", message);
    persist_ticket_update(workspace_root, dag_path, state_lock, ts, Some(event))?;
    Ok(true)
}

/// After each merge (HEAD moved): re-check every broken command on the new integration HEAD and
/// requeue the tickets waiting for one that passes now.
pub(super) fn recheck_base_broken<C: CommandRunner + ?Sized>(
    workspace_root: &Path,
    dag_path: &Path,
    worktree_mgr: &WorktreeManager,
    command_runner: &C,
    state_lock: &Mutex<(RunState, TicketDag)>,
) -> Result<(), RunnerError> {
    let Some(head) = integration_head(workspace_root) else {
        return Ok(());
    };
    // A host fault that did not reproduce has nothing to re-run: its fix tickets verifying
    // releases the waiting tickets (a repeat starts a new record, which only a person answers).
    let fixed: Vec<BaseBroken> = {
        let guard = lock_state(state_lock);
        guard
            .0
            .base_broken
            .values()
            .filter(|b| {
                !b.reproduced
                    && !b.fix_tickets.is_empty()
                    && b.fix_tickets.iter().all(|id| {
                        guard
                            .1
                            .tickets
                            .iter()
                            .any(|t| &t.id == id && t.status.is_done())
                    })
            })
            .cloned()
            .collect()
    };
    for record in fixed {
        release_base_broken(
            workspace_root,
            dag_path,
            worktree_mgr,
            state_lock,
            &record,
            &head,
            true,
        )?;
    }
    let due: Vec<BaseBroken> = {
        let guard = lock_state(state_lock);
        guard
            .0
            .base_broken
            .values()
            .filter(|b| b.head_sha != head && b.reproduced)
            .cloned()
            .collect()
    };
    for record in due {
        match run_on_base(
            workspace_root,
            dag_path,
            worktree_mgr,
            command_runner,
            state_lock,
            &record.entry,
            false,
        ) {
            BaseOutcome::Passes { head } => {
                release_base_broken(
                    workspace_root,
                    dag_path,
                    worktree_mgr,
                    state_lock,
                    &record,
                    &head,
                    false,
                )?;
            }
            BaseOutcome::Fails { head, log } => {
                let mut guard = lock_state(state_lock);
                let subject = base_subject(&record.command);
                let fixes_done = !record.fix_tickets.is_empty()
                    && record.fix_tickets.iter().all(|id| {
                        guard
                            .1
                            .tickets
                            .iter()
                            .any(|t| &t.id == id && t.status.is_done())
                    });
                let recurs = (record.setup_fix_applied || fixes_done)
                    && !guard.0.needs_human.contains_key(&subject);
                if let Some(r) = guard.0.base_broken.get_mut(&record.command) {
                    r.head_sha = head;
                    r.base_output = output_tail(&log);
                }
                if recurs {
                    // The one fix the planner may make did not help: a person decides.
                    let commands = if record.setup_fix_applied {
                        guard.1.setup_commands.join(", ")
                    } else {
                        record.fix_tickets.join(", ")
                    };
                    guard.0.human_hints.insert(
                        subject.clone(),
                        HumanHint {
                            tried: vec![rec(
                                workspace_root,
                                "human_request_tried_planner_setup",
                                &[("commands", commands)],
                            )],
                            ..HumanHint::default()
                        },
                    );
                    let reason = rec(workspace_root, "needs_human_setup_did_not_help", &[]);
                    mark_needs_human(
                        workspace_root,
                        &mut guard.0,
                        &PlanSubject::Base(record.command.clone()),
                        ORCHESTRATOR_ROLE,
                        &reason,
                    )?;
                }
                save_run_state(workspace_root, &guard.0)?;
            }
            BaseOutcome::Unknown => {}
        }
    }
    Ok(())
}

fn release_base_broken(
    workspace_root: &Path,
    dag_path: &Path,
    worktree_mgr: &WorktreeManager,
    state_lock: &Mutex<(RunState, TicketDag)>,
    record: &BaseBroken,
    head: &str,
    keep_attempts: bool,
) -> Result<(), RunnerError> {
    let integration_branch = detect_git_branch(workspace_root).unwrap_or_else(|_| "master".into());
    let subject = base_subject(&record.command);
    let mut guard = lock_state(state_lock);
    let (ref mut rs, ref mut dag) = *guard;
    let Some(current) = rs.base_broken.remove(&record.command) else {
        return Ok(());
    };
    // A request for a person about this command is answered by the fix itself.
    rs.human_requests.remove(&subject);
    rs.human_hints.remove(&subject);
    rs.needs_human.remove(&subject);
    if !keep_attempts {
        rs.replan_attempts.remove(&subject);
        rs.restricted_passes.remove(&subject);
    }
    rs.planner_feedback.remove(&subject);
    let mut requeued = Vec::new();
    for id in &current.tickets {
        let Some(ts) = rs.tickets.get_mut(id) else {
            continue;
        };
        let parked = ts.awaiting_request.as_deref() == Some(subject.as_str());
        if ts.waiting_for_base.as_deref() != Some(record.command.as_str()) && !parked {
            continue;
        }
        ts.waiting_for_base = None;
        if parked {
            ts.awaiting_request = None;
            ts.status = TicketStatus::Queued;
            if let Some(ticket) = dag.tickets.iter_mut().find(|t| &t.id == id) {
                ticket.status = TicketStatus::Queued;
            }
        }
        // The worktree gets what fixed the base, so the next check there sees it.
        if let Ok(path) = worktree_mgr.worktree_path_for(id) {
            if path.is_dir()
                && run_git_in(&path, &["merge", "--no-edit", &integration_branch]).is_err()
            {
                let _ = run_git_in(&path, &["merge", "--abort"]);
            }
        }
        ts.pending_resolution_note = Some(render_note(
            workspace_root,
            "notes/base-fixed",
            &PromptData::new()
                .set("command", record.command.clone())
                .set("integration_branch", integration_branch.clone()),
        ));
        post_board(
            workspace_root,
            BoardEntry::new(
                id.clone(),
                BoardKind::Comment,
                ORCHESTRATOR_ROLE,
                rec(
                    workspace_root,
                    "base_fixed_ticket",
                    &[("ticket", id.clone()), ("command", record.command.clone())],
                ),
            )
            .meta("outcome", "base_fixed"),
        );
        requeued.push(id.clone());
    }
    let message = rec(
        workspace_root,
        "base_fixed",
        &[
            ("command", record.command.clone()),
            ("head", head.chars().take(12).collect()),
            ("tickets", requeued.join(", ")),
        ],
    );
    post_board(
        workspace_root,
        BoardEntry::new(
            subject,
            BoardKind::Decision,
            ORCHESTRATOR_ROLE,
            message.clone(),
        )
        .meta("outcome", "base_fixed"),
    );
    record_event(workspace_root, rs, info_event(None, "base_fixed", message))?;
    rs.updated_at_epoch_secs = now_epoch_secs();
    save_run_state(workspace_root, rs)?;
    dag.save_to_file(dag_path)?;
    Ok(())
}
