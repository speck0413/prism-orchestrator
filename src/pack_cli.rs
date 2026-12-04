//! `prism pack list | approve <id> | call <id> <message>`.
//!
//! Approval is a person's act: `approve` shows what will be trusted and asks on a terminal, and it
//! refuses when there is none (an agent's shell has none), so an AI cannot approve a pack it
//! wrote. The app's Approve button calls [`crate::packs::TrustStore::approve`] directly.

use crate::cli::CliError;
use crate::packs::{self, PackSession, Trust, TrustStore};
use std::io::{BufRead, IsTerminal, Write};
use std::path::Path;

const USAGE: &str = "expected `prism pack list`, `prism pack approve <id>` or `prism pack call <id> <describe|detect|digest|run> [json]` (add `--workspace <path>` for another project)";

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
