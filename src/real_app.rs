//! Deterministic checks that the product under test is the real one.
//!
//! - [`lint_e2e_files`]: scans the project's end-to-end test files for text patterns that mean a
//!   fake of the app is driven (a stand-in for the native backend, mocked IPC). PRISM runs it
//!   itself at the merge gate, so no agent can talk its way past it.
//! - [`check_screenshot`]: decides whether the screenshot of the launched real app is a picture
//!   of something (not an empty, uniform window). Reads PNG (own inflate, no crates) and PPM.
//!
//! Patterns, globs and the smoke command are configuration and plan data; nothing here is worded
//! for an agent.

#![allow(unknown_lints, clippy::chunks_exact_to_as_chunks)]

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Fewest distinct colours a screenshot must hold to count as an image of an app.
pub const MIN_DISTINCT_COLOURS: usize = 16;

/// Share of pixels (per mille) that must differ from the dominant colour.
pub const MIN_NON_DOMINANT_PER_MILLE: u64 = 1;

/// Workspace-relative path of a milestone's smoke screenshot.
pub fn screenshot_rel_path(milestone_id: &str) -> String {
    let safe: String = milestone_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '-'
            }
        })
        .collect();
    format!(".prism/state/milestones/{safe}/app.png")
}

// ---------------------------------------------------------------------------------------------
// Globs
// ---------------------------------------------------------------------------------------------

/// Match one path segment with `*` and `?`.
fn segment_match(pattern: &[char], text: &[char]) -> bool {
    match pattern.split_first() {
        None => text.is_empty(),
        Some(('*', rest)) => (0..=text.len()).any(|i| segment_match(rest, &text[i..])),
        Some(('?', rest)) => !text.is_empty() && segment_match(rest, &text[1..]),
        Some((c, rest)) => text.first() == Some(c) && segment_match(rest, &text[1..]),
    }
}

fn segments_match(pattern: &[&str], path: &[&str]) -> bool {
    match pattern.split_first() {
        None => path.is_empty(),
        Some((&"**", rest)) => (0..=path.len()).any(|i| segments_match(rest, &path[i..])),
        Some((seg, rest)) => match path.split_first() {
            Some((first, tail)) => {
                let p: Vec<char> = seg.chars().collect();
                let t: Vec<char> = first.chars().collect();
                segment_match(&p, &t) && segments_match(rest, tail)
            }
            None => false,
        },
    }
}

/// Whether `rel_path` (forward slashes) matches `glob` (`*`, `?`, `**` across folders). A glob
/// ending in `/` means everything below that folder.
pub fn glob_matches(glob: &str, rel_path: &str) -> bool {
    let glob = glob.trim().trim_start_matches("./");
    let glob = if glob.ends_with('/') {
        format!("{glob}**")
    } else {
        glob.to_string()
    };
    let pattern: Vec<&str> = glob.split('/').filter(|s| !s.is_empty()).collect();
    let path: Vec<&str> = rel_path.split('/').filter(|s| !s.is_empty()).collect();
    segments_match(&pattern, &path)
}

/// Whether `text` (a convention sentence) mentions end-to-end tests outside its path words.
fn mentions_e2e(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower
        .split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | ':'))
        .filter(|w| !w.contains('/'))
        .any(|w| w.contains("e2e") || w.contains("end-to-end"))
        || lower.contains("end to end")
}

/// Whether a `conventions.test_location` text has a clause about end-to-end tests.
pub fn test_location_names_e2e(test_location: &str) -> bool {
    test_location
        .split([',', ';'])
        .any(|clause| mentions_e2e(clause) && clause.contains('/'))
}

/// The globs a `conventions.test_location` text names when nothing is configured: every path-like
/// word, `<placeholder>` becoming `*`, component-harness locations left out. A bare folder
/// (`tests/e2e`) becomes `tests/e2e/**`. When some clause (split at `,` and `;`) is about
/// end-to-end tests, only the paths of those clauses count (Rust integration tests are not specs).
pub fn globs_from_test_location(test_location: &str) -> Vec<String> {
    let clauses: Vec<&str> = test_location.split([',', ';']).collect();
    let e2e_only = clauses.iter().any(|c| mentions_e2e(c) && c.contains('/'));
    let mut out = Vec::new();
    for clause in clauses {
        if e2e_only && !mentions_e2e(clause) {
            continue;
        }
        for word in clause.split(|c: char| c.is_whitespace() || matches!(c, '(' | ')')) {
            let word = word.trim_matches(|c: char| matches!(c, '.' | '`' | '"' | '\''));
            if !word.contains('/') {
                continue;
            }
            let lower = word.to_ascii_lowercase();
            if lower.contains("component") || lower.contains("harness") || lower.contains("unit") {
                continue;
            }
            let mut glob = String::new();
            let mut in_placeholder = false;
            for c in word.chars() {
                match c {
                    '<' => {
                        in_placeholder = true;
                        glob.push('*');
                    }
                    '>' => in_placeholder = false,
                    _ if in_placeholder => {}
                    _ => glob.push(c),
                }
            }
            let last = glob.rsplit('/').next().unwrap_or("");
            if !glob.ends_with('/') && !last.contains(['.', '*', '?']) {
                glob.push_str("/**");
            }
            if !out.contains(&glob) {
                out.push(glob);
            }
        }
    }
    out
}

