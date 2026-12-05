//! Prompt templates: every piece of text an agent reads comes from a markdown file on disk.
//!
//! Role instructions live in `.prism/agents/*.md`; everything else PRISM says to an agent (prompt
//! frames, injected notes, the planner and plan-generation prompts, the skill file) lives under
//! `.prism/prompts/`. The defaults are compiled into the binary and are used in exactly two
//! places: to populate a file that is missing or empty, and by an explicit restore. A dispatch
//! always reads the file on disk through [`render`], the single entry point: it takes a template
//! name and data, never text.
//!
//! Template syntax (documented for users in `.prism/prompts/README.md`):
//! - `{{name}}`: a value. An unknown name is left visible and reported once per run.
//! - `{{#if name}} ... {{else}} ... {{/if}}`: kept when the value is non-empty.
//! - `{{#each name}} ... {{/each}}`: once per list item; inside, `{{item}}` is the item,
//!   `{{index}}` its 1-based position, and an item's own fields are available by name.
//! - `{{> other/template}}`: include another template with the same data.
//! - A line holding only a block tag produces no output line.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Workspace-relative folder of the prompt templates.
pub const PROMPTS_REL_DIR: &str = ".prism/prompts";

/// Workspace-relative folder of the role instructions.
pub const AGENTS_REL_DIR: &str = ".prism/agents";

/// One compiled default.
#[derive(Debug, Clone, Copy)]
pub struct TemplateDef {
    /// Workspace-relative path of the file.
    pub path: &'static str,
    /// Group shown in listings (`slice`, `notes`, `agents`, ...).
    pub group: &'static str,
    /// What the file is for, in a few words.
    pub purpose: &'static str,
    pub default: &'static str,
    /// True for files that should state the signal format (a warning is raised when an edit
    /// drops it).
    pub wants_signal: bool,
}

macro_rules! prompt {
    ($group:literal, $name:literal, $purpose:literal, $signal:literal) => {
        TemplateDef {
            path: concat!(".prism/prompts/", $name, ".md"),
            group: $group,
            purpose: $purpose,
            default: include_str!(concat!("../.prism/prompts/", $name, ".md")),
            wants_signal: $signal,
        }
    };
}

macro_rules! agent {
    ($name:literal, $purpose:literal, $signal:literal) => {
        TemplateDef {
            path: concat!(".prism/agents/", $name),
            group: "agents",
            purpose: $purpose,
            default: include_str!(concat!("../.prism/agents/", $name)),
            wants_signal: $signal,
        }
    };
}

