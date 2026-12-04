//! `prism nav`: code navigation for agents and tools. Part of PRISM, on for code projects.
//!
//! Every answer is capped (`[nav] answer_tokens`, default 1500), sorted, labelled with where it
//! came from on its first line, and logged to `.prism/state/nav-log.jsonl` with the ticket and
//! step that asked, so token use can be measured. The built-in backends are ripgrep (or `git
//! grep`) and universal-ctags (or the built-in scanner); `[nav] provider` can put an exact
//! backend (a language-server bridge) in front of them with one process call and one JSON shape.

pub mod context;
pub mod download;
pub mod index;
pub mod scan;
pub mod tools;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::process_util::{command, run_command_isolated};
use index::{git, Index, Row};
use tools::Tools;

pub use tools::{detect_nav_tools, doctor_lines, download_nav_tool, NavTool};

/// Default size of one answer, in estimated tokens.
pub const DEFAULT_ANSWER_TOKENS: usize = 1500;
/// Lines of one file `refs` shows before it says how many more there are.
const REFS_PER_FILE: usize = 6;
const PROVIDER_TIMEOUT: Duration = Duration::from_secs(20);

/// `[nav]` in `prism.config.toml`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavConfig {
    /// Code navigation for agents. Absent = on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// A command template for an exact navigation provider (see the README of the prompts).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    /// Size cap of one answer in estimated tokens. Absent = 1500.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer_tokens: Option<usize>,
    /// Your own ripgrep (a full path), used after PRISM's bundled and downloaded ones and before
    /// `PATH`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rg_path: Option<String>,
    /// Your own universal-ctags (a full path), same order as `rg_path`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ctags_path: Option<String>,
}

impl NavConfig {
    pub fn is_enabled(&self) -> bool {
        self.enabled.unwrap_or(true)
    }

    fn provider_template(&self) -> Option<&str> {
        self.provider
            .as_deref()
            .map(str::trim)
            .filter(|p| !p.is_empty())
    }
}

/// `[nav]` of the workspace's `prism.config.toml` (the defaults when there is none).
pub fn configured(workspace_root: &Path) -> NavConfig {
    #[derive(Deserialize, Default)]
    struct OnlyNav {
        #[serde(default)]
        nav: Option<NavConfig>,
    }
    std::fs::read_to_string(workspace_root.join("prism.config.toml"))
        .ok()
        .and_then(|t| toml::from_str::<OnlyNav>(&t).ok())
        .and_then(|o| o.nav)
        .unwrap_or_default()
}

/// `[nav]` of the nearest `prism.config.toml` at or above `dir` (the defaults when there is none).
pub fn configured_near(dir: &Path) -> NavConfig {
    dir.ancestors()
        .find(|d| d.join("prism.config.toml").is_file())
        .map(configured)
        .unwrap_or_default()
}

/// Sets `nav` and `nav_bin` for the prompts that tell agents about `prism nav`: on when the
/// planner flagged the ticket (`prompt_flags` has `nav`, passed as `wanted`) and `[nav] enabled`
/// is not false. Off by default: most tickets do not need it.
pub fn apply_prompt_data(
    workspace_root: &Path,
    data: crate::prompts::Data,
    wanted: bool,
) -> crate::prompts::Data {
    let on = wanted && configured(workspace_root).is_enabled();
    let bin = prism_binary().display().to_string();
    data.flag("nav", on)
        .set("nav_bin", if on { bin } else { String::new() })
}

/// The allowlist prefix of `prism nav` for agents (a rule `<prism> nav`), when it is on.
pub fn allow_prefixes(cfg: &NavConfig) -> Vec<String> {
    if !cfg.is_enabled() {
        return Vec::new();
    }
    let bin = prism_binary().display().to_string();
    vec![
        "prism nav".to_string(),
        format!("{bin} nav"),
        "prism context".to_string(),
        format!("{bin} context"),
    ]
}

/// The `prism` command line program: this executable when it is one, else the one beside it (the
/// desktop app lives next to it), else the first on `PATH`.
pub fn prism_binary() -> PathBuf {
    let suffix = std::env::consts::EXE_SUFFIX;
    if let Ok(exe) = std::env::current_exe() {
        if exe.file_stem().is_some_and(|s| s == "prism") {
            return exe;
        }
        if let Some(sibling) = exe.parent().map(|d| d.join(format!("prism{suffix}"))) {
            if sibling.is_file() {
                return sibling;
            }
        }
    }
    crate::harness::find_executable_in_path_env("prism", std::env::var_os("PATH").as_deref())
        .unwrap_or_else(|| PathBuf::from("prism"))
}

// ---------------------------------------------------------------------------------------------
// Answers
// ---------------------------------------------------------------------------------------------

/// One result line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub path: String,
    pub line: usize,
    pub kind: String,
    pub text: String,
}

impl Item {
    fn new(path: &str, line: usize, kind: &str, text: impl Into<String>) -> Item {
        Item {
            path: path.to_string(),
            line,
            kind: kind.to_string(),
            text: text.into(),
        }
    }

    fn render(&self) -> String {
        match self.kind.as_str() {
            "file" => self.path.clone(),
            "more" => format!("{}  {}", self.path, self.text),
            _ if self.line == 0 => format!("{}  {}  {}", self.path, self.kind, self.text),
            _ => format!("{}:{}  {}  {}", self.path, self.line, self.kind, self.text),
        }
    }
}

/// What a verb found, before the cap.
#[derive(Debug, Clone, Default)]
pub struct Answer {
    /// Where it came from, for the first line.
    pub source: String,
    /// Name-based (callers, callees): the first line says so.
    pub approximate: bool,
    /// An exact provider answered.
    pub exact: bool,
    pub items: Vec<Item>,
    /// Lines after the results (what was left out, what could not be resolved).
    pub notes: Vec<String>,
    /// What PRISM tells the person when nothing was found.
    pub empty_hint: String,
    /// Results the backend itself left out.
    pub backend_more: usize,
}

/// The estimated tokens of `text` (bytes divided by 3.2, pessimistic for code).
pub fn est_tokens(text: &str) -> usize {
    (text.len() as f64 / 3.2).ceil() as usize
}

struct Rendered {
    text: String,
    shown: usize,
    more: usize,
}