/// The end-to-end globs the conventions imply: the folders of [`globs_from_test_location`], each
/// narrowed to the end-to-end file naming of `test_naming` (`<feature>.e2e.ts` gives
/// `**/*.e2e.ts`) when it names one and the location has an end-to-end clause.
pub fn e2e_globs_from_conventions(test_location: &str, test_naming: &str) -> Vec<String> {
    let dirs = globs_from_test_location(test_location);
    if !test_location_names_e2e(test_location) {
        return dirs;
    }
    let mut names = Vec::new();
    for word in test_naming.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '(' | ')'))
    {
        let word = word.trim_matches(|c: char| matches!(c, '`' | '"' | '\'' | '.'));
        if word.contains('/') || !word.contains('.') || !word.to_ascii_lowercase().contains("e2e") {
            continue;
        }
        let mut name = String::new();
        let mut in_placeholder = false;
        for c in word.chars() {
            match c {
                '<' => {
                    in_placeholder = true;
                    name.push('*');
                }
                '>' => in_placeholder = false,
                _ if in_placeholder => {}
                _ => name.push(c),
            }
        }
        if !name.starts_with('*') {
            name.insert(0, '*');
        }
        if !names.contains(&name) {
            names.push(name);
        }
    }
    if names.is_empty() {
        return dirs;
    }
    let mut out = Vec::new();
    for dir in dirs {
        match dir.strip_suffix("/**") {
            Some(base) => {
                for name in &names {
                    out.push(format!("{base}/**/{name}"));
                }
            }
            None => out.push(dir),
        }
    }
    out
}

const SKIP_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "dist",
    ".prism",
    "test-results",
    "playwright-report",
];

fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            let name = entry.file_name().to_string_lossy().to_string();
            if !SKIP_DIRS.contains(&name.as_str()) {
                walk(root, &path, out);
            }
        } else if kind.is_file() {
            if let Ok(rel) = path.strip_prefix(root) {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
}

/// One environment-variable read in release-build sources that no `cfg` gates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvReadFinding {
    pub file: String,
    pub line: usize,
    pub var: String,
}

/// Variables every program reads legitimately; never reported.
const COMMON_ENV_VARS: &[&str] = &[
    "HOME",
    "PATH",
    "USER",
    "USERNAME",
    "LANG",
    "SHELL",
    "TERM",
    "DISPLAY",
    "TMPDIR",
    "TEMP",
    "TMP",
    "APPDATA",
    "LOCALAPPDATA",
    "USERPROFILE",
    "PROGRAMFILES",
    "RUST_LOG",
    "RUST_BACKTRACE",
    "NO_COLOR",
    "WAYLAND_DISPLAY",
    "OUT_DIR",
];

const COMMON_ENV_PREFIXES: &[&str] = &["XDG_", "CARGO_", "LC_", "GDK_", "WEBKIT_", "GTK_", "QT_"];

fn cfg_gates_to_non_release(line: &str) -> bool {
    let l = line.trim();
    (l.starts_with("#[cfg(") || l.starts_with("#![cfg(") || l.starts_with("#[cfg_attr("))
        && (l.contains("test") || l.contains("debug_assertions") || l.contains("feature"))
}

/// Environment variables read by the Rust sources of a release build (`src/**`,
/// `src-tauri/src/**`, other `**/src/**` crates) without a `cfg` that keeps the read out of
/// release builds: a test-only override (`APP_OPEN_PATH`) that ships in the product.
///
/// Deliberately conservative and textual: only `env::var("LITERAL")`, `env::var_os("LITERAL")`,
/// `env!("LITERAL")` and `option_env!("LITERAL")` are seen (a computed name is not); `build.rs`,
/// `tests/`, `benches/`, `examples/` and test-named files are skipped; the rest of a file after
/// `#[cfg(test)]` is skipped; a read counts as gated when `cfg!(...)`/`#[cfg(...)]` naming `test`,
/// `debug_assertions` or a feature appears on the same line or within the 8 lines before it (so
/// a gate further up, e.g. on an enclosing module, is not seen and the read is reported);
/// common system variables are not reported. A hit is a prompt to look, not proof.
pub fn scan_release_env_reads(root: &Path) -> Vec<EnvReadFinding> {
    let mut files = Vec::new();
    walk(root, root, &mut files);
    let mut out = Vec::new();
    for rel in files {
        let parts: Vec<&str> = rel.split('/').collect();
        let name = parts.last().copied().unwrap_or("");
        if !rel.ends_with(".rs")
            || !parts.contains(&"src")
            || name == "build.rs"
            || name == "tests.rs"
            || name.ends_with("_test.rs")
            || name.ends_with("_tests.rs")
            || parts
                .iter()
                .any(|p| matches!(*p, "tests" | "benches" | "examples" | "target"))
        {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(root.join(&rel)) else {
            continue;
        };
        let lines: Vec<&str> = text.lines().collect();
        for (index, line) in lines.iter().enumerate() {
            let trimmed = line.trim();
            if trimmed.starts_with("#![cfg(") && cfg_gates_to_non_release(trimmed) {
                break;
            }
            if trimmed == "#[cfg(test)]" {
                break;
            }
            if trimmed.starts_with("//") {
                continue;
            }
            let vars: Vec<String> = env_literal_reads(line)
                .into_iter()
                .filter(|var| {
                    !COMMON_ENV_VARS.contains(&var.as_str())
                        && !COMMON_ENV_PREFIXES.iter().any(|p| var.starts_with(p))
                })
                .collect();
            if vars.is_empty() {
                continue;
            }
            let gated = (line.contains("cfg!(")
                && (line.contains("test") || line.contains("debug_assertions")))
                || lines[index.saturating_sub(8)..index].iter().any(|l| {
                    cfg_gates_to_non_release(l) || {
                        let l = l.trim();
                        l.contains("cfg!(")
                            && (l.contains("test") || l.contains("debug_assertions"))
                    }
                });
            if !gated {
                for var in vars {
                    out.push(EnvReadFinding {
                        file: rel.clone(),
                        line: index + 1,
                        var,
                    });
                }
            }
        }
    }
    out
}

/// The literal variable names of the env reads on `line`.
fn env_literal_reads(line: &str) -> Vec<String> {
    let mut names = Vec::new();
    for needle in ["env::var(", "env::var_os(", "env!("] {
        for (at, _) in line.match_indices(needle) {
            // `option_env!(` is found through `env!(` too.
            let rest = line[at + needle.len()..].trim_start();
            if let Some(rest) = rest.strip_prefix('"') {
                if let Some(end) = rest.find('"').filter(|e| *e > 0) {
                    names.push(rest[..end].to_string());
                }
            }
        }
    }
    names
}

/// One forbidden pattern found in an end-to-end test file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LintFinding {
    pub file: String,
    pub line: usize,
    pub pattern: String,
}

