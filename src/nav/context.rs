//! `prism context show <path>[:<from>-<to>]`: print part of a file the ticket's scope may read.
//!
//! The answer is capped like every `prism nav` answer and logged to the same nav log. A path
//! outside the scope is refused with exit code 2 and the wording of `context_refused` in
//! `board/records.md`, which tells the agent how to ask for it (`scope_too_narrow`). A file that is
//! not in the ticket folder (a sparse folder) is read from Git's tree, which is the only place
//! PRISM lets Git fetch a missing file; the source line says so.

use super::{est_tokens, log_event, Outcome, DEFAULT_ANSWER_TOKENS};
use crate::process_util::command;
use std::path::{Path, PathBuf};
use std::time::Instant;

const USAGE: &str = "usage: prism context show <path>[:<from>-<to>] [--tokens n] [--scope <id>]";

fn usage(msg: &str) -> Outcome {
    Outcome {
        text: format!("{msg}\n{USAGE}\n"),
        code: 2,
    }
}

/// A path with an optional `:from-to` (or `:from`) line range.
fn split_range(arg: &str) -> (String, Option<(usize, usize)>) {
    if let Some((path, range)) = arg.rsplit_once(':') {
        let parsed = match range.split_once('-') {
            Some((a, b)) => a.parse::<usize>().ok().zip(b.parse::<usize>().ok()),
            None => range.parse::<usize>().ok().map(|a| (a, a)),
        };
        if let Some((a, b)) = parsed {
            return (path.to_string(), Some((a.max(1), b.max(a.max(1)))));
        }
    }
    (arg.to_string(), None)
}

fn git_stdout(root: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let out = command("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .ok()?;
    out.status.success().then_some(out.stdout)
}

pub fn run(args: &[&str], cwd: &Path) -> Outcome {
    let started = Instant::now();
    let mut tokens = None;
    let mut scope_arg: Option<String> = None;
    let mut positional: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i] {
            "--tokens" => {
                i += 1;
                tokens = args.get(i).and_then(|s| s.parse::<usize>().ok());
            }
            "--scope" => {
                i += 1;
                scope_arg = args.get(i).map(|s| s.to_string());
            }
            a if a.starts_with("--") => return usage(&format!("unknown option {a}")),
            a => positional.push(a),
        }
        i += 1;
    }
    let (verb, target) = match positional.as_slice() {
        ["show", target] => ("show", *target),
        [] => return usage("missing verb"),
        ["show"] => return usage("`context show` needs a path"),
        [other, ..] => return usage(&format!("unknown verb `{other}`")),
    };
    let toplevel = git_stdout(cwd, &["rev-parse", "--show-toplevel"])
        .map(|b| PathBuf::from(String::from_utf8_lossy(&b).trim()))
        .filter(|p| p.is_dir())
        .unwrap_or_else(|| cwd.to_path_buf());
    let workspace = std::env::var_os("PRISM_WORKSPACE_ROOT")
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .unwrap_or_else(|| toplevel.clone());
    let cfg = super::configured(&workspace);
    if !cfg.is_enabled() {
        return Outcome {
            text: "Code navigation is turned off for this project ([nav] enabled = false). Read the files directly.\n".into(),
            code: 2,
        };
    }
    let budget = tokens
        .or(cfg.answer_tokens)
        .unwrap_or(DEFAULT_ANSWER_TOKENS)
        .max(100);
    let (raw, range) = split_range(target);
    let path = crate::scope::normalize_path(&raw);
    if path.is_empty() || path.starts_with('/') || path.split('/').any(|p| p == "..") {
        return usage("give a path inside the repository");
    }
    let scope = scope_arg
        .or_else(|| std::env::var("PRISM_SCOPE").ok())
        .filter(|id| !id.trim().is_empty())
        .and_then(|id| crate::scope::load(&workspace, &id).ok());
    let refuse = |text: String, backend: &str, code: i32| {
        log_event(
            &workspace,
            verb,
            target,
            backend,
            0,
            est_tokens(&text),
            started,
            code,
        );
        Outcome { text, code }
    };
    if scope.as_ref().is_some_and(|s| s.tier_of(&path).is_none()) {
        let text = crate::prompts::phrase(
            &workspace,
            "board/records",
            "context_refused",
            &[("path", path.clone())],
        );
        return refuse(format!("{text}\n"), "refused", 2);
    }
    let on_disk = toplevel.join(&path);
    let (bytes, source) = if on_disk.is_file() {
        match std::fs::read(&on_disk) {
            Ok(b) => (b, "file in this folder"),
            Err(e) => return refuse(format!("cannot read {path}: {e}\n"), "error", 2),
        }
    } else if let Some(b) = git_stdout(&toplevel, &["cat-file", "blob", &format!("HEAD:{path}")]) {
        (
            b,
            "git object HEAD (not in this folder; fetched through Git)",
        )
    } else {
        return refuse(format!("No such file: {path}\n"), "none", 1);
    };
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<&str> = text.lines().collect();
    let (from, to) = range.unwrap_or((1, lines.len().max(1)));
    let from = from.min(lines.len().max(1));
    let to = to.min(lines.len());
    let mut out = format!("source: {source}; {path} has {} lines", lines.len());
    let mut used = est_tokens(&out) + 25;
    let mut shown = 0usize;
    let mut next = from;
    while next <= to {
        let line = format!("{next}\t{}", lines[next - 1]);
        let t = est_tokens(&line) + 1;
        if used + t > budget && shown > 0 {
            break;
        }
        out.push('\n');
        out.push_str(&line);
        used += t;
        shown += 1;
        next += 1;
    }
    if next <= to {
        out.push_str(&format!(
            "\n{} more lines. Ask for them with {path}:{next}-{to}.",
            to + 1 - next
        ));
    }
    out.push('\n');
    log_event(
        &workspace,
        verb,
        target,
        if source.starts_with("git") {
            "git"
        } else {
            "file"
        },
        shown,
        est_tokens(&out),
        started,
        0,
    );
    Outcome { text: out, code: 0 }
}

#[cfg(test)]
mod tests {
    use super::split_range;

    #[test]
    fn ranges_split_off_the_path() {
        assert_eq!(split_range("a/b.c:10-20"), ("a/b.c".into(), Some((10, 20))));
        assert_eq!(split_range("a/b.c:7"), ("a/b.c".into(), Some((7, 7))));
        assert_eq!(split_range("a/b.c"), ("a/b.c".into(), None));
        assert_eq!(split_range("C:/x.c"), ("C:/x.c".into(), None));
    }
}
