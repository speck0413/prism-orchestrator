//! Commands with an optional per-command timeout.
//!
//! In every command list (gate commands, required commands, setup commands, scaffold and
//! workflow files) an entry is either a plain string or a table
//! `{ command = "...", timeout_secs = N }`. Lists stay `Vec<String>` inside PRISM: a table entry
//! becomes the string `[timeout Ns] command`, and [`parse`] splits it again where the command is
//! run. A plain string can carry the same prefix.

use serde::{Deserialize, Deserializer};

const PREFIX: &str = "[timeout ";

/// The string form of `command` with an optional timeout.
pub fn encode(command: &str, timeout_secs: Option<u64>) -> String {
    match timeout_secs.filter(|s| *s > 0) {
        Some(secs) => format!("{PREFIX}{secs}s] {}", command.trim()),
        None => command.to_string(),
    }
}

/// Split an entry into its timeout override (seconds) and the shell command.
pub fn parse(entry: &str) -> (Option<u64>, &str) {
    let trimmed = entry.trim_start();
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
            Entry::Spec(s) => encode(&s.command, s.timeout_secs),
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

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
