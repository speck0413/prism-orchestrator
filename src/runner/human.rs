//! The path to a human for environment problems and decisions.
//!
//! A failure that is the machine's (the same gate fails on a clean checkout of the integration
//! branch, or its output carries a host-failure signature) and a choice the ticket does not
//! settle are never the implementer's to fix. The autonomous planner gets at most ONE pass at
//! them (it may only add setup commands or hand them to a person); then a person gets ONE
//! request: a card in Agent Chat with what is wrong, the evidence, what was tried, one to three
//! options (one recommended) and the exact action. Every ticket with the same cause joins that
//! request instead of getting another card. The tickets wait in `awaiting_human` while the rest
//! of the run carries on, and are released together when the person answers.
//!
//! All wording lives in `board/human-request.md`, `board/human-joined.md` and `board/records.md`.

use super::*;

/// One option offered to the person.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HumanOption {
    pub label: String,
    #[serde(default)]
    pub detail: String,
}

/// Options and context the planner (or PRISM) attached to a subject on its way to a person.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HumanHint {
    #[serde(default)]
    pub options: Vec<HumanOption>,
    /// 1-based index into `options`.
    #[serde(default)]
    pub recommended: usize,
    /// True when the planner named the recommended option itself (not defaulted to the first).
    #[serde(default)]
    pub explicit: bool,
    #[serde(default)]
    pub tried: Vec<String>,
    /// The refused command of a `permission_denied` escalation.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub command: String,
    /// Parts of the refused commands that are not offered for the allowlist, and why.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub skipped: String,
    /// The paths a `scope_too_narrow` request is about, and the tier they would be added to
    /// (`change` or `read`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tier: String,
    /// Why the paths are asked for (`guard` or `asked`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
}

/// An open request for a person.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HumanRequest {
    /// The subject it is about: `base:<command>`, `env:<cause>`, or `decision:<ticket>`.
    pub key: String,
    /// `environment` or `decision`.
    pub kind: String,
    pub title: String,
    #[serde(default)]
    pub command: String,
    /// Tickets waiting on the answer (the first is named in the resolve command).
    pub tickets: Vec<String>,
    #[serde(default)]
    pub since_epoch_secs: u64,
    /// A `scope` request: the scope, the paths to add to it and the tier they go to.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub scope: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tier: String,
}

pub const KIND_ENVIRONMENT: &str = "environment";
/// Escalation kind of a ticket stopped by a refused command (never planner-resolvable).
pub const KIND_PERMISSION_DENIED: &str = "permission_denied";
pub const KIND_DECISION: &str = "decision";
/// A command an agent was refused for lack of permission.
pub const KIND_PERMISSION: &str = "permission";
/// Escalation kind of a ticket that needs paths outside its scope (never planner-resolvable).
pub const KIND_SCOPE_TOO_NARROW: &str = "scope_too_narrow";
/// A ticket that needs files its scope does not give it.
pub const KIND_SCOPE: &str = "scope";
/// Key prefix of a scope request (`scope:<ticket>`).
pub const SCOPE_KEY_PREFIX: &str = "scope:";
/// The signal reason prefix an agent uses to ask for paths outside its scope.
pub const SCOPE_REASON_PREFIX: &str = "scope_too_narrow:";
/// Key prefix of a permission request (`permission:<command>`): one card per command.
pub const PERMISSION_KEY_PREFIX: &str = "permission:";

/// Everything a request is built from.
pub(super) struct Spec {
    pub key: String,
    pub kind: &'static str,
    pub title: String,
    pub what: String,
    pub command: String,
    pub evidence: String,
    pub base_evidence: String,
    pub tried: Vec<String>,
    pub options: Vec<HumanOption>,
    pub recommended: usize,
    pub tickets: Vec<String>,
}

