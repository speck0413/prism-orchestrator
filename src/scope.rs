//! Scopes: the part of a very large repository PRISM may change, what it may only read, and the
//! checks for that part.
//!
//! One file per scope, `.prism/scopes/<id>.toml`, committed with the plan. A scope has three tiers
//! of paths (repository-relative, forward slashes):
//!
//! - `change`: PRISM may change these;
//! - `read`: agents may read them, any change is refused;
//! - `build`: on disk so the checks can run, not shown to agents.
//!
//! plus `build_files` (file-name patterns kept everywhere in the tree, such as `Kconfig*`), the
//! scope's own `[checks]`, an on/off switch and the checkout mode of its ticket folders.
//! Milestones and tickets carry the scope id (`scope` in the plan); there is one plan.

use crate::config::PrismConfig;
use crate::dag::{ReleaseMilestone, Ticket, TicketDag};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Where a project keeps its scope files.
pub const SCOPES_REL_DIR: &str = ".prism/scopes";
/// `[scopes].required_above_files` when the config does not say.
pub const DEFAULT_REQUIRED_ABOVE_FILES: usize = 30_000;
/// The longest scope id.
pub const MAX_ID_LEN: usize = 40;

/// `[scopes]` in `prism.config.toml`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScopesConfig {
    /// Import and "Add features" ask for a scope above this many tracked files. Absent = 30,000.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub required_above_files: Option<usize>,
    /// `auto` (sparse above `required_above_files`, else full), `sparse` or `full`. Absent = auto.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_checkout: Option<String>,
    /// True only for projects PRISM cloned partially itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sparse_main_folder: Option<bool>,
}

impl ScopesConfig {
    pub fn required_above(&self) -> usize {
        self.required_above_files
            .unwrap_or(DEFAULT_REQUIRED_ABOVE_FILES)
    }
}

/// `[scopes]` of a loaded config (the defaults when absent).
pub fn config_of(config: &PrismConfig) -> ScopesConfig {
    config.scopes.clone().unwrap_or_default()
}

/// How a scope's ticket folders are checked out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CheckoutMode {
    Sparse,
    Full,
}

/// The tier a path has in a scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    /// On disk for the checks only; not shown to agents.
    Build,
    /// Agents may read it; a change is refused.
    Read,
    /// PRISM may change it.
    Change,
}

impl Tier {
    pub fn as_str(self) -> &'static str {
        match self {
            Tier::Change => "change",
            Tier::Read => "read",
            Tier::Build => "build",
        }
    }
}

/// The scope's own checks.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScopeChecks {
    /// Once per ticket folder, after the project-wide setup.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "crate::cmdspec::de_commands"
    )]
    pub setup: Vec<String>,
    /// Replaces the step's required commands for this scope's tickets.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "crate::cmdspec::de_commands"
    )]
    pub ticket: Vec<String>,
    /// The full check before a merge and at the milestone.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "crate::cmdspec::de_commands"
    )]
    pub milestone: Vec<String>,
}

impl ScopeChecks {
    fn is_empty(&self) -> bool {
        self.setup.is_empty() && self.ticket.is_empty() && self.milestone.is_empty()
    }
}

fn default_true() -> bool {
    true
}

fn is_true(v: &bool) -> bool {
    *v
}

/// One scope file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scope {
    /// `[a-z0-9-]`, unique, never reused.
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Off: its queued tickets wait.
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub enabled: bool,
    /// Directories or files PRISM may change.
    #[serde(default)]
    pub change: Vec<String>,
    /// Agents may read, any change is refused.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub read: Vec<String>,
    /// On disk so the checks can run; not shown to agents.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub build: Vec<String>,
    /// File-name patterns (`Kconfig*`) kept everywhere in the tree.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub build_files: Vec<String>,
    /// Absent: the project default (`[scopes].default_checkout`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkout: Option<CheckoutMode>,
    #[serde(default, skip_serializing_if = "ScopeChecks::is_empty")]
    pub checks: ScopeChecks,
}

impl Scope {
    /// A new scope with the given id and `change` paths (everything else empty or default).
    pub fn new(id: &str, change: Vec<String>) -> Self {
        Self {
            id: id.to_string(),
            name: String::new(),
            description: String::new(),
            enabled: true,
            change,
            read: Vec::new(),
            build: Vec::new(),
            build_files: Vec::new(),
            checkout: None,
            checks: ScopeChecks::default(),
        }
    }

    /// The name to show: `name`, else the id.
    pub fn display_name(&self) -> &str {
        if self.name.trim().is_empty() {
            &self.id
        } else {
            self.name.trim()
        }
    }

