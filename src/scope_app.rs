//! What the window needs to show and edit scopes: a summary of each scope with its tickets, the
//! repository tree one level at a time, and a suggestion of folders from a few words (no model).
//! The CLI forms are `prism scope list | show | tree | suggest`.

use crate::dag::TicketDag;
use crate::scope::{self, Scope};
use serde::Serialize;
use std::collections::HashMap;
use std::path::Path;

/// A scope with what the window shows next to it.
#[derive(Debug, Clone, Serialize)]
pub struct ScopeView {
    #[serde(flatten)]
    pub scope: Scope,
    /// The name to show (the id when no name was given).
    pub display_name: String,
    pub milestones: usize,
    pub tickets: usize,
    pub done: usize,
    pub unfinished: usize,
    /// The status of the ticket furthest along that is not done (`Building`, `Waiting`, ...), for
    /// the switcher's second line; empty when there is none.
    pub busy: String,
}

fn dag_of(root: &Path) -> Option<TicketDag> {
    TicketDag::load_from_file(crate::runner::default_dag_path(root)).ok()
}

fn view_of(scope: Scope, dag: Option<&TicketDag>) -> ScopeView {
    let (milestones, tickets, done, unfinished, busy) = match dag {
        Some(d) => {
            let all = scope::tickets_of(d, &scope.id);
            let done = all.iter().filter(|t| t.status.is_done()).count();
            let busy = all
                .iter()
                .find(|t| !t.status.is_done())
                .map(|t| t.status.as_str().to_string())
                .unwrap_or_default();
            (
                scope::milestones_of(d, &scope.id).len(),
                all.len(),
                done,
                all.len() - done,
                busy,
            )
        }
        None => (0, 0, 0, 0, String::new()),
    };
    ScopeView {
        display_name: scope.display_name().to_string(),
        scope,
        milestones,
        tickets,
        done,
        unfinished,
        busy,
    }
}

/// Every scope of the project, with its ticket counts, and the scope files that could not be read.
pub fn list_views(root: &Path) -> (Vec<ScopeView>, Vec<String>) {
    let (scopes, problems) = scope::load_all_with_problems(root);
    let dag = dag_of(root);
    (
        scopes
            .into_iter()
            .map(|s| view_of(s, dag.as_ref()))
            .collect(),
        problems,
    )
}

/// One scope with its counts.
pub fn get_view(root: &Path, id: &str) -> Result<ScopeView, String> {
    let s = scope::load(root, id)?;
    Ok(view_of(s, dag_of(root).as_ref()))
}

/// Save a scope the way `prism scope new` / `edit` do: tidy, check against `HEAD`, write, commit.
/// Returns notes to show (the scopes it overlaps). `is_new` refuses an id that is taken.
pub fn save(root: &Path, scope: Scope, is_new: bool) -> Result<Vec<String>, String> {
    scope::validate_id(scope.id.trim())?;
    if is_new && scope::scope_path(root, scope.id.trim()).exists() {
        return Err(format!(
            "A scope `{}` already exists. Choose another name.",
            scope.id.trim()
        ));
    }
    let scope = scope.normalized();
    scope::validate_in(root, &scope)?;
    scope::save(root, &scope)?;
    let verb = if is_new { "add" } else { "change" };
    crate::scope_cli::commit(root, &format!("scope: {verb} {}", scope.id))
        .map_err(|e| e.to_string())?;
    let others = scope::load_all(root);
    Ok(scope
        .change_overlaps(&others)
        .into_iter()
        .map(|(other, what)| {
            format!("{what} overlap with the scope `{other}`. That is safe, but usually a mistake.")
        })
        .collect())
}

/// One child of a folder, for the picker.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct TreeNode {
    /// Repository-relative path.
    pub path: String,
    pub name: String,
    pub is_dir: bool,
    pub files: usize,
}

/// The children of `dir` (`""` = the top of the repository) in `HEAD`'s tree.
pub fn tree(root: &Path, dir: &str) -> Result<Vec<TreeNode>, String> {
    let dir = scope::normalize_path(dir);
    Ok(crate::gitread::head_tree_children(root, &dir)?
        .into_iter()
        .map(|c| TreeNode {
            path: if dir.is_empty() {
                c.name.clone()
            } else {
                format!("{dir}/{}", c.name)
            },
            name: c.name,
            is_dir: c.is_dir,
            files: c.files,
        })
        .collect())
}

