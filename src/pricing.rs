//! Model prices from a source the user chooses (`[pricing]`), for the budget estimate and the
//! cost panel's projections. **Actual spend is never priced here**: that stays what the harnesses
//! report. Prices are USD per million tokens.
//!
//! * `models.dev` (default): the public table at <https://models.dev/api.json>, fetched with
//!   `curl` (no new dependency), cached in the user's PRISM cache folder with the fetch time and
//!   refreshed at most every `refresh_hours`. A fetch has a short timeout and never blocks a run:
//!   the run itself never fetches; estimates fall back to the cache, then to recorded run costs.
//! * `aws`: the `aws` CLI's Bedrock price list when the CLI is installed and configured;
//!   otherwise reported as unavailable and models.dev is used.
//! * `url`: a JSON in the models.dev format at `[pricing] url`.
//! * `file`: only `.prism/pricing.toml`. `none`: no prices.
//!
//! `.prism/pricing.toml` overrides always win, for any source:
//!
//! ```toml
//! [anthropic."claude-opus-5-5"]   # [<provider>."<model id>"]
//! input = 4.0
//! output = 20.0
//! cache_read = 0.2
//! cache_write = 5.0
//! ```
//!
//! With `[budget] enabled = false` nothing is read, fetched or written here.

use crate::config::{normalize_harness_name, PricingSource, PrismConfig};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Said in the pricing settings when the AWS prices could not be read.
pub const AWS_FALLBACK_NOTE: &str =
    "Couldn't read AWS prices; using estimates. You can type a price for any model below.";

/// The workspace's price overrides.
pub const OVERRIDES_REL: &str = ".prism/pricing.toml";
/// The public price table.
pub const MODELS_DEV_URL: &str = "https://models.dev/api.json";
/// Sent with every fetch: generic, no user details.
pub const USER_AGENT: &str = "prism-orchestrator";
/// Longest a price fetch may take before PRISM goes on with the cache.
pub const FETCH_TIMEOUT_SECS: u64 = 20;

/// Input tokens' and output tokens' share when a price must be one number (comparing models).
const BLEND_INPUT: f64 = 0.75;
const BLEND_OUTPUT: f64 = 0.25;

/// A price above a context size (`tier`): the same four prices.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PriceTier {
    pub context_over: u64,
    pub input: f64,
    pub output: f64,
    #[serde(default)]
    pub cache_read: f64,
    #[serde(default)]
    pub cache_write: f64,
}

/// USD per million tokens.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Price {
    pub input: f64,
    pub output: f64,
    #[serde(default)]
    pub cache_read: f64,
    #[serde(default)]
    pub cache_write: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tiers: Vec<PriceTier>,
}

impl Price {
    /// One number for comparing two models: input and output at a fixed mix.
    pub fn blended(&self) -> f64 {
        self.input * BLEND_INPUT + self.output * BLEND_OUTPUT
    }
}

/// provider id -> model id -> price.
pub type PriceTable = BTreeMap<String, BTreeMap<String, Price>>;

fn num(v: &serde_json::Value, key: &str) -> Option<f64> {
    v.get(key)
        .and_then(serde_json::Value::as_f64)
        .filter(|n| n.is_finite() && *n >= 0.0)
}

/// Parse a models.dev-format document: provider ids at the top level, each with `models`, each
/// with a `cost` object. Models without an input and output price are skipped.
pub fn parse_models_dev(text: &str) -> Result<PriceTable, String> {
    let root: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("not a models.dev JSON: {e}"))?;
    let providers = root
        .as_object()
        .ok_or("not a models.dev JSON: expected provider ids at the top level")?;
    let mut table = PriceTable::new();
    for (provider, entry) in providers {
        let Some(models) = entry.get("models").and_then(|m| m.as_object()) else {
            continue;
        };
        let mut out = BTreeMap::new();
        for (id, model) in models {
            let Some(cost) = model.get("cost") else {
                continue;
            };
            let (Some(input), Some(output)) = (num(cost, "input"), num(cost, "output")) else {
                continue;
            };
            let tiers = cost
                .get("tiers")
                .and_then(|t| t.as_array())
                .map(|list| {
                    list.iter()
                        .filter_map(|t| {
                            let size = t.get("tier")?.get("size")?.as_u64()?;
                            Some(PriceTier {
                                context_over: size,
                                input: num(t, "input")?,
                                output: num(t, "output")?,
                                cache_read: num(t, "cache_read").unwrap_or(0.0),
                                cache_write: num(t, "cache_write").unwrap_or(0.0),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            out.insert(
                id.clone(),
                Price {
                    input,
                    output,
                    cache_read: num(cost, "cache_read").unwrap_or(0.0),
                    cache_write: num(cost, "cache_write").unwrap_or(0.0),
                    tiers,
                },
            );
        }
        if !out.is_empty() {
            table.insert(provider.clone(), out);
        }
    }
    if table.is_empty() {
        return Err("no model prices found in the models.dev JSON".to_string());
    }
    Ok(table)
}

// ---------------------------------------------------------------------------------------------
// Matching a model id to a table entry
// ---------------------------------------------------------------------------------------------

const REGION_PREFIXES: [&str; 8] = ["us", "eu", "apac", "jp", "au", "ca", "global", "us-gov"];

/// `us.anthropic.claude-...` -> (`us`, `anthropic.claude-...`).
fn split_bedrock_region(id: &str) -> Option<(&str, &str)> {
    let (prefix, rest) = id.split_once('.')?;
    (REGION_PREFIXES.contains(&prefix) && rest.contains("anthropic.")).then_some((prefix, rest))
}

fn strip_trailing_date(mut s: String) -> String {
    // `-20250805` or `-latest` at the end.
    if let Some((head, tail)) = s.rsplit_once('-') {
        if tail == "latest" || (tail.len() == 8 && tail.bytes().all(|b| b.is_ascii_digit())) {
            s = head.to_string();
        }
    }
    s
}

/// A model id without what only distinguishes hosting: Bedrock region and `anthropic.` prefix,
/// `-v1:0`, Vertex `@date`, a trailing date, `.` written as `-` (OpenRouter's `5.5`).
fn normalize_id(id: &str) -> String {
    let mut s = id.trim().to_ascii_lowercase();
    if let Some((_, rest)) = split_bedrock_region(&s) {
        s = rest.to_string();
    }
    if let Some(rest) = s.strip_prefix("anthropic.") {
        s = rest.to_string();
    }
    if let Some((head, _)) = s.split_once('@') {
        s = head.to_string();
    }
    if let Some((head, tail)) = s.rsplit_once("-v") {
        if tail
            .split(':')
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
        {
            s = head.to_string();
        }
    }
    s = strip_trailing_date(s);
    s.replace('.', "-")
}

/// The numbers in an id, in order (`claude-opus-5-5` -> [5, 5]).
fn version_of(id: &str) -> Vec<u64> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in id.chars() {
        if c.is_ascii_digit() {
            cur.push(c);
        } else if !cur.is_empty() {
            out.push(cur.parse().unwrap_or(0));
            cur.clear();
        }
    }
    if !cur.is_empty() {
        out.push(cur.parse().unwrap_or(0));
    }
    out
}

/// The newest model of a family (`opus`, `sonnet`, `haiku`, ...) a provider lists, by the
/// version numbers in its id. Dated duplicates are ignored.
fn latest_of_family<'a>(models: &'a BTreeMap<String, Price>, family: &str) -> Option<&'a str> {
    let marker = format!("claude-{family}");
    models
        .keys()
        .filter(|k| {
            let n = normalize_id(k);
            n == marker || n.starts_with(&format!("{marker}-"))
        })
        .filter(|k| !k.contains("latest") && !k.starts_with('~') && !k.contains("-2025"))
        .max_by_key(|k| version_of(&normalize_id(k)[marker.len()..]))
        .map(String::as_str)
}

/// The price of `id` among one provider's models: exact id, then the same model hosted
/// differently, then a bare family (`claude-opus`, `opus`) as the newest of the family.
fn find_in<'a>(models: &'a BTreeMap<String, Price>, id: &str) -> Option<(&'a str, &'a Price)> {
    if let Some((k, p)) = models.get_key_value(id) {
        return Some((k.as_str(), p));
    }
    let wanted = normalize_id(id);
    // Same model, other spelling: prefer the entry that spells it the way it was asked for
    // (a region-less id over a regional one, a regional one over `global.`).
    let mut same: Vec<(&String, &Price)> = models
        .iter()
        .filter(|(k, _)| normalize_id(k) == wanted)
        .collect();
    same.sort_by_key(|(k, _)| {
        (
            (id.contains('/') != k.contains('/')) as u8,
            k.starts_with("global.") as u8,
            k.len(),
        )
    });
    if let Some((k, p)) = same.first() {
        return Some((k.as_str(), p));
    }
    let family = wanted
        .strip_prefix("claude-")
        .unwrap_or(&wanted)
        .trim_start_matches('-');
    if ["opus", "sonnet", "haiku", "fable"].contains(&family) {
        let k = latest_of_family(models, family)?;
        return models.get_key_value(k).map(|(k, p)| (k.as_str(), p));
    }
    None
}

/// Which table entry a harness + model refers to: `(provider, model id)`.
///
/// * `provider/model` (opencode and pi style) names its provider (`claude-agent` and
///   `claude-code` are Anthropic's own);
/// * a Bedrock-style id (`us.anthropic.…`, `global.anthropic.…`, `anthropic.…`) is `amazon-bedrock`;
/// * the claude harness, and any `claude-…` id, is `anthropic`; `…@date` ids are Vertex's;
/// * `gpt-…`/`o3` and the codex harness are `openai`, `gemini-…` and antigravity are `google`;
/// * anything else (local endpoints, custom models) is unknown: `None`.
pub fn map_model(harness: &str, model: &str) -> Option<(String, String)> {
    let raw = model.trim();
    let m = raw.split('[').next().unwrap_or(raw).trim();
    if m.is_empty() {
        return None;
    }
    let harness = normalize_harness_name(harness);
    if let Some((provider, rest)) = m.split_once('/') {
        let provider = match provider.trim().to_ascii_lowercase().as_str() {
            "claude-agent" | "claude-code" | "claude" => "anthropic".to_string(),
            "bedrock" => "amazon-bedrock".to_string(),
            "vertex" | "google-vertex" => "google-vertex-anthropic".to_string(),
            other => other.to_string(),
        };
        return Some((provider, rest.trim().to_string()));
    }
    let lower = m.to_ascii_lowercase();
    if split_bedrock_region(&lower).is_some() || lower.starts_with("anthropic.") {
        return Some(("amazon-bedrock".to_string(), m.to_string()));
    }
    if lower.contains('@') && lower.starts_with("claude") {
        return Some(("google-vertex-anthropic".to_string(), m.to_string()));
    }
    let claude_like = lower.starts_with("claude")
        || (harness == "claude" && ["opus", "sonnet", "haiku"].contains(&lower.as_str()));
    if claude_like || harness == "claude" {
        return Some(("anthropic".to_string(), m.to_string()));
    }
    if lower.starts_with("gpt-") || lower.starts_with("o3") || lower.starts_with("o4") {
        return Some(("openai".to_string(), m.to_string()));
    }
    if lower.starts_with("gemini") {
        return Some(("google".to_string(), m.to_string()));
    }
    match harness.as_str() {
        "codex" => Some(("openai".to_string(), m.to_string())),
        "antigravity" => Some(("google".to_string(), m.to_string())),
        _ => None,
    }
}

// ---------------------------------------------------------------------------------------------
// Overrides
// ---------------------------------------------------------------------------------------------

/// One `[provider."model"]` entry of `.prism/pricing.toml`; unset fields keep the source's price.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OverrideEntry {
    pub input: Option<f64>,
    pub output: Option<f64>,
    pub cache_read: Option<f64>,
    pub cache_write: Option<f64>,
}

