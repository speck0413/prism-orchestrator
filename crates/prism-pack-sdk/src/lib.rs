//! Writing a PRISM domain pack.
//!
//! A pack answers four messages (`describe`, `detect`, `digest`, `run`) with JSON. PRISM runs one
//! process per call: the message name is argv, the request is JSON on stdin and the reply is JSON
//! on stdout. A sidecar pack is any program that does that. A native pack is a `cdylib` that
//! exports three C functions; PRISM's own `prism pack-host` loads it, calls it once and exits, so
//! a crash in the pack never takes PRISM down. [`export_pack!`] generates the three exports:
//!
//! ```ignore
//! fn handle(message: &str, input: &[u8]) -> Vec<u8> { prism_pack_sdk::unsupported() }
//! prism_pack_sdk::export_pack!(handle);
//! ```
//!
//! A pack never starts agents, models or tools; PRISM runs every command. An unknown message gets
//! [`unsupported`], and PRISM then uses the file defaults.

use serde::{Deserialize, Serialize};
use std::ffi::{c_char, CStr};
use std::panic::{catch_unwind, AssertUnwindSafe};

/// Version of the C ABI and the JSON protocol this SDK speaks. Fields are only ever added.
pub const ABI: u32 = 1;

/// The four messages.
pub const MESSAGES: [&str; 4] = ["describe", "detect", "digest", "run"];

/// What `describe` returns. Unknown fields are kept in `extra`, so a pack built on a newer SDK
/// still reads on an older PRISM.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Describe {
    pub id: String,
    pub version: String,
    /// Lowest and highest protocol version the pack speaks.
    #[serde(default)]
    pub protocol_min: u32,
    #[serde(default)]
    pub protocol_max: u32,
    #[serde(default)]
    pub summary: String,
    /// The flows this pack brings (each is a workflow folder inside the pack).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flows: Vec<FlowDecl>,
    /// Case-insensitive texts that must not appear in the files a ticket owns (inline lint
    /// suppressions such as `verilator lint_off`). Checked at the merge gate. Either a list of
    /// texts, or a table `{ patterns = [...], globs = [...], message = "..." }`.
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub gate_lint: serde_json::Value,
    /// The layer vocabulary of the domain, offered to the planner for `layers_impacted`. Either a
    /// list of names, or a table of groups (`{ Design = ["Datapath", ...], ... }`).
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub layers: serde_json::Value,
    /// Markdown file in the pack folder added to the planner's prompt.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub planner_fragment: String,
    /// Markdown file in the pack folder added to the interview prompt.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub interview_fragment: String,
    /// `[planner] fragments = [...] interview = [...]`: markdown files inside the pack.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub planner: Option<PlannerDecl>,
    /// Which files belong to the pack's domain, and which flow each kind of file runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domains: Option<DomainsDecl>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// `[planner]` of a manifest.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannerDecl {
    #[serde(default)]
    pub fragments: Vec<String>,
    #[serde(default)]
    pub interview: Vec<String>,
}

/// `[domains]` of a manifest.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DomainsDecl {
    /// Files of the domain whatever the flow (`rtl/**`).
    #[serde(default)]
    pub globs: Vec<String>,
    /// Flow id to the globs that run it; `<name>` stands for any one folder name.
    #[serde(default)]
    pub owned_paths: std::collections::BTreeMap<String, Vec<String>>,
    /// Files only a reviewer changes (waivers).
    #[serde(default)]
    pub reviewer_owned: Vec<String>,
}

fn strings(value: &serde_json::Value) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect()
}