fn header(a: &Answer) -> String {
    let mut h = format!("source: {}", a.source);
    if a.exact {
        h.push_str(" (exact)");
    }
    if a.approximate {
        h.push_str(" (approximate: names only, no types or macro expansion)");
    }
    h
}

fn render_text(a: &Answer, budget: usize) -> Rendered {
    let head = header(a);
    let mut out = head.clone();
    let mut used = est_tokens(&head) + 25;
    let mut shown = 0;
    for item in &a.items {
        let line = item.render();
        let t = est_tokens(&line) + 1;
        if used + t > budget && shown > 0 {
            break;
        }
        out.push('\n');
        out.push_str(&line);
        used += t;
        shown += 1;
    }
    let more = a.items.len() - shown + a.backend_more;
    if more > 0 {
        out.push_str(&format!("\n{more} more. Narrow with --path <dir>."));
    }
    for n in &a.notes {
        out.push('\n');
        out.push_str(n);
    }
    out.push('\n');
    Rendered {
        text: out,
        shown,
        more,
    }
}

#[derive(Serialize)]
struct JsonAnswer<'a> {
    source: &'a str,
    approximate: bool,
    exact: bool,
    results: &'a [Item],
    more: usize,
    notes: &'a [String],
    tokens: usize,
}

fn render_json(a: &Answer, budget: usize) -> Rendered {
    let plain = render_text(a, budget);
    let results = &a.items[..plain.shown];
    let mut json = serde_json::to_string(&JsonAnswer {
        source: &a.source,
        approximate: a.approximate,
        exact: a.exact,
        results,
        more: plain.more,
        notes: &a.notes,
        tokens: est_tokens(&plain.text),
    })
    .unwrap_or_default();
    json.push('\n');
    Rendered {
        text: json,
        shown: plain.shown,
        more: plain.more,
    }
}

// ---------------------------------------------------------------------------------------------
// Context
// ---------------------------------------------------------------------------------------------

struct Ctx {
    root: PathBuf,
    workspace: PathBuf,
    tools: Tools,
    cfg: NavConfig,
    scope: Option<String>,
    limit: Option<usize>,
    kind: Option<String>,
    reverse: bool,
    tokens: usize,
    lines: HashMap<String, Vec<String>>,
    backend: String,
    /// The PRISM scope of the ticket asking (`PRISM_SCOPE`): results outside it are counted, not shown.
    pscope: Option<crate::scope::Scope>,
    /// How many results the scope policy left out of this answer.
    outside: std::cell::Cell<usize>,
}