/// Numbered options (`1. text`, `2) text`) in an agent's or planner's text, at most three. The
/// recommended one is the line that says so, else the first.
pub(super) fn parse_options(text: &str) -> (Vec<HumanOption>, usize) {
    let mut options = Vec::new();
    let mut recommended = 0usize;
    for line in text.lines() {
        let line = line.trim();
        let digits: String = line.chars().take_while(|c| c.is_ascii_digit()).collect();
        if digits.is_empty() || digits.len() > 1 {
            continue;
        }
        let rest = &line[digits.len()..];
        let Some(rest) = rest.strip_prefix('.').or_else(|| rest.strip_prefix(')')) else {
            continue;
        };
        let label = rest.trim();
        if label.is_empty() || options.len() >= 3 {
            continue;
        }
        if label.to_lowercase().contains("recommended") {
            recommended = options.len() + 1;
        }
        options.push(HumanOption {
            label: label.to_string(),
            detail: String::new(),
        });
    }
    if !options.is_empty() && recommended == 0 {
        recommended = 1;
    }
    (options, recommended)
}

/// Park `ticket_id` for the request `key` (status `awaiting_human`; it stays out of scheduling).
fn park_ticket(rs: &mut RunState, dag: &mut TicketDag, ticket_id: &str, key: &str) {
    if let Some(ts) = rs.tickets.get_mut(ticket_id) {
        ts.status = TicketStatus::AwaitingHuman;
        ts.awaiting_request = Some(key.to_string());
        ts.waiting_for_base = None;
        ts.awaiting_approval = None;
    }
    if let Some(ticket) = dag.tickets.iter_mut().find(|t| t.id == ticket_id) {
        ticket.status = TicketStatus::AwaitingHuman;
    }
}

/// Open the request of `spec`, or add its tickets to the open one with the same key. Returns
/// whether a new card was posted.
pub(super) fn raise(
    workspace_root: &Path,
    rs: &mut RunState,
    dag: &mut TicketDag,
    spec: Spec,
) -> Result<bool, RunnerError> {
    if let Some(open) = rs.human_requests.get(&spec.key).cloned() {
        let mut joined = Vec::new();
        for id in &spec.tickets {
            if !open.tickets.contains(id) {
                joined.push(id.clone());
            }
            park_ticket(rs, dag, id, &spec.key);
        }
        if let Some(req) = rs.human_requests.get_mut(&spec.key) {
            for id in &joined {
                req.tickets.push(id.clone());
            }
        }
        for id in joined {
            post_board(
                workspace_root,
                BoardEntry::new(
                    id.clone(),
                    BoardKind::Comment,
                    ORCHESTRATOR_ROLE,
                    render_note(
                        workspace_root,
                        "board/human-joined",
                        &PromptData::new()
                            .set("ticket", id.clone())
                            .set("subject", spec.key.clone()),
                    ),
                )
                .meta("outcome", "human_request_joined")
                .meta("request", spec.key.clone()),
            );
        }
        let tickets = rs
            .human_requests
            .get(&spec.key)
            .map(|r| r.tickets.clone())
            .unwrap_or_default();
        let mut event = info_event(
            None,
            "escalation",
            rec(
                workspace_root,
                "human_request_joined",
                &[
                    ("ticket", spec.tickets.join(", ")),
                    ("subject", spec.key.clone()),
                ],
            ),
        );
        event
            .message
            .push_str(&format!(" ({})", tickets.join(", ")));
        record_event(workspace_root, rs, event)?;
        return Ok(false);
    }
    for id in &spec.tickets {
        park_ticket(rs, dag, id, &spec.key);
    }
    rs.needs_human
        .entry(spec.key.clone())
        .or_insert_with(|| spec.title.clone());
    let (options, recommended) = if spec.options.is_empty() {
        (Vec::new(), 0)
    } else {
        (
            spec.options.clone(),
            if spec.recommended == 0 {
                0
            } else {
                spec.recommended.clamp(1, 3)
            },
        )
    };
    let rows: Vec<crate::prompts::Row> = options
        .iter()
        .enumerate()
        .map(|(i, o)| {
            crate::prompts::row([
                ("label", o.label.clone()),
                ("detail", o.detail.clone()),
                (
                    "recommended",
                    if i + 1 == recommended { "true" } else { "" }.to_string(),
                ),
            ])
        })
        .collect();
    let first = spec.tickets.first().cloned().unwrap_or_default();
    let body = render_note(
        workspace_root,
        "board/human-request",
        &PromptData::new()
            .flag("is_decision", spec.kind == KIND_DECISION)
            .flag("is_permission", spec.kind == KIND_PERMISSION)
            .flag("is_scope", spec.kind == KIND_SCOPE)
            .set("title", spec.title.clone())
            .set("what", spec.what.trim().to_string())
            .set("command", spec.command.clone())
            .set("evidence", spec.evidence.trim().to_string())
            .set("base_evidence", spec.base_evidence.trim().to_string())
            .list("tried", spec.tried.clone())
            .rows("options", rows)
            .set("tickets", spec.tickets.join(", "))
            .set("ticket", first),
    );
    post_board(
        workspace_root,
        BoardEntry::new(
            spec.key.clone(),
            BoardKind::Decision,
            ORCHESTRATOR_ROLE,
            body,
        )
        .meta("outcome", "human_request")
        .meta("request_kind", spec.kind)
        .meta("request", spec.key.clone())
        .meta("tickets", spec.tickets.clone())
        .meta("recommended", recommended as u64)
        .meta(
            "options",
            options.iter().map(|o| o.label.clone()).collect::<Vec<_>>(),
        ),
    );
    rs.human_requests.insert(
        spec.key.clone(),
        HumanRequest {
            key: spec.key.clone(),
            kind: spec.kind.to_string(),
            title: spec.title.clone(),
            command: spec.command.clone(),
            tickets: spec.tickets.clone(),
            since_epoch_secs: now_epoch_secs(),
            ..HumanRequest::default()
        },
    );
    let event = info_event(
        None,
        "escalation",
        rec(
            workspace_root,
            "human_request_event",
            &[
                ("subject", spec.key.clone()),
                ("title", spec.title.clone()),
                ("tickets", spec.tickets.join(", ")),
            ],
        ),
    );
    record_event(workspace_root, rs, event)?;
    Ok(true)
}