/// Every file with a compiled default: the prompt templates and the built-in role instructions.
pub const TEMPLATES: &[TemplateDef] = &[
    prompt!(
        "docs",
        "README",
        "How templates work and which placeholders exist",
        false
    ),
    prompt!("slice", "slice/frame", "Prompt of a fresh agent step", true),
    prompt!(
        "slice",
        "slice/resume",
        "Short prompt of a resumed agent session",
        true
    ),
    prompt!(
        "shared",
        "shared/rules",
        "Process-safety rules in every prompt",
        false
    ),
    prompt!(
        "shared",
        "shared/regress",
        "What a regress reason must contain (one fix per defect)",
        false
    ),
    prompt!(
        "shared",
        "shared/ui",
        "The UI guide rule for agents that build or review UI",
        false
    ),
    prompt!(
        "shared",
        "shared/ui-review",
        "How milestone checks and release acceptance review the UI",
        false
    ),
    prompt!(
        "shared",
        "shared/claude-system",
        "System prompt of every Claude Code call when [harness] claude_call = \"owned\"",
        false
    ),
    prompt!(
        "shared",
        "shared/board-labels",
        "Headings and labels of the board sections in prompts",
        false
    ),
    prompt!(
        "milestone",
        "milestone/verify",
        "Milestone end-to-end verification prompt",
        true
    ),
    prompt!(
        "acceptance",
        "acceptance/walkthrough",
        "Release acceptance: walk through every capability in the real app",
        true
    ),
    prompt!(
        "acceptance",
        "acceptance/correction",
        "Release acceptance: asks the same session to correct a report that failed validation",
        true
    ),
    prompt!(
        "acceptance",
        "acceptance/report",
        "Release acceptance: the report of a round (report.md)",
        false
    ),
    prompt!(
        "acceptance",
        "acceptance/card",
        "Release acceptance: the Agent Chat card of a round",
        false
    ),
    prompt!(
        "acceptance",
        "acceptance/subject",
        "Release acceptance: the issues handed to the planner",
        false
    ),
    prompt!(
        "phrases",
        "acceptance/messages",
        "Wording of the release-acceptance records and issues (key: text)",
        false
    ),
    prompt!(
        "planner",
        "planner/intervention",
        "Autonomous planner prompt and its action format",
        true
    ),
    prompt!(
        "planner",
        "planner/slice-rules",
        "Planner: the slice rules a new or split ticket follows",
        false
    ),
    prompt!(
        "planner",
        "planner/host-remedies",
        "Planner: how to fix a host-fault signature inside the project",
        false
    ),
    prompt!(
        "planner",
        "planner/plan-summary",
        "The plan as the planner sees it",
        false
    ),
    prompt!(
        "plan",
        "plan/outline",
        "Plan generation, step 1: specification and outline",
        true
    ),
    prompt!(
        "plan",
        "plan/scope-card",
        "Planning inside a scope: the card and the rules (included by the outline, area and import prompts)",
        false
    ),
    prompt!(
        "plan",
        "plan/import-spec",
        "Importing a project: the existing-project rules of plan generation",
        false
    ),
    prompt!(
        "plan",
        "plan/import-dossier",
        "Importing a project: the project dossier the scan writes",
        false
    ),
    prompt!(
        "plan",
        "plan/import-discovery",
        "Importing a project: discovery chat that asks only what the docs do not answer",
        true
    ),
    prompt!(
        "plan",
        "plan/area",
        "Plan generation, step 2: slices of one capability area",
        true
    ),
    prompt!(
        "plan",
        "plan/increment-outline",
        "Adding to an existing project, step 1: outline the new capability areas",
        true
    ),
    prompt!(
        "plan",
        "plan/increment-area",
        "Adding to an existing project, step 2: slices of one new capability area",
        true
    ),
    prompt!(
        "plan",
        "plan/increment-spec",
        "Adding to an existing project, step 3: the specification section of the increment",
        true
    ),
    prompt!(
        "plan",
        "plan/merge-repair",
        "Plan generation: repair the merged plan",
        true
    ),
    prompt!(
        "plan",
        "plan/budget",
        "Plan generation: the proposed spending cap with confidence",
        true
    ),
    prompt!(
        "plan",
        "plan/decisions",
        "Plan generation: carry the confirmed checks and decisions into the slices' criteria",
        true
    ),
    prompt!(
        "plan",
        "plan/rewrite",
        "Wizard: sharper rewrites of vague answers",
        true
    ),
    prompt!(
        "plan",
        "plan/spec-checks",
        "Specification section: how we will know it works",
        false
    ),
    prompt!(
        "plan",
        "plan/spec-decisions",
        "Specification section: decisions and edge cases",
        false
    ),
    prompt!(
        "plan",
        "plan/repair",
        "Plan generation: problems found by the lint",
        false
    ),
    prompt!(
        "plan",
        "plan/signal-footer",
        "Plan generation: the closing signal line",
        true
    ),
    prompt!(
        "plan",
        "plan/spec-stack",
        "Stack section added to a specification that lacks one",
        false
    ),
    prompt!(
        "plan",
        "plan/spec-conventions",
        "Conventions section added to a specification that lacks one",
        false
    ),
    prompt!(
        "plan",
        "plan/spec-design",
        "Design section added to the specification of a graphical app",
        false
    ),
    prompt!(
        "plan",
        "plan/spec-scaffold",
        "Scaffold section added to a specification whose plan uses one",
        false
    ),
    prompt!("plan", "plan/chat", "Planning chat frame (desktop)", false),
    prompt!(
        "notes",
        "notes/harness-retry",
        "After a dispatch ended without a valid signal",
        true
    ),
    prompt!(
        "notes",
        "notes/outside-scope",
        "A change outside the scope's may-change paths was put back",
        false
    ),
    prompt!(
        "notes",
        "notes/must-fail-refused",
        "Advance refused: must-fail commands did not fail",
        false
    ),
    prompt!(
        "notes",
        "notes/regress-first-step",
        "Regress signalled from the first step",
        false
    ),
    prompt!(
        "notes",
        "notes/regression-feedback",
        "Feedback delivered to the step a failure returned to",
        false
    ),
    prompt!(
        "notes",
        "notes/promotion",
        "A stronger model takes a step over after promotion",
        false
    ),
    prompt!(
        "notes",
        "notes/command-failed",
        "Outcome of a failed commands step",
        false
    ),
    prompt!(
        "notes",
        "notes/check-failed",
        "A commands step failed and sent the ticket back",
        false
    ),
    prompt!(
        "notes",
        "notes/gate-rejected",
        "A human rejected the ticket at a gate",
        false
    ),
    prompt!(
        "notes",
        "notes/gate-approved",
        "A human approved the ticket at a gate",
        false
    ),
    prompt!(
        "notes",
        "notes/merge-conflict",
        "Automatic merge-conflict resolution",
        true
    ),
    prompt!(
        "notes",
        "notes/merge-gate-failure",
        "The merge gate failed on the merged result",
        false
    ),
    prompt!(
        "reasons",
        "reasons/budget-stop",
        "Escalation: stopped by the per-dispatch budget",
        false
    ),
    prompt!(
        "reasons",
        "reasons/permission-denied",
        "Escalation: an agent was refused a command",
        false
    ),
    prompt!(
        "reasons",
        "reasons/setup-command-rejected",
        "Why a registered setup command was refused",
        false
    ),
    prompt!(
        "notes",
        "notes/setup-commands-rejected",
        "Note to the agent: setup commands PRISM refused",
        false
    ),
    prompt!(
        "reasons",
        "reasons/declared-deviation",
        "Escalation: an advance declared a deviation from the ticket",
        false
    ),
    prompt!(
        "reasons",
        "reasons/environment-blocker",
        "Escalation: the machine is the problem (one line shown to a person)",
        false
    ),
    prompt!(
        "reasons",
        "reasons/environment-blocker-detail",
        "Escalation: the machine is the problem (what to do)",
        false
    ),
    prompt!(
        "shared",
        "shared/deviation-markers",
        "Phrases that mark a declared deviation or an environment problem (kind: phrase)",
        false
    ),
    prompt!(
        "reasons",
        "reasons/base-broken",
        "Planner subject: a command fails on the integration branch itself",
        false
    ),
    prompt!(
        "notes",
        "notes/base-fixed",
        "Note to the agent: the integration branch is fixed",
        false
    ),
    prompt!(
        "notes",
        "notes/review-fixed",
        "Note to the reviewer: the planner's fixes for its findings are merged",
        false
    ),
    prompt!(
        "reasons",
        "reasons/step-cap",
        "Escalation: step cap reached",
        false
    ),
    prompt!(
        "reasons",
        "reasons/rework-loop",
        "Escalation: QA round limit reached",
        false
    ),
    prompt!(
        "reasons",
        "reasons/rounds-exhausted",
        "Escalation: a step's round limit reached",
        false
    ),
    prompt!(
        "reasons",
        "reasons/spiral",
        "Escalation: a step failed too many times in a row (card for a person)",
        false
    ),
    prompt!(
        "reasons",
        "reasons/required-command-failed",
        "Escalation: a required command failed",
        false
    ),
    prompt!(
        "reasons",
        "reasons/merge-gate-failed",
        "Escalation: the merge gate keeps failing",
        false
    ),
    prompt!(
        "reasons",
        "reasons/setup-failed",
        "Escalation: a setup command failed",
        false
    ),
    prompt!(
        "reasons",
        "reasons/scaffold-failed",
        "The run is blocked: the project scaffold could not be generated",
        false
    ),
    prompt!(
        "board",
        "board/missing-prerequisite",
        "Board text for a ticket held for a missing tool",
        false
    ),
    prompt!(
        "probe",
        "probe/usage-probe",
        "One-line availability probe",
        false
    ),
    prompt!(
        "probe",
        "probe/cross-check",
        "One-line limit cross-check",
        false
    ),
    prompt!(
        "board",
        "board/human-assigned",
        "Board text for a ticket a person builds",
        false
    ),
    prompt!(
        "board",
        "board/human-request",
        "The one card a person gets for an environment problem or a decision",
        false
    ),
    prompt!(
        "board",
        "board/human-joined",
        "Board text for a ticket that joins an open request",
        false
    ),
    prompt!(
        "board",
        "board/pack-card",
        "The card a person gets to approve an add-on pack, or when one keeps failing",
        false
    ),
    prompt!(
        "board",
        "board/human-gate",
        "Board text for a ticket waiting for approval",
        false
    ),
    prompt!(
        "bridge",
        "bridge/tool-protocol",
        "Local models: how to call tools in plain text",
        false
    ),
    prompt!(
        "bridge",
        "bridge/tool-call-repair",
        "Local models: sent after a tool call without arguments",
        false
    ),
    prompt!(
        "phrases",
        "board/records",
        "Wording of the records PRISM writes on the board (key: text)",
        false
    ),
    prompt!(
        "phrases",
        "detect/reasons",
        "Wording of the reasons project-kind detection gives, by signal id (key: text)",
        false
    ),
    prompt!(
        "phrases",
        "plan/lint-messages",
        "Wording of plan lint findings, by code (key: text)",
        false
    ),
    prompt!(
        "phrases",
        "planner/messages",
        "Wording of plan rejections and planner effects (key: text)",
        false
    ),
    prompt!(
        "phrases",
        "bridge/markers",
        "Local models: markers and the tool listing format (key: text)",
        false
    ),
    prompt!(
        "skill",
        "skill/prism-cli",
        "The skill file dropped into each worktree",
        true
    ),
    agent!("discovery-grill-me.md", "Planning: discovery", false),
    agent!(
        "spec-architect.md",
        "Planner guidance: specification and stack",
        false
    ),
    agent!(
        "slice-planner.md",
        "Planner guidance: slices, layout, environment",
        false
    ),
    agent!("e2e-implementer.md", "Role: implement (e2e_only)", false),
    agent!("e2e-qa-reviewer.md", "Role: qa (e2e_only)", false),
    agent!("vision-e2e.md", "Role: milestone check", false),
    agent!(
        "high-stakes-reviewer.md",
        "Role: high-stakes review (integration slices, milestones)",
        false
    ),
    agent!("tdd-author.md", "Role: test author (tdd)", false),
    agent!("implementer.md", "Role: implement (tdd)", false),
    agent!("qa-style-reviewer.md", "Role: qa (tdd)", false),
];

