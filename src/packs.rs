//! Domain packs: discovery, the one-process-per-call transport, and trust.
//!
//! A pack teaches PRISM a domain (SystemVerilog, say) with data, prompts and four JSON messages:
//! `describe`, `detect`, `digest` and `run`. A pack never starts agents, models or tools; PRISM
//! runs every command. The core knows nothing about any one domain.
//!
//! **Where packs live.** `<exe dir>/packs/<id>/` (shipped), the per-user folder
//! (`$PRISM_PACKS_DIR`, else the user's data folder) and `.prism/packs/<id>/` in a project.
//! Each folder has a `pack.toml`: `id`, `version`, and either `sidecar = ["program", "args"...]`
//! or `native = "file"` (a `.so`/`.dll`). Native code is never loaded from a project folder: a
//! project pack may only be a data-plus-script sidecar. An earlier folder wins when ids clash, so
//! a project cannot shadow an installed pack.
//!
//! **Transport.** Every call is a process: the message name is the last argument, the JSON
//! request goes in on stdin and the JSON reply comes out on stdout, under a timeout. A sidecar is
//! that process. A native library runs as `prism pack-host <lib> <message>`, which loads it,
//! calls `prism_pack_call` once and exits, so a crash never reaches PRISM. The C exports are
//! `prism_pack_abi`, `prism_pack_call` and `prism_pack_free` (see `prism-pack-sdk`). A reply of
//! `{"unsupported":true}` means "use the file default".
//!
//! **Trust.** A pack runs only after a person pinned the SHA-256 of its whole folder
//! ([`approve`]). Any change (an update, or an AI editing its own script) changes the hash and
//! asks again. **Failures.** Three failures in one run ([`MAX_FAILURES`]) switch the pack to its
//! file defaults for the rest of the run and raise one Needs-you card.

use crate::process_util;
use prism_pack_sdk::Describe;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

/// Version of the JSON protocol this PRISM speaks.
pub const PROTOCOL: u32 = prism_pack_sdk::ABI;
/// The file that makes a folder a pack.
pub const PACK_FILE: &str = "pack.toml";
/// Where a project keeps data-plus-script packs.
pub const PROJECT_PACKS_REL_DIR: &str = ".prism/packs";
/// Environment variable that replaces the per-user packs folder.
pub const USER_DIR_ENV: &str = "PRISM_PACKS_DIR";
/// Environment variable that names the executable that hosts native packs.
pub const HOST_EXE_ENV: &str = "PRISM_PACK_HOST";
/// Time limit of one call when `pack.toml` names none.
pub const DEFAULT_CALL_TIMEOUT_SECS: u64 = 30;
/// Failures in one run after which a pack is switched to its file defaults.
pub const MAX_FAILURES: u32 = 3;
/// Replies larger than this are garbage.
const MAX_REPLY_BYTES: usize = 8 << 20;
/// The trust store, next to the per-user packs.
const TRUST_FILE: &str = "trust.json";
const MAX_HASHED_FILES: usize = 5000;
const MAX_HASH_DEPTH: usize = 12;

// ---------------------------------------------------------------------------------------------
// Discovery
// ---------------------------------------------------------------------------------------------

/// Where a pack was found. Earlier variants win when two folders have the same id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// `<exe dir>/packs/<id>/`: shipped with PRISM.
    Exe,
    /// The per-user folder.
    User,
    /// `.prism/packs/<id>/` of a project (data and scripts only).
    Project,
}

/// How a pack is called.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Transport {
    /// A program and its arguments; the message name is added last. Runs in the pack folder.
    Sidecar(Vec<String>),
    /// A library file (inside the pack folder) hosted by `prism pack-host`.
    Native(PathBuf),
}

/// One pack folder, read and checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pack {
    pub id: String,
    pub version: String,
    pub dir: PathBuf,
    pub source: Source,
    pub transport: Transport,
    pub timeout_secs: u64,
}

#[derive(Debug, Deserialize)]
struct PackFile {
    id: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    sidecar: Option<Vec<String>>,
    #[serde(default)]
    native: Option<String>,
    #[serde(default)]
    timeout_secs: Option<u64>,
}

