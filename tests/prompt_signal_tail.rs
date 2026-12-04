//! Prompt audit guarantees, checked on the rendered text of every agent prompt (the factory
//! markdown, rendered the way a dispatch renders it): the signal contract is the LAST thing a
//! model reads, and no prompt names a `prism` command the agents are not allowed to run.

use prism_core::prompts::{self, row, Data};

#[path = "support/tempdir.rs"]
mod tempdir;

fn workspace() -> std::path::PathBuf {
    let root = tempdir::registered(format!(
        "prism-signal-tail-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&root).unwrap();
    prompts::ensure_files(&root);
    root
}

fn ticket(d: Data) -> Data {
    d.set("ticket.id", "T03")
        .set("ticket.title", "Open a PDF")
        .set("project.summary", "A PDF viewer")
        .set("domain_profile", "ui_ux_app")
        .set("layers", "core, ui")
        .set("description", "Open and render a file")
        .list("criteria", vec!["A file opens".to_string()])
        .set("owned_paths", "`ui/src/open.ts`")
        .set("spec_path", "docs/PRD.md")
        .set("thread", "")
        .set("scratch", "/tmp/scratch/T03")
        .set("nav", "true")
        .set("nav_bin", "/usr/local/bin/prism")
        .set("agent_spec", "You are an engineer.")
        .set("regress_target", "implement")
}

fn planner(restricted: bool) -> Data {
    ticket(Data::new())
        .flag("is_ticket", true)
        .flag("is_restricted", restricted)
        .set("subject.id", "T03")
        .set("subject.title", "Open a PDF")
        .set("kind", "step_cap")
        .set("reason", "Step cap reached")
        .set("current_state", "implement")
        .set("state_ids", "implement, perform_qa")
        .set("attempt", "1")
        .set("max_attempts", "3")
        .set("planner_guidance", "Cut slices small.")
        .set("layers", "core, ui")
        .set("output_layers", "ui")
        .rows(
            "milestones",
            vec![row([
                ("id", "m1".to_string()),
                ("version", "v0.1.0".to_string()),
                ("requires", "T03".to_string()),
                ("passed", String::new()),
            ])],
        )
        .rows(
            "tickets",
            vec![row([
                ("id", "T03".to_string()),
                ("status", "blocked".to_string()),
                ("human", String::new()),
                ("milestone", "m1".to_string()),
                ("deps", String::new()),
                ("title", "Open a PDF".to_string()),
            ])],
        )
}

/// Every agent prompt as `(name, rendered text)`.
fn agent_prompts() -> Vec<(&'static str, String)> {
    let ws = workspace();
    let r = |name: &str, d: &Data| prompts::render(&ws, name, d);
    let mut out = Vec::new();
    for (label, role, review) in [
        ("slice implement", "implement", false),
        ("slice review", "qa", true),
    ] {
        let d = ticket(Data::new())
            .set("state.id", "implement")
            .set("state.label", "State")
            .set("role", role)
            .flag("is_review", review)
            .flag("can_regress", review)
            .set("required_commands", "cargo test");
        out.push((label, r("slice/frame", &d)));
    }
    let d = Data::new()
        .set("ticket.id", "T03")
        .set("ticket.title", "Open a PDF")
        .set("state.id", "implement")
        .set("state.label", "State")
        .set("role", "implement")
        .flag("has_updates", true)
        .set("updates", "QA: fix the open dialog")
        .set("regress_target", "implement")
        .set("scratch", "/tmp/scratch/T03");
    out.push(("slice resume", r("slice/resume", &d)));
    let d = Data::new()
        .set("attempt", "1")
        .set("max_attempts", "3")
        .set("state.id", "implement")
        .flag("no_signal", true)
        .set("output", "All green.")
        .set("regress_target", "implement");
    out.push(("harness retry", r("notes/harness-retry", &d)));
    let d = Data::new()
        .set("milestone.id", "m1")
        .set("milestone.version", "v0.1.0")
        .set("milestone.label", "Open a PDF")
        .set("domain_profile", "ui_ux_app")
        .set("project.summary", "A PDF viewer")
        .set("required_tickets", "T01, T03")
        .set("spec_path", "docs/PRD.md")
        .set("commit_sha", "b6b0fbb")
        .set("required_commands", "cargo test")
        .set("thread", "")
        .set("scratch", "/tmp/scratch/m1")
        .set("agent_spec", "Verify the flows.");
    out.push(("milestone verify", r("milestone/verify", &d)));
    out.push((
        "acceptance walkthrough",
        r(
            "acceptance/walkthrough",
            &Data::new()
                .set("project.summary", "A PDF viewer")
                .set("spec_path", "docs/PRD.md")
                .set("scratch", "/tmp/scratch/acceptance"),
        ),
    ));
    out.push(("planner pass", r("planner/intervention", &planner(false))));
    out.push((
        "planner pass restricted",
        r("planner/intervention", &planner(true)),
    ));
    out.push((
        "bridge tool protocol",
        r("bridge/tool-protocol", &Data::new()),
    ));
    out
}

fn non_empty_tail(text: &str, n: usize) -> Vec<&str> {
    let mut lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let keep = lines.len().saturating_sub(n);
    lines.split_off(keep)
}

#[test]
fn every_agent_prompt_ends_with_the_signal_instruction() {
    for (name, text) in agent_prompts() {
        assert!(
            !text.contains("[[missing prompt template"),
            "{name}: template missing"
        );
        if name == "bridge tool protocol" {
            // The bridge appends the tool list after this text, so the heading is not part of it.
            let body = text.split("## Available Tools").next().unwrap();
            let tail = non_empty_tail(body, 1).join("\n");
            assert!(
                tail.contains("JSON signal line"),
                "{name} ends with: {tail}"
            );
            continue;
        }
        let tail = non_empty_tail(&text, 6).join("\n");
        assert!(
            tail.contains("{\"signal\":"),
            "{name}: the last lines carry no JSON signal contract:\n{tail}"
        );
    }
}

/// The `prism` subcommands the agent allowlist in `src/permissions.rs` permits: exactly the
/// prefixes `nav::allow_prefixes` adds (`prism nav` and `prism context`).
fn allowed_subcommands() -> Vec<String> {
    let cfg = prism_core::nav::NavConfig::default();
    let mut subs: Vec<String> = prism_core::nav::allow_prefixes(&cfg)
        .iter()
        .filter_map(|p| p.rsplit(' ').next().map(str::to_string))
        .collect();
    subs.sort();
    subs.dedup();
    subs
}

#[test]
fn no_agent_prompt_names_a_prism_command_outside_the_agent_allowlist() {
    let allowed = allowed_subcommands();
    assert_eq!(
        allowed,
        vec!["context", "nav"],
        "allowlist changed: {allowed:?}"
    );
    for (name, text) in agent_prompts() {
        for (i, _) in text.match_indices("prism ") {
            let before = &text[..i];
            // A `prism <word>` is a command in code ticks or quotes, not in a sentence.
            if !(before.ends_with('`') || before.ends_with('"')) {
                continue;
            }
            let sub = text[i + 6..]
                .split(|c: char| !c.is_ascii_alphabetic())
                .next()
                .unwrap_or("");
            if sub.is_empty() {
                continue;
            }
            assert!(
                allowed.iter().any(|a| a == sub),
                "{name} mentions `prism {sub}`, which is not on the agent allowlist"
            );
        }
    }
}