    /// The scope with its paths in canonical form (see [`normalize_path`]), duplicates dropped
    /// and a missing name replaced by the id.
    pub fn normalized(mut self) -> Self {
        self.id = self.id.trim().to_string();
        self.name = self.name.trim().to_string();
        if self.name.is_empty() {
            self.name = self.id.clone();
        }
        self.description = self.description.trim().to_string();
        for list in [&mut self.change, &mut self.read, &mut self.build] {
            *list = dedupe(list.iter().map(|p| normalize_path(p)).collect());
        }
        self.build_files = dedupe(
            self.build_files
                .iter()
                .map(|p| p.trim().to_string())
                .collect(),
        );
        self
    }

    /// Checks the scope; `exists` says whether a path is in the repository's `HEAD` tree (`None`
    /// skips that check, for a folder that is not a repository). Every problem is listed, in
    /// plain words, one per line.
    pub fn validate(&self, exists: Option<&dyn Fn(&str) -> bool>) -> Result<(), String> {
        let mut problems: Vec<String> = Vec::new();
        if let Err(p) = validate_id(&self.id) {
            problems.push(p);
        }
        if self.change.is_empty() {
            problems.push(
                "A scope needs at least one path PRISM may change (`change`); an empty scope would let nothing be built."
                    .into(),
            );
        }
        for (tier, list) in [
            ("change", &self.change),
            ("read", &self.read),
            ("build", &self.build),
        ] {
            for path in list {
                if let Err(p) = check_path(path) {
                    problems.push(format!("`{path}` in {tier}: {p}"));
                } else if let Some(exists) = exists {
                    if !exists(path) {
                        problems.push(format!(
                            "`{path}` in {tier} is not in the repository's current tree; check the spelling or commit it first."
                        ));
                    }
                }
            }
        }
        // A path is in exactly one tier; a nested entry is fine (the most specific one wins).
        for (a_name, a, b_name, b) in [
            ("change", &self.change, "read", &self.read),
            ("change", &self.change, "build", &self.build),
            ("read", &self.read, "build", &self.build),
        ] {
            for path in a {
                if b.contains(path) {
                    problems.push(format!(
                        "`{path}` is listed under both {a_name} and {b_name}; a path belongs to one tier."
                    ));
                }
            }
        }
        for pattern in &self.build_files {
            if pattern.is_empty() || pattern.contains('/') || pattern.contains('\\') {
                problems.push(format!(
                    "`{pattern}` in build_files must be a file name pattern such as `Kconfig*`, with no folders."
                ));
            }
        }
        if problems.is_empty() {
            Ok(())
        } else {
            Err(problems.join("\n"))
        }
    }

    /// The tier of a repository-relative path: the most specific listed entry wins (ties go to
    /// the more permissive tier), then `build_files`, then "top-level files are read-only".
    /// `None` for a path the scope does not hold at all.
    pub fn tier_of(&self, path: &str) -> Option<Tier> {
        let path = normalize_path(path);
        let mut best: Option<(usize, Tier)> = None;
        for (tier, list) in [
            (Tier::Change, &self.change),
            (Tier::Read, &self.read),
            (Tier::Build, &self.build),
        ] {
            for entry in list {
                if covers(entry, &path)
                    && best.is_none_or(|(len, t)| {
                        entry.len() > len || (entry.len() == len && tier > t)
                    })
                {
                    best = Some((entry.len(), tier));
                }
            }
        }
        if let Some((_, tier)) = best {
            return Some(tier);
        }
        let name = path.rsplit('/').next().unwrap_or(&path);
        if self.build_files.iter().any(|p| glob_match(p, name)) {
            return Some(Tier::Build);
        }
        if !path.contains('/') && !path.is_empty() {
            return Some(Tier::Read);
        }
        None
    }

    /// True when PRISM may change `path`.
    pub fn may_change(&self, path: &str) -> bool {
        self.tier_of(path) == Some(Tier::Change)
    }

    /// Scopes in `others` whose `change` paths overlap this scope's (one inside the other): safe
    /// because ticket `owned_paths` keep parallel tickets apart, but usually a mistake.
    pub fn change_overlaps<'a>(&self, others: &'a [Scope]) -> Vec<(&'a str, String)> {
        let mut out = Vec::new();
        for other in others.iter().filter(|o| o.id != self.id) {
            for a in &self.change {
                for b in &other.change {
                    if covers(a, b) || covers(b, a) {
                        out.push((other.id.as_str(), format!("`{a}` and `{b}`")));
                    }
                }
            }
        }
        out
    }
}

fn dedupe(list: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    list.into_iter()
        .filter(|p| !p.is_empty() && seen.insert(p.clone()))
        .collect()
}