/// The packs found, and what was wrong with the folders that are not packs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Discovery {
    pub packs: Vec<Pack>,
    pub problems: Vec<String>,
}

impl Discovery {
    pub fn get(&self, id: &str) -> Option<&Pack> {
        self.packs.iter().find(|p| p.id == id)
    }
}

/// A usable pack id: lowercase letters, digits, `-` and `_`, starting with a letter or digit.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 32
        && id.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

/// Whether `rel` names a file strictly inside the pack folder. Both `/` and `\` separate parts
/// (a pack written on Windows must not escape on Linux and the reverse), and a drive, a root, a
/// UNC share or any `..` is refused.
pub fn is_inside_pack(rel: &str) -> bool {
    let rel = rel.trim();
    if rel.is_empty() || rel.contains('\0') {
        return false;
    }
    let bytes = rel.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        return false;
    }
    if rel.starts_with('/') || rel.starts_with('\\') {
        return false;
    }
    let normal = rel.replace('\\', "/");
    !normal.split('/').any(|part| part == "..")
        && Path::new(&normal)
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

/// Read one pack folder.
pub fn load_pack(dir: &Path, source: Source) -> Result<Pack, String> {
    let name = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let raw = std::fs::read_to_string(dir.join(PACK_FILE))
        .map_err(|e| format!("{}: no readable {PACK_FILE} ({e})", dir.display()))?;
    let file: PackFile = toml::from_str(&raw)
        .map_err(|e| format!("{}: {PACK_FILE} is not valid: {e}", dir.display()))?;
    if !valid_id(&file.id) {
        return Err(format!(
            "{}: `{}` is not a usable pack id (lowercase letters, digits, - and _)",
            dir.display(),
            file.id
        ));
    }
    if file.id != name {
        return Err(format!(
            "{}: the folder is named `{name}` but the pack id is `{}`",
            dir.display(),
            file.id
        ));
    }
    let transport = match (file.sidecar, file.native) {
        (Some(_), Some(_)) => {
            return Err(format!(
                "pack `{}` names both a sidecar and a native library; choose one",
                file.id
            ))
        }
        (None, None) => {
            return Err(format!(
                "pack `{}` names neither `sidecar` nor `native`",
                file.id
            ))
        }
        (Some(cmd), None) => {
            let Some(first) = cmd.first().filter(|s| !s.trim().is_empty()) else {
                return Err(format!("pack `{}` has an empty `sidecar` command", file.id));
            };
            let has_sep = first.contains('/') || first.contains('\\');
            if has_sep && !is_inside_pack(first) {
                return Err(format!(
                    "pack `{}`: the sidecar program `{first}` must be a bare program name or a path inside the pack",
                    file.id
                ));
            }
            Transport::Sidecar(cmd)
        }
        (None, Some(lib)) => {
            if source == Source::Project {
                return Err(format!(
                    "pack `{}` in this project names a native library; native code is never loaded from a project folder (install it next to PRISM or in your user packs folder)",
                    file.id
                ));
            }
            if !is_inside_pack(&lib) {
                return Err(format!(
                    "pack `{}`: the native library `{lib}` must be a file inside the pack folder",
                    file.id
                ));
            }
            Transport::Native(dir.join(lib.replace('\\', "/")))
        }
    };
    Ok(Pack {
        id: file.id,
        version: file.version,
        dir: dir.to_path_buf(),
        source,
        transport,
        timeout_secs: file
            .timeout_secs
            .filter(|s| *s > 0)
            .unwrap_or(DEFAULT_CALL_TIMEOUT_SECS),
    })
}

fn scan(dir: &Path, source: Source, out: &mut Discovery) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut dirs: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir() && p.join(PACK_FILE).is_file())
        .collect();
    dirs.sort();
    for path in dirs {
        match load_pack(&path, source) {
            Ok(pack) => {
                if out.packs.iter().any(|p| p.id == pack.id) {
                    out.problems.push(format!(
                        "{}: a pack `{}` is already installed elsewhere; the installed one is used",
                        path.display(),
                        pack.id
                    ));
                } else {
                    out.packs.push(pack);
                }
            }
            Err(problem) => out.problems.push(problem),
        }
    }
}