/// provider -> model -> override.
pub type Overrides = BTreeMap<String, BTreeMap<String, OverrideEntry>>;

/// Read `.prism/pricing.toml` text. A broken file is an error naming the problem.
pub fn parse_overrides(text: &str) -> Result<Overrides, String> {
    let root: toml::Value = toml::from_str(text).map_err(|e| format!("{OVERRIDES_REL}: {e}"))?;
    let mut out = Overrides::new();
    let Some(providers) = root.as_table() else {
        return Ok(out);
    };
    let float = |t: &toml::value::Table, k: &str| {
        t.get(k)
            .and_then(|v| v.as_float().or_else(|| v.as_integer().map(|i| i as f64)))
            .filter(|n| n.is_finite() && *n >= 0.0)
    };
    for (provider, models) in providers {
        let Some(models) = models.as_table() else {
            return Err(format!(
                "{OVERRIDES_REL}: `{provider}` must be a table of models: [{provider}.\"model-id\"]"
            ));
        };
        for (model, entry) in models {
            let Some(t) = entry.as_table() else {
                return Err(format!(
                    "{OVERRIDES_REL}: `{provider}.{model}` must be a table with input and output prices"
                ));
            };
            out.entry(provider.clone()).or_default().insert(
                model.clone(),
                OverrideEntry {
                    input: float(t, "input"),
                    output: float(t, "output"),
                    cache_read: float(t, "cache_read"),
                    cache_write: float(t, "cache_write"),
                },
            );
        }
    }
    Ok(out)
}

/// The file's key `(provider, model)` for a harness + model: the entry already there that the
/// lookup would use, else the mapped table entry, else `custom` (local and unlisted models).
fn override_key(overrides: &Overrides, harness: &str, model: &str) -> (String, String) {
    let raw = model.trim();
    let mapped = map_model(harness, model);
    let existing = overrides.iter().find_map(|(prov, models)| {
        models.keys().find_map(|m| {
            let hit = match &mapped {
                Some((mp, id)) if prov == mp => m == id || normalize_id(m) == normalize_id(id),
                _ => m == raw,
            };
            hit.then(|| (prov.clone(), m.clone()))
        })
    });
    existing.unwrap_or_else(|| mapped.unwrap_or_else(|| ("custom".to_string(), raw.to_string())))
}

fn toml_key(s: &str) -> String {
    if !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        s.to_string()
    } else {
        toml_string(s)
    }
}

/// `.prism/pricing.toml` text for `overrides`, in the documented `[provider."model"]` format.
pub fn render_overrides(overrides: &Overrides) -> String {
    let mut out = String::new();
    for (provider, models) in overrides {
        for (model, e) in models {
            out.push_str(&format!(
                "[{}.{}]\n",
                toml_key(provider),
                toml_string(model)
            ));
            for (k, v) in [
                ("input", e.input),
                ("output", e.output),
                ("cache_read", e.cache_read),
                ("cache_write", e.cache_write),
            ] {
                if let Some(v) = v {
                    out.push_str(&format!("{k} = {v:?}\n"));
                }
            }
            out.push('\n');
        }
    }
    out
}

fn read_overrides(workspace: &Path) -> Result<Overrides, String> {
    match std::fs::read_to_string(workspace.join(OVERRIDES_REL)) {
        Ok(text) => parse_overrides(&text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Overrides::new()),
        Err(e) => Err(format!("{OVERRIDES_REL}: {e}")),
    }
}