impl Ctx {
    fn line_text(&mut self, path: &str, line: usize) -> String {
        let root = self.root.clone();
        let lines = self.lines.entry(path.to_string()).or_insert_with(|| {
            std::fs::read(root.join(path))
                .map(|b| {
                    String::from_utf8_lossy(&b)
                        .lines()
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default()
        });
        clip(
            lines
                .get(line.wrapping_sub(1))
                .map(|s| s.trim())
                .unwrap_or(""),
        )
    }

    fn in_scope(&self, path: &str) -> bool {
        let in_dir = match &self.scope {
            None => true,
            Some(s) => path == s || path.starts_with(&format!("{}/", s.trim_end_matches('/'))),
        };
        if !in_dir {
            return false;
        }
        match &self.pscope {
            Some(scope) if scope.tier_of(path).is_none() => {
                self.outside.set(self.outside.get() + 1);
                false
            }
            _ => true,
        }
    }

    fn index(&mut self) -> Index {
        let cache = index::cache_dir(&self.workspace, &self.root);
        let idx = index::ensure(&self.root, Some(&cache), &self.tools);
        self.backend = idx.backend.clone();
        idx
    }

    fn index_source(&self, idx: &Index) -> String {
        let name = if idx.backend == "ctags" {
            "universal-ctags index".to_string()
        } else if self.tools.ctags.is_none() {
            "built-in scanner (universal-ctags is not installed)".to_string()
        } else {
            "built-in scanner (ctags failed)".to_string()
        };
        match idx.refresh {
            index::Refresh::Cached => name,
            index::Refresh::Updated(n) => {
                format!("{name}, {n} changed or uncommitted file(s) re-read")
            }
            index::Refresh::Built(n) => format!("{name}, built now from {n} files"),
        }
    }
}

fn clip(s: &str) -> String {
    const MAX: usize = 160;
    if s.len() <= MAX {
        return s.to_string();
    }
    let mut end = MAX;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &s[..end])
}

// ---------------------------------------------------------------------------------------------
// Searching text
// ---------------------------------------------------------------------------------------------

struct Hit {
    path: String,
    line: usize,
    text: String,
}

fn contains_word(line: &str, word: &str) -> bool {
    let is_id = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut from = 0;
    while let Some(i) = line[from..].find(word) {
        let s = from + i;
        let e = s + word.len();
        let before = line[..s].chars().next_back().is_none_or(|c| !is_id(c));
        let after = line[e..].chars().next().is_none_or(|c| !is_id(c));
        if before && after {
            return true;
        }
        from = e.max(s + 1);
        if from >= line.len() {
            break;
        }
    }
    false
}

fn parse_grep(text: &str) -> Vec<Hit> {
    text.lines()
        .filter_map(|l| {
            let mut it = l.splitn(3, ':');
            let path = it.next()?;
            let line = it.next()?.parse::<usize>().ok()?;
            let text = it.next().unwrap_or("");
            Some(Hit {
                path: path.trim_start_matches("./").replace('\\', "/"),
                line,
                text: text.to_string(),
            })
        })
        .collect()
}

/// Whole-word fixed-string search over the checkout: ripgrep, else `git grep`, else a plain read of
/// every file. Returns the hits (sorted) and the name of what was used.
fn search_word(ctx: &Ctx, word: &str) -> (Vec<Hit>, &'static str) {
    let per_file = "40";
    let mut hits = Vec::new();
    let mut used = "built-in search";
    if let Some(rg) = &ctx.tools.rg {
        let mut cmd = command(rg);
        cmd.current_dir(&ctx.root).args([
            "-n",
            "--no-heading",
            "--with-filename",
            "--color",
            "never",
            "-w",
            "-F",
            "--max-columns",
            "300",
            "--max-count",
            per_file,
            "-g",
            "!.prism/",
            "-e",
            word,
        ]);
        if let Ok(out) = run_command_isolated(&mut cmd, Some(Duration::from_secs(120)), None) {
            // Exit 1 = no match.
            if out.success() || out.exit_code() == Some(1) {
                hits = parse_grep(&out.stdout);
                used = "ripgrep";
            }
        }
    }
    if used == "built-in search" && index::git(&ctx.root, &["rev-parse", "--git-dir"]).is_some() {
        let mut cmd = command("git");
        cmd.arg("-C").arg(&ctx.root).args([
            "grep",
            "-n",
            "-I",
            "-w",
            "-F",
            "--no-color",
            "--untracked",
            "--max-count",
            per_file,
            "-e",
            word,
            "--",
            ".",
            ":(exclude).prism",
        ]);
        if let Ok(out) = run_command_isolated(&mut cmd, Some(Duration::from_secs(120)), None) {
            if out.success() || out.exit_code() == Some(1) {
                hits = parse_grep(&out.stdout);
                used = "git grep (ripgrep is not installed)";
            }
        }
    }
    if used == "built-in search" {
        for rel in index::list_files(&ctx.root) {
            let Ok(bytes) = std::fs::read(ctx.root.join(&rel)) else {
                continue;
            };
            if bytes.iter().take(4096).any(|b| *b == 0) || bytes.len() > 4 * 1024 * 1024 {
                continue;
            }
            let text = String::from_utf8_lossy(&bytes);
            let mut n = 0;
            for (i, l) in text.lines().enumerate() {
                if contains_word(l, word) {
                    hits.push(Hit {
                        path: rel.clone(),
                        line: i + 1,
                        text: l.to_string(),
                    });
                    n += 1;
                    if n >= 40 {
                        break;
                    }
                }
            }
        }
        used = "built-in search (neither ripgrep nor git is available)";
    }
    hits.retain(|h| ctx.in_scope(&h.path) && !h.path.starts_with(".prism/"));
    hits.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
    hits.dedup_by(|a, b| a.path == b.path && a.line == b.line);
    (hits, used)
}

// ---------------------------------------------------------------------------------------------
// Verbs
// ---------------------------------------------------------------------------------------------

fn kind_rank(kind: &str) -> u8 {
    match kind {
        "fn" => 0,
        "type" => 1,
        "macro" => 2,
        "module" => 3,
        "var" => 4,
        _ => 5,
    }
}

fn rows_to_items(ctx: &mut Ctx, mut rows: Vec<Row>) -> Vec<Item> {
    rows.retain(|r| ctx.in_scope(&r.path));
    rows.sort_by(|a, b| {
        (kind_rank(&a.kind), &a.path, a.line).cmp(&(kind_rank(&b.kind), &b.path, b.line))
    });
    rows.iter()
        .map(|r| {
            let text = ctx.line_text(&r.path, r.line);
            let text = if text.is_empty() {
                r.name.clone()
            } else {
                text
            };
            Item::new(&r.path, r.line, &r.kind, text)
        })
        .collect()
}

/// Definitions found by looking at the lines that mention `name` (when the index has no entry).
fn definitions_by_search(ctx: &mut Ctx, name: &str) -> (Vec<Item>, &'static str) {
    let (hits, used) = search_word(ctx, name);
    let mut items = Vec::new();
    for h in hits {
        let Some(lang) = scan::lang_of(&h.path) else {
            continue;
        };
        if let Some(sym) = scan::scan_text(lang, &h.text)
            .into_iter()
            .find(|s| s.name == name)
        {
            items.push(Item::new(&h.path, h.line, sym.kind, clip(h.text.trim())));
        }
    }
    (items, used)
}

fn verb_def(ctx: &mut Ctx, name: &str, any_kind: bool) -> Answer {
    let idx = ctx.index();
    let mut rows = idx.lookup(name);
    if !any_kind && rows.iter().any(|r| r.kind != "member") {
        rows.retain(|r| r.kind != "member");
    }
    let mut ans = Answer {
        source: ctx.index_source(&idx),
        empty_hint: format!(
            "No definition of `{name}` found. Try `nav refs {name}` or `nav symbols {name}`."
        ),
        ..Answer::default()
    };
    ans.items = rows_to_items(ctx, rows);
    if ans.items.is_empty() && any_kind {
        // Partial names.
        let rows = idx.search(name, 400);
        let mut sorted = rows;
        sorted.sort_by(|a, b| {
            (
                (a.name != name),
                a.name.len(),
                kind_rank(&a.kind),
                &a.path,
                a.line,
            )
                .cmp(&(
                    (b.name != name),
                    b.name.len(),
                    kind_rank(&b.kind),
                    &b.path,
                    b.line,
                ))
        });
        let items = rows_to_items_keep_order(ctx, sorted);
        if !items.is_empty() {
            ans.source
                .push_str("; no exact name, showing names that contain it");
            ans.items = items;
        }
    }
    if ans.items.is_empty() {
        let (items, used) = definitions_by_search(ctx, name);
        if !items.is_empty() {
            ans.source = format!("{used}, definition-looking lines (the index has no entry)");
            ans.items = items;
        }
    }
    ans
}

fn rows_to_items_keep_order(ctx: &mut Ctx, rows: Vec<Row>) -> Vec<Item> {
    rows.iter()
        .filter(|r| ctx.in_scope(&r.path) && (r.kind != "member"))
        .map(|r| (r.path.clone(), r.line, r.kind.clone(), r.name.clone()))
        .collect::<Vec<_>>()
        .into_iter()
        .map(|(p, l, k, n)| {
            let text = ctx.line_text(&p, l);
            Item::new(&p, l, &k, if text.is_empty() { n } else { text })
        })
        .collect()
}

fn verb_symbols(ctx: &mut Ctx, text: &str) -> Answer {
    let idx = ctx.index();
    let mut rows = idx.search(text, 20000);
    if let Some(kind) = ctx.kind.clone() {
        let wanted = match kind.as_str() {
            "function" | "func" => "fn",
            other => other,
        };
        rows.retain(|r| r.kind == wanted);
    } else {
        rows.retain(|r| r.kind != "member");
    }
    let lower = text.to_lowercase();
    rows.sort_by(|a, b| {
        let rank = |r: &Row| {
            let n = r.name.to_lowercase();
            if r.name == text {
                0
            } else if n == lower {
                1
            } else if n.starts_with(&lower) {
                2
            } else {
                3
            }
        };
        (rank(a), kind_rank(&a.kind), &a.name, &a.path, a.line).cmp(&(
            rank(b),
            kind_rank(&b.kind),
            &b.name,
            &b.path,
            b.line,
        ))
    });
    let items = rows_to_items_keep_order(ctx, rows);
    Answer {
        source: ctx.index_source(&idx),
        items,
        empty_hint: format!("No symbol name contains `{text}`."),
        ..Answer::default()
    }
}

fn verb_refs(ctx: &mut Ctx, name: &str) -> Answer {
    let (hits, used) = search_word(ctx, name);
    let mut by_file: BTreeMap<String, Vec<Hit>> = BTreeMap::new();
    for h in hits {
        by_file.entry(h.path.clone()).or_default().push(h);
    }
    let mut items = Vec::new();
    let files = by_file.len();
    let total: usize = by_file.values().map(Vec::len).sum();
    for (path, hs) in &by_file {
        for h in hs.iter().take(REFS_PER_FILE) {
            items.push(Item::new(path, h.line, "ref", clip(h.text.trim())));
        }
        if hs.len() > REFS_PER_FILE {
            items.push(Item::new(
                path,
                0,
                "more",
                format!("+{} more in this file", hs.len() - REFS_PER_FILE),
            ));
        }
    }
    Answer {
        source: format!("{used}, whole word `{name}` ({total} lines in {files} files)"),
        items,
        empty_hint: format!("No use of `{name}` found."),
        ..Answer::default()
    }
}

/// The functions of `path` with the built-in scanner or ctags on that one file.
fn file_rows(ctx: &Ctx, path: &str) -> Vec<Row> {
    if let Some(ctags) = &ctx.tools.ctags {
        let mut cmd = command(ctags);
        cmd.current_dir(&ctx.root).args([
            "--fields=+nKSe",
            "--excmd=number",
            "--sort=no",
            "-f",
            "-",
            path,
        ]);
        if let Some(rows) = run_command_isolated(&mut cmd, Some(Duration::from_secs(30)), None)
            .ok()
            .filter(|o| o.success())
            .map(|o| index::parse_ctags(&o.stdout))
        {
            return rows;
        }
    }
    index::scan_file(&ctx.root, path)
}

fn enclosing_fn(rows: &[Row], line: usize) -> Option<&Row> {
    rows.iter()
        .filter(|r| r.kind == "fn" && r.line <= line && (r.end == 0 || line <= r.end))
        .max_by_key(|r| r.line)
}

fn verb_callers(ctx: &mut Ctx, name: &str) -> Answer {
    let idx = ctx.index();
    let defs: BTreeSet<(String, usize)> = idx
        .lookup(name)
        .into_iter()
        .map(|r| (r.path, r.line))
        .collect();
    let (hits, used) = search_word(ctx, name);
    let mut file_cache: HashMap<String, Vec<Row>> = HashMap::new();
    let mut grouped: BTreeMap<(String, String), (usize, usize, String)> = BTreeMap::new();
    for h in hits {
        if !scan::is_code_file(&h.path) || defs.contains(&(h.path.clone(), h.line)) {
            continue;
        }
        if !scan::is_call_of(&h.text, name) {
            continue;
        }
        let rows = file_cache
            .entry(h.path.clone())
            .or_insert_with(|| file_rows(ctx, &h.path));
        let caller = enclosing_fn(rows, h.line)
            .map(|r| r.name.clone())
            .unwrap_or_else(|| "(top level)".into());
        let e = grouped
            .entry((h.path.clone(), caller))
            .or_insert((h.line, 0, clip(h.text.trim())));
        e.1 += 1;
    }
    let items = grouped
        .into_iter()
        .map(|((path, caller), (line, n, text))| {
            let times = if n > 1 {
                format!(" ({n} calls)")
            } else {
                String::new()
            };
            Item::new(&path, line, "call", format!("in {caller}{times}: {text}"))
        })
        .collect();
    let mut ans = Answer {
        source: format!("{} + {used} call sites", ctx.index_source(&idx)),
        approximate: true,
        items,
        empty_hint: format!("No call of `{name}(` found."),
        ..Answer::default()
    };
    ans.items
        .sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
    ans
}

fn verb_callees(ctx: &mut Ctx, name: &str) -> Answer {
    let idx = ctx.index();
    let mut defs: Vec<Row> = idx
        .lookup(name)
        .into_iter()
        .filter(|r| r.kind == "fn")
        .collect();
    defs.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
    defs.truncate(3);
    let mut called: Vec<String> = Vec::new();
    for def in &defs {
        let rows = file_rows(ctx, &def.path);
        let next = rows
            .iter()
            .filter(|r| matches!(r.kind.as_str(), "fn" | "type") && r.line > def.line)
            .map(|r| r.line - 1)
            .min();
        let start = def.line;
        let mut end = if def.end >= start {
            def.end
        } else {
            next.unwrap_or(start + 400)
        };
        end = end.min(start + 600);
        let Some(lang) = scan::lang_of(&def.path) else {
            continue;
        };
        let _ = ctx.line_text(&def.path, start);
        let lines = ctx.lines.get(&def.path).cloned().unwrap_or_default();
        for (i, l) in lines
            .iter()
            .enumerate()
            .skip(start - 1)
            .take(end + 1 - start)
        {
            for c in scan::call_names(lang, l) {
                let first_line_self = i + 1 == start && c == name;
                if !first_line_self && c != name && !called.contains(&c) {
                    called.push(c);
                }
            }
        }
    }
    called.truncate(120);
    let mut items = Vec::new();
    let mut unresolved = 0;
    for c in &called {
        let rows: Vec<Row> = idx
            .lookup(c)
            .into_iter()
            .filter(|r| r.kind == "fn" || r.kind == "macro")
            .collect();
        if rows.is_empty() {
            unresolved += 1;
            continue;
        }
        let mut rows = rows;
        rows.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
        for r in rows.into_iter().take(2) {
            if ctx.in_scope(&r.path) {
                let text = ctx.line_text(&r.path, r.line);
                items.push(Item::new(
                    &r.path,
                    r.line,
                    &r.kind,
                    if text.is_empty() { c.clone() } else { text },
                ));
            }
        }
    }
    items.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
    let mut notes = Vec::new();
    if unresolved > 0 {
        notes.push(format!("{unresolved} other called name(s) have no definition in this checkout (libraries, builtins, macros)."));
    }
    Answer {
        source: format!("{} + call scan of the body", ctx.index_source(&idx)),
        approximate: true,
        items,
        notes,
        empty_hint: if defs.is_empty() {
            format!("No function `{name}` found. Try `nav symbols {name}`.")
        } else {
            format!("`{name}` calls nothing that is defined in this checkout.")
        },
        ..Answer::default()
    }
}

fn verb_outline(ctx: &mut Ctx, path: &str) -> Result<Answer, String> {
    let rel = path
        .trim_start_matches("./")
        .trim_end_matches('/')
        .replace('\\', "/");
    let full = ctx.root.join(&rel);
    if full.is_file() {
        let mut rows = file_rows(ctx, &rel);
        rows.retain(|r| r.kind != "member");
        rows.sort_by(|a, b| (a.line, &a.name).cmp(&(b.line, &b.name)));
        let items = rows_to_items_keep_order(ctx, rows);
        let backend = if ctx.tools.ctags.is_some() {
            "universal-ctags"
        } else {
            "built-in scanner (universal-ctags is not installed)"
        };
        return Ok(Answer {
            source: format!("{backend}, read now"),
            items,
            empty_hint: format!("No definitions found in `{rel}` (unknown language or empty)."),
            ..Answer::default()
        });
    }
    if full.is_dir() {
        let idx = ctx.index();
        let mut rows = idx.under(&rel, 50000);
        rows.retain(|r| r.kind != "member" && r.kind != "var");
        rows.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
        let items = rows_to_items_keep_order(ctx, rows);
        return Ok(Answer {
            source: ctx.index_source(&idx),
            items,
            empty_hint: format!("No definitions found under `{rel}`."),
            ..Answer::default()
        });
    }
    Err(format!("no such file or folder: {rel}"))
}

fn include_items(ctx: &mut Ctx, rel: &str) -> Vec<Item> {
    let mut items = Vec::new();
    let _ = ctx.line_text(rel, 1);
    let lines = ctx.lines.get(rel).cloned().unwrap_or_default();
    let dir = Path::new(rel)
        .parent()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();
    for (i, l) in lines.iter().enumerate() {
        if let Some(target) = scan::include_target(rel, l) {
            let mut text = target.clone();
            if let Some(quoted) = target.strip_prefix('"').and_then(|t| t.strip_suffix('"')) {
                let joined = if dir.is_empty() {
                    quoted.to_string()
                } else {
                    format!("{dir}/{quoted}")
                };
                if ctx.root.join(&joined).is_file() {
                    text = format!("{target} -> {joined}");
                }
            }
            items.push(Item::new(rel, i + 1, "include", text));
        }
    }
    items
}

fn verb_includes(ctx: &mut Ctx, path: &str) -> Result<Answer, String> {
    let rel = path.trim_start_matches("./").replace('\\', "/");
    if !ctx.root.join(&rel).is_file() {
        return Err(format!("no such file: {rel}"));
    }
    if !ctx.reverse {
        let items = include_items(ctx, &rel);
        return Ok(Answer {
            source: "built-in scanner, read now".into(),
            items,
            empty_hint: format!("`{rel}` includes or imports nothing (or its language is not one of C, C++, C#, Python, Rust, TypeScript, JavaScript)."),
            ..Answer::default()
        });
    }
    let file = Path::new(&rel);
    let stem = file
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let base = file
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let needle = if matches!(
        file.extension().and_then(|e| e.to_str()),
        Some("h" | "hpp" | "hh" | "hxx")
    ) {
        base.clone()
    } else {
        stem.clone()
    };
    let (hits, used) = search_word(ctx, if needle.contains('.') { &stem } else { &needle });
    let mut items = Vec::new();
    for h in hits {
        if h.path == rel {
            continue;
        }
        if let Some(target) = scan::include_target(&h.path, &h.text) {
            let t = target.trim_matches(|c| c == '"' || c == '<' || c == '>');
            let last = t.rsplit(['/', '.', ':']).next().unwrap_or(t);
            let full_match = t.ends_with(&base) || t.contains(&stem);
            if last == stem
                || full_match
                    && (t
                        .rsplit(['/', ':'])
                        .next()
                        .unwrap_or(t)
                        .trim_end_matches(".h")
                        == stem
                        || t.ends_with(&base))
            {
                items.push(Item::new(&h.path, h.line, "include", target));
            }
        }
    }
    Ok(Answer {
        source: format!("{used}, include-looking lines that name `{stem}`"),
        approximate: true,
        items,
        empty_hint: format!("Nothing includes or imports `{rel}`."),
        ..Answer::default()
    })
}

/// Glob over `/`-separated paths: `*` and `?` stay inside a name, `**` crosses folders.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    fn go(p: &[char], t: &[char]) -> bool {
        match p.first() {
            None => t.is_empty(),
            Some('*') if p.get(1) == Some(&'*') => {
                let rest = if p.get(2) == Some(&'/') {
                    &p[3..]
                } else {
                    &p[2..]
                };
                (0..=t.len()).any(|i| go(rest, &t[i..]))
            }
            Some('*') => (0..=t.len())
                .take_while(|i| *i == 0 || t[i - 1] != '/')
                .any(|i| go(&p[1..], &t[i..])),
            Some('?') => !t.is_empty() && t[0] != '/' && go(&p[1..], &t[1..]),
            Some(c) => !t.is_empty() && t[0] == *c && go(&p[1..], &t[1..]),
        }
    }
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    go(&p, &t)
}