/// Release every ticket of the request `key` (a person answered, or the cause went away): the
/// request, its needs-human entries and its hints are removed; the tickets are requeued with
/// `note`. Returns the released tickets.
pub(crate) fn close(rs: &mut RunState, dag: &mut TicketDag, key: &str, note: &str) -> Vec<String> {
    let tickets: Vec<String> = rs
        .tickets
        .iter()
        .filter(|(_, ts)| ts.awaiting_request.as_deref() == Some(key))
        .map(|(id, _)| id.clone())
        .collect();
    for id in &tickets {
        if let Some(ts) = rs.tickets.get_mut(id) {
            ts.awaiting_request = None;
            ts.scope_guard_hits = 0;
        }
        let _ = resolve_escalation_in_memory(rs, dag, id, note, None);
        rs.replan_attempts.remove(id);
        rs.restricted_passes.remove(id);
        rs.human_hints.remove(id);
    }
    rs.human_requests.remove(key);
    rs.human_hints.remove(key);
    rs.needs_human.remove(key);
    rs.planner_feedback.remove(key);
    // A cause that was a broken integration command is answered too.
    let command: Option<String> = rs
        .base_broken
        .keys()
        .find(|c| base_subject(c) == key)
        .cloned();
    if let Some(command) = command {
        rs.base_broken.remove(&command);
        rs.replan_attempts.remove(key);
        rs.restricted_passes.remove(key);
    }
    tickets
}

/// A permission card answered with option 1 allows the command; option 2 allows everything.
/// Does nothing for any other request key or answer.
pub(super) fn apply_permission_answer(workspace_root: &Path, key: &str, note: &str) {
    if let Some(command) = key.strip_prefix(PERMISSION_KEY_PREFIX) {
        let choice = note.trim().chars().next();
        let applied = match choice {
            Some('1') => crate::permissions::allow_refused_command(workspace_root, command)
                .map(|prefixes| {
                    format!(
                        "Allowed `{}` for agents (prism permissions allow).",
                        prefixes.join("`, `")
                    )
                })
                .unwrap_or_else(|e| format!("Could not allow `{command}`: {e}")),
            Some('2') => crate::permissions::set_mode(
                workspace_root,
                crate::permissions::PermissionMode::AllowEverything,
            )
            .map(|_| {
                format!(
                    "Permission mode set to allow_everything. {}",
                    crate::permissions::ALLOW_EVERYTHING_WARNING
                )
            })
            .unwrap_or_else(|e| format!("Could not change the permission mode: {e}")),
            _ => String::new(),
        };
        if !applied.is_empty() {
            post_board(
                workspace_root,
                BoardEntry::new(
                    key.to_string(),
                    BoardKind::Decision,
                    ORCHESTRATOR_ROLE,
                    applied,
                ),
            );
        }
    }
}

