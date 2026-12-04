//! Model escalation in the runner: where the pure rules of [`crate::escalation`] meet a running
//! ticket.
//!
//! * [`apply_to_agent`] moves a step's agent up its ladder while the ticket carries a promotion
//!   (sticky for the rest of the ticket; sessions never resume across models, so the first
//!   dispatch on the new rung is a fresh agent).
//! * [`consider`] asks the rules whether the ticket should be promoted now. A trigger never
//!   switches the model itself: it raises a card ("Promote to <model>?", with the cost estimate
//!   against the rest of the run's cap) and the ticket waits; [`answer`] carries out the person's
//!   Approve or Decline. A rung start (T5) is the plan, not a promotion, and needs no card.
//! * [`note_gate_failure`] collects the run state the rules read.
//!
//! The wording of every record is in `board/records.md` (`promotion_*` keys) and
//! `notes/promotion.md`.

use super::*;
use crate::escalation::{
    self, Event, Facts, GateFailureRecord, Position, TicketPromotion, Trigger,
};

/// Everything [`consider`] needs from the worker that runs the ticket.
pub(super) struct Ctx<'a> {
    pub workspace_root: &'a Path,
    pub dag_path: &'a Path,
    pub config: &'a PrismConfig,
    pub registry: &'a dyn HarnessRegistry,
    /// The run has a spending cap (read when the context was made, outside any lock).
    pub cap_set: bool,
    pub state_lock: &'a Mutex<(RunState, TicketDag)>,
    pub ticket: &'a Ticket,
}

impl<'a> Ctx<'a> {
    pub(super) fn new(
        workspace_root: &'a Path,
        dag_path: &'a Path,
        config: &'a PrismConfig,
        registry: &'a dyn HarnessRegistry,
        state_lock: &'a Mutex<(RunState, TicketDag)>,
        ticket: &'a Ticket,
    ) -> Self {
        let cap_set = spend_cap_micro(config, &lock_state(state_lock).0).is_some();
        Ctx {
            workspace_root,
            dag_path,
            config,
            registry,
            cap_set,
            state_lock,
            ticket,
        }
    }
}

/// What [`consider`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Outcome {
    /// Nothing changed: the ticket stays where it is.
    Kept,
    /// The ticket now carries a (new) promotion; the next dispatch runs on the higher rung.
    Promoted,
    /// The next rung does not fit in the run's cap: the ticket is blocked with a card.
    Card,
}

