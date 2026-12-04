//! Packs in a run: one [`PackSession`] per pack per run, the digest of a commands step, the
//! reviewer-owned waiver file and the per-pack gate-lint patterns.
//!
//! **The digest rule.** A pack may only make a gate stricter. A commands step that exits non-zero
//! fails, whatever the digest says; a step that exits zero fails only when the digest reports a
//! finding of error severity that no waiver covers. The digest's findings and a summary of at
//! most [`MAX_DIGEST_LINES`] lines replace the raw log in the agent's next prompt.
//!
//! **Waivers.** `.prism/waivers/<pack>.toml` in the project's main folder (never a ticket's
//! folder) lists `[[waiver]] rule = "..." file = "glob" reason = "..."`. It belongs to the
//! reviewer: a ticket's write boundary always rejects a change to it, and plan lint refuses an
//! owned path that covers it. A waiver without a reason does not count.
//!
//! **Gate lint.** A pack's `gate_lint` texts must not appear in the files a ticket owns and
//! changed (an inline `lint_off` that silences the tool the gate runs).

use crate::config::PrismConfig;
use crate::packs::{self, Card, PackSession, TrustStore, UseDefault};
use prism_pack_sdk::{Describe, DigestReply, DigestRequest, Finding};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

/// Folder (in the project's main folder) of the reviewer-owned waiver files.
pub const WAIVERS_REL_DIR: &str = ".prism/waivers";
/// A digest's text sent to an agent is at most this many lines.
pub const MAX_DIGEST_LINES: usize = 40;

/// A card for a person about a pack, kept in the run state so the app can show it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackAlert {
    pub pack: String,
    /// `pack_needs_approval`, `pack_changed` or `pack_failing`.
    pub kind: String,
    #[serde(default)]
    pub version: String,
    /// Where the pack lives, or why it failed.
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub since_epoch_secs: u64,
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// The alert a card stands for.
pub fn alert_of(card: &Card) -> PackAlert {
    match card {
        Card::Approval {
            pack,
            version,
            dir,
            changed,
            ..
        } => PackAlert {
            pack: pack.clone(),
            kind: if *changed {
                "pack_changed"
            } else {
                "pack_needs_approval"
            }
            .into(),
            version: version.clone(),
            detail: dir.clone(),
            since_epoch_secs: now(),
        },
        Card::Failures { pack, reason, .. } => PackAlert {
            pack: pack.clone(),
            kind: "pack_failing".into(),
            version: String::new(),
            detail: reason.clone(),
            since_epoch_secs: now(),
        },
    }
}

// ---------------------------------------------------------------------------------------------
// The run's sessions
// ---------------------------------------------------------------------------------------------

struct Entry {
    session: Mutex<PackSession>,
    describe: Mutex<Option<Option<Describe>>>,
}

struct RunPacks {
    workspace: PathBuf,
    entries: BTreeMap<String, Arc<Entry>>,
}

static RUN: Mutex<Option<RunPacks>> = Mutex::new(None);
static ALERTS: Mutex<Vec<PackAlert>> = Mutex::new(Vec::new());

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// The packs a project uses: `[packs].active`, every pack a state digest or evidence names, and
/// the domains of `[domains]`.
pub fn used_packs(config: &PrismConfig) -> BTreeSet<String> {
    let mut out: BTreeSet<String> = config
        .packs
        .iter()
        .flat_map(|p| p.active.iter().cloned())
        .collect();
    for machine in config.state_machines.implementation_machines() {
        for state in &machine.states {
            if let Some(d) = &state.digest {
                out.insert(d.pack.clone());
            }
        }
        for e in &machine.evidence {
            if let Some(d) = &e.digest {
                out.insert(d.pack.clone());
            }
        }
    }
    for rule in config.domains.values() {
        out.insert(rule.domain.clone());
    }
    out.retain(|id| packs::valid_id(id));
    out
}

/// Queue (and post on the board) the cards of a session.
fn raise(workspace: &Path, session: &mut PackSession) {
    for card in session.take_cards() {
        let _ = packs::post_card(workspace, &card);
        lock(&ALERTS).push(alert_of(&card));
    }
}

/// Open the run's packs: find the ones the project uses, check trust now and raise the card of
/// every pack that is new or changed. With no pack in use this does nothing at all.
pub fn open_run(workspace_root: &Path, config: &PrismConfig) -> Vec<PackAlert> {
    let used = used_packs(config);
    lock(&ALERTS).clear();
    if used.is_empty() {
        *lock(&RUN) = None;
        return Vec::new();
    }
    let found = packs::discover_standard(Some(workspace_root));
    let store = TrustStore::standard();
    let mut entries = BTreeMap::new();
    for id in used {
        let Some(pack) = found.get(&id).cloned() else {
            lock(&ALERTS).push(PackAlert {
                pack: id.clone(),
                kind: "pack_failing".into(),
                version: String::new(),
                detail: format!(
                    "this project uses the add-on '{id}' but it is not installed, so the built-in defaults apply"
                ),
                since_epoch_secs: now(),
            });
            continue;
        };
        let Some(store) = store.clone() else {
            continue;
        };
        let mut session = PackSession::new(pack, store);
        session.check_trust();
        raise(workspace_root, &mut session);
        entries.insert(
            id,
            Arc::new(Entry {
                session: Mutex::new(session),
                describe: Mutex::new(None),
            }),
        );
    }
    *lock(&RUN) = Some(RunPacks {
        workspace: workspace_root.to_path_buf(),
        entries,
    });
    take_alerts()
}

