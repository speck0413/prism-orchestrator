//! The configuration says what is true: Claude Code is the default everywhere, and settings no
//! harness reads (`skills`, `mcp_servers`) are reported as unused instead of active.

mod phase4_support;

use phase4_support::*;
use prism_core::cli::run_cli;
use prism_core::{default_starter_config, PrismConfig};
use std::fs;
use std::path::Path;

#[test]
fn the_starter_config_and_the_repository_config_default_to_claude_code() {
    assert_eq!(default_starter_config().harness.active, "claude");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("prism.config.toml");
    let config = PrismConfig::load_from_file(&root).unwrap();
    assert_eq!(config.harness.active, "claude");
    assert!(
        config.harness.skills.is_empty() && config.harness.mcp_servers.is_empty(),
        "the repository's own config does not list tools nothing uses"
    );
}

#[test]
fn doctor_warns_that_skills_and_mcp_servers_are_configured_but_unused() {
    let repo = init_workspace(
        "honest-doctor",
        &Cfg::default(),
        "implement",
        &[("T01", &[])],
        None,
    );
    let doctor =
        |repo: &Path| run_cli(["doctor", "--workspace", repo.to_str().unwrap()], repo).unwrap();
    assert!(!doctor(&repo).contains("does not pass"));
    let path = repo.join("prism.config.toml");
    let mut text = fs::read_to_string(&path).unwrap();
    text = text.replacen(
        "[harness]\n",
        "[harness]\nskills = [\"grill-me\"]\nmcp_servers = [\"filesystem\"]\n",
        1,
    );
    fs::write(&path, text).unwrap();
    let text = doctor(&repo);
    assert!(
        text.contains("skills lists grill-me") && text.contains("mcp_servers lists filesystem"),
        "{text}"
    );
    assert!(text.contains("does not pass"), "{text}");
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn doctor_warns_about_paths_that_differ_only_by_letter_case() {
    let repo = init_workspace(
        "honest-case",
        &Cfg::default(),
        "implement",
        &[("T01", &[])],
        None,
    );
    let doctor =
        |repo: &Path| run_cli(["doctor", "--workspace", repo.to_str().unwrap()], repo).unwrap();
    assert!(!doctor(&repo).contains("letter case"));
    fs::create_dir_all(repo.join("include")).unwrap();
    fs::write(repo.join("include/Foo.h"), "a").unwrap();
    fs::write(repo.join("include/foo.h"), "b").unwrap();
    // A case-insensitive filesystem cannot hold both: nothing to check there.
    if fs::read_to_string(repo.join("include/Foo.h")).unwrap() == "a" {
        run_git(&repo, &["add", "."]);
        run_git(&repo, &["commit", "-q", "-m", "two spellings"]);
        let text = doctor(&repo);
        assert!(
            text.contains("1 pair(s) of files differ only by letter case")
                && text.contains("include/Foo.h  and  include/foo.h"),
            "{text}"
        );
    }
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn the_documented_optional_settings_in_the_template_parse() {
    let text = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("prism.config.toml"))
        .unwrap();
    let (head, tail) = text
        .split_once("# --- Model escalation and prices")
        .unwrap();
    let tail = tail.split_once("# --- Alternative").unwrap().0;
    // Uncomment the setting lines of that closing section; prose lines stay comments.
    let mut uncommented = String::new();
    let mut overrides = String::new();
    for line in tail.lines() {
        if let Some(rest) = line.strip_prefix("#   ") {
            overrides.push_str(rest);
            overrides.push('\n');
        } else if let Some(rest) = line.strip_prefix("# ") {
            let is_setting = rest.starts_with('[')
                || rest
                    .split_once(" = ")
                    .is_some_and(|(k, _)| k.chars().all(|c| c.is_ascii_lowercase() || c == '_'));
            if is_setting {
                uncommented.push_str(rest);
                uncommented.push('\n');
            }
        }
    }
    let config: PrismConfig = toml::from_str(&format!("{head}\n{uncommented}")).unwrap();
    assert_eq!(config.ladders["claude"].len(), 3);
    assert_eq!(config.escalation_config().max_promotions_per_ticket, 1);
    assert_eq!(config.runner_config().max_qa_rounds, 3);
    let prices = prism_core::pricing::parse_overrides(&overrides).unwrap();
    assert!(prices["anthropic"].contains_key("claude-opus-5-5"));
}

#[test]
fn the_claude_call_defaults_to_owned_and_claude_codes_own_is_opt_out() {
    use prism_core::ClaudeCall;
    assert_eq!(
        default_starter_config().harness.claude_call,
        ClaudeCall::Owned
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("prism.config.toml");
    let config = PrismConfig::load_from_file(&root).unwrap();
    assert_eq!(config.harness.claude_call, ClaudeCall::Owned);
    let text = fs::read_to_string(&root).unwrap();
    let stock = text.replacen("claude_call = \"owned\"", "claude_call = \"default\"", 1);
    let config: PrismConfig = toml::from_str(&stock).unwrap();
    assert_eq!(config.harness.claude_call, ClaudeCall::Default);
    let unset = text.replacen("claude_call = \"owned\"\n", "", 1);
    let config: PrismConfig = toml::from_str(&unset).unwrap();
    assert_eq!(
        config.harness.claude_call,
        ClaudeCall::Owned,
        "an old config without the key gets owned"
    );
}