/// A path as the scope files hold it: forward slashes, no leading `./` or `/`, no trailing `/`
/// and no trailing `/**` (accepted and dropped).
pub fn normalize_path(path: &str) -> String {
    let mut p = path.trim().replace('\\', "/");
    while let Some(rest) = p.strip_prefix("./") {
        p = rest.to_string();
    }
    loop {
        let before = p.len();
        if let Some(rest) = p.strip_suffix("/**") {
            p = rest.to_string();
        }
        while p.ends_with('/') {
            p.pop();
        }
        if p.len() == before {
            break;
        }
    }
    p
}

fn check_path(path: &str) -> Result<(), String> {
    if path.is_empty() || path == "." {
        return Err("name a folder or a file, not the whole repository".into());
    }
    if path.starts_with('/') || path.chars().nth(1) == Some(':') {
        return Err("use a path relative to the repository, not an absolute one".into());
    }
    if path.split('/').any(|c| c == ".." || c.is_empty()) {
        return Err("no `..` or empty parts in a path".into());
    }
    if path.contains('*') || path.contains('?') {
        return Err("wildcards are only allowed in build_files".into());
    }
    Ok(())
}

/// `[a-z0-9-]`, not empty, no leading or trailing `-`, at most [`MAX_ID_LEN`] characters.
pub fn validate_id(id: &str) -> Result<(), String> {
    let ok = !id.is_empty()
        && id.len() <= MAX_ID_LEN
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !id.starts_with('-')
        && !id.ends_with('-');
    if ok {
        Ok(())
    } else {
        Err(format!(
            "`{id}` is not a usable scope id: use lowercase letters, digits and `-` only (at most {MAX_ID_LEN} characters), such as `usb-serial`."
        ))
    }
}

/// True when `entry` is `path` or a folder holding it.
fn covers(entry: &str, path: &str) -> bool {
    path == entry
        || path
            .strip_prefix(entry)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// `*` (any run) and `?` (one character) against a whole name.
pub fn glob_match(pattern: &str, name: &str) -> bool {
    fn go(p: &[char], n: &[char]) -> bool {
        match p.split_first() {
            None => n.is_empty(),
            Some(('*', rest)) => (0..=n.len()).any(|i| go(rest, &n[i..])),
            Some(('?', rest)) => !n.is_empty() && go(rest, &n[1..]),
            Some((c, rest)) => n.first() == Some(c) && go(rest, &n[1..]),
        }
    }
    let p: Vec<char> = pattern.chars().collect();
    let n: Vec<char> = name.chars().collect();
    go(&p, &n)
}

// ---- files -------------------------------------------------------------------------------

/// `.prism/scopes` of the project at `root`.
pub fn scopes_dir(root: &Path) -> PathBuf {
    root.join(SCOPES_REL_DIR)
}

/// The file of scope `id`.
pub fn scope_path(root: &Path, id: &str) -> PathBuf {
    scopes_dir(root).join(format!("{id}.toml"))
}

/// Reads one scope file. The id inside must match the file name.
pub fn load(root: &Path, id: &str) -> Result<Scope, String> {
    validate_id(id)?;
    let path = scope_path(root, id);
    let text = std::fs::read_to_string(&path)
        .map_err(|_| format!("There is no scope `{id}` (looked for {}).", path.display()))?;
    let scope: Scope = toml::from_str(&text)
        .map_err(|e| format!("The scope file {} could not be read: {e}", path.display()))?;
    if scope.id != id {
        return Err(format!(
            "The scope file {} says its id is `{}`; the file name and the id must match.",
            path.display(),
            scope.id
        ));
    }
    Ok(scope)
}

/// Every scope file of the project, by id, plus a line for each file that could not be read.
pub fn load_all_with_problems(root: &Path) -> (Vec<Scope>, Vec<String>) {
    let mut scopes = Vec::new();
    let mut problems = Vec::new();
    let Ok(entries) = std::fs::read_dir(scopes_dir(root)) else {
        return (scopes, problems);
    };
    let mut ids: Vec<String> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            name.strip_suffix(".toml").map(str::to_string)
        })
        .collect();
    ids.sort();
    for id in ids {
        match load(root, &id) {
            Ok(s) => scopes.push(s),
            Err(e) => problems.push(e),
        }
    }
    (scopes, problems)
}

/// Every readable scope of the project, by id.
pub fn load_all(root: &Path) -> Vec<Scope> {
    load_all_with_problems(root).0
}

/// Ids of the scopes that are switched off (read at each scheduling pass).
pub fn disabled_ids(root: &Path) -> HashSet<String> {
    load_all(root)
        .into_iter()
        .filter(|s| !s.enabled)
        .map(|s| s.id)
        .collect()
}