/// A scope request answered with option 1 widens the scope: the paths are added to the request's
/// tier of the scope file (saved and committed), and the waiting ticket folders get the new
/// sparse set. Returns the note the ticket is released with: the person's own words for any other
/// answer, with what was decided in front of them for a scope request.
pub(super) fn apply_scope_answer(
    workspace_root: &Path,
    rs: &RunState,
    dag: &mut TicketDag,
    key: &str,
    note: &str,
) -> String {
    let Some(request) = rs
        .human_requests
        .get(key)
        .filter(|r| r.kind == KIND_SCOPE && !r.scope.is_empty())
    else {
        return note.trim().to_string();
    };
    let paths = request.paths.join(", ");
    let base = |extra: &str| -> Vec<(&'static str, String)> {
        vec![
            ("scope", request.scope.clone()),
            ("paths", paths.clone()),
            ("tier", request.tier.clone()),
            ("extra", extra.to_string()),
            (
                "verb",
                if request.tier == "change" {
                    "change"
                } else {
                    "read"
                }
                .to_string(),
            ),
        ]
    };
    let trimmed = note.trim();
    let extra = trimmed
        .trim_start_matches(|c: char| c.is_ascii_digit())
        .trim_start_matches(['.', ')', ':', ' '])
        .to_string();
    if !trimmed.starts_with('1') {
        return rec(workspace_root, "scope_kept_narrow_note", &base(&extra));
    }
    match widen_scope(workspace_root, rs, request) {
        Ok((sparse, entries)) => {
            // The slice's own write boundary (`owned_paths`) must follow the scope, or the merge
            // gate would put the same files back.
            if request.tier == "change" {
                for ticket in dag
                    .tickets
                    .iter_mut()
                    .filter(|t| request.tickets.contains(&t.id) && !t.owned_paths.is_empty())
                {
                    for entry in &entries {
                        if !ticket.owned_paths.contains(entry) {
                            ticket.owned_paths.push(entry.clone());
                        }
                    }
                }
            }
            let mut pairs = base("");
            pairs.push(("sparse", sparse));
            post_board(
                workspace_root,
                BoardEntry::new(
                    key.to_string(),
                    BoardKind::Decision,
                    ORCHESTRATOR_ROLE,
                    rec(workspace_root, "scope_widen_done", &pairs),
                ),
            );
            let mut text = rec(workspace_root, "scope_widened_note", &base(""));
            if !extra.is_empty() {
                text.push(' ');
                text.push_str(&extra);
            }
            text
        }
        Err(problem) => {
            let mut pairs = base("");
            pairs.push(("problem", problem));
            let text = rec(workspace_root, "scope_widen_failed", &pairs);
            post_board(
                workspace_root,
                BoardEntry::new(
                    key.to_string(),
                    BoardKind::Decision,
                    ORCHESTRATOR_ROLE,
                    text.clone(),
                ),
            );
            text
        }
    }
}

