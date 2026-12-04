//! Project scaffolds: deterministic starting projects kept as data.
//!
//! A scaffold is a folder under `.prism/scaffolds/<id>/` holding `scaffold.toml` (what it is,
//! its parameters, the generator commands, the conventions and gates a plan inherits), a `files/`
//! tree of templates and a short `guide.md` for agents. The factory scaffolds are compiled into
//! the binary (see `build.rs`) and are used only to populate missing files and for an explicit
//! restore; a workspace's own folder with the same id always wins. Rust selects, renders and
//! executes; nothing about a language or a project type is written here.
//!
//! Templates use the engine of the prompt files (`{{name}}`, `{{#each areas}}`, `{{#if x}}`).
//! A file whose path mentions `{{area.slug}}` (or another `area.*` name) is written once per
//! item of the `areas` parameter, with `area.name`, `area.slug`, `area.snake`, `area.pascal`,
//! `area.title` and `area.index` set. Inside `{{#each areas}}` the same forms are plain
//! `{{name}}`, `{{slug}}`, `{{snake}}`, `{{pascal}}` and `{{title}}`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use thiserror::Error;

use crate::dag::{Conventions, Prerequisite, ScaffoldChoice};
use crate::launcher::{LaunchConfig, LaunchTargetConfig};
use crate::prompts::{self, Data};
use crate::runner::{CommandExecutionLog, CommandRunner};

/// Workspace-relative folder of the scaffolds.
pub const SCAFFOLDS_REL_DIR: &str = ".prism/scaffolds";

/// Subject prefix of the commit that holds a generated scaffold.
pub const SCAFFOLD_COMMIT_PREFIX: &str = "chore(scaffold): ";

/// Trailer line of that commit's message with the content hash.
pub const SCAFFOLD_HASH_TRAILER: &str = "Scaffold-Hash: ";

/// Workspace-relative file recording the scaffold applied to this workspace (never committed).
pub const SCAFFOLD_RECORD_REL_PATH: &str = ".prism/state/scaffold.json";

mod factory {
    include!(concat!(env!("OUT_DIR"), "/factory_scaffolds.rs"));
}

#[derive(Debug, Error)]
pub enum ScaffoldError {
    #[error("no scaffold `{id}`; available: {available}")]
    Unknown { id: String, available: String },
    #[error("scaffold `{id}` is not usable: {problem}")]
    Invalid { id: String, problem: String },
    #[error("invalid scaffold parameters: {}", .0.join("; "))]
    Params(Vec<String>),
    #[error("the scaffold templates could not be rendered: {}", .0.join("; "))]
    Render(Vec<String>),
    #[error("scaffold command `{command}` failed (exit {exit}):\n{output}")]
    Command {
        command: String,
        exit: String,
        output: String,
    },
    #[error("{0}")]
    Io(String),
}

/// One parameter a scaffold declares.
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ParamSpec {
    pub name: String,
    /// `string` | `identifier` | `list` | `integer` | `boolean`.
    #[serde(rename = "type", default = "default_kind")]
    pub kind: String,
    #[serde(default)]
    pub description: String,
    /// Without a default the parameter is required. A text default may use `{{project_snake}}`
    /// and the earlier parameters.
    #[serde(default)]
    pub default: Option<serde_json::Value>,
    /// For a `list`: the fewest items accepted.
    #[serde(default)]
    pub min_items: usize,
}

fn default_kind() -> String {
    "string".into()
}

fn default_size() -> String {
    "any".into()
}

/// The parsed `scaffold.toml`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScaffoldSpec {
    pub id: String,
    pub name: String,
    pub description: String,
    #[serde(default)]
    pub languages: Vec<String>,
    #[serde(default)]
    pub project_types: Vec<String>,
    /// `small` | `medium` | `large` | `any`.
    #[serde(default = "default_size")]
    pub size: String,
    #[serde(default)]
    pub parameters: Vec<ParamSpec>,
    /// Generator and init commands, run in order in the project directory before the files are
    /// written. They may use identifier, integer and boolean parameters only.
    #[serde(default, deserialize_with = "crate::cmdspec::de_commands")]
    pub commands: Vec<String>,
    /// Commands run after the files are written (a lockfile, an install). Same parameter rule as
    /// `commands`.
    #[serde(default, deserialize_with = "crate::cmdspec::de_commands")]
    pub post_commands: Vec<String>,
    #[serde(default, deserialize_with = "crate::cmdspec::de_commands")]
    pub gate_commands: Vec<String>,
    #[serde(default, deserialize_with = "crate::cmdspec::de_commands")]
    pub setup_commands: Vec<String>,
    #[serde(default)]
    pub ignore_patterns: Vec<String>,
    #[serde(default)]
    pub prerequisites: Vec<Prerequisite>,
    #[serde(default)]
    pub conventions: Conventions,
    #[serde(default)]
    pub launch: Option<LaunchConfig>,
    /// Kit files of the design system copied into the project, byte for byte (see
    /// [`DesignFileSpec`]).
    #[serde(default)]
    pub design_files: Vec<DesignFileSpec>,
}

/// One `[[design_files]]` entry: a file of the design kit copied into the generated project.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DesignFileSpec {
    /// Path inside `.prism/design/prism/` (the workspace's copy first, then the compiled one).
    pub from: String,
    /// Path inside the generated project.
    pub to: String,
    /// A guide document: copied only when `[design] system` is `"prism"` (with a project's own
    /// guide or `"none"` the project has its own, or no, guide).
    #[serde(default)]
    pub guide: bool,
}

/// Where a scaffold was read from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// Compiled into PRISM (the workspace has no folder with this id).
    Factory,
    /// The workspace's `.prism/scaffolds/<id>/`.
    Workspace,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScaffoldFile {
    /// Path under `files/`; it may hold placeholders.
    pub path: String,
    pub bytes: Vec<u8>,
    /// A design kit file: copied byte for byte, never rendered as a template.
    pub verbatim: bool,
}