/// Run `f` with what can be used right now (checked at this moment, never trusted from config
/// load): the registry's harnesses, the cached model list and the price cache, each read only
/// when a rung actually needs it.
pub(super) fn with_availability<R>(
    ctx: &Ctx<'_>,
    f: impl FnOnce(&escalation::Availability<'_>) -> R,
) -> R {
    use std::cell::OnceCell;
    let catalog: OnceCell<crate::harness::ModelCatalog> = OnceCell::new();
    let book: OnceCell<crate::pricing::PriceBook> = OnceCell::new();
    let found = |h: &str| ctx.registry.is_available(h);
    let listed = |pair: &AgentPair| {
        let catalog = catalog.get_or_init(|| {
            crate::harness::resolve_model_catalog_cached_or_configured(
                ctx.workspace_root,
                ctx.config,
            )
        });
        if !catalog.from_cache
            || crate::config::normalize_harness_name(&pair.harness) != catalog.harness
        {
            return true;
        }
        let want = pair.model.to_ascii_lowercase();
        catalog.discovered_models.iter().any(|m| {
            let m = m.to_ascii_lowercase();
            m == want
                || m.rsplit('/').next() == Some(want.as_str())
                || m.starts_with(&format!("{want}-"))
                || want.starts_with(&format!("{m}-"))
        })
    };
    let priced = |pair: &AgentPair| {
        book.get_or_init(|| {
            crate::pricing::PriceBook::load(
                ctx.workspace_root,
                ctx.config,
                crate::pricing::Refresh::CacheOnly,
                &crate::pricing::Env::for_user(),
            )
        })
        .lookup(&pair.harness, &pair.model)
        .is_some()
    };
    let cap_set = ctx.cap_set;
    f(&escalation::Availability {
        harness_found: &found,
        listed: &listed,
        priced: &priced,
        cap_set,
    })
}

/// Whether a fallback target can be used right now (model allowed and listed, harness installed).
pub(super) fn fallback_usable(ctx: &Ctx<'_>, pair: &AgentPair) -> bool {
    with_availability(ctx, |avail| {
        escalation::unusable_reason(ctx.config, pair, avail).is_none()
    })
}

/// `agent` as the ticket's promotion would have it: on the promoted rung of its ladder when its
/// own rung is lower and that rung can be used right now (else the highest usable rung below it,
/// else unchanged). Unchanged without a promotion, off the ladder or when escalation is off.
pub(super) fn apply_to_agent(
    ctx: &Ctx<'_>,
    ts: &TicketRunState,
    state: &StateDefinition,
    mut agent: ResolvedAgent,
) -> ResolvedAgent {
    let config = ctx.config;
    let Some(promotion) = &ts.promotion else {
        return agent;
    };
    let esc = config.escalation_config();
    if !esc.enabled {
        return agent;
    }
    if promotion
        .only_role
        .as_deref()
        .is_some_and(|role| role != state.role_key())
    {
        return agent;
    }
    let Some(ladder) = config.ladder_for(&agent.role, &agent.pair) else {
        return agent;
    };
    let (Some(current), Some(target)) = (
        config.rung_index(&ladder, &agent.pair),
        config.rung_index(&ladder, &promotion.to_pair),
    ) else {
        return agent;
    };
    if target <= current {
        return agent;
    }
    let usable = with_availability(ctx, |avail| {
        escalation::usable_ladder(
            config,
            &ladder,
            Some(&agent.pair),
            esc.allow_cloud_from_local,
            avail,
        )
    });
    let best = (current + 1..=target)
        .rev()
        .map(|i| &ladder[i])
        .find(|pair| usable.rungs.contains(pair));
    if let Some(pair) = best {
        agent.pair = pair.clone();
    }
    agent
}

/// A promotion whose rung cannot be used any more (the model was denied, dropped from the
/// harness's model list, or its harness is gone since a person approved it) is not carried on
/// quietly on the old model: it takes the Decline path, with a note on the board saying so.
/// Checked before each dispatch with the same availability the dispatch uses.
pub(super) fn drop_if_unusable(
    ctx: &Ctx<'_>,
    ts: &mut TicketRunState,
    state: &StateDefinition,
) -> Result<(), RunnerError> {
    let config = ctx.config;
    let Some(promotion) = &ts.promotion else {
        return Ok(());
    };
    let esc = config.escalation_config();
    if !esc.enabled
        || promotion
            .only_role
            .as_deref()
            .is_some_and(|role| role != state.role_key())
    {
        return Ok(());
    }
    let agent = resolve_state_agent(config, state, ctx.ticket);
    let Some(ladder) = config.ladder_for(&agent.role, &agent.pair) else {
        return Ok(());
    };
    let (Some(current), Some(target)) = (
        config.rung_index(&ladder, &agent.pair),
        config.rung_index(&ladder, &promotion.to_pair),
    ) else {
        return Ok(());
    };
    if target <= current {
        return Ok(());
    }
    let usable = with_availability(ctx, |avail| {
        escalation::usable_ladder(
            config,
            &ladder,
            Some(&agent.pair),
            esc.allow_cloud_from_local,
            avail,
        )
    });
    if usable.rungs.contains(&ladder[target]) {
        return Ok(());
    }
    let Some(promotion) = ts.promotion.take() else {
        return Ok(());
    };
    if promotion.trigger == Trigger::SameFailure.as_str() {
        // The note told a stronger model it was taking over; it is not coming.
        ts.pending_resolution_note = None;
    }
    ts.declined_promotions.push(promotion.trigger.clone());
    if promotion.counted {
        let mut guard = lock_state(ctx.state_lock);
        let root_id = lineage_root_of(&guard.0, &ctx.ticket.id);
        if let Some(used) = guard.0.lineage_promotions.get_mut(&root_id) {
            *used = used.saturating_sub(1);
        }
    }
    let message = rec(
        ctx.workspace_root,
        "promotion_unavailable",
        &[
            ("ticket_id", ctx.ticket.id.clone()),
            ("to_model", promotion.to_pair.model.clone()),
            ("from_model", agent.pair.model.clone()),
        ],
    );
    post_board(
        ctx.workspace_root,
        BoardEntry::new(
            ctx.ticket.id.clone(),
            BoardKind::Decision,
            ORCHESTRATOR_ROLE,
            message.clone(),
        )
        .state(state.id.clone())
        .meta("outcome", "promotion_unavailable")
        .meta("trigger", promotion.trigger.clone()),
    );
    let mut event = info_event(Some(&ctx.ticket.id), "escalation", message);
    event.milestone_id = ctx.ticket.milestone_id.clone();
    event.state = Some(state.id.clone());
    persist_ticket_update(
        ctx.workspace_root,
        ctx.dag_path,
        ctx.state_lock,
        ts,
        Some(event),
    )
}

/// Count a failure of a commands step against the ticket: the number of rounds in a row (this
/// one included) that the same command of the same step failed. Only called for a command that
/// passes on a clean integration checkout.
pub(super) fn note_gate_failure(ts: &mut TicketRunState, state_id: &str, command: &str) -> u32 {
    let repeats = match &ts.gate_failure {
        Some(last) if last.state_id == state_id && last.command == command => last.repeats + 1,
        _ => 1,
    };
    ts.gate_failure = Some(GateFailureRecord {
        state_id: state_id.to_string(),
        command: command.to_string(),
        repeats,
    });
    repeats
}

/// The blended price of a pair (USD per million tokens) from the cached price table; no network.
fn price_of(book: &crate::pricing::PriceBook, pair: &AgentPair) -> Option<f64> {
    book.lookup(&pair.harness, &pair.model)
        .map(|found| found.price.blended())
        .filter(|p| *p > 0.0)
}

/// What one more pass of this ticket on `to` is likely to cost, in millionths of a dollar: what
/// the ticket has cost so far, scaled by the price of `to` over the price of `from` where both
/// are known. At least one micro-dollar, so a cap that is already spent never fits.
fn estimated_cost_micro(
    ctx: &Ctx<'_>,
    ts: &TicketRunState,
    from: &AgentPair,
    to: &AgentPair,
) -> u64 {
    let book = crate::pricing::PriceBook::load(
        ctx.workspace_root,
        ctx.config,
        crate::pricing::Refresh::CacheOnly,
        &crate::pricing::Env::for_user(),
    );
    let ratio = match (price_of(&book, from), price_of(&book, to)) {
        (Some(a), Some(b)) => (b / a).max(1.0),
        _ => 1.0,
    };
    ((ts.cost_micro_usd as f64 * ratio).ceil() as u64).max(1)
}

/// Ask the rules whether the ticket should now run `state`'s next dispatch on a higher rung, and
/// carry it out when they say so. `state` is the step whose next dispatch would be promoted (for a
/// failed gate or a rejected review, the state the ticket goes back to). `weakening` is what
/// reading the ticket's diff found, when the caller looked.
pub(super) fn consider(
    ctx: &Ctx<'_>,
    ts: &mut TicketRunState,
    state: &StateDefinition,
    event: Event<'_>,
) -> Result<Outcome, RunnerError> {
    let esc = ctx.config.escalation_config();
    if !esc.enabled || ctx.ticket.assignee == Assignee::Human {
        return Ok(Outcome::Kept);
    }
    let agent = apply_to_agent(
        ctx,
        ts,
        state,
        resolve_state_agent(ctx.config, state, ctx.ticket),
    );
    let Some(full) = ctx.config.ladder_for(&agent.role, &agent.pair) else {
        return Ok(Outcome::Kept);
    };
    // Only rungs that exist and can be used right now: a model the policy denies, a harness that
    // is not installed, a cloud model after a local one without the owner's say, a price-less
    // rung under a spending cap. They are left out without a word; with nothing usable above,
    // the ticket takes its normal path.
    let usable = with_availability(ctx, |avail| {
        escalation::usable_ladder(
            ctx.config,
            &full,
            Some(&agent.pair),
            esc.allow_cloud_from_local,
            avail,
        )
    });
    let ladder = usable.rungs;
    let Some(rung) = ctx.config.rung_index(&ladder, &agent.pair) else {
        return Ok(Outcome::Kept);
    };
    let Some(next) = ladder.get(rung + 1).cloned() else {
        return Ok(Outcome::Kept);
    };
    let (used, interventions, rejected, remaining) = {
        let guard = lock_state(ctx.state_lock);
        let rs = &guard.0;
        let root = lineage_root_of(rs, &ctx.ticket.id);
        (
            rs.lineage_promotions.get(&root).copied().unwrap_or(0),
            rs.lineage_interventions.get(&root).copied().unwrap_or(0),
            rs.rejected_plans.get(&ctx.ticket.id).copied().unwrap_or(0),
            spend_cap_micro(ctx.config, rs).map(|cap| cap.saturating_sub(run_spent_micro(rs))),
        )
    };
    let pinned = ctx.ticket.model_assignment.user_override
        || ctx
            .config
            .role_config(&agent.role)
            .is_some_and(|r| r.model.is_some());
    let markers = crate::screening::Markers::load(ctx.workspace_root);
    let facts = Facts {
        enabled: true,
        ticket_kind: ctx.ticket.kind,
        step_role: &state.role_key(),
        implements: state.is_rework_target(),
        is_review: state.has_role(StateRole::Qa) || agent.role == HIGH_STAKES_ROLE,
        pinned,
        position: Position {
            rung,
            ladder_len: ladder.len(),
            current_local: ctx.config.is_local_pair(&ladder[rung]),
            next_local: ctx.config.is_local_pair(&next),
            promoted: ts.promotion.is_some(),
        },
        promotions_used: used,
        max_promotions: esc.max_promotions_per_ticket,
        allow_cloud_from_local: esc.allow_cloud_from_local,
        start_above: &esc.start_above,
        planner_interventions: interventions,
        rejected_plans: rejected,
        churn_answered: ts.promotion.as_ref().map(|p| p.churn_answered).unwrap_or(0),
        event,
    };
    let Some(decision) = escalation::promotion_for(&facts, &markers) else {
        return Ok(Outcome::Kept);
    };
    let trigger = decision.trigger;
    // A person declined this trigger for the ticket: it takes the normal path from now on.
    if ts.declined_promotions.iter().any(|t| t == trigger.as_str()) {
        return Ok(Outcome::Kept);
    }

    let root = ctx.workspace_root;
    let promotion = TicketPromotion {
        rung: ctx.config.rung_index(&full, &next).unwrap_or(rung + 1),
        trigger: trigger.as_str().to_string(),
        at: now_epoch_secs(),
        from_pair: agent.pair.clone(),
        to_pair: next.clone(),
        evidence: decision.evidence.clone(),
        state_id: state.id.clone(),
        churn_answered: interventions + rejected,
        only_role: (trigger == Trigger::StartAbove).then(|| state.role_key()),
        counted: decision.counts_toward_cap,
    };

    // A rung start is the plan itself, not a response to trouble: it needs no card.
    if !decision.counts_toward_cap {
        let event = install(root, ctx.ticket, ts, promotion);
        persist_ticket_update(
            ctx.workspace_root,
            ctx.dag_path,
            ctx.state_lock,
            ts,
            Some(event),
        )?;
        return Ok(Outcome::Promoted);
    }

    // Every other trigger asks a person first: the ticket waits with a card, the other tickets
    // carry on. The estimate is one more pass at the next rung's price, against the rest of the
    // run's cap.
    let estimate = estimated_cost_micro(ctx, ts, &agent.pair, &next);
    let usd = |micro: u64| format!("{:.2}", micro as f64 / 1e6);
    let mut extra = vec![
        ("estimate".to_string(), usd(estimate)),
        (
            "remaining".to_string(),
            remaining.map(usd).unwrap_or_default(),
        ),
    ];
    if remaining.is_some_and(|left| estimate > left) {
        extra.push(("over_cap".to_string(), "true".to_string()));
    }
    let reason = rec(
        root,
        "promotion_card",
        &as_refs(&record_data(
            root,
            &ctx.ticket.id,
            &promotion,
            state.display_label(),
            &extra,
        )),
    );
    ts.pending_promotion = Some(promotion);
    ts.status = TicketStatus::Blocked;
    ts.escalation = Some(EscalationRecord {
        ticket_id: ctx.ticket.id.clone(),
        kind: KIND_PROMOTION.into(),
        target_planning_state: None,
        reason: reason.clone(),
        resolved: false,
        resolution_note: None,
    });
    let mut event = info_event(Some(&ctx.ticket.id), "escalation", reason);
    event.milestone_id = ctx.ticket.milestone_id.clone();
    event.state = Some(state.id.clone());
    persist_ticket_update(
        ctx.workspace_root,
        ctx.dag_path,
        ctx.state_lock,
        ts,
        Some(event),
    )?;
    Ok(Outcome::Card)
}

/// Escalation kind of a ticket that waits for a person to approve a promotion.
pub const KIND_PROMOTION: &str = "promotion";

/// The placeholders of the `promotion_*` records for `promotion` of the step labelled `step`.
fn record_data(
    root: &Path,
    ticket_id: &str,
    promotion: &TicketPromotion,
    step: &str,
    extra: &[(String, String)],
) -> Vec<(String, String)> {
    let trigger_label = rec(
        root,
        &format!("promotion_trigger_{}", promotion.trigger),
        &[("evidence", promotion.evidence.clone())],
    );
    let mut pairs = vec![
        ("ticket_id".to_string(), ticket_id.to_string()),
        ("step".to_string(), step.to_string()),
        ("state_id".to_string(), promotion.state_id.clone()),
        ("from_pair".to_string(), promotion.from_pair.label()),
        ("to_pair".to_string(), promotion.to_pair.label()),
        ("from_model".to_string(), promotion.from_pair.model.clone()),
        ("to_model".to_string(), promotion.to_pair.model.clone()),
        ("trigger".to_string(), promotion.trigger.clone()),
        ("evidence".to_string(), promotion.evidence.clone()),
        ("trigger_label".to_string(), trigger_label),
    ];
    pairs.extend(extra.iter().cloned());
    pairs
}

/// Put `promotion` on the ticket: from its next dispatch the ticket's steps run on the higher
/// rung, in fresh sessions. Posts the board record; returns the `promotion` event to record.
/// The caller counts it against the lineage's cap.
fn install(
    root: &Path,
    ticket: &Ticket,
    ts: &mut TicketRunState,
    promotion: TicketPromotion,
) -> RunEvent {
    let step = ts
        .state_machine
        .states
        .iter()
        .find(|s| s.id == promotion.state_id)
        .map(|s| s.display_label().to_string())
        .unwrap_or_else(|| promotion.state_id.clone());
    let data = |extra: &[(&str, String)]| {
        let extra: Vec<(String, String)> = extra
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect();
        record_data(root, &ticket.id, &promotion, &step, &extra)
    };
    if promotion.trigger == Trigger::SameFailure.as_str() {
        // The same step runs again: say why, in the words of its fresh agent's prompt.
        let trigger_label = rec(
            root,
            &format!("promotion_trigger_{}", promotion.trigger),
            &[("evidence", promotion.evidence.clone())],
        );
        ts.pending_resolution_note = Some(render_note(
            root,
            "notes/promotion",
            &PromptData::new()
                .set("state.id", promotion.state_id.clone())
                .set("trigger_label", trigger_label)
                .set("evidence", promotion.evidence.clone()),
        ));
    }
    let message = rec(
        root,
        "promotion_applied",
        &as_refs(&data(&[(
            "spent",
            format!("{:.2}", ts.cost_micro_usd as f64 / 1e6),
        )])),
    );
    let chip = rec(root, "promotion_chip", &as_refs(&data(&[])));
    post_board(
        root,
        BoardEntry::new(
            ticket.id.clone(),
            BoardKind::Decision,
            ORCHESTRATOR_ROLE,
            message.clone(),
        )
        .model(promotion.to_pair.model.clone())
        .state(promotion.state_id.clone())
        .meta("outcome", "promotion")
        .meta("trigger", promotion.trigger.clone())
        .meta("from_pair", promotion.from_pair.label())
        .meta("to_pair", promotion.to_pair.label())
        .meta("evidence", promotion.evidence.clone())
        .meta("chip", chip)
        .meta("spent_micro_usd", ts.cost_micro_usd),
    );
    let mut event = info_event(Some(&ticket.id), "promotion", message);
    event.milestone_id = ticket.milestone_id.clone();
    event.state = Some(promotion.state_id.clone());
    event.model = Some(promotion.to_pair.model.clone());
    event.agent = Some(AgentUse::new(&promotion.to_pair, false));
    // A new model starts fresh; a session never resumes across models.
    ts.sessions.clear();
    ts.promotion = Some(promotion);
    event
}

/// A person's answer to a promotion card. `approve` puts the promotion on the ticket (the step
/// runs again on the stronger model); anything else declines it, and that trigger does not ask
/// again for this ticket. Either way the ticket resumes at the step the card was raised for.
pub(super) fn answer(
    root: &Path,
    rs: &mut RunState,
    dag: &mut TicketDag,
    ticket_id: &str,
    note: &str,
) -> Result<(), RunnerError> {
    let approved = note.trim().to_ascii_lowercase().starts_with("approve");
    let lineage = lineage_root_of(rs, ticket_id);
    let ticket = dag
        .tickets
        .iter_mut()
        .find(|t| t.id == ticket_id)
        .ok_or_else(|| RunnerError::UnknownTicket(ticket_id.to_string()))?;
    let ts = rs
        .tickets
        .get_mut(ticket_id)
        .ok_or_else(|| RunnerError::UnknownTicket(ticket_id.to_string()))?;
    let pending = ts.pending_promotion.take();
    ts.state_machine.clear_escalation();
    if let Some(index) = pending
        .as_ref()
        .and_then(|p| ts.state_machine.index_of(&p.state_id).ok())
    {
        ts.state_machine.current_index = index;
    }
    if let Some(esc) = ts.escalation.as_mut() {
        esc.resolved = true;
        esc.resolution_note = Some(note.trim().to_string());
    }
    ts.status = TicketStatus::Queued;
    ticket.status = TicketStatus::Queued;
    ticket.implementation_state = ts.state_machine.current_state().id.clone();
    let mut counted = false;
    let event = match pending {
        Some(promotion) if approved => {
            counted = promotion.counted;
            if promotion.trigger == Trigger::WeakenedTest.as_str() {
                // The stronger model gets the review round that called for it for free.
                ts.qa_rounds = ts.qa_rounds.saturating_sub(1);
            }
            ts.gate_failure = None;
            ts.streak_from = ts.runs.len();
            install(root, ticket, ts, promotion)
        }
        Some(promotion) => {
            ts.declined_promotions.push(promotion.trigger.clone());
            let message = rec(
                root,
                "promotion_declined",
                &[
                    ("ticket_id", ticket_id.to_string()),
                    ("to_model", promotion.to_pair.model.clone()),
                ],
            );
            post_board(
                root,
                BoardEntry::new(ticket_id, BoardKind::Decision, "human", message.clone())
                    .state(promotion.state_id.clone())
                    .meta("outcome", "promotion_declined")
                    .meta("trigger", promotion.trigger.clone()),
            );
            let mut event = info_event(Some(ticket_id), "escalation", message);
            event.state = Some(promotion.state_id);
            event
        }
        None => info_event(
            Some(ticket_id),
            "escalation",
            format!("Promotion card of {ticket_id} closed: {}", note.trim()),
        ),
    };
    if counted {
        *rs.lineage_promotions.entry(lineage).or_insert(0) += 1;
    }
    rs.needs_human.remove(ticket_id);
    if rs.status == RunStatus::Blocked {
        rs.status = RunStatus::Paused;
    }
    rs.updated_at_epoch_secs = now_epoch_secs();
    record_event(root, rs, event)
}

/// A list of owned placeholder pairs as the borrowed pairs `rec` takes.
fn as_refs(pairs: &[(String, String)]) -> Vec<(&str, String)> {
    pairs.iter().map(|(k, v)| (k.as_str(), v.clone())).collect()
}