/// A folder the words point at.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Suggestion {
    pub path: String,
    pub files: usize,
    /// Why it matched, in plain words.
    pub reason: String,
    /// `change`, `read` (suggested placement; the person decides).
    pub tier: String,
}

const STOP_WORDS: &[&str] = &[
    "the", "and", "for", "with", "that", "this", "from", "into", "code", "all", "any", "are",
    "its", "our", "can", "add", "fix", "new", "use", "work", "part", "about", "make", "need",
    "needs", "should", "would", "when", "where", "what", "which", "files", "file", "folder",
    "folders", "stuff",
];

fn words_of(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in text.split(|c: char| !c.is_ascii_alphanumeric()) {
        let w = raw.to_ascii_lowercase();
        if w.len() < 3 || STOP_WORDS.contains(&w.as_str()) {
            continue;
        }
        let w = match w.strip_suffix('s') {
            Some(stem) if stem.len() >= 3 && !w.ends_with("ss") => stem.to_string(),
            _ => w,
        };
        if !out.contains(&w) {
            out.push(w);
        }
    }
    out
}

/// Folders of `HEAD` whose names match the words of `text`, best first: the first three are
/// suggested as "may change", the rest as "can read". Deterministic; no model is called.
pub fn suggest(root: &Path, text: &str) -> Result<Vec<Suggestion>, String> {
    let words = words_of(text);
    if words.is_empty() {
        return Ok(Vec::new());
    }
    let paths = crate::gitread::head_paths(root)?;
    let mut dirs: HashMap<String, usize> = HashMap::new();
    for p in &paths {
        let mut end = 0;
        while let Some(i) = p[end..].find('/') {
            end += i;
            *dirs.entry(p[..end].to_string()).or_insert(0) += 1;
            end += 1;
        }
    }
    // (score, files, path, matched words)
    let mut scored: Vec<(usize, usize, String, Vec<String>)> = Vec::new();
    for (dir, files) in &dirs {
        let lower = dir.to_ascii_lowercase();
        let mut parts = lower.split('/').collect::<Vec<_>>();
        let last = parts.pop().unwrap_or("");
        let mut score = 0usize;
        let mut matched: Vec<String> = Vec::new();
        for w in &words {
            let in_last = if last == w {
                3
            } else if last.contains(w.as_str()) {
                2
            } else {
                0
            };
            let in_parents = parts.iter().any(|p| *p == w);
            if in_last > 0 || in_parents {
                score += in_last + usize::from(in_parents);
                matched.push(w.clone());
            }
        }
        // A folder only matches by its own name; a parent that matched is already a candidate.
        if score > 0 && matched.iter().any(|w| last.contains(w.as_str())) {
            scored.push((score, *files, dir.clone(), matched));
        }
    }
    scored.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.2.split('/').count().cmp(&b.2.split('/').count()))
            .then_with(|| a.2.cmp(&b.2))
    });
    let mut chosen: Vec<(usize, usize, String, Vec<String>)> = Vec::new();
    for c in scored {
        if chosen
            .iter()
            .any(|k| c.2.starts_with(&format!("{}/", k.2)) || k.2.starts_with(&format!("{}/", c.2)))
        {
            continue;
        }
        chosen.push(c);
        if chosen.len() >= 8 {
            break;
        }
    }
    Ok(chosen
        .into_iter()
        .enumerate()
        .map(|(i, (_, files, path, matched))| Suggestion {
            reason: format!(
                "The folder name matches '{}' · {} file{}",
                matched.join("', '"),
                files,
                if files == 1 { "" } else { "s" }
            ),
            path,
            files,
            tier: if i < 3 { "change" } else { "read" }.to_string(),
        })
        .collect())
}

/// Rewrite a validation problem in the window's words ("scope", never the file's field names).
pub fn plain_problem(text: &str) -> String {
    text.replace("`change`", "the folders PRISM may change")
        .replace("`read`", "the folders it can read")
        .replace("`build`", "the folders kept for the checks")
        .replace("build_files", "the file names kept everywhere")
        .replace("ticket folder", "each ticket's folder")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_drop_filler_and_plurals() {
        assert_eq!(
            words_of("The USB serial drivers for adapters"),
            vec!["usb", "serial", "driver", "adapter"]
        );
    }

    #[test]
    fn problems_use_plain_words() {
        let p = plain_problem("A scope needs at least one path PRISM may change (`change`)");
        assert!(!p.contains('`'), "{p}");
    }
}
