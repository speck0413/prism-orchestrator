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
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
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
