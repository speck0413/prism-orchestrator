//! Workflow templates: implementation state machines kept as data.
//!
//! A template is a folder `<id>/` holding `workflow.toml` (what it is, where it comes from, the
//! `[state_machines.implementation]` block, role defaults, runner overrides and the parameters
//! the user fills), `README.md` and `agents/*.md` (the role instructions its states use). The
//! factory templates are compiled into the binary (see `build.rs`) and are used only to populate
//! missing files and for an explicit restore. Lookup order: the user-level folder
//! (`~/.config/prism/workflows/`), then the workspace's `.prism/workflows/`, then the compiled
//! factory templates. Rust selects, validates, applies and saves; the flows themselves are data.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::config::{PrismConfig, RoleConfig, RunnerConfig};
use crate::prompts;
use crate::state_machine::{
    fail_target_index, is_repair_step, OnExhausted, StateDefinition, StateScope, StepKind,
    TestStrategy,
};

/// Workspace-relative folder of the workflow templates.
pub const WORKFLOWS_REL_DIR: &str = ".prism/workflows";

/// Workspace-relative file recording the template last applied (never committed).
pub const APPLIED_REL_PATH: &str = ".prism/state/workflow.json";

/// Template used when none is chosen.
pub const DEFAULT_WORKFLOW: &str = "prism-e2e";

/// Environment variable that replaces the user-level template folder.
pub const USER_DIR_ENV: &str = "PRISM_WORKFLOWS_DIR";

const MAX_FILE_BYTES: usize = 1 << 20;
const MAX_FILES: usize = 64;

mod factory {
    include!(concat!(env!("OUT_DIR"), "/factory_workflows.rs"));
}

#[derive(Debug, Error)]
pub enum WorkflowError {
    #[error("no workflow `{id}`; available: {available}")]
    Unknown { id: String, available: String },
    #[error("workflow `{id}` is not valid:\n  - {}", .problems.join("\n  - "))]
    Invalid { id: String, problems: Vec<String> },
    #[error("invalid workflow parameters:\n  - {}", .0.join("\n  - "))]
    Params(Vec<String>),
    #[error("a run is active (process {0}); stop it before changing the workflow")]
    RunActive(u32),
    #[error("{0}")]
    Exists(String),
    #[error("{0}")]
    Import(String),
    #[error("{0}")]
    Io(String),
}

fn io(context: impl Into<String>) -> impl FnOnce(std::io::Error) -> WorkflowError {
    let context = context.into();
    move |e| WorkflowError::Io(format!("{context}: {e}"))
}

// ---------------------------------------------------------------------------------------------
// The template format
// ---------------------------------------------------------------------------------------------

/// Where a template comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceRef {
    pub title: String,
    #[serde(default)]
    pub url: String,
}

/// A value the user fills when applying a template.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParamDef {
    pub name: String,
    /// `command` (one shell command) or `commands` (a list).
    #[serde(rename = "type", default = "default_param_kind")]
    pub kind: String,
    #[serde(default)]
    pub description: String,
    /// Take the default from the project's gate commands (`gate_commands`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_from: Option<String>,
    /// Fixed default: a string for `command`, a list of strings for `commands`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<toml::Value>,
    /// An optional parameter may be left empty (its commands are then simply not run).
    #[serde(default)]
    pub optional: bool,
}

fn default_param_kind() -> String {
    "command".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Machines {
    pub implementation: crate::config::SingleStateMachineConfig,
    /// Extra flows (`[state_machines.flows.<id>]`), keyed by id. Their commands take the same
    /// `{{parameter}}` placeholders as the default flow's.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub flows: BTreeMap<String, crate::config::SingleStateMachineConfig>,
}

/// The parsed `workflow.toml`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkflowSpec {
    pub id: String,
    pub name: String,
    pub description: String,
    pub best_for: String,
    /// Sets `[planning].test_strategy` (a hint for how slices are written) when applied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub test_strategy: Option<TestStrategy>,
    /// What is taken from the source vs adapted for PRISM.
    #[serde(default)]
    pub attribution_note: String,
    /// Role -> `planning` | `fast`: the user's own planning and fast models apply.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub roles: BTreeMap<String, String>,
    /// `[runner]` keys this flow overrides.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub runner: BTreeMap<String, toml::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parameters: Vec<ParamDef>,
    pub state_machines: Machines,
}

impl WorkflowSpec {
    pub fn states(&self) -> &[StateDefinition] {
        &self.state_machines.implementation.states
    }
}

/// Keys a `[[state_machines.implementation.states]]` table may have.
pub const STATE_KEYS: &[&str] = &[
    "id",
    "label",
    "agent_spec",
    "required_commands",
    "model",
    "role",
    "required_failing_commands",
    "kind",
    "rework_target",
    "merge_gate",
    "scope",
    "resumable",
    "on_fail",
    "max_rounds",
    "on_exhausted",
    "description",
    "expert",
    "timeout_secs",
    "digest",
    "brief",
];

/// Where a template was read from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// Compiled into PRISM.
    Factory,
    /// The workspace's `.prism/workflows/<id>/`.
    Workspace,
    /// The user-level folder.
    User,
}

impl Origin {
    pub fn as_str(&self) -> &'static str {
        match self {
            Origin::Factory => "factory",
            Origin::Workspace => "workspace",
            Origin::User => "user",
        }
    }
}

/// A loaded template.
#[derive(Debug, Clone)]
pub struct Workflow {
    pub spec: WorkflowSpec,
    pub toml_text: String,
    pub readme: String,
    /// `(file name, text)` of `agents/*.md`.
    pub agents: Vec<(String, String)>,
    pub origin: Origin,
}

/// Every template available, and the folders that could not be read.
#[derive(Debug, Clone, Default)]
pub struct Registry {
    pub workflows: Vec<Workflow>,
    /// `(folder, problem)`.
    pub problems: Vec<(String, String)>,
}

impl Registry {
    pub fn ids(&self) -> Vec<String> {
        self.workflows.iter().map(|w| w.spec.id.clone()).collect()
    }

    pub fn get(&self, id: &str) -> Result<&Workflow, WorkflowError> {
        if let Some(w) = self.workflows.iter().find(|w| w.spec.id == id) {
            return Ok(w);
        }
        if let Some((_, problem)) = self.problems.iter().find(|(f, _)| f == id) {
            return Err(WorkflowError::Invalid {
                id: id.to_string(),
                problems: vec![problem.clone()],
            });
        }
        Err(WorkflowError::Unknown {
            id: id.to_string(),
            available: self.ids().join(", "),
        })
    }
}

/// Where the user-level templates live: `$PRISM_WORKFLOWS_DIR`, else
/// `$XDG_CONFIG_HOME/prism/workflows`, else `~/.config/prism/workflows`.
pub fn default_user_dir() -> Option<PathBuf> {
    let non_empty = |key: &str| std::env::var_os(key).filter(|v| !v.is_empty());
    if let Some(dir) = non_empty(USER_DIR_ENV) {
        return Some(PathBuf::from(dir));
    }
    if let Some(dir) = non_empty("XDG_CONFIG_HOME") {
        return Some(PathBuf::from(dir).join("prism").join("workflows"));
    }
    non_empty("HOME").map(|h| PathBuf::from(h).join(".config/prism/workflows"))
}

// ---------------------------------------------------------------------------------------------
// Parsing and validation
// ---------------------------------------------------------------------------------------------

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !id.starts_with('-')
}

