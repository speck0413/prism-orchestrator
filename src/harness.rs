use crate::config::{HarnessConfig, ModelEndpointConfig, ModelsConfig, PrismConfig};
use crate::state_machine::AgentSignal;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use thiserror::Error;

/// Canonical skill name registered in `prism.config.toml` and dropped into `.prism/skills/`.
pub const PRISM_CLI_SKILL_NAME: &str = "prism-orchestrator-cli";

/// Relative path under the workspace root for cached discovered models.
pub const MODELS_CACHE_REL_PATH: &str = ".prism/cache/models.json";

/// Supported pluggable coding-agent CLI harnesses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HarnessKind {
    OpenCode,
    Pi,
    Claude,
    Antigravity,
    Codex,
    Custom(String),
}

impl HarnessKind {
    /// Parse a built-in harness identifier (case-insensitive).
    pub fn from_name(name: &str) -> Result<Self, HarnessError> {
        match name.trim().to_ascii_lowercase().as_str() {
            "opencode" => Ok(Self::OpenCode),
            "pi" => Ok(Self::Pi),
            "claude" => Ok(Self::Claude),
            "antigravity" | "agy" => Ok(Self::Antigravity),
            "codex" => Ok(Self::Codex),
            other => Err(HarnessError::UnknownHarness(other.to_string())),
        }
    }

    /// Resolve a harness kind from `prism.config.toml`'s `[harness]` section.
    pub fn from_config(config: &HarnessConfig) -> Result<Self, HarnessError> {
        let normalized = config.active.trim().to_ascii_lowercase();
        if normalized == "custom" {
            let bin = config
                .binary_path
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or(HarnessError::MissingCustomBinary)?;
            return Ok(Self::Custom(bin.to_string()));
        }
        Self::from_name(&config.active)
    }

    pub fn as_str(&self) -> &str {
        match self {
            Self::OpenCode => "opencode",
            Self::Pi => "pi",
            Self::Claude => "claude",
            Self::Antigravity => "antigravity",
            Self::Codex => "codex",
            Self::Custom(_) => "custom",
        }
    }

    pub fn default_binary(&self) -> &str {
        match self {
            Self::OpenCode => "opencode",
            Self::Pi => "pi",
            Self::Claude => "claude",
            Self::Antigravity => "antigravity",
            Self::Codex => "codex",
            Self::Custom(bin) => bin.as_str(),
        }
    }
}

impl fmt::Display for HarnessKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Parameters for a single deterministic harness CLI invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarnessInvocation {
    /// Working directory where the harness runs (e.g., an isolated git worktree).
    pub working_dir: PathBuf,
    /// Prompt or task payload passed to the harness CLI.
    pub prompt: String,
    /// Optional model identifier to pass to the harness (e.g., `"claude-haiku"`).
    pub model: Option<String>,
    /// Optional path to a pre-generated PRISM CLI skill file.
    /// When `None`, `CliHarnessAdapter::invoke` automatically generates one in `working_dir`.
    pub skill_file: Option<PathBuf>,
    /// Additional environment variables forwarded to the harness process.
    pub env: Vec<(String, String)>,
    /// Harness session to continue instead of starting a fresh agent (Claude `--resume`, OpenCode
    /// `--session`, Pi `--session-id`, Codex `exec resume`, agy `--conversation`). For harnesses
    /// that create a session on demand ([`SessionSupport::ClientChosen`]) the same field names the
    /// session to create on the first dispatch. Custom harnesses ignore it.
    pub resume_session: Option<String>,
}

/// The owned call's system prompt file, relative to the workspace.
pub const CLAUDE_SYSTEM_PROMPT_REL: &str = ".prism/prompts/shared/claude-system.md";

/// Tools of an owned call for roles that edit files (author, implementer, e2e builder).
pub const OWNED_BUILDER_TOOLS: &str = "Bash,Read,Edit,Write,Grep";

/// Tools of an owned call for roles that only read (reviewers, planner, verification).
pub const OWNED_READ_ONLY_TOOLS: &str = "Bash,Read,Grep";

/// The compiled `shared/claude-system.md`.
pub fn factory_claude_system_prompt() -> String {
    crate::prompts::template_def(CLAUDE_SYSTEM_PROMPT_REL)
        .map(|d| d.default.to_string())
        .unwrap_or_default()
}

/// The `--tools` value of an owned call.
pub fn owned_role_tools(read_only: bool) -> &'static str {
    if read_only {
        OWNED_READ_ONLY_TOOLS
    } else {
        OWNED_BUILDER_TOOLS
    }
}

/// True for a dispatch whose role never edits files: slice QA (`PRISM_READ_ONLY=1`), the planner,
/// plan generation and the availability probes. Milestone checks and acceptance are reviewers
/// and are handled by the caller. Any other dispatch is a builder.
pub fn is_read_only_role(env: &[(String, String)]) -> bool {
    env.iter().any(|(k, v)| {
        (k == "PRISM_READ_ONLY" && v == "1")
            || (k == "PRISM_EXECUTION_PHASE"
                && matches!(
                    v.as_str(),
                    "planner"
                        | "plan_generation"
                        | crate::agents::PHASE_USAGE_PROBE
                        | crate::agents::PHASE_LIMIT_CROSS_CHECK
                ))
    })
}

/// The prompt of the `prism doctor --claude-call` probe.
pub const CLAUDE_CALL_PROBE_PROMPT: &str = "Reply with exactly: ok";

/// What running the probe command produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeRun {
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
}

/// Runs a probe command (the real one, or a fake in tests).
pub type ProbeRunner<'a> = &'a dyn Fn(&HarnessCommandSpec, &[u8]) -> Result<ProbeRun, String>;

/// Run a probe command for real (60 s limit).
pub fn run_probe_command(spec: &HarnessCommandSpec, stdin: &[u8]) -> Result<ProbeRun, String> {
    let mut cmd = crate::process_util::command(&spec.program);
    cmd.args(&spec.args)
        .current_dir(&spec.working_dir)
        .env("PWD", &spec.working_dir);
    for (k, v) in &spec.env {
        cmd.env(k, v);
    }
    let out = crate::process_util::run_command_isolated(
        &mut cmd,
        Some(std::time::Duration::from_secs(60)),
        Some(stdin),
    )
    .map_err(|e| format!("could not start {}: {e}", spec.program.display()))?;
    Ok(ProbeRun {
        success: out.success(),
        stdout: out.stdout.clone(),
        stderr: out.stderr.clone(),
    })
}

/// Context size above which `prism doctor --claude-call` warns, per mode (tokens).
pub const CLAUDE_CALL_WARN_OWNED: u64 = 7_000;
pub const CLAUDE_CALL_WARN_DEFAULT: u64 = 12_000;

/// The warning for a call whose context is `tokens`, or `None` when it is within the limit.
pub fn claude_context_warning(call: crate::config::ClaudeCall, tokens: u64) -> Option<String> {
    let (limit, mode) = match call {
        crate::config::ClaudeCall::Owned => (CLAUDE_CALL_WARN_OWNED, "owned"),
        crate::config::ClaudeCall::Default => (CLAUDE_CALL_WARN_DEFAULT, "default"),
    };
    (tokens > limit).then(|| {
        format!(
            "Warning: the context of one call is {tokens} tokens, above {limit} for claude_call = \"{mode}\". Something (a setting file, an MCP server, a larger prompt) is adding to it."
        )
    })
}

/// How a harness lets PRISM keep one agent session alive across dispatches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionSupport {
    /// Sessions cannot be continued; every dispatch is a fresh agent.
    None,
    /// The harness reports a session ID in its output; a later dispatch resumes it (Claude).
    Reported,
    /// The harness creates or reuses whatever session ID it is given, so PRISM chooses the ID on
    /// the first dispatch (OpenCode, Pi).
    ClientChosen,
}

/// Concrete CLI command specification built by a `HarnessAdapter`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarnessCommandSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub working_dir: PathBuf,
    pub env: Vec<(String, String)>,
}

/// Captured output and parsed structured `AgentSignal` from a harness run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarnessOutput {
    pub exit_code: Option<i32>,
    /// Agent text output. For Claude's `--output-format json` this is the envelope's `result` text.
    pub stdout: String,
    pub stderr: String,
    pub signal: AgentSignal,
    /// Real token usage reported by the harness; `None` when the harness does not report any.
    pub usage: Option<TokenUsage>,
    /// Harness session identifier, when reported.
    pub session_id: Option<String>,
    /// Tool calls the harness refused for lack of permission during this dispatch (Claude Code's
    /// `permission_denials`). A refusal alone does not stop the step: the agent usually adapts.
    pub permission_denials: Vec<PermissionDenial>,
}

/// Token usage for one agent dispatch, or a sum of several.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenUsage {
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
    #[serde(default)]
    pub cache_creation_input_tokens: u64,
    #[serde(default)]
    pub cache_read_input_tokens: u64,
    /// Cost reported by the harness in millionths of a US dollar (0 when not reported).
    #[serde(default)]
    pub cost_micro_usd: u64,
    /// Number of agent dispatches summed into this record.
    #[serde(default)]
    pub dispatches: u64,
    /// True if any part of this record was guessed from text length instead of reported by the harness.
    #[serde(default)]
    pub estimated: bool,
    /// Model turns summed into this record (0 when the harness does not report them). Input and
    /// cache counts are summed over turns, so `context_tokens()` divides by this.
    #[serde(default)]
    pub turns: u64,
}

impl TokenUsage {
    /// Length-based guess (~4 characters per token) for harnesses that report no usage.
    pub fn estimate(prompt: &str, output: &str) -> Self {
        Self {
            input_tokens: (prompt.len() as u64 / 4).max(1),
            output_tokens: (output.len() as u64 / 4).max(1),
            dispatches: 1,
            estimated: true,
            ..Self::default()
        }
    }

    /// All tokens processed: fresh input, output, cache writes and cache reads.
    pub fn total_tokens(&self) -> u64 {
        self.input_tokens
            .saturating_add(self.output_tokens)
            .saturating_add(self.cache_creation_input_tokens)
            .saturating_add(self.cache_read_input_tokens)
    }

    /// Approximate context size of the session after this dispatch: the per-turn average of
    /// everything sent to the model, plus what it wrote. Without a turn count it is the total.
    pub fn context_tokens(&self) -> u64 {
        let sent = self
            .input_tokens
            .saturating_add(self.cache_creation_input_tokens)
            .saturating_add(self.cache_read_input_tokens);
        (sent / self.turns.max(1)).saturating_add(self.output_tokens)
    }

    /// Share of the tokens sent to the model that were read from the prompt cache (0.0 to 1.0).
    pub fn cache_read_share(&self) -> f64 {
        let sent = self
            .input_tokens
            .saturating_add(self.cache_creation_input_tokens)
            .saturating_add(self.cache_read_input_tokens);
        if sent == 0 {
            0.0
        } else {
            self.cache_read_input_tokens as f64 / sent as f64
        }
    }

    pub fn cost_usd(&self) -> f64 {
        self.cost_micro_usd as f64 / 1_000_000.0
    }

    /// Add `other` into this record.
    pub fn accumulate(&mut self, other: &TokenUsage) {
        self.input_tokens = self.input_tokens.saturating_add(other.input_tokens);
        self.output_tokens = self.output_tokens.saturating_add(other.output_tokens);
        self.cache_creation_input_tokens = self
            .cache_creation_input_tokens
            .saturating_add(other.cache_creation_input_tokens);
        self.cache_read_input_tokens = self
            .cache_read_input_tokens
            .saturating_add(other.cache_read_input_tokens);
        self.cost_micro_usd = self.cost_micro_usd.saturating_add(other.cost_micro_usd);
        self.dispatches = self.dispatches.saturating_add(other.dispatches);
        self.estimated |= other.estimated;
        self.turns = self.turns.saturating_add(other.turns);
    }
}

/// Parsed Claude Code `--output-format json` result envelope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaudeJsonEnvelope {
    /// The agent's final text (`result`); empty when the field is missing.
    pub result: String,
    pub usage: TokenUsage,
    pub session_id: Option<String>,
    pub is_error: bool,
    /// Envelope `subtype` (`success`, `error_max_turns`, `error_max_budget_usd`, ...), when present.
    pub subtype: Option<String>,
    /// Tool calls Claude Code refused for lack of permission (`permission_denials`).
    pub permission_denials: Vec<PermissionDenial>,
}

/// One tool call Claude Code refused because no rule or mode allowed it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionDenial {
    pub tool_name: String,
    /// The exact command (`tool_input.command`) for a shell tool, else the tool and its main input.
    pub command: String,
}

impl ClaudeJsonEnvelope {
    /// True when Claude Code stopped the session because `--max-budget-usd` was reached.
    pub fn stopped_by_budget(&self) -> bool {
        self.subtype
            .as_deref()
            .is_some_and(|s| s.to_ascii_lowercase().contains("max_budget"))
    }
}

/// Parse Claude Code's `--output-format json` envelope from captured stdout.
///
/// Accepts the whole stdout or its last non-empty line as the envelope and tolerates missing
/// fields. Returns `None` when stdout is not that envelope, so callers fall back to plain text.
pub fn parse_claude_json_envelope(stdout: &str) -> Option<ClaudeJsonEnvelope> {
    let trimmed = stdout.trim();
    let last_line = trimmed.lines().rev().find(|l| !l.trim().is_empty());
    let value = [Some(trimmed), last_line]
        .into_iter()
        .flatten()
        .filter_map(|candidate| serde_json::from_str::<serde_json::Value>(candidate.trim()).ok())
        .find(|v| {
            v.is_object()
                && (v.get("type").and_then(|t| t.as_str()) == Some("result")
                    || v.get("result").is_some_and(|r| r.is_string()))
        })?;

    let num = |parent: Option<&serde_json::Value>, key: &str| -> u64 {
        parent
            .and_then(|p| p.get(key))
            .and_then(|n| n.as_u64())
            .unwrap_or(0)
    };
    let usage_obj = value.get("usage");
    let cost_micro_usd = value
        .get("total_cost_usd")
        .and_then(|c| c.as_f64())
        .filter(|c| c.is_finite() && *c > 0.0)
        .map(|c| (c * 1_000_000.0).round() as u64)
        .unwrap_or(0);

    Some(ClaudeJsonEnvelope {
        result: value
            .get("result")
            .and_then(|r| r.as_str())
            .unwrap_or_default()
            .to_string(),
        usage: TokenUsage {
            input_tokens: num(usage_obj, "input_tokens"),
            output_tokens: num(usage_obj, "output_tokens"),
            cache_creation_input_tokens: num(usage_obj, "cache_creation_input_tokens"),
            cache_read_input_tokens: num(usage_obj, "cache_read_input_tokens"),
            cost_micro_usd,
            dispatches: 1,
            estimated: false,
            turns: value.get("num_turns").and_then(|n| n.as_u64()).unwrap_or(0),
        },
        session_id: value
            .get("session_id")
            .and_then(|s| s.as_str())
            .map(str::to_string),
        is_error: value
            .get("is_error")
            .and_then(|b| b.as_bool())
            .unwrap_or(false),
        subtype: value
            .get("subtype")
            .and_then(|s| s.as_str())
            .map(str::to_string),
        permission_denials: value
            .get("permission_denials")
            .and_then(|d| d.as_array())
            .map(|items| items.iter().filter_map(parse_permission_denial).collect())
            .unwrap_or_default(),
    })
}