/// The per-user packs folder: `$PRISM_PACKS_DIR`, else the user's data folder.
pub fn user_dir() -> Option<PathBuf> {
    let non_empty = |key: &str| std::env::var_os(key).filter(|v| !v.is_empty());
    if let Some(dir) = non_empty(USER_DIR_ENV) {
        return Some(PathBuf::from(dir));
    }
    #[cfg(windows)]
    {
        non_empty("APPDATA").map(|d| PathBuf::from(d).join("prism").join("packs"))
    }
    #[cfg(not(windows))]
    {
        if let Some(dir) = non_empty("XDG_DATA_HOME") {
            return Some(PathBuf::from(dir).join("prism").join("packs"));
        }
        non_empty("HOME").map(|h| PathBuf::from(h).join(".local/share/prism/packs"))
    }
}

/// `<exe dir>/packs`, where packs shipped with PRISM live.
pub fn exe_packs_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()?
        .parent()
        .map(|p| p.join("packs"))
}

/// Find the packs of this computer and project. With no pack folder anywhere the result is empty
/// and nothing about PRISM changes.
pub fn discover(
    exe_packs: Option<&Path>,
    user_packs: Option<&Path>,
    project_root: Option<&Path>,
) -> Discovery {
    let mut out = Discovery::default();
    if let Some(dir) = exe_packs {
        scan(dir, Source::Exe, &mut out);
    }
    if let Some(dir) = user_packs {
        scan(dir, Source::User, &mut out);
    }
    if let Some(root) = project_root {
        scan(&root.join(PROJECT_PACKS_REL_DIR), Source::Project, &mut out);
    }
    out
}

/// [`discover`] with the standard folders.
pub fn discover_standard(project_root: Option<&Path>) -> Discovery {
    discover(
        exe_packs_dir().as_deref(),
        user_dir().as_deref(),
        project_root,
    )
}

// ---------------------------------------------------------------------------------------------
// Trust
// ---------------------------------------------------------------------------------------------

/// SHA-256 (hex) of a pack folder: every file's relative path (always with `/`), length and bytes,
/// in sorted order, so it is the same on every platform and changes with any edit.
pub fn pack_hash(dir: &Path) -> std::io::Result<String> {
    let mut files = Vec::new();
    collect_files(dir, dir, 0, &mut files)?;
    files.sort();
    let mut hasher = Sha256::new();
    for (rel, path) in files {
        let bytes = std::fs::read(&path)?;
        hasher.update((rel.len() as u64).to_le_bytes());
        hasher.update(rel.as_bytes());
        hasher.update((bytes.len() as u64).to_le_bytes());
        hasher.update(&bytes);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

fn collect_files(
    root: &Path,
    dir: &Path,
    depth: usize,
    out: &mut Vec<(String, PathBuf)>,
) -> std::io::Result<()> {
    if depth > MAX_HASH_DEPTH {
        return Err(std::io::Error::other(
            "the pack folder is nested too deeply",
        ));
    }
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            collect_files(root, &path, depth + 1, out)?;
        } else if path.is_file() {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            out.push((rel, path));
            if out.len() > MAX_HASHED_FILES {
                return Err(std::io::Error::other("the pack folder has too many files"));
            }
        }
    }
    Ok(())
}

/// A stable key for a pack folder in the trust store: forward slashes, no `\\?\` prefix, and
/// lower case when it is a Windows drive path (those compare case-insensitively).
pub fn trust_key(dir: &Path) -> String {
    let resolved = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    normalize_path_key(&resolved.to_string_lossy())
}

/// The pure part of [`trust_key`].
pub fn normalize_path_key(path: &str) -> String {
    let mut s = path.replace('\\', "/");
    if let Some(rest) = s.strip_prefix("//?/") {
        s = rest.to_string();
    }
    let b = s.as_bytes();
    if b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic() {
        s = s.to_lowercase();
    }
    while s.len() > 1 && s.ends_with('/') {
        s.pop();
    }
    s
}