fn valid_ident(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn valid_agent_file(name: &str) -> bool {
    name.ends_with(".md")
        && name.len() > 3
        && name.len() <= 80
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// `{{name}}` occurrences of a command string.
fn command_placeholders(text: &str) -> Vec<String> {
    prompts::placeholders(text)
}

fn state_keys_problems(text: &str) -> Vec<String> {
    let Ok(value) = toml::from_str::<toml::Value>(text) else {
        return Vec::new();
    };
    let machines = value.get("state_machines");
    let mut all_states: Vec<&toml::Value> = machines
        .and_then(|m| m.get("implementation"))
        .and_then(|m| m.get("states"))
        .and_then(|s| s.as_array())
        .into_iter()
        .flatten()
        .collect();
    if let Some(flows) = machines
        .and_then(|m| m.get("flows"))
        .and_then(|f| f.as_table())
    {
        for flow in flows.values() {
            all_states.extend(
                flow.get("states")
                    .and_then(|s| s.as_array())
                    .into_iter()
                    .flatten(),
            );
        }
    }
    let mut problems = Vec::new();
    for (i, state) in all_states.into_iter().enumerate() {
        let Some(table) = state.as_table() else {
            continue;
        };
        let name = table
            .get("id")
            .and_then(|v| v.as_str())
            .map(|s| format!("`{s}`"))
            .unwrap_or_else(|| format!("#{}", i + 1));
        for key in table.keys() {
            if !STATE_KEYS.contains(&key.as_str()) {
                problems.push(format!(
                    "state {name} has an unknown key `{key}` (allowed: {})",
                    STATE_KEYS.join(", ")
                ));
            }
        }
    }
    problems
}

/// Substitute resolved parameters into the commands of `states`. A command that is exactly
/// `{{name}}` expands to the parameter's items (none when it is empty); inside a longer command
/// the items are joined with ` && `.
pub fn expand_states(
    states: &[StateDefinition],
    values: &BTreeMap<String, Vec<String>>,
) -> Vec<StateDefinition> {
    let expand = |commands: &[String]| -> Vec<String> {
        let mut out = Vec::new();
        for command in commands {
            let trimmed = command.trim();
            let whole = trimmed
                .strip_prefix("{{")
                .and_then(|r| r.strip_suffix("}}"))
                .map(str::trim)
                .filter(|n| valid_ident(n));
            if let Some(name) = whole {
                out.extend(values.get(name).cloned().unwrap_or_default());
                continue;
            }
            let mut text = command.clone();
            for name in command_placeholders(command) {
                let joined = values
                    .get(&name)
                    .map(|v| v.join(" && "))
                    .unwrap_or_default();
                text = text
                    .replace(&format!("{{{{{name}}}}}"), &joined)
                    .replace(&format!("{{{{ {name} }}}}"), &joined);
            }
            out.push(text);
        }
        out
    };
    states
        .iter()
        .map(|s| {
            let mut s = s.clone();
            s.required_commands = expand(&s.required_commands);
            s.required_failing_commands = expand(&s.required_failing_commands);
            s
        })
        .collect()
}

/// Checks one template: its format, its flow (with the declared defaults filled in), its agent
/// files and its role and runner overrides. Returns every problem found.
pub fn validate(folder: &str, spec: &WorkflowSpec, agents: &[(String, String)]) -> Vec<String> {
    let mut problems = Vec::new();
    if !valid_id(&spec.id) {
        problems.push(format!(
            "`id` must be lowercase letters, digits and hyphens (got `{}`)",
            spec.id
        ));
    } else if spec.id != folder {
        problems.push(format!(
            "`id` is `{}` but the folder is `{folder}`; they must match",
            spec.id
        ));
    }
    for (field, value) in [
        ("name", &spec.name),
        ("description", &spec.description),
        ("best_for", &spec.best_for),
    ] {
        if value.trim().is_empty() {
            problems.push(format!("`{field}` must not be empty"));
        }
    }
    if spec.description.contains('\n') || spec.best_for.contains('\n') {
        problems.push("`description` and `best_for` are one line".into());
    }
    if let Some(source) = &spec.source {
        if source.title.trim().is_empty() {
            problems.push("`source.title` must not be empty".into());
        }
        let url = source.url.trim();
        let is_http_link = url.starts_with("https://") || url.starts_with("http://");
        if !url.is_empty() && !is_http_link {
            problems.push(format!(
                "`source.url` must be an http(s) link (got `{url}`)"
            ));
        }
    }
    for (role, alias) in &spec.roles {
        if !valid_ident(role) {
            problems.push(format!("role name `{role}` is not snake_case"));
        }
        if role == crate::runner::PLANNER_ROLE {
            problems.push("the `planner` role is not part of a workflow".into());
        }
        if !matches!(alias.as_str(), "planning" | "fast") {
            problems.push(format!(
                "role `{role}`: `{alias}` is not one of the aliases `planning` or `fast`"
            ));
        }
    }
    if !spec.runner.is_empty() {
        if let Err(e) = overlay_runner(None, &spec.runner) {
            problems.push(format!("[runner]: {e}"));
        }
    }
    let mut names = BTreeSet::new();
    for param in &spec.parameters {
        if !valid_ident(&param.name) {
            problems.push(format!("parameter `{}` is not snake_case", param.name));
        }
        if !names.insert(param.name.as_str()) {
            problems.push(format!("parameter `{}` is declared twice", param.name));
        }
        if !matches!(param.kind.as_str(), "command" | "commands") {
            problems.push(format!(
                "parameter `{}` has unknown type `{}` (use command or commands)",
                param.name, param.kind
            ));
        }
        if let Some(from) = &param.default_from {
            if from != "gate_commands" {
                problems.push(format!(
                    "parameter `{}`: `default_from` must be `gate_commands`",
                    param.name
                ));
            }
        }
        let default_ok = match (&param.default, param.kind.as_str()) {
            (None, _) => true,
            (Some(toml::Value::String(_)), "command") => true,
            (Some(toml::Value::Array(items)), "commands") => items.iter().all(|i| i.is_str()),
            _ => false,
        };
        if !default_ok {
            problems.push(format!(
                "parameter `{}`: `default` must be a string (command) or a list of strings (commands)",
                param.name
            ));
        }
    }
    let states = spec.states();
    let flow_states = spec
        .state_machines
        .flows
        .values()
        .flat_map(|f| f.states.iter());
    for state in states.iter().chain(flow_states) {
        for command in state
            .required_commands
            .iter()
            .chain(&state.required_failing_commands)
        {
            for name in command_placeholders(command) {
                if !spec.parameters.iter().any(|p| p.name == name) {
                    problems.push(format!(
                        "state `{}`: `{{{{{name}}}}}` is not a declared parameter",
                        state.id
                    ));
                }
            }
        }
    }
    // The flow is checked with every parameter given a stand-in value, so an optional parameter
    // left empty cannot hide a commands step with nothing to run.
    let stand_in: BTreeMap<String, Vec<String>> = spec
        .parameters
        .iter()
        .map(|p| (p.name.clone(), vec![format!("<{}>", p.name)]))
        .collect();
    let expanded = expand_states(states, &stand_in);
    problems.extend(crate::config::flow_problems(&expanded));
    for (id, flow) in &spec.state_machines.flows {
        let expanded = expand_states(&flow.states, &stand_in);
        for problem in crate::config::flow_problems(&expanded) {
            problems.push(format!("flow `{id}`: {problem}"));
        }
        if expanded.iter().any(|s| s.is_milestone_scope()) {
            problems.push(format!(
                "flow `{id}` has a milestone-scope state; only the default flow may"
            ));
        }
    }
    let mut file_names = BTreeSet::new();
    for (name, text) in agents {
        if !valid_agent_file(name) {
            problems.push(format!("agent file `{name}` has an unusable name"));
        }
        if text.trim().is_empty() {
            problems.push(format!("agent file `{name}` is empty"));
        }
        file_names.insert(name.as_str());
    }
    for state in states {
        if let Some(path) = state.agent_spec.as_deref() {
            match path.strip_prefix(prompts::AGENTS_REL_DIR) {
                Some(rest) if rest.starts_with('/') && valid_agent_file(&rest[1..]) => {
                    let file = &rest[1..];
                    if !file_names.contains(file) && prompts::template_def(path).is_none() {
                        problems.push(format!(
                            "state `{}`: agent spec `{path}` is neither in the template's agents/ folder nor a built-in PRISM agent file",
                            state.id
                        ));
                    }
                }
                _ => problems.push(format!(
                    "state `{}`: agent_spec `{path}` must be a file under {}/",
                    state.id,
                    prompts::AGENTS_REL_DIR
                )),
            }
        }
        if state.step_kind() == StepKind::Agent && state.agent_spec.is_none() {
            problems.push(format!(
                "state `{}` is an agent step without agent_spec",
                state.id
            ));
        }
    }
    problems
}

/// Parse and check one template from its files.
pub fn parse_workflow(
    folder: &str,
    toml_text: &str,
    readme: String,
    agents: Vec<(String, String)>,
    origin: Origin,
) -> Result<Workflow, Vec<String>> {
    let key_problems = state_keys_problems(toml_text);
    if !key_problems.is_empty() {
        return Err(key_problems);
    }
    let spec: WorkflowSpec =
        toml::from_str(toml_text).map_err(|e| vec![format!("workflow.toml: {e}")])?;
    let problems = validate(folder, &spec, &agents);
    if !problems.is_empty() {
        return Err(problems);
    }
    Ok(Workflow {
        spec,
        toml_text: toml_text.to_string(),
        readme,
        agents,
        origin,
    })
}

type Bundle = Vec<(String, Vec<u8>)>;

/// Build a template from `(path, bytes)` files whose paths are relative to the template folder.
fn from_bundle(folder: &str, files: &Bundle, origin: Origin) -> Result<Workflow, Vec<String>> {
    let text = |name: &str| {
        files
            .iter()
            .find(|(p, _)| p == name)
            .map(|(_, b)| String::from_utf8_lossy(b).into_owned())
    };
    let toml_text = text("workflow.toml").ok_or_else(|| vec!["no workflow.toml".to_string()])?;
    let mut agents = Vec::new();
    let mut problems = Vec::new();
    for (path, bytes) in files {
        match path.as_str() {
            "workflow.toml" | "README.md" => {}
            other => match other.strip_prefix("agents/") {
                Some(name) if valid_agent_file(name) => {
                    agents.push((name.to_string(), String::from_utf8_lossy(bytes).into_owned()))
                }
                _ => problems.push(format!(
                    "unexpected file `{other}` (a template has workflow.toml, README.md and agents/*.md)"
                )),
            },
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    agents.sort();
    parse_workflow(
        folder,
        &toml_text,
        text("README.md").unwrap_or_default(),
        agents,
        origin,
    )
}

fn read_bundle(dir: &Path) -> std::io::Result<Bundle> {
    fn walk(dir: &Path, base: &Path, out: &mut Bundle) -> std::io::Result<()> {
        let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)?
            .flatten()
            .map(|e| e.path())
            .collect();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                walk(&path, base, out)?;
            } else if let Ok(rel) = path.strip_prefix(base) {
                out.push((
                    rel.to_string_lossy().replace('\\', "/"),
                    std::fs::read(&path)?,
                ));
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out)?;
    Ok(out)
}

fn factory_groups() -> BTreeMap<&'static str, Bundle> {
    let mut groups: BTreeMap<&str, Bundle> = BTreeMap::new();
    for (path, bytes) in factory::FACTORY_WORKFLOW_FILES {
        if let Some((folder, rest)) = path.split_once('/') {
            groups
                .entry(folder)
                .or_default()
                .push((rest.to_string(), bytes.to_vec()));
        }
    }
    groups
}

/// The ids of the factory templates.
pub fn factory_ids() -> Vec<String> {
    factory_groups().keys().map(|s| s.to_string()).collect()
}

/// The factory templates (compiled into the binary).
pub fn factory_registry() -> Registry {
    let mut registry = Registry::default();
    for (folder, files) in factory_groups() {
        match from_bundle(folder, &files, Origin::Factory) {
            Ok(w) => registry.workflows.push(w),
            Err(p) => registry.problems.push((folder.to_string(), p.join("; "))),
        }
    }
    registry.workflows.sort_by(|a, b| a.spec.id.cmp(&b.spec.id));
    registry
}

fn load_folders(base: &Path, origin: Origin, registry: &mut Registry, seen: &mut BTreeSet<String>) {
    let Ok(entries) = std::fs::read_dir(base) else {
        return;
    };
    let mut folders: Vec<String> = entries
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    folders.sort();
    for folder in folders {
        if seen.contains(&folder) {
            continue;
        }
        seen.insert(folder.clone());
        match read_bundle(&base.join(&folder)) {
            Ok(files) => match from_bundle(&folder, &files, origin) {
                Ok(w) => registry.workflows.push(w),
                Err(p) => registry.problems.push((folder, p.join("; "))),
            },
            Err(e) => registry.problems.push((folder, e.to_string())),
        }
    }
}

/// Every template a workspace can use: the user-level folder, then the workspace's folders, then
/// the factory ones nobody has a folder for.
pub fn registry(workspace_root: &Path, user_dir: Option<&Path>) -> Registry {
    let mut registry = Registry::default();
    let mut seen = BTreeSet::new();
    if let Some(dir) = user_dir {
        load_folders(dir, Origin::User, &mut registry, &mut seen);
    }
    load_folders(
        &workspace_root.join(WORKFLOWS_REL_DIR),
        Origin::Workspace,
        &mut registry,
        &mut seen,
    );
    let factory = factory_registry();
    for w in factory.workflows {
        if !seen.contains(&w.spec.id) {
            registry.workflows.push(w);
        }
    }
    for (folder, problem) in factory.problems {
        if !seen.contains(&folder) {
            registry.problems.push((folder, problem));
        }
    }
    registry.workflows.sort_by(|a, b| a.spec.id.cmp(&b.spec.id));
    registry
}

/// One template by id.
pub fn load(
    workspace_root: &Path,
    user_dir: Option<&Path>,
    id: &str,
) -> Result<Workflow, WorkflowError> {
    registry(workspace_root, user_dir).get(id).cloned()
}

// ---------------------------------------------------------------------------------------------
// Populating and restoring factory defaults
// ---------------------------------------------------------------------------------------------

fn write_bytes(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    crate::fs_util::atomic_write(path, bytes)
}

/// Keep the workspace's workflow template folders in step with the factory: untouched factory
/// copies left by older versions are removed (reported through
/// [`crate::factory_files::take_pruned`]; a project's test runner would otherwise collect their
/// files), and for a folder that stays (the user created or edited it) missing files are
/// completed and untouched older files upgraded (reported through
/// [`crate::factory_files::take_upgraded`]). A template the workspace has no folder for is read
/// from the binary and nothing is written. Returns the workspace-relative files written.
pub fn ensure_files(workspace_root: &Path) -> Vec<String> {
    let templates: Vec<(&str, &[u8])> = factory::FACTORY_WORKFLOW_FILES
        .iter()
        .filter(|(path, _)| path.contains('/'))
        .map(|(p, b)| (*p, *b))
        .collect();
    crate::factory_files::prune_untouched(workspace_root, WORKFLOWS_REL_DIR, &templates);
    crate::factory_files::sync_all(
        workspace_root,
        templates
            .iter()
            .filter(|(path, _)| {
                path.split_once('/').is_some_and(|(folder, _)| {
                    workspace_root.join(WORKFLOWS_REL_DIR).join(folder).is_dir()
                })
            })
            .map(|(path, bytes)| (format!("{WORKFLOWS_REL_DIR}/{path}"), *bytes)),
    )
    .0
}

/// Give factory template `id` back to the binary: remove the workspace folder (a customised
/// copy) so the factory one is used. Returns false when `id` is not a factory template.
pub fn restore(workspace_root: &Path, id: &str) -> std::io::Result<bool> {
    let Some(files) = factory_groups().remove(id) else {
        return Ok(false);
    };
    let dir = workspace_root.join(WORKFLOWS_REL_DIR).join(id);
    if dir.exists() {
        std::fs::remove_dir_all(&dir)?;
    }
    let mut store = crate::factory_files::Store::load(workspace_root);
    for (path, _) in &files {
        store.forget(&format!("{WORKFLOWS_REL_DIR}/{id}/{path}"));
    }
    store.save();
    Ok(true)
}

/// Copy factory template `id` into the workspace as a starting point for editing (recorded, so
/// it counts as untouched until edited). Returns false for a non-factory id.
pub fn materialize(workspace_root: &Path, id: &str) -> std::io::Result<bool> {
    let Some(files) = factory_groups().remove(id) else {
        return Ok(false);
    };
    let dir = workspace_root.join(WORKFLOWS_REL_DIR).join(id);
    for (path, bytes) in &files {
        write_bytes(&dir.join(path), bytes)?;
    }
    crate::factory_files::record_written(
        workspace_root,
        files
            .iter()
            .map(|(path, bytes)| (format!("{WORKFLOWS_REL_DIR}/{id}/{path}"), bytes.as_slice())),
    );
    Ok(true)
}

/// `user`, `default` (the workspace folder equals the factory one), `outdated` (every difference
/// is an untouched older factory file: upgraded on open), `modified`, `custom` (no factory
/// template has this id) or `factory` (the workspace has no folder; the compiled one is used).
pub fn status(workspace_root: &Path, user_dir: Option<&Path>, id: &str) -> &'static str {
    use crate::factory_files::{FileState, Store};
    if user_dir.is_some_and(|d| d.join(id).is_dir()) {
        return "user";
    }
    let dir = workspace_root.join(WORKFLOWS_REL_DIR).join(id);
    let factory = factory_groups().remove(id);
    match (dir.is_dir(), factory) {
        (false, Some(_)) => "factory",
        (false, None) | (true, None) => "custom",
        (true, Some(files)) => {
            let Ok(on_disk) = read_bundle(&dir) else {
                return "modified";
            };
            if on_disk.len() != files.len() {
                return "modified";
            }
            let store = Store::load(workspace_root);
            let mut outdated = false;
            for (path, bytes) in &files {
                let Some((_, found)) = on_disk.iter().find(|(q, _)| q == path) else {
                    return "modified";
                };
                let rel = format!("{WORKFLOWS_REL_DIR}/{id}/{path}");
                match store.state(&rel, Some(found.as_slice()), bytes) {
                    FileState::Default => {}
                    FileState::Outdated => outdated = true,
                    FileState::Missing | FileState::Modified => return "modified",
                }
            }
            if outdated {
                "outdated"
            } else {
                "default"
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Parameters
// ---------------------------------------------------------------------------------------------

/// The project's gate commands: those of the merge-gate state of the current implementation
/// machine, else `[git].merge_gate_commands`, else those recorded when a template was last
/// applied.
pub fn project_gate_commands(workspace_root: &Path, config: &PrismConfig) -> Vec<String> {
    let from_machine = config
        .state_machines
        .implementation
        .states
        .iter()
        .find(|s| s.is_merge_gate() && !s.is_milestone_scope() && !s.required_commands.is_empty())
        .map(|s| s.required_commands.clone());
    if let Some(commands) = from_machine {
        return commands;
    }
    if !config.git.merge_gate_commands.is_empty() {
        return config.git.merge_gate_commands.clone();
    }
    read_applied(workspace_root)
        .map(|a| a.gate_commands)
        .unwrap_or_default()
}

/// Resolve the values of a template's parameters: what the user gave, else the default (the
/// project's gate commands, else the fixed one). Returns every problem found.
pub fn resolve_params(
    spec: &WorkflowSpec,
    given: &BTreeMap<String, Vec<String>>,
    gate_commands: &[String],
) -> Result<BTreeMap<String, Vec<String>>, WorkflowError> {
    let mut problems = Vec::new();
    for name in given.keys() {
        if !spec.parameters.iter().any(|p| &p.name == name) {
            let known: Vec<&str> = spec.parameters.iter().map(|p| p.name.as_str()).collect();
            problems.push(format!(
                "`{name}` is not a parameter of `{}` (parameters: {})",
                spec.id,
                if known.is_empty() {
                    "none".to_string()
                } else {
                    known.join(", ")
                }
            ));
        }
    }
    let mut out = BTreeMap::new();
    for param in &spec.parameters {
        let clean = |items: &[String]| -> Vec<String> {
            items
                .iter()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        };
        let mut values = given.get(&param.name).map(|v| clean(v)).unwrap_or_default();
        if values.is_empty() && param.default_from.as_deref() == Some("gate_commands") {
            let gate = clean(gate_commands);
            values = if param.kind == "command" && !gate.is_empty() {
                vec![gate.join(" && ")]
            } else {
                gate
            };
        }
        if values.is_empty() {
            values = match &param.default {
                Some(toml::Value::String(s)) => clean(std::slice::from_ref(s)),
                Some(toml::Value::Array(items)) => clean(
                    &items
                        .iter()
                        .filter_map(|i| i.as_str().map(str::to_string))
                        .collect::<Vec<_>>(),
                ),
                _ => Vec::new(),
            };
        }
        if param.kind == "command" && values.len() > 1 {
            problems.push(format!(
                "`{}` takes one command (got {}); chain them with `&&`",
                param.name,
                values.len()
            ));
        }
        if values.is_empty() && !param.optional {
            problems.push(format!(
                "`{}` needs a value: {}pass --param {}=<command>",
                param.name,
                if param.default_from.is_some() {
                    "the project has no gate commands to default from; "
                } else {
                    ""
                },
                param.name
            ));
        }
        out.insert(param.name.clone(), values);
    }
    if problems.is_empty() {
        Ok(out)
    } else {
        Err(WorkflowError::Params(problems))
    }
}

/// `k=v` pairs (repeats accumulate) into the map `resolve_params` takes.
pub fn params_from_pairs(pairs: &[String]) -> Result<BTreeMap<String, Vec<String>>, String> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for pair in pairs {
        let (k, v) = pair
            .split_once('=')
            .ok_or_else(|| format!("`{pair}` is not of the form name=value"))?;
        out.entry(k.trim().to_string())
            .or_default()
            .push(v.to_string());
    }
    Ok(out)
}

// ---------------------------------------------------------------------------------------------
// Applying
// ---------------------------------------------------------------------------------------------

fn overlay_runner(
    current: Option<&RunnerConfig>,
    overlay: &BTreeMap<String, toml::Value>,
) -> Result<RunnerConfig, String> {
    let base = current.cloned().unwrap_or_else(|| {
        toml::from_str::<RunnerConfig>("").expect("an empty [runner] section is valid")
    });
    let mut table = match toml::Value::try_from(&base) {
        Ok(toml::Value::Table(t)) => t,
        _ => return Err("the current [runner] section cannot be read".into()),
    };
    for (k, v) in overlay {
        table.insert(k.clone(), v.clone());
    }
    let merged: RunnerConfig = toml::Value::Table(table)
        .try_into()
        .map_err(|e: toml::de::Error| e.to_string())?;
    // A misspelled key is dropped by the parser; it would then be missing from the result.
    let check = match toml::Value::try_from(&merged) {
        Ok(toml::Value::Table(t)) => t,
        _ => return Err("the merged [runner] section cannot be written".into()),
    };
    for key in overlay.keys() {
        if !check.contains_key(key) {
            return Err(format!("`{key}` is not a [runner] setting"));
        }
    }
    Ok(merged)
}

/// Set the implementation machine, role defaults, runner overrides and test strategy of
/// `config` from a template. `values` come from [`resolve_params`].
pub fn apply_to_config(
    config: &mut PrismConfig,
    workflow: &Workflow,
    values: &BTreeMap<String, Vec<String>>,
) -> Result<(), WorkflowError> {
    let spec = &workflow.spec;
    config.state_machines.implementation = crate::config::SingleStateMachineConfig {
        policy: spec.state_machines.implementation.policy,
        states: expand_states(spec.states(), values),
        evidence: spec.state_machines.implementation.evidence.clone(),
        app_gates: spec.state_machines.implementation.app_gates,
    };
    // Extra flows are expanded with the same values and replace flows of the same id.
    for (id, flow) in &spec.state_machines.flows {
        config.state_machines.flows.insert(
            id.clone(),
            crate::config::SingleStateMachineConfig {
                policy: flow.policy,
                states: expand_states(&flow.states, values),
                evidence: flow.evidence.clone(),
                app_gates: flow.app_gates,
            },
        );
    }
    if let Some(strategy) = spec.test_strategy {
        config.planning.test_strategy = strategy;
    }
    if !spec.runner.is_empty() {
        let merged = overlay_runner(config.runner.as_ref(), &spec.runner)
            .map_err(|e| WorkflowError::Io(format!("[runner] of `{}`: {e}", spec.id)))?;
        config.runner = Some(merged);
    }
    apply_role_defaults(config, spec);
    Ok(())
}

/// The template's `[roles]` (`planning` or `fast`): the user's own planning and fast models.
fn apply_role_defaults(config: &mut PrismConfig, spec: &WorkflowSpec) {
    let planning = {
        let resolved = config.resolve_model_alias("planning");
        if resolved == "planning" {
            config.planning.default_model.clone()
        } else {
            resolved
        }
    };
    let fast = {
        let resolved = config.resolve_model_alias("fast");
        if resolved == "fast" {
            config.planning.default_execution_model.clone()
        } else {
            resolved
        }
    };
    let harness = config.harness.active.clone();
    for (role, alias) in &spec.roles {
        let model = if alias == "planning" {
            &planning
        } else {
            &fast
        };
        if model.trim().is_empty() {
            continue;
        }
        let entry: &mut RoleConfig = config.roles.entry(role.clone()).or_default();
        if entry.harness.is_none() {
            entry.harness = Some(harness.clone());
        }
        entry.model = Some(model.clone());
    }
}

/// Install a template as an extra flow, `[state_machines.flows.<id>]`, with its parameters
/// expanded and its role defaults applied. The default flow is not touched.
pub fn apply_as_flow(
    config: &mut PrismConfig,
    workflow: &Workflow,
    values: &BTreeMap<String, Vec<String>>,
) {
    let spec = &workflow.spec;
    let machine = &spec.state_machines.implementation;
    config.state_machines.flows.insert(
        spec.id.clone(),
        crate::config::SingleStateMachineConfig {
            policy: machine.policy,
            states: expand_states(spec.states(), values),
            evidence: machine.evidence.clone(),
            app_gates: machine.app_gates,
        },
    );
    apply_role_defaults(config, spec);
}

/// What `apply` records in `.prism/state/workflow.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Applied {
    pub id: String,
    #[serde(default)]
    pub gate_commands: Vec<String>,
    #[serde(default)]
    pub values: BTreeMap<String, Vec<String>>,
}

/// The template last applied to this workspace, if one was.
pub fn read_applied(workspace_root: &Path) -> Option<Applied> {
    let raw = std::fs::read_to_string(workspace_root.join(APPLIED_REL_PATH)).ok()?;
    serde_json::from_str(&raw).ok()
}

/// Record which template a workspace uses (and the gate commands its defaults came from).
pub fn record_applied(
    workspace_root: &Path,
    id: &str,
    gate_commands: &[String],
    values: &BTreeMap<String, Vec<String>>,
) -> Result<(), WorkflowError> {
    write_applied(
        workspace_root,
        &Applied {
            id: id.to_string(),
            gate_commands: gate_commands.to_vec(),
            values: values.clone(),
        },
    )
}

fn write_applied(workspace_root: &Path, applied: &Applied) -> Result<(), WorkflowError> {
    let path = workspace_root.join(APPLIED_REL_PATH);
    let json =
        serde_json::to_string_pretty(applied).map_err(|e| WorkflowError::Io(e.to_string()))?;
    write_bytes(&path, json.as_bytes()).map_err(io("writing the applied-workflow record"))
}

/// Result of [`apply`].
#[derive(Debug, Clone, Serialize)]
pub struct ApplyReport {
    pub id: String,
    /// Workspace-relative backup of the previous machine and roles.
    pub backup: String,
    /// Agent files written to `.prism/agents/`.
    pub agents_written: Vec<String>,
    /// Agent files left alone because the workspace already has different text under that name.
    pub agents_kept: Vec<String>,
    pub states: Vec<String>,
    pub values: BTreeMap<String, Vec<String>>,
}

/// Write the template's agent files into `.prism/agents/`: a file that is missing or empty is
/// written, one the workspace already has is never overwritten. Returns `(written, kept)`.
pub fn write_agent_files(
    workspace_root: &Path,
    workflow: &Workflow,
) -> Result<(Vec<String>, Vec<String>), WorkflowError> {
    let mut written = Vec::new();
    let mut kept = Vec::new();
    for (name, text) in &workflow.agents {
        let rel = format!("{}/{name}", prompts::AGENTS_REL_DIR);
        let dest = workspace_root.join(&rel);
        match std::fs::read_to_string(&dest) {
            Ok(existing) if !existing.trim().is_empty() => {
                if existing != *text {
                    kept.push(rel);
                }
            }
            _ => {
                write_bytes(&dest, text.as_bytes()).map_err(io(format!("writing {rel}")))?;
                written.push(rel);
            }
        }
    }
    Ok((written, kept))
}

fn timestamp_name() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // `2026-11-30 06:50 UTC` -> `20261130-0650` + seconds.
    let digits: String = crate::runner::format_epoch_utc(now)
        .chars()
        .filter(|c| c.is_ascii_digit())
        .collect();
    let (date, time) = digits.split_at(8.min(digits.len()));
    format!("{date}-{time}{:02}", now % 60)
}

/// Back up the current implementation machine and roles to
/// `.prism/workflows/backup-<timestamp>.toml`. Returns the workspace-relative path.
fn write_backup(workspace_root: &Path, config: &PrismConfig) -> Result<String, WorkflowError> {
    #[derive(Serialize)]
    struct Backup<'a> {
        state_machines: BackupMachines<'a>,
        #[serde(skip_serializing_if = "BTreeMap::is_empty")]
        roles: BTreeMap<&'a String, &'a RoleConfig>,
        #[serde(skip_serializing_if = "Option::is_none")]
        runner: Option<&'a RunnerConfig>,
    }
    #[derive(Serialize)]
    struct BackupMachines<'a> {
        implementation: &'a crate::config::SingleStateMachineConfig,
    }
    let backup = Backup {
        state_machines: BackupMachines {
            implementation: &config.state_machines.implementation,
        },
        roles: config.roles.iter().collect(),
        runner: config.runner.as_ref(),
    };
    let text = toml::to_string_pretty(&backup)
        .map_err(|e| WorkflowError::Io(format!("writing the backup: {e}")))?;
    let dir = workspace_root.join(WORKFLOWS_REL_DIR);
    let stamp = timestamp_name();
    let mut name = format!("backup-{stamp}.toml");
    let mut n = 1;
    while dir.join(&name).exists() {
        n += 1;
        name = format!("backup-{stamp}-{n}.toml");
    }
    let header =
        "# Implementation state machine and roles before a workflow template was applied.\n";
    write_bytes(&dir.join(&name), format!("{header}{text}").as_bytes())
        .map_err(io("writing the backup"))?;
    Ok(format!("{WORKFLOWS_REL_DIR}/{name}"))
}

