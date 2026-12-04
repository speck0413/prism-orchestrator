//! Commands with an optional per-command timeout.
//!
//! In every command list (gate commands, required commands, setup commands, scaffold and
//! workflow files) an entry is either a plain string or a table
//! `{ command = "...", timeout_secs = N }`. Lists stay `Vec<String>` inside PRISM: a table entry
//! becomes the string `[timeout Ns] command`, and [`parse`] splits it again where the command is
//! run. A plain string can carry the same prefix.

use serde::{Deserialize, Deserializer};

const PREFIX: &str = "[timeout ";
const HEAVY_PREFIX: &str = "[heavy]";
const LOGS_PREFIX: &str = "[logs ";

/// The string form of `command` with an optional timeout.
pub fn encode(command: &str, timeout_secs: Option<u64>) -> String {
    match timeout_secs.filter(|s| *s > 0) {
        Some(secs) => format!("{PREFIX}{secs}s] {}", command.trim()),
        None => command.to_string(),
    }
}

/// The string form of `command` with an optional timeout and the `heavy` flag (the command takes
/// a heavy-command slot, see `[runner] max_parallel_heavy`).
pub fn encode_with(command: &str, timeout_secs: Option<u64>, heavy: bool) -> String {
    let inner = encode(command, timeout_secs);
    if heavy {
        format!("{HEAVY_PREFIX} {inner}")
    } else {
        inner
    }
}

/// The string form of `command` with the files the tool writes its own logs to (`logs = [...]`,
/// relative to the worktree; globs allowed).
pub fn encode_logs(entry: String, logs: &[String]) -> String {
    let logs: Vec<&str> = logs
        .iter()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .collect();
    if logs.is_empty() {
        return entry;
    }
    let (heavy, rest) = match entry.strip_prefix(HEAVY_PREFIX) {
        Some(rest) => (HEAVY_PREFIX, rest.trim_start()),
        None => ("", entry.as_str()),
    };
    format!("{heavy} {LOGS_PREFIX}{}] {rest}", logs.join("|"))
        .trim_start()
        .to_string()
}

/// The log paths or globs an entry names.
pub fn logs_of(entry: &str) -> Vec<&str> {
    let mut trimmed = entry.trim_start();
    if let Some(rest) = trimmed.strip_prefix(HEAVY_PREFIX) {
        trimmed = rest.trim_start();
    }
    match trimmed
        .strip_prefix(LOGS_PREFIX)
        .and_then(|rest| rest.split_once(']'))
    {
        Some((list, _)) => list.split('|').collect(),
        None => Vec::new(),
    }
}

/// Whether the entry carries the `heavy` flag (`{ command = "...", heavy = true }`).
pub fn is_flagged_heavy(entry: &str) -> bool {
    entry.trim_start().starts_with(HEAVY_PREFIX)
}

/// Split an entry into its timeout override (seconds) and the shell command.
pub fn parse(entry: &str) -> (Option<u64>, &str) {
    let mut trimmed = entry.trim_start();
    let mut had_heavy = false;
    if let Some(rest) = trimmed.strip_prefix(HEAVY_PREFIX) {
        trimmed = rest.trim_start();
        had_heavy = true;
    }
    if let Some(rest) = trimmed.strip_prefix(LOGS_PREFIX) {
        if let Some((_, rest)) = rest.split_once(']') {
            trimmed = rest.trim_start();
            had_heavy = true;
        }
    }
    if let Some(rest) = trimmed.strip_prefix(PREFIX) {
        if let Some((secs, command)) = rest.split_once(']') {
            if let Some(n) = secs
                .trim()
                .strip_suffix('s')
                .and_then(|n| n.trim().parse::<u64>().ok())
                .filter(|n| *n > 0)
            {
                return (Some(n), command.trim());
            }
        }
    }
    if had_heavy {
        return (None, trimmed.trim());
    }
    (None, entry)
}

/// The shell command of an entry, without any timeout prefix.
pub fn command_of(entry: &str) -> &str {
    parse(entry).1
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Entry {
    Text(String),
    Spec(Spec),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Spec {
    command: String,
    #[serde(default)]
    timeout_secs: Option<u64>,
    #[serde(default)]
    heavy: bool,
    #[serde(default)]
    logs: Vec<String>,
}

/// `deserialize_with` for a command list: strings and `{ command, timeout_secs }` tables.
pub fn de_commands<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: Deserializer<'de>,
{
    let entries = Vec::<Entry>::deserialize(deserializer)?;
    Ok(entries
        .into_iter()
        .map(|e| match e {
            Entry::Text(t) => t,
            Entry::Spec(s) => {
                encode_logs(encode_with(&s.command, s.timeout_secs, s.heavy), &s.logs)
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heavy_flag_round_trips_and_is_stripped_from_the_command() {
        let e = encode_with("npm run suite", Some(60), true);
        assert!(is_flagged_heavy(&e));
        assert_eq!(parse(&e), (Some(60), "npm run suite"));
        let e = encode_with("npm run suite", None, true);
        assert_eq!(parse(&e), (None, "npm run suite"));
        assert_eq!(command_of(&e), "npm run suite");
        assert!(!is_flagged_heavy("npm run suite"));
    }

    #[test]
    fn a_table_entry_can_carry_the_heavy_flag() {
        #[derive(serde::Deserialize)]
        struct Cfg {
            #[serde(deserialize_with = "de_commands")]
            commands: Vec<String>,
        }
        let cfg: Cfg = toml::from_str(
            "commands = [\"plain\", { command = \"make slow\", heavy = true, timeout_secs = 90 }]",
        )
        .unwrap();
        assert!(!is_flagged_heavy(&cfg.commands[0]));
        assert!(is_flagged_heavy(&cfg.commands[1]));
        assert_eq!(parse(&cfg.commands[1]), (Some(90), "make slow"));
    }

    #[test]
    fn a_table_entry_names_the_logs_its_tool_writes() {
        #[derive(serde::Deserialize)]
        struct Cfg {
            #[serde(deserialize_with = "de_commands")]
            commands: Vec<String>,
        }
        let cfg: Cfg = toml::from_str(
            "commands = [{ command = \"make sim\", logs = [\"xrun.log\", \"out/*.log\"], timeout_secs = 90, heavy = true }]",
        )
        .unwrap();
        let e = &cfg.commands[0];
        assert_eq!(logs_of(e), vec!["xrun.log", "out/*.log"]);
        assert_eq!(parse(e), (Some(90), "make sim"));
        assert!(is_flagged_heavy(e));
        assert_eq!(command_of(e), "make sim");
    }

    #[test]
    fn encode_and_parse_round_trip() {
        let e = encode("cargo test", Some(3600));
        assert_eq!(e, "[timeout 3600s] cargo test");
        assert_eq!(parse(&e), (Some(3600), "cargo test"));
        assert_eq!(parse("cargo test"), (None, "cargo test"));
        assert_eq!(encode("x", None), "x");
        assert_eq!(parse("[timeout abc] x"), (None, "[timeout abc] x"));
    }
}