/// Scan the files of `root` that match `globs` (a glob starting with `!` excludes) for any of
/// `patterns` (case-insensitive). Binary and very large files are skipped.
pub fn lint_e2e_files(root: &Path, globs: &[String], patterns: &[String]) -> Vec<LintFinding> {
    let patterns: Vec<(String, String)> = patterns
        .iter()
        .map(|p| p.trim())
        .filter(|p| !p.is_empty())
        .map(|p| (p.to_string(), p.to_lowercase()))
        .collect();
    let includes: Vec<&str> = globs
        .iter()
        .map(|g| g.trim())
        .filter(|g| !g.is_empty() && !g.starts_with('!'))
        .collect();
    let excludes: Vec<&str> = globs
        .iter()
        .map(|g| g.trim())
        .filter_map(|g| g.strip_prefix('!'))
        .collect();
    if patterns.is_empty() || includes.is_empty() {
        return Vec::new();
    }
    let mut files = Vec::new();
    walk(root, root, &mut files);
    let mut findings = Vec::new();
    for rel in files {
        if !includes.iter().any(|g| glob_matches(g, &rel))
            || excludes.iter().any(|g| glob_matches(g, &rel))
        {
            continue;
        }
        let path: PathBuf = root.join(&rel);
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        if meta.len() > 2_000_000 {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        for (n, line) in text.lines().enumerate() {
            let lower = line.to_lowercase();
            for (shown, needle) in &patterns {
                if lower.contains(needle.as_str()) {
                    findings.push(LintFinding {
                        file: rel.clone(),
                        line: n + 1,
                        pattern: shown.clone(),
                    });
                }
            }
        }
    }
    findings
}

/// Globs used for the whole-suite inventory when nothing names the end-to-end files.
pub const DEFAULT_E2E_GLOBS: &[&str] = &["e2e/**", "tests/e2e/**", "**/*.spec.*"];

/// Patterns used for the whole-suite inventory when nothing names the forbidden ones.
pub const DEFAULT_STAND_IN_PATTERNS: &[&str] = &[
    "mockIPC",
    "__TAURI_INTERNALS__",
    "fake backend",
    "stand-in",
    "stub backend",
];

/// What the whole end-to-end suite drives: how many spec files exercise the real app and which
/// ones exercise a stand-in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct E2eInventory {
    /// Spec files scanned.
    pub total: usize,
    /// Spec files without any forbidden pattern.
    pub real: Vec<String>,
    /// Spec files with at least one forbidden pattern, with where they match.
    pub stand_in: Vec<(String, Vec<LintFinding>)>,
}

/// Folders of helpers, fixtures and mocks: their files are never specs.
const HELPER_DIRS: &[&str] = &[
    "support",
    "helpers",
    "helper",
    "fixtures",
    "fixture",
    "__mocks__",
    "__fixtures__",
    "utils",
];

/// Whether `rel` is a helper, configuration or data file rather than a spec.
fn is_not_a_spec(rel: &str) -> bool {
    let mut parts: Vec<&str> = rel.split('/').collect();
    let name = parts.pop().unwrap_or("").to_ascii_lowercase();
    if parts.iter().any(|p| HELPER_DIRS.contains(p)) || name.contains(".config.") {
        return true;
    }
    let ext = name.rsplit('.').next().unwrap_or("");
    matches!(
        ext,
        "json"
            | "md"
            | "txt"
            | "png"
            | "jpg"
            | "jpeg"
            | "gif"
            | "svg"
            | "pdf"
            | "yaml"
            | "yml"
            | "toml"
            | "csv"
            | "html"
            | "css"
            | "snap"
            | "lock"
    )
}

const SOURCE_EXTENSIONS: &[&str] = &["ts", "tsx", "js", "jsx", "mjs", "cjs", "mts", "cts"];

/// The quoted relative module names a script imports (`from './x'`, `import './x'`,
/// `require('./x')`, `import('./x')`), with the 1-based line of each.
fn relative_imports(text: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let mut at = 0;
        while let Some(i) = line[at..].find(['\'', '"']) {
            let start = at + i;
            let quote = line.as_bytes()[start] as char;
            let Some(len) = line[start + 1..].find(quote) else {
                break;
            };
            let spec = &line[start + 1..start + 1 + len];
            let before = line[..start].trim_end();
            at = start + len + 2;
            let is_import = before.ends_with("from")
                || before.ends_with("import")
                || before.ends_with("require(")
                || before.ends_with("import(")
                || before.ends_with("require (");
            if is_import && (spec.starts_with("./") || spec.starts_with("../")) {
                out.push((n + 1, spec.to_string()));
            }
        }
    }
    out
}

/// Resolve the relative import `spec` of `from_rel` to a file inside `root` (as a `root`-relative
/// path), trying the usual script extensions and `index` files. Never leaves `root`.
fn resolve_import(root: &Path, from_rel: &str, spec: &str) -> Option<String> {
    let mut parts: Vec<&str> = from_rel.split('/').collect();
    parts.pop();
    for seg in spec.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            s => parts.push(s),
        }
    }
    let base = parts.join("/");
    let mut candidates = vec![base.clone()];
    for ext in SOURCE_EXTENSIONS {
        candidates.push(format!("{base}.{ext}"));
    }
    for ext in SOURCE_EXTENSIONS {
        candidates.push(format!("{base}/index.{ext}"));
    }
    let canonical_root = root.canonicalize().ok()?;
    candidates.into_iter().find(|c| {
        let path = root.join(c);
        path.is_file()
            && path
                .canonicalize()
                .map(|p| p.starts_with(&canonical_root))
                .unwrap_or(false)
    })
}