/// Apply template `id` to the workspace: its state machine, role defaults, runner overrides and
/// agent files go into `prism.config.toml` and `.prism/agents/`; the previous machine is backed up
/// first. Refuses while a run is active. Tickets that are not finished start the new flow at its
/// first state.
pub fn apply(
    workspace_root: &Path,
    user_dir: Option<&Path>,
    id: &str,
    given: &BTreeMap<String, Vec<String>>,
) -> Result<ApplyReport, WorkflowError> {
    if let Some(pid) = crate::run_control::active_run_pid(workspace_root) {
        return Err(WorkflowError::RunActive(pid));
    }
    ensure_files(workspace_root);
    prompts::ensure_files(workspace_root);
    let workflow = load(workspace_root, user_dir, id)?;
    let config_path = workspace_root.join("prism.config.toml");
    let mut config =
        PrismConfig::load_from_file(&config_path).map_err(|e| WorkflowError::Io(e.to_string()))?;
    let gate = project_gate_commands(workspace_root, &config);
    let values = resolve_params(&workflow.spec, given, &gate)?;

    let previous = config.clone();
    apply_to_config(&mut config, &workflow, &values)?;
    // Check the result as a whole (with the agent files in place) before anything is replaced.
    let staging_ok = {
        let mut problems = Vec::new();
        for state in &config.state_machines.implementation.states {
            if let Some(path) = &state.agent_spec {
                let file = path.rsplit('/').next().unwrap_or_default();
                let in_template = workflow.agents.iter().any(|(n, _)| n == file);
                let present = std::fs::read_to_string(workspace_root.join(path))
                    .is_ok_and(|t| !t.trim().is_empty());
                if !in_template && !present && prompts::template_def(path).is_none() {
                    problems.push(format!("agent file {path} is missing"));
                }
            }
        }
        problems
    };
    if !staging_ok.is_empty() {
        return Err(WorkflowError::Invalid {
            id: id.to_string(),
            problems: staging_ok,
        });
    }

    let backup = write_backup(workspace_root, &previous)?;
    let (agents_written, agents_kept) = write_agent_files(workspace_root, &workflow)?;
    config
        .save_to_file(&config_path)
        .map_err(|e| WorkflowError::Io(e.to_string()))?;
    if let Err(errors) = config.validate(workspace_root) {
        // Put the previous configuration back: a workflow must never leave a broken workspace.
        let _ = previous.save_to_file(&config_path);
        return Err(WorkflowError::Invalid {
            id: id.to_string(),
            problems: errors.iter().map(|e| e.to_string()).collect(),
        });
    }
    reset_unfinished_tickets(workspace_root, &config)?;
    write_applied(
        workspace_root,
        &Applied {
            id: id.to_string(),
            gate_commands: gate,
            values: values.clone(),
        },
    )?;
    Ok(ApplyReport {
        id: id.to_string(),
        backup,
        agents_written,
        agents_kept,
        states: config
            .state_machines
            .implementation
            .states
            .iter()
            .map(|s| s.id.clone())
            .collect(),
        values,
    })
}

