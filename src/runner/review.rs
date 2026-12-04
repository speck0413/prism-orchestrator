//! Findings of the high-stakes reviewer that cross slices.
//!
//! The high-stakes reviewer (role `high_stakes_review`) may end a `regress` with `"scope": "plan"`:
//! the problem is not this slice's (missing wiring, a fake harness, a cross-cutting defect, an
//! acceptance criterion that cannot be met as written). PRISM then records ONE planner subject
//! `review:<ticket>` (or `review:milestone:<id>`) with the findings instead of sending the work back
//! to the implementer. The planner's plan may add fix tickets (wired as prerequisites of the
//! reviewed ticket), amend tickets or escalate to a human.
//!
//! The reviewed ticket waits for the fix tickets without being charged a failure and, once they
//! are verified, goes back to its review step with the fixes merged into its worktree. A milestone
//! is checked again as soon as its (now larger) set of required tickets is verified.

use super::*;

/// The planner subject key of a review held for the planner: `review:<ticket or milestone:id>`.
pub fn review_subject(subject: &str) -> String {
    format!("review:{subject}")
}

/// What the reviewer found, and where the planner is with it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewHold {
    /// The reviewed ticket ID, or `milestone:<id>` for a milestone check.
    pub subject: String,
    /// The reviewer's findings (its `reason`).
    pub findings: String,
    /// Role that reviewed (`high_stakes_review`).
    #[serde(default)]
    pub reviewer: String,
    /// The planner acted on the subject (it created fix tickets or amended); the reviewed ticket now
    /// waits for its dependencies.
    #[serde(default)]
    pub handled: bool,
    /// Tickets the planner created for the findings.
    #[serde(default)]
    pub fix_tickets: Vec<String>,
    #[serde(default)]
    pub since_epoch_secs: u64,
}

/// One time the reviewer's findings on a subject went to the planner (a review round).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewRound {
    /// The first line of the findings, shortened.
    pub title: String,
    /// Tickets the planner created for the round (filled in once it acted).
    #[serde(default)]
    pub fix_tickets: Vec<String>,
}