/// Add the request's paths to the scope's tier and save it (the same steps as `prism scope
/// edit`), then give the waiting ticket folders the wider sparse set. Returns a short account of
/// the folders.
fn widen_scope(
    workspace_root: &Path,
    rs: &RunState,
    request: &HumanRequest,
) -> Result<(String, Vec<String>), String> {
    let mut scope = crate::scope::load(workspace_root, &request.scope)?;
    let change = request.tier == "change";
    let mut entries: Vec<String> = Vec::new();
    for path in &request.paths {
        // A scope names what exists: a file the agent wanted to create (change tier) is asked for through the
        // nearest folder that does.
        let mut entry = path.clone();
        while change
            && !entry.is_empty()
            && crate::gitread::head_entry_kind(workspace_root, &entry).is_none()
        {
            entry = entry
                .rsplit_once('/')
                .map(|(p, _)| p.to_string())
                .unwrap_or_default();
        }
        if entry.is_empty() || crate::gitread::head_entry_kind(workspace_root, &entry).is_none() {
            return Err(format!("`{path}` is not in the repository"));
        }
        let covered = if change {
            scope.may_change(&entry)
        } else {
            scope.tier_of(&entry).is_some()
        };
        if !entries.contains(&entry) {
            entries.push(entry.clone());
        }
        let list = if change {
            &mut scope.change
        } else {
            &mut scope.read
        };
        if !covered && !list.contains(&entry) {
            list.push(entry);
        }
    }
    let scope = scope.normalized();
    crate::scope::validate_in(workspace_root, &scope)?;
    crate::scope::save(workspace_root, &scope)?;
    let committed = crate::scope_cli::commit(
        workspace_root,
        &format!(
            "scope: widen {} for {}",
            scope.id,
            request.tickets.join(", ")
        ),
    );
    let config =
        crate::config::PrismConfig::load_from_file(workspace_root.join("prism.config.toml"))
            .map(|c| crate::scope::config_of(&c))
            .unwrap_or_default();
    let set = crate::scope::sparse_set_with(workspace_root, &config, Some(&scope.id))?;
    let mut updated = 0usize;
    if let Some(set) = set {
        for id in &request.tickets {
            let folder = rs
                .tickets
                .get(id)
                .and_then(|t| t.worktree_path.as_deref())
                .map(PathBuf::from)
                .filter(|p| p.is_dir());
            if let Some(folder) = folder {
                crate::worktree::apply_sparse(&folder, &set).map_err(|e| e.to_string())?;
                updated += 1;
            }
        }
    }
    let mut out = format!("{updated} ticket folder(s) updated");
    if committed.is_err() {
        out.push_str("; the scope file is saved but could not be committed");
    }
    Ok((out, entries))
}

/// A person answered through one of the tickets that waits on a request: release them all.
pub(super) fn answer(
    workspace_root: &Path,
    rs: &mut RunState,
    dag: &mut TicketDag,
    ticket_id: &str,
    note: &str,
) -> Result<bool, RunnerError> {
    let Some(key) = rs
        .tickets
        .get(ticket_id)
        .and_then(|ts| ts.awaiting_request.clone())
    else {
        return Ok(false);
    };
    // A permission card answered with option 1 allows the command; option 2 allows everything.
    apply_permission_answer(workspace_root, &key, note);
    let note_owned = apply_scope_answer(workspace_root, rs, dag, &key, note);
    let note = note_owned.as_str();
    let tickets = close(rs, dag, &key, note.trim());
    post_board(
        workspace_root,
        BoardEntry::new(
            key.clone(),
            BoardKind::Decision,
            "human",
            rec(
                workspace_root,
                "human_request_resolved",
                &[
                    ("subject", key.clone()),
                    ("note", note.trim().to_string()),
                    ("tickets", tickets.join(", ")),
                ],
            ),
        ),
    );
    for id in &tickets {
        post_board(
            workspace_root,
            BoardEntry::new(
                id.clone(),
                BoardKind::Decision,
                "human",
                rec(
                    workspace_root,
                    "escalation_resolved",
                    &[
                        (
                            "next_state_id",
                            rs.tickets
                                .get(id)
                                .map(|t| t.state_machine.current_state().id.clone())
                                .unwrap_or_default(),
                        ),
                        ("note", note.trim().to_string()),
                    ],
                ),
            ),
        );
    }
    if rs.status == RunStatus::Blocked {
        rs.status = RunStatus::Paused;
    }
    Ok(true)
}

fn default_environment_options(workspace_root: &Path, command: &str) -> Vec<HumanOption> {
    (1..=3)
        .map(|n| HumanOption {
            label: rec(
                workspace_root,
                &format!("human_option_environment_{n}"),
                &[("command", command.to_string())],
            ),
            detail: String::new(),
        })
        .collect()
}