/// The compiled default for a workspace-relative path, if there is one.
pub fn template_def(rel_path: &str) -> Option<&'static TemplateDef> {
    let wanted = rel_path.trim().trim_start_matches("./").replace('\\', "/");
    TEMPLATES.iter().find(|t| t.path == wanted)
}

fn prompt_rel_path(name: &str) -> String {
    format!(
        "{PROMPTS_REL_DIR}/{}.md",
        name.trim().trim_end_matches(".md")
    )
}

// ---------------------------------------------------------------------------------------------
// Data
// ---------------------------------------------------------------------------------------------

/// One row of a list: named fields (a plain item is the field `item`).
pub type Row = BTreeMap<String, String>;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Val {
    Text(String),
    List(Vec<Row>),
}

/// The values a template is rendered with. Only data goes in here, never prose.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Data(BTreeMap<String, Val>);

impl Data {
    pub fn new() -> Self {
        Self::default()
    }

    /// A text value.
    pub fn set(mut self, key: &str, value: impl Into<String>) -> Self {
        self.0.insert(key.to_string(), Val::Text(value.into()));
        self
    }

    /// A text value that may be absent (absent renders as empty and is false in `#if`).
    pub fn opt(self, key: &str, value: Option<&str>) -> Self {
        self.set(key, value.unwrap_or_default())
    }

    /// A flag for `{{#if}}`.
    pub fn flag(self, key: &str, on: bool) -> Self {
        self.set(key, if on { "true" } else { "" })
    }