/// The alerts raised since the last call (the runner puts them in the run state).
pub fn take_alerts() -> Vec<PackAlert> {
    std::mem::take(&mut *lock(&ALERTS))
}

/// End of the run.
pub fn close_run() {
    *lock(&RUN) = None;
}

fn entry(pack: &str) -> Option<(PathBuf, Arc<Entry>)> {
    let guard = lock(&RUN);
    let run = guard.as_ref()?;
    Some((run.workspace.clone(), run.entries.get(pack)?.clone()))
}

/// The command prefixes an agent may run for packs a person approved and the project uses:
/// `prism pack run <id>` (also by the full path of `prism`).
pub fn approved_allow_prefixes(workspace: Option<&Path>, config: &PrismConfig) -> Vec<String> {
    let used = used_packs(config);
    if used.is_empty() {
        return Vec::new();
    }
    let Some(store) = TrustStore::standard() else {
        return Vec::new();
    };
    let found = packs::discover_standard(workspace);
    let bin = crate::nav::prism_binary().display().to_string();
    let mut out = Vec::new();
    for id in used {
        if found.get(&id).is_some_and(|p| store.check(p).is_trusted()) {
            out.push(format!("prism pack run {id}"));
            out.push(format!("{bin} pack run {id}"));
        }
    }
    out
}

/// Whether the run has this pack at all.
pub fn in_run(pack: &str) -> bool {
    entry(pack).is_some()
}

/// `describe` of a pack in this run, asked once. `None` while it is not approved or when it fails.
pub fn describe(pack: &str) -> Option<Describe> {
    let (workspace, e) = entry(pack)?;
    let mut cached = lock(&e.describe);
    if let Some(done) = cached.as_ref() {
        return done.clone();
    }
    let mut session = lock(&e.session);
    let result = session.describe().ok();
    raise(&workspace, &mut session);
    // An unapproved or disabled pack is asked again later; only a real answer is kept.
    if result.is_some() {
        *cached = Some(result.clone());
    }
    result
}

/// `describe` of a pack outside a run (planning, the app): only an approved pack is asked, and
/// nothing is raised. Inside a run the run's session answers.
pub fn describe_for(workspace_root: &Path, pack: &str) -> Option<Describe> {
    if in_run(pack) {
        return describe(pack);
    }
    let found = packs::discover_standard(Some(workspace_root));
    let mut session = PackSession::new(found.get(pack)?.clone(), TrustStore::standard()?);
    if !session.check_trust() {
        return None;
    }
    session.describe().ok()
}

/// One `digest` call in this run. `Err` says why the file default applies.
pub fn digest(pack: &str, request: &DigestRequest) -> Result<DigestReply, UseDefault> {
    let (workspace, e) = entry(pack).ok_or(UseDefault::Unsupported)?;
    let mut session = lock(&e.session);
    let reply = digest_with(&mut session, request);
    raise(&workspace, &mut session);
    reply
}

/// `digest` through any session (a run's, or one made for a single question).
pub fn digest_with(
    session: &mut PackSession,
    request: &DigestRequest,
) -> Result<DigestReply, UseDefault> {
    let value = session.call("digest", &serde_json::to_value(request).unwrap_or_default())?;
    serde_json::from_value(value)
        .map_err(|e| UseDefault::Failed(format!("digest is not valid: {e}")))
}

/// The gate-lint texts of a pack in this run, and the globs they apply to (empty: every owned file).
pub fn gate_lint(pack: &str) -> (Vec<String>, Vec<String>) {
    describe(pack)
        .map(|d| (d.gate_lint_patterns(), d.gate_lint_globs()))
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------------------------
// Waivers
// ---------------------------------------------------------------------------------------------

/// One reviewer's waiver of a finding.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Waiver {
    pub rule: String,
    /// A file glob; empty means every file.
    #[serde(default)]
    pub file: String,
    pub reason: String,
}

#[derive(Debug, Deserialize)]
struct WaiverFile {
    #[serde(default)]
    waiver: Vec<Waiver>,
}

/// Where a pack's waivers are, inside `workspace_root`.
pub fn waiver_path(workspace_root: &Path, pack: &str) -> PathBuf {
    workspace_root
        .join(WAIVERS_REL_DIR)
        .join(format!("{pack}.toml"))
}