/// Tickets that are not finished start the new flow at its first state (in the plan and in the
/// persisted run state); verified tickets are left as they are.
fn reset_unfinished_tickets(
    workspace_root: &Path,
    config: &PrismConfig,
) -> Result<(), WorkflowError> {
    let Some(first) = config.state_machines.implementation.states.first() else {
        return Ok(());
    };
    let dag_path = workspace_root.join(".prism").join("tickets-dag.json");
    let Ok(mut dag) = crate::dag::TicketDag::load_from_file(&dag_path) else {
        return Ok(());
    };
    let mut changed_ids = Vec::new();
    for ticket in &mut dag.tickets {
        if ticket.status.is_done() {
            continue;
        }
        if ticket.implementation_state != first.id {
            ticket.implementation_state = first.id.clone();
            changed_ids.push(ticket.id.clone());
        }
    }
    if !changed_ids.is_empty() {
        dag.save_to_file(&dag_path)
            .map_err(|e| WorkflowError::Io(e.to_string()))?;
    }
    let Ok(Some(mut run)) = crate::runner::load_run_state(workspace_root) else {
        return Ok(());
    };
    let mut touched = false;
    for ticket in &dag.tickets {
        if ticket.status.is_done() {
            continue;
        }
        let Some(existing) = run.tickets.get(&ticket.id) else {
            continue;
        };
        if existing.status.is_done() {
            continue;
        }
        let mut fresh = ticket.clone();
        fresh.status = crate::dag::TicketStatus::Queued;
        if let Ok(state) = crate::runner::new_ticket_run_state(&fresh, config) {
            run.tickets.insert(ticket.id.clone(), state);
            touched = true;
        }
    }
    if touched {
        crate::runner::save_run_state(workspace_root, &run)
            .map_err(|e| WorkflowError::Io(e.to_string()))?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Saving, exporting, importing
// ---------------------------------------------------------------------------------------------

/// Where a saved or imported template goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    User,
    Workspace,
}

fn target_dir(
    workspace_root: &Path,
    user_dir: Option<&Path>,
    target: Target,
) -> Result<PathBuf, WorkflowError> {
    match target {
        Target::Workspace => Ok(workspace_root.join(WORKFLOWS_REL_DIR)),
        Target::User => user_dir.map(Path::to_path_buf).ok_or_else(|| {
            WorkflowError::Io(
                "no user-level folder (set HOME or PRISM_WORKFLOWS_DIR), or save into the project"
                    .into(),
            )
        }),
    }
}

/// Role -> alias of the roles the machine's states use, for roles whose model is the planning or
/// the fast model of the workspace.
fn portable_roles(config: &PrismConfig) -> BTreeMap<String, String> {
    let planning = config.resolve_model_alias("planning");
    let fast = config.resolve_model_alias("fast");
    let planning_default = config.planning.default_model.clone();
    let fast_default = config.planning.default_execution_model.clone();
    let mut out = BTreeMap::new();
    for state in &config.state_machines.implementation.states {
        let Some(role) = state.effective_role().map(|r| r.as_str().to_string()) else {
            continue;
        };
        let Some(model) = config.roles.get(&role).and_then(|r| r.model.clone()) else {
            continue;
        };
        let resolved = config.resolve_model_alias(&model);
        let alias = if model == "planning" || resolved == planning || resolved == planning_default {
            Some("planning")
        } else if model == "fast" || resolved == fast || resolved == fast_default {
            Some("fast")
        } else {
            None
        };
        if let Some(alias) = alias {
            out.insert(role, alias.to_string());
        }
    }
    out
}

/// Capture the workspace's current implementation machine, roles and the agent files it uses as
/// a new template. Fails when the id is taken in the target folder.
#[allow(clippy::too_many_arguments)]
pub fn save(
    workspace_root: &Path,
    user_dir: Option<&Path>,
    id: &str,
    name: &str,
    description: &str,
    target: Target,
) -> Result<PathBuf, WorkflowError> {
    if !valid_id(id) {
        return Err(WorkflowError::Import(format!(
            "`{id}` is not a usable id: lowercase letters, digits and hyphens"
        )));
    }
    if name.trim().is_empty() {
        return Err(WorkflowError::Import("a template needs a name".into()));
    }
    let config = PrismConfig::load_from_file(workspace_root.join("prism.config.toml"))
        .map_err(|e| WorkflowError::Io(e.to_string()))?;
    let states = config.state_machines.implementation.states.clone();
    let dir = target_dir(workspace_root, user_dir, target)?.join(id);
    if dir.exists() {
        return Err(WorkflowError::Exists(format!(
            "{} already exists; choose another id or remove it first",
            dir.display()
        )));
    }
    let mut agents: Vec<(String, String)> = Vec::new();
    for state in &states {
        let Some(path) = state.agent_spec.as_deref() else {
            continue;
        };
        let Some(file) = path
            .strip_prefix(&format!("{}/", prompts::AGENTS_REL_DIR))
            .filter(|f| valid_agent_file(f))
        else {
            return Err(WorkflowError::Import(format!(
                "state `{}` uses {path}, which is not a file under {}/; it cannot be saved in a template",
                state.id,
                prompts::AGENTS_REL_DIR
            )));
        };
        if agents.iter().any(|(n, _)| n == file) {
            continue;
        }
        let text = prompts::read_agent_spec(workspace_root, path)
            .filter(|t| !t.trim().is_empty())
            .ok_or_else(|| {
                WorkflowError::Import(format!("{path} (used by state `{}`) is missing", state.id))
            })?;
        agents.push((file.to_string(), text));
    }
    let description = if description.trim().is_empty() {
        format!(
            "Saved from the implementation flow of {}.",
            workspace_label(workspace_root)
        )
    } else {
        description.trim().to_string()
    };
    let spec = WorkflowSpec {
        id: id.to_string(),
        name: name.trim().to_string(),
        description: description.lines().next().unwrap_or_default().to_string(),
        best_for: "Projects that want the same flow as the one it was saved from.".into(),
        test_strategy: None,
        attribution_note: "Saved from a PRISM workspace's own configuration; no outside source."
            .into(),
        roles: portable_roles(&config),
        runner: BTreeMap::new(),
        source: Some(SourceRef {
            title: "Saved from a PRISM workspace".into(),
            url: String::new(),
        }),
        parameters: Vec::new(),
        state_machines: Machines {
            implementation: crate::config::SingleStateMachineConfig {
                policy: config.state_machines.implementation.policy,
                states,
                ..Default::default()
            },
            flows: BTreeMap::new(),
        },
    };
    let toml_text = toml::to_string_pretty(&spec)
        .map_err(|e| WorkflowError::Io(format!("writing the template: {e}")))?;
    // What is saved must load again.
    parse_workflow(id, &toml_text, String::new(), agents.clone(), Origin::User).map_err(
        |problems| WorkflowError::Invalid {
            id: id.to_string(),
            problems,
        },
    )?;
    let readme = format!(
        "# {}\n\n{}\n\nSaved from this project's implementation flow. Apply it with `prism workflow apply {id}`.\n",
        spec.name, spec.description
    );
    write_bytes(&dir.join("workflow.toml"), toml_text.as_bytes()).map_err(io("saving"))?;
    write_bytes(&dir.join("README.md"), readme.as_bytes()).map_err(io("saving"))?;
    for (file, text) in &agents {
        write_bytes(&dir.join("agents").join(file), text.as_bytes()).map_err(io("saving"))?;
    }
    Ok(dir)
}

fn workspace_label(root: &Path) -> String {
    root.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "a workspace".into())
}

