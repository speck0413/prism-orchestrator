//! Configuration fingerprints: a stable hash of everything that shaped a dispatch (the prompt
//! files it read, the MCP set, the state machine, harness, model and PRISM version), so runs can
//! be compared like for like.
//!
//! The hash is FNV-1a 64-bit written by hand: `std`'s `DefaultHasher` is not stable across Rust
//! versions, and a fingerprint must mean the same thing next year.

use serde::{Deserialize, Serialize};

use crate::config::PrismConfig;

pub(crate) const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
pub(crate) const FNV_PRIME_64: u64 = 0x0000_0100_0000_01b3;

/// FNV-1a 64-bit of `bytes`.
pub fn fnv1a64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(FNV_OFFSET_BASIS, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(FNV_PRIME_64)
    })
}

/// FNV-1a 64-bit of `text` as 16 lowercase hex characters.
pub fn hash_hex(text: &str) -> String {
    format!("{:016x}", fnv1a64(text.as_bytes()))
}

/// Hash of file content, with CRLF normalised to LF first.
pub fn hash_content(text: &str) -> String {
    hash_hex(&text.replace("\r\n", "\n"))
}

/// One prompt or agent file a dispatch read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptFileHash {
    pub path: String,
    pub hash: String,
    /// `"default"`, `"modified"` or `"custom"`.
    pub status: String,
}

/// What an event records about the configuration that produced a dispatch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigRecord {
    pub fingerprint: String,
    pub prompts: String,
    pub mcp: String,
    pub state_machine: String,
    /// The full per-file map; only on `run_config` events.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<PromptFileHash>,
    /// The optional prompt pieces this dispatch showed (`setup`, `rework`, `resume`, ...;
    /// see [`crate::prompts::mark_shown`]), for retrospectives. Not part of the fingerprint.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shown: Vec<String>,
}

/// Hash of the sorted (relative path, content hash) pairs.
pub fn prompts_hash(files: &[PromptFileHash]) -> String {
    let mut pairs: Vec<(&str, &str)> = files
        .iter()
        .map(|f| (f.path.as_str(), f.hash.as_str()))
        .collect();
    pairs.sort_unstable();
    pairs.dedup();
    let mut text = String::new();
    for (path, hash) in pairs {
        text.push_str(path);
        text.push('\t');
        text.push_str(hash);
        text.push('\n');
    }
    hash_hex(&text)
}

/// Hash of the sorted MCP servers plus `claude_lean` and the sorted `claude_tools`.
pub fn mcp_hash(config: &PrismConfig) -> String {
    let mut servers = config.harness.mcp_servers.clone();
    servers.sort();
    let mut tools = config.harness.claude_tools.clone();
    tools.sort();
    let mut text = format!(
        "mcp_servers={}\nclaude_lean={}\nclaude_tools={}\n",
        servers.join(","),
        config.harness.claude_lean,
        tools.join(",")
    );
    // Only when set, so the hash of an unchanged configuration stays the same.
    if config.harness.claude_call == crate::config::ClaudeCall::Owned {
        text.push_str("claude_call=owned\n");
    }
    hash_hex(&text)
}

/// Hash of the serialised implementation flow (policy and every key of every state).
pub fn state_machine_hash(config: &PrismConfig) -> String {
    // Through `Value` so map keys come out sorted whatever the struct order.
    let value = serde_json::to_value(&config.state_machines.implementation).unwrap_or_default();
    hash_hex(&value.to_string())
}

/// The record for a dispatch of `harness` + `model` that read `files`.
pub fn compute(
    config: &PrismConfig,
    harness: &str,
    model: &str,
    mut files: Vec<PromptFileHash>,
) -> ConfigRecord {
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let prompts = prompts_hash(&files);
    let mcp = mcp_hash(config);
    let state_machine = state_machine_hash(config);
    let fingerprint = hash_hex(&format!(
        "prompts={prompts}\nmcp={mcp}\nstate_machine={state_machine}\nharness={harness}\nmodel={model}\nversion={}\n",
        env!("CARGO_PKG_VERSION")
    ));
    ConfigRecord {
        fingerprint,
        prompts,
        mcp,
        state_machine,
        files,
        shown: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fnv1a_known_answers() {
        assert_eq!(hash_hex(""), "cbf29ce484222325");
        assert_eq!(hash_hex("a"), "af63dc4c8601ec8c");
        assert_eq!(hash_hex("foobar"), "85944171f73967e8");
    }

    #[test]
    fn crlf_is_normalised() {
        assert_eq!(hash_content("a\r\nb"), hash_content("a\nb"));
    }
}