fn tried_or_default(workspace_root: &Path, hint: Option<&HumanHint>) -> Vec<String> {
    match hint.map(|h| h.tried.clone()).filter(|t| !t.is_empty()) {
        Some(tried) => tried,
        None => vec![rec(workspace_root, "human_request_tried_none", &[])],
    }
}

/// Turn every subject that is now waiting for a person into a request: broken integration
/// commands and host failures (`base:<command>`), environment blockers and decisions of single
/// tickets. A cause that already has an open request gets the new tickets added. With the
/// planner switched off (`planner_enabled` false) subjects the planner would have had one pass at
/// go to a person straight away.
pub(super) fn raise_pending(
    workspace_root: &Path,
    dag_path: &Path,
    state_lock: &Mutex<(RunState, TicketDag)>,
    planner_enabled: bool,
    auto_decide: crate::config::AutoDecide,
    spec_path: &str,
) -> Result<(), RunnerError> {
    let mut guard = lock_state(state_lock);
    let (ref mut rs, ref mut dag) = *guard;
    let mut changed = false;

    // Broken integration commands and host failures.
    let records: Vec<BaseBroken> = rs.base_broken.values().cloned().collect();
    for record in records {
        let subject = base_subject(&record.command);
        if !planner_enabled && !record.handled && !rs.needs_human.contains_key(&subject) {
            mark_needs_human(
                workspace_root,
                rs,
                &PlanSubject::Base(record.command.clone()),
                ORCHESTRATOR_ROLE,
                &rec(workspace_root, "needs_human_planner_off", &[]),
            )?;
            changed = true;
        }
        if !rs.needs_human.contains_key(&subject) {
            continue;
        }
        let waiting: Vec<String> = record
            .tickets
            .iter()
            .filter(|id| {
                rs.tickets.get(*id).is_some_and(|ts| {
                    ts.waiting_for_base.as_deref() == Some(record.command.as_str())
                        && ts.awaiting_request.is_none()
                })
            })
            .cloned()
            .collect();
        if waiting.is_empty() && rs.human_requests.contains_key(&subject) {
            continue;
        }
        let hint = rs.human_hints.get(&subject).cloned();
        let host = record.signature.clone();
        let (title, what) = match &host {
            Some(marker) => (
                rec(
                    workspace_root,
                    "human_request_title_host",
                    &[
                        ("command", record.command.clone()),
                        ("marker", marker.clone()),
                    ],
                ),
                rec(
                    workspace_root,
                    "human_request_what_host",
                    &[("marker", marker.clone())],
                ),
            ),
            None => (
                rec(
                    workspace_root,
                    "human_request_title_base",
                    &[("command", record.command.clone())],
                ),
                rec(
                    workspace_root,
                    "human_request_what_base",
                    &[("command", record.command.clone())],
                ),
            ),
        };
        let (options, recommended) = match hint.as_ref().filter(|h| !h.options.is_empty()) {
            Some(h) => (h.options.clone(), h.recommended),
            None => (
                default_environment_options(workspace_root, &record.command),
                1,
            ),
        };
        let base_evidence = if record.reproduced {
            record.base_output.clone()
        } else {
            rec(workspace_root, "human_request_not_reproduced", &[])
        };
        let tickets = if waiting.is_empty() {
            record.tickets.clone()
        } else {
            waiting
        };
        raise(
            workspace_root,
            rs,
            dag,
            Spec {
                key: subject,
                kind: KIND_ENVIRONMENT,
                title,
                what,
                command: record.command.clone(),
                evidence: record.ticket_output.clone(),
                base_evidence,
                tried: tried_or_default(workspace_root, hint.as_ref()),
                options,
                recommended,
                tickets,
            },
        )?;
        changed = true;
    }

    // Single tickets: an environment blocker or a decision that went to a person.
    let candidates: Vec<(String, String, String)> = dag
        .tickets
        .iter()
        .filter(|t| t.status == TicketStatus::Blocked)
        .filter_map(|t| {
            let ts = rs.tickets.get(&t.id)?;
            let esc = ts.escalation.as_ref().filter(|e| !e.resolved)?;
            Some((t.id.clone(), esc.kind.clone(), esc.reason.clone()))
        })
        .collect();
    let markers = crate::screening::Markers::load(workspace_root);
    for (id, kind, reason) in candidates {
        let wants_human = rs.needs_human.contains_key(&id)
            || (!planner_enabled && kind == crate::screening::KIND_DECISION);
        if !wants_human
            || rs
                .tickets
                .get(&id)
                .is_some_and(|t| t.awaiting_request.is_some())
        {
            continue;
        }
        let hint = rs.human_hints.get(&id).cloned();
        match kind.as_str() {
            crate::screening::KIND_ENVIRONMENT_BLOCKER => {
                let key = match markers.find_host_error(&reason) {
                    Some(sig) => format!("env:{sig}"),
                    None => format!("env:{id}"),
                };
                let (options, recommended) = match hint.as_ref().filter(|h| !h.options.is_empty()) {
                    Some(h) => (h.options.clone(), h.recommended),
                    None => (default_environment_options(workspace_root, &id), 1),
                };
                raise(
                    workspace_root,
                    rs,
                    dag,
                    Spec {
                        title: crate::board::clip(reason.trim(), 160),
                        what: rec(
                            workspace_root,
                            "human_request_what_environment",
                            &[("reason", reason.trim().to_string())],
                        ),
                        key,
                        kind: KIND_ENVIRONMENT,
                        command: String::new(),
                        evidence: String::new(),
                        base_evidence: String::new(),
                        tried: tried_or_default(workspace_root, hint.as_ref()),
                        options,
                        recommended,
                        tickets: vec![id.clone()],
                    },
                )?;
                changed = true;
            }
            KIND_PERMISSION_DENIED => {
                let command = hint
                    .as_ref()
                    .map(|h| h.command.clone())
                    .filter(|c| !c.is_empty())
                    .unwrap_or_else(|| id.clone());
                let options = (1..=3)
                    .map(|n| HumanOption {
                        label: rec(
                            workspace_root,
                            &format!("human_option_permission_{n}"),
                            &[("command", command.clone())],
                        ),
                        detail: String::new(),
                    })
                    .collect();
                raise(
                    workspace_root,
                    rs,
                    dag,
                    Spec {
                        title: rec(
                            workspace_root,
                            "human_request_title_permission",
                            &[("command", command.clone())],
                        ),
                        what: {
                            let what = rec(
                                workspace_root,
                                "human_request_what_permission",
                                &[("command", command.clone())],
                            );
                            match hint.as_ref().map(|h| h.skipped.clone()) {
                                Some(skipped) if !skipped.is_empty() => format!(
                                    "{what} {}",
                                    rec(
                                        workspace_root,
                                        "human_request_permission_skipped",
                                        &[("skipped", skipped)],
                                    )
                                ),
                                _ => what,
                            }
                        },
                        key: format!("{PERMISSION_KEY_PREFIX}{command}"),
                        kind: KIND_PERMISSION,
                        command: command.clone(),
                        evidence: String::new(),
                        base_evidence: String::new(),
                        tried: vec![rec(workspace_root, "human_request_tried_permission", &[])],
                        options,
                        recommended: 1,
                        tickets: vec![id.clone()],
                    },
                )?;
                changed = true;
            }
            KIND_SCOPE_TOO_NARROW => {
                let hint = hint.unwrap_or_default();
                let paths = hint.paths.join(", ");
                let scope_id = rs
                    .tickets
                    .get(&id)
                    .and_then(|_| dag.tickets.iter().find(|t| t.id == id))
                    .and_then(|t| t.scope.clone())
                    .unwrap_or_default();
                let tier = if hint.tier.is_empty() {
                    "read".to_string()
                } else {
                    hint.tier.clone()
                };
                let pairs = |extra: &[(&'static str, String)]| -> Vec<(&'static str, String)> {
                    let mut v = vec![
                        ("ticket", id.clone()),
                        ("scope", scope_id.clone()),
                        ("paths", paths.clone()),
                        ("tier", tier.clone()),
                    ];
                    v.extend(extra.iter().cloned());
                    v
                };
                let key = format!("{SCOPE_KEY_PREFIX}{id}");
                let raised = raise(
                    workspace_root,
                    rs,
                    dag,
                    Spec {
                        title: rec(workspace_root, "human_request_title_scope", &pairs(&[])),
                        what: rec(
                            workspace_root,
                            "human_request_what_scope",
                            &pairs(&[("reason", reason.trim().to_string())]),
                        ),
                        key: key.clone(),
                        kind: KIND_SCOPE,
                        command: paths.clone(),
                        evidence: String::new(),
                        base_evidence: String::new(),
                        tried: vec![rec(workspace_root, "human_request_tried_scope", &[])],
                        options: (1..=2)
                            .map(|n| HumanOption {
                                label: rec(
                                    workspace_root,
                                    &format!("human_option_scope_{n}"),
                                    &pairs(&[]),
                                ),
                                detail: String::new(),
                            })
                            .collect(),
                        recommended: 1,
                        tickets: vec![id.clone()],
                    },
                )?;
                if let Some(request) = rs.human_requests.get_mut(&key) {
                    request.scope = scope_id;
                    request.paths = hint.paths.clone();
                    request.tier = tier;
                }
                changed = changed || raised;
            }
            crate::screening::KIND_DECISION => {
                // A decision with a recommended option is applied by PRISM itself.
                // At most once per ticket: a ticket that asks again was not helped by the choice.
                if auto_decide == crate::config::AutoDecide::Recommended
                    && !rs.auto_decisions.iter().any(|d| d.ticket_id == id)
                {
                    let (mut options, mut recommended) = parse_options(&reason);
                    let mut explicit = options
                        .iter()
                        .any(|o| o.label.to_lowercase().contains("recommended"));
                    if let Some(h) = hint.as_ref().filter(|h| !h.options.is_empty()) {
                        options = h.options.clone();
                        recommended = h.recommended;
                        explicit = h.explicit;
                    }
                    if explicit && (1..=options.len()).contains(&recommended) {
                        super::decide::apply_recommended(
                            workspace_root,
                            spec_path,
                            rs,
                            dag,
                            &id,
                            &reason,
                            (&options, recommended),
                        )?;
                        changed = true;
                        continue;
                    }
                }
                if !rs.needs_human.contains_key(&id) {
                    mark_needs_human(
                        workspace_root,
                        rs,
                        &PlanSubject::Ticket(id.clone()),
                        ORCHESTRATOR_ROLE,
                        &rec(workspace_root, "needs_human_planner_off", &[]),
                    )?;
                }
                let (mut options, mut recommended) = parse_options(&reason);
                if let Some(h) = hint.as_ref().filter(|h| !h.options.is_empty()) {
                    options = h.options.clone();
                    recommended = h.recommended;
                }
                if options.is_empty() {
                    options = vec![HumanOption {
                        label: rec(workspace_root, "human_option_decision_1", &[]),
                        detail: String::new(),
                    }];
                    recommended = 0;
                }
                raise(
                    workspace_root,
                    rs,
                    dag,
                    Spec {
                        title: rec(
                            workspace_root,
                            "human_request_title_decision",
                            &[("ticket", id.clone())],
                        ),
                        what: rec(
                            workspace_root,
                            "human_request_what_decision",
                            &[("reason", reason.trim().to_string())],
                        ),
                        key: format!("decision:{id}"),
                        kind: KIND_DECISION,
                        command: String::new(),
                        evidence: String::new(),
                        base_evidence: String::new(),
                        tried: tried_or_default(workspace_root, hint.as_ref()),
                        options,
                        recommended,
                        tickets: vec![id.clone()],
                    },
                )?;
                changed = true;
            }
            _ => {}
        }
    }

    if changed {
        rs.updated_at_epoch_secs = now_epoch_secs();
        save_run_state(workspace_root, rs)?;
        dag.save_to_file(dag_path)?;
    }
    Ok(())
}