fn verb_files(ctx: &mut Ctx, pattern: &str) -> Answer {
    let pat = pattern.trim_start_matches("./");
    let anywhere = !pat.contains('/');
    let mut items: Vec<Item> = index::list_files(&ctx.root)
        .into_iter()
        .filter(|p| ctx.in_scope(p))
        .filter(|p| {
            if anywhere {
                glob_match(pat, p.rsplit('/').next().unwrap_or(p))
            } else {
                glob_match(pat, p)
            }
        })
        .map(|p| Item::new(&p, 0, "file", ""))
        .collect();
    items.sort_by(|a, b| a.path.cmp(&b.path));
    Answer {
        source: "git ls-files".into(),
        items,
        empty_hint: format!("No file matches `{pattern}`."),
        ..Answer::default()
    }
}

/// `nav map [dir] [--depth n]`: the folders of the repository from Git's tree (so it works in a
/// sparse folder, where only part is on disk), with file counts, `depth` levels down (default 1).
fn verb_map(ctx: &mut Ctx, dir: &str, depth: usize) -> Result<Answer, String> {
    let dir = crate::scope::normalize_path(dir);
    let mut items = Vec::new();
    let mut files_here = 0usize;
    let mut stack = vec![(dir.clone(), 1usize)];
    while let Some((cur, level)) = stack.pop() {
        let children = crate::gitread::head_tree_children(&ctx.root, &cur)?;
        let mut subdirs = Vec::new();
        for c in children {
            let path = if cur.is_empty() {
                c.name.clone()
            } else {
                format!("{cur}/{}", c.name)
            };
            if !c.is_dir {
                if cur == dir && ctx.in_scope(&path) {
                    files_here += 1;
                }
                continue;
            }
            // A folder is shown when the scope holds it or anything below it.
            let inside = ctx.pscope.as_ref().is_none_or(|s| {
                s.change.iter().chain(&s.read).chain(&s.build).any(|e| {
                    e == &path
                        || e.starts_with(&format!("{path}/"))
                        || path.starts_with(&format!("{e}/"))
                })
            });
            if !inside {
                ctx.outside.set(ctx.outside.get() + 1);
                continue;
            }
            items.push(Item::new(
                &format!("{path}/"),
                0,
                "dir",
                format!("{} files", c.files),
            ));
            if level < depth {
                subdirs.push(path);
            }
        }
        for sub in subdirs.into_iter().rev() {
            stack.push((sub, level + 1));
        }
    }
    items.sort_by(|a, b| a.path.cmp(&b.path));
    let here = if dir.is_empty() { "." } else { dir.as_str() };
    let mut notes = Vec::new();
    if files_here > 0 {
        notes.push(format!("{files_here} file(s) directly in {here}."));
    }
    Ok(Answer {
        source: "git tree (HEAD)".into(),
        items,
        notes,
        empty_hint: format!("No folders below `{here}`. `nav files '<glob>'` lists files."),
        ..Answer::default()
    })
}