/// Writes the scope file (creating the folder).
pub fn save(root: &Path, scope: &Scope) -> Result<PathBuf, String> {
    validate_id(&scope.id)?;
    let text = toml::to_string_pretty(scope)
        .map_err(|e| format!("The scope could not be written: {e}"))?;
    let path = scope_path(root, &scope.id);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
    }
    std::fs::write(&path, text).map_err(|e| format!("Could not write {}: {e}", path.display()))?;
    Ok(path)
}

/// Validates against the repository at `root` when it is one.
pub fn validate_in(root: &Path, scope: &Scope) -> Result<(), String> {
    let has_head = crate::gitread::head_sha(root, true).is_ok();
    if has_head {
        let check = |p: &str| crate::gitread::head_entry_kind(root, p).is_some();
        scope.validate(Some(&check))
    } else {
        scope.validate(None)
    }
}

// ---- sparse checkout ------------------------------------------------------------------------

/// What a sparse ticket folder holds: the scope's three tiers, the top-level files and `.prism/`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SparseSet {
    /// Directories (always including `.prism`).
    pub dirs: Vec<String>,
    /// Single files named by the scope.
    pub files: Vec<String>,
    /// File-name patterns kept everywhere in the tree (`Kconfig*`).
    pub patterns: Vec<String>,
}

impl SparseSet {
    /// Cone mode when the set is directories only; pattern mode (needed for files and for
    /// name patterns) otherwise.
    pub fn is_cone(&self) -> bool {
        self.files.is_empty() && self.patterns.is_empty()
    }

    /// The words after `git sparse-checkout set`.
    pub fn sparse_checkout_words(&self) -> Vec<String> {
        if self.is_cone() {
            let mut words = vec!["--cone".to_string()];
            words.extend(self.dirs.iter().cloned());
            words
        } else {
            let mut words: Vec<String> = ["--no-cone", "/*", "!/*/"]
                .iter()
                .map(|s| s.to_string())
                .collect();
            words.extend(self.dirs.iter().map(|d| format!("/{d}/")));
            words.extend(self.files.iter().map(|f| format!("/{f}")));
            words.extend(self.patterns.iter().cloned());
            words
        }
    }

    /// True when `path` is on disk in a folder made from this set.
    pub fn contains(&self, path: &str) -> bool {
        let path = normalize_path(path);
        if self.dirs.iter().any(|d| covers(d, &path)) || self.files.contains(&path) {
            return true;
        }
        let (parent, name) = match path.rsplit_once('/') {
            Some((p, n)) => (p, n),
            None => ("", path.as_str()),
        };
        if parent.is_empty() {
            return true; // top-level files are always kept
        }
        if self.patterns.iter().any(|p| glob_match(p, name)) {
            return true;
        }
        // Cone mode also keeps the files directly inside every folder above a listed one.
        self.is_cone()
            && self.dirs.iter().any(|d| {
                d.strip_prefix(parent)
                    .is_some_and(|rest| rest.starts_with('/'))
            })
    }
}

impl Scope {
    /// The sparse set of this scope's ticket folders. `root` is the repository: it says which
    /// entries are single files.
    pub fn sparse_set(&self, root: &Path) -> SparseSet {
        let mut set = SparseSet {
            dirs: vec![".prism".to_string()],
            files: Vec::new(),
            patterns: self.build_files.clone(),
        };
        for entry in self.change.iter().chain(&self.read).chain(&self.build) {
            let target = match crate::gitread::head_entry_kind(root, entry) {
                Some(crate::gitread::TreeEntryKind::File) => &mut set.files,
                _ => &mut set.dirs,
            };
            if !target.contains(entry) {
                target.push(entry.clone());
            }
        }
        set
    }

    /// How this scope's ticket folders are made: its own `checkout`, else `[scopes]
    /// default_checkout` (`auto`: sparse when the repository has more tracked files than
    /// `required_above_files`).
    pub fn effective_checkout(&self, root: &Path, config: &ScopesConfig) -> CheckoutMode {
        if let Some(mode) = self.checkout {
            return mode;
        }
        match config
            .default_checkout
            .as_deref()
            .map(|s| s.trim().to_ascii_lowercase())
            .as_deref()
        {
            Some("sparse") => CheckoutMode::Sparse,
            Some("full") => CheckoutMode::Full,
            _ => {
                let files = crate::gitread::head_paths(root).map_or(0, |p| p.len());
                if files > config.required_above() {
                    CheckoutMode::Sparse
                } else {
                    CheckoutMode::Full
                }
            }
        }
    }
}

/// The sparse set for a ticket or milestone of `scope_id`, or `None` for a full folder (no
/// scope, no such scope file, or `checkout = full`). On Windows a set that cannot be checked out
/// (case-only name pairs, reserved device names) is refused with the path named.
pub fn sparse_set_for(
    root: &Path,
    config: &PrismConfig,
    scope_id: Option<&str>,
) -> Result<Option<SparseSet>, String> {
    sparse_set_with(root, &config_of(config), scope_id)
}