    /// A list of plain items (`{{item}}`).
    pub fn list<I, S>(mut self, key: &str, items: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let rows = items
            .into_iter()
            .map(|s| Row::from([("item".to_string(), s.into())]))
            .collect();
        self.0.insert(key.to_string(), Val::List(rows));
        self
    }

    /// A list of rows with named fields.
    pub fn rows(mut self, key: &str, rows: Vec<Row>) -> Self {
        self.0.insert(key.to_string(), Val::List(rows));
        self
    }

    pub fn set_mut(&mut self, key: &str, value: impl Into<String>) {
        self.0.insert(key.to_string(), Val::Text(value.into()));
    }
}

/// Build a [`Row`] from `(field, value)` pairs.
pub fn row<const N: usize>(fields: [(&str, String); N]) -> Row {
    fields
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Engine
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
enum Node {
    Text(String),
    Var(String),
    Include(String),
    If {
        name: String,
        then: Vec<Node>,
        otherwise: Vec<Node>,
    },
    Each {
        name: String,
        body: Vec<Node>,
    },
}

/// Drop the line break and indentation around block tags that stand alone on a line.
fn strip_standalone_tags(template: &str) -> String {
    let mut out = String::with_capacity(template.len());
    for line in template.split_inclusive('\n') {
        let trimmed = line.trim();
        let standalone = trimmed.starts_with("{{")
            && trimmed.ends_with("}}")
            && trimmed.matches("{{").count() == 1
            && {
                let inner = trimmed[2..trimmed.len() - 2].trim();
                inner.starts_with('#') || inner.starts_with('/') || inner == "else"
            };
        if standalone {
            out.push_str(trimmed);
        } else {
            out.push_str(line);
        }
    }
    out
}

fn parse(template: &str) -> Vec<Node> {
    let source = strip_standalone_tags(template);
    let mut pos = 0usize;
    let (nodes, _) = parse_until(&source, &mut pos, &[]);
    nodes
}

/// Parse nodes until one of `stops` (`else`, `/if`, `/each`) or the end. Returns the nodes and
/// the stop tag that ended them.
fn parse_until(source: &str, pos: &mut usize, stops: &[&str]) -> (Vec<Node>, Option<String>) {
    let mut nodes = Vec::new();
    let push_text = |nodes: &mut Vec<Node>, text: &str| {
        if !text.is_empty() {
            nodes.push(Node::Text(text.to_string()));
        }
    };
    while *pos < source.len() {
        let rest = &source[*pos..];
        let Some(open) = rest.find("{{") else {
            push_text(&mut nodes, rest);
            *pos = source.len();
            break;
        };
        // `\{{` is a literal `{{`.
        if open > 0 && rest.as_bytes()[open - 1] == b'\\' {
            push_text(&mut nodes, &rest[..open - 1]);
            push_text(&mut nodes, "{{");
            *pos += open + 2;
            continue;
        }
        let Some(close) = rest[open..].find("}}") else {
            push_text(&mut nodes, rest);
            *pos = source.len();
            break;
        };
        push_text(&mut nodes, &rest[..open]);
        let tag = rest[open + 2..open + close].trim().to_string();
        *pos += open + close + 2;
        if stops.contains(&tag.as_str()) {
            return (nodes, Some(tag));
        }
        if let Some(name) = tag.strip_prefix("#if ") {
            let (then, stop) = parse_until(source, pos, &["else", "/if"]);
            let otherwise = if stop.as_deref() == Some("else") {
                parse_until(source, pos, &["/if"]).0
            } else {
                Vec::new()
            };
            nodes.push(Node::If {
                name: name.trim().to_string(),
                then,
                otherwise,
            });
        } else if let Some(name) = tag.strip_prefix("#each ") {
            let (body, _) = parse_until(source, pos, &["/each"]);
            nodes.push(Node::Each {
                name: name.trim().to_string(),
                body,
            });
        } else if let Some(name) = tag.strip_prefix('>') {
            nodes.push(Node::Include(name.trim().to_string()));
        } else {
            nodes.push(Node::Var(tag));
        }
    }
    (nodes, None)
}

struct Scope<'a> {
    data: &'a Data,
    row: Option<(&'a Row, usize)>,
}

impl Scope<'_> {
    fn text(&self, name: &str) -> Option<String> {
        if let Some((row, index)) = self.row {
            if name == "index" {
                return Some(index.to_string());
            }
            if let Some(value) = row.get(name) {
                return Some(value.clone());
            }
        }
        match self.data.0.get(name) {
            Some(Val::Text(text)) => Some(text.clone()),
            Some(Val::List(rows)) => Some(
                rows.iter()
                    .filter_map(|r| r.get("item").cloned())
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
            None => None,
        }
    }

    fn truthy(&self, name: &str) -> Option<bool> {
        if let Some((row, _)) = self.row {
            if let Some(value) = row.get(name) {
                return Some(!value.trim().is_empty());
            }
        }
        match self.data.0.get(name) {
            Some(Val::Text(text)) => Some(!text.trim().is_empty()),
            Some(Val::List(rows)) => Some(!rows.is_empty()),
            None => None,
        }
    }
}

type Includer<'a> = &'a dyn Fn(&str) -> Option<String>;

fn render_nodes(
    nodes: &[Node],
    scope: &Scope<'_>,
    include: Includer<'_>,
    depth: usize,
    unknown: &mut Vec<String>,
    out: &mut String,
) {
    let note_unknown = |name: &str, unknown: &mut Vec<String>| {
        if !unknown.iter().any(|u| u == name) {
            unknown.push(name.to_string());
        }
    };
    for node in nodes {
        match node {
            Node::Text(text) => out.push_str(text),
            Node::Var(name) => match scope.text(name) {
                Some(value) => out.push_str(&value),
                None => {
                    // Left visible so the author sees what was not filled in.
                    out.push_str(&format!("{{{{{name}}}}}"));
                    note_unknown(name, unknown);
                }
            },
            Node::Include(name) => match include(name).filter(|_| depth < 8) {
                Some(text) => render_nodes(&parse(&text), scope, include, depth + 1, unknown, out),
                None => {
                    out.push_str(&format!("{{{{> {name}}}}}"));
                    note_unknown(&format!("> {name}"), unknown);
                }
            },
            Node::If {
                name,
                then,
                otherwise,
            } => {
                let on = scope.truthy(name).unwrap_or_else(|| {
                    note_unknown(name, unknown);
                    false
                });
                let branch = if on { then } else { otherwise };
                render_nodes(branch, scope, include, depth, unknown, out);
            }
            Node::Each { name, body } => match scope.data.0.get(name) {
                Some(Val::List(rows)) => {
                    for (idx, row) in rows.iter().enumerate() {
                        let inner = Scope {
                            data: scope.data,
                            row: Some((row, idx + 1)),
                        };
                        render_nodes(body, &inner, include, depth, unknown, out);
                    }
                }
                Some(Val::Text(_)) => {}
                None => note_unknown(name, unknown),
            },
        }
    }
}

/// Render template text with `data`. Returns the text and the placeholder names that were not
/// in the data. `include` resolves `{{> name}}`.
pub fn render_text(template: &str, data: &Data, include: Includer<'_>) -> (String, Vec<String>) {
    let mut out = String::new();
    let mut unknown = Vec::new();
    let scope = Scope { data, row: None };
    render_nodes(&parse(template), &scope, include, 0, &mut unknown, &mut out);
    (out, unknown)
}

/// The placeholder names a template uses (variables, conditions, lists and includes).
pub fn placeholders(template: &str) -> Vec<String> {
    fn walk(nodes: &[Node], out: &mut Vec<String>) {
        for node in nodes {
            let name = match node {
                Node::Text(_) => continue,
                Node::Var(name) => name.clone(),
                Node::Include(name) => format!("> {name}"),
                Node::If {
                    name,
                    then,
                    otherwise,
                } => {
                    walk(then, out);
                    walk(otherwise, out);
                    name.clone()
                }
                Node::Each { name, body } => {
                    walk(body, out);
                    name.clone()
                }
            };
            if !out.contains(&name) {
                out.push(name);
            }
        }
    }
    let mut out = Vec::new();
    walk(&parse(template), &mut out);
    out.sort();
    out
}

// ---------------------------------------------------------------------------------------------
// Files, notices
// ---------------------------------------------------------------------------------------------

/// Something a render wants the run to report (an event plus a board note).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptNotice {
    pub workspace_root: PathBuf,
    /// `"populated"` (a missing or empty file was written from the compiled default),
    /// `"unknown_placeholder"` or `"missing"` (no file and no compiled default).
    pub kind: String,
    /// Workspace-relative file.
    pub file: String,
    pub detail: String,
}