#[derive(Debug, Clone)]
pub struct Scaffold {
    pub spec: ScaffoldSpec,
    /// The exact text of `scaffold.toml` (part of the content hash).
    pub toml_text: String,
    pub guide: String,
    pub files: Vec<ScaffoldFile>,
    pub origin: Origin,
    /// False when `[design] system = "none"`: no kit files were added and the templates leave
    /// the UI kit out (`{{#if design_kit}}`).
    pub design_kit: bool,
    /// True when the PRISM guide documents were added (`{{#if design_prism_guide}}`).
    pub design_prism_guide: bool,
}

/// Every scaffold available to a workspace, and the folders that could not be read.
#[derive(Debug, Clone, Default)]
pub struct Registry {
    pub scaffolds: Vec<Scaffold>,
    /// `(folder, problem)`.
    pub problems: Vec<(String, String)>,
}

impl Registry {
    pub fn get(&self, id: &str) -> Result<&Scaffold, ScaffoldError> {
        if let Some(scaffold) = self.scaffolds.iter().find(|s| s.spec.id == id) {
            return Ok(scaffold);
        }
        if let Some((_, problem)) = self.problems.iter().find(|(folder, _)| folder == id) {
            return Err(ScaffoldError::Invalid {
                id: id.to_string(),
                problem: problem.clone(),
            });
        }
        Err(ScaffoldError::Unknown {
            id: id.to_string(),
            available: self.ids().join(", "),
        })
    }

    pub fn ids(&self) -> Vec<String> {
        self.scaffolds.iter().map(|s| s.spec.id.clone()).collect()
    }
}

// ---------------------------------------------------------------------------------------------
// Loading
// ---------------------------------------------------------------------------------------------

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !id.starts_with('-')
}

fn valid_param_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

const KINDS: &[&str] = &["string", "identifier", "list", "integer", "boolean"];
const SIZES: &[&str] = &["small", "medium", "large", "any"];

/// Parse and check one scaffold. `folder` is the directory name the files came from.
pub fn parse_scaffold(
    folder: &str,
    toml_text: &str,
    guide: String,
    files: Vec<ScaffoldFile>,
    origin: Origin,
) -> Result<Scaffold, String> {
    let spec: ScaffoldSpec =
        toml::from_str(toml_text).map_err(|e| format!("scaffold.toml: {e}"))?;
    if !valid_id(&spec.id) {
        return Err(format!(
            "`id` must be lowercase letters, digits and hyphens (got `{}`)",
            spec.id
        ));
    }
    if spec.id != folder {
        return Err(format!(
            "`id` is `{}` but the folder is `{folder}`; they must match",
            spec.id
        ));
    }
    if spec.name.trim().is_empty() || spec.description.trim().is_empty() {
        return Err("`name` and `description` must not be empty".into());
    }
    if !SIZES.contains(&spec.size.as_str()) {
        return Err(format!("`size` must be one of {}", SIZES.join(", ")));
    }
    let mut seen = BTreeSet::new();
    for param in &spec.parameters {
        if !valid_param_name(&param.name) {
            return Err(format!("parameter name `{}` is not snake_case", param.name));
        }
        if !seen.insert(param.name.clone()) {
            return Err(format!("parameter `{}` is declared twice", param.name));
        }
        if !KINDS.contains(&param.kind.as_str()) {
            return Err(format!(
                "parameter `{}` has unknown type `{}` (use {})",
                param.name,
                param.kind,
                KINDS.join(", ")
            ));
        }
    }
    let areas_declared = spec
        .parameters
        .iter()
        .any(|p| p.name == "areas" && p.kind == "list");
    for file in &files {
        let per_area = prompts::placeholders(&file.path)
            .iter()
            .any(|p| p.starts_with("area."));
        if per_area && !areas_declared {
            return Err(format!(
                "file `{}` is per area but the scaffold declares no `areas` list parameter",
                file.path
            ));
        }
    }
    let scaffold = Scaffold {
        spec,
        toml_text: toml_text.to_string(),
        guide,
        files,
        origin,
        design_kit: true,
        design_prism_guide: true,
    };
    // The defaults must be valid values of their own type: resolving with nothing given must
    // either succeed or fail only because a required parameter has no default.
    for param in &scaffold.spec.parameters {
        if param.default.is_some() {
            let given = BTreeMap::new();
            let problems = resolve_params(&scaffold.spec, &given)
                .err()
                .unwrap_or_default();
            if let Some(bad) = problems
                .iter()
                .find(|p| p.contains(&format!("`{}`", param.name)) && !p.contains("is required"))
            {
                return Err(bad.clone());
            }
        }
    }
    Ok(scaffold)
}

fn walk_files(dir: &Path, base: &Path, out: &mut Vec<ScaffoldFile>) -> std::io::Result<()> {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)?
        .flatten()
        .map(|e| e.path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            walk_files(&path, base, out)?;
        } else if let Ok(rel) = path.strip_prefix(base) {
            out.push(ScaffoldFile {
                path: rel.to_string_lossy().replace('\\', "/"),
                bytes: std::fs::read(&path)?,
                verbatim: false,
            });
        }
    }
    Ok(())
}

