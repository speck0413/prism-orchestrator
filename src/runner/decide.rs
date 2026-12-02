//! Decisions PRISM takes itself.
//!
//! A decision escalation that comes with a recommended option (the planner's `escalate_human`
//! with options and a `recommended` index, or an agent's decision card that names one) is applied
//! by PRISM when `[runner].auto_decide = "recommended"` (the default): the choice is written into
//! the specification's section "Decisions and edge cases" (`decided_by: prism (recommended)`),
//! Agent Chat gets a notice that says how to override it, and the ticket resumes with the choice
//! as its resolution note. A decision without a recommendation, or `auto_decide = "ask"`, goes to
//! a person as before. `prism decision override <id> <option|text>` (and the button on the
//! notice) records the person's own choice and, when the ticket already ran with the old one,
//! creates a follow-up ticket that changes the behaviour.
//!
//! All wording lives in `board/records.md` (`decision_*` keys).

use super::*;

/// A decision PRISM applied on its own, kept so a person can override it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutoDecision {
    /// `D1`, `D2`, ...
    pub id: String,
    pub ticket_id: String,
    pub question: String,
    pub options: Vec<String>,
    /// The choice in force now (the recommended option until it is overridden).
    pub choice: String,
    #[serde(default)]
    pub overridden: bool,
    /// Tickets created to change the behaviour after an override.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub follow_up: Vec<String>,
}

/// The decision's own words: the planner's reason without the wrapper PRISM adds, first
/// paragraph, without the numbered options.
fn question_of(reason: &str) -> String {
    let text = reason.trim();
    let text = text.strip_prefix("Needs a human:").unwrap_or(text).trim();
    let text = text.split("\n\nOriginal escalation").next().unwrap_or(text);
    let first: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .take_while(|l| !l.starts_with(|c: char| c.is_ascii_digit()))
        .collect();
    crate::board::clip(first.join(" ").trim(), 240)
}

fn label_of(option: &HumanOption) -> String {
    let detail = option.detail.trim();
    if detail.is_empty() {
        option.label.trim().to_string()
    } else {
        format!("{} ({detail})", option.label.trim())
    }
}

/// Apply the recommended option of the decision that blocks `ticket_id`.
pub(super) fn apply_recommended(
    workspace_root: &Path,
    spec_path: &str,
    rs: &mut RunState,
    dag: &mut TicketDag,
    ticket_id: &str,
    reason: &str,
    (options, recommended): (&[HumanOption], usize),
) -> Result<(), RunnerError> {
    let Some(picked) = recommended.checked_sub(1).and_then(|i| options.get(i)) else {
        return Ok(());
    };
    let choice = label_of(picked);
    let question = question_of(reason);
    let id = format!("D{}", rs.auto_decisions.len() + 1);
    if let Err(err) = crate::decisions::record_runtime_decision(
        workspace_root,
        spec_path,
        crate::decisions::EdgeDecision {
            question: question.clone(),
            choice: choice.clone(),
            user_decided: false,
            decided_by: DECIDED_BY_PRISM.to_string(),
        },
    ) {
        record_event(
            workspace_root,
            rs,
            info_event(
                Some(ticket_id),
                "error",
                rec(
                    workspace_root,
                    "decision_spec_not_written",
                    &[("err", err.to_string())],
                ),
            ),
        )?;
    }
    let note = rec(
        workspace_root,
        "decision_auto_resolution",
        &[("choice", choice.clone()), ("question", question.clone())],
    );
    rs.human_hints.remove(ticket_id);
    rs.replan_attempts.remove(ticket_id);
    rs.restricted_passes.remove(ticket_id);
    resolve_escalation_in_memory(rs, dag, ticket_id, &note, None)?;
    rs.auto_decisions.push(AutoDecision {
        id: id.clone(),
        ticket_id: ticket_id.to_string(),
        question: question.clone(),
        options: options.iter().map(label_of).collect(),
        choice: choice.clone(),
        overridden: false,
        follow_up: Vec::new(),
    });
    let notice = rec(
        workspace_root,
        "decision_auto_notice",
        &[
            ("id", id.clone()),
            ("ticket", ticket_id.to_string()),
            ("question", question),
            ("choice", choice),
        ],
    );
    post_board(
        workspace_root,
        BoardEntry::new(
            ticket_id.to_string(),
            BoardKind::Decision,
            ORCHESTRATOR_ROLE,
            notice.clone(),
        )
        .meta("outcome", "decision_auto")
        .meta("decision_id", id)
        .meta("options", options.iter().map(label_of).collect::<Vec<_>>()),
    );
    record_event(
        workspace_root,
        rs,
        info_event(Some(ticket_id), "info", notice),
    )?;
    Ok(())
}