fn write_overrides(workspace: &Path, overrides: &Overrides) -> Result<(), String> {
    let path = workspace.join(OVERRIDES_REL);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(&path, render_overrides(overrides))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// Person: type a price (USD per million tokens) for a model into `.prism/pricing.toml`.
/// Input and output are required; cache prices are optional. Other entries are kept (comments in
/// the file are not).
pub fn set_override(
    workspace: &Path,
    harness: &str,
    model: &str,
    entry: OverrideEntry,
) -> Result<(), String> {
    if model.trim().is_empty() {
        return Err("Enter a model id.".to_string());
    }
    for (name, v) in [
        ("Input", entry.input),
        ("Output", entry.output),
        ("Cache read", entry.cache_read),
        ("Cache write", entry.cache_write),
    ] {
        match v {
            None if name == "Input" || name == "Output" => {
                return Err(format!("{name} price is needed."));
            }
            Some(n) if !n.is_finite() || n < 0.0 => {
                return Err(format!("{name} price must be a number, zero or more."));
            }
            _ => {}
        }
    }
    let mut all = read_overrides(workspace)?;
    let (provider, id) = override_key(&all, harness, model);
    all.entry(provider).or_default().insert(id, entry);
    write_overrides(workspace, &all)
}

/// Person: remove the typed price for a model (the source's price applies again).
pub fn clear_override(workspace: &Path, harness: &str, model: &str) -> Result<(), String> {
    let mut all = read_overrides(workspace)?;
    let (provider, id) = override_key(&all, harness, model);
    if let Some(models) = all.get_mut(&provider) {
        models.remove(&id);
        if models.is_empty() {
            all.remove(&provider);
        }
    }
    write_overrides(workspace, &all)
}

// ---------------------------------------------------------------------------------------------
// Fetching and the cache
// ---------------------------------------------------------------------------------------------

/// How prices are obtained. The default talks to the network and the `aws` CLI; tests inject
/// their own.
pub trait PriceFetcher {
    /// The text at `url` (a models.dev-format JSON).
    fn fetch_text(&self, url: &str) -> Result<String, String>;
    /// Bedrock prices from the `aws` CLI, or why they are unavailable.
    fn fetch_aws(&self) -> Result<PriceTable, String>;
}

/// The bundled HTTP client for URLs, the `aws` CLI for `source = "aws"`.
#[derive(Debug, Clone, Copy, Default)]
pub struct CurlFetcher;

/// Run `cmd`, kill it after `secs`, return stdout.
fn run_with_timeout(mut cmd: Command, secs: u64) -> Result<String, String> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let mut stdout = child.stdout.take().ok_or("no stdout")?;
    let mut stderr = child.stderr.take().ok_or("no stderr")?;
    let out = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        buf
    });
    let err = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stderr.read_to_end(&mut buf);
        buf
    });
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if start.elapsed() > Duration::from_secs(secs) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("timed out after {secs}s"));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(40)),
            Err(e) => return Err(e.to_string()),
        }
    };
    let stdout = out.join().unwrap_or_default();
    let stderr = err.join().unwrap_or_default();
    if !status.success() {
        let msg = String::from_utf8_lossy(&stderr).trim().to_string();
        return Err(if msg.is_empty() {
            format!("exited with {status}")
        } else {
            msg.lines().next().unwrap_or("").to_string()
        });
    }
    Ok(String::from_utf8_lossy(&stdout).into_owned())
}

impl PriceFetcher for CurlFetcher {
    fn fetch_text(&self, url: &str) -> Result<String, String> {
        if !url.contains("://") {
            return std::fs::read_to_string(url).map_err(|e| format!("{url}: {e}"));
        }
        let opts = crate::http::HttpOptions {
            connect_timeout_secs: 6,
            max_time_secs: FETCH_TIMEOUT_SECS,
            user_agent: Some(USER_AGENT),
            follow_redirects: true,
            ..Default::default()
        };
        let reply = crate::http::request(url, None, &opts)
            .map_err(|e| format!("could not fetch {url}: {e}"))?;
        if reply.status >= 400 {
            return Err(format!(
                "could not fetch {url}: HTTP status {}",
                reply.status
            ));
        }
        Ok(reply.body)
    }

    fn fetch_aws(&self) -> Result<PriceTable, String> {
        let mut version = crate::process_util::command("aws");
        version.arg("--version");
        run_with_timeout(version, 10).map_err(|_| "the `aws` CLI is not installed".to_string())?;
        let mut cmd = crate::process_util::command("aws");
        cmd.args([
            "pricing",
            "get-products",
            "--service-code",
            "AmazonBedrockFoundationModels",
            "--region",
            "us-east-1",
            "--filters",
            "Type=TERM_MATCH,Field=provider,Value=Anthropic",
            "--max-results",
            "100",
            "--output",
            "json",
        ]);
        let out = run_with_timeout(cmd, 40)
            .map_err(|e| format!("`aws pricing get-products` failed (is the CLI configured with access to the Price List API?): {e}"))?;
        parse_aws_products(&out)
    }
}

/// Bedrock prices from `aws pricing get-products` output (a `PriceList` of JSON strings): the
/// on-demand input/output (and cache) token prices per model, as `amazon-bedrock` entries.
pub fn parse_aws_products(text: &str) -> Result<PriceTable, String> {
    let root: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("unreadable `aws pricing` output: {e}"))?;
    let list = root
        .get("PriceList")
        .and_then(|l| l.as_array())
        .ok_or("`aws pricing` returned no PriceList")?;
    let mut models: BTreeMap<String, Price> = BTreeMap::new();
    for item in list {
        let product: serde_json::Value = match item {
            serde_json::Value::String(s) => serde_json::from_str(s).unwrap_or_default(),
            other => other.clone(),
        };
        let attrs = &product["product"]["attributes"];
        let (Some(model), Some(kind)) = (
            attrs.get("model").and_then(|m| m.as_str()),
            attrs.get("inferenceType").and_then(|m| m.as_str()),
        ) else {
            continue;
        };
        let kind = kind.to_ascii_lowercase();
        if kind.contains("batch") || kind.contains("provisioned") {
            continue;
        }
        let Some(terms) = product["terms"]["OnDemand"].as_object() else {
            continue;
        };
        let Some((usd, unit)) = terms
            .values()
            .filter_map(|t| t["priceDimensions"].as_object())
            .flat_map(|d| d.values())
            .find_map(|d| {
                let usd = d["pricePerUnit"]["USD"].as_str()?.parse::<f64>().ok()?;
                Some((usd, d["unit"].as_str().unwrap_or("").to_ascii_lowercase()))
            })
        else {
            continue;
        };
        // Per million tokens; the list quotes per 1K tokens unless it says 1M.
        let per_million = if unit.contains("1m") {
            usd
        } else {
            usd * 1000.0
        };
        let id = format!(
            "anthropic.{}",
            model.trim().to_ascii_lowercase().replace([' ', '.'], "-")
        );
        let entry = models.entry(id).or_default();
        if kind.contains("cache") && kind.contains("read") {
            entry.cache_read = per_million;
        } else if kind.contains("cache") && kind.contains("write") {
            entry.cache_write = per_million;
        } else if kind.contains("input") {
            entry.input = per_million;
        } else if kind.contains("output") {
            entry.output = per_million;
        }
    }
    models.retain(|_, p| p.input > 0.0 && p.output > 0.0);
    if models.is_empty() {
        return Err("`aws pricing` listed no Bedrock Anthropic token prices".to_string());
    }
    Ok(BTreeMap::from([("amazon-bedrock".to_string(), models)]))
}

/// The user's PRISM cache folder: `$PRISM_CACHE_DIR`, else `$XDG_CACHE_HOME/prism`, else
/// `~/.cache/prism`.
pub fn default_cache_dir() -> Option<PathBuf> {
    let non_empty = |key: &str| std::env::var_os(key).filter(|v| !v.is_empty());
    if let Some(dir) = non_empty("PRISM_CACHE_DIR") {
        return Some(PathBuf::from(dir));
    }
    if let Some(dir) = non_empty("XDG_CACHE_HOME") {
        return Some(PathBuf::from(dir).join("prism"));
    }
    non_empty("HOME").map(|h| PathBuf::from(h).join(".cache/prism"))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CacheFile {
    fetched_at: u64,
    source: String,
    providers: PriceTable,
}

fn cache_name(source: &str, url: &str) -> String {
    // A small stable hash so two URLs never share a cache file.
    let mut h: u64 = 0xcbf29ce484222325;
    for b in url.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("pricing-{source}-{h:016x}.json")
}

fn read_cache(dir: &Option<PathBuf>, name: &str) -> Option<CacheFile> {
    let text = std::fs::read_to_string(dir.as_ref()?.join(name)).ok()?;
    serde_json::from_str(&text).ok()
}

fn write_cache(dir: &Option<PathBuf>, name: &str, file: &CacheFile) {
    let Some(dir) = dir else { return };
    let _ = std::fs::create_dir_all(dir);
    if let Ok(text) = serde_json::to_string(file) {
        let tmp = dir.join(format!("{name}.tmp"));
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(&tmp, dir.join(name));
        }
    }
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// When to go to the network.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refresh {
    /// Never: the cache as it is (what a run and the library's estimates use).
    CacheOnly,
    /// When there is no cache or it is older than `refresh_hours`.
    IfStale,
    /// Now (`prism pricing refresh`).
    Force,
}