/// The waivers of `pack`: only entries that name a rule and give a reason count.
pub fn load_waivers(workspace_root: &Path, pack: &str) -> Vec<Waiver> {
    let Ok(text) = std::fs::read_to_string(waiver_path(workspace_root, pack)) else {
        return Vec::new();
    };
    toml::from_str::<WaiverFile>(&text)
        .map(|f| f.waiver)
        .unwrap_or_default()
        .into_iter()
        .filter(|w| !w.rule.trim().is_empty() && !w.reason.trim().is_empty())
        .collect()
}

/// Whether an owned path is a parent of the waiver folder (`.prism`, `.`, empty).
pub fn waiver_dir_inside(path: &str) -> bool {
    let p = path.trim().replace('\\', "/");
    let p = p.trim_start_matches("./").trim_end_matches('/');
    p.is_empty() || p == "." || p == ".prism"
}

/// Whether `path` (a ticket-relative or workspace-relative file) is under the waiver folder.
pub fn is_waiver_path(path: &str) -> bool {
    let p = path.trim().replace('\\', "/");
    let p = p.trim_start_matches("./");
    p == WAIVERS_REL_DIR || p.starts_with(&format!("{WAIVERS_REL_DIR}/"))
}

fn waived(finding: &Finding, waivers: &[Waiver]) -> bool {
    waivers.iter().any(|w| {
        w.rule.trim() == finding.rule.trim()
            && (w.file.trim().is_empty() || crate::real_app::glob_matches(&w.file, &finding.file))
    })
}

fn blocks(finding: &Finding) -> bool {
    !matches!(
        finding.severity.trim().to_ascii_lowercase().as_str(),
        "warning" | "warn" | "info" | "note" | "advisory" | "style"
    )
}

/// What a commands step does with a digest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    /// The step passes. Never true when the exit code failed.
    pub ok: bool,
    /// Findings of error severity no waiver covers.
    pub blocking: usize,
    pub waived: usize,
    /// What the agent reads instead of the raw log: at most [`MAX_DIGEST_LINES`] lines.
    pub text: String,
}

/// Judge a command's result with its digest. The exit code decides first: a failure stays a
/// failure. A digest can only add blocking findings, and a waiver removes only a finding, never
/// a non-zero exit.
pub fn judge(exit_ok: bool, reply: &DigestReply, waivers: &[Waiver]) -> Verdict {
    let waived_count = reply.findings.iter().filter(|f| waived(f, waivers)).count();
    let active: Vec<&Finding> = reply
        .findings
        .iter()
        .filter(|f| !waived(f, waivers))
        .collect();
    let blocking = active.iter().filter(|f| blocks(f)).count();
    let mut lines: Vec<String> = reply
        .summary
        .lines()
        .map(|l| l.trim_end().to_string())
        .filter(|l| !l.trim().is_empty())
        .collect();
    for f in &active {
        let place = if f.line > 0 {
            format!("{}:{}", f.file, f.line)
        } else {
            f.file.clone()
        };
        let rule = if f.rule.trim().is_empty() {
            String::new()
        } else {
            format!(" [{}]", f.rule.trim())
        };
        let severity = if f.severity.trim().is_empty() {
            "error"
        } else {
            f.severity.trim()
        };
        lines.push(format!("{place}{rule} {severity}: {}", f.message.trim()));
    }
    if waived_count > 0 {
        lines.push(format!(
            "{waived_count} finding(s) waived by the reviewer's waiver file."
        ));
    }
    let total = lines.len();
    if total > MAX_DIGEST_LINES {
        lines.truncate(MAX_DIGEST_LINES - 1);
        lines.push(format!(
            "... and {} more lines.",
            total - (MAX_DIGEST_LINES - 1)
        ));
    }
    Verdict {
        ok: exit_ok && blocking == 0,
        blocking,
        waived: waived_count,
        text: lines.join("\n"),
    }
}

// ---------------------------------------------------------------------------------------------
// Gate lint
// ---------------------------------------------------------------------------------------------

/// Inline suppressions in the files a ticket owns and changed: `(file, line, pattern)`.
pub fn gate_lint_findings(
    root: &Path,
    owned_paths: &[String],
    touched: Option<&[String]>,
    patterns: &[String],
    only_globs: &[String],
) -> Vec<(String, usize, String)> {
    if patterns.iter().all(|p| p.trim().is_empty()) || owned_paths.is_empty() {
        return Vec::new();
    }
    let globs: Vec<String> = owned_paths
        .iter()
        .map(|p| p.trim().replace('\\', "/"))
        .filter(|p| !p.is_empty())
        .flat_map(|p| {
            if p.ends_with('/') || !p.contains('.') {
                vec![format!("{}/**", p.trim_end_matches('/')), p.clone()]
            } else {
                vec![p]
            }
        })
        .collect();
    crate::real_app::lint_e2e_files(root, &globs, patterns)
        .into_iter()
        .filter(|f| touched.is_none_or(|t| t.contains(&f.file)))
        .filter(|f| {
            only_globs.is_empty()
                || only_globs
                    .iter()
                    .any(|g| crate::real_app::glob_matches(g, &f.file))
        })
        .map(|f| (f.file, f.line, f.pattern))
        .collect()
}