/// [`sparse_set_for`] with just the `[scopes]` settings (a project without a config file).
pub fn sparse_set_with(
    root: &Path,
    config: &ScopesConfig,
    scope_id: Option<&str>,
) -> Result<Option<SparseSet>, String> {
    let Some(id) = scope_id else {
        return Ok(None);
    };
    let Ok(scope) = load(root, id) else {
        return Ok(None);
    };
    if scope.effective_checkout(root, config) == CheckoutMode::Full {
        return Ok(None);
    }
    let set = scope.sparse_set(root);
    if cfg!(windows) {
        let problems = windows_problems(root, &set);
        if !problems.is_empty() {
            return Err(format!(
                "Scope `{id}` cannot be checked out on Windows: {}",
                problems.join("; ")
            ));
        }
    }
    Ok(Some(set))
}

const RESERVED_NAMES: &[&str] = &[
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// A path part Windows cannot create: a device name (`aux`, `aux.c`) or a trailing dot or space.
pub fn windows_bad_name(part: &str) -> bool {
    let stem = part.split('.').next().unwrap_or(part).to_ascii_lowercase();
    RESERVED_NAMES.contains(&stem.as_str()) || part.ends_with('.') || part.ends_with(' ')
}

/// Problems that stop a folder holding `set` from being checked out on Windows, found in the
/// tracked paths of `HEAD`: names that differ only by case and reserved device names, both
/// limited to what the set puts on disk.
pub fn windows_problems(root: &Path, set: &SparseSet) -> Vec<String> {
    let Ok(all) = crate::gitread::head_paths(root) else {
        return Vec::new();
    };
    windows_problems_in(all.into_iter().filter(|p| set.contains(p)).collect())
}

fn windows_problems_in(paths: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    let (pairs, total) = crate::import::case_collisions(&paths);
    if total > 0 {
        out.push(format!(
            "{total} name(s) differ only by letter case ({})",
            pairs.join("; ")
        ));
    }
    let bad: Vec<&String> = paths
        .iter()
        .filter(|p| p.split('/').any(windows_bad_name))
        .collect();
    if let Some(first) = bad.first() {
        out.push(format!(
            "{} path(s) use a name Windows reserves, such as `{first}`",
            bad.len()
        ));
    }
    out
}

// ---- doctor ---------------------------------------------------------------------------------

/// `(major, minor)` of `git version 2.53.0` / `git version 2.47.1.windows.1`.
pub fn parse_git_version(text: &str) -> Option<(u32, u32)> {
    let version = text.split_whitespace().nth(2)?;
    let mut parts = version.split('.');
    Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
}

/// What `prism doctor` says about scopes: nothing for a project without any, else the defaults,
/// what the installed Git cannot do for them and a user-set `index.sparse` (libgit2 cannot read
/// the sparse index).
pub fn doctor_lines(root: &Path) -> Vec<String> {
    let scopes = load_all(root);
    if scopes.is_empty() {
        return Vec::new();
    }
    let cfg = PrismConfig::load_from_file(root.join("prism.config.toml"))
        .map(|c| config_of(&c))
        .unwrap_or_default();
    let mut out = vec![format!(
        "\nScopes: {} ({} on). A scope is required above {} tracked files; ticket folders are {} by default.",
        scopes.len(),
        scopes.iter().filter(|s| s.enabled).count(),
        cfg.required_above(),
        cfg.default_checkout.as_deref().unwrap_or("auto"),
    )];
    let git = |args: &[&str]| {
        crate::process_util::command("git")
            .args(args)
            .current_dir(root)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
    };
    match git(&["--version"]).as_deref().and_then(parse_git_version) {
        Some(v) if v < (2, 25) => out.push(format!(
            "  WARNING: Git {}.{} cannot make sparse folders (needs 2.25 or newer); scoped tickets will fail.",
            v.0, v.1
        )),
        Some(v) if v < (2, 45) && crate::gitread::has_promisor_remote(root) => out.push(format!(
            "  Note: Git {}.{} cannot stop silent downloads in a partial copy (GIT_NO_LAZY_FETCH needs 2.45).",
            v.0, v.1
        )),
        Some(_) => {}
        None => out.push("  WARNING: Git was not found; scoped work needs it.".into()),
    }
    if git(&["config", "--get", "index.sparse"]).is_some_and(|v| v.eq_ignore_ascii_case("true")) {
        out.push(
            "  WARNING: `index.sparse` is on in your Git settings; PRISM turns it off in its own folders, but set it to false here too (the sparse index cannot be read by PRISM)."
                .into(),
        );
    }
    out
}

// ---- plan view ---------------------------------------------------------------------------

/// The milestones tagged with `id`.
pub fn milestones_of<'a>(dag: &'a TicketDag, id: &str) -> Vec<&'a ReleaseMilestone> {
    dag.milestones
        .iter()
        .filter(|m| m.scope.as_deref() == Some(id))
        .collect()
}