// --- a minimal zip writer and reader (stored entries only; no compression crate is available)

fn crc32(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (i, slot) in table.iter_mut().enumerate() {
        let mut c = i as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
        *slot = c;
    }
    let mut crc = 0xFFFF_FFFFu32;
    for b in data {
        crc = table[((crc ^ u32::from(*b)) & 0xFF) as usize] ^ (crc >> 8);
    }
    !crc
}

fn zip_write(files: &Bundle) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    let le16 = |v: &mut Vec<u8>, n: u16| v.extend_from_slice(&n.to_le_bytes());
    let le32 = |v: &mut Vec<u8>, n: u32| v.extend_from_slice(&n.to_le_bytes());
    for (name, data) in files {
        let offset = out.len() as u32;
        let crc = crc32(data);
        let size = data.len() as u32;
        // 1980-01-01 00:00: PRISM exports are reproducible.
        let (time, date) = (0u16, 0x0021u16);
        le32(&mut out, 0x0403_4b50);
        le16(&mut out, 20);
        le16(&mut out, 0x0800);
        le16(&mut out, 0);
        le16(&mut out, time);
        le16(&mut out, date);
        le32(&mut out, crc);
        le32(&mut out, size);
        le32(&mut out, size);
        le16(&mut out, name.len() as u16);
        le16(&mut out, 0);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);

        le32(&mut central, 0x0201_4b50);
        le16(&mut central, 20);
        le16(&mut central, 20);
        le16(&mut central, 0x0800);
        le16(&mut central, 0);
        le16(&mut central, time);
        le16(&mut central, date);
        le32(&mut central, crc);
        le32(&mut central, size);
        le32(&mut central, size);
        le16(&mut central, name.len() as u16);
        le16(&mut central, 0);
        le16(&mut central, 0);
        le16(&mut central, 0);
        le16(&mut central, 0);
        le32(&mut central, 0);
        le32(&mut central, offset);
        central.extend_from_slice(name.as_bytes());
    }
    let cd_offset = out.len() as u32;
    let cd_size = central.len() as u32;
    out.extend_from_slice(&central);
    le32(&mut out, 0x0605_4b50);
    le16(&mut out, 0);
    le16(&mut out, 0);
    le16(&mut out, files.len() as u16);
    le16(&mut out, files.len() as u16);
    le32(&mut out, cd_size);
    le32(&mut out, cd_offset);
    le16(&mut out, 0);
    out
}