/// Where a load looks and what it may do. `for_user` is the real thing.
pub struct Env<'a> {
    pub cache_dir: Option<PathBuf>,
    pub now: u64,
    pub fetcher: &'a dyn PriceFetcher,
}

/// A fetcher that never uses the network (`PRISM_PRICING_OFFLINE=1`): the cache and local files.
#[derive(Debug, Clone, Copy, Default)]
pub struct OfflineFetcher;

impl PriceFetcher for OfflineFetcher {
    fn fetch_text(&self, url: &str) -> Result<String, String> {
        // A local file is not the network.
        if !url.contains("://") {
            return std::fs::read_to_string(url).map_err(|e| format!("{url}: {e}"));
        }
        Err("offline (PRISM_PRICING_OFFLINE is set)".to_string())
    }
    fn fetch_aws(&self) -> Result<PriceTable, String> {
        Err("offline (PRISM_PRICING_OFFLINE is set)".to_string())
    }
}

impl Env<'static> {
    /// The real cache folder and fetchers; `PRISM_PRICING_OFFLINE=1` keeps everything off the
    /// network.
    pub fn for_user() -> Env<'static> {
        static CURL: CurlFetcher = CurlFetcher;
        static OFFLINE: OfflineFetcher = OfflineFetcher;
        let offline = std::env::var_os("PRISM_PRICING_OFFLINE").is_some_and(|v| !v.is_empty());
        Env {
            cache_dir: default_cache_dir(),
            now: now_secs(),
            fetcher: if offline { &OFFLINE } else { &CURL },
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The price book
// ---------------------------------------------------------------------------------------------

/// What a person is told about the prices in use.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PriceStatus {
    /// `[budget] enabled`.
    pub enabled: bool,
    /// The configured source (`models.dev`, `aws`, `url`, `file`, `none`).
    pub source: String,
    pub url: Option<String>,
    pub refresh_hours: u64,
    /// When the table in use was fetched (epoch seconds); none for `file`, `none` and no cache.
    pub fetched_at: Option<u64>,
    /// The cache is older than `refresh_hours`.
    pub stale: bool,
    /// Prices from the source (not counting overrides) are loaded.
    pub loaded: bool,
    /// Models in the source's table.
    pub models: usize,
    /// Entries in `.prism/pricing.toml`.
    pub overrides: usize,
    /// A problem or fallback worth saying: no network, aws unavailable, broken overrides file.
    pub note: Option<String>,
}

/// Where a price came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    Override,
    Source,
}

/// The price found for a harness + model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Located {
    pub provider: String,
    pub model: String,
    pub price: Price,
    pub origin: Origin,
}

/// The prices in force for a workspace: the chosen source's table plus the overrides.
#[derive(Debug, Clone)]
pub struct PriceBook {
    pub table: PriceTable,
    pub overrides: Overrides,
    pub status: PriceStatus,
    /// Model ids served by the project's own endpoints (`[models.endpoints]`): never priced from
    /// the table, only from an override.
    local_models: Vec<String>,
}

impl PriceBook {
    /// A book with no prices (cost tracking off, or `source = "none"`).
    fn empty(cfg: &PrismConfig, note: Option<String>) -> Self {
        let p = cfg.pricing_config();
        PriceBook {
            table: PriceTable::new(),
            overrides: Overrides::new(),
            status: PriceStatus {
                enabled: cfg.budget_enabled(),
                source: p.source.as_str().to_string(),
                url: p.url.clone(),
                refresh_hours: p.refresh_hours,
                fetched_at: None,
                stale: false,
                loaded: false,
                models: 0,
                overrides: 0,
                note,
            },
            local_models: Vec::new(),
        }
    }

    /// A book over a given table, for tests and callers that already have one.
    pub fn from_table(table: PriceTable, overrides: Overrides) -> Self {
        let mut book = PriceBook::empty(&crate::default_starter_config(), None);
        book.status.models = table.values().map(BTreeMap::len).sum();
        book.status.overrides = overrides.values().map(BTreeMap::len).sum();
        book.status.loaded = !table.is_empty();
        book.table = table;
        book.overrides = overrides;
        book
    }

    /// Prices for `workspace` under `cfg`. With `[budget] enabled = false` this does nothing at
    /// all (no file read, no network). The network is used only as `refresh` says, and a failure
    /// is a note, never an error: the cache (however old) and then no price are the fallbacks.
    pub fn load(workspace: &Path, cfg: &PrismConfig, refresh: Refresh, env: &Env) -> PriceBook {
        if !cfg.budget_enabled() {
            return PriceBook::empty(cfg, Some("cost tracking and limits are off".to_string()));
        }
        let p = cfg.pricing_config();
        let mut book = PriceBook::empty(cfg, None);
        let mut notes: Vec<String> = Vec::new();
        book.local_models = cfg
            .models_config()
            .endpoints
            .iter()
            .flat_map(|(k, e)| [k.clone(), e.model.clone()])
            .filter(|m| !m.trim().is_empty())
            .collect();

        if let Ok(text) = std::fs::read_to_string(workspace.join(OVERRIDES_REL)) {
            match parse_overrides(&text) {
                Ok(o) => {
                    book.status.overrides = o.values().map(BTreeMap::len).sum();
                    book.overrides = o;
                }
                Err(e) => notes.push(e),
            }
        }

        let models_dev = |notes: &mut Vec<String>, url: &str, source: &str| {
            fetch_cached(env, refresh, source, url, p.refresh_hours, notes)
        };
        let loaded: Option<(PriceTable, u64)> = match p.source {
            PricingSource::None => {
                notes.push(
                    "no price source (`prism pricing source models.dev` turns prices on)"
                        .to_string(),
                );
                None
            }
            PricingSource::File => None,
            PricingSource::ModelsDev => models_dev(&mut notes, MODELS_DEV_URL, "models.dev"),
            PricingSource::Url => match p.url.as_deref().map(str::trim).filter(|u| !u.is_empty()) {
                Some(url) => models_dev(&mut notes, url, "url"),
                None => {
                    notes.push("`[pricing] source = \"url\"` needs `url = \"…\"`".to_string());
                    None
                }
            },
            PricingSource::Aws => {
                let base = models_dev(&mut notes, MODELS_DEV_URL, "models.dev");
                match fetch_aws_cached(env, refresh, p.refresh_hours) {
                    Ok(Some((aws, at))) => {
                        let (mut table, base_at) = base.unwrap_or_default();
                        table.insert(
                            "amazon-bedrock".to_string(),
                            aws.get("amazon-bedrock").cloned().unwrap_or_default(),
                        );
                        Some((table, at.max(base_at)))
                    }
                    Ok(None) => base,
                    Err(_) => {
                        notes.push(AWS_FALLBACK_NOTE.to_string());
                        base
                    }
                }
            }
        };
        if let Some((table, at)) = loaded {
            book.status.models = table.values().map(BTreeMap::len).sum();
            book.status.loaded = true;
            book.status.fetched_at = (at > 0).then_some(at);
            book.status.stale =
                at > 0 && env.now.saturating_sub(at) >= p.refresh_hours.max(1) * 3600;
            book.table = table;
        }
        if !notes.is_empty() {
            book.status.note = Some(notes.join("; "));
        }
        book
    }

