//! `prism pack install <pack> [--param name=value]...`: put a pack's flows into the project.
//!
//! A pack ships its flows as workflow template folders (`workflows/<id>/workflow.toml`, written as
//! `[state_machines.implementation]` with `{{parameters}}`). Installing renders each one with the
//! setup answers and places it: the pack's default flow becomes the project's default flow
//! (`[state_machines.implementation]`), every other flow becomes `[state_machines.flows.<id>]`.
//! The agent files of the templates go to `.prism/agents/` (never over a file the project has),
//! the pack's experts get `[roles."<expert>"]` entries on their tier (`fast`, `planning` or
//! `high_stakes`; an entry a person wrote is kept), and the pack is added to `[packs] active`.
//! The pack must be approved: installing asks it to describe itself.

use crate::config::{PacksConfig, PrismConfig};
use crate::packs::{self, TrustStore};
use crate::workflow::{self, Origin};
use std::collections::BTreeMap;
use std::path::Path;

/// What an install did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Installed {
    pub default_flow: Option<String>,
    pub flows: Vec<String>,
    pub skipped: Vec<String>,
    pub roles: Vec<String>,
    pub agent_files: Vec<String>,
}

/// Pass each answer on to the names it also sets (`also_sets` of a setup question).
fn with_also_sets(
    described: &prism_pack_sdk::Describe,
    params: &BTreeMap<String, Vec<String>>,
) -> BTreeMap<String, Vec<String>> {
    let mut out = params.clone();
    for q in described
        .extra
        .get("questions")
        .and_then(|q| q.as_array())
        .into_iter()
        .flatten()
    {
        let key = q.get("key").and_then(|k| k.as_str()).unwrap_or("");
        let Some(values) = params.get(key) else {
            continue;
        };
        for other in q
            .get("also_sets")
            .and_then(|a| a.as_array())
            .into_iter()
            .flatten()
            .filter_map(|o| o.as_str())
        {
            out.entry(other.to_string())
                .or_insert_with(|| values.clone());
        }
    }
    out
}

/// The answer of a setup question: given, else the question's default.
fn answer(
    described: &prism_pack_sdk::Describe,
    params: &BTreeMap<String, Vec<String>>,
    key: &str,
) -> String {
    if let Some(v) = params.get(key).and_then(|v| v.first()) {
        return v.clone();
    }
    described
        .extra
        .get("questions")
        .and_then(|q| q.as_array())
        .into_iter()
        .flatten()
        .find(|q| q.get("key").and_then(|k| k.as_str()) == Some(key))
        .and_then(|q| q.get("default").and_then(|d| d.as_str()))
        .unwrap_or("")
        .to_string()
}

/// Make sure the tier aliases roles use resolve to a model. `high_stakes` is the tier of the
/// careful reviewer: the `high_stakes_review` role's model when there is one, else `planning`.
fn ensure_tier_alias(config: &mut PrismConfig, tier: &str) {
    if config.resolve_model_alias(tier) != tier {
        return;
    }
    let target = match tier {
        "fast" => config.planning.default_execution_model.clone(),
        "high_stakes" => config
            .roles
            .get(crate::agents::HIGH_STAKES_ROLE)
            .and_then(|r| r.model.clone())
            .map(|m| config.resolve_model_alias(&m))
            .unwrap_or_else(|| {
                let planning = config.resolve_model_alias("planning");
                if planning == "planning" {
                    config.planning.default_model.clone()
                } else {
                    planning
                }
            }),
        _ => config.planning.default_model.clone(),
    };
    if target.trim().is_empty() {
        return;
    }
    config
        .models
        .get_or_insert_with(Default::default)
        .aliases
        .insert(tier.to_string(), target);
}

