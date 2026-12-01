//! Ticket board: a durable, append-only discussion thread per workspace.
//!
//! Every agent dispatch starts with no memory. The board is the memory and communication layer
//! under the state machine: the runner records what each dispatch did (attempts, reviews, gate
//! results, handoffs, planner decisions), agents and humans add comments, and the relevant slice
//! of it is injected into the next prompt under a hard character budget.
//!
//! Storage is one JSON object per line in `.prism/state/board.jsonl`. Entries are size-capped when
//! written and the file is compacted into `board-archive.jsonl` once it grows past
//! [`BOARD_MAX_ENTRIES`], so reading it on every dispatch stays cheap.

use crate::fs_util::{atomic_write, with_exclusive_lock};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// Relative path under the workspace root of the live board.
pub const BOARD_REL_PATH: &str = ".prism/state/board.jsonl";

/// Relative path under the workspace root of entries compacted out of the live board.
pub const BOARD_ARCHIVE_REL_PATH: &str = ".prism/state/board-archive.jsonl";

/// Live entries above which [`compact_board`] moves the oldest ones to the archive.
pub const BOARD_MAX_ENTRIES: usize = 4000;

/// Most recent entries kept in the live board by a compaction (plus each subject's last handoff).
pub const BOARD_KEEP_ENTRIES: usize = 2000;

/// Longest entry body stored; longer bodies are cut with a marker.
pub const MAX_BODY_CHARS: usize = 4000;

/// Longest string stored inside `metadata` (e.g. a gate's output tail).
pub const MAX_METADATA_STRING_CHARS: usize = 2000;

/// Most items stored in one `metadata` list (e.g. `changed_files`).
pub const MAX_METADATA_LIST_ITEMS: usize = 200;

/// Subject for entries that belong to no ticket or milestone.
pub const GENERAL_SUBJECT: &str = "general";

static ENTRY_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BoardKind {
    /// One agent dispatch: its signal and summary/reason, plus the files changed so far.
    Attempt,
    /// A ticket merged into the integration branch: what it built and which files it changed.
    Handoff,
    /// A QA verdict (`metadata.outcome` = `approved` | `changes_requested`).
    Review,
    /// A deterministic gate result: command, exit code, output tail.
    Gate,
    /// A note from an agent, the orchestrator or a human.
    Comment,
    /// A planner or human decision about a ticket or milestone.
    Decision,
    /// A change to the plan itself (split, added tickets, amended description).
    PlanChange,
}

impl BoardKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            BoardKind::Attempt => "attempt",
            BoardKind::Handoff => "handoff",
            BoardKind::Review => "review",
            BoardKind::Gate => "gate",
            BoardKind::Comment => "comment",
            BoardKind::Decision => "decision",
            BoardKind::PlanChange => "plan_change",
        }
    }
}

impl std::fmt::Display for BoardKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoardEntry {
    /// Unique ID, assigned when the entry is appended.
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub timestamp_epoch_secs: u64,
    /// A ticket ID, `milestone:<id>`, or `general`.
    pub subject: String,
    pub kind: BoardKind,
    /// A state role (`test_author`, `implement`, `qa`, `milestone_e2e`), `planner`,
    /// `orchestrator`, or `human`.
    pub author_role: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state_id: Option<String>,
    pub body: String,
    /// Structured details, e.g. `changed_files`, `command`, `exit_code`, `output_tail`, `outcome`.
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub metadata: serde_json::Map<String, serde_json::Value>,
}

impl BoardEntry {
    pub fn new(
        subject: impl Into<String>,
        kind: BoardKind,
        author_role: impl Into<String>,
        body: impl Into<String>,
    ) -> Self {
        Self {
            id: String::new(),
            timestamp_epoch_secs: 0,
            subject: subject.into(),
            kind,
            author_role: author_role.into(),
            author_model: None,
            state_id: None,
            body: body.into(),
            metadata: serde_json::Map::new(),
        }
    }