static NOTICES: Mutex<Vec<PromptNotice>> = Mutex::new(Vec::new());
static REPORTED: Mutex<Option<HashSet<(PathBuf, String, String)>>> = Mutex::new(None);

fn push_notice(root: &Path, kind: &str, file: &str, detail: String) {
    let key = (
        root.to_path_buf(),
        file.to_string(),
        format!("{kind}:{detail}"),
    );
    {
        let mut reported = REPORTED.lock().unwrap_or_else(|e| e.into_inner());
        // Unknown placeholders are reported once per run, not once per dispatch.
        if matches!(kind, "unknown_placeholder" | "design_problem")
            && !reported.get_or_insert_with(HashSet::new).insert(key)
        {
            return;
        }
    }
    NOTICES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(PromptNotice {
            workspace_root: root.to_path_buf(),
            kind: kind.to_string(),
            file: file.to_string(),
            detail,
        });
}

/// Report a problem with a file the prompts depend on (once per run); the runner records it as a
/// `prompt_problem` event.
pub fn report_problem(workspace_root: &Path, file: &str, detail: &str) {
    push_notice(workspace_root, "design_problem", file, detail.to_string());
}

/// Take the notices raised for `workspace_root` since the last call.
pub fn take_notices(workspace_root: &Path) -> Vec<PromptNotice> {
    let mut all = NOTICES.lock().unwrap_or_else(|e| e.into_inner());
    let (mine, rest): (Vec<_>, Vec<_>) = all
        .drain(..)
        .partition(|n| n.workspace_root == workspace_root);
    *all = rest;
    mine
}

/// Forget which unknown placeholders were reported for `workspace_root` (a new run starts).
pub fn reset_reported(workspace_root: &Path) {
    if let Some(set) = REPORTED.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        set.retain(|(root, _, _)| root != workspace_root);
    }
}

fn write_file(path: &Path, content: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    crate::fs_util::atomic_write(path, content.as_bytes())
}

/// Read a workspace file that has a compiled default. A missing or empty file is first written
/// from the default (reported as a `populated` notice) and then read from disk. Returns `None`
/// when the file is missing and has no default, or cannot be read.
pub fn read_file(workspace_root: &Path, rel_path: &str) -> Option<String> {
    let text = read_file_inner(workspace_root, rel_path)?;
    log_read(workspace_root, rel_path, &text);
    Some(text)
}