impl Describe {
    /// The inline-suppression texts of `gate_lint`.
    pub fn gate_lint_patterns(&self) -> Vec<String> {
        match &self.gate_lint {
            serde_json::Value::Array(_) => strings(&self.gate_lint),
            serde_json::Value::Object(t) => t.get("patterns").map(strings).unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    /// The files `gate_lint` applies to (empty: every file a ticket owns).
    pub fn gate_lint_globs(&self) -> Vec<String> {
        self.gate_lint.get("globs").map(strings).unwrap_or_default()
    }

    /// The layer names, flattened.
    pub fn layer_names(&self) -> Vec<String> {
        match &self.layers {
            serde_json::Value::Array(_) => strings(&self.layers),
            serde_json::Value::Object(t) => t
                .iter()
                .filter(|(k, _)| k.as_str() != "required_groups")
                .flat_map(|(_, v)| strings(v))
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Planner prompt fragments (markdown files inside the pack).
    pub fn planner_fragments(&self) -> Vec<String> {
        let mut out: Vec<String> = Some(self.planner_fragment.clone())
            .filter(|f| !f.trim().is_empty())
            .into_iter()
            .collect();
        out.extend(self.planner.iter().flat_map(|p| p.fragments.clone()));
        out
    }

    /// Interview prompt fragments (markdown files inside the pack).
    pub fn interview_fragments(&self) -> Vec<String> {
        let mut out: Vec<String> = Some(self.interview_fragment.clone())
            .filter(|f| !f.trim().is_empty())
            .into_iter()
            .collect();
        out.extend(self.planner.iter().flat_map(|p| p.interview.clone()));
        out
    }

    /// `(id, tier, base_role)` of every expert the manifest lists.
    pub fn experts(&self) -> Vec<(String, String, String)> {
        self.extra
            .get("experts")
            .and_then(|e| e.as_array())
            .into_iter()
            .flatten()
            .filter_map(|e| {
                let get = |k: &str| e.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
                let id = get("id");
                (!id.is_empty()).then(|| (id, get("tier"), get("base_role").to_string()))
            })
            .collect()
    }
}

/// One flow a pack brings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlowDecl {
    /// The key of `[state_machines.flows.<id>]`.
    pub id: String,
    /// The domain tickets of this flow belong to (default: the pack id).
    #[serde(default)]
    pub domain: String,
    /// Files that belong to this flow; the most specific glob wins.
    #[serde(default)]
    pub globs: Vec<String>,
    /// Folder inside the pack with this flow's `workflow.toml` (`folder` in a pack.toml).
    #[serde(default, alias = "folder")]
    pub workflow: String,
    /// The flow tickets get when no glob says otherwise (one per pack).
    #[serde(default)]
    pub default: bool,
    /// One line for people.
    #[serde(default)]
    pub summary: String,
    /// Install this flow only when these setup answers have these values.
    #[serde(default)]
    pub installed_when: std::collections::BTreeMap<String, String>,
}

/// Request of `detect`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DetectRequest {
    pub root: String,
}

/// Reply of `detect`: how sure the pack is that the folder is its domain.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Detected {
    pub score: u32,
    #[serde(default)]
    pub reasons: Vec<String>,
    #[serde(default)]
    pub globs: Vec<String>,
}

/// Request of `digest`: `kind` is `log`, `evidence` or `brief`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DigestRequest {
    pub kind: String,
    #[serde(default)]
    pub exit_code: Option<i32>,
    #[serde(default)]
    pub paths: Vec<String>,
}

/// One finding of a digest.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    pub file: String,
    #[serde(default)]
    pub line: u32,
    #[serde(default)]
    pub rule: String,
    #[serde(default)]
    pub severity: String,
    pub message: String,
}

/// Reply of `digest`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DigestReply {
    #[serde(default)]
    pub findings: Vec<Finding>,
    #[serde(default)]
    pub summary: String,
}

/// Request of `run` (`prism pack run <pack> <tool> <args>`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RunRequest {
    pub tool: String,
    #[serde(default)]
    pub args: Vec<String>,
    /// The folder the tool works in (the project, or a ticket's folder). The pack itself runs in
    /// its own folder.
    #[serde(default)]
    pub cwd: String,
    /// The `PRISM_*` variables of the caller (the ticket's id, flow, domain and owned paths).
    #[serde(default)]
    pub env: std::collections::BTreeMap<String, String>,
}