/// The design kit files a scaffold declares, added to its files (or left out) by the workspace's
/// `[design] system`: `"prism"` adds everything, a project's own guide adds everything but the
/// PRISM guide documents, `"none"` adds nothing and switches the templates' kit parts off.
/// `workspace_root` is where the workspace's own kit copy is read first (`None`: the compiled kit).
fn with_design(mut scaffold: Scaffold, workspace_root: Option<&Path>) -> Result<Scaffold, String> {
    if scaffold.spec.design_files.is_empty() {
        return Ok(scaffold);
    }
    let system = workspace_root
        .map(crate::design::configured_system)
        .unwrap_or_else(|| crate::config::DESIGN_SYSTEM_PRISM.to_string());
    let none = system == crate::config::DESIGN_SYSTEM_NONE;
    let prism = system == crate::config::DESIGN_SYSTEM_PRISM;
    scaffold.design_kit = !none;
    scaffold.design_prism_guide = prism;
    if !prism {
        // The guide the plan inherits is the project's own (or none), not a copy of ours.
        scaffold.spec.conventions.ui_guide = String::new();
    }
    if none {
        return Ok(scaffold);
    }
    for entry in scaffold.spec.design_files.clone() {
        if entry.guide && !prism {
            continue;
        }
        if crate::fs_util::safe_relative_path(&entry.from).is_none() {
            return Err(format!("design_files: `{}` is not a safe path", entry.from));
        }
        let Some(to) = crate::fs_util::safe_relative_path(&entry.to) else {
            return Err(format!("design_files: `{}` is not a safe path", entry.to));
        };
        let to = to.to_string_lossy().replace('\\', "/");
        if scaffold.files.iter().any(|f| f.path == to) {
            return Err(format!(
                "design_files: `{to}` is also a template file; remove one of them"
            ));
        }
        let bytes = match workspace_root {
            Some(root) => crate::design::read(root, crate::design::PRISM_SYSTEM_DIR, &entry.from),
            None => crate::design::compiled(crate::design::PRISM_SYSTEM_DIR, &entry.from),
        };
        let Some(bytes) = bytes else {
            return Err(format!(
                "design_files: `{}` is not a file of the design kit",
                entry.from
            ));
        };
        scaffold.files.push(ScaffoldFile {
            path: to,
            bytes,
            verbatim: true,
        });
    }
    Ok(scaffold)
}

fn load_dir(dir: &Path, folder: &str, workspace_root: &Path) -> Result<Scaffold, String> {
    let toml_text = std::fs::read_to_string(dir.join("scaffold.toml"))
        .map_err(|e| format!("scaffold.toml: {e}"))?;
    let guide = std::fs::read_to_string(dir.join("guide.md")).unwrap_or_default();
    let mut files = Vec::new();
    let files_dir = dir.join("files");
    if files_dir.is_dir() {
        walk_files(&files_dir, &files_dir, &mut files).map_err(|e| format!("files/: {e}"))?;
    }
    let scaffold = parse_scaffold(folder, &toml_text, guide, files, Origin::Workspace)?;
    with_design(scaffold, Some(workspace_root))
}

/// The compiled scaffolds, grouped by folder: `(folder, [(path inside the folder, bytes)])`.
fn factory_groups() -> BTreeMap<&'static str, Vec<(&'static str, &'static [u8])>> {
    let mut groups: BTreeMap<&str, Vec<(&str, &[u8])>> = BTreeMap::new();
    for (path, bytes) in factory::FACTORY_SCAFFOLD_FILES {
        if let Some((folder, rest)) = path.split_once('/') {
            groups.entry(folder).or_default().push((rest, bytes));
        }
    }
    groups
}

/// The factory scaffolds (compiled into the binary), with PRISM's own design kit.
pub fn factory_registry() -> Registry {
    factory_registry_in(None)
}

fn factory_registry_in(workspace_root: Option<&Path>) -> Registry {
    let mut registry = Registry::default();
    for (folder, files) in factory_groups() {
        let get = |name: &str| {
            files
                .iter()
                .find(|(p, _)| *p == name)
                .map(|(_, b)| String::from_utf8_lossy(b).into_owned())
        };
        let Some(toml_text) = get("scaffold.toml") else {
            registry
                .problems
                .push((folder.into(), "no scaffold.toml".into()));
            continue;
        };
        let template_files: Vec<ScaffoldFile> = files
            .iter()
            .filter_map(|(p, b)| {
                p.strip_prefix("files/").map(|rest| ScaffoldFile {
                    path: rest.to_string(),
                    bytes: b.to_vec(),
                    verbatim: false,
                })
            })
            .collect();
        match parse_scaffold(
            folder,
            &toml_text,
            get("guide.md").unwrap_or_default(),
            template_files,
            Origin::Factory,
        )
        .and_then(|s| with_design(s, workspace_root))
        {
            Ok(s) => registry.scaffolds.push(s),
            Err(e) => registry.problems.push((folder.into(), e)),
        }
    }
    registry.scaffolds.sort_by(|a, b| a.spec.id.cmp(&b.spec.id));
    registry
}

/// Every scaffold a workspace can use: its own folders, then the factory ones it has no folder
/// for.
pub fn registry(workspace_root: &Path) -> Registry {
    let mut registry = Registry::default();
    let base = workspace_root.join(SCAFFOLDS_REL_DIR);
    let mut folders: BTreeSet<String> = BTreeSet::new();
    if let Ok(entries) = std::fs::read_dir(&base) {
        for entry in entries.flatten() {
            if entry.path().is_dir() {
                folders.insert(entry.file_name().to_string_lossy().into_owned());
            }
        }
    }
    for folder in &folders {
        match load_dir(&base.join(folder), folder, workspace_root) {
            Ok(s) => registry.scaffolds.push(s),
            Err(e) => registry.problems.push((folder.clone(), e)),
        }
    }
    let factory = factory_registry_in(Some(workspace_root));
    for scaffold in factory.scaffolds {
        if !folders.contains(&scaffold.spec.id) {
            registry.scaffolds.push(scaffold);
        }
    }
    registry.problems.extend(factory.problems);
    registry.scaffolds.sort_by(|a, b| a.spec.id.cmp(&b.spec.id));
    registry
}