/// Apply the recommended option of a decision the planner took to a person about a review or
/// milestone subject (`key`: `review:milestone:M1` or `milestone:M1`), for example a ticket whose
/// description contradicts its criteria. There is no ticket to resume: the choice is recorded
/// (specification, board, `auto_decisions`) and written into the findings the planner is given
/// again, which stays pending so the planner amends the ticket with it. Once per subject.
pub(super) fn apply_recommended_for_subject(
    workspace_root: &Path,
    spec_path: &str,
    rs: &mut RunState,
    key: &str,
    reason: &str,
    (options, recommended): (&[HumanOption], usize),
) -> Result<(), RunnerError> {
    let Some(picked) = recommended.checked_sub(1).and_then(|i| options.get(i)) else {
        return Ok(());
    };
    let choice = label_of(picked);
    let question = question_of(reason);
    let id = format!("D{}", rs.auto_decisions.len() + 1);
    if let Err(err) = crate::decisions::record_runtime_decision(
        workspace_root,
        spec_path,
        crate::decisions::EdgeDecision {
            question: question.clone(),
            choice: choice.clone(),
            user_decided: false,
            decided_by: DECIDED_BY_PRISM.to_string(),
        },
    ) {
        record_event(
            workspace_root,
            rs,
            info_event(
                None,
                "error",
                rec(
                    workspace_root,
                    "decision_spec_not_written",
                    &[("err", err.to_string())],
                ),
            ),
        )?;
    }
    rs.auto_decisions.push(AutoDecision {
        id: id.clone(),
        ticket_id: key.to_string(),
        question: question.clone(),
        options: options.iter().map(label_of).collect(),
        choice: choice.clone(),
        overridden: false,
        follow_up: Vec::new(),
    });
    let for_planner = rec(
        workspace_root,
        "decision_for_planner",
        &[("choice", choice.clone()), ("question", question.clone())],
    );
    // The planner reads the findings of the hold (or the replan reason of the milestone).
    if let Some(hold) = rs.reviews.get_mut(key) {
        hold.findings = format!("{}\n\n{for_planner}", hold.findings.trim_end());
    }
    if let Some(id) = key.strip_prefix("milestone:") {
        if let Some(replan) = rs
            .pending_milestone_replans
            .iter_mut()
            .find(|r| r.milestone_id == id)
        {
            replan.reason = format!("{}\n\n{for_planner}", replan.reason.trim_end());
        }
    }
    rs.human_hints.remove(key);
    let notice = rec(
        workspace_root,
        "decision_auto_notice",
        &[
            ("id", id.clone()),
            ("ticket", key.to_string()),
            ("question", question),
            ("choice", choice),
        ],
    );
    post_board(
        workspace_root,
        BoardEntry::new(
            key.to_string(),
            BoardKind::Decision,
            ORCHESTRATOR_ROLE,
            notice.clone(),
        )
        .meta("outcome", "decision_auto")
        .meta("decision_id", id)
        .meta("options", options.iter().map(label_of).collect::<Vec<_>>()),
    );
    record_event(workspace_root, rs, info_event(None, "info", notice))?;
    Ok(())
}

pub const DECIDED_BY_PRISM: &str = "prism (recommended)";
pub const DECIDED_BY_PERSON: &str = "person (override)";