/// What a person approved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrustEntry {
    pub id: String,
    pub version: String,
    pub sha256: String,
    pub approved_epoch_secs: u64,
}

/// Whether a pack may run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trust {
    /// The folder hashes to what a person approved.
    Trusted,
    /// Never approved.
    New { hash: String },
    /// Approved once, changed since.
    Changed { hash: String, approved: String },
}

impl Trust {
    pub fn is_trusted(&self) -> bool {
        matches!(self, Trust::Trusted)
    }
}

/// The approvals of this person, in one JSON file next to the user packs folder.
#[derive(Debug, Clone)]
pub struct TrustStore {
    path: PathBuf,
}

impl TrustStore {
    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// The store inside the per-user packs folder (a file, so discovery skips it).
    pub fn standard() -> Option<Self> {
        Some(Self::at(user_dir()?.join(TRUST_FILE)))
    }

    fn read(&self) -> BTreeMap<String, TrustEntry> {
        std::fs::read_to_string(&self.path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    fn write(&self, entries: &BTreeMap<String, TrustEntry>) -> std::io::Result<()> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(entries).unwrap_or_default())?;
        std::fs::rename(&tmp, &self.path)
    }

    /// The trust state of `pack` now.
    pub fn check(&self, pack: &Pack) -> Trust {
        let hash = pack_hash(&pack.dir).unwrap_or_default();
        match self.read().get(&trust_key(&pack.dir)) {
            None => Trust::New { hash },
            Some(entry) if !hash.is_empty() && entry.sha256 == hash => Trust::Trusted,
            Some(entry) => Trust::Changed {
                hash,
                approved: entry.sha256.clone(),
            },
        }
    }

    /// Pin the folder's hash as it is right now. Only a person's action may call this.
    pub fn approve(&self, pack: &Pack) -> std::io::Result<TrustEntry> {
        let entry = TrustEntry {
            id: pack.id.clone(),
            version: pack.version.clone(),
            sha256: pack_hash(&pack.dir)?,
            approved_epoch_secs: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0),
        };
        let mut entries = self.read();
        entries.insert(trust_key(&pack.dir), entry.clone());
        self.write(&entries)?;
        Ok(entry)
    }

    /// Forget an approval.
    pub fn revoke(&self, pack: &Pack) -> std::io::Result<()> {
        let mut entries = self.read();
        entries.remove(&trust_key(&pack.dir));
        self.write(&entries)
    }
}

// ---------------------------------------------------------------------------------------------
// One call
// ---------------------------------------------------------------------------------------------

/// Why a call produced no usable reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallError {
    /// Native code from a project folder: never loaded.
    NativeFromProject,
    /// The process could not be started.
    Spawn(String),
    /// The process ran past its time limit and was killed.
    Timeout(u64),
    /// The process exited with a failure or was killed (a crash).
    Crashed(String),
    /// The reply was not a JSON object, or too large.
    Garbage(String),
    /// The pack answered `{"error": ...}`.
    Reported(String),
}

impl std::fmt::Display for CallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CallError::NativeFromProject => {
                write!(f, "native code is never loaded from a project folder")
            }
            CallError::Spawn(e) => write!(f, "could not start the pack: {e}"),
            CallError::Timeout(s) => {
                write!(f, "the pack did not answer within {s}s and was stopped")
            }
            CallError::Crashed(e) => write!(f, "the pack crashed: {e}"),
            CallError::Garbage(e) => write!(f, "the pack's reply was not usable: {e}"),
            CallError::Reported(e) => write!(f, "the pack reported an error: {e}"),
        }
    }
}

/// A usable reply.
#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    /// A JSON object (the message's answer).
    Value(Value),
    /// The pack does not know this message: use the file default.
    Unsupported,
}

/// The executable that hosts native packs (`prism pack-host`): `$PRISM_PACK_HOST`, else this
/// executable when it is `prism`, else a `prism` next to it, else this executable.
pub fn host_exe() -> PathBuf {
    if let Some(p) = std::env::var_os(HOST_EXE_ENV).filter(|v| !v.is_empty()) {
        return PathBuf::from(p);
    }
    let me = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("prism"));
    let stem = me
        .file_stem()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if stem == "prism" {
        return me;
    }
    let sibling = me.with_file_name(if cfg!(windows) { "prism.exe" } else { "prism" });
    if sibling.is_file() {
        sibling
    } else {
        me
    }
}