/// One scaffold by id (see [`registry`]).
pub fn load(workspace_root: &Path, id: &str) -> Result<Scaffold, ScaffoldError> {
    registry(workspace_root).get(id).cloned()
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

/// Keep the workspace's scaffold folders in step with the factory: untouched factory copies left
/// by older versions are removed (reported through [`crate::factory_files::take_pruned`]; a
/// project's test runner would otherwise collect their template files), and for a folder that
/// stays (the user edited or created it) missing files are completed and untouched older files
/// upgraded (reported through [`crate::factory_files::take_upgraded`]). A scaffold the workspace
/// has no folder for is read from the binary and nothing is written. Returns the
/// workspace-relative files written.
pub fn ensure_files(workspace_root: &Path) -> Vec<String> {
    crate::factory_files::prune_untouched(
        workspace_root,
        SCAFFOLDS_REL_DIR,
        factory::FACTORY_SCAFFOLD_FILES,
    );
    crate::factory_files::sync_all(
        workspace_root,
        factory::FACTORY_SCAFFOLD_FILES
            .iter()
            .filter(|(path, _)| {
                path.split_once('/').is_some_and(|(folder, _)| {
                    workspace_root.join(SCAFFOLDS_REL_DIR).join(folder).is_dir()
                })
            })
            .map(|(path, bytes)| (format!("{SCAFFOLDS_REL_DIR}/{path}"), *bytes)),
    )
    .0
}

/// The ids of the factory scaffolds.
pub fn factory_ids() -> Vec<String> {
    factory_groups().keys().map(|s| s.to_string()).collect()
}

/// Give factory scaffold `id` back to the binary: remove the workspace folder (a customised
/// copy) so the factory one is used. Returns false when `id` is not a factory scaffold.
pub fn restore(workspace_root: &Path, id: &str) -> std::io::Result<bool> {
    let Some(files) = factory_groups().remove(id) else {
        return Ok(false);
    };
    let dir = workspace_root.join(SCAFFOLDS_REL_DIR).join(id);
    if dir.exists() {
        std::fs::remove_dir_all(&dir)?;
    }
    let mut store = crate::factory_files::Store::load(workspace_root);
    for (path, _) in &files {
        store.forget(&format!("{SCAFFOLDS_REL_DIR}/{id}/{path}"));
    }
    store.save();
    Ok(true)
}

/// Copy factory scaffold `id` into the workspace as a starting point for editing (the copy is
/// recorded, so it counts as untouched until edited). Returns false for a non-factory id.
pub fn materialize(workspace_root: &Path, id: &str) -> std::io::Result<bool> {
    let Some(files) = factory_groups().remove(id) else {
        return Ok(false);
    };
    let dir = workspace_root.join(SCAFFOLDS_REL_DIR).join(id);
    for (path, bytes) in &files {
        write_bytes(&dir.join(path), bytes)?;
    }
    crate::factory_files::record_written(
        workspace_root,
        files
            .iter()
            .map(|(path, bytes)| (format!("{SCAFFOLDS_REL_DIR}/{id}/{path}"), *bytes)),
    );
    Ok(true)
}

/// `default` (identical to the factory scaffold), `outdated` (every difference is an untouched
/// older factory file: upgraded on open), `modified`, `custom` (no factory scaffold has this id)
/// or `factory` (the workspace has no folder; the compiled one is used).
pub fn status(workspace_root: &Path, id: &str) -> &'static str {
    use crate::factory_files::{FileState, Store};
    let dir = workspace_root.join(SCAFFOLDS_REL_DIR).join(id);
    let factory = factory_groups().remove(id);
    match (dir.is_dir(), factory) {
        (false, Some(_)) => "factory",
        (false, None) => "custom",
        (true, None) => "custom",
        (true, Some(files)) => {
            let mut on_disk = Vec::new();
            if walk_files(&dir, &dir, &mut on_disk).is_err() {
                return "modified";
            }
            if on_disk.len() != files.len() {
                return "modified";
            }
            let store = Store::load(workspace_root);
            let mut outdated = false;
            for (path, bytes) in &files {
                let Some(found) = on_disk.iter().find(|f| f.path == *path) else {
                    return "modified";
                };
                let rel = format!("{SCAFFOLDS_REL_DIR}/{id}/{path}");
                match store.state(&rel, Some(found.bytes.as_slice()), bytes) {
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParamValue {
    Text(String),
    List(Vec<String>),
    Int(i64),
    Bool(bool),
}

/// Parameter values after validation, with defaults filled in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Resolved {
    pub values: BTreeMap<String, ParamValue>,
    /// Names of the parameters declared `identifier`, `integer` or `boolean`: safe in commands.
    safe: BTreeSet<String>,
}

/// `Acme Notes` -> `acme-notes`.
pub fn slugify(text: &str) -> String {
    let mut out = String::new();
    let mut pending = false;
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            if pending && !out.is_empty() {
                out.push('-');
            }
            pending = false;
            out.push(c.to_ascii_lowercase());
        } else {
            pending = true;
        }
    }
    if out.is_empty() {
        out = "app".into();
    }
    if out.starts_with(|c: char| c.is_ascii_digit()) {
        out.insert_str(0, "app-");
    }
    out
}

/// Words that cannot be a module or crate name in the supported languages.
const RESERVED: &[&str] = &[
    "as",
    "break",
    "const",
    "continue",
    "crate",
    "else",
    "enum",
    "extern",
    "false",
    "fn",
    "for",
    "if",
    "impl",
    "in",
    "let",
    "loop",
    "match",
    "mod",
    "move",
    "mut",
    "pub",
    "ref",
    "return",
    "self",
    "static",
    "struct",
    "super",
    "trait",
    "true",
    "type",
    "unsafe",
    "use",
    "where",
    "while",
    "async",
    "await",
    "dyn",
    "abstract",
    "become",
    "box",
    "do",
    "final",
    "macro",
    "override",
    "priv",
    "typeof",
    "unsized",
    "virtual",
    "yield",
    "try",
    "gen",
    "test",
    "core",
    "std",
    "alloc",
    "proc_macro",
    "and",
    "assert",
    "class",
    "def",
    "del",
    "elif",
    "except",
    "finally",
    "from",
    "global",
    "import",
    "is",
    "lambda",
    "nonlocal",
    "not",
    "or",
    "pass",
    "raise",
    "with",
    "main",
];

/// `acme-notes` -> `acme_notes` (a reserved word gets `_mod` appended).
pub fn snake(text: &str) -> String {
    let snake = slugify(text).replace('-', "_");
    if RESERVED.contains(&snake.as_str()) {
        format!("{snake}_mod")
    } else {
        snake
    }
}

/// `Say "hi"` -> `Say \"hi\"`: safe inside a string literal of Rust, TypeScript, Python or JSON.
pub fn literal(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"")
}

/// `acme-notes` -> `AcmeNotes`.
pub fn pascal(text: &str) -> String {
    slugify(text)
        .split('-')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let mut chars = p.chars();
            match chars.next() {
                Some(first) => first.to_ascii_uppercase().to_string() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect()
}

fn area_row(item: &str, index: usize) -> prompts::Row {
    prompts::row([
        ("item", item.to_string()),
        ("name", item.to_string()),
        ("title", item.to_string()),
        ("slug", slugify(item)),
        ("snake", snake(item)),
        ("pascal", pascal(item)),
        ("lit", literal(item)),
        ("position", index.to_string()),
    ])
}

fn clean_text(value: &str) -> Result<String, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err("is empty".into());
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err("contains a control character or line break".into());
    }
    if trimmed.chars().count() > 200 {
        return Err("is longer than 200 characters".into());
    }
    Ok(trimmed.to_string())
}