fn read_file_inner(workspace_root: &Path, rel_path: &str) -> Option<String> {
    let path = workspace_root.join(rel_path);
    let existing = std::fs::read_to_string(&path).ok();
    if let Some(text) = existing.filter(|t| !t.trim().is_empty()) {
        return Some(text);
    }
    let Some(def) = template_def(rel_path) else {
        push_notice(
            workspace_root,
            "missing",
            rel_path,
            "the file does not exist or is empty and PRISM has no factory default for it".into(),
        );
        return None;
    };
    match write_file(&path, def.default) {
        Ok(()) => {
            crate::factory_files::record_written(
                workspace_root,
                [(def.path.to_string(), def.default.as_bytes())],
            );
            push_notice(
                workspace_root,
                "populated",
                rel_path,
                "the file was missing or empty and was written from the factory default".into(),
            )
        }
        Err(err) => {
            push_notice(
                workspace_root,
                "missing",
                rel_path,
                format!("the file is missing and could not be written: {err}"),
            );
            return None;
        }
    }
    std::fs::read_to_string(&path).ok()
}

thread_local! {
    static READ_LOG: std::cell::RefCell<BTreeMap<String, crate::fingerprint::PromptFileHash>> =
        const { std::cell::RefCell::new(BTreeMap::new()) };
    static SHOWN: std::cell::RefCell<std::collections::BTreeSet<String>> =
        const { std::cell::RefCell::new(std::collections::BTreeSet::new()) };
}

/// Record that the prompt of this thread's dispatch showed optional piece `piece` (`nav`,
/// `setup`, `rework`, ...). Included partials are already in the read log; this names the inline
/// pieces. Cleared by [`begin_read_log`]; read with [`shown`].
pub fn mark_shown(piece: &str) {
    SHOWN.with(|s| {
        s.borrow_mut().insert(piece.to_string());
    });
}

/// The pieces marked with [`mark_shown`] since [`begin_read_log`], sorted.
pub fn shown() -> Vec<String> {
    SHOWN.with(|s| s.borrow().iter().cloned().collect())
}

fn log_read(workspace_root: &Path, rel_path: &str, text: &str) {
    let rel = rel_path.to_string();
    let status = match template_def(rel_path) {
        Some(def) => status_of(workspace_root, Some(text), def).to_string(),
        None => "custom".to_string(),
    };
    let entry = crate::fingerprint::PromptFileHash {
        path: rel.clone(),
        hash: crate::fingerprint::hash_content(text),
        status,
    };
    READ_LOG.with(|log| {
        log.borrow_mut().insert(rel, entry);
    });
}

/// Start a fresh per-dispatch read log on this thread: every template and agent file read through
/// [`read_file`] from now on is recorded (path, content hash, status).
pub fn begin_read_log() {
    READ_LOG.with(|log| log.borrow_mut().clear());
    SHOWN.with(|s| s.borrow_mut().clear());
}

/// The files read on this thread since [`begin_read_log`], sorted by path. The log is kept, so a
/// later call still sees them until the next `begin_read_log`.
pub fn read_log() -> Vec<crate::fingerprint::PromptFileHash> {
    READ_LOG.with(|log| log.borrow().values().cloned().collect())
}

/// Write every missing or empty file that has a compiled default (a workspace is opened, created
/// or validated), and upgrade files that are an untouched older factory version (see
/// [`crate::factory_files`]; the upgraded files are reported through
/// [`crate::factory_files::take_upgraded`]). A file the user edited is never touched. Returns the
/// files written.
pub fn ensure_files(workspace_root: &Path) -> Vec<String> {
    crate::factory_files::sync_all(
        workspace_root,
        TEMPLATES
            .iter()
            .map(|def| (def.path.to_string(), def.default.as_bytes())),
    )
    .0
}

/// THE entry point for text an agent reads: render the template `name` (a path under
/// `.prism/prompts/` without `.md`, e.g. `slice/frame`) from the workspace's file with `data`.
///
/// The file on disk is read on every call. Problems never fail the caller: a missing template
/// without a default renders as a visible marker, unknown placeholders stay visible, and both are
/// queued as notices (see [`take_notices`]).
pub fn render(workspace_root: &Path, name: &str, data: &Data) -> String {
    let rel = prompt_rel_path(name);
    let Some(template) = read_file(workspace_root, &rel) else {
        return format!("[[missing prompt template: {rel}]]");
    };
    let include = |included: &str| read_file(workspace_root, &prompt_rel_path(included));
    let (text, unknown) = render_text(&template, data, &include);
    for name in unknown {
        push_notice(workspace_root, "unknown_placeholder", &rel, name);
    }
    text
}

/// The role instructions at `rel_path` (an `agent_spec`), read from disk; a missing or empty
/// built-in file is populated first.
pub fn read_agent_spec(workspace_root: &Path, rel_path: &str) -> Option<String> {
    read_file(workspace_root, rel_path.trim().trim_start_matches("./"))
}

/// `key: value` lines of `shared/board-labels.md` (lines starting with `#` and blank lines are
/// ignored).
pub fn labels(workspace_root: &Path) -> BTreeMap<String, String> {
    let text =
        read_file(workspace_root, &prompt_rel_path("shared/board-labels")).unwrap_or_default();
    parse_labels(&text)
}

