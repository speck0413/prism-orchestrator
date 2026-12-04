//! Model escalation in the runner: where the pure rules of [`crate::escalation`] meet a running
//! ticket.
//!
//! * [`apply_to_agent`] moves a step's agent up its ladder while the ticket carries a promotion
//!   (sticky for the rest of the ticket; sessions never resume across models, so the first
//!   dispatch on the new rung is a fresh agent).
//! * [`consider`] asks the rules whether the ticket should be promoted now. A promotion that the
//!   run's spending cap cannot pay for raises a card for a person instead.
//! * [`note_gate_failure`] and [`weakened_tests`] collect the run state the rules read.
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
    pub wt_path: &'a Path,
}

impl<'a> Ctx<'a> {
    pub(super) fn new(
        workspace_root: &'a Path,
        dag_path: &'a Path,
        config: &'a PrismConfig,
        registry: &'a dyn HarnessRegistry,
        state_lock: &'a Mutex<(RunState, TicketDag)>,
        ticket: &'a Ticket,
        wt_path: &'a Path,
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
            wt_path,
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

/// Count a failure of a commands step against the ticket: the number of rounds in a row (this
/// one included) that failed with this fingerprint.
pub(super) fn note_gate_failure(ts: &mut TicketRunState, state_id: &str, fingerprint: &str) -> u32 {
    let repeats = match &ts.gate_failure {
        Some(last) if last.state_id == state_id && last.fingerprint == fingerprint => {
            last.repeats + 1
        }
        _ => 1,
    };
    ts.gate_failure = Some(GateFailureRecord {
        state_id: state_id.to_string(),
        fingerprint: fingerprint.to_string(),
        repeats,
    });
    repeats
}

/// What the ticket's diff says about its tests (see [`escalation::weakened_tests_in_diff`]): the
/// worktree against where it branched from the integration branch.
pub(super) fn weakened_tests(ctx: &Ctx<'_>) -> Option<String> {
    if ctx.ticket.owned_paths.is_empty() {
        return None;
    }
    let integration = detect_git_branch(ctx.workspace_root).unwrap_or_else(|_| "master".into());
    let base = run_git_in(ctx.wt_path, &["merge-base", "HEAD", &integration]).ok()?;
    let diff = run_git_in(ctx.wt_path, &["diff", "--no-color", base.trim()]).ok()?;
    let markers = crate::screening::Markers::load(ctx.workspace_root);
    escalation::weakened_tests_in_diff(&diff, &ctx.ticket.owned_paths, &markers)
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
    weakening: Option<&str>,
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
    let prefix = ctx.wt_path.display().to_string();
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
        owned_paths: &ctx.ticket.owned_paths,
        worktree_prefix: &prefix,
        planner_interventions: interventions,
        rejected_plans: rejected,
        churn_answered: ts.promotion.as_ref().map(|p| p.churn_answered).unwrap_or(0),
        test_weakening: weakening,
        event,
    };
    let Some(decision) = escalation::promotion_for(&facts, &markers) else {
        return Ok(Outcome::Kept);
    };
    let trigger = decision.trigger;

    let root = ctx.workspace_root;
    let data = |extra: &[(&str, String)]| -> Vec<(String, String)> {
        let mut pairs = vec![
            ("ticket_id".to_string(), ctx.ticket.id.clone()),
            ("step".to_string(), state.display_label().to_string()),
            ("state_id".to_string(), state.id.clone()),
            ("from_pair".to_string(), agent.pair.label()),
            ("to_pair".to_string(), next.label()),
            ("from_model".to_string(), agent.pair.model.clone()),
            ("to_model".to_string(), next.model.clone()),
            ("trigger".to_string(), trigger.as_str().to_string()),
            ("evidence".to_string(), decision.evidence.clone()),
        ];
        pairs.extend(extra.iter().map(|(k, v)| (k.to_string(), v.clone())));
        pairs
    };
    let label_pairs = [("evidence".to_string(), decision.evidence.clone())];
    let trigger_label = rec(
        root,
        &format!("promotion_trigger_{}", trigger.as_str()),
        &as_refs(&label_pairs),
    );

    // The next rung is paid for out of the run's cap: when the rest of the cap cannot cover one
    // more pass at that price, a person decides. A rung start is the plan itself and is not
    // second-guessed here (the cap pauses the run between tickets as ever).
    if decision.counts_toward_cap {
        if let Some(remaining) = remaining {
            let estimate = estimated_cost_micro(ctx, ts, &agent.pair, &next);
            if estimate > remaining {
                let reason = rec(
                    root,
                    "promotion_cap_card",
                    &as_refs(&data(&[
                        ("trigger_label", trigger_label.clone()),
                        ("estimate", format!("{:.2}", estimate as f64 / 1e6)),
                        ("remaining", format!("{:.2}", remaining as f64 / 1e6)),
                    ])),
                );
                ts.status = TicketStatus::Blocked;
                ts.escalation = Some(EscalationRecord {
                    ticket_id: ctx.ticket.id.clone(),
                    kind: "promotion_cap".into(),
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
                return Ok(Outcome::Card);
            }
        }
    }

    let now = now_epoch_secs();
    ts.promotion = Some(TicketPromotion {
        rung: ctx.config.rung_index(&full, &next).unwrap_or(rung + 1),
        trigger: trigger.as_str().to_string(),
        at: now,
        from_pair: agent.pair.clone(),
        to_pair: next.clone(),
        evidence: decision.evidence.clone(),
        state_id: state.id.clone(),
        churn_answered: interventions + rejected,
        only_role: (trigger == Trigger::StartAbove).then(|| state.role_key()),
        counted: decision.counts_toward_cap,
    });
    // A new model starts fresh; a session never resumes across models.
    ts.sessions.clear();
    if decision.counts_toward_cap {
        let mut guard = lock_state(ctx.state_lock);
        let root_id = lineage_root_of(&guard.0, &ctx.ticket.id);
        *guard.0.lineage_promotions.entry(root_id).or_insert(0) += 1;
    }
    if matches!(event, Event::Advanced { .. }) {
        // The same step runs again: say why, in the words of its fresh agent's prompt.
        ts.pending_resolution_note = Some(render_note(
            root,
            "notes/promotion",
            &PromptData::new()
                .set("state.id", state.id.clone())
                .set("trigger_label", trigger_label.clone())
                .set("evidence", decision.evidence.clone()),
        ));
    }

    let message = rec(
        root,
        "promotion_applied",
        &as_refs(&data(&[
            ("trigger_label", trigger_label.clone()),
            ("spent", format!("{:.2}", ts.cost_micro_usd as f64 / 1e6)),
        ])),
    );
    let chip = rec(
        root,
        "promotion_chip",
        &as_refs(&data(&[("trigger_label", trigger_label)])),
    );
    post_board(
        root,
        BoardEntry::new(
            ctx.ticket.id.clone(),
            BoardKind::Decision,
            ORCHESTRATOR_ROLE,
            message.clone(),
        )
        .model(next.model.clone())
        .state(state.id.clone())
        .meta("outcome", "promotion")
        .meta("trigger", trigger.as_str())
        .meta("from_pair", agent.pair.label())
        .meta("to_pair", next.label())
        .meta("evidence", decision.evidence.clone())
        .meta("chip", chip)
        .meta("spent_micro_usd", ts.cost_micro_usd),
    );
    let mut event = info_event(Some(&ctx.ticket.id), "promotion", message);
    event.milestone_id = ctx.ticket.milestone_id.clone();
    event.state = Some(state.id.clone());
    event.model = Some(next.model.clone());
    event.agent = Some(AgentUse::new(&next, false));
    persist_ticket_update(
        ctx.workspace_root,
        ctx.dag_path,
        ctx.state_lock,
        ts,
        Some(event),
    )?;
    Ok(Outcome::Promoted)
}

/// A list of owned placeholder pairs as the borrowed pairs `rec` takes.
fn as_refs(pairs: &[(String, String)]) -> Vec<(&str, String)> {
    pairs.iter().map(|(k, v)| (k.as_str(), v.clone())).collect()
}