// ---------------------------------------------------------------------------------------------
// The provider hook
// ---------------------------------------------------------------------------------------------

#[derive(Deserialize)]
struct ProviderItem {
    path: String,
    #[serde(default)]
    line: Option<usize>,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    text: Option<String>,
}

/// The one JSON shape a navigation provider prints on stdout.
#[derive(Deserialize)]
struct ProviderReply {
    #[serde(default)]
    provider: Option<String>,
    #[serde(default)]
    exact: Option<bool>,
    results: Vec<ProviderItem>,
    #[serde(default)]
    more: Option<usize>,
}

/// Splits a command template into words; `"..."` and `'...'` group words.
pub fn split_words(template: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut started = false;
    for c in template.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => cur.push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                started = true;
            }
            None if c.is_whitespace() => {
                if started || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                    started = false;
                }
            }
            None => cur.push(c),
        }
    }
    if started || !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// The words to run for `template`: `{verb}`, `{name}`, `{root}`, `{commit}` and `{path}` are
/// replaced; a template that never names `{verb}` gets `nav <verb> <name> --root <root> --commit
/// <sha> [--path <dir>] --json` appended.
pub fn provider_words(
    template: &str,
    verb: &str,
    name: &str,
    root: &str,
    commit: &str,
    path: Option<&str>,
) -> Vec<String> {
    let mut words = split_words(template);
    let names_verb = words.iter().any(|w| w.contains("{verb}"));
    for w in &mut words {
        *w = w
            .replace("{verb}", verb)
            .replace("{name}", name)
            .replace("{root}", root)
            .replace("{commit}", commit)
            .replace("{path}", path.unwrap_or(""));
    }
    if !names_verb {
        words.extend(["nav", verb, name, "--root", root, "--commit", commit].map(String::from));
        if let Some(p) = path {
            words.extend(["--path".to_string(), p.to_string()]);
        }
        words.push("--json".to_string());
    }
    words
}