fn coerce(param: &ParamSpec, value: &serde_json::Value) -> Result<ParamValue, String> {
    use serde_json::Value;
    match param.kind.as_str() {
        "string" => {
            let text = match value {
                Value::String(s) => s.clone(),
                Value::Number(n) => n.to_string(),
                _ => return Err("must be text".into()),
            };
            Ok(ParamValue::Text(clean_text(&text)?))
        }
        "identifier" => {
            let Value::String(text) = value else {
                return Err("must be text".into());
            };
            let text = text.trim();
            let ok = text.chars().next().is_some_and(|c| c.is_ascii_lowercase())
                && text.len() <= 64
                && text
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-');
            if ok {
                Ok(ParamValue::Text(text.to_string()))
            } else {
                Err(format!(
                    "must be an identifier (lowercase letters, digits, `_` or `-`, starting with a letter), got `{text}`"
                ))
            }
        }
        "integer" => match value {
            Value::Number(n) => n
                .as_i64()
                .map(ParamValue::Int)
                .ok_or_else(|| "must be a whole number".to_string()),
            Value::String(s) => s
                .trim()
                .parse::<i64>()
                .map(ParamValue::Int)
                .map_err(|_| "must be a whole number".to_string()),
            _ => Err("must be a whole number".into()),
        },
        "boolean" => match value {
            Value::Bool(b) => Ok(ParamValue::Bool(*b)),
            Value::String(s) if s.trim() == "true" => Ok(ParamValue::Bool(true)),
            Value::String(s) if s.trim() == "false" => Ok(ParamValue::Bool(false)),
            _ => Err("must be true or false".into()),
        },
        "list" => {
            let raw: Vec<String> = match value {
                Value::Array(items) => items
                    .iter()
                    .map(|i| match i {
                        Value::String(s) => Ok(s.clone()),
                        _ => Err("must be a list of text items".to_string()),
                    })
                    .collect::<Result<_, _>>()?,
                Value::String(s) => s.split(',').map(str::to_string).collect(),
                _ => return Err("must be a list of text items".into()),
            };
            let mut items = Vec::new();
            let mut slugs = BTreeSet::new();
            for item in raw {
                if item.trim().is_empty() {
                    continue;
                }
                let item = clean_text(&item).map_err(|e| format!("has an item that {e}"))?;
                if !slugs.insert(slugify(&item)) {
                    return Err(format!(
                        "has two items that name the same thing (`{item}`); items must differ"
                    ));
                }
                items.push(item);
            }
            if items.len() < param.min_items {
                return Err(format!(
                    "needs at least {} item(s), got {}",
                    param.min_items,
                    items.len()
                ));
            }
            Ok(ParamValue::List(items))
        }
        other => Err(format!("has unknown type `{other}`")),
    }
}

impl Resolved {
    /// Template data. With `commands_only`, only values that are safe inside a shell command
    /// (identifiers, numbers, booleans and the names derived from `project_name`).
    fn data(&self, commands_only: bool) -> Data {
        let mut data = Data::new();
        for (name, value) in &self.values {
            let safe = self.safe.contains(name);
            if commands_only && !safe {
                continue;
            }
            match value {
                ParamValue::Text(t) => data.set_mut(name, t.clone()),
                ParamValue::Int(i) => data.set_mut(name, i.to_string()),
                ParamValue::Bool(b) => data.set_mut(name, if *b { "true" } else { "" }),
                ParamValue::List(items) => {
                    let rows: Vec<prompts::Row> = items
                        .iter()
                        .enumerate()
                        .map(|(i, item)| area_row(item, i + 1))
                        .collect();
                    let mut sorted = rows.clone();
                    sorted.sort_by(|a, b| a["slug"].cmp(&b["slug"]));
                    data = data
                        .rows(name, rows)
                        .rows(&format!("{name}_sorted"), sorted);
                    data.set_mut(&format!("{name}_csv"), items.join(", "));
                    data.set_mut(&format!("{name}_count"), items.len().to_string());
                }
            }
        }
        if let Some(ParamValue::Text(name)) = self.values.get("project_name") {
            data.set_mut("project_slug", slugify(name));
            data.set_mut("project_snake", snake(name));
            data.set_mut("project_pascal", pascal(name));
            if !commands_only {
                data.set_mut("project_lit", literal(name));
            }
        }
        data
    }

    /// The values as JSON, for storing in the plan.
    pub fn to_json(&self) -> BTreeMap<String, serde_json::Value> {
        self.values
            .iter()
            .map(|(k, v)| {
                let value = match v {
                    ParamValue::Text(t) => serde_json::Value::String(t.clone()),
                    ParamValue::Int(i) => serde_json::Value::from(*i),
                    ParamValue::Bool(b) => serde_json::Value::Bool(*b),
                    ParamValue::List(items) => serde_json::Value::from(items.clone()),
                };
                (k.clone(), value)
            })
            .collect()
    }

    pub fn list(&self, name: &str) -> Vec<String> {
        match self.values.get(name) {
            Some(ParamValue::List(items)) => items.clone(),
            _ => Vec::new(),
        }
    }
}