fn zip_read(bytes: &[u8]) -> Result<Bundle, String> {
    let rd16 = |at: usize| -> Option<usize> {
        bytes
            .get(at..at + 2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]) as usize)
    };
    let rd32 = |at: usize| -> Option<usize> {
        bytes
            .get(at..at + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
    };
    let bad = || "the file is not a readable zip archive".to_string();
    let eocd = (0..bytes.len().saturating_sub(21))
        .rev()
        .find(|&i| rd32(i) == Some(0x0605_4b50))
        .ok_or_else(bad)?;
    let count = rd16(eocd + 10).ok_or_else(bad)?;
    let mut at = rd32(eocd + 16).ok_or_else(bad)?;
    if count > MAX_FILES * 4 {
        return Err("the archive holds too many files".into());
    }
    let mut out = Vec::new();
    for _ in 0..count {
        if rd32(at) != Some(0x0201_4b50) {
            return Err(bad());
        }
        let method = rd16(at + 10).ok_or_else(bad)?;
        let crc = rd32(at + 16).ok_or_else(bad)?;
        let csize = rd32(at + 20).ok_or_else(bad)?;
        let usize_ = rd32(at + 24).ok_or_else(bad)?;
        let name_len = rd16(at + 28).ok_or_else(bad)?;
        let extra_len = rd16(at + 30).ok_or_else(bad)?;
        let comment_len = rd16(at + 32).ok_or_else(bad)?;
        let local = rd32(at + 42).ok_or_else(bad)?;
        let name = String::from_utf8_lossy(bytes.get(at + 46..at + 46 + name_len).ok_or_else(bad)?)
            .into_owned();
        at += 46 + name_len + extra_len + comment_len;
        if name.ends_with('/') {
            continue;
        }
        if name.starts_with('/')
            || name.contains('\\')
            || name.split('/').any(|p| p == ".." || p.is_empty())
        {
            return Err(format!("the archive holds an unsafe path `{name}`"));
        }
        if method != 0 {
            return Err(format!(
                "`{name}` is compressed; PRISM reads archives it exported itself (stored entries) or plain folders. Unpack the archive and import the folder."
            ));
        }
        if usize_ > MAX_FILE_BYTES || csize != usize_ {
            return Err(format!("`{name}` is too large or inconsistent"));
        }
        if rd32(local) != Some(0x0403_4b50) {
            return Err(bad());
        }
        let data_at =
            local + 30 + rd16(local + 26).ok_or_else(bad)? + rd16(local + 28).ok_or_else(bad)?;
        let data = bytes.get(data_at..data_at + csize).ok_or_else(bad)?;
        if crc32(data) as usize != crc {
            return Err(format!("`{name}` is damaged (checksum mismatch)"));
        }
        out.push((name, data.to_vec()));
    }
    Ok(out)
}