fn first_pattern_hits(text: &str, patterns: &[(String, String)]) -> Vec<(usize, String)> {
    let mut hits = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let lower = line.to_lowercase();
        for (shown, needle) in patterns {
            if lower.contains(needle.as_str()) {
                hits.push((n + 1, shown.clone()));
            }
        }
    }
    hits
}

/// Findings of the local files `rel` imports (up to `depth` levels): a spec that imports a helper
/// defining the stand-in drives a stand-in. The pattern names the helper.
fn imported_findings(
    root: &Path,
    rel: &str,
    patterns: &[(String, String)],
    depth: usize,
    seen: &mut Vec<String>,
) -> Vec<LintFinding> {
    let mut out = Vec::new();
    let Some(ext) = rel.rsplit('.').next() else {
        return out;
    };
    if depth == 0 || !SOURCE_EXTENSIONS.contains(&ext) {
        return out;
    }
    let Ok(text) = std::fs::read_to_string(root.join(rel)) else {
        return out;
    };
    for (line, spec) in relative_imports(&text) {
        let Some(target) = resolve_import(root, rel, &spec) else {
            continue;
        };
        if seen.contains(&target) {
            continue;
        }
        seen.push(target.clone());
        let Ok(meta) = std::fs::metadata(root.join(&target)) else {
            continue;
        };
        if meta.len() > 2_000_000 {
            continue;
        }
        if let Ok(helper) = std::fs::read_to_string(root.join(&target)) {
            if let Some((_, pattern)) = first_pattern_hits(&helper, patterns).into_iter().next() {
                out.push(LintFinding {
                    file: rel.to_string(),
                    line,
                    pattern: format!("{pattern} (defined in the imported helper {target})"),
                });
                continue;
            }
        }
        out.extend(imported_findings(root, &target, patterns, depth - 1, seen));
    }
    out
}

/// Classify every end-to-end spec file below `root` (the whole suite, not only new files): a
/// file is a stand-in when any of `patterns` appears in it or in a local helper it imports (two
/// levels deep, inside `root`). Helper, fixture and configuration files are not specs. Empty
/// `globs` or `patterns` fall back to [`DEFAULT_E2E_GLOBS`] and [`DEFAULT_STAND_IN_PATTERNS`].
pub fn inventory_e2e_files(root: &Path, globs: &[String], patterns: &[String]) -> E2eInventory {
    let globs: Vec<String> = if globs
        .iter()
        .any(|g| !g.trim().is_empty() && !g.starts_with('!'))
    {
        globs.to_vec()
    } else {
        DEFAULT_E2E_GLOBS.iter().map(|g| g.to_string()).collect()
    };
    let patterns: Vec<String> = if patterns.iter().any(|p| !p.trim().is_empty()) {
        patterns.to_vec()
    } else {
        DEFAULT_STAND_IN_PATTERNS
            .iter()
            .map(|p| p.to_string())
            .collect()
    };
    let includes: Vec<&str> = globs
        .iter()
        .map(|g| g.trim())
        .filter(|g| !g.is_empty() && !g.starts_with('!'))
        .collect();
    let excludes: Vec<&str> = globs
        .iter()
        .map(|g| g.trim())
        .filter_map(|g| g.strip_prefix('!'))
        .collect();
    let pairs: Vec<(String, String)> = patterns
        .iter()
        .map(|p| p.trim())
        .filter(|p| !p.is_empty())
        .map(|p| (p.to_string(), p.to_lowercase()))
        .collect();
    let mut files = Vec::new();
    walk(root, root, &mut files);
    let mut findings = lint_e2e_files(root, &globs, &patterns);
    let mut inventory = E2eInventory::default();
    for rel in files {
        if !includes.iter().any(|g| glob_matches(g, &rel))
            || excludes.iter().any(|g| glob_matches(g, &rel))
            || is_not_a_spec(&rel)
        {
            continue;
        }
        let Ok(text) = std::fs::read(root.join(&rel)) else {
            continue;
        };
        // Binary files (screenshots, fixtures) are not specs.
        if text.contains(&0) {
            continue;
        }
        inventory.total += 1;
        let (mut mine, rest): (Vec<LintFinding>, Vec<LintFinding>) =
            findings.into_iter().partition(|f| f.file == rel);
        findings = rest;
        if mine.is_empty() {
            let mut seen = vec![rel.clone()];
            mine = imported_findings(root, &rel, &pairs, 2, &mut seen);
        }
        if mine.is_empty() {
            inventory.real.push(rel);
        } else {
            inventory.stand_in.push((rel, mine));
        }
    }
    inventory
}

// ---------------------------------------------------------------------------------------------
// Screenshot check
// ---------------------------------------------------------------------------------------------

/// What [`check_screenshot`] learned about a good image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageStats {
    pub width: usize,
    pub height: usize,
    /// Distinct colours (counting stops at 4096).
    pub distinct_colours: usize,
    /// Pixels that differ from the most common colour.
    pub non_dominant_pixels: u64,
}

impl ImageStats {
    pub fn describe(&self) -> String {
        format!(
            "{}x{} px, {} distinct colours",
            self.width, self.height, self.distinct_colours
        )
    }
}