/// Validate `given` against the declared parameters and fill in defaults. All problems are
/// reported, one line each.
pub fn resolve_params(
    spec: &ScaffoldSpec,
    given: &BTreeMap<String, serde_json::Value>,
) -> Result<Resolved, Vec<String>> {
    let mut problems = Vec::new();
    let declared: BTreeSet<&str> = spec.parameters.iter().map(|p| p.name.as_str()).collect();
    for key in given.keys() {
        if !declared.contains(key.as_str()) {
            problems.push(format!(
                "unknown parameter `{key}`; declared: {}",
                declared.iter().copied().collect::<Vec<_>>().join(", ")
            ));
        }
    }
    let mut resolved = Resolved::default();
    for param in &spec.parameters {
        let value = match given.get(&param.name) {
            Some(v) if !v.is_null() => v.clone(),
            _ => match &param.default {
                Some(serde_json::Value::String(text)) => {
                    let (rendered, unknown) =
                        prompts::render_text(text, &resolved.data(false), &|_| None);
                    if !unknown.is_empty() {
                        problems.push(format!(
                            "the default of `{}` uses unknown placeholders: {}",
                            param.name,
                            unknown.join(", ")
                        ));
                        continue;
                    }
                    serde_json::Value::String(rendered)
                }
                Some(other) => other.clone(),
                None => {
                    problems.push(format!(
                        "`{}` is required ({}: {})",
                        param.name, param.kind, param.description
                    ));
                    continue;
                }
            },
        };
        match coerce(param, &value) {
            Ok(v) => {
                if matches!(param.kind.as_str(), "identifier" | "integer" | "boolean") {
                    resolved.safe.insert(param.name.clone());
                }
                resolved.values.insert(param.name.clone(), v);
            }
            Err(e) => problems.push(format!("`{}` {e}", param.name)),
        }
    }
    if problems.is_empty() {
        // The names derived from `project_name` are safe in a command by construction.
        Ok(resolved)
    } else {
        Err(problems)
    }
}

/// Parse `k=v` command-line values into the JSON values [`resolve_params`] takes.
pub fn params_from_pairs(pairs: &[String]) -> Result<BTreeMap<String, serde_json::Value>, String> {
    let mut out = BTreeMap::new();
    for pair in pairs {
        let (key, value) = pair
            .split_once('=')
            .ok_or_else(|| format!("`{pair}` is not `name=value`"))?;
        out.insert(
            key.trim().to_string(),
            serde_json::Value::String(value.to_string()),
        );
    }
    Ok(out)
}

// ---------------------------------------------------------------------------------------------
// Rendering
// ---------------------------------------------------------------------------------------------

/// The two flags the templates read: `design_kit` (tokens, shell and style check are in the
/// project) and `design_prism_guide` (PRISM's guide documents are too).
fn kit_flags(scaffold: &Scaffold, data: Data) -> Data {
    let flag = |on: bool| if on { "true" } else { "" };
    data.set("design_kit", flag(scaffold.design_kit))
        .set("design_prism_guide", flag(scaffold.design_prism_guide))
}

/// One output file, after rendering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedFile {
    pub path: String,
    pub bytes: Vec<u8>,
    /// True when the file was written once per area.
    pub per_area: bool,
    /// A design kit file, copied byte for byte (it may contain text that looks like a placeholder).
    pub verbatim: bool,
}

fn render_checked(template: &str, data: &Data, what: &str, problems: &mut Vec<String>) -> String {
    let (text, unknown) = prompts::render_text(template, data, &|_| None);
    for name in unknown {
        problems.push(format!("{what}: unknown placeholder `{{{{{name}}}}}`"));
    }
    text
}

fn is_text(bytes: &[u8]) -> Option<&str> {
    if bytes.contains(&0) {
        return None;
    }
    std::str::from_utf8(bytes).ok()
}

/// Render the file tree. Nothing is written; every problem is reported together.
pub fn render_files(
    scaffold: &Scaffold,
    params: &Resolved,
) -> Result<Vec<RenderedFile>, ScaffoldError> {
    let data = kit_flags(scaffold, params.data(false));
    let areas = params.list("areas");
    let mut problems = Vec::new();
    let mut out: Vec<RenderedFile> = Vec::new();
    for file in &scaffold.files {
        let per_area = prompts::placeholders(&file.path)
            .iter()
            .any(|p| p.starts_with("area."));
        let contexts: Vec<(Data, bool)> = if per_area {
            areas
                .iter()
                .enumerate()
                .map(|(i, area)| {
                    let mut d = data.clone();
                    d.set_mut("area.name", area.clone());
                    d.set_mut("area.title", area.clone());
                    d.set_mut("area.slug", slugify(area));
                    d.set_mut("area.snake", snake(area));
                    d.set_mut("area.pascal", pascal(area));
                    d.set_mut("area.lit", literal(area));
                    d.set_mut("area.index", (i + 1).to_string());
                    (d, true)
                })
                .collect()
        } else {
            vec![(data.clone(), false)]
        };
        for (ctx, per_area) in contexts {
            let path = render_checked(
                &file.path,
                &ctx,
                &format!("path `{}`", file.path),
                &mut problems,
            );
            let Some(safe) = crate::fs_util::safe_relative_path(&path) else {
                problems.push(format!(
                    "path `{}` renders to an unsafe path `{path}`",
                    file.path
                ));
                continue;
            };
            let path = safe.to_string_lossy().replace('\\', "/");
            let bytes = match is_text(&file.bytes).filter(|_| !file.verbatim) {
                Some(text) => {
                    render_checked(text, &ctx, &format!("file `{}`", file.path), &mut problems)
                        .into_bytes()
                }
                None => file.bytes.clone(),
            };
            if out.iter().any(|f| f.path == path) {
                problems.push(format!("two templates render to `{path}`"));
                continue;
            }
            out.push(RenderedFile {
                path,
                bytes,
                per_area,
                verbatim: file.verbatim,
            });
        }
    }
    problems.sort();
    problems.dedup();
    if problems.is_empty() {
        out.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(out)
    } else {
        Err(ScaffoldError::Render(problems))
    }
}

/// One test the scaffold ships: the file and the test's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScaffoldTest {
    pub file: String,
    pub name: String,
}