/// The tickets tagged with `id`.
pub fn tickets_of<'a>(dag: &'a TicketDag, id: &str) -> Vec<&'a Ticket> {
    dag.tickets
        .iter()
        .filter(|t| t.scope.as_deref() == Some(id))
        .collect()
}

/// Tickets of `id` that are not done (a scope with any cannot be removed).
pub fn unfinished_tickets<'a>(dag: &'a TicketDag, id: &str) -> Vec<&'a Ticket> {
    tickets_of(dag, id)
        .into_iter()
        .filter(|t| !t.status.is_done())
        .collect()
}

/// Ids of the scopes the plan names but that have no scope file.
pub fn unknown_scopes(dag: &TicketDag, scopes: &[Scope]) -> Vec<String> {
    let known: HashSet<&str> = scopes.iter().map(|s| s.id.as_str()).collect();
    let mut out: Vec<String> = Vec::new();
    for id in dag
        .milestones
        .iter()
        .filter_map(|m| m.scope.as_deref())
        .chain(dag.tickets.iter().filter_map(|t| t.scope.as_deref()))
    {
        if !known.contains(id) && !out.iter().any(|o| o == id) {
            out.push(id.to_string());
        }
    }
    out
}

/// Why a queued ticket does not start because of its scope, in the workspace's own words
/// (`board/records.md`, key `scope_off`); `None` when its scope is on or it has none.
pub fn waiting_reason(root: &Path, ticket: &Ticket, disabled: &HashSet<String>) -> Option<String> {
    let id = ticket.scope.as_deref()?;
    if !disabled.contains(id) {
        return None;
    }
    let name = load(root, id)
        .map(|s| s.display_name().to_string())
        .unwrap_or_else(|_| id.to_string());
    Some(crate::prompts::phrase(
        root,
        "board/records",
        "scope_off",
        &[("scope", name), ("ticket", ticket.id.clone())],
    ))
}

// ---- trying a scope ----------------------------------------------------------------------

/// One command of `prism scope check`.
#[derive(Debug, Clone, Serialize)]
pub struct CheckStep {
    /// `setup`, `ticket` or `milestone`.
    pub phase: String,
    pub command: String,
    pub exit_code: Option<i32>,
    pub passed: bool,
    pub seconds: f64,
    /// The last lines of the output of a failed command.
    pub output_tail: String,
}

/// The result of trying a scope's checks in a temporary folder.
#[derive(Debug, Clone, Serialize)]
pub struct CheckReport {
    pub scope: String,
    /// `sparse` or `full`: how the temporary folder was made.
    pub checkout: String,
    /// Files on disk in the temporary folder (not counting `.git`).
    pub files_on_disk: usize,
    pub steps: Vec<CheckStep>,
}

impl CheckReport {
    pub fn passed(&self) -> bool {
        self.steps.iter().all(|s| s.passed)
    }
}

fn count_files(dir: &Path) -> usize {
    let mut n = 0;
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.file_name().is_some_and(|f| f == ".git") {
                continue;
            }
            match entry.file_type() {
                Ok(t) if t.is_dir() => n += count_files(&path),
                Ok(_) => n += 1,
                Err(_) => {}
            }
        }
    }
    n
}

