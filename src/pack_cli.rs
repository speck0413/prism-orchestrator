//! `prism pack list | approve <id> | call <id> <message> | run <id> <tool> <args> | check <folder>`.
//!
//! Approval is a person's act: `approve` shows what will be trusted and asks on a terminal, and it
//! refuses when there is none (an agent's shell has none), so an AI cannot approve a pack it
//! wrote. The app's Approve button calls [`crate::packs::TrustStore::approve`] directly.

use crate::cli::CliError;
use crate::packs::{self, PackSession, Trust, TrustStore};
use std::io::{BufRead, IsTerminal, Write};
use std::path::Path;

const USAGE: &str = "expected `prism pack list`, `prism pack approve <id>`, `prism pack run <id> <tool> [args...]`, `prism pack install <id> [--param name=value]...`, `prism pack check <folder>` or `prism pack call <id> <describe|detect|digest|run> [json]` (add `--workspace <path>` for another project)";

fn fail(message: impl Into<String>) -> CliError {
    CliError::RunControl(message.into())
}

fn store() -> Result<TrustStore, CliError> {
    TrustStore::standard().ok_or_else(|| fail("cannot find your user folder to keep approvals in"))
}

pub fn run(args: &[&str], cwd: &Path) -> Result<String, CliError> {
    let mut root = cwd.to_path_buf();
    let mut rest: Vec<&str> = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if *a == "--workspace" {
            match it.next() {
                Some(p) => root = cwd.join(p),
                None => return Err(CliError::Usage(USAGE.into())),
            }
        } else {
            rest.push(a);
        }
    }
    let found = packs::discover_standard(Some(&root));
    match rest.as_slice() {
        ["list"] => {
            let store = store().ok();
            let mut out = String::new();
            if found.packs.is_empty() {
                out.push_str("No add-on packs are installed.\n");
            }
            for p in &found.packs {
                let state = match store.as_ref().map(|s| s.check(p)) {
                    Some(Trust::Trusted) => "approved",
                    Some(Trust::Changed { .. }) => "changed since approved: needs approval",
                    _ => "not approved yet",
                };
                out.push_str(&format!(
                    "{} {} ({:?}, {state})\n",
                    p.id, p.version, p.source
                ));
            }
            for problem in &found.problems {
                out.push_str(&format!("problem: {problem}\n"));
            }
            Ok(out)
        }
        ["approve", id] => {
            let pack = found.get(id).ok_or_else(|| {
                fail(format!(
                    "no pack `{id}` found; `prism pack list` shows them"
                ))
            })?;
            if !std::io::stdin().is_terminal() {
                return Err(fail(
                    "approving a pack is a person's decision: run this in a terminal yourself, or press Approve in Settings",
                ));
            }
            let hash = packs::pack_hash(&pack.dir).map_err(|e| fail(e.to_string()))?;
            println!(
                "Pack `{}` {} in {}\nSHA-256 {hash}\nIt will be able to run code on this computer as you. Read what is in that folder first.\nType `yes` to approve exactly this content: ",
                pack.id,
                pack.version,
                pack.dir.display()
            );
            let _ = std::io::stdout().flush();
            let mut line = String::new();
            std::io::stdin()
                .lock()
                .read_line(&mut line)
                .map_err(|e| fail(e.to_string()))?;
            if line.trim() != "yes" {
                return Ok("Not approved.\n".into());
            }
            let entry = store()?.approve(pack).map_err(|e| fail(e.to_string()))?;
            Ok(format!("Approved `{}` ({}).\n", entry.id, entry.sha256))
        }
        ["install", id, params @ ..] => {
            let mut pairs: Vec<String> = Vec::new();
            let mut it = params.iter();
            while let Some(a) = it.next() {
                match (*a, it.next()) {
                    ("--param", Some(pair)) => pairs.push((*pair).to_string()),
                    _ => return Err(CliError::Usage(USAGE.into())),
                }
            }
            let values = crate::workflow::params_from_pairs(&pairs).map_err(fail)?;
            let done = crate::pack_install::install(&root, id, &values).map_err(fail)?;
            Ok(done.text(id))
        }
        ["check", folder] => {
            let report = crate::pack_check::check(&cwd.join(folder));
            if report.passed() {
                Ok(report.text())
            } else {
                Err(fail(report.text()))
            }
        }
        ["run", rest @ ..] => {
            let out = run_tool(rest, cwd);
            if out.code == 0 {
                Ok(out.stdout)
            } else {
                Err(fail(out.stderr))
            }
        }
        ["call", id, message, input @ ..] => {
            let pack = found
                .get(id)
                .ok_or_else(|| fail(format!("no pack `{id}` found")))?
                .clone();
            let input: serde_json::Value = match input.first() {
                Some(raw) => serde_json::from_str(raw)
                    .map_err(|e| fail(format!("input is not JSON: {e}")))?,
                None => serde_json::json!({}),
            };
            let mut session = PackSession::new(pack, store()?);
            let reply = session.call(message, &input);
            for card in session.take_cards() {
                let _ = packs::post_card(&root, &card);
            }
            match reply {
                Ok(v) => Ok(format!(
                    "{}\n",
                    serde_json::to_string_pretty(&v).unwrap_or_default()
                )),
                Err(why) => Ok(format!(
                    "The pack gave no answer, so the default applies: {why:?}\n"
                )),
            }
        }
        _ => Err(CliError::Usage(USAGE.into())),
    }
}