/// The tests the rendered scaffold ships (Rust `#[test] fn`, Python `def test_*`, `test("...")` /
/// `it("...")` in TypeScript), so a planner knows which behaviour is already asserted.
pub fn scaffold_tests(
    scaffold: &Scaffold,
    params: &Resolved,
) -> Result<Vec<ScaffoldTest>, ScaffoldError> {
    let mut out = Vec::new();
    for file in render_files(scaffold, params)? {
        let Some(text) = is_text(&file.bytes) else {
            continue;
        };
        let lower = file.path.to_lowercase();
        if !(lower.contains("test") || lower.contains("e2e") || lower.contains("spec")) {
            continue;
        }
        let mut after_test_attr = false;
        for line in text.lines() {
            let t = line.trim();
            let mut name: Option<String> = None;
            if t.starts_with("#[test]") {
                after_test_attr = true;
                continue;
            }
            if after_test_attr {
                if let Some(rest) = t.strip_prefix("fn ") {
                    name = rest.split('(').next().map(|n| n.trim().to_string());
                }
                if !t.starts_with("#[") {
                    after_test_attr = false;
                }
            }
            if name.is_none() {
                if let Some(rest) = t.strip_prefix("def test_") {
                    name = rest.split('(').next().map(|n| format!("test_{}", n.trim()));
                } else if t.starts_with("test(") || t.starts_with("it(") {
                    name = t
                        .split(['\'', '"', '`'])
                        .nth(1)
                        .map(|n| n.trim().to_string());
                }
            }
            if let Some(name) = name.filter(|n| !n.is_empty()) {
                out.push(ScaffoldTest {
                    file: file.path.clone(),
                    name,
                });
            }
        }
    }
    Ok(out)
}

/// What a plan inherits from a scaffold, with the parameters filled in.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PlanDefaults {
    pub conventions: Conventions,
    pub gate_commands: Vec<String>,
    pub setup_commands: Vec<String>,
    pub prerequisites: Vec<Prerequisite>,
    pub ignore_patterns: Vec<String>,
    pub launch: Option<LaunchConfig>,
    /// The generator commands, in order (before the files are written).
    pub commands: Vec<String>,
    /// The commands that run after the files are written.
    pub post_commands: Vec<String>,
}

/// The scaffold's strings rendered with `params`.
pub fn plan_defaults(
    scaffold: &Scaffold,
    params: &Resolved,
) -> Result<PlanDefaults, ScaffoldError> {
    let data = kit_flags(scaffold, params.data(false));
    let command_data = kit_flags(scaffold, params.data(true));
    let mut problems = Vec::new();
    let spec = &scaffold.spec;
    let mut one = |text: &str, what: &str| render_checked(text, &data, what, &mut problems);
    // An entry a `{{#if}}` leaves empty (the UI kit is off) is dropped.
    let many =
        |items: &[String], what: &str, one: &mut dyn FnMut(&str, &str) -> String| -> Vec<String> {
            items
                .iter()
                .map(|i| one(i, what))
                .filter(|rendered| !rendered.trim().is_empty())
                .collect()
        };
    let c = &spec.conventions;
    let conventions = Conventions {
        source_roots: many(&c.source_roots, "conventions.source_roots", &mut one),
        module_naming: one(&c.module_naming, "conventions.module_naming"),
        test_location: one(&c.test_location, "conventions.test_location"),
        test_naming: one(&c.test_naming, "conventions.test_naming"),
        entry_points: many(&c.entry_points, "conventions.entry_points", &mut one),
        shared_files: many(&c.shared_files, "conventions.shared_files", &mut one),
        registration_points: many(
            &c.registration_points,
            "conventions.registration_points",
            &mut one,
        ),
        e2e_test_globs: many(&c.e2e_test_globs, "conventions.e2e_test_globs", &mut one),
        e2e_forbidden_patterns: c.e2e_forbidden_patterns.clone(),
        app_smoke: one(&c.app_smoke, "conventions.app_smoke"),
        ui_guide: one(&c.ui_guide, "conventions.ui_guide"),
    };
    let gate_commands = many(&spec.gate_commands, "gate_commands", &mut one);
    let setup_commands = many(&spec.setup_commands, "setup_commands", &mut one);
    let ignore_patterns = many(&spec.ignore_patterns, "ignore_patterns", &mut one);
    let prerequisites: Vec<Prerequisite> = spec
        .prerequisites
        .iter()
        .map(|p| Prerequisite {
            name: one(&p.name, "prerequisites.name"),
            check: one(&p.check, "prerequisites.check"),
            install_hint: one(&p.install_hint, "prerequisites.install_hint"),
        })
        .collect();
    let launch = spec.launch.as_ref().map(|l| {
        let mut target = |t: &LaunchTargetConfig| LaunchTargetConfig {
            command: one(&t.command, "launch.command"),
            args: t.args.iter().map(|a| one(a, "launch.args")).collect(),
            cwd: t.cwd.as_deref().map(|c| one(c, "launch.cwd")),
            env: t
                .env
                .iter()
                .map(|(k, v)| (k.clone(), one(v, "launch.env")))
                .collect(),
            description: t
                .description
                .as_deref()
                .map(|d| one(d, "launch.description")),
        };
        LaunchConfig {
            stable: target(&l.stable),
            experimental: target(&l.experimental),
        }
    });
    let commands: Vec<String> = spec
        .commands
        .iter()
        .map(|cmd| render_checked(cmd, &command_data, "commands", &mut problems))
        .collect();
    let post_commands: Vec<String> = spec
        .post_commands
        .iter()
        .map(|cmd| render_checked(cmd, &command_data, "post_commands", &mut problems))
        .collect();
    if problems.is_empty() {
        Ok(PlanDefaults {
            conventions,
            gate_commands,
            setup_commands,
            prerequisites,
            ignore_patterns,
            launch,
            commands,
            post_commands,
        })
    } else {
        problems.sort();
        problems.dedup();
        Err(ScaffoldError::Render(problems))
    }
}