/// Decode `path` (PNG or binary PPM) and decide whether it is not blank. `Err` carries the
/// problem in plain words (missing, unreadable, blank).
pub fn check_screenshot(path: &Path) -> Result<ImageStats, String> {
    let bytes = std::fs::read(path).map_err(|e| {
        format!(
            "the screenshot {} does not exist or cannot be read ({e})",
            path.display()
        )
    })?;
    if bytes.is_empty() {
        return Err(format!("the screenshot {} is empty", path.display()));
    }
    let image = decode(&bytes).map_err(|e| {
        format!(
            "the screenshot {} could not be read as an image ({e})",
            path.display()
        )
    })?;
    let stats = image.stats();
    if stats.distinct_colours < MIN_DISTINCT_COLOURS
        || stats.non_dominant_pixels * 1000
            < (stats.width as u64 * stats.height as u64) * MIN_NON_DOMINANT_PER_MILLE
    {
        return Err(format!(
            "the screenshot {} is blank ({}; at least {MIN_DISTINCT_COLOURS} distinct colours and {}% of pixels different from the background are expected)",
            path.display(),
            stats.describe(),
            MIN_NON_DOMINANT_PER_MILLE as f64 / 10.0
        ));
    }
    Ok(stats)
}

/// Decoded pixels as 24-bit RGB values.
struct Image {
    width: usize,
    height: usize,
    pixels: Vec<u32>,
}

impl Image {
    fn stats(&self) -> ImageStats {
        let mut counts: HashMap<u32, u64> = HashMap::new();
        for &p in &self.pixels {
            if counts.len() >= 4096 && !counts.contains_key(&p) {
                continue;
            }
            *counts.entry(p).or_insert(0) += 1;
        }
        let dominant = counts.values().copied().max().unwrap_or(0);
        ImageStats {
            width: self.width,
            height: self.height,
            distinct_colours: counts.len(),
            non_dominant_pixels: (self.pixels.len() as u64).saturating_sub(dominant),
        }
    }
}

fn decode(bytes: &[u8]) -> Result<Image, String> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        decode_png(bytes)
    } else if bytes.starts_with(b"P6") {
        decode_ppm(bytes)
    } else {
        Err("neither a PNG nor a binary PPM".into())
    }
}

fn decode_ppm(bytes: &[u8]) -> Result<Image, String> {
    let mut pos = 2;
    let mut fields = [0usize; 3];
    for field in fields.iter_mut() {
        loop {
            while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
                pos += 1;
            }
            if bytes.get(pos) == Some(&b'#') {
                while pos < bytes.len() && bytes[pos] != b'\n' {
                    pos += 1;
                }
            } else {
                break;
            }
        }
        let start = pos;
        while pos < bytes.len() && bytes[pos].is_ascii_digit() {
            pos += 1;
        }
        *field = std::str::from_utf8(&bytes[start..pos])
            .ok()
            .and_then(|s| s.parse().ok())
            .ok_or("bad PPM header")?;
    }
    let [width, height, maxval] = fields;
    if width == 0 || height == 0 || maxval == 0 || maxval > 255 {
        return Err("unsupported PPM header".into());
    }
    pos += 1; // the single whitespace after maxval
    let data = bytes.get(pos..).unwrap_or_default();
    if data.len() < width * height * 3 {
        return Err("PPM data is shorter than its header says".into());
    }
    let pixels = data[..width * height * 3]
        .chunks_exact(3)
        .map(|c| (u32::from(c[0]) << 16) | (u32::from(c[1]) << 8) | u32::from(c[2]))
        .collect();
    Ok(Image {
        width,
        height,
        pixels,
    })
}

fn be32(b: &[u8]) -> usize {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize
}

fn decode_png(bytes: &[u8]) -> Result<Image, String> {
    let mut pos = 8;
    let (mut width, mut height, mut depth, mut colour, mut interlace) = (0, 0, 0u8, 0u8, 0u8);
    let mut palette: Vec<u32> = Vec::new();
    let mut idat: Vec<u8> = Vec::new();
    while pos + 8 <= bytes.len() {
        let len = be32(&bytes[pos..]);
        let kind = &bytes[pos + 4..pos + 8];
        let data = bytes
            .get(pos + 8..pos + 8 + len)
            .ok_or("PNG chunk is cut off")?;
        match kind {
            b"IHDR" if data.len() >= 13 => {
                width = be32(data);
                height = be32(&data[4..]);
                depth = data[8];
                colour = data[9];
                interlace = data[12];
            }
            b"PLTE" => {
                palette = data
                    .chunks_exact(3)
                    .map(|c| (u32::from(c[0]) << 16) | (u32::from(c[1]) << 8) | u32::from(c[2]))
                    .collect();
            }
            b"IDAT" => idat.extend_from_slice(data),
            b"IEND" => break,
            _ => {}
        }
        pos += 12 + len;
    }
    if width == 0 || height == 0 || width.saturating_mul(height) > 100_000_000 {
        return Err("PNG has no usable header".into());
    }
    if interlace != 0 {
        return Err("interlaced PNG is not supported".into());
    }
    let channels = match colour {
        0 => 1,
        2 => 3,
        3 => 1,
        4 => 2,
        6 => 4,
        _ => return Err("unknown PNG colour type".into()),
    };
    let supported = match colour {
        3 => matches!(depth, 1 | 2 | 4 | 8),
        _ => matches!(depth, 8 | 16),
    };
    if !supported {
        return Err(format!("PNG bit depth {depth} is not supported"));
    }
    if idat.len() < 2 {
        return Err("PNG has no image data".into());
    }
    let raw = inflate(&idat[2..])?;
    let bits_per_pixel = channels * depth as usize;
    let bpp = bits_per_pixel.div_ceil(8);
    let stride = (width * bits_per_pixel).div_ceil(8);
    if raw.len() < (stride + 1) * height {
        return Err("PNG image data is shorter than its header says".into());
    }
    // Undo the per-row filters.
    let mut rows = vec![0u8; stride * height];
    for y in 0..height {
        let filter = raw[y * (stride + 1)];
        let src = &raw[y * (stride + 1) + 1..(y + 1) * (stride + 1)];
        let (before, current) = rows.split_at_mut(y * stride);
        let prev: &[u8] = if y == 0 {
            &[]
        } else {
            &before[(y - 1) * stride..]
        };
        let cur = &mut current[..stride];
        for x in 0..stride {
            let a = if x >= bpp { cur[x - bpp] } else { 0 };
            let b = prev.get(x).copied().unwrap_or(0);
            let c = if x >= bpp {
                prev.get(x - bpp).copied().unwrap_or(0)
            } else {
                0
            };
            cur[x] = src[x].wrapping_add(match filter {
                0 => 0,
                1 => a,
                2 => b,
                3 => ((u16::from(a) + u16::from(b)) / 2) as u8,
                4 => paeth(a, b, c),
                _ => return Err("bad PNG filter".into()),
            });
        }
    }
    let mut pixels = Vec::with_capacity(width * height);
    for y in 0..height {
        let row = &rows[y * stride..(y + 1) * stride];
        for x in 0..width {
            let rgb = match (colour, depth) {
                (3, 8) => palette.get(row[x] as usize).copied().unwrap_or(0),
                (3, d) => {
                    let per_byte = 8 / d as usize;
                    let byte = row[x / per_byte];
                    let shift = 8 - d as usize * (x % per_byte + 1);
                    let index = (byte >> shift) & ((1u8 << d) - 1);
                    palette.get(index as usize).copied().unwrap_or(0)
                }
                (0 | 4, d) => {
                    let g = u32::from(row[x * channels * (d as usize / 8)]);
                    (g << 16) | (g << 8) | g
                }
                (_, d) => {
                    let step = d as usize / 8;
                    let at = x * channels * step;
                    (u32::from(row[at]) << 16)
                        | (u32::from(row[at + step]) << 8)
                        | u32::from(row[at + 2 * step])
                }
            };
            pixels.push(rgb);
        }
    }
    Ok(Image {
        width,
        height,
        pixels,
    })
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let (ia, ib, ic) = (i32::from(a), i32::from(b), i32::from(c));
    let p = ia + ib - ic;
    let (pa, pb, pc) = ((p - ia).abs(), (p - ib).abs(), (p - ic).abs());
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

// ---------------------------------------------------------------------------------------------
// Inflate (RFC 1951), after zlib's `puff`
// ---------------------------------------------------------------------------------------------

struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
    bit_buf: u32,
    bit_count: u32,
}