    /// The price of a harness + model: an override wins over the source's table. Unknown models
    /// and local endpoints have none.
    pub fn lookup(&self, harness: &str, model: &str) -> Option<Located> {
        let mapped = map_model(harness, model);
        let local = self.local_models.iter().any(|m| m == model.trim());
        let base: Option<(String, String, Price)> = if local {
            None
        } else {
            mapped.as_ref().and_then(|(provider, id)| {
                let models = self.table.get(provider)?;
                let (k, p) = find_in(models, id)?;
                Some((provider.clone(), k.to_string(), p.clone()))
            })
        };
        // Overrides: the mapped provider first, then any provider that lists the model as written.
        let raw = model.trim();
        let candidates: Vec<(&String, &String, &OverrideEntry)> = self
            .overrides
            .iter()
            .flat_map(|(prov, models)| models.iter().map(move |(m, e)| (prov, m, e)))
            .filter(|(prov, m, _)| match &mapped {
                Some((mp, id)) if *prov == mp => {
                    m.as_str() == id || normalize_id(m) == normalize_id(id)
                }
                _ => m.as_str() == raw,
            })
            .collect();
        if let Some((prov, m, e)) = candidates.first() {
            let mut price = base.as_ref().map(|b| b.2.clone()).unwrap_or_default();
            let complete = base.is_some() || (e.input.is_some() && e.output.is_some());
            if complete {
                if let Some(v) = e.input {
                    price.input = v;
                }
                if let Some(v) = e.output {
                    price.output = v;
                }
                if let Some(v) = e.cache_read {
                    price.cache_read = v;
                }
                if let Some(v) = e.cache_write {
                    price.cache_write = v;
                }
                return Some(Located {
                    provider: (*prov).clone(),
                    model: (*m).clone(),
                    price,
                    origin: Origin::Override,
                });
            }
        }
        base.map(|(provider, model, price)| Located {
            provider,
            model,
            price,
            origin: Origin::Source,
        })
    }

    /// The newest Opus the table knows (Anthropic's), for converting Opus costs to another model.
    pub fn newest_opus(&self) -> Option<Located> {
        let models = self.table.get("anthropic")?;
        let id = latest_of_family(models, "opus")?;
        self.lookup("claude", id)
    }
}

/// models.dev-format table from the cache or the network. `Some((table, fetched_at))`.
fn fetch_cached(
    env: &Env,
    refresh: Refresh,
    source: &str,
    url: &str,
    refresh_hours: u64,
    notes: &mut Vec<String>,
) -> Option<(PriceTable, u64)> {
    let name = cache_name(source, url);
    let cached = read_cache(&env.cache_dir, &name);
    let age_secs = |c: &CacheFile| env.now.saturating_sub(c.fetched_at);
    let fresh = cached
        .as_ref()
        .is_some_and(|c| age_secs(c) < refresh_hours.max(1) * 3600);
    let go = match refresh {
        Refresh::CacheOnly => false,
        Refresh::IfStale => !fresh,
        Refresh::Force => true,
    };
    if go {
        match env
            .fetcher
            .fetch_text(url)
            .and_then(|text| parse_models_dev(&text))
        {
            Ok(table) => {
                write_cache(
                    &env.cache_dir,
                    &name,
                    &CacheFile {
                        fetched_at: env.now,
                        source: source.to_string(),
                        providers: table.clone(),
                    },
                );
                return Some((table, env.now));
            }
            Err(e) => notes.push(match &cached {
                Some(c) => format!(
                    "could not refresh prices ({e}); using the copy from {}h ago",
                    age_secs(c) / 3600
                ),
                None => format!("no prices: {e}"),
            }),
        }
    }
    match cached {
        Some(c) => Some((c.providers, c.fetched_at)),
        None => {
            if !go {
                notes.push(
                    "no prices cached yet (`prism pricing refresh` fetches them)".to_string(),
                );
            }
            None
        }
    }
}

/// Bedrock prices from the cache or the `aws` CLI. `Ok(None)` = nothing cached and no fetch was due.
#[allow(clippy::type_complexity)]
fn fetch_aws_cached(
    env: &Env,
    refresh: Refresh,
    refresh_hours: u64,
) -> Result<Option<(PriceTable, u64)>, String> {
    let name = cache_name("aws", "aws-pricing-api");
    let cached = read_cache(&env.cache_dir, &name);
    let fresh = cached
        .as_ref()
        .is_some_and(|c| env.now.saturating_sub(c.fetched_at) < refresh_hours.max(1) * 3600);
    let go = match refresh {
        Refresh::CacheOnly => false,
        Refresh::IfStale => !fresh,
        Refresh::Force => true,
    };
    if go {
        match env.fetcher.fetch_aws() {
            Ok(table) => {
                write_cache(
                    &env.cache_dir,
                    &name,
                    &CacheFile {
                        fetched_at: env.now,
                        source: "aws".to_string(),
                        providers: table.clone(),
                    },
                );
                return Ok(Some((table, env.now)));
            }
            Err(e) if cached.is_none() => return Err(e),
            Err(_) => {}
        }
    }
    Ok(cached.map(|c| (c.providers, c.fetched_at)))
}

// ---------------------------------------------------------------------------------------------
// The project's roles
// ---------------------------------------------------------------------------------------------

/// A role of the project and the agent that runs it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoleAgent {
    pub role: String,
    pub harness: String,
    pub model: String,
}

/// The agent a role runs on, with model aliases resolved: `[roles.<role>]`, else the state's
/// model, else `[planning].default_execution_model` (`planner`: `default_model`).
pub fn role_agent(cfg: &PrismConfig, role: &str) -> RoleAgent {
    let state_model = cfg
        .state_machines
        .implementation
        .states
        .iter()
        .find(|s| s.role_key() == role)
        .and_then(|s| s.model.clone());
    let default_model = match role {
        "planner" => cfg.planning.default_model.clone(),
        _ => state_model.unwrap_or_else(|| cfg.planning.default_execution_model.clone()),
    };
    let default_model = cfg.resolve_model_alias(&default_model);
    let agent = crate::agents::resolve_role_agent(cfg, role, &default_model);
    RoleAgent {
        role: role.to_string(),
        harness: agent.pair.harness,
        model: agent.pair.model,
    }
}

/// The model that does the release acceptance: `[acceptance].model`, else the
/// `high_stakes_review` role's, else the `milestone_e2e` role's.
pub fn acceptance_agent(cfg: &PrismConfig) -> RoleAgent {
    let mut agent = if cfg.role_config("high_stakes_review").is_some() {
        role_agent(cfg, "high_stakes_review")
    } else {
        role_agent(cfg, "milestone_e2e")
    };
    agent.role = "acceptance".to_string();
    if let Some(model) = cfg.acceptance_config().model {
        agent.model = cfg.resolve_model_alias(&model);
    }
    agent
}

/// Every role the project uses, in a stable order: the planner, the agent states of the
/// implementation machine, the other `[roles]` entries, then release acceptance.
pub fn project_roles(cfg: &PrismConfig) -> Vec<RoleAgent> {
    let mut names: Vec<String> = vec!["planner".to_string()];
    for s in cfg
        .state_machines
        .implementation_machines()
        .flat_map(|m| m.states.iter())
    {
        if s.step_kind() == crate::state_machine::StepKind::Agent {
            names.push(s.role_key());
        }
    }
    let mut extra: Vec<String> = cfg.roles.keys().cloned().collect();
    extra.sort();
    names.extend(extra);
    let mut seen = std::collections::HashSet::new();
    names.retain(|n| n != "acceptance" && n != "other" && seen.insert(n.clone()));
    let mut out: Vec<RoleAgent> = names.iter().map(|n| role_agent(cfg, n)).collect();
    if cfg.acceptance_config().enabled {
        out.push(acceptance_agent(cfg));
    }
    out
}

/// One row of the price table a person sees.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PriceRow {
    pub role: String,
    pub harness: String,
    pub model: String,
    /// The provider entry used; none when the model is unknown or local.
    pub provider: Option<String>,
    pub price: Option<Price>,
    pub origin: Option<Origin>,
}

/// What `prism pricing show` and Settings display.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PricingView {
    pub status: PriceStatus,
    pub rows: Vec<PriceRow>,
    /// Typed prices of models no role uses (role and harness are empty).
    #[serde(default)]
    pub other_overrides: Vec<PriceRow>,
}