pub fn parse_labels(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Phrase files: short texts keyed by a stable code
// ---------------------------------------------------------------------------------------------

thread_local! {
    static SCOPE_ROOT: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// Run `f` with `workspace_root` as the workspace [`phrase_scoped`] reads its files from (on this
/// thread). Used where a workspace cannot be passed down (plan validation, plan lints).
pub fn with_root<T>(workspace_root: &Path, f: impl FnOnce() -> T) -> T {
    let previous = SCOPE_ROOT.with(|r| r.replace(Some(workspace_root.to_path_buf())));
    let out = f();
    SCOPE_ROOT.with(|r| *r.borrow_mut() = previous);
    out
}

/// One phrase out of the text of a `key: text` file.
pub fn phrase_in(file_text: &str, key: &str, pairs: &[(&str, String)]) -> String {
    let entries = parse_labels(file_text);
    // `code.2` falls back to `code`; a code without an entry is shown raw.
    let base = key.split('.').next().unwrap_or(key);
    let Some(text) = entries.get(key).or_else(|| entries.get(base)) else {
        return key.to_string();
    };
    let mut data = Data::new();
    for (name, value) in pairs {
        data.set_mut(name, value.clone());
    }
    render_text(
        &text.replace("\\n", "\n").replace("\\s", " "),
        &data,
        &|_| None,
    )
    .0
}

/// One phrase of a `key: text` file (`name` is a path under `.prism/prompts/` without `.md`),
/// read from the workspace and rendered with `pairs`. `\n` in the text is a line break. A key
/// the file does not define is returned as it is, so the stable code stays visible.
pub fn phrase(workspace_root: &Path, name: &str, key: &str, pairs: &[(&str, String)]) -> String {
    let text = read_file(workspace_root, &prompt_rel_path(name)).unwrap_or_default();
    phrase_in(&text, key, pairs)
}

/// [`phrase`] for the workspace set by [`with_root`] on this thread. Outside such a scope (no
/// dispatch is involved: tests, the CLI validating a file) the factory default wording is used.
pub fn phrase_scoped(name: &str, key: &str, pairs: &[(&str, String)]) -> String {
    match SCOPE_ROOT.with(|r| r.borrow().clone()) {
        Some(root) => phrase(&root, name, key, pairs),
        None => {
            let text = template_def(&prompt_rel_path(name))
                .map(|d| d.default)
                .unwrap_or_default();
            phrase_in(text, key, pairs)
        }
    }
}

/// The text of the file `name` (a path under `.prism/prompts/` without `.md`) for the workspace
/// set by [`with_root`]; the factory default outside such a scope.
pub fn text_scoped(name: &str) -> String {
    match SCOPE_ROOT.with(|r| r.borrow().clone()) {
        Some(root) => read_file(&root, &prompt_rel_path(name)).unwrap_or_default(),
        None => template_def(&prompt_rel_path(name))
            .map(|d| d.default.to_string())
            .unwrap_or_default(),
    }
}

// ---------------------------------------------------------------------------------------------
// Status, diff, restore
// ---------------------------------------------------------------------------------------------

/// A template or agent file and how it relates to its factory default.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PromptFileStatus {
    pub path: String,
    pub group: String,
    pub purpose: String,
    /// `"default"`, `"outdated"` (untouched older default, upgraded on open), `"modified"` (edited
    /// by the user), `"missing"`, or `"custom"` (no factory default).
    pub status: String,
    /// Placeholders the file uses that the factory default does not (likely typos).
    pub unknown_placeholders: Vec<String>,
    /// True when the file should state the signal format and no longer mentions `"signal"`.
    pub signal_missing: bool,
}

/// `"default"`, `"outdated"` (an untouched older default that will be upgraded), `"modified"` or
/// `"missing"` for `content` of the file `def` describes.
fn status_of(workspace_root: &Path, content: Option<&str>, def: &TemplateDef) -> &'static str {
    use crate::factory_files::{FileState, Store};
    match Store::load(workspace_root).state(
        def.path,
        content.map(str::as_bytes),
        def.default.as_bytes(),
    ) {
        FileState::Missing => "missing",
        FileState::Default => "default",
        FileState::Outdated => "outdated",
        FileState::Modified => "modified",
    }
}

fn file_status(workspace_root: &Path, def: &TemplateDef) -> PromptFileStatus {
    let content = std::fs::read_to_string(workspace_root.join(def.path)).ok();
    let status = status_of(workspace_root, content.as_deref(), def);
    let known = placeholders(def.default);
    let (unknown_placeholders, signal_missing) = match content.as_deref() {
        Some(text) if matches!(status, "modified" | "outdated") => (
            placeholders(text)
                .into_iter()
                .filter(|p| !known.contains(p) && !matches!(p.as_str(), "item" | "index"))
                .collect(),
            def.wants_signal && !text.contains("signal"),
        ),
        _ => (Vec::new(), false),
    };
    PromptFileStatus {
        path: def.path.to_string(),
        group: def.group.to_string(),
        purpose: def.purpose.to_string(),
        status: status.to_string(),
        unknown_placeholders,
        signal_missing,
    }
}

/// Every prompt and agent file of the workspace: the ones with a factory default, plus any other
/// `.md` under the two folders (status `custom`).
pub fn list_files(workspace_root: &Path) -> Vec<PromptFileStatus> {
    let mut out: Vec<PromptFileStatus> = TEMPLATES
        .iter()
        .map(|def| file_status(workspace_root, def))
        .collect();
    let mut stack = vec![
        workspace_root.join(PROMPTS_REL_DIR),
        workspace_root.join(AGENTS_REL_DIR),
    ];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            if path.extension().and_then(|e| e.to_str()) != Some("md") {
                continue;
            }
            let rel = path
                .strip_prefix(workspace_root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            if template_def(&rel).is_some() {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            let is_agent = rel.starts_with(AGENTS_REL_DIR);
            out.push(PromptFileStatus {
                path: rel,
                group: if is_agent { "agents" } else { "custom" }.to_string(),
                purpose: "No factory default".to_string(),
                status: "custom".to_string(),
                unknown_placeholders: Vec::new(),
                signal_missing: is_agent && !text.contains("signal"),
            });
        }
    }
    out.sort_by(|a, b| {
        (a.group.as_str(), a.path.as_str()).cmp(&(b.group.as_str(), b.path.as_str()))
    });
    out
}