    pub fn model(mut self, model: impl Into<String>) -> Self {
        self.author_model = Some(model.into()).filter(|m: &String| !m.trim().is_empty());
        self
    }

    pub fn state(mut self, state_id: impl Into<String>) -> Self {
        self.state_id = Some(state_id.into()).filter(|s: &String| !s.trim().is_empty());
        self
    }

    pub fn meta(mut self, key: &str, value: impl Into<serde_json::Value>) -> Self {
        self.metadata.insert(key.to_string(), value.into());
        self
    }

    pub fn meta_str(&self, key: &str) -> Option<&str> {
        self.metadata.get(key).and_then(|v| v.as_str())
    }

    /// `metadata.changed_files`, when the entry carries them.
    pub fn changed_files(&self) -> Option<Vec<String>> {
        let list = self.metadata.get("changed_files")?.as_array()?;
        Some(
            list.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect(),
        )
    }
}

/// Board subject of a milestone.
pub fn milestone_subject(milestone_id: &str) -> String {
    format!("milestone:{milestone_id}")
}

pub fn board_path(workspace_root: &Path) -> PathBuf {
    workspace_root.join(BOARD_REL_PATH)
}

pub fn board_archive_path(workspace_root: &Path) -> PathBuf {
    workspace_root.join(BOARD_ARCHIVE_REL_PATH)
}

fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn next_entry_id() -> String {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!(
        "b{millis:x}-{:x}-{:x}",
        std::process::id(),
        ENTRY_COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}

/// Cut `text` to at most `max_chars` bytes on a character boundary, marking the cut.
pub fn clip(text: &str, max_chars: usize) -> String {
    if text.len() <= max_chars {
        return text.to_string();
    }
    let marker = "…";
    let mut end = max_chars.saturating_sub(marker.len());
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{marker}", &text[..end])
}

/// Keep the END of `text` (where test runners print their failure summary).
fn clip_tail(text: &str, max_chars: usize) -> String {
    if text.len() <= max_chars {
        return text.to_string();
    }
    let marker = "…";
    let mut start = text.len() - max_chars.saturating_sub(marker.len());
    while start < text.len() && !text.is_char_boundary(start) {
        start += 1;
    }
    format!("{marker}{}", &text[start..])
}

fn cap_metadata_value(key: &str, value: &mut serde_json::Value) {
    match value {
        serde_json::Value::String(s) if s.len() > MAX_METADATA_STRING_CHARS => {
            *s = if key.contains("tail") || key.contains("output") {
                clip_tail(s, MAX_METADATA_STRING_CHARS)
            } else {
                clip(s, MAX_METADATA_STRING_CHARS)
            };
        }
        serde_json::Value::Array(items) => {
            if items.len() > MAX_METADATA_LIST_ITEMS {
                items.truncate(MAX_METADATA_LIST_ITEMS);
            }
            for item in items.iter_mut() {
                cap_metadata_value(key, item);
            }
        }
        _ => {}
    }
}

/// Run `f` while holding the board's cross-process lock (shared by appends and compaction).
fn with_board_lock<T>(
    workspace_root: &Path,
    f: impl FnOnce() -> std::io::Result<T>,
) -> std::io::Result<T> {
    let path = board_path(workspace_root);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let lock_file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path.with_extension("lock"))?;
    with_exclusive_lock(&lock_file, |_| f())
}

/// Append one entry to the board and return it as stored (ID and timestamp assigned, body and
/// metadata size-capped).
pub fn append_board_entry(workspace_root: &Path, entry: BoardEntry) -> std::io::Result<BoardEntry> {
    let mut entry = entry;
    if entry.id.trim().is_empty() {
        entry.id = next_entry_id();
    }
    if entry.timestamp_epoch_secs == 0 {
        entry.timestamp_epoch_secs = now_epoch_secs();
    }
    entry.subject = entry.subject.trim().to_string();
    if entry.subject.is_empty() {
        entry.subject = GENERAL_SUBJECT.to_string();
    }
    entry.body = clip(entry.body.trim(), MAX_BODY_CHARS);
    for (key, value) in entry.metadata.iter_mut() {
        cap_metadata_value(key, value);
    }

    let mut line = serde_json::to_string(&entry).map_err(std::io::Error::other)?;
    line.push('\n');
    with_board_lock(workspace_root, || {
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(board_path(workspace_root))?;
        file.write_all(line.as_bytes())
    })?;
    Ok(entry)
}