/// Parse a pack's stdout.
pub fn parse_reply(stdout: &str) -> Result<Reply, CallError> {
    if stdout.len() > MAX_REPLY_BYTES {
        return Err(CallError::Garbage("the reply is too large".into()));
    }
    let value: Value = serde_json::from_str(stdout.trim())
        .map_err(|e| CallError::Garbage(format!("not JSON ({e})")))?;
    let Some(obj) = value.as_object() else {
        return Err(CallError::Garbage("not a JSON object".into()));
    };
    if let Some(err) = obj.get("error") {
        return Err(CallError::Reported(
            err.as_str().unwrap_or("unspecified").to_string(),
        ));
    }
    if obj.get("unsupported").and_then(Value::as_bool) == Some(true) {
        return Ok(Reply::Unsupported);
    }
    Ok(Reply::Value(value))
}

/// Run one call of `pack`: no trust check (see [`PackSession`]). `host` runs native packs.
pub fn call_once(
    pack: &Pack,
    host: &Path,
    message: &str,
    input: &Value,
    timeout: Duration,
) -> Result<Reply, CallError> {
    let mut cmd = match &pack.transport {
        Transport::Sidecar(parts) => {
            let first = &parts[0];
            let program = if first.contains('/') || first.contains('\\') {
                pack.dir.join(first.replace('\\', "/"))
            } else {
                PathBuf::from(first)
            };
            let mut c = process_util::command(program);
            c.args(&parts[1..]).arg(message);
            c
        }
        Transport::Native(lib) => {
            if pack.source == Source::Project {
                return Err(CallError::NativeFromProject);
            }
            let mut c = process_util::command(host);
            c.arg("pack-host").arg(lib).arg(message);
            c
        }
    };
    cmd.current_dir(&pack.dir)
        .env("PRISM_PACK_PROTOCOL", PROTOCOL.to_string());
    let payload = serde_json::to_vec(input).unwrap_or_else(|_| b"{}".to_vec());
    let out = process_util::run_command_isolated(&mut cmd, Some(timeout), Some(&payload))
        .map_err(|e| CallError::Spawn(e.to_string()))?;
    if out.timed_out {
        return Err(CallError::Timeout(timeout.as_secs()));
    }
    if !out.success() {
        let how = match out.status.and_then(|s| s.code()) {
            Some(code) => format!("exit code {code}"),
            None => "killed by a signal".to_string(),
        };
        let tail: String = out
            .stderr
            .trim()
            .chars()
            .rev()
            .take(300)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        return Err(CallError::Crashed(if tail.is_empty() {
            how
        } else {
            format!("{how}: {tail}")
        }));
    }
    parse_reply(&out.stdout)
}

// ---------------------------------------------------------------------------------------------
// A pack in a run
// ---------------------------------------------------------------------------------------------

/// Why the caller should use the file default instead of the pack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UseDefault {
    /// The pack said it does not know the message.
    Unsupported,
    /// Not approved (new or changed): waiting for a person.
    NotApproved,
    /// Three failures in this run.
    Disabled,
    /// This call failed.
    Failed(String),
}

/// A card for a person that a session wants raised (once each).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Card {
    /// The pack is new (`changed = false`) or changed and needs a person's approval.
    Approval {
        pack: String,
        version: String,
        dir: String,
        hash: String,
        changed: bool,
    },
    /// The pack failed [`MAX_FAILURES`] times and was switched off for the run.
    Failures {
        pack: String,
        failures: u32,
        reason: String,
    },
}

/// One pack for the length of one run: trust is checked before the first call and re-checked on
/// every call (an AI editing its pack mid-run stops it at once), failures are counted, and the
/// cards are handed out once.
pub struct PackSession {
    pack: Pack,
    store: TrustStore,
    host: PathBuf,
    timeout: Duration,
    failures: u32,
    last_failure: String,
    cards: Vec<Card>,
    approval_card_raised: bool,
}

