//! What the app shows about add-on packs: the Add-ons list in Settings, a human gate's brief, and
//! a ticket's required evidence. Everything here reads; the one write is [`approve_addon`], the
//! button a person presses (an agent never reaches it: it is not a command-line action).

use crate::config::{EvidenceSpec, PrismConfig};
use crate::pack_run;
use crate::packs::{self, PackSession, Trust, TrustStore};
use prism_pack_sdk::DigestRequest;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// One installed pack, as the Add-ons list shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Addon {
    pub id: String,
    pub version: String,
    pub dir: String,
    /// `exe`, `user` or `project`.
    pub source: String,
    /// The pack folder carries a `SIGNATURE` file. A signature names the publisher; it never
    /// replaces a person's approval.
    pub signed: bool,
    /// `approved`, `new` (never approved) or `changed` (edited since it was approved).
    pub trust: String,
    /// Approved and used by this project: PRISM calls it.
    pub on: bool,
}

/// The packs installed for the project at `workspace_root`.
pub fn list_addons(workspace_root: Option<&Path>) -> Vec<Addon> {
    let found = packs::discover_standard(workspace_root);
    let store = TrustStore::standard();
    let used = workspace_root
        .and_then(|r| PrismConfig::load_from_file(r.join("prism.config.toml")).ok())
        .map(|c| pack_run::used_packs(&c))
        .unwrap_or_default();
    found
        .packs
        .iter()
        .map(|p| {
            let trust = match store.as_ref().map(|s| s.check(p)) {
                Some(Trust::Trusted) => "approved",
                Some(Trust::Changed { .. }) => "changed",
                _ => "new",
            };
            Addon {
                id: p.id.clone(),
                version: p.version.clone(),
                dir: p.dir.display().to_string(),
                source: format!("{:?}", p.source).to_lowercase(),
                signed: p.dir.join("SIGNATURE").is_file(),
                trust: trust.to_string(),
                on: trust == "approved" && used.contains(&p.id),
            }
        })
        .collect()
}

/// Pin the pack as it is now. Only the app's Approve button calls this.
pub fn approve_addon(workspace_root: Option<&Path>, id: &str) -> Result<Addon, String> {
    let found = packs::discover_standard(workspace_root);
    let pack = found
        .get(id)
        .ok_or_else(|| format!("no add-on `{id}` is installed"))?;
    TrustStore::standard()
        .ok_or("PRISM cannot find your user folder to keep approvals in")?
        .approve(pack)
        .map_err(|e| format!("could not save the approval: {e}"))?;
    list_addons(workspace_root)
        .into_iter()
        .find(|a| a.id == id)
        .ok_or_else(|| "the add-on vanished".to_string())
}

/// A human gate's brief: the file's text, and what the pack's `brief` digest adds.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GateBrief {
    pub text: String,
    pub summary: String,
}

/// One required evidence file of a flow, for Details.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvidenceRow {
    pub name: String,
    pub path: String,
    /// `present` or `missing`.
    pub status: String,
    /// The pack digest's one line (empty without a digest or an approved pack).
    pub summary: String,
}

const MAX_BRIEF_CHARS: usize = 20_000;

fn expand(path: &str, ticket: &str) -> String {
    path.replace("{ticket}", ticket)
}

/// Where a ticket's file is: its worktree first (it may not be merged yet), else the project.
fn locate(workspace_root: &Path, worktree: Option<&str>, rel: &str) -> Option<PathBuf> {
    let rel = rel.trim().trim_start_matches("./");
    if rel.is_empty() || !packs::is_inside_pack(rel) {
        return None;
    }
    worktree
        .map(|w| Path::new(w).join(rel))
        .into_iter()
        .chain(std::iter::once(workspace_root.join(rel)))
        .find(|p| p.is_file())
}

fn digest_summary(
    workspace_root: &Path,
    pack: &str,
    kind: &str,
    file: Option<&Path>,
) -> Option<String> {
    let found = packs::discover_standard(Some(workspace_root));
    let mut session = PackSession::new(found.get(pack)?.clone(), TrustStore::standard()?);
    if !session.check_trust() {
        return None;
    }
    let request = DigestRequest {
        kind: kind.to_string(),
        exit_code: None,
        paths: file
            .map(|f| vec![f.display().to_string()])
            .unwrap_or_default(),
    };
    let reply = pack_run::digest_with(&mut session, &request).ok()?;
    let text = reply.summary.trim().to_string();
    (!text.is_empty()).then_some(text)
}