/// Apply a person's override of an automatic decision in memory. `Ok` carries the message to
/// show; `Err` what was wrong. A follow-up ticket is created when the ticket already ran with
/// the old choice.
pub(crate) fn apply_override(
    workspace_root: &Path,
    config: &PrismConfig,
    rs: &mut RunState,
    dag: &mut TicketDag,
    id: &str,
    choice: &str,
) -> Result<String, String> {
    let at = rs
        .auto_decisions
        .iter()
        .position(|d| d.id.eq_ignore_ascii_case(id.trim()))
        .ok_or_else(|| {
            rec(
                workspace_root,
                "decision_override_unknown",
                &[("id", id.trim().to_string())],
            )
        })?;
    let decision = rs.auto_decisions[at].clone();
    let wanted = choice.trim();
    if wanted.is_empty() {
        return Err(rec(workspace_root, "decision_override_empty", &[]));
    }
    let new_choice = match wanted.parse::<usize>() {
        Ok(n) if (1..=decision.options.len()).contains(&n) => decision.options[n - 1].clone(),
        _ => wanted.to_string(),
    };
    if new_choice == decision.choice {
        return Err(rec(
            workspace_root,
            "decision_override_same",
            &[("id", decision.id.clone()), ("choice", new_choice)],
        ));
    }
    crate::decisions::record_runtime_decision(
        workspace_root,
        &config.planning.spec_path,
        crate::decisions::EdgeDecision {
            question: decision.question.clone(),
            choice: new_choice.clone(),
            user_decided: true,
            decided_by: DECIDED_BY_PERSON.to_string(),
        },
    )
    .map_err(|e| e.to_string())?;

    let ticket_id = decision.ticket_id.clone();
    let status = rs.tickets.get(&ticket_id).map(|t| t.status);
    let not_started = matches!(
        status,
        Some(TicketStatus::Queued | TicketStatus::Blocked | TicketStatus::AwaitingHuman)
    );
    let mut follow_up: Vec<String> = Vec::new();
    let how = if not_started {
        // The ticket has not used the old choice yet: it gets the new one instead.
        let note = rec(
            workspace_root,
            "decision_auto_resolution",
            &[
                ("choice", new_choice.clone()),
                ("question", decision.question.clone()),
            ],
        );
        if let Some(ts) = rs.tickets.get_mut(&ticket_id) {
            ts.pending_resolution_note = Some(note);
        }
        rec(
            workspace_root,
            "decision_override_before_work",
            &[("ticket", ticket_id.clone())],
        )
    } else {
        let ticket = dag.tickets.iter().find(|t| t.id == ticket_id).cloned();
        let owned = ticket
            .as_ref()
            .map(|t| t.owned_paths.clone())
            .unwrap_or_default();
        let spec: crate::planner::NewTicketSpec = serde_json::from_value(serde_json::json!({
            "title": rec(workspace_root, "decision_follow_up_title",
                &[("question", decision.question.clone())]),
            "description": rec(workspace_root, "decision_follow_up_description", &[
                ("ticket", ticket_id.clone()),
                ("question", decision.question.clone()),
                ("old", decision.choice.clone()),
                ("new", new_choice.clone()),
            ]),
            "acceptance_criteria": [rec(workspace_root, "decision_follow_up_criterion",
                &[("question", decision.question.clone()), ("new", new_choice.clone())])],
            "owned_paths": owned,
            "depends_on": [ticket_id.clone()],
        }))
        .map_err(|e| e.to_string())?;
        let plan = crate::planner::PlannerPlan {
            rationale: String::new(),
            actions: vec![crate::planner::PlanAction::AddTickets {
                milestone_id: None,
                tickets: vec![spec],
                prerequisite_for: Vec::new(),
            }],
        };
        let catalog = resolve_model_catalog_cached_or_configured(workspace_root, config);
        let mut next_rs = rs.clone();
        let mut next_dag = dag.clone();
        crate::prompts::with_root(workspace_root, || {
            apply_plan(
                &mut next_rs,
                &mut next_dag,
                config,
                &catalog.effective_models,
                &PlanSubject::Ticket(ticket_id.clone()),
                &plan,
            )
        })?;
        follow_up = next_dag
            .tickets
            .iter()
            .filter(|t| !dag.tickets.iter().any(|old| old.id == t.id))
            .map(|t| t.id.clone())
            .collect();
        *rs = next_rs;
        *dag = next_dag;
        rec(
            workspace_root,
            "decision_override_follow_up",
            &[("tickets", follow_up.join(", "))],
        )
    };
    if let Some(d) = rs.auto_decisions.get_mut(at) {
        d.choice = new_choice.clone();
        d.overridden = true;
        d.follow_up.extend(follow_up);
    }
    let message = rec(
        workspace_root,
        "decision_override_notice",
        &[
            ("id", decision.id.clone()),
            ("ticket", ticket_id.clone()),
            ("question", decision.question),
            ("choice", new_choice),
            ("how", how),
        ],
    );
    post_board(
        workspace_root,
        BoardEntry::new(ticket_id, BoardKind::Decision, "human", message.clone())
            .meta("outcome", "decision_override")
            .meta("decision_id", decision.id),
    );
    Ok(message)
}