impl Bits<'_> {
    fn bits(&mut self, need: u32) -> Result<u32, String> {
        let mut value = self.bit_buf;
        while self.bit_count < need {
            let byte = *self
                .data
                .get(self.pos)
                .ok_or("compressed data ends early")?;
            self.pos += 1;
            value |= u32::from(byte) << self.bit_count;
            self.bit_count += 8;
        }
        self.bit_buf = if need >= 32 { 0 } else { value >> need };
        self.bit_count -= need;
        Ok(value & ((1u32 << need) - 1))
    }
}

struct Huffman {
    count: [u16; 16],
    symbol: Vec<u16>,
}

fn build(lengths: &[u8]) -> Huffman {
    let mut count = [0u16; 16];
    for &l in lengths {
        count[l as usize] += 1;
    }
    let mut offs = [0u16; 16];
    for i in 1..15 {
        offs[i + 1] = offs[i] + count[i];
    }
    let mut symbol = vec![0u16; lengths.len()];
    for (sym, &l) in lengths.iter().enumerate() {
        if l != 0 {
            symbol[offs[l as usize] as usize] = sym as u16;
            offs[l as usize] += 1;
        }
    }
    Huffman { count, symbol }
}

fn decode_symbol(bits: &mut Bits<'_>, h: &Huffman) -> Result<usize, String> {
    let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
    for len in 1..16 {
        code |= bits.bits(1)? as i32;
        let count = i32::from(h.count[len]);
        if code - count < first {
            return Ok(h.symbol[(index + (code - first)) as usize] as usize);
        }
        index += count;
        first += count;
        first <<= 1;
        code <<= 1;
    }
    Err("bad Huffman code".into())
}

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

fn codes(
    bits: &mut Bits<'_>,
    out: &mut Vec<u8>,
    lit: &Huffman,
    dist: &Huffman,
) -> Result<(), String> {
    loop {
        let sym = decode_symbol(bits, lit)?;
        if sym < 256 {
            out.push(sym as u8);
        } else if sym == 256 {
            return Ok(());
        } else {
            let sym = sym - 257;
            if sym >= 29 {
                return Err("bad length code".into());
            }
            let len = LEN_BASE[sym] as usize + bits.bits(u32::from(LEN_EXTRA[sym]))? as usize;
            let d = decode_symbol(bits, dist)?;
            if d >= 30 {
                return Err("bad distance code".into());
            }
            let distance = DIST_BASE[d] as usize + bits.bits(u32::from(DIST_EXTRA[d]))? as usize;
            if distance > out.len() {
                return Err("distance reaches before the data".into());
            }
            for _ in 0..len {
                out.push(out[out.len() - distance]);
            }
        }
    }
}