/// Make a temporary folder of `HEAD` the way a ticket folder of this scope is made, run the
/// scope's `setup`, `ticket` and `milestone` checks in it, and remove it again. This catches "the
/// checks cannot run in a sparse folder" before any model is paid. The checks' `{base}` is `HEAD`
/// and `{changed_files}` is empty (nothing changed yet). A failing step stops the run.
pub fn check_scope(
    root: &Path,
    config: &ScopesConfig,
    id: &str,
    runner: &dyn crate::runner::CommandRunner,
) -> Result<CheckReport, String> {
    let scope = load(root, id)?.normalized();
    let sparse = sparse_set_with(root, config, Some(id))?;
    let folder = root
        .join(".prism/worktrees")
        .join(format!("scope-check-{id}"));
    if folder.exists() {
        let _ = git_in(
            root,
            &["worktree", "remove", "--force", &folder.to_string_lossy()],
        );
        let _ = std::fs::remove_dir_all(&folder);
    }
    if let Some(parent) = folder.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
    }
    let folder_str = folder.to_string_lossy().to_string();
    let mut add = vec!["worktree", "add", "--detach"];
    if sparse.is_some() {
        add.push("--no-checkout");
    }
    add.extend([folder_str.as_str(), "HEAD"]);
    git_in(root, &add)?;
    let result = (|| {
        if let Some(set) = &sparse {
            crate::worktree::apply_sparse(&folder, set).map_err(|e| e.to_string())?;
        }
        let base = git_in(&folder, &["rev-parse", "HEAD"])
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|_| "HEAD".to_string());
        let mut report = CheckReport {
            scope: id.to_string(),
            checkout: if sparse.is_some() { "sparse" } else { "full" }.to_string(),
            files_on_disk: count_files(&folder),
            steps: Vec::new(),
        };
        'phases: for (phase, commands) in [
            ("setup", &scope.checks.setup),
            ("ticket", &scope.checks.ticket),
            ("milestone", &scope.checks.milestone),
        ] {
            for entry in commands {
                let command = entry
                    .replace("{base}", &base)
                    .replace("{changed_files}", "");
                let started = std::time::Instant::now();
                let log = crate::runner::run_entry(runner, &command, &folder);
                let tail: Vec<&str> = log
                    .stdout
                    .lines()
                    .chain(log.stderr.lines())
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .take(12)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect();
                report.steps.push(CheckStep {
                    phase: phase.to_string(),
                    command,
                    exit_code: log.exit_code,
                    passed: log.success,
                    seconds: started.elapsed().as_secs_f64(),
                    output_tail: if log.success {
                        String::new()
                    } else {
                        tail.join("\n")
                    },
                });
                if !log.success {
                    break 'phases;
                }
            }
        }
        Ok(report)
    })();
    let _ = git_in(root, &["worktree", "remove", "--force", &folder_str]);
    let _ = git_in(root, &["worktree", "prune"]);
    if folder.exists() {
        let _ = std::fs::remove_dir_all(&folder);
    }
    result
}

// ---- the changed-paths guard --------------------------------------------------------------

/// Where moved-away stray files go, relative to a ticket folder (PRISM's own state; never
/// committed).
pub const OUTSIDE_SCOPE_DIR: &str = ".prism/state/outside-scope";

/// The paths of `paths` a ticket of this scope may not change: not under a `change` entry and not
/// PRISM's own (`.prism/...`). Sorted, without duplicates.
pub fn outside_change<'a>(scope: &Scope, paths: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = paths
        .into_iter()
        .map(normalize_path)
        .filter(|p| !p.is_empty() && p != ".prism" && !p.starts_with(".prism/"))
        .filter(|p| !scope.may_change(p))
        .collect();
    out.sort();
    out.dedup();
    out
}