/// Asks the configured provider. `Ok(None)`: none configured. `Err`: it could not answer (the
/// reason goes on the first line of the built-in answer).
fn ask_provider(ctx: &Ctx, verb: &str, name: &str) -> Result<Option<Answer>, String> {
    let Some(template) = ctx.cfg.provider_template() else {
        return Ok(None);
    };
    let commit = git(&ctx.root, &["rev-parse", "HEAD"])
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let words = provider_words(
        template,
        verb,
        name,
        &ctx.root.to_string_lossy(),
        &commit,
        ctx.scope.as_deref(),
    );
    let Some((program, args)) = words.split_first() else {
        return Ok(None);
    };
    let mut cmd = command(program);
    cmd.args(args).current_dir(&ctx.root);
    let out = run_command_isolated(&mut cmd, Some(PROVIDER_TIMEOUT), None)
        .map_err(|e| format!("could not start `{program}`: {e}"))?;
    if out.timed_out {
        return Err(format!(
            "`{program}` did not answer in {} s",
            PROVIDER_TIMEOUT.as_secs()
        ));
    }
    if out.exit_code() == Some(3) {
        return Err(format!("`{program}` cannot answer `{verb}`"));
    }
    if !out.success() {
        return Err(format!(
            "`{program}` failed (exit {})",
            out.exit_code().map_or("?".into(), |c| c.to_string())
        ));
    }
    let reply: ProviderReply = serde_json::from_str(out.stdout.trim())
        .map_err(|e| format!("`{program}` printed invalid JSON ({e})"))?;
    let mut items: Vec<Item> = reply
        .results
        .into_iter()
        .filter(|r| ctx.in_scope(&r.path))
        .map(|r| Item {
            path: r.path,
            line: r.line.unwrap_or(0),
            kind: r.kind.unwrap_or_else(|| "ref".into()),
            text: r.text.unwrap_or_default(),
        })
        .collect();
    items.sort_by(|a, b| (&a.path, a.line, &a.kind).cmp(&(&b.path, b.line, &b.kind)));
    Ok(Some(Answer {
        source: format!(
            "provider {}",
            reply.provider.unwrap_or_else(|| program.clone())
        ),
        exact: reply.exact.unwrap_or(false),
        items,
        backend_more: reply.more.unwrap_or(0),
        empty_hint: format!("The provider found nothing for `{name}`."),
        ..Answer::default()
    }))
}