fn parse_board(raw: &str) -> Vec<BoardEntry> {
    raw.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .filter_map(|l| serde_json::from_str::<BoardEntry>(l).ok())
        .collect()
}

/// Read every live board entry, oldest first. A missing board is empty; malformed lines are skipped.
pub fn read_board(workspace_root: &Path) -> std::io::Result<Vec<BoardEntry>> {
    match std::fs::read_to_string(board_path(workspace_root)) {
        Ok(raw) => Ok(parse_board(&raw)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(err) => Err(err),
    }
}

/// Move the oldest entries to the archive when the live board holds more than
/// [`BOARD_MAX_ENTRIES`]. The newest [`BOARD_KEEP_ENTRIES`] stay, and so does the last handoff of
/// every subject (dependent tickets read it however old it is). Returns how many were archived.
pub fn compact_board(workspace_root: &Path) -> std::io::Result<usize> {
    compact_board_with_limits(workspace_root, BOARD_MAX_ENTRIES, BOARD_KEEP_ENTRIES)
}

/// [`compact_board`] with explicit thresholds.
pub fn compact_board_with_limits(
    workspace_root: &Path,
    max_entries: usize,
    keep_entries: usize,
) -> std::io::Result<usize> {
    with_board_lock(workspace_root, || {
        let path = board_path(workspace_root);
        let raw = match std::fs::read_to_string(&path) {
            Ok(raw) => raw,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(0),
            Err(err) => return Err(err),
        };
        let entries = parse_board(&raw);
        if entries.len() <= max_entries {
            return Ok(0);
        }
        let cut = entries.len() - keep_entries.min(entries.len());
        let mut last_handoff: HashMap<&str, usize> = HashMap::new();
        for (idx, entry) in entries.iter().enumerate() {
            if entry.kind == BoardKind::Handoff {
                last_handoff.insert(entry.subject.as_str(), idx);
            }
        }
        let pinned: HashSet<usize> = last_handoff.into_values().collect();

        let mut archived = String::new();
        let mut kept = String::new();
        let mut archived_count = 0usize;
        for (idx, entry) in entries.iter().enumerate() {
            let line = serde_json::to_string(entry).map_err(std::io::Error::other)?;
            if idx < cut && !pinned.contains(&idx) {
                archived.push_str(&line);
                archived.push('\n');
                archived_count += 1;
            } else {
                kept.push_str(&line);
                kept.push('\n');
            }
        }
        if archived_count == 0 {
            return Ok(0);
        }
        // Archive first: a crash in between duplicates entries in the archive, never loses them.
        let mut archive = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(board_archive_path(workspace_root))?;
        archive.write_all(archived.as_bytes())?;
        archive.flush()?;
        atomic_write(&path, kept.as_bytes())?;
        Ok(archived_count)
    })
}

/// Most recent `handoff` entry of `subject`.
pub fn latest_handoff<'a>(entries: &'a [BoardEntry], subject: &str) -> Option<&'a BoardEntry> {
    entries
        .iter()
        .rev()
        .find(|e| e.kind == BoardKind::Handoff && e.subject == subject)
}

/// Changed files recorded by the most recent entry of `subject` that carries any.
pub fn latest_changed_files(entries: &[BoardEntry], subject: &str) -> Option<Vec<String>> {
    entries
        .iter()
        .rev()
        .filter(|e| e.subject == subject)
        .find_map(BoardEntry::changed_files)
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Headings and labels of the board sections in prompts (`shared/board-labels.md`).
pub type Labels = std::collections::BTreeMap<String, String>;

/// The factory-default labels, for callers outside a dispatch (the CLI's board view, tests).
pub fn default_labels() -> Labels {
    crate::prompts::template_def(".prism/prompts/shared/board-labels.md")
        .map(|def| crate::prompts::parse_labels(def.default))
        .unwrap_or_default()
}

/// A label, or its visible placeholder when the file no longer defines it.
fn lab<'a>(labels: &'a Labels, key: &str) -> std::borrow::Cow<'a, str> {
    match labels.get(key) {
        Some(text) => std::borrow::Cow::Borrowed(text.as_str()),
        None => std::borrow::Cow::Owned(format!("{{{{{key}}}}}")),
    }
}