/// The guide with the parameters filled in (what agents read).
pub fn render_guide(scaffold: &Scaffold, params: &Resolved) -> Result<String, ScaffoldError> {
    let mut problems = Vec::new();
    let text = render_checked(
        &scaffold.guide,
        &kit_flags(scaffold, params.data(false)),
        "guide.md",
        &mut problems,
    );
    if problems.is_empty() {
        Ok(text)
    } else {
        Err(ScaffoldError::Render(problems))
    }
}

/// A stable hash of everything that shapes the generated project: the scaffold's text, its files
/// and the parameter values.
pub fn content_hash(scaffold: &Scaffold, params: &Resolved) -> String {
    let mut buf: Vec<u8> = Vec::new();
    let mut push = |label: &str, bytes: &[u8]| {
        buf.extend_from_slice(label.as_bytes());
        buf.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
        buf.extend_from_slice(bytes);
    };
    push("toml", scaffold.toml_text.replace("\r\n", "\n").as_bytes());
    push("guide", scaffold.guide.replace("\r\n", "\n").as_bytes());
    let mut files: Vec<&ScaffoldFile> = scaffold.files.iter().collect();
    files.sort_by(|a, b| a.path.cmp(&b.path));
    for file in files {
        push("path", file.path.as_bytes());
        push("bytes", &file.bytes);
    }
    let params_json = serde_json::to_string(&params.to_json()).unwrap_or_default();
    push("params", params_json.as_bytes());
    format!("{:016x}", crate::fingerprint::fnv1a64(&buf))
}

/// Resolve a plan's choice against the scaffold.
pub fn resolve_choice(
    scaffold: &Scaffold,
    choice: &ScaffoldChoice,
) -> Result<Resolved, ScaffoldError> {
    resolve_params(&scaffold.spec, &choice.parameters).map_err(ScaffoldError::Params)
}

// ---------------------------------------------------------------------------------------------
// Applying
// ---------------------------------------------------------------------------------------------

/// What [`apply`] did.
#[derive(Debug, Clone)]
pub struct ApplyReport {
    pub hash: String,
    /// Files written from templates (relative to the project directory).
    pub files: Vec<String>,
    pub commands: Vec<CommandExecutionLog>,
}

fn run_commands(
    commands: &[String],
    dir: &Path,
    runner: &dyn CommandRunner,
    logs: &mut Vec<CommandExecutionLog>,
) -> Result<(), ScaffoldError> {
    for command in commands {
        let command = command.trim();
        if command.is_empty() {
            continue;
        }
        let log = crate::runner::run_entry(runner, command, dir);
        if !log.success {
            let combined = format!("{}\n{}", log.stdout.trim_end(), log.stderr.trim_end());
            let lines: Vec<&str> = combined.lines().collect();
            let start = lines.len().saturating_sub(30);
            return Err(ScaffoldError::Command {
                command: log.command.clone(),
                exit: log
                    .exit_code
                    .map(|c| c.to_string())
                    .unwrap_or_else(|| "none".into()),
                output: lines[start..].join("\n"),
            });
        }
        logs.push(log);
    }
    Ok(())
}

/// Render the scaffold, run its commands in `dir`, write its files into `dir`, then run its
/// post commands. Rendering
/// happens first, so a template problem touches nothing. A command that fails stops the process.
pub fn apply(
    scaffold: &Scaffold,
    params: &Resolved,
    dir: &Path,
    runner: &dyn CommandRunner,
) -> Result<ApplyReport, ScaffoldError> {
    let files = render_files(scaffold, params)?;
    let defaults = plan_defaults(scaffold, params)?;
    std::fs::create_dir_all(dir)
        .map_err(|e| ScaffoldError::Io(format!("{}: {e}", dir.display())))?;
    let mut logs = Vec::new();
    run_commands(&defaults.commands, dir, runner, &mut logs)?;
    let mut written = Vec::new();
    for file in &files {
        let dest = dir.join(&file.path);
        write_bytes(&dest, &file.bytes)
            .map_err(|e| ScaffoldError::Io(format!("{}: {e}", dest.display())))?;
        written.push(file.path.clone());
    }
    run_commands(&defaults.post_commands, dir, runner, &mut logs)?;
    Ok(ApplyReport {
        hash: content_hash(scaffold, params),
        files: written,
        commands: logs,
    })
}

// ---------------------------------------------------------------------------------------------
// Listing for the planner
// ---------------------------------------------------------------------------------------------

/// One line per parameter: `name (type, required|default): description`.
pub fn describe_params(spec: &ScaffoldSpec) -> String {
    spec.parameters
        .iter()
        .map(|p| {
            let default = match &p.default {
                None => "required".to_string(),
                Some(serde_json::Value::String(s)) => format!("default `{s}`"),
                Some(other) => format!("default {other}"),
            };
            format!("`{}` ({}, {}): {}", p.name, p.kind, default, p.description)
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// Rows for the outline prompt's list of available scaffolds.
pub fn prompt_rows(registry: &Registry) -> Vec<prompts::Row> {
    registry
        .scaffolds
        .iter()
        .map(|s| {
            prompts::row([
                ("id", s.spec.id.clone()),
                ("name", s.spec.name.clone()),
                ("description", s.spec.description.clone()),
                ("languages", s.spec.languages.join(", ")),
                ("project_types", s.spec.project_types.join(", ")),
                ("size", s.spec.size.clone()),
                ("parameters", describe_params(&s.spec)),
            ])
        })
        .collect()
}

/// The record of the scaffold applied to a workspace (`.prism/state/scaffold.json`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, Deserialize)]
pub struct ScaffoldRecord {
    pub id: String,
    pub hash: String,
    #[serde(default)]
    pub commit: String,
}

pub fn read_record(workspace_root: &Path) -> Option<ScaffoldRecord> {
    let text = std::fs::read_to_string(workspace_root.join(SCAFFOLD_RECORD_REL_PATH)).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn write_record(workspace_root: &Path, record: &ScaffoldRecord) -> std::io::Result<()> {
    let json = serde_json::to_string_pretty(record).unwrap_or_default();
    write_bytes(
        &workspace_root.join(SCAFFOLD_RECORD_REL_PATH),
        format!("{json}\n").as_bytes(),
    )
}