impl PriceBook {
    pub fn row_for(&self, agent: &RoleAgent) -> PriceRow {
        let found = self.lookup(&agent.harness, &agent.model);
        PriceRow {
            role: agent.role.clone(),
            harness: agent.harness.clone(),
            model: agent.model.clone(),
            provider: found.as_ref().map(|l| l.provider.clone()),
            origin: found.as_ref().map(|l| l.origin.clone()),
            price: found.map(|l| l.price),
        }
    }

    /// The status and a price row for every role of the project.
    pub fn view(&self, cfg: &PrismConfig) -> PricingView {
        if !cfg.budget_enabled() {
            return PricingView {
                status: self.status.clone(),
                rows: Vec::new(),
                other_overrides: Vec::new(),
            };
        }
        let rows: Vec<PriceRow> = project_roles(cfg).iter().map(|a| self.row_for(a)).collect();
        let mut other_overrides = Vec::new();
        for (provider, models) in &self.overrides {
            for (model, e) in models {
                let used = rows.iter().any(|r| {
                    r.origin == Some(Origin::Override)
                        && r.provider.as_deref() == Some(provider.as_str())
                        && self
                            .lookup(&r.harness, &r.model)
                            .is_some_and(|l| &l.model == model)
                });
                if used {
                    continue;
                }
                let (Some(input), Some(output)) = (e.input, e.output) else {
                    continue;
                };
                other_overrides.push(PriceRow {
                    role: String::new(),
                    harness: String::new(),
                    model: model.clone(),
                    provider: Some(provider.clone()),
                    price: Some(Price {
                        input,
                        output,
                        cache_read: e.cache_read.unwrap_or(0.0),
                        cache_write: e.cache_write.unwrap_or(0.0),
                        tiers: Vec::new(),
                    }),
                    origin: Some(Origin::Override),
                });
            }
        }
        PricingView {
            status: self.status.clone(),
            rows,
            other_overrides,
        }
    }
}

/// `$4.00 / $20.00` style text for one price (per million tokens).
pub fn price_text(p: &Price) -> String {
    let m = |v: f64| format!("${v:.2}");
    let mut out = format!("{} in / {} out", m(p.input), m(p.output));
    if p.cache_read > 0.0 || p.cache_write > 0.0 {
        out.push_str(&format!(
            " (cache read {} / write {})",
            m(p.cache_read),
            m(p.cache_write)
        ));
    }
    for t in &p.tiers {
        out.push_str(&format!(
            "; over {}k context {} in / {} out",
            t.context_over / 1000,
            m(t.input),
            m(t.output)
        ));
    }
    out
}