/// The summary of all rounds of `rounds` for the card of a person: one line per round with the
/// number of fix tickets and the title.
pub(super) fn rounds_summary(rounds: &[ReviewRound]) -> String {
    rounds
        .iter()
        .enumerate()
        .map(|(i, r)| {
            format!(
                "round {}: {} fix ticket(s) - {}",
                i + 1,
                r.fix_tickets.len(),
                r.title
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn round_title(findings: &str) -> String {
    let line = findings
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("(no findings text)");
    let mut title: String = line.chars().take(120).collect();
    if line.chars().count() > 120 {
        title.push_str("...");
    }
    title
}

impl ReviewHold {
    pub fn is_milestone(&self) -> bool {
        self.subject.starts_with("milestone:")
    }

    /// The milestone ID of a milestone hold.
    pub fn milestone_id(&self) -> Option<&str> {
        self.subject.strip_prefix("milestone:")
    }
}

/// True when a hold keeps `ticket_id` from being dispatched.
pub(super) fn ticket_is_held(rs: &RunState, ticket_id: &str) -> bool {
    rs.reviews.contains_key(&review_subject(ticket_id))
}

/// True when a hold keeps the end-to-end check of `milestone_id` from running.
pub(super) fn milestone_is_held(rs: &RunState, milestone_id: &str) -> bool {
    rs.reviews
        .contains_key(&review_subject(&milestone_subject(milestone_id)))
}

/// Insert (or reopen) the hold of `subject`. Every call is a new review round: the planner's
/// allowance for the subject (`[runner].max_replans_per_subject`, bounding the retries of a
/// rejected plan within ONE round) starts again, and the loop review -> plan -> review is bounded
/// by `[runner].max_review_rounds_per_milestone` instead.
fn open_hold(rs: &mut RunState, subject: &str, findings: &str, reviewer: &str) -> bool {
    let key = review_subject(subject);
    let first = !rs.reviews.contains_key(&key);
    rs.reviews.insert(
        key.clone(),
        ReviewHold {
            subject: subject.to_string(),
            findings: findings.trim().to_string(),
            reviewer: reviewer.to_string(),
            handled: false,
            fix_tickets: Vec::new(),
            since_epoch_secs: now_epoch_secs(),
        },
    );
    rs.planner_feedback.remove(&key);
    rs.planner_rejected_plan.remove(&key);
    rs.replan_attempts.remove(&key);
    rs.restricted_passes.remove(&key);
    rs.lineage_interventions.remove(&key);
    rs.review_rounds.entry(key).or_default().push(ReviewRound {
        title: round_title(findings),
        fix_tickets: Vec::new(),
    });
    first
}

/// The reviewer found a cross-slice problem in `ticket`: hold the ticket for the planner. No
/// failure is counted against it and its step does not change.
#[allow(clippy::too_many_arguments)]
pub(super) fn hold_ticket_for_review(
    workspace_root: &Path,
    dag_path: &Path,
    state_lock: &Mutex<(RunState, TicketDag)>,
    ts: &mut TicketRunState,
    ticket: &Ticket,
    reviewer: &str,
    model: &str,
    findings: &str,
) -> Result<(), RunnerError> {
    let key = review_subject(&ticket.id);
    let state_id = ts.state_machine.current_state().id.clone();
    ts.status = TicketStatus::InProgress;
    ts.escalation = None;
    post_board(
        workspace_root,
        BoardEntry::new(
            ticket.id.clone(),
            BoardKind::Review,
            reviewer,
            rec(
                workspace_root,
                "review_plan_scope_ticket",
                &[
                    ("findings", findings.trim().to_string()),
                    ("subject", key.clone()),
                ],
            ),
        )
        .model(model)
        .state(state_id.clone())
        .meta("outcome", "plan_scope"),
    );
    post_board(
        workspace_root,
        BoardEntry::new(
            key.clone(),
            BoardKind::Comment,
            ORCHESTRATOR_ROLE,
            rec(
                workspace_root,
                "review_plan_scope_subject",
                &[
                    ("ticket", ticket.id.clone()),
                    ("findings", findings.trim().to_string()),
                ],
            ),
        )
        .meta("outcome", "plan_scope"),
    );
    {
        let mut guard = lock_state(state_lock);
        open_hold(&mut guard.0, &ticket.id, findings, reviewer);
    }
    let mut event = info_event(
        Some(&ticket.id),
        "review_for_planner",
        rec(
            workspace_root,
            "review_plan_scope_event",
            &[("ticket", ticket.id.clone()), ("subject", key)],
        ),
    );
    event.milestone_id = ticket.milestone_id.clone();
    event.state = Some(state_id);
    event.model = Some(model.to_string());
    persist_ticket_update(workspace_root, dag_path, state_lock, ts, Some(event))
}

/// The reviewer of a milestone check found a cross-slice problem: raise the planner subject
/// instead of the plain milestone replan.
pub(super) fn hold_milestone_for_review(
    workspace_root: &Path,
    state_lock: &Mutex<(RunState, TicketDag)>,
    milestone_id: &str,
    reviewer: &str,
    findings: &str,
    contradiction: bool,
    event: RunEvent,
) -> Result<(), RunnerError> {
    let m_subject = milestone_subject(milestone_id);
    let key = review_subject(&m_subject);
    post_board(
        workspace_root,
        BoardEntry::new(
            m_subject.clone(),
            BoardKind::Review,
            reviewer,
            rec(
                workspace_root,
                if contradiction {
                    "milestone_contradiction_to_planner"
                } else {
                    "review_plan_scope_milestone"
                },
                &[("findings", findings.trim().to_string()), ("subject", key)],
            ),
        )
        .meta("outcome", "plan_scope"),
    );
    let mut guard = lock_state(state_lock);
    let (ref mut rs, _) = *guard;
    open_hold(rs, &m_subject, findings, reviewer);
    rs.updated_at_epoch_secs = now_epoch_secs();
    record_event(workspace_root, rs, event)?;
    save_run_state(workspace_root, rs)?;
    Ok(())
}

/// The planner acted on the review `key`: remember its fix tickets. A milestone hold ends here (the
/// milestone is checked again once its required tickets, which now include the fixes, are
/// verified); a ticket hold ends when the ticket's dependencies are verified (see
/// [`release_reviews`]).
pub(super) fn mark_handled(rs: &mut RunState, key: &str, fix_tickets: Vec<String>) {
    if let Some(round) = rs.review_rounds.get_mut(key).and_then(|r| r.last_mut()) {
        round.fix_tickets = fix_tickets.clone();
    }
    let milestone = rs.reviews.get(key).is_some_and(|h| h.is_milestone());
    if milestone {
        rs.reviews.remove(key);
        return;
    }
    if let Some(hold) = rs.reviews.get_mut(key) {
        hold.handled = true;
        hold.fix_tickets = fix_tickets;
    }
}

/// After the planner acted: a ticket whose prerequisites are all verified is released and goes back
/// to its review step. The fixes the integration branch gained are merged into its worktree first.
pub(super) fn release_reviews(
    workspace_root: &Path,
    dag_path: &Path,
    worktree_mgr: &WorktreeManager,
    state_lock: &Mutex<(RunState, TicketDag)>,
) -> Result<(), RunnerError> {
    let ready: Vec<(String, ReviewHold)> = {
        let guard = lock_state(state_lock);
        let (ref rs, ref dag) = *guard;
        rs.reviews
            .iter()
            .filter(|(_, hold)| hold.handled && !hold.is_milestone())
            .filter(|(_, hold)| {
                match dag.tickets.iter().find(|t| t.id == hold.subject) {
                    // The planner replaced or finished the ticket: nothing left to hold.
                    None => true,
                    Some(ticket) if ticket.status.is_done() => true,
                    Some(ticket) => ticket.depends_on.iter().all(|dep| {
                        dag.tickets
                            .iter()
                            .find(|t| &t.id == dep)
                            .is_none_or(|t| t.status.is_done())
                    }),
                }
            })
            .map(|(key, hold)| (key.clone(), hold.clone()))
            .collect()
    };
    if ready.is_empty() {
        return Ok(());
    }
    let integration_branch = detect_git_branch(workspace_root).unwrap_or_else(|_| "master".into());
    for (key, hold) in ready {
        let ticket_id = hold.subject.clone();
        // The worktree gets the fixes, so the re-review sees them.
        if let Ok(path) = worktree_mgr.worktree_path_for(&ticket_id) {
            if path.is_dir() {
                let scope = {
                    let guard = lock_state(state_lock);
                    let scope_id = guard
                        .1
                        .tickets
                        .iter()
                        .find(|t| t.id == ticket_id)
                        .and_then(|t| t.scope.clone());
                    load_scope(workspace_root, scope_id.as_deref())
                };
                let _ = commit_worktree_changes(&path, "wip: before re-review", scope.as_ref());
                if run_git_in(&path, &["merge", "--no-edit", &integration_branch]).is_err() {
                    let _ = run_git_in(&path, &["merge", "--abort"]);
                }
            }
        }
        let mut guard = lock_state(state_lock);
        let (ref mut rs, ref dag) = *guard;
        if rs.reviews.remove(&key).is_none() {
            continue;
        }
        rs.needs_human.remove(&key);
        rs.planner_feedback.remove(&key);
        if let Some(ts) = rs.tickets.get_mut(&ticket_id) {
            ts.pending_resolution_note = Some(render_note(
                workspace_root,
                "notes/review-fixed",
                &PromptData::new()
                    .set("fix_tickets", hold.fix_tickets.join(", "))
                    .set("integration_branch", integration_branch.clone()),
            ));
        }
        let message = rec(
            workspace_root,
            "review_fixed",
            &[
                ("ticket", ticket_id.clone()),
                ("fix_tickets", hold.fix_tickets.join(", ")),
            ],
        );
        post_board(
            workspace_root,
            BoardEntry::new(
                key.clone(),
                BoardKind::Decision,
                ORCHESTRATOR_ROLE,
                message.clone(),
            )
            .meta("outcome", "review_fixed"),
        );
        post_board(
            workspace_root,
            BoardEntry::new(
                ticket_id.clone(),
                BoardKind::Comment,
                ORCHESTRATOR_ROLE,
                message.clone(),
            )
            .meta("outcome", "review_fixed"),
        );
        record_event(
            workspace_root,
            rs,
            info_event(Some(&ticket_id), "review_fixed", message),
        )?;
        rs.updated_at_epoch_secs = now_epoch_secs();
        save_run_state(workspace_root, rs)?;
        dag.save_to_file(dag_path)?;
    }
    Ok(())
}