impl PackSession {
    pub fn new(pack: Pack, store: TrustStore) -> Self {
        let timeout = Duration::from_secs(pack.timeout_secs);
        Self {
            pack,
            store,
            host: host_exe(),
            timeout,
            failures: 0,
            last_failure: String::new(),
            cards: Vec::new(),
            approval_card_raised: false,
        }
    }

    pub fn with_host(mut self, host: impl Into<PathBuf>) -> Self {
        self.host = host.into();
        self
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn pack(&self) -> &Pack {
        &self.pack
    }

    pub fn failures(&self) -> u32 {
        self.failures
    }

    /// Whether the pack has been switched to its file defaults for this run.
    pub fn disabled(&self) -> bool {
        self.failures >= MAX_FAILURES
    }

    /// The cards to raise now (each is returned once).
    pub fn take_cards(&mut self) -> Vec<Card> {
        std::mem::take(&mut self.cards)
    }

    /// Whether a person approved the pack as it is now. When not, the approval card is queued
    /// once (see [`PackSession::take_cards`]). Called at the start of a run and before every call.
    pub fn check_trust(&mut self) -> bool {
        let (hash, changed) = match self.store.check(&self.pack) {
            Trust::Trusted => {
                self.approval_card_raised = false;
                return true;
            }
            Trust::New { hash } => (hash, false),
            Trust::Changed { hash, .. } => (hash, true),
        };
        if !self.approval_card_raised {
            self.approval_card_raised = true;
            self.cards.push(Card::Approval {
                pack: self.pack.id.clone(),
                version: self.pack.version.clone(),
                dir: self.pack.dir.display().to_string(),
                hash,
                changed,
            });
        }
        false
    }

    /// The last failure's text (empty when none).
    pub fn last_failure(&self) -> &str {
        &self.last_failure
    }

    /// Call the pack, or say why the default applies. Never blocks past the timeout, never
    /// panics, and never lets a misbehaving pack stop the run.
    pub fn call(&mut self, message: &str, input: &Value) -> Result<Value, UseDefault> {
        if self.disabled() {
            return Err(UseDefault::Disabled);
        }
        if !self.check_trust() {
            return Err(UseDefault::NotApproved);
        }
        match call_once(&self.pack, &self.host, message, input, self.timeout) {
            Ok(Reply::Value(v)) => Ok(v),
            Ok(Reply::Unsupported) => Err(UseDefault::Unsupported),
            Err(err) => {
                self.failures += 1;
                self.last_failure = err.to_string();
                if self.failures == MAX_FAILURES {
                    self.cards.push(Card::Failures {
                        pack: self.pack.id.clone(),
                        failures: self.failures,
                        reason: self.last_failure.clone(),
                    });
                }
                Err(UseDefault::Failed(err.to_string()))
            }
        }
    }

    /// `describe`, checked: the protocol ranges must overlap and the id must match the folder.
    pub fn describe(&mut self) -> Result<Describe, UseDefault> {
        let value = self.call("describe", &serde_json::json!({}))?;
        let described: Describe = serde_json::from_value(value)
            .map_err(|e| UseDefault::Failed(format!("describe is not valid: {e}")))?;
        let max = if described.protocol_max == 0 {
            PROTOCOL
        } else {
            described.protocol_max
        };
        if described.protocol_min > PROTOCOL || max < PROTOCOL || described.id != self.pack.id {
            return Err(UseDefault::Failed(format!(
                "pack `{}` speaks protocol {}..{} (id `{}`) and this PRISM speaks {PROTOCOL}",
                self.pack.id, described.protocol_min, max, described.id
            )));
        }
        Ok(described)
    }
}

/// The text of a card, from `board/pack-card.md`.
pub fn card_text(workspace_root: &Path, card: &Card) -> String {
    use crate::prompts::{render, Data};
    let data = match card {
        Card::Approval {
            pack,
            version,
            dir,
            hash,
            changed,
        } => Data::new()
            .flag("is_approval", true)
            .flag("is_changed", *changed)
            .set("pack", pack.clone())
            .set("version", version.clone())
            .set("dir", dir.clone())
            .set("hash", hash.clone()),
        Card::Failures {
            pack,
            failures,
            reason,
        } => Data::new()
            .flag("is_approval", false)
            .flag("is_changed", false)
            .set("pack", pack.clone())
            .set("failures", failures.to_string())
            .set("reason", reason.clone()),
    };
    render(workspace_root, "board/pack-card", &data)
        .trim_end()
        .to_string()
}

/// Post a card on the ticket board (subject `pack:<id>`), where Needs-you shows it.
pub fn post_card(workspace_root: &Path, card: &Card) -> std::io::Result<()> {
    let (id, kind) = match card {
        Card::Approval { pack, changed, .. } => (
            pack,
            if *changed {
                "pack_changed"
            } else {
                "pack_needs_approval"
            },
        ),
        Card::Failures { pack, .. } => (pack, "pack_failing"),
    };
    let entry = crate::board::BoardEntry::new(
        format!("pack:{id}"),
        crate::board::BoardKind::Decision,
        crate::runner::ORCHESTRATOR_ROLE,
        card_text(workspace_root, card),
    )
    .meta("outcome", "human_request")
    .meta("request_kind", kind)
    .meta("request", format!("pack:{id}"));
    crate::board::append_board_entry(workspace_root, entry).map(|_| ())
}

// ---------------------------------------------------------------------------------------------
// The native host (`prism pack-host <lib> <message>`)
// ---------------------------------------------------------------------------------------------

/// Load `lib`, check its ABI, call `message` once with `input`, and return the reply. Runs in its
/// own process, so a crash here costs one call.
pub fn host_call(lib: &Path, message: &str, input: &[u8]) -> Result<Vec<u8>, String> {
    use std::ffi::{c_char, CString};
    type AbiFn = unsafe extern "C" fn() -> u32;
    type CallFn = unsafe extern "C" fn(*const c_char, *const u8, usize, *mut usize) -> *mut u8;
    type FreeFn = unsafe extern "C" fn(*mut u8, usize);

    let msg = CString::new(message).map_err(|_| "the message has a NUL byte".to_string())?;
    // SAFETY: loading a library runs its initialisers; PRISM only gets here for a pack whose
    // folder hash a person approved, and in a process that exists for this one call.
    unsafe {
        let library = libloading::Library::new(lib)
            .map_err(|e| format!("cannot load {}: {e}", lib.display()))?;
        let abi: libloading::Symbol<AbiFn> = library
            .get(b"prism_pack_abi\0")
            .map_err(|e| format!("not a PRISM pack (no prism_pack_abi): {e}"))?;
        let version = abi();
        if version != PROTOCOL {
            return Err(format!(
                "the pack speaks ABI {version}; this PRISM speaks {PROTOCOL}"
            ));
        }
        let call: libloading::Symbol<CallFn> = library
            .get(b"prism_pack_call\0")
            .map_err(|e| format!("no prism_pack_call: {e}"))?;
        let free: libloading::Symbol<FreeFn> = library
            .get(b"prism_pack_free\0")
            .map_err(|e| format!("no prism_pack_free: {e}"))?;
        let mut len = 0usize;
        let ptr = call(msg.as_ptr(), input.as_ptr(), input.len(), &mut len);
        if ptr.is_null() {
            return Err("the pack returned nothing".to_string());
        }
        let out = std::slice::from_raw_parts(ptr, len).to_vec();
        free(ptr, len);
        Ok(out)
    }
}

/// Entry of `prism pack-host <lib> <message>`: stdin in, reply on stdout. Returns the exit code.
pub fn host_main(lib: &Path, message: &str) -> i32 {
    use std::io::{Read, Write};
    let mut input = Vec::new();
    if std::io::stdin().read_to_end(&mut input).is_err() {
        eprintln!("pack-host: cannot read stdin");
        return 2;
    }
    match host_call(lib, message, &input) {
        Ok(out) => {
            let mut stdout = std::io::stdout();
            if stdout.write_all(&out).and_then(|_| stdout.flush()).is_err() {
                return 2;
            }
            0
        }
        Err(e) => {
            eprintln!("pack-host: {e}");
            2
        }
    }
}