/// Install the flows and experts of `pack_id` into the project at `workspace_root`.
pub fn install(
    workspace_root: &Path,
    pack_id: &str,
    params: &BTreeMap<String, Vec<String>>,
) -> Result<Installed, String> {
    let found = packs::discover_standard(Some(workspace_root));
    let pack = found
        .get(pack_id)
        .ok_or_else(|| format!("no pack `{pack_id}` found; `prism pack list` shows them"))?
        .clone();
    let store =
        TrustStore::standard().ok_or("cannot find your user folder to keep approvals in")?;
    let mut session = packs::PackSession::new(pack.clone(), store);
    if !session.check_trust() {
        return Err(format!(
            "the add-on `{pack_id}` is not approved (or changed since): a person approves it in Settings or with `prism pack approve {pack_id}`, then install it"
        ));
    }
    let described = session
        .describe()
        .map_err(|e| format!("the add-on `{pack_id}` could not describe itself: {e:?}"))?;
    let params = with_also_sets(&described, params);

    let config_path = workspace_root.join("prism.config.toml");
    let mut config = PrismConfig::load_from_file(&config_path).map_err(|e| e.to_string())?;
    let gate = workflow::project_gate_commands(workspace_root, &config);
    let mut done = Installed::default();

    for flow in &described.flows {
        let when_ok = flow
            .installed_when
            .iter()
            .all(|(k, v)| &answer(&described, &params, k) == v);
        if !when_ok {
            done.skipped.push(flow.id.clone());
            continue;
        }
        if flow.workflow.trim().is_empty() || !packs::is_inside_pack(&flow.workflow) {
            return Err(format!(
                "flow `{}` names no workflow folder inside the pack",
                flow.id
            ));
        }
        let folder = pack.dir.join(flow.workflow.replace('\\', "/"));
        let toml_text = std::fs::read_to_string(folder.join("workflow.toml"))
            .map_err(|e| format!("flow `{}`: no workflow.toml ({e})", flow.id))?;
        let mut agents = Vec::new();
        if let Ok(entries) = std::fs::read_dir(folder.join("agents")) {
            let mut entries: Vec<_> = entries.flatten().collect();
            entries.sort_by_key(|e| e.file_name());
            for e in entries {
                if let Ok(text) = std::fs::read_to_string(e.path()) {
                    agents.push((e.file_name().to_string_lossy().into_owned(), text));
                }
            }
        }
        let readme = std::fs::read_to_string(folder.join("README.md")).unwrap_or_default();
        let folder_name = folder
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let wf =
            workflow::parse_workflow(&folder_name, &toml_text, readme, agents, Origin::Workspace)
                .map_err(|p| format!("flow `{}`: {}", flow.id, p.join("; ")))?;
        // Only the answers this template has a parameter for.
        let given: BTreeMap<String, Vec<String>> = params
            .iter()
            .filter(|(k, _)| wf.spec.parameters.iter().any(|p| &p.name == *k))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let values = workflow::resolve_params(&wf.spec, &given, &gate)
            .map_err(|e| format!("flow `{}`: {e}", flow.id))?;
        if flow.default {
            workflow::apply_to_config(&mut config, &wf, &values).map_err(|e| e.to_string())?;
            done.default_flow = Some(flow.id.clone());
        } else {
            workflow::apply_as_flow(&mut config, &wf, &values);
        }
        let (written, _kept) =
            workflow::write_agent_files(workspace_root, &wf).map_err(|e| e.to_string())?;
        done.agent_files.extend(written);
        done.flows.push(flow.id.clone());
    }

    // Experts: a role entry on their tier, unless a person already wrote one.
    for (id, tier, _base) in described.experts() {
        let tier = if tier.trim().is_empty() {
            "planning".to_string()
        } else {
            tier
        };
        ensure_tier_alias(&mut config, &tier);
        let harness = config.harness.active.clone();
        let entry = config.roles.entry(id.clone()).or_default();
        if entry.model.is_none() {
            entry.model = Some(tier);
            if entry.harness.is_none() {
                entry.harness = Some(harness);
            }
            done.roles.push(id);
        }
    }

    let active = config.packs.get_or_insert_with(PacksConfig::default);
    if !active.active.iter().any(|a| a == pack_id) {
        active.active.push(pack_id.to_string());
    }
    config
        .save_to_file(&config_path)
        .map_err(|e| e.to_string())?;
    Ok(done)
}

impl Installed {
    pub fn text(&self, pack: &str) -> String {
        let mut out = format!("Installed `{pack}`.\n");
        if let Some(d) = &self.default_flow {
            out.push_str(&format!("  Default flow: {d}\n"));
        }
        let extra: Vec<&str> = self
            .flows
            .iter()
            .filter(|f| Some(*f) != self.default_flow.as_ref())
            .map(String::as_str)
            .collect();
        if !extra.is_empty() {
            out.push_str(&format!("  Flows: {}\n", extra.join(", ")));
        }
        if !self.skipped.is_empty() {
            out.push_str(&format!(
                "  Not installed (setup answers say so): {}\n",
                self.skipped.join(", ")
            ));
        }
        out.push_str(&format!("  Experts given a role: {}\n", self.roles.len()));
        out.push_str(&format!(
            "  Agent files written: {}\n",
            self.agent_files.len()
        ));
        out
    }
}