/// Inflate a raw deflate stream.
fn inflate(data: &[u8]) -> Result<Vec<u8>, String> {
    let mut bits = Bits {
        data,
        pos: 0,
        bit_buf: 0,
        bit_count: 0,
    };
    let mut out = Vec::new();
    loop {
        let last = bits.bits(1)?;
        match bits.bits(2)? {
            0 => {
                bits.bit_buf = 0;
                bits.bit_count = 0;
                let head = data
                    .get(bits.pos..bits.pos + 4)
                    .ok_or("stored block is cut off")?;
                let len = u16::from_le_bytes([head[0], head[1]]) as usize;
                bits.pos += 4;
                let block = data
                    .get(bits.pos..bits.pos + len)
                    .ok_or("stored block is cut off")?;
                out.extend_from_slice(block);
                bits.pos += len;
            }
            1 => {
                let mut lengths = [0u8; 288];
                for (i, l) in lengths.iter_mut().enumerate() {
                    *l = match i {
                        0..=143 => 8,
                        144..=255 => 9,
                        256..=279 => 7,
                        _ => 8,
                    };
                }
                codes(&mut bits, &mut out, &build(&lengths), &build(&[5u8; 30]))?;
            }
            2 => {
                let nlen = bits.bits(5)? as usize + 257;
                let ndist = bits.bits(5)? as usize + 1;
                let ncode = bits.bits(4)? as usize + 4;
                const ORDER: [usize; 19] = [
                    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
                ];
                let mut lengths = [0u8; 19];
                for &slot in ORDER.iter().take(ncode) {
                    lengths[slot] = bits.bits(3)? as u8;
                }
                let code_h = build(&lengths);
                let mut all = vec![0u8; nlen + ndist];
                let mut i = 0;
                while i < nlen + ndist {
                    let sym = decode_symbol(&mut bits, &code_h)?;
                    if sym < 16 {
                        all[i] = sym as u8;
                        i += 1;
                    } else {
                        let (value, repeat) = match sym {
                            16 => {
                                if i == 0 {
                                    return Err("repeat with nothing before it".into());
                                }
                                (all[i - 1], 3 + bits.bits(2)? as usize)
                            }
                            17 => (0, 3 + bits.bits(3)? as usize),
                            _ => (0, 11 + bits.bits(7)? as usize),
                        };
                        if i + repeat > nlen + ndist {
                            return Err("too many code lengths".into());
                        }
                        for _ in 0..repeat {
                            all[i] = value;
                            i += 1;
                        }
                    }
                }
                let lit = build(&all[..nlen]);
                let dist = build(&all[nlen..]);
                codes(&mut bits, &mut out, &lit, &dist)?;
            }
            _ => return Err("bad block type".into()),
        }
        if last == 1 {
            return Ok(out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globs_match_folders_and_wildcards() {
        assert!(glob_matches("e2e/app/**", "e2e/app/shell.spec.ts"));
        assert!(glob_matches("e2e/app/", "e2e/app/deep/x.ts"));
        assert!(glob_matches("e2e/*.spec.ts", "e2e/a.spec.ts"));
        assert!(!glob_matches("e2e/*.spec.ts", "e2e/app/a.spec.ts"));
        assert!(glob_matches(
            "crates/*/tests/**",
            "crates/feature-x/tests/a.rs"
        ));
        assert!(!glob_matches("e2e/app/**", "e2e/component/a.ts"));
    }

    #[test]
    fn test_location_text_gives_globs_without_component_locations() {
        let globs = globs_from_test_location(
            "crates/feature-<slug>/tests/ for Rust; e2e/component/ (one feature alone) and e2e/app/ (the real app) for the UI.",
        );
        assert_eq!(globs, vec!["crates/feature-*/tests/", "e2e/app/"]);
    }

    const REAL_LOCATION: &str =
        "src-tauri/tests for Rust, tests/components for UI components, tests/e2e for end-to-end";
    const REAL_NAMING: &str = "<feature>_<topic>.rs; <component>.test.ts; <feature>.e2e.ts";

    #[test]
    fn a_bare_e2e_folder_becomes_a_recursive_glob_and_rust_tests_are_left_out() {
        assert_eq!(
            globs_from_test_location(REAL_LOCATION),
            vec!["tests/e2e/**"]
        );
        assert_eq!(
            e2e_globs_from_conventions(REAL_LOCATION, REAL_NAMING),
            vec!["tests/e2e/**/*.e2e.ts"]
        );
        // Without an end-to-end clause every path stays.
        assert_eq!(
            globs_from_test_location("src-tauri/tests for Rust, tests/ui for the UI"),
            vec!["src-tauri/tests/**", "tests/ui/**"]
        );
        assert!(test_location_names_e2e(REAL_LOCATION));
        assert!(!test_location_names_e2e("tests/e2e, src/tests"));
    }

    #[test]
    fn ungated_env_reads_in_release_sources_are_found_and_gated_ones_are_not() {
        let root = crate::test_tmp::registered(format!("prism-hooks-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        write(
            &root,
            "src-tauri/src/main.rs",
            r#"use std::env;
fn open() -> Option<String> {
    let home = std::env::var("HOME").ok();
    std::env::var("APP_OPEN_PATH").ok()
}
#[cfg(any(test, debug_assertions, feature = "e2e"))]
fn hook() -> Option<String> {
    std::env::var("APP_EXTRACT_OUTPUT").ok()
}
fn inline() -> bool {
    if cfg!(debug_assertions) { std::env::var_os("APP_INLINE").is_some() } else { false }
}
// std::env::var("APP_COMMENTED")
#[cfg(test)]
mod tests {
    fn t() { std::env::var("APP_IN_TESTS").ok(); }
}
"#,
        );
        write(
            &root,
            "src-tauri/build.rs",
            "fn main() { std::env::var(\"BUILD_ONLY\").ok(); }\n",
        );
        write(
            &root,
            "src-tauri/tests/e2e.rs",
            "fn t() { std::env::var(\"IN_TESTS_DIR\").ok(); }\n",
        );
        write(&root, "src/lib.rs", "fn x() { let _ = env!(\"CARGO_PKG_NAME\"); let _ = option_env!(\"APP_BUILD_FLAG\"); }\n");
        let found: Vec<(String, usize, String)> = scan_release_env_reads(&root)
            .into_iter()
            .map(|f| (f.file, f.line, f.var))
            .collect();
        assert_eq!(
            found,
            vec![
                ("src/lib.rs".to_string(), 1, "APP_BUILD_FLAG".to_string()),
                (
                    "src-tauri/src/main.rs".to_string(),
                    4,
                    "APP_OPEN_PATH".to_string()
                ),
            ]
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    fn write(root: &Path, rel: &str, text: &str) {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn real_layout(name: &str) -> PathBuf {
        let root = crate::test_tmp::registered(format!("prism-inv-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        write(
            &root,
            "tests/e2e/support/driver.ts",
            "export function start() { (window as any).__TAURI_INTERNALS__ = {}; }\n",
        );
        write(
            &root,
            "tests/e2e/support/driver.e2e.ts",
            "// the driver's own test\nit('x', () => {});\n",
        );
        write(
            &root,
            "tests/e2e/helpers/binary.ts",
            "export const APP = 'x';\n",
        );
        write(&root, "tests/e2e/e2e.config.ts", "export default {};\n");
        write(&root, "tests/e2e/fixtures/a.json", "{}\n");
        write(
            &root,
            "tests/e2e/shell.e2e.ts",
            "import { start } from './support/driver';\nit('a', () => start());\n",
        );
        write(
            &root,
            "tests/e2e/viewer.e2e.ts",
            "import { start } from \"./support/driver\";\n",
        );
        write(
            &root,
            "tests/e2e/smoke.e2e.ts",
            "import { APP } from './helpers/binary';\nit('b', () => APP);\n",
        );
        write(
            &root,
            "tests/e2e/nested/deep.e2e.ts",
            "const d = require('../support/driver');\n",
        );
        write(
            &root,
            "src-tauri/tests/feature_topic.rs",
            "// __TAURI_INTERNALS__ in rust\n",
        );
        write(&root, "tests/components/a.test.ts", "mockIPC();\n");
        root
    }

    #[test]
    fn the_inventory_counts_specs_finds_stand_ins_through_imports_and_skips_helpers() {
        let root = real_layout("inv");
        let globs = e2e_globs_from_conventions(REAL_LOCATION, REAL_NAMING);
        let inv = inventory_e2e_files(&root, &globs, &[]);
        assert_eq!(inv.total, 4, "{inv:#?}");
        assert_eq!(inv.real, vec!["tests/e2e/smoke.e2e.ts"]);
        let names: Vec<&str> = inv.stand_in.iter().map(|(f, _)| f.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "tests/e2e/nested/deep.e2e.ts",
                "tests/e2e/shell.e2e.ts",
                "tests/e2e/viewer.e2e.ts"
            ]
        );
        let shell = &inv
            .stand_in
            .iter()
            .find(|(f, _)| f.ends_with("shell.e2e.ts"))
            .unwrap()
            .1;
        assert_eq!(shell[0].line, 1);
        assert!(
            shell[0].pattern.contains("tests/e2e/support/driver.ts"),
            "{}",
            shell[0].pattern
        );
        // The bare folder alone (no naming glob) still ignores helpers, config and data.
        let bare = inventory_e2e_files(&root, &globs_from_test_location(REAL_LOCATION), &[]);
        assert_eq!(bare.total, 4, "{bare:#?}");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn imports_never_leave_the_checkout() {
        let root = crate::test_tmp::registered(format!("prism-inv-out-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        write(&root, "outside.ts", "__TAURI_INTERNALS__\n");
        write(
            &root.join("proj"),
            "e2e/a.spec.ts",
            "import '../../outside';\n",
        );
        let inv = inventory_e2e_files(&root.join("proj"), &["e2e/**".to_string()], &[]);
        assert_eq!((inv.total, inv.stand_in.len()), (1, 0));
        let _ = std::fs::remove_dir_all(root);
    }

    /// Reads a real project; run with `PRISM_REAL_PROJECT=<dir> cargo test real_project -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn real_project_inventory() {
        let root = PathBuf::from(std::env::var("PRISM_REAL_PROJECT").expect("PRISM_REAL_PROJECT"));
        let globs = e2e_globs_from_conventions(REAL_LOCATION, REAL_NAMING);
        let inv = inventory_e2e_files(&root, &globs, &[]);
        println!(
            "globs {globs:?}: total {}, stand-in {}, real {}",
            inv.total,
            inv.stand_in.len(),
            inv.real.len()
        );
        for (f, findings) in &inv.stand_in {
            println!("STAND-IN {f}: {}", findings[0].pattern);
        }
        for f in &inv.real {
            println!("REAL {f}");
        }
    }

    /// A 24x24 RGB PNG compressed by zlib with dynamic Huffman codes (made by Python's zlib).
    #[test]
    fn decodes_a_png_made_by_zlib() {
        let bytes = include_bytes!("../tests/data/dynamic-huffman-24x24.png");
        let image = decode(bytes).unwrap();
        assert_eq!((image.width, image.height), (24, 24));
        // Pixel (3, 5): R = (3*10+5), G = 3*5, B = 128 because (3/4 + 5/4) is odd.
        assert_eq!(image.pixels[5 * 24 + 3], 0x23_0f_80);
        assert_eq!(image.pixels[0], 0x00_00_1e);
    }

    #[test]
    fn ppm_blank_and_busy() {
        let dir = crate::test_tmp::registered(format!("prism-real-app-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let blank = dir.join("blank.png");
        let mut data = b"P6\n64 64\n255\n".to_vec();
        data.extend(std::iter::repeat_n(255u8, 64 * 64 * 3));
        std::fs::write(&blank, &data).unwrap();
        assert!(check_screenshot(&blank).unwrap_err().contains("blank"));
        let busy = dir.join("busy.png");
        let mut data = b"P6\n64 64\n255\n".to_vec();
        for i in 0..64 * 64u32 {
            data.extend([(i % 251) as u8, (i % 13 * 19) as u8, (i % 7 * 31) as u8]);
        }
        std::fs::write(&busy, &data).unwrap();
        assert!(check_screenshot(&busy).unwrap().distinct_colours > 16);
        assert!(check_screenshot(&dir.join("missing.png"))
            .unwrap_err()
            .contains("does not exist"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