/// `prism pricing show` text.
pub fn view_text(v: &PricingView) -> String {
    use std::fmt::Write as _;
    let s = &v.status;
    let mut out = String::from("PRISM Pricing\n");
    if !s.enabled {
        out.push_str(
            "  Cost tracking and limits are off (`prism budget on`): no prices are used.\n",
        );
        return out;
    }
    let _ = writeln!(
        out,
        "  Source: {}{}",
        s.source,
        s.url
            .as_deref()
            .map(|u| format!(" ({u})"))
            .unwrap_or_default()
    );
    match s.fetched_at {
        Some(at) => {
            let age = now_secs().saturating_sub(at) / 60;
            let _ = writeln!(
                out,
                "  Fetched: {} minutes ago{} (refreshes every {}h)",
                age,
                if s.stale { ", stale" } else { "" },
                s.refresh_hours
            );
        }
        None => {
            let _ = writeln!(out, "  Fetched: never");
        }
    }
    let _ = writeln!(
        out,
        "  Models in the table: {}; overrides in {OVERRIDES_REL}: {}",
        s.models, s.overrides
    );
    if let Some(n) = &s.note {
        let _ = writeln!(out, "  Note: {n}");
    }
    let _ = writeln!(
        out,
        "  Prices per million tokens, for this project's roles:"
    );
    for r in &v.rows {
        let _ = writeln!(
            out,
            "    {} ({}:{}): {}",
            r.role,
            r.harness,
            r.model,
            match (&r.price, &r.provider) {
                (Some(p), Some(prov)) => format!(
                    "{} [{prov}{}]",
                    price_text(p),
                    if r.origin == Some(Origin::Override) {
                        ", override"
                    } else {
                        ""
                    }
                ),
                _ => "no price (unknown or local model)".to_string(),
            }
        );
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Writing the settings
// ---------------------------------------------------------------------------------------------

fn config_path(workspace: &Path) -> PathBuf {
    workspace.join("prism.config.toml")
}

fn toml_string(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Person: write `[pricing] source` (and `url`) to the workspace config, keeping the rest.
pub fn set_source(
    workspace: &Path,
    source: PricingSource,
    url: Option<&str>,
) -> Result<(), String> {
    if source == PricingSource::Url && url.map(str::trim).unwrap_or("").is_empty() {
        return Err("`source = \"url\"` needs a URL: `prism pricing source url <url>`".to_string());
    }
    let path = config_path(workspace);
    let mut text =
        std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    text =
        crate::budget::set_value_in_text(&text, "pricing", "source", &toml_string(source.as_str()));
    if source == PricingSource::Url {
        text = crate::budget::set_value_in_text(
            &text,
            "pricing",
            "url",
            &toml_string(url.unwrap_or("").trim()),
        );
    }
    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// The view for a workspace: its config, the book for `refresh`, the roles' prices.
pub fn workspace_view(
    workspace: &Path,
    refresh: Refresh,
    env: &Env,
) -> Result<PricingView, String> {
    let cfg = PrismConfig::load_from_file(config_path(workspace)).map_err(|e| e.to_string())?;
    Ok(PriceBook::load(workspace, &cfg, refresh, env).view(&cfg))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = include_str!("../tests/data/models_dev_excerpt.json");

    fn table() -> PriceTable {
        parse_models_dev(FIXTURE).unwrap()
    }

    fn book() -> PriceBook {
        PriceBook::from_table(table(), Overrides::new())
    }

    fn price(book: &PriceBook, harness: &str, model: &str) -> Option<(f64, f64)> {
        book.lookup(harness, model)
            .map(|l| (l.price.input, l.price.output))
    }

    #[test]
    fn parses_prices_cache_and_context_tiers() {
        let t = table();
        let opus = &t["anthropic"]["claude-opus-5-5"];
        assert_eq!((opus.input, opus.output), (4.0, 20.0));
        assert_eq!((opus.cache_read, opus.cache_write), (0.2, 5.0));
        let haiku = &t["anthropic"]["claude-haiku-5-5"];
        assert_eq!((haiku.input, haiku.output), (0.1, 0.5));
        assert_eq!(haiku.tiers.len(), 1);
        assert_eq!(haiku.tiers[0].context_over, 100_000);
        assert_eq!((haiku.tiers[0].input, haiku.tiers[0].output), (0.5, 2.5));
        assert!(parse_models_dev("[]").is_err());
        assert!(parse_models_dev("nonsense").is_err());
    }

    #[test]
    fn claude_harness_and_claude_ids_map_to_anthropic() {
        let b = book();
        assert_eq!(price(&b, "claude", "claude-sonnet-5-5"), Some((2.0, 10.0)));
        assert_eq!(
            price(&b, "claude", "claude-opus-5-5[1m]"),
            Some((4.0, 20.0))
        );
        // A bare family is the newest of it.
        assert_eq!(price(&b, "claude", "opus"), Some((4.0, 20.0)));
        assert_eq!(price(&b, "opencode", "claude-haiku"), Some((0.1, 0.5)));
        // opencode's claude-agent provider is Anthropic's own.
        assert_eq!(
            price(&b, "opencode", "claude-agent/claude-sonnet-5-5"),
            Some((2.0, 10.0))
        );
    }

    #[test]
    fn bedrock_regional_ids_cost_ten_percent_more_and_global_ones_the_same() {
        let b = book();
        let regional = price(&b, "claude", "us.anthropic.claude-sonnet-5-5").unwrap();
        let global = price(&b, "claude", "global.anthropic.claude-sonnet-5-5").unwrap();
        let direct = price(&b, "claude", "claude-sonnet-5-5").unwrap();
        assert_eq!(global, direct);
        assert!((regional.0 - direct.0 * 1.1).abs() < 1e-9, "{regional:?}");
        assert!((regional.1 - direct.1 * 1.1).abs() < 1e-9);
        let l = b
            .lookup("claude", "us.anthropic.claude-sonnet-5-5")
            .unwrap();
        assert_eq!(l.provider, "amazon-bedrock");
        // The same model in another region the table does not list is found by its name.
        assert_eq!(
            b.lookup("claude", "eu.anthropic.claude-haiku-5-5")
                .unwrap()
                .provider,
            "amazon-bedrock"
        );
        // A dated Bedrock id finds its entry.
        assert_eq!(
            price(
                &b,
                "opencode",
                "amazon-bedrock/anthropic.claude-opus-4-1-20250805-v1:0"
            ),
            Some((15.0, 75.0))
        );
    }

    #[test]
    fn vertex_and_openrouter_ids_find_their_providers() {
        let b = book();
        let v = b
            .lookup(
                "opencode",
                "google-vertex-anthropic/claude-sonnet-5-5@default",
            )
            .unwrap();
        assert_eq!(v.provider, "google-vertex-anthropic");
        assert_eq!((v.price.input, v.price.output), (2.0, 10.0));
        let v = b.lookup("claude", "claude-opus-5-5@default").unwrap();
        assert_eq!(v.provider, "google-vertex-anthropic");
        // OpenRouter writes versions with dots; PRISM configs with dashes.
        let o = b
            .lookup("opencode", "openrouter/anthropic/claude-sonnet-5-5")
            .unwrap();
        assert_eq!(o.provider, "openrouter");
        assert_eq!(o.model, "anthropic/claude-sonnet-5.5");
        assert_eq!((o.price.input, o.price.output), (2.0, 10.0));
        assert_eq!(price(&b, "codex", "gpt-5-mini"), Some((0.25, 2.0)));
    }

    #[test]
    fn unknown_and_local_models_have_no_price() {
        let b = book();
        assert_eq!(price(&b, "opencode", "inkling-2-mini"), None);
        assert_eq!(price(&b, "pi", "local-qwen"), None);
        assert_eq!(price(&b, "opencode", "mystery/model-9"), None);
        assert_eq!(price(&b, "claude", "claude-nonexistent-9"), None);
        // An endpoint of the project is local even when its model id looks like a table entry.
        let mut b = book();
        b.local_models = vec!["claude-sonnet-5-5".to_string()];
        assert_eq!(price(&b, "opencode", "claude-sonnet-5-5"), None);
    }

    #[test]
    fn overrides_win_for_a_listed_model_and_give_local_models_a_price() {
        let text = r#"
[anthropic."claude-opus-5-5"]
input = 3.0
output = 15.0

[anthropic."claude-sonnet-5-5"]
input = 1.0

[local."inkling-2-mini"]
input = 0.05
output = 0.1
"#;
        let o = parse_overrides(text).unwrap();
        let b = PriceBook::from_table(table(), o);
        let l = b.lookup("claude", "claude-opus-5-5").unwrap();
        assert_eq!(l.origin, Origin::Override);
        assert_eq!((l.price.input, l.price.output), (3.0, 15.0));
        // Cache prices not overridden stay the source's.
        assert_eq!(l.price.cache_read, 0.2);
        // A partial override keeps the other prices of the source.
        assert_eq!(price(&b, "claude", "claude-sonnet-5-5"), Some((1.0, 10.0)));
        assert_eq!(price(&b, "opencode", "inkling-2-mini"), Some((0.05, 0.1)));
        // Untouched models keep the source's prices.
        assert_eq!(price(&b, "claude", "claude-haiku-5-5"), Some((0.1, 0.5)));
        assert!(parse_overrides("anthropic = 3").is_err());
    }

    struct Fake {
        text: Result<String, String>,
        aws: Result<PriceTable, String>,
        calls: std::cell::Cell<u32>,
    }
    impl Fake {
        fn ok() -> Self {
            Fake {
                text: Ok(FIXTURE.to_string()),
                aws: Err("the `aws` CLI is not installed".to_string()),
                calls: Default::default(),
            }
        }
        fn offline() -> Self {
            Fake {
                text: Err("could not fetch: offline".to_string()),
                ..Fake::ok()
            }
        }
    }
    impl PriceFetcher for Fake {
        fn fetch_text(&self, _url: &str) -> Result<String, String> {
            self.calls.set(self.calls.get() + 1);
            self.text.clone()
        }
        fn fetch_aws(&self) -> Result<PriceTable, String> {
            self.calls.set(self.calls.get() + 1);
            self.aws.clone()
        }
    }

    fn scratch(tag: &str) -> PathBuf {
        let dir = crate::test_tmp::registered(format!(
            "prism-pricing-{tag}-{}-{}",
            std::process::id(),
            now_secs()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn env<'a>(dir: &Path, now: u64, f: &'a Fake) -> Env<'a> {
        Env {
            cache_dir: Some(dir.join("cache")),
            now,
            fetcher: f,
        }
    }

    fn cfg_with(source: &str) -> PrismConfig {
        let mut cfg = crate::default_starter_config();
        cfg.pricing = Some(crate::config::PricingConfig {
            source: PricingSource::parse(source).unwrap(),
            url: (source == "url").then(|| "https://example.test/prices.json".to_string()),
            refresh_hours: 24,
        });
        cfg
    }

    #[test]
    fn a_fresh_cache_is_used_without_the_network_and_a_stale_one_is_refreshed() {
        let dir = scratch("fresh");
        let ws = dir.join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        let cfg = cfg_with("models.dev");
        let f = Fake::ok();
        let t0 = 1_000_000;

        // Nothing cached and the library's cache-only mode: no price, no network.
        let b = PriceBook::load(&ws, &cfg, Refresh::CacheOnly, &env(&dir, t0, &f));
        assert_eq!(f.calls.get(), 0);
        assert!(!b.status.loaded);
        assert!(b
            .status
            .note
            .as_deref()
            .unwrap()
            .contains("prism pricing refresh"));

        // The first refresh-if-stale fetches and caches, stamping the fetch time.
        let b = PriceBook::load(&ws, &cfg, Refresh::IfStale, &env(&dir, t0, &f));
        assert_eq!(f.calls.get(), 1);
        assert_eq!(b.status.fetched_at, Some(t0));
        assert_eq!(price(&b, "claude", "claude-opus-5-5"), Some((4.0, 20.0)));

        // 23 hours later: still fresh, no fetch.
        let b = PriceBook::load(&ws, &cfg, Refresh::IfStale, &env(&dir, t0 + 23 * 3600, &f));
        assert_eq!(f.calls.get(), 1);
        assert!(!b.status.stale);
        assert_eq!(price(&b, "claude", "claude-opus-5-5"), Some((4.0, 20.0)));

        // 25 hours later: due, so it fetches again.
        let b = PriceBook::load(&ws, &cfg, Refresh::IfStale, &env(&dir, t0 + 25 * 3600, &f));
        assert_eq!(f.calls.get(), 2);
        assert_eq!(b.status.fetched_at, Some(t0 + 25 * 3600));

        // Force fetches even when fresh.
        PriceBook::load(&ws, &cfg, Refresh::Force, &env(&dir, t0 + 25 * 3600, &f));
        assert_eq!(f.calls.get(), 3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn offline_falls_back_to_the_cache_then_to_no_price_and_never_errors() {
        let dir = scratch("offline");
        let ws = dir.join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        let cfg = cfg_with("models.dev");
        let t0 = 5_000_000;
        // Offline with nothing cached: no price, a note that says why.
        let off = Fake::offline();
        let b = PriceBook::load(&ws, &cfg, Refresh::IfStale, &env(&dir, t0, &off));
        assert!(!b.status.loaded);
        assert!(b.status.note.as_deref().unwrap().contains("offline"));
        assert_eq!(price(&b, "claude", "claude-opus-5-5"), None);

        // A cache from earlier, now stale and offline: the cache is used and the note says so.
        PriceBook::load(&ws, &cfg, Refresh::IfStale, &env(&dir, t0, &Fake::ok()));
        let later = t0 + 72 * 3600;
        let b = PriceBook::load(&ws, &cfg, Refresh::IfStale, &env(&dir, later, &off));
        assert_eq!(price(&b, "claude", "claude-opus-5-5"), Some((4.0, 20.0)));
        assert!(b.status.stale);
        let note = b.status.note.unwrap();
        assert!(note.contains("using the copy from 72h ago"), "{note}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_custom_url_is_fetched_and_cached_apart_from_models_dev() {
        let dir = scratch("url");
        let ws = dir.join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        let f = Fake::ok();
        let b = PriceBook::load(&ws, &cfg_with("url"), Refresh::IfStale, &env(&dir, 10, &f));
        assert_eq!(price(&b, "claude", "claude-opus-5-5"), Some((4.0, 20.0)));
        // The models.dev cache is separate, so it is still empty.
        let b = PriceBook::load(
            &ws,
            &cfg_with("models.dev"),
            Refresh::CacheOnly,
            &env(&dir, 10, &f),
        );
        assert!(!b.status.loaded);
        // `url` without a url says what is missing.
        let mut cfg = cfg_with("url");
        cfg.pricing.as_mut().unwrap().url = None;
        let b = PriceBook::load(&ws, &cfg, Refresh::IfStale, &env(&dir, 10, &f));
        assert!(b.status.note.unwrap().contains("needs `url"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn file_and_none_never_touch_the_network_and_file_still_uses_the_overrides() {
        let dir = scratch("filenone");
        let ws = dir.join("ws");
        std::fs::create_dir_all(ws.join(".prism")).unwrap();
        std::fs::write(
            ws.join(OVERRIDES_REL),
            "[anthropic.\"claude-opus-5-5\"]\ninput = 7.0\noutput = 35.0\n",
        )
        .unwrap();
        let f = Fake::ok();
        for source in ["file", "none"] {
            let b = PriceBook::load(&ws, &cfg_with(source), Refresh::Force, &env(&dir, 1, &f));
            assert_eq!(f.calls.get(), 0, "{source} fetched");
            assert!(!b.status.loaded);
            assert_eq!(price(&b, "claude", "claude-sonnet-5-5"), None, "{source}");
            // Overrides always win, whatever the source.
            assert_eq!(
                price(&b, "claude", "claude-opus-5-5"),
                Some((7.0, 35.0)),
                "{source}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn aws_without_the_cli_says_so_and_falls_back_to_models_dev() {
        let dir = scratch("aws");
        let ws = dir.join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        let f = Fake::ok(); // aws = Err(not installed)
        let b = PriceBook::load(&ws, &cfg_with("aws"), Refresh::IfStale, &env(&dir, 3, &f));
        let note = b.status.note.clone().unwrap();
        assert!(
            note.contains("Couldn't read AWS prices; using estimates"),
            "{note}"
        );
        assert_eq!(price(&b, "claude", "claude-opus-5-5"), Some((4.0, 20.0)));
        assert_eq!(
            price(&b, "claude", "us.anthropic.claude-sonnet-5-5").map(|p| p.0),
            Some(2.2)
        );

        // With AWS prices available, they replace the Bedrock entries only.
        let aws_json = r#"{"PriceList":[
          "{\"product\":{\"attributes\":{\"model\":\"Claude Sonnet 5.5\",\"inferenceType\":\"Input tokens\"}},\"terms\":{\"OnDemand\":{\"a\":{\"priceDimensions\":{\"b\":{\"unit\":\"1K tokens\",\"pricePerUnit\":{\"USD\":\"0.0021\"}}}}}}}",
          "{\"product\":{\"attributes\":{\"model\":\"Claude Sonnet 5.5\",\"inferenceType\":\"Output tokens\"}},\"terms\":{\"OnDemand\":{\"a\":{\"priceDimensions\":{\"b\":{\"unit\":\"1K tokens\",\"pricePerUnit\":{\"USD\":\"0.0105\"}}}}}}}"
        ]}"#;
        let aws = parse_aws_products(aws_json).unwrap();
        let p = &aws["amazon-bedrock"]["anthropic.claude-sonnet-5-5"];
        assert!((p.input - 2.1).abs() < 1e-9 && (p.output - 10.5).abs() < 1e-9);
        let f = Fake {
            aws: Ok(aws),
            ..Fake::ok()
        };
        let dir2 = scratch("aws2");
        let b = PriceBook::load(&ws, &cfg_with("aws"), Refresh::IfStale, &env(&dir2, 3, &f));
        assert_eq!(b.status.note, None);
        assert_eq!(
            price(&b, "opencode", "amazon-bedrock/anthropic.claude-sonnet-5-5"),
            Some((2.1, 10.5))
        );
        assert_eq!(price(&b, "claude", "claude-sonnet-5-5"), Some((2.0, 10.0)));
        assert!(parse_aws_products("{}").is_err());
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&dir2);
    }

    #[test]
    fn bad_or_empty_aws_data_never_errors_and_an_override_still_wins() {
        for bad in [
            "",
            "not json",
            "{}",
            r#"{"PriceList":[]}"#,
            r#"{"PriceList":["x"]}"#,
        ] {
            assert!(parse_aws_products(bad).is_err(), "{bad:?}");
        }
        let dir = scratch("awsbad");
        let ws = dir.join("ws");
        std::fs::create_dir_all(ws.join(".prism")).unwrap();
        std::fs::write(
            ws.join(OVERRIDES_REL),
            "[anthropic.\"claude-opus-5-5\"]\ninput = 7.0\noutput = 35.0\n",
        )
        .unwrap();
        // AWS and models.dev both unreadable: no panic, a plain note, estimates, override wins.
        let f = Fake {
            text: Err("offline".to_string()),
            ..Fake::ok()
        };
        let b = PriceBook::load(&ws, &cfg_with("aws"), Refresh::Force, &env(&dir, 3, &f));
        let note = b.status.note.clone().unwrap_or_default();
        assert!(note.contains(AWS_FALLBACK_NOTE), "{note}");
        assert_eq!(price(&b, "claude", "claude-sonnet-5-5"), None);
        assert_eq!(price(&b, "claude", "claude-opus-5-5"), Some((7.0, 35.0)));
        // AWS broken but models.dev fine: models.dev prices stand, override still wins.
        let f = Fake::ok();
        let b = PriceBook::load(&ws, &cfg_with("aws"), Refresh::Force, &env(&dir, 4, &f));
        assert_eq!(price(&b, "claude", "claude-sonnet-5-5"), Some((2.0, 10.0)));
        assert_eq!(price(&b, "claude", "claude-opus-5-5"), Some((7.0, 35.0)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn with_cost_tracking_off_nothing_is_read_or_fetched() {
        let dir = scratch("off");
        let ws = dir.join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        let mut cfg = cfg_with("models.dev");
        cfg.budget = Some(crate::config::BudgetConfig { enabled: false });
        let f = Fake::ok();
        let b = PriceBook::load(&ws, &cfg, Refresh::Force, &env(&dir, 1, &f));
        assert_eq!(f.calls.get(), 0);
        assert!(!dir.join("cache").exists());
        assert!(!b.status.enabled && !b.status.loaded);
        assert!(b.view(&cfg).rows.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_projects_roles_are_priced_by_their_agents() {
        let mut cfg = crate::default_starter_config();
        cfg.planning.default_model = "claude-opus".to_string();
        cfg.planning.default_execution_model = "claude-haiku".to_string();
        cfg.harness.active = "opencode".to_string();
        let b = book();
        let view = b.view(&cfg);
        let row = |role: &str| view.rows.iter().find(|r| r.role == role).unwrap().clone();
        assert_eq!(row("planner").price.unwrap().output, 20.0);
        assert_eq!(row("implement").price.unwrap().output, 0.5);
        assert_eq!(row("implement").provider.as_deref(), Some("anthropic"));
        assert!(view_text(&view).contains("implement (opencode:claude-haiku)"));
    }
}