// ---------------------------------------------------------------------------------------------
// The command
// ---------------------------------------------------------------------------------------------

/// What `prism nav` prints and its exit code: 0 found, 1 nothing found, 2 usage or setup problem,
/// 3 the verb needs a navigation provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub text: String,
    pub code: i32,
}

const USAGE: &str = "usage: prism nav <verb> ...
  symbol <name>                      where it is defined (any kind), with a search fallback
  def <name>                         where a function, type, macro or module is defined
  refs <name> [--path <dir>] [--limit n]   where a name is used (whole word, grouped by file)
  callers <fn> [--path <dir>]        which functions call it (approximate)
  callees <fn>                       what it calls (approximate)
  outline <file|dir>                 what is in a file or folder
  symbols <text> [--kind fn|type|macro|module]   search definition names
  includes <file> [--reverse]        what a file includes or imports, or who includes it
  files <glob>                       files of the checkout matching a glob
  hierarchy <name>                   needs a navigation provider ([nav] provider)
Options: --json (for tools), --path <dir>, --limit n, --root <dir>, --workspace <dir>, --tokens n";

fn usage(msg: &str) -> Outcome {
    Outcome {
        text: format!("{msg}\n{USAGE}\n"),
        code: 2,
    }
}

/// `prism nav ...` (the arguments after `nav`), run from `cwd` (the ticket's worktree).
pub fn run(args: &[&str], cwd: &Path) -> Outcome {
    run_with(args, cwd, Tools::detect(&configured_near(cwd)))
}

/// [`run`] with the programs given (tests).
pub fn run_with(args: &[&str], cwd: &Path, tools: Tools) -> Outcome {
    let started = Instant::now();
    let mut json = false;
    let mut scope = None;
    let mut limit = None;
    let mut kind = None;
    let mut reverse = false;
    let mut tokens = None;
    let mut depth = None;
    let mut scope_arg: Option<String> = None;
    let mut root_arg: Option<PathBuf> = None;
    let mut workspace_arg: Option<PathBuf> = None;
    let mut positional: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = args[i];
        let value = |i: &mut usize| -> Option<&str> {
            *i += 1;
            args.get(*i).copied()
        };
        match a {
            "--json" => json = true,
            "--reverse" => reverse = true,
            "--path" => {
                scope = value(&mut i).map(|s| {
                    s.trim_start_matches("./")
                        .trim_end_matches('/')
                        .replace('\\', "/")
                })
            }
            "--limit" => limit = value(&mut i).and_then(|s| s.parse::<usize>().ok()),
            "--kind" => kind = value(&mut i).map(str::to_string),
            "--scope" => scope_arg = value(&mut i).map(str::to_string),
            "--depth" => depth = value(&mut i).and_then(|s| s.parse::<usize>().ok()),
            "--tokens" => tokens = value(&mut i).and_then(|s| s.parse::<usize>().ok()),
            "--root" => root_arg = value(&mut i).map(|p| cwd.join(p)),
            "--workspace" => workspace_arg = value(&mut i).map(|p| cwd.join(p)),
            _ if a.starts_with("--") => return usage(&format!("unknown option {a}")),
            _ => positional.push(a),
        }
        i += 1;
    }
    let Some((verb, rest)) = positional.split_first() else {
        return usage("missing verb");
    };
    let arg = rest.join(" ");
    let known = [
        "symbol",
        "symbols",
        "def",
        "refs",
        "callers",
        "callees",
        "outline",
        "includes",
        "files",
        "map",
        "hierarchy",
    ];
    if !known.contains(verb) {
        return usage(&format!("unknown verb `{verb}`"));
    }
    if arg.trim().is_empty() && *verb != "map" {
        return usage(&format!("`nav {verb}` needs an argument"));
    }

    let start_dir = root_arg.unwrap_or_else(|| cwd.to_path_buf());
    let toplevel = git(&start_dir, &["rev-parse", "--show-toplevel"])
        .map(|s| PathBuf::from(s.trim()))
        .filter(|p| p.is_dir())
        .unwrap_or_else(|| start_dir.clone());
    let workspace = workspace_arg
        .or_else(|| {
            std::env::var_os("PRISM_WORKSPACE_ROOT")
                .map(PathBuf::from)
                .filter(|p| p.is_dir())
        })
        .unwrap_or_else(|| toplevel.clone());
    let cfg = configured(&workspace);
    if !cfg.is_enabled() {
        return Outcome {
            text: "Code navigation is turned off for this project ([nav] enabled = false). Use grep and read the files.\n".into(),
            code: 2,
        };
    }
    let budget = tokens
        .or(cfg.answer_tokens)
        .unwrap_or(DEFAULT_ANSWER_TOKENS)
        .max(100);
    let pscope = scope_arg
        .or_else(|| std::env::var("PRISM_SCOPE").ok())
        .filter(|id| !id.trim().is_empty())
        .and_then(|id| crate::scope::load(&workspace, &id).ok());
    let mut ctx = Ctx {
        root: toplevel,
        workspace,
        tools,
        cfg,
        scope,
        limit,
        kind,
        reverse,
        tokens: budget,
        lines: HashMap::new(),
        backend: String::new(),
        pscope,
        outside: std::cell::Cell::new(0),
    };

    let mut fallback_note = None;
    let mut answer: Option<Answer> = None;
    if *verb != "files" && *verb != "map" {
        match ask_provider(&ctx, verb, &arg) {
            Ok(a) => answer = a,
            Err(reason) => fallback_note = Some(reason),
        }
    }
    if answer.is_none() {
        let built = match *verb {
            "symbol" => Ok(verb_def(&mut ctx, &arg, true)),
            "def" => Ok(verb_def(&mut ctx, &arg, false)),
            "symbols" => Ok(verb_symbols(&mut ctx, &arg)),
            "refs" => Ok(verb_refs(&mut ctx, &arg)),
            "callers" => Ok(verb_callers(&mut ctx, &arg)),
            "callees" => Ok(verb_callees(&mut ctx, &arg)),
            "outline" => verb_outline(&mut ctx, &arg),
            "includes" => verb_includes(&mut ctx, &arg),
            "files" => Ok(verb_files(&mut ctx, &arg)),
            "map" => verb_map(&mut ctx, &arg, depth.unwrap_or(1).clamp(1, 6)),
            _ => {
                let reason = fallback_note.take().unwrap_or_else(|| {
                    "no navigation provider is configured ([nav] provider)".into()
                });
                let text = format!("`nav {verb}` needs a navigation provider: {reason}.\n");
                log_call(&ctx, verb, &arg, "none", 0, est_tokens(&text), started, 3);
                return Outcome { text, code: 3 };
            }
        };
        match built {
            Ok(a) => answer = Some(a),
            Err(msg) => {
                let text = format!("{msg}\n");
                log_call(&ctx, verb, &arg, "error", 0, est_tokens(&text), started, 2);
                return Outcome { text, code: 2 };
            }
        }
    }
    let mut answer = answer.unwrap_or_default();
    if ctx.outside.get() > 0 {
        answer.notes.push(crate::prompts::phrase(
            &ctx.workspace,
            "board/records",
            "nav_outside_scope",
            &[("count", ctx.outside.get().to_string())],
        ));
    }
    if let Some(reason) = fallback_note {
        answer.source = format!(
            "{} (provider unavailable: {reason}; using the built-in answer)",
            answer.source
        );
    }
    if let Some(n) = ctx.limit {
        if answer.items.len() > n {
            answer.items.truncate(n);
        }
    }
    let count = answer.items.len();
    let backend = if ctx.cfg.provider_template().is_some() && answer.exact {
        "provider".to_string()
    } else {
        answer
            .source
            .split([',', ';', '(', '+'])
            .next()
            .unwrap_or("")
            .trim()
            .to_string()
    };
    if count == 0 {
        let text = if json {
            let mut t = serde_json::to_string(&JsonAnswer {
                source: &answer.source,
                approximate: answer.approximate,
                exact: answer.exact,
                results: &[],
                more: 0,
                notes: &answer.notes,
                tokens: 0,
            })
            .unwrap_or_default();
            t.push('\n');
            t
        } else {
            format!("{}\n{}\n", header(&answer), answer.empty_hint)
        };
        log_call(&ctx, verb, &arg, &backend, 0, est_tokens(&text), started, 1);
        return Outcome { text, code: 1 };
    }
    let rendered = if json {
        render_json(&answer, ctx.tokens)
    } else {
        render_text(&answer, ctx.tokens)
    };
    log_call(
        &ctx,
        verb,
        &arg,
        &backend,
        rendered.shown,
        est_tokens(&rendered.text),
        started,
        0,
    );
    Outcome {
        text: rendered.text,
        code: 0,
    }
}