fn parse_permission_denial(item: &serde_json::Value) -> Option<PermissionDenial> {
    let tool_name = item.get("tool_name")?.as_str()?.to_string();
    let input = item.get("tool_input");
    let text = |key: &str| {
        input
            .and_then(|i| i.get(key))
            .and_then(|v| v.as_str())
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    };
    let command = text("command")
        .or_else(|| text("file_path").map(|p| format!("{tool_name} {p}")))
        .unwrap_or_else(|| tool_name.clone());
    Some(PermissionDenial { tool_name, command })
}

/// Parsed Antigravity (`agy --output-format json`) result object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgyJsonEnvelope {
    /// The agent's final text (`response`); empty when the field is missing.
    pub response: String,
    /// Token usage, when the `usage` object carried any counts.
    pub usage: Option<TokenUsage>,
    pub conversation_id: Option<String>,
    /// `status` (`SUCCESS`, `ERROR`, ...), when present.
    pub status: Option<String>,
    /// `error` text, when present and non-empty.
    pub error: Option<String>,
    pub finished_reason: Option<String>,
}

impl AgyJsonEnvelope {
    /// True when agy says the run failed (`status: ERROR` or `finished_reason: error`).
    pub fn is_error(&self) -> bool {
        self.status
            .as_deref()
            .is_some_and(|s| s.eq_ignore_ascii_case("error"))
            || self
                .finished_reason
                .as_deref()
                .is_some_and(|s| s.eq_ignore_ascii_case("error"))
            || self.error.is_some()
    }
}

/// Parse agy's `--output-format json` object from captured stdout, tolerating missing fields.
/// Accepts the whole stdout or its last non-empty line. Returns `None` when stdout is not that
/// object, so callers fall back to plain text.
pub fn parse_agy_json_envelope(stdout: &str) -> Option<AgyJsonEnvelope> {
    let trimmed = stdout.trim();
    let last_line = trimmed.lines().rev().find(|l| !l.trim().is_empty());
    let value = [Some(trimmed), last_line]
        .into_iter()
        .flatten()
        .filter_map(|candidate| serde_json::from_str::<serde_json::Value>(candidate.trim()).ok())
        .find(|v| {
            v.is_object()
                && (v.get("response").is_some_and(|r| r.is_string())
                    || v.get("conversation_id").is_some()
                    || (v.get("status").is_some() && v.get("finished_reason").is_some()))
        })?;
    let text = |key: &str| -> Option<String> {
        value
            .get(key)
            .and_then(|s| s.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    let usage_obj = value.get("usage").filter(|u| u.is_object());
    let num = |keys: &[&str]| -> u64 {
        usage_obj
            .and_then(|u| keys.iter().find_map(|k| u.get(*k).and_then(|n| n.as_u64())))
            .unwrap_or(0)
    };
    let usage = usage_obj.and_then(|_| {
        let usage = TokenUsage {
            input_tokens: num(&["input_tokens"]),
            output_tokens: num(&["output_tokens"]),
            cache_creation_input_tokens: num(&["cache_creation_input_tokens"]),
            cache_read_input_tokens: num(&["cache_read_input_tokens"]),
            cost_micro_usd: 0,
            dispatches: 1,
            estimated: false,
            turns: num(&["turns"]),
        };
        (usage.total_tokens() > 0).then_some(usage)
    });
    Some(AgyJsonEnvelope {
        response: value
            .get("response")
            .and_then(|r| r.as_str())
            .unwrap_or_default()
            .to_string(),
        usage,
        conversation_id: text("conversation_id"),
        status: text("status"),
        error: text("error"),
        finished_reason: text("finished_reason"),
    })
}

/// Largest prompt (bytes) PRISM passes as a command-line argument. Linux caps one argument at
/// 128 KiB; harnesses that take the prompt in argv get a clear error above this instead of an
/// opaque OS spawn failure.
pub const MAX_ARGV_PROMPT_BYTES: usize = 120 * 1024;

/// Permission mode passed to Claude Code when `[harness].claude_permission_mode` is unset.
pub const DEFAULT_CLAUDE_PERMISSION_MODE: &str = "acceptEdits";

#[derive(Debug, Error)]
pub enum HarnessError {
    #[error(
        "unknown harness '{0}'; expected one of: opencode, pi, claude, antigravity, codex, custom"
    )]
    UnknownHarness(String),
    #[error("custom harness requires `harness.binary_path` to be set")]
    MissingCustomBinary,
    #[error("failed to write PRISM CLI skill file '{path}': {source}")]
    SkillGenerationIo {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("failed to spawn harness binary '{binary}': {source}")]
    SpawnFailed {
        binary: String,
        #[source]
        source: std::io::Error,
    },
    #[error("harness '{binary}' failed ({}): {stderr}", crate::runner::exit_text(*exit_code))]
    NonZeroExit {
        binary: String,
        exit_code: Option<i32>,
        stdout: String,
        stderr: String,
    },
    #[error(
        "prompt for harness '{harness}' is {bytes} bytes, over the {limit}-byte limit for a command-line argument; shorten the ticket/agent spec or use a harness that reads the prompt on stdin (claude)"
    )]
    PromptTooLarge {
        harness: String,
        bytes: usize,
        limit: usize,
    },
    #[error(
        "harness '{binary}' stopped the dispatch because it reached the per-dispatch budget{}",
        .limit_usd.map(|l| format!(" of ${l:.2}")).unwrap_or_default()
    )]
    BudgetExceeded {
        binary: String,
        /// The configured `[runner].max_budget_usd_per_dispatch`, when known.
        limit_usd: Option<f64>,
        /// What the stopped dispatch consumed, when the harness reported it.
        usage: Option<TokenUsage>,
    },
    #[error("harness stdout did not contain a structured AgentSignal JSON object (stdout snippet: {stdout})")]
    MissingSignal { stdout: String },
    #[error("failed to parse structured AgentSignal JSON '{raw}': {source}")]
    InvalidSignal {
        raw: String,
        #[source]
        source: serde_json::Error,
    },
    #[error("failed to discover models from '{binary}': {reason}")]
    DiscoveryFailed { binary: String, reason: String },
    #[error("HTTP probe failed for '{url}': {reason}")]
    HttpProbeFailed { url: String, reason: String },
    #[error("failed to read or write model cache '{path}': {source}")]
    CacheIo {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("failed to parse model cache '{path}': {source}")]
    CacheParse {
        path: String,
        #[source]
        source: serde_json::Error,
    },
}

/// Deterministic error returned when a model selection violates `[models]` policy or availability.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ModelPolicyError {
    #[error("model name must not be empty")]
    EmptyModel,
    #[error(
        "model '{requested}' (resolved: '{resolved}') is explicitly denied by [models].denied"
    )]
    Denied { requested: String, resolved: String },
    #[error("model '{requested}' (resolved: '{resolved}') is not permitted by [models].allowed ({allowed:?})")]
    NotAllowed {
        requested: String,
        resolved: String,
        allowed: Vec<String>,
    },
    #[error("model '{requested}' (resolved: '{resolved}') is unavailable in the effective model pool ({available:?})")]
    Unavailable {
        requested: String,
        resolved: String,
        available: Vec<String>,
    },
}

/// Minimal HTTP response captured by a deterministic endpoint probe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpProbeResponse {
    pub status: u16,
    pub body: String,
}

/// Pluggable HTTP client boundary for `/v1/models` discovery and `/v1/chat/completions` pre-flight pings.
pub trait HttpProbeClient {
    fn get(&self, url: &str, bearer_token: Option<&str>)
        -> Result<HttpProbeResponse, HarnessError>;

    fn post_json(
        &self,
        url: &str,
        bearer_token: Option<&str>,
        json_body: &str,
    ) -> Result<HttpProbeResponse, HarnessError>;
}

/// Default HTTP probe client: the bundled in-process client in [`crate::http`] (HTTPS through
/// rustls with the operating system's trust store, so a Tailnet CA works). The name is kept from
/// the `curl` days.
#[derive(Debug, Clone)]
pub struct CurlHttpProbeClient {
    pub connect_timeout_secs: u64,
    pub max_time_secs: u64,
}

impl Default for CurlHttpProbeClient {
    fn default() -> Self {
        Self {
            connect_timeout_secs: 8,
            max_time_secs: 15,
        }
    }
}

impl CurlHttpProbeClient {
    fn run_request(
        &self,
        url: &str,
        bearer_token: Option<&str>,
        json_body: Option<&str>,
    ) -> Result<HttpProbeResponse, HarnessError> {
        let opts = crate::http::HttpOptions {
            connect_timeout_secs: self.connect_timeout_secs,
            max_time_secs: self.max_time_secs,
            bearer_token,
            ..Default::default()
        };
        crate::http::request(url, json_body, &opts)
            .map(|r| HttpProbeResponse {
                status: r.status,
                body: r.body,
            })
            .map_err(|reason| HarnessError::HttpProbeFailed {
                url: url.to_string(),
                reason,
            })
    }
}

impl HttpProbeClient for CurlHttpProbeClient {
    fn get(
        &self,
        url: &str,
        bearer_token: Option<&str>,
    ) -> Result<HttpProbeResponse, HarnessError> {
        self.run_request(url, bearer_token, None)
    }

    fn post_json(
        &self,
        url: &str,
        bearer_token: Option<&str>,
        json_body: &str,
    ) -> Result<HttpProbeResponse, HarnessError> {
        self.run_request(url, bearer_token, Some(json_body))
    }
}

/// Cached model discovery record persisted to `.prism/cache/models.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelCacheEntry {
    pub harness: String,
    pub discovered_models: Vec<String>,
    pub verified: bool,
    pub updated_at_epoch_secs: u64,
    #[serde(default)]
    pub probe_warnings: Vec<String>,
}

/// Deterministic effective model catalog returned to CLI and Tauri UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelCatalog {
    pub harness: String,
    pub discovered_models: Vec<String>,
    pub effective_models: Vec<String>,
    pub aliases: HashMap<String, String>,
    pub allowed: Vec<String>,
    pub denied: Vec<String>,
    pub endpoints: Vec<String>,
    pub verified: bool,
    pub from_cache: bool,
    pub updated_at_epoch_secs: u64,
    #[serde(default)]
    pub warnings: Vec<String>,
}

/// Pre-flight check report returned by `prism models check` and `check_model_endpoint`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelCheckReport {
    pub requested: String,
    pub resolved_model: String,
    pub allowed_by_policy: bool,
    pub is_endpoint: bool,
    pub endpoint_name: Option<String>,
    pub base_url: Option<String>,
    pub models_probe_ok: Option<bool>,
    pub chat_probe_ok: Option<bool>,
    pub latency_ms: Option<u64>,
    pub ok: bool,
    pub verified: bool,
    pub message: String,
}

/// Pluggable harness adapter boundary.
///
/// Strict ownership rule: Rust only invokes the harness process, captures stdout/stderr,
/// probes available models deterministically, and parses explicit structured `AgentSignal` JSON—
/// never making semantic judgments.
pub trait HarnessAdapter {
    /// Harness identifier (e.g., `"opencode"`, `"pi"`, `"claude"`, `"antigravity"`, `"codex"`).
    fn name(&self) -> &str;

    /// Construct the exact CLI command specification without executing it.
    fn build_command(&self, invocation: &HarnessInvocation) -> HarnessCommandSpec;

    /// Invoke the harness, capture stdout/stderr, and parse structured `AgentSignal` JSON.
    fn invoke(&self, invocation: &HarnessInvocation) -> Result<HarnessOutput, HarnessError>;

    /// Probe the harness CLI (and any configured endpoints/custom list command) for available models.
    fn discover_models(&self) -> Result<Vec<String>, HarnessError>;

    /// How this harness continues a session (see [`SessionSupport`]). The default resumes only
    /// when a dispatch's output carried a `session_id`.
    fn session_support(&self) -> SessionSupport {
        SessionSupport::Reported
    }
}

/// Standard CLI-backed implementation of [`HarnessAdapter`] supporting
/// OpenCode, Pi, Claude, Antigravity, Codex, and custom binaries.
#[derive(Debug, Clone)]
pub struct CliHarnessAdapter {
    pub kind: HarnessKind,
    pub binary_path: PathBuf,
    pub prism_binary: PathBuf,
    pub list_models_command: Option<Vec<String>>,
    pub endpoints: HashMap<String, ModelEndpointConfig>,
    pub advisor_model: Option<String>,
    /// Claude Code `--permission-mode`; `None` uses [`DEFAULT_CLAUDE_PERMISSION_MODE`].
    pub claude_permission_mode: Option<String>,
    /// Claude Code: pass `--strict-mcp-config --disable-slash-commands --setting-sources project`.
    pub claude_lean: bool,
    /// Claude Code: tools passed as `--tools <comma-joined>`; empty = flag not passed.
    pub claude_tools: Vec<String>,
    /// Claude Code: `--max-budget-usd` per dispatch, when set.
    pub claude_max_budget_usd: Option<f64>,
    /// Claude Code: PRISM's own call (`owned`) or Claude Code's defaults (`default`).
    pub claude_call: crate::config::ClaudeCall,
    /// The configuration and workspace the `[permissions]` allowlist is built from at each
    /// dispatch (so a command allowed during a run applies to the next dispatch). `None` keeps
    /// the plain `claude_permission_mode` behaviour.
    pub permissions: Option<Box<PermissionContext>>,
}

/// What a dispatch's permission arguments are built from.
#[derive(Debug, Clone)]
pub struct PermissionContext {
    pub config: PrismConfig,
    /// The workspace whose `prism.config.toml` and plan are re-read at each dispatch.
    pub workspace_root: Option<PathBuf>,
}

/// The `prism` command line program: this executable when it is one, else the one beside it (the
/// desktop app lives next to it), else the first on `PATH`.
pub fn prism_binary() -> PathBuf {
    let suffix = std::env::consts::EXE_SUFFIX;
    if let Ok(exe) = std::env::current_exe() {
        if exe.file_stem().is_some_and(|s| s == "prism") {
            return exe;
        }
        if let Some(sibling) = exe.parent().map(|d| d.join(format!("prism{suffix}"))) {
            if sibling.is_file() {
                return sibling;
            }
        }
    }
    find_executable_in_path_env("prism", std::env::var_os("PATH").as_deref())
        .unwrap_or_else(|| PathBuf::from("prism"))
}

/// Check whether an executable binary exists on the provided `PATH` value.
///
/// On Windows this honours `PATHEXT` (so `claude.cmd`, `.bat` and `.exe` are all found).
pub fn find_executable_in_path_env(
    binary_name: &str,
    path_env: Option<&std::ffi::OsStr>,
) -> Option<PathBuf> {
    let pathext = std::env::var_os("PATHEXT");
    find_executable_with(
        binary_name,
        path_env,
        pathext.as_deref(),
        cfg!(windows),
        &is_executable_file,
    )
}