/// What `prism pack run <pack> <tool> [args...]` prints and exits with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolOutcome {
    pub stdout: String,
    pub stderr: String,
    pub code: i32,
}

/// Run one tool of a pack: `args` is `<pack> <tool> [args...]`, passed on as they are (a tool's own
/// `--flags` are never read as PRISM's). The request carries `cwd` (the folder the tool works in:
/// the project or a ticket's folder) and the caller's `PRISM_*` variables; the pack itself runs in
/// its own folder. A reply with `exit_code`, `stdout` and `stderr` is printed as such and the
/// process exits with `exit_code`, so a tool can sit in a gate command or in
/// `eval "$(prism pack run <pack> <tool>)"`. Any other reply is printed as JSON. A pack that is not
/// approved, or does not have the tool, exits 2 with a plain sentence.
pub fn run_tool(args: &[&str], cwd: &Path) -> ToolOutcome {
    let refuse = |message: String| ToolOutcome {
        stdout: String::new(),
        stderr: format!("{message}\n"),
        code: 2,
    };
    let [id, tool, tool_args @ ..] = args else {
        return refuse("expected `prism pack run <pack> <tool> [args...]`".into());
    };
    let found = packs::discover_standard(Some(cwd));
    let Some(pack) = found.get(id).cloned() else {
        return refuse(format!(
            "no pack `{id}` found; `prism pack list` shows them"
        ));
    };
    let Some(store) = TrustStore::standard() else {
        return refuse("cannot find your user folder to keep approvals in".into());
    };
    let request = prism_pack_sdk::RunRequest {
        tool: (*tool).to_string(),
        args: tool_args.iter().map(|a| a.to_string()).collect(),
        cwd: cwd.display().to_string(),
        env: std::env::vars()
            .filter(|(k, _)| k.starts_with("PRISM_"))
            .collect(),
    };
    let mut session = PackSession::new(pack, store);
    let reply = session.call("run", &serde_json::to_value(&request).unwrap_or_default());
    for card in session.take_cards() {
        let _ = packs::post_card(cwd, &card);
    }
    match reply {
        Ok(v) => {
            let text = |k: &str| v.get(k).and_then(|x| x.as_str()).map(str::to_string);
            match v.get("exit_code").and_then(|c| c.as_i64()) {
                Some(code) if v.get("stdout").is_some() || v.get("stderr").is_some() => {
                    ToolOutcome {
                        stdout: text("stdout").unwrap_or_default(),
                        stderr: text("stderr").unwrap_or_default(),
                        code: code as i32,
                    }
                }
                _ => ToolOutcome {
                    stdout: format!("{}\n", serde_json::to_string_pretty(&v).unwrap_or_default()),
                    stderr: String::new(),
                    code: 0,
                },
            }
        }
        Err(packs::UseDefault::Unsupported) => {
            refuse(format!("the add-on `{id}` has no tool `{tool}`"))
        }
        Err(packs::UseDefault::NotApproved) => refuse(format!(
            "the add-on `{id}` is not approved (or changed since): a person approves it in Settings or with `prism pack approve {id}`"
        )),
        Err(why) => refuse(format!("the add-on `{id}` gave no answer: {why:?}")),
    }
}