struct TicketView {
    config: PrismConfig,
    flow: Option<String>,
    gate: Option<String>,
    worktree: Option<String>,
}

fn view(workspace_root: &Path, ticket_id: &str) -> Option<TicketView> {
    let config = PrismConfig::load_from_file(workspace_root.join("prism.config.toml")).ok()?;
    let dag =
        crate::dag::TicketDag::load_from_file(crate::runner::default_dag_path(workspace_root))
            .ok()?;
    let ticket = dag.tickets.iter().find(|t| t.id == ticket_id)?;
    let ts = crate::runner::load_run_state(workspace_root)
        .ok()
        .flatten()
        .and_then(|rs| rs.tickets.get(ticket_id).cloned());
    Some(TicketView {
        config,
        flow: ticket.flow.clone(),
        gate: ts.as_ref().and_then(|t| t.awaiting_approval.clone()),
        worktree: ts.and_then(|t| t.worktree_path),
    })
}

/// The brief of the human gate `ticket_id` is waiting at, when the gate's state names one and the
/// file exists. `None` for an ordinary gate: the card is then exactly what it was.
pub fn gate_brief(workspace_root: &Path, ticket_id: &str) -> Option<GateBrief> {
    let v = view(workspace_root, ticket_id)?;
    let gate_id = v.gate.as_deref()?;
    let machine = v.config.state_machines.flow(v.flow.as_deref());
    let state = machine.states.iter().find(|s| s.id == gate_id)?;
    let rel = expand(state.brief.as_deref()?, ticket_id);
    let file = locate(workspace_root, v.worktree.as_deref(), &rel)?;
    let mut text = std::fs::read_to_string(&file).ok()?;
    if text.chars().count() > MAX_BRIEF_CHARS {
        text = text.chars().take(MAX_BRIEF_CHARS).collect::<String>() + "\n\n(cut here)";
    }
    let summary = state
        .digest
        .as_ref()
        .filter(|d| d.kind == "brief")
        .and_then(|d| digest_summary(workspace_root, &d.pack, "brief", Some(&file)))
        .unwrap_or_default();
    Some(GateBrief { text, summary })
}

/// The evidence the ticket's flow requires, with each file's status and digest line. Empty for a
/// flow that declares none, so Details shows no evidence section.
pub fn ticket_evidence(workspace_root: &Path, ticket_id: &str) -> Vec<EvidenceRow> {
    let Some(v) = view(workspace_root, ticket_id) else {
        return Vec::new();
    };
    let specs: &[EvidenceSpec] = &v.config.state_machines.flow(v.flow.as_deref()).evidence;
    specs
        .iter()
        .map(|spec| {
            let rel = expand(&spec.path, ticket_id);
            let file = locate(workspace_root, v.worktree.as_deref(), &rel);
            let summary = match (&file, &spec.digest) {
                (Some(f), Some(d)) => {
                    digest_summary(workspace_root, &d.pack, &d.kind, Some(f)).unwrap_or_default()
                }
                _ => String::new(),
            };
            EvidenceRow {
                name: spec.name.clone(),
                path: rel,
                status: if file.is_some() { "present" } else { "missing" }.to_string(),
                summary,
            }
        })
        .collect()
}

/// A card that asks for approval goes away once a person approved: the run state keeps it until
/// the next run, the window does not show it.
pub fn prune_approved_alerts(
    alerts: &mut std::collections::BTreeMap<String, pack_run::PackAlert>,
    workspace_root: &Path,
) {
    if alerts.is_empty() {
        return;
    }
    let addons = list_addons(Some(workspace_root));
    alerts.retain(|id, alert| {
        alert.kind == "pack_failing"
            || addons
                .iter()
                .find(|a| &a.id == id)
                .is_none_or(|a| a.trust != "approved")
    });
}