/// The extensions Windows tries for a bare command name, from a `PATHEXT` value (with a sensible
/// default when it is unset or empty). Each entry starts with a dot, lower case.
pub fn windows_path_extensions(pathext: Option<&std::ffi::OsStr>) -> Vec<String> {
    let mut list: Vec<String> = pathext
        .map(|v| v.to_string_lossy().into_owned())
        .unwrap_or_default()
        .split(';')
        .map(|e| e.trim().to_ascii_lowercase())
        .filter(|e| e.len() > 1 && e.starts_with('.'))
        .collect();
    if list.is_empty() {
        list = [".com", ".exe", ".bat", ".cmd"]
            .iter()
            .map(|e| e.to_string())
            .collect();
    }
    list
}

/// Lookup logic with everything injected so it can be tested on any platform: the `PATH`, the
/// `PATHEXT`, whether Windows rules apply, and what counts as an executable file.
///
/// Windows rules: a name that already has an extension from `PATHEXT` is tried as is; otherwise
/// every `PATHEXT` extension is tried in order. A bare name without an extension is not run by
/// Windows, so it is not accepted there. Other platforms try the exact name only.
pub fn find_executable_with(
    binary_name: &str,
    path_env: Option<&std::ffi::OsStr>,
    pathext: Option<&std::ffi::OsStr>,
    windows: bool,
    is_file: &dyn Fn(&Path) -> bool,
) -> Option<PathBuf> {
    let path_env = path_env?;
    if binary_name.is_empty() {
        return None;
    }
    let exts = if windows {
        windows_path_extensions(pathext)
    } else {
        Vec::new()
    };
    let lower = binary_name.to_ascii_lowercase();
    let has_ext = exts.iter().any(|e| lower.ends_with(e.as_str()));
    for dir in std::env::split_paths(path_env) {
        if !windows || has_ext {
            let candidate = dir.join(binary_name);
            if is_file(&candidate) {
                return Some(candidate);
            }
        }
        if windows && !has_ext {
            for ext in &exts {
                let candidate = dir.join(format!("{binary_name}{ext}"));
                if is_file(&candidate) {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

/// The program to run for a harness's default binary name: on Windows the full path of the
/// `.cmd`/`.bat`/`.exe` found on `PATH` (the process spawner only appends `.exe` itself), else
/// the bare name.
fn resolve_default_binary(name: &str) -> PathBuf {
    if cfg!(windows) {
        if let Some(found) = find_executable_in_path_env(name, std::env::var_os("PATH").as_deref())
        {
            return found;
        }
    }
    PathBuf::from(name)
}

#[cfg(unix)]
fn is_executable_file(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.is_file()
        && std::fs::metadata(path)
            .map(|m| m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable_file(path: &Path) -> bool {
    path.is_file()
}

/// Resolve the Antigravity CLI binary: prefer `agy` if executable on `$PATH`,
/// falling back to `antigravity`.
pub fn resolve_antigravity_binary_in_path(path_env: Option<&std::ffi::OsStr>) -> PathBuf {
    if let Some(found) = find_executable_in_path_env("agy", path_env) {
        if cfg!(windows) {
            found
        } else {
            PathBuf::from("agy")
        }
    } else {
        PathBuf::from("antigravity")
    }
}

/// Resolve the Antigravity CLI binary using the current process `PATH`.
pub fn resolve_antigravity_binary() -> PathBuf {
    resolve_antigravity_binary_in_path(std::env::var_os("PATH").as_deref())
}

/// PRISM's logical Claude names (`claude-haiku`, `claude-sonnet`, `claude-opus`) are not model
/// ids the Claude CLI accepts; its aliases are `haiku`, `sonnet`, `opus`. Full ids pass unchanged.
pub fn claude_cli_model(model: &str) -> String {
    match model.trim().to_ascii_lowercase().as_str() {
        "claude-haiku" => "haiku".to_string(),
        "claude-sonnet" => "sonnet".to_string(),
        "claude-opus" => "opus".to_string(),
        "claude-fable" => "fable".to_string(),
        _ => model.to_string(),
    }
}

impl CliHarnessAdapter {
    pub fn new(
        kind: HarnessKind,
        binary_override: Option<PathBuf>,
        prism_binary: impl Into<PathBuf>,
    ) -> Self {
        let binary_path = binary_override.unwrap_or_else(|| match &kind {
            HarnessKind::Antigravity => resolve_antigravity_binary(),
            _ => resolve_default_binary(kind.default_binary()),
        });
        Self {
            kind,
            binary_path,
            prism_binary: prism_binary.into(),
            list_models_command: None,
            endpoints: HashMap::new(),
            advisor_model: None,
            claude_permission_mode: None,
            claude_lean: true,
            claude_tools: crate::config::DEFAULT_CLAUDE_TOOLS
                .iter()
                .map(|t| t.to_string())
                .collect(),
            claude_max_budget_usd: None,
            claude_call: crate::config::ClaudeCall::Owned,
            permissions: None,
        }
    }

    /// Build `[permissions]` arguments from `config` (and, when given, the files of
    /// `workspace_root`, re-read at every dispatch).
    pub fn with_permissions(
        mut self,
        config: &PrismConfig,
        workspace_root: Option<PathBuf>,
    ) -> Self {
        self.permissions = Some(Box::new(PermissionContext {
            config: config.clone(),
            workspace_root,
        }));
        self
    }

    pub fn with_current_exe(kind: HarnessKind, binary_override: Option<PathBuf>) -> Self {
        let prism_binary = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("prism"));
        Self::new(kind, binary_override, prism_binary)
    }

    pub fn from_config(
        config: &HarnessConfig,
        prism_binary: impl Into<PathBuf>,
    ) -> Result<Self, HarnessError> {
        let kind = HarnessKind::from_config(config)?;
        let binary_override = config
            .binary_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);
        Ok(Self::new(kind, binary_override, prism_binary)
            .with_claude_permission_mode(config.claude_permission_mode.clone())
            .with_claude_lean(config.claude_lean, config.claude_tools.clone())
            .with_claude_call(config.claude_call))
    }

    pub fn from_prism_config(
        config: &PrismConfig,
        prism_binary: impl Into<PathBuf>,
    ) -> Result<Self, HarnessError> {
        let models_cfg = config.models_config();
        let advisor_model = models_cfg.resolve_advisor_model();
        let adapter = Self::from_config(&config.harness, prism_binary)?
            .with_permissions(config, None)
            .with_list_models_command(models_cfg.list_models_command)
            .with_endpoints(models_cfg.endpoints)
            .with_advisor_model(advisor_model)
            .with_claude_max_budget_usd(config.runner_config().max_budget_usd_per_dispatch);
        Ok(adapter)
    }

    /// Build a `CliHarnessAdapter` configured with `[models].list_models_command` but without
    /// embedded HTTP endpoints so callers injecting an [`HttpProbeClient`] probe endpoints once.
    pub fn from_prism_config_cli_only(
        config: &PrismConfig,
        prism_binary: impl Into<PathBuf>,
    ) -> Result<Self, HarnessError> {
        let models_cfg = config.models_config();
        let adapter = Self::from_config(&config.harness, prism_binary)?
            .with_list_models_command(models_cfg.list_models_command);
        Ok(adapter)
    }

    pub fn with_list_models_command(mut self, command: Option<Vec<String>>) -> Self {
        self.list_models_command = command.filter(|c| !c.is_empty());
        self
    }

    pub fn with_endpoints(mut self, endpoints: HashMap<String, ModelEndpointConfig>) -> Self {
        self.endpoints = endpoints;
        self
    }

    pub fn with_advisor_model(mut self, advisor_model: Option<String>) -> Self {
        self.advisor_model = advisor_model
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        self
    }

    pub fn with_claude_permission_mode(mut self, mode: Option<String>) -> Self {
        self.claude_permission_mode = mode.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        self
    }

    /// Lean Claude Code launch (`lean`) and the `--tools` list (`tools`; empty = flag not passed).
    pub fn with_claude_lean(mut self, lean: bool, tools: Vec<String>) -> Self {
        self.claude_lean = lean;
        self.claude_tools = tools
            .into_iter()
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .collect();
        self
    }

    /// `[harness].claude_call`: `Owned` passes PRISM's system prompt and per-role tools.
    pub fn with_claude_call(mut self, call: crate::config::ClaudeCall) -> Self {
        self.claude_call = call;
        self
    }

    /// Per-dispatch `--max-budget-usd` for Claude Code (ignored unless a positive number).
    pub fn with_claude_max_budget_usd(mut self, budget_usd: Option<f64>) -> Self {
        self.claude_max_budget_usd = budget_usd.filter(|b| b.is_finite() && *b > 0.0);
        self
    }

    /// True when this adapter drives the Antigravity `agy` CLI (JSON output, `--conversation`).
    pub fn is_agy(&self) -> bool {
        self.kind == HarnessKind::Antigravity
            && self
                .binary_path
                .file_stem()
                .and_then(|s| s.to_str())
                .map(|s| s.eq_ignore_ascii_case("agy"))
                .unwrap_or(false)
    }

    /// True when this adapter drives the real Claude Code CLI (not a custom or test binary).
    pub fn is_real_claude(&self) -> bool {
        self.kind == HarnessKind::Claude
            && self
                .binary_path
                .file_stem()
                .and_then(|s| s.to_str())
                .map(|s| s.eq_ignore_ascii_case("claude"))
                .unwrap_or(false)
    }

    /// The `[permissions]` of this dispatch, from the files on disk now, when the adapter was
    /// built from a configuration.
    pub fn effective_permissions(&self) -> Option<crate::permissions::EffectivePermissions> {
        let ctx = self.permissions.as_ref()?;
        let root = ctx.workspace_root.as_deref();
        let configured = ctx.config.permissions_config();
        // Re-read the file: a command allowed since the run started applies to this dispatch.
        let permissions = match root {
            Some(root) => crate::permissions::current_permissions(root, &configured),
            None => configured,
        };
        let dag = root.and_then(crate::permissions::load_dag);
        Some(crate::permissions::effective(
            &ctx.config,
            &permissions,
            dag.as_ref(),
            root,
        ))
    }

    /// Claude Code's `--permission-mode` value and the allowlist for this dispatch. Without a
    /// configuration: the plain `claude_permission_mode` (default `acceptEdits`) and no list. A
    /// mode other than `acceptEdits` / `bypassPermissions` set by hand (`plan`, `auto`) passes
    /// through untouched, as before `[permissions]` existed.
    pub fn claude_permission_args(&self) -> (String, Vec<crate::permissions::AllowEntry>) {
        self.claude_permission_args_for(false)
    }

    /// As [`Self::claude_permission_args`]; a reviewer (milestone check or release acceptance)
    /// runs without an allowlist when `[permissions].reviewers` is `allow_everything`.
    pub fn claude_permission_args_for(
        &self,
        reviewer: bool,
    ) -> (String, Vec<crate::permissions::AllowEntry>) {
        let explicit = self.claude_permission_mode.clone();
        let hand_set = explicit.as_deref().filter(|m| {
            !matches!(*m, "acceptEdits" | "bypassPermissions")
                && self
                    .permissions
                    .as_ref()
                    .is_none_or(|ctx| ctx.config.permissions.is_none())
        });
        if let Some(mode) = hand_set {
            return (mode.to_string(), Vec::new());
        }
        match self.effective_permissions() {
            Some(eff)
                if eff.mode.allows_everything()
                    || (reviewer && eff.reviewers.allows_everything()) =>
            {
                ("bypassPermissions".to_string(), Vec::new())
            }
            Some(eff) => ("acceptEdits".to_string(), eff.entries),
            None => (
                explicit.unwrap_or_else(|| DEFAULT_CLAUDE_PERMISSION_MODE.to_string()),
                Vec::new(),
            ),
        }
    }

    /// Codex `exec`: no per-command allowlist exists, so the mode picks the sandbox. Commands
    /// need to run for tests to run, so the default is `workspace-write`; `allow_everything`
    /// bypasses approvals and the sandbox.
    pub fn apply_codex_permissions(&self, spec: &mut HarnessCommandSpec) {
        self.apply_codex_permissions_for(spec, false);
    }

    pub fn apply_codex_permissions_for(&self, spec: &mut HarnessCommandSpec, reviewer: bool) {
        let Some(eff) = self.effective_permissions() else {
            return;
        };
        if spec.args.first().map(String::as_str) != Some("exec") {
            return;
        }
        let flags: Vec<String> =
            if eff.mode.allows_everything() || (reviewer && eff.reviewers.allows_everything()) {
                vec!["--dangerously-bypass-approvals-and-sandbox".to_string()]
            } else {
                vec!["--sandbox".to_string(), "workspace-write".to_string()]
            };
        for (i, f) in flags.into_iter().enumerate() {
            spec.args.insert(1 + i, f);
        }
    }

    /// Append Claude Code headless runtime flags: `--permission-mode <mode>` (the configured
    /// `[harness].claude_permission_mode`, else `acceptEdits`), native `--advisor <model>` when
    /// configured and distinct from the primary model, the lean-launch flags
    /// (`[harness].claude_lean` / `claude_tools`) and `--max-budget-usd` when a budget is set.
    pub fn apply_claude_runtime_flags(
        &self,
        spec: &mut HarnessCommandSpec,
        effective_model: Option<&str>,
    ) {
        self.apply_claude_runtime_flags_for(spec, effective_model, false, None);
    }

    pub fn apply_claude_runtime_flags_for(
        &self,
        spec: &mut HarnessCommandSpec,
        effective_model: Option<&str>,
        reviewer: bool,
        working_dir: Option<&Path>,
    ) {
        self.apply_claude_flags(spec, effective_model, reviewer, reviewer, working_dir, None);
    }

    /// The flags of [`Self::apply_claude_runtime_flags_for`] plus the owned call's two inputs:
    /// `read_only` picks the role's tools and `system_prompt` is the resolved
    /// `shared/claude-system.md` (the factory text when `None`).
    pub fn apply_claude_flags(
        &self,
        spec: &mut HarnessCommandSpec,
        effective_model: Option<&str>,
        reviewer: bool,
        read_only: bool,
        working_dir: Option<&Path>,
        system_prompt: Option<&str>,
    ) {
        let owned = self.claude_call == crate::config::ClaudeCall::Owned;
        let (permission_mode, allowed) = self.claude_permission_args_for(reviewer);
        spec.args.push("--permission-mode".to_string());
        spec.args.push(permission_mode);
        spec.args
            .extend(crate::permissions::claude_allowed_tools_args(&allowed));
        // An allowlist (not bypass): the agent's own worktree may be read with `git -C <path>`.
        if let (Some(dir), false) = (working_dir, allowed.is_empty()) {
            for rule in crate::permissions::git_worktree_read_rules(dir) {
                spec.args.push("--allowedTools".to_string());
                spec.args.push(rule);
            }
        }
        if let Some(ref advisor) = self.advisor_model {
            let advisor = claude_cli_model(advisor);
            let same_model = effective_model
                .map(|m| claude_cli_model(m).eq_ignore_ascii_case(&advisor))
                .unwrap_or(false);
            if !same_model {
                spec.args.push("--advisor".to_string());
                spec.args.push(advisor);
            }
        }
        if owned {
            // PRISM's own call: its system prompt, and no setting files from anywhere.
            let text = system_prompt
                .map(str::to_string)
                .unwrap_or_else(factory_claude_system_prompt)
                .trim()
                .to_string();
            spec.args.push("--system-prompt".to_string());
            spec.args.push(text);
            spec.args.extend(
                [
                    "--strict-mcp-config",
                    "--disable-slash-commands",
                    "--setting-sources",
                    "",
                ]
                .map(String::from),
            );
            // Claude Code's auto-memory loads even with no setting sources.
            spec.env.push((
                "CLAUDE_CODE_DISABLE_AUTO_MEMORY".to_string(),
                "1".to_string(),
            ));
        } else if self.claude_lean {
            // No user-level MCP servers, slash commands or user settings: they are fixed prompt
            // overhead on every message of every dispatch.
            spec.args.extend(
                [
                    "--strict-mcp-config",
                    "--disable-slash-commands",
                    "--setting-sources",
                    "project",
                ]
                .map(String::from),
            );
        }
        // A `claude_tools` list the user changed wins over the role tools.
        if owned && self.claude_tools == crate::config::DEFAULT_CLAUDE_TOOLS {
            spec.args.push("--tools".to_string());
            spec.args.push(owned_role_tools(read_only).to_string());
        } else if !self.claude_tools.is_empty() {
            spec.args.push("--tools".to_string());
            spec.args.push(self.claude_tools.join(","));
        }
        if let Some(budget) = self.claude_max_budget_usd {
            spec.args.push("--max-budget-usd".to_string());
            spec.args.push(format!("{budget}"));
        }
    }

    /// The command and stdin of the one cheap call `prism doctor --claude-call` makes: the flags
    /// of a real dispatch for the configured mode, a one-line prompt, JSON output.
    pub fn claude_call_probe_spec(
        &self,
        workspace_root: &Path,
        model: &str,
    ) -> (HarnessCommandSpec, Vec<u8>) {
        let prompt = CLAUDE_CALL_PROBE_PROMPT.to_string();
        let env = vec![
            (
                "PRISM_EXECUTION_PHASE".to_string(),
                crate::agents::PHASE_USAGE_PROBE.to_string(),
            ),
            (
                "PRISM_WORKSPACE_ROOT".to_string(),
                workspace_root.display().to_string(),
            ),
        ];
        let inv = HarnessInvocation {
            working_dir: workspace_root.to_path_buf(),
            prompt: prompt.clone(),
            model: Some(model.to_string()),
            skill_file: None,
            env,
            resume_session: None,
        };
        let mut spec = self.build_command(&inv);
        if let Some(pos) = spec.args.iter().position(|a| a == &prompt) {
            spec.args.remove(pos);
        }
        spec.args.push("--output-format".to_string());
        spec.args.push("json".to_string());
        let system_prompt = (self.claude_call == crate::config::ClaudeCall::Owned).then(|| {
            crate::prompts::read_file(workspace_root, CLAUDE_SYSTEM_PROMPT_REL)
                .unwrap_or_else(factory_claude_system_prompt)
        });
        self.apply_claude_flags(
            &mut spec,
            Some(model),
            false,
            true,
            Some(workspace_root),
            system_prompt.as_deref(),
        );
        (spec, prompt.into_bytes())
    }

    /// Make the probe call through `run` (a fake in tests) and return its token usage. An error
    /// means Claude Code rejected a flag or the call failed.
    pub fn claude_call_probe(
        &self,
        workspace_root: &Path,
        model: &str,
        run: ProbeRunner<'_>,
    ) -> Result<TokenUsage, String> {
        let (spec, stdin) = self.claude_call_probe_spec(workspace_root, model);
        let out = run(&spec, &stdin)?;
        if !out.success {
            let detail = if out.stderr.trim().is_empty() {
                out.stdout.trim()
            } else {
                out.stderr.trim()
            };
            return Err(format!(
                "Claude Code rejected the call: {}",
                detail.chars().take(400).collect::<String>()
            ));
        }
        match parse_claude_json_envelope(&out.stdout) {
            Some(env) if env.is_error => Err(format!(
                "Claude Code returned an error: {}",
                env.result.chars().take(400).collect::<String>()
            )),
            Some(env) => Ok(env.usage),
            None => Err("Claude Code did not return its JSON result".to_string()),
        }
    }

    /// Resolve a configured `[models.endpoints.*]` entry by key or endpoint model ID.
    pub fn find_endpoint(&self, model: &str) -> Option<(&str, &ModelEndpointConfig)> {
        let trimmed = model.trim();
        if let Some((k, ep)) = self.endpoints.get_key_value(trimmed) {
            return Some((k.as_str(), ep));
        }
        self.endpoints
            .iter()
            .find(|(_, ep)| ep.model.trim() == trimmed)
            .map(|(k, ep)| (k.as_str(), ep))
    }

    /// Build the exact CLI command used to probe available models for this harness.
    pub fn build_discover_models_command(&self) -> HarnessCommandSpec {
        if let Some(ref custom_cmd) = self.list_models_command {
            if let Some((program, rest)) = custom_cmd.split_first() {
                return HarnessCommandSpec {
                    program: PathBuf::from(program),
                    args: rest.to_vec(),
                    working_dir: PathBuf::from("."),
                    env: vec![],
                };
            }
        }

        let args = match &self.kind {
            HarnessKind::OpenCode => vec!["models".to_string()],
            HarnessKind::Pi => vec!["--list-models".to_string()],
            // Claude Code has no way to list models (`claude models` hangs interactively):
            // `discover_models_with_http` does not run it and offers `claude_builtin_models`.
            HarnessKind::Claude => Vec::new(),
            HarnessKind::Antigravity => vec!["models".to_string()],
            HarnessKind::Codex => vec!["models".to_string()],
            HarnessKind::Custom(_) => vec!["models".to_string()],
        };

        HarnessCommandSpec {
            program: self.binary_path.clone(),
            args,
            working_dir: PathBuf::from("."),
            env: vec![],
        }
    }

    /// Discover models using a custom [`HttpProbeClient`] for configured OpenAI-compatible endpoints.
    pub fn discover_models_with_http(
        &self,
        http_client: &dyn HttpProbeClient,
    ) -> Result<Vec<String>, HarnessError> {
        let mut discovered: HashSet<String> = HashSet::new();
        let mut cli_err: Option<String> = None;

        let spec = self.build_discover_models_command();
        if self.kind == HarnessKind::Claude && self.list_models_command.is_none() {
            discovered.extend(claude_builtin_models());
        } else {
            match crate::process_util::command(&spec.program)
                .args(&spec.args)
                .output()
            {
                Ok(output) if output.status.success() => {
                    let stdout = String::from_utf8_lossy(&output.stdout);
                    discovered.extend(parse_discovered_models_output(&stdout));
                }
                Ok(output) => {
                    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
                    cli_err = Some(format!(
                        "failed ({}){}",
                        crate::runner::exit_text(output.status.code()),
                        if stderr.is_empty() {
                            String::new()
                        } else {
                            format!(": {stderr}")
                        }
                    ));
                }
                Err(err) => {
                    cli_err = Some(format!("failed to spawn: {err}"));
                }
            }
        }

        let (endpoint_models, endpoint_warnings) =
            discover_endpoint_models(&self.endpoints, http_client);
        let endpoints_yielded = !endpoint_models.is_empty();
        for model in endpoint_models {
            discovered.insert(model);
        }

        if discovered.is_empty() {
            let mut reasons = Vec::new();
            if let Some(err) = cli_err {
                reasons.push(err);
            } else {
                reasons.push("CLI returned no parseable models".into());
            }
            if !endpoints_yielded && !endpoint_warnings.is_empty() {
                reasons.extend(endpoint_warnings);
            }
            return Err(HarnessError::DiscoveryFailed {
                binary: spec.program.display().to_string(),
                reason: reasons.join("; "),
            });
        }

        let mut list: Vec<String> = discovered.into_iter().collect();
        list.sort();
        Ok(list)
    }

    /// Generate the drop-in PRISM CLI skill file in `workspace_root` exposing `self.prism_binary`.
    pub fn generate_cli_skill(&self, workspace_root: &Path) -> Result<PathBuf, HarnessError> {
        generate_prism_cli_skill(workspace_root, &self.prism_binary)
    }
}

impl HarnessAdapter for CliHarnessAdapter {
    fn name(&self) -> &str {
        self.kind.as_str()
    }

    fn build_command(&self, invocation: &HarnessInvocation) -> HarnessCommandSpec {
        let mut args = Vec::new();
        let session = invocation
            .resume_session
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        match &self.kind {
            HarnessKind::OpenCode => {
                args.push("run".to_string());
                if let Some(session) = session {
                    args.push("--session".to_string());
                    args.push(session.to_string());
                }
                if let Some(ref model) = invocation.model {
                    args.push("--model".to_string());
                    args.push(model.clone());
                }
                args.push(invocation.prompt.clone());
            }
            HarnessKind::Pi => {
                args.push("-p".to_string());
                if let Some(session) = session {
                    args.push("--session-id".to_string());
                    args.push(session.to_string());
                }
                if let Some(ref model) = invocation.model {
                    args.push("--model".to_string());
                    args.push(model.clone());
                }
                args.push(invocation.prompt.clone());
            }
            HarnessKind::Claude => {
                args.push("-p".to_string());
                args.push(invocation.prompt.clone());
                if let Some(ref model) = invocation.model {
                    args.push("--model".to_string());
                    args.push(claude_cli_model(model));
                }
                if let Some(session) = session {
                    args.push("--resume".to_string());
                    args.push(session.to_string());
                }
            }
            HarnessKind::Antigravity => {
                let is_agy = self
                    .binary_path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .map(|s| s.eq_ignore_ascii_case("agy"))
                    .unwrap_or(false);
                if is_agy {
                    if let Some(session) = session {
                        args.push("--conversation".to_string());
                        args.push(session.to_string());
                    }
                    if let Some(ref model) = invocation.model {
                        args.push("--model".to_string());
                        args.push(model.clone());
                    }
                    args.push("-p".to_string());
                    args.push(invocation.prompt.clone());
                } else {
                    args.push("run".to_string());
                    if let Some(ref model) = invocation.model {
                        args.push("--model".to_string());
                        args.push(model.clone());
                    }
                    args.push(invocation.prompt.clone());
                }
            }
            HarnessKind::Codex => {
                args.push("exec".to_string());
                if let Some(session) = session {
                    args.push("resume".to_string());
                    args.push(session.to_string());
                }
                if let Some(ref model) = invocation.model {
                    args.push("--model".to_string());
                    args.push(model.clone());
                }
                args.push(invocation.prompt.clone());
            }
            HarnessKind::Custom(_) => {
                if let Some(ref model) = invocation.model {
                    args.push("--model".to_string());
                    args.push(model.clone());
                }
                args.push(invocation.prompt.clone());
            }
        }

        let mut env = vec![(
            "PRISM_BIN".to_string(),
            self.prism_binary.to_string_lossy().into_owned(),
        )];
        if let Some(ref skill_path) = invocation.skill_file {
            env.push((
                "PRISM_SKILL_FILE".to_string(),
                skill_path.to_string_lossy().into_owned(),
            ));
        }
        env.extend(invocation.env.iter().cloned());

        HarnessCommandSpec {
            program: self.binary_path.clone(),
            args,
            working_dir: invocation.working_dir.clone(),
            env,
        }
    }

    fn invoke(&self, invocation: &HarnessInvocation) -> Result<HarnessOutput, HarnessError> {
        let mut effective = invocation.clone();
        // Agents run in worktrees; prompt templates come from the workspace itself.
        let prompt_root = effective
            .env
            .iter()
            .find(|(k, _)| k == "PRISM_WORKSPACE_ROOT")
            .map(|(_, v)| PathBuf::from(v))
            .filter(|p| p.is_dir())
            .unwrap_or_else(|| effective.working_dir.clone());
        if effective.skill_file.is_none() {
            // Agents run in worktrees; the template comes from the workspace itself.
            let template_root = effective
                .env
                .iter()
                .find(|(k, _)| k == "PRISM_WORKSPACE_ROOT")
                .map(|(_, v)| PathBuf::from(v))
                .filter(|p| p.is_dir())
                .unwrap_or_else(|| effective.working_dir.clone());
            let generated = generate_prism_cli_skill_from(
                &template_root,
                &effective.working_dir,
                &self.prism_binary,
            )?;
            effective.skill_file = Some(generated);
        }

        // For real OpenCode invocations:
        // 1. Pass `--auto --archived` so headless orchestrator runs never hang on permission prompts.
        // 2. If the requested model matches a configured `[models.endpoints.*]` entry (e.g., `inkling-2-mini`),
        //    spin up an ephemeral local OpenAI-compatible bridge (`OpenCodeEndpointSession`) with
        //    automatic prompt-based tool-call translation when upstream lacks `--enable-auto-tool-choice`.
        let is_real_opencode = self.kind == HarnessKind::OpenCode
            && self
                .binary_path
                .file_stem()
                .and_then(|s| s.to_str())
                .map(|s| s.eq_ignore_ascii_case("opencode"))
                .unwrap_or(false);

        let _bridge_guard = if is_real_opencode {
            if let Some(requested_model) = effective.model.clone() {
                if let Some((ep_key, ep_cfg)) = self.find_endpoint(&requested_model) {
                    let session =
                        crate::endpoint_bridge::OpenCodeEndpointSession::start_with_texts(
                            ep_key,
                            ep_cfg,
                            // What the bridge tells the model comes from the workspace's files.
                            crate::endpoint_bridge::BridgeTexts::load(&prompt_root),
                        )?;
                    effective.model = Some(session.model_ref.clone());
                    effective.env.push((
                        "XDG_CONFIG_HOME".to_string(),
                        session.xdg_config_home.to_string_lossy().into_owned(),
                    ));
                    Some(session)
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };

        // Milestone checks and release-acceptance walkthroughs are reviewers.
        let is_reviewer = effective.env.iter().any(|(k, v)| {
            k == "PRISM_EXECUTION_PHASE"
                && crate::permissions::REVIEWER_PHASES.contains(&v.as_str())
        });
        let mut spec = self.build_command(&effective);
        if is_real_opencode && spec.args.first().map(String::as_str) == Some("run") {
            let mut insert_idx = 1;
            if _bridge_guard.is_some() {
                spec.args.insert(insert_idx, "--standalone".to_string());
                insert_idx += 1;
            }
            spec.args.insert(insert_idx, "--auto".to_string());
            spec.args.insert(insert_idx + 1, "--archived".to_string());
        }

        if self.kind == HarnessKind::Codex
            && self
                .binary_path
                .file_stem()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.eq_ignore_ascii_case("codex"))
        {
            self.apply_codex_permissions_for(&mut spec, is_reviewer);
        }

        // Real Claude Code: the prompt goes on stdin (no 128 KiB argv limit, not visible in `ps`),
        // and `--output-format json` returns the result text plus real token usage.
        let is_real_claude = self.is_real_claude();
        let mut stdin_payload: Option<&[u8]> = None;
        if is_real_claude {
            if let Some(pos) = spec.args.iter().position(|a| a == &effective.prompt) {
                spec.args.remove(pos);
            }
            spec.args.push("--output-format".to_string());
            spec.args.push("json".to_string());
            let system_prompt = (self.claude_call == crate::config::ClaudeCall::Owned).then(|| {
                crate::prompts::read_file(&prompt_root, CLAUDE_SYSTEM_PROMPT_REL)
                    .unwrap_or_else(factory_claude_system_prompt)
            });
            self.apply_claude_flags(
                &mut spec,
                effective.model.as_deref(),
                is_reviewer,
                is_reviewer || is_read_only_role(&effective.env),
                Some(&effective.working_dir),
                system_prompt.as_deref(),
            );
            // A scratch folder outside the working folder (milestone, planner, acceptance): Claude
            // Code may write there only when it is an added directory. It is not an allowlist
            // entry. A ticket's scratch folder is inside its worktree and needs nothing.
            if let Some(scratch) = effective
                .env
                .iter()
                .find(|(k, v)| k == "PRISM_SCRATCH" && !v.trim().is_empty())
                .map(|(_, v)| v.clone())
                .filter(|v| !std::path::Path::new(v).starts_with(&effective.working_dir))
            {
                spec.args.push("--add-dir".to_string());
                spec.args.push(scratch);
            }
            stdin_payload = Some(effective.prompt.as_bytes());
        } else if effective.prompt.len() > MAX_ARGV_PROMPT_BYTES {
            return Err(HarnessError::PromptTooLarge {
                harness: self.kind.as_str().to_string(),
                bytes: effective.prompt.len(),
                limit: MAX_ARGV_PROMPT_BYTES,
            });
        }
        // agy: the JSON form reports the response, real usage and the conversation to resume.
        let is_agy = self.is_agy();
        if is_agy {
            spec.args.insert(0, "json".to_string());
            spec.args.insert(0, "--output-format".to_string());
        }

        let mut cmd = crate::process_util::command(&spec.program);
        cmd.args(&spec.args)
            .current_dir(&spec.working_dir)
            .env("PWD", &spec.working_dir);
        for (k, v) in &spec.env {
            cmd.env(k, v);
        }

        let timeout = crate::process_util::env_timeout_secs("PRISM_HARNESS_TIMEOUT_SECS", 1800);
        let output =
            crate::process_util::run_command_isolated(&mut cmd, Some(timeout), stdin_payload)
                .map_err(|source| HarnessError::SpawnFailed {
                    binary: spec.program.display().to_string(),
                    source,
                })?;

        // Unwrap Claude's JSON envelope; anything else is treated as plain text.
        let envelope = if is_real_claude {
            parse_claude_json_envelope(&output.stdout)
        } else {
            None
        };
        // Stopped by `--max-budget-usd`: not a crash and not a missing signal.
        if let Some(env) = envelope.as_ref().filter(|env| env.stopped_by_budget()) {
            return Err(HarnessError::BudgetExceeded {
                binary: spec.program.display().to_string(),
                limit_usd: self.claude_max_budget_usd,
                usage: Some(env.usage.clone()),
            });
        }
        let agy_envelope = if is_agy {
            parse_agy_json_envelope(&output.stdout)
        } else {
            None
        };
        let agy_failed = agy_envelope.as_ref().is_some_and(|env| env.is_error());
        let mut permission_denials = Vec::new();
        let (stdout, usage, session_id) = match (envelope, agy_envelope) {
            (Some(env), _) => {
                permission_denials = env.permission_denials;
                (env.result, Some(env.usage), env.session_id)
            }
            (None, Some(env)) => (env.response, env.usage, env.conversation_id),
            (None, None) => (output.stdout.clone(), None, None),
        };
        let stderr = if output.interrupted {
            format!(
                "harness '{}' was terminated because PRISM is shutting down\n{}",
                spec.program.display(),
                output.stderr
            )
            .trim()
            .to_string()
        } else if output.timed_out {
            format!(
                "harness '{}' timed out after {}s and its process group was terminated\n{}",
                spec.program.display(),
                timeout.as_secs(),
                output.stderr
            )
            .trim()
            .to_string()
        } else {
            output.stderr.clone()
        };
        let exit_code = output.exit_code();

        if !output.success() || agy_failed {
            // The raw stdout (the whole JSON envelope, not just its text) is what a usage-limit
            // capture needs.
            return Err(HarnessError::NonZeroExit {
                binary: spec.program.display().to_string(),
                exit_code,
                stdout: output.stdout.clone(),
                stderr,
            });
        }

        let signal = parse_agent_signal(&stdout).map_err(|err| match err {
            HarnessError::MissingSignal { stdout: s } => {
                let snippet = if s.trim().is_empty() && !stderr.trim().is_empty() {
                    format!(
                        "<empty stdout>; stderr: {}",
                        stderr.trim().chars().take(400).collect::<String>()
                    )
                } else {
                    s.trim().chars().take(400).collect::<String>()
                };
                HarnessError::MissingSignal { stdout: snippet }
            }
            other => other,
        })?;
        Ok(HarnessOutput {
            exit_code,
            stdout,
            stderr,
            signal,
            usage,
            session_id,
            permission_denials,
        })
    }

    fn discover_models(&self) -> Result<Vec<String>, HarnessError> {
        let client = CurlHttpProbeClient::default();
        self.discover_models_with_http(&client)
    }

    /// Claude reports its session ID, and so does agy (`conversation_id` of its JSON output);
    /// OpenCode and Pi create or reuse the ID they are given. Codex accepts a session flag (see
    /// `build_command`), but PRISM has no documented way to learn the ID it assigns, so it is not
    /// resumed automatically.
    fn session_support(&self) -> SessionSupport {
        match &self.kind {
            HarnessKind::Claude => SessionSupport::Reported,
            HarnessKind::OpenCode | HarnessKind::Pi => SessionSupport::ClientChosen,
            HarnessKind::Antigravity if self.is_agy() => SessionSupport::Reported,
            HarnessKind::Codex | HarnessKind::Antigravity | HarnessKind::Custom(_) => {
                SessionSupport::None
            }
        }
    }
}

/// Normalize an OpenAI-compatible base URL and append a sub-path (e.g., `"models"` or `"chat/completions"`).
pub fn normalize_openai_endpoint_url(base_url: &str, suffix: &str) -> String {
    let trimmed = base_url.trim().trim_end_matches('/');
    let suffix = suffix.trim_start_matches('/');
    if trimmed.ends_with("/v1") {
        format!("{trimmed}/{suffix}")
    } else {
        format!("{trimmed}/v1/{suffix}")
    }
}

/// Expand leading `~/` against `$HOME` (or `$USERPROFILE` on Windows) and read the trimmed API key.
pub fn read_api_key_file(raw_path: &str) -> Result<String, HarnessError> {
    let trimmed = raw_path.trim();
    let expanded = if let Some(rest) = trimmed.strip_prefix("~/") {
        let home = std::env::var("HOME")
            .or_else(|_| std::env::var("USERPROFILE"))
            .unwrap_or_else(|_| ".".to_string());
        PathBuf::from(home).join(rest)
    } else {
        PathBuf::from(trimmed)
    };

    let content =
        std::fs::read_to_string(&expanded).map_err(|e| HarnessError::HttpProbeFailed {
            url: expanded.display().to_string(),
            reason: format!("failed to read api_key_file: {e}"),
        })?;
    Ok(content.trim().to_string())
}

/// Parse an OpenAI-compatible `/v1/models` JSON response (`{"data": [{"id": "..."}]}`).
pub fn parse_openai_models_response(body: &str) -> Result<Vec<String>, HarnessError> {
    let parsed: serde_json::Value =
        serde_json::from_str(body).map_err(|e| HarnessError::HttpProbeFailed {
            url: "/v1/models".into(),
            reason: format!("invalid JSON from /v1/models: {e}"),
        })?;
    let mut models = Vec::new();
    let mut seen = HashSet::new();
    if let Some(items) = parsed.get("data").and_then(|v| v.as_array()) {
        for item in items {
            if let Some(id) = item
                .get("id")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                if seen.insert(id.to_string()) {
                    models.push(id.to_string());
                }
            }
        }
    }
    models.sort();
    Ok(models)
}

/// Model ids from a harness's model-list output: a JSON `{"data": [...]}` or `{"models": [...]}`
/// (strings, or objects with an `id`), else one id per line. Anything else needs a
/// `[models].list_models_command` that prints one of those.
pub fn parse_discovered_models_output(stdout: &str) -> Vec<String> {
    let trimmed = stdout.trim();
    let mut models: Vec<String> = Vec::new();
    let mut push = |raw: &str| {
        let clean = raw.trim();
        if !clean.is_empty()
            && !clean.starts_with('-')
            && clean
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/' | ':'))
            && !models.iter().any(|m| m == clean)
        {
            models.push(clean.to_string());
        }
    };
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) {
        let list = val
            .get("data")
            .or_else(|| val.get("models"))
            .and_then(|v| v.as_array());
        for item in list.into_iter().flatten() {
            match item.as_str() {
                Some(id) => push(id),
                None => {
                    if let Some(id) = item.get("id").and_then(|v| v.as_str()) {
                        push(id)
                    }
                }
            }
        }
    } else {
        for line in trimmed.lines() {
            push(line);
        }
    }
    models.sort();
    models
}

/// What Claude Code accepts for `--model` without a list to ask: its aliases and the starter
/// models.
fn claude_builtin_models() -> Vec<String> {
    let mut list: Vec<String> = ["haiku", "sonnet", "opus", "fable"]
        .into_iter()
        .map(String::from)
        .collect();
    list.push(crate::plan_gen::STARTER_PLANNING_MODEL.to_string());
    list.push(crate::plan_gen::STARTER_EXECUTION_MODEL.to_string());
    list.sort();
    list.dedup();
    list
}

/// Probe configured OpenAI-compatible endpoints via `GET /v1/models`.
/// Returns `(discovered_models, warnings)` without hard-failing when offline.
pub fn discover_endpoint_models(
    endpoints: &HashMap<String, ModelEndpointConfig>,
    http_client: &dyn HttpProbeClient,
) -> (Vec<String>, Vec<String>) {
    let mut discovered = HashSet::new();
    let mut warnings = Vec::new();

    let mut keys: Vec<&String> = endpoints.keys().collect();
    keys.sort();

    for key in keys {
        let ep = &endpoints[key];
        let url = normalize_openai_endpoint_url(&ep.base_url, "models");
        let token = match ep.api_key_file.as_deref() {
            Some(path) if !path.trim().is_empty() => match read_api_key_file(path) {
                Ok(t) if !t.is_empty() => Some(t),
                Ok(_) => None,
                Err(err) => {
                    warnings.push(format!("endpoint '{key}': {err}"));
                    None
                }
            },
            _ => None,
        };

        match http_client.get(&url, token.as_deref()) {
            Ok(resp) if (200..300).contains(&resp.status) => {
                match parse_openai_models_response(&resp.body) {
                    Ok(ids) => {
                        for id in &ids {
                            discovered.insert(id.clone());
                        }
                        if ids.iter().any(|id| id == &ep.model) {
                            discovered.insert(key.clone());
                        }
                    }
                    Err(err) => {
                        warnings.push(format!("endpoint '{key}' ({url}): {err}"));
                    }
                }
            }
            Ok(resp) => {
                warnings.push(format!(
                    "endpoint '{key}' ({url}) returned HTTP {}",
                    resp.status
                ));
            }
            Err(err) => {
                warnings.push(format!("endpoint '{key}' unreachable: {err}"));
            }
        }
    }

    let mut list: Vec<String> = discovered.into_iter().collect();
    list.sort();
    (list, warnings)
}

/// Canonical cache file path `<workspace_root>/.prism/cache/models.json`.
pub fn models_cache_path(workspace_root: &Path) -> PathBuf {
    workspace_root.join(MODELS_CACHE_REL_PATH)
}

/// Load cached discovered models from `.prism/cache/models.json` if present and valid.
pub fn load_models_cache(workspace_root: &Path) -> Result<Option<ModelCacheEntry>, HarnessError> {
    let path = models_cache_path(workspace_root);
    if !path.is_file() {
        return Ok(None);
    }
    let raw = std::fs::read_to_string(&path).map_err(|source| HarnessError::CacheIo {
        path: path.display().to_string(),
        source,
    })?;
    let entry: ModelCacheEntry =
        serde_json::from_str(&raw).map_err(|source| HarnessError::CacheParse {
            path: path.display().to_string(),
            source,
        })?;
    Ok(Some(entry))
}

/// Persist discovered models with timestamp to `.prism/cache/models.json`.
pub fn save_models_cache(
    workspace_root: &Path,
    entry: &ModelCacheEntry,
) -> Result<PathBuf, HarnessError> {
    let path = models_cache_path(workspace_root);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|source| HarnessError::CacheIo {
            path: parent.display().to_string(),
            source,
        })?;
    }
    let serialized =
        serde_json::to_string_pretty(entry).map_err(|source| HarnessError::CacheParse {
            path: path.display().to_string(),
            source,
        })?;
    std::fs::write(&path, format!("{serialized}\n")).map_err(|source| HarnessError::CacheIo {
        path: path.display().to_string(),
        source,
    })?;
    Ok(path)
}

fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Resolve the effective model catalog using cache or live probes, falling back gracefully to
/// configured model keys/endpoints (marked `verified = false`) when offline.
pub fn resolve_model_catalog(
    workspace_root: &Path,
    config: &PrismConfig,
    adapter: &dyn HarnessAdapter,
    http_client: &dyn HttpProbeClient,
    refresh: bool,
) -> ModelCatalog {
    let models_cfg = config.models_config();
    let mut endpoint_names: Vec<String> = models_cfg.endpoints.keys().cloned().collect();
    endpoint_names.sort();

    if !refresh {
        if let Ok(Some(cache)) = load_models_cache(workspace_root) {
            if cache.harness == config.harness.active && !cache.discovered_models.is_empty() {
                let effective_models = models_cfg.compute_effective_pool(&cache.discovered_models);
                return ModelCatalog {
                    harness: config.harness.active.clone(),
                    discovered_models: cache.discovered_models,
                    effective_models: effective_models.clone(),
                    aliases: models_cfg.active_aliases(&effective_models),
                    allowed: models_cfg.allowed.clone(),
                    denied: models_cfg.denied.clone(),
                    endpoints: endpoint_names,
                    verified: cache.verified,
                    from_cache: true,
                    updated_at_epoch_secs: cache.updated_at_epoch_secs,
                    warnings: cache.probe_warnings,
                };
            }
        }
    }

    let mut discovered_set: HashSet<String> = HashSet::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut harness_ok = false;

    match adapter.discover_models() {
        Ok(models) if !models.is_empty() => {
            harness_ok = true;
            for m in models {
                discovered_set.insert(m);
            }
        }
        Ok(_) => {
            warnings.push(format!(
                "harness '{}' returned no models during live probe",
                config.harness.active
            ));
        }
        Err(err) => {
            warnings.push(format!(
                "harness '{}' probe failed: {err}",
                config.harness.active
            ));
        }
    }

    let (ep_models, ep_warnings) = discover_endpoint_models(&models_cfg.endpoints, http_client);
    let ep_ok = !ep_models.is_empty();
    for m in ep_models {
        discovered_set.insert(m);
    }
    warnings.extend(ep_warnings);

    let verified;
    if discovered_set.is_empty() {
        verified = false;
        warnings.push(
            "offline fallback: using configured models and endpoints from prism.config.toml (unverified)"
                .to_string(),
        );
        for m in config.configured_fallback_models() {
            discovered_set.insert(m);
        }
    } else if !harness_ok && ep_ok {
        // Endpoints responded while harness CLI probe was unavailable; merge configured fallbacks
        // and keep `verified = false` so the user knows harness discovery fell back.
        verified = false;
        for m in config.configured_fallback_models() {
            discovered_set.insert(m);
        }
    } else {
        verified = warnings.is_empty();
    }

    let mut discovered_models: Vec<String> = discovered_set.into_iter().collect();
    discovered_models.sort();

    let updated_at_epoch_secs = now_epoch_secs();
    let cache_entry = ModelCacheEntry {
        harness: config.harness.active.clone(),
        discovered_models: discovered_models.clone(),
        verified,
        updated_at_epoch_secs,
        probe_warnings: warnings.clone(),
    };
    let _ = save_models_cache(workspace_root, &cache_entry);

    let effective_models = models_cfg.compute_effective_pool(&discovered_models);
    ModelCatalog {
        harness: config.harness.active.clone(),
        discovered_models,
        effective_models: effective_models.clone(),
        aliases: models_cfg.active_aliases(&effective_models),
        allowed: models_cfg.allowed.clone(),
        denied: models_cfg.denied.clone(),
        endpoints: endpoint_names,
        verified,
        from_cache: false,
        updated_at_epoch_secs,
        warnings,
    }
}

/// Fast non-network catalog resolution for workspace startup and deterministic policy checks:
/// uses `.prism/cache/models.json` when present for the active harness, otherwise falls back to
/// configured models/endpoints (marked `verified = false`).
pub fn resolve_model_catalog_cached_or_configured(
    workspace_root: &Path,
    config: &PrismConfig,
) -> ModelCatalog {
    let models_cfg = config.models_config();
    let mut endpoint_names: Vec<String> = models_cfg.endpoints.keys().cloned().collect();
    endpoint_names.sort();

    if let Ok(Some(cache)) = load_models_cache(workspace_root) {
        if cache.harness == config.harness.active && !cache.discovered_models.is_empty() {
            let effective_models = models_cfg.compute_effective_pool(&cache.discovered_models);
            return ModelCatalog {
                harness: config.harness.active.clone(),
                discovered_models: cache.discovered_models,
                effective_models: effective_models.clone(),
                aliases: models_cfg.active_aliases(&effective_models),
                allowed: models_cfg.allowed.clone(),
                denied: models_cfg.denied.clone(),
                endpoints: endpoint_names,
                verified: cache.verified,
                from_cache: true,
                updated_at_epoch_secs: cache.updated_at_epoch_secs,
                warnings: cache.probe_warnings,
            };
        }
    }

    let discovered_models = config.configured_fallback_models();
    let effective_models = models_cfg.compute_effective_pool(&discovered_models);
    ModelCatalog {
        harness: config.harness.active.clone(),
        discovered_models,
        effective_models: effective_models.clone(),
        aliases: models_cfg.active_aliases(&effective_models),
        allowed: models_cfg.allowed.clone(),
        denied: models_cfg.denied.clone(),
        endpoints: endpoint_names,
        verified: false,
        from_cache: false,
        updated_at_epoch_secs: 0,
        warnings: vec![
            "model list not yet probed; using configured models (unverified — run Refresh models)"
                .to_string(),
        ],
    }
}

/// An exact Claude id (`claude-sonnet-5-5`, `claude-opus-5-5[1m]`) is available when its family
/// (`claude-sonnet` or `sonnet`) is: Claude Code rejects a wrong id at no cost, so new releases
/// need no list in PRISM.
fn claude_family_in_pool(pool: &[String], id: &str) -> bool {
    let lower = id.trim().to_ascii_lowercase();
    let Some(rest) = lower.strip_prefix("claude-") else {
        return false;
    };
    let mut parts = rest.trim_end_matches("[1m]").split('-');
    let Some(family) = parts.next() else {
        return false;
    };
    if !["haiku", "sonnet", "opus", "fable"].contains(&family) || parts.next().is_none() {
        return false;
    }
    let named = format!("claude-{family}");
    pool.iter().any(|m| m == &named || m == family)
}

/// Deterministically validate a model or alias selection against `[models]` policy and the
/// effective selectable pool. Returns the resolved concrete model ID when permitted.
pub fn validate_model_selection(
    models_cfg: &ModelsConfig,
    effective_pool: &[String],
    requested: &str,
) -> Result<String, ModelPolicyError> {
    let trimmed = requested.trim();
    if trimmed.is_empty() {
        return Err(ModelPolicyError::EmptyModel);
    }

    let resolved = models_cfg.resolve_alias(trimmed);
    if models_cfg.is_explicitly_denied(trimmed) || models_cfg.is_explicitly_denied(&resolved) {
        return Err(ModelPolicyError::Denied {
            requested: trimmed.to_string(),
            resolved,
        });
    }

    if !models_cfg.is_in_allowlist(trimmed) && !models_cfg.is_in_allowlist(&resolved) {
        return Err(ModelPolicyError::NotAllowed {
            requested: trimmed.to_string(),
            resolved,
            allowed: models_cfg.allowed.clone(),
        });
    }

    if !effective_pool
        .iter()
        .any(|m| m == &resolved || m == trimmed)
        && !claude_family_in_pool(effective_pool, &resolved)
    {
        return Err(ModelPolicyError::Unavailable {
            requested: trimmed.to_string(),
            resolved,
            available: effective_pool.to_vec(),
        });
    }

    Ok(resolved)
}

/// Run a deterministic pre-flight check on a model or logical tier alias.
/// For configured OpenAI-compatible endpoints (e.g., `inkling-2-mini`), probes both
/// `GET /v1/models` and a minimal `POST /v1/chat/completions` liveness ping with
/// `"enable_thinking": false`.
pub fn check_model_endpoint(
    workspace_root: &Path,
    config: &PrismConfig,
    model_or_alias: &str,
    adapter: &dyn HarnessAdapter,
    http_client: &dyn HttpProbeClient,
) -> ModelCheckReport {
    let requested = model_or_alias.trim().to_string();
    let models_cfg = config.models_config();
    let resolved_model = models_cfg.resolve_alias(&requested);

    let policy_allowed = !requested.is_empty()
        && !models_cfg.is_explicitly_denied(&requested)
        && !models_cfg.is_explicitly_denied(&resolved_model)
        && (models_cfg.is_in_allowlist(&requested) || models_cfg.is_in_allowlist(&resolved_model));

    if !policy_allowed {
        return ModelCheckReport {
            requested,
            resolved_model: resolved_model.clone(),
            allowed_by_policy: false,
            is_endpoint: models_cfg.resolve_endpoint(&resolved_model).is_some(),
            endpoint_name: models_cfg
                .resolve_endpoint(&resolved_model)
                .map(|(k, _)| k.to_string()),
            base_url: models_cfg
                .resolve_endpoint(&resolved_model)
                .map(|(_, ep)| ep.base_url.clone()),
            models_probe_ok: None,
            chat_probe_ok: None,
            latency_ms: None,
            ok: false,
            verified: true,
            message: format!(
                "model '{resolved_model}' is disallowed by [models] allowlist/denylist policy"
            ),
        };
    }

    if let Some((endpoint_key, ep)) = models_cfg.resolve_endpoint(&requested) {
        let start = Instant::now();
        let token = match ep.api_key_file.as_deref() {
            Some(path) if !path.trim().is_empty() => match read_api_key_file(path) {
                Ok(t) if !t.is_empty() => Some(t),
                Ok(_) => None,
                Err(err) => {
                    return ModelCheckReport {
                        requested,
                        resolved_model,
                        allowed_by_policy: true,
                        is_endpoint: true,
                        endpoint_name: Some(endpoint_key.to_string()),
                        base_url: Some(ep.base_url.clone()),
                        models_probe_ok: Some(false),
                        chat_probe_ok: Some(false),
                        latency_ms: Some(start.elapsed().as_millis() as u64),
                        ok: false,
                        verified: false,
                        message: format!("endpoint '{endpoint_key}' API key error: {err}"),
                    };
                }
            },
            _ => None,
        };

        let models_url = normalize_openai_endpoint_url(&ep.base_url, "models");
        let (models_probe_ok, models_detail) = match http_client.get(&models_url, token.as_deref())
        {
            Ok(resp) if (200..300).contains(&resp.status) => {
                match parse_openai_models_response(&resp.body) {
                    Ok(ids) => {
                        if ids.is_empty() || ids.iter().any(|id| id == &ep.model) {
                            (true, format!("/v1/models OK ({} models)", ids.len()))
                        } else {
                            (
                                false,
                                format!(
                                    "/v1/models responded HTTP {} but did not advertise '{}'",
                                    resp.status, ep.model
                                ),
                            )
                        }
                    }
                    Err(err) => (false, format!("/v1/models parse error: {err}")),
                }
            }
            Ok(resp) => (false, format!("/v1/models returned HTTP {}", resp.status)),
            Err(err) => (false, format!("/v1/models probe failed: {err}")),
        };

        let chat_url = normalize_openai_endpoint_url(&ep.base_url, "chat/completions");
        let payload = serde_json::json!({
            "model": ep.model,
            "messages": [{"role": "user", "content": "ping"}],
            "max_tokens": 1,
            "enable_thinking": false
        })
        .to_string();

        let (chat_probe_ok, chat_detail) =
            match http_client.post_json(&chat_url, token.as_deref(), &payload) {
                Ok(resp) if (200..300).contains(&resp.status) => {
                    match serde_json::from_str::<serde_json::Value>(&resp.body) {
                        Ok(val) if val.get("choices").is_some() || val.get("id").is_some() => {
                            (true, "/v1/chat/completions liveness OK".to_string())
                        }
                        Ok(_) => (
                            false,
                            "/v1/chat/completions returned unexpected JSON shape".to_string(),
                        ),
                        Err(err) => (false, format!("/v1/chat/completions invalid JSON: {err}")),
                    }
                }
                Ok(resp) => (
                    false,
                    format!("/v1/chat/completions returned HTTP {}", resp.status),
                ),
                Err(err) => (false, format!("/v1/chat/completions probe failed: {err}")),
            };

        let latency_ms = start.elapsed().as_millis() as u64;
        let ok = models_probe_ok && chat_probe_ok;
        return ModelCheckReport {
            requested,
            resolved_model,
            allowed_by_policy: true,
            is_endpoint: true,
            endpoint_name: Some(endpoint_key.to_string()),
            base_url: Some(ep.base_url.clone()),
            models_probe_ok: Some(models_probe_ok),
            chat_probe_ok: Some(chat_probe_ok),
            latency_ms: Some(latency_ms),
            ok,
            verified: ok,
            message: format!("{models_detail}; {chat_detail}"),
        };
    }

    // Harness-managed model: verify against resolved model catalog.
    let catalog = resolve_model_catalog(workspace_root, config, adapter, http_client, false);
    let in_pool = catalog
        .effective_models
        .iter()
        .any(|m| m == &resolved_model);
    let message = if in_pool && catalog.verified {
        format!(
            "model '{resolved_model}' is available and verified on harness '{}'",
            catalog.harness
        )
    } else if in_pool {
        format!(
            "model '{resolved_model}' is in configured pool for harness '{}' (unverified offline fallback)",
            catalog.harness
        )
    } else {
        format!(
            "model '{resolved_model}' was not found in effective pool for harness '{}' ({:?})",
            catalog.harness, catalog.effective_models
        )
    };

    ModelCheckReport {
        requested,
        resolved_model,
        allowed_by_policy: true,
        is_endpoint: false,
        endpoint_name: None,
        base_url: None,
        models_probe_ok: None,
        chat_probe_ok: None,
        latency_ms: None,
        ok: in_pool,
        verified: catalog.verified && in_pool,
        message,
    }
}

/// Canonical drop-in path for PRISM's generated CLI skill file inside a workspace or worktree.
pub fn skill_file_path(workspace_root: &Path) -> PathBuf {
    workspace_root
        .join(".prism")
        .join("skills")
        .join(PRISM_CLI_SKILL_NAME)
        .join("SKILL.md")
}

/// Render the drop-in PRISM CLI skill Markdown exposing the resolved `prism` binary path, the
/// read-only CLI commands an agent may use, and the structured `AgentSignal` JSON contract.
/// Orchestration commands (`run`, `worktree ...`) are deliberately not advertised to agents.
pub fn render_prism_cli_skill(prism_binary: &Path) -> String {
    // The factory default, for callers without a workspace (documentation, tests). A dispatch
    // always renders the workspace's own file: see [`generate_prism_cli_skill_from`].
    let def = crate::prompts::template_def(".prism/prompts/skill/prism-cli.md")
        .map(|d| d.default)
        .unwrap_or_default();
    crate::prompts::render_text(def, &skill_data(prism_binary), &|_| None).0
}

fn skill_data(prism_binary: &Path) -> crate::prompts::Data {
    crate::prompts::Data::new()
        .set("skill_name", PRISM_CLI_SKILL_NAME)
        .set("bin", prism_binary.display().to_string())
}

/// Write the skill file into `dest_root`, rendered from the template of the workspace at
/// `template_root` (`.prism/prompts/skill/prism-cli.md`, read from disk).
pub fn generate_prism_cli_skill_from(
    template_root: &Path,
    dest_root: &Path,
    prism_binary: &Path,
) -> Result<PathBuf, HarnessError> {
    let dest = skill_file_path(dest_root);
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|source| HarnessError::SkillGenerationIo {
            path: parent.display().to_string(),
            source,
        })?;
    }
    let content =
        crate::prompts::render(template_root, "skill/prism-cli", &skill_data(prism_binary));
    std::fs::write(&dest, content).map_err(|source| HarnessError::SkillGenerationIo {
        path: dest.display().to_string(),
        source,
    })?;
    Ok(dest)
}