/// One line per call in `.prism/state/nav-log.jsonl`: who asked, what, which backend, how much
/// came back and how long it took.
#[allow(clippy::too_many_arguments)]
fn log_call(
    ctx: &Ctx,
    verb: &str,
    arg: &str,
    backend: &str,
    results: usize,
    tokens: usize,
    started: Instant,
    exit: i32,
) {
    log_event(
        &ctx.workspace,
        verb,
        arg,
        backend,
        results,
        tokens,
        started,
        exit,
    );
}

/// [`log_call`] without a context (`prism context`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn log_event(
    workspace: &Path,
    verb: &str,
    arg: &str,
    backend: &str,
    results: usize,
    tokens: usize,
    started: Instant,
    exit: i32,
) {
    use std::io::Write;
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let record = serde_json::json!({
        "ts": ts,
        "ticket": std::env::var("PRISM_TICKET_ID").unwrap_or_default(),
        "step": std::env::var("PRISM_STATE_ID").unwrap_or_default(),
        "command": verb,
        "arg": arg,
        "backend": backend,
        "results": results,
        "tokens": tokens,
        "ms": started.elapsed().as_millis() as u64,
        "exit": exit,
    });
    let dir = workspace.join(".prism").join("state");
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("nav-log.jsonl"))
    {
        let _ = writeln!(f, "{record}");
    }
}

/// `prism nav` as `run_cli` sees it: the text, with the exit code kept for `main`.
pub fn cli(args: &[&str], cwd: &Path) -> Outcome {
    run(args, cwd)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globs() {
        assert!(glob_match("*.rs", "main.rs"));
        assert!(!glob_match("*.rs", "src/main.rs"));
        assert!(glob_match("src/**/*.rs", "src/a/b/main.rs"));
        assert!(glob_match("src/**/*.rs", "src/main.rs"));
        assert!(glob_match("src/?.c", "src/a.c"));
        assert!(!glob_match("src/*.c", "src/a/b.c"));
    }

    #[test]
    fn provider_words_fill_placeholders_or_append_the_default_shape() {
        let w = provider_words("my-nav --stdio", "def", "foo", "/r", "abc", Some("src"));
        assert_eq!(
            w,
            [
                "my-nav", "--stdio", "nav", "def", "foo", "--root", "/r", "--commit", "abc",
                "--path", "src", "--json"
            ]
        );
        let w = provider_words(
            "\"/opt/my nav\" {verb} {name} --at {root}",
            "refs",
            "x",
            "/r",
            "abc",
            None,
        );
        assert_eq!(w, ["/opt/my nav", "refs", "x", "--at", "/r"]);
    }

    #[test]
    fn answers_are_capped_and_say_how_much_was_left_out() {
        let items: Vec<Item> = (1..=200)
            .map(|i| {
                Item::new(
                    "a.c",
                    i,
                    "fn",
                    format!("int function_number_{i}(int a, int b)"),
                )
            })
            .collect();
        let a = Answer {
            source: "test".into(),
            items,
            ..Answer::default()
        };
        let r = render_text(&a, 300);
        assert!(r.shown > 3 && r.shown < 200);
        assert!(r.text.starts_with("source: test\n"));
        assert!(r.text.contains(&format!(
            "{} more. Narrow with --path <dir>.",
            200 - r.shown
        )));
        assert!(est_tokens(&r.text) <= 300);
        let again = render_text(&a, 300);
        assert_eq!(r.text, again.text);
    }
}