/// Resolve what a user typed (`slice/frame`, `slice/frame.md`, `.prism/prompts/slice/frame.md`,
/// `agents/qa.md`, `e2e-implementer.md`) to a file with a factory default.
pub fn resolve_def(name: &str) -> Option<&'static TemplateDef> {
    let cleaned = name.trim().trim_start_matches("./").replace('\\', "/");
    let with_md = if cleaned.ends_with(".md") {
        cleaned.clone()
    } else {
        format!("{cleaned}.md")
    };
    [
        with_md.clone(),
        format!("{PROMPTS_REL_DIR}/{with_md}"),
        format!("{AGENTS_REL_DIR}/{with_md}"),
        format!(".prism/{with_md}"),
    ]
    .iter()
    .find_map(|candidate| template_def(candidate))
}

/// A line diff of the workspace file against its factory default (`-` default, `+` file). Empty
/// when they are identical.
pub fn diff_against_default(workspace_root: &Path, def: &TemplateDef) -> String {
    let current = std::fs::read_to_string(workspace_root.join(def.path)).unwrap_or_default();
    line_diff(def.default, &current)
}

/// A minimal line diff (longest common subsequence), `-` for lines only in `old`, `+` for lines
/// only in `new`, two spaces for common lines. Empty when the texts are equal.
pub fn line_diff(old: &str, new: &str) -> String {
    if old == new {
        return String::new();
    }
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    let mut lcs = vec![vec![0u32; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            lcs[i][j] = if a[i] == b[j] {
                lcs[i + 1][j + 1] + 1
            } else {
                lcs[i + 1][j].max(lcs[i][j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut out = String::new();
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            out.push_str(&format!("  {}\n", a[i]));
            i += 1;
            j += 1;
        } else if j < b.len() && (i == a.len() || lcs[i][j + 1] >= lcs[i + 1][j]) {
            out.push_str(&format!("+ {}\n", b[j]));
            j += 1;
        } else {
            out.push_str(&format!("- {}\n", a[i]));
            i += 1;
        }
    }
    out
}

/// Overwrite a file with its factory default: the one explicit action that replaces an edit.
pub fn restore_default(workspace_root: &Path, def: &TemplateDef) -> std::io::Result<()> {
    write_file(&workspace_root.join(def.path), def.default)?;
    crate::factory_files::record_written(
        workspace_root,
        [(def.path.to_string(), def.default.as_bytes())],
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_include(_: &str) -> Option<String> {
        None
    }

    #[test]
    fn values_conditions_lists_and_includes_render() {
        let data = Data::new()
            .set("ticket.id", "T01")
            .flag("can_regress", false)
            .list("criteria", ["first", "second"])
            .rows(
                "slices",
                vec![row([("id", "A".to_string()), ("owns", "x".to_string())])],
            );
        let template = "Ticket {{ticket.id}}\n{{#if can_regress}}\nregress\n{{else}}\nstay\n{{/if}}\n{{#each criteria}}\n  {{index}}. {{item}}\n{{/each}}\n{{#each slices}}{{id}} owns {{owns}} of {{ticket.id}}{{/each}}\n{{> shared/x}}|{{criteria}}";
        let include = |name: &str| (name == "shared/x").then(|| "inc {{ticket.id}}".to_string());
        let (text, unknown) = render_text(template, &data, &include);
        assert_eq!(
            text,
            "Ticket T01\nstay\n  1. first\n  2. second\nA owns x of T01\ninc T01|first, second"
        );
        assert!(unknown.is_empty());
    }

    #[test]
    fn unknown_placeholders_stay_visible_and_are_reported_and_data_is_never_reparsed() {
        let data = Data::new().set("note", "literal {{ticket.id}} in data");
        let (text, unknown) = render_text(
            "{{note}} / {{tikcet.id}} / \\{{raw}} / {{#if nope}}x{{/if}}{{> gone}}",
            &data,
            &no_include,
        );
        assert_eq!(
            text,
            "literal {{ticket.id}} in data / {{tikcet.id}} / {{raw}} / {{> gone}}"
        );
        assert_eq!(unknown, vec!["tikcet.id", "nope", "> gone"]);
        assert_eq!(
            placeholders("{{a}} {{#if b}}{{c}}{{/if}} {{#each d}}{{item}}{{/each}} {{> e}}"),
            vec!["> e", "a", "b", "c", "d", "item"]
        );
    }

    #[test]
    fn every_default_template_parses_and_uses_only_closed_blocks() {
        for def in TEMPLATES {
            assert!(!def.default.trim().is_empty(), "{} is empty", def.path);
            if def.group == "agents" || def.group == "docs" {
                continue;
            }
            let opens = def.default.matches("{{#").count();
            let closes = def.default.matches("{{/").count();
            assert_eq!(opens, closes, "unbalanced blocks in {}", def.path);
        }
    }

    #[test]
    fn line_diff_marks_only_the_changed_lines() {
        assert_eq!(line_diff("a\nb\n", "a\nb\n"), "");
        assert_eq!(line_diff("a\nb\nc\n", "a\nx\nc\n"), "  a\n+ x\n- b\n  c\n");
    }
}