/// Automatically generate and write PRISM's drop-in CLI skill file under
/// `<workspace_root>/.prism/skills/prism-orchestrator-cli/SKILL.md`.
pub fn generate_prism_cli_skill(
    workspace_root: &Path,
    prism_binary: &Path,
) -> Result<PathBuf, HarnessError> {
    generate_prism_cli_skill_from(workspace_root, workspace_root, prism_binary)
}

/// Deterministically parse a structured [`AgentSignal`] JSON object from captured harness stdout.
///
/// Strict ownership: this function NEVER infers signals from natural-language prose.
/// It only accepts valid JSON matching [`AgentSignal`] (whole stdout, last fenced JSON block,
/// or last single-line JSON object).
pub fn parse_agent_signal(stdout: &str) -> Result<AgentSignal, HarnessError> {
    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        return Err(HarnessError::MissingSignal {
            stdout: stdout.to_string(),
        });
    }

    let mut last_malformed_signal: Option<(String, serde_json::Error)> = None;

    // 1. Entire stdout is a single JSON object.
    if trimmed.starts_with('{') && trimmed.ends_with('}') {
        match try_parse_signal_candidate(trimmed) {
            CandidateParse::Matched(sig) => return Ok(sig),
            CandidateParse::MalformedSignal(err) => {
                last_malformed_signal = Some((trimmed.to_string(), err));
            }
            CandidateParse::NotASignal => {}
        }
    }

    // 2. Scan fenced code blocks from last to first (supports multi-line pretty JSON).
    for block in extract_fenced_blocks(stdout).into_iter().rev() {
        let candidate = block.trim();
        if candidate.starts_with('{') && candidate.ends_with('}') {
            match try_parse_signal_candidate(candidate) {
                CandidateParse::Matched(sig) => return Ok(sig),
                CandidateParse::MalformedSignal(err) => {
                    if last_malformed_signal.is_none() {
                        last_malformed_signal = Some((candidate.to_string(), err));
                    }
                }
                CandidateParse::NotASignal => {}
            }
        }
    }

    // 3. Scan individual lines from last to first (NDJSON / trailing JSON line).
    for line in stdout.lines().rev() {
        let candidate = line.trim();
        if candidate.starts_with('{') && candidate.ends_with('}') {
            match try_parse_signal_candidate(candidate) {
                CandidateParse::Matched(sig) => return Ok(sig),
                CandidateParse::MalformedSignal(err) => {
                    if last_malformed_signal.is_none() {
                        last_malformed_signal = Some((candidate.to_string(), err));
                    }
                }
                CandidateParse::NotASignal => {}
            }
        }
    }

    if let Some((raw, source)) = last_malformed_signal {
        return Err(HarnessError::InvalidSignal { raw, source });
    }

    Err(HarnessError::MissingSignal {
        stdout: stdout.to_string(),
    })
}