fn git_in(dir: &Path, args: &[&str]) -> Result<String, String> {
    let out = crate::process_util::command("git")
        .args(args)
        .current_dir(dir)
        .output()
        .map_err(|e| format!("git {}: {e}", args.first().copied().unwrap_or("")))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(format!(
            "git {}: {}",
            args.first().copied().unwrap_or(""),
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

/// Put back every change in a ticket folder that lies outside the scope's `change` tier, before
/// anything is staged: a tracked file is restored from `HEAD`; a new file (staged or not) is moved
/// to `.prism/state/outside-scope/` in the folder, never deleted. Uses the git command, so it is
/// safe in a sparse folder, where `git add --all` refuses a stray file outside the set. Returns
/// the repository-relative paths that were put back, sorted.
pub fn revert_outside_change(wt: &Path, scope: &Scope) -> Result<Vec<String>, String> {
    let entries = crate::gitread::status_entries(wt, true)?;
    let mut targets: Vec<String> = Vec::new();
    for entry in &entries {
        for part in entry.path.split(" -> ") {
            targets.push(part.to_string());
        }
    }
    let stray = outside_change(scope, targets.iter().map(String::as_str));
    for path in &stray {
        let in_head = git_in(wt, &["cat-file", "-e", &format!("HEAD:{path}")]).is_ok();
        let _ = git_in(wt, &["reset", "-q", "HEAD", "--", path]);
        if in_head {
            git_in(wt, &["checkout", "HEAD", "--", path])?;
            continue;
        }
        let from = wt.join(path);
        if from.exists() {
            let to = wt.join(OUTSIDE_SCOPE_DIR).join(path);
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("create {}: {e}", parent.display()))?;
            }
            let _ = std::fs::remove_file(&to);
            if std::fs::rename(&from, &to).is_err() {
                std::fs::copy(&from, &to)
                    .and_then(|_| std::fs::remove_file(&from))
                    .map_err(|e| format!("move {}: {e}", from.display()))?;
            }
        }
    }
    Ok(stray)
}

// ---- tests of the pure parts -------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn usb() -> Scope {
        let mut s = Scope::new("usb-serial", vec!["drivers/usb/serial".into()]);
        s.read = vec!["include/linux/usb".into(), "drivers/usb/core".into()];
        s.build = vec!["scripts".into()];
        s.build_files = vec!["Kconfig*".into()];
        s.normalized()
    }

    #[test]
    fn normalizing_drops_decoration() {
        assert_eq!(
            normalize_path("./drivers/usb/serial/**"),
            "drivers/usb/serial"
        );
        assert_eq!(normalize_path("a\\b/"), "a/b");
        assert_eq!(normalize_path("  fs/ext4// "), "fs/ext4");
    }

    #[test]
    fn nested_entries_resolve_to_the_most_specific() {
        let mut s = Scope::new("u", vec!["drivers/usb".into()]);
        s.read = vec!["drivers/usb/core".into()];
        let s = s.normalized();
        assert_eq!(s.tier_of("drivers/usb/serial/a.c"), Some(Tier::Change));
        assert_eq!(s.tier_of("drivers/usb/core/x.c"), Some(Tier::Read));
        assert_eq!(s.tier_of("drivers/usbx/a.c"), None);
        // The other way round: a change entry inside a read folder.
        let mut s = Scope::new("u", vec!["drivers/usb/core/hub".into()]);
        s.read = vec!["drivers/usb".into()];
        let s = s.normalized();
        assert_eq!(s.tier_of("drivers/usb/core/hub/h.c"), Some(Tier::Change));
        assert_eq!(s.tier_of("drivers/usb/core/other.c"), Some(Tier::Read));
    }

    #[test]
    fn top_level_files_and_build_files() {
        let s = usb();
        assert_eq!(s.tier_of("Makefile"), Some(Tier::Read));
        assert_eq!(s.tier_of("fs/ext4/Kconfig"), Some(Tier::Build));
        assert_eq!(s.tier_of("scripts/check.py"), Some(Tier::Build));
        assert_eq!(s.tier_of("fs/ext4/a.c"), None);
        assert!(s.may_change("drivers/usb/serial/new.c"));
        assert!(!s.may_change("include/linux/usb/serial.h"));
        let mut top = Scope::new("t", vec!["Makefile".into()]);
        top = top.normalized();
        assert_eq!(top.tier_of("Makefile"), Some(Tier::Change));
    }

    #[test]
    fn git_versions_parse() {
        assert_eq!(parse_git_version("git version 2.53.0"), Some((2, 53)));
        assert_eq!(
            parse_git_version("git version 2.47.1.windows.1"),
            Some((2, 47))
        );
        assert_eq!(parse_git_version("nonsense"), None);
    }

    #[test]
    fn sparse_set_words_and_membership() {
        let set = SparseSet {
            dirs: vec![".prism".into(), "drivers/usb/serial".into()],
            files: vec![],
            patterns: vec![],
        };
        assert_eq!(
            set.sparse_checkout_words(),
            ["--cone", ".prism", "drivers/usb/serial"]
        );
        assert!(set.contains("drivers/usb/serial/a.c"));
        assert!(set.contains("drivers/usb/x.c")); // a file directly above a listed folder
        assert!(set.contains("Makefile"));
        assert!(!set.contains("drivers/usb/core/a.c"));
        assert!(!set.contains("fs/ext4/a.c"));
        let set = SparseSet {
            dirs: vec![".prism".into(), "drivers/usb/serial".into()],
            files: vec!["include/linux/usb/serial.h".into()],
            patterns: vec!["Kconfig*".into()],
        };
        assert_eq!(
            set.sparse_checkout_words(),
            [
                "--no-cone",
                "/*",
                "!/*/",
                "/.prism/",
                "/drivers/usb/serial/",
                "/include/linux/usb/serial.h",
                "Kconfig*"
            ]
        );
        assert!(set.contains("fs/ext4/Kconfig"));
        assert!(!set.contains("drivers/usb/x.c"));
        assert!(set.contains("include/linux/usb/serial.h"));
        assert!(!set.contains("include/linux/usb/core.h"));
    }

    #[test]
    fn windows_names() {
        assert!(windows_bad_name("aux.c"));
        assert!(windows_bad_name("COM1"));
        assert!(windows_bad_name("name."));
        assert!(!windows_bad_name("auxiliary.c"));
        let problems = windows_problems_in(vec![
            "net/xt_CONNMARK.h".into(),
            "net/xt_connmark.h".into(),
            "drivers/aux.c".into(),
        ]);
        assert_eq!(problems.len(), 2, "{problems:?}");
    }

    #[test]
    fn glob() {
        assert!(glob_match("Kconfig*", "Kconfig.debug"));
        assert!(glob_match("Makefile*", "Makefile"));
        assert!(!glob_match("Kconfig*", "xKconfig"));
        assert!(glob_match("a?c", "abc"));
    }
}