fn files_suffix(files: &[String], max_files: usize, labels: &Labels) -> String {
    if files.is_empty() {
        return String::new();
    }
    let shown: Vec<&str> = files.iter().take(max_files).map(String::as_str).collect();
    let more = files.len().saturating_sub(shown.len());
    if more > 0 {
        format!("{}, +{more} {}", shown.join(", "), lab(labels, "more"))
    } else {
        shown.join(", ")
    }
}

/// One compact prompt line for an entry, at most `max_chars` long.
pub fn render_entry_line(entry: &BoardEntry, max_chars: usize) -> String {
    render_entry_line_with(entry, max_chars, &default_labels())
}

/// [`render_entry_line`] with the workspace's labels.
pub fn render_entry_line_with(entry: &BoardEntry, max_chars: usize, labels: &Labels) -> String {
    let mut line = format!("- [{}", entry.kind);
    if let Some(outcome) = entry.meta_str("outcome") {
        line.push(' ');
        line.push_str(outcome);
    }
    line.push_str("] ");
    line.push_str(&entry.author_role);
    if let Some(state) = entry.state_id.as_deref() {
        line.push('@');
        line.push_str(state);
    }
    line.push_str(": ");
    line.push_str(&one_line(&entry.body));
    if let Some(tail) = entry
        .meta_str("output_tail")
        .filter(|t| !t.trim().is_empty())
    {
        line.push_str(&format!(" | {}: ", lab(labels, "output")));
        line.push_str(&one_line(&clip_tail(tail.trim(), 600)));
    }
    if let Some(files) = entry.changed_files().filter(|f| !f.is_empty()) {
        line.push_str(&format!(" ({}: ", lab(labels, "files")));
        line.push_str(&files_suffix(&files, 12, labels));
        line.push(')');
    }
    clip(&line, max_chars)
}

/// What the prompt sections are built for.
#[derive(Debug, Clone, Default)]
pub struct ThreadContext {
    /// Board subject whose thread is shown (a ticket ID or `milestone:<id>`).
    pub subject: String,
    /// Heading of the subject's thread section.
    pub thread_heading: String,
    /// `(ticket_id, title)` of tickets whose latest handoff is shown (a ticket's `depends_on`, or
    /// a milestone's required tickets).
    pub parents: Vec<(String, String)>,
    /// `(ticket_id, title)` of other tickets in progress right now.
    pub in_progress: Vec<(String, String)>,
}

/// Indices of `attempt` entries that a later `review` entry restates.
fn attempts_restated_by_reviews(entries: &[&BoardEntry]) -> HashSet<String> {
    entries
        .iter()
        .filter(|e| e.kind == BoardKind::Review)
        .filter_map(|e| e.meta_str("attempt_id").map(str::to_string))
        .collect()
}