/// The files of template `id`, relative to its folder.
fn template_files(workflow: &Workflow) -> Bundle {
    let mut files: Bundle = vec![(
        "workflow.toml".to_string(),
        workflow.toml_text.clone().into_bytes(),
    )];
    if !workflow.readme.is_empty() {
        files.push(("README.md".into(), workflow.readme.clone().into_bytes()));
    }
    for (name, text) in &workflow.agents {
        files.push((format!("agents/{name}"), text.clone().into_bytes()));
    }
    files
}

/// Write template `id` to `dest`: a `.zip` file, or a folder (which must not exist or be empty).
pub fn export(
    workspace_root: &Path,
    user_dir: Option<&Path>,
    id: &str,
    dest: &Path,
) -> Result<PathBuf, WorkflowError> {
    let workflow = load(workspace_root, user_dir, id)?;
    let files = template_files(&workflow);
    let is_zip = dest
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("zip"));
    if is_zip {
        let prefixed: Bundle = files
            .into_iter()
            .map(|(p, b)| (format!("{id}/{p}"), b))
            .collect();
        if let Some(parent) = dest.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent).map_err(io("creating the export folder"))?;
        }
        std::fs::write(dest, zip_write(&prefixed)).map_err(io("writing the archive"))?;
    } else {
        if dest.is_file()
            || (dest.is_dir()
                && std::fs::read_dir(dest)
                    .map_err(io("reading the export folder"))?
                    .next()
                    .is_some())
        {
            return Err(WorkflowError::Exists(format!(
                "{} exists and is not empty",
                dest.display()
            )));
        }
        for (path, bytes) in files {
            write_bytes(&dest.join(path), &bytes).map_err(io("writing the export"))?;
        }
    }
    Ok(dest.to_path_buf())
}