/// The reply that means "I do not know this message": PRISM applies the file default.
pub fn unsupported() -> Vec<u8> {
    br#"{"unsupported":true}"#.to_vec()
}

/// A reply that reports a failure of the pack itself.
pub fn error_reply(message: &str) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({ "error": message })).unwrap_or_else(|_| unsupported())
}

/// Serialize `value` as a reply.
pub fn reply<T: Serialize>(value: &T) -> Vec<u8> {
    serde_json::to_vec(value).unwrap_or_else(|e| error_reply(&e.to_string()))
}

/// Run `handler` and turn a panic into an error reply: a panic must never unwind across the C
/// boundary.
pub fn guarded(handler: fn(&str, &[u8]) -> Vec<u8>, message: &str, input: &[u8]) -> Vec<u8> {
    catch_unwind(AssertUnwindSafe(|| handler(message, input)))
        .unwrap_or_else(|_| error_reply("the pack panicked"))
}

/// Body of the exported `prism_pack_call`. Returns a buffer owned by the pack, to be handed back
/// to `prism_pack_free` with the length written to `out_len`.
///
/// # Safety
/// `message` must be a NUL-terminated string, `input` must point to `input_len` bytes (or be
/// null with a zero length) and `out_len` must be writable.
pub unsafe fn ffi_call(
    handler: fn(&str, &[u8]) -> Vec<u8>,
    message: *const c_char,
    input: *const u8,
    input_len: usize,
    out_len: *mut usize,
) -> *mut u8 {
    let message = if message.is_null() {
        String::new()
    } else {
        CStr::from_ptr(message).to_string_lossy().into_owned()
    };
    let input: &[u8] = if input.is_null() || input_len == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(input, input_len)
    };
    let out = guarded(handler, &message, input).into_boxed_slice();
    *out_len = out.len();
    Box::into_raw(out) as *mut u8
}

/// Body of the exported `prism_pack_free`.
///
/// # Safety
/// `ptr` and `len` must come from one `ffi_call`, and be freed once.
pub unsafe fn ffi_free(ptr: *mut u8, len: usize) {
    if !ptr.is_null() {
        drop(Box::from_raw(std::ptr::slice_from_raw_parts_mut(ptr, len)));
    }
}

/// Generates the three C exports (`prism_pack_abi`, `prism_pack_call`, `prism_pack_free`) around
/// `handler: fn(&str, &[u8]) -> Vec<u8>`.
#[macro_export]
macro_rules! export_pack {
    ($handler:path) => {
        #[no_mangle]
        pub extern "C" fn prism_pack_abi() -> u32 {
            $crate::ABI
        }

        /// # Safety
        /// Called by PRISM's pack host with valid pointers.
        #[no_mangle]
        pub unsafe extern "C" fn prism_pack_call(
            message: *const ::std::ffi::c_char,
            input: *const u8,
            input_len: usize,
            out_len: *mut usize,
        ) -> *mut u8 {
            $crate::ffi_call($handler, message, input, input_len, out_len)
        }

        /// # Safety
        /// Called by PRISM's pack host with a buffer from `prism_pack_call`.
        #[no_mangle]
        pub unsafe extern "C" fn prism_pack_free(ptr: *mut u8, len: usize) {
            $crate::ffi_free(ptr, len)
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boom(_: &str, _: &[u8]) -> Vec<u8> {
        panic!("boom")
    }

    #[test]
    fn a_panic_becomes_an_error_reply() {
        let out = guarded(boom, "describe", b"{}");
        let v: serde_json::Value = serde_json::from_slice(&out).unwrap();
        assert!(v["error"].as_str().unwrap().contains("panicked"));
    }

    #[test]
    fn describe_keeps_fields_it_does_not_know() {
        let d: Describe = serde_json::from_str(
            r#"{"id":"sv","version":"1","protocol_min":1,"protocol_max":1,"summary":"s","experts":[1]}"#,
        )
        .unwrap();
        assert_eq!(d.extra["experts"][0], 1);
        assert!(serde_json::to_string(&d).unwrap().contains("experts"));
    }
}