fn render_thread(entries: &[&BoardEntry], heading: &str, budget: usize, labels: &Labels) -> String {
    let restated = attempts_restated_by_reviews(entries);
    let entries: Vec<&BoardEntry> = entries
        .iter()
        .copied()
        .filter(|e| !(e.kind == BoardKind::Attempt && restated.contains(&e.id)))
        .collect();
    if entries.is_empty() {
        return String::new();
    }
    let header = format!("\n## {heading}\n");
    // Room for the "(N older entries elided)" line.
    let reserve = 40;
    if budget <= header.len() + reserve {
        return String::new();
    }
    let per_entry = (budget / 4).clamp(160, 1200);
    let lines: Vec<String> = entries
        .iter()
        .map(|e| render_entry_line_with(e, per_entry, labels))
        .collect();

    let mut remaining = budget - header.len() - reserve;
    let mut selected = vec![false; lines.len()];
    let take = |idx: usize, remaining: &mut usize, selected: &mut Vec<bool>| -> bool {
        let cost = lines[idx].len() + 1;
        if selected[idx] {
            return true;
        }
        if cost > *remaining {
            return false;
        }
        *remaining -= cost;
        selected[idx] = true;
        true
    };
    // The latest review and the latest gate result are always kept.
    for kind in [BoardKind::Review, BoardKind::Gate] {
        if let Some(idx) = entries.iter().rposition(|e| e.kind == kind) {
            take(idx, &mut remaining, &mut selected);
        }
    }
    for idx in (0..lines.len()).rev() {
        if !take(idx, &mut remaining, &mut selected) {
            break;
        }
    }

    let elided = selected.iter().filter(|s| !**s).count();
    let mut out = header;
    if elided > 0 {
        out.push_str(&format!("({elided} {})\n", lab(labels, "older_elided")));
    }
    for (idx, line) in lines.iter().enumerate() {
        if selected[idx] {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

fn render_parent_handoffs(
    entries: &[BoardEntry],
    parents: &[(String, String)],
    heading: &str,
    budget: usize,
    labels: &Labels,
) -> String {
    let header = format!("\n## {heading}\n");
    let mut out = String::new();
    let per_entry = (budget / 3).clamp(160, 900);
    for (id, title) in parents {
        let Some(handoff) = latest_handoff(entries, id) else {
            continue;
        };
        let mut line = format!("- {id} ({}): {}", clip(title, 80), one_line(&handoff.body));
        if let Some(files) = handoff.changed_files().filter(|f| !f.is_empty()) {
            line.push_str(&format!(" ({}: ", lab(labels, "files")));
            line.push_str(&files_suffix(&files, 20, labels));
            line.push(')');
        }
        let line = clip(&line, per_entry);
        if header.len() + out.len() + line.len() + 1 > budget {
            break;
        }
        out.push_str(&line);
        out.push('\n');
    }
    if out.is_empty() {
        String::new()
    } else {
        format!("{header}{out}")
    }
}

fn render_in_progress(
    entries: &[BoardEntry],
    siblings: &[(String, String)],
    budget: usize,
    labels: &Labels,
) -> String {
    if siblings.is_empty() {
        return String::new();
    }
    let header = format!(
        "\n## {}\n{}\n",
        lab(labels, "in_progress"),
        lab(labels, "in_progress_help")
    );
    let header = header.as_str();
    if header.len() >= budget {
        return String::new();
    }
    let mut out = String::new();
    for (id, title) in siblings {
        let files = latest_changed_files(entries, id).unwrap_or_default();
        let line = clip(
            &format!(
                "- {id} ({}): {}",
                clip(title, 80),
                if files.is_empty() {
                    lab(labels, "no_files_yet").to_string()
                } else {
                    files_suffix(&files, 12, labels)
                }
            ),
            400,
        );
        if header.len() + out.len() + line.len() + 1 > budget {
            break;
        }
        out.push_str(&line);
        out.push('\n');
    }
    if out.is_empty() {
        String::new()
    } else {
        format!("{header}{out}")
    }
}

/// Render the board sections for one prompt: the subject's thread (oldest to newest), the latest
/// handoff of each parent, and one line per ticket in progress elsewhere.
///
/// The result never exceeds `budget` characters. When the thread does not fit, its oldest entries
/// are elided with a count; the most recent review and gate entries are always kept.
pub fn render_prompt_sections(
    entries: &[BoardEntry],
    ctx: &ThreadContext,
    budget: usize,
) -> String {
    render_prompt_sections_with(entries, ctx, budget, &default_labels())
}

/// [`render_prompt_sections`] with the workspace's labels (`shared/board-labels.md`).
pub fn render_prompt_sections_with(
    entries: &[BoardEntry],
    ctx: &ThreadContext,
    budget: usize,
    labels: &Labels,
) -> String {
    if budget == 0 {
        return String::new();
    }
    let is_milestone = ctx.subject.starts_with("milestone:");
    let parents_heading = if is_milestone {
        lab(labels, "ticket_handoffs")
    } else {
        lab(labels, "parent_handoffs")
    };
    let parents = render_parent_handoffs(
        entries,
        &ctx.parents,
        &parents_heading,
        budget * 3 / 10,
        labels,
    );
    let in_progress = render_in_progress(entries, &ctx.in_progress, budget * 2 / 10, labels);
    let thread_entries: Vec<&BoardEntry> = entries
        .iter()
        .filter(|e| e.subject == ctx.subject)
        .collect();
    let heading = if ctx.thread_heading.is_empty() {
        lab(labels, "thread").to_string()
    } else {
        ctx.thread_heading.clone()
    };
    let thread = render_thread(
        &thread_entries,
        &heading,
        budget.saturating_sub(parents.len() + in_progress.len()),
        labels,
    );
    // Hard guarantee, whatever the inputs.
    clip(&format!("{thread}{parents}{in_progress}"), budget)
}

/// ID of the newest board entry: the cursor a session stores to know what it has already seen.
pub fn board_cursor(entries: &[BoardEntry]) -> Option<String> {
    entries.last().map(|e| e.id.clone())
}

/// Board sections for an agent that RESUMES its session: only what happened since it last spoke.
///
/// "Since" is everything after the entry `cursor` (falling back to `since_epoch_secs` when that
/// entry has been compacted away). The agent's own words (attempts, notes and reviews written by
/// `own_role`) are left out; reviews, gate results, planner and human notes for its ticket, new
/// parent handoffs and siblings with new activity are kept. Never longer than `budget`.
pub fn render_resume_sections(
    entries: &[BoardEntry],
    ctx: &ThreadContext,
    cursor: Option<&str>,
    since_epoch_secs: u64,
    own_role: &str,
    budget: usize,
) -> String {
    render_resume_sections_with(
        entries,
        ctx,
        cursor,
        since_epoch_secs,
        own_role,
        budget,
        &default_labels(),
    )
}

/// [`render_resume_sections`] with the workspace's labels.
pub fn render_resume_sections_with(
    entries: &[BoardEntry],
    ctx: &ThreadContext,
    cursor: Option<&str>,
    since_epoch_secs: u64,
    own_role: &str,
    budget: usize,
    labels: &Labels,
) -> String {
    if budget == 0 {
        return String::new();
    }
    let start = cursor
        .and_then(|id| entries.iter().rposition(|e| e.id == id).map(|idx| idx + 1))
        .unwrap_or_else(|| {
            entries
                .iter()
                .position(|e| e.timestamp_epoch_secs >= since_epoch_secs)
                .unwrap_or(entries.len())
        });
    let fresh = &entries[start.min(entries.len())..];
    let parents = render_parent_handoffs(
        fresh,
        &ctx.parents,
        &lab(labels, "new_parent_handoffs"),
        budget * 2 / 10,
        labels,
    );
    let active: Vec<(String, String)> = ctx
        .in_progress
        .iter()
        .filter(|(id, _)| {
            fresh
                .iter()
                .any(|e| &e.subject == id && e.changed_files().is_some_and(|f| !f.is_empty()))
        })
        .cloned()
        .collect();
    let in_progress = render_in_progress(entries, &active, budget * 2 / 10, labels);
    let thread_entries: Vec<&BoardEntry> = fresh
        .iter()
        .filter(|e| e.subject == ctx.subject)
        .filter(|e| {
            !(e.author_role == own_role
                && matches!(
                    e.kind,
                    BoardKind::Attempt | BoardKind::Comment | BoardKind::Review
                ))
        })
        .collect();
    let heading = if ctx.thread_heading.is_empty() {
        lab(labels, "thread_since").to_string()
    } else {
        ctx.thread_heading.clone()
    };
    let thread = render_thread(
        &thread_entries,
        &heading,
        budget.saturating_sub(parents.len() + in_progress.len()),
        labels,
    );
    clip(&format!("{thread}{parents}{in_progress}"), budget)
}

/// A phrase of `board/records.md`: from the workspace when there is one, else the factory text.
fn board_phrase(root: Option<&Path>, key: &str, pairs: &[(&str, String)]) -> String {
    match root {
        Some(root) => crate::prompts::phrase(root, "board/records", key, pairs),
        None => {
            let text = crate::prompts::template_def(".prism/prompts/board/records.md")
                .map(|d| d.default)
                .unwrap_or_default();
            crate::prompts::phrase_in(text, key, pairs)
        }
    }
}

/// `prism board show` with the factory wording.
pub fn format_board(entries: &[BoardEntry], subject: Option<&str>, limit: usize) -> String {
    format_board_with(None, entries, subject, limit)
}

/// `prism board show`, worded by the workspace's editable `board/records.md` and
/// `shared/board-labels.md` (the same files the agents' thread uses).
pub fn format_board_with(
    root: Option<&Path>,
    entries: &[BoardEntry],
    subject: Option<&str>,
    limit: usize,
) -> String {
    let labels = match root {
        Some(root) => crate::prompts::labels(root),
        None => default_labels(),
    };
    let matching: Vec<&BoardEntry> = entries
        .iter()
        .filter(|e| subject.is_none_or(|s| e.subject == s))
        .collect();
    let skip = matching.len().saturating_sub(limit.max(1));
    let mut out = String::new();
    let count = matching.len().to_string();
    match subject {
        Some(s) => out.push_str(&board_phrase(
            root,
            "board_show_title_subject",
            &[("subject", s.to_string()), ("count", count)],
        )),
        None => out.push_str(&board_phrase(root, "board_show_title", &[("count", count)])),
    }
    out.push('\n');
    if skip > 0 {
        out.push_str(&board_phrase(
            root,
            "board_show_older",
            &[("count", skip.to_string())],
        ));
        out.push('\n');
    }
    for entry in matching.into_iter().skip(skip) {
        let mut author = entry.author_role.clone();
        if let Some(state) = entry.state_id.as_deref() {
            author.push('@');
            author.push_str(state);
        }
        if let Some(model) = entry.author_model.as_deref() {
            author.push_str(&format!(" ({model})"));
        }
        let outcome = entry
            .meta_str("outcome")
            .map(|o| format!("/{o}"))
            .unwrap_or_default();
        out.push_str(&board_phrase(
            root,
            "board_show_entry",
            &[
                ("time", entry.timestamp_epoch_secs.to_string()),
                ("subject", entry.subject.clone()),
                ("kind", format!("{}{outcome}", entry.kind)),
                ("author", author),
                ("body", entry.body.clone()),
            ],
        ));
        out.push('\n');
        if let Some(command) = entry.meta_str("command") {
            let exit = crate::runner::exit_text(
                entry
                    .metadata
                    .get("exit_code")
                    .and_then(serde_json::Value::as_i64)
                    .and_then(|c| i32::try_from(c).ok()),
            );
            out.push_str(&board_phrase(
                root,
                "board_show_command",
                &[("command", command.to_string()), ("exit_code", exit)],
            ));
            out.push('\n');
        }
        if let Some(tail) = entry
            .meta_str("output_tail")
            .filter(|t| !t.trim().is_empty())
        {
            for line in tail.trim().lines() {
                out.push_str(&board_phrase(
                    root,
                    "board_show_output_line",
                    &[("line", line.to_string())],
                ));
                out.push('\n');
            }
        }
        if let Some(files) = entry.changed_files().filter(|f| !f.is_empty()) {
            out.push_str(&board_phrase(
                root,
                "board_show_files",
                &[
                    ("label", lab(&labels, "files").to_string()),
                    ("files", files_suffix(&files, 40, &labels)),
                ],
            ));
            out.push('\n');
        }
    }
    out
}