/// Import a template from a `.zip` file or a folder into the user-level folder or the workspace.
/// The template is validated first; an id that is already taken in the target is refused unless
/// `force`. Returns the id.
pub fn import(
    workspace_root: &Path,
    user_dir: Option<&Path>,
    source: &Path,
    target: Target,
    force: bool,
) -> Result<String, WorkflowError> {
    let mut files: Bundle = if source.is_dir() {
        read_bundle(source).map_err(io("reading the folder"))?
    } else {
        let bytes = std::fs::read(source).map_err(io(format!("reading {}", source.display())))?;
        zip_read(&bytes).map_err(WorkflowError::Import)?
    };
    if files.len() > MAX_FILES {
        return Err(WorkflowError::Import(
            "the template holds too many files".into(),
        ));
    }
    if files.iter().any(|(_, b)| b.len() > MAX_FILE_BYTES) {
        return Err(WorkflowError::Import(
            "a file of the template is too large".into(),
        ));
    }
    // The template may sit at the top or inside one folder.
    if !files.iter().any(|(p, _)| p == "workflow.toml") {
        let tops: BTreeSet<&str> = files
            .iter()
            .filter_map(|(p, _)| p.split_once('/').map(|(t, _)| t))
            .collect();
        if tops.len() == 1 {
            let top = format!("{}/", tops.iter().next().unwrap());
            if files.iter().all(|(p, _)| p.starts_with(&top)) {
                for (p, _) in &mut files {
                    *p = p[top.len()..].to_string();
                }
            }
        }
    }
    let toml_text = files
        .iter()
        .find(|(p, _)| p == "workflow.toml")
        .map(|(_, b)| String::from_utf8_lossy(b).into_owned())
        .ok_or_else(|| WorkflowError::Import("there is no workflow.toml in it".into()))?;
    let id = toml::from_str::<toml::Value>(&toml_text)
        .map_err(|e| WorkflowError::Import(format!("workflow.toml: {e}")))?
        .get("id")
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .unwrap_or_default();
    if !valid_id(&id) {
        return Err(WorkflowError::Import(format!(
            "workflow.toml: `id` must be lowercase letters, digits and hyphens (got `{id}`)"
        )));
    }
    let origin = match target {
        Target::User => Origin::User,
        Target::Workspace => Origin::Workspace,
    };
    from_bundle(&id, &files, origin).map_err(|problems| WorkflowError::Invalid {
        id: id.clone(),
        problems,
    })?;
    let dir = target_dir(workspace_root, user_dir, target)?.join(&id);
    if dir.exists() {
        if !force {
            return Err(WorkflowError::Exists(format!(
                "{} already exists; import with --force to replace it",
                dir.display()
            )));
        }
        std::fs::remove_dir_all(&dir).map_err(io("replacing the template"))?;
    }
    for (path, bytes) in &files {
        write_bytes(&dir.join(path), bytes).map_err(io("importing"))?;
    }
    Ok(id)
}

// ---------------------------------------------------------------------------------------------
// Summaries for the CLI and the desktop app
// ---------------------------------------------------------------------------------------------

/// One step of the flow, as the desktop diagram draws it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StepSummary {
    pub id: String,
    pub label: String,
    /// `agent` | `commands` | `human_gate`.
    pub kind: String,
    pub role: Option<String>,
    pub milestone: bool,
    /// A repair step: runs only after another step failed.
    pub repair: bool,
    /// The step a failure goes to, when the step can fail.
    pub on_fail: Option<String>,
    pub max_rounds: Option<u32>,
    /// `human` or `planner`, when `max_rounds` applies.
    pub on_exhausted: Option<String>,
    /// Plain sentence: where a failure goes.
    pub failure: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ParamSummary {
    pub name: String,
    pub kind: String,
    pub description: String,
    pub optional: bool,
    pub default: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WorkflowSummary {
    pub id: String,
    pub name: String,
    pub description: String,
    pub best_for: String,
    pub source_title: String,
    pub source_url: String,
    pub attribution_note: String,
    /// `factory` | `workspace` | `user`.
    pub origin: String,
    /// `factory` | `default` | `modified` | `custom` | `user`.
    pub status: String,
    pub steps: Vec<StepSummary>,
    pub parameters: Vec<ParamSummary>,
    pub readme: String,
}

/// The steps of a state list as the diagram shows them.
pub fn step_summaries(states: &[StateDefinition], legacy_qa_rounds: u32) -> Vec<StepSummary> {
    states
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let kind = match s.step_kind() {
                StepKind::Agent => "agent",
                StepKind::Commands => "commands",
                StepKind::HumanGate => "human_gate",
            };
            let milestone = s.effective_scope() == StateScope::Milestone;
            let repair = is_repair_step(states, i);
            let target = if milestone {
                None
            } else {
                fail_target_index(states, i).map(|t| states[t].display_label().to_string())
            };
            let rounds = s.effective_max_rounds(legacy_qa_rounds);
            let exhausted = match s.effective_on_exhausted() {
                OnExhausted::Human => "human",
                OnExhausted::Planner => "planner",
            };
            let repairs = repair
                .then(|| {
                    (0..i).find(|j| {
                        fail_target_index(states, *j) == Some(i) && !is_repair_step(states, *j)
                    })
                })
                .flatten()
                .map(|j| states[j].display_label().to_string());
            let target = if repair { None } else { target };
            let mut failure = match (&target, kind) {
                _ if repairs.is_some() => {
                    let from = repairs.clone().unwrap_or_default();
                    format!("Repair step: runs only when {from} fails, then back to {from}")
                }
                (Some(t), "human_gate") => format!("Rejected: back to {t}"),
                (Some(t), _) => format!("On failure: back to {t}"),
                (None, _) if milestone => "On failure: fix tickets are added".to_string(),
                (None, _) => "On failure: the planner is asked".to_string(),
            };
            if rounds > 0 && !milestone {
                failure.push_str(&format!(
                    "; after {rounds} failed round(s): {}",
                    if exhausted == "human" {
                        "a person decides"
                    } else {
                        "the planner re-scopes the ticket"
                    }
                ));
            }
            StepSummary {
                id: s.id.clone(),
                label: s.display_label().to_string(),
                kind: kind.to_string(),
                role: s.effective_role().map(|r| r.as_str().to_string()),
                milestone,
                repair,
                on_fail: target,
                max_rounds: (rounds > 0).then_some(rounds),
                on_exhausted: (rounds > 0).then(|| exhausted.to_string()),
                failure,
            }
        })
        .collect()
}

/// Summary of a template for lists and the diagram.
pub fn summarize(workspace_root: &Path, user_dir: Option<&Path>, w: &Workflow) -> WorkflowSummary {
    let spec = &w.spec;
    let (source_title, source_url) = spec
        .source
        .as_ref()
        .map(|s| (s.title.clone(), s.url.clone()))
        .unwrap_or_default();
    let defaults = |p: &ParamDef| -> Vec<String> {
        match &p.default {
            Some(toml::Value::String(s)) => vec![s.clone()],
            Some(toml::Value::Array(a)) => a
                .iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect(),
            _ => Vec::new(),
        }
    };
    WorkflowSummary {
        id: spec.id.clone(),
        name: spec.name.clone(),
        description: spec.description.clone(),
        best_for: spec.best_for.clone(),
        source_title,
        source_url,
        attribution_note: spec.attribution_note.clone(),
        origin: w.origin.as_str().to_string(),
        status: status(workspace_root, user_dir, &spec.id).to_string(),
        steps: step_summaries(spec.states(), crate::config::DEFAULT_MAX_QA_ROUNDS),
        parameters: spec
            .parameters
            .iter()
            .map(|p| ParamSummary {
                name: p.name.clone(),
                kind: p.kind.clone(),
                description: p.description.clone(),
                optional: p.optional,
                default: defaults(p),
            })
            .collect(),
        readme: w.readme.clone(),
    }
}

/// Summaries of every template available to a workspace.
pub fn list_summaries(workspace_root: &Path, user_dir: Option<&Path>) -> Vec<WorkflowSummary> {
    registry(workspace_root, user_dir)
        .workflows
        .iter()
        .map(|w| summarize(workspace_root, user_dir, w))
        .collect()
}
