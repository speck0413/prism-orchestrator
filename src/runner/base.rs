//! Base broken versus slice broken.
//!
//! When a required command or the merge gate fails for a ticket, PRISM re-runs that same command
//! once on a clean checkout of the integration branch HEAD. If it fails there too, the failure is
//! not the ticket's: it does not count against it, the ticket waits for the integration branch to
//! be fixed, and ONE planner subject `base:<command>` is raised for all waiting tickets. The
//! waiting tickets are requeued when a later merge makes the command pass on the integration
//! branch. The result is cached per (command, integration HEAD).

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
pub(super) fn run_on_base<C: CommandRunner + ?Sized>(
    workspace_root: &Path,
    dag_path: &Path,
    worktree_mgr: &WorktreeManager,
    command_runner: &C,
    state_lock: &Mutex<(RunState, TicketDag)>,
    entry: &str,
) -> BaseOutcome {
    let Some(head) = integration_head(workspace_root) else {
        return BaseOutcome::Unknown;
    };
    let key: CacheKey = (
        workspace_root.to_path_buf(),
        entry.trim().to_string(),
        head.clone(),
    );
    let _one_at_a_time = CHECK_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let cached = CACHE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .get(&key)
        .cloned();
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
            let log = run_entry(command_runner, entry, &checkout);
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
    let BaseOutcome::Fails {
        head,
        log: base_log,
    } = run_on_base(
        workspace_root,
        dag_path,
        worktree_mgr,
        command_runner,
        state_lock,
        &entry,
    )
    else {
        return Ok(false);
    };
    let subject = base_subject(&plain);
    let (first, tickets) = {
        let mut guard = lock_state(state_lock);
        let first = !guard.0.base_broken.contains_key(&plain);
        let record = guard
            .0
            .base_broken
            .entry(plain.clone())
            .or_insert_with(|| BaseBroken {
                command: plain.clone(),
                entry: entry.clone(),
                since_epoch_secs: now_epoch_secs(),
                ticket_output: output_tail(failing),
                ..BaseBroken::default()
            });
        record.head_sha = head.clone();
        record.base_output = output_tail(&base_log);
        if !record.tickets.contains(&ts.ticket_id) {
            record.tickets.push(ts.ticket_id.clone());
        }
        (first, record.tickets.clone())
    };
    ts.waiting_for_base = Some(plain.clone());
    ts.escalation = None;
    ts.status = TicketStatus::InProgress;
    let message = rec(
        workspace_root,
        "base_broken_ticket",
        &[
            ("ticket", ts.ticket_id.clone()),
            ("command", plain.clone()),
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
        .meta("command", plain.clone()),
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
                        ("command", plain.clone()),
                        ("head", head.chars().take(12).collect()),
                        ("ticket", ts.ticket_id.clone()),
                    ],
                ),
            )
            .meta("outcome", "base_broken"),
        );
    }
    let mut event = info_event(Some(&ts.ticket_id), "base_broken", message);
    event.command = Some(plain);
    event.exit_code = base_log.exit_code;
    persist_ticket_update(workspace_root, dag_path, state_lock, ts, Some(event))?;
    let _ = tickets;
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
    let due: Vec<BaseBroken> = {
        let guard = lock_state(state_lock);
        guard
            .0
            .base_broken
            .values()
            .filter(|b| b.head_sha != head)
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
        ) {
            BaseOutcome::Passes { head } => {
                release_base_broken(
                    workspace_root,
                    dag_path,
                    worktree_mgr,
                    state_lock,
                    &record,
                    &head,
                )?;
            }
            BaseOutcome::Fails { head, log } => {
                let mut guard = lock_state(state_lock);
                if let Some(r) = guard.0.base_broken.get_mut(&record.command) {
                    r.head_sha = head;
                    r.base_output = output_tail(&log);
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
) -> Result<(), RunnerError> {
    let integration_branch = detect_git_branch(workspace_root).unwrap_or_else(|_| "master".into());
    let subject = base_subject(&record.command);
    let mut guard = lock_state(state_lock);
    let (ref mut rs, ref dag) = *guard;
    let Some(current) = rs.base_broken.remove(&record.command) else {
        return Ok(());
    };
    rs.needs_human.remove(&subject);
    rs.replan_attempts.remove(&subject);
    rs.planner_feedback.remove(&subject);
    let mut requeued = Vec::new();
    for id in &current.tickets {
        let Some(ts) = rs.tickets.get_mut(id) else {
            continue;
        };
        if ts.waiting_for_base.as_deref() != Some(record.command.as_str()) {
            continue;
        }
        ts.waiting_for_base = None;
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