enum CandidateParse {
    Matched(AgentSignal),
    MalformedSignal(serde_json::Error),
    NotASignal,
}

fn try_parse_signal_candidate(candidate: &str) -> CandidateParse {
    match serde_json::from_str::<AgentSignal>(candidate) {
        Ok(sig) => CandidateParse::Matched(sig),
        Err(err) => {
            // Distinguish a malformed AgentSignal (object containing a "signal" field)
            // from unrelated JSON log lines emitted by the harness.
            if let Ok(serde_json::Value::Object(map)) =
                serde_json::from_str::<serde_json::Value>(candidate)
            {
                if map.contains_key("signal") {
                    return CandidateParse::MalformedSignal(err);
                }
            }
            CandidateParse::NotASignal
        }
    }
}

pub(crate) fn extract_fenced_blocks(text: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut in_fence = false;
    let mut current = String::new();

    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            if in_fence {
                blocks.push(std::mem::take(&mut current));
                in_fence = false;
            } else {
                in_fence = true;
            }
        } else if in_fence {
            current.push_str(line);
            current.push('\n');
        }
    }

    blocks
}

#[cfg(test)]
mod tests {
    #[test]
    fn windows_lookup_honours_pathext_and_order() {
        use std::ffi::OsString;
        let path = std::env::join_paths(["/a", "/b"]).unwrap();
        let present = |files: &'static [&'static str]| {
            move |p: &Path| files.iter().any(|f| p == Path::new(f))
        };
        let pathext = OsString::from(".COM;.EXE;.BAT;.CMD");
        let find =
            |name: &str, ext: Option<&OsString>, win: bool, files: &'static [&'static str]| {
                super::find_executable_with(
                    name,
                    Some(path.as_os_str()),
                    ext.map(|e| e.as_os_str()),
                    win,
                    &present(files),
                )
            };
        // npm style install: only claude.cmd exists
        assert_eq!(
            find("claude", Some(&pathext), true, &["/b/claude.cmd"]),
            Some(PathBuf::from("/b/claude.cmd"))
        );
        // .exe wins over .cmd in the same folder, per PATHEXT order
        assert_eq!(
            find(
                "claude",
                Some(&pathext),
                true,
                &["/a/claude.cmd", "/a/claude.exe"]
            ),
            Some(PathBuf::from("/a/claude.exe"))
        );
        // .bat found for another harness; extension case does not matter
        let bat = OsString::from(".Bat");
        assert_eq!(
            find("codex", Some(&bat), true, &["/a/codex.bat"]),
            Some(PathBuf::from("/a/codex.bat"))
        );
        // unset PATHEXT falls back to the default list
        assert_eq!(
            find("pi", None, true, &["/a/pi.cmd"]),
            Some(PathBuf::from("/a/pi.cmd"))
        );
        // a name that already has an executable extension is tried as given
        assert_eq!(
            find("claude.cmd", Some(&pathext), true, &["/a/claude.cmd"]),
            Some(PathBuf::from("/a/claude.cmd"))
        );
        // a bare extensionless file is not runnable on Windows
        assert_eq!(find("claude", Some(&pathext), true, &["/a/claude"]), None);
        // non-Windows: exact name only
        assert_eq!(
            find(
                "claude",
                Some(&pathext),
                false,
                &["/a/claude.cmd", "/b/claude"]
            ),
            Some(PathBuf::from("/b/claude"))
        );
        // no PATH at all
        assert_eq!(
            super::find_executable_with("claude", None, None, true, &present(&[])),
            None
        );
    }

    use super::*;

    #[test]
    fn model_lists_are_json_data_or_models_or_one_id_per_line() {
        assert_eq!(
            parse_discovered_models_output(r#"{"data":[{"id":"b"},{"id":"a"},"c"]}"#),
            vec!["a", "b", "c"]
        );
        assert_eq!(
            parse_discovered_models_output(r#"{"models":["x/y","x/y"]}"#),
            vec!["x/y"]
        );
        assert_eq!(
            parse_discovered_models_output("openai/gpt\nanthropic/claude\n\n"),
            vec!["anthropic/claude", "openai/gpt"]
        );
        // A table or prose is not a list: it needs a `list_models_command`.
        assert!(parse_discovered_models_output("provider  model  context\n").is_empty());
    }
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(prefix: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock after unix epoch")
            .as_nanos();
        let dir = crate::test_tmp::registered(format!(
            "prism-harness-{prefix}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn builds_cli_commands_for_all_five_builtin_harnesses() {
        let inv = HarnessInvocation {
            working_dir: PathBuf::from("/tmp/wt-t01"),
            prompt: "Run slice T01".into(),
            model: Some("claude-haiku".into()),
            skill_file: Some(PathBuf::from(
                "/tmp/wt-t01/.prism/skills/prism-orchestrator-cli/SKILL.md",
            )),
            env: vec![("CUSTOM_FLAG".into(), "1".into())],
            resume_session: None,
        };

        let cases = [
            (
                HarnessKind::OpenCode,
                "opencode",
                None,
                "opencode",
                vec!["run", "--model", "claude-haiku", "Run slice T01"],
            ),
            (
                HarnessKind::Pi,
                "pi",
                None,
                "pi",
                vec!["-p", "--model", "claude-haiku", "Run slice T01"],
            ),
            (
                HarnessKind::Claude,
                "claude",
                None,
                "claude",
                vec!["-p", "Run slice T01", "--model", "haiku"],
            ),
            (
                HarnessKind::Antigravity,
                "antigravity",
                Some(PathBuf::from("antigravity")),
                "antigravity",
                vec!["run", "--model", "claude-haiku", "Run slice T01"],
            ),
            (
                HarnessKind::Antigravity,
                "antigravity",
                Some(PathBuf::from("agy")),
                "agy",
                vec!["--model", "claude-haiku", "-p", "Run slice T01"],
            ),
            (
                HarnessKind::Codex,
                "codex",
                None,
                "codex",
                vec!["exec", "--model", "claude-haiku", "Run slice T01"],
            ),
        ];

        for (kind, expected_name, bin_override, expected_bin, expected_args) in cases {
            let adapter =
                CliHarnessAdapter::new(kind.clone(), bin_override, "/usr/local/bin/prism");
            assert_eq!(adapter.name(), expected_name);
            let spec = adapter.build_command(&inv);
            assert_eq!(spec.program, PathBuf::from(expected_bin));
            assert_eq!(
                spec.args,
                expected_args
                    .into_iter()
                    .map(String::from)
                    .collect::<Vec<_>>()
            );
            assert_eq!(spec.working_dir, PathBuf::from("/tmp/wt-t01"));
            assert!(spec
                .env
                .contains(&("PRISM_BIN".into(), "/usr/local/bin/prism".into())));
            assert!(spec.env.contains(&(
                "PRISM_SKILL_FILE".into(),
                "/tmp/wt-t01/.prism/skills/prism-orchestrator-cli/SKILL.md".into()
            )));
            assert!(spec.env.contains(&("CUSTOM_FLAG".into(), "1".into())));
        }
    }

    #[test]
    fn resolves_harness_from_config_and_rejects_unknown() {
        let cfg = HarnessConfig {
            binary_path: Some("/opt/codex/bin/codex".into()),
            ..HarnessConfig::for_harness("codex")
        };
        let adapter = CliHarnessAdapter::from_config(&cfg, "/bin/prism").unwrap();
        assert_eq!(adapter.kind, HarnessKind::Codex);
        assert_eq!(adapter.binary_path, PathBuf::from("/opt/codex/bin/codex"));

        let bad_cfg = HarnessConfig::for_harness("nonexistent");
        assert!(matches!(
            CliHarnessAdapter::from_config(&bad_cfg, "/bin/prism"),
            Err(HarnessError::UnknownHarness(_))
        ));

        let custom_missing_bin = HarnessConfig::for_harness("custom");
        assert!(matches!(
            CliHarnessAdapter::from_config(&custom_missing_bin, "/bin/prism"),
            Err(HarnessError::MissingCustomBinary)
        ));
    }

    #[test]
    fn generates_drop_in_prism_cli_skill_file() {
        let dir = temp_dir("skill-gen");
        let prism_bin = Path::new("/opt/prism/bin/prism");
        let path = generate_prism_cli_skill(&dir, prism_bin).unwrap();

        assert_eq!(
            path,
            dir.join(".prism/skills/prism-orchestrator-cli/SKILL.md")
        );
        let content = std::fs::read_to_string(&path).unwrap();
        assert!(content.contains("name: prism-orchestrator-cli"));
        assert!(content.contains("/opt/prism/bin/prism"));
        assert!(content.contains("dag validate <file>"));
        assert!(content.contains("\" status ["));
        assert!(content.contains("models list"));
        assert!(content.contains("\"signal\": \"advance\""));
        assert!(content.contains("\"signal\": \"escalate_to_planning\""));
        // Orchestration commands must not be advertised to agents.
        for forbidden in [
            "worktree prepare",
            "worktree clean",
            "\" run",
            "models check",
            "\" init",
        ] {
            assert!(
                !content.contains(forbidden),
                "skill must not advertise `{forbidden}`:\n{content}"
            );
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_structured_agent_signals_and_never_guesses_from_prose() {
        // Direct JSON stdout
        let sig =
            parse_agent_signal(r#"{"signal": "advance", "summary": "All tests green"}"#).unwrap();
        assert_eq!(
            sig,
            AgentSignal::Advance {
                setup_commands_add: Vec::new(),
                same_failure_as_last: false,
                target_state: None,
                summary: "All tests green".into(),
                notes: None,
            }
        );

        // Trailing NDJSON line after unrelated logs and unrelated JSON
        let mixed = r#"
{"event": "tool_call", "tool": "cargo_test"}
Running tests... ok
{"signal": "regress", "target_state": "make_it_red", "reason": "missing edge case"}
"#;
        let sig = parse_agent_signal(mixed).unwrap();
        assert_eq!(
            sig,
            AgentSignal::Regress {
                target_state: "make_it_red".into(),
                reason: "missing edge case".into(),
                notes: None,
                scope: None,
            }
        );

        // Multi-line fenced JSON block
        let fenced = "Done.\n```json\n{\n  \"signal\": \"escalate_to_planning\",\n  \"target_planning_state\": \"spec_prd\",\n  \"reason\": \"ambiguous contract\"\n}\n```\n";
        let sig = parse_agent_signal(fenced).unwrap();
        assert_eq!(
            sig,
            AgentSignal::EscalateToPlanning {
                target_planning_state: "spec_prd".into(),
                reason: "ambiguous contract".into(),
                notes: None,
            }
        );

        // Prose-only stdout MUST NOT be interpreted semantically
        let prose_only = "All tests passed! Ready to advance to perform_qa.";
        assert!(matches!(
            parse_agent_signal(prose_only),
            Err(HarnessError::MissingSignal { .. })
        ));

        // Malformed signal JSON returns InvalidSignal
        let bad_signal = r#"{"signal": "advance"}"#;
        assert!(matches!(
            parse_agent_signal(bad_signal),
            Err(HarnessError::InvalidSignal { .. })
        ));

        // Regress omitting target_state defaults cleanly to empty (previous state in StateMachine)
        let regress_short = r#"{"signal":"regress","summary":"placeholder found"}"#;
        assert_eq!(
            parse_agent_signal(regress_short).unwrap(),
            AgentSignal::Regress {
                target_state: String::new(),
                reason: "placeholder found".into(),
                notes: None,
                scope: None,
            }
        );

        // EscalateToPlanning omitting target_planning_state defaults cleanly to spec_prd
        let esc_short = r#"{"signal":"escalate_to_planning","summary":"spec mismatch"}"#;
        assert_eq!(
            parse_agent_signal(esc_short).unwrap(),
            AgentSignal::EscalateToPlanning {
                target_planning_state: "spec_prd".into(),
                reason: "spec mismatch".into(),
                notes: None,
            }
        );
    }

    #[test]
    fn applies_claude_headless_permissions_and_native_advisor_flag() {
        let adapter = CliHarnessAdapter::new(HarnessKind::Claude, None, "prism")
            .with_advisor_model(Some("sonnet".to_string()));
        let inv_haiku = HarnessInvocation {
            working_dir: PathBuf::from("."),
            prompt: "implement T01".into(),
            model: Some("haiku".into()),
            skill_file: None,
            env: vec![],
            resume_session: None,
        };
        // Unset permission mode defaults to acceptEdits (never an implicit bypass).
        let mut spec_haiku = adapter.build_command(&inv_haiku);
        adapter.apply_claude_runtime_flags(&mut spec_haiku, inv_haiku.model.as_deref());
        assert!(spec_haiku
            .args
            .windows(2)
            .any(|w| w == ["--permission-mode", "acceptEdits"]));
        assert!(!spec_haiku.args.iter().any(|a| a == "bypassPermissions"));
        assert!(spec_haiku
            .args
            .windows(2)
            .any(|w| w == ["--advisor", "sonnet"]));

        // A configured mode is passed through verbatim.
        let bypass = adapter
            .clone()
            .with_claude_permission_mode(Some(" bypassPermissions ".to_string()));
        let mut spec_bypass = bypass.build_command(&inv_haiku);
        bypass.apply_claude_runtime_flags(&mut spec_bypass, inv_haiku.model.as_deref());
        assert!(spec_bypass
            .args
            .windows(2)
            .any(|w| w == ["--permission-mode", "bypassPermissions"]));
        assert_eq!(
            spec_bypass
                .args
                .iter()
                .filter(|a| *a == "--permission-mode")
                .count(),
            1
        );

        // `[harness].claude_permission_mode` reaches the adapter through from_config.
        let from_cfg = CliHarnessAdapter::from_config(
            &HarnessConfig {
                claude_permission_mode: Some("plan".into()),
                ..HarnessConfig::for_harness("claude")
            },
            "prism",
        )
        .unwrap();
        assert_eq!(from_cfg.claude_permission_mode.as_deref(), Some("plan"));

        // When primary model matches advisor model, omit redundant --advisor flag
        let inv_sonnet = HarnessInvocation {
            model: Some("sonnet".into()),
            ..inv_haiku
        };
        let mut spec_sonnet = adapter.build_command(&inv_sonnet);
        adapter.apply_claude_runtime_flags(&mut spec_sonnet, inv_sonnet.model.as_deref());
        assert!(spec_sonnet
            .args
            .windows(2)
            .any(|w| w == ["--permission-mode", "acceptEdits"]));
        assert!(!spec_sonnet.args.iter().any(|a| a == "--advisor"));
    }

    #[test]
    fn claude_allowlist_lets_an_agent_read_only_its_own_worktree_with_git_dash_c() {
        let adapter = CliHarnessAdapter::new(HarnessKind::Claude, None, "prism").with_permissions(
            &PrismConfig::load_from_file(concat!(env!("CARGO_MANIFEST_DIR"), "/prism.config.toml"))
                .unwrap(),
            None,
        );
        let inv = HarnessInvocation {
            working_dir: PathBuf::from("/work/wt-1"),
            prompt: "p".into(),
            model: None,
            skill_file: None,
            env: vec![],
            resume_session: None,
        };
        let mut spec = adapter.build_command(&inv);
        adapter.apply_claude_runtime_flags_for(&mut spec, None, false, Some(&inv.working_dir));
        let rules: Vec<&str> = spec
            .args
            .windows(2)
            .filter(|w| w[0] == "--allowedTools")
            .map(|w| w[1].as_str())
            .collect();
        for verb in ["status", "diff", "log", "show"] {
            let rule = format!("Bash(git -C /work/wt-1 {verb}:*)");
            assert!(rules.contains(&rule.as_str()), "{rule} in {rules:?}");
        }
        assert!(!rules.iter().any(|r| r.contains("git -C /work/other")));
        assert!(!rules.iter().any(|r| r.contains("git -C /work/wt-1 push")));
    }

    fn claude_flags(
        call: crate::config::ClaudeCall,
        tools: Option<Vec<String>>,
        read_only: bool,
    ) -> Vec<String> {
        let mut adapter =
            CliHarnessAdapter::new(HarnessKind::Claude, None, "prism").with_claude_call(call);
        if let Some(tools) = tools {
            adapter = adapter.with_claude_lean(true, tools);
        }
        let inv = HarnessInvocation {
            working_dir: PathBuf::from("/work/wt"),
            prompt: "p".into(),
            model: None,
            skill_file: None,
            env: vec![],
            resume_session: None,
        };
        let mut spec = adapter.build_command(&inv);
        adapter.apply_claude_flags(&mut spec, None, false, read_only, None, Some("SYS TEXT"));
        spec.args
    }

    fn flag_value<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
        args.windows(2)
            .find(|w| w[0] == flag)
            .map(|w| w[1].as_str())
    }

    #[test]
    fn the_default_claude_call_keeps_todays_flags() {
        let args = claude_flags(crate::config::ClaudeCall::Default, None, true);
        assert_eq!(flag_value(&args, "--setting-sources"), Some("project"));
        assert_eq!(
            flag_value(&args, "--tools"),
            Some("Bash,Edit,Read,Write,Glob,Grep")
        );
        assert!(!args.iter().any(|a| a == "--system-prompt"));
    }

    #[test]
    fn the_owned_claude_call_passes_the_system_prompt_no_settings_and_role_tools() {
        let builder = claude_flags(crate::config::ClaudeCall::Owned, None, false);
        assert_eq!(flag_value(&builder, "--system-prompt"), Some("SYS TEXT"));
        assert_eq!(flag_value(&builder, "--setting-sources"), Some(""));
        assert!(builder.iter().any(|a| a == "--strict-mcp-config"));
        assert!(builder.iter().any(|a| a == "--disable-slash-commands"));
        assert_eq!(
            flag_value(&builder, "--tools"),
            Some("Bash,Read,Edit,Write,Grep")
        );
        let reader = claude_flags(crate::config::ClaudeCall::Owned, None, true);
        assert_eq!(flag_value(&reader, "--tools"), Some("Bash,Read,Grep"));
    }

    #[test]
    fn only_the_owned_claude_call_turns_off_claude_codes_auto_memory() {
        let env_of = |call| {
            let adapter =
                CliHarnessAdapter::new(HarnessKind::Claude, None, "prism").with_claude_call(call);
            let inv = HarnessInvocation {
                working_dir: PathBuf::from("/work/wt"),
                prompt: "p".into(),
                model: None,
                skill_file: None,
                env: vec![],
                resume_session: None,
            };
            let mut spec = adapter.build_command(&inv);
            adapter.apply_claude_flags(&mut spec, None, false, false, None, Some("SYS"));
            spec.env
        };
        let off = (
            "CLAUDE_CODE_DISABLE_AUTO_MEMORY".to_string(),
            "1".to_string(),
        );
        assert!(env_of(crate::config::ClaudeCall::Owned).contains(&off));
        assert!(!env_of(crate::config::ClaudeCall::Default).contains(&off));
    }

    #[test]
    fn an_explicit_claude_tools_setting_wins_over_the_role_tools() {
        let tools = Some(vec!["Read".to_string(), "Bash".to_string()]);
        let args = claude_flags(crate::config::ClaudeCall::Owned, tools, false);
        assert_eq!(flag_value(&args, "--tools"), Some("Read,Bash"));
    }

    #[test]
    fn the_factory_system_prompt_is_the_tested_text() {
        let text = factory_claude_system_prompt();
        assert!(
            text.starts_with("You are a coding agent run by PRISM"),
            "{text}"
        );
    }

    #[test]
    fn roles_map_to_read_only_or_builder_tools() {
        let env = |k: &str, v: &str| vec![(k.to_string(), v.to_string())];
        assert!(is_read_only_role(&env("PRISM_READ_ONLY", "1")));
        assert!(!is_read_only_role(&env("PRISM_READ_ONLY", "0")));
        for phase in [
            "planner",
            "plan_generation",
            "usage_probe",
            "limit_cross_check",
        ] {
            assert!(
                is_read_only_role(&env("PRISM_EXECUTION_PHASE", phase)),
                "{phase}"
            );
        }
        assert!(!is_read_only_role(&env(
            "PRISM_EXECUTION_PHASE",
            "slice_implementation"
        )));
        assert!(!is_read_only_role(&[]));
    }

    #[test]
    fn the_context_warning_thresholds_differ_by_mode() {
        use crate::config::ClaudeCall::{Default, Owned};
        assert!(claude_context_warning(Owned, 7_000).is_none());
        assert!(claude_context_warning(Owned, 7_001).is_some());
        assert!(claude_context_warning(Default, 7_001).is_none());
        assert!(claude_context_warning(Default, 12_000).is_none());
        assert!(claude_context_warning(Default, 12_001).is_some());
    }

    #[test]
    fn the_claude_call_probe_uses_the_mode_flags_and_reads_the_usage_from_a_fake() {
        let adapter = CliHarnessAdapter::new(HarnessKind::Claude, None, "prism")
            .with_claude_call(crate::config::ClaudeCall::Owned)
            .with_claude_max_budget_usd(Some(0.02));
        let seen = std::cell::RefCell::new(Vec::new());
        let ok = |spec: &HarnessCommandSpec, stdin: &[u8]| {
            seen.borrow_mut().push((spec.args.clone(), stdin.to_vec()));
            Ok(ProbeRun {
                success: true,
                stdout: r#"{"type":"result","result":"ok","usage":{"input_tokens":10,"cache_creation_input_tokens":3000,"cache_read_input_tokens":2000,"output_tokens":2}}"#.into(),
                stderr: String::new(),
            })
        };
        let usage = adapter
            .claude_call_probe(Path::new("/work"), "haiku", &ok)
            .unwrap();
        assert_eq!(
            usage.input_tokens + usage.cache_creation_input_tokens + usage.cache_read_input_tokens,
            5010
        );
        let (args, stdin) = seen.borrow()[0].clone();
        assert_eq!(stdin, b"Reply with exactly: ok");
        assert_eq!(flag_value(&args, "--model"), Some("haiku"));
        assert_eq!(flag_value(&args, "--max-budget-usd"), Some("0.02"));
        assert_eq!(flag_value(&args, "--output-format"), Some("json"));
        assert_eq!(flag_value(&args, "--setting-sources"), Some(""));
        assert!(args.iter().any(|a| a == "--system-prompt"));
        assert!(!args.iter().any(|a| a == "Reply with exactly: ok"));

        let rejected = |_: &HarnessCommandSpec, _: &[u8]| {
            Ok(ProbeRun {
                success: false,
                stdout: String::new(),
                stderr: "error: unknown option '--system-prompt'".into(),
            })
        };
        let err = adapter
            .claude_call_probe(Path::new("/work"), "haiku", &rejected)
            .unwrap_err();
        assert!(err.contains("unknown option"), "{err}");
    }

    #[test]
    fn parses_claude_json_envelope_and_tolerates_missing_fields() {
        let full = r#"{"type":"result","subtype":"success","is_error":false,
            "result":"All done.\n{\"signal\": \"advance\", \"summary\": \"ok\"}",
            "session_id":"sess-123","total_cost_usd":0.012345,
            "usage":{"input_tokens":120,"output_tokens":45,
                     "cache_creation_input_tokens":3000,"cache_read_input_tokens":9000}}"#;
        let env = parse_claude_json_envelope(full).expect("envelope parses");
        assert_eq!(env.usage.input_tokens, 120);
        assert_eq!(env.usage.output_tokens, 45);
        assert_eq!(env.usage.cache_creation_input_tokens, 3000);
        assert_eq!(env.usage.cache_read_input_tokens, 9000);
        assert_eq!(env.usage.cost_micro_usd, 12_345);
        assert_eq!(env.usage.total_tokens(), 12_165);
        assert!(!env.usage.estimated);
        assert_eq!(env.session_id.as_deref(), Some("sess-123"));
        assert!(matches!(
            parse_agent_signal(&env.result),
            Ok(AgentSignal::Advance { .. })
        ));

        // Missing usage / cost / session fields default to zero / None.
        let sparse = parse_claude_json_envelope(r#"{"type":"result","result":"hi"}"#).unwrap();
        assert_eq!(sparse.usage.total_tokens(), 0);
        assert_eq!(sparse.usage.cost_micro_usd, 0);
        assert!(sparse.session_id.is_none());
        let no_result = parse_claude_json_envelope(r#"{"type":"result","usage":{}}"#).unwrap();
        assert_eq!(no_result.result, "");

        // Leading log noise before the envelope line is tolerated.
        let noisy = format!(
            "warning: something\n{}",
            r#"{"type":"result","result":"x"}"#
        );
        assert_eq!(parse_claude_json_envelope(&noisy).unwrap().result, "x");

        // Plain text and a bare AgentSignal are NOT envelopes (fall back to plain stdout).
        assert!(parse_claude_json_envelope("just prose").is_none());
        assert!(parse_claude_json_envelope(r#"{"signal": "advance", "summary": "ok"}"#).is_none());
        assert!(parse_claude_json_envelope("").is_none());
    }

    #[test]
    fn claude_logical_model_names_become_cli_aliases() {
        for (from, to) in [
            ("claude-haiku", "haiku"),
            (" Claude-Sonnet ", "sonnet"),
            ("CLAUDE-OPUS", "opus"),
            ("claude-fable", "fable"),
            ("claude-haiku-5-5", "claude-haiku-5-5"),
            ("haiku", "haiku"),
        ] {
            assert_eq!(claude_cli_model(from), to);
        }
    }

    #[test]
    fn an_escalated_claude_sonnet_invocation_passes_model_sonnet_other_harnesses_untouched() {
        let inv = HarnessInvocation {
            working_dir: PathBuf::from("/work"),
            prompt: "Run slice T01".into(),
            model: Some("claude-sonnet".into()),
            skill_file: None,
            env: Vec::new(),
            resume_session: None,
        };
        let claude = CliHarnessAdapter::new(HarnessKind::Claude, None, "prism").build_command(&inv);
        assert_eq!(flag_value(&claude.args, "--model"), Some("sonnet"));
        let codex = CliHarnessAdapter::new(HarnessKind::Codex, None, "prism").build_command(&inv);
        assert_eq!(flag_value(&codex.args, "--model"), Some("claude-sonnet"));
    }

    #[test]
    fn token_usage_accumulates_and_flags_estimates() {
        let mut total = TokenUsage::default();
        total.accumulate(&TokenUsage {
            input_tokens: 10,
            output_tokens: 5,
            cache_read_input_tokens: 100,
            cost_micro_usd: 250,
            dispatches: 1,
            ..TokenUsage::default()
        });
        assert!(!total.estimated);
        total.accumulate(&TokenUsage::estimate(&"p".repeat(400), &"o".repeat(40)));
        assert_eq!(total.input_tokens, 110);
        assert_eq!(total.output_tokens, 15);
        assert_eq!(total.dispatches, 2);
        assert_eq!(total.total_tokens(), 225);
        assert!(total.estimated);
        assert!((total.cost_usd() - 0.00025).abs() < 1e-12);
    }
}

#[cfg(test)]
mod claude_family_pool_tests {
    use super::claude_family_in_pool;

    #[test]
    fn an_exact_claude_id_is_available_when_its_family_is() {
        let pool = vec!["claude-haiku".to_string(), "sonnet".to_string()];
        assert!(claude_family_in_pool(&pool, "claude-haiku-5-5"));
        assert!(claude_family_in_pool(&pool, "claude-sonnet-5-5[1m]"));
        assert!(
            !claude_family_in_pool(&pool, "claude-opus-5-5"),
            "family not in the pool"
        );
        assert!(
            !claude_family_in_pool(&pool, "claude-haiku"),
            "a bare family is matched exactly"
        );
        assert!(!claude_family_in_pool(&pool, "gpt-5"));
    }
}
